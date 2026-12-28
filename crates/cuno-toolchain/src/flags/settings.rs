//! The settings a compile and a link are made from, resolved from
//! `Cuno.toml` by `cuno-manifest` (`docs/en/specs/manifest.md`). They live
//! here because turning them into flags is this crate's job
//! (`docs/en/specs/architecture.md`).

use std::path::PathBuf;

macro_rules! choices {
    ($(#[$doc:meta])* $name:ident { $($(#[$vdoc:meta])* $variant:ident = $text:literal),+ $(,)? }) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
        pub enum $name { $($(#[$vdoc])* $variant),+ }

        impl $name {
            /// Every value, as written in `Cuno.toml`.
            pub const ALL: &[($name, &str)] = &[$(($name::$variant, $text)),+];

            /// The value as written in `Cuno.toml`.
            pub fn as_str(self) -> &'static str {
                match self { $($name::$variant => $text),+ }
            }

            /// The value `text` names in `Cuno.toml`.
            pub fn parse(text: &str) -> Option<$name> {
                Self::ALL.iter().find(|(_, t)| *t == text).map(|(v, _)| *v)
            }
        }
    };
}

choices!(
    /// A source's language, and a package's (`docs/en/specs/manifest.md`,
    /// "`[package]`").
    Lang { /// C.
    C = "c", /// C++.
    Cxx = "c++" }
);
choices!(
    /// A C/C++ standard: the value of `[package]` `c-std` or `cxx-std`.
    Standard { /// C++17.
    Cxx17 = "c++17", /// C++20.
    Cxx20 = "c++20", /// C++23.
    Cxx23 = "c++23", /// C11.
    C11 = "c11", /// C17.
    C17 = "c17", /// C23.
    C23 = "c23" }
);
choices!(
    /// `warnings`.
    Warnings { /// The compiler's own.
    Default = "default", /// The recommended set.
    All = "all", /// Strict conformance too.
    Pedantic = "pedantic" }
);
choices!(
    /// `runtime`.
    Runtime { /// The C runtime as a DLL.
    Dynamic = "dynamic", /// The C runtime in the executable.
    Static = "static" }
);
choices!(
    /// `linker`: the linker GCC and Clang link with on Linux
    /// (`docs/en/specs/build.md`, "The linker on Linux").
    Linker { /// No choice: cuno passes no linker, and the driver's own links (on
    /// Linux, normally the system's `ld`).
    Default = "default", /// mold.
    Mold = "mold", /// lld.
    Lld = "lld" }
);
choices!(
    /// `[[bin]] subsystem`.
    Subsystem { /// A console program.
    Console = "console", /// A program without a console window.
    Windows = "windows" }
);
/// `opt-level`: `0` to `3`, or `"s"` for size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OptLevel {
    /// `0`.
    O0,
    /// `1`.
    O1,
    /// `2`.
    O2,
    /// `3`.
    O3,
    /// `"s"`.
    Size,
}

impl Lang {
    /// The `[package]` key that names this language's standard
    /// (`docs/en/specs/manifest.md`, "`[package]`").
    pub fn standard_key(self) -> &'static str {
        match self {
            Lang::C => "c-std",
            Lang::Cxx => "cxx-std",
        }
    }

    /// The entry file a package of this language has when `Cuno.toml` names
    /// none, relative to the package root as `Cuno.toml` writes paths
    /// (`docs/en/specs/project-layout.md`).
    pub fn default_entry(self) -> &'static str {
        match self {
            Lang::C => "src/main.c",
            Lang::Cxx => "src/main.cpp",
        }
    }

    /// The standard a package of this language gets by default.
    pub fn default_standard(self) -> Standard {
        match self {
            Lang::C => Standard::C17,
            Lang::Cxx => Standard::Cxx20,
        }
    }
}

impl Standard {
    /// The language this is a standard of.
    pub fn lang(self) -> Lang {
        match self {
            Standard::C11 | Standard::C17 | Standard::C23 => Lang::C,
            _ => Lang::Cxx,
        }
    }
}

/// The build settings for one build, with every layer applied and the
/// defaults of `manifest.md` filled in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuildSettings {
    /// `warnings`.
    pub warnings: Warnings,
    /// `warnings-as-errors`.
    pub warnings_as_errors: bool,
    /// `defines`.
    pub defines: Vec<String>,
    /// `include-dirs`.
    pub include_dirs: Vec<PathBuf>,
    /// `links`.
    pub links: Vec<String>,
    /// `lib-dirs`.
    pub lib_dirs: Vec<PathBuf>,
    /// `link-flags`.
    pub link_flags: Vec<String>,
    /// `[build.<compiler>] flags`.
    pub flags: Vec<String>,
    /// `runtime`.
    pub runtime: Runtime,
    /// `linker`, the root's for a dependency.
    pub linker: Linker,
    /// `exceptions`.
    pub exceptions: bool,
    /// `rtti`.
    pub rtti: bool,
}

