//! Reading and validating `Cuno.toml`. See `docs/en/specs/manifest.md`.
//!
//! The file is deserialized into raw structs whose fields are all optional,
//! then checked into a [`Manifest`]. Defaults that depend on other settings
//! (the build layering) are applied where the settings are resolved, not
//! here.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use cuno_core::CunoError;
use cuno_toolchain::TargetOs;
use cuno_toolchain::compiler::CompilerKind;
use cuno_toolchain::flags::{Lang, OptLevel, Runtime, Standard, Subsystem, Warnings};
use cuno_toolchain::select::{Constraints, VersionReq};
use serde::Deserialize;

use crate::glob::Glob;
use crate::read::{Doc, key};
use crate::rule::{Placeholder, Rule, Template, output_error};
use crate::{ConfigError, ConfigWarning, LocatedDir, Location, Project, resolve_path, shown_path};

/// A value read from a file, with what cuno read past.
#[derive(Clone, Debug)]
pub struct Loaded<T> {
    /// The value.
    pub value: T,
    /// Warnings, in file order.
    pub warnings: Vec<ConfigWarning>,
}

/// `Cuno.toml`.
#[derive(Clone, Debug, PartialEq)]
pub struct Manifest {
    /// `[package]`.
    pub package: Package,
    /// `[toolchain] compiler`, as written; judged where the compiler is
    /// selected, since a name a higher layer overrides is not an error.
    pub compiler: Option<String>,
    /// `[toolchain.version]` for the compilers cuno builds with.
    pub constraints: Constraints,
    /// `[build] target-dir`, resolved against the project root.
    pub target_dir: Option<LocatedDir>,
    /// `[build]`.
    pub build: BuildTable,
    /// `[build.<compiler>] flags`.
    pub compiler_flags: BTreeMap<CompilerName, Vec<String>>,
    /// `[platform.<OS>.build]`.
    pub platform: BTreeMap<Os, BuildTable>,
    /// `[profile.<name>.build]`.
    pub profile_build: BTreeMap<Profile, BuildTable>,
    /// `[profile.<name>]`.
    pub profiles: BTreeMap<Profile, ProfileTable>,
    /// `[[bin]]`; `None` when none is written, so executables are found
    /// automatically (`build.md`).
    pub bins: Option<Vec<Bin>>,
    /// `[dependencies]`, by name (`docs/en/specs/dependencies.md`, "Stage
    /// 1: using cuno-format packages from Git / URL / path").
    pub dependencies: BTreeMap<String, Dependency>,
    /// `[lib]`; `None` when it is not written, so the package builds no
    /// library (`docs/en/specs/project-layout.md`, "Libraries").
    pub lib: Option<Lib>,
    /// `[test]`.
    pub test: Test,
    /// `[fmt]`.
    pub fmt: Fmt,
    /// `[lint]`.
    pub lint: Lint,
}

/// `[package]`.
#[derive(Clone, Debug, PartialEq)]
pub struct Package {
    /// `name`.
    pub name: String,
    /// `version`.
    pub version: semver::Version,
    /// The package's language: C when only `c-std` is written, else C++
    /// (`docs/en/specs/manifest.md`, "`[package]`").
    pub lang: Lang,
    /// `c-std`, as written.
    pub c_std: Option<Standard>,
    /// `cxx-std`, as written.
    pub cxx_std: Option<Standard>,
    /// `description`.
    pub description: Option<String>,
    /// `license`.
    pub license: Option<String>,
}

impl Package {
    /// The standard `lang`'s sources are compiled with: its key as written,
    /// or that language's default.
    pub fn standard(&self, lang: Lang) -> Standard {
        let written = match lang {
            Lang::C => self.c_std,
            Lang::Cxx => self.cxx_std,
        };
        written.unwrap_or(lang.default_standard())
    }

    /// The standards a compiler must accept (`docs/en/specs/toolchain.md`,
    /// "Language standards"): the package's language's, written
    /// or its default, and the other language's when it is written, since
    /// an unwritten default often has no source to compile.
    pub fn required_standards(&self) -> Vec<Standard> {
        let other = match self.lang {
            Lang::C => self.cxx_std,
            Lang::Cxx => self.c_std,
        };
        std::iter::once(self.standard(self.lang))
            .chain(other)
            .collect()
    }

    /// The macro cuno defines for what this package's library exports:
    /// [`api_macro`] of its name.
    pub fn api_macro(&self) -> String {
        api_macro(&self.name)
    }
}

/// The name `links` takes for the library at `path`: its last component
/// read through the link's own table of library files
/// ([`cuno_toolchain::flags::library_name`]), or that component itself when
/// it is a plain name already. `None` when nothing usable is left
/// (`vendor/`, `a/.lib`, `/DEFAULTLIB:x`), so the help names no empty or
/// odd library.
fn library_name(path: &str) -> Option<&str> {
    let last = path.rsplit(['/', '\\']).next()?;
    if let Some(name) = cuno_toolchain::flags::library_name(last) {
        return Some(name);
    }
    let plain = !last.is_empty()
        && !last.starts_with(['-', '.'])
        && last
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '+'));
    plain.then_some(last)
}

/// The keys of a dependency refused as not available yet, as the spec
/// lists them (`docs/en/specs/manifest.md`, "Implemented in MVP");
/// `tests/spec_not_yet.rs` holds the two the same.
pub const NOT_YET_DEPENDENCY_KEYS: [&str; 4] = ["link", "default-features", "optional", "package"];

/// The macro cuno defines for what the library of the package `name`
/// exports: the name in upper case, `-` written `_`, then `_API` (`my-lib`
/// gives `MY_LIB_API`; `docs/en/specs/project-layout.md`, "Libraries").
/// `cuno new --lib` writes it into the header it makes.
pub fn api_macro(name: &str) -> String {
    let mut name: String = name
        .chars()
        .map(|c| match c {
            '-' => '_',
            c => c.to_ascii_uppercase(),
        })
        .collect();
    name.push_str("_API");
    name
}

/// The `[package]` key that names `lang`'s standard.
pub fn standard_key(lang: Lang) -> &'static str {
    lang.standard_key()
}

/// `lang` as a message names it.
fn language_name(lang: Lang) -> &'static str {
    match lang {
        Lang::C => "C",
        Lang::Cxx => "C++",
    }
}

/// One entry of `[dependencies]`.
#[derive(Clone, Debug, PartialEq)]
pub struct Dependency {
    /// Where it comes from.
    pub source: DependencySource,
    /// `version`: what the package's `[package] version` must satisfy.
    pub version: Option<semver::VersionReq>,
    /// Where it is written, for the errors resolving it gives
    /// (`docs/en/specs/dependencies.md`, "When sources are fetched and what
    /// is used").
    pub location: Location,
    /// `allow-build`: whether its custom rules may run. Only the project's
    /// own `Cuno.toml` gives this permission (`docs/en/specs/build.md`,
    /// "Custom rules", "A dependency's rules").
    pub allow_build: bool,
    /// `features`: the recipe's features to turn on, as written; only on a
    /// dependency from the recipe index (`docs/en/specs/dependencies.md`,
    /// "features (conditional features)").
    pub features: Vec<String>,
    /// `system`: whether the installed library is used rather than built
    /// from its recipe; only on a dependency from the recipe index
    /// (`docs/en/specs/dependencies.md`, "System libraries (Vulkan SDK,
    /// etc.)").
    pub system: bool,
}

/// Where a dependency comes from (`docs/en/specs/dependencies.md`,
/// "Writing `[dependencies]`"): of its sources, those read so far.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DependencySource {
    /// `path`: a package on this machine, resolved against the `Cuno.toml`
    /// that names it.
    Path(PathBuf),
    /// `url`: an archive, downloaded and extracted.
    Url {
        /// Where it is, as written: the lock compares it as a string.
        url: String,
    },
    /// `git`: a repository, fetched with the user's `git`.
    Git {
        /// The repository, as written: the lock and the cache compare it as
        /// a string (`docs/en/specs/dependencies.md`, "When sources are
        /// fetched and what is used").
        url: String,
        /// Which commit of it.
        reference: GitReference,
    },
    /// A version alone: a library built from the recipe index's recipe
    /// for it (`docs/en/specs/dependencies.md`, "Stage 2: using existing
    /// libraries through recipes"); the requirement is the dependency's
    /// `version`.
    Index,
}

/// Which commit of a Git dependency is wanted, as written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GitReference {
    /// Neither `tag`, `rev` nor `branch`: the remote's default branch.
    DefaultBranch,
    /// `tag`.
    Tag(String),
    /// `rev`: a commit, or what `git` resolves to one.
    Rev(String),
    /// `branch`.
    Branch(String),
}

impl GitReference {
    /// The key it is written under and its value, as `Cuno.lock` records
    /// them; none for the default branch.
    pub fn written(&self) -> Option<(&'static str, &str)> {
        match self {
            GitReference::DefaultBranch => None,
            GitReference::Tag(tag) => Some(("tag", tag)),
            GitReference::Rev(rev) => Some(("rev", rev)),
            GitReference::Branch(branch) => Some(("branch", branch)),
        }
    }
}

/// `[lib]` (`docs/en/specs/manifest.md`, "`[lib]`").
#[derive(Clone, Debug, PartialEq)]
pub struct Lib {
    /// `kind`, `static` when not written.
    pub kind: LibKind,
    /// `public-headers`, each resolved against the package's root, in the
    /// order written; `include/` when not written.
    pub public_headers: Vec<PathBuf>,
}

/// The keys `[build]`, `[platform.<OS>.build]` and `[profile.<name>.build]`
/// share; `None` where the table does not say.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BuildTable {
    /// `warnings`.
    pub warnings: Option<Warnings>,
    /// `warnings-as-errors`.
    pub warnings_as_errors: Option<bool>,
    /// `defines`.
    pub defines: Option<Vec<String>>,
    /// `include-dirs`, resolved against the project root.
    pub include_dirs: Option<Vec<PathBuf>>,
    /// `links`.
    pub links: Option<Vec<String>>,
    /// `lib-dirs`, resolved against the project root.
    pub lib_dirs: Option<Vec<PathBuf>>,
    /// `link-flags`.
    pub link_flags: Option<Vec<String>>,
    /// `runtime`.
    pub runtime: Option<Runtime>,
    /// `exceptions`.
    pub exceptions: Option<bool>,
    /// `rtti`.
    pub rtti: Option<bool>,
    /// `[[build.rule]]`, in the order written; the layers' rules are added
    /// to `[build]`'s (`build.md`, "Custom rules").
    pub rules: Vec<Rule>,
}

/// `[profile.<name>]`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProfileTable {
    /// `opt-level`.
    pub opt_level: Option<OptLevel>,
    /// `debug-info`.
    pub debug_info: Option<bool>,
    /// `debug-assertions`.
    pub debug_assertions: Option<bool>,
    /// `lto`.
    pub lto: Option<bool>,
}

/// One `[[bin]]`, its defaults filled in.
#[derive(Clone, Debug, PartialEq)]
pub struct Bin {
    /// `name`, or the package name.
    pub name: String,
    /// `path`, or `src/main.cpp` (`src/main.c` for C), resolved against the
    /// project root.
    pub path: PathBuf,
    /// `subsystem`.
    pub subsystem: Subsystem,
}

