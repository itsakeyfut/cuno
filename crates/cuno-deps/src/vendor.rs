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

/// The record of what a copy held when it was made: its source on the first
/// line, then each file's SHA-256 and its path inside it, `/`-separated.
pub const RECORD: &str = ".cuno-vendor";

/// The temporary name a copy is made under until it is put in place.
const PARTIAL: &str = ".cuno-partial";

/// The Git files of a copied source, which would take effect in the user's
/// repository; the build does not use them.
const LEFT_OUT: [&str; 3] = [".git", ".gitignore", ".gitattributes"];

/// One package's copy: the directory it goes to in `vendor/`, what it is
/// made from, the source it records, and how it is shown.
struct Copy {
    name: String,
    from: PathBuf,
    source: String,
    shown: String,
}

/// Copies into `dir` the source of every package `lock` records as fetched
/// from Git, a URL or the recipe index, each to `<name>-<version>`, again
/// when its source changed, and removes the copies no package uses.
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
        options.fetch_host,
        options.downloader.clone(),
    );
    let mut copies = Vec::new();
    for package in &lock.packages {
        let (from, source) = match &package.source {
            LockedSource::Git {
                url,
                commit,
                path: None,
                ..
            } => (
                cache.checkout_dir(url, commit),
                format!("git {url} {}", commit.as_str()),
            ),
            LockedSource::Url {
                sha256, path: None, ..
            }
            | LockedSource::Index { sha256, .. } => (
                cache.archive_dir(sha256),
                format!("sha256 {}", sha256.as_str()),
            ),
            // Inside a fetched source, copied with it; or on this machine.
            _ => continue,
        };
        copies.push(Copy {
            name: format!("{}-{}", package.name, package.version),
            from,
            source,
            shown: format!(
                "{} v{} ({})",
                package.name,
                package.version,
                shown_source(&package.source)
            ),
        });
    }
    for shown in sync(dir, &copies)? {
        shell.status("Vendoring", shown);
    }
    Ok(())
}

/// Makes `dir` hold `copies` and nothing else of cuno vendor's, returning
/// the line shown for each copy made. Nothing is written until every copy there
/// is known to be as it was made; a copy is made under a temporary name and
/// then put in place, and the copies no longer used are removed last.
fn sync(dir: &Path, copies: &[Copy]) -> Result<Vec<String>, ConfigError> {
    let present = unedited(dir)?;
    std::fs::create_dir_all(dir).map_err(|e| write_error(dir, &e))?;
    let mut made = Vec::new();
    for copy in copies {
        if present.get(&copy.name) == Some(&copy.source) {
            continue;
        }
        let temporary = dir.join(format!(".{}{PARTIAL}", copy.name));
        if let Err(e) = make(copy, &temporary) {
            let _ = std::fs::remove_dir_all(&temporary);
            return Err(e);
        }
        let place = dir.join(&copy.name);
        if place.exists() {
            std::fs::remove_dir_all(&place).map_err(|e| write_error(&place, &e))?;
        }
        std::fs::rename(&temporary, &place).map_err(|e| write_error(&place, &e))?;
        made.push(copy.shown.clone());
    }
    for name in present.keys() {
        if !copies.iter().any(|c| &c.name == name) {
            let place = dir.join(name);
            std::fs::remove_dir_all(&place).map_err(|e| write_error(&place, &e))?;
        }
    }
    // No line endings converted by Git in what is copied.
    let attributes = dir.join(".gitattributes");
    if std::fs::read_to_string(&attributes).ok().as_deref() != Some("* -text\n") {
        std::fs::write(&attributes, "* -text\n").map_err(|e| write_error(&attributes, &e))?;
    }
    Ok(made)
}

/// Writes `copy`'s files at `to`, with the record: every file of the
/// source except Git's own, and the top-level record of a source that is
/// itself a copy.
fn make(copy: &Copy, to: &Path) -> Result<(), ConfigError> {
    if to.exists() {
        std::fs::remove_dir_all(to).map_err(|e| write_error(to, &e))?;
    }
    let mut record = Vec::new();
    tree(&copy.from, to, Path::new(""), &mut record)?;
    record.sort();
    let text = format!("source {}\n{}", copy.source, record.join(""));
    std::fs::write(to.join(RECORD), text).map_err(|e| write_error(to, &e))
}

