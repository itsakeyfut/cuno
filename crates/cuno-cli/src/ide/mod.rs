//! `cuno ide`: files an IDE reads to build and debug the project with cuno
//! (`docs/en/specs/commands.md`, "`cuno ide vs`", "`cuno ide vscode`").

pub(crate) mod vs;
pub(crate) mod vscode;

use std::fmt;

use cuno_core::{CunoError, ExitClass};

/// The directory in the output directory the IDEs' files go in, a name no
/// profile may take: change it with `cuno_manifest::RESERVED_PROFILE_NAMES`.
pub(crate) const IDE_DIR: &str = "ide";

/// Whether the file at `path` belongs to the user and must be kept rather
/// than written: it exists, and it is either not text or lacks cuno's mark.
/// `marked` checks for the mark after a leading byte order mark is skipped
/// (`docs/en/specs/commands.md`, "`cuno ide vscode`").
pub(crate) fn kept(path: &std::path::Path, marked: impl Fn(&str) -> bool) -> bool {
    match std::fs::read(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
        // A directory, or a file cuno cannot read: cuno did not write it.
        Err(_) => true,
        Ok(bytes) => match String::from_utf8(bytes) {
            Err(_) => true,
            Ok(text) => !marked(text.strip_prefix('\u{feff}').unwrap_or(&text)),
        },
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

    /// A file is written over only when it carries cuno's mark. A missing
    /// file is written. A file without the mark, a file that is not UTF-8,
    /// and something that is not a file are kept. A byte order mark before
    /// the mark does not cause the file to be kept.
    ///
    /// Mutation: write over a file that cannot be read as text, or read a
    /// byte order mark as part of the first line; this test fails.
    #[test]
    fn only_a_file_cuno_marked_is_written_over() {
        let dir = std::env::temp_dir().join(format!("cuno-ide-kept-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("folder")).unwrap();
        let marked = |text: &str| text.starts_with("// mark");
        let file = |name: &str, bytes: &[u8]| {
            std::fs::write(dir.join(name), bytes).unwrap();
            dir.join(name)
        };
        assert!(!kept(&dir.join("absent"), marked));
        assert!(!kept(&file("ours", b"// mark\n{}"), marked));
        assert!(!kept(&file("bom", b"\xef\xbb\xbf// mark\n{}"), marked));
        assert!(kept(&file("theirs", b"{}"), marked));
        assert!(kept(&file("cp932", b"\x82\xa0{}"), marked));
        assert!(kept(&dir.join("folder"), marked));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
