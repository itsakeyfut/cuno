//! Compiler abstraction, detection, per-compiler implementations, and flag
//! translation.
//!
//! See `docs/en/specs/toolchain.md`.

pub mod compiler;
pub mod coverage;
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
/// type; re-exported for the crates that import it from here.
pub use cuno_core::HostOs;
pub use error::ToolchainError;
pub use run::{Output, Runner, SystemRunner, TOOL_TIMEOUT};
pub use target::{BinaryFormat, Target, TargetOs, triple};
pub use version::Version;

/// Helpers the unit tests share.
#[cfg(test)]
pub(crate) mod test_files {
    use std::path::Path;

    /// An empty file at `path` that a Unix host can run: detection passes
    /// over a file without the execute permission (`docs/en/specs/toolchain.md`,
    /// "Detection"), so a stand-in for a compiler needs it.
    pub(crate) fn runnable_file(path: &Path) {
        std::fs::write(path, "").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    }
}
