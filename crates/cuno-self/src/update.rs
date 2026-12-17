//! `cuno self update`: whether the latest release is newer, and putting it
//! in place of the running executable (`docs/en/specs/commands.md`, "`cuno
//! self update`").

use std::path::{Path, PathBuf};
use std::process::Command;

use cuno_core::child::{Child, child_env};
use cuno_core::{CunoError, Env, HostOs, scratch};

use crate::SelfError;
use crate::install::Method;
use crate::release::{self, Version};
use cuno_fetch::Fetch;

/// How the latest release compares with the running cuno.
#[derive(Debug, PartialEq, Eq)]
pub enum Check {
    /// It is the running version, or older: nothing to do. cuno never goes
    /// back to an older version.
    Unchanged {
        /// The latest release.
        latest: Version,
    },
    /// It is newer, and is what to install.
    Newer {
        /// The latest release.
        latest: Version,
    },
}

/// Refuses a cuno its installer did not put in place: cargo updates one,
/// and cuno rewrites no other, pointing to `host`'s installer.
pub fn refuse(method: Method, exe: &Path, host: HostOs) -> Result<(), SelfError> {
    match method {
        Method::Installer => Ok(()),
        Method::Cargo => Err(SelfError::Cargo),
        Method::Other => Err(SelfError::NotInstaller {
            exe: exe.to_owned(),
            host,
        }),
    }
}

/// Compares the running version with the latest release. A cuno its
/// installer did not put in place is refused before anything is fetched.
pub fn check(
    method: Method,
    exe: &Path,
    host: HostOs,
    current: Version,
    fetch: &dyn Fetch,
    releases: &str,
) -> Result<Check, SelfError> {
    refuse(method, exe, host)?;
    let latest = release::latest(fetch, releases)?;
    Ok(if latest > current {
        Check::Newer { latest }
    } else {
        Check::Unchanged { latest }
    })
}

/// Where the executable a replacement renamed aside is left: deleted by the
/// next `cuno self update` or `cuno self uninstall`, since a running one
/// cannot be.
pub fn renamed_aside(exe: &Path) -> PathBuf {
    let mut name = exe.file_name().unwrap_or_default().to_owned();
    name.push(".old");
    exe.with_file_name(name)
}

/// Deletes what an earlier update renamed aside, if it is there and no
/// longer running; one still running is left for next time.
pub fn remove_renamed(exe: &Path) {
    let _ = std::fs::remove_file(renamed_aside(exe));
}

/// Downloads `host`'s archive of the release of `version` into a
/// directory of this run's own in `temp`, checks it against its SHA-256,
/// unpacks the executable with `tar` and puts it at `exe`. Nothing at `exe`
/// changes unless every step before the last succeeded.
#[allow(clippy::too_many_arguments)]
pub fn install(
    exe: &Path,
    version: Version,
    host: HostOs,
    fetch: &dyn Fetch,
    releases: &str,
    temp: &Path,
    tar: &Path,
    env: &Env,
) -> Result<(), SelfError> {
    let archive = release::archive_name(&version.to_string(), host)?;
    let work = scratch::in_temp(temp, host, "self-update", "download cuno").map_err(|e| {
        SelfError::Temp {
            message: e.to_string(),
            help: e.help(),
        }
    })?;
    let base = release::download_base(releases, version);
    let archive_path = work.path().join(&archive);
    let sum_path = work.path().join(format!("{archive}.sha256"));
    fetch.download(&format!("{base}/{archive}"), &archive_path)?;
    fetch.download(&format!("{base}/{archive}.sha256"), &sum_path)?;
    let published = std::fs::read_to_string(&sum_path).map_err(|e| io(&sum_path, e))?;
    let want = published.split_whitespace().next().unwrap_or("");
    if !cuno_fetch::sha256(&archive_path)?
        .as_str()
        .eq_ignore_ascii_case(want)
    {
        return Err(SelfError::Checksum { archive });
    }
    let new = unpack(
        tar,
        env,
        &archive_path,
        &archive,
        crate::executable(host),
        work.path(),
    )?;
    replace(exe, &new)
}

