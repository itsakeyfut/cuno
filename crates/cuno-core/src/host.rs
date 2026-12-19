//! The operating system cuno runs on, received as a value so that every
//! platform's branch is tested on any machine (`docs/en/specs/architecture.md`,
//! "Dependencies between crates"). One type for every crate: a match on it
//! that does not handle a new host fails to compile.

use std::path::Path;

use crate::NameCase;

/// The host operating system.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostOs {
    /// Windows: executables end in `.exe`, and LLVM and Visual Studio have
    /// standard install locations to look in.
    Windows,
    /// Linux.
    Linux,
    /// macOS (`docs/en/specs/toolchain.md`, "macOS").
    Macos,
    /// Any other system, by the name Rust gives it (`macos`), so that an
    /// error about what cuno cannot do there yet can name the system.
    Other(&'static str),
}

impl HostOs {
    /// The system cuno itself was built for. Only the binary calls this.
    pub fn current() -> HostOs {
        if cfg!(windows) {
            HostOs::Windows
        } else if cfg!(target_os = "linux") {
            HostOs::Linux
        } else if cfg!(target_os = "macos") {
            HostOs::Macos
        } else {
            HostOs::Other(std::env::consts::OS)
        }
    }

    /// How this system's file systems compare names: on Windows and macOS,
    /// whose default file system (APFS) does too, without regard to case
    /// (`docs/en/specs/toolchain.md`, "macOS").
    pub fn name_case(self) -> NameCase {
        match self {
            HostOs::Windows | HostOs::Macos => NameCase::Insensitive,
            HostOs::Linux | HostOs::Other(_) => NameCase::Sensitive,
        }
    }

    /// `name` as an executable file name on this system: the one name a
    /// compiler cuno detects is looked for by. A program found on `PATH` by
    /// other names is looked for by [`HostOs::program_names`].
    pub fn executable(self, name: &str) -> String {
        match self {
            HostOs::Windows => format!("{name}.exe"),
            HostOs::Linux | HostOs::Macos | HostOs::Other(_) => name.to_owned(),
        }
    }

    /// The file names a program written as `name` is looked for by on
    /// `PATH` with [`Env::find_program`], in order: on Windows `<name>.exe`
    /// before `<name>` unless `name` ends in `.exe` already; elsewhere
    /// `name` alone (`docs/en/specs/toolchain.md`, "Detection"). This is
    /// cuno's rule, not `CreateProcess`'s: that adds `.exe` only to a name
    /// with no extension, where this adds it to `python3.12` too.
    /// [`HostOs::executable`] is the single name of a compiler.
    ///
    /// [`Env::find_program`]: crate::Env::find_program
    pub fn program_names(self, name: &str) -> Vec<String> {
        match self {
            HostOs::Windows => {
                let is_exe = name
                    .rsplit_once('.')
                    .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("exe"));
                if is_exe {
                    vec![name.to_owned()]
                } else {
                    vec![format!("{name}.exe"), name.to_owned()]
                }
            }
            HostOs::Linux | HostOs::Macos | HostOs::Other(_) => vec![name.to_owned()],
        }
    }

    /// Whether `path` is a file this host can run: off Windows, one with
    /// any execute permission bit set, so that a file that merely has the
    /// name (a non-executable `git` early on `PATH`) does not hide the real
    /// one later on it, as a shell would not let it. On Windows any file:
    /// there is no such permission. A directory never counts
    /// (`docs/en/specs/toolchain.md`, "Detection").
    ///
    /// The host is cuno's own machine, never a cross-compiling target.
    pub fn can_run(self, path: &Path) -> bool {
        let Ok(meta) = std::fs::metadata(path) else {
            return false;
        };
        match self {
            HostOs::Windows => meta.is_file(),
            HostOs::Linux | HostOs::Macos | HostOs::Other(_) => {
                meta.is_file() && has_execute_permission(&meta)
            }
        }
    }
}

