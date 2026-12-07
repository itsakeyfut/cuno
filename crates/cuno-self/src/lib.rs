//! Updating and uninstalling cuno itself: telling how it was installed, the
//! latest release, downloading it and checking it against its SHA-256 (with
//! `cuno-fetch`), and replacing the running executable. See
//! `docs/en/specs/distribution.md`, "Downloads" and "Self-update", and
//! `docs/en/specs/commands.md`, "`cuno self update`".

pub mod install;
pub mod release;
pub mod uninstall;
pub mod update;

use std::fmt;
use std::path::PathBuf;

use cuno_core::{CunoError, ExitClass};

/// The system cuno updates and uninstalls itself on, which decides the
/// release archive, the executable's name, how cuno is installed and how
/// that is undone. The binary gives it (`docs/en/specs/architecture.md`):
/// every system's branch is tested on any machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    /// Windows: `cuno.exe` from a zip, put on `PATH` in the registry.
    Windows,
    /// Linux: `cuno` from a tar.gz, put on `PATH` by a line in the shell's
    /// start-up files.
    Linux,
}

impl Platform {
    /// The executable's name, in the release archive and in `<cuno
    /// home>/bin`.
    pub fn executable(self) -> &'static str {
        match self {
            Platform::Windows => "cuno.exe",
            Platform::Linux => "cuno",
        }
    }

    /// The one-liner that installs cuno here, which an error points to
    /// (`docs/en/specs/distribution.md`, "The PowerShell one-liner" and
    /// "The shell one-liner (Linux)").
    pub fn install_command(self) -> &'static str {
        match self {
            Platform::Windows => {
                "powershell -c \"irm https://github.com/itsakeyfut/cuno/releases/latest/download/install.ps1 | iex\""
            }
            Platform::Linux => {
                "curl --proto '=https' --tlsv1.2 -fsSL https://github.com/itsakeyfut/cuno/releases/latest/download/install.sh | sh"
            }
        }
    }
}

/// Why cuno cannot update or uninstall itself. Every one is a setup
/// problem (exit code 3), nothing being wrong with the user's code, but
/// [`SelfError::NoAnswer`], a usage error (exit code 2).
#[derive(Debug, PartialEq, Eq)]
pub enum SelfError {
    /// The path of the running executable cannot be found.
    Exe(String),
    /// cuno was installed by `cargo install`, which updates it.
    Cargo,
    /// cuno is somewhere its installer does not put it.
    NotInstaller {
        /// Where the running cuno is.
        exe: PathBuf,
        /// The system, whose installer the help names.
        platform: Platform,
    },
    /// `curl` cannot be found or started.
    NoCurl {
        /// Why it could not be started.
        reason: String,
        /// Where it was looked for, which decides the help.
        host: cuno_fetch::Host,
    },
    /// No `tar` is on `PATH`, to take the executable out of the archive.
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
    /// The latest-release address did not redirect to a release.
    NotRedirected {
        /// The latest-release address.
        url: String,
    },
    /// The latest release's tag is not `v<x.y.z>`.
    Tag {
        /// The tag as found.
        tag: String,
    },
    /// The archive's SHA-256 is not the one published beside it.
    Checksum {
        /// The archive's name.
        archive: String,
    },
    /// The executable cannot be taken out of the archive.
    Unpack {
        /// The archive's name.
        archive: String,
        /// The executable's name in it (`cuno.exe`, `cuno`).
        exe: &'static str,
        /// What `tar` said, or why it could not run.
        reason: String,
    },
    /// The new `cuno.exe` cannot be put in place.
    Replace {
        /// The executable being replaced.
        exe: PathBuf,
        /// Why.
        reason: String,
    },
    /// A file the update works with cannot be read or made.
    Io {
        /// The file.
        path: PathBuf,
        /// Why.
        reason: String,
    },
    /// No directory of this run's own can be made in the temporary one.
    Temp(String),
    /// The cuno home is a drive's root, the user's home or above it.
    NotOwnHome {
        /// The cuno home.
        home: PathBuf,
    },
    /// Something in the cuno home cannot be removed.
    Remove {
        /// What could not be removed.
        path: PathBuf,
        /// Why.
        reason: String,
    },
    /// The user's `PATH` cannot be read or written.
    PathEdit {
        /// What PowerShell said.
        reason: String,
    },
    /// The process that removes what is left cannot be started.
    Helper {
        /// Why.
        reason: String,
    },
    /// The cuno home, or its `bin`, is a link.
    Link {
        /// The link.
        path: PathBuf,
    },
    /// Uninstalling would ask, and standard input is not a terminal.
    NoAnswer,
}

