//! The environment snapshot the binary passes to libraries, which never read
//! the process environment themselves (`docs/en/specs/architecture.md`,
//! "Dependencies between crates").

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};

/// How names are compared. An `Env`'s says how its variable names
/// compare; how this host's paths compare is `HostOs::name_case`, which
/// differs on macOS (`docs/en/specs/manifest.md`, "File layout").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NameCase {
    /// `Path` and `PATH` are one name (Windows).
    Insensitive,
    /// `Path` and `PATH` are two names (other systems).
    Sensitive,
}

/// Environment variables, looked up by name.
#[derive(Clone, Debug)]
pub struct Env {
    case: NameCase,
    /// Keyed by the name as compared (see `key`); the value keeps the name
    /// as it was spelled, for passing the environment on to a child process.
    vars: BTreeMap<OsString, (OsString, OsString)>,
}

impl Default for Env {
    /// An empty environment that compares names as this platform does.
    fn default() -> Env {
        Env::from_pairs([], NameCase::host())
    }
}

impl NameCase {
    /// How the operating system cuno is running on compares variable names.
    /// Used only for the process's own environment ([`Env::from_process`],
    /// and `Env::default`): the host is
    /// otherwise received as a value (`docs/en/specs/architecture.md`), and
    /// every other `Env` is built with an explicit `NameCase`, so both
    /// behaviours are tested on any system.
    pub fn host() -> NameCase {
        if cfg!(windows) {
            NameCase::Insensitive
        } else {
            NameCase::Sensitive
        }
    }
}

impl NameCase {
    /// `name` as compared: two names are one when these are equal.
    pub fn fold(self, name: &OsStr) -> OsString {
        fold(name, self)
    }

    /// Whether `a` and `b` are one name.
    pub fn same(self, a: &str, b: &str) -> bool {
        fold(OsStr::new(a), self) == fold(OsStr::new(b), self)
    }
}

