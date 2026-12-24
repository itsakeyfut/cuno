//! Fetched sources in `sources/` of the cuno home
//! (`docs/en/specs/dependencies.md`, "Fetching and the cache"): a bare
//! repository per Git URL, a directory per commit, and a directory per
//! archive, named by its SHA-256. Each directory is made in a temporary
//! directory beside it and renamed into place, so that nothing half-made is
//! ever used, and the full id it was made for is written beside it. Only
//! one process at a time works on a repository or places an archive.

use std::path::{Path, PathBuf};

use cuno_core::{Env, Shell};
use cuno_fetch::Sha256Digest;
use cuno_manifest::{ConfigError, GitReference};
use cuno_toolchain::Runner;

use crate::id::CommitId;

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
    /// Where the pinned tools a recipe builds with are put
    /// (`docs/en/specs/distribution.md`, "cuno home directory").
    tools: PathBuf,
    network: Network,
    /// The environment `git`, `tar` and `unzip` run with.
    env: &'a Env,
    runner: &'a dyn Runner,
    /// The host, which decides what extracts an archive and which pinned
    /// tools are fetched.
    fetch_host: cuno_core::HostOs,
    /// What downloads an archive, or why nothing can (no curl).
    downloader: Result<&'a dyn cuno_fetch::Fetch, String>,
}

/// The kinds of archive cuno extracts, recognized by the end of the URL's
/// path and checked against the archive's first bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ArchiveKind {
    Zip,
    TarGz,
}

impl ArchiveKind {
    /// The kind `url` names, by the end of its path (before any `?` or
    /// `#`), if it is one cuno extracts.
    fn of(url: &str) -> Option<ArchiveKind> {
        let path = url
            .split(['?', '#'])
            .next()
            .unwrap_or(url)
            .to_ascii_lowercase();
        if path.ends_with(".zip") {
            Some(ArchiveKind::Zip)
        } else if path.ends_with(".tar.gz") {
            Some(ArchiveKind::TarGz)
        } else {
            None
        }
    }

    /// Whether `start`, the first bytes of a file, are this kind's: a zip
    /// opens with `PK\x03\x04` (or `PK\x05\x06`, empty), a gzip with
    /// `1f 8b`. Anything else is refused even when `tar` could read it, so
    /// that a URL means the same on every host, whatever that host's `tar`
    /// reads.
    fn opens(self, start: &[u8]) -> bool {
        match self {
            ArchiveKind::Zip => {
                start.starts_with(b"PK\x03\x04") || start.starts_with(b"PK\x05\x06")
            }
            ArchiveKind::TarGz => start.starts_with(&[0x1f, 0x8b]),
        }
    }

    /// As an error names it.
    fn name(self) -> &'static str {
        match self {
            ArchiveKind::Zip => ".zip",
            ArchiveKind::TarGz => ".tar.gz",
        }
    }

    /// What extracts this kind on `host` (`dependencies.md`, "Fetching and
    /// the cache"): Windows' own `tar` reads both; elsewhere GNU `tar` reads
    /// no zip, so a zip is extracted with `unzip`.
    fn extractor(self, host: cuno_core::HostOs) -> Extractor {
        match (self, host) {
            (ArchiveKind::TarGz, _) | (ArchiveKind::Zip, cuno_core::HostOs::Windows) => {
                Extractor::Tar
            }
            (
                ArchiveKind::Zip,
                cuno_core::HostOs::Linux | cuno_core::HostOs::Macos | cuno_core::HostOs::Other(_),
            ) => Extractor::Unzip,
        }
    }
}

/// A program that extracts an archive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Extractor {
    /// The host's `tar` ([`cuno_fetch::system_tar`]).
    Tar,
    /// The `unzip` on `PATH` ([`cuno_fetch::system_unzip`]).
    Unzip,
}

/// Whether `name`, a member of an archive as listed, would be written
/// outside the directory it is extracted into: an absolute path, one with a
/// drive, or one with a `..` part, with either separator.
fn outside(name: &str) -> bool {
    name.starts_with(['/', '\\'])
        || name.as_bytes().get(1) == Some(&b':')
        || name.split(['/', '\\']).any(|part| part == "..")
}

/// The file listing the links left out when extracting into `into`. It
/// sits beside `into`, so that it is not mixed in with the archive's files.
fn exclusions_file(into: &Path) -> PathBuf {
    let mut name = into.as_os_str().to_owned();
    name.push(".links");
    PathBuf::from(name)
}

/// The symbolic links an archive holds, by name: each line of `verbose`
/// (`tar -tvf`) beginning `l` is a link, whose name is the same line of
/// `names` (`tar -tf`), which lists in the same order. Returns `Err` with
/// the name of a link that cannot be excluded by its own name: one that
/// `tar` would read as a pattern, or one that `tar` does not list as it
/// is. `tar` lists a name outside printable ASCII in the console's code
/// page, and escapes a backslash or a newline in a name.
fn links_in(names: &str, verbose: &str) -> Result<Vec<String>, String> {
    let mut links = Vec::new();
    for (name, line) in names.lines().zip(verbose.lines()) {
        if line.starts_with('l') {
            let listed_as_is = name.chars().all(|c| matches!(c, ' '..='~'));
            if !listed_as_is || name.contains(['*', '?', '[', '\\']) {
                return Err(name.to_owned());
            }
            links.push(name.to_owned());
        }
    }
    Ok(links)
}

/// One dependency fetched from a URL, as the errors and the status lines
/// name it.
pub struct Wanted<'a> {
    /// Its key in `[dependencies]`: empty while it is not known yet, when
    /// `cuno add` fetches a source to learn the package in it.
    pub name: &'a str,
    /// Where it comes from, as written.
    pub url: &'a str,
}

impl Wanted<'_> {
    /// As an error says what is fetched: `` `<name>` from <source> ``, or the
    /// source alone while the name is not known yet.
    fn what(&self) -> String {
        if self.name.is_empty() {
            self.url.to_owned()
        } else {
            format!("`{}` from {}", self.name, self.url)
        }
    }

    /// As the not-in-the-cache error names it: `` `<name>` (<source>) ``,
    /// or the source alone while the name is not known yet.
    fn shown_quoted(&self) -> String {
        if self.name.is_empty() {
            self.url.to_owned()
        } else {
            format!("`{}` ({})", self.name, self.url)
        }
    }

    /// As the `Fetching` line shows it: `<name> (<source>)`, or the source
    /// alone while the name is not known yet.
    pub fn shown(&self) -> String {
        if self.name.is_empty() {
            self.url.to_owned()
        } else {
            format!("{} ({})", self.name, self.url)
        }
    }
}

/// An archive in the cache.
#[derive(Clone)]
pub struct Archived {
    /// The directory of the package in it.
    pub package: PathBuf,
    /// The directory it was extracted into, which a path dependency inside
    /// it is recorded from (`dependencies.md`, "`Cuno.lock`").
    pub root: PathBuf,
    /// The SHA-256 of the archive as downloaded.
    pub sha256: Sha256Digest,
}

