//! Finds what `cuno --version` names besides the version: the commit cuno
//! is built from, that commit's date, and the target. Each is handed to
//! the crate as an environment variable, and left unset when it is not
//! known (`docs/en/specs/commands.md`, "Without a command (`--version` / `--help` / no arguments)").

mod version_source;

use std::path::{Path, PathBuf};
use std::process::Command;

/// The variables that would point git at another repository than the one
/// cuno-cli is in.
const REPOSITORY_VARIABLES: [&str; 6] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_COMMON_DIR",
    "GIT_INDEX_FILE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
];

fn main() {
    let manifest = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("cargo sets it"));
    if let Some(target) = std::env::var_os("TARGET") {
        println!("cargo:rustc-env=CUNO_TARGET={}", target.to_string_lossy());
    }
    let vcs_info = manifest.join(".cargo_vcs_info.json");
    if vcs_info.exists() {
        // The crates.io package: only it has this file, so the commit it
        // records is cuno's, though the package may be unpacked inside some
        // other repository whose history git would find. It records no
        // date. Watched only here: cargo takes a missing watched file as
        // changed, and would rebuild this crate every time.
        println!("cargo:rerun-if-changed=.cargo_vcs_info.json");
        if let Some(commit) = std::fs::read_to_string(&vcs_info)
            .ok()
            .and_then(|text| version_source::commit_from_vcs_info(&text))
        {
            println!("cargo:rustc-env=CUNO_COMMIT={commit}");
        }
        return;
    }
    if let Some((commit, date)) = git(
        &manifest,
        &["log", "-1", "--no-show-signature", "--format=%H %cs"],
    )
    .and_then(|out| version_source::commit_and_date_from_log(&out))
    {
        println!("cargo:rustc-env=CUNO_COMMIT={commit}");
        println!("cargo:rustc-env=CUNO_COMMIT_DATE={date}");
    }
    rerun_on_commit(&manifest);
}

/// What `git -C <manifest> <args>` prints, if git runs and succeeds, with
/// the variables that would name another repository left out.
fn git(manifest: &Path, args: &[&str]) -> Option<String> {
    let mut command = Command::new("git");
    command.arg("-C").arg(manifest).args(args);
    for name in REPOSITORY_VARIABLES {
        command.env_remove(name);
    }
    let output = command.output().ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8(output.stdout).ok()
}

/// Reruns this script when the commit changes: on `HEAD`, its log (written
/// on every commit, checkout and reset, whether the ref is loose or
/// packed) and the packed refs, wherever git keeps them for this checkout,
/// a linked worktree's included. Only files that exist are watched, since
/// cargo takes a missing one as changed and would rebuild every time.
fn rerun_on_commit(manifest: &Path) {
    let Some(paths) = git(
        manifest,
        &[
            "rev-parse",
            "--path-format=absolute",
            "--git-path",
            "HEAD",
            "--git-path",
            "logs/HEAD",
            "--git-path",
            "packed-refs",
        ],
    ) else {
        return;
    };
    for path in paths.lines().map(Path::new).filter(|p| p.exists()) {
        println!("cargo:rerun-if-changed={}", path.display());
    }
}