impl Env {
    /// The directories on `PATH` a program is searched in, in order: only
    /// absolute ones. An empty or relative entry would be resolved against
    /// cuno's working directory, often the project, which can hold a file
    /// named like the program (`docs/en/specs/toolchain.md`, "LLVM
    /// (clang / clang-cl / clang-format / clang-tidy)").
    pub fn search_dirs(&self) -> Vec<std::path::PathBuf> {
        self.get("PATH")
            .map(|path| {
                std::env::split_paths(path)
                    .filter(|d| d.is_absolute())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The program on `PATH` named one of `names`: in each directory of
    /// [`Env::search_dirs`], in order, the first of `names` that `host` can
    /// run ([`HostOs::can_run`]), so that a file of the name that cannot run
    /// does not hide the real program later on `PATH`
    /// (`docs/en/specs/toolchain.md`, "Detection"). [`HostOs::program_names`]
    /// gives the names a program is looked for by.
    ///
    /// [`HostOs::can_run`]: crate::HostOs::can_run
    /// [`HostOs::program_names`]: crate::HostOs::program_names
    pub fn find_program(
        &self,
        names: &[impl AsRef<str>],
        host: crate::HostOs,
    ) -> Option<std::path::PathBuf> {
        let candidates: Vec<std::path::PathBuf> = (self.search_dirs().into_iter())
            .flat_map(|dir| names.iter().map(move |name| dir.join(name.as_ref())))
            .collect();
        // A batch at a time, each looked at in parallel, so a hit in an early
        // directory does not wait for lookups in every later one. Sixteen is
        // two of `HostOs::runnable`'s threads.
        candidates.chunks(16).find_map(|batch| {
            let runnable = host.runnable(batch);
            (batch.iter().zip(runnable))
                .find(|(_, can)| *can)
                .map(|(path, _)| path.clone())
        })
    }

    /// How this environment's variable names are compared. Paths compare as
    /// `HostOs::name_case` says, not by this.
    pub fn case(&self) -> NameCase {
        self.case
    }

    /// The environment of the running process. Only the binary calls this.
    pub fn from_process() -> Env {
        Env::from_pairs(std::env::vars_os(), NameCase::host())
    }

    /// An environment holding exactly `pairs`, with names compared according
    /// to `case`; a later pair replaces an earlier one with the same name.
    pub fn from_pairs(
        pairs: impl IntoIterator<Item = (OsString, OsString)>,
        case: NameCase,
    ) -> Env {
        let vars = pairs
            .into_iter()
            .map(|(name, value)| (fold(&name, case), (name, value)))
            .collect();
        Env { case, vars }
    }

    /// The value of `name`, if it is set.
    pub fn get(&self, name: &str) -> Option<&OsStr> {
        self.vars
            .get(&fold(OsStr::new(name), self.case))
            .map(|(_, value)| value.as_os_str())
    }

    /// The value of cuno's own variable `name` (`CUNO_HOME` and the like),
    /// or `None` when it is unset or empty: an empty one counts as unset
    /// (`docs/en/specs/manifest.md`, "Two levels of settings"). Not for
    /// `NO_COLOR`, which is set even when empty.
    pub fn set_value(&self, name: &str) -> Option<&OsStr> {
        self.get(name).filter(|value| !value.is_empty())
    }

    /// Every variable, as (name as spelled, value), for giving a child
    /// process exactly this environment.
    pub fn vars(&self) -> impl Iterator<Item = (&OsStr, &OsStr)> {
        self.vars
            .values()
            .map(|(name, value)| (name.as_os_str(), value.as_os_str()))
    }

    /// This environment with `name` set to `value`, replacing any variable
    /// that has the same name as this environment compares names.
    pub fn with(&self, name: &str, value: OsString) -> Env {
        let mut env = self.clone();
        env.vars
            .insert(fold(OsStr::new(name), self.case), (name.into(), value));
        env
    }

    /// This environment with `PATH` holding `first`'s entries, then those
    /// of its own `PATH` that `first` does not hold, in their order: a
    /// program is then found where `first` puts it before where this
    /// environment added it. Entries are compared as the file system names
    /// them, so none is listed twice, and only absolute ones are kept, as
    /// [`Env::search_dirs`] keeps: an empty or relative one would put the
    /// rule's working directory, the project, before the rest. With no
    /// `first`, the environment is returned unchanged
    /// (`docs/en/specs/build.md`, "Custom rules").
    pub fn with_path_first(&self, first: Option<&OsStr>) -> Env {
        let Some(first) = first else {
            return self.clone();
        };
        let own: Vec<std::path::PathBuf> = self
            .get("PATH")
            .map(|p| std::env::split_paths(p).collect())
            .unwrap_or_default();
        // Each entry is resolved once. Comparing every pair with
        // `paths::same` queries the file system twice per pair; with a PATH
        // of eighty entries that added over half a second to every command.
        let mut dirs: Vec<std::path::PathBuf> = Vec::new();
        let mut places: Vec<crate::paths::Place> = Vec::new();
        for dir in std::env::split_paths(first).chain(own) {
            if !dir.is_absolute() {
                continue;
            }
            let place = crate::paths::Place::of(&dir, self.case);
            if !places.iter().any(|p| p.same(&place)) {
                places.push(place);
                dirs.push(dir);
            }
        }
        match std::env::join_paths(dirs) {
            Ok(path) => self.with("PATH", path),
            // An entry that cannot be joined back (one holding the
            // separator) leaves the environment as it was.
            Err(_) => self.clone(),
        }
    }

    /// This environment without the variables named in `names`, compared as
    /// this environment compares names.
    pub fn without(&self, names: &[&str]) -> Env {
        let mut env = self.clone();
        for name in names {
            env.vars.remove(&fold(OsStr::new(name), self.case));
        }
        env
    }
}

/// The name as compared. Case-insensitive names are upper-cased one character
/// at a time, keeping a character whose upper case is more than one character
/// (such as `ß`): Windows folds names character by character, so `ß` must not
/// become `SS`. Names that are not valid Unicode are kept as they are.
pub(crate) fn fold(name: &OsStr, case: NameCase) -> OsString {
    match (case, name.to_str()) {
        (NameCase::Insensitive, Some(name)) => name
            .chars()
            .map(|c| {
                let mut upper = c.to_uppercase();
                match (upper.next(), upper.next()) {
                    (Some(u), None) => u,
                    _ => c,
                }
            })
            .collect::<String>()
            .into(),
        _ => name.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A rule's `PATH` holds the user's entries first, then those the
    /// compiler's environment added, each listed once. Two entries that
    /// differ only in case are one entry where names fold and two where they
    /// do not. Empty and relative entries are left out. With no user `PATH`,
    /// the environment is unchanged (`docs/en/specs/build.md`, "Custom
    /// rules").
    ///
    /// Mutations:
    /// - keep the environment's own order
    /// - list a directory twice
    /// - compare entries by their spelling
    /// - compare entries always without case
    /// - keep an empty or relative entry
    ///
    /// Each makes this test fail.
    #[test]
    fn the_user_s_path_comes_first_and_each_entry_once() {
        let dir = |n: &str| std::env::temp_dir().join(n);
        let joined = |dirs: &[std::path::PathBuf]| std::env::join_paths(dirs).unwrap();
        let env = Env::from_pairs(
            [(
                "PATH".into(),
                joined(&[dir("sdk"), dir("user"), dir("Other")]),
            )],
            NameCase::Insensitive,
        );
        let mut user = joined(&[dir("user"), dir("other"), dir("user")]);
        // An empty and a relative entry, which are not kept.
        user.push(if cfg!(windows) { ";;bin" } else { "::bin" });
        let first = env.with_path_first(Some(&user));
        let path: Vec<_> = std::env::split_paths(first.get("PATH").unwrap()).collect();
        assert_eq!(path, [dir("user"), dir("other"), dir("sdk")]);
        assert_eq!(env.with_path_first(None).get("PATH"), env.get("PATH"));

        // Where names are compared as written, `Other` and `other` are two.
        let sensitive = Env::from_pairs(
            [("PATH".into(), joined(&[dir("Other")]))],
            NameCase::Sensitive,
        );
        let both = sensitive.with_path_first(Some(&joined(&[dir("other")])));
        let path: Vec<_> = std::env::split_paths(both.get("PATH").unwrap()).collect();
        assert_eq!(path.len(), 2, "{path:?}");
    }

    /// Only `PATH`'s absolute entries are searched, in their order; an
    /// empty or relative one is left out.
    ///
    /// Mutation: keep relative or empty entries, or drop the order; this
    /// test fails.
    #[test]
    fn only_absolute_path_entries_are_searched() {
        let a = std::env::temp_dir().join("a");
        let b = std::env::temp_dir().join("b");
        let path = std::env::join_paths([b.clone(), "rel".into(), "".into(), a.clone()]).unwrap();
        let env = Env::from_pairs([("PATH".into(), path)], NameCase::Insensitive);
        assert_eq!(env.search_dirs(), [b, a]);
        assert!(
            Env::from_pairs([], NameCase::Insensitive)
                .search_dirs()
                .is_empty()
        );
    }

    fn env(pairs: &[(&str, &str)], case: NameCase) -> Env {
        Env::from_pairs(pairs.iter().map(|(n, v)| (n.into(), v.into())), case)
    }

    /// An empty value counts as unset for `set_value` and not for `get`.
    ///
    /// Mutation: let `set_value` return an empty value or drop a non-empty
    /// one, or make `get` drop an empty one; this test fails.
    #[test]
    fn an_empty_value_is_unset_for_set_value_only() {
        let e = env(
            &[("CUNO_HOME", ""), ("CUNO_COMPILER", "clang")],
            NameCase::Insensitive,
        );
        assert_eq!(e.set_value("CUNO_HOME"), None);
        assert_eq!(e.get("CUNO_HOME"), Some(OsStr::new("")));
        assert_eq!(e.set_value("CUNO_COMPILER"), Some(OsStr::new("clang")));
        assert_eq!(e.set_value("CUNO_TARGET_DIR"), None);
    }

    /// Mutation: make `fold` ignore `case`, in either direction, or have an
    /// `Env` report another case than it was built with; this test fails.
    #[test]
    fn names_are_compared_as_the_case_says() {
        let windows = env(&[("Path", "C:\\bin")], NameCase::Insensitive);
        assert_eq!(windows.get("PATH"), Some(OsStr::new("C:\\bin")));
        assert_eq!(windows.get("path"), Some(OsStr::new("C:\\bin")));
        let other = env(&[("Path", "/bin")], NameCase::Sensitive);
        assert_eq!(other.get("Path"), Some(OsStr::new("/bin")));
        assert_eq!(other.get("PATH"), None);
        assert_eq!(
            (windows.case(), other.case()),
            (NameCase::Insensitive, NameCase::Sensitive)
        );
        assert!(NameCase::Insensitive.same("Main", "MAIN"));
        assert!(!NameCase::Sensitive.same("Main", "MAIN"));
    }

    /// Mutation: upper-case with `str::to_uppercase` (which turns `ß` into
    /// `SS`); this test fails.
    #[test]
    fn folding_is_character_by_character() {
        let e = env(&[("STRAßE", "1")], NameCase::Insensitive);
        assert_eq!(e.get("straße"), Some(OsStr::new("1")));
        assert_eq!(e.get("STRASSE"), None);
    }

    /// Mutation: make `without` compare names case-sensitively, or make `vars`
    /// return the folded key instead of the spelling; this test fails.
    #[test]
    fn without_removes_by_name_and_vars_keeps_the_spelling() {
        let e = env(
            &[("Path", "C:\\bin"), ("cl", "/nologo")],
            NameCase::Insensitive,
        );
        let rest = e.without(&["CL"]);
        assert_eq!(rest.get("cl"), None);
        let vars: Vec<_> = rest.vars().collect();
        assert_eq!(vars, [(OsStr::new("Path"), OsStr::new("C:\\bin"))]);
    }

    /// Mutation: keep the first of two pairs with the same name; this test
    /// fails.
    /// Mutation: insert under the name as spelled instead of as compared;
    /// this test fails (`Path` would survive beside `PATH`).
    #[test]
    fn with_replaces_a_variable_spelled_differently() {
        let env = env(&[("Path", "old")], NameCase::Insensitive).with("path", "new".into());
        assert_eq!(env.get("PATH"), Some(OsStr::new("new")));
        assert_eq!(env.vars().count(), 1);
    }

    #[test]
    fn a_later_pair_replaces_an_earlier_one() {
        let e = env(
            &[("CUNO_X", "first"), ("CUNO_X", "second")],
            NameCase::Sensitive,
        );
        assert_eq!(e.get("CUNO_X"), Some(OsStr::new("second")));
    }

    /// Mutation: make `from_process` return an empty environment; this test
    /// fails (`PATH` is set in every process the tests run in).
    #[test]
    fn from_process_reads_the_process_environment() {
        assert!(Env::from_process().get("PATH").is_some());
    }

    /// Mutation: make `NameCase::host` return the other variant; this test
    /// fails.
    #[test]
    fn the_host_case_matches_the_platform() {
        let expected = if cfg!(windows) {
            NameCase::Insensitive
        } else {
            NameCase::Sensitive
        };
        assert_eq!(NameCase::host(), expected);
    }

    /// A program in a directory past the first few is found, and the
    /// first of two is the one found, though the directories are looked in
    /// a batch at a time (#934).
    ///
    /// Mutations:
    /// - look in the first batch only
    /// - take the match of a later batch over an earlier one
    ///
    /// Each makes this test fail.
    #[test]
    fn a_program_past_the_first_batch_is_found_and_the_first_wins() {
        use crate::HostOs;
        let root = tempfile::tempdir().unwrap();
        let dirs: Vec<std::path::PathBuf> = (0..40)
            .map(|n| {
                let dir = root.path().join(format!("d{n}"));
                std::fs::create_dir(&dir).unwrap();
                dir
            })
            .collect();
        let env = Env::from_pairs(
            [("PATH".into(), std::env::join_paths(&dirs).unwrap())],
            NameCase::Sensitive,
        );
        // Each directory is one candidate, so 20 and 35 are in the second
        // and third batches of sixteen.
        for n in [35, 20] {
            std::fs::write(dirs[n].join("tool"), "").unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(
                    dirs[n].join("tool"),
                    std::fs::Permissions::from_mode(0o755),
                )
                .unwrap();
            }
            assert_eq!(
                env.find_program(&["tool"], HostOs::current()),
                Some(dirs[n].join("tool")),
                "{n}"
            );
        }
    }

    /// The program found is in the first absolute `PATH` directory that
    /// holds a file of one of the names that the host can run; within that
    /// directory the names are tried in order. Off Windows a file without
    /// the execute permission is skipped for the next one; on Windows any
    /// file will do (`docs/en/specs/toolchain.md`, "Detection").
    ///
    /// Mutations:
    /// - take the last match
    /// - try the directories in each name's order rather than the names in
    ///   each directory's
    /// - let `can_run` accept a directory
    /// - drop the execute check in `can_run`
    ///
    /// Each makes this test fail; the last one only on Unix, where that
    /// check exists.
    #[test]
    fn a_program_is_the_first_runnable_file_on_path() {
        use crate::HostOs;
        let root = tempfile::tempdir().unwrap();
        let dir = |name: &str| {
            let dir = root.path().join(name);
            std::fs::create_dir(&dir).unwrap();
            dir
        };
        let (plain, first, second) = (dir("plain"), dir("first"), dir("second"));

        let runnable_file = |path: &std::path::Path| {
            std::fs::write(path, "").unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
            }
        };
        // A directory with a program's name is not a program.
        std::fs::create_dir(first.join("tool")).unwrap();
        runnable_file(&second.join("tool"));
        std::fs::write(plain.join("git"), "").unwrap();
        runnable_file(&first.join("git"));
        runnable_file(&second.join("git.exe"));
        runnable_file(&second.join("git"));
        let on = |dirs: &[&std::path::PathBuf]| {
            Env::from_pairs(
                [("PATH".into(), std::env::join_paths(dirs).unwrap())],
                NameCase::Sensitive,
            )
        };
        // The first directory that has one, whatever comes after.
        assert_eq!(
            on(&[&first, &second]).find_program(&["git.exe", "git"], HostOs::Windows),
            Some(first.join("git"))
        );
        // In a directory, the names in their order.
        assert_eq!(
            on(&[&second]).find_program(&["git.exe", "git"], HostOs::Windows),
            Some(second.join("git.exe"))
        );
        assert_eq!(
            on(&[&plain]).find_program(&["nothing"], HostOs::Linux),
            None
        );
        for host in [HostOs::Windows, HostOs::Linux] {
            assert_eq!(
                on(&[&first, &second]).find_program(&["tool"], host),
                Some(second.join("tool")),
                "{host:?}"
            );
        }
        if cfg!(unix) {
            // A file that cannot run is passed over off Windows.
            assert_eq!(
                on(&[&plain, &second]).find_program(&["git"], HostOs::Linux),
                Some(second.join("git"))
            );
            assert_eq!(on(&[&plain]).find_program(&["git"], HostOs::Linux), None);
        } else {
            // Windows has no such permission: any file runs.
            assert_eq!(
                on(&[&plain, &second]).find_program(&["git"], HostOs::Windows),
                Some(plain.join("git"))
            );
        }
    }
}
