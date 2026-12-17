//! Where the cuno home is (`docs/en/specs/distribution.md`, "cuno home
//! directory").

use std::fmt;
use std::path::PathBuf;

use crate::{CunoError, Env, ExitClass, HostOs};

/// The cuno home on `host`: `CUNO_HOME` when set and not empty, which must
/// be absolute, else `.cuno` in the user's home directory.
///
/// A relative `CUNO_HOME` would move with the directory cuno runs in, and on
/// Windows `/x` and `C:x` depend on the current drive, so neither is taken.
pub fn cuno_home(env: &Env, host: HostOs) -> Result<PathBuf, HomeError> {
    if let Some(home) = env.set_value("CUNO_HOME") {
        let path = PathBuf::from(home);
        return if path.is_absolute() {
            Ok(path)
        } else {
            Err(HomeError::NotAbsolute { path, host })
        };
    }
    user_home(env, host)
        .map(|user| user.join(".cuno"))
        .ok_or(HomeError::NotFound { host })
}

/// The user's home directory on `host`, by the variables that name it
/// (`docs/en/specs/distribution.md`, "cuno home directory"): `None` when
/// none is set. cargo's home under it is found the same way.
pub fn user_home(env: &Env, host: HostOs) -> Option<PathBuf> {
    let set = |name| env.get(name).filter(|value| !value.is_empty());
    match host {
        // `USERPROFILE` comes first because Windows always sets it, while
        // the `HOME` an MSYS shell sets can be a Unix-style path.
        HostOs::Windows => set("USERPROFILE").or_else(|| set("HOME")),
        // `HOME` alone: a `USERPROFILE` here is only something passed down
        // from elsewhere (WSL can carry Windows' own), and taking it would
        // put the cuno home, and what `cuno self uninstall` removes, in a
        // place `HOME` does not name.
        HostOs::Linux | HostOs::Macos | HostOs::Other(_) => set("HOME"),
    }
    .map(PathBuf::from)
}

/// Why there is no cuno home.
#[derive(Debug, PartialEq, Eq)]
pub enum HomeError {
    /// Neither `CUNO_HOME` nor a user home directory is set.
    NotFound {
        /// The system, whose variables the message names.
        host: HostOs,
    },
    /// `CUNO_HOME` is not an absolute path.
    NotAbsolute {
        /// `CUNO_HOME` as set.
        path: PathBuf,
        /// The system, which decides what counts as absolute.
        host: HostOs,
    },
}

impl fmt::Display for HomeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            HomeError::NotFound { host } => f.write_str(match host {
                HostOs::Windows => {
                    "cannot tell where the cuno home is: none of CUNO_HOME, USERPROFILE and HOME is set"
                }
                HostOs::Linux | HostOs::Macos | HostOs::Other(_) => {
                    "cannot tell where the cuno home is: neither CUNO_HOME nor HOME is set"
                }
            }),
            HomeError::NotAbsolute { path, .. } => write!(
                f,
                "CUNO_HOME is `{}`, which is not an absolute path",
                path.display()
            ),
        }
    }
}

impl std::error::Error for HomeError {}

impl CunoError for HomeError {
    fn exit_class(&self) -> ExitClass {
        ExitClass::Setup
    }

