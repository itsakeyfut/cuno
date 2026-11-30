//! Fetching from the network and computing a SHA-256: downloading with
//! `curl` within its stall limit, and hashing what was downloaded, for
//! cuno's self-update and, later, its dependencies. The caller compares the
//! hash with the one it expects (`docs/en/specs/architecture.md`;
//! `docs/en/specs/distribution.md`, "Downloads").

mod fetch;

use std::fmt;
use std::io::Read;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

pub use fetch::{Curl, Fetch};

/// Why a download or a hash failed. The caller turns it into its own error,
/// so each command keeps its own words around it.
#[derive(Debug, PartialEq, Eq)]
pub enum FetchError {
    /// `curl` cannot be started.
    NoCurl {
        /// Why it could not be started.
        reason: String,
    },
    /// `curl` ran and failed: `reason` is its own message.
    Download {
        /// What was being downloaded.
        url: String,
        /// curl's own message.
        reason: String,
    },
    /// A file cannot be read or made.
    Io {
        /// The file.
        path: PathBuf,
        /// Why.
        reason: String,
    },
}

impl fmt::Display for FetchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FetchError::NoCurl { reason } => write!(f, "cannot run curl: {reason}"),
            FetchError::Download { url, reason } => write!(f, "cannot download {url}: {reason}"),
            FetchError::Io { path, reason } => {
                write!(f, "cannot use {}: {reason}", path.display())
            }
        }
    }
}

impl std::error::Error for FetchError {}

/// The SHA-256 of `bytes`, in lowercase hex: for naming what is cached by
/// where it comes from, such as a repository's directory by its URL.
pub fn sha256_bytes(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The SHA-256 of the file at `path`, in lowercase hex.
pub fn sha256(path: &Path) -> Result<String, FetchError> {
    let io = |e: std::io::Error| FetchError::Io {
        path: path.to_owned(),
        reason: e.to_string(),
    };
    let mut file = std::fs::File::open(path).map_err(io)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; 64 * 1024];
    loop {
        let n = file.read(&mut buffer).map_err(io)?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The bytes' SHA-256, in lowercase hex with every byte two digits: the
    /// standard digest of "abc".
    ///
    /// Mutation: hash something else, or drop the zero padding; this test
    /// fails.
    #[test]
    fn the_hash_of_bytes_is_sha_256() {
        assert_eq!(
            sha256_bytes(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    /// The hash of a known file, as `sha256sum` prints it, and a missing
    /// file named in the error.
    ///
    /// Mutation: hash only the first buffer, print upper case, or lose the
    /// path; this test fails.
    #[test]
    fn a_file_is_hashed_as_sha256sum_prints_it() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("f");
        std::fs::write(&file, vec![b'a'; 100_000]).unwrap();
        assert_eq!(
            sha256(&file).unwrap(),
            "6d1cf22d7cc09b085dfc25ee1a1f3ae0265804c607bc2074ad253bcc82fd81ee"
        );
        let missing = dir.path().join("none");
        assert!(matches!(sha256(&missing), Err(FetchError::Io { path, .. }) if path == missing));
    }
}
