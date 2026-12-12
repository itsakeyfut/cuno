//! `cuno ide`: files an IDE reads to build and debug the project with cuno
//! (`docs/en/specs/commands.md`, "`cuno ide vs`", "`cuno ide vscode`").

pub(crate) mod vs;
pub(crate) mod vscode;

use std::fmt;

use cuno_core::{CunoError, ExitClass};

/// Why an IDE's files were not written.
#[derive(Debug)]
pub(crate) enum IdeError {
    /// `cuno ide vs` away from Windows, where Visual Studio does not run.
    NotWindows,
    /// A file could not be written.
    Unwritable {
        /// The file.
        path: std::path::PathBuf,
        /// Why.
        reason: String,
    },
}

impl fmt::Display for IdeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            IdeError::NotWindows => f.write_str(
                "cuno ide vs makes a Visual Studio solution, which runs on Windows only",
            ),
            IdeError::Unwritable { path, reason } => {
                write!(f, "cannot write {}: {reason}", path.display())
            }
        }
    }
}

impl std::error::Error for IdeError {}

impl CunoError for IdeError {
    fn exit_class(&self) -> ExitClass {
        match self {
            IdeError::NotWindows => ExitClass::Usage,
            IdeError::Unwritable { .. } => ExitClass::Setup,
        }
    }
}
