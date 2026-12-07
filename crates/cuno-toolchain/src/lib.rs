//! Compiler abstraction, detection, per-compiler implementations, and flag
//! translation.
//!
//! See `docs/en/specs/toolchain.md`.

pub mod compiler;
mod error;
pub mod flags;
pub mod gcc;
pub mod llvm;
pub mod msvc;
pub mod prepare;
pub mod probe;
mod run;
pub mod select;
pub mod short_path;
mod target;
mod version;

/// The host, defined in `cuno-core` so that every crate takes the same
/// type; re-exported for the crates that know it from here.
pub use cuno_core::HostOs;
pub use error::ToolchainError;
pub use run::{Output, Runner, SystemRunner, TOOL_TIMEOUT};
pub use target::{BinaryFormat, Target, TargetOs, triple};
pub use version::Version;
