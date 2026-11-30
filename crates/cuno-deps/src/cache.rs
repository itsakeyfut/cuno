//! Fetched sources in `sources/` of the cuno home
//! (`docs/en/specs/dependencies.md`, "Fetching and the cache"): a bare
//! repository per Git URL and a directory per commit, each made in a
//! temporary directory beside it and renamed into place, so that nothing
//! half-made is ever used. One process at a time works on a repository.

use std::path::{Path, PathBuf};

use cuno_core::{Env, Shell};
use cuno_manifest::{ConfigError, GitReference};
use cuno_toolchain::Runner;

use crate::git::{Git, GitFailure, every_branch_and_tag, refspecs};

/// Whether fetching may use the network.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Network {
    /// Fetch what is missing or asked for.
    Online,
    /// Use what is cached; anything else is an error (`--offline`, and
    /// `cuno doctor`).
    Offline,
}

/// The source cache, and how to fill it.
pub struct Cache<'a> {
    sources: PathBuf,
    network: Network,
    env: &'a Env,
    runner: &'a dyn Runner,
}

/// One dependency fetched from a URL, as the errors and the status lines
/// name it.
pub struct Wanted<'a> {
    /// Its key in `[dependencies]`.
    pub name: &'a str,
    /// Where it comes from, as written.
    pub url: &'a str,
}

impl<'a> Cache<'a> {
    /// The cache under `home`, the cuno home.
    pub fn new(home: &Path, network: Network, env: &'a Env, runner: &'a dyn Runner) -> Cache<'a> {
        Cache {
            sources: home.join("sources"),
            network,
            env,
            runner,
        }
    }

    /// `sources/git/<kind>/<first 16 digits of the SHA-256 of the URL>`.
    fn repository_dir(&self, kind: &str, url: &str) -> PathBuf {
        let hash = cuno_fetch::sha256_bytes(url.as_bytes());
        self.sources.join("git").join(kind).join(&hash[..16])
    }

    /// The directory the files of `commit`, a full 40-digit hash, of `url`
    /// are in once checked out.
    pub fn checkout_dir(&self, url: &str, commit: &str) -> PathBuf {
        self.repository_dir("co", url).join(&commit[..12])
    }

    fn git(&self, wanted: &Wanted<'_>) -> Result<Git<'a>, ConfigError> {
        Git::find(self.env, self.runner).ok_or_else(|| ConfigError {
            message: format!(
                "git is needed to fetch `{}` from {}, but it was not found",
                wanted.name, wanted.url
            ),
            location: None,
            help: Some(
                "install Git (https://git-scm.com/downloads) and make sure it is on PATH"
                    .to_owned(),
            ),
        })
    }

    /// The bare repository of `wanted`, made if it is missing and the
    /// network may be used.
    fn database(&self, git: &Git<'_>, wanted: &Wanted<'_>) -> Result<PathBuf, ConfigError> {
        let db = self.repository_dir("db", wanted.url);
        if db.is_dir() {
            return Ok(db);
        }
        if self.network == Network::Offline {
            return Err(not_cached(wanted));
        }
        place(&db, |tmp| git.init_bare(tmp).map_err(|f| failed(wanted, f)))?;
        Ok(db)
    }

    /// The commit `reference` of `wanted` names now: fetched from the
    /// remote, or, offline, as the cached repository last saw it.
    pub fn resolve(
        &self,
        wanted: &Wanted<'_>,
        reference: &GitReference,
        shell: &mut Shell,
    ) -> Result<String, ConfigError> {
        let git = self.git(wanted)?;
        let _only_us = self.exclusive(wanted)?;
        let db = self.database(&git, wanted)?;
        let (local, refspecs) = refspecs(reference);
        if self.network == Network::Online {
            shell.status("Fetching", format!("{} ({})", wanted.name, wanted.url));
            git.fetch(&db, wanted.url, &refspecs)
                .map_err(|f| failed(wanted, f))?;
            // A commit on no branch or tag, which a server may still give
            // by its hash.
            if let GitReference::Rev(rev) = reference
                && git.commit_of(&db, rev).is_none()
            {
                let _ = git.fetch(&db, wanted.url, std::slice::from_ref(rev));
            }
        }
        git.commit_of(&db, &local)
            .ok_or_else(|| match self.network {
                Network::Offline => not_cached(wanted),
                Network::Online => ConfigError {
                    message: format!(
                        "{} has no {} for `{}`",
                        wanted.url,
                        describe(reference),
                        wanted.name
                    ),
                    location: None,
                    help: Some("check the `tag`, `rev` or `branch` written for it".to_owned()),
                },
            })
    }

    /// The directory holding the files of `commit` of `wanted`: checked out
    /// once, and fetched first when the cached repository lacks it.
    pub fn checkout(
        &self,
        wanted: &Wanted<'_>,
        commit: &str,
        shell: &mut Shell,
    ) -> Result<PathBuf, ConfigError> {
        let dir = self.checkout_dir(wanted.url, commit);
        if dir.is_dir() {
            return Ok(dir);
        }
        let git = self.git(wanted)?;
        let _only_us = self.exclusive(wanted)?;
        // Another process may have placed it while this one waited.
        if dir.is_dir() {
            return Ok(dir);
        }
        let db = self.database(&git, wanted)?;
        if git.commit_of(&db, commit).is_none() {
            if self.network == Network::Offline {
                return Err(not_cached(wanted));
            }
            shell.status("Fetching", format!("{} ({})", wanted.name, wanted.url));
            let branches_and_tags = every_branch_and_tag();
            git.fetch(&db, wanted.url, &branches_and_tags)
                .map_err(|f| failed(wanted, f))?;
            // Not on any branch or tag: a server may still give it by its
            // hash, or refuse to.
            if git.commit_of(&db, commit).is_none() {
                let _ = git.fetch(&db, wanted.url, &[commit.to_owned()]);
            }
            if git.commit_of(&db, commit).is_none() {
                return Err(ConfigError {
                    message: format!(
                        "commit {commit} of {} is not in the repository any more",
                        wanted.url
                    ),
                    location: None,
                    help: Some(format!(
                        "run cuno update {} if the change is expected",
                        wanted.name
                    )),
                });
            }
        }
        place(&dir, |tmp| {
            git.checkout(&db, commit, tmp)
                .map_err(|f| failed(wanted, f))
        })?;
        Ok(dir)
    }

    /// Holds the repository of `wanted` for this process until the guard
    /// is dropped: two processes fetching into one repository at once make
    /// git fail on Windows. The operating system lets go when a process
    /// ends however it ends, so a stopped cuno never holds it.
    fn exclusive(&self, wanted: &Wanted<'_>) -> Result<std::fs::File, ConfigError> {
        let db = self.repository_dir("db", wanted.url);
        // Offline, nothing is made: a repository not cached is the error.
        if self.network == Network::Offline && !db.is_dir() {
            return Err(not_cached(wanted));
        }
        let mut lock = db.clone().into_os_string();
        lock.push(".lock");
        let lock = PathBuf::from(lock);
        if let Some(parent) = lock.parent() {
            std::fs::create_dir_all(parent).map_err(|e| unwritable(parent, &e))?;
        }
        let started = std::time::Instant::now();
        loop {
            match open_exclusively(&lock) {
                Ok(file) => return Ok(file),
                Err(e) if is_held(&e) && started.elapsed() < crate::GIT_TIMEOUT => {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
                Err(e) => return Err(unwritable(&lock, &e)),
            }
        }
    }
}

/// `path` opened for this process alone: no other may open it until it is
/// closed.
#[cfg(windows)]
fn open_exclusively(path: &Path) -> std::io::Result<std::fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .share_mode(0)
        .open(path)
}

