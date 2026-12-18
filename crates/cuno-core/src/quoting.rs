//! The rules a tool reads a response file with: how a long command line
//! passed in a file is quoted (`docs/en/specs/build.md`, "Response files").
//! `cuno-toolchain` decides which rules each compiler's tools take, and
//! `cuno-engine` writes the file by them
//! (`docs/en/specs/architecture.md`, "What goes in `cuno-core`").

/// The rules a tool reads a response file with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quoting {
    /// Windows' command-line rules: MSVC's tools, clang-cl and `llvm-lib`.
    Windows,
    /// GNU's: GCC, clang (on Windows too) and `ar`.
    Gnu,
}
