//! `cuno self update` run as a process, for the cases that refuse before
//! anything is fetched (`docs/en/specs/commands.md`, "`cuno self update`").
//! The update itself is tested in `cuno-self` against files, since a test
//! cannot make a release newer than the cuno it builds.

mod support;

use std::path::Path;
use std::process::Command;

use support::Project;

/// A copy of the built cuno in `dir` (`cuno.exe` on Windows, `cuno`
/// elsewhere), run from there.
fn copy_into(dir: &Path) -> std::path::PathBuf {
    std::fs::create_dir_all(dir).unwrap();
    let exe = dir.join(format!("cuno{}", std::env::consts::EXE_SUFFIX));
    support::copy_executable(Path::new(env!("CARGO_BIN_EXE_cuno")), &exe);
    exe
}

/// A cuno that is neither in the cuno home's `bin` nor cargo's is not
/// rewritten, and says how to install it with this system's one-liner
/// (PowerShell on Windows, the shell on Linux): exit code 3, so a script
/// does not take it as updated.
///
/// Mutation: let `Method::Other` through to the update, exit 0 for it, or
/// give either system the other's one-liner; this test fails.
#[test]
#[cfg_attr(target_os = "macos", ignore = "macOS's installer is #618's")]
fn a_cuno_placed_by_hand_is_pointed_to_the_installer() {
    let p = Project::new();
    let cargo = p.path().join("cargo");
    let exe = copy_into(&p.path().join("tools"));
    let mut cmd = Command::new(&exe);
    cmd.args(["self", "update"]);
    let run = p.run_command_with(cmd, &[("CARGO_HOME", cargo.to_str().unwrap())]);
    let installer = if cfg!(windows) {
        "powershell -c \"irm https://github.com/itsakeyfut/cuno/releases/latest/download/install.ps1 | iex\""
    } else {
        "curl --proto '=https' --tlsv1.2 -fsSL https://github.com/itsakeyfut/cuno/releases/latest/download/install.sh | sh"
    };
    run.assert(
        3,
        "",
        &format!(
            "error: {} was not installed by cuno's installer, so cuno cannot update it\n\
             help: install cuno with: {installer}\n",
            exe.display()
        ),
    );
}

/// A cuno in `<CARGO_HOME>\bin` is pointed to cargo, with exit code 3.
///
/// Mutation: treat cargo's `bin` as another place, or exit 0 for it; this
/// test fails.
#[test]
fn a_cargo_installed_cuno_is_pointed_to_cargo() {
    let p = Project::new();
    let cargo = p.path().join("cargo");
    let exe = copy_into(&cargo.join("bin"));
    let mut cmd = Command::new(&exe);
    cmd.args(["self", "update"]);
    let run = p.run_command_with(cmd, &[("CARGO_HOME", cargo.to_str().unwrap())]);
    run.assert(
        3,
        "",
        "error: cuno was installed by cargo install, so cargo updates it\nhelp: run cargo install --locked cuno\n",
    );
}

/// Like every command but `cuno new`, it reads the project's configuration
/// too, and a broken one stops it before anything else
/// (`docs/en/specs/commands.md`, "Available for all commands").
///
/// Mutation: read only the user's configuration, as `cuno new` does; this
/// test fails.
#[test]
fn a_broken_project_configuration_stops_it() {
    let p = Project::new()
        .file(
            "Cuno.toml",
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\n",
        )
        .file(".cuno/config.toml", "this is = = not toml\n");
    let run = p.cuno(&["self", "update"]);
    assert_eq!(run.code, Some(3), "{}", run.stderr);
    assert!(
        run.stderr.contains(".cuno") && run.stderr.contains("config.toml"),
        "{}",
        run.stderr
    );
    assert!(!run.stderr.contains("installer"), "{}", run.stderr);
}

