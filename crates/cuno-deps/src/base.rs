//! Bases from Git: fetched into the cache as a Git dependency is, the
//! commit recorded in the `Cuno.lock` beside the `Cuno.toml` that names it
//! and used until `cuno update` (`docs/en/specs/manifest.md`, "Fetching and
//! recording").

use std::cell::RefCell;
use std::path::{Path, PathBuf};

use cuno_core::{Env, HostOs, Shell};
use cuno_manifest::{BaseFiles, ConfigError, GitBase};
use cuno_toolchain::Runner;

use crate::cache::{Cache, Network, Wanted};
use crate::lock::{self, Lock, LockedBase};
use crate::{LOCKFILE, LockMode, needs_update};

/// Gives the file of a base from Git, fetching it as the command may.
pub struct GitBases<'a> {
    /// The cuno home, or why there is none.
    home: Result<PathBuf, String>,
    network: Network,
    lock: LockMode,
    /// `cuno update`: the commit recorded is resolved again.
    forget: bool,
    /// Only a commit recorded is used, never one resolved: for a base
    /// another project names, whose `Cuno.lock` is not this command's.
    recorded_only: bool,
    /// The directories whose `Cuno.toml` named a base it gave.
    asked: RefCell<Vec<PathBuf>>,
    env: &'a Env,
    runner: Box<dyn Runner + 'a>,
    host: HostOs,
    cwd: &'a Path,
    /// Where fetching is told about, for the command to show.
    shell: RefCell<Shell>,
}

impl<'a> GitBases<'a> {
    /// A reader under `home`, fetching as `network` allows and recording in
    /// `Cuno.lock` as `lock` allows, telling `shell` what it fetches.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        home: Result<PathBuf, String>,
        network: Network,
        lock: LockMode,
        forget: bool,
        recorded_only: bool,
        env: &'a Env,
        runner: Box<dyn Runner + 'a>,
        host: HostOs,
        cwd: &'a Path,
        shell: Shell,
    ) -> GitBases<'a> {
        GitBases {
            home,
            network,
            lock,
            forget,
            recorded_only,
            asked: RefCell::new(Vec::new()),
            env,
            runner,
            host,
            cwd,
            shell: RefCell::new(shell),
        }
    }
}

impl BaseFiles for GitBases<'_> {
    fn file(&self, base: &GitBase, dir: &Path) -> Result<PathBuf, ConfigError> {
        let home = self.home.as_ref().map_err(|why| ConfigError {
            message: why.clone(),
            location: None,
            help: None,
            quoted: Vec::new(),
        })?;
        let cache = Cache::new(
            home,
            self.network,
            self.env,
            &*self.runner,
            self.host,
            Err("a base is fetched with git".to_owned()),
        );
        let wanted = Wanted {
            name: "base",
            url: &base.url,
        };
        self.asked.borrow_mut().push(dir.to_owned());
        let mut shell = self.shell.borrow_mut();
        let old = lock::read(dir, self.cwd)?.map(|(lock, _)| lock);
        // The commit recorded for this repository and reference, unless
        // `cuno update` resolves it again.
        let recorded = (old.as_ref())
            .and_then(|lock| lock.base.as_ref())
            .filter(|_| self.recorded_only || !self.forget)
            .filter(|b| b.url == base.url && b.reference == base.reference)
            .map(|b| b.commit.clone());
        let commit = match recorded {
            Some(commit) => commit,
            None => {
                if self.recorded_only {
                    let file = dir.join(LOCKFILE);
                    return Err(ConfigError {
                        message: format!(
                            "the base {} is not recorded in {}",
                            base.url,
                            cuno_manifest::shown_path(&file, self.cwd).display()
                        ),
                        location: None,
                        help: Some(format!(
                            "build in {} once to record it",
                            cuno_manifest::shown_path(dir, self.cwd).display()
                        )),
                        quoted: Vec::new(),
                    });
                }
                if self.lock == LockMode::Locked {
                    return Err(needs_update("the base is not recorded"));
                }
                let commit = (cache.resolve(&wanted, &base.reference, &mut shell))
                    .map_err(|e| self.told(e))?;
                if matches!(self.lock, LockMode::Write | LockMode::Deferred) {
                    let lock = Lock {
                        base: Some(LockedBase {
                            url: base.url.clone(),
                            reference: base.reference.clone(),
                            commit: commit.clone(),
                        }),
                        ..old.unwrap_or_default()
                    };
                    let file = dir.join(LOCKFILE);
                    std::fs::write(&file, lock.render()).map_err(|e| ConfigError {
                        message: format!(
                            "cannot write {}: {e}",
                            cuno_manifest::shown_path(&file, self.cwd).display()
                        ),
                        location: None,
                        help: None,
                        quoted: Vec::new(),
                    })?;
                    shell.status("Locking", format!("base {} ({})", commit.short(), base.url));
                }
                commit
            }
        };
        let tree = (cache.checkout(&wanted, &commit, &mut shell)).map_err(|e| self.told(e))?;
        let file = tree.join(&base.file);
        if !file.is_file() {
            return Err(ConfigError {
                message: format!(
                    "{} has no {} at commit {}",
                    base.url,
                    base.file.display(),
                    commit.short()
                ),
                location: None,
                help: Some("correct `file` in [base]".to_owned()),
                quoted: Vec::new(),
            });
        }
        Ok(file)
    }
}

impl GitBases<'_> {
    /// The shell it told about fetching, given back.
    pub fn into_shell(self) -> Shell {
        self.shell.into_inner()
    }

    /// The directories whose `Cuno.toml` named a base from Git.
    pub fn asked(&self) -> Vec<PathBuf> {
        self.asked.borrow().clone()
    }

    /// `error` from fetching, its help said as this reader's user can
    /// follow it: a base is chosen again by `cuno update` with no name, and
    /// `cuno doctor`, which fetches nothing, points at `cuno fetch`.
    fn told(&self, mut error: ConfigError) -> ConfigError {
        if (error.help.as_deref()).is_some_and(|h| h.starts_with("run cuno update base")) {
            error.help = Some("run cuno update if the change is expected".to_owned());
        }
        if self.lock == LockMode::ReadOnly
            && self.network == Network::Offline
            && !self.recorded_only
            && error.message.contains("the network may not be used")
        {
            error.message = error.message.replace(
                ", and the network may not be used",
                ", and cuno doctor fetches nothing",
            );
            error.help = Some("run cuno fetch to fetch it".to_owned());
        }
        error
    }
}

/// Removes the base `Cuno.lock` in `dir` records, when its `Cuno.toml`
/// names none any more (`docs/en/specs/manifest.md`, "Fetching and
/// recording"); `--locked` refuses, and a lock only read is left.
pub fn forget_base(dir: &Path, lock: LockMode, cwd: &Path) -> Result<(), ConfigError> {
    let Some((old, _)) = lock::read(dir, cwd)? else {
        return Ok(());
    };
    if old.base.is_none() {
        return Ok(());
    }
    match lock {
        LockMode::ReadOnly => Ok(()),
        LockMode::Locked => Err(needs_update("the base it records is named no more")),
        LockMode::Write | LockMode::Deferred => {
            let file = dir.join(LOCKFILE);
            let lock = Lock { base: None, ..old };
            std::fs::write(&file, lock.render()).map_err(|e| ConfigError {
                message: format!(
                    "cannot write {}: {e}",
                    cuno_manifest::shown_path(&file, cwd).display()
                ),
                location: None,
                help: None,
                quoted: Vec::new(),
            })
        }
    }
}
