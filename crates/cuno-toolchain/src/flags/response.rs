//! How a link or an archive passes arguments that grow with the objects:
//! through a response file on Windows, quoted by the rules of the tool
//! that reads it (`docs/en/specs/build.md`, "Response files").

use crate::compiler::CompilerKind;
use crate::{Target, TargetOs};

/// The rules a tool reads a response file with (`docs/en/specs/build.md`,
/// "Response files").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quoting {
    /// Windows' command-line rules: MSVC's tools, clang-cl and `llvm-lib`.
    Windows,
    /// GNU's: GCC, clang (on Windows too) and `ar`.
    Gnu,
}

/// How a link for `target` through `kind`'s driver reads its response
/// file: `None` off Windows, where the arguments are passed as they are.
pub fn link_quoting(target: Target, kind: CompilerKind) -> Option<Quoting> {
    if target.os() != TargetOs::Windows {
        return None;
    }
    Some(match kind {
        CompilerKind::Msvc | CompilerKind::ClangCl => Quoting::Windows,
        // The clang driver reads GNU rules on Windows too.
        CompilerKind::Clang | CompilerKind::Gcc | CompilerKind::AppleClang => Quoting::Gnu,
    })
}

/// How the archiver [`archiver`](super::archiver) picks for `target` and
/// `kind` reads its response file: `None` off Windows. The rows follow the
/// archiver's choice of tool: `lib` and `llvm-lib` read Windows rules, and
/// `ar` reads GNU ones.
pub fn archive_quoting(target: Target, kind: CompilerKind) -> Option<Quoting> {
    if target.os() != TargetOs::Windows {
        return None;
    }
    Some(match kind {
        // `lib`, and `llvm-lib` for both Clangs.
        CompilerKind::Msvc | CompilerKind::ClangCl | CompilerKind::Clang => Quoting::Windows,
        // `ar`.
        CompilerKind::Gcc | CompilerKind::AppleClang => Quoting::Gnu,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::HostOs;

    /// Each compiler's link and archive on Windows read the rules of the
    /// tool that runs them, and nothing uses a response file elsewhere.
    ///
    /// Mutations:
    /// - swap the link rows of MSVC and clang;
    /// - read clang's archive with GNU rules;
    /// - return a quoting on Linux or macOS.
    ///
    /// Each makes this test fail.
    #[test]
    fn each_tool_reads_its_own_quoting() {
        let windows = Target::native(HostOs::Windows).unwrap();
        for (kind, link, archive) in [
            (CompilerKind::Msvc, Quoting::Windows, Quoting::Windows),
            (CompilerKind::ClangCl, Quoting::Windows, Quoting::Windows),
            (CompilerKind::Clang, Quoting::Gnu, Quoting::Windows),
            (CompilerKind::Gcc, Quoting::Gnu, Quoting::Gnu),
            (CompilerKind::AppleClang, Quoting::Gnu, Quoting::Gnu),
        ] {
            assert_eq!(link_quoting(windows, kind), Some(link), "{kind:?}");
            assert_eq!(archive_quoting(windows, kind), Some(archive), "{kind:?}");
        }
        for host in [HostOs::Linux, HostOs::Macos] {
            let target = Target::native(host).unwrap();
            for kind in [
                CompilerKind::Gcc,
                CompilerKind::Clang,
                CompilerKind::AppleClang,
            ] {
                assert_eq!(link_quoting(target, kind), None, "{host:?}");
                assert_eq!(archive_quoting(target, kind), None, "{host:?}");
            }
        }
    }
}
