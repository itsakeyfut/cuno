//! `cuno self update` and `cuno self uninstall`: cuno updating itself to the
//! latest release, and removing itself. How it was installed, the release,
//! the replacement and the removal are `cuno_self`'s; this module only
//! gathers the values, asks and prints. See `docs/en/specs/commands.md`,
//! "`cuno self update`" and "`cuno self uninstall`".

use std::path::{Path, PathBuf};

use cuno_core::{CunoError, Env, Shell};
use cuno_fetch::{Curl, Fetch};
use cuno_self::install::{self, Method};
use cuno_self::release::{self, Version};
use cuno_self::uninstall::{self, ProfileLines, RegistryPath, UserPath};
use cuno_self::update::{self, Check};
use cuno_self::{Platform, SelfError};
use cuno_toolchain::{HostOs, ToolchainError};

use crate::Input;

/// The version of the running cuno.
fn current() -> Version {
    Version::parse(env!("CARGO_PKG_VERSION")).expect("cuno's own version is x.y.z or x.y.z-rc.n")
}

/// How `exe` was installed, from the cuno home and the cargo home in `env`.
fn method_of(exe: &Path, env: &Env) -> Result<Method, Box<dyn CunoError>> {
    let home = cuno_core::cuno_home(env).map_err(|e| Box::new(e) as Box<dyn CunoError>)?;
    let cargo = install::cargo_home(env);
    Ok(install::method(exe, &home, cargo.as_deref(), env.case()))
}

/// The platform whose release `cuno self update` installs on `host`; a
/// host cuno publishes no release for is refused (exit code 3) rather than
/// given another system's executable.
fn release_platform(host: HostOs) -> Result<Platform, Box<dyn CunoError>> {
    match host {
        HostOs::Windows => Ok(Platform::Windows),
        HostOs::Linux => Ok(Platform::Linux),
        HostOs::Other(os) => Err(Box::new(ToolchainError::UnsupportedHost { os })),
    }
}

/// The platform whose installer `cuno self uninstall` undoes on `host`.
/// Off Windows that is `install.sh`'s way, a line in the shell's start-up
/// files and a running executable that can be removed, which holds on any
/// Unix.
fn uninstall_platform(host: HostOs) -> Platform {
    match host {
        HostOs::Windows => Platform::Windows,
        HostOs::Linux | HostOs::Other(_) => Platform::Linux,
    }
}

/// `cuno self update`. How cuno was installed is decided first, so that a
/// cuno cargo installed is pointed to cargo even with no curl at hand.
pub fn update(
    exe: &Result<PathBuf, String>,
    env: &Env,
    host: HostOs,
    temp: &Path,
    shell: &mut Shell,
) -> Result<i32, Box<dyn CunoError>> {
    let exe = exe.clone().map_err(|e| boxed(SelfError::Exe(e)))?;
    let method = method_of(&exe, env)?;
    let platform = release_platform(host)?;
    update::refuse(method, &exe, platform).map_err(boxed)?;
    let fetch_host = crate::deps::fetch_host(host);
    let curl = Curl::find(env, fetch_host).map_err(|e| boxed(SelfError::from(e)))?;
    let tar = cuno_fetch::system_tar(env, fetch_host).map_err(|e| boxed(SelfError::from(e)))?;
    updated(&exe, platform, &curl, current(), temp, &tar, shell)
}

fn boxed(e: SelfError) -> Box<dyn CunoError> {
    Box::new(e)
}