impl<'a> Cache<'a> {
    /// The cache under `home`, the cuno home.
    pub fn new(
        home: &Path,
        network: Network,
        env: &'a Env,
        runner: &'a dyn Runner,
        fetch_host: cuno_core::HostOs,
        downloader: Result<&'a dyn cuno_fetch::Fetch, String>,
    ) -> Cache<'a> {
        Cache {
            sources: home.join("sources"),
            tools: home.join("tools"),
            network,
            env,
            runner,
            fetch_host,
            downloader,
        }
    }

    /// Whether the archive whose SHA-256 is `sha256` is in the cache.
    pub fn holds_archive(&self, sha256: &Sha256Digest) -> Result<bool, ConfigError> {
        holds(
            &self.sources.join("url").join(sha256.short()),
            CacheId::Archive(sha256),
        )
    }

    /// The archive `wanted` names, in the cache. When the archive with the
    /// expected SHA-256 is already cached, it is used as it is. Otherwise it
    /// is downloaded, which `Offline` refuses; an archive whose SHA-256 is
    /// not the expected one is an error, never a new record. The download is
    /// then checked, extracted and placed under `sources/url/`, one process
    /// at a time.
    pub fn fetch_archive(
        &self,
        wanted: &Wanted<'_>,
        expected: Option<Expected<'_>>,
        shell: &mut Shell,
    ) -> Result<Archived, ConfigError> {
        let recorded = expected.as_ref().map(Expected::sha256);
        let Some(kind) = ArchiveKind::of(wanted.url) else {
            return Err(ConfigError {
                message: format!("{} is not a .zip or .tar.gz archive", wanted.url),
                location: None,
                help: Some("cuno reads .zip and .tar.gz archives".to_owned()),
                quoted: Vec::new(),
            });
        };
        let url_dir = self.sources.join("url");
        let dir_of = |sha256: &Sha256Digest| url_dir.join(sha256.short());
        let archived = |sha256: &Sha256Digest| Archived {
            package: package_in(&dir_of(sha256)),
            root: dir_of(sha256),
            sha256: sha256.clone(),
        };
        if let Some(sha256) = recorded
            && holds(&dir_of(sha256), CacheId::Archive(sha256))?
        {
            return Ok(archived(sha256));
        }
        if self.network == Network::Offline {
            return Err(not_cached(wanted));
        }
        let downloader = self.downloader.as_ref().map_err(|why| ConfigError {
            message: format!("cannot fetch {}: {why}", wanted.what()),
            location: None,
            help: None,
            quoted: Vec::new(),
        })?;
        std::fs::create_dir_all(&url_dir).map_err(|e| unwritable(&url_dir, e))?;
        // A name of this download's own, so that no other download, in this
        // process or another, writes or removes it.
        let file = tempfile_in(&url_dir)?;
        shell.status("Fetching", wanted.shown());
        // A URL dependency's archive is fetched before its name is known.
        let name = if wanted.name.is_empty() {
            wanted.url
        } else {
            wanted.name
        };
        download_showing(*downloader, name, wanted.url, &file.path(), shell).map_err(|e| {
            ConfigError {
                message: format!("could not fetch {}: {e}", wanted.what()),
                location: None,
                help: Some("check the URL, and that it can be reached".to_owned()),
                quoted: Vec::new(),
            }
        })?;
        let sha256 = cuno_fetch::sha256(&file.path()).map_err(|e| ConfigError {
            message: e.to_string(),
            location: None,
            help: None,
            quoted: Vec::new(),
        })?;
        match &expected {
            Some(Expected::Locked(recorded)) if **recorded != sha256 => {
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
                    quoted: Vec::new(),
                });
            }
            // Nothing is extracted or built from it (`dependencies.md`, "The
            // index and recipes").
            Some(Expected::Recipe {
                sha256: want,
                version,
            }) if **want != sha256 => {
                return Err(ConfigError {
                    message: format!(
                        "the source of `{}` v{version} from {} does not match the recipe's sha256",
                        wanted.name, wanted.url
                    ),
                    location: None,
                    help: None,
                    quoted: Vec::new(),
                });
            }
            Some(Expected::Locked(_) | Expected::Recipe { .. }) | None => {}
        }
        let mut start = [0u8; 4];
        let read = std::fs::File::open(file.path())
            .and_then(|mut f| std::io::Read::read(&mut f, &mut start))
            .unwrap_or(0);
        if !kind.opens(&start[..read]) {
            return Err(ConfigError {
                message: format!(
                    "{} is not a {} archive: what it serves does not start as one",
                    wanted.url,
                    kind.name()
                ),
                location: None,
                help: Some("check that the URL serves the archive it names".to_owned()),
                quoted: Vec::new(),
            });
        }
        let dir = dir_of(&sha256);
        let _only_us = exclusive(&dir, crate::GIT_TIMEOUT, &mut || {
            shell.status("Waiting", waiting_for(&wanted.shown()));
        })?;
        if !holds(&dir, CacheId::Archive(&sha256))? {
            place(&dir, CacheId::Archive(&sha256), |tmp| {
                self.extract(wanted, kind, &file.path(), tmp)
            })?;
        }
        Ok(archived(&sha256))
    }

    /// Runs `extractor` with `args`, without the variables that change
    /// what it does, and returns its standard output.
    fn run_extractor(
        &self,
        wanted: &Wanted<'_>,
        extractor: Extractor,
        args: &[&std::ffi::OsStr],
        cwd: &Path,
    ) -> Result<Vec<u8>, ConfigError> {
        let missing = |e: &dyn std::fmt::Display, help: &str| ConfigError {
            message: format!("cannot extract {}: {e}", wanted.what()),
            location: None,
            help: Some(help.to_owned()),
            quoted: Vec::new(),
        };
        let (program, env) = match extractor {
            Extractor::Tar => (
                cuno_fetch::system_tar(self.env, self.fetch_host)
                    .map_err(|e| missing(&e, cuno_fetch::TAR_HELP))?,
                cuno_core::child::child_env(self.env, cuno_core::child::Child::Tar).env,
            ),
            Extractor::Unzip => (
                cuno_fetch::system_unzip(self.env, self.fetch_host)
                    .map_err(|e| missing(&e, cuno_fetch::UNZIP_HELP))?,
                cuno_core::child::child_env(self.env, cuno_core::child::Child::Unzip).env,
            ),
        };
        match self.runner.run_in(&program, args, &env, cwd) {
            Ok(out) if out.success => Ok(out.stdout),
            Ok(out) => Err(ConfigError {
                message: format!(
                    "could not extract {}\n{}",
                    wanted.what(),
                    String::from_utf8_lossy(&[out.stdout, out.stderr].concat()).trim_end()
                ),
                location: None,
                help: Some("check that the URL serves the archive it names".to_owned()),
                quoted: Vec::new(),
            }),
            Err(e) => Err(ConfigError {
                message: format!("cannot run {}: {e}", program.display()),
                location: None,
                help: None,
                quoted: Vec::new(),
            }),
        }
    }

    /// Extracts `file`, a `kind` archive, into the new directory `into`
    /// (`dependencies.md`, "Fetching and the cache"). Names that differ only
    /// in case are refused first, since Windows would keep one of them in
    /// place of the other. For `unzip`, a name outside `into` is refused too;
    /// `tar` refuses one itself. Times are not restored (`tar -m`,
    /// `unzip -DD`), so that a file dated in the future is not built again on
    /// every build.
    fn extract(
        &self,
        wanted: &Wanted<'_>,
        kind: ArchiveKind,
        file: &Path,
        into: &Path,
    ) -> Result<(), ConfigError> {
        std::fs::create_dir_all(into).map_err(|e| unwritable(into, e))?;
        let extractor = kind.extractor(self.fetch_host);
        let file = file.as_os_str();
        let list: [&std::ffi::OsStr; 2] = match extractor {
            Extractor::Tar => ["-tf".as_ref(), file],
            // Only the names from `zipinfo`, one per line.
            Extractor::Unzip => ["-Z1".as_ref(), file],
        };
        let listed = self.run_extractor(wanted, extractor, &list, into)?;
        let mut seen = std::collections::BTreeMap::new();
        for name in String::from_utf8_lossy(&listed).lines() {
            if extractor == Extractor::Unzip && outside(name) {
                return Err(ConfigError {
                    message: format!(
                        "{} holds {name}, which would be extracted outside its directory",
                        wanted.url
                    ),
                    location: None,
                    help: Some("cuno cannot use this archive".to_owned()),
                    quoted: Vec::new(),
                });
            }
            let name = name.trim_end_matches(['/', '\\']);
            let folded = name.replace('\\', "/").to_lowercase();
            if let Some(other) = seen.insert(folded, name.to_owned())
                && other != name
            {
                return Err(ConfigError {
                    message: format!(
                        "{} holds both {other} and {name}, which Windows cannot tell apart",
                        wanted.url
                    ),
                    location: None,
                    help: Some("cuno cannot use this archive on Windows".to_owned()),
                    quoted: Vec::new(),
                });
            }
        }
        // Windows' `tar` cannot create a link, and fails the whole
        // extraction on one, so links are left out on Windows
        // (`dependencies.md`, "Fetching and the cache").
        let mut excluded: Vec<std::ffi::OsString> = Vec::new();
        if extractor == Extractor::Tar && self.fetch_host == cuno_core::HostOs::Windows {
            let verbose = self.run_extractor(wanted, extractor, &["-tvf".as_ref(), file], into)?;
            let links = links_in(
                &String::from_utf8_lossy(&listed),
                &String::from_utf8_lossy(&verbose),
            )
            .map_err(|name| ConfigError {
                message: format!(
                    "{} holds the link {name}, which cuno cannot leave out on Windows",
                    wanted.url
                ),
                location: None,
                help: Some("cuno cannot use this archive on Windows".to_owned()),
                quoted: Vec::new(),
            })?;
            if !links.is_empty() {
                // The names go in a file: hundreds of them would exceed the
                // command line's length limit.
                let list = exclusions_file(into);
                let text: String = links.iter().map(|l| format!("{l}\n")).collect();
                std::fs::write(&list, text).map_err(|e| unwritable(&list, e))?;
                excluded.push("-X".into());
                excluded.push(list.into_os_string());
            }
        }
        let into_dir = into.as_os_str();
        let mut tar: Vec<&std::ffi::OsStr> = vec!["-xmf".as_ref(), file, "-C".as_ref(), into_dir];
        tar.extend(excluded.iter().map(|e| e.as_os_str()));
        let extract: &[&std::ffi::OsStr] = match extractor {
            Extractor::Tar => &tar,
            Extractor::Unzip => &[
                "-q".as_ref(),
                "-o".as_ref(),
                "-DD".as_ref(),
                file,
                "-d".as_ref(),
                into_dir,
            ],
        };
        let extracted = self
            .run_extractor(wanted, extractor, extract, into)
            .map(drop);
        if !excluded.is_empty() {
            let _ = std::fs::remove_file(exclusions_file(into));
        }
        extracted
    }

    /// `sources/git/<kind>/<first 16 digits of the SHA-256 of the URL>`.
    fn repository_dir(&self, kind: &str, url: &str) -> PathBuf {
        let hash = cuno_fetch::sha256_bytes(url.as_bytes());
        self.sources.join("git").join(kind).join(hash.short())
    }

    /// The directory an archive whose SHA-256 is `sha256` is extracted into.
    pub fn archive_dir(&self, sha256: &Sha256Digest) -> PathBuf {
        self.sources.join("url").join(sha256.short())
    }

    /// The directory the files of `commit` of `url` are in once checked
    /// out.
    pub fn checkout_dir(&self, url: &str, commit: &CommitId) -> PathBuf {
        self.repository_dir("co", url).join(commit.short())
    }

    fn git(&self, wanted: &Wanted<'_>) -> Result<Git<'a>, ConfigError> {
        Git::find(self.env, self.fetch_host, self.runner).ok_or_else(|| ConfigError {
            message: format!(
                "git is needed to fetch {}, but it was not found",
                wanted.what()
            ),
            location: None,
            help: Some(
                "install Git (https://git-scm.com/downloads) and make sure it is on PATH"
                    .to_owned(),
            ),
            quoted: Vec::new(),
        })
    }

    /// The bare repository of `wanted`, made if it is missing and the
    /// network may be used.
    fn database(&self, git: &Git<'_>, wanted: &Wanted<'_>) -> Result<PathBuf, ConfigError> {
        let db = self.repository_dir("db", wanted.url);
        if holds(&db, CacheId::Repository(wanted.url))? {
            return Ok(db);
        }
        if self.network == Network::Offline {
            return Err(not_cached(wanted));
        }
        place(&db, CacheId::Repository(wanted.url), |tmp| {
            git.init_bare(tmp).map_err(|f| failed(wanted, f))
        })?;
        Ok(db)
    }

    /// The commit that `reference` of `wanted` names now: fetched from the
    /// remote, or, offline, as the cached repository last recorded it.
    pub fn resolve(
        &self,
        wanted: &Wanted<'_>,
        reference: &GitReference,
        shell: &mut Shell,
    ) -> Result<CommitId, ConfigError> {
        let git = self.git(wanted)?;
        let _only_us = self.exclusive(wanted, shell)?;
        let db = self.database(&git, wanted)?;
        let (local, refspecs) = refspecs(reference);
        if self.network == Network::Online {
            shell.status("Fetching", wanted.shown());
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
                    quoted: Vec::new(),
                },
            })
    }

    /// The directory holding the files of `commit` of `wanted`: checked out
    /// once, and fetched first when the cached repository lacks it.
    pub fn checkout(
        &self,
        wanted: &Wanted<'_>,
        commit: &CommitId,
        shell: &mut Shell,
    ) -> Result<PathBuf, ConfigError> {
        let dir = self.checkout_dir(wanted.url, commit);
        if holds(&dir, CacheId::Commit(commit))? {
            return Ok(dir);
        }
        let git = self.git(wanted)?;
        let _only_us = self.exclusive(wanted, shell)?;
        // Another process may have placed it while this one waited.
        if holds(&dir, CacheId::Commit(commit))? {
            return Ok(dir);
        }
        let db = self.database(&git, wanted)?;
        if git.commit_of(&db, commit.as_str()).is_none() {
            if self.network == Network::Offline {
                return Err(not_cached(wanted));
            }
            shell.status("Fetching", wanted.shown());
            let branches_and_tags = every_branch_and_tag();
            git.fetch(&db, wanted.url, &branches_and_tags)
                .map_err(|f| failed(wanted, f))?;
            // Not on any branch or tag: a server may still give it by its
            // hash, or refuse to.
            if git.commit_of(&db, commit.as_str()).is_none() {
                let _ = git.fetch(&db, wanted.url, &[commit.to_string()]);
            }
            if git.commit_of(&db, commit.as_str()).is_none() {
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
                    quoted: Vec::new(),
                });
            }
        }
        place(&dir, CacheId::Commit(commit), |tmp| {
            git.checkout(&db, commit, tmp)
                .map_err(|f| failed(wanted, f))
        })?;
        Ok(dir)
    }

    /// Holds the repository of `wanted` for this process until the guard
    /// is dropped: two processes fetching into one repository at once make
    /// git fail on Windows. The operating system releases the lock when a
    /// process ends, however it ends, so a stopped cuno never holds it.
    /// Waiting for another cuno is reported once (`dependencies.md`,
    /// "Fetching and the cache").
    fn exclusive(
        &self,
        wanted: &Wanted<'_>,
        shell: &mut Shell,
    ) -> Result<std::fs::File, ConfigError> {
        let db = self.repository_dir("db", wanted.url);
        // Offline, nothing is made: a repository that is not cached is an
        // error.
        if self.network == Network::Offline && !db.is_dir() {
            return Err(not_cached(wanted));
        }
        exclusive(&db, crate::GIT_TIMEOUT, &mut || {
            shell.status("Waiting", waiting_for(&wanted.shown()));
        })
    }
}

