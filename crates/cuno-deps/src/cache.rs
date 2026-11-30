//! Fetched sources in `sources/` of the cuno home
//! (`docs/en/specs/dependencies.md`, "Fetching and the cache"): a bare
//! repository per Git URL and a directory per commit, each made in a
//! temporary directory beside it and renamed into place, so that nothing
//! half-made is ever used.

use std::path::{Path, PathBuf};

use cuno_core::{Env, Shell};
use cuno_manifest::{ConfigError, GitReference};
use cuno_toolchain::Runner;

use crate::git::{Failed, Git};

/// Whether fetching may use the network.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Network {
    /// Fetch what is missing or asked for.
    Online,
    /// Use what is cached; anything else is an error (`--offline`, and
    /// `cuno doctor`).
    Offline,
}

/// The cache, and how to fill it.
pub struct Cache<'a> {
    sources: PathBuf,
    network: Network,
    env: &'a Env,
    runner: &'a dyn Runner,
}

/// One Git dependency, as the errors and the status lines name it.
pub struct Wanted<'a> {
    /// Its key in `[dependencies]`.
    pub name: &'a str,
    /// Its repository, as written.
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
        let hash = cuno_fetch::sha256_of(url.as_bytes());
        self.sources.join("git").join(kind).join(&hash[..16])
    }

    /// The directory the files of `commit` of `url` are in, once checked
    /// out.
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
        place(&db, |tmp| git.init_bare(tmp)).map_err(|f| failed(wanted, f))?;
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
        let db = self.database(&git, wanted)?;
        // Where each reference is kept in the bare repository, and what
        // fetches it there.
        let (local, refspecs): (String, Vec<String>) = match reference {
            GitReference::Tag(tag) => (
                format!("refs/tags/{tag}"),
                vec![format!("+refs/tags/{tag}:refs/tags/{tag}")],
            ),
            GitReference::Branch(branch) => (
                format!("refs/remotes/origin/{branch}"),
                vec![format!("+refs/heads/{branch}:refs/remotes/origin/{branch}")],
            ),
            GitReference::DefaultBranch => (
                "refs/remotes/origin/HEAD".to_owned(),
                vec!["+HEAD:refs/remotes/origin/HEAD".to_owned()],
            ),
            GitReference::Rev(rev) => (rev.clone(), everything()),
        };
        if self.network == Network::Online {
            shell.status("Fetching", format!("{} ({})", wanted.name, wanted.url));
            let refspecs: Vec<&str> = refspecs.iter().map(String::as_str).collect();
            git.fetch(&db, wanted.url, &refspecs)
                .map_err(|f| failed(wanted, f))?;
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
        let db = self.database(&git, wanted)?;
        if git.commit_of(&db, commit).is_none() {
            if self.network == Network::Offline {
                return Err(not_cached(wanted));
            }
            shell.status("Fetching", format!("{} ({})", wanted.name, wanted.url));
            let mut refspecs = everything();
            refspecs.push(commit.to_owned());
            let refspecs: Vec<&str> = refspecs.iter().map(String::as_str).collect();
            // A server may refuse a commit asked for by its hash; the
            // branches and tags may still hold it.
            if git.fetch(&db, wanted.url, &refspecs).is_err() {
                git.fetch(&db, wanted.url, &refspecs[..2])
                    .map_err(|f| failed(wanted, f))?;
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
        place(&dir, |tmp| git.checkout(&db, commit, tmp)).map_err(|f| failed(wanted, f))?;
        Ok(dir)
    }
}

/// Every branch and tag of a remote.
fn everything() -> Vec<String> {
    vec![
        "+refs/heads/*:refs/remotes/origin/*".to_owned(),
        "+refs/tags/*:refs/tags/*".to_owned(),
    ]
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
fn place(dir: &Path, make: impl FnOnce(&Path) -> Result<(), Failed>) -> Result<(), Failed> {
    let io = |what: &str, e: std::io::Error| Failed {
        command: format!("{what} {}", dir.display()),
        output: e.to_string(),
    };
    let parent = dir.parent().expect("a cache directory has a parent");
    std::fs::create_dir_all(parent).map_err(|e| io("creating the parent of", e))?;
    let name = dir.file_name().expect("a cache directory has a name");
    let mut tmp_name = name.to_owned();
    tmp_name.push(format!(".tmp-{}", std::process::id()));
    let tmp = parent.join(tmp_name);
    // What an earlier run of this process id left.
    let _ = std::fs::remove_dir_all(&tmp);
    let made = make(&tmp);
    if let Err(failed) = made {
        let _ = std::fs::remove_dir_all(&tmp);
        return Err(failed);
    }
    if let Err(e) = std::fs::rename(&tmp, dir) {
        let _ = std::fs::remove_dir_all(&tmp);
        // Another process placed it first.
        if !dir.is_dir() {
            return Err(io("placing", e));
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
        help: Some("run the command without --offline to fetch it".to_owned()),
    }
}

/// The error for a git command that failed while fetching `wanted`, with
/// git's own output.
fn failed(wanted: &Wanted<'_>, failed: Failed) -> ConfigError {
    ConfigError {
        message: format!(
            "could not fetch `{}` from {}: `{}` failed\n{}",
            wanted.name, wanted.url, failed.command, failed.output
        ),
        location: None,
        help: Some("check the URL, and that git can reach it".to_owned()),
    }
}
