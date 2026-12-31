//! `cuno self uninstall`: removing the cuno home and, for a cuno its
//! installer placed, what put it on `PATH` (the registry's entry on
//! Windows, `install.sh`'s line on Linux) and the running executable
//! (`docs/en/specs/commands.md`, "`cuno self uninstall`").

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use cuno_core::{Env, HostOs, NameCase, paths};

use crate::SelfError;
use crate::install::Method;

/// What cuno's installer set up to put `<cuno home>/bin` on the user's
/// `PATH` (the registry's entry, the start-up files' line), as far as
/// uninstalling undoes it. The binary uses [`RegistryPath`] on Windows and
/// [`ProfileLines`] on Linux; tests touch neither the registry nor the
/// user's own files.
pub trait PathSetup {
    /// What [`PathSetup::remove`] would take out for `cuno_home`, one item
    /// each, for the question asked before anything is removed.
    fn planned(&self, cuno_home: &Path) -> Vec<String>;

    /// Takes out what put `cuno_home`'s `bin` on `PATH`; what was taken
    /// out, one item each, in the words of [`PathSetup::planned`].
    fn remove(&self, cuno_home: &Path) -> Result<Vec<String>, SelfError>;
}

/// How PowerShell compares `PATH` entries, as `install.ps1` does:
/// environment variables expanded, surrounding quotes and spaces removed,
/// `/`, `.` and `..` resolved, no trailing separator. `Remove-PathEntry`
/// returns the value without the entries naming `$dir`, or `$null` when
/// there is none.
const PATH_FUNCTIONS: &str = r#"
function Get-NormalDir([string]$dir) {
    $d = [Environment]::ExpandEnvironmentVariables($dir).Trim().Trim('"').Trim()
    if ($d -eq '') { return $null }
    try { $d = [IO.Path]::GetFullPath($d) } catch { return $null }
    return $d.TrimEnd('\')
}
function Remove-PathEntry([string]$path, [string]$dir) {
    $want = Get-NormalDir $dir
    $entries = @($path -split ';' | Where-Object { $_ -ne '' })
    $kept = @($entries | Where-Object { (Get-NormalDir $_) -ine $want })
    if ($kept.Count -eq $entries.Count) { return $null }
    return ($kept -join ';')
}
"#;

/// Reads and writes `Path` under `HKCU\Environment`, keeping the value's
/// type, then notifies running programs of the change.
const PATH_MAIN: &str = r#"
$ErrorActionPreference = 'Stop'
$key = Get-Item -LiteralPath 'HKCU:\Environment'
if (-not ($key.GetValueNames() -contains 'Path')) { 'kept'; exit 0 }
$kind = $key.GetValueKind('Path').ToString()
$path = [string]$key.GetValue('Path', '', 'DoNotExpandEnvironmentNames')
$value = Remove-PathEntry $path $env:CUNO_UNINSTALL_DIR
if ($null -eq $value) { 'kept'; exit 0 }
Set-ItemProperty -LiteralPath 'HKCU:\Environment' -Name Path -Value $value -Type $kind
Add-Type -Namespace Cuno -Name Native -MemberDefinition @'
[DllImport("user32.dll", SetLastError = true, CharSet = CharSet.Unicode)]
public static extern IntPtr SendMessageTimeout(IntPtr hWnd, uint Msg, UIntPtr wParam,
    string lParam, uint fuFlags, uint uTimeout, out UIntPtr lpdwResult);
'@
$result = [UIntPtr]::Zero
[Cuno.Native]::SendMessageTimeout([IntPtr]0xffff, 0x1a, [UIntPtr]::Zero, 'Environment', 2, 5000, [ref]$result) | Out-Null
'removed'
"#;

/// Windows PowerShell, by its location under `SystemRoot`.
pub fn powershell(env: &Env) -> PathBuf {
    let root = env
        .set_value("SystemRoot")
        .map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
    root.join(r"System32\WindowsPowerShell\v1.0\powershell.exe")
}

/// Runs `script` in PowerShell with `env` and `vars` added: directories are
/// passed in variables rather than spliced into the script, so no quoting
/// can go wrong. Its stdout, trimmed.
fn run_powershell(env: &Env, script: &str, vars: &[(&str, &Path)]) -> Result<String, String> {
    let output = Command::new(powershell(env))
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .env_clear()
        .envs(env.vars())
        .envs(vars.iter().map(|(k, v)| (*k, v.as_os_str())))
        .stdin(Stdio::null())
        .output()
        .map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_owned());
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// The user's `PATH` in the registry, edited through PowerShell as the
/// installer edits it.
pub struct RegistryPath {
    /// The environment PowerShell runs with.
    pub env: Env,
}

/// `<cuno home>\bin from PATH`, as the prompt and the report show it.
fn path_entry(cuno_home: &Path) -> String {
    format!("{} from PATH", cuno_home.join("bin").display())
}

impl PathSetup for RegistryPath {
    /// The entry, whether or not the registry holds it: the registry is
    /// not read before the user answers.
    fn planned(&self, cuno_home: &Path) -> Vec<String> {
        vec![path_entry(cuno_home)]
    }

    fn remove(&self, cuno_home: &Path) -> Result<Vec<String>, SelfError> {
        let script = format!("{PATH_FUNCTIONS}{PATH_MAIN}");
        let bin = cuno_home.join("bin");
        let answer = run_powershell(&self.env, &script, &[("CUNO_UNINSTALL_DIR", &bin)])
            .map_err(|reason| SelfError::PathEdit { reason })?;
        Ok(if answer.lines().last() == Some("removed") {
            vec![path_entry(cuno_home)]
        } else {
            Vec::new()
        })
    }
}

/// The shell start-up files in the user's home that `install.sh` adds its
/// line to (`docs/en/specs/distribution.md`, "The shell one-liner
/// (Linux and macOS)").
pub const START_UP_FILES: [&str; 3] = [".profile", ".bashrc", ".zshenv"];

/// The lines `install.sh` added to the user's shell start-up files, each
/// reading `<cuno home>/env`.
pub struct ProfileLines {
    /// The user's home directory, `~`, where the start-up files are: `None`
    /// when `HOME` is not an absolute path, and then no file is looked at.
    /// Not the cuno home, which the trait's methods are given.
    pub user_home: Option<PathBuf>,
}

impl ProfileLines {
    /// The start-up files in the home `HOME` names in `env`.
    pub fn from_env(env: &Env) -> ProfileLines {
        let user_home = env
            .set_value("HOME")
            .map(PathBuf::from)
            .filter(|home| home.is_absolute());
        ProfileLines { user_home }
    }

    /// Each start-up file that exists.
    fn files(&self) -> Vec<PathBuf> {
        let Some(user) = &self.user_home else {
            return Vec::new();
        };
        START_UP_FILES
            .iter()
            .map(|name| user.join(name))
            .filter(|file| file.is_file())
            .collect()
    }
}

/// The line `install.sh` adds: `. "<cuno home>/env"`, exactly.
fn env_line(cuno_home: &Path) -> String {
    format!(". \"{}/env\"", cuno_home.display())
}

/// The line out of `file`, as the prompt and the report show it.
fn line_from(cuno_home: &Path, file: &Path) -> String {
    format!(
        "the line that reads {}/env from {}",
        cuno_home.display(),
        file.display()
    )
}

/// `content` without each line exactly equal to `line`, every other byte
/// kept; `None` when no line matches.
fn without_line(content: &[u8], line: &[u8]) -> Option<Vec<u8>> {
    let mut kept = Vec::with_capacity(content.len());
    let mut found = false;
    for piece in content.split_inclusive(|&b| b == b'\n') {
        if piece.strip_suffix(b"\n").unwrap_or(piece) == line {
            found = true;
        } else {
            kept.extend_from_slice(piece);
        }
    }
    found.then_some(kept)
}

impl PathSetup for ProfileLines {
    /// The files holding the line; one that cannot be read is left to
    /// [`PathSetup::remove`] to report.
    fn planned(&self, cuno_home: &Path) -> Vec<String> {
        let line = env_line(cuno_home);
        self.files()
            .into_iter()
            .filter(|file| {
                std::fs::read(file)
                    .is_ok_and(|content| without_line(&content, line.as_bytes()).is_some())
            })
            .map(|file| line_from(cuno_home, &file))
            .collect()
    }

    /// Every start-up file is read, and every one that holds the line is
    /// opened for writing, before any is changed: a file that cannot be
    /// read or written is an error that leaves every file as it was, rather
    /// than one file changed and the next refused.
    fn remove(&self, cuno_home: &Path) -> Result<Vec<String>, SelfError> {
        let line = env_line(cuno_home);
        let io = |file: &Path, e: std::io::Error| SelfError::Io {
            path: file.to_owned(),
            reason: e.to_string(),
        };
        let mut changes = Vec::new();
        for file in self.files() {
            let content = std::fs::read(&file).map_err(|e| io(&file, e))?;
            if let Some(kept) = without_line(&content, line.as_bytes()) {
                changes.push((file, kept));
            }
        }
        for (file, _) in &changes {
            // Opened without truncating: this only checks whether it may
            // be written.
            std::fs::OpenOptions::new()
                .write(true)
                .open(file)
                .map_err(|e| io(file, e))?;
        }
        let mut removed = Vec::new();
        for (file, kept) in changes {
            std::fs::write(&file, kept).map_err(|e| io(&file, e))?;
            removed.push(line_from(cuno_home, &file));
        }
        Ok(removed)
    }
}

/// `path` without a `\?\` prefix: `\?\C:\x` as `C:\x`, `\?\UNC\s\x` as
/// `\s\x`, so the two spellings of a place compare alike.
fn plain(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    if let Some(rest) = text.strip_prefix(r"\?\UNC\") {
        PathBuf::from(format!(r"\{rest}"))
    } else if let Some(rest) = text.strip_prefix(r"\?\") {
        PathBuf::from(rest)
    } else {
        path.to_owned()
    }
}

/// Refuses a cuno home that is not a directory of cuno's own: the root of a
/// drive or a share, the user's home directory, or one holding it, however
/// spelled, as `case` says this host's file systems compare names. A
/// mistaken `CUNO_HOME` would otherwise remove the user's files wholesale.
pub fn guard(home: &Path, env: &Env, case: NameCase) -> Result<(), SelfError> {
    let refuse = || SelfError::NotOwnHome {
        home: home.to_owned(),
    };
    let plain_home = plain(home);
    // A root has a prefix and a root and nothing under them, whether a
    // drive's (`C:\`) or a share's (`\server\share`).
    let named = paths::lexical(&plain_home)
        .components()
        .filter(|c| matches!(c, std::path::Component::Normal(_)))
        .count();
    if named == 0 {
        return Err(refuse());
    }
    for name in ["USERPROFILE", "HOME"] {
        if let Some(user) = env.set_value(name)
            && paths::within(&plain(Path::new(user)), &plain_home, case)
        {
            return Err(refuse());
        }
    }
    Ok(())
}

/// Whether `path` is a link: a symbolic link, or on Windows any reparse
/// point, junctions among them.
fn is_link(path: &Path) -> bool {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return false;
    };
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return true;
        }
    }
    meta.file_type().is_symlink()
}