/// Holds the cache directory `dir` for this process until the guard is
/// dropped, through `<dir>.lock`, which the operating system releases
/// when a process ends, however it ends. `waiting` is called once if
/// another cuno holds it. A lock still held after `limit` is a separate
/// error that points at the other cuno, since the cuno home can be
/// written (`docs/en/specs/dependencies.md`, "Fetching and the cache").
fn exclusive(
    dir: &Path,
    limit: std::time::Duration,
    waiting: &mut dyn FnMut(),
) -> Result<std::fs::File, ConfigError> {
    cuno_core::held::hold_home_dir(dir, Some(limit), waiting).map_err(|e| {
        if cuno_core::held::is_held(&e.error) {
            ConfigError {
                message: format!(
                    "another cuno has held {} for over an hour",
                    e.path.display()
                ),
                location: None,
                help: Some(
                    "stop the other cuno if it is stuck; it lets go when it ends".to_owned(),
                ),
                quoted: Vec::new(),
            }
        } else {
            home_error(e)
        }
    })
}

/// Downloads `url` to `to` with `downloader` on a thread of its own, while
/// the calling thread shows on the progress line how much of `name` has
/// arrived, checked every 200 ms (`docs/en/specs/dependencies.md`,
/// "Fetching and the cache"). That amount is the size of `to`, which
/// [`cuno_fetch::Fetch::download`] writes as the download arrives. The
/// line is cleared when the download ends, and also before a panic in the
/// download is raised again here.
fn download_showing(
    downloader: &dyn cuno_fetch::Fetch,
    name: &str,
    url: &str,
    to: &Path,
    shell: &mut Shell,
) -> Result<(), cuno_fetch::FetchError> {
    let mut progress = cuno_core::progress::Progress::default();
    let result = std::thread::scope(|scope| {
        let running = scope.spawn(|| downloader.download(url, to));
        'shown: loop {
            // Four short sleeps rather than one, so that a finished download
            // does not wait long for the next check.
            for _ in 0..4 {
                if running.is_finished() {
                    break 'shown;
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            let bytes = std::fs::metadata(to).map_or(0, |m| m.len());
            progress.fetching(name, bytes);
            shell.progress(progress.line(shell.width()));
        }
        match running.join() {
            Ok(result) => result,
            // Cleared so that the line does not remain beside the panic's
            // message.
            Err(panic) => {
                shell.progress(None);
                std::panic::resume_unwind(panic)
            }
        }
    });
    shell.progress(None);
    result
}

/// The `Waiting` line's text for `what`, which another cuno is fetching
/// (`docs/en/specs/dependencies.md`, "Fetching and the cache").
fn waiting_for(what: &str) -> String {
    format!("for {what}, which another cuno is fetching")
}

/// A directory of its own in `dir` for one download, removed when dropped.
fn tempfile_in(dir: &Path) -> Result<DownloadFile, ConfigError> {
    let tmp = tempfile::Builder::new()
        .prefix("download-")
        .tempdir_in(dir)
        .map_err(|e| unwritable(dir, e))?;
    Ok(DownloadFile(tmp))
}

/// Where one download is written, in a directory of its own.
struct DownloadFile(tempfile::TempDir);

impl DownloadFile {
    fn path(&self) -> PathBuf {
        self.0.path().join("archive")
    }
}

/// The package directory in an extracted archive: its top level when that
/// has a `Cuno.toml`, else its only directory, as GitHub's archives are
/// made; else the top level, which the resolution then reports. A vendored
/// copy's record beside that directory is not counted.
pub(crate) fn package_in(dir: &Path) -> PathBuf {
    if dir.join(cuno_manifest::MANIFEST).is_file() {
        return dir.to_owned();
    }
    let entries: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|r| r.filter_map(|e| e.ok().map(|e| e.path())).collect())
        .unwrap_or_default();
    let entries: Vec<PathBuf> = entries
        .into_iter()
        .filter(|e| e.file_name().is_none_or(|n| n != crate::vendor::RECORD))
        .collect();
    match entries.as_slice() {
        [only] if only.is_dir() => only.clone(),
        _ => dir.to_owned(),
    }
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

/// What a cache directory is made for, as its `.id` file records it.
#[derive(Clone, Copy)]
enum CacheId<'i> {
    /// A bare repository, by its URL as written.
    Repository(&'i str),
    /// A checkout, by its commit.
    Commit(&'i CommitId),
    /// An extracted archive, by its SHA-256.
    Archive(&'i Sha256Digest),
}

impl CacheId<'_> {
    /// What the `.id` file holds.
    fn as_str(&self) -> &str {
        match self {
            CacheId::Repository(url) => url,
            CacheId::Commit(commit) => commit.as_str(),
            CacheId::Archive(sha256) => sha256.as_str(),
        }
    }

    /// Whether `recorded`, an `.id` file's text, is this. A commit or a
    /// SHA-256 is the same value in either case, and the directory it
    /// names is found under either case on Windows, so one recorded in
    /// upper case (as cuno wrote it from an upper-case `Cuno.lock` before
    /// commits were lower-cased) is this one, not something else. A URL is
    /// compared as written.
    fn is(&self, recorded: &str) -> bool {
        match self {
            CacheId::Repository(url) => recorded == *url,
            CacheId::Commit(_) | CacheId::Archive(_) => {
                recorded.eq_ignore_ascii_case(self.as_str())
            }
        }
    }
}

impl std::fmt::Display for CacheId<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The SHA-256 a downloaded archive must have, and where that value comes
/// from.
#[derive(Clone, Copy)]
pub enum Expected<'e> {
    /// The SHA-256 `Cuno.lock` records.
    Locked(&'e Sha256Digest),
    /// The SHA-256 a recipe gives for `version`.
    Recipe {
        /// The archive's SHA-256.
        sha256: &'e Sha256Digest,
        /// The version of the recipe it is the source of.
        version: &'e str,
    },
}

impl Expected<'_> {
    /// The SHA-256 it must have.
    fn sha256(&self) -> &Sha256Digest {
        match self {
            Expected::Locked(sha256) | Expected::Recipe { sha256, .. } => sha256,
        }
    }
}

/// A tool cuno fetches at a pinned version to build recipes with
/// (`docs/en/specs/dependencies.md`, "Building").
pub struct Pinned {
    /// Its name, as shown.
    pub name: &'static str,
    /// Its version.
    pub version: &'static str,
    /// Its official archive.
    pub url: &'static str,
    /// The archive's SHA-256, as its maker publishes it.
    pub sha256: &'static str,
    /// The executable, `/`-separated, within the extracted archive.
    pub exe: &'static str,
}

/// The CMake and Ninja a recipe builds with on one host.
pub struct PinnedTools {
    /// CMake, whose archive's SHA-256 Kitware publishes beside it
    /// (`cmake-<version>-SHA-256.txt`).
    pub cmake: &'static Pinned,
    /// Ninja, CMake's generator here, whose archive's SHA-256 is the
    /// GitHub release asset's digest.
    pub ninja: &'static Pinned,
}

const WINDOWS_TOOLS: PinnedTools = PinnedTools {
    cmake: &Pinned {
        name: "CMake",
        version: "4.5.1",
        url: "https://github.com/Kitware/CMake/releases/download/v4.5.1/cmake-4.5.1-windows-x86_64.zip",
        sha256: "bfe6eadb245dc8213e0d3feea316b520cb2aae92f5667ffd76059ba6b05c430c",
        exe: "cmake-4.5.1-windows-x86_64/bin/cmake.exe",
    },
    ninja: &Pinned {
        name: "Ninja",
        version: "1.13.2",
        url: "https://github.com/ninja-build/ninja/releases/download/v1.13.2/ninja-win.zip",
        sha256: "07fc8261b42b20e71d1720b39068c2e14ffcee6396b76fb7a795fb460b78dc65",
        exe: "ninja.exe",
    },
};

const LINUX_TOOLS: PinnedTools = PinnedTools {
    cmake: &Pinned {
        name: "CMake",
        version: "4.5.1",
        url: "https://github.com/Kitware/CMake/releases/download/v4.5.1/cmake-4.5.1-linux-x86_64.tar.gz",
        sha256: "83b71181fb62b4fe8f26067a9321448572e7a43bd04ff6c7f54a24c33698f16d",
        exe: "cmake-4.5.1-linux-x86_64/bin/cmake",
    },
    ninja: &Pinned {
        name: "Ninja",
        version: "1.13.2",
        url: "https://github.com/ninja-build/ninja/releases/download/v1.13.2/ninja-linux.zip",
        sha256: "5749cbc4e668273514150a80e387a957f933c6ed3f5f11e03fb30955e2bbead6",
        exe: "ninja",
    },
};

const MACOS_TOOLS: PinnedTools = PinnedTools {
    cmake: &Pinned {
        name: "CMake",
        version: "4.5.1",
        url: "https://github.com/Kitware/CMake/releases/download/v4.5.1/cmake-4.5.1-macos-universal.tar.gz",
        sha256: "e1fb288543e4eb2a410e385ecebc64323bda51f0205782f2b094ccd5d572ca2d",
        exe: "cmake-4.5.1-macos-universal/CMake.app/Contents/bin/cmake",
    },
    ninja: &Pinned {
        name: "Ninja",
        version: "1.13.2",
        url: "https://github.com/ninja-build/ninja/releases/download/v1.13.2/ninja-mac.zip",
        sha256: "c99048673aa765960a99cf10c6ddb9f1fad506099ff0a0e137ad8960a88f321b",
        exe: "ninja",
    },
};

/// The CMake and Ninja a recipe builds with on `host`: each system's own
/// official archives (`docs/en/specs/dependencies.md`, "Building"). A host
/// with none is an error naming it.
fn pinned_tools(host: cuno_core::HostOs) -> Result<&'static PinnedTools, ConfigError> {
    match host {
        cuno_core::HostOs::Windows => Ok(&WINDOWS_TOOLS),
        cuno_core::HostOs::Linux => Ok(&LINUX_TOOLS),
        cuno_core::HostOs::Macos => Ok(&MACOS_TOOLS),
        cuno_core::HostOs::Other(os) => Err(no_pinned_tools(os)),
    }
}

