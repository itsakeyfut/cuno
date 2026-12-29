//! `cuno fmt` and `cuno lint` (clang-format / clang-tidy).
//!
//! See `docs/en/specs/dev-tools.md`.

pub mod format;
pub mod import;
pub mod targets;
pub mod tidy;
pub mod write;

use std::fmt;
use std::io;
use std::path::Path;

use cuno_manifest::Manifest;

/// Why an editor file was left as it was.
#[derive(Debug)]
pub enum EditorFileWarning {
    /// A file cuno did not write is there: it is the user's.
    Kept(&'static str),
    /// It could not be written, or is not a file (a link, a directory).
    Failed(&'static str, io::Error),
}

impl fmt::Display for EditorFileWarning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EditorFileWarning::Kept(file) => write!(
                f,
                "kept the hand-written `{file}`; remove it to have cuno write it from Cuno.toml"
            ),
            EditorFileWarning::Failed(file, e) => write!(f, "could not write {file}: {e}"),
        }
    }
}

/// Writes the files editors read so they format and analyse as cuno does,
/// at the project `root`: `.clang-format` from `[fmt]` and `.clang-tidy`
/// from `[lint]`. Only a file cuno wrote, which starts with its marker, is
/// overwritten, and only when its content changes. A file the user wrote, a
/// link or a directory is left alone with a warning
/// (`docs/en/specs/dev-tools.md`, "Configuration").
pub fn write_editor_files(
    root: &Path,
    manifest: &Manifest,
    host: cuno_core::HostOs,
) -> Vec<EditorFileWarning> {
    let lang = manifest.package.lang;
    let format = format::clang_format_config(&manifest.fmt, lang);
    let tidy = tidy::clang_tidy_file(&manifest.lint, host);
    [
        write_generated(root, format::FILE, format::MARKER, &format),
        write_generated(root, tidy::FILE, tidy::MARKER, &tidy),
    ]
    .into_iter()
    .filter_map(Result::err)
    .collect()
}

/// The text of the `.clang-format` or `.clang-tidy` (`file`) at `root`
/// when the user wrote it: a plain file without cuno's first line, or why
/// it cannot be read as text. `None` when there is none, cuno wrote it, or
/// it is a link or not a file.
pub fn hand_written(root: &Path, file: &str) -> Option<Result<String, String>> {
    let marker = match file {
        format::FILE => format::MARKER,
        tidy::FILE => tidy::MARKER,
        _ => return None,
    };
    let path = root.join(file);
    match write::generated(&path, marker) {
        Err(write::Refusal::HandWritten) => Some(match std::fs::read(&path) {
            Ok(bytes) => String::from_utf8(bytes).map_err(|_| "it is not UTF-8 text".to_owned()),
            Err(e) => Err(e.to_string()),
        }),
        Err(write::Refusal::Unreadable(e)) => Some(Err(e.to_string())),
        _ => None,
    }
}

/// Writes `content` to `root/file` unless something other than a file cuno
/// generated (first line `marker`) is there, or it already holds `content`.
fn write_generated(
    root: &Path,
    file: &'static str,
    marker: &str,
    content: &str,
) -> Result<(), EditorFileWarning> {
    let path = root.join(file);
    // Never followed: a link would have cuno write outside the project.
    match write::generated(&path, marker) {
        Ok(()) => {}
        Err(write::Refusal::HandWritten) => return Err(EditorFileWarning::Kept(file)),
        Err(write::Refusal::Unreadable(e)) => return Err(EditorFileWarning::Failed(file, e)),
        Err(other) => {
            return Err(EditorFileWarning::Failed(
                file,
                io::Error::other(other.to_string()),
            ));
        }
    }
    match std::fs::read(&path) {
        Ok(held) if held == content.as_bytes() => return Ok(()),
        Ok(_) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(EditorFileWarning::Failed(file, e)),
    }
    std::fs::write(&path, content).map_err(|e| EditorFileWarning::Failed(file, e))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MARKER: &str = "# generated";

    /// A missing file is written, an unchanged one left alone, a generated
    /// one rewritten, and a hand-written one or a directory kept and
    /// warned about.
    ///
    /// Mutation: overwrite a file without the marker, follow or overwrite
    /// a non-file, or rewrite an unchanged file; this test fails.
    #[test]
    fn only_a_generated_file_is_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let path = root.join(".x");
        let new = format!("{MARKER}\nA: 1\n");
        write_generated(root, ".x", MARKER, &new).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), new);

        // Unchanged: not written again, so its time stays an hour back.
        let past = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
        std::fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(past)
            .unwrap();
        write_generated(root, ".x", MARKER, &new).unwrap();
        assert_eq!(std::fs::metadata(&path).unwrap().modified().unwrap(), past);

        let newer = format!("{MARKER}\nA: 2\n");
        write_generated(root, ".x", MARKER, &newer).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), newer);

        std::fs::write(&path, "BasedOnStyle: Google\n").unwrap();
        let kept = write_generated(root, ".x", MARKER, &newer).unwrap_err();
        assert!(matches!(kept, EditorFileWarning::Kept(".x")), "{kept:?}");
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "BasedOnStyle: Google\n"
        );

        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir(&path).unwrap();
        let failed = write_generated(root, ".x", MARKER, &newer).unwrap_err();
        assert!(
            matches!(failed, EditorFileWarning::Failed(".x", _)),
            "{failed:?}"
        );
    }

    /// A junction where the file should be is not written through.
    ///
    /// Mutation: follow links; this test fails.
    #[cfg(windows)]
    #[test]
    fn a_link_is_not_followed() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let made = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(dir.path().join(".x"))
            .arg(outside.path())
            .output()
            .unwrap();
        assert!(made.status.success(), "{made:?}");
        let failed = write_generated(dir.path(), ".x", MARKER, "x").unwrap_err();
        assert!(failed.to_string().contains("link"), "{failed}");
        std::fs::remove_dir(dir.path().join(".x")).unwrap();
    }

    /// Only a plain file without cuno's first line is read as the user's
    /// file, either as its text or as the reason it cannot be read. A file
    /// cuno wrote, a directory and a missing file are not read. Each file
    /// is checked for its own mark.
    ///
    /// Mutation: read a generated file or a directory, swap the two marks,
    /// or skip a file that is not UTF-8; this test fails.
    #[test]
    fn only_a_hand_written_file_is_read_to_take_in() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        assert_eq!(hand_written(root, format::FILE), None);
        std::fs::write(root.join(format::FILE), "IndentWidth: 2\n").unwrap();
        assert_eq!(
            hand_written(root, format::FILE),
            Some(Ok("IndentWidth: 2\n".to_owned()))
        );
        std::fs::write(root.join(format::FILE), format!("{}\n", format::MARKER)).unwrap();
        assert_eq!(hand_written(root, format::FILE), None);
        std::fs::write(root.join(tidy::FILE), format!("{}\n", format::MARKER)).unwrap();
        assert!(matches!(hand_written(root, tidy::FILE), Some(Ok(_))));
        std::fs::write(root.join(tidy::FILE), format!("{}\n", tidy::MARKER)).unwrap();
        assert_eq!(hand_written(root, tidy::FILE), None);
        std::fs::write(root.join(format::FILE), b"Checks: '\x93'\n").unwrap();
        assert_eq!(
            hand_written(root, format::FILE),
            Some(Err("it is not UTF-8 text".to_owned()))
        );
        std::fs::remove_file(root.join(tidy::FILE)).unwrap();
        std::fs::create_dir(root.join(tidy::FILE)).unwrap();
        assert_eq!(hand_written(root, tidy::FILE), None);
    }
}