/// Refuses a home, or a `bin` in it, that is a link: removing through it
/// would remove what it leads to, outside the home.
pub fn refuse_links(home: &Path) -> Result<(), SelfError> {
    for path in [home.to_owned(), home.join("bin")] {
        if is_link(&path) {
            return Err(SelfError::Link { path });
        }
    }
    Ok(())
}

/// What uninstalling did.
#[derive(Debug, PartialEq, Eq)]
pub struct Report {
    /// What came out of what put cuno on `PATH`, each item as the question
    /// and the report show it ([`PathSetup::remove`]).
    pub removed: Vec<String>,
    /// Whether the running executable is still to be removed, once cuno has
    /// exited, by [`remove_after_exit`].
    pub exe_left: bool,
}

/// Whether uninstalling a cuno installed by `method` on `host` undoes what
/// put the cuno home on `PATH` ([`PathSetup`]), and so names it in the
/// question (`docs/en/specs/commands.md`, "`cuno self uninstall`").
pub fn undoes_path(method: Method, host: HostOs) -> bool {
    match host {
        // The registry's entry is the installer's, and goes with its cuno.
        HostOs::Windows => method == Method::Installer,
        // `install.sh`'s line reads `<cuno home>/env`, which is gone with
        // the home whatever installed the cuno running, and a line left
        // reading nothing stops some shells at every start. Any other
        // system is taken as Linux is: `install.sh`'s way is any Unix's.
        HostOs::Linux | HostOs::Macos | HostOs::Other(_) => true,
    }
}

