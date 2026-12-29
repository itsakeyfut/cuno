//! `cuno ide`: files an IDE reads to build and debug the project with cuno
//! (`docs/en/specs/commands.md`, "`cuno ide vs`", "`cuno ide vscode`").

pub(crate) mod vs;
pub(crate) mod vscode;

use std::fmt;

use cuno_core::{CunoError, ExitClass};

/// The directory in the output directory the IDEs' files go in, a name no
/// profile may take: change it with `cuno_manifest::RESERVED_PROFILE_NAMES`.
pub(crate) const IDE_DIR: &str = "ide";

/// Whether cuno may write `path`, an IDE's file with cuno's mark as
/// `marked` finds it, by the rule every generated file follows
/// (`cuno_tools::write::marked`). The warning for a file not written, as
/// the spec words it (`docs/en/specs/commands.md`, "`cuno ide vscode`"),
/// when it may not.
pub(crate) fn may_write(
    path: &std::path::Path,
    shown: &str,
    marked: &dyn Fn(&str) -> bool,
) -> Result<(), String> {
    use cuno_tools::write::Refusal;
    match cuno_tools::write::marked(path, marked) {
        Ok(()) => Ok(()),
        Err(Refusal::HandWritten) => Err(format!(
            "{shown} was not written: it is not one cuno generated"
        )),
        Err(other) => Err(format!("could not write {shown}: {other}")),
    }
}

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

#[cfg(test)]
mod tests {
    use super::*;

    /// `ide` is a name a custom profile cannot take, as cuno writes the
    /// IDEs' files there in the output directory.
    ///
    /// Mutation: write the IDEs' files elsewhere in the output directory
    /// without reserving the name, or drop `ide` from the names; this test
    /// fails.
    #[test]
    fn the_ide_directory_is_reserved_from_profiles() {
        assert!(cuno_manifest::RESERVED_PROFILE_NAMES.contains(&IDE_DIR));
    }
}
