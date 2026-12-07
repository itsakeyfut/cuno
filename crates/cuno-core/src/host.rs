//! The operating system cuno runs on, received as a value so that every
//! platform's branch is tested on any machine (`docs/en/specs/architecture.md`,
//! "Dependencies between crates"). One type for every crate: a match on it
//! that does not say what a new host does fails to compile.

use crate::NameCase;

/// The host operating system.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostOs {
    /// Windows: executables end in `.exe`, and LLVM and Visual Studio have
    /// standard install locations to look in.
    Windows,
    /// Linux.
    Linux,
    /// macOS (`docs/en/specs/toolchain.md`, "macOS (M8)").
    Macos,
    /// Any other system, by the name Rust gives it (`macos`), so that what
    /// cuno cannot do there yet can say where it is.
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
    /// (`docs/en/specs/toolchain.md`, "macOS (M8)").
    pub fn name_case(self) -> NameCase {
        match self {
            HostOs::Windows | HostOs::Macos => NameCase::Insensitive,
            HostOs::Linux | HostOs::Other(_) => NameCase::Sensitive,
        }
    }

    /// `name` as an executable file name on this system.
    pub fn executable(self, name: &str) -> String {
        match self {
            HostOs::Windows => format!("{name}.exe"),
            HostOs::Linux | HostOs::Macos | HostOs::Other(_) => name.to_owned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Mutation: drop or misplace the `.exe` suffix; this test fails.
    #[test]
    fn executables_are_named_for_the_host() {
        assert_eq!(HostOs::Windows.executable("clang"), "clang.exe");
        assert_eq!(HostOs::Linux.executable("clang"), "clang");
        assert_eq!(HostOs::Macos.executable("clang"), "clang");
        assert_eq!(HostOs::Other("freebsd").executable("clang"), "clang");
    }

    /// Windows and macOS compare names without regard to case; Linux and
    /// any other host with it.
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
}