/// Removes the cuno `home`. What put it on `PATH` goes first when
/// [`undoes_path`] returns true. Then, for a cuno its installer placed at `exe`
/// on Windows, everything but `exe` itself, since a running executable
/// cannot be deleted there; otherwise the whole home, a Linux `exe` in it
/// included. Anything else that cannot be removed is an error naming it.
pub fn uninstall(
    home: &Path,
    exe: &Path,
    method: Method,
    host: HostOs,
    path: &dyn PathSetup,
    case: NameCase,
) -> Result<Report, SelfError> {
    refuse_links(home)?;
    if method != Method::Installer && paths::within(exe, home, case) {
        // cuno is running from inside the home it was asked to remove,
        // somewhere its installer does not put it.
        return Err(remove_error(exe, "cuno is running from it"));
    }
    let removed = if undoes_path(method, host) {
        path.remove(home)?
    } else {
        Vec::new()
    };
    let exe_left = match (method, host) {
        (Method::Installer, HostOs::Windows) => {
            remove_all_but(home, exe, case)?;
            true
        }
        // Linux unlinks a running executable, and any other system is
        // taken as Linux is.
        (Method::Installer, HostOs::Linux | HostOs::Macos | HostOs::Other(_))
        | (
            Method::Cargo | Method::Other,
            HostOs::Windows | HostOs::Linux | HostOs::Macos | HostOs::Other(_),
        ) => {
            remove(home)?;
            false
        }
    };
    Ok(Report { removed, exe_left })
}

/// Removes everything under `dir` but `keep` and the directories holding it.
fn remove_all_but(dir: &Path, keep: &Path, case: NameCase) -> Result<(), SelfError> {
    let entries = std::fs::read_dir(dir).map_err(|e| remove_error(dir, &e.to_string()))?;
    for entry in entries {
        let entry = entry.map_err(|e| remove_error(dir, &e.to_string()))?;
        let path = entry.path();
        if paths::same(&path, keep, case) {
            continue;
        }
        if paths::within(keep, &path, case) {
            remove_all_but(&path, keep, case)?;
        } else {
            remove(&path)?;
        }
    }
    Ok(())
}

/// Removes a file, or a directory and everything in it. A link is removed
/// itself, and what it leads to is left alone.
fn remove(path: &Path) -> Result<(), SelfError> {
    let result = if is_link(path) {
        // A directory link (a junction, a directory symlink) is removed as
        // an empty directory, which removes the link and not its target.
        std::fs::remove_dir(path).or_else(|_| std::fs::remove_file(path))
    } else if path.is_dir() {
        std::fs::remove_dir_all(path)
    } else {
        std::fs::remove_file(path)
    };
    result.map_err(|e| remove_error(path, &e.to_string()))
}

fn remove_error(path: &Path, reason: &str) -> SelfError {
    SelfError::Remove {
        path: path.to_owned(),
        reason: reason.to_owned(),
    }
}

