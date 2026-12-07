//! A file cuno rewrites, such as `Cuno.toml` for `cuno add` or the
//! configuration for `cuno toolchain default`: written beside itself and
//! renamed into place, so that a failed write leaves the old one; refused
//! when it is read-only; and keeping its permissions when it is replaced
//! (`docs/en/specs/commands.md`, "`cuno add`").

use std::path::{Path, PathBuf};

/// Why a file was not rewritten.
#[derive(Debug)]
pub enum RewriteError {
    /// The file is read-only, so nothing was written: the user marked it so
    /// that it is not changed, which a rename would ignore on Linux.
    ReadOnly,
    /// Reading its permissions, writing or renaming failed.
    Io(std::io::Error),
}

/// Writes `contents` as the file at `path`, which may not exist yet.
pub fn rewrite(path: &Path, contents: &[u8]) -> Result<(), RewriteError> {
    let permissions = match std::fs::metadata(path) {
        Ok(metadata) if metadata.permissions().readonly() => return Err(RewriteError::ReadOnly),
        Ok(metadata) => Some(metadata.permissions()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(RewriteError::Io(e)),
    };
    let mut beside = path.as_os_str().to_owned();
    beside.push(".tmp");
    let beside = PathBuf::from(beside);
    let placed = std::fs::write(&beside, contents)
        .and_then(|()| match permissions {
            Some(permissions) => std::fs::set_permissions(&beside, permissions),
            None => Ok(()),
        })
        .and_then(|()| std::fs::rename(&beside, path));
    placed.map_err(|e| {
        let _ = std::fs::remove_file(&beside);
        RewriteError::Io(e)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A read-only file is left as it was, read-only, with nothing beside
    /// it.
    ///
    /// Mutation: drop the read-only check; this test fails (on Linux the
    /// rename replaces the file).
    #[test]
    fn a_read_only_file_is_not_rewritten() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Cuno.toml");
        std::fs::write(&path, "old").unwrap();
        let mut read_only = std::fs::metadata(&path).unwrap().permissions();
        read_only.set_readonly(true);
        std::fs::set_permissions(&path, read_only).unwrap();

        let result = rewrite(&path, b"new");

        let metadata = std::fs::metadata(&path).unwrap();
        let mut writable = metadata.permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        writable.set_readonly(false);
        std::fs::set_permissions(&path, writable).unwrap();
        assert!(matches!(result, Err(RewriteError::ReadOnly)), "{result:?}");
        assert!(metadata.permissions().readonly());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "old");
        assert!(!dir.path().join("Cuno.toml.tmp").exists());
    }

    /// A rewritten file keeps the permissions it had, and a new one is
    /// written.
    ///
    /// Mutation: drop the `set_permissions`; this test fails on Linux.
    #[test]
    fn a_rewritten_file_keeps_its_permissions() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Cuno.toml");
        std::fs::write(&path, "old").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o640)).unwrap();
        }
        let before = std::fs::metadata(&path).unwrap().permissions();

        rewrite(&path, b"new").unwrap();

        assert_eq!(std::fs::read_to_string(&path).unwrap(), "new");
        assert_eq!(std::fs::metadata(&path).unwrap().permissions(), before);

        let fresh = dir.path().join("config.toml");
        rewrite(&fresh, b"x").unwrap();
        assert_eq!(std::fs::read_to_string(&fresh).unwrap(), "x");
    }
}