/// `install.ps1` runs curl as cuno does (`docs/en/specs/distribution.md`,
/// "Downloads"): through one call, `-q` first, where alone curl reads it,
/// and cuno's limits on a connection that does not answer and a download
/// that stalls. Read from the script's text: no PowerShell is run.
///
/// Mutation: drop `-q` or move it later, drop a limit or change its value,
/// or start curl in a second place; this test fails.
#[test]
fn the_installer_runs_curl_as_cuno_does() {
    let script = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("install.ps1"),
    )
    .unwrap();
    // One place starts curl, so the rest go through it.
    assert_eq!(script.matches("& $Curl").count(), 1, "{script}");
    // The call, from `& $Curl` to the line that pipes its output on,
    // continued with backticks over several lines.
    let mut call = Vec::new();
    for line in script.lines().skip_while(|l| !l.contains("& $Curl")) {
        call.push(line);
        if line.trim_end().ends_with('|') {
            break;
        }
    }
    let words: Vec<&str> = call
        .iter()
        .flat_map(|l| l.split_whitespace())
        .filter(|w| *w != "`")
        .collect();
    let after = |flag: &str| {
        let at = words.iter().position(|w| *w == flag);
        at.and_then(|at| words.get(at + 1)).copied()
    };
    assert_eq!(after("$Curl"), Some("-q"), "{call:?}");
    assert_eq!(after("--connect-timeout"), Some("30"), "{call:?}");
    assert_eq!(after("--speed-limit"), Some("1"), "{call:?}");
    assert_eq!(after("--speed-time"), Some("30"), "{call:?}");
}

/// An installed cuno with no curl to run stops with exit code 3, saying
/// so and how to install one on this system: Windows' own and winget, or
/// the distribution's packages (`docs/en/specs/distribution.md`,
/// "Downloads"). `PATH` and `SystemRoot` name an empty directory.
///
/// Mutation: look for `curl.exe`, or under `SystemRoot`, off Windows; take
/// Linux for Windows in choosing where curl comes from; or give either
/// system the other's help; this test fails.
#[test]
fn no_curl_is_named_with_how_to_install_it() {
    let p = Project::new();
    let exe = copy_into(&p.home().join("bin"));
    let empty = p.path().join("empty");
    std::fs::create_dir_all(&empty).unwrap();
    let empty = empty.to_str().unwrap();
    let mut cmd = Command::new(&exe);
    cmd.args(["self", "update"]);
    let run = p.run_command_with(cmd, &[("PATH", empty), ("SystemRoot", empty)]);
    let expected = if cfg!(windows) {
        "error: cannot run curl: no curl.exe in System32 or on PATH\n\
         help: curl.exe is part of Windows 10 (1803) and later; without it, install curl with: winget install cURL.cURL\n"
    } else if cfg!(target_os = "macos") {
        "error: cannot run curl: no curl on PATH\n\
         help: curl is part of macOS; put it on PATH (/usr/bin/curl)\n"
    } else {
        "error: cannot run curl: no curl on PATH\n\
         help: install curl with your distribution's packages\n"
    };
    run.assert(3, "", expected);
}

/// `cuno self uninstall -y` on Linux, run as the binary: the cuno home
/// goes, and so does `install.sh`'s line from the start-up files under
/// `HOME`, even for this cuno, which no installer placed
/// (`docs/en/specs/commands.md`, "`cuno self uninstall`"). `HOME` and the
/// cuno home are temporary directories: no real start-up file is touched.
///
/// Mutation: pass Windows, or any host but the one cuno runs on, to the
/// uninstall at dispatch; or undo the line only for the installer's cuno;
/// this test fails.
// `install.sh` and its start-up files are Linux's.
#[cfg(target_os = "linux")]
#[test]
fn uninstall_on_linux_takes_the_line_out_with_the_home() {
    let p = Project::new();
    let user = p.path().join("user");
    std::fs::create_dir_all(&user).unwrap();
    std::fs::create_dir_all(p.home()).unwrap();
    std::fs::write(p.home().join("config.toml"), "").unwrap();
    let bashrc = user.join(".bashrc");
    std::fs::write(
        &bashrc,
        format!("alias x=y\n. \"{}/env\"\n", p.home().display()),
    )
    .unwrap();
    let exe = copy_into(&p.path().join("tools"));
    let mut cmd = Command::new(&exe);
    cmd.args(["self", "uninstall", "-y"]);
    let run = p.run_command_with(cmd, &[("HOME", user.to_str().unwrap())]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(!p.home().exists(), "{}", run.stderr);
    assert_eq!(std::fs::read_to_string(&bashrc).unwrap(), "alias x=y\n");
    assert!(
        run.stderr.contains(&format!(
            "Removed the line that reads {}/env from {}",
            p.home().display(),
            bashrc.display()
        )),
        "{}",
        run.stderr
    );
}