/// Starts a PowerShell process of its own, with no window, that waits for
/// process `pid` (the running cuno) to exit and then removes `home` with
/// what is left in it, trying again for a few seconds while something still
/// holds a file.
pub fn remove_after_exit(home: &Path, pid: u32, env: &Env) -> Result<(), SelfError> {
    let script = format!(
        "Wait-Process -Id {pid} -ErrorAction SilentlyContinue; \
         for ($i = 0; $i -lt 20; $i++) {{ \
           Remove-Item -LiteralPath $env:CUNO_UNINSTALL_HOME -Recurse -Force -ErrorAction SilentlyContinue; \
           if (-not (Test-Path -LiteralPath $env:CUNO_UNINSTALL_HOME)) {{ break }}; \
           Start-Sleep -Milliseconds 500 \
         }}"
    );
    let mut command = Command::new(powershell(env));
    command
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-WindowStyle",
            "Hidden",
            "-Command",
            &script,
        ])
        .env_clear()
        .envs(env.vars())
        .env("CUNO_UNINSTALL_HOME", home)
        // Not cuno's own directory, which may be inside the home: a process
        // working in a directory keeps it from being removed.
        .current_dir(home.parent().unwrap_or(home))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP: no console window,
        // and a Ctrl-C in cuno's console does not reach it.
        command.creation_flags(0x0800_0000 | 0x0000_0200);
    }
    command.spawn().map(|_| ()).map_err(|e| SelfError::Helper {
        reason: e.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    /// What put cuno on `PATH`, recording each home it was asked to undo
    /// for; `present` is whether it held something.
    #[derive(Default)]
    struct FakePath {
        removed: RefCell<Vec<PathBuf>>,
        present: bool,
    }

    impl PathSetup for FakePath {
        fn planned(&self, _: &Path) -> Vec<String> {
            vec!["the entry".to_owned()]
        }
        fn remove(&self, home: &Path) -> Result<Vec<String>, SelfError> {
            self.removed.borrow_mut().push(home.to_owned());
            Ok(if self.present {
                vec!["the entry".to_owned()]
            } else {
                Vec::new()
            })
        }
    }

    /// A cuno home with settings, headers, a running `cuno.exe` and the copy
    /// an update left aside, beside a sibling that is not the home's.
    fn home() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let parent = tempfile::tempdir().unwrap();
        let home = parent.path().join(".cuno");
        let headers = home.join("include").join("0.2.0").join("cuno");
        std::fs::create_dir_all(&headers).unwrap();
        std::fs::create_dir_all(home.join("bin")).unwrap();
        std::fs::write(home.join("config.toml"), "").unwrap();
        std::fs::write(headers.join("test.h"), "").unwrap();
        let exe = home.join("bin").join("cuno.exe");
        std::fs::write(&exe, "").unwrap();
        std::fs::write(home.join("bin").join("cuno.exe.old"), "").unwrap();
        std::fs::create_dir(parent.path().join("sibling")).unwrap();
        (parent, home, exe)
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    /// For the installer's cuno on Windows: what put `<home>\bin` on `PATH`
    /// goes, and everything but the running `cuno.exe`, the copy left aside
    /// included; nothing beside the home is touched.
    ///
    /// Mutations:
    /// - keep `cuno.exe.old`
    /// - remove the running exe
    /// - skip `PATH`
    /// - remove the home's parent's entries
    ///
    /// Each makes this test fail.
    #[test]
    fn the_installers_cuno_leaves_only_itself() {
        let (parent, home, exe) = home();
        let path = FakePath {
            present: true,
            ..FakePath::default()
        };
        let report = uninstall(
            &home,
            &exe,
            Method::Installer,
            HostOs::Windows,
            &path,
            NameCase::Insensitive,
        )
        .unwrap();
        assert_eq!(
            report,
            Report {
                removed: vec!["the entry".to_owned()],
                exe_left: true
            }
        );
        assert_eq!(*path.removed.borrow(), std::slice::from_ref(&home));
        assert_eq!(names(&home), ["bin"]);
        assert_eq!(names(&home.join("bin")), ["cuno.exe"]);
        assert_eq!(names(parent.path()), [".cuno", "sibling"]);
    }

    /// For the installer's cuno on Linux: what put it on `PATH` goes first,
    /// then the whole home, the running `cuno` included, which Linux can
    /// unlink; nothing is left for a process to remove later, and nothing
    /// beside the home is touched.
    ///
    /// Mutation: keep the running executable on Linux as on Windows, report
    /// it left, or skip what put it on `PATH`; this test fails.
    #[test]
    fn the_installers_cuno_on_linux_goes_with_its_home() {
        let (parent, home, _) = home();
        let exe = home.join("bin").join("cuno");
        std::fs::write(&exe, "").unwrap();
        let path = FakePath {
            present: true,
            ..FakePath::default()
        };
        let report = uninstall(
            &home,
            &exe,
            Method::Installer,
            HostOs::Linux,
            &path,
            NameCase::Sensitive,
        )
        .unwrap();
        assert_eq!(
            report,
            Report {
                removed: vec!["the entry".to_owned()],
                exe_left: false
            }
        );
        assert_eq!(*path.removed.borrow(), std::slice::from_ref(&home));
        assert_eq!(names(parent.path()), ["sibling"]);
    }

    /// For cargo's cuno, or one elsewhere, on Windows: the whole home goes,
    /// and the registry's `PATH` is not touched; one running from inside the
    /// home is refused, on any system, with nothing undone.
    ///
    /// Mutation: edit `PATH` for them on Windows, keep part of the home, or
    /// undo `PATH` before refusing a cuno inside the home; this test fails.
    #[test]
    fn another_cuno_on_windows_removes_the_home_alone() {
        for method in [Method::Cargo, Method::Other] {
            let (parent, home, _) = home();
            let path = FakePath {
                present: true,
                ..FakePath::default()
            };
            let elsewhere = parent.path().join("sibling").join("cuno.exe");
            let report = uninstall(
                &home,
                &elsewhere,
                method,
                HostOs::Windows,
                &path,
                NameCase::Insensitive,
            )
            .unwrap();
            assert!(report.removed.is_empty() && !report.exe_left);
            assert!(path.removed.borrow().is_empty());
            assert_eq!(names(parent.path()), ["sibling"]);
        }
        for host in [HostOs::Windows, HostOs::Linux] {
            let (_parent, home, _) = home();
            let inside = home.join("tools").join("cuno.exe");
            let path = FakePath::default();
            let result = uninstall(
                &home,
                &inside,
                Method::Other,
                host,
                &path,
                NameCase::Insensitive,
            );
            assert!(
                matches!(result, Err(SelfError::Remove { .. })),
                "{result:?}"
            );
            assert!(home.join("config.toml").exists());
            assert!(path.removed.borrow().is_empty(), "{host:?}");
        }
    }

    /// On Linux, and any other system, `install.sh`'s line goes with the
    /// home whatever installed the cuno running: cargo's and one elsewhere
    /// undo it too, and report it (`commands.md`, "`cuno self
    /// uninstall`").
    ///
    /// Mutation: undo `PATH` only for the installer's cuno on Linux, or
    /// drop what was undone from the report; this test fails.
    #[test]
    fn on_linux_the_line_goes_whatever_installed_cuno() {
        for host in [HostOs::Linux, HostOs::Macos, HostOs::Other("freebsd")] {
            for method in [Method::Cargo, Method::Other] {
                let (parent, home, _) = home();
                let path = FakePath {
                    present: true,
                    ..FakePath::default()
                };
                let elsewhere = parent.path().join("sibling").join("cuno");
                let report =
                    uninstall(&home, &elsewhere, method, host, &path, NameCase::Sensitive).unwrap();
                assert_eq!(
                    report,
                    Report {
                        removed: vec!["the entry".to_owned()],
                        exe_left: false
                    },
                    "{host:?} {method:?}"
                );
                assert_eq!(*path.removed.borrow(), std::slice::from_ref(&home));
                assert_eq!(names(parent.path()), ["sibling"]);
                assert!(undoes_path(method, host));
            }
        }
        assert!(undoes_path(Method::Installer, HostOs::Windows));
        assert!(!undoes_path(Method::Cargo, HostOs::Windows));
        assert!(!undoes_path(Method::Other, HostOs::Windows));
    }

    /// A user's home with start-up files, the cuno home at `<user>/.cuno`,
    /// and the line `install.sh` adds for it. In each file's content,
    /// `HOME` stands for the cuno home and `LINE` for the line.
    fn user_with_profiles(files: &[(&str, &str)]) -> (tempfile::TempDir, PathBuf, String) {
        let user_home = tempfile::tempdir().unwrap();
        let cuno_home = user_home.path().join(".cuno");
        let line = format!(". \"{}/env\"", cuno_home.display());
        for (name, content) in files {
            let content = content
                .replace("HOME", &cuno_home.display().to_string())
                .replace("LINE", &line);
            std::fs::write(user_home.path().join(name), content).unwrap();
        }
        (user_home, cuno_home, line)
    }

    /// The line `install.sh` added to `file`, as the prompt and the
    /// report show it.
    fn said(cuno_home: &Path, file: &Path) -> String {
        format!(
            "the line that reads {}/env from {}",
            cuno_home.display(),
            file.display()
        )
    }

    /// Exactly the installer's line goes, from each of the three start-up
    /// files that has it; a line that only resembles it (commented,
    /// indented, another home, the path alone, trailing words) and every
    /// other byte stay, and a file that is not a start-up file, or a
    /// start-up file that does not exist, is left as it was. The question
    /// and the report name each file in the spec's words.
    ///
    /// Mutations:
    /// - leave the installer's line in place
    /// - remove any line that contains `<home>/env` rather than one equal to
    ///   the whole line
    /// - drop the bytes after a last line with no line break
    /// - drop a name from `START_UP_FILES`
    /// - create a missing start-up file
    ///
    /// Each makes this test fail.
    #[test]
    fn only_the_installers_line_goes_from_the_start_up_files() {
        let similar =
            "# . \"HOME/env\"\n  LINE\nLINE # cuno\n. \"/elsewhere/.cuno/env\"\nHOME/env\n";
        let profile = format!("export A=1\nLINE\n{similar}LINE\nlast line, no break");
        let (user_home, cuno_home, line) = user_with_profiles(&[
            (".profile", &profile),
            (".bashrc", "alias x=y\nLINE"),
            (".zshenv", "export Z=1\nLINE\n"),
            (".zshenv-not", "LINE\n"),
        ]);
        let cuno_home_text = cuno_home.display().to_string();
        let untouched = |text: &str| text.replace("HOME", &cuno_home_text).replace("LINE", &line);
        let lines = ProfileLines {
            user_home: Some(user_home.path().to_owned()),
        };
        let file = |name: &str| user_home.path().join(name);
        let all = vec![
            said(&cuno_home, &file(".profile")),
            said(&cuno_home, &file(".bashrc")),
            said(&cuno_home, &file(".zshenv")),
        ];
        assert_eq!(lines.planned(&cuno_home), all);
        assert_eq!(lines.remove(&cuno_home).unwrap(), all);
        let read = |name: &str| std::fs::read_to_string(file(name)).unwrap();
        assert_eq!(
            read(".profile"),
            untouched(&format!("export A=1\n{similar}last line, no break"))
        );
        assert_eq!(read(".bashrc"), "alias x=y\n");
        assert_eq!(read(".zshenv"), "export Z=1\n");
        assert_eq!(read(".zshenv-not"), untouched("LINE\n"));
        // Undone already: nothing is planned or removed again.
        assert!(lines.planned(&cuno_home).is_empty());
        assert!(lines.remove(&cuno_home).unwrap().is_empty());

        let (only_bashrc, cuno_home, _) = user_with_profiles(&[(".bashrc", "LINE\n")]);
        let lines = ProfileLines {
            user_home: Some(only_bashrc.path().to_owned()),
        };
        assert_eq!(lines.remove(&cuno_home).unwrap().len(), 1);
        assert!(!only_bashrc.path().join(".profile").exists());
        assert!(!only_bashrc.path().join(".zshenv").exists());
    }

    /// A start-up file that holds the line and cannot be written stops the
    /// uninstall before any file is changed: the one before it keeps its
    /// line too, and the cuno home is left whole.
    ///
    /// Mutation: write each file as it is read, so `.profile` is changed
    /// before `.bashrc` is refused, or skip a file that cannot be written;
    /// this test fails.
    #[test]
    fn a_start_up_file_that_cannot_be_written_changes_nothing() {
        let (user_home, cuno_home, line) =
            user_with_profiles(&[(".profile", "LINE\n"), (".bashrc", "LINE\n")]);
        std::fs::create_dir_all(cuno_home.join("bin")).unwrap();
        std::fs::write(cuno_home.join("config.toml"), "").unwrap();
        let bashrc = user_home.path().join(".bashrc");
        let mut permissions = std::fs::metadata(&bashrc).unwrap().permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(&bashrc, permissions.clone()).unwrap();
        // Someone for whom permissions do not count (root) can write it:
        // then there is nothing to show.
        if std::fs::OpenOptions::new()
            .write(true)
            .open(&bashrc)
            .is_ok()
        {
            return;
        }
        let lines = ProfileLines {
            user_home: Some(user_home.path().to_owned()),
        };
        let result = uninstall(
            &cuno_home,
            &cuno_home.join("bin").join("cuno"),
            Method::Installer,
            HostOs::Linux,
            &lines,
            NameCase::Sensitive,
        );
        assert!(
            matches!(&result, Err(SelfError::Io { path, .. }) if *path == bashrc),
            "{result:?}"
        );
        let profile = std::fs::read_to_string(user_home.path().join(".profile")).unwrap();
        assert_eq!(profile, format!("{line}\n"));
        assert!(cuno_home.join("config.toml").exists());
        // Writable again, so the temporary directory can be removed.
        #[allow(clippy::permissions_set_readonly_false)]
        permissions.set_readonly(false);
        std::fs::set_permissions(&bashrc, permissions).unwrap();
    }

    /// A start-up file that cannot be read is an error naming it, not a
    /// file passed over, and nothing is changed.
    ///
    /// Mutation: skip a start-up file that cannot be read; this test fails.
    // A file no one may read exists only off Windows.
    #[cfg(unix)]
    #[test]
    fn a_start_up_file_that_cannot_be_read_is_an_error() {
        use std::os::unix::fs::PermissionsExt;
        let (user_home, cuno_home, line) =
            user_with_profiles(&[(".profile", "LINE\n"), (".bashrc", "LINE\n")]);
        let profile = user_home.path().join(".profile");
        std::fs::set_permissions(&profile, std::fs::Permissions::from_mode(0o000)).unwrap();
        if std::fs::read(&profile).is_ok() {
            // Run as root, whom permissions do not stop.
            return;
        }
        let lines = ProfileLines {
            user_home: Some(user_home.path().to_owned()),
        };
        let result = lines.remove(&cuno_home);
        assert!(
            matches!(&result, Err(SelfError::Io { path, .. }) if *path == profile),
            "{result:?}"
        );
        let bashrc = std::fs::read_to_string(user_home.path().join(".bashrc")).unwrap();
        assert_eq!(bashrc, format!("{line}\n"));
    }

    /// With no `HOME`, or a relative one, no start-up file is looked at.
    ///
    /// Mutation: take a relative `HOME`, which would name files under the
    /// directory cuno runs in; this test fails.
    #[test]
    fn a_relative_home_names_no_start_up_file() {
        let env = |pairs: &[(&str, &str)]| {
            Env::from_pairs(
                pairs.iter().map(|(k, v)| ((*k).into(), (*v).into())),
                NameCase::Sensitive,
            )
        };
        assert_eq!(ProfileLines::from_env(&env(&[])).user_home, None);
        assert_eq!(
            ProfileLines::from_env(&env(&[("HOME", "me")])).user_home,
            None
        );
        let user = tempfile::tempdir().unwrap();
        let absolute = user.path().to_str().unwrap();
        assert_eq!(
            ProfileLines::from_env(&env(&[("HOME", absolute)])).user_home,
            Some(user.path().to_owned())
        );
    }

    /// The registry's entry is named in the question and reported as
    /// `<home>\bin from PATH`, without reading the registry before the user
    /// answers.
    ///
    /// Mutation: name the home rather than its `bin`, or reword the line;
    /// this test fails.
    #[test]
    fn the_registry_entry_is_named_as_the_spec_names_it() {
        let home = Path::new("h").join(".cuno");
        let registry = RegistryPath {
            env: Env::from_pairs([], NameCase::Insensitive),
        };
        assert_eq!(
            registry.planned(&home),
            [format!("{} from PATH", home.join("bin").display())]
        );
    }

    /// On Linux: `/`, the user's `HOME` however spelled, and what holds it
    /// are refused; a home inside it is not.
    ///
    /// Mutation: drop the root check or the `HOME` check; this test fails.
    // Absolute paths here are `/`-rooted, which Windows reads as relative
    // to a drive.
    #[cfg(not(windows))]
    #[test]
    fn a_home_that_is_not_cunos_own_is_refused_on_linux() {
        let env = Env::from_pairs([("HOME".into(), "/home/me".into())], NameCase::Sensitive);
        for home in ["/", "/home/me", "/home", "/home/me/x/..", "/home/me/"] {
            assert!(
                matches!(
                    guard(Path::new(home), &env, env.case()),
                    Err(SelfError::NotOwnHome { .. })
                ),
                "{home}"
            );
        }
        assert_eq!(guard(Path::new("/home/me/.cuno"), &env, env.case()), Ok(()));
        assert_eq!(guard(Path::new("/opt/cuno"), &env, env.case()), Ok(()));
    }

    /// A home, or its `bin`, that is a symbolic link is refused, and a
    /// link inside the home is removed itself, what it leads to left as it
    /// was.
    ///
    /// Mutation: drop `refuse_links`, or remove a link's contents as a
    /// directory's; this test fails.
    // Symbolic links need no privilege only off Windows.
    #[cfg(unix)]
    #[test]
    fn a_symbolic_link_is_refused_or_removed_but_not_followed() {
        use std::os::unix::fs::symlink;
        let t = tempfile::tempdir().unwrap();
        let target = t.path().join("elsewhere");
        std::fs::create_dir_all(target.join("bin")).unwrap();
        std::fs::write(target.join("precious.txt"), "").unwrap();
        let home = t.path().join(".cuno");
        symlink(&target, &home).unwrap();
        let exe = home.join("bin").join("cuno");
        let result = uninstall(
            &home,
            &exe,
            Method::Installer,
            HostOs::Linux,
            &FakePath::default(),
            NameCase::Sensitive,
        );
        assert_eq!(result, Err(SelfError::Link { path: home.clone() }));
        assert!(target.join("precious.txt").exists());

        let (parent, home, _) = super::tests::home();
        let kept = parent.path().join("sibling").join("kept");
        std::fs::create_dir_all(&kept).unwrap();
        std::fs::write(kept.join("precious.txt"), "").unwrap();
        symlink(&kept, home.join("toolchains")).unwrap();
        uninstall(
            &home,
            &home.join("bin").join("cuno"),
            Method::Installer,
            HostOs::Linux,
            &FakePath::default(),
            NameCase::Sensitive,
        )
        .unwrap();
        assert!(!home.exists());
        assert!(kept.join("precious.txt").exists());
    }

    /// A home that is a drive's root, the user's home, or above it is
    /// refused; one inside the user's home is not.
    ///
    /// Mutation: drop any of the three checks; this test fails.
    // Drive roots exist only on Windows.
    #[cfg(windows)]
    #[test]
    fn a_home_that_is_not_cunos_own_is_refused() {
        let env = Env::from_pairs(
            [
                ("USERPROFILE".into(), r"C:\Users\me".into()),
                ("HOME".into(), r"D:\home\me".into()),
            ],
            NameCase::Insensitive,
        );
        for home in [
            r"C:\",
            r"C:\Users\me",
            r"c:\users",
            r"D:\home\me\..\me",
            r"D:\",
            // A root holding no user's home, refused as a root.
            r"E:\",
        ] {
            assert!(
                matches!(
                    guard(Path::new(home), &env, env.case()),
                    Err(SelfError::NotOwnHome { .. })
                ),
                "{home}"
            );
        }
        assert_eq!(
            guard(Path::new(r"C:\Users\me\.cuno"), &env, env.case()),
            Ok(())
        );
        assert_eq!(guard(Path::new(r"E:\cuno"), &env, env.case()), Ok(()));
    }

    /// `PATH` entries are matched as `install.ps1` matches them, and only
    /// those go; with none, nothing is written. Run in PowerShell, on a
    /// string, without the registry.
    ///
    /// Mutation: compare entries as written, or drop every entry; this
    /// test fails.
    // Runs Windows PowerShell, which edits the registry's `PATH`.
    #[cfg(windows)]
    #[test]
    fn path_entries_are_matched_as_the_installer_matches_them() {
        let env = Env::from_process();
        let cases = [
            (r"C:\a;C:\x\home\bin;C:\b", r"C:\a;C:\b"),
            (r#"C:\a;"C:/x/home/bin/";C:\b"#, r"C:\a;C:\b"),
            (r"C:\a;c:\X\HOME\BIN\;C:\x\.\home\bin", r"C:\a"),
            (r"C:\a;C:\x\home\binx", "<none>"),
        ];
        for (path, want) in cases {
            let script = format!(
                "{PATH_FUNCTIONS}$v = Remove-PathEntry $env:CUNO_T_PATH $env:CUNO_T_DIR; if ($null -eq $v) {{ '<none>' }} else {{ $v }}"
            );
            let got = run_powershell(
                &env,
                &script,
                &[
                    ("CUNO_T_PATH", Path::new(path)),
                    ("CUNO_T_DIR", Path::new(r"C:\x\home\bin")),
                ],
            )
            .unwrap();
            assert_eq!(got, want, "{path}");
        }
    }

    /// The process started to remove what is left waits for the given
    /// process to exit, then removes the home.
    ///
    /// Mutation: remove before the process exits, or not at all; this
    /// test fails.
    // Runs Windows PowerShell; Linux starts no remover.
    #[cfg(windows)]
    #[test]
    fn what_is_left_goes_once_cuno_has_exited() {
        let parent = tempfile::tempdir().unwrap();
        let home = parent.path().join(".cuno");
        std::fs::create_dir_all(home.join("bin")).unwrap();
        std::fs::write(home.join(r"bin\cuno.exe"), "").unwrap();
        let env = Env::from_process();
        // A process standing in for cuno, alive for a few seconds.
        let mut cuno = Command::new(powershell(&env))
            .args(["-NoProfile", "-Command", "Start-Sleep -Seconds 4"])
            .spawn()
            .unwrap();
        remove_after_exit(&home, cuno.id(), &env).unwrap();
        std::thread::sleep(std::time::Duration::from_secs(2));
        assert!(home.exists(), "removed while cuno still ran");
        cuno.wait().unwrap();
        let gone = (0..40).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(500));
            !home.exists()
        });
        assert!(gone, "{} is still there", home.display());
    }

    /// `link` made a junction to `target`.
    #[cfg(windows)]
    fn junction(link: &Path, target: &Path) {
        let made = Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .arg(link)
            .arg(target)
            .output()
            .unwrap();
        assert!(made.status.success(), "{made:?}");
    }

    /// A home, or its `bin`, that is a junction is refused whatever the
    /// method, and what it leads to is left as it was.
    ///
    /// Mutation: drop `refuse_links`, or check only the home; this test
    /// fails.
    // Makes junctions, which exist only on Windows.
    #[cfg(windows)]
    #[test]
    fn a_linked_home_or_bin_is_refused() {
        for method in [Method::Installer, Method::Other] {
            let t = tempfile::tempdir().unwrap();
            let target = t.path().join("elsewhere");
            std::fs::create_dir_all(target.join("bin")).unwrap();
            std::fs::write(target.join("precious.txt"), "").unwrap();
            let home = t.path().join(".cuno");
            junction(&home, &target);
            let exe = home.join(r"bin\cuno.exe");
            let result = uninstall(
                &home,
                &exe,
                method,
                HostOs::Windows,
                &FakePath::default(),
                NameCase::Insensitive,
            );
            assert_eq!(result, Err(SelfError::Link { path: home.clone() }));
            assert!(target.join("precious.txt").exists());
        }
        let t = tempfile::tempdir().unwrap();
        let target = t.path().join("elsewhere");
        std::fs::create_dir_all(&target).unwrap();
        std::fs::write(target.join("precious.txt"), "").unwrap();
        let home = t.path().join(".cuno");
        std::fs::create_dir_all(&home).unwrap();
        junction(&home.join("bin"), &target);
        let exe = home.join(r"bin\cuno.exe");
        let result = uninstall(
            &home,
            &exe,
            Method::Installer,
            HostOs::Windows,
            &FakePath::default(),
            NameCase::Insensitive,
        );
        assert_eq!(
            result,
            Err(SelfError::Link {
                path: home.join("bin")
            })
        );
        assert!(target.join("precious.txt").exists());
    }

    /// A junction inside the home is removed itself; what it leads to is
    /// not.
    ///
    /// Mutation: remove a link's contents as a directory's; this test
    /// fails.
    // Makes junctions, which exist only on Windows.
    #[cfg(windows)]
    #[test]
    fn a_link_inside_the_home_is_removed_but_not_followed() {
        for method in [Method::Installer, Method::Other] {
            let (parent, home, exe) = home();
            let target = parent.path().join(r"sibling\kept");
            std::fs::create_dir_all(&target).unwrap();
            std::fs::write(target.join("precious.txt"), "").unwrap();
            junction(&home.join("toolchains"), &target);
            let elsewhere = parent.path().join(r"tools\cuno.exe");
            let exe = if method == Method::Installer {
                exe
            } else {
                elsewhere
            };
            uninstall(
                &home,
                &exe,
                method,
                HostOs::Windows,
                &FakePath::default(),
                NameCase::Insensitive,
            )
            .unwrap();
            assert!(!home.join("toolchains").exists());
            assert!(target.join("precious.txt").exists(), "{method:?}");
        }
    }

    /// What put cuno on `PATH` (the registry's entry, `install.sh`'s line)
    /// goes before any file, so a file that cannot be removed never leaves
    /// it pointing at a half-removed home; one that cannot be edited stops
    /// it with nothing removed; and with none, none is reported.
    ///
    /// Mutation: remove the files first, swallow the `PATH` error, or
    /// report an entry regardless; this test fails.
    #[test]
    fn path_goes_first_and_its_failure_removes_nothing() {
        /// A `PATH` setup that fails when `fail` is set, recording whether
        /// the home still held its settings when `remove` was called.
        struct Watching<'a> {
            home: &'a Path,
            fail: bool,
            saw_settings: RefCell<Option<bool>>,
        }
        impl PathSetup for Watching<'_> {
            fn planned(&self, _: &Path) -> Vec<String> {
                Vec::new()
            }
            fn remove(&self, _: &Path) -> Result<Vec<String>, SelfError> {
                *self.saw_settings.borrow_mut() = Some(self.home.join("config.toml").exists());
                if self.fail {
                    return Err(SelfError::PathEdit {
                        reason: "denied".into(),
                    });
                }
                Ok(Vec::new())
            }
        }
        for host in [HostOs::Windows, HostOs::Linux] {
            let (_parent, home, exe) = home();
            let path = Watching {
                home: &home,
                fail: false,
                saw_settings: RefCell::new(None),
            };
            let report = uninstall(
                &home,
                &exe,
                Method::Installer,
                host,
                &path,
                NameCase::Insensitive,
            )
            .unwrap();
            assert_eq!(*path.saw_settings.borrow(), Some(true), "{host:?}");
            assert!(report.removed.is_empty());

            let (_parent, home, exe) = super::tests::home();
            let failing = Watching {
                home: &home,
                fail: true,
                saw_settings: RefCell::new(None),
            };
            let result = uninstall(
                &home,
                &exe,
                Method::Installer,
                host,
                &failing,
                NameCase::Insensitive,
            );
            assert!(
                matches!(result, Err(SelfError::PathEdit { .. })),
                "{result:?}"
            );
            assert!(home.join("config.toml").exists(), "{host:?}");
        }
    }

    /// The root of a share, and the user's home spelled with `\\?\`, are
    /// refused like a drive's root and the plain spelling; case is compared
    /// as `case` says, whatever the environment's variable names do.
    ///
    /// Mutation: test only for a drive's root, compare the `\\?\` spelling
    /// as written, or compare by `env.case()` instead of `case`; this test
    /// fails.
    // Shares and `\\?\` paths exist only on Windows.
    #[cfg(windows)]
    #[test]
    fn every_spelling_of_a_root_or_the_users_home_is_refused() {
        let user = tempfile::tempdir().unwrap();
        let env = Env::from_pairs(
            [("USERPROFILE".into(), user.path().as_os_str().to_owned())],
            NameCase::Insensitive,
        );
        let verbatim = format!(r"\\?\{}", user.path().display());
        for home in [
            r"\\server\share",
            r"\\server\share\",
            r"\\?\UNC\server\share",
            r"\\?\C:\",
            verbatim.as_str(),
        ] {
            assert!(
                matches!(
                    guard(Path::new(home), &env, env.case()),
                    Err(SelfError::NotOwnHome { .. })
                ),
                "{home}"
            );
        }
        assert_eq!(
            guard(Path::new(r"\\server\share\cuno"), &env, env.case()),
            Ok(())
        );
        // Paths on no drive here, so the file system cannot settle the case.
        // The environment's variable names keep case, as on macOS; `case` is
        // what decides.
        let folded = |case| {
            let env = Env::from_pairs(
                [("USERPROFILE".into(), r"Q:\Users\Me".into())],
                NameCase::Sensitive,
            );
            guard(Path::new(r"q:\users\me"), &env, case)
        };
        assert!(matches!(
            folded(NameCase::Insensitive),
            Err(SelfError::NotOwnHome { .. })
        ));
        assert_eq!(folded(NameCase::Sensitive), Ok(()));
    }

    /// With no `SystemRoot`, Windows' usual place.
    ///
    /// Mutation: change the default; this test fails.
    // Windows PowerShell's place is a Windows path.
    #[cfg(windows)]
    #[test]
    fn powershell_defaults_to_the_usual_windows() {
        let env = Env::from_pairs([], NameCase::Insensitive);
        assert_eq!(
            powershell(&env),
            PathBuf::from(r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe")
        );
    }

    /// The process that removes what is left works outside the home, so a
    /// cuno started inside it does not keep it; it removes read-only files;
    /// and it tries again while a file is still held.
    ///
    /// Mutation: leave the helper in cuno's directory, drop `-Force`, or try
    /// once; this test fails.
    // Runs Windows PowerShell; Linux starts no remover.
    #[cfg(windows)]
    #[test]
    fn what_is_left_goes_even_when_held_for_a_while() {
        let parent = tempfile::tempdir().unwrap();
        let home = parent.path().join(".cuno");
        std::fs::create_dir_all(home.join("bin")).unwrap();
        let read_only = home.join("settings.toml");
        std::fs::write(&read_only, "").unwrap();
        let mut permissions = std::fs::metadata(&read_only).unwrap().permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(&read_only, permissions).unwrap();
        let held = home.join(r"bin\held.txt");
        std::fs::write(&held, "").unwrap();
        let env = Env::from_process();
        // A file held, without sharing, for about 3 seconds after cuno exits.
        let lock = {
            use std::os::windows::fs::OpenOptionsExt;
            std::fs::OpenOptions::new()
                .read(true)
                .share_mode(0)
                .open(&held)
                .unwrap()
        };
        let release = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(4));
            drop(lock);
        });
        let mut cuno = Command::new(powershell(&env))
            .args(["-NoProfile", "-Command", "Start-Sleep -Seconds 1"])
            .current_dir(&home)
            .spawn()
            .unwrap();
        // The helper is started from inside the home, as from a cuno whose
        // directory it is.
        let here = std::env::current_dir().unwrap();
        std::env::set_current_dir(&home).unwrap();
        let started = remove_after_exit(&home, cuno.id(), &env);
        std::env::set_current_dir(here).unwrap();
        started.unwrap();
        cuno.wait().unwrap();
        release.join().unwrap();
        let gone = (0..40).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(500));
            !home.exists()
        });
        assert!(gone, "{} is still there", home.display());
    }
}