/// The executable `name` taken out of the archive at `archive_path` into
/// `dir` with `tar`: on Windows the `tar` Windows includes, which reads
/// zips (a GNU tar found first on `PATH` does not); on Linux the system's,
/// which reads a tar.gz. `tar` runs with `env` without the variables that
/// change what it does ([`Child::Tar`]), and what it took out must be a
/// file of its own: a link would put whatever it leads to in cuno's place.
fn unpack(
    tar: &Path,
    env: &Env,
    archive_path: &Path,
    archive: &str,
    name: &'static str,
    dir: &Path,
) -> Result<PathBuf, SelfError> {
    let unpack_error = |reason: String| SelfError::Unpack {
        archive: archive.to_owned(),
        exe: name,
        reason,
    };
    let mut command = Command::new(tar);
    command
        .arg("-xf")
        .arg(archive_path)
        .arg("-C")
        .arg(dir)
        .arg(name);
    command
        .env_clear()
        .envs(child_env(env, Child::Tar).env.vars());
    let output = command
        .output()
        .map_err(|e| unpack_error(format!("cannot run {}: {e}", tar.display())))?;
    let exe = dir.join(name);
    let kind = std::fs::symlink_metadata(&exe).map(|meta| meta.file_type());
    if output.status.success() && kind.as_ref().is_ok_and(|kind| kind.is_symlink()) {
        return Err(unpack_error(format!("its {name} is a link, not a file")));
    }
    if !output.status.success() || !kind.is_ok_and(|kind| kind.is_file()) {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let missing = format!("it holds no {name}");
        let reason = stderr
            .lines()
            .find(|l| !l.trim().is_empty())
            .unwrap_or(&missing);
        return Err(unpack_error(reason.trim().to_owned()));
    }
    Ok(exe)
}

/// Where the new executable is written before it is renamed into place.
fn staged(exe: &Path) -> PathBuf {
    let mut name = exe.file_name().unwrap_or_default().to_owned();
    name.push(".new");
    exe.with_file_name(name)
}

/// Puts `new` at `exe`. A running executable cannot be deleted or
/// overwritten on Windows, but can be renamed. So `new` is first copied
/// beside `exe`, then `exe` renamed aside and the copy renamed into its
/// place: a run stopped part way leaves `exe` missing only between the two
/// renames. If the second fails, `exe` is renamed back, and if that fails
/// too the error reports where the previous cuno is.
pub fn replace(exe: &Path, new: &Path) -> Result<(), SelfError> {
    let aside = renamed_aside(exe);
    let staged = staged(exe);
    let replace_error = |reason: String| SelfError::Replace {
        exe: exe.to_owned(),
        reason,
    };
    // One a running cuno still holds cannot be deleted, and a rename onto
    // it would fail with a less clear reason.
    if aside.exists() {
        std::fs::remove_file(&aside).map_err(|e| {
            replace_error(format!(
                "{} cannot be removed, perhaps because an earlier cuno is still running: {e}",
                aside.display()
            ))
        })?;
    }
    let _ = std::fs::remove_file(&staged);
    if let Err(e) = std::fs::copy(new, &staged) {
        let _ = std::fs::remove_file(&staged);
        return Err(replace_error(e.to_string()));
    }
    if let Err(e) = std::fs::rename(exe, &aside) {
        let _ = std::fs::remove_file(&staged);
        return Err(replace_error(e.to_string()));
    }
    if let Err(e) = std::fs::rename(&staged, exe) {
        let _ = std::fs::remove_file(&staged);
        return Err(match std::fs::rename(&aside, exe) {
            Ok(()) => replace_error(e.to_string()),
            Err(_) => replace_error(format!("{e}; the previous cuno is at {}", aside.display())),
        });
    }
    Ok(())
}