    fn help(&self) -> Option<String> {
        Some(match self {
            HomeError::NotFound { .. } => {
                "set CUNO_HOME to the directory cuno should use".to_owned()
            }
            HomeError::NotAbsolute { host, .. } => match host {
                HostOs::Windows => "set CUNO_HOME to an absolute path, including the drive",
                HostOs::Linux | HostOs::Macos | HostOs::Other(_) => {
                    "set CUNO_HOME to an absolute path"
                }
            }
            .to_owned(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::NameCase;
    use std::path::Path;

    fn env(pairs: &[(&str, &str)]) -> Env {
        Env::from_pairs(
            pairs.iter().map(|(k, v)| ((*k).into(), (*v).into())),
            NameCase::Insensitive,
        )
    }

    /// The system the tests run on, which decides what is absolute.
    fn here() -> HostOs {
        if cfg!(windows) {
            HostOs::Windows
        } else {
            HostOs::Linux
        }
    }

    /// On Windows: `CUNO_HOME`, then `USERPROFILE`, then `HOME`.
    ///
    /// Mutation: read the process environment, prefer `HOME` to
    /// `USERPROFILE` on Windows, or take an empty `CUNO_HOME`; this test
    /// fails.
    #[test]
    fn the_home_follows_cuno_home_then_the_user_directory() {
        let absolute = std::env::temp_dir().join("cuno-home");
        let absolute = absolute.to_str().unwrap();
        let cases: [(&[(&str, &str)], PathBuf); 4] = [
            (
                &[("CUNO_HOME", absolute), ("USERPROFILE", "u")],
                PathBuf::from(absolute),
            ),
            (
                &[("CUNO_HOME", ""), ("HOME", "h")],
                Path::new("h").join(".cuno"),
            ),
            (
                &[("USERPROFILE", "u"), ("HOME", "h")],
                Path::new("u").join(".cuno"),
            ),
            (&[("HOME", "h")], Path::new("h").join(".cuno")),
        ];
        for (pairs, expected) in cases {
            assert_eq!(
                cuno_home(&env(pairs), HostOs::Windows),
                Ok(expected),
                "{pairs:?}"
            );
        }
    }

    /// On Linux, and any system but Windows, the home is under `HOME`
    /// alone: `USERPROFILE` is ignored, whether `HOME` is set or not
    /// (`distribution.md`, "cuno home directory": `~/.cuno`).
    ///
    /// Mutation: read `USERPROFILE` before `HOME` off Windows, or fall back
    /// to it there; this test fails.
    #[test]
    fn off_windows_the_home_is_under_home_alone() {
        for host in [HostOs::Linux, HostOs::Other("macos")] {
            assert_eq!(
                cuno_home(&env(&[("USERPROFILE", "/x"), ("HOME", "/h")]), host),
                Ok(Path::new("/h").join(".cuno")),
                "{host:?}"
            );
            assert_eq!(
                cuno_home(&env(&[("USERPROFILE", "/x")]), host),
                Err(HomeError::NotFound { host }),
                "{host:?}"
            );
        }
    }

    /// Mutation: take a relative or drive-dependent `CUNO_HOME`, or give
    /// Linux the Windows help about the drive; this test fails.
    #[test]
    fn cuno_home_must_be_absolute() {
        let mut values = vec!["rel", "./x"];
        if cfg!(windows) {
            values.extend(["/x", r"\x", "C:x"]);
        }
        for value in values {
            let err = cuno_home(&env(&[("CUNO_HOME", value), ("HOME", "h")]), here()).unwrap_err();
            assert_eq!(
                err,
                HomeError::NotAbsolute {
                    path: value.into(),
                    host: here()
                },
                "{value}"
            );
            assert_eq!(
                err.to_string(),
                format!("CUNO_HOME is `{value}`, which is not an absolute path")
            );
        }
        let help = |host| {
            HomeError::NotAbsolute {
                path: "rel".into(),
                host,
            }
            .help()
        };
        assert_eq!(
            help(HostOs::Windows).as_deref(),
            Some("set CUNO_HOME to an absolute path, including the drive")
        );
        assert_eq!(
            help(HostOs::Linux).as_deref(),
            Some("set CUNO_HOME to an absolute path")
        );
    }

    /// No home at all is a setup problem. The error names the variables the
    /// system reads; on Linux it does not mention `USERPROFILE`.
    ///
    /// Mutations:
    /// - fall back to some directory instead of failing
    /// - give the error another exit class
    /// - give the error no help
    /// - name `USERPROFILE` off Windows
    ///
    /// Each makes this test fail.
    #[test]
    fn no_home_at_all_is_a_setup_problem_saying_what_to_set() {
        let err = cuno_home(&env(&[("HOME", "")]), HostOs::Windows).unwrap_err();
        assert_eq!(
            err,
            HomeError::NotFound {
                host: HostOs::Windows
            }
        );
        assert_eq!(err.exit_class(), ExitClass::Setup);
        assert_eq!(
            err.help().as_deref(),
            Some("set CUNO_HOME to the directory cuno should use")
        );
        assert_eq!(
            err.to_string(),
            "cannot tell where the cuno home is: none of CUNO_HOME, USERPROFILE and HOME is set"
        );
        let linux = cuno_home(&env(&[("HOME", "")]), HostOs::Linux).unwrap_err();
        assert_eq!(
            linux.to_string(),
            "cannot tell where the cuno home is: neither CUNO_HOME nor HOME is set"
        );
        assert_eq!(linux.exit_class(), ExitClass::Setup);
    }
}