/// Elsewhere, not yet exclusive: the hosts cuno builds on besides Windows
/// come with M8.
#[cfg(not(windows))]
fn open_exclusively(path: &Path) -> std::io::Result<std::fs::File> {
    std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
}

/// Whether `e` says another process holds the file: Windows' sharing
/// violation.
fn is_held(e: &std::io::Error) -> bool {
    const ERROR_SHARING_VIOLATION: i32 = 32;
    e.raw_os_error() == Some(ERROR_SHARING_VIOLATION)
}

/// `reference` as an error names it.
fn describe(reference: &GitReference) -> String {
    match reference.written() {
        Some((key, value)) => format!("{key} `{value}`"),
        None => "default branch".to_owned(),
    }
}

/// Makes `dir` with `make`, in a temporary directory beside it renamed into
/// place: a process that stops halfway leaves only the temporary one, and
/// of two processes making the same directory, the first placed is kept.
fn place(
    dir: &Path,
    make: impl FnOnce(&Path) -> Result<(), ConfigError>,
) -> Result<(), ConfigError> {
    let parent = dir.parent().expect("a cache directory has a parent");
    std::fs::create_dir_all(parent).map_err(|e| unwritable(parent, &e))?;
    let name = dir.file_name().expect("a cache directory has a name");
    let mut tmp_name = name.to_owned();
    tmp_name.push(format!(".tmp-{}", std::process::id()));
    let tmp = parent.join(tmp_name);
    // What an earlier run of this process id left.
    let _ = std::fs::remove_dir_all(&tmp);
    if let Err(error) = make(&tmp) {
        let _ = std::fs::remove_dir_all(&tmp);
        return Err(error);
    }
    if let Err(e) = std::fs::rename(&tmp, dir) {
        let _ = std::fs::remove_dir_all(&tmp);
        // Another process placed it first.
        if !dir.is_dir() {
            return Err(unwritable(dir, &e));
        }
    }
    Ok(())
}

/// The error for something the cache lacks while the network may not be
/// used.
fn not_cached(wanted: &Wanted<'_>) -> ConfigError {
    ConfigError {
        message: format!(
            "`{}` ({}) is not in the cache, and the network may not be used",
            wanted.name, wanted.url
        ),
        location: None,
        help: Some("build without --offline to fetch it".to_owned()),
    }
}

/// The error for a git command that failed while fetching `wanted`, with
/// git's own output.
fn failed(wanted: &Wanted<'_>, failed: GitFailure) -> ConfigError {
    ConfigError {
        message: format!(
            "could not fetch `{}` from {}: `{}` failed\n{}",
            wanted.name, wanted.url, failed.command, failed.output
        ),
        location: None,
        help: Some("check the URL, and that git can reach it".to_owned()),
    }
}

/// The error for a place in the cache that cannot be written.
fn unwritable(path: &Path, e: &std::io::Error) -> ConfigError {
    ConfigError {
        message: format!("cannot write {} in the cuno home: {e}", path.display()),
        location: None,
        help: Some(
            "make the cuno home writable, or set CUNO_HOME to a directory that is".to_owned(),
        ),
    }
}