/// The error for a host for which cuno has no CMake and Ninja.
fn no_pinned_tools(os: &str) -> ConfigError {
    ConfigError {
        message: format!("cuno has no CMake and Ninja to build a recipe with on {os}"),
        location: None,
        help: Some("recipes build on Windows, Linux and macOS".to_owned()),
        quoted: Vec::new(),
    }
}

impl Cache<'_> {
    /// The CMake and Ninja a recipe builds with on this host.
    pub fn pinned_tools(&self) -> Result<&'static PinnedTools, ConfigError> {
        pinned_tools(self.fetch_host)
    }

    /// Where `pinned` is kept, whether it is there yet or not.
    fn tool_dir(&self, pinned: &Pinned) -> PathBuf {
        (self.tools).join(format!(
            "{}-{}",
            pinned.name.to_ascii_lowercase(),
            pinned.version
        ))
    }

    /// The executable of `pinned` once it is kept, for a build that fetches
    /// it before it runs; resolving does not fetch it, so a command that
    /// builds nothing needs no tool (`docs/en/specs/dependencies.md`,
    /// "Building").
    pub fn tool_exe(&self, pinned: &Pinned) -> PathBuf {
        cuno_core::paths::lexical(&self.tool_dir(pinned).join(pinned.exe))
    }

    /// The executable of `pinned`, fetched into the cuno home's `tools/`
    /// the first time, checked by its SHA-256; one there is used as it is,
    /// whatever is installed (`docs/en/specs/dependencies.md`, "Building").
    pub fn tool(&self, pinned: &Pinned, shell: &mut Shell) -> Result<PathBuf, ConfigError> {
        let sha256 = Sha256Digest::parse(pinned.sha256).expect("a pinned SHA-256 is one");
        let dir = self.tool_dir(pinned);
        let exe = self.tool_exe(pinned);
        if holds(&dir, CacheId::Archive(&sha256))? {
            return Ok(exe);
        }
        let what = format!("{} {}", pinned.name, pinned.version);
        let failed = |why: String| ConfigError {
            message: format!("could not fetch {what}: {why}"),
            location: None,
            help: Some("check that github.com can be reached, then build again".to_owned()),
            quoted: Vec::new(),
        };
        if self.network == Network::Offline {
            return Err(failed("the network may not be used".to_owned()));
        }
        let downloader = self
            .downloader
            .as_ref()
            .map_err(|why| failed(why.clone()))?;
        std::fs::create_dir_all(&self.tools).map_err(|e| unwritable(&self.tools, e))?;
        let file = tempfile_in(&self.tools)?;
        shell.status("Fetching", &what);
        download_showing(*downloader, pinned.name, pinned.url, &file.path(), shell)
            .map_err(|e| failed(e.to_string()))?;
        let got = cuno_fetch::sha256(&file.path()).map_err(|e| failed(e.to_string()))?;
        if got != sha256 {
            return Err(failed(format!(
                "{} has sha256 {got}, not the {sha256} cuno pins",
                pinned.url
            )));
        }
        let _only_us = exclusive(&dir, crate::GIT_TIMEOUT, &mut || {
            shell.status("Waiting", waiting_for(&what));
        })?;
        if !holds(&dir, CacheId::Archive(&sha256))? {
            let wanted = Wanted {
                name: pinned.name,
                url: pinned.url,
            };
            let kind = ArchiveKind::of(pinned.url).expect("a pinned archive is one cuno extracts");
            place(&dir, CacheId::Archive(&sha256), |tmp| {
                self.extract(&wanted, kind, &file.path(), tmp)
            })?;
        }
        Ok(exe)
    }
}