/// The first key or string in `[fmt.clang-format]` that would break the
/// `.clang-format` written from it, as its path and why: a key that is not a
/// clang-format option name (a letter, then letters and digits), or a
/// string with a control character (`docs/en/specs/dev-tools.md`,
/// "`[fmt]`"). Whether the option and its value are right is clang-format's
/// to say.
fn unreadable_by_clang_format(path: &str, table: &toml::Table) -> Option<(String, String)> {
    for (key, value) in table {
        let name = key.starts_with(|c: char| c.is_ascii_alphabetic())
            && key.chars().all(|c| c.is_ascii_alphanumeric());
        if !name {
            // Quoted, so the location is found whatever the key holds.
            let quoted = key.replace('\\', r"\\").replace('"', r#"\""#);
            return Some((
                format!("{path}.\"{quoted}\""),
                format!("has the key {key:?}, which is not a clang-format option name"),
            ));
        }
        if let Some(found) = unreadable_value(&format!("{path}.{key}"), value) {
            return Some(found);
        }
    }
    None
}

/// `key` as one part of a dotted TOML path: bare when TOML reads it so,
/// else quoted, so the location is found whatever the key holds.
fn quoted_key(key: &str) -> String {
    let bare = !key.is_empty()
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'));
    if bare {
        key.to_owned()
    } else {
        format!("\"{}\"", key.replace('\\', r"\\").replace('"', r#"\""#))
    }
}

/// [`unreadable_by_clang_format`] for one value.
fn unreadable_value(path: &str, value: &toml::Value) -> Option<(String, String)> {
    match value {
        toml::Value::String(s) if s.chars().any(char::is_control) => Some((
            path.to_owned(),
            "holds a control character, such as a line break".to_owned(),
        )),
        toml::Value::Table(table) => unreadable_by_clang_format(path, table),
        toml::Value::Array(items) => items.iter().find_map(|item| unreadable_value(path, item)),
        _ => None,
    }
}

/// `[fmt]` (`docs/en/specs/dev-tools.md`, "`[fmt]` / `[lint]` keys").
/// `indent_width`, `column_limit` and `use_tabs` are `None` when not
/// written: the style's own values apply then.
#[derive(Clone, Debug, PartialEq)]
pub struct Fmt {
    /// `style`.
    pub style: FmtStyle,
    /// `indent-width`.
    pub indent_width: Option<u32>,
    /// `column-limit`.
    pub column_limit: Option<u32>,
    /// `use-tabs`.
    pub use_tabs: Option<bool>,
    /// `exclude`: patterns of files not to format.
    pub exclude: Vec<Glob>,
    /// `[fmt.clang-format]`, passed to clang-format as written.
    pub clang_format: toml::Table,
}

impl Default for Fmt {
    fn default() -> Fmt {
        Fmt {
            style: FmtStyle::Cuno,
            indent_width: None,
            column_limit: None,
            use_tabs: None,
            exclude: Vec::new(),
            clang_format: toml::Table::new(),
        }
    }
}

/// `[lint]` (`docs/en/specs/dev-tools.md`, "`[fmt]` / `[lint]` keys").
#[derive(Clone, Debug, PartialEq)]
pub struct Lint {
    /// `preset`.
    pub preset: LintPreset,
    /// `allow`: checks to disable.
    pub allow: Vec<String>,
    /// `warn`: checks to report as warnings.
    pub warn: Vec<String>,
    /// `deny`: checks to report as errors.
    pub deny: Vec<String>,
    /// `exclude`: patterns of files not to analyse.
    pub exclude: Vec<Glob>,
    /// `check-options`: each check's options by name, each value the text
    /// clang-tidy reads (`docs/en/specs/dev-tools.md`, "check-options").
    pub check_options: BTreeMap<String, BTreeMap<String, String>>,
}

impl Default for Lint {
    fn default() -> Lint {
        Lint {
            preset: LintPreset::Recommended,
            allow: Vec::new(),
            warn: Vec::new(),
            deny: Vec::new(),
            exclude: Vec::new(),
            check_options: BTreeMap::new(),
        }
    }
}

/// `[test]`.
#[derive(Clone, Debug, PartialEq)]
pub struct Test {
    /// `framework`; only `cuno` exists so far.
    pub framework: Framework,
}

macro_rules! choices {
    ($(#[$doc:meta])* $name:ident { $($(#[$vdoc:meta])* $variant:ident = $text:literal),+ $(,)? }) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
        pub enum $name { $($(#[$vdoc])* $variant),+ }

        impl $name {
            /// Every value, as written in the file.
            pub const ALL: &[($name, &str)] = &[$(($name::$variant, $text)),+];

            /// The value as written in the file.
            pub fn as_str(self) -> &'static str {
                match self { $($name::$variant => $text),+ }
            }

            /// The value written as `text`, if any.
            pub fn parse(text: &str) -> Option<$name> {
                Self::ALL.iter().find(|(_, t)| *t == text).map(|(v, _)| *v)
            }
        }
    };
}

choices!(
    /// `<OS>` in `[platform.<OS>.build]`.
    Os {
        /// Windows.
        Windows = "windows",
        /// Linux.
        Linux = "linux",
        /// macOS.
        Macos = "macos",
        /// Android.
        Android = "android",
        /// WebAssembly.
        Wasm = "wasm",
    }
);
choices!(
    /// `<compiler>` in `[build.<compiler>]` and `[toolchain.version]`.
    CompilerName {
        /// MSVC.
        Msvc = "msvc",
        /// clang.
        Clang = "clang",
        /// clang-cl.
        ClangCl = "clang-cl",
        /// GCC.
        Gcc = "gcc",
        /// Apple Clang, whose flags are `[build.clang]`'s.
        AppleClang = "apple-clang",
        /// safec.
        Safec = "safec",
    }
);
/// The name `[build.<compiler>]` and `[toolchain.version]` use for each
/// compiler cuno can build with: the one place a compiler kind is mapped to
/// the names `Cuno.toml` is read with (which also include compilers cuno
/// recognises but cannot build with yet).
impl From<CompilerKind> for CompilerName {
    fn from(kind: CompilerKind) -> CompilerName {
        match kind {
            CompilerKind::Msvc => CompilerName::Msvc,
            CompilerKind::Clang => CompilerName::Clang,
            CompilerKind::ClangCl => CompilerName::ClangCl,
            CompilerKind::Gcc => CompilerName::Gcc,
            CompilerKind::AppleClang => CompilerName::AppleClang,
        }
    }
}

impl CompilerName {
    /// The compiler cuno builds with by this name, or `None` for one it
    /// recognises but cannot build with yet (`safec`): the inverse of
    /// `From<CompilerKind>`, so a name's settings are read for exactly the
    /// compilers cuno can use, and supporting one here turns them on.
    pub fn kind(self) -> Option<CompilerKind> {
        match self {
            CompilerName::Msvc => Some(CompilerKind::Msvc),
            CompilerName::Clang => Some(CompilerKind::Clang),
            CompilerName::ClangCl => Some(CompilerKind::ClangCl),
            CompilerName::Gcc => Some(CompilerKind::Gcc),
            CompilerName::AppleClang => Some(CompilerKind::AppleClang),
            CompilerName::Safec => None,
        }
    }

    /// The `[build.<compiler>]` whose flags it takes: Apple Clang takes
    /// `[build.clang]`'s, its flags being Clang's (`docs/en/specs/manifest.md`,
    /// "`[build.<compiler>]`"); there is no `[build.apple-clang]`.
    pub fn flags_table(self) -> CompilerName {
        match self {
            CompilerName::AppleClang => CompilerName::Clang,
            CompilerName::Msvc
            | CompilerName::Clang
            | CompilerName::ClangCl
            | CompilerName::Gcc
            | CompilerName::Safec => self,
        }
    }
}

/// The `<OS>` of `[platform.<OS>.build]` a build for each target reads:
/// the one place a target is mapped to the names `Cuno.toml` is read with
/// (which also include systems cuno cannot build for yet).
impl From<TargetOs> for Os {
    fn from(os: TargetOs) -> Os {
        match os {
            TargetOs::Windows => Os::Windows,
            TargetOs::Linux => Os::Linux,
            TargetOs::Macos => Os::Macos,
        }
    }
}

choices!(
    /// A profile; only the two built in exist so far.
    Profile {
        /// The default.
        Dev = "dev",
        /// `--release`.
        Release = "release",
    }
);
choices!(
    /// `[fmt] style`.
    FmtStyle {
        /// cuno's own, the default.
        Cuno = "cuno",
        /// The LLVM project's.
        Llvm = "llvm",
        /// Google's.
        Google = "google",
        /// Microsoft's.
        Microsoft = "microsoft",
        /// Mozilla's.
        Mozilla = "mozilla",
        /// WebKit's.
        Webkit = "webkit",
        /// Chromium's.
        Chromium = "chromium",
        /// GNU's.
        Gnu = "gnu",
    }
);
choices!(
    /// `[lint] preset`.
    LintPreset {
        /// No checks but those written in `warn` / `deny`.
        None = "none",
        /// Few false positives; the default.
        Recommended = "recommended",
        /// Stricter.
        Strict = "strict",
    }
);
choices!(
    /// `[lib] kind` (`docs/en/specs/manifest.md`, "`[lib]`").
    LibKind {
        /// A static library, linked into what uses it.
        Static = "static",
        /// A shared library: a DLL and its import library.
        Shared = "shared",
        /// Headers alone, with nothing compiled.
        HeaderOnly = "header-only",
    }
);
/// The public-header directory of a `[lib]` that does not name one.
pub const PUBLIC_HEADERS: &str = "include";
choices!(
    /// `[test] framework`.
    Framework {
        /// cuno's own.
        Cuno = "cuno",
    }
);

impl Default for Test {
    fn default() -> Test {
        Test {
            framework: Framework::Cuno,
        }
    }
}

// ---- the file as written ----

#[derive(Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
#[serde(expecting = "a table")]
struct RawManifest {
    package: Option<RawPackage>,
    toolchain: Option<RawToolchain>,
    build: Option<RawBuild>,
    platform: Option<BTreeMap<String, RawPlatform>>,
    profile: Option<BTreeMap<String, RawProfile>>,
    bin: Option<Vec<RawBin>>,
    lib: Option<RawLib>,
    dependencies: Option<BTreeMap<String, toml::Value>>,
    test: Option<RawTest>,
    fmt: Option<RawFmt>,
    lint: Option<RawLint>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
#[serde(expecting = "a table")]
struct RawFmt {
    style: Option<String>,
    indent_width: Option<u32>,
    column_limit: Option<u32>,
    use_tabs: Option<bool>,
    exclude: Option<Vec<String>>,
    clang_format: Option<toml::Table>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
#[serde(expecting = "a table")]
struct RawLint {
    preset: Option<String>,
    allow: Option<Vec<String>>,
    warn: Option<Vec<String>>,
    deny: Option<Vec<String>>,
    exclude: Option<Vec<String>>,
    check_options: Option<BTreeMap<String, toml::Table>>,
}

#[derive(Deserialize, Default)]
#[serde(expecting = "a table")]
struct RawPackage {
    name: Option<String>,
    version: Option<String>,
    #[serde(rename = "c-std")]
    c_std: Option<String>,
    #[serde(rename = "cxx-std")]
    cxx_std: Option<String>,
    description: Option<String>,
    license: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(expecting = "a table")]
struct RawToolchain {
    compiler: Option<String>,
    version: Option<BTreeMap<String, String>>,
}

/// One struct for every build table: the keys only `[build]` takes are
/// warned about where they appear elsewhere.
#[derive(Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
#[serde(expecting = "a table")]
struct RawBuild {
    warnings: Option<String>,
    warnings_as_errors: Option<bool>,
    defines: Option<Vec<String>>,
    include_dirs: Option<Vec<PathBuf>>,
    links: Option<Vec<String>>,
    lib_dirs: Option<Vec<PathBuf>>,
    link_flags: Option<Vec<String>>,
    runtime: Option<String>,
    exceptions: Option<bool>,
    rtti: Option<bool>,
    precompiled_header: Option<toml::Value>,
    unity: Option<toml::Value>,
    target_dir: Option<PathBuf>,
    rule: Option<Vec<RawRule>>,
    msvc: Option<RawFlags>,
    clang: Option<RawFlags>,
    #[serde(rename = "clang-cl")]
    clang_cl: Option<RawFlags>,
    gcc: Option<RawFlags>,
    safec: Option<RawFlags>,
}

#[derive(Deserialize, Default)]
#[serde(expecting = "a table")]
struct RawFlags {
    flags: Option<Vec<String>>,
}

/// One `[[build.rule]]` as written.
#[derive(Deserialize, Default)]
#[serde(expecting = "a table")]
struct RawRule {
    inputs: Option<Vec<String>>,
    command: Option<Vec<String>>,
    outputs: Option<Vec<String>>,
}

#[derive(Deserialize, Default)]
#[serde(expecting = "a table")]
struct RawPlatform {
    build: Option<RawBuild>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
#[serde(expecting = "a table")]
struct RawProfile {
    opt_level: Option<toml::Value>,
    debug_info: Option<bool>,
    debug_assertions: Option<bool>,
    lto: Option<bool>,
    inherits: Option<toml::Value>,
    build: Option<RawBuild>,
}

#[derive(Deserialize, Default)]
#[serde(expecting = "a table")]
struct RawBin {
    name: Option<String>,
    path: Option<PathBuf>,
    subsystem: Option<String>,
}

/// A dependency written as a table. Read from the value by hand, after its
/// keys are checked, so a mistyped key is reported rather than dropped.
#[derive(Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
struct RawDependencyTable {
    git: Option<String>,
    tag: Option<String>,
    rev: Option<String>,
    branch: Option<String>,
    url: Option<String>,
    path: Option<PathBuf>,
    version: Option<String>,
    link: Option<toml::Value>,
    features: Option<toml::Value>,
    system: Option<toml::Value>,
    default_features: Option<toml::Value>,
    optional: Option<toml::Value>,
    package: Option<toml::Value>,
    allow_build: Option<bool>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
#[serde(expecting = "a table")]
struct RawLib {
    kind: Option<String>,
    public_headers: Option<Vec<PathBuf>>,
    // Read only to be refused as not yet available.
    sources: Option<toml::Value>,
}

#[derive(Deserialize, Default)]
#[serde(expecting = "a table")]
struct RawTest {
    framework: Option<String>,
}

// ---- reading ----

/// Reads the project's `Cuno.toml`. `cwd` decides how the file is shown in
/// messages.
pub fn load_manifest(project: &Project, cwd: &Path) -> Result<Loaded<Manifest>, ConfigError> {
    let path = project.manifest();
    let text = std::fs::read_to_string(&path).map_err(|e| ConfigError {
        message: format!("cannot read {}: {e}", path.display()),
        location: None,
        help: None,
        quoted: Vec::new(),
    })?;
    parse_manifest(&text, &shown_path(&path, cwd), &project.root)
}

/// Reads `text` as `Cuno.toml`; `file` is how messages name it, and relative
/// paths resolve against `root`.
pub fn parse_manifest(
    text: &str,
    file: &Path,
    root: &Path,
) -> Result<Loaded<Manifest>, ConfigError> {
    let doc = Doc::parse(text, file)?;
    let (raw, unknown): (RawManifest, _) = doc.deserialize()?;
    let mut check = Check {
        doc: &doc,
        root,
        unknown,
        warnings: Vec::new(),
    };
    let manifest = check.manifest(raw)?;
    let mut warnings = check.warnings;
    warnings.extend(check.unknown.iter().map(|path| doc.unknown(path)));
    warnings.sort_by_key(|w| w.location.as_ref().map(|l| (l.line, l.column)));
    Ok(Loaded {
        value: manifest,
        warnings,
    })
}

struct Check<'a> {
    doc: &'a Doc<'a>,
    root: &'a Path,
    /// The dotted paths of keys nothing read; turned into warnings at the end.
    unknown: Vec<String>,
    warnings: Vec<ConfigWarning>,
}

/// A dependency key whose value is handed to git or curl, and so is
/// checked wherever it was written: in `Cuno.toml`, or as an option of
/// `cuno add` (`docs/en/specs/dependencies.md`, "Writing
/// `[dependencies]`").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DependencyKey {
    /// `git`: the repository.
    Git,
    /// `tag`.
    Tag,
    /// `rev`.
    Rev,
    /// `branch`.
    Branch,
    /// `url`: the archive.
    Url,
}

impl DependencyKey {
    /// The key as `Cuno.toml` writes it.
    pub fn as_str(self) -> &'static str {
        match self {
            DependencyKey::Git => "git",
            DependencyKey::Tag => "tag",
            DependencyKey::Rev => "rev",
            DependencyKey::Branch => "branch",
            DependencyKey::Url => "url",
        }
    }
}

/// Why a value for a [`DependencyKey`] is refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DependencyRefusal {
    /// Empty, or only white space.
    Empty,
    /// What is said of it after "which": what the tool that would take it
    /// cannot take, such as "git cannot take as a reference name", or the
    /// form cuno allows, such as "is not an https:// or file:// URL".
    Because(&'static str),
    /// A URL holding credentials, which is never shown
    /// (`docs/en/specs/dependencies.md`, "Writing `[dependencies]`").
    Credentials,
}

impl DependencyRefusal {
    /// What is said of `value` after the place it was written: `is empty`,
    /// or `is "<value>", which <reason>`.
    pub fn said_of(self, value: &str) -> String {
        match self {
            DependencyRefusal::Empty => "is empty".to_owned(),
            DependencyRefusal::Because(why) => format!("is \"{value}\", which {why}"),
            DependencyRefusal::Credentials => {
                "holds credentials, which cuno would show in its output and record in Cuno.lock"
                    .to_owned()
            }
        }
    }

    /// The help line for a refusal of a value written for `key`, where
    /// there is one.
    pub fn help(self, key: DependencyKey) -> Option<&'static str> {
        match (self, key) {
            (DependencyRefusal::Credentials, DependencyKey::Url) => {
                Some("download the archive and name it with file://, or use a git dependency")
            }
            (DependencyRefusal::Credentials, _) => {
                Some("let git supply them with a credential helper, or use an ssh:// URL and a key")
            }
            (DependencyRefusal::Empty | DependencyRefusal::Because(_), _) => None,
        }
    }
}

/// Whether `value` names credentials where git or curl would send them:
/// past an optional scheme (`https:`), any `/` or `\` and up to the first
/// `/`, `?` or `#`, an `@`; but for a user name alone (no `:`, `%3A` or
/// `@`) where ssh takes one, after a scheme holding `ssh` or in the
/// `<user>@<host>:<path>` form, which has no place for a password
/// (`docs/en/specs/dependencies.md`, "Writing `[dependencies]`").
fn holds_credentials(value: &str) -> bool {
    // A scheme: a letter, then letters, digits, `+`, `-` or `.`.
    let (scheme, rest) = match value.split_once(':') {
        Some((scheme, rest))
            if scheme.starts_with(|c: char| c.is_ascii_alphabetic())
                && scheme
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.')) =>
        {
            (Some(scheme), rest)
        }
        _ => (None, value),
    };
    // `https:///u:p@h` sends `u:p` to `h`, as `https://u:p@h` does.
    let rest = rest.trim_start_matches(['/', '\\']);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let Some((user, _)) = authority.rsplit_once('@') else {
        return false;
    };
    let ssh = scheme.is_none_or(|s| s.to_ascii_lowercase().contains("ssh"));
    let bare = !user.is_empty()
        && !user.contains([':', '@'])
        && !user.to_ascii_lowercase().contains("%3a");
    !(ssh && bare)
}

/// Why `value`, written for `key`, is refused, or `None`; checked in this
/// order, the first that applies answering:
/// - empty;
/// - for `git` and `url`, credentials, before anything whose message
///   would show the value;
/// - a leading `-`, which git would read as an option; and for a reference
///   name (`tag`, `rev`, `branch`), `..`, white space or a character git
///   reads as a pattern or a mapping (`:` `*` `?` `[` `\` `^` `~`). A
///   repository may hold a `:` (`git@host:repo.git`);
/// - for `url`, anything but `https://` or `file://`, since `http://` could
///   be changed on the way.
///
/// A fetched package's own dependencies are written by somebody else, so
/// none of these reaches git or curl.
pub fn dependency_value_refusal(key: DependencyKey, value: &str) -> Option<DependencyRefusal> {
    if value.trim().is_empty() {
        return Some(DependencyRefusal::Empty);
    }
    if matches!(key, DependencyKey::Git | DependencyKey::Url) && holds_credentials(value) {
        return Some(DependencyRefusal::Credentials);
    }
    let (reference, tool) = match key {
        DependencyKey::Git => (false, "git cannot take as a repository"),
        DependencyKey::Url => (false, "curl cannot take as a URL"),
        DependencyKey::Tag | DependencyKey::Rev | DependencyKey::Branch => {
            (true, "git cannot take as a reference name")
        }
    };
    let unusable = value.starts_with('-')
        || (reference
            && (value.contains("..")
                || value.chars().any(|c| {
                    c.is_whitespace() || matches!(c, ':' | '*' | '?' | '[' | '\\' | '^' | '~')
                })));
    if unusable {
        return Some(DependencyRefusal::Because(tool));
    }
    if key == DependencyKey::Url && !(value.starts_with("https://") || value.starts_with("file://"))
    {
        return Some(DependencyRefusal::Because(
            "is not an https:// or file:// URL",
        ));
    }
    None
}

/// `text`, a dependency's `version`, as a requirement, or why it is not
/// one: written in `Cuno.toml` or given to `cuno add --version`
/// (`docs/en/specs/dependencies.md`, "Versions").
pub fn version_requirement(text: &str) -> Result<semver::VersionReq, String> {
    semver::VersionReq::parse(text).map_err(|e| e.to_string())
}

impl Check<'_> {
    /// `allow` / `warn` / `deny`: clang-tidy check names, a `*` allowed.
    /// Anything else (a `,`, a quote, a space) is an error at its place: it
    /// would break the `.clang-tidy` written from it
    /// (`docs/en/specs/dev-tools.md`, "allow / warn / deny").
    fn check_names(
        &self,
        path: &str,
        written: Option<Vec<String>>,
    ) -> Result<Vec<String>, ConfigError> {
        let names = written.unwrap_or_default();
        for (i, name) in names.iter().enumerate() {
            // A leading `-` would turn a name into its negation.
            let ok = name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '*')
                && name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '*'));
            if !ok {
                return Err(self.error(
                    &format!("{path}.{i}"),
                    format!(
                        "`{name}` in `{path}` in {} is not a clang-tidy check name",
                        self.doc.file.display()
                    ),
                ));
            }
        }
        Ok(names)
    }

    /// `check-options`: a check name as `allow` takes one but with no `*`,
    /// an option name of letters and digits, and a string with no control
    /// character, an integer or a boolean, each turned into the text
    /// clang-tidy reads. Anything else is an error at its place: it would
    /// break the `.clang-tidy` written from it (`docs/en/specs/dev-tools.md`,
    /// "check-options").
    fn check_options(
        &self,
        written: Option<BTreeMap<String, toml::Table>>,
    ) -> Result<BTreeMap<String, BTreeMap<String, String>>, ConfigError> {
        let mut checks = BTreeMap::new();
        for (check, options) in written.unwrap_or_default() {
            let at = format!("lint.check-options.{}", quoted_key(&check));
            // A leading `-` would read as a negation, and an option is
            // one check's, so no `*`.
            let name = check.starts_with(|c: char| c.is_ascii_alphabetic())
                && check
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
            if !name {
                return Err(self.error(
                    &at,
                    format!(
                        "`{at}` in {} is not a clang-tidy check name",
                        self.doc.file.display()
                    ),
                ));
            }
            let mut texts = BTreeMap::new();
            for (option, value) in options {
                let at = format!("{at}.{}", quoted_key(&option));
                let why = if !(option.starts_with(|c: char| c.is_ascii_alphabetic())
                    && option.chars().all(|c| c.is_ascii_alphanumeric()))
                {
                    Some("is not a clang-tidy option name")
                } else {
                    match &value {
                        // LLVM's YAML reader refuses a control character and
                        // these three, so the whole file would be unread.
                        toml::Value::String(s)
                            if s.chars().any(|c| {
                                c.is_control() || matches!(c, '\u{FEFF}' | '\u{FFFE}' | '\u{FFFF}')
                            }) =>
                        {
                            Some(
                                "holds a character clang-tidy cannot read in its configuration, such as a line break",
                            )
                        }
                        toml::Value::String(s) => {
                            texts.insert(option, s.clone());
                            None
                        }
                        toml::Value::Integer(n) => {
                            texts.insert(option, n.to_string());
                            None
                        }
                        toml::Value::Boolean(b) => {
                            texts.insert(option, b.to_string());
                            None
                        }
                        // `[lint.check-options.a.b]` is the check `a`
                        // with a table `b`.
                        toml::Value::Table(_) => Some(
                            "is a table, not a value: a check name holding a `.` is quoted, as in `[lint.check-options.\"clang-analyzer-core.NullDereference\"]`",
                        ),
                        _ => Some("is not a string, an integer or a boolean"),
                    }
                };
                if let Some(why) = why {
                    return Err(
                        self.error(&at, format!("`{at}` in {} {why}", self.doc.file.display()))
                    );
                }
            }
            checks.insert(check, texts);
        }
        Ok(checks)
    }

    /// `exclude`'s patterns, a malformed one an error at its place.
    fn globs(&self, path: &str, written: Option<Vec<String>>) -> Result<Vec<Glob>, ConfigError> {
        written
            .unwrap_or_default()
            .iter()
            .enumerate()
            .map(|(i, pattern)| {
                Glob::parse(pattern).map_err(|why| {
                    self.error(
                        &format!("{path}.{i}"),
                        format!(
                            "`{pattern}` in `{path}` in {} is not a pattern: {why}",
                            self.doc.file.display()
                        ),
                    )
                })
            })
            .collect()
    }

    fn error(&self, path: &str, message: String) -> ConfigError {
        self.doc.error(path, message, None)
    }

    fn not_yet(&self, path: &str, what: &str) -> ConfigError {
        self.doc.error(
            path,
            format!("{what} is not available yet ({})", self.doc.file.display()),
            Some(format!("remove `{path}`; it comes in a later release")),
        )
    }

    fn ignored(&mut self, path: &str, why: &str) {
        let message = format!("`{path}` in {} is ignored: {why}", self.doc.file.display());
        self.warnings.push(self.doc.warning(path, message));
    }

    fn choice<T: Copy>(
        &self,
        path: &str,
        value: Option<String>,
        parse: fn(&str) -> Option<T>,
        all: &[(T, &str)],
    ) -> Result<Option<T>, ConfigError> {
        let Some(text) = value else { return Ok(None) };
        parse(&text).map(Some).ok_or_else(|| {
            let allowed: Vec<&str> = all.iter().map(|(_, t)| *t).collect();
            self.error(
                path,
                format!(
                    "`{path}` is \"{text}\" in {}, which is not one of {}",
                    self.doc.file.display(),
                    allowed.join(", ")
                ),
            )
        })
    }

    fn paths(
        &self,
        path: &str,
        values: Option<Vec<PathBuf>>,
    ) -> Result<Option<Vec<PathBuf>>, ConfigError> {
        values
            .map(|values| values.iter().map(|v| self.path(path, v)).collect())
            .transpose()
    }

    fn path(&self, path: &str, value: &Path) -> Result<PathBuf, ConfigError> {
        resolve_path(value, self.root).map_err(|e| ConfigError {
            location: Some(self.doc.locate(path)),
            ..e
        })
    }

    fn manifest(&mut self, raw: RawManifest) -> Result<Manifest, ConfigError> {
        let package = self.package(raw.package)?;
        let mut dependencies = BTreeMap::new();
        for (name, dependency) in raw.dependencies.unwrap_or_default() {
            let parsed = self.dependency(&name, dependency)?;
            dependencies.insert(name, parsed);
        }
        let toolchain = raw.toolchain.unwrap_or_default();
        let constraints = self.constraints(toolchain.version)?;

        let mut build = raw.build.unwrap_or_default();
        let target_dir = build
            .target_dir
            .take()
            .map(|dir| {
                Ok::<_, ConfigError>(LocatedDir {
                    path: self.path("build.target-dir", &dir)?,
                    written: dir,
                    location: self.doc.locate("build.target-dir"),
                })
            })
            .transpose()?;
        let mut compiler_flags = BTreeMap::new();
        for (name, flags) in [
            (CompilerName::Msvc, build.msvc.take()),
            (CompilerName::Clang, build.clang.take()),
            (CompilerName::ClangCl, build.clang_cl.take()),
            (CompilerName::Gcc, build.gcc.take()),
            (CompilerName::Safec, build.safec.take()),
        ] {
            if let Some(flags) = flags.and_then(|f| f.flags) {
                compiler_flags.insert(name, flags);
            }
        }
        let build = self.build_table("build", build)?;

        let mut platform = BTreeMap::new();
        for (os, table) in raw.platform.unwrap_or_default() {
            let prefix = format!("platform.{}", key(&os));
            let Some(parsed) = Os::parse(&os) else {
                // One warning for the table, not one more for each key in it.
                let inside = format!("{prefix}.");
                self.unknown.retain(|path| !path.starts_with(&inside));
                self.unknown.push(prefix);
                continue;
            };
            if let Some(table) = table.build {
                platform.insert(
                    parsed,
                    self.nested_build(&format!("{prefix}.build"), table)?,
                );
            }
        }

        let mut profiles = BTreeMap::new();
        let mut profile_build = BTreeMap::new();
        for (name, table) in raw.profile.unwrap_or_default() {
            let prefix = format!("profile.{}", key(&name));
            let Some(profile) = Profile::parse(&name) else {
                return Err(self.not_yet(&prefix, "a profile other than `dev` and `release`"));
            };
            if table.inherits.is_some() {
                return Err(self.not_yet(&format!("{prefix}.inherits"), "`inherits`"));
            }
            let opt_level = self.opt_level(&format!("{prefix}.opt-level"), table.opt_level)?;
            profiles.insert(
                profile,
                ProfileTable {
                    opt_level,
                    debug_info: table.debug_info,
                    debug_assertions: table.debug_assertions,
                    lto: table.lto,
                },
            );
            if let Some(build) = table.build {
                profile_build.insert(
                    profile,
                    self.nested_build(&format!("{prefix}.build"), build)?,
                );
            }
        }

        let bins = raw
            .bin
            .map(|bins| {
                bins.into_iter()
                    .enumerate()
                    .map(|(i, bin)| self.bin(i, bin, &package))
                    .collect::<Result<Vec<_>, _>>()
            })
            .transpose()?;

        let lib = raw.lib.map(|lib| self.lib(lib)).transpose()?;
        // cuno defines a library's macro itself; a second definition gives
        // each compiler a different result (`docs/en/specs/project-layout.md`,
        // "Libraries").
        if lib.is_some() {
            let api = package.api_macro();
            let tables = std::iter::once(("build".to_owned(), &build))
                .chain(
                    platform
                        .iter()
                        .map(|(os, t)| (format!("platform.{}.build", os.as_str()), t)),
                )
                .chain(
                    profile_build
                        .iter()
                        .map(|(p, t)| (format!("profile.{}.build", p.as_str()), t)),
                );
            for (table, build) in tables {
                let defined = build
                    .defines
                    .iter()
                    .flatten()
                    .any(|d| d.split_once('=').map_or(d.as_str(), |(name, _)| name) == api);
                if defined {
                    let path = format!("{table}.defines");
                    return Err(self.doc.error(
                        &path,
                        format!(
                            "`{path}` in {} defines {api}, which cuno defines for `[lib]`",
                            self.doc.file.display()
                        ),
                        Some(format!("remove {api} from `{path}`")),
                    ));
                }
            }
        }

        let test = match raw.test.and_then(|t| t.framework) {
            None => Test::default(),
            Some(name) if ["gtest", "catch2", "doctest"].contains(&name.as_str()) => {
                return Err(self.not_yet("test.framework", &format!("the test framework `{name}`")));
            }
            Some(name) => Test {
                framework: self
                    .choice(
                        "test.framework",
                        Some(name),
                        Framework::parse,
                        Framework::ALL,
                    )?
                    .unwrap_or(Framework::Cuno),
            },
        };

        let raw_fmt = raw.fmt.unwrap_or_default();
        for (key, value) in [
            ("indent-width", raw_fmt.indent_width),
            ("column-limit", raw_fmt.column_limit),
        ] {
            if value == Some(0) {
                let path = format!("fmt.{key}");
                return Err(self.error(
                    &path,
                    format!(
                        "`{path}` is 0 in {}, which is not a width",
                        self.doc.file.display()
                    ),
                ));
            }
        }
        let clang_format = raw_fmt.clang_format.unwrap_or_default();
        if let Some((path, why)) = unreadable_by_clang_format("fmt.clang-format", &clang_format) {
            return Err(self.error(
                &path,
                format!("`{path}` in {} {why}", self.doc.file.display()),
            ));
        }
        let fmt = Fmt {
            style: self
                .choice("fmt.style", raw_fmt.style, FmtStyle::parse, FmtStyle::ALL)?
                .unwrap_or(FmtStyle::Cuno),
            indent_width: raw_fmt.indent_width,
            column_limit: raw_fmt.column_limit,
            use_tabs: raw_fmt.use_tabs,
            exclude: self.globs("fmt.exclude", raw_fmt.exclude)?,
            clang_format,
        };
        let raw_lint = raw.lint.unwrap_or_default();
        let lint = Lint {
            preset: self
                .choice(
                    "lint.preset",
                    raw_lint.preset,
                    LintPreset::parse,
                    LintPreset::ALL,
                )?
                .unwrap_or(LintPreset::Recommended),
            allow: self.check_names("lint.allow", raw_lint.allow)?,
            warn: self.check_names("lint.warn", raw_lint.warn)?,
            deny: self.check_names("lint.deny", raw_lint.deny)?,
            exclude: self.globs("lint.exclude", raw_lint.exclude)?,
            check_options: self.check_options(raw_lint.check_options)?,
        };

        Ok(Manifest {
            package,
            compiler: toolchain.compiler,
            constraints,
            target_dir,
            build,
            compiler_flags,
            platform,
            profile_build,
            profiles,
            bins,
            dependencies,
            lib,
            test,
            fmt,
            lint,
        })
    }

    /// One entry of `[dependencies]` (`docs/en/specs/dependencies.md`,
    /// "Writing `[dependencies]`"): exactly one source, at most one of
    /// `tag`/`rev`/`branch` and only with `git`; stage-2 keys, a version
    /// alone, and the sources of later steps refused as not yet available.
    /// The stage-2 keys are read as any value, so each is refused by name
    /// whatever is written; they and `KNOWN` list the same keys.
    fn dependency(&mut self, name: &str, raw: toml::Value) -> Result<Dependency, ConfigError> {
        let prefix = format!("dependencies.{}", key(name));
        let table = match raw {
            // `name = "1.0"` is `name = { version = "1.0" }`.
            toml::Value::String(text) => RawDependencyTable {
                version: Some(text),
                ..RawDependencyTable::default()
            },
            toml::Value::Table(table) => {
                // A key cuno does not know is reported as everywhere else,
                // since a mistyped `tag` would otherwise pick the default
                // branch without a word.
                const KNOWN: &[&str] = &[
                    "git",
                    "tag",
                    "rev",
                    "branch",
                    "url",
                    "path",
                    "version",
                    "link",
                    "features",
                    "system",
                    "default-features",
                    "optional",
                    "package",
                    "allow-build",
                ];
                for field in table.keys().filter(|k| !KNOWN.contains(&k.as_str())) {
                    self.unknown.push(format!("{prefix}.{}", key(field)));
                }
                // Read from a `toml::Value`, a date deserializes as the text
                // it prints, so a key that takes text is checked first.
                const TEXT: &[&str] = &["git", "tag", "rev", "branch", "url", "path", "version"];
                if let Some((k, date)) = table.iter().find_map(|(k, v)| match v {
                    toml::Value::Datetime(date) if TEXT.contains(&k.as_str()) => Some((k, date)),
                    _ => None,
                }) {
                    let path = format!("{prefix}.{}", key(k));
                    return Err(self.error(
                        &path,
                        format!(
                            "`{path}` in {}: invalid type: date `{date}`, expected a string",
                            self.doc.file.display()
                        ),
                    ));
                }
                RawDependencyTable::deserialize(toml::Value::Table(table.clone())).map_err(|e| {
                    // The key whose value is of the wrong type, found by
                    // reading each alone: the error itself names it only on
                    // lines of its own, which a message cannot hold
                    // (`docs/en/specs/commands.md`, "Output").
                    let wrong = table.iter().find(|&(k, v)| {
                        let alone = toml::Table::from_iter([(k.clone(), v.clone())]);
                        RawDependencyTable::deserialize(toml::Value::Table(alone)).is_err()
                    });
                    let path = match wrong {
                        Some((k, _)) => format!("{prefix}.{}", key(k)),
                        None => prefix.clone(),
                    };
                    self.error(
                        &path,
                        format!("`{path}` in {}: {}", self.doc.file.display(), e.message()),
                    )
                })?
            }
            _ => {
                return Err(self.error(
                    &prefix,
                    format!(
                        "`{prefix}` in {} is neither a table nor a version",
                        self.doc.file.display()
                    ),
                ));
            }
        };
        for field in NOT_YET_DEPENDENCY_KEYS {
            // A key listed with no field here panics on the first dependency
            // read, which every manifest test with one does.
            let value = match field {
                "link" => &table.link,
                "default-features" => &table.default_features,
                "optional" => &table.optional,
                "package" => &table.package,
                _ => unreachable!("every key in NOT_YET_DEPENDENCY_KEYS is read here"),
            };
            if value.is_some() {
                let path = format!("{prefix}.{field}");
                return Err(self.not_yet(&path, &format!("`{field}` in a dependency")));
            }
        }
        let sources = [
            table.git.is_some(),
            table.url.is_some(),
            table.path.is_some(),
        ];
        match sources.iter().filter(|&&s| s).count() {
            // A version alone names a recipe of the index.
            0 if table.version.is_some() => {}
            0 => {
                return Err(self.doc.error(
                    &prefix,
                    format!("`{prefix}` in {} names no source", self.doc.file.display()),
                    Some("write one of `git`, `url` and `path`".to_owned()),
                ));
            }
            1 => {}
            _ => {
                return Err(self.doc.error(
                    &prefix,
                    format!(
                        "`{prefix}` in {} names more than one source",
                        self.doc.file.display()
                    ),
                    Some("write only one of `git`, `url` and `path`".to_owned()),
                ));
            }
        }
        let picks = [&table.tag, &table.rev, &table.branch]
            .iter()
            .filter(|p| p.is_some())
            .count();
        if picks > 1 || (picks == 1 && table.git.is_none()) {
            return Err(self.doc.error(
                &prefix,
                format!(
                    "`{prefix}` in {} gives `tag`, `rev` or `branch` {}",
                    self.doc.file.display(),
                    if picks > 1 {
                        "more than once"
                    } else {
                        "without `git`"
                    }
                ),
                Some("write at most one of `tag`, `rev` and `branch`, with `git`".to_owned()),
            ));
        }
        let version = table
            .version
            .map(|text| {
                version_requirement(&text).map_err(|e| {
                    self.error(
                        &format!("{prefix}.version"),
                        format!(
                            "`{prefix}.version` \"{text}\" in {} is not a version requirement: {e}",
                            self.doc.file.display()
                        ),
                    )
                })
            })
            .transpose()?;
        for (key, value) in [
            (DependencyKey::Git, &table.git),
            (DependencyKey::Tag, &table.tag),
            (DependencyKey::Rev, &table.rev),
            (DependencyKey::Branch, &table.branch),
            (DependencyKey::Url, &table.url),
        ] {
            let Some(value) = value else { continue };
            if let Some(refusal) = dependency_value_refusal(key, value) {
                let path = format!("{prefix}.{}", key.as_str());
                return Err(self.doc.error(
                    &path,
                    format!(
                        "`{path}` in {} {}",
                        self.doc.file.display(),
                        refusal.said_of(value)
                    ),
                    refusal.help(key).map(str::to_owned),
                ));
            }
        }
        // Exactly one source is written, as counted above.
        let source = if let Some(path) = &table.path {
            // Normalized, so `../dep` is shown and compiled with as the
            // directory it names.
            let path = self.path(&format!("{prefix}.path"), path)?;
            DependencySource::Path(cuno_core::paths::lexical(&path))
        } else if let Some(url) = table.git {
            // At most one of these, as checked above.
            let reference = match (table.tag, table.rev, table.branch) {
                (Some(tag), _, _) => GitReference::Tag(tag),
                (_, Some(rev), _) => GitReference::Rev(rev),
                (_, _, Some(branch)) => GitReference::Branch(branch),
                (None, None, None) => GitReference::DefaultBranch,
            };
            DependencySource::Git { url, reference }
        } else if let Some(url) = table.url {
            // Its form was checked with the other values, by
            // `dependency_value_refusal` above.
            DependencySource::Url { url }
        } else {
            // No source, so a version, as checked above.
            DependencySource::Index
        };
        let features = match table.features {
            None => Vec::new(),
            Some(value) => {
                let path = format!("{prefix}.features");
                let names = value.as_array().and_then(|items| {
                    items
                        .iter()
                        .map(|item| item.as_str().map(str::to_owned))
                        .collect::<Option<Vec<_>>>()
                });
                let Some(names) = names else {
                    return Err(self.error(
                        &path,
                        format!(
                            "`{path}` in {} is not a list of feature names",
                            self.doc.file.display()
                        ),
                    ));
                };
                if source != DependencySource::Index {
                    return Err(self.doc.error(
                        &path,
                        format!(
                            "`{path}` in {} is for a library from the recipe index",
                            self.doc.file.display()
                        ),
                        Some("remove `features`".to_owned()),
                    ));
                }
                names
            }
        };
        let system = match table.system {
            None => false,
            Some(value) => {
                let path = format!("{prefix}.system");
                let Some(system) = value.as_bool() else {
                    return Err(self.error(
                        &path,
                        format!(
                            "`{path}` in {} is neither true nor false",
                            self.doc.file.display()
                        ),
                    ));
                };
                if system && !features.is_empty() {
                    return Err(self.doc.error(
                        &format!("{prefix}.features"),
                        format!(
                            "`{prefix}.features` in {} cannot be turned on in an installed library",
                            self.doc.file.display()
                        ),
                        Some(
                            "remove `features`, or `system = true` to build it from its recipe"
                                .to_owned(),
                        ),
                    ));
                }
                if system && source != DependencySource::Index {
                    return Err(self.doc.error(
                        &path,
                        format!(
                            "`{path}` in {} is for a library from the recipe index",
                            self.doc.file.display()
                        ),
                        Some("remove `system`".to_owned()),
                    ));
                }
                system
            }
        };
        Ok(Dependency {
            source,
            version,
            location: self.doc.locate(&prefix),
            allow_build: table.allow_build.unwrap_or(false),
            features,
            system,
        })
    }

    fn lib(&mut self, raw: RawLib) -> Result<Lib, ConfigError> {
        if raw.sources.is_some() {
            return Err(self.not_yet("lib.sources", "`[lib] sources`"));
        }
        let kind = self
            .choice("lib.kind", raw.kind, LibKind::parse, LibKind::ALL)?
            .unwrap_or(LibKind::Static);
        let public_headers = match raw.public_headers {
            Some(dirs) => {
                // Under the root, as written: the root itself would make fmt
                // rewrite `vendor/`, and a directory outside it would not
                // reach a package that fetches this one
                // (`docs/en/specs/project-layout.md`, "Libraries").
                let root = cuno_core::paths::lexical(self.root);
                if let Some(dir) = dirs.iter().find(|dir| {
                    let path = cuno_core::paths::lexical(&self.root.join(dir));
                    dir.is_absolute() || dir.has_root() || path == root || !path.starts_with(&root)
                }) {
                    return Err(self.doc.error(
                        "lib.public-headers",
                        format!(
                            "`lib.public-headers` names \"{}\" in {}, which is not a directory under the package",
                            dir.display(),
                            self.doc.file.display()
                        ),
                        Some(
                            "name a directory under the package, relative to it, such as \"include\""
                                .to_owned(),
                        ),
                    ));
                }
                self.paths("lib.public-headers", Some(dirs))?
                    .unwrap_or_default()
            }
            None => vec![self.root.join(PUBLIC_HEADERS)],
        };
        Ok(Lib {
            kind,
            public_headers,
        })
    }

    fn package(&mut self, raw: Option<RawPackage>) -> Result<Package, ConfigError> {
        let Some(raw) = raw else {
            return Err(ConfigError {
                message: format!("{} has no `[package]` table", self.doc.file.display()),
                location: Some(self.doc.locate("package")),
                help: Some("add `[package]` with `name` and `version`".to_owned()),
                quoted: Vec::new(),
            });
        };
        let (lang, c_std, cxx_std) = self.standards(&raw)?;
        let missing = |key: &str| {
            self.doc.error(
                "package",
                format!("`package.{key}` is missing in {}", self.doc.file.display()),
                None,
            )
        };
        let name = raw.name.ok_or_else(|| missing("name"))?;
        if !valid_package_name(&name) {
            return Err(self.doc.error(
                "package.name",
                format!(
                    "`package.name` \"{name}\" in {} is not a valid package name",
                    self.doc.file.display()
                ),
                Some("use letters, digits, `-` and `_`, starting with a letter".to_owned()),
            ));
        }
        let version_text = raw.version.ok_or_else(|| missing("version"))?;
        let version = semver::Version::parse(&version_text).map_err(|e| {
            self.doc.error(
                "package.version",
                format!(
                    "`package.version` \"{version_text}\" in {} is not a version: {e}",
                    self.doc.file.display()
                ),
                Some("write a Semantic Versioning version, such as \"0.1.0\"".to_owned()),
            )
        })?;
        Ok(Package {
            name,
            version,
            lang,
            c_std,
            cxx_std,
            description: raw.description,
            license: raw.license,
        })
    }

    /// The package's language and each language's standard as written
    /// (`docs/en/specs/manifest.md`, "`[package]`"): from `c-std` and
    /// `cxx-std`.
    fn standards(
        &self,
        raw: &RawPackage,
    ) -> Result<(Lang, Option<Standard>, Option<Standard>), ConfigError> {
        let c_std = self.read_standard("c-std", &raw.c_std, Lang::C)?;
        let cxx_std = self.read_standard("cxx-std", &raw.cxx_std, Lang::Cxx)?;
        let lang = if c_std.is_some() && cxx_std.is_none() {
            Lang::C
        } else {
            Lang::Cxx
        };
        Ok((lang, c_std, cxx_std))
    }

    /// `key`, the standard of `lang`'s sources, as written: a standard of
    /// the other language is an error naming the key it belongs to.
    fn read_standard(
        &self,
        key: &str,
        value: &Option<String>,
        lang: Lang,
    ) -> Result<Option<Standard>, ConfigError> {
        let path = format!("package.{key}");
        let Some(standard) = self.choice(&path, value.clone(), Standard::parse, Standard::ALL)?
        else {
            return Ok(None);
        };
        if standard.lang() != lang {
            return Err(self.doc.error(
                &path,
                format!(
                    "`{key}` is the standard of {}, and \"{}\" is one of {}",
                    language_name(lang),
                    standard.as_str(),
                    language_name(standard.lang())
                ),
                Some(format!(
                    "write `{} = \"{}\"`",
                    standard_key(standard.lang()),
                    standard.as_str()
                )),
            ));
        }
        Ok(Some(standard))
    }

    fn constraints(
        &mut self,
        raw: Option<BTreeMap<String, String>>,
    ) -> Result<Constraints, ConfigError> {
        let mut constraints = Constraints::default();
        for (name, text) in raw.unwrap_or_default() {
            let path = format!("toolchain.version.{}", key(&name));
            let slot = match CompilerName::parse(&name).map(CompilerName::kind) {
                Some(Some(kind)) => constraints.slot(kind),
                // A compiler cuno cannot build with yet: harmless until it
                // is used (manifest.md).
                Some(None) => continue,
                None => {
                    self.unknown.push(path);
                    continue;
                }
            };
            *slot = Some(VersionReq::parse(&name, &text).map_err(|e| ConfigError {
                message: e.to_string(),
                location: Some(self.doc.locate(&path)),
                help: e.help(),
                quoted: Vec::new(),
            })?);
        }
        Ok(constraints)
    }

    /// A `[platform.<OS>.build]` or `[profile.<name>.build]`: what only
    /// `[build]` takes is warned about and ignored.
    fn nested_build(&mut self, prefix: &str, mut raw: RawBuild) -> Result<BuildTable, ConfigError> {
        let only_in_build = "it can be written only in `[build]`";
        if raw.target_dir.take().is_some() {
            self.ignored(&format!("{prefix}.target-dir"), only_in_build);
        }
        for (name, flags) in [
            ("msvc", raw.msvc.take()),
            ("clang", raw.clang.take()),
            ("clang-cl", raw.clang_cl.take()),
            ("gcc", raw.gcc.take()),
            ("safec", raw.safec.take()),
        ] {
            if flags.is_some() {
                self.ignored(&format!("{prefix}.{name}"), only_in_build);
            }
        }
        self.build_table(prefix, raw)
    }

    fn build_table(&mut self, prefix: &str, raw: RawBuild) -> Result<BuildTable, ConfigError> {
        // A library is named, never given as a path: GCC cannot link one,
        // and the build would not follow a change to it (manifest.md,
        // `links`).
        if let Some(lib) = raw
            .links
            .iter()
            .flatten()
            .find(|lib| lib.contains(['/', '\\']))
        {
            let path = format!("{prefix}.links");
            // A linker flag with a path in it (`-L/x`) is no path to a
            // library: it belongs in `link-flags`.
            let (what, help) = if lib.starts_with('-') {
                ("a flag", "put it in `link-flags`".to_owned())
            } else {
                let help = match library_name(lib) {
                    Some(name) => format!(
                        "put its directory in `lib-dirs` and write the name alone, \"{name}\""
                    ),
                    None => "put its directory in `lib-dirs` and write the library's name alone"
                        .to_owned(),
                };
                ("a path", help)
            };
            return Err(self.doc.error(
                &path,
                format!(
                    "`{path}` names \"{lib}\" in {}, which is {what}",
                    self.doc.file.display()
                ),
                Some(help),
            ));
        }
        // A library is named, not its file: given `libm.so`, cuno would look
        // for `liblibm.so.so`, and cl for `user32.lib.lib`. Read from the
        // link's own table, on every OS alike (manifest.md, `links`).
        if let Some((lib, name)) = (raw.links.iter().flatten())
            .find_map(|lib| cuno_toolchain::flags::library_name(lib).map(|name| (lib, name)))
        {
            let path = format!("{prefix}.links");
            return Err(self.doc.error(
                &path,
                format!(
                    "`{path}` names \"{lib}\" in {}, which is a library's file name",
                    self.doc.file.display()
                ),
                Some(format!(
                    "write the name alone, \"{name}\"; cuno adds what each compiler needs"
                )),
            ));
        }
        let not_supported = "it is not supported yet";
        // Left at its default, a key ignores nothing, so it is not warned
        // about (manifest.md, "Implemented in MVP").
        let at_default = |value: &Option<toml::Value>, default: &toml::Value| {
            value.as_ref().is_none_or(|v| v == default)
        };
        if !at_default(&raw.precompiled_header, &toml::Value::String(String::new())) {
            self.ignored(&format!("{prefix}.precompiled-header"), not_supported);
        }
        if !at_default(&raw.unity, &toml::Value::Boolean(false)) {
            self.ignored(&format!("{prefix}.unity"), not_supported);
        }
        Ok(BuildTable {
            warnings: self.choice(
                &format!("{prefix}.warnings"),
                raw.warnings,
                Warnings::parse,
                Warnings::ALL,
            )?,
            warnings_as_errors: raw.warnings_as_errors,
            defines: raw.defines,
            include_dirs: self.paths(&format!("{prefix}.include-dirs"), raw.include_dirs)?,
            links: raw.links,
            lib_dirs: self.paths(&format!("{prefix}.lib-dirs"), raw.lib_dirs)?,
            link_flags: raw.link_flags,
            runtime: self.choice(
                &format!("{prefix}.runtime"),
                raw.runtime,
                Runtime::parse,
                Runtime::ALL,
            )?,
            exceptions: raw.exceptions,
            rtti: raw.rtti,
            rules: self.rules(&format!("{prefix}.rule"), raw.rule)?,
        })
    }

    /// Each `[[build.rule]]` under `path`, checked as the spec lists:
    /// every key there and none empty, every pattern a pattern, every
    /// placeholder known and used where it can be (`build.md`, "Custom
    /// rules").
    fn rules(&self, path: &str, raw: Option<Vec<RawRule>>) -> Result<Vec<Rule>, ConfigError> {
        let file = self.doc.file.display();
        let mut rules = Vec::new();
        for (i, raw) in raw.unwrap_or_default().into_iter().enumerate() {
            let at = format!("{path}.{i}");
            let required = |key: &str, values: Option<Vec<String>>| match values {
                Some(values) if !values.is_empty() => Ok(values),
                Some(_) => Err(self.error(
                    &format!("{at}.{key}"),
                    format!("`{key}` of the rule in {file} is empty"),
                )),
                None => Err(self.error(&at, format!("the rule in {file} has no `{key}`"))),
            };
            let inputs = required("inputs", raw.inputs)?;
            let command = required("command", raw.command)?;
            let outputs = required("outputs", raw.outputs)?;
            let inputs = self.globs(&format!("{at}.inputs"), Some(inputs))?;
            let template = |key: &str, j: usize, written: &str| {
                Template::parse(written).map_err(|why| {
                    self.error(
                        &format!("{at}.{key}.{j}"),
                        format!(
                            "\"{written}\" in `{key}` of the rule in {file} cannot be read: {why}"
                        ),
                    )
                })
            };
            let command = command
                .iter()
                .enumerate()
                .map(|(j, arg)| template("command", j, arg))
                .collect::<Result<Vec<_>, _>>()?;
            // The program is found before any input is known, so it cannot
            // depend on one, and an empty one names nothing.
            let program = &command[0];
            if program.pieces.is_empty() || program.placeholders().next().is_some() {
                return Err(self.error(
                    &format!("{at}.command.0"),
                    format!(
                        "the rule's program \"{}\" in {file} is empty or holds a placeholder",
                        program.written
                    ),
                ));
            }
            let outputs = outputs
                .iter()
                .enumerate()
                .map(|(j, out)| {
                    let parsed = template("outputs", j, out)?;
                    match output_error(&parsed) {
                        Some(why) => Err(self.error(
                            &format!("{at}.outputs.{j}"),
                            format!(
                                "\"{out}\" in `outputs` of the rule in {file} is no output: {why}"
                            ),
                        )),
                        None => Ok(parsed),
                    }
                })
                .collect::<Result<Vec<_>, _>>()?;
            // `{out}` is one path: with several outputs it would be none of them.
            if outputs.len() > 1
                && let Some(j) = command
                    .iter()
                    .position(|arg| arg.placeholders().any(|p| p == Placeholder::Out))
            {
                return Err(self.doc.error(
                    &format!("{at}.command.{j}"),
                    format!(
                        "the rule in {file} uses `{{out}}` and has {} outputs",
                        outputs.len()
                    ),
                    Some("name each output's path from `{gendir}` instead".to_owned()),
                ));
            }
            rules.push(Rule {
                inputs,
                command,
                outputs,
                location: self.doc.locate(&at),
            });
        }
        Ok(rules)
    }

    fn opt_level(
        &self,
        path: &str,
        raw: Option<toml::Value>,
    ) -> Result<Option<OptLevel>, ConfigError> {
        let Some(value) = raw else { return Ok(None) };
        let level = match &value {
            toml::Value::Integer(0) => OptLevel::O0,
            toml::Value::Integer(1) => OptLevel::O1,
            toml::Value::Integer(2) => OptLevel::O2,
            toml::Value::Integer(3) => OptLevel::O3,
            toml::Value::String(s) if s == "s" => OptLevel::Size,
            other => {
                return Err(self.error(
                    path,
                    format!(
                        "`{path}` is {other} in {}, which is not one of 0, 1, 2, 3, \"s\"",
                        self.doc.file.display()
                    ),
                ));
            }
        };
        Ok(Some(level))
    }

    fn bin(&self, index: usize, raw: RawBin, package: &Package) -> Result<Bin, ConfigError> {
        let prefix = format!("bin.{index}");
        let default_path = package.lang.default_entry();
        let name = raw.name.unwrap_or_else(|| package.name.clone());
        // The name becomes a file in the output directory, so it is held to
        // the package name's rule: no separators, no `..`, no drive.
        if !valid_package_name(&name) {
            return Err(self.doc.error(
                &format!("{prefix}.name"),
                format!(
                    "`bin.name` \"{name}\" in {} is not a valid executable name",
                    self.doc.file.display()
                ),
                Some("use letters, digits, `-` and `_`, starting with a letter".to_owned()),
            ));
        }
        Ok(Bin {
            name,
            path: match raw.path {
                Some(path) => self.path(&format!("{prefix}.path"), &path)?,
                None => self.root.join(default_path),
            },
            subsystem: self
                .choice(
                    &format!("{prefix}.subsystem"),
                    raw.subsystem,
                    Subsystem::parse,
                    Subsystem::ALL,
                )?
                .unwrap_or(Subsystem::Console),
        })
    }
}

/// Whether `name` is a package name (`docs/en/specs/commands.md`, "`cuno
/// new <path>`"): ASCII letters, digits, `-` and `_`, starting with a
/// letter. `cuno new` and `Cuno.toml` are held to this one rule, so a
/// package `cuno new` makes is one `cuno build` reads.
pub fn valid_package_name(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_alphabetic())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

#[cfg(test)]
mod tests {
    use super::*;

    use cuno_core::ExitClass;

    /// The values a dependency's keys may not hold, with what is said of
    /// each, wherever it was written.
    ///
    /// Mutation: accept a leading `-`, `..` in a reference, an empty value
    /// or an `http://` URL, or change what is said of one; this test fails.
    #[test]
    fn a_dependency_value_is_refused_with_its_reason() {
        use DependencyKey::{Branch, Git, Tag, Url};
        let said = |key: DependencyKey, value: &str| {
            dependency_value_refusal(key, value).map(|r| r.said_of(value))
        };
        assert_eq!(said(Tag, "v1"), None);
        assert_eq!(said(Url, "https://h/x.zip"), None);
        assert_eq!(said(Url, "file:///D:/x.zip"), None);
        assert_eq!(said(Git, "https://h/r.git"), None);
        assert_eq!(said(Tag, " ").as_deref(), Some("is empty"));
        assert_eq!(
            said(Tag, "a..b").as_deref(),
            Some("is \"a..b\", which git cannot take as a reference name")
        );
        assert_eq!(
            said(Git, "-x").as_deref(),
            Some("is \"-x\", which git cannot take as a repository")
        );
        assert_eq!(
            said(Url, "-x").as_deref(),
            Some("is \"-x\", which curl cannot take as a URL")
        );
        assert_eq!(
            said(Url, "http://h/x.zip").as_deref(),
            Some("is \"http://h/x.zip\", which is not an https:// or file:// URL")
        );
        // A `:` is refused in a reference name, and allowed in a
        // repository written as `<user>@<host>:<path>`.
        assert!(said(Branch, "a:b").is_some());
        assert_eq!(said(Git, "git@host:r.git"), None);
    }

    /// A dependency's value of the wrong type is named by its key, at its
    /// line, in a message of one line (`docs/en/specs/commands.md`,
    /// "Output").
    ///
    /// Mutation: format the error's `Display`, which holds line breaks, or
    /// place it at the dependency rather than the key; this test fails.
    #[test]
    fn a_dependency_value_of_the_wrong_type_names_its_key() {
        let err = read(&with(
            "[dependencies.x]\ngit = \"https://h/x.git\"\ntag = 3\n",
        ))
        .unwrap_err();
        assert!(
            err.message.starts_with("`dependencies.x.tag` in ")
                && err
                    .message
                    .ends_with(": invalid type: integer `3`, expected a string"),
            "{}",
            err.message
        );
        assert!(!err.message.contains('\n'), "{:?}", err.message);
        assert_eq!(err.location.as_ref().map(|l| l.line), Some(6));
        // A name holding a `.` stays one part of the path, and is found.
        let err = read(&with(
            "[dependencies]\nok = { path = \"o\" }\n\"a.b\" = { path = 1 }\n",
        ))
        .unwrap_err();
        assert!(
            err.message.starts_with("`dependencies.\"a.b\".path` in "),
            "{}",
            err.message
        );
        assert_eq!(err.location.as_ref().map(|l| l.line), Some(6));
    }

    /// A version alone, as a string or as a table, names a recipe of the
    /// index, with that requirement (`docs/en/specs/dependencies.md`,
    /// "Stage 2: using existing libraries through recipes").
    ///
    /// Mutation: refuse either form, or read it as another source; this
    /// test fails.
    #[test]
    fn a_version_alone_names_a_recipe() {
        for rest in [
            "[dependencies]\nfmt = \"10\"\n",
            "[dependencies]\nfmt = { version = \"10\" }\n",
        ] {
            let m = read(&with(rest)).unwrap().value;
            let fmt = &m.dependencies["fmt"];
            assert_eq!(fmt.source, DependencySource::Index, "{rest:?}");
            assert_eq!(
                fmt.version.as_ref().map(ToString::to_string).as_deref(),
                Some("^10"),
                "{rest:?}"
            );
        }
    }

    /// A date written where a dependency takes text is an error at its
    /// key, rather than read as the text it prints, in a table and in an
    /// inline table.
    ///
    /// Mutation: drop the check, or leave any key that takes text out of
    /// it; this test fails.
    #[test]
    fn a_date_is_not_a_dependency_s_text() {
        let mut cases: Vec<(String, String, usize)> =
            ["git", "tag", "rev", "branch", "url", "path", "version"]
                .iter()
                .map(|k| {
                    (
                        format!("[dependencies.x]\n{k} = 2024-01-01\n"),
                        format!("dependencies.x.{k}"),
                        5,
                    )
                })
                .collect();
        cases.push((
            "[dependencies]\nx = { git = \"https://h/x.git\", tag = 1979-05-27T07:32:00Z }\n"
                .to_owned(),
            "dependencies.x.tag".to_owned(),
            5,
        ));
        for (rest, path, line) in cases {
            let (rest, path) = (rest.as_str(), path.as_str());
            let err = read(&with(rest)).unwrap_err();
            assert!(
                err.message.starts_with(&format!("`{path}` in "))
                    && err.message.contains("invalid type: date")
                    && err.message.ends_with("expected a string"),
                "{rest:?}: {}",
                err.message
            );
            assert_eq!(
                err.location.as_ref().map(|l| l.line),
                Some(line),
                "{rest:?}"
            );
        }
    }

    /// A `git` or `url` value holding credentials is refused without being
    /// shown, before the check whose message would show it; a bare `ssh://`
    /// user, the `<user>@<host>:<path>` form and an `@` past the host are
    /// not credentials (`docs/en/specs/dependencies.md`, "Writing
    /// `[dependencies]`").
    ///
    /// Mutation: drop the check, allow `ssh://` a password, look past the
    /// first `/`, `?` or `#`, stop at the extra `/` of `https:///`, take the
    /// first `@` rather than the last, compare the scheme's case, check
    /// only values with `://`, check it after the `https://` check, or give
    /// it no help; this test fails.
    #[test]
    fn a_url_holding_credentials_is_refused_unshown() {
        use DependencyKey::{Git, Url};
        for (key, value) in [
            (Git, "https://u:SECRET@h/r.git"),
            (Git, "https://SECRET@h/r.git"),
            (Git, "ssh://u:SECRET@h/r.git"),
            (Url, "https://u:SECRET@h/x.zip"),
            (Url, "http://u:SECRET@h/x.zip"),
            (Url, "file://SECRET@h/x.zip"),
            // As git and curl read them, the secret still sent.
            (Git, "https:///u:SECRET@h/r.git"),
            (Url, "http:u:SECRET@h/x.zip"),
            (Url, "//u:SECRET@h/x.zip"),
            (Url, "u:SECRET@h/x.zip"),
            (Git, "u:SECRET@h:r.git"),
            (Git, "ssh://u%3ASECRET@h/r.git"),
            (Git, "ssh://u@x:SECRET@h/r.git"),
            (Git, "https://h\\u:SECRET@x/r.git"),
        ] {
            let refusal = dependency_value_refusal(key, value);
            assert_eq!(refusal, Some(DependencyRefusal::Credentials), "{value}");
            let said = refusal.unwrap().said_of(value);
            assert!(!said.contains("SECRET"), "{value}: {said}");
        }
        for (key, value) in [
            (Git, "ssh://git@h/r.git"),
            (Git, "git@h:r.git"),
            (Git, "https://h/r.git?x=@y"),
            (Url, "https://h/a@b/x.zip"),
            (Url, "https://h/x.zip#@"),
            (Url, "https://h?x=@y"),
            (Url, "https://h#@x"),
            (Git, "SSH://git@h/r.git"),
            (Git, "git+ssh://git@h/r.git"),
            (Git, "https://[::1]/r.git"),
            (Url, "file:///D:/x.zip"),
        ] {
            assert_eq!(dependency_value_refusal(key, value), None, "{value}");
        }
        assert!(
            DependencyRefusal::Credentials
                .help(Git)
                .unwrap()
                .contains("credential helper")
        );
        assert!(
            DependencyRefusal::Credentials
                .help(Url)
                .unwrap()
                .contains("file://")
        );
    }

    /// Mutation: allow a leading digit, `-` or `_`, another character, or
    /// an empty name; or refuse `-` or `_` after the first; this test fails.
    #[test]
    fn a_package_name_follows_the_rule() {
        for good in ["app", "my-game", "a_1", "A"] {
            assert!(valid_package_name(good), "{good}");
        }
        for bad in ["", "1app", "-app", "_app", "my game", "app.x", "日本"] {
            assert!(!valid_package_name(bad), "{bad}");
        }
    }

    /// Every compiler kind maps to the name of its own `[build.<compiler>]`
    /// table, which is also the kind's own name.
    ///
    /// Mutation: swap or change any arm of `From<CompilerKind> for
    /// CompilerName`; this test fails.
    #[test]
    fn each_compiler_kind_reads_its_own_build_table() {
        for kind in CompilerKind::ALL {
            assert_eq!(
                CompilerName::parse(kind.name()),
                Some(CompilerName::from(kind))
            );
        }
    }

    /// A name maps back to the kind it was made from, for every kind cuno
    /// builds with; `safec` maps to none until cuno can build with it.
    ///
    /// Mutation: map a kind's name to `None`, or to another kind; this test
    /// fails.
    #[test]
    fn a_compiler_name_maps_back_to_its_kind() {
        for kind in CompilerKind::ALL {
            assert_eq!(
                CompilerName::from(kind).kind(),
                Some(kind),
                "{}",
                kind.name()
            );
        }
        assert_eq!(CompilerName::Safec.kind(), None);
    }

    /// Each target reads its own `[platform.<OS>.build]`.
    ///
    /// Mutation: swap or change any arm of `From<TargetOs> for Os`; this
    /// test fails.
    #[test]
    fn each_target_reads_its_own_platform_table() {
        assert_eq!(Os::from(TargetOs::Windows), Os::Windows);
        assert_eq!(Os::from(TargetOs::Linux), Os::Linux);
    }

    /// `[toolchain.version]` reaches the constraint of every compiler cuno
    /// builds with, and one for a compiler it cannot build with yet is
    /// read as harmless, not unknown.
    ///
    /// Mutation: skip a buildable kind in the reader, or have the reader
    /// put its constraint in another kind's slot; this test fails. (A swap
    /// inside `Constraints::slot` itself reads back alike here; it is held
    /// by `every_key_is_read_and_the_unwritten_ones_stay_empty`.)
    #[test]
    fn every_buildable_compiler_s_version_constraint_is_read() {
        let mut text = with(
            "[toolchain.version]
",
        );
        // A different requirement per kind, so one read into another
        // kind's slot shows.
        for (i, kind) in CompilerKind::ALL.into_iter().enumerate() {
            text.push_str(&format!(
                "{} = \">={}\"
",
                kind.name(),
                i + 1
            ));
        }
        text.push_str(
            "safec = \">=13\"
",
        );
        let loaded = read(&text).unwrap();
        assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
        let mut constraints = loaded.value.constraints.clone();
        for (i, kind) in CompilerKind::ALL.into_iter().enumerate() {
            let read = constraints.slot(kind).as_ref().map(ToString::to_string);
            assert_eq!(read, Some(format!(">={}", i + 1)), "{}", kind.name());
        }
    }

    const MINIMAL: &str = "[package]\nname = \"app\"\nversion = \"0.1.0\"\n";

    fn root() -> PathBuf {
        std::env::temp_dir().join("cuno-project")
    }

    fn read(text: &str) -> Result<Loaded<Manifest>, ConfigError> {
        parse_manifest(text, Path::new("Cuno.toml"), &root())
    }

    /// `[lib]` alone is a static library with `include/` for its public
    /// headers; `public-headers` is resolved against the root, in the order
    /// written; no `[lib]` is no library.
    ///
    /// An empty `public-headers` is none; `[lib]` is what reserves the
    /// macro.
    ///
    /// Mutation: default `kind` to `header-only`, leave `public-headers` as
    /// written, read `[]` as the default, or refuse the macro without
    /// `[lib]`; this test fails.
    #[test]
    fn lib_reads_its_kind_and_public_headers() {
        let lib = |rest: &str| read(&with(rest)).unwrap().value.lib;
        assert_eq!(lib(""), None);
        assert_eq!(
            lib("[lib]\n"),
            Some(Lib {
                kind: LibKind::Static,
                public_headers: vec![root().join("include")],
            })
        );
        assert_eq!(
            lib("[lib]\nkind = \"shared\"\n").map(|l| l.kind),
            Some(LibKind::Shared)
        );
        assert_eq!(
            lib("[lib]\npublic-headers = []\n").map(|l| l.public_headers),
            Some(Vec::new())
        );
        // Without `[lib]`, the macro is anyone's to define.
        assert!(read(&with("[build]\ndefines = [\"APP_API\"]\n")).is_ok());
        assert_eq!(
            lib("[lib]\nkind = \"header-only\"\npublic-headers = [\"b\", \"a/../c\"]\n"),
            Some(Lib {
                kind: LibKind::HeaderOnly,
                public_headers: vec![root().join("b"), root().join("a/../c")],
            })
        );
    }

    /// `my-lib` exports through `MY_LIB_API`.
    ///
    /// Mutation: leave `-` as it is; this test fails.
    #[test]
    fn the_api_macro_is_the_name_in_upper_case() {
        let mut package = read(MINIMAL).unwrap().value.package;
        package.name = "my-lib_2".into();
        assert_eq!(package.api_macro(), "MY_LIB_2_API");
    }

    /// A `path` dependency is read relative to the `Cuno.toml` that names
    /// it, normalized, with its `version` condition and the place it is
    /// written; a key cuno does not know in a dependency is warned about,
    /// not dropped.
    ///
    /// Mutation: leave the path as written or unnormalized, drop the
    /// version or the place, or ignore an unknown key; this test fails.
    #[test]
    fn a_path_dependency_is_read() {
        let loaded = read(&with(
            "[dependencies]\nfmt = { path = \"../fmt\", version = \"1.2\", tga = \"x\" }\n",
        ))
        .unwrap();
        let fmt = &loaded.value.dependencies["fmt"];
        assert_eq!(
            fmt.source,
            DependencySource::Path(cuno_core::paths::lexical(&root().join("../fmt")))
        );
        assert_eq!(fmt.version, Some(semver::VersionReq::parse("1.2").unwrap()));
        assert_eq!((fmt.location.line, fmt.location.column), (5, 1));
        assert!(
            loaded
                .warnings
                .iter()
                .any(|w| w.message.contains("unknown key `dependencies.fmt.tga`")),
            "{:?}",
            loaded.warnings
        );
        assert!(read(MINIMAL).unwrap().value.dependencies.is_empty());
    }

    /// A `url` dependency keeps its URL as written, `https://` or `file://`.
    ///
    /// Mutation: refuse `file://`, or keep another URL; this test fails.
    #[test]
    fn a_url_dependency_is_read() {
        for url in ["https://x/f-1.0.zip", "file:///C:/mirror/f.tar.gz"] {
            let loaded = read(&with(&format!(
                "[dependencies]\nfmt = {{ url = \"{url}\" }}\n"
            )))
            .unwrap();
            assert_eq!(
                loaded.value.dependencies["fmt"].source,
                DependencySource::Url { url: url.into() }
            );
        }
    }

    /// A `git` dependency keeps its URL as written and the one of `tag`,
    /// `rev` and `branch` given, or the default branch.
    ///
    /// Mutation: read one reference as another, or drop the URL; this test
    /// fails.
    #[test]
    fn a_git_dependency_is_read() {
        for (written, reference) in [
            ("", GitReference::DefaultBranch),
            (", tag = \"v1\"", GitReference::Tag("v1".into())),
            (", rev = \"abc\"", GitReference::Rev("abc".into())),
            (", branch = \"main\"", GitReference::Branch("main".into())),
        ] {
            let loaded = read(&with(&format!(
                "[dependencies]\nfmt = {{ git = \"https://x/f.git\"{written} }}\n"
            )))
            .unwrap();
            assert_eq!(
                loaded.value.dependencies["fmt"].source,
                DependencySource::Git {
                    url: "https://x/f.git".into(),
                    reference,
                },
                "{written}"
            );
        }
    }

    /// `MINIMAL` and then `rest`.
    fn with(rest: &str) -> String {
        format!("{MINIMAL}{rest}")
    }

    /// Mutation: drop or misread any key of the full example, or give a key
    /// that is not written a value; this test fails.
    #[test]
    fn every_key_is_read_and_the_unwritten_ones_stay_empty() {
        let full = r#"
[package]
name = "mygame"
version = "0.1.0"
cxx-std = "c++23"
description = "d"
license = "MIT"

[toolchain]
compiler = "clang"

[toolchain.version]
msvc = ">=19.29"
clang = ">=17, <30"
clang-cl = "=22"

[build]
warnings = "pedantic"
warnings-as-errors = true
defines = ["A=1"]
include-dirs = ["inc"]
links = ["d3d12"]
lib-dirs = ["lib"]
link-flags = ["/X"]
runtime = "static"
exceptions = false
rtti = false
target-dir = "out"

[build.msvc]
flags = ["/Zc:__cplusplus"]

[build.clang-cl]
flags = ["-fcolor-diagnostics"]

[platform.windows.build]
defines = ["NOMINMAX"]

[profile.dev.build]
defines = ["GAME_DEBUG"]

[profile.release]
opt-level = "s"
debug-info = true
debug-assertions = false
lto = true

[[bin]]
name = "game"
path = "src/game.cpp"
subsystem = "windows"

[test]
framework = "cuno"

[fmt]
indent-width = 2
"#;
        let loaded = read(full).unwrap();
        assert_eq!(loaded.warnings, []);
        let m = loaded.value;
        let r = root();
        assert_eq!(m.package.name, "mygame");
        assert_eq!(m.package.version, semver::Version::new(0, 1, 0));
        assert_eq!(
            (m.package.lang, m.package.standard(Lang::Cxx)),
            (Lang::Cxx, Standard::Cxx23)
        );
        assert_eq!(m.package.description.as_deref(), Some("d"));
        assert_eq!(m.package.license.as_deref(), Some("MIT"));
        assert_eq!(m.compiler.as_deref(), Some("clang"));
        assert_eq!(m.constraints.msvc.as_ref().unwrap().to_string(), ">=19.29");
        assert_eq!(
            m.constraints.clang.as_ref().unwrap().to_string(),
            ">=17, <30"
        );
        assert_eq!(m.constraints.clang_cl.as_ref().unwrap().to_string(), "=22");
        assert_eq!(m.target_dir.clone().map(|t| t.path), Some(r.join("out")));
        assert_eq!(
            m.build,
            BuildTable {
                warnings: Some(Warnings::Pedantic),
                warnings_as_errors: Some(true),
                defines: Some(vec!["A=1".into()]),
                include_dirs: Some(vec![r.join("inc")]),
                links: Some(vec!["d3d12".into()]),
                lib_dirs: Some(vec![r.join("lib")]),
                link_flags: Some(vec!["/X".into()]),
                runtime: Some(Runtime::Static),
                exceptions: Some(false),
                rtti: Some(false),
                rules: Vec::new(),
            }
        );
        assert_eq!(
            m.compiler_flags,
            BTreeMap::from([
                (CompilerName::Msvc, vec!["/Zc:__cplusplus".to_owned()]),
                (
                    CompilerName::ClangCl,
                    vec!["-fcolor-diagnostics".to_owned()]
                ),
            ])
        );
        assert_eq!(
            m.platform[&Os::Windows].defines,
            Some(vec!["NOMINMAX".into()])
        );
        assert_eq!(
            m.profile_build[&Profile::Dev].defines,
            Some(vec!["GAME_DEBUG".into()])
        );
        assert_eq!(
            m.profiles[&Profile::Release],
            ProfileTable {
                opt_level: Some(OptLevel::Size),
                debug_info: Some(true),
                debug_assertions: Some(false),
                lto: Some(true),
            }
        );
        assert_eq!(
            m.bins,
            Some(vec![Bin {
                name: "game".into(),
                path: r.join("src/game.cpp"),
                subsystem: Subsystem::Windows,
            }])
        );
        assert_eq!(m.test.framework, Framework::Cuno);
        assert_eq!(m.fmt.indent_width, Some(2));

        let m = read(MINIMAL).unwrap().value;
        assert_eq!(
            (m.package.lang, m.package.standard(Lang::Cxx)),
            (Lang::Cxx, Standard::Cxx20)
        );
        assert_eq!(m.package.standard(Lang::C), Standard::C17);
        assert_eq!(m.compiler, None);
        assert_eq!(m.constraints, Constraints::default());
        assert_eq!(m.target_dir, None);
        assert_eq!(m.build, BuildTable::default());
        assert!(m.compiler_flags.is_empty() && m.platform.is_empty() && m.profiles.is_empty());
        assert_eq!(m.bins, None);
        assert_eq!((m.fmt, m.lint), (Fmt::default(), Lint::default()));
    }

    /// Mutation: change a default of `[[bin]]` or the standard C gets; this
    /// test fails.
    #[test]
    fn a_bin_and_a_c_package_get_their_defaults() {
        let m =
            read("[package]\nname = \"tool\"\nversion = \"1.0.0\"\nc-std = \"c17\"\n\n[[bin]]\n")
                .unwrap()
                .value;
        assert_eq!(
            (m.package.lang, m.package.standard(Lang::C)),
            (Lang::C, Standard::C17)
        );
        assert_eq!(
            m.bins.unwrap(),
            [Bin {
                name: "tool".into(),
                path: root().join("src/main.c"),
                subsystem: Subsystem::Console,
            }]
        );
    }

    /// Mutation: accept any of these, or report it on another line; this
    /// test fails. Every one is a setup problem (exit code 3).
    #[test]
    fn each_invalid_setting_is_an_error_at_its_line() {
        let whole: &[(&str, usize, &str)] = &[
            (
                "[package]\nname = \"a\"\nversion = \"1.0.0\"\ncxx-std = \"c11\"\n",
                4,
                "`cxx-std` is the standard of C++, and \"c11\" is one of C",
            ),
            (
                "[package]\nname = \"a\"\nversion = \"1.0.0\"\nc-std = \"c++20\"\n",
                4,
                "`c-std` is the standard of C, and \"c++20\" is one of C++",
            ),
            (
                "[package]\nname = \"a\"\nversion = \"1.0.0\"\n[build]\nrtti = \"yes\"\n",
                5,
                "invalid type",
            ),
            ("[toolchain]\n", 1, "no `[package]` table"),
            (
                "[package]\nversion = \"1.0.0\"\n",
                1,
                "`package.name` is missing",
            ),
            (
                "[package]\nname = \"a\"\n",
                1,
                "`package.version` is missing",
            ),
            (
                "[package]\nname = \"1app\"\nversion = \"1.0.0\"\n",
                2,
                "not a valid package name",
            ),
            (
                "[package]\nname = \"a b\"\nversion = \"1.0.0\"\n",
                2,
                "not a valid package name",
            ),
            (
                "[package]\nname = \"a\"\nversion = \"1.0.0\"\n[[bin]]\nname = \"../../x\"\n",
                5,
                "not a valid executable name",
            ),
            (
                "[package]\nname = \"a\"\nversion = \"1.0\"\n",
                3,
                "not a version",
            ),
        ];
        let appended: &[(&str, usize, &str)] = &[
            (
                "[build]\nwarnings = \"loud\"\n",
                5,
                "not one of default, all, pedantic",
            ),
            (
                "[build]\nruntime = \"shared\"\n",
                5,
                "not one of dynamic, static",
            ),
            (
                "[[bin]]\nsubsystem = \"gui\"\n",
                5,
                "not one of console, windows",
            ),
            (
                "[build]\nlinks = [\"user32\", \"gdi32.LIB\"]\n",
                5,
                "names \"gdi32.LIB\"",
            ),
            (
                "[platform.windows.build]\nlinks = [\"d3d12.lib\"]\n",
                5,
                "`platform.windows.build.links` names",
            ),
            (
                "[build]\nlinks = [\"D:/vendor/v\"]\n",
                5,
                "names \"D:/vendor/v\" in Cuno.toml, which is a path",
            ),
            (
                "[build]\nlinks = [\"user32\", \"vendor\\\\v\"]\n",
                5,
                "which is a path",
            ),
            (
                "[build]\nlinks = [\"vendor/v.lib\"]\n",
                5,
                "which is a path",
            ),
            (
                "[platform.windows.build]\nlinks = [\"lib/v\"]\n",
                5,
                "`platform.windows.build.links` names \"lib/v\"",
            ),
            (
                "[profile.dev]\nopt-level = 4\n",
                5,
                "not one of 0, 1, 2, 3, \"s\"",
            ),
            (
                "[toolchain.version]\nclang = \"~17\"\n",
                5,
                "not a version requirement",
            ),
            (
                "[test]\nframework = \"gtest\"\n",
                5,
                "`gtest` is not available yet",
            ),
            ("[test]\nframework = \"unity\"\n", 5, "not one of cuno"),
            (
                "[lib]\nkind = \"dynamic\"\n",
                5,
                "not one of static, shared, header-only",
            ),
            (
                "[lib]\nsources = [\"lib\"]\n",
                5,
                "`[lib] sources` is not available yet",
            ),
            (
                "[lib]\npublic-headers = [\".\"]\n",
                5,
                "names \".\" in Cuno.toml, which is not a directory under the package",
            ),
            (
                "[lib]\npublic-headers = [\"include\", \"../x\"]\n",
                5,
                "names \"../x\"",
            ),
            // An absolute path, in the host's form.
            if cfg!(windows) {
                (
                    "[lib]\npublic-headers = [\"C:/p/include\"]\n",
                    5,
                    "names \"C:/p/include\"",
                )
            } else {
                (
                    "[lib]\npublic-headers = [\"/p/include\"]\n",
                    5,
                    "names \"/p/include\"",
                )
            },
            (
                "[lib]\npublic-headers = [\"a/../..\"]\n",
                5,
                "names \"a/../..\"",
            ),
            (
                "[lib]\n\n[build]\ndefines = [\"APP_API=1\"]\n",
                7,
                "`build.defines` in Cuno.toml defines APP_API, which cuno defines for `[lib]`",
            ),
            (
                "[lib]\n\n[platform.windows.build]\ndefines = [\"APP_API\"]\n",
                7,
                "`platform.windows.build.defines` in Cuno.toml defines APP_API",
            ),
            (
                "[lib]\n\n[profile.release.build]\ndefines = [\"X\", \"APP_API=\"]\n",
                7,
                "`profile.release.build.defines` in Cuno.toml defines APP_API",
            ),
            (
                "[dependencies]\nfmt = { tag = \"v1\" }\n",
                5,
                "`dependencies.fmt` in Cuno.toml names no source",
            ),
            (
                "[dependencies]\nfmt = { path = \"a\", url = \"http://x/a.zip\" }\n",
                5,
                "names more than one source",
            ),
            (
                "[dependencies]\nfmt = { path = \"a\", tag = \"v1\" }\n",
                5,
                "gives `tag`, `rev` or `branch` without `git`",
            ),
            (
                "[dependencies]\nfmt = { git = \"https://x/f.git\", tag = \"v1\", rev = \"abc\" }\n",
                5,
                "gives `tag`, `rev` or `branch` more than once",
            ),
            (
                "[dependencies]\nfmt = { git = \"\" }\n",
                5,
                "`dependencies.fmt.git` in Cuno.toml is empty",
            ),
            (
                "[dependencies]\nfmt = { git = \"--upload-pack=x\" }\n",
                5,
                "which git cannot take as a repository",
            ),
            (
                "[dependencies]\nfmt = { git = \"https://x/f.git\", tag = \"a:refs/heads/b\" }\n",
                5,
                "which git cannot take as a reference name",
            ),
            (
                "[dependencies]\nfmt = { git = \"https://x/f.git\", tag = \"a..b\" }\n",
                5,
                "which git cannot take as a reference name",
            ),
            (
                "[dependencies]\nfmt = { git = \"https://x/f.git\", branch = \"*\" }\n",
                5,
                "which git cannot take as a reference name",
            ),
            (
                "[dependencies]\nfmt = { git = \"https://x/f.git\", rev = \"-x\" }\n",
                5,
                "which git cannot take as a reference name",
            ),
            (
                "[dependencies]\nfmt = { url = \"\" }\n",
                5,
                "`dependencies.fmt.url` in Cuno.toml is empty",
            ),
            (
                "[dependencies]\nfmt = { url = \"file:/C:/f.zip\" }\n",
                5,
                "which is not an https:// or file:// URL",
            ),
            (
                "[dependencies]\nfmt = { url = \"ftp://x/f.zip\" }\n",
                5,
                "which is not an https:// or file:// URL",
            ),
            (
                "[dependencies]\nfmt = { url = \"-https://x/f.zip\" }\n",
                5,
                "which curl cannot take as a URL",
            ),
            (
                "[dependencies]\nfmt = { url = \"http://x/f.zip\" }\n",
                5,
                "which is not an https:// or file:// URL",
            ),
            (
                "[dependencies]\nfmt = { path = \"a\", link = \"dynamic\" }\n",
                5,
                "`link` in a dependency is not available yet",
            ),
            (
                "[dependencies]\nfmt = { path = \"a\", features = [\"x\"] }\n",
                5,
                "`dependencies.fmt.features` in Cuno.toml is for a library from the recipe index",
            ),
            (
                "[dependencies]\nfmt = { git = \"https://h/f.git\", features = [\"x\"] }\n",
                5,
                "`dependencies.fmt.features` in Cuno.toml is for a library from the recipe index",
            ),
            (
                "[dependencies]\nfmt = { url = \"https://h/f.zip\", features = [\"x\"] }\n",
                5,
                "`dependencies.fmt.features` in Cuno.toml is for a library from the recipe index",
            ),
            (
                "[dependencies]\nfmt = { version = \"1\", features = \"x\" }\n",
                5,
                "`dependencies.fmt.features` in Cuno.toml is not a list of feature names",
            ),
            (
                "[dependencies]\nfmt = { version = \"1\", features = [1] }\n",
                5,
                "`dependencies.fmt.features` in Cuno.toml is not a list of feature names",
            ),
            (
                "[dependencies]\nfmt = { path = \"a\", system = true }\n",
                5,
                "`dependencies.fmt.system` in Cuno.toml is for a library from the recipe index",
            ),
            (
                "[dependencies]\nfmt = { version = \"1\", system = \"yes\" }\n",
                5,
                "`dependencies.fmt.system` in Cuno.toml is neither true nor false",
            ),
            (
                "[dependencies]\nfmt = { version = \"1\", system = true, features = [\"x\"] }\n",
                5,
                "`dependencies.fmt.features` in Cuno.toml cannot be turned on in an installed library",
            ),
            (
                "[dependencies]\nfmt = { path = \"a\", default-features = false }\n",
                5,
                "`default-features` in a dependency is not available yet",
            ),
            (
                "[dependencies]\nfmt = { path = \"a\", optional = true }\n",
                5,
                "`optional` in a dependency is not available yet",
            ),
            (
                "[dependencies]\nfmt = { path = \"a\", package = \"fmtlib\" }\n",
                5,
                "`package` in a dependency is not available yet",
            ),
            (
                "[dependencies]\nfmt = { path = \"a\", branch = \"main\" }\n",
                5,
                "gives `tag`, `rev` or `branch` without `git`",
            ),
            (
                "[dependencies]\nfmt = { git = \"https://x/f.git\", rev = \"abc\", branch = \"main\" }\n",
                5,
                "gives `tag`, `rev` or `branch` more than once",
            ),
            (
                "[dependencies]\nfmt = { path = \"a\", version = \"one\" }\n",
                5,
                "is not a version requirement",
            ),
            (
                "[dependencies]\nfmt = 3\n",
                5,
                "is neither a table nor a version",
            ),
            (
                "[profile.bench]\nopt-level = 3\n",
                4,
                "other than `dev` and `release`",
            ),
            (
                "[profile.release]\ninherits = \"dev\"\n",
                5,
                "`inherits` is not available yet",
            ),
        ];
        let cases = whole
            .iter()
            .map(|(t, l, m)| (t.to_string(), *l, *m))
            .chain(appended.iter().map(|(t, l, m)| (with(t), *l, *m)));
        for (text, line, message) in cases {
            let err = read(&text).expect_err(&text);
            assert!(err.message.contains(message), "{text}\n{err}");
            assert_eq!(
                err.location.as_ref().map(|l| l.line),
                Some(line),
                "{text}\n{err}"
            );
            assert_eq!(err.exit_class(), ExitClass::Setup);
        }
    }

    /// Mutation: turn any of these into an error, drop its warning, report
    /// it on another line, or keep the value it ignores; this test fails.
    #[test]
    fn what_is_read_past_is_warned_about_at_its_line() {
        let text = with(concat!(
            "[build]\n",                      // 4
            "unity = true\n",                 // 5
            "precompiled-header = \"p.h\"\n", // 6
            "wanings = \"all\"\n",            // 7
            "[toolchain.version]\n",          // 8
            "safec = \">=13\"\n",             // 9
            "nvcc = \">=12\"\n",              // 10
            "[platform.beos.build]\n",        // 11
            "defines = [\"X\"]\n",            // 12
            "[platform.linux.build]\n",       // 13
            "target-dir = \"t\"\n",           // 14
            "[profile.dev.build.msvc]\n",     // 15
            "flags = [\"/W0\"]\n",            // 16
            "[package2]\n",                   // 17
        ));
        let loaded = read(&text).unwrap();
        let got: Vec<(usize, String)> = loaded
            .warnings
            .iter()
            .map(|w| (w.location.as_ref().unwrap().line, w.message.clone()))
            .collect();
        let expect: Vec<(usize, String)> = [
            (5, "`build.unity` in Cuno.toml is ignored: it is not supported yet"),
            (
                6,
                "`build.precompiled-header` in Cuno.toml is ignored: it is not supported yet",
            ),
            (7, "unknown key `build.wanings` in Cuno.toml, ignored"),
            (10, "unknown key `toolchain.version.nvcc` in Cuno.toml, ignored"),
            (11, "unknown key `platform.beos` in Cuno.toml, ignored"),
            (
                14,
                "`platform.linux.build.target-dir` in Cuno.toml is ignored: it can be written only in `[build]`",
            ),
            (
                15,
                "`profile.dev.build.msvc` in Cuno.toml is ignored: it can be written only in `[build]`",
            ),
            (17, "unknown key `package2` in Cuno.toml, ignored"),
        ]
        .iter()
        .map(|(l, m)| (*l, m.to_string()))
        .collect();
        assert_eq!(got, expect);
        let m = loaded.value;
        assert_eq!(m.target_dir, None);
        assert_eq!(m.platform.len(), 1);
        assert_eq!(m.platform[&Os::Linux], BuildTable::default());
        assert_eq!(m.profile_build[&Profile::Dev], BuildTable::default());
        assert!(m.compiler_flags.is_empty());
        assert_eq!(m.constraints, Constraints::default());
    }

    /// Mutation: resolve a relative path against anything but the project
    /// root, or let a drive-dependent Windows path through; this test fails.
    #[test]
    fn paths_resolve_against_the_project_root() {
        let m = read(&with(concat!(
            "[build]\ninclude-dirs = [\"a\"]\nlib-dirs = [\"b\"]\ntarget-dir = \"t\"\n",
            "[platform.windows.build]\ninclude-dirs = [\"c\"]\n",
            "[[bin]]\npath = \"x/m.cpp\"\n",
        )))
        .unwrap()
        .value;
        let r = root();
        assert_eq!(m.build.include_dirs, Some(vec![r.join("a")]));
        assert_eq!(m.build.lib_dirs, Some(vec![r.join("b")]));
        assert_eq!(m.target_dir.clone().map(|t| t.path), Some(r.join("t")));
        assert_eq!(
            m.platform[&Os::Windows].include_dirs,
            Some(vec![r.join("c")])
        );
        assert_eq!(m.bins.unwrap()[0].path, r.join("x/m.cpp"));
        if cfg!(windows) {
            let err = read(&with("[build]\ninclude-dirs = [\"/inc\"]\n")).unwrap_err();
            assert_eq!(err.location.as_ref().unwrap().line, 5);
            assert_eq!(err.exit_class(), ExitClass::Setup);
        }
    }

    /// Mutation: show the file by its full path when it is under the current
    /// directory, or stop reading it from the project; this test fails.
    #[test]
    fn a_project_file_is_loaded_and_named_as_the_user_would() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("Cuno.toml"), with("[build]\nnope = 1\n")).unwrap();
        let project = Project {
            root: dir.path().to_owned(),
        };
        let loaded = load_manifest(&project, dir.path()).unwrap();
        assert_eq!(loaded.value.package.name, "app");
        assert_eq!(
            loaded.warnings[0].lines(),
            "unknown key `build.nope` in Cuno.toml, ignored\n --> Cuno.toml:5:1"
        );
        let missing = Project {
            root: dir.path().join("none"),
        };
        let err = load_manifest(&missing, dir.path()).unwrap_err();
        assert!(err.message.starts_with("cannot read"), "{err}");
    }

    /// Mutation: file any compiler's `flags` under another, or drop them;
    /// this test fails.
    #[test]
    fn each_compilers_flags_are_its_own() {
        let m = read(&with(concat!(
            "[build.msvc]\nflags = [\"m\"]\n",
            "[build.clang]\nflags = [\"c\"]\n",
            "[build.clang-cl]\nflags = [\"cc\"]\n",
            "[build.gcc]\nflags = [\"g\"]\n",
            "[build.safec]\nflags = [\"s\"]\n",
        )))
        .unwrap()
        .value;
        let flags = |name| vec![String::from(name)];
        assert_eq!(
            m.compiler_flags,
            BTreeMap::from([
                (CompilerName::Msvc, flags("m")),
                (CompilerName::Clang, flags("c")),
                (CompilerName::ClangCl, flags("cc")),
                (CompilerName::Gcc, flags("g")),
                (CompilerName::Safec, flags("s")),
            ])
        );
    }

    /// Mutation: read any `opt-level` as another, or file a profile's table
    /// under the other profile; this test fails.
    #[test]
    fn each_opt_level_and_profile_is_read_as_written() {
        for (text, level) in [
            ("0", OptLevel::O0),
            ("1", OptLevel::O1),
            ("2", OptLevel::O2),
            ("3", OptLevel::O3),
            ("\"s\"", OptLevel::Size),
        ] {
            let m = read(&with(&format!(
                "[profile.dev]\nopt-level = {text}\n[profile.release.build]\ndefines = [\"R\"]\n"
            )))
            .unwrap()
            .value;
            assert_eq!(m.profiles[&Profile::Dev].opt_level, Some(level), "{text}");
            assert_eq!(m.profiles[&Profile::Release], ProfileTable::default());
            assert_eq!(
                m.profile_build[&Profile::Release].defines,
                Some(vec!["R".into()])
            );
            assert!(!m.profile_build.contains_key(&Profile::Dev));
        }
    }

    /// A compiler is asked for the package's language's standard, written
    /// or not, and the other language's only when it is written.
    ///
    /// Mutation: check only the package's language, or the other language's
    /// default too; this test fails.
    #[test]
    fn the_standards_a_compiler_is_checked_for() {
        let package = |keys: &str| {
            read(&format!(
                "[package]\nname = \"a\"\nversion = \"1.0.0\"\n{keys}"
            ))
            .unwrap()
            .value
            .package
            .required_standards()
        };
        assert_eq!(package(""), [Standard::Cxx20]);
        assert_eq!(package("c-std = \"c23\"\n"), [Standard::C23]);
        assert_eq!(
            package("cxx-std = \"c++23\"\nc-std = \"c23\"\n"),
            [Standard::Cxx23, Standard::C23]
        );
    }

    /// Each standard is read under its language's key and refused under
    /// the other's, naming the key it belongs to; `c-std` alone makes a C
    /// package, and anything else a C++ one.
    ///
    /// Mutation: misspell any value the spec lists, accept a standard under
    /// the other language's key, or make a package with both keys C; this
    /// test fails.
    #[test]
    fn every_value_the_spec_lists_is_accepted() {
        let package = |keys: &str| format!("[package]\nname = \"a\"\nversion = \"1.0.0\"\n{keys}");
        for (key, lang, standards, other) in [
            ("cxx-std", Lang::Cxx, ["c++17", "c++20", "c++23"], "c-std"),
            ("c-std", Lang::C, ["c11", "c17", "c23"], "cxx-std"),
        ] {
            for standard in standards {
                let loaded = read(&package(&format!("{key} = \"{standard}\"\n"))).unwrap();
                assert_eq!(loaded.warnings, []);
                let m = loaded.value;
                assert_eq!(m.package.standard(lang).as_str(), standard);
                assert_eq!(m.package.lang, lang);
                let err = read(&package(&format!("{other} = \"{standard}\"\n"))).unwrap_err();
                assert_eq!(
                    err.help.as_deref(),
                    Some(format!("write `{key} = \"{standard}\"`").as_str()),
                    "{standard} under {other}"
                );
                assert!(
                    err.message
                        .starts_with(&format!("`{other}` is the standard of ")),
                    "{err}"
                );
            }
        }
        let both = read(&package("c-std = \"c11\"\ncxx-std = \"c++23\"\n"))
            .unwrap()
            .value;
        assert_eq!(
            (
                both.package.lang,
                both.package.standard(Lang::C),
                both.package.standard(Lang::Cxx)
            ),
            (Lang::Cxx, Standard::C11, Standard::Cxx23)
        );
        for (warnings, expected) in [
            ("default", Warnings::Default),
            ("all", Warnings::All),
            ("pedantic", Warnings::Pedantic),
        ] {
            let m = read(&with(&format!("[build]\nwarnings = \"{warnings}\"\n"))).unwrap();
            assert_eq!(m.value.build.warnings, Some(expected));
        }
        for (runtime, expected) in [("dynamic", Runtime::Dynamic), ("static", Runtime::Static)] {
            let m = read(&with(&format!("[build]\nruntime = \"{runtime}\"\n"))).unwrap();
            assert_eq!(m.value.build.runtime, Some(expected));
        }
        for (subsystem, expected) in [
            ("console", Subsystem::Console),
            ("windows", Subsystem::Windows),
        ] {
            let m = read(&with(&format!("[[bin]]\nsubsystem = \"{subsystem}\"\n"))).unwrap();
            assert_eq!(m.value.bins.unwrap()[0].subsystem, expected);
        }
        let platforms: String = ["windows", "linux", "macos", "android", "wasm"]
            .iter()
            .map(|os| format!("[platform.{os}.build]\ndefines = [\"{os}\"]\n"))
            .collect();
        let loaded = read(&with(&platforms)).unwrap();
        assert_eq!(loaded.warnings, []);
        for (os, name) in [
            (Os::Windows, "windows"),
            (Os::Linux, "linux"),
            (Os::Macos, "macos"),
            (Os::Android, "android"),
            (Os::Wasm, "wasm"),
        ] {
            assert_eq!(loaded.value.platform[&os].defines, Some(vec![name.into()]));
        }
        let m = read(&with("[toolchain.version]\nsafec = \">=1\"\n")).unwrap();
        assert_eq!(m.warnings, []);
        let m = read(&with("[lint]\npreset = \"strict\"\n")).unwrap().value;
        assert_eq!(m.lint.preset, LintPreset::Strict);
    }

    /// Mutation: reject `-` or `_` in a package name; this test fails.
    #[test]
    fn a_name_may_hold_hyphens_and_underscores() {
        let m = read("[package]\nname = \"my-app_2\"\nversion = \"1.0.0\"\n").unwrap();
        assert_eq!(m.value.package.name, "my-app_2");
    }

    /// Every key of `[fmt]` and `[lint]` is read with its value; the keys not
    /// written keep their defaults (`dev-tools.md`, "`[fmt]` / `[lint]`
    /// keys").
    ///
    /// Mutation: read a key under another name, drop one, or change a
    /// default; this test fails.
    #[test]
    fn fmt_and_lint_keys_are_read() {
        let m = read(&with(
            "[fmt]\nstyle = \"google\"\nindent-width = 3\ncolumn-limit = 90\nuse-tabs = true\n\
             exclude = [\"third_party/**\"]\n[fmt.clang-format]\nPointerAlignment = \"Left\"\n\
             [lint]\npreset = \"none\"\nallow = [\"a-*\"]\nwarn = [\"w\"]\ndeny = [\"d\"]\nexclude = [\"x\"]\n",
        ))
        .unwrap()
        .value;
        assert_eq!(m.fmt.style, FmtStyle::Google);
        assert_eq!(
            (m.fmt.indent_width, m.fmt.column_limit, m.fmt.use_tabs),
            (Some(3), Some(90), Some(true))
        );
        assert_eq!(m.fmt.exclude, [Glob::parse("third_party/**").unwrap()]);
        assert_eq!(
            m.fmt.clang_format["PointerAlignment"].as_str(),
            Some("Left")
        );
        assert_eq!(m.lint.preset, LintPreset::None);
        assert_eq!(
            (m.lint.allow, m.lint.warn, m.lint.deny, m.lint.exclude),
            (
                vec!["a-*".to_owned()],
                vec!["w".to_owned()],
                vec!["d".to_owned()],
                vec![Glob::parse("x").unwrap()]
            )
        );
        let empty = read(MINIMAL).unwrap().value;
        assert_eq!(empty.fmt.style, FmtStyle::Cuno);
        assert_eq!(
            (
                empty.fmt.indent_width,
                empty.fmt.column_limit,
                empty.fmt.use_tabs
            ),
            (None, None, None)
        );
        assert_eq!(empty.lint.preset, LintPreset::Recommended);
    }

    /// A value `[fmt]` or `[lint]` cannot take is an error at its line, and
    /// an unknown key there is a warning, the rest still read.
    ///
    /// Mutation: accept an unknown style or preset, a zero width or a
    /// string for `use-tabs`, a `*` in a check option's check, an option
    /// name or value type clang-tidy's file cannot hold, a control
    /// character or U+FEFF in a value, an unquoted odd key in an error's
    /// place, or a check name's `.` unexplained, or ignore an unknown key
    /// silently; this test fails.
    #[test]
    fn fmt_and_lint_values_are_checked() {
        for (rest, key) in [
            ("[fmt]\nstyle = \"pretty\"\n", "fmt.style"),
            ("[lint]\npreset = \"loose\"\n", "lint.preset"),
            ("[fmt]\nindent-width = 0\n", "fmt.indent-width"),
            ("[fmt]\ncolumn-limit = 0\n", "fmt.column-limit"),
            ("[fmt]\nexclude = [\"***\"]\n", "is not a pattern"),
            (
                "[lint]\nwarn = [\"a,b\"]\n",
                "is not a clang-tidy check name",
            ),
            (
                "[lint]\ndeny = [\"x'y\"]\n",
                "is not a clang-tidy check name",
            ),
            (
                "[lint]\ndeny = [\"-bugprone-*\"]\n",
                "is not a clang-tidy check name",
            ),
            ("[lint]\nexclude = [\"src\\\\x\"]\n", "is not a pattern"),
            (
                "[lint]\ncheck-options.\"bugprone-*\".X = 1\n",
                "is not a clang-tidy check name",
            ),
            (
                "[lint]\ncheck-options.a.\"x-y\" = 1\n",
                "is not a clang-tidy option name",
            ),
            (
                "[lint]\ncheck-options.a.X = [\"p\"]\n",
                "is not a string, an integer or a boolean",
            ),
            (
                "[lint]\ncheck-options.a.X = \"p\\nq\"\n",
                "clang-tidy cannot read",
            ),
            (
                "[lint]\ncheck-options.a.X = \"p\\tq\"\n",
                "clang-tidy cannot read",
            ),
            (
                "[lint]\ncheck-options.a.X = \"p\\u007Fq\"\n",
                "clang-tidy cannot read",
            ),
            (
                "[lint]\ncheck-options.a.X = \"p\\uFEFFq\"\n",
                "clang-tidy cannot read",
            ),
            (
                "[lint]\ncheck-options.a.X = \"p\\uFFFEq\"\n",
                "clang-tidy cannot read",
            ),
            (
                "[lint]\ncheck-options.\"a.b\".\"x y\" = 1\n",
                "lint.check-options.\"a.b\".\"x y\"",
            ),
            (
                "[lint]\ncheck-options.\"1a\".X = 1\n",
                "is not a clang-tidy check name",
            ),
            (
                "[lint]\ncheck-options.a.\"1X\" = 1\n",
                "is not a clang-tidy option name",
            ),
            (
                "[lint]\ncheck-options.clang-analyzer-core.X.Y = 1\n",
                "a check name holding a `.` is quoted",
            ),
            // A wrong type names what was expected, at its line.
            ("[fmt]\nuse-tabs = \"no\"\n", "expected a boolean"),
        ] {
            let err = read(&with(rest)).unwrap_err();
            assert!(err.message.contains(key), "{rest:?}: {}", err.message);
            assert_eq!(err.location.as_ref().map(|l| l.line), Some(5), "{rest:?}");
        }
        let loaded = read(&with("[fmt]\ncolour = 1\nstyle = \"llvm\"\n")).unwrap();
        assert_eq!(loaded.value.fmt.style, FmtStyle::Llvm);
        let warning = &loaded.warnings[0];
        assert!(
            warning.message.contains("fmt.colour"),
            "{}",
            warning.message
        );
        assert_eq!(warning.location.as_ref().map(|l| l.line), Some(5));
    }

    /// A `[fmt.clang-format]` key that is not an option name, or a string
    /// with a control character, at any depth, is an error at its line; a
    /// name and an ordinary string are not (`dev-tools.md`, "`[fmt]`").
    ///
    /// Mutation: accept a key with `:` or a line break, a nested one, or a
    /// string with a line break in an array; this test fails.
    #[test]
    fn clang_format_keys_and_strings_must_survive_yaml() {
        for (rest, needle) in [
            (r#""A: b" = 1"#, "is not a clang-format option name"),
            (
                r#""A\nSortIncludes" = "Never""#,
                "is not a clang-format option name",
            ),
            (r#""" = 1"#, "is not a clang-format option name"),
            (
                r#"BraceWrapping = { "A b" = true }"#,
                "is not a clang-format option name",
            ),
            (r#"CommentPragmas = "a\nb""#, "control character"),
            (r#"Macros = ["ok", "x\u0001"]"#, "control character"),
        ] {
            let err = read(&with(&format!("[fmt.clang-format]\n{rest}\n"))).unwrap_err();
            assert!(err.message.contains(needle), "{rest}: {}", err.message);
            assert_eq!(err.location.as_ref().map(|l| l.line), Some(5), "{rest}");
        }
        let ok = read(&with(
            "[fmt.clang-format]\nIndentWidth = 2\nMacros = [\"it's: #1\"]\nBraceWrapping = { AfterFunction = true }\n",
        ));
        assert!(ok.is_ok(), "{ok:?}");
    }

    /// Mutation: drop or change the `help:` of any of these errors; this
    /// test fails.
    #[test]
    fn errors_say_how_to_fix_them() {
        let help = |text: &str| read(text).unwrap_err().help;
        let cases = [
            (
                "[toolchain]\n".to_owned(),
                "add `[package]` with `name` and `version`",
            ),
            (
                "[package]\nname = \"1a\"\nversion = \"1.0.0\"\n".to_owned(),
                "use letters, digits, `-` and `_`, starting with a letter",
            ),
            (
                "[package]\nname = \"a\"\nversion = \"1\"\n".to_owned(),
                "write a Semantic Versioning version, such as \"0.1.0\"",
            ),
            (
                with("[lib]\nsources = [\"lib\"]\n"),
                "remove `lib.sources`; it comes in a later release",
            ),
            (
                with("[lib]\npublic-headers = [\".\"]\n"),
                "name a directory under the package, relative to it, such as \"include\"",
            ),
            (
                with("[lib]\n\n[build]\ndefines = [\"APP_API\"]\n"),
                "remove APP_API from `build.defines`",
            ),
            (
                with("[build]\nlinks = [\"D:/vendor/libs/v.LIB\"]\n"),
                "put its directory in `lib-dirs` and write the name alone, \"v\"",
            ),
            (
                with("[build]\nlinks = [\"D:/vendor/v\"]\n"),
                "put its directory in `lib-dirs` and write the name alone, \"v\"",
            ),
            (
                with("[build]\nlinks = [\"vendor\\\\libs\\\\v.lib\"]\n"),
                "put its directory in `lib-dirs` and write the name alone, \"v\"",
            ),
            (
                with("[build]\nlinks = [\"vendor/libfoo.a\"]\n"),
                "put its directory in `lib-dirs` and write the name alone, \"foo\"",
            ),
            (
                with("[build]\nlinks = [\"vendor/\"]\n"),
                "put its directory in `lib-dirs` and write the library's name alone",
            ),
            (
                with("[build]\nlinks = [\"/DEFAULTLIB:x\"]\n"),
                "put its directory in `lib-dirs` and write the library's name alone",
            ),
            (
                with("[build]\nlinks = [\"-L/x\"]\n"),
                "put it in `link-flags`",
            ),
            // Not ASCII, where a cut by byte would split a character.
            (
                with("[build]\nlinks = [\"vendor/ab\u{e9}.a\"]\n"),
                "put its directory in `lib-dirs` and write the library's name alone",
            ),
            (
                with("[build]\nlinks = [\"user32.lib\"]\n"),
                "write the name alone, \"user32\"; cuno adds what each compiler needs",
            ),
            // Another system's library file is refused alike, naming the
            // library the link looks for (manifest.md, `links`).
            (
                with("[build]\nlinks = [\"libm.so\"]\n"),
                "write the name alone, \"m\"; cuno adds what each compiler needs",
            ),
            (
                with("[build]\nlinks = [\"libz.dll.a\"]\n"),
                "write the name alone, \"z\"; cuno adds what each compiler needs",
            ),
            (
                with("[build]\nlinks = [\"lib/libm.so\"]\n"),
                "put its directory in `lib-dirs` and write the name alone, \"m\"",
            ),
            // A path's last part that is a flag or a hidden file names no
            // library.
            (
                with("[build]\nlinks = [\"vendor/-lfoo\"]\n"),
                "put its directory in `lib-dirs` and write the library's name alone",
            ),
            (
                with("[build]\nlinks = [\"vendor/.x\"]\n"),
                "put its directory in `lib-dirs` and write the library's name alone",
            ),
            (
                with("[toolchain.version]\nclang = \"17\"\n"),
                "write conditions such as \">=17\" or \">=19.29, <19.50\"",
            ),
        ];
        for (text, expected) in cases {
            assert_eq!(help(&text).as_deref(), Some(expected), "{text}");
        }
    }

    /// A rule is read with its inputs, command and outputs, and the rules
    /// of `[platform.<OS>.build]` and `[profile.<name>.build]` are added to
    /// `[build]`'s, in that order, for the build they apply to
    /// (`build.md`, "Custom rules").
    ///
    /// Mutation: replace `[build]`'s rules with a layer's, read a layer
    /// that does not apply, or change the order; this test fails.
    #[test]
    fn rules_are_read_and_added_layer_by_layer() {
        let m = read(&with(
            "[[build.rule]]\n\
             inputs = [\"shaders/**/*.glsl\"]\n\
             command = [\"glslc\", \"{in}\", \"-o\", \"{out}\"]\n\
             outputs = [\"{dir}/{stem}.spv\"]\n\
             [[platform.windows.build.rule]]\n\
             inputs = [\"win/*.rc\"]\n\
             command = [\"rc\", \"{in}\"]\n\
             outputs = [\"{stem}.res\"]\n\
             [[platform.linux.build.rule]]\n\
             inputs = [\"linux/*.x\"]\n\
             command = [\"x\", \"{in}\"]\n\
             outputs = [\"{stem}.y\"]\n\
             [[profile.release.build.rule]]\n\
             inputs = [\"data/*.json\"]\n\
             command = [\"pack\", \"{in}\", \"{gendir}\"]\n\
             outputs = [\"{stem}.bin\"]\n",
        ))
        .unwrap()
        .value;
        let first = &m.build.rules[0];
        assert_eq!(first.inputs, [Glob::parse("shaders/**/*.glsl").unwrap()]);
        assert_eq!(
            first
                .command
                .iter()
                .map(|t| t.written.as_str())
                .collect::<Vec<_>>(),
            ["glslc", "{in}", "-o", "{out}"]
        );
        assert_eq!(first.outputs[0].written, "{dir}/{stem}.spv");
        assert_eq!(first.location.line, 4);
        let programs = |os, profile| {
            m.rules(os, profile)
                .iter()
                .map(|r| r.command[0].written.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            programs(Os::Windows, Profile::Release),
            ["glslc", "rc", "pack"]
        );
        assert_eq!(programs(Os::Windows, Profile::Dev), ["glslc", "rc"]);
        assert_eq!(programs(Os::Linux, Profile::Dev), ["glslc", "x"]);
    }

    /// Every case the spec makes an error when the settings are read is
    /// one, a configuration error (exit code 3) at the rule's key
    /// (`build.md`, "Custom rules", "Errors").
    ///
    /// Mutation: accept any one of these cases; this test fails.
    #[test]
    fn a_rule_is_refused_where_the_spec_says() {
        let rule = |inputs: &str, command: &str, outputs: &str| {
            let mut text = String::from("[[build.rule]]\n");
            for (key, value) in [
                ("inputs", inputs),
                ("command", command),
                ("outputs", outputs),
            ] {
                if !value.is_empty() {
                    text.push_str(&format!("{key} = {value}\n"));
                }
            }
            read(&with(&text)).unwrap_err()
        };
        let ok_in = "[\"*.x\"]";
        let ok_cmd = "[\"t\", \"{in}\"]";
        let ok_out = "[\"{stem}.y\"]";
        for (err, why) in [
            (rule("", ok_cmd, ok_out), "has no `inputs`"),
            (rule(ok_in, "", ok_out), "has no `command`"),
            (rule(ok_in, ok_cmd, ""), "has no `outputs`"),
            (
                rule("[]", ok_cmd, ok_out),
                "`inputs` of the rule in Cuno.toml is empty",
            ),
            (
                rule(ok_in, "[]", ok_out),
                "`command` of the rule in Cuno.toml is empty",
            ),
            (
                rule(ok_in, ok_cmd, "[]"),
                "`outputs` of the rule in Cuno.toml is empty",
            ),
            (rule("[\"a//b\"]", ok_cmd, ok_out), "is not a pattern"),
            (
                rule(ok_in, "[\"t\", \"{nope}\"]", ok_out),
                "`{nope}` is not a placeholder",
            ),
            (rule(ok_in, "[\"t\", \"{in\"]", ok_out), "with no `}`"),
            (
                rule(ok_in, ok_cmd, "[\"{in}.y\"]"),
                "cannot be used in an output",
            ),
            (
                rule(ok_in, ok_cmd, "[\"{gendir}/y\"]"),
                "cannot be used in an output",
            ),
            (
                rule(ok_in, ok_cmd, "[\"{depfile}\"]"),
                "cannot be used in an output",
            ),
            (rule(ok_in, ok_cmd, "[\"\"]"), "is empty"),
            (
                rule(ok_in, "[\"\", \"{in}\"]", ok_out),
                "is empty or holds a placeholder",
            ),
            (
                rule(ok_in, "[\"{stem}\", \"{in}\"]", ok_out),
                "is empty or holds a placeholder",
            ),
            (
                rule("[\"C:/x/*.x\"]", ok_cmd, ok_out),
                "starts with a drive",
            ),
            (rule(ok_in, ok_cmd, "[\"../y\"]"), "has `..`"),
            (rule(ok_in, ok_cmd, "[\"C:/y\"]"), "is absolute"),
            (
                rule(ok_in, "[\"t\", \"{out}\"]", "[\"{stem}.h\", \"{stem}.c\"]"),
                "uses `{out}` and has 2 outputs",
            ),
        ] {
            assert!(err.message.contains(why), "{why}: {err}");
            assert!(err.location.as_ref().unwrap().line >= 4, "{why}: {err}");
        }
    }

    /// A key a rule does not know is warned about, as any unknown key is
    /// (`manifest.md`, "Unknown keys"), and the rule is still read.
    #[test]
    fn an_unknown_key_in_a_rule_is_warned_about() {
        let loaded = read(&with(
            "[[build.rule]]\ninputs = [\"*.x\"]\ncommand = [\"t\"]\noutputs = [\"y\"]\nwhen = 1\n",
        ))
        .unwrap();
        assert_eq!(loaded.value.build.rules.len(), 1);
        assert!(
            loaded
                .warnings
                .iter()
                .any(|w| w.message.contains("`build.rule.0.when`")),
            "{:?}",
            loaded.warnings
        );
    }

    /// `allow-build` is read as written, `false` when it is not, and a
    /// value that is not a boolean is an error naming it.
    ///
    /// Mutation: read it as `true` when it is not written, drop it, or
    /// accept a string; this test fails.
    #[test]
    fn allow_build_is_read() {
        let allowed = |entry: &str| {
            read(&with(&format!(
                "[dependencies]\nlib = {{ path = \"lib\"{entry} }}\n"
            )))
            .map(|m| m.value.dependencies["lib"].allow_build)
            .map_err(|e| e.message)
        };
        assert_eq!(allowed(""), Ok(false));
        assert_eq!(allowed(", allow-build = true"), Ok(true));
        assert_eq!(allowed(", allow-build = false"), Ok(false));
        let err = allowed(", allow-build = \"yes\"").unwrap_err();
        assert!(err.contains("dependencies.lib"), "{err}");
    }

    /// Mutation: keep or stop warning about a compiler table under a nested
    /// build table, or accept `catch2` / `doctest`; this test fails.
    #[test]
    fn nested_build_tables_take_only_the_shared_keys() {
        for name in ["msvc", "clang", "clang-cl", "gcc", "safec"] {
            let loaded = read(&with(&format!(
                "[platform.windows.build.{name}]\nflags = [\"x\"]\n"
            )))
            .unwrap();
            assert_eq!(loaded.warnings.len(), 1, "{name}");
            assert!(
                loaded.warnings[0]
                    .message
                    .contains(&format!("platform.windows.build.{name}")),
                "{}",
                loaded.warnings[0].lines()
            );
            assert!(loaded.value.compiler_flags.is_empty());
        }
        for framework in ["catch2", "doctest"] {
            let err = read(&with(&format!("[test]\nframework = \"{framework}\"\n"))).unwrap_err();
            assert!(err.message.contains("is not available yet"), "{err}");
        }
    }

    /// Mutation: warn about `unity` / `precompiled-header` at their defaults,
    /// report an unknown platform once per key inside it, split a quoted key
    /// at its dot, report an error in a later `[[bin]]` at the first, or name
    /// cuno's own types in a message; this test fails.
    #[test]
    fn messages_are_about_what_the_user_wrote() {
        let loaded = read(&with("[build]\nunity = false\nprecompiled-header = \"\"\n")).unwrap();
        assert_eq!(loaded.warnings, []);

        let loaded = read(&with(
            "[platform.\"a.b\".build]\ndefines = [\"X\"]\nnope = 1\n",
        ))
        .unwrap();
        let shown: Vec<String> = loaded.warnings.iter().map(|w| w.lines()).collect();
        assert_eq!(
            shown,
            ["unknown key `platform.\"a.b\"` in Cuno.toml, ignored\n --> Cuno.toml:4:11"]
        );

        let err = read(&with(
            "[[bin]]\nname = \"a\"\n[[bin]]\nsubsystem = \"gui\"\n",
        ))
        .unwrap_err();
        assert_eq!(err.location.unwrap().line, 7);

        for text in [
            with("[build]\nwarnings = []\n"),
            "package = []\n".to_owned(),
            "package = \"x\"\n".to_owned(),
        ] {
            let err = read(&text).unwrap_err();
            assert!(!err.message.contains("Raw"), "{err}");
        }
        let err = read("package = \"x\"\n").unwrap_err();
        assert!(err.message.contains("expected a table"), "{err}");
    }
}
