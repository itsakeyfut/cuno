//! How the running cuno was installed, told by where it is
//! (`docs/en/specs/distribution.md`, "Self-update"): no record is kept that
//! could disagree with where cuno actually is.

use std::path::{Path, PathBuf};

use cuno_core::{Env, HostOs, NameCase, paths};

/// How the running cuno was installed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    /// By cuno's own installer: it is `<cuno home>\bin\cuno.exe`, and cuno
    /// updates and removes it.
    Installer,
    /// By `cargo install`: it is in `<CARGO_HOME>\bin`, and cargo updates
    /// and removes it.
    Cargo,
    /// Anywhere else, such as a zip unpacked by hand: cuno does not rewrite
    /// it.
    Other,
}

/// How `exe`, the running executable, was installed, given the cuno home
/// and the cargo home (`None` when there is none).
pub fn method(exe: &Path, home: &Path, cargo_home: Option<&Path>, case: NameCase) -> Method {
    let Some(dir) = exe.parent() else {
        return Method::Other;
    };
    if paths::same(dir, &home.join("bin"), case) {
        Method::Installer
    } else if cargo_home.is_some_and(|cargo| paths::same(dir, &cargo.join("bin"), case)) {
        Method::Cargo
    } else {
        Method::Other
    }
}

/// Where `cargo install` puts programs under on `host`: `CARGO_HOME` when
/// it is set and absolute, as cargo takes it, otherwise `.cargo` in the
/// user's home, found as for the cuno home ([`cuno_core::user_home`]).
pub fn cargo_home(env: &Env, host: HostOs) -> Option<PathBuf> {
    if let Some(home) = env.set_value("CARGO_HOME") {
        let home = PathBuf::from(home);
        return home.is_absolute().then_some(home);
    }
    cuno_core::user_home(env, host).map(|user| user.join(".cargo"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    const HOME: &str = r"C:\Users\me\.cuno";
    #[cfg(windows)]
    const CARGO: &str = r"C:\Users\me\.cargo";

    #[cfg(windows)]
    fn of(exe: &str) -> Method {
        method(
            Path::new(exe),
            Path::new(HOME),
            Some(Path::new(CARGO)),
            NameCase::Insensitive,
        )
    }

    /// The installer's place, cargo's, and anywhere else, compared as
    /// places rather than as spellings.
    ///
    /// Mutation: compare the directories as strings, swap the two checks, or
    /// accept anywhere under the cuno home; this test fails.
    // Drive letters and `\` separators are plain names off Windows.
    #[cfg(windows)]
    #[test]
    fn the_place_tells_how_cuno_was_installed() {
        assert_eq!(of(r"C:\Users\me\.cuno\bin\cuno.exe"), Method::Installer);
        assert_eq!(of(r"c:\users\ME\.CUNO\BIN\cuno.exe"), Method::Installer);
        assert_eq!(
            of(r"C:\Users\me\.cuno\x\..\bin\cuno.exe"),
            Method::Installer
        );
        assert_eq!(of(r"C:\Users\me\.cargo\bin\cuno.exe"), Method::Cargo);
        assert_eq!(of(r"C:\Users\me\.cuno\cuno.exe"), Method::Other);
        assert_eq!(of(r"C:\Users\me\.cuno\bin\x\cuno.exe"), Method::Other);
        assert_eq!(of(r"C:\tools\cuno\cuno.exe"), Method::Other);
        let no_cargo = method(
            Path::new(r"C:\Users\me\.cargo\bin\cuno.exe"),
            Path::new(HOME),
            None,
            NameCase::Insensitive,
        );
        assert_eq!(no_cargo, Method::Other);
    }

    /// `CARGO_HOME` wins when absolute; a relative one is no cargo home, as
    /// cargo would not put programs there for this run; otherwise the user's
    /// `.cargo`.
    ///
    /// Mutation: ignore `CARGO_HOME`, accept a relative one, or read `HOME`
    /// before `USERPROFILE`; this test fails.
    // `D:\cargo` is absolute only on Windows.
    #[cfg(windows)]
    #[test]
    fn the_cargo_home_is_cargos() {
        let env = |pairs: &[(&str, &str)]| {
            Env::from_pairs(
                pairs.iter().map(|(k, v)| ((*k).into(), (*v).into())),
                NameCase::Insensitive,
            )
        };
        assert_eq!(
            cargo_home(
                &env(&[("CARGO_HOME", r"D:\cargo"), ("USERPROFILE", r"C:\u")]),
                HostOs::Windows
            ),
            Some(PathBuf::from(r"D:\cargo"))
        );
        assert_eq!(
            cargo_home(&env(&[("CARGO_HOME", "cargo")]), HostOs::Windows),
            None
        );
        assert_eq!(
            cargo_home(
                &env(&[("USERPROFILE", r"C:\u"), ("HOME", "/home/u")]),
                HostOs::Windows
            ),
            Some(PathBuf::from(r"C:\u\.cargo"))
        );
        assert_eq!(cargo_home(&env(&[]), HostOs::Windows), None);
    }

    /// On Windows `HOME` serves when `USERPROFILE` is unset or empty; on
    /// Linux `HOME` alone is read, a `USERPROFILE` beside it ignored, as for
    /// the cuno home.
    ///
    /// Mutation: drop the `HOME` fallback, take an empty value, or read
    /// `USERPROFILE` on Linux; this test fails.
    #[test]
    fn the_cargo_home_is_under_the_hosts_user_home() {
        let env = |pairs: &[(&str, &str)]| {
            Env::from_pairs(
                pairs.iter().map(|(k, v)| ((*k).into(), (*v).into())),
                NameCase::Insensitive,
            )
        };
        assert_eq!(
            cargo_home(&env(&[("HOME", "/home/u")]), HostOs::Windows),
            Some(PathBuf::from("/home/u/.cargo"))
        );
        assert_eq!(
            cargo_home(
                &env(&[("USERPROFILE", ""), ("HOME", "/home/u")]),
                HostOs::Windows
            ),
            Some(PathBuf::from("/home/u/.cargo"))
        );
        assert_eq!(
            cargo_home(
                &env(&[("USERPROFILE", "/x"), ("HOME", "/h")]),
                HostOs::Linux
            ),
            Some(PathBuf::from("/h/.cargo"))
        );
        assert_eq!(
            cargo_home(&env(&[("USERPROFILE", "/x")]), HostOs::Linux),
            None
        );
    }

    /// Where names are compared with case, another case is another place;
    /// a cargo home that is the cuno home counts as the installer's.
    ///
    /// Mutation: fold case whatever `case` says, or check cargo's place
    /// first; this test fails.
    // Drive letters and `\` separators are plain names off Windows.
    #[cfg(windows)]
    #[test]
    fn case_follows_the_host_and_a_shared_home_is_the_installers() {
        let sensitive = method(
            Path::new("/home/me/.cuno/BIN/cuno"),
            Path::new("/home/me/.cuno"),
            None,
            NameCase::Sensitive,
        );
        assert_eq!(sensitive, Method::Other);
        let shared = method(
            Path::new(r"C:\u\.cuno\bin\cuno.exe"),
            Path::new(r"C:\u\.cuno"),
            Some(Path::new(r"C:\u\.cuno")),
            NameCase::Insensitive,
        );
        assert_eq!(shared, Method::Installer);
    }

    /// On Linux the installer's `cuno` is `<cuno home>/bin/cuno` and
    /// cargo's is `~/.cargo/bin/cuno`, compared with case; anywhere else is
    /// neither.
    ///
    /// Mutation: compare the directories as strings, fold case, or accept
    /// anywhere under the cuno home; this test fails.
    // Absolute paths here are `/`-rooted, which Windows reads as relative
    // to a drive.
    #[cfg(not(windows))]
    #[test]
    fn the_place_tells_how_cuno_was_installed_on_linux() {
        let of = |exe: &str| {
            method(
                Path::new(exe),
                Path::new("/home/me/.cuno"),
                Some(Path::new("/home/me/.cargo")),
                NameCase::Sensitive,
            )
        };
        assert_eq!(of("/home/me/.cuno/bin/cuno"), Method::Installer);
        assert_eq!(of("/home/me/.cuno/x/../bin/cuno"), Method::Installer);
        assert_eq!(of("/home/me/.cargo/bin/cuno"), Method::Cargo);
        assert_eq!(of("/home/me/.CUNO/bin/cuno"), Method::Other);
        assert_eq!(of("/home/me/.cuno/cuno"), Method::Other);
        assert_eq!(of("/usr/local/bin/cuno"), Method::Other);
    }
}
