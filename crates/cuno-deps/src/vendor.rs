//! `cuno vendor`: the fetched sources of a project's dependencies, copied
//! into the project so that it builds without fetching
//! (`docs/en/specs/dependencies.md`, "vendor (dependencies kept in the
//! repository)").

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use cuno_core::Shell;
use cuno_manifest::ConfigError;

use crate::cache::Cache;
use crate::lock::{Lock, LockedSource};
use crate::{ResolveOptions, shown_source};

/// The record of what a vendored directory held when it was copied: each
/// file's SHA-256 and its path inside it, `/`-separated.
pub const RECORD: &str = ".cuno-vendor";

/// Copies into `dir` the source of every package `lock` records as fetched
/// from Git, a URL or the recipe index, each to `<name>-<version>`, and
/// removes what no package there uses. Nothing is written unless all of it
/// can be: a directory edited since it was copied, or not copied by cuno,
/// is an error that names it.
pub fn vendor(
    lock: &Lock,
    options: &ResolveOptions<'_>,
    dir: &Path,
    shell: &mut Shell,
) -> Result<(), ConfigError> {
    let cache = Cache::new(
        options.home,
        options.network,
        options.env,
        options.runner,
        options.downloader.clone(),
    );
    // What each package's copy is made from, by the directory it goes to.
    let mut wanted: BTreeMap<String, (PathBuf, String)> = BTreeMap::new();
    for package in &lock.packages {
        let from = match &package.source {
            LockedSource::Git {
                url,
                commit,
                path: None,
                ..
            } => cache.checkout_dir(url, commit),
            LockedSource::Url {
                sha256, path: None, ..
            }
            | LockedSource::Index { sha256, .. } => cache.archive_dir(sha256),
            // Inside a fetched source, copied with it; or on this machine.
            _ => continue,
        };
        let shown = format!(
            "{} v{} ({})",
            package.name,
            package.version,
            shown_source(&package.source)
        );
        wanted.insert(
            format!("{}-{}", package.name, package.version),
            (from, shown),
        );
    }
    // Every check before anything is written.
    let present = unedited(dir)?;
    for name in &present {
        if !wanted.contains_key(name) {
            std::fs::remove_dir_all(dir.join(name)).map_err(|e| io(&dir.join(name), &e))?;
        }
    }
    for (name, (from, shown)) in &wanted {
        if present.contains(name) {
            continue;
        }
        let to = dir.join(name);
        let mut record = Vec::new();
        copy(from, &to, Path::new(""), &mut record)?;
        record.sort();
        std::fs::write(to.join(RECORD), record.join("")).map_err(|e| io(&to, &e))?;
        shell.status("Vendoring", shown);
    }
    Ok(())
}

/// The copies in `dir`, by name, each as cuno vendor made it; the first that
/// is not, edited or not made by cuno vendor, is an error that names it.
/// Checked before anything is fetched, so an edit is told of offline too.
pub fn unedited(dir: &Path) -> Result<Vec<String>, ConfigError> {
    let mut present = Vec::new();
    if dir.is_dir() {
        for entry in std::fs::read_dir(dir).map_err(|e| io(dir, &e))? {
            let entry = entry.map_err(|e| io(dir, &e))?;
            if entry
                .file_type()
                .map_err(|e| io(&entry.path(), &e))?
                .is_dir()
            {
                present.push(entry.file_name().to_string_lossy().into_owned());
            }
        }
    }
    present.sort();
    for name in &present {
        if !unchanged(&dir.join(name))? {
            return Err(ConfigError {
                message: format!("vendor/{name} has changes cuno vendor would overwrite"),
                location: None,
                help: Some(format!(
                    "move the changes elsewhere, or remove vendor/{name}"
                )),
                quoted: Vec::new(),
            });
        }
    }
    Ok(present)
}

/// Copies the tree at `from` to `to`, leaving out Git's own directory,
/// adding a line to `record` for each file: its SHA-256 and `at`, its path.
fn copy(from: &Path, to: &Path, at: &Path, record: &mut Vec<String>) -> Result<(), ConfigError> {
    std::fs::create_dir_all(to).map_err(|e| io(to, &e))?;
    for entry in std::fs::read_dir(from).map_err(|e| io(from, &e))? {
        let entry = entry.map_err(|e| io(from, &e))?;
        let name = entry.file_name();
        if name == ".git" {
            continue;
        }
        let source = entry.path();
        let target = to.join(&name);
        let inside = at.join(&name);
        if entry.file_type().map_err(|e| io(&source, &e))?.is_dir() {
            copy(&source, &target, &inside, record)?;
        } else {
            std::fs::copy(&source, &target).map_err(|e| io(&source, &e))?;
            record.push(line(&target, &inside)?);
        }
    }
    Ok(())
}

/// The record's line for the file at `file`, at `inside` in its copy.
fn line(file: &Path, inside: &Path) -> Result<String, ConfigError> {
    let digest = cuno_fetch::sha256(file).map_err(|e| ConfigError {
        message: format!("cannot read {}: {e}", file.display()),
        location: None,
        help: None,
        quoted: Vec::new(),
    })?;
    let path = inside.to_string_lossy().replace('\\', "/");
    Ok(format!("{} {path}\n", digest.as_str()))
}

/// Whether the copy at `place` holds what its record says, no more and no
/// less; a copy without a record was not made by cuno vendor.
fn unchanged(place: &Path) -> Result<bool, ConfigError> {
    let Ok(text) = std::fs::read_to_string(place.join(RECORD)) else {
        return Ok(false);
    };
    let mut now = Vec::new();
    walk(place, Path::new(""), &mut now)?;
    now.sort();
    let mut was: Vec<&str> = text.lines().collect();
    was.sort_unstable();
    Ok(now.iter().map(|l| l.trim_end()).eq(was))
}

/// The record's lines for the files under `dir`, but the record itself.
fn walk(dir: &Path, at: &Path, out: &mut Vec<String>) -> Result<(), ConfigError> {
    for entry in std::fs::read_dir(dir).map_err(|e| io(dir, &e))? {
        let entry = entry.map_err(|e| io(dir, &e))?;
        let name = entry.file_name();
        if at.as_os_str().is_empty() && name == RECORD {
            continue;
        }
        let inside = at.join(&name);
        if entry
            .file_type()
            .map_err(|e| io(&entry.path(), &e))?
            .is_dir()
        {
            walk(&entry.path(), &inside, out)?;
        } else {
            out.push(line(&entry.path(), &inside)?);
        }
    }
    Ok(())
}

fn io(path: &Path, e: &std::io::Error) -> ConfigError {
    ConfigError {
        message: format!("cannot write vendor/ at {}: {e}", path.display()),
        location: None,
        help: None,
        quoted: Vec::new(),
    }
}