/// Copies the tree at `from` to `to` (`at` inside the copy), adding each
/// file's line to `record`; a link in it is an error.
fn tree(from: &Path, to: &Path, at: &Path, record: &mut Vec<String>) -> Result<(), ConfigError> {
    std::fs::create_dir_all(to).map_err(|e| write_error(to, &e))?;
    for entry in std::fs::read_dir(from).map_err(|e| read_error(from, &e))? {
        let entry = entry.map_err(|e| read_error(from, &e))?;
        let name = entry.file_name();
        if LEFT_OUT.iter().any(|n| name == *n) || (at.as_os_str().is_empty() && name == RECORD) {
            continue;
        }
        let source = entry.path();
        let kind = entry.file_type().map_err(|e| read_error(&source, &e))?;
        // A junction is refused too: what it points at is not part of the
        // source.
        if kind.is_symlink() {
            return Err(plain(format!(
                "cannot vendor {}, which is a link",
                source.display()
            )));
        }
        let target = to.join(&name);
        let inside = at.join(&name);
        if kind.is_dir() {
            tree(&source, &target, &inside, record)?;
        } else {
            std::fs::copy(&source, &target).map_err(|e| read_error(&source, &e))?;
            record.push(line(&target, &inside)?);
        }
    }
    Ok(())
}

/// The record's line for the file at `file`, at `inside` in its copy.
fn line(file: &Path, inside: &Path) -> Result<String, ConfigError> {
    let digest = cuno_fetch::sha256(file)
        .map_err(|e| plain(format!("cannot read {}: {e}", file.display())))?;
    let path = inside.to_string_lossy().replace('\\', "/");
    Ok(format!("{} {path}\n", digest.as_str()))
}