impl HostOs {
    /// Which of `paths` this host can run ([`HostOs::can_run`]), in their
    /// order. A long list is looked at on several threads: under WSL each
    /// directory of `PATH` on a Windows drive takes about 2 ms to look in,
    /// and a lookup goes through about a hundred of them (#934).
    pub fn runnable(self, paths: &[std::path::PathBuf]) -> Vec<bool> {
        // No thread gets fewer than `PER_THREAD` paths, as starting one costs
        // more than looking at a few, and no more than `THREADS` start. The
        // values are judged for WSL's slow directories, not tuned further.
        const PER_THREAD: usize = 8;
        const THREADS: usize = 16;
        if paths.len() <= PER_THREAD {
            return paths.iter().map(|path| self.can_run(path)).collect();
        }
        let chunk = paths.len().div_ceil(THREADS).max(PER_THREAD);
        std::thread::scope(|scope| {
            let parts: Vec<_> = (paths.chunks(chunk))
                .map(|part| {
                    scope.spawn(move || {
                        part.iter()
                            .map(|path| self.can_run(path))
                            .collect::<Vec<_>>()
                    })
                })
                .collect();
            // Joined in the order started, so the answers are in the
            // paths' order whichever thread finished first.
            (parts.into_iter())
                .flat_map(|part| part.join().unwrap_or_else(|e| std::panic::resume_unwind(e)))
                .collect()
        })
    }
}

/// Whether any of the file's execute permission bits is set. Which user
/// they belong to is not checked, so a file only another user may run
/// counts (`docs/en/specs/toolchain.md`, "Detection"). On a file system
/// with no such permission (a Unix host's case tested on Windows), any file
/// counts.
#[cfg(unix)]
fn has_execute_permission(meta: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    meta.permissions().mode() & 0o111 != 0
}
#[cfg(not(unix))]
fn has_execute_permission(_: &std::fs::Metadata) -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A long list of candidates, looked at on several threads, is answered
    /// in the list's order, as one thread would answer it: the first copy
    /// found on `PATH` stays the first (#934).
    ///
    /// Mutations:
    /// - gather the threads' answers in another order than the list's
    /// - drop or repeat a part of the list
    ///
    /// Each makes this test fail.
    #[test]
    fn many_candidates_are_answered_in_their_order() {
        let dir = tempfile::tempdir().unwrap();
        let host = HostOs::current();
        let paths: Vec<std::path::PathBuf> =
            (0..50).map(|n| dir.path().join(format!("p{n}"))).collect();
        // 7 and 8 sit either side of the first thread's last path.
        for n in [0, 7, 8, 23, 49] {
            std::fs::write(&paths[n], "").unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&paths[n], std::fs::Permissions::from_mode(0o755))
                    .unwrap();
            }
        }
        let one_by_one: Vec<bool> = paths.iter().map(|path| host.can_run(path)).collect();
        assert_eq!(host.runnable(&paths), one_by_one);
        assert_eq!(one_by_one.iter().filter(|&&can| can).count(), 5);
    }

    /// Mutation: drop or misplace the `.exe` suffix; this test fails.
    #[test]
    fn executables_are_named_for_the_host() {
        assert_eq!(HostOs::Windows.executable("clang"), "clang.exe");
        assert_eq!(HostOs::Linux.executable("clang"), "clang");
        assert_eq!(HostOs::Macos.executable("clang"), "clang");
        assert_eq!(HostOs::Other("freebsd").executable("clang"), "clang");
    }

    /// Windows and macOS compare names without regard to case; Linux and
    /// any other host compare them case-sensitively.
    ///
    /// Mutation: make `HostOs::Other(_)` or Linux case-insensitive, or
    /// Windows or macOS case-sensitive; this test fails.
    #[test]
    fn windows_and_macos_compare_names_without_case() {
        assert_eq!(HostOs::Windows.name_case(), NameCase::Insensitive);
        assert_eq!(HostOs::Macos.name_case(), NameCase::Insensitive);
        assert_eq!(HostOs::Linux.name_case(), NameCase::Sensitive);
        assert_eq!(HostOs::Other("freebsd").name_case(), NameCase::Sensitive);
    }

    /// On Windows a program is looked for as `CreateProcess` looks: the
    /// name with `.exe` first, unless it has `.exe` already in any case;
    /// elsewhere by its name alone (`docs/en/specs/toolchain.md`,
    /// "Detection").
    ///
    /// Mutation: add `.exe` off Windows, drop the bare name on Windows, or
    /// add `.exe` to a name that has it; this test fails.
    #[test]
    fn a_program_is_looked_for_by_the_names_its_system_gives_it() {
        assert_eq!(HostOs::Windows.program_names("git"), ["git.exe", "git"]);
        assert_eq!(
            HostOs::Windows.program_names("python3.12"),
            ["python3.12.exe", "python3.12"]
        );
        assert_eq!(HostOs::Windows.program_names("tool.EXE"), ["tool.EXE"]);
        for host in [HostOs::Linux, HostOs::Macos, HostOs::Other("freebsd")] {
            assert_eq!(host.program_names("git"), ["git"], "{host:?}");
            assert_eq!(host.program_names("tool.exe"), ["tool.exe"], "{host:?}");
        }
    }
}