impl fmt::Display for SelfError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SelfError::Exe(reason) => {
                write!(f, "cannot find where cuno itself is: {reason}")
            }
            SelfError::Cargo => write!(
                f,
                "cuno was installed by cargo install, so cargo updates it"
            ),
            SelfError::NotInstaller { exe, .. } => write!(
                f,
                "{} was not installed by cuno's installer, so cuno cannot update it",
                exe.display()
            ),
            SelfError::NoCurl { reason, .. } => write!(f, "cannot run curl: {reason}"),
            SelfError::NoTar { reason } => write!(f, "cannot run tar: {reason}"),
            SelfError::Download { url, reason } => write!(f, "cannot download {url}: {reason}"),
            SelfError::NotRedirected { url } => {
                write!(f, "{url} did not redirect to a release")
            }
            SelfError::Tag { tag } => {
                write!(f, "the latest release's tag is not a version: {tag}")
            }
            SelfError::Checksum { archive } => write!(f, "{archive} does not match its checksum"),
            SelfError::Unpack {
                archive,
                exe,
                reason,
            } => {
                write!(f, "cannot take {exe} out of {archive}: {reason}")
            }
            SelfError::Replace { exe, reason } => {
                write!(f, "cannot replace {}: {reason}", exe.display())
            }
            SelfError::Io { path, reason } => write!(f, "cannot use {}: {reason}", path.display()),
            SelfError::Temp(message) => f.write_str(message),
            SelfError::NotOwnHome { home } => write!(
                f,
                "refusing to remove {}: it is not a directory of cuno's own",
                home.display()
            ),
            SelfError::Remove { path, reason } => {
                write!(f, "cannot remove {}: {reason}", path.display())
            }
            SelfError::PathEdit { reason } => write!(f, "cannot edit the user's PATH: {reason}"),
            SelfError::Helper { reason } => {
                write!(
                    f,
                    "cannot start the process that removes cuno.exe: {reason}"
                )
            }
            SelfError::Link { path } => write!(
                f,
                "refusing to remove {}: it is a link; remove it and what it leads to by hand",
                path.display()
            ),
            SelfError::NoAnswer => f.write_str(
                "cuno self uninstall asks before deleting, and standard input is not a terminal",
            ),
        }
    }
}

/// A failed download or hash, in the words `cuno self update` has always
/// used for it: the variants match one for one.
impl From<cuno_fetch::FetchError> for SelfError {
    fn from(e: cuno_fetch::FetchError) -> Self {
        match e {
            cuno_fetch::FetchError::NoCurl { reason, host } => SelfError::NoCurl { reason, host },
            cuno_fetch::FetchError::NoTar { reason } => SelfError::NoTar { reason },
            cuno_fetch::FetchError::Download { url, reason } => SelfError::Download { url, reason },
            cuno_fetch::FetchError::Io { path, reason } => SelfError::Io { path, reason },
        }
    }
}

impl std::error::Error for SelfError {}

impl CunoError for SelfError {
    fn exit_class(&self) -> ExitClass {
        match self {
            SelfError::NoAnswer => ExitClass::Usage,
            SelfError::Exe(_)
            | SelfError::Cargo
            | SelfError::NotInstaller { .. }
            | SelfError::NoCurl { .. }
            | SelfError::NoTar { .. }
            | SelfError::Download { .. }
            | SelfError::NotRedirected { .. }
            | SelfError::Tag { .. }
            | SelfError::Checksum { .. }
            | SelfError::Unpack { .. }
            | SelfError::Replace { .. }
            | SelfError::Io { .. }
            | SelfError::Temp(_)
            | SelfError::NotOwnHome { .. }
            | SelfError::Remove { .. }
            | SelfError::PathEdit { .. }
            | SelfError::Helper { .. }
            | SelfError::Link { .. } => ExitClass::Setup,
        }
    }