fn io(path: &Path, e: std::io::Error) -> SelfError {
    SelfError::Io {
        path: path.to_owned(),
        reason: e.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};
    use std::collections::BTreeMap;
    use std::sync::Mutex;

    const RELEASES: &str = "https://r";

    fn v(s: &str) -> Version {
        Version::parse(s).unwrap()
    }

    /// A release server made of files: the latest tag, and each URL's bytes.
    /// It records every URL asked for.
    #[derive(Default)]
    struct Files {
        latest: &'static str,
        served: BTreeMap<String, Vec<u8>>,
        asked: Mutex<Vec<String>>,
    }

    impl Fetch for Files {
        fn redirect(&self, url: &str) -> Result<Option<String>, cuno_fetch::FetchError> {
            self.asked.lock().unwrap().push(url.to_owned());
            Ok(Some(format!("{RELEASES}/tag/v{}", self.latest)))
        }
        fn download(&self, url: &str, to: &Path) -> Result<(), cuno_fetch::FetchError> {
            self.asked.lock().unwrap().push(url.to_owned());
            let bytes = self
                .served
                .get(url)
                .ok_or_else(|| cuno_fetch::FetchError::Download {
                    url: url.to_owned(),
                    reason: "curl: (22) The requested URL returned error: 404".to_owned(),
                })?;
            std::fs::write(to, bytes).unwrap();
            Ok(())
        }
    }

    /// The system the tests run on: its release archive is the one this
    /// machine's tar makes and reads.
    #[cfg(windows)]
    const HOST: HostOs = HostOs::Windows;
    #[cfg(not(windows))]
    const HOST: HostOs = HostOs::Linux;

    /// The tar cuno uses on this machine: Windows' own, which reads zips,
    /// or the one on `PATH` elsewhere.
    #[cfg(windows)]
    fn tar() -> PathBuf {
        let root = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
        Path::new(&root).join(r"System32\tar.exe")
    }
    #[cfg(not(windows))]
    fn tar() -> PathBuf {
        PathBuf::from("tar")
    }

    /// An archive of the host's kind (a zip on Windows, a tar.gz on Linux)
    /// holding one file, `name`, of `content`.
    fn archive_holding(name: &str, content: &[u8]) -> Vec<u8> {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(name), content).unwrap();
        let out = dir.path().join(match HOST {
            HostOs::Windows => "out.zip",
            HostOs::Linux | HostOs::Macos | HostOs::Other(_) => "out.tar.gz",
        });
        // `-a` picks the format from the name, in Windows' tar and GNU tar.
        let status = Command::new(tar())
            .arg("-a")
            .arg("-cf")
            .arg(&out)
            .arg("-C")
            .arg(dir.path())
            .arg(name)
            .status()
            .unwrap();
        assert!(status.success());
        std::fs::read(out).unwrap()
    }

    /// A server whose latest release is `version`, serving `archive` as the
    /// host's archive and a `.sha256`, which `corrupt` makes wrong.
    fn serving(version: &'static str, archive: Vec<u8>, corrupt: bool) -> Files {
        let digest: String = Sha256::digest(&archive)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let digest = if corrupt { "0".repeat(64) } else { digest };
        let name = release::archive_name(version, HOST).unwrap();
        let base = format!("{RELEASES}/download/v{version}");
        let mut served = BTreeMap::new();
        served.insert(
            format!("{base}/{name}.sha256"),
            format!("{digest}  {name}\n").into_bytes(),
        );
        served.insert(format!("{base}/{name}"), archive);
        Files {
            latest: version,
            served,
            ..Files::default()
        }
    }

    /// A server whose latest release is `version`, its archive holding the
    /// host's executable of `content`.
    fn server(version: &'static str, content: &[u8], corrupt: bool) -> Files {
        serving(
            version,
            archive_holding(crate::executable(HOST), content),
            corrupt,
        )
    }

    /// An installed `bin/cuno.exe` (`bin/cuno` on Linux) holding `old`, as
    /// a plain file.
    fn installed(old: &[u8]) -> (tempfile::TempDir, PathBuf) {
        let home = tempfile::tempdir().unwrap();
        let bin = home.path().join("bin");
        std::fs::create_dir(&bin).unwrap();
        let exe = bin.join(crate::executable(HOST));
        std::fs::write(&exe, old).unwrap();
        (home, exe)
    }

    /// A cuno that is up to date, or newer than the latest release, is left
    /// unchanged and downloads nothing; an older cuno is told of the newer
    /// release. A cuno its installer did not place is refused before any
    /// network request, with a help pointing to the platform's installer.
    ///
    /// Mutations:
    /// - invert or loosen the comparison (so a newer build would go back)
    /// - compare without the candidate part
    /// - look up the release before checking the install method
    /// - drop the platform from the refusal
    ///
    /// Each makes this test fail.
    #[test]
    fn only_an_older_installed_cuno_is_updated() {
        let exe = Path::new(r"C:\h\bin\cuno.exe");
        let files = Files {
            latest: "0.2.0",
            ..Files::default()
        };
        let check = |current| {
            check(
                Method::Installer,
                exe,
                HostOs::Windows,
                v(current),
                &files,
                RELEASES,
            )
        };
        assert_eq!(check("0.2.0"), Ok(Check::Unchanged { latest: v("0.2.0") }));
        assert_eq!(check("0.3.0"), Ok(Check::Unchanged { latest: v("0.2.0") }));
        assert_eq!(check("0.1.9"), Ok(Check::Newer { latest: v("0.2.0") }));
        // A release candidate goes on to its final release, and stays put
        // for an older one (`commands.md`, "`cuno self update`").
        assert_eq!(check("0.2.0-rc.2"), Ok(Check::Newer { latest: v("0.2.0") }));
        assert_eq!(
            check("0.3.0-rc.1"),
            Ok(Check::Unchanged { latest: v("0.2.0") })
        );
        assert_eq!(
            *files.asked.lock().unwrap(),
            vec![format!("{RELEASES}/latest"); 5]
        );

        let quiet = Files::default();
        assert_eq!(
            super::check(
                Method::Cargo,
                exe,
                HostOs::Windows,
                v("0.1.0"),
                &quiet,
                RELEASES
            ),
            Err(SelfError::Cargo)
        );
        for host in [HostOs::Windows, HostOs::Linux] {
            assert_eq!(
                super::check(Method::Other, exe, host, v("0.1.0"), &quiet, RELEASES),
                Err(SelfError::NotInstaller {
                    exe: exe.to_owned(),
                    host,
                })
            );
        }
        assert!(quiet.asked.lock().unwrap().is_empty());
    }

    /// The release's executable, taken out of the host's archive (a zip on
    /// Windows, a tar.gz on Linux), replaces the installed one, which is
    /// left renamed aside; nothing is left in the temporary directory.
    ///
    /// Mutation: skip the copy, leave the work directory behind, or take
    /// `cuno.exe` out of the Linux tar.gz; this test fails.
    #[test]
    fn a_newer_release_replaces_the_executable() {
        let (_home, exe) = installed(b"old");
        let temp = tempfile::tempdir().unwrap();
        let files = server("0.2.0", b"new", false);
        install(
            &exe,
            v("0.2.0"),
            HOST,
            &files,
            RELEASES,
            temp.path(),
            &tar(),
            &Env::from_process(),
        )
        .unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(), b"new");
        assert_eq!(std::fs::read(renamed_aside(&exe)).unwrap(), b"old");
        assert_eq!(std::fs::read_dir(temp.path()).unwrap().count(), 0);
    }

    /// Run only by `tar_options_do_not_reach_tar`, with the tar variables set
    /// and the release's archive at `CUNO_TEST_ARCHIVE`: the update must
    /// succeed.
    #[test]
    #[ignore = "run by tar_options_do_not_reach_tar"]
    fn update_under_tar_options() {
        let at = std::env::var_os("CUNO_TEST_ARCHIVE").expect("CUNO_TEST_ARCHIVE");
        let (_home, exe) = installed(b"old");
        let temp = tempfile::tempdir().unwrap();
        let files = serving("0.2.0", std::fs::read(at).unwrap(), false);
        install(
            &exe,
            v("0.2.0"),
            HOST,
            &files,
            RELEASES,
            temp.path(),
            &tar(),
            &Env::from_process(),
        )
        .unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(), b"new");
    }

    /// `tar` takes options from `TAR_OPTIONS` (GNU tar) and from
    /// `TAR_READER_OPTIONS` (bsdtar, Windows' own), which could make it
    /// extract something else or somewhere else: the tar that unpacks the
    /// update runs without any of [`Child::Tar`]'s list. A copy of
    /// this test binary updates with each set to what makes tar fail.
    ///
    /// Mutation: run `unpack`'s tar with the variables as they are; this
    /// test fails, on Windows through `TAR_READER_OPTIONS` and on Linux
    /// through `TAR_OPTIONS`.
    #[test]
    fn tar_options_do_not_reach_tar() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("archive");
        std::fs::write(&archive, archive_holding(crate::executable(HOST), b"new")).unwrap();
        let out = Command::new(std::env::current_exe().unwrap())
            .args([
                "--ignored",
                "--exact",
                "--nocapture",
                "update::tests::update_under_tar_options",
            ])
            // A value each tar refuses: GNU tar an option it does not
            // know, bsdtar a character set it has no conversion for (it
            // passes over a reader option it does not know).
            .env("TAR_OPTIONS", "--no-such-option")
            .env("TAR_READER_OPTIONS", "zip:hdrcharset=NO-SUCH-CHARSET")
            .env("TAR_WRITER_OPTIONS", "zip:hdrcharset=NO-SUCH-CHARSET")
            .env("CUNO_TEST_ARCHIVE", &archive)
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(
            out.status.success() && stdout.contains("1 passed"),
            "{stdout}{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    /// The host's archive is the one downloaded: a Linux cuno asks for the
    /// tar.gz and its `.sha256`, never the zip.
    ///
    /// Mutation: download the Windows name whatever the host; this test
    /// fails.
    #[test]
    fn the_platforms_archive_is_downloaded() {
        let (_home, exe) = installed(b"old");
        let temp = tempfile::tempdir().unwrap();
        let files = Files {
            latest: "0.2.0",
            ..Files::default()
        };
        let result = install(
            &exe,
            v("0.2.0"),
            HostOs::Linux,
            &files,
            RELEASES,
            temp.path(),
            &tar(),
            &Env::from_process(),
        );
        assert!(
            matches!(result, Err(SelfError::Download { .. })),
            "{result:?}"
        );
        assert_eq!(
            *files.asked.lock().unwrap(),
            [format!(
                "{RELEASES}/download/v0.2.0/cuno-0.2.0-x86_64-unknown-linux-musl.tar.gz"
            )]
        );
    }

    /// An archive whose SHA-256 is not the published one changes nothing.
    ///
    /// Mutation: skip the checksum comparison, or replace before comparing;
    /// this test fails.
    #[test]
    fn a_wrong_checksum_changes_nothing() {
        let (_home, exe) = installed(b"old");
        let temp = tempfile::tempdir().unwrap();
        let files = server("0.2.0", b"new", true);
        let result = install(
            &exe,
            v("0.2.0"),
            HOST,
            &files,
            RELEASES,
            temp.path(),
            &tar(),
            &Env::from_process(),
        );
        assert_eq!(
            result,
            Err(SelfError::Checksum {
                archive: release::archive_name("0.2.0", HOST).unwrap()
            })
        );
        assert_eq!(std::fs::read(&exe).unwrap(), b"old");
        assert!(!renamed_aside(&exe).exists());
        assert_eq!(std::fs::read_dir(temp.path()).unwrap().count(), 0);
    }

    /// A release missing a file is a download error, and changes nothing.
    ///
    /// Mutation: carry on past a failed download; this test fails.
    #[test]
    fn a_failed_download_changes_nothing() {
        let (_home, exe) = installed(b"old");
        let temp = tempfile::tempdir().unwrap();
        let mut files = server("0.2.0", b"new", false);
        files.served.retain(|url, _| !url.ends_with(".sha256"));
        let result = install(
            &exe,
            v("0.2.0"),
            HOST,
            &files,
            RELEASES,
            temp.path(),
            &tar(),
            &Env::from_process(),
        );
        assert!(
            matches!(result, Err(SelfError::Download { .. })),
            "{result:?}"
        );
        assert_eq!(std::fs::read(&exe).unwrap(), b"old");
        assert_eq!(std::fs::read_dir(temp.path()).unwrap().count(), 0);
    }

    /// A temporary directory that cannot hold the work directory is the
    /// error every command gives, with its help naming the variable that
    /// decides the directory on the host (`architecture.md`, "What goes in
    /// `cuno-core`"), and changes nothing.
    ///
    /// Mutation: keep only the message of the scratch error, dropping its
    /// help; this test fails.
    #[test]
    fn a_missing_temporary_directory_says_how_to_fix_it() {
        let (_home, exe) = installed(b"old");
        let temp = tempfile::tempdir().unwrap();
        let missing = temp.path().join("missing");
        let files = server("0.2.0", b"new", false);
        for (host, variable) in [(HostOs::Windows, "TMP and TEMP"), (HostOs::Linux, "TMPDIR")] {
            let result = install(
                &exe,
                v("0.2.0"),
                host,
                &files,
                RELEASES,
                &missing,
                &tar(),
                &Env::from_process(),
            );
            let Err(err @ SelfError::Temp { .. }) = result else {
                panic!("{host:?}: {result:?}");
            };
            assert_eq!(
                err.help().as_deref(),
                Some(
                    format!("set {variable} to a directory that exists and can be written")
                        .as_str()
                ),
                "{host:?}"
            );
        }
        assert_eq!(std::fs::read(&exe).unwrap(), b"old");
    }

    /// Waits, so that a copy of this test binary runs while another test
    /// replaces it. Run only by that test.
    #[test]
    #[ignore = "run by a_running_executable_is_replaced"]
    fn wait_while_being_replaced() {
        std::thread::sleep(std::time::Duration::from_secs(20));
    }

    /// A running executable is renamed aside and the new one put in its
    /// place: the design rests on Windows allowing this, so it is proven on
    /// a running process, a copy of this test binary.
    ///
    /// Mutation: delete or overwrite `exe` instead of renaming it first;
    /// this test fails.
    #[test]
    fn a_running_executable_is_replaced() {
        let (_home, exe) = installed(b"");
        std::fs::copy(std::env::current_exe().unwrap(), &exe).unwrap();
        // On Linux a process another test forks while the copy is being
        // written holds it open for writing until that process execs, and
        // the copy cannot be run until then: try again for a while.
        let spawn = || {
            Command::new(&exe)
                .args([
                    "--ignored",
                    "--exact",
                    "update::tests::wait_while_being_replaced",
                ])
                .stdout(std::process::Stdio::null())
                .spawn()
        };
        let mut running = spawn();
        for _ in 0..100 {
            match &running {
                Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy => {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                    running = spawn();
                }
                _ => break,
            }
        }
        let mut running = running.unwrap();
        // Long enough for the process to have the image mapped.
        std::thread::sleep(std::time::Duration::from_millis(500));
        let new = exe.with_file_name("new.exe");
        std::fs::write(&new, b"new").unwrap();
        let result = replace(&exe, &new);
        running.kill().unwrap();
        running.wait().unwrap();
        result.unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(), b"new");
        assert!(renamed_aside(&exe).exists());
    }

    /// What an earlier update left aside is removed first, and the new
    /// executable goes in by rename, leaving no staged copy behind; a copy
    /// that fails leaves the executable as it was, never renamed aside.
    ///
    /// Mutation: keep a stale `.old` (so the rename fails), leave the
    /// staged `.new` behind, or rename `exe` aside before the copy; this
    /// test fails.
    #[test]
    fn a_stale_copy_is_removed_and_a_failed_copy_changes_nothing() {
        let (_home, exe) = installed(b"current");
        std::fs::write(renamed_aside(&exe), b"stale").unwrap();
        let new = exe.with_file_name("new.exe");
        std::fs::write(&new, b"new").unwrap();
        replace(&exe, &new).unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(), b"new");
        assert_eq!(std::fs::read(renamed_aside(&exe)).unwrap(), b"current");
        assert!(!staged(&exe).exists());

        std::fs::remove_file(renamed_aside(&exe)).unwrap();
        let missing = exe.with_file_name("missing.exe");
        let result = replace(&exe, &missing);
        assert!(
            matches!(result, Err(SelfError::Replace { .. })),
            "{result:?}"
        );
        assert_eq!(std::fs::read(&exe).unwrap(), b"new");
        assert!(!renamed_aside(&exe).exists());
        assert!(!staged(&exe).exists());
    }

    /// The names the spec gives: `cuno.exe.old` (`cuno.old` on Linux)
    /// beside the executable, which the next run removes.
    ///
    /// Mutation: change the suffix, or make `remove_renamed` do nothing;
    /// this test fails.
    #[test]
    fn the_copy_left_aside_is_cuno_exe_old_and_is_removed_next_time() {
        let (_home, exe) = installed(b"current");
        let old = exe.with_file_name(format!("{}.old", crate::executable(HOST)));
        assert_eq!(renamed_aside(&exe), old);
        std::fs::write(&old, b"old").unwrap();
        remove_renamed(&exe);
        assert!(!old.exists());
        assert!(exe.exists());
    }

    /// An archive without the executable, or a `tar` that cannot run, is an
    /// unpack error naming the executable looked for, and changes nothing.
    ///
    /// Mutation: ignore tar's exit status or the missing file, or carry on
    /// past the failure; this test fails.
    #[test]
    fn an_archive_without_the_executable_changes_nothing() {
        let (_home, exe) = installed(b"old");
        let temp = tempfile::tempdir().unwrap();
        // The archive's only file is named otherwise.
        let files = serving("0.2.0", archive_holding("other", b"x"), false);
        let result = install(
            &exe,
            v("0.2.0"),
            HOST,
            &files,
            RELEASES,
            temp.path(),
            &tar(),
            &Env::from_process(),
        );
        assert!(
            matches!(result, Err(SelfError::Unpack { exe, .. }) if exe == crate::executable(HOST)),
            "{result:?}"
        );
        assert_eq!(std::fs::read(&exe).unwrap(), b"old");
        assert_eq!(std::fs::read_dir(temp.path()).unwrap().count(), 0);

        let good = server("0.2.0", b"new", false);
        let no_tar = temp.path().join("no-tar.exe");
        let result = install(
            &exe,
            v("0.2.0"),
            HOST,
            &good,
            RELEASES,
            temp.path(),
            &no_tar,
            &Env::from_process(),
        );
        assert!(
            matches!(result, Err(SelfError::Unpack { .. })),
            "{result:?}"
        );
        assert_eq!(std::fs::read(&exe).unwrap(), b"old");
    }

    /// The published SHA-256 may be in capitals.
    ///
    /// Mutation: compare the digests case-sensitively; this test fails.
    #[test]
    fn the_checksum_is_compared_without_case() {
        let (_home, exe) = installed(b"old");
        let temp = tempfile::tempdir().unwrap();
        let mut files = server("0.2.0", b"new", false);
        for (url, bytes) in &mut files.served {
            if url.ends_with(".sha256") {
                *bytes = String::from_utf8(bytes.clone())
                    .unwrap()
                    .to_uppercase()
                    .into_bytes();
            }
        }
        install(
            &exe,
            v("0.2.0"),
            HOST,
            &files,
            RELEASES,
            temp.path(),
            &tar(),
            &Env::from_process(),
        )
        .unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(), b"new");
    }

    /// No release is published for any other system: installing there is
    /// refused before anything is downloaded or a directory made.
    ///
    /// Mutation: give another system Linux's archive; this test fails.
    #[test]
    fn another_system_has_no_release_to_install() {
        let (_home, exe) = installed(b"old");
        let temp = tempfile::tempdir().unwrap();
        let files = server("0.2.0", b"new", false);
        let result = install(
            &exe,
            v("0.2.0"),
            HostOs::Other("macos"),
            &files,
            RELEASES,
            temp.path(),
            &tar(),
            &Env::from_process(),
        );
        assert_eq!(result, Err(SelfError::NoRelease { os: "macos" }));
        assert!(files.asked.lock().unwrap().is_empty());
        assert_eq!(std::fs::read(&exe).unwrap(), b"old");
        assert_eq!(std::fs::read_dir(temp.path()).unwrap().count(), 0);
    }

    /// An archive whose executable is a symbolic link is refused: the link
    /// would put what it leads to in cuno's place. Nothing changes.
    ///
    /// Mutation: check the unpacked executable with `is_file`, which
    /// follows the link; this test fails.
    // Symbolic links need no privilege only off Windows.
    #[cfg(unix)]
    #[test]
    fn an_executable_that_is_a_link_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("elsewhere");
        std::fs::write(&target, b"not cuno").unwrap();
        std::os::unix::fs::symlink(&target, dir.path().join("cuno")).unwrap();
        let out = dir.path().join("out.tar.gz");
        let status = Command::new(tar())
            .arg("-czf")
            .arg(&out)
            .arg("-C")
            .arg(dir.path())
            .arg("cuno")
            .status()
            .unwrap();
        assert!(status.success());
        let (_home, exe) = installed(b"old");
        let temp = tempfile::tempdir().unwrap();
        let files = serving("0.2.0", std::fs::read(&out).unwrap(), false);
        let result = install(
            &exe,
            v("0.2.0"),
            HOST,
            &files,
            RELEASES,
            temp.path(),
            &tar(),
            &Env::from_process(),
        );
        assert_eq!(
            result,
            Err(SelfError::Unpack {
                archive: release::archive_name("0.2.0", HOST).unwrap(),
                exe: "cuno",
                reason: "its cuno is a link, not a file".to_owned(),
            })
        );
        assert_eq!(std::fs::read(&exe).unwrap(), b"old");
        assert!(!renamed_aside(&exe).exists());
    }
}