/// The copies in `dir`, each by its name with the source it was made from,
/// all as cuno vendor made them. The first copy that is not (it was edited,
/// or cuno vendor did not make it) is an error that names it. A copy left
/// half-made by an interrupted run is removed. This is checked before
/// anything is fetched, so an edit is reported offline too.
pub fn unedited(dir: &Path) -> Result<BTreeMap<String, String>, ConfigError> {
    let mut present = BTreeMap::new();
    if !dir.is_dir() {
        return Ok(present);
    }
    let mut names = Vec::new();
    for entry in std::fs::read_dir(dir).map_err(|e| read_error(dir, &e))? {
        let entry = entry.map_err(|e| read_error(dir, &e))?;
        if entry
            .file_type()
            .map_err(|e| read_error(&entry.path(), &e))?
            .is_dir()
        {
            names.push(entry.file_name().to_string_lossy().into_owned());
        }
    }
    names.sort();
    for name in names {
        let place = dir.join(&name);
        if name.starts_with('.') && name.ends_with(PARTIAL) {
            std::fs::remove_dir_all(&place).map_err(|e| write_error(&place, &e))?;
            continue;
        }
        let Ok(text) = std::fs::read_to_string(place.join(RECORD)) else {
            return Err(ConfigError {
                message: format!("vendor/{name} was not made by cuno vendor"),
                location: None,
                help: Some("move it out of vendor/".to_owned()),
                quoted: Vec::new(),
            });
        };
        let mut lines = text.lines();
        let source = lines.next().and_then(|l| l.strip_prefix("source "));
        let mut was: Vec<&str> = lines.map(str::trim_end).collect();
        was.sort_unstable();
        let mut now = Vec::new();
        walk(&place, Path::new(""), &mut now)?;
        now.sort();
        let same = now.iter().map(|l| l.trim_end()).eq(was.iter().copied());
        match source {
            Some(source) if same => {
                present.insert(name, source.trim_end().to_owned());
            }
            _ => {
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
    }
    Ok(present)
}

/// The record's lines for the files under `dir`, except the record itself.
fn walk(dir: &Path, at: &Path, out: &mut Vec<String>) -> Result<(), ConfigError> {
    for entry in std::fs::read_dir(dir).map_err(|e| read_error(dir, &e))? {
        let entry = entry.map_err(|e| read_error(dir, &e))?;
        let name = entry.file_name();
        if at.as_os_str().is_empty() && name == RECORD {
            continue;
        }
        let inside = at.join(&name);
        if entry
            .file_type()
            .map_err(|e| read_error(&entry.path(), &e))?
            .is_dir()
        {
            walk(&entry.path(), &inside, out)?;
        } else {
            out.push(line(&entry.path(), &inside)?);
        }
    }
    Ok(())
}

fn plain(message: String) -> ConfigError {
    ConfigError {
        message,
        location: None,
        help: None,
        quoted: Vec::new(),
    }
}

fn read_error(path: &Path, e: &std::io::Error) -> ConfigError {
    plain(format!("cannot read {}: {e}", path.display()))
}

fn write_error(path: &Path, e: &std::io::Error) -> ConfigError {
    plain(format!("cannot write {}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn copy_of(from: &Path, name: &str, source: &str) -> Copy {
        Copy {
            name: name.to_owned(),
            from: from.to_owned(),
            source: source.to_owned(),
            shown: name.to_owned(),
        }
    }

    /// A copy holds the source's files except Git's, with a record of them and
    /// their source, and `vendor/` keeps Git from converting line endings;
    /// a rerun with the same source copies nothing, a changed source is
    /// copied anew, an unused copy is removed, and a half-made copy left by
    /// an interrupted run is cleared (`docs/en/specs/dependencies.md`,
    /// "vendor (dependencies kept in the repository)").
    ///
    /// Mutations:
    /// - copy `.git`, `.gitignore` or `.gitattributes`
    /// - leave the source out of the record
    /// - copy again when nothing changed
    /// - keep a copy whose source changed
    /// - keep an unused copy
    /// - leave a partial copy
    ///
    /// Each makes this test fail.
    #[test]
    fn a_copy_follows_its_source_and_nothing_else() {
        let root = tempfile::tempdir().unwrap();
        let from = root.path().join("src");
        write(&from.join("a.c"), "int a;\r\n");
        write(&from.join("sub/b.h"), "int b;\n");
        write(&from.join(".git/HEAD"), "ref\n");
        write(&from.join("sub/.gitignore"), "*.h\n");
        write(&from.join(".gitattributes"), "* text\n");
        let vendor = root.path().join("vendor");
        let made = sync(&vendor, &[copy_of(&from, "x-1.0.0", "sha256 aa")]).unwrap();
        assert_eq!(made, ["x-1.0.0"]);
        let copy = vendor.join("x-1.0.0");
        assert!(copy.join("a.c").is_file() && copy.join("sub/b.h").is_file());
        for left in [".git", "sub/.gitignore", ".gitattributes"] {
            assert!(!copy.join(left).exists(), "{left}");
        }
        let record = std::fs::read_to_string(copy.join(RECORD)).unwrap();
        assert!(record.starts_with("source sha256 aa\n"), "{record}");
        assert_eq!(
            std::fs::read_to_string(vendor.join(".gitattributes")).unwrap(),
            "* -text\n"
        );

        let same = sync(&vendor, &[copy_of(&from, "x-1.0.0", "sha256 aa")]).unwrap();
        assert!(same.is_empty(), "{same:?}");
        write(&from.join("a.c"), "int changed;\n");
        let made = sync(&vendor, &[copy_of(&from, "x-1.0.0", "sha256 bb")]).unwrap();
        assert_eq!(made, ["x-1.0.0"]);
        assert_eq!(
            std::fs::read_to_string(copy.join("a.c")).unwrap(),
            "int changed;\n"
        );

        std::fs::create_dir_all(vendor.join(".y-1.0.0.cuno-partial")).unwrap();
        sync(&vendor, &[]).unwrap();
        assert!(!copy.exists());
        assert!(!vendor.join(".y-1.0.0.cuno-partial").exists());
    }

    /// An edited copy, one cuno vendor did not make, and a source with a
    /// link in it are each refused, and nothing in `vendor/` changes; a
    /// record with CRLF line endings still reads.
    ///
    /// Mutations:
    /// - take an edited copy, or one with no record, as unedited
    /// - follow a link
    /// - remove an unused copy before the copies are made
    /// - read a CRLF record as edited
    ///
    /// Each makes this test fail.
    // Written for Windows (its paths, names or programs); runs on
    // Linux once #614 rewrites it.
    #[cfg(windows)]
    #[test]
    fn what_cuno_vendor_did_not_make_is_left_alone() {
        let root = tempfile::tempdir().unwrap();
        let from = root.path().join("src");
        write(&from.join("a.c"), "int a;\n");
        let vendor = root.path().join("vendor");
        sync(&vendor, &[copy_of(&from, "x-1.0.0", "sha256 aa")]).unwrap();
        let record = vendor.join("x-1.0.0").join(RECORD);
        let text = std::fs::read_to_string(&record).unwrap();
        std::fs::write(&record, text.replace('\n', "\r\n")).unwrap();
        assert!(unedited(&vendor).is_ok());

        write(&vendor.join("x-1.0.0/a.c"), "int edited;\n");
        let error = sync(&vendor, &[]).unwrap_err();
        assert_eq!(
            error.message,
            "vendor/x-1.0.0 has changes cuno vendor would overwrite"
        );
        assert!(vendor.join("x-1.0.0").exists(), "removed despite the edit");
        write(&vendor.join("x-1.0.0/a.c"), "int a;\n");

        std::fs::create_dir_all(vendor.join("mine")).unwrap();
        let error = unedited(&vendor).unwrap_err();
        assert_eq!(error.message, "vendor/mine was not made by cuno vendor");
        assert_eq!(error.help.as_deref(), Some("move it out of vendor/"));
        std::fs::remove_dir(vendor.join("mine")).unwrap();

        // A source with a junction: refused, and the unused copy kept.
        let outside = root.path().join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        let link = from.join("link");
        let made = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .arg(&link)
            .arg(&outside)
            .output()
            .unwrap();
        assert!(made.status.success());
        let error = sync(&vendor, &[copy_of(&from, "z-1.0.0", "sha256 cc")]).unwrap_err();
        assert!(
            error.message.ends_with("which is a link"),
            "{}",
            error.message
        );
        assert!(vendor.join("x-1.0.0").exists());
        assert!(!vendor.join("z-1.0.0").exists());
        assert!(!vendor.join(".z-1.0.0.cuno-partial").exists());
        std::fs::remove_dir(&link).unwrap();
    }
}