/// A profile's settings with the defaults of `manifest.md` filled in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProfileSettings {
    /// `opt-level`.
    pub opt_level: OptLevel,
    /// `debug-info`.
    pub debug_info: bool,
    /// `debug-assertions`.
    pub debug_assertions: bool,
    /// `lto`.
    pub lto: bool,
    /// `sanitize`.
    pub sanitize: Sanitizers,
    /// `coverage`: the test build counts which lines run
    /// (`docs/en/specs/testing.md`, "Coverage").
    pub coverage: bool,
}

/// One value of `sanitize` (`docs/en/specs/build.md`, "Sanitizers"). Every
/// decision about which sanitizers there are is a `match` on this, so a new
/// one does not compile until each decides it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Sanitizer {
    /// `"address"`: AddressSanitizer.
    Address,
    /// `"undefined"`: UndefinedBehaviorSanitizer.
    Undefined,
}

impl Sanitizer {
    /// Every sanitizer, in the order names are written and flags joined.
    pub const ALL: [Sanitizer; 2] = [Sanitizer::Address, Sanitizer::Undefined];

    /// The name `sanitize` takes.
    pub fn name(self) -> &'static str {
        match self {
            Sanitizer::Address => "address",
            Sanitizer::Undefined => "undefined",
        }
    }

    /// This sanitizer's bit in [`Sanitizers`].
    fn bit(self) -> u8 {
        1 << (self as u8)
    }
}

/// The sanitizers a profile asks for (`sanitize`; `docs/en/specs/build.md`,
/// "Sanitizers"). A set with no public field, so a reader asks by
/// [`Sanitizer`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sanitizers(u8);

impl Sanitizers {
    /// Every value of `sanitize`, as written in the file.
    pub fn names_accepted() -> impl Iterator<Item = &'static str> {
        Sanitizer::ALL.into_iter().map(Sanitizer::name)
    }

    /// Whether `sanitizer` is asked for.
    pub fn contains(self, sanitizer: Sanitizer) -> bool {
        self.0 & sanitizer.bit() != 0
    }

    /// Asks for `sanitizer` too.
    pub fn insert(&mut self, sanitizer: Sanitizer) {
        self.0 |= sanitizer.bit();
    }

    /// These sanitizers without `sanitizer`.
    pub fn without(self, sanitizer: Sanitizer) -> Sanitizers {
        Sanitizers(self.0 & !sanitizer.bit())
    }

    /// The sanitizers asked for, in the order of [`Sanitizer::ALL`].
    pub fn iter(self) -> impl Iterator<Item = Sanitizer> {
        Sanitizer::ALL
            .into_iter()
            .filter(move |s| self.contains(*s))
    }

    /// Whether any is asked for.
    pub fn any(self) -> bool {
        self.0 != 0
    }

    /// The names asked for, in the order of [`Sanitizer::ALL`].
    pub fn names(self) -> Vec<&'static str> {
        self.iter().map(Sanitizer::name).collect()
    }

    /// The sanitizers `names` holds, or the first name that is not a
    /// sanitizer.
    pub fn parse<'a>(names: impl IntoIterator<Item = &'a str>) -> Result<Sanitizers, &'a str> {
        let mut out = Sanitizers::default();
        for name in names {
            let sanitizer = Sanitizer::ALL
                .into_iter()
                .find(|s| s.name() == name)
                .ok_or(name)?;
            out.insert(sanitizer);
        }
        Ok(out)
    }
}

impl FromIterator<Sanitizer> for Sanitizers {
    fn from_iter<I: IntoIterator<Item = Sanitizer>>(sanitizers: I) -> Sanitizers {
        let mut out = Sanitizers::default();
        for sanitizer in sanitizers {
            out.insert(sanitizer);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every sanitizer is in `Sanitizer::ALL`, which parsing, names and
    /// iteration go through: one left out would be refused as unknown in
    /// `Cuno.toml` and dropped from a set without a word. The match below
    /// does not compile until a new sanitizer is listed here, and then
    /// asserts it is in `ALL`.
    ///
    /// Mutation: leave `Undefined` out of `ALL`; this test fails.
    #[test]
    fn every_sanitizer_is_listed_and_parses_back() {
        for sanitizer in [Sanitizer::Address, Sanitizer::Undefined] {
            match sanitizer {
                Sanitizer::Address | Sanitizer::Undefined => {}
            }
            assert!(Sanitizer::ALL.contains(&sanitizer), "{sanitizer:?}");
            let one = Sanitizers::parse([sanitizer.name()]).unwrap();
            assert_eq!(one.iter().collect::<Vec<_>>(), [sanitizer]);
        }
        assert_eq!(Sanitizers::parse(["thread"]), Err("thread"));
    }
}