/// The update of an installed cuno at `exe`, running `current`, from what
/// `fetch` serves: what an earlier update left aside is removed, then the
/// latest release is installed if it is newer, and the outcome printed.
fn updated(
    exe: &Path,
    platform: Platform,
    fetch: &dyn Fetch,
    current: Version,
    temp: &Path,
    tar: &Path,
    shell: &mut Shell,
) -> Result<i32, Box<dyn CunoError>> {
    update::remove_renamed(exe);
    match update::check(
        Method::Installer,
        exe,
        platform,
        current,
        fetch,
        release::RELEASES,
    )
    .map_err(boxed)?
    {
        Check::Unchanged { latest } if latest == current => {
            shell.status("Unchanged", format!("cuno {current} is the latest release"));
        }
        Check::Unchanged { latest } => {
            shell.status(
                "Unchanged",
                format!("cuno {current} is newer than the latest release, {latest}"),
            );
        }
        Check::Newer { latest } => {
            shell.status("Downloading", format!("cuno {latest}"));
            update::install(exe, latest, platform, fetch, release::RELEASES, temp, tar)
                .map_err(boxed)?;
            shell.status("Updated", format!("cuno {current} -> {latest}"));
        }
    }
    Ok(0)
}

/// `cuno self uninstall`. The cuno home is checked to be cuno's own before
/// anything is asked, and nothing is removed until the answer is yes (or
/// `-y` was given).
pub fn uninstall(
    exe: &Result<PathBuf, String>,
    env: &Env,
    host: HostOs,
    yes: bool,
    input: Input<'_>,
    shell: &mut Shell,
) -> Result<i32, Box<dyn CunoError>> {
    let platform = uninstall_platform(host);
    let remove_rest = |home: &Path| uninstall::remove_after_exit(home, std::process::id(), env);
    let path = user_path(platform, env);
    uninstall_with(
        exe,
        env,
        platform,
        yes,
        input,
        path.as_ref(),
        &remove_rest,
        shell,
    )
}

/// What put cuno on `PATH` on `platform`: the registry's entry on Windows,
/// `install.sh`'s line in the start-up files under `HOME` on Linux.
fn user_path(platform: Platform, env: &Env) -> Box<dyn UserPath> {
    match platform {
        Platform::Windows => Box::new(RegistryPath { env: env.clone() }),
        Platform::Linux => Box::new(ProfileLines::from_env(env)),
    }
}

