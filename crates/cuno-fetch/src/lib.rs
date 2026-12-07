//! Fetching from the network and computing a SHA-256: downloading with
//! `curl` within its stall limit, and hashing what was downloaded, for
//! cuno's self-update and, later, its dependencies. The caller compares the
//! hash with the one it expects (`docs/en/specs/architecture.md`;
//! `docs/en/specs/distribution.md`, "Downloads").

mod fetch;

use std::fmt;
use std::io::Read;
use std::path::{Path, PathBuf};

use cuno_core::HostOs;
use sha2::{Digest, Sha256};

pub use fetch::{Curl, Fetch};

/// The `help:` line for a `curl` that cannot be found or started on `host`
/// (`docs/en/specs/distribution.md`, "Downloads").
pub fn curl_help(host: HostOs) -> &'static str {
    match host {
        HostOs::Windows => {
            "curl.exe is part of Windows 10 (1803) and later; without it, install curl with: winget install cURL.cURL"
        }
        // Any other system runs the `curl` on `PATH`, as Linux does.
        HostOs::Linux | HostOs::Other(_) => "install curl with your distribution's packages",
        // macOS comes with curl (`docs/en/specs/distribution.md`, "Downloads").
        HostOs::Macos => "curl is part of macOS; put it on PATH (/usr/bin/curl)",
    }
}

/// The variables that change what GNU `tar` does, which no `tar` cuno runs
/// is given (`docs/en/specs/dependencies.md`, "Fetching and the cache"):
/// they could make it extract something else, or somewhere else.
pub const TAR_VARIABLES: [&str; 3] = ["TAR_OPTIONS", "TAR_READER_OPTIONS", "TAR_WRITER_OPTIONS"];

/// The `help:` line for a missing `tar`, which only happens off Windows.
pub const TAR_HELP: &str = "install tar with your distribution's packages";

/// The variables Info-ZIP's `unzip` reads its options from, in its own
/// mode and as `zipinfo` (`unzip -Z`), which no `unzip` cuno runs is given
/// (`docs/en/specs/dependencies.md`, "Fetching and the cache"): they could
/// make it extract something else, or somewhere else.
pub const UNZIP_VARIABLES: [&str; 4] = ["UNZIP", "UNZIPOPT", "ZIPINFO", "ZIPINFOOPT"];

/// The `help:` line for a missing `unzip`, which only happens off Windows
/// (`docs/en/specs/distribution.md`, "Downloads").
pub const UNZIP_HELP: &str = "install unzip with your distribution's packages";

/// No runnable `unzip` is on `PATH` ([`system_unzip`]).
#[derive(Debug, PartialEq, Eq)]
pub struct NoUnzip;

impl fmt::Display for NoUnzip {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("cannot run unzip: no unzip on PATH")
    }
}

impl std::error::Error for NoUnzip {}

