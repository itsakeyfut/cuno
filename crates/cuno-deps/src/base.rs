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
        let mut shell = self.shell.borrow_mut();
        let old = lock::read(dir, self.cwd)?.map(|(lock, _)| lock);
        // The commit recorded for this repository and reference, unless
        // `cuno update` resolves it again.
        let recorded = (old.as_ref())
            .and_then(|lock| lock.base.as_ref())
            .filter(|b| !self.forget && b.url == base.url && b.reference == base.reference)
            .map(|b| b.commit.clone());
        let commit = match recorded {
            Some(commit) => commit,
            None => {
                if self.lock == LockMode::Locked {
                    return Err(needs_update("the base is not recorded"));
                }
                let commit = cache.resolve(&wanted, &base.reference, &mut shell)?;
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
        let tree = cache.checkout(&wanted, &commit, &mut shell)?;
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
}
