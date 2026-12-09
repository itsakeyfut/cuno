//! Every Git operation cuno does, through the user's `git`
//! (`docs/en/specs/dependencies.md`, "Fetching and the cache"): kept in this
//! one file with the refspecs that say where each reference is kept, so that
//! a Rust git library can replace it. Authentication, proxies and
//! certificates are git's own configuration.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::time::Duration;

use cuno_core::Env;
use cuno_manifest::GitReference;
use cuno_toolchain::Runner;

use crate::id::CommitId;

/// How long one git command may run (`dependencies.md`, "Fetching and the
/// cache").
pub const GIT_TIMEOUT: Duration = Duration::from_secs(60 * 60);

/// Variables that point git at a repository other than the one named, which
/// git sets for its hooks and aliases: inherited, they would make cuno's
/// commands act on the user's own repository.
const REPOSITORY_VARIABLES: &[&str] = &[
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_COMMON_DIR",
    "GIT_NAMESPACE",
    "GIT_PREFIX",
];

/// The settings every command runs with: no `ext::` transport, which runs a
/// command named in a URL; and the files of a commit as committed, whatever
/// the user's line-ending settings, so that one commit is the same bytes on
/// every machine.
const SETTINGS: &[&str] = &[
    "-c",
    "protocol.ext.allow=never",
    "-c",
    "core.autocrlf=false",
    "-c",
    "core.eol=lf",
];

/// The user's `git`, run never asking for input: a credential prompt fails
/// instead of waiting.
pub struct Git<'a> {
    program: PathBuf,
    env: Env,
    runner: &'a dyn Runner,
}

/// A git command that failed: what it was, and what git said.
#[derive(Debug)]
pub struct GitFailure {
    /// The command, for the message.
    pub command: String,
    /// git's output, shown as it is.
    pub output: String,
}

/// Where the bare repository keeps `reference` once fetched, and the
/// refspecs that fetch it there. A `rev` may be any commit, so it fetches
/// every branch and tag; `+` lets a moved tag or branch replace the old.
pub fn refspecs(reference: &GitReference) -> (String, Vec<String>) {
    match reference {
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
        GitReference::Rev(rev) => (rev.clone(), every_branch_and_tag()),
    }
}

/// The refspecs that fetch every branch and tag of a remote.
pub fn every_branch_and_tag() -> Vec<String> {
    vec![
        "+refs/heads/*:refs/remotes/origin/*".to_owned(),
        "+refs/tags/*:refs/tags/*".to_owned(),
    ]
}

