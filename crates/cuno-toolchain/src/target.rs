//! The system a build makes programs for. Like the host, it is passed in
//! as a value, so that each system's output can be tested on any machine
//! (`docs/en/specs/architecture.md`, "Dependencies between crates"). The
//! host decides how tools are found and names compared; the target decides
//! what the build writes.

use crate::compiler::CompilerKind;
use crate::{HostOs, ToolchainError};

/// An operating system cuno builds programs for. Every fact about the
/// files a build writes is a `match` on it, so a new system cannot be
/// added without deciding each one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetOs {
    /// Windows, with the MSVC ABI or MinGW's.
    Windows,
    /// Linux (`docs/en/specs/toolchain.md`, "Linux").
    Linux,
    /// macOS on arm64 (`docs/en/specs/toolchain.md`, "macOS").
    Macos,
}

/// The kind of file a target's linker writes. The decisions about a link
/// that differ between today's targets (soname and `$ORIGIN` or subsystem
/// and import library, position-independent code, the linker and its LTO
/// level, the C++ driver, the runtime flags) are a `match` on it rather
/// than on the system's name, so a system that writes another kind
/// (Mach-O on macOS) is a compile error at each. Some of them follow today
/// from the format only because each format has one ABI here: the C++
/// driver, lld and the runtime flags are the ABI's and standard library's,
/// and a target that shares a format but not those (Android's libc++, a
/// MinGW Clang) needs a fact of its own for them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinaryFormat {
    /// PE/COFF, Windows's, with the MSVC ABI or MinGW's.
    Coff,
    /// ELF, Linux's.
    Elf,
    /// Mach-O, macOS's.
    MachO,
}

/// What a build makes programs for.
///
/// A build takes it beside the host, as an argument of its own, though
/// today one follows from the other ([`Target::native`]): the host decides
/// how tools are found and names compared, the target what is written, and
/// the two diverge once a build can be asked for another target (#620).
/// That is why functions that take both may carry more arguments than
/// clippy likes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Target {
    os: TargetOs,
}

impl Target {
    /// The target of a build on `host` for itself, since cuno does not
    /// cross-compile yet. A host cuno cannot build on yet is an error that
    /// names it.
    pub fn native(host: HostOs) -> Result<Target, ToolchainError> {
        let os = match host {
            HostOs::Windows => TargetOs::Windows,
            HostOs::Linux => TargetOs::Linux,
            HostOs::Macos => TargetOs::Macos,
            HostOs::Other(os) => return Err(ToolchainError::UnsupportedHost { os }),
        };
        Ok(Target { os })
    }

    /// The operating system it makes programs for.
    pub fn os(self) -> TargetOs {
        self.os
    }

    /// The kind of file its linker writes.
    pub fn format(self) -> BinaryFormat {
        match self.os {
            TargetOs::Windows => BinaryFormat::Coff,
            TargetOs::Linux => BinaryFormat::Elf,
            TargetOs::Macos => BinaryFormat::MachO,
        }
    }

    /// `name` as an executable or test executable file name
    /// (`docs/en/specs/build.md`, "Output").
    pub fn executable(self, name: &str) -> String {
        match self.os {
            TargetOs::Windows => format!("{name}.exe"),
            TargetOs::Linux | TargetOs::Macos => name.to_owned(),
        }
    }

    /// What an object file's name ends with, after its source's whole name
    /// (`docs/en/specs/build.md`, "Output"). Every compiler cuno uses on
    /// Windows writes `.obj`, MinGW's GCC included.
    pub fn object_suffix(self) -> &'static str {
        match self.os {
            TargetOs::Windows => ".obj",
            TargetOs::Linux | TargetOs::Macos => ".o",
        }
    }
}