/// [`uninstall()`] with what put cuno on `PATH`, and what removes the rest
/// of the home once cuno has exited, given: tests touch neither the
/// registry, the user's start-up files nor a real process.
#[allow(clippy::too_many_arguments)]
fn uninstall_with(
    exe: &Result<PathBuf, String>,
    env: &Env,
    platform: Platform,
    yes: bool,
    input: Input<'_>,
    path: &dyn UserPath,
    remove_rest: &dyn Fn(&Path) -> Result<(), SelfError>,
    shell: &mut Shell,
) -> Result<i32, Box<dyn CunoError>> {
    let exe = exe.clone().map_err(|e| boxed(SelfError::Exe(e)))?;
    let home = cuno_core::cuno_home(env).map_err(|e| Box::new(e) as Box<dyn CunoError>)?;
    let method = method_of(&exe, env)?;
    if !home.exists() {
        shell.warning(format!(
            "nothing to remove: {} does not exist",
            home.display()
        ));
        return Ok(0);
    }
    uninstall::guard(&home, env).map_err(boxed)?;
    if !yes {
        if !input.is_terminal {
            return Err(boxed(SelfError::NoAnswer));
        }
        // The paths come from `CUNO_HOME` and the executable's place: each
        // line is written escaped, cuno's own line breaks between them, so
        // the question cannot read otherwise than it is.
        let mut lines = vec!["This removes:".to_owned(), format!("  {}", home.display())];
        if method == Method::Installer {
            lines.extend(path.planned(&home).iter().map(|item| format!("  {item}")));
        }
        for line in lines {
            shell.text(&line);
            shell.raw(b"\n");
        }
        shell.text("Continue? [y/N] ");
        let mut answer = String::new();
        // An unreadable answer is no answer: nothing is removed.
        let _ = input.stdin.read_line(&mut answer);
        let answer = answer.trim();
        if !(answer.eq_ignore_ascii_case("y") || answer.eq_ignore_ascii_case("yes")) {
            return Ok(0);
        }
    }
    let report =
        uninstall::uninstall(&home, &exe, method, platform, path, env.case()).map_err(boxed)?;
    for item in &report.removed {
        shell.status("Removed", item);
    }
    if report.exe_left {
        remove_rest(&home).map_err(boxed)?;
    }
    shell.status("Removed", home.display());
    match method {
        Method::Installer => {}
        Method::Cargo => shell.help(
            "cuno itself was installed by cargo install; run cargo uninstall cuno to remove it",
        ),
        Method::Other => shell.help(format!(
            "cuno itself is at {}; remove it yourself",
            exe.display()
        )),
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cuno_core::NameCase;

    fn env(pairs: &[(&str, &str)]) -> Env {
        Env::from_pairs(
            pairs.iter().map(|(k, v)| ((*k).into(), (*v).into())),
            NameCase::Insensitive,
        )
    }

    /// The cuno home and the cargo home come from the environment cuno was
    /// given, `CUNO_HOME` and `CARGO_HOME` included.
    ///
    /// Mutation: ignore `CUNO_HOME` or `CARGO_HOME`; this test fails.
    // Drive letters and `\` separators are plain names off Windows.
    #[cfg(windows)]
    #[test]
    fn the_homes_come_from_the_environment() {
        let given = env(&[
            ("CUNO_HOME", r"D:\c"),
            ("CARGO_HOME", r"D:\r"),
            ("USERPROFILE", r"C:\u"),
        ]);
        let of = |exe: &str| method_of(Path::new(exe), &given).ok();
        assert_eq!(of(r"D:\c\bin\cuno.exe"), Some(Method::Installer));
        assert_eq!(of(r"D:\r\bin\cuno.exe"), Some(Method::Cargo));
        assert_eq!(of(r"C:\u\.cuno\bin\cuno.exe"), Some(Method::Other));
    }

    /// The test's shell, and what was written to it.
    #[derive(Clone, Default)]
    struct Captured(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);

    impl std::io::Write for Captured {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl Captured {
        fn text(&self) -> String {
            String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
        }
    }

    /// The platform the tests run on: its release archive is the one this
    /// machine's tar makes and reads.
    #[cfg(windows)]
    const HOST: Platform = Platform::Windows;
    #[cfg(not(windows))]
    const HOST: Platform = Platform::Linux;

    /// A release server whose latest is `latest`, serving the host's
    /// archive of an executable holding `b"new"`, and its SHA-256.
    struct Release {
        latest: &'static str,
        zip: Vec<u8>,
    }

    impl Fetch for Release {
        fn redirect(&self, _: &str) -> Result<Option<String>, cuno_fetch::FetchError> {
            Ok(Some(format!("{}/tag/v{}", release::RELEASES, self.latest)))
        }
        fn download(&self, url: &str, to: &Path) -> Result<(), cuno_fetch::FetchError> {
            let bytes = if url.ends_with(".sha256") {
                use sha2::{Digest, Sha256};
                let hex: String = Sha256::digest(&self.zip)
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect();
                format!("{hex}  x\n").into_bytes()
            } else {
                self.zip.clone()
            };
            std::fs::write(to, bytes).unwrap();
            Ok(())
        }
    }

    #[cfg(windows)]
    fn tar() -> PathBuf {
        cuno_fetch::system_tar(&Env::from_process(), cuno_fetch::Host::Windows).unwrap()
    }
    #[cfg(not(windows))]
    fn tar() -> PathBuf {
        PathBuf::from("tar")
    }

    fn release(latest: &'static str) -> Release {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(HOST.executable()), b"new").unwrap();
        // `-a` picks the format from the name, in Windows' tar and GNU tar.
        let zip = dir.path().join(match HOST {
            Platform::Windows => "out.zip",
            Platform::Linux => "out.tar.gz",
        });
        let status = std::process::Command::new(tar())
            .args(["-a", "-cf"])
            .arg(&zip)
            .arg("-C")
            .arg(dir.path())
            .arg(HOST.executable())
            .status()
            .unwrap();
        assert!(status.success());
        Release {
            latest,
            zip: std::fs::read(zip).unwrap(),
        }
    }

    /// Runs the update of an installed `cuno.exe` (`cuno` on Linux)
    /// holding `b"old"`, with a stale copy left aside beside it, running
    /// `current`: the result, what was printed, the executable's bytes, and
    /// whether the stale copy is gone.
    fn run(latest: &'static str, current: &str) -> (i32, String, Vec<u8>) {
        let home = tempfile::tempdir().unwrap();
        let exe = home.path().join(HOST.executable());
        let aside = update::renamed_aside(&exe);
        std::fs::write(&exe, b"old").unwrap();
        std::fs::write(&aside, b"stale").unwrap();
        let temp = tempfile::tempdir().unwrap();
        let out = Captured::default();
        let mut shell = Shell::new(Box::new(out.clone()), None, &env(&[]), false);
        let code = updated(
            &exe,
            HOST,
            &release(latest),
            Version::parse(current).unwrap(),
            temp.path(),
            &tar(),
            &mut shell,
        )
        .unwrap();
        let aside = std::fs::read(&aside).unwrap_or_default();
        assert_ne!(aside, b"stale", "the stale copy was not removed");
        (code, out.text(), std::fs::read(&exe).unwrap())
    }

    /// Up to date, newer than the latest, and older: each says so in the
    /// spec's words and exits 0, and only the older one is replaced; any
    /// earlier copy left aside is removed first.
    ///
    /// Mutation: reword a status line, invert the comparison, or skip
    /// removing the copy left aside; this test fails.
    #[test]
    fn each_outcome_is_said_as_the_spec_says() {
        assert_eq!(
            run("0.2.0", "0.2.0"),
            (
                0,
                "   Unchanged cuno 0.2.0 is the latest release\n".to_owned(),
                b"old".to_vec()
            )
        );
        assert_eq!(
            run("0.2.0", "0.3.0"),
            (
                0,
                "   Unchanged cuno 0.3.0 is newer than the latest release, 0.2.0\n".to_owned(),
                b"old".to_vec()
            )
        );
        assert_eq!(
            run("0.2.0", "0.1.0"),
            (
                0,
                " Downloading cuno 0.2.0\n     Updated cuno 0.1.0 -> 0.2.0\n".to_owned(),
                b"new".to_vec()
            )
        );
        // A release candidate is shown with its `-rc.n`, and goes on to its
        // final release (`commands.md`, "`cuno self update`").
        assert_eq!(
            run("0.2.0", "0.3.0-rc.1"),
            (
                0,
                "   Unchanged cuno 0.3.0-rc.1 is newer than the latest release, 0.2.0\n".to_owned(),
                b"old".to_vec()
            )
        );
        assert_eq!(
            run("0.2.0", "0.2.0-rc.2"),
            (
                0,
                " Downloading cuno 0.2.0\n     Updated cuno 0.2.0-rc.2 -> 0.2.0\n".to_owned(),
                b"new".to_vec()
            )
        );
    }

    /// The version compared is cuno's own.
    ///
    /// Mutation: compare any other version; this test fails.
    #[test]
    fn the_running_version_is_cunos_own() {
        assert_eq!(current().to_string(), env!("CARGO_PKG_VERSION"));
    }

    /// No path for the running executable is an error, not a guess.
    ///
    /// Mutation: fall back to some path; this test fails.
    #[test]
    fn no_executable_path_is_an_error() {
        let out = Captured::default();
        let mut shell = Shell::new(Box::new(out.clone()), None, &env(&[]), false);
        let temp = tempfile::tempdir().unwrap();
        let error = update(
            &Err("denied".to_owned()),
            &env(&[]),
            HostOs::Windows,
            temp.path(),
            &mut shell,
        )
        .unwrap_err();
        assert_eq!(
            error.to_string(),
            "cannot find where cuno itself is: denied"
        );
    }

    /// The case the environment compares names with is the case paths are
    /// compared with.
    ///
    /// Mutation: pass another `NameCase`; this test fails.
    // Windows compares names without case; Linux does not.
    #[cfg(windows)]
    #[test]
    fn paths_are_compared_as_the_host_compares_names() {
        let given = env(&[("CUNO_HOME", r"D:\c")]);
        assert_eq!(
            method_of(Path::new(r"d:\C\BIN\cuno.exe"), &given).ok(),
            Some(Method::Installer)
        );
    }

    /// A `PATH` that says it held the entry, and records the ask.
    #[derive(Default)]
    struct FakePath(std::cell::RefCell<Vec<PathBuf>>);

    impl UserPath for FakePath {
        fn planned(&self, _: &Path) -> Vec<String> {
            vec!["the entry".to_owned()]
        }
        fn remove(&self, home: &Path) -> Result<Vec<String>, SelfError> {
            self.0.borrow_mut().push(home.to_owned());
            Ok(vec!["the entry".to_owned()])
        }
    }

    /// A cuno home holding `config.toml`, with a cuno placed by hand
    /// outside it, so nothing is left running and no `PATH` is edited.
    struct Setup {
        dir: tempfile::TempDir,
        env: Env,
        exe: PathBuf,
    }

    impl Setup {
        fn new() -> Setup {
            let dir = tempfile::tempdir().unwrap();
            let home = dir.path().join("home");
            std::fs::create_dir_all(&home).unwrap();
            std::fs::write(home.join("config.toml"), "").unwrap();
            let user = dir.path().join("user");
            let env = Env::from_pairs(
                [
                    ("CUNO_HOME".into(), home.into_os_string()),
                    ("USERPROFILE".into(), user.into_os_string()),
                    (
                        "CARGO_HOME".into(),
                        dir.path().join("cargo").into_os_string(),
                    ),
                ],
                NameCase::Insensitive,
            );
            let exe = dir.path().join(r"tools\cuno.exe");
            Setup { dir, env, exe }
        }

        fn home(&self) -> PathBuf {
            self.dir.path().join("home")
        }

        /// Runs the uninstall with `answer` on a standard input that is a
        /// terminal or not: the result's exit code, and what was printed.
        fn run(&self, yes: bool, answer: &str, terminal: bool) -> (i32, String) {
            let out = Captured::default();
            let mut shell = Shell::new(Box::new(out.clone()), None, &self.env, false);
            let mut stdin = std::io::Cursor::new(answer.as_bytes().to_vec());
            let input = Input {
                stdin: &mut stdin,
                is_terminal: terminal,
            };
            let code = match uninstall_with(
                &Ok(self.exe.clone()),
                &self.env,
                HOST,
                yes,
                input,
                &FakePath::default(),
                &|_: &Path| -> Result<(), SelfError> { panic!("nothing is left running here") },
                &mut shell,
            ) {
                Ok(code) => code,
                Err(e) => {
                    shell.error(&e);
                    if let Some(help) = e.help() {
                        shell.help(help);
                    }
                    e.exit_class().code()
                }
            };
            (code, out.text())
        }
    }

    /// The question shows the home it would remove with its value escaped,
    /// so a `CUNO_HOME` holding a bidirectional override cannot make it read
    /// as another path (`docs/en/specs/commands.md`, "Format").
    ///
    /// Mutation: write the question with `raw`; this test fails.
    #[test]
    fn the_question_shows_the_home_escaped() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("ho\u{202e}me");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(home.join("config.toml"), "").unwrap();
        let env = Env::from_pairs(
            [
                ("CUNO_HOME".into(), home.clone().into_os_string()),
                (
                    "USERPROFILE".into(),
                    dir.path().join("user").into_os_string(),
                ),
                (
                    "CARGO_HOME".into(),
                    dir.path().join("cargo").into_os_string(),
                ),
            ],
            NameCase::Insensitive,
        );
        let s = Setup {
            exe: dir.path().join(r"tools\cuno.exe"),
            dir,
            env,
        };
        let (code, out) = s.run(false, "n\n", true);
        assert_eq!(code, 0, "{out}");
        assert!(out.contains("ho\\u{202e}me"), "{out}");
        assert!(!out.contains('\u{202e}'), "{out:?}");
        assert!(home.exists());
    }

    /// Without `-y`, nothing is removed until the answer is yes; with no
    /// terminal to answer it is a usage error, asked of nobody.
    ///
    /// Mutation: take end of input or `n` as yes, remove before asking, or
    /// wait on a standard input that is not a terminal; this test fails.
    #[test]
    fn nothing_is_removed_without_a_yes() {
        let s = Setup::new();
        let (code, out) = s.run(false, "", false);
        assert_eq!(code, 2, "{out}");
        assert_eq!(
            out,
            "error: cuno self uninstall asks before deleting, and standard input is not a terminal\nhelp: pass -y to remove without asking\n"
        );
        assert!(s.home().exists());

        for answer in ["", "n\n", "no\n", "yess\n"] {
            let (code, out) = s.run(false, answer, true);
            assert_eq!(code, 0, "{answer:?}: {out}");
            assert_eq!(
                out,
                format!("This removes:\n  {}\nContinue? [y/N] ", s.home().display())
            );
            assert!(s.home().exists(), "{answer:?}");
        }

        let (code, out) = s.run(false, "YES\n", true);
        assert_eq!(code, 0, "{out}");
        assert!(!s.home().exists());
        assert!(
            out.ends_with(&format!(
                "     Removed {}\nhelp: cuno itself is at {}; remove it yourself\n",
                s.home().display(),
                s.exe.display()
            )),
            "{out}"
        );
    }

    /// A cuno cargo installed loses its home and is pointed to cargo for
    /// the rest; no `PATH` is edited for it.
    ///
    /// Mutation: give it the installer's treatment, or drop the help; this
    /// test fails.
    #[test]
    fn a_cargo_installed_cuno_is_pointed_to_cargo_uninstall() {
        let s = Setup::new();
        let cargo = Setup {
            exe: s.dir.path().join("cargo").join("bin").join("cuno.exe"),
            ..s
        };
        let (code, out) = cargo.run(true, "", false);
        assert_eq!(code, 0, "{out}");
        let help = "help: cuno itself was installed by cargo install; run cargo uninstall cuno to remove it";
        assert_eq!(
            out,
            format!("     Removed {}\n{help}\n", cargo.home().display())
        );
        assert!(!cargo.home().exists());
    }

    /// `-y` removes without asking.
    ///
    /// Mutation: ask even with `-y`; this test fails.
    #[test]
    fn yes_removes_without_asking() {
        let s = Setup::new();
        let (code, out) = s.run(true, "", false);
        assert_eq!(code, 0, "{out}");
        assert!(!out.contains("Continue?"), "{out}");
        assert!(!s.home().exists());
    }

    /// A cuno home that is the user's own home is refused before anything
    /// is asked or removed; no home at all is a warning.
    ///
    /// Mutation: skip the guard, or ask before it; this test fails.
    #[test]
    fn a_home_not_cunos_own_is_refused_and_a_missing_one_warned_of() {
        let s = Setup::new();
        let user = s.dir.path().join("user");
        std::fs::create_dir_all(&user).unwrap();
        let env = s.env.with("CUNO_HOME", user.clone().into_os_string());
        let refused = Setup {
            env,
            ..Setup::new()
        };
        let (code, out) = refused.run(false, "y\n", true);
        assert_eq!(code, 3, "{out}");
        assert!(out.starts_with("error: refusing to remove "), "{out}");
        assert!(!out.contains("Continue?"), "{out}");

        std::fs::remove_dir_all(s.home()).unwrap();
        let (code, out) = s.run(true, "", false);
        assert_eq!(code, 0);
        assert_eq!(
            out,
            format!(
                "warning: nothing to remove: {} does not exist\n",
                s.home().display()
            )
        );
    }

    /// A `PATH` in the registry's words, answering `present`, recording
    /// the homes it was asked to undo for.
    struct AnsweringPath {
        present: bool,
        asked: std::cell::RefCell<Vec<PathBuf>>,
    }

    impl UserPath for AnsweringPath {
        fn planned(&self, home: &Path) -> Vec<String> {
            vec![format!("{} from PATH", home.join("bin").display())]
        }
        fn remove(&self, home: &Path) -> Result<Vec<String>, SelfError> {
            self.asked.borrow_mut().push(home.to_owned());
            Ok(if self.present {
                self.planned(home)
            } else {
                Vec::new()
            })
        }
    }

    /// Uninstalls the installer's cuno, at `<home>\bin\cuno.exe`, answering
    /// `answer`, with a `PATH` that holds the entry or not and a remover of
    /// the rest that fails or not: the exit code, what was printed, and the
    /// home the remover was given.
    fn run_installer(
        answer: &str,
        present: bool,
        rest_fails: bool,
    ) -> (i32, String, Vec<PathBuf>, Setup) {
        let s = Setup::new();
        let bin = s.home().join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(bin.join("cuno.exe"), "").unwrap();
        let installed = Setup {
            exe: bin.join("cuno.exe"),
            ..s
        };
        let out = Captured::default();
        let mut shell = Shell::new(Box::new(out.clone()), None, &installed.env, false);
        let mut stdin = std::io::Cursor::new(answer.as_bytes().to_vec());
        let input = Input {
            stdin: &mut stdin,
            is_terminal: true,
        };
        let path = AnsweringPath {
            present,
            asked: std::cell::RefCell::new(Vec::new()),
        };
        let given = std::cell::RefCell::new(Vec::new());
        let remove_rest = |home: &Path| {
            given.borrow_mut().push(home.to_owned());
            if rest_fails {
                return Err(SelfError::Helper {
                    reason: "gone".into(),
                });
            }
            Ok(())
        };
        let code = match uninstall_with(
            &Ok(installed.exe.clone()),
            &installed.env,
            Platform::Windows,
            false,
            input,
            &path,
            &remove_rest,
            &mut shell,
        ) {
            Ok(code) => code,
            Err(e) => {
                shell.error(&e);
                e.exit_class().code()
            }
        };
        assert_eq!(*path.asked.borrow(), [installed.home()]);
        (code, out.text(), given.into_inner(), installed)
    }

    /// The installer's cuno: the question names the `PATH` entry too, `y`
    /// is a yes, the entry's removal is said, and the rest of the home is
    /// handed to the remover that runs once cuno exits.
    ///
    /// Mutation: leave the `PATH` line out of the question, take only `yes`
    /// as a yes, say the `PATH` line whatever was removed, or never start
    /// the remover; this test fails.
    #[test]
    fn the_installers_cuno_names_its_path_entry_and_leaves_the_rest_to_go() {
        let (code, out, given, s) = run_installer("y\n", true, false);
        let home = s.home();
        let bin = home.join("bin");
        assert_eq!(code, 0, "{out}");
        assert_eq!(
            out,
            format!(
                "This removes:\n  {}\n  {} from PATH\nContinue? [y/N]      Removed {} from PATH\n     Removed {}\n",
                home.display(),
                bin.display(),
                bin.display(),
                home.display()
            )
        );
        assert_eq!(given, std::slice::from_ref(&home));
        assert_eq!(std::fs::read_dir(&home).unwrap().count(), 1);

        let (code, out, _, s) = run_installer("y\n", false, false);
        assert_eq!(code, 0, "{out}");
        assert!(!out.contains("from PATH\n     Removed"), "{out}");
        assert!(
            out.ends_with(&format!("     Removed {}\n", s.home().display())),
            "{out}"
        );
    }

    /// A remover that cannot start is an error, not a success.
    ///
    /// Mutation: ignore the remover's failure; this test fails.
    #[test]
    fn a_remover_that_cannot_start_is_an_error() {
        let (code, out, _, _) = run_installer("y\n", true, true);
        assert_eq!(code, 3, "{out}");
        assert!(
            out.contains("error: cannot start the process that removes cuno.exe: gone"),
            "{out}"
        );
    }

    /// The installer's cuno on Linux: the question and the report name each
    /// start-up file the installer's line comes out of, in the spec's
    /// words; the whole home goes, the running `cuno` with it; and no
    /// remover is started.
    ///
    /// Mutation: leave the files out of the question or the report, or
    /// start the remover on Linux; this test fails.
    #[test]
    fn the_installers_cuno_on_linux_names_the_line_it_removes() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let user = dir.path().join("user");
        std::fs::create_dir_all(home.join("bin")).unwrap();
        std::fs::create_dir_all(&user).unwrap();
        let exe = home.join("bin").join("cuno");
        std::fs::write(&exe, "").unwrap();
        let line = format!(". \"{}/env\"", home.display());
        let bashrc = user.join(".bashrc");
        std::fs::write(&bashrc, format!("alias x=y\n{line}\n")).unwrap();
        let env = Env::from_pairs(
            [
                ("CUNO_HOME".into(), home.clone().into_os_string()),
                ("HOME".into(), user.clone().into_os_string()),
                (
                    "CARGO_HOME".into(),
                    dir.path().join("cargo").into_os_string(),
                ),
            ],
            NameCase::Sensitive,
        );
        let out = Captured::default();
        let mut shell = Shell::new(Box::new(out.clone()), None, &env, false);
        let mut stdin = std::io::Cursor::new(b"y\n".to_vec());
        let input = Input {
            stdin: &mut stdin,
            is_terminal: true,
        };
        let code = uninstall_with(
            &Ok(exe),
            &env,
            Platform::Linux,
            false,
            input,
            &ProfileLines::from_env(&env),
            &|_: &Path| -> Result<(), SelfError> { panic!("Linux starts no remover") },
            &mut shell,
        )
        .unwrap();
        let said = format!(
            "the line that reads {}/env from {}",
            home.display(),
            bashrc.display()
        );
        assert_eq!(code, 0);
        assert_eq!(
            out.text(),
            format!(
                "This removes:\n  {}\n  {said}\nContinue? [y/N]      Removed {said}\n     Removed {}\n",
                home.display(),
                home.display()
            )
        );
        assert!(!home.exists());
        assert_eq!(
            std::fs::read_to_string(&bashrc).unwrap(),
            "alias x=y
"
        );
    }

    /// Windows and Linux each take their own release and installer; a host
    /// with no release of cuno's is refused an update, and uninstalls as
    /// Linux does, `install.sh`'s way being any Unix's.
    ///
    /// Mutation: swap the two platforms, or give another host Linux's
    /// release; this test fails.
    #[test]
    fn each_host_has_its_platform() {
        assert_eq!(
            release_platform(HostOs::Windows).ok(),
            Some(Platform::Windows)
        );
        assert_eq!(release_platform(HostOs::Linux).ok(), Some(Platform::Linux));
        let refused = release_platform(HostOs::Other("macos")).unwrap_err();
        assert_eq!(refused.to_string(), "cuno cannot build on macos yet");
        assert_eq!(uninstall_platform(HostOs::Windows), Platform::Windows);
        assert_eq!(uninstall_platform(HostOs::Linux), Platform::Linux);
        assert_eq!(uninstall_platform(HostOs::Other("macos")), Platform::Linux);
    }

    /// Linux undoes `install.sh`'s line in the start-up files under `HOME`,
    /// and Windows the registry's `PATH` entry.
    ///
    /// Mutation: swap the two, or read the start-up files from elsewhere
    /// than `HOME`; this test fails.
    #[test]
    fn each_platform_undoes_its_own_installer() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let profile = dir.path().join(".profile");
        let line = format!(". \"{}/env\"", home.display());
        std::fs::write(&profile, format!("{line}\n")).unwrap();
        let env = Env::from_pairs(
            [("HOME".into(), dir.path().as_os_str().to_owned())],
            NameCase::Sensitive,
        );
        assert_eq!(
            user_path(Platform::Linux, &env).planned(&home),
            [format!(
                "the line that reads {}/env from {}",
                home.display(),
                profile.display()
            )]
        );
        assert_eq!(
            user_path(Platform::Windows, &env).planned(&home),
            [format!("{} from PATH", home.join("bin").display())]
        );
    }
}