/// Whether `dir` is in the cache, made for `id`. One made for another id
/// whose prefix is the same, or with no record of its id (one made before
/// ids were written, or by hand), is an error: it is never used for this
/// one.
fn holds(dir: &Path, id: CacheId<'_>) -> Result<bool, ConfigError> {
    if !dir.is_dir() {
        return Ok(false);
    }
    let not_this = |what: String| ConfigError {
        message: format!("{what} at {}", dir.display()),
        location: None,
        help: Some(format!("remove {} and build again", dir.display())),
        quoted: Vec::new(),
    };
    match std::fs::read_to_string(id_file(dir)) {
        Ok(made_for) if id.is(&made_for) => Ok(true),
        Ok(_) => Err(not_this(format!(
            "the cache holds something other than {id}"
        ))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(not_this(
            "the cache holds something with no record of what it is".to_owned(),
        )),
        Err(e) => Err(unwritable(&id_file(dir), e)),
    }
}

/// Makes `dir` for `id` with `make`, in a temporary directory beside it
/// renamed into place, with `id` written beside it first: a process that
/// stops halfway leaves only the temporary one, and of two processes making
/// the same directory, the first placed is kept.
fn place(
    dir: &Path,
    id: CacheId<'_>,
    make: impl FnOnce(&Path) -> Result<(), ConfigError>,
) -> Result<(), ConfigError> {
    let parent = dir.parent().expect("a cache directory has a parent");
    std::fs::create_dir_all(parent).map_err(|e| unwritable(parent, e))?;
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
    // Its caller holds `dir`, or its repository (`exclusive`), so no
    // other process writes this id between here and the rename.
    if !dir.is_dir()
        && let Err(e) = std::fs::write(id_file(dir), id.as_str())
    {
        let _ = std::fs::remove_dir_all(&tmp);
        return Err(unwritable(&id_file(dir), e));
    }
    if let Err(e) = std::fs::rename(&tmp, dir) {
        let _ = std::fs::remove_dir_all(&tmp);
        // Another process placed it first.
        if !dir.is_dir() {
            return Err(unwritable(dir, e));
        }
    }
    Ok(())
}

/// The error for something the cache lacks while the network may not be
/// used.
fn not_cached(wanted: &Wanted<'_>) -> ConfigError {
    ConfigError {
        message: format!(
            "{} is not in the cache, and the network may not be used",
            wanted.shown_quoted()
        ),
        location: None,
        help: Some("build without --offline to fetch it".to_owned()),
        quoted: Vec::new(),
    }
}

/// The error for a git command that failed while fetching `wanted`, with
/// git's own output.
fn failed(wanted: &Wanted<'_>, failed: GitFailure) -> ConfigError {
    ConfigError {
        message: format!(
            "could not fetch {}: `{}` failed",
            wanted.what(),
            failed.command
        ),
        location: None,
        help: Some("check the URL, and that git can reach it".to_owned()),
        // git's output goes on the following lines (`dependencies.md`),
        // each on its own line, since a message's text is a single line.
        quoted: failed
            .output
            .trim_end()
            .lines()
            .map(str::to_owned)
            .collect(),
    }
}

/// The error for a place in the cache that cannot be written, or whose
/// lock the file system cannot take: the cuno home's single error
/// ([`cuno_core::held::HomeUnwritable`]).
fn unwritable(path: &Path, e: std::io::Error) -> ConfigError {
    home_error(cuno_core::held::HomeUnwritable::new(path, e))
}

/// `e` as the error a command shows.
fn home_error(e: cuno_core::held::HomeUnwritable) -> ConfigError {
    ConfigError {
        message: e.to_string(),
        location: None,
        help: Some(e.help().to_owned()),
        quoted: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// While a download runs, the progress line shows how much of it is on
    /// disk, and it is cleared when the download ends
    /// (`docs/en/specs/dependencies.md`, "Fetching and the cache").
    ///
    /// Mutation: show a fixed amount, never look at the file, or leave the
    /// line drawn; this test fails.
    #[test]
    fn a_download_shows_how_much_has_come() {
        struct Slow;
        impl cuno_fetch::Fetch for Slow {
            fn redirect(&self, _: &str) -> Result<Option<String>, cuno_fetch::FetchError> {
                Ok(None)
            }
            fn download(&self, _: &str, to: &Path) -> Result<(), cuno_fetch::FetchError> {
                std::fs::write(to, vec![0u8; 2048]).unwrap();
                std::thread::sleep(std::time::Duration::from_millis(600));
                Ok(())
            }
        }
        #[derive(Clone, Default)]
        struct Screen(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);
        impl std::io::Write for Screen {
            fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
                self.0.lock().unwrap().write(buf)
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let screen = Screen::default();
        let env = Env::from_pairs(std::iter::empty(), cuno_core::NameCase::Sensitive);
        let mut shell = Shell::new(
            Box::new(screen.clone()),
            Some(cuno_core::ColorChoice::Never),
            &env,
            true,
        );
        let dir = tempfile::tempdir().unwrap();
        download_showing(
            &Slow,
            "sdl3",
            "https://h/sdl3.tar.gz",
            &dir.path().join("a"),
            &mut shell,
        )
        .unwrap();
        let text = String::from_utf8(screen.0.lock().unwrap().clone()).unwrap();
        assert!(text.contains("\r    Fetching sdl3 2 KiB"), "{text:?}");
        assert!(text.ends_with("\r\x1b[K"), "{text:?}");
    }

    /// A cache directory another cuno holds is waited for, and the wait is
    /// reported once. A lock still held after the limit is a separate error
    /// that points at the other cuno, not the unwritable-home error
    /// (`dependencies.md`, "Fetching and the cache").
    ///
    /// Mutation: map a held lock to the unwritable error again, never call
    /// `waiting`, or word the `Waiting` line otherwise; this test fails.
    #[test]
    fn a_lock_held_too_long_points_at_the_other_cuno() {
        let home = tempfile::tempdir().unwrap();
        let dir = home.path().join("sources").join("x");
        let _other = cuno_core::held::hold_home_dir(&dir, None, &mut || {}).unwrap();
        let mut said = 0;
        let refused = exclusive(&dir, std::time::Duration::from_millis(200), &mut || {
            said += 1;
        })
        .unwrap_err();
        assert_eq!(said, 1);
        assert_eq!(
            waiting_for("sdl3 (https://h/sdl3.tar.gz)"),
            "for sdl3 (https://h/sdl3.tar.gz), which another cuno is fetching"
        );
        let lock = home.path().join("sources").join("x.lock");
        assert_eq!(
            refused.message,
            format!("another cuno has held {} for over an hour", lock.display())
        );
        assert_eq!(
            refused.help.as_deref(),
            Some("stop the other cuno if it is stuck; it lets go when it ends")
        );
    }

    /// For a place in the cache that cannot be written, the error says to
    /// make it writable; for one whose lock the file system cannot take, it
    /// says to move the cuno home (`dependencies.md`, "Fetching and the
    /// cache"). This is the cuno home's single error, which the recipe
    /// builds show too.
    ///
    /// Mutation: give the cache a message or help of its own; this test
    /// fails.
    #[test]
    fn a_file_system_that_cannot_lock_says_to_move_the_cuno_home() {
        let path = Path::new("/n/.cuno/sources/x.lock");
        let denied = unwritable(
            path,
            std::io::Error::from(std::io::ErrorKind::PermissionDenied),
        );
        assert_eq!(
            denied.help.as_deref(),
            Some("make the cuno home writable, or set CUNO_HOME to a directory that is")
        );
        let e = cuno_core::held::unlockable(std::io::Error::from(std::io::ErrorKind::Unsupported));
        let unlockable = unwritable(path, e);
        assert!(
            unlockable.message.starts_with(
                "cannot write /n/.cuno/sources/x.lock in the cuno home: it cannot be locked here ("
            ),
            "{}",
            unlockable.message
        );
        assert_eq!(
            unlockable.help.as_deref(),
            Some("set CUNO_HOME to a directory on a file system that can lock files")
        );
    }

    /// A failed git command is one line naming it, and git's output comes
    /// on the lines after it (`dependencies.md`), each a line of its own.
    ///
    /// Mutation: put git's output back in the message; this test fails.
    #[test]
    fn a_git_failure_quotes_git_on_lines_of_their_own() {
        let wanted = Wanted {
            name: "x",
            url: "file:///nowhere",
        };
        let error = failed(
            &wanted,
            GitFailure {
                command: "git fetch".into(),
                output: "fatal: not a repository\nfatal: could not read\n".into(),
            },
        );
        assert_eq!(
            error.to_string(),
            "could not fetch `x` from file:///nowhere: `git fetch` failed"
        );
        assert_eq!(
            cuno_core::CunoError::detail(&error),
            ["fatal: not a repository", "fatal: could not read"]
        );
    }

    /// Off Windows, an archive is extracted with the `tar` on `PATH`; with
    /// none there, the error names what was being extracted and says to
    /// install it.
    ///
    /// Mutation: look for `tar` as on Windows whatever the host, or drop
    /// the help; this test fails.
    #[test]
    fn no_tar_on_path_is_an_error_saying_to_install_it() {
        let dir = tempfile::tempdir().unwrap();
        let env = Env::from_pairs(
            [("PATH".into(), dir.path().as_os_str().to_owned())],
            cuno_core::NameCase::Sensitive,
        );
        let runner = cuno_toolchain::SystemRunner::with_limit(crate::GIT_TIMEOUT);
        let cache = Cache::new(
            dir.path(),
            Network::Online,
            &env,
            &runner,
            cuno_core::HostOs::Linux,
            Err("no download in this test".to_owned()),
        );
        let wanted = Wanted {
            name: "x",
            url: "https://x/x.tar.gz",
        };
        let error = cache
            .run_extractor(&wanted, Extractor::Tar, &[], dir.path())
            .unwrap_err();
        assert_eq!(
            error.message,
            "cannot extract `x` from https://x/x.tar.gz: cannot run tar: no tar on PATH"
        );
        assert_eq!(
            error.help.as_deref(),
            Some("install tar with your distribution's packages")
        );
    }

    /// The variables Info-ZIP's `unzip` and `zipinfo` read their options
    /// from, written out rather than read from
    /// [`cuno_core::child::Child::Unzip`]'s list, so that a name dropped from
    /// that list is still set by this test, which then sees it reach `unzip`.
    const UNZIP_READS: [&str; 4] = ["UNZIP", "UNZIPOPT", "ZIPINFO", "ZIPINFOOPT"];

    /// A runner that records each program and command line, and whether
    /// any variable `unzip` reads reached it, returning `listing` as the
    /// standard output of every command.
    struct Listing {
        listing: &'static str,
        ran: std::cell::RefCell<Vec<(PathBuf, Vec<std::ffi::OsString>, bool)>>,
    }

    impl Listing {
        fn new(listing: &'static str) -> Listing {
            Listing {
                listing,
                ran: Default::default(),
            }
        }
    }

    impl Runner for Listing {
        fn run(
            &self,
            program: &Path,
            args: &[&std::ffi::OsStr],
            env: &Env,
        ) -> std::io::Result<cuno_toolchain::Output> {
            let unzip_reads = UNZIP_READS.iter().any(|v| env.set_value(v).is_some());
            self.ran.borrow_mut().push((
                program.to_owned(),
                args.iter().map(|a| a.to_os_string()).collect(),
                unzip_reads,
            ));
            Ok(cuno_toolchain::Output {
                success: true,
                stdout: self.listing.as_bytes().to_vec(),
                stderr: Vec::new(),
            })
        }
    }

    /// An environment whose `PATH` is `bin`, holding a runnable `tar` and
    /// `unzip`, with every variable `unzip` reads set.
    fn with_tar_and_unzip(bin: &Path) -> Env {
        std::fs::create_dir_all(bin).unwrap();
        for name in ["tar", "unzip"] {
            let file = bin.join(name);
            std::fs::write(&file, "").unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
            }
        }
        let mut pairs = vec![
            ("PATH".into(), bin.as_os_str().to_owned()),
            ("SystemRoot".into(), bin.join("windows").into_os_string()),
        ];
        for name in UNZIP_READS {
            pairs.push((name.into(), "-o -d /elsewhere".into()));
        }
        Env::from_pairs(pairs, cuno_core::NameCase::Sensitive)
    }

    const ZIP: Wanted<'static> = Wanted {
        name: "x",
        url: "https://x/x.zip",
    };

    /// Off Windows a zip is listed with `unzip -Z1`, then extracted with
    /// `unzip` into the directory, times not restored, with none of the
    /// variables it reads. A .tar.gz is still extracted with `tar`, and on
    /// Windows so is a zip.
    ///
    /// Mutation: extract zips with `tar` on Linux or on a host cuno does
    /// not name, leave the variables in (any one of the four dropped from
    /// `Child::Unzip`'s list), or drop `-DD`; this test fails.
    #[test]
    fn a_zip_off_windows_is_extracted_by_unzip() {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("bin");
        let env = with_tar_and_unzip(&bin);
        let (file, into) = (dir.path().join("x.zip"), dir.path().join("into"));
        let ran = |host, kind| {
            let runner = Listing::new("pkg/\npkg/a.c\n");
            let cache = Cache::new(
                dir.path(),
                Network::Online,
                &env,
                &runner,
                host,
                Err(String::new()),
            );
            cache.extract(&ZIP, kind, &file, &into).unwrap();
            runner.ran.into_inner()
        };
        let args = |args: &[&dyn AsRef<std::ffi::OsStr>]| -> Vec<std::ffi::OsString> {
            args.iter().map(|a| a.as_ref().to_os_string()).collect()
        };
        assert_eq!(
            ran(cuno_core::HostOs::Linux, ArchiveKind::Zip),
            [
                (bin.join("unzip"), args(&[&"-Z1", &file]), false),
                (
                    bin.join("unzip"),
                    args(&[&"-q", &"-o", &"-DD", &file, &"-d", &into]),
                    false
                ),
            ]
        );
        assert_eq!(
            ArchiveKind::Zip.extractor(cuno_core::HostOs::Other("freebsd")),
            Extractor::Unzip
        );
        let tar_of = |host| cuno_fetch::system_tar(&env, host).unwrap();
        // Windows lists the archive twice, the second time for its links
        // (`dependencies.md`, "Fetching and the cache").
        for (host, kind, listings) in [
            (cuno_core::HostOs::Linux, ArchiveKind::TarGz, &["-tf"][..]),
            (
                cuno_core::HostOs::Windows,
                ArchiveKind::Zip,
                &["-tf", "-tvf"][..],
            ),
        ] {
            let ran = ran(host, kind);
            let programs: Vec<&PathBuf> = ran.iter().map(|(p, _, _)| p).collect();
            assert_eq!(
                programs,
                vec![&tar_of(host); listings.len() + 1],
                "{host:?} {kind:?}"
            );
            let firsts: Vec<std::ffi::OsString> =
                ran.iter().map(|(_, a, _)| a[0].clone()).collect();
            let mut wanted: Vec<std::ffi::OsString> =
                listings.iter().map(std::ffi::OsString::from).collect();
            wanted.push("-xmf".into());
            assert_eq!(firsts, wanted, "{host:?} {kind:?}");
        }
    }

    /// A zip member that `unzip` would write outside the directory, by an
    /// absolute path (with either separator), a drive or a `..` part, is
    /// refused once listed, and nothing is extracted; one whose name
    /// merely holds two dots is not.
    ///
    /// Mutation: skip the member check, or take only `/` for a root;
    /// this test fails.
    #[test]
    fn a_zip_member_outside_its_directory_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let env = with_tar_and_unzip(&dir.path().join("bin"));
        let into = dir.path().join("into");
        for listing in [
            "pkg/\npkg/../../evil\n",
            "../evil\n",
            "/etc/evil\n",
            "C:/evil\n",
            "pkg\\..\\..\\evil\n",
            "\\evil\n",
        ] {
            let runner = Listing::new(listing);
            let cache = Cache::new(
                dir.path(),
                Network::Online,
                &env,
                &runner,
                cuno_core::HostOs::Linux,
                Err(String::new()),
            );
            let error =
                (cache.extract(&ZIP, ArchiveKind::Zip, Path::new("x.zip"), &into)).unwrap_err();
            assert!(
                error.message.starts_with("https://x/x.zip holds ")
                    && error
                        .message
                        .ends_with(", which would be extracted outside its directory"),
                "{listing}: {}",
                error.message
            );
            assert_eq!(runner.ran.borrow().len(), 1, "{listing}");
        }
        assert!(!outside("pkg/a..b/c..d"));
    }

    /// Off Windows, with no `unzip` on `PATH`, a zip is an error naming
    /// what was being extracted, saying to install it.
    ///
    /// Mutation: drop the help, or look for `tar` instead; this test fails.
    #[test]
    fn no_unzip_on_path_is_an_error_saying_to_install_it() {
        let dir = tempfile::tempdir().unwrap();
        let env = Env::from_pairs(
            [("PATH".into(), dir.path().as_os_str().to_owned())],
            cuno_core::NameCase::Sensitive,
        );
        let runner = Listing::new("");
        let cache = Cache::new(
            dir.path(),
            Network::Online,
            &env,
            &runner,
            cuno_core::HostOs::Linux,
            Err(String::new()),
        );
        let error =
            (cache.extract(&ZIP, ArchiveKind::Zip, Path::new("x.zip"), dir.path())).unwrap_err();
        assert_eq!(
            error.message,
            "cannot extract `x` from https://x/x.zip: cannot run unzip: no unzip on PATH"
        );
        assert_eq!(
            error.help.as_deref(),
            Some("install unzip with your distribution's packages")
        );
        assert!(runner.ran.borrow().is_empty());
    }

    /// Each host fetches its own official CMake and Ninja; a host with none
    /// is an error naming it.
    ///
    /// Mutation: give Linux the Windows archives, give macOS or another
    /// system Linux's archives, or change any URL, SHA-256 or executable;
    /// this test fails.
    #[test]
    fn each_host_pins_its_own_cmake_and_ninja() {
        let linux = pinned_tools(cuno_core::HostOs::Linux).unwrap();
        assert_eq!(
            (linux.cmake.url, linux.cmake.sha256, linux.cmake.exe),
            (
                "https://github.com/Kitware/CMake/releases/download/v4.5.1/cmake-4.5.1-linux-x86_64.tar.gz",
                "83b71181fb62b4fe8f26067a9321448572e7a43bd04ff6c7f54a24c33698f16d",
                "cmake-4.5.1-linux-x86_64/bin/cmake"
            )
        );
        assert_eq!(
            (linux.ninja.url, linux.ninja.sha256, linux.ninja.exe),
            (
                "https://github.com/ninja-build/ninja/releases/download/v1.13.2/ninja-linux.zip",
                "5749cbc4e668273514150a80e387a957f933c6ed3f5f11e03fb30955e2bbead6",
                "ninja"
            )
        );
        let windows = pinned_tools(cuno_core::HostOs::Windows).unwrap();
        assert_eq!(
            (windows.cmake.url, windows.cmake.sha256, windows.cmake.exe),
            (
                "https://github.com/Kitware/CMake/releases/download/v4.5.1/cmake-4.5.1-windows-x86_64.zip",
                "bfe6eadb245dc8213e0d3feea316b520cb2aae92f5667ffd76059ba6b05c430c",
                "cmake-4.5.1-windows-x86_64/bin/cmake.exe"
            )
        );
        assert_eq!(
            (windows.ninja.url, windows.ninja.sha256, windows.ninja.exe),
            (
                "https://github.com/ninja-build/ninja/releases/download/v1.13.2/ninja-win.zip",
                "07fc8261b42b20e71d1720b39068c2e14ffcee6396b76fb7a795fb460b78dc65",
                "ninja.exe"
            )
        );
        let macos = pinned_tools(cuno_core::HostOs::Macos).unwrap();
        assert_eq!(
            (macos.cmake.url, macos.cmake.sha256, macos.cmake.exe),
            (
                "https://github.com/Kitware/CMake/releases/download/v4.5.1/cmake-4.5.1-macos-universal.tar.gz",
                "e1fb288543e4eb2a410e385ecebc64323bda51f0205782f2b094ccd5d572ca2d",
                "cmake-4.5.1-macos-universal/CMake.app/Contents/bin/cmake"
            )
        );
        assert_eq!(
            (macos.ninja.url, macos.ninja.sha256, macos.ninja.exe),
            (
                "https://github.com/ninja-build/ninja/releases/download/v1.13.2/ninja-mac.zip",
                "c99048673aa765960a99cf10c6ddb9f1fad506099ff0a0e137ad8960a88f321b",
                "ninja"
            )
        );
        for tools in [linux, windows, macos] {
            for pinned in [tools.cmake, tools.ninja] {
                assert!(
                    Sha256Digest::parse(pinned.sha256).is_some(),
                    "{}",
                    pinned.url
                );
                assert!(ArchiveKind::of(pinned.url).is_some(), "{}", pinned.url);
            }
        }
        let other = pinned_tools(cuno_core::HostOs::Other("freebsd"))
            .err()
            .unwrap();
        assert_eq!(
            other.message,
            "cuno has no CMake and Ninja to build a recipe with on freebsd"
        );
    }

    /// A zip of empty files named `names`, stored: enough for `unzip` to
    /// list and extract.
    #[cfg(unix)]
    fn zip_of_empty(names: &[&str]) -> Vec<u8> {
        // 2020-01-01, 00:00.
        let date: u16 = (40 << 9) | (1 << 5) | 1;
        let fields = |name: &[u8]| {
            let mut f = Vec::new();
            f.extend_from_slice(&20u16.to_le_bytes()); // version needed
            f.extend_from_slice(&0u16.to_le_bytes()); // flags
            f.extend_from_slice(&0u16.to_le_bytes()); // stored
            f.extend_from_slice(&0u16.to_le_bytes()); // time
            f.extend_from_slice(&date.to_le_bytes());
            f.extend_from_slice(&[0; 12]); // crc and sizes of nothing
            f.extend_from_slice(&(name.len() as u16).to_le_bytes());
            f.extend_from_slice(&0u16.to_le_bytes()); // extra
            f
        };
        let (mut out, mut central) = (Vec::new(), Vec::new());
        for name in names {
            let name = name.as_bytes();
            let offset = out.len() as u32;
            out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
            out.extend(fields(name));
            out.extend_from_slice(name);
            central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
            central.extend_from_slice(&20u16.to_le_bytes()); // made by
            central.extend(fields(name));
            central.extend_from_slice(&[0; 10]); // comment, disk, attributes
            central.extend_from_slice(&offset.to_le_bytes());
            central.extend_from_slice(name);
        }
        let start = out.len() as u32;
        let count = names.len() as u16;
        let size = central.len() as u32;
        out.extend(central);
        out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        out.extend_from_slice(&[0; 4]); // disks
        out.extend_from_slice(&count.to_le_bytes());
        out.extend_from_slice(&count.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&start.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // comment
        out
    }

    /// On Linux the real `unzip` on `PATH` extracts a zip, its files dated
    /// when extracted, and a member outside the directory is refused before
    /// anything is written. Needs `unzip` installed, as the spec does.
    ///
    /// Mutation: extract zips with `tar` on Linux (GNU tar reads no zip),
    /// skip the member check, or drop `-DD`; this test fails.
    #[cfg(unix)]
    #[test]
    fn the_unzip_on_path_extracts_a_zip() {
        let dir = tempfile::tempdir().unwrap();
        let env = Env::from_process();
        let runner = cuno_toolchain::SystemRunner::with_limit(crate::GIT_TIMEOUT);
        let cache = Cache::new(
            dir.path(),
            Network::Online,
            &env,
            &runner,
            cuno_core::HostOs::Linux,
            Err(String::new()),
        );
        let file = dir.path().join("x.zip");
        std::fs::write(&file, zip_of_empty(&["pkg/", "pkg/a.c"])).unwrap();
        let into = dir.path().join("into");
        cache.extract(&ZIP, ArchiveKind::Zip, &file, &into).unwrap();
        let modified = std::fs::metadata(into.join("pkg/a.c"))
            .unwrap()
            .modified()
            .unwrap();
        // Dated when extracted, not 2020 as the archive records.
        let recent = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
        assert!(modified > recent, "{modified:?}");

        std::fs::write(&file, zip_of_empty(&["pkg/../../evil"])).unwrap();
        let into = dir.path().join("deep/into");
        let error = cache
            .extract(&ZIP, ArchiveKind::Zip, &file, &into)
            .unwrap_err();
        assert!(
            error
                .message
                .ends_with("which would be extracted outside its directory"),
            "{}",
            error.message
        );
        assert!(!dir.path().join("evil").exists());
    }

    /// A commit or a SHA-256 recorded in another case is the same id; a
    /// URL is not.
    ///
    /// Mutation: compare a commit or a SHA-256 as written, or a URL
    /// ignoring case; this test fails.
    #[test]
    fn a_commit_or_a_hash_is_held_in_either_case() {
        let commit = CommitId::parse("4b825dc642cb6eb9a060e54bf8d69288fbee4904").unwrap();
        let id = CacheId::Commit(&commit);
        assert!(id.is("4B825DC642CB6EB9A060E54BF8D69288FBEE4904"));
        assert!(!id.is("4b825dc642cb6eb9a060e54bf8d69288fbee4905"));
        let sha = Sha256Digest::parse(&"AB".repeat(32)).unwrap();
        assert!(CacheId::Archive(&sha).is(&"Ab".repeat(32)));
        assert!(!CacheId::Repository("https://x/A").is("https://x/a"));
    }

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
        assert!(!holds(&placed, CacheId::Repository("abcd1")).unwrap());
        place(&placed, CacheId::Repository("abcd1"), |tmp| {
            std::fs::create_dir_all(tmp).map_err(|e| unwritable(tmp, e))
        })
        .unwrap();
        assert!(holds(&placed, CacheId::Repository("abcd1")).unwrap());
        let other = holds(&placed, CacheId::Repository("abcd2")).unwrap_err();
        assert!(
            other
                .message
                .starts_with("the cache holds something other than abcd2"),
            "{}",
            other.message
        );
        std::fs::remove_file(id_file(&placed)).unwrap();
        assert!(holds(&placed, CacheId::Repository("abcd1")).is_err());
    }

    /// An archive's kind is the end of its URL's path, in any letter case,
    /// with a query or fragment after it; any other ending is not a kind cuno
    /// extracts.
    ///
    /// Mutation: read the kind from the whole URL, compare case-sensitively, or
    /// accept another ending; this test fails.
    #[test]
    fn an_archive_is_known_by_its_path() {
        for (url, kind) in [
            ("https://x/f-1.0.zip", Some(ArchiveKind::Zip)),
            ("https://x/F-1.0.ZIP", Some(ArchiveKind::Zip)),
            ("https://x/f.tar.gz?token=1", Some(ArchiveKind::TarGz)),
            ("file:///C:/m/f.tar.gz#top", Some(ArchiveKind::TarGz)),
            ("https://x/f.zip/download", None),
            ("https://x/f.tgz", None),
            ("https://x/f.7z", None),
            ("https://x/download?file=f.zip", None),
        ] {
            assert_eq!(ArchiveKind::of(url), kind, "{url}");
        }
    }

    /// The `l` lines of a verbose listing are the links, each named by the
    /// same line of the plain listing. A link whose name, read as a pattern,
    /// would match more than itself is refused by name.
    ///
    /// Mutations:
    /// - take every entry
    /// - take none
    /// - take the verbose line as the name
    /// - accept a pattern character
    ///
    /// Each makes this test fail.
    #[test]
    fn the_links_an_archive_holds_are_read_from_its_listings() {
        let names = "lib-1/\nlib-1/a.c\nlib-1/old/Makefile\nlib-1/old/Makefile.dev\n";
        let verbose = "drwxr-xr-x  0 root root 0 Nov 07 18:05 lib-1/\n\
                       -rw-r--r--  0 root root 9 Nov 07 18:05 lib-1/a.c\n\
                       lrwxrwxrwx  0 root root 0 Nov 07 18:05 lib-1/old/Makefile -> Makefile.dev\n\
                       -rw-r--r--  0 root root 9 Nov 07 18:05 lib-1/old/Makefile.dev\n";
        assert_eq!(
            links_in(names, verbose),
            Ok(vec!["lib-1/old/Makefile".to_owned()])
        );
        assert_eq!(
            links_in(
                "x/a*\n",
                "lrwxrwxrwx 0 root root 0 Nov 07 18:05 x/a* -> b\n"
            ),
            Err("x/a*".to_owned())
        );
        assert_eq!(links_in(names, ""), Ok(Vec::new()));
        // Listed differently from their real names: in the console's code
        // page, or with an escape.
        for name in ["x/\u{fffd}lnk", "x/bs\\\\lnk", "x/nl\\nlnk"] {
            assert_eq!(
                links_in(
                    &format!("{name}\n"),
                    "lrwxrwxrwx 0 root root 0 Nov 07 18:05 l -> b\n"
                ),
                Err(name.to_owned()),
                "{name}"
            );
        }
    }
}
