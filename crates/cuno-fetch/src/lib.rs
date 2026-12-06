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

/// A SHA-256: 64 hexadecimal digits, lower case. Made only by hashing or
/// by [`Sha256Digest::parse`], so that no other spelling of a value reaches
/// what compares or names things by it (`docs/en/specs/dependencies.md`,
/// "`Cuno.lock`").
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Sha256Digest(String);

impl Sha256Digest {
    /// `text` as a SHA-256, or `None` if it is not 64 hexadecimal digits.
    /// Upper case is read as lower case.
    pub fn parse(text: &str) -> Option<Sha256Digest> {
        (text.len() == 64 && text.bytes().all(|b| b.is_ascii_hexdigit()))
            .then(|| Sha256Digest(text.to_ascii_lowercase()))
    }

    /// The full value, as `Cuno.lock` and the cache's `.id` files hold it.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The first 16 digits, which name an archive's directory in the cache
    /// and show it in `cuno update` (`docs/en/specs/dependencies.md`,
    /// "Fetching and the cache"; `docs/en/specs/commands.md`, "`cuno update
    /// [name]`").
    pub fn short(&self) -> &str {
        &self.0[..16]
    }

    fn of(hasher: Sha256) -> Sha256Digest {
        Sha256Digest(
            hasher
                .finalize()
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect(),
        )
    }
}

impl fmt::Display for Sha256Digest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Windows' own `tar.exe`, by its place under `SystemRoot` in `env`, which
/// extracts what cuno downloads (`cuno self update`'s zip, a dependency's
/// .zip or .tar.gz): never a `tar` on `PATH`, since Git for Windows' GNU
/// `tar` reads no zip and takes `C:` for a host. On other systems the
/// choice is M8's (`docs/en/roadmap.md`).
pub fn system_tar(env: &cuno_core::Env) -> PathBuf {
    let root = env
        .set_value("SystemRoot")
        .map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
    root.join(r"System32\tar.exe")
}

/// The SHA-256 of `bytes`: for naming what is cached by where it comes
/// from, such as a repository's directory by its URL.
pub fn sha256_bytes(bytes: &[u8]) -> Sha256Digest {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    Sha256Digest::of(hasher)
}

/// The SHA-256 of the file at `path`.
pub fn sha256(path: &Path) -> Result<Sha256Digest, FetchError> {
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
    Ok(Sha256Digest::of(hasher))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    fn env(pairs: &[(&str, &str)]) -> cuno_core::Env {
        cuno_core::Env::from_pairs(
            pairs.iter().map(|(k, v)| ((*k).into(), (*v).into())),
            cuno_core::NameCase::Insensitive,
        )
    }

    /// `SystemRoot` decides which tar, so a GNU tar first on `PATH` is not
    /// the one run; with no `SystemRoot`, Windows' usual place.
    ///
    /// Mutation: run `tar` from `PATH`, or change the default; this test
    /// fails.
    // Written for Windows (its paths, names or programs); runs on
    // Linux once #614 rewrites it.
    #[cfg(windows)]
    #[test]
    fn tar_is_windows_own() {
        assert_eq!(
            system_tar(&env(&[("SystemRoot", r"C:\WINDOWS")])),
            PathBuf::from(r"C:\WINDOWS\System32\tar.exe")
        );
        assert_eq!(
            system_tar(&env(&[])),
            PathBuf::from(r"C:\Windows\System32\tar.exe")
        );
    }

    /// The bytes' SHA-256, in lowercase hex with every byte two digits: the
    /// standard digest of "abc".
    ///
    /// Mutation: hash something else, or drop the zero padding; this test
    /// fails.
    #[test]
    fn the_hash_of_bytes_is_sha_256() {
        assert_eq!(
            sha256_bytes(b"abc").as_str(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    /// The hash of a known file, as `sha256sum` prints it, and a missing
    /// file named in the error.
    ///
    /// Mutation: hash only the first buffer, print upper case, or lose the
    /// path; this test fails.
    /// A SHA-256 is read in lower case, and anything but 64 hexadecimal
    /// digits is refused; its short form is its first 16 digits.
    ///
    /// Mutation: keep the text as written, accept another length or a
    /// character that is not hexadecimal, or cut another length; this test
    /// fails.
    #[test]
    fn a_digest_is_lower_cased_and_exactly_64_digits() {
        let upper = "E3B0C44298FC1C149AFBF4C8996FB92427AE41E4649B934CA495991B7852B855";
        let digest = Sha256Digest::parse(upper).unwrap();
        assert_eq!(digest.as_str(), upper.to_ascii_lowercase());
        assert_eq!(digest, sha256_bytes(b""));
        assert_eq!(digest.short(), "e3b0c44298fc1c14");
        assert_eq!(Sha256Digest::parse(&upper[..63]), None);
        assert_eq!(Sha256Digest::parse(&format!("{upper}0")), None);
        assert_eq!(Sha256Digest::parse(&format!("{}g", &upper[..63])), None);
    }

    #[test]
    fn a_file_is_hashed_as_sha256sum_prints_it() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("f");
        std::fs::write(&file, vec![b'a'; 100_000]).unwrap();
        assert_eq!(
            sha256(&file).unwrap().as_str(),
            "6d1cf22d7cc09b085dfc25ee1a1f3ae0265804c607bc2074ad253bcc82fd81ee"
        );
        let missing = dir.path().join("none");
        assert!(matches!(sha256(&missing), Err(FetchError::Io { path, .. }) if path == missing));
    }
}
