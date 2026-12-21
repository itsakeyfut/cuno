//! A file's modification time and size, as the build records compare them.
//!
//! On Windows `fs::metadata` opens the file, reads it through the handle and
//! closes it again, and a no-op build takes thousands of these stats.
//! `GetFileInformationByName` answers the same question without opening the
//! file; on #1066's 1,000-source project it took 67 ms off a no-op build's
//! 187 ms. Windows has it from Windows 11 24H2 and Windows Server 2025
//! (build 26100). It is looked up at run time, so cuno still runs on an
//! older Windows, where every stat opens the file as before. Wherever the
//! call cannot answer (a directory, a link, a failed call), the stat falls
//! back to `fs::metadata`, and so takes two calls instead of one.

use std::io;
use std::path::Path;
use std::time::UNIX_EPOCH;

/// A file's modification time, in nanoseconds since the Unix epoch, and its
/// size in bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileStat {
    /// The modification time; 0 for a time before the epoch.
    pub modified: u128,
    /// The size in bytes.
    pub size: u64,
}

/// `path`'s modification time and size, as `fs::metadata` gives them.
///
/// # Errors
///
/// Whatever `fs::metadata` reports for `path`.
pub fn file_stat(path: &Path) -> io::Result<FileStat> {
    #[cfg(windows)]
    if let Some(stat) = windows::by_name(windows::function(), path) {
        return Ok(stat);
    }
    opened(path)
}

/// Whether `path` is a file, as `Path::is_file` says, without opening it
/// where Windows allows that.
pub fn is_file(path: &Path) -> bool {
    #[cfg(windows)]
    if windows::by_name(windows::function(), path).is_some() {
        return true;
    }
    path.is_file()
}

/// The stat through `fs::metadata`, which opens the file on Windows.
fn opened(path: &Path) -> io::Result<FileStat> {
    let meta = std::fs::metadata(path)?;
    Ok(FileStat {
        modified: meta
            .modified()?
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos()),
        size: meta.len(),
    })
}

#[cfg(windows)]
mod windows {
    use super::FileStat;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use std::sync::OnceLock;

    /// `FILE_STAT_BASIC_INFORMATION` from the Windows SDK's `winbase.h`,
    /// which `windows-sys` does not declare. Its size is pinned by a test.
    #[repr(C)]
    #[derive(Default)]
    pub(super) struct StatBasic {
        file_id: i64,
        creation_time: i64,
        last_access_time: i64,
        last_write_time: i64,
        change_time: i64,
        allocation_size: i64,
        end_of_file: i64,
        file_attributes: u32,
        reparse_tag: u32,
        number_of_links: u32,
        device_type: u32,
        device_characteristics: u32,
        reserved: u32,
        volume_serial_number: i64,
        file_id_128: [u8; 16],
    }

    /// `GetFileInformationByName`'s signature.
    pub(super) type ByName =
        unsafe extern "system" fn(*const u16, i32, *mut core::ffi::c_void, u32) -> i32;

    /// `FileStatBasicByNameInfo` in `FILE_INFO_BY_NAME_CLASS`.
    const STAT_BASIC_BY_NAME: i32 = 3;

    /// FILETIME counts 100 ns intervals from 1601; the Unix epoch is this
    /// many intervals later.
    const EPOCH_IN_FILETIME: u64 = 116_444_736_000_000_000;

    /// `GetFileInformationByName`, if this Windows has it. Looked up once.
    pub(super) fn function() -> Option<ByName> {
        static FUNCTION: OnceLock<Option<ByName>> = OnceLock::new();
        *FUNCTION.get_or_init(look_up)
    }

    #[allow(unsafe_code)]
    fn look_up() -> Option<ByName> {
        use windows_sys::Win32::System::LibraryLoader::{
            GetModuleHandleW, GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
        };
        // The function is exported through an API set, which a Windows
        // that has it already has loaded with `kernel32.dll`; loading it is
        // only the fallback. It is not linked directly, because cuno would
        // then fail to start on a Windows without it.
        let name: Vec<u16> = "api-ms-win-core-file-l2-1-4.dll\0".encode_utf16().collect();
        // SAFETY: a NUL-terminated module name. A module loaded here is
        // never freed, so the function stays valid for the process's life.
        // The search is limited to System32, so no other directory can
        // supply the module.
        let address = unsafe {
            let mut module = GetModuleHandleW(name.as_ptr());
            if module.is_null() {
                module = LoadLibraryExW(
                    name.as_ptr(),
                    std::ptr::null_mut(),
                    LOAD_LIBRARY_SEARCH_SYSTEM32,
                );
            }
            if module.is_null() {
                return None;
            }
            GetProcAddress(module, c"GetFileInformationByName".as_ptr().cast())?
        };
        // SAFETY: the exported function has the signature `ByName`
        // declares, as documented for `GetFileInformationByName`.
        Some(unsafe {
            std::mem::transmute::<unsafe extern "system" fn() -> isize, ByName>(address)
        })
    }