impl<'a> Git<'a> {
    /// The `git` on `env`'s `PATH`, if any, in the directories
    /// [`Env::search_dirs`] gives.
    pub fn find(env: &Env, runner: &'a dyn Runner) -> Option<Git<'a>> {
        let program = env
            .search_dirs()
            .into_iter()
            .flat_map(|dir| [dir.join("git.exe"), dir.join("git")])
            .find(|candidate| candidate.is_file())?;
        Some(Git {
            program,
            env: env
                .without(REPOSITORY_VARIABLES)
                .with("GIT_TERMINAL_PROMPT", OsString::from("0")),
            runner,
        })
    }

    /// `git init --quiet` in `dir`, making it a repository of its own: for
    /// `cuno new` and `cuno init` (`docs/en/specs/commands.md`, "`cuno new
    /// <path>`"), run as every other git cuno runs.
    pub fn init(&self, dir: &Path) -> Result<(), GitFailure> {
        self.run(dir, &[OsStr::new("init"), OsStr::new("--quiet")])
            .map(drop)
    }

    /// Whether git, run in `root`, ignores `file` (`git check-ignore -q`:
    /// exit 0 ignored, 1 not). Anything else, such as `root` outside a
    /// repository, is not ignored. For `cuno vendor`'s warning
    /// (`docs/en/specs/dependencies.md`, "vendor (dependencies kept in the
    /// repository)").
    pub fn ignores(&self, root: &Path, file: &Path) -> bool {
        let args: Vec<&OsStr> = SETTINGS
            .iter()
            .map(|s| OsStr::new(*s))
            .chain([
                OsStr::new("check-ignore"),
                OsStr::new("-q"),
                OsStr::new("--"),
                file.as_os_str(),
            ])
            .collect();
        self.runner
            .run_in(&self.program, &args, &self.env, root)
            .is_ok_and(|out| out.success)
    }

    /// Runs `git` with [`SETTINGS`] and `args` in `cwd`.
    fn run(&self, cwd: &Path, args: &[&OsStr]) -> Result<Vec<u8>, GitFailure> {
        let all: Vec<&OsStr> = SETTINGS
            .iter()
            .map(|s| OsStr::new(*s))
            .chain(args.iter().copied())
            .collect();
        let command = || {
            let shown: Vec<String> = args
                .iter()
                .map(|a| a.to_string_lossy().into_owned())
                .collect();
            format!("git {}", shown.join(" "))
        };
        match self.runner.run_in(&self.program, &all, &self.env, cwd) {
            Ok(out) if out.success => Ok(out.stdout),
            Ok(out) => Err(GitFailure {
                command: command(),
                output: String::from_utf8_lossy(&[out.stdout, out.stderr].concat())
                    .trim_end()
                    .to_owned(),
            }),
            Err(e) => Err(GitFailure {
                command: command(),
                output: e.to_string(),
            }),
        }
    }

    /// The names of the tags of the repository at `url`, run in `cwd`
    /// (`docs/en/specs/dependencies.md`, "The index and recipes").
    pub fn tags(&self, cwd: &Path, url: &str) -> Result<Vec<String>, GitFailure> {
        let out = self.run(
            cwd,
            &[
                OsStr::new("ls-remote"),
                OsStr::new("--tags"),
                OsStr::new("--refs"),
                OsStr::new("--"),
                OsStr::new(url),
            ],
        )?;
        Ok(String::from_utf8_lossy(&out)
            .lines()
            .filter_map(|line| line.split_once('\t')?.1.strip_prefix("refs/tags/"))
            .map(str::to_owned)
            .collect())
    }

    /// Makes an empty bare repository at `dir`.
    pub fn init_bare(&self, dir: &Path) -> Result<(), GitFailure> {
        let parent = dir.parent().unwrap_or(dir);
        self.run(
            parent,
            &[
                "init".as_ref(),
                "--quiet".as_ref(),
                "--bare".as_ref(),
                "--".as_ref(),
                dir.as_os_str(),
            ],
        )
        .map(drop)
    }

    /// Fetches `refspecs` from `url` into the bare repository `db`. Every
    /// value is passed after `--`, so a URL a fetched package wrote is never
    /// read as an option such as `--upload-pack`.
    pub fn fetch(&self, db: &Path, url: &str, refspecs: &[String]) -> Result<(), GitFailure> {
        let mut args: Vec<&OsStr> = vec![
            "fetch".as_ref(),
            "--quiet".as_ref(),
            "--force".as_ref(),
            // Only what the refspecs name: the cache keeps no tag it was
            // not asked for.
            "--no-tags".as_ref(),
            "--".as_ref(),
            url.as_ref(),
        ];
        args.extend(refspecs.iter().map(OsStr::new));
        self.run(db, &args).map(drop)
    }

    /// The commit `what` names in `db`, if it names one there.
    pub fn commit_of(&self, db: &Path, what: &str) -> Option<CommitId> {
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
        CommitId::parse(String::from_utf8_lossy(&out).trim())
    }

    /// The files of `commit` in `db`, written into the new directory `into`.
    /// The clone borrows `db`'s objects rather than copying them, and its
    /// repository is then removed, so the directory holds the files alone.
    pub fn checkout(&self, db: &Path, commit: &CommitId, into: &Path) -> Result<(), GitFailure> {
        let parent = into.parent().unwrap_or(into);
        self.run(
            parent,
            &[
                "clone".as_ref(),
                "--quiet".as_ref(),
                "--shared".as_ref(),
                "--no-checkout".as_ref(),
                "--".as_ref(),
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
                // No `--end-of-options` here: git before 2.44 (Ubuntu 24.04
                // has 2.43) refuses it after `checkout --detach`, and a
                // `CommitId` is 40 hexadecimal digits, which git can never
                // read as an option.
                commit.as_str().as_ref(),
            ],
        )?;
        std::fs::remove_dir_all(into.join(".git")).map_err(|e| GitFailure {
            command: format!("removing {}", into.join(".git").display()),
            output: e.to_string(),
        })
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use cuno_toolchain::Output;

    use super::*;

    /// A runner that records each command line and answers as git would
    /// for `rev-parse`.
    #[derive(Default)]
    struct Recording(RefCell<Vec<Vec<OsString>>>);

    impl Runner for Recording {
        fn run(&self, _: &Path, args: &[&OsStr], _: &Env) -> std::io::Result<Output> {
            self.0
                .borrow_mut()
                .push(args.iter().map(|a| a.to_os_string()).collect());
            Ok(Output {
                success: true,
                stdout: b"4b825dc642cb6eb9a060e54bf8d69288fbee4904
"
                .to_vec(),
                stderr: Vec::new(),
            })
        }
    }

    /// Whether `value` comes after `--` or `--end-of-options` in `args`, so
    /// that git reads it as a value whatever it starts with.
    fn after_the_options(args: &[OsString], value: &OsStr) -> bool {
        let end = args
            .iter()
            .position(|a| a == "--" || a == "--end-of-options");
        let at = args.iter().position(|a| a == value);
        matches!((end, at), (Some(end), Some(at)) if end < at)
    }

    /// Every value git is handed, a URL, a revision or a directory, comes
    /// after the end of its options, and the commit checked out is hex
    /// digits that cannot start with `-`, so one a fetched
    /// package wrote is never read as an option such as `--upload-pack`
    /// (`docs/en/specs/dependencies.md`, "Writing `[dependencies]`"). The
    /// values start with `-` to say so; `Cuno.toml`'s reader refuses such a
    /// value before it gets here, which is why this is checked here and not
    /// through it.
    ///
    /// Mutation: remove any one `--` or `--end-of-options` in this file, or
    /// put `--end-of-options` back into the checkout (which git 2.43
    /// refuses); this test fails, naming the command.
    #[test]
    fn every_value_comes_after_the_options() {
        let dir = tempfile::tempdir().unwrap();
        let runner = Recording::default();
        let git = Git {
            program: PathBuf::from("git"),
            env: Env::default(),
            runner: &runner,
        };
        let db = dir.path().join("-db");
        let into = dir.path().join("-into");
        std::fs::create_dir_all(into.join(".git")).unwrap();
        let commit = CommitId::parse("4b825dc642cb6eb9a060e54bf8d69288fbee4904").unwrap();

        git.init_bare(Path::new("-bare")).unwrap();
        git.fetch(
            &db,
            "--upload-pack=x",
            &["+refs/tags/v1:refs/tags/v1".to_owned()],
        )
        .unwrap();
        git.commit_of(&db, "-rev").unwrap();
        git.checkout(Path::new("-db"), &commit, &into).unwrap();
        git.tags(Path::new("."), "--upload-pack=x").unwrap();
        assert!(git.ignores(Path::new("."), Path::new("-file")));

        let commands = runner.0.borrow();
        let expected: [(&str, &OsStr); 7] = [
            ("init", OsStr::new("-bare")),
            ("fetch", OsStr::new("--upload-pack=x")),
            ("rev-parse", OsStr::new("-rev^{commit}")),
            ("clone", OsStr::new("-db")),
            ("checkout", OsStr::new(commit.as_str())),
            ("ls-remote", OsStr::new("--upload-pack=x")),
            ("check-ignore", OsStr::new("-file")),
        ];
        assert_eq!(commands.len(), expected.len(), "{commands:?}");
        for (args, (what, value)) in commands.iter().zip(expected) {
            assert!(args.iter().any(|a| a == what), "{what}: {args:?}");
            if what == "checkout" {
                // A commit, hex digits: never an option, and git 2.43
                // takes no `--end-of-options` after `checkout --detach`.
                assert!(
                    !args.iter().any(|a| a == "--end-of-options" || a == "--"),
                    "{what}: {args:?}"
                );
                assert_eq!(args.last().map(OsString::as_os_str), Some(value));
            } else {
                assert!(after_the_options(args, value), "{what}: {args:?}");
            }
        }
    }

    /// `ignores` answers what git's `check-ignore` says: a file the
    /// `.gitignore` names is ignored, one it does not name is not, and
    /// outside any repository nothing is (`docs/en/specs/dependencies.md`,
    /// "vendor (dependencies kept in the repository)"). Skipped when git
    /// is not on `PATH`.
    ///
    /// Mutation: answer true whatever git's exit code, or false whatever it
    /// is; this test fails.
    #[test]
    fn ignores_answers_as_git_does() {
        let env = Env::from_process();
        let runner = cuno_toolchain::SystemRunner::with_limit(GIT_TIMEOUT);
        let Some(git) = Git::find(&env, &runner) else {
            return;
        };
        let outside = tempfile::tempdir().unwrap();
        let repo = outside.path().join("repo");
        std::fs::create_dir(&repo).unwrap();
        git.init(&repo).unwrap();
        std::fs::write(repo.join(".gitignore"), ".cuno/\n").unwrap();
        assert!(git.ignores(&repo, &repo.join(".cuno").join("config.toml")));
        assert!(!git.ignores(&repo, &repo.join("Cuno.toml")));
        let alone = outside.path().join("alone");
        std::fs::create_dir(&alone).unwrap();
        assert!(!git.ignores(&alone, &alone.join("Cuno.toml")));
    }
}