/// The target triple for compiles by `kind` on `target`. It is passed to
/// the LLVM drivers (clang, clang-cl) as `--target` and to the Clang-based
/// tools that read a compile command. `None` means no triple is passed,
/// and the driver and the tools build for their own default. cl itself is
/// never given a triple; its value is passed after `--` to a tool that
/// reads a cl command. Windows GCC's value is also the `-dumpmachine`
/// output that selection requires of a GCC (`select::gcc_release`).
///
/// On Windows every compiler builds for an ABI the driver might not take
/// by default: cl and the LLVM drivers for the MSVC ABI, so the objects
/// link with MSVC-built libraries, and GCC for MinGW-w64, which a
/// Clang-based tool reading GCC's command would not otherwise assume
/// (`docs/en/specs/build.md`, "Settings and flags" and "Output"). On Linux
/// and macOS the target is the compiler's default, the host's, and cuno
/// passes no `--target` (`docs/en/specs/toolchain.md`, "Linux",
/// "macOS"). Apple Clang is not available on Windows; it would be given
/// the LLVM drivers' value.
pub fn triple(target: Target, kind: CompilerKind) -> Option<&'static str> {
    match target.os {
        TargetOs::Windows => Some(match kind {
            CompilerKind::Msvc
            | CompilerKind::Clang
            | CompilerKind::ClangCl
            | CompilerKind::AppleClang => "x86_64-pc-windows-msvc",
            CompilerKind::Gcc => "x86_64-w64-mingw32",
        }),
        TargetOs::Linux | TargetOs::Macos => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Windows builds for Windows and Linux for Linux; any other system is
    /// an error naming it.
    ///
    /// Mutation: map Linux to Windows, or give another system a target;
    /// this test fails.
    #[test]
    fn a_host_builds_for_itself() {
        assert_eq!(
            Target::native(HostOs::Windows).unwrap().os(),
            TargetOs::Windows
        );
        assert_eq!(Target::native(HostOs::Linux).unwrap().os(), TargetOs::Linux);
        let err = Target::native(HostOs::Other("macos")).unwrap_err();
        assert!(err.to_string().contains("macos"), "{err}");
    }

    /// Windows writes PE/COFF and Linux ELF.
    ///
    /// Mutation: give Linux COFF or Windows ELF; this test fails (and so do
    /// the link and CMake tests that follow from it).
    #[test]
    fn each_system_writes_its_format() {
        let format = |host| Target::native(host).unwrap().format();
        assert_eq!(format(HostOs::Windows), BinaryFormat::Coff);
        assert_eq!(format(HostOs::Linux), BinaryFormat::Elf);
    }

    /// Executables end in `.exe` on Windows and have no suffix on Linux;
    /// objects end in `.obj` and `.o`.
    ///
    /// Mutation: give Linux `.exe` or `.obj`, or Windows `.o`; this test
    /// fails.
    #[test]
    fn output_names_follow_the_target() {
        let windows = Target {
            os: TargetOs::Windows,
        };
        let linux = Target {
            os: TargetOs::Linux,
        };
        assert_eq!(windows.executable("app"), "app.exe");
        assert_eq!(linux.executable("app"), "app");
        assert_eq!(windows.object_suffix(), ".obj");
        assert_eq!(linux.object_suffix(), ".o");
    }

    /// On Windows cl and the LLVM drivers build for the MSVC ABI and GCC
    /// for MinGW-w64; on Linux no compiler is given a triple.
    ///
    /// Mutation: give a Linux compiler `x86_64-pc-windows-msvc`, or give
    /// Windows GCC the MSVC triple; this test fails.
    #[test]
    fn each_compiler_is_told_its_target_s_triple() {
        let windows = Target {
            os: TargetOs::Windows,
        };
        let linux = Target {
            os: TargetOs::Linux,
        };
        let told = |target| -> Vec<Option<&str>> {
            CompilerKind::ALL
                .iter()
                .map(|&kind| triple(target, kind))
                .collect()
        };
        let msvc = Some("x86_64-pc-windows-msvc");
        assert_eq!(
            told(windows),
            [msvc, msvc, msvc, Some("x86_64-w64-mingw32"), msvc]
        );
        assert_eq!(told(linux), [None, None, None, None, None]);
        let macos = Target::native(HostOs::Macos).unwrap();
        assert_eq!(told(macos), [None, None, None, None, None]);
    }
}