    fn help(&self) -> Option<String> {
        match self {
            SelfError::Cargo => Some("run cargo install --locked cuno".to_owned()),
            SelfError::NotInstaller { platform, .. } => {
                Some(format!("install cuno with: {}", platform.install_command()))
            }
            SelfError::NoCurl { host, .. } => Some(host.curl_help().to_owned()),
            SelfError::NoTar { .. } => Some(cuno_fetch::TAR_HELP.to_owned()),
            SelfError::NoAnswer => Some("pass -y to remove without asking".to_owned()),
            SelfError::Exe(_)
            | SelfError::Download { .. }
            | SelfError::NotRedirected { .. }
            | SelfError::Tag { .. }
            | SelfError::Checksum { .. }
            | SelfError::Unpack { .. }
            | SelfError::Replace { .. }
            | SelfError::Io { .. }
            | SelfError::Temp(_)
            | SelfError::NotOwnHome { .. }
            | SelfError::Remove { .. }
            | SelfError::PathEdit { .. }
            | SelfError::Helper { .. }
            | SelfError::Link { .. } => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A failed download or hash from `cuno-fetch` reads as it always has in
    /// `cuno self update`: each maps to the variant that says the same, and
    /// is a setup problem.
    ///
    /// Mutation: map a `FetchError` to another `SelfError`; this test fails.
    #[test]
    fn fetch_errors_keep_their_words() {
        let cases = [
            cuno_fetch::FetchError::NoCurl {
                reason: "not found".into(),
                host: cuno_fetch::Host::Windows,
            },
            cuno_fetch::FetchError::NoTar {
                reason: "no tar on PATH".into(),
            },
            cuno_fetch::FetchError::Download {
                url: "https://r/x.zip".into(),
                reason: "curl: (22) 404".into(),
            },
            cuno_fetch::FetchError::Io {
                path: PathBuf::from(r"C:\t\x.zip"),
                reason: "denied".into(),
            },
        ];
        for fetch in cases {
            let words = fetch.to_string();
            let error = SelfError::from(fetch);
            assert_eq!(error.to_string(), words);
            assert_eq!(error.exit_class(), ExitClass::Setup, "{words}");
        }
    }

    /// The two refusals a script meets say what to run instead, as the spec
    /// words them, and every error is exit code 3.
    ///
    /// Mutation: drop either help, or classify one as another exit class;
    /// this test fails.
    #[test]
    fn refusals_say_what_to_run_instead() {
        assert_eq!(
            SelfError::Cargo.help().as_deref(),
            Some("run cargo install --locked cuno")
        );
        let other = SelfError::NotInstaller {
            exe: PathBuf::from(r"C:\tools\cuno.exe"),
            platform: Platform::Windows,
        };
        assert_eq!(
            other.to_string(),
            r"C:\tools\cuno.exe was not installed by cuno's installer, so cuno cannot update it"
        );
        assert_eq!(
            other.help().as_deref(),
            Some(
                "install cuno with: powershell -c \"irm https://github.com/itsakeyfut/cuno/releases/latest/download/install.ps1 | iex\""
            )
        );
        assert_eq!(SelfError::Cargo.exit_class(), ExitClass::Setup);
        assert_eq!(other.exit_class(), ExitClass::Setup);
    }

    /// On Linux the help names the shell one-liner, word for word as
    /// `commands.md`, "`cuno self update`", gives it.
    ///
    /// Mutation: give Linux the PowerShell line, or change a flag of the
    /// curl line; this test fails.
    #[test]
    fn linux_is_pointed_to_the_shell_one_liner() {
        let other = SelfError::NotInstaller {
            exe: PathBuf::from("/opt/cuno/cuno"),
            platform: Platform::Linux,
        };
        assert_eq!(
            other.to_string(),
            "/opt/cuno/cuno was not installed by cuno's installer, so cuno cannot update it"
        );
        assert_eq!(
            other.help().as_deref(),
            Some(
                "install cuno with: curl --proto '=https' --tlsv1.2 -fsSL https://github.com/itsakeyfut/cuno/releases/latest/download/install.sh | sh"
            )
        );
        assert_eq!(other.exit_class(), ExitClass::Setup);
    }

    /// The executable is `cuno.exe` on Windows and `cuno` on Linux.
    ///
    /// Mutation: give Linux `cuno.exe`, or Windows `cuno`; this test fails.
    #[test]
    fn the_executable_is_named_for_the_platform() {
        assert_eq!(Platform::Windows.executable(), "cuno.exe");
        assert_eq!(Platform::Linux.executable(), "cuno");
    }

    /// Every error's message as the user reads it, each exit code 3, and
    /// the curl and tar help naming where each comes from.
    ///
    /// Mutation: reword any message, classify any variant otherwise, drop
    /// the curl or tar help, or give one system's curl help to the other;
    /// this test fails.
    #[test]
    fn every_error_reads_as_the_spec_words_it() {
        let p = PathBuf::from;
        let cases = [
            (
                SelfError::Exe("denied".into()),
                "cannot find where cuno itself is: denied",
            ),
            (
                SelfError::Cargo,
                "cuno was installed by cargo install, so cargo updates it",
            ),
            (
                SelfError::NoCurl {
                    reason: "gone".into(),
                    host: cuno_fetch::Host::Windows,
                },
                "cannot run curl: gone",
            ),
            (
                SelfError::NoTar {
                    reason: "no tar on PATH".into(),
                },
                "cannot run tar: no tar on PATH",
            ),
            (
                SelfError::Download {
                    url: "https://x/a.zip".into(),
                    reason: "curl: (22) 404".into(),
                },
                "cannot download https://x/a.zip: curl: (22) 404",
            ),
            (
                SelfError::NotRedirected {
                    url: "https://x/latest".into(),
                },
                "https://x/latest did not redirect to a release",
            ),
            (
                SelfError::Tag {
                    tag: "nightly".into(),
                },
                "the latest release's tag is not a version: nightly",
            ),
            (
                SelfError::Checksum {
                    archive: "a.zip".into(),
                },
                "a.zip does not match its checksum",
            ),
            (
                SelfError::Unpack {
                    archive: "a.zip".into(),
                    exe: "cuno.exe",
                    reason: "not found".into(),
                },
                "cannot take cuno.exe out of a.zip: not found",
            ),
            (
                SelfError::Unpack {
                    archive: "a.tar.gz".into(),
                    exe: "cuno",
                    reason: "not found".into(),
                },
                "cannot take cuno out of a.tar.gz: not found",
            ),
            (
                SelfError::Replace {
                    exe: p(r"C:\h\bin\cuno.exe"),
                    reason: "denied".into(),
                },
                r"cannot replace C:\h\bin\cuno.exe: denied",
            ),
            (
                SelfError::Io {
                    path: p(r"C:\t\a.sha256"),
                    reason: "denied".into(),
                },
                r"cannot use C:\t\a.sha256: denied",
            ),
            (
                SelfError::Temp("cannot create the work directory".into()),
                "cannot create the work directory",
            ),
            (
                SelfError::NotOwnHome {
                    home: p(r"C:\Users\me"),
                },
                r"refusing to remove C:\Users\me: it is not a directory of cuno's own",
            ),
            (
                SelfError::Remove {
                    path: p(r"C:\h\x"),
                    reason: "denied".into(),
                },
                r"cannot remove C:\h\x: denied",
            ),
            (
                SelfError::PathEdit {
                    reason: "denied".into(),
                },
                "cannot edit the user's PATH: denied",
            ),
            (
                SelfError::Helper {
                    reason: "gone".into(),
                },
                "cannot start the process that removes cuno.exe: gone",
            ),
            (
                SelfError::Link { path: p(r"C:\h") },
                r"refusing to remove C:\h: it is a link; remove it and what it leads to by hand",
            ),
        ];
        for (error, message) in cases {
            assert_eq!(error.to_string(), message);
            assert_eq!(error.exit_class(), ExitClass::Setup, "{message}");
        }
        assert_eq!(
            SelfError::NoCurl {
                reason: String::new(),
                host: cuno_fetch::Host::Windows,
            }
            .help()
            .as_deref(),
            Some(
                "curl.exe is part of Windows 10 (1803) and later; without it, install curl with: winget install cURL.cURL"
            )
        );
        assert_eq!(
            SelfError::NoCurl {
                reason: String::new(),
                host: cuno_fetch::Host::Unix,
            }
            .help()
            .as_deref(),
            Some("install curl with your distribution's packages")
        );
        assert_eq!(
            SelfError::NoTar {
                reason: String::new(),
            }
            .help()
            .as_deref(),
            Some("install tar with your distribution's packages")
        );
        assert_eq!(
            SelfError::Checksum {
                archive: String::new()
            }
            .help(),
            None
        );
        // Asking with nobody to answer is a usage error.
        assert_eq!(
            SelfError::NoAnswer.to_string(),
            "cuno self uninstall asks before deleting, and standard input is not a terminal"
        );
        assert_eq!(SelfError::NoAnswer.exit_class(), ExitClass::Usage);
        assert_eq!(
            SelfError::NoAnswer.help().as_deref(),
            Some("pass -y to remove without asking")
        );
    }
}
