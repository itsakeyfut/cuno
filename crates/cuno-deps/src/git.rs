//! Every Git operation cuno does, through the user's `git`
//! (`docs/en/specs/dependencies.md`, "Fetching and the cache"): kept in this
//! one file, so that a Rust git library can replace it. Authentication,
//! proxies and certificates are git's own configuration.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::time::Duration;

use cuno_core::Env;
use cuno_toolchain::Runner;

/// How long one git command may run: long enough for a large repository's
/// first fetch, with a bound so that a stalled network is still an error.
pub const GIT_TIMEOUT: Duration = Duration::from_secs(60 * 60);

/// The user's `git`, run with the environment cuno was given and never
/// asking for input: a credential prompt fails instead of waiting.
pub struct Git<'a> {
    program: PathBuf,
    env: Env,
    runner: &'a dyn Runner,
}

/// A git command that failed: what it was, and what git said.
#[derive(Debug)]
pub struct Failed {
    /// The command, for the message.
    pub command: String,
    /// git's output, shown as it is.
    pub output: String,
}

impl<'a> Git<'a> {
    /// The `git` on `env`'s `PATH`, if any: only absolute entries count
    /// (`docs/en/specs/toolchain.md` takes paths from the environment the
    /// same way).
    pub fn find(env: &Env, runner: &'a dyn Runner) -> Option<Git<'a>> {
        let path = env.get("PATH")?;
        let program = std::env::split_paths(path)
            .filter(|dir| dir.is_absolute())
            .flat_map(|dir| [dir.join("git.exe"), dir.join("git")])
            .find(|candidate| candidate.is_file())?;
        Some(Git {
            program,
            env: env.with("GIT_TERMINAL_PROMPT", OsString::from("0")),
            runner,
        })
    }

    /// Runs `git` with `args` in `cwd`.
    fn run(&self, cwd: &Path, args: &[&OsStr]) -> Result<Vec<u8>, Failed> {
        let command = || {
            let shown: Vec<String> = args
                .iter()
                .map(|a| a.to_string_lossy().into_owned())
                .collect();
            format!("git {}", shown.join(" "))
        };
        match self.runner.run_in(&self.program, args, &self.env, cwd) {
            Ok(out) if out.success => Ok(out.stdout),
            Ok(out) => Err(Failed {
                command: command(),
                output: String::from_utf8_lossy(&[out.stdout, out.stderr].concat())
                    .trim_end()
                    .to_owned(),
            }),
            Err(e) => Err(Failed {
                command: command(),
                output: e.to_string(),
            }),
        }
    }

    /// Makes an empty bare repository at `dir`.
    pub fn init_bare(&self, dir: &Path) -> Result<(), Failed> {
        let parent = dir.parent().unwrap_or(dir);
        self.run(
            parent,
            &[
                "init".as_ref(),
                "--quiet".as_ref(),
                "--bare".as_ref(),
                dir.as_os_str(),
            ],
        )
        .map(drop)
    }

    /// Fetches `refspecs` from `url` into the bare repository `db`.
    pub fn fetch(&self, db: &Path, url: &str, refspecs: &[&str]) -> Result<(), Failed> {
        // `--` before the URL, so a URL a fetched package wrote can never be
        // read as an option such as `--upload-pack`, and no `ext::` transport,
        // which runs a command named in the URL.
        let mut args: Vec<&OsStr> = vec![
            "-c".as_ref(),
            "protocol.ext.allow=never".as_ref(),
            "fetch".as_ref(),
            "--quiet".as_ref(),
            "--force".as_ref(),
            "--no-tags".as_ref(),
            "--".as_ref(),
            url.as_ref(),
        ];
        args.extend(refspecs.iter().map(|r| OsStr::new(*r)));
        self.run(db, &args).map(drop)
    }

    /// The commit `what` names in `db`, if it names one there.
    pub fn commit_of(&self, db: &Path, what: &str) -> Option<String> {
        let spec = format!("{what}^{{commit}}");
        let out = self
            .run(
                db,
                &[
                    "rev-parse".as_ref(),
                    "--verify".as_ref(),
                    "--quiet".as_ref(),
                    "--end-of-options".as_ref(),
                    spec.as_ref(),
                ],
            )
            .ok()?;
        let commit = String::from_utf8_lossy(&out).trim().to_owned();
        (commit.len() == 40 && commit.bytes().all(|b| b.is_ascii_hexdigit())).then_some(commit)
    }

    /// The files of `commit` in `db`, written into the new directory `into`,
    /// with no repository of its own left there.
    pub fn checkout(&self, db: &Path, commit: &str, into: &Path) -> Result<(), Failed> {
        let parent = into.parent().unwrap_or(into);
        self.run(
            parent,
            &[
                "clone".as_ref(),
                "--quiet".as_ref(),
                "--shared".as_ref(),
                "--no-checkout".as_ref(),
                db.as_os_str(),
                into.as_os_str(),
            ],
        )?;
        self.run(
            into,
            &[
                "-c".as_ref(),
                "advice.detachedHead=false".as_ref(),
                "checkout".as_ref(),
                "--quiet".as_ref(),
                "--detach".as_ref(),
                "--end-of-options".as_ref(),
                commit.as_ref(),
            ],
        )?;
        std::fs::remove_dir_all(into.join(".git")).map_err(|e| Failed {
            command: format!("removing {}", into.join(".git").display()),
            output: e.to_string(),
        })
    }
}
