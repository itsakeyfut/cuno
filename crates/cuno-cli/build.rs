//! Finds what `cuno --version` names besides the version: the commit cuno
//! is built from, that commit's date, and the target. Each is handed to
//! the crate as an environment variable, and left unset when it is not
//! known (`docs/en/specs/commands.md`, "Without a command (`--version` / `--help` / no arguments)").

use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    let manifest = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("cargo sets it"));
    if let Some(target) = std::env::var_os("TARGET") {
        println!("cargo:rustc-env=CUNO_TARGET={}", target.to_string_lossy());
    }
    match from_git(&manifest) {
        Some((commit, date)) => {
            println!("cargo:rustc-env=CUNO_COMMIT={commit}");
            println!("cargo:rustc-env=CUNO_COMMIT_DATE={date}");
        }
        // The crates.io package has no history, only the commit cargo
        // recorded when it packaged the crate.
        None => {
            if let Some(commit) = from_vcs_info(&manifest) {
                println!("cargo:rustc-env=CUNO_COMMIT={commit}");
            }
        }
    }
    rerun_on_commit(&manifest);
    // Watched only where it exists, in the crates.io package: cargo takes a
    // missing file as changed, and would rebuild this crate every time.
    if manifest.join(".cargo_vcs_info.json").exists() {
        println!("cargo:rerun-if-changed=.cargo_vcs_info.json");
    }
}

/// The commit `HEAD` names and its date, from git, if `manifest` is in a
/// repository and git runs.
fn from_git(manifest: &Path) -> Option<(String, String)> {
    let output = Command::new("git")
        .arg("-C")
        .arg(manifest)
        .args(["log", "-1", "--format=%H %cs"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8(output.stdout).ok()?;
    let (commit, date) = text.trim().split_once(' ')?;
    Some((commit.to_owned(), date.to_owned()))
}

/// The commit in the package's `.cargo_vcs_info.json`, which holds
/// `"sha1": "<commit>"`.
fn from_vcs_info(manifest: &Path) -> Option<String> {
    let text = std::fs::read_to_string(manifest.join(".cargo_vcs_info.json")).ok()?;
    let after = text.split_once("\"sha1\"")?.1;
    let value = after.split('"').nth(1)?;
    value
        .chars()
        .all(|c| c.is_ascii_hexdigit())
        .then(|| value.to_owned())
}

/// Reruns this script when the commit `HEAD` names changes: `HEAD` itself,
/// and the ref it points at, in the repository above `manifest`.
fn rerun_on_commit(manifest: &Path) {
    let Some(git) = manifest
        .ancestors()
        .map(|dir| dir.join(".git"))
        .find(|g| g.exists())
    else {
        return;
    };
    let head = git.join("HEAD");
    println!("cargo:rerun-if-changed={}", head.display());
    // A ref git has packed lives in `packed-refs` instead of its own file.
    println!(
        "cargo:rerun-if-changed={}",
        git.join("packed-refs").display()
    );
    if let Ok(text) = std::fs::read_to_string(&head)
        && let Some(reference) = text.trim().strip_prefix("ref: ")
    {
        println!("cargo:rerun-if-changed={}", git.join(reference).display());
    }
}
