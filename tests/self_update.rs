//! `cuno self update` run as a process, for the cases that refuse before
//! anything is fetched (`docs/en/specs/commands.md`, "`cuno self update`").
//! The update itself is tested in `cuno-self` against files, since a test
//! cannot make a release newer than the cuno it builds.

mod support;

use std::path::Path;
use std::process::Command;

use support::Project;

/// A copy of the built cuno at `dir\cuno.exe`, run from there.
fn copy_into(dir: &Path) -> std::path::PathBuf {
    std::fs::create_dir_all(dir).unwrap();
    let exe = dir.join("cuno.exe");
    std::fs::copy(env!("CARGO_BIN_EXE_cuno"), &exe).unwrap();
    exe
}

/// A cuno that is neither in the cuno home's `bin` nor cargo's is not
/// rewritten, and says how to install it: exit code 3, so a script does not
/// take it as updated.
///
/// Mutation: let `Method::Other` through to the update, or exit 0 for it;
/// this test fails.
#[test]
fn a_cuno_placed_by_hand_is_pointed_to_the_installer() {
    let p = Project::new();
    let cargo = p.path().join("cargo");
    let exe = copy_into(&p.path().join("tools"));
    let mut cmd = Command::new(&exe);
    cmd.args(["self", "update"]);
    let run = p.run_command_with(cmd, &[("CARGO_HOME", cargo.to_str().unwrap())]);
    run.assert(
        3,
        "",
        &format!(
            "error: {} was not installed by cuno's installer, so cuno cannot update it\n\
             help: install cuno with: powershell -c \"irm https://github.com/itsakeyfut/cuno/releases/latest/download/install.ps1 | iex\"\n",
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