/// Why a download or a hash failed. The caller turns it into its own error,
/// so each command keeps its own words around it.
#[derive(Debug, PartialEq, Eq)]
pub enum FetchError {
    /// `curl` cannot be found or started.
    NoCurl {
        /// Why it could not be started.
        reason: String,
        /// The system it was looked for on, which decides the help.
        host: HostOs,
    },
    /// No runnable `tar` is on `PATH`. Only off Windows: there Windows' own
    /// is named whether or not it is present ([`system_tar`]).
    NoTar {
        /// Why there is none.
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
            FetchError::NoCurl { reason, .. } => write!(f, "cannot run curl: {reason}"),
            FetchError::NoTar { reason } => write!(f, "cannot run tar: {reason}"),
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

/// The `tar` that extracts what cuno downloads (`cuno self update`'s
/// archive, a dependency's .zip or .tar.gz), on `host`.
///
/// On Windows, Windows' own `tar.exe`, by its place under `SystemRoot` in
/// `env`: never a `tar` on `PATH`, since Git for Windows' GNU `tar` reads
/// no zip and takes `C:` for a host. It is named whether or not it is
/// there, so this is never an error.
///
/// Elsewhere, the first runnable `tar` in an absolute directory of `PATH`
/// (see `runnable`), or [`FetchError::NoTar`].
pub fn system_tar(env: &cuno_core::Env, host: HostOs) -> Result<PathBuf, FetchError> {
    match host {
        HostOs::Windows => {
            let root = env
                .set_value("SystemRoot")
                .map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
            Ok(root.join(r"System32\tar.exe"))
        }
        // Any other system runs the `tar` on `PATH`, as Linux does.
        HostOs::Linux | HostOs::Macos | HostOs::Other(_) => {
            on_path(env, "tar", host).ok_or(FetchError::NoTar {
                reason: "no tar on PATH".to_owned(),
            })
        }
    }
}

/// The `unzip` that extracts a .zip off Windows, where GNU `tar` reads no
/// zip (`docs/en/specs/dependencies.md`, "Fetching and the cache"): the
/// first runnable `unzip` in an absolute directory of `PATH` in `env` (see
/// `runnable`), or [`NoUnzip`]. Windows has no use for it: its own `tar`
/// reads zips ([`system_tar`]).
pub fn system_unzip(env: &cuno_core::Env, host: HostOs) -> Result<PathBuf, NoUnzip> {
    on_path(env, "unzip", host).ok_or(NoUnzip)
}

/// The first file named `name` in an absolute directory of `PATH` in `env`
/// that can be run on `host`.
fn on_path(env: &cuno_core::Env, name: &str, host: HostOs) -> Option<PathBuf> {
    env.search_dirs()
        .into_iter()
        .map(|dir| dir.join(name))
        .find(|candidate| runnable(candidate, host))
}

/// Whether `path` is a file `host` can run: off Windows, one with an
/// execute permission, so that a file that merely has the name (a
/// non-executable `curl` early on `PATH`) does not hide the real one later
/// on it, as a shell would not let it. On Windows any file: there is no
/// such permission.
pub(crate) fn runnable(path: &Path, host: HostOs) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    match host {
        HostOs::Windows => meta.is_file(),
        HostOs::Linux | HostOs::Macos | HostOs::Other(_) => meta.is_file() && executable(&meta),
    }
}

/// Whether the file's permissions let someone run it. On a file system
/// with no such permission (a Unix host's case tested on Windows), any
/// file.
#[cfg(unix)]
fn executable(meta: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    meta.permissions().mode() & 0o111 != 0
}
#[cfg(not(unix))]
fn executable(_: &std::fs::Metadata) -> bool {
    true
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

    /// An empty file at `path` that can be run: with the execute
    /// permission off Windows.
    pub(crate) fn runnable_file(path: &Path) {
        std::fs::write(path, "").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    }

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
    // Windows' own paths, which only Windows joins as written; Linux's way
    // is `off_windows_tar_is_the_one_on_path`.
    #[cfg(windows)]
    #[test]
    fn tar_is_windows_own() {
        assert_eq!(
            system_tar(&env(&[("SystemRoot", r"C:\WINDOWS")]), HostOs::Windows),
            Ok(PathBuf::from(r"C:\WINDOWS\System32\tar.exe"))
        );
        assert_eq!(
            system_tar(&env(&[]), HostOs::Windows),
            Ok(PathBuf::from(r"C:\Windows\System32\tar.exe"))
        );
    }

    /// Off Windows, the first `tar` in an absolute directory of `PATH`,
    /// whatever `SystemRoot` says; with none, an error whose help says to
    /// install it.
    ///
    /// Mutation: take Windows' place for `HostOs::Linux`, take the last `tar`
    /// on `PATH`, or report a `tar` that is not there; this test fails.
    #[test]
    fn off_windows_tar_is_the_one_on_path() {
        let dir = tempfile::tempdir().unwrap();
        let empty = dir.path().join("empty");
        let first = dir.path().join("first");
        let second = dir.path().join("second");
        for d in [&empty, &first, &second] {
            std::fs::create_dir(d).unwrap();
        }
        runnable_file(&first.join("tar"));
        runnable_file(&second.join("tar"));
        let with_path = |dirs: &[&PathBuf]| {
            cuno_core::Env::from_pairs(
                [
                    ("PATH".into(), std::env::join_paths(dirs).unwrap()),
                    ("SystemRoot".into(), dir.path().as_os_str().to_owned()),
                ],
                cuno_core::NameCase::Sensitive,
            )
        };
        assert_eq!(
            system_tar(&with_path(&[&empty, &first, &second]), HostOs::Linux),
            Ok(first.join("tar"))
        );
        let none = system_tar(&with_path(&[&empty]), HostOs::Linux);
        assert_eq!(
            none,
            Err(FetchError::NoTar {
                reason: "no tar on PATH".to_owned()
            })
        );
        assert_eq!(
            none.unwrap_err().to_string(),
            "cannot run tar: no tar on PATH"
        );
        assert_eq!(TAR_HELP, "install tar with your distribution's packages");
    }

    /// Off Windows, a `tar` on `PATH` that cannot be run does not hide a
    /// runnable one later on it, and alone is no `tar`.
    ///
    /// Mutation: take any file named `tar`, dropping the execute check in
    /// `runnable`; this test fails on Linux (Windows has no such
    /// permission).
    #[test]
    fn a_tar_that_cannot_run_is_passed_over() {
        let dir = tempfile::tempdir().unwrap();
        let plain = dir.path().join("plain");
        let real = dir.path().join("real");
        for d in [&plain, &real] {
            std::fs::create_dir(d).unwrap();
        }
        std::fs::write(plain.join("tar"), "").unwrap();
        runnable_file(&real.join("tar"));
        let with_path = |dirs: &[&PathBuf]| {
            cuno_core::Env::from_pairs(
                [("PATH".into(), std::env::join_paths(dirs).unwrap())],
                cuno_core::NameCase::Sensitive,
            )
        };
        if cfg!(unix) {
            assert_eq!(
                system_tar(&with_path(&[&plain, &real]), HostOs::Linux),
                Ok(real.join("tar"))
            );
            assert!(system_tar(&with_path(&[&plain]), HostOs::Linux).is_err());
        }
        // Another Unix finds it as Linux does.
        assert_eq!(
            system_tar(&with_path(&[&real]), HostOs::Other("macos")),
            Ok(real.join("tar"))
        );
    }

    /// Off Windows, the first runnable `unzip` in an absolute directory of
    /// `PATH`, passing over one that cannot run; with none, an error naming
    /// it, whose help says to install it.
    ///
    /// Mutation: take the last `unzip` on `PATH`, report one that is not
    /// there, or drop the help; this test fails (the execute check fails it
    /// on Linux only, as Windows has no such permission).
    #[test]
    fn unzip_is_the_runnable_one_on_path() {
        let dir = tempfile::tempdir().unwrap();
        let plain = dir.path().join("plain");
        let first = dir.path().join("first");
        let second = dir.path().join("second");
        for d in [&plain, &first, &second] {
            std::fs::create_dir(d).unwrap();
        }
        std::fs::write(plain.join("unzip"), "").unwrap();
        runnable_file(&first.join("unzip"));
        runnable_file(&second.join("unzip"));
        let with_path = |dirs: &[&PathBuf]| {
            cuno_core::Env::from_pairs(
                [("PATH".into(), std::env::join_paths(dirs).unwrap())],
                cuno_core::NameCase::Sensitive,
            )
        };
        let found = system_unzip(&with_path(&[&first, &second]), HostOs::Linux);
        assert_eq!(found, Ok(first.join("unzip")));
        if cfg!(unix) {
            assert_eq!(
                system_unzip(&with_path(&[&plain, &second]), HostOs::Linux),
                Ok(second.join("unzip"))
            );
            assert_eq!(
                system_unzip(&with_path(&[&plain]), HostOs::Linux),
                Err(NoUnzip)
            );
        }
        let none = system_unzip(&with_path(&[]), HostOs::Linux);
        assert_eq!(none, Err(NoUnzip));
        assert_eq!(
            none.unwrap_err().to_string(),
            "cannot run unzip: no unzip on PATH"
        );
        assert_eq!(
            UNZIP_HELP,
            "install unzip with your distribution's packages"
        );
    }

    /// The help for a missing curl is the spec's for each system: Windows'
    /// names its own curl and winget, elsewhere the distribution's
    /// packages.
    ///
    /// Mutation: give either system the other's help; this test fails.
    #[test]
    fn a_missing_curls_help_is_the_systems() {
        assert_eq!(
            curl_help(HostOs::Windows),
            "curl.exe is part of Windows 10 (1803) and later; without it, install curl with: winget install cURL.cURL"
        );
        assert_eq!(
            curl_help(HostOs::Linux),
            "install curl with your distribution's packages"
        );
        assert_eq!(
            curl_help(HostOs::Other("macos")),
            "install curl with your distribution's packages"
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
