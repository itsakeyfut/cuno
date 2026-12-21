//! A file's modification time and size, as the build records compare them.
//!
//! On Windows `fs::metadata` opens the file, reads it through the handle and
//! closes it again, and a no-op build takes thousands of these stats.
//! `GetFileInformationByName` answers the same question without opening the
//! file, at well under half the cost. It is looked up at run time, because
//! the Windows versions cuno supports do not all have it, and wherever it
//! is missing or cannot answer, the stat falls back to `fs::metadata`.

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
    /// function, the call fails, or the entry is a directory or a reparse
    /// point (a link or a junction), so those are answered by opening the
    /// file, as before.
    #[allow(unsafe_code)]
    pub(super) fn by_name(function: Option<ByName>, path: &Path) -> Option<FileStat> {
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT,
        };
        let function = function?;
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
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

    /// The stat through the opened file, for comparison.
    fn expected(path: &Path) -> Option<FileStat> {
        opened(path).ok()
    }

    /// Mutations: `file_stat` gives `AllocationSize` for the size, or
    /// drops the epoch offset from the time; either changes the answer for
    /// a plain file.
    #[test]
    fn a_file_s_stat_is_what_opening_it_gives() {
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

    /// A file written through another of its names (a hard link) is seen
    /// at its new time and size through this one, which a directory
    /// listing does not do.
    ///
    /// Mutation: take the size from a listing of the directory
    /// (`read_dir`'s entry); the link's old size is reported.
    #[test]
    fn a_file_written_through_another_name_is_seen_through_this_one() {
        let dir = tempfile::tempdir().unwrap();
        let shared = dir.path().join("shared.h");
        std::fs::write(&shared, "#define N 1\n").unwrap();
        let link = dir.path().join("link.h");
        std::fs::hard_link(&shared, &link).unwrap();
        let before = file_stat(&link).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(&shared, "#define N 22\n").unwrap();
        let after = file_stat(&link).unwrap();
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

        /// The Windows build `ver` reports, such as 26100.
        fn windows_build() -> u32 {
            let ver = std::process::Command::new("cmd")
                .args(["/C", "ver"])
                .output()
                .unwrap();
            let text = String::from_utf8_lossy(&ver.stdout);
            let version = text.split("Version ").nth(1).unwrap();
            version.split('.').nth(2).unwrap().parse().unwrap()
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
        /// Mutation: drop the directory or reparse-point check in
        /// `by_name`; the directory or the junction is then a file.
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

        /// A link to a file is answered by opening it, so the time and size
        /// are its target's, as `fs::metadata` follows the link. Skipped
        /// where this account may not make a symbolic link.
        ///
        /// Mutation: drop the reparse-point check in `by_name`; the link's
        /// own entry is then taken as a file of its own.
        #[test]
        fn a_link_to_a_file_is_answered_by_opening_it() {
            let dir = tempfile::tempdir().unwrap();
            let target = dir.path().join("target.h");
            std::fs::write(&target, "a longer target\n").unwrap();
            let link = dir.path().join("link.h");
            if std::os::windows::fs::symlink_file(&target, &link).is_err() {
                return;
            }
            assert_eq!(by_name(function(), &link), None);
            assert_eq!(file_stat(&link).ok(), expected(&target));
            assert!(is_file(&link));
        }

        /// Without the function, the stat is the opened file's.
        ///
        /// Mutation: `by_name` with no function answers a default stat
        /// instead of `None`; this test fails.
        #[test]
        fn without_the_function_the_file_is_opened() {
            let dir = tempfile::tempdir().unwrap();
            let file = dir.path().join("a.h");
            std::fs::write(&file, "abc").unwrap();
            assert_eq!(by_name(None, &file), None);
        }
    }
}
