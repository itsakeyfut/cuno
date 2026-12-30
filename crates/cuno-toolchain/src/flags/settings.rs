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
    /// `hardening`: the checks added at run time (`docs/en/specs/build.md`,
    /// "Hardening").
    Hardening { /// None.
    None = "none", /// The standard library's bounds checks, `_FORTIFY_SOURCE` and
    /// stack protection.
    Standard = "standard" }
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
    /// `hardening`.
    pub hardening: Hardening,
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

/// Writes `Sanitizer`, its `ALL` and its `name` from one list, so a sanitizer
/// cannot be declared and left out of `ALL`, which parsing, names and
/// iteration go through.
macro_rules! sanitizers {
    ($($(#[$doc:meta])* $variant:ident => $name:literal,)*) => {
        /// One value of `sanitize` (`docs/en/specs/build.md`, "Sanitizers").
        ///
        /// A decision about each sanitizer is a `match` on this, so a new one
        /// does not compile until each such decision is made. A question
        /// about one named sanitizer (`Sanitizers::contains(Address)`, as for
        /// cl's `/Oi`) is not flagged by the compiler: when a sanitizer is
        /// added, read those too.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum Sanitizer {
            $($(#[$doc])* $variant,)*
        }

        impl Sanitizer {
            /// Every sanitizer, in the order names are written and flags
            /// joined.
            pub const ALL: &'static [Sanitizer] = &[$(Sanitizer::$variant,)*];

            /// The name `sanitize` takes.
            pub fn name(self) -> &'static str {
                match self {
                    $(Sanitizer::$variant => $name,)*
                }
            }
        }
    };
}

sanitizers! {
    /// `"address"`: AddressSanitizer.
    Address => "address",
    /// `"undefined"`: UndefinedBehaviorSanitizer.
    Undefined => "undefined",
    /// `"thread"`: ThreadSanitizer.
    Thread => "thread",
}

impl Sanitizer {
    /// This sanitizer's bit in [`Sanitizers`].
    fn bit(self) -> u8 {
        1 << (self as u8)
    }
}

/// The sanitizers a profile asks for (`sanitize`; `docs/en/specs/build.md`,
/// "Sanitizers"). It has no field per sanitizer, so a reader cannot read one
/// directly and miss a new one: it asks by [`Sanitizer`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sanitizers(u8);

impl Sanitizers {
    /// Every value of `sanitize`, as written in the file.
    pub fn names_accepted() -> impl Iterator<Item = &'static str> {
        Sanitizer::ALL.iter().map(|s| s.name())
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
            .iter()
            .copied()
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
                .iter()
                .copied()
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

/// The oldest cl whose MSVC STL has the hardening `hardening = "standard"`
/// turns on: Visual Studio 2022 17.14's (`docs/en/specs/build.md`,
/// "Hardening").
const STL_HARDENING_CL: crate::Version = crate::Version {
    major: 19,
    minor: 44,
    patch: 0,
};

/// The cl version whose MSVC STL is too old for `hardening`, when
/// `selected` builds for `target` with one: the standard library would
/// ignore the setting and the build would succeed without the checks. A
/// compiler that borrows no MSVC toolset has no MSVC STL to refuse.
pub fn hardening_refusal(
    selected: &crate::select::Selected,
    target: crate::Target,
    hardening: Hardening,
) -> Option<crate::Version> {
    let wants = match hardening {
        Hardening::None => false,
        Hardening::Standard => true,
    };
    match &selected.msvc {
        Some(toolset)
            if wants
                && selected.kind.uses_msvc_stl(target)
                && toolset.cl_version < STL_HARDENING_CL =>
        {
            Some(toolset.cl_version)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each sanitizer parses back from its name to itself alone, and a
    /// name that is not one is refused as written (`docs/en/specs/build.md`,
    /// "Sanitizers"). `ALL` and `name` come from one list, so a sanitizer
    /// cannot be declared and left out of them.
    ///
    /// Mutation: give two sanitizers one name, or parse a name to another
    /// sanitizer; this test fails.
    #[test]
    fn every_sanitizer_parses_back_from_its_name() {
        for &sanitizer in Sanitizer::ALL {
            let one = Sanitizers::parse([sanitizer.name()]).unwrap();
            assert_eq!(one.iter().collect::<Vec<_>>(), [sanitizer]);
        }
        assert_eq!(Sanitizers::parse(["memory"]), Err("memory"));
    }

    /// A sanitizer written twice is asked for once, and taking away one
    /// that is not asked for leaves the set as it was: `sanitize =
    /// ["address", "address"]` still builds with AddressSanitizer.
    ///
    /// Mutation: toggle a sanitizer's bit in `insert` or `without` instead
    /// of setting or clearing it; this test fails.
    #[test]
    fn a_sanitizer_written_twice_is_asked_for_once() {
        let twice = Sanitizers::parse(["address", "address"]).unwrap();
        assert_eq!(twice.iter().collect::<Vec<_>>(), [Sanitizer::Address]);
        assert_eq!(twice.without(Sanitizer::Undefined), twice);
        assert!(!twice.without(Sanitizer::Address).any());
    }
}