    /// The stat `function` gives for `path`; `None` where there is no
    /// function, the path holds a NUL, the call fails, or the entry is a
    /// directory or a reparse point (a symbolic link or a junction), so
    /// those are answered by opening the file, as before.
    #[allow(unsafe_code)]
    pub(super) fn by_name(function: Option<ByName>, path: &Path) -> Option<FileStat> {
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT,
        };
        let function = function?;
        let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
        // Windows ends a name at its first NUL, so a path holding one would
        // name another file; `fs::metadata` refuses such a path.
        if wide.contains(&0) {
            return None;
        }
        wide.push(0);
        let mut info = StatBasic::default();
        // SAFETY: a NUL-terminated path, and a buffer of the layout the
        // information class fills, with its true size.
        let ok = unsafe {
            function(
                wide.as_ptr(),
                STAT_BASIC_BY_NAME,
                std::ptr::from_mut(&mut info).cast(),
                u32::try_from(std::mem::size_of::<StatBasic>()).ok()?,
            )
        };
        // A failed call leaves the buffer zeroed, which the time check
        // below would refuse too; the failure is checked here so that
        // nothing depends on that.
        if ok == 0
            || info.file_attributes & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT) != 0
        {
            return None;
        }
        let written = u64::try_from(info.last_write_time)
            .ok()?
            .checked_sub(EPOCH_IN_FILETIME)?;
        Some(FileStat {
            modified: u128::from(written) * 100,
            size: u64::try_from(info.end_of_file).ok()?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, SystemTime};

    /// The stat through the opened file, for comparison.
    fn expected(path: &Path) -> Option<FileStat> {
        opened(path).ok()
    }

    fn set_modified(path: &Path, at: SystemTime) {
        let file = std::fs::File::options().write(true).open(path).unwrap();
        file.set_modified(at).unwrap();
    }

    /// Mutations: `file_stat` gives `AllocationSize` for the size, or
    /// drops the epoch offset from the time; either changes the answer for
    /// a plain file.
    #[test]
    fn a_file_stat_is_what_opening_the_file_gives() {
        let dir = tempfile::tempdir().unwrap();
        let plain = dir.path().join("a.h");
        std::fs::write(&plain, "#define N 1\n").unwrap();
        let named = dir.path().join("日本語 ü.h");
        std::fs::write(&named, "x").unwrap();
        for path in [&plain, &named] {
            assert_eq!(file_stat(path).ok(), expected(path), "{}", path.display());
            assert!(is_file(path));
        }
        let missing = dir.path().join("missing.h");
        assert_eq!(
            file_stat(&missing).unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
        assert!(!is_file(&missing));
    }

    /// The time is the file's modification time, not its access, change or
    /// creation time: a file dated back reports that date.
    ///
    /// Mutation: read `LastAccessTime` or `ChangeTime` in `by_name`; this
    /// test fails.
    #[test]
    fn the_time_is_the_modification_time() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.h");
        std::fs::write(&file, "x").unwrap();
        set_modified(&file, UNIX_EPOCH + Duration::from_secs(1_700_000_000));
        let stat = file_stat(&file).unwrap();
        assert_eq!(stat.modified, 1_700_000_000 * 1_000_000_000);
        assert_eq!(Some(stat), expected(&file));
    }

    /// A time before the Unix epoch is 0, as the records have always held it.
    ///
    /// Mutation: give anything but 0 for it in `opened`; this test fails.
    #[test]
    fn a_time_before_the_epoch_is_0() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.h");
        std::fs::write(&file, "x").unwrap();
        set_modified(&file, UNIX_EPOCH - Duration::from_secs(86_400 * 3650));
        assert_eq!(file_stat(&file).unwrap().modified, 0);
    }

    /// A file written through another of its names (a hard link), keeping
    /// its size, is seen at its new time through this one. A directory
    /// listing (`FindFirstFileEx`, `read_dir`'s entry) reports the old time
    /// and size of a name until that name itself is opened (#1066).
    ///
    /// Mutation: answer a time of 0 in `by_name`, leaving the size alone;
    /// this test fails.
    #[test]
    fn a_file_written_through_another_name_is_seen_through_this_one() {
        let dir = tempfile::tempdir().unwrap();
        let shared = dir.path().join("shared.h");
        std::fs::write(&shared, "#define N 1\n").unwrap();
        set_modified(&shared, UNIX_EPOCH + Duration::from_secs(1_600_000_000));
        let link = dir.path().join("link.h");
        std::fs::hard_link(&shared, &link).unwrap();
        let before = file_stat(&link).unwrap();
        std::fs::write(&shared, "#define N 2\n").unwrap();
        let after = file_stat(&link).unwrap();
        assert_eq!(after.size, before.size);
        assert_eq!(Some(after), expected(&shared));
        assert_ne!(after, before);
    }

    /// Mutation: `is_file` answers `true` whenever the stat succeeds; a
    /// directory is then a file.
    #[test]
    fn a_directory_is_not_a_file() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!is_file(dir.path()));
    }

    /// A path holding a NUL is no file, as `Path::is_file` says; Windows
    /// would end the name at the NUL and find `a.h`.
    ///
    /// Mutation: drop the NUL check in `by_name`; this test fails.
    #[test]
    fn a_path_holding_a_nul_is_no_file() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.h"), "abc").unwrap();
        let mut path = dir.path().join("a.h").into_os_string();
        path.push("\0x");
        let path = std::path::PathBuf::from(path);
        assert!(!is_file(&path));
        assert!(file_stat(&path).is_err());
    }

    #[cfg(windows)]
    mod on_windows {
        use super::super::windows::{StatBasic, by_name, function};
        use super::*;

        /// The layout `GetFileInformationByName` fills, as `winbase.h`
        /// declares it: seven 8-byte fields, six 4-byte fields, the volume
        /// serial number and a 16-byte file id.
        #[test]
        fn the_information_layout_is_the_sdk_s() {
            assert_eq!(std::mem::size_of::<StatBasic>(), 104);
        }

        /// This Windows's build number, such as 26100, from the registry,
        /// whose output does not change with the display language.
        fn windows_build() -> u32 {
            let query = std::process::Command::new("reg")
                .args([
                    "query",
                    r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion",
                    "/v",
                    "CurrentBuildNumber",
                ])
                .output()
                .unwrap();
            let text = String::from_utf8_lossy(&query.stdout);
            let line = text
                .lines()
                .find(|l| l.contains("CurrentBuildNumber"))
                .unwrap();
            line.split_whitespace().last().unwrap().parse().unwrap()
        }

        /// The function is found on Windows 11 24H2 and Windows Server
        /// 2025 (build 26100) and later, which document it, and is used.
        ///
        /// Mutation: `look_up` always gives `None`; nothing is taken by
        /// name, and this test fails on such a Windows.
        #[test]
        fn the_by_name_call_is_taken_where_windows_has_it() {
            let Some(function) = function() else {
                assert!(
                    windows_build() < 26100,
                    "no GetFileInformationByName on build {}",
                    windows_build()
                );
                return;
            };
            let dir = tempfile::tempdir().unwrap();
            let file = dir.path().join("a.h");
            std::fs::write(&file, "abc").unwrap();
            assert_eq!(by_name(Some(function), &file), expected(&file));
        }

        /// A directory, or a junction to one, is not answered by name.
        ///
        /// Mutation: drop the directory check in `by_name`; this test
        /// fails. A junction is also a directory, so dropping only the
        /// reparse-point check is caught by
        /// `a_link_to_a_file_is_answered_by_opening_it` instead.
        #[test]
        fn a_directory_or_a_link_is_answered_by_opening_it() {
            let dir = tempfile::tempdir().unwrap();
            let target = dir.path().join("target");
            std::fs::create_dir(&target).unwrap();
            let junction = dir.path().join("junction");
            let made = std::process::Command::new("cmd")
                .arg("/C")
                .arg("mklink")
                .arg("/J")
                .arg(&junction)
                .arg(&target)
                .output()
                .unwrap();
            assert!(made.status.success(), "{made:?}");
            for path in [&target, &junction] {
                assert_eq!(by_name(function(), path), None, "{}", path.display());
                assert!(!is_file(path), "{}", path.display());
            }
        }

        /// A symbolic link to a file is answered by opening it, so the time
        /// and size are its target's, as `fs::metadata` follows the link.
        /// Skipped where this account may not make a symbolic link, except
        /// on CI (`CI` set), whose account may, so the test runs there.
        ///
        /// Mutation: drop the reparse-point check in `by_name`; the link's
        /// own entry is then taken as a file of its own.
        #[test]
        fn a_link_to_a_file_is_answered_by_opening_it() {
            let dir = tempfile::tempdir().unwrap();
            let target = dir.path().join("target.h");
            std::fs::write(&target, "a longer target\n").unwrap();
            let link = dir.path().join("link.h");
            if let Err(e) = std::os::windows::fs::symlink_file(&target, &link) {
                assert!(
                    std::env::var_os("CI").is_none(),
                    "no symbolic link on CI: {e}"
                );
                return;
            }
            assert_eq!(by_name(function(), &link), None);
            assert_eq!(file_stat(&link).ok(), expected(&target));
            assert!(is_file(&link));
        }

        /// Without the function, nothing is answered by name, so the public
        /// functions open the file.
        ///
        /// Mutation: `by_name` with no function answers a default stat
        /// instead of `None`; this test fails.
        #[test]
        fn without_the_function_nothing_is_answered_by_name() {
            let dir = tempfile::tempdir().unwrap();
            let file = dir.path().join("a.h");
            std::fs::write(&file, "abc").unwrap();
            assert_eq!(by_name(None, &file), None);
        }
    }
}
