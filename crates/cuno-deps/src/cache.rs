//! Fetched sources in `sources/` of the cuno home
//! (`docs/en/specs/dependencies.md`, "Fetching and the cache"): a bare
//! repository per Git URL and a directory per commit, and a directory per
//! archive, named by its SHA-256; each made in a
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
    /// What downloads an archive, or why there is nothing that can.
    download: Result<&'a dyn cuno_fetch::Fetch, String>,
}

/// The kinds of archive cuno extracts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Archive {
    Zip,
    TarGz,
}

/// The kind of archive `url` names, by the end of its path (before any `?`
/// or `#`), if it is one cuno extracts.
fn archive_of(url: &str) -> Option<Archive> {
    let path = url
        .split(['?', '#'])
        .next()
        .unwrap_or(url)
        .to_ascii_lowercase();
    if path.ends_with(".zip") {
        Some(Archive::Zip)
    } else if path.ends_with(".tar.gz") {
        Some(Archive::TarGz)
    } else {
        None
    }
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
    pub fn new(
        home: &Path,
        network: Network,
        env: &'a Env,
        runner: &'a dyn Runner,
        download: Result<&'a dyn cuno_fetch::Fetch, String>,
    ) -> Cache<'a> {
        Cache {
            sources: home.join("sources"),
            network,
            env,
            runner,
            download,
        }
    }

    /// The directory of the package in the archive `wanted` names, the
    /// directory the archive was extracted into, and the archive's SHA-256: `recorded`, the one `Cuno.lock` holds, when it is
    /// cached; otherwise downloaded, checked against `recorded`, extracted
    /// and placed. A package in the archive's only directory is the one
    /// used when its top level has no `Cuno.toml`.
    pub fn archive(
        &self,
        wanted: &Wanted<'_>,
        recorded: Option<&str>,
        shell: &mut Shell,
    ) -> Result<(PathBuf, PathBuf, String), ConfigError> {
        if archive_of(wanted.url).is_none() {
            return Err(ConfigError {
                message: format!("{} is not a .zip or .tar.gz archive", wanted.url),
                location: None,
                help: Some("cuno reads .zip and .tar.gz archives".to_owned()),
            });
        }
        let url_dir = self.sources.join("url");
        let dir_of = |sha256: &str| url_dir.join(&sha256[..16]);
        if let Some(sha256) = recorded
            && holds(&dir_of(sha256), sha256)?
        {
            let dir = dir_of(sha256);
            return Ok((package_in(&dir), dir, sha256.to_owned()));
        }
        if self.network == Network::Offline {
            return Err(not_cached(wanted));
        }
        let download = self.download.as_ref().map_err(|why| ConfigError {
            message: format!("cannot fetch `{}` from {}: {why}", wanted.name, wanted.url),
            location: None,
            help: None,
        })?;
        std::fs::create_dir_all(&url_dir).map_err(|e| unwritable(&url_dir, &e))?;
        let file = url_dir.join(format!("download-{}", std::process::id()));
        shell.status("Fetching", format!("{} ({})", wanted.name, wanted.url));
        let result = (|| {
            download
                .download(wanted.url, &file)
                .map_err(|e| ConfigError {
                    message: format!("could not fetch `{}` from {}: {e}", wanted.name, wanted.url),
                    location: None,
                    help: Some("check the URL, and that it can be reached".to_owned()),
                })?;
            let sha256 = cuno_fetch::sha256(&file).map_err(|e| ConfigError {
                message: e.to_string(),
                location: None,
                help: None,
            })?;
            if let Some(recorded) = recorded
                && recorded != sha256
            {
                return Err(ConfigError {
                    message: format!(
                        "{} no longer matches Cuno.lock (sha256 {recorded} expected, {sha256} found)",
                        wanted.url
                    ),
                    location: None,
                    help: Some(format!(
                        "run cuno update {} if the change is expected",
                        wanted.name
                    )),
                });
            }
            let dir = dir_of(&sha256);
            if !holds(&dir, &sha256)? {
                place(&dir, &sha256, |tmp| self.extract(wanted, &file, tmp))?;
            }
            Ok((package_in(&dir), dir, sha256))
        })();
        let _ = std::fs::remove_file(&file);
        result
    }

    /// Extracts `archive` into the new directory `into` with Windows' own
    /// `tar`, which reads both kinds and writes nothing outside `into`.
    /// The variables that change what `tar` does are not passed to it.
    fn extract(&self, wanted: &Wanted<'_>, archive: &Path, into: &Path) -> Result<(), ConfigError> {
        std::fs::create_dir_all(into).map_err(|e| unwritable(into, &e))?;
        let root = self
            .env
            .set_value("SystemRoot")
            .map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
        let tar = root.join(r"System32\tar.exe");
        let env = self
            .env
            .without(&["TAR_READER_OPTIONS", "TAR_WRITER_OPTIONS", "TAR_OPTIONS"]);
        let args: [&std::ffi::OsStr; 4] = [
            "-xf".as_ref(),
            archive.as_os_str(),
            "-C".as_ref(),
            into.as_os_str(),
        ];
        match self.runner.run_in(&tar, &args, &env, into) {
            Ok(out) if out.success => Ok(()),
            Ok(out) => Err(ConfigError {
                message: format!(
                    "could not extract `{}` from {}\n{}",
                    wanted.name,
                    wanted.url,
                    String::from_utf8_lossy(&[out.stdout, out.stderr].concat()).trim_end()
                ),
                location: None,
                help: Some("check that the URL serves the archive it names".to_owned()),
            }),
            Err(e) => Err(ConfigError {
                message: format!("cannot run {}: {e}", tar.display()),
                location: None,
                help: None,
            }),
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
        if holds(&db, wanted.url)? {
            return Ok(db);
        }
        if self.network == Network::Offline {
            return Err(not_cached(wanted));
        }
        place(&db, wanted.url, |tmp| {
            git.init_bare(tmp).map_err(|f| failed(wanted, f))
        })?;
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
        if holds(&dir, commit)? {
            return Ok(dir);
        }
        let git = self.git(wanted)?;
        let _only_us = self.exclusive(wanted)?;
        // Another process may have placed it while this one waited.
        if holds(&dir, commit)? {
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
        place(&dir, commit, |tmp| {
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

/// The package directory in an extracted archive: its top level when that
/// has a `Cuno.toml`, else its only directory, as GitHub's archives are
/// made; else the top level, which the resolution then reports.
fn package_in(dir: &Path) -> PathBuf {
    if dir.join(cuno_manifest::MANIFEST).is_file() {
        return dir.to_owned();
    }
    let entries: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|r| r.filter_map(|e| e.ok().map(|e| e.path())).collect())
        .unwrap_or_default();
    match entries.as_slice() {
        [only] if only.is_dir() => only.clone(),
        _ => dir.to_owned(),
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

/// The file beside a cache directory holding the full id it was made for:
/// its directory is named by a prefix only, which two ids can share
/// (`dependencies.md`, "Fetching and the cache").
fn id_file(dir: &Path) -> PathBuf {
    let mut name = dir.as_os_str().to_owned();
    name.push(".id");
    PathBuf::from(name)
}

/// Whether `dir` is in the cache, made for `id`. One made for another id
/// whose prefix is the same, or with no id beside it, is an error: it is
/// never used for this one.
fn holds(dir: &Path, id: &str) -> Result<bool, ConfigError> {
    if !dir.is_dir() {
        return Ok(false);
    }
    match std::fs::read_to_string(id_file(dir)) {
        Ok(made_for) if made_for == id => Ok(true),
        _ => Err(ConfigError {
            message: format!(
                "the cache holds something other than {id} at {}",
                dir.display()
            ),
            location: None,
            help: Some(format!("remove {} and build again", dir.display())),
        }),
    }
}

/// Makes `dir` for `id` with `make`, in a temporary directory beside it
/// renamed into place, with `id` written beside it first: a process that
/// stops halfway leaves only the temporary one, and of two processes making
/// the same directory, the first placed is kept.
fn place(
    dir: &Path,
    id: &str,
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
    if !dir.is_dir() {
        std::fs::write(id_file(dir), id).map_err(|e| unwritable(&id_file(dir), &e))?;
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

#[cfg(test)]
mod tests {
    use super::*;

    /// A cache directory is used only for the full id it was made for: one
    /// made for another id with the same prefix, or with no id beside it,
    /// is an error, never what was asked for.
    ///
    /// Mutation: decide a hit by the directory alone, or write no id; this
    /// test fails.
    #[test]
    fn a_cache_directory_holds_one_id() {
        let dir = tempfile::tempdir().unwrap();
        let placed = dir.path().join("abcd");
        assert!(!holds(&placed, "abcd1").unwrap());
        place(&placed, "abcd1", |tmp| {
            std::fs::create_dir_all(tmp).map_err(|e| unwritable(tmp, &e))
        })
        .unwrap();
        assert!(holds(&placed, "abcd1").unwrap());
        let other = holds(&placed, "abcd2").unwrap_err();
        assert!(
            other
                .message
                .starts_with("the cache holds something other than abcd2"),
            "{}",
            other.message
        );
        std::fs::remove_file(id_file(&placed)).unwrap();
        assert!(holds(&placed, "abcd1").is_err());
    }

    /// An archive's kind is the end of its URL's path, in any case, with a
    /// query or fragment after it; anything else is no kind cuno extracts.
    ///
    /// Mutation: read the kind from the whole URL, compare the case, or
    /// accept another ending; this test fails.
    #[test]
    fn an_archive_is_known_by_its_path() {
        for (url, kind) in [
            ("https://x/f-1.0.zip", Some(Archive::Zip)),
            ("https://x/F-1.0.ZIP", Some(Archive::Zip)),
            ("https://x/f.tar.gz?token=1", Some(Archive::TarGz)),
            ("file:///C:/m/f.tar.gz#top", Some(Archive::TarGz)),
            ("https://x/f.zip/download", None),
            ("https://x/f.tgz", None),
            ("https://x/f.7z", None),
            ("https://x/download?file=f.zip", None),
        ] {
            assert_eq!(archive_of(url), kind, "{url}");
        }
    }
}
