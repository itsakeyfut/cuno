//! Reading and validating `Cuno.toml`. See `docs/en/specs/manifest.md`.
//!
//! The file is deserialized into raw structs whose fields are all optional,
//! then checked into a [`Manifest`]. Defaults that depend on other settings
//! (the build layering) are applied where the settings are resolved, not
//! here.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use cuno_core::CunoError;
use cuno_toolchain::TargetOs;
use cuno_toolchain::compiler::CompilerKind;
use cuno_toolchain::flags::{
    Hardening, Lang, Linker, OptLevel, Runtime, Standard, Subsystem, Warnings,
};
use cuno_toolchain::select::{Constraints, VersionReq};
use serde::Deserialize;

use crate::glob::Glob;
use crate::read::{Doc, key};
use crate::rule::{Placeholder, Rule, Template, output_error};
use crate::{ConfigError, ConfigWarning, LocatedDir, resolve_path};

mod dependency;

pub use dependency::{
    Dependency, DependencyKey, DependencyRefusal, DependencySource, GitReference,
    NOT_YET_DEPENDENCY_KEYS, dependency_value_refusal, version_requirement,
};

/// A value read from a file, with the warnings reported while reading it.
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
    /// `[toolchain] compiler`, as written; validated where the compiler is
    /// selected, since a name a higher layer overrides is not an error.
    pub compiler: Option<String>,
    /// A member's workspace's `[workspace.toolchain] compiler`, below its
    /// own (`docs/en/specs/manifest.md`, "Inherited settings").
    pub workspace_compiler: Option<String>,
    /// Its base's `[toolchain] compiler`, below the workspace's
    /// (`docs/en/specs/manifest.md`, "Shared base (`[base]`)").
    pub base_compiler: Option<String>,
    /// Its base's file, as messages show it.
    pub base_file: Option<PathBuf>,
    /// `[toolchain.version]` for the compilers cuno builds with, over the
    /// workspace's for a member.
    pub constraints: Constraints,
    /// `[build] target-dir`, resolved against the project root.
    pub target_dir: Option<LocatedDir>,
    /// `[build]`.
    pub build: BuildTable,
    /// `[build.<compiler>] flags`.
    pub compiler_flags: BTreeMap<CompilerName, Vec<String>>,
    /// A member's workspace's `[workspace.build]`, the first layer; `None`
    /// outside a workspace (`docs/en/specs/manifest.md`, "Inherited
    /// settings").
    pub workspace_build: Option<BuildTable>,
    /// A member's workspace's `[workspace.build.<compiler>] flags`.
    pub workspace_compiler_flags: BTreeMap<CompilerName, Vec<String>>,
    /// `[platform.<OS>.build]`.
    pub platform: BTreeMap<Os, BuildTable>,
    /// `[profile.<name>.build]`.
    pub profile_build: BTreeMap<Profile, BuildTable>,
    /// A member's workspace's `[workspace.profile.<name>.build]`, the layer
    /// below the member's own `[profile.<name>.build]`
    /// (`docs/en/specs/manifest.md`, "Inherited settings").
    pub workspace_profile_build: BTreeMap<Profile, BuildTable>,
    /// `[profile.<name>]`, with a member's workspace's
    /// `[workspace.profile.<name>]` under it.
    pub profiles: BTreeMap<Profile, ProfileTable>,
    /// The profiles this `Cuno.toml` writes itself, which a dependency's
    /// build does not use; a workspace's are not among them.
    pub written_profiles: BTreeSet<Profile>,
    /// A member's workspace's root; `None` outside a workspace. A
    /// dependency in the root's workspace takes its profile layer.
    pub workspace_root: Option<PathBuf>,
    /// `[[bin]]`; `None` when none is written, so executables are found
    /// automatically (`build.md`).
    pub bins: Option<Vec<Bin>>,
    /// `[dependencies]`, by name (`docs/en/specs/dependencies.md`, "Using
    /// cuno-format packages from Git / URL / path").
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
    /// `hardening`.
    pub hardening: Option<Hardening>,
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
    /// `linker`.
    pub linker: Option<Linker>,
    /// `exceptions`.
    pub exceptions: Option<bool>,
    /// `rtti`.
    pub rtti: Option<bool>,
    /// `[[build.rule]]`, in the order written; the layers' rules are added
    /// to `[build]`'s (`build.md`, "Custom rules").
    pub rules: Vec<Rule>,
    /// `precompiled-header`, resolved against the package root, or empty
    /// for `""`, which names none; a later layer's overrides.
    pub precompiled_header: Option<PathBuf>,
    /// `unity`: whether the body is compiled in batches; a later layer's
    /// overrides.
    pub unity: Option<bool>,
    /// `unity-exclude`: patterns of sources left out of the batches, each
    /// with the root it is matched from; a later layer's are appended.
    pub unity_exclude: Option<Vec<UnityExclude>>,
}

/// A `unity-exclude` pattern and where it is matched from: the package's
/// root, or the workspace's when written in `[workspace.build]`, as every
/// path in a workspace's table is (`docs/en/specs/build.md`, "Build
/// settings").
#[derive(Clone, Debug, PartialEq)]
pub struct UnityExclude {
    /// The pattern.
    pub pattern: Glob,
    /// The workspace's root, for a pattern written in `[workspace.build]`;
    /// `None` for one the package wrote, matched from its own root.
    pub workspace_root: Option<PathBuf>,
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
    /// `sanitize`; `Some` of an empty list when a layer writes `[]`, which
    /// clears what an earlier one asked for.
    pub sanitize: Option<cuno_toolchain::flags::Sanitizers>,
    /// `coverage`.
    pub coverage: Option<bool>,
    /// `inherits`: the profile this one builds on; only a custom profile
    /// has one.
    pub inherits: Option<Profile>,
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

/// Whether `name` is a clang-tidy check name `allow`, `warn` and `deny`
/// take: a `*` allowed, and nothing that would break the `.clang-tidy`
/// written from it (`docs/en/specs/dev-tools.md`, "allow / warn / deny").
pub fn check_name(name: &str) -> bool {
    // A leading `-` would turn a name into its negation.
    name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '*')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '*'))
}

/// The first key or string in `[fmt.clang-format]` that would break the
/// `.clang-format` written from it, as its path and why: a key that is not a
/// clang-format option name (a letter, then letters and digits), or a
/// string with a control character (`docs/en/specs/dev-tools.md`,
/// "`[fmt]`"). Whether the option and its value are valid is for
/// clang-format to decide.
pub fn unreadable_by_clang_format(path: &str, table: &toml::Table) -> Option<(String, String)> {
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

/// `key` as one part of a dotted TOML path: bare when TOML would read it
/// as a bare key, else quoted, so the location is found whatever the key holds.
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
    /// A member's workspace's `[workspace.fmt] exclude`.
    pub workspace_exclude: Option<RootedExclude>,
    /// `[fmt.clang-format]`, passed to clang-format as written.
    pub clang_format: toml::Table,
}

/// `exclude` patterns written in a workspace's table, matched against the
/// path from its root (`docs/en/specs/manifest.md`, "Inherited settings").
#[derive(Clone, Debug, PartialEq)]
pub struct RootedExclude {
    /// The workspace's root.
    pub root: PathBuf,
    /// The patterns.
    pub patterns: Vec<Glob>,
}

impl Default for Fmt {
    fn default() -> Fmt {
        Fmt {
            style: FmtStyle::Cuno,
            indent_width: None,
            column_limit: None,
            use_tabs: None,
            exclude: Vec::new(),
            workspace_exclude: None,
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
    /// `rules`: coding rules whose checks are errors, the workspace's
    /// first.
    pub rules: Vec<LintRule>,
    /// `exclude`: patterns of files not to analyse.
    pub exclude: Vec<Glob>,
    /// A member's workspace's `[workspace.lint] exclude`.
    pub workspace_exclude: Option<RootedExclude>,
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
            rules: Vec::new(),
            exclude: Vec::new(),
            workspace_exclude: None,
            check_options: BTreeMap::new(),
        }
    }
}

/// What a workspace's root gives its members: its `[workspace.build]`,
/// `[workspace.build.<compiler>]`, `[workspace.toolchain]`,
/// `[workspace.fmt]` and `[workspace.lint]`, checked as a member's tables
/// are, paths resolved from its root (`docs/en/specs/manifest.md`,
/// "Inherited settings").
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Inherited {
    root: PathBuf,
    /// `[workspace.package]`, checked, as written.
    package: BTreeMap<&'static str, String>,
    /// `[workspace.dependencies]`, paths resolved from the root.
    dependencies: BTreeMap<String, Dependency>,
    build: BuildTable,
    compiler_flags: BTreeMap<CompilerName, Vec<String>>,
    compiler: Option<String>,
    /// The base's `[toolchain] compiler`, below the workspace's own.
    base_compiler: Option<String>,
    /// The base's file, as messages show it.
    base_file: Option<PathBuf>,
    constraints: Constraints,
    fmt: FmtLayer,
    lint: LintLayer,
    /// `[workspace.profile.<name>]`, checked.
    profiles: BTreeMap<Profile, ProfileTable>,
    /// `[workspace.profile.<name>.build]`.
    profile_build: BTreeMap<Profile, BuildTable>,
}

impl Inherited {
    /// `workspace`'s tables laid over `base`'s, which are the layers just
    /// below them (`docs/en/specs/manifest.md`, "Inherited settings"): a
    /// value written wins, lists follow the base's.
    fn over(base: Inherited, workspace: Inherited) -> Inherited {
        let constraints = constraints_over(Some(&base), workspace.constraints);
        let build = table_over(&base.build, workspace.build);
        let fmt = workspace.fmt.over(&base.fmt);
        let lint = workspace.lint.over(&base.lint);
        let mut compiler_flags = base.compiler_flags;
        for (name, flags) in workspace.compiler_flags {
            compiler_flags.entry(name).or_default().extend(flags);
        }
        Inherited {
            build,
            compiler_flags,
            base_compiler: base.base_compiler,
            base_file: base.base_file,
            constraints,
            fmt,
            lint,
            ..workspace
        }
    }

    /// The base's `[toolchain] compiler`.
    pub fn base_compiler(&self) -> Option<&str> {
        self.base_compiler.as_deref()
    }

    /// The base's file, as messages show it.
    pub fn base_file(&self) -> Option<&Path> {
        self.base_file.as_deref()
    }

    /// `[workspace.toolchain] compiler`.
    pub fn compiler(&self) -> Option<&str> {
        self.compiler.as_deref()
    }

    /// `[workspace.toolchain.version]`.
    pub fn constraints(&self) -> &Constraints {
        &self.constraints
    }
}

impl FmtLayer {
    /// This layer over `base`: a value written wins, `[fmt.clang-format]`
    /// key by key; `exclude` is this one's.
    fn over(self, base: &FmtLayer) -> FmtLayer {
        let mut clang_format = base.clang_format.clone();
        clang_format.extend(self.clang_format);
        FmtLayer {
            style: self.style.or(base.style),
            indent_width: self.indent_width.or(base.indent_width),
            column_limit: self.column_limit.or(base.column_limit),
            use_tabs: self.use_tabs.or(base.use_tabs),
            exclude: self.exclude,
            clang_format,
        }
    }
}

impl LintLayer {
    /// This layer over `base`: `preset` written wins, the lists follow the
    /// base's, `check-options` option by option; `exclude` is this one's.
    fn over(self, base: &LintLayer) -> LintLayer {
        let after = |base: &[String], own: Vec<String>| -> Vec<String> {
            base.iter().cloned().chain(own).collect()
        };
        let mut check_options = base.check_options.clone();
        for (check, options) in self.check_options {
            check_options.entry(check).or_default().extend(options);
        }
        LintLayer {
            preset: self.preset.or(base.preset),
            allow: after(&base.allow, self.allow),
            warn: after(&base.warn, self.warn),
            deny: after(&base.deny, self.deny),
            rules: base.rules.iter().copied().chain(self.rules).collect(),
            exclude: self.exclude,
            check_options,
        }
    }
}

/// `own`, a build table, laid over `base`, the layer below it, as
/// `build_settings` layers them: single values overridden, lists appended.
fn table_over(base: &BuildTable, own: BuildTable) -> BuildTable {
    // Every field named, so a key added to `[build]` does not compile
    // until it is layered here too.
    let BuildTable {
        warnings,
        warnings_as_errors,
        hardening,
        defines,
        include_dirs,
        links,
        lib_dirs,
        link_flags,
        runtime,
        linker,
        exceptions,
        rtti,
        rules,
        precompiled_header,
        unity,
        unity_exclude,
    } = own;
    let list = |base: &Option<Vec<String>>, own: Option<Vec<String>>| match (base, own) {
        (None, own) => own,
        (Some(base), own) => Some(
            base.iter()
                .cloned()
                .chain(own.into_iter().flatten())
                .collect(),
        ),
    };
    let paths = |base: &Option<Vec<PathBuf>>, own: Option<Vec<PathBuf>>| match (base, own) {
        (None, own) => own,
        (Some(base), own) => Some(
            base.iter()
                .cloned()
                .chain(own.into_iter().flatten())
                .collect(),
        ),
    };
    BuildTable {
        warnings: warnings.or(base.warnings),
        warnings_as_errors: warnings_as_errors.or(base.warnings_as_errors),
        hardening: hardening.or(base.hardening),
        defines: list(&base.defines, defines),
        include_dirs: paths(&base.include_dirs, include_dirs),
        links: list(&base.links, links),
        lib_dirs: paths(&base.lib_dirs, lib_dirs),
        link_flags: list(&base.link_flags, link_flags),
        runtime: runtime.or(base.runtime),
        linker: linker.or(base.linker),
        exceptions: exceptions.or(base.exceptions),
        rtti: rtti.or(base.rtti),
        rules: base.rules.iter().cloned().chain(rules).collect(),
        precompiled_header: precompiled_header.or_else(|| base.precompiled_header.clone()),
        unity: unity.or(base.unity),
        unity_exclude: match (&base.unity_exclude, unity_exclude) {
            (None, own) => own,
            (Some(base), own) => Some(
                base.iter()
                    .cloned()
                    .chain(own.into_iter().flatten())
                    .collect(),
            ),
        },
    }
}

/// A `[fmt]` table as written, before it is laid over another.
#[derive(Clone, Debug, Default, PartialEq)]
struct FmtLayer {
    style: Option<FmtStyle>,
    indent_width: Option<u32>,
    column_limit: Option<u32>,
    use_tabs: Option<bool>,
    exclude: Vec<Glob>,
    clang_format: toml::Table,
}

/// A `[lint]` table as written, before it is laid over another.
#[derive(Clone, Debug, Default, PartialEq)]
struct LintLayer {
    preset: Option<LintPreset>,
    allow: Vec<String>,
    warn: Vec<String>,
    deny: Vec<String>,
    rules: Vec<LintRule>,
    exclude: Vec<Glob>,
    check_options: BTreeMap<String, BTreeMap<String, String>>,
}

/// `[test]`.
#[derive(Clone, Debug, PartialEq)]
pub struct Test {
    /// `framework`.
    pub framework: Framework,
    /// Where `framework` is written, when it is: reported as the origin of
    /// a framework fetched for the tests.
    pub location: Option<crate::Location>,
    /// `timeout`: how many seconds one test may run before it is stopped,
    /// `0` for no limit (`docs/en/specs/testing.md`, "Execution").
    pub timeout: u64,
    /// `isolation`.
    pub isolation: Isolation,
}

/// `[test] timeout` when it is not written.
pub const DEFAULT_TEST_TIMEOUT: u64 = 60;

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
    }
);
/// The name `[build.<compiler>]` and `[toolchain.version]` use for each
/// compiler cuno can build with: the one place a compiler kind is mapped to
/// the names `Cuno.toml` is read with.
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
    /// The compiler cuno builds with by this name: the inverse of
    /// `From<CompilerKind>`, so a name's settings are read for exactly the
    /// compilers cuno can use.
    pub fn kind(self) -> CompilerKind {
        match self {
            CompilerName::Msvc => CompilerKind::Msvc,
            CompilerName::Clang => CompilerKind::Clang,
            CompilerName::ClangCl => CompilerKind::ClangCl,
            CompilerName::Gcc => CompilerKind::Gcc,
            CompilerName::AppleClang => CompilerKind::AppleClang,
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
            | CompilerName::Gcc => self,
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

/// A profile, by its name: `dev`, `release`, or one a `Cuno.toml` defines
/// with `inherits` (`docs/en/specs/build.md`, "Profiles"). A build in a
/// workspace has one profile, which each member defines for itself, so
/// what a profile sets is read from each package's manifest, not from here.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Profile(&'static str);

impl Profile {
    /// The default.
    pub const DEV: Profile = Profile("dev");
    /// `--release`.
    pub const RELEASE: Profile = Profile("release");
    /// The profiles every package has.
    pub const BUILT_IN: [Profile; 2] = [Profile::DEV, Profile::RELEASE];

    /// The profile named `name`, whether or not a manifest defines it
    /// ([`Manifest::has_profile`] asks that). A custom name is leaked to
    /// keep `Profile` `Copy`, which every build step is handed: once per
    /// call, bounded by the profile names one run reads, and harmless to
    /// repeat, as profiles compare by their text.
    pub fn named(name: &str) -> Profile {
        Profile::BUILT_IN
            .into_iter()
            .find(|p| p.0 == name)
            .unwrap_or_else(|| Profile(Box::leak(name.to_owned().into_boxed_str())))
    }

    /// The name, as `Cuno.toml` and `--profile` write it.
    pub fn as_str(self) -> &'static str {
        self.0
    }

    /// Whether this is `dev` or `release`.
    pub fn is_built_in(self) -> bool {
        Profile::BUILT_IN.contains(&self)
    }
}

/// The names a custom profile cannot take, compared without regard to
/// case, as Windows' and macOS's file systems compare them: those cuno
/// writes directly in the output directory, which is where a profile
/// builds, then those Windows lets no file take (`docs/en/specs/build.md`,
/// "Profiles"). The tests `a_profile_s_directory_is_its_own` (cuno-build)
/// and `the_ide_directory_is_reserved_from_profiles` (cuno-cli) check that
/// the first part matches the directories cuno writes.
pub const RESERVED_PROFILE_NAMES: [&str; 27] = [
    "debug", "release", "recipes", "ide", "cross", "con", "prn", "aux", "nul", "com1", "com2",
    "com3", "com4", "com5", "com6", "com7", "com8", "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5",
    "lpt6", "lpt7", "lpt8", "lpt9",
];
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
    /// One of `[lint] rules`: a coding rule a team enforces by name
    /// (`docs/en/specs/dev-tools.md`, "rules"). Which clang-tidy checks
    /// check it is `cuno-tools`' to say.
    LintRule {
        /// No owning raw pointers.
        NoOwningRawPointers = "no-owning-raw-pointers",
        /// No `malloc` and `free`.
        NoMalloc = "no-malloc",
        /// `make_unique` and `make_shared`.
        SmartPointerFactories = "smart-pointer-factories",
        /// No C-style casts.
        NoCCasts = "no-c-casts",
        /// No C arrays.
        NoCArrays = "no-c-arrays",
        /// No pointer arithmetic.
        NoPointerArithmetic = "no-pointer-arithmetic",
        /// `nullptr`, `override` and `using`.
        ModernSyntax = "modern-syntax",
        /// No unsafe standard functions.
        NoUnsafeFunctions = "no-unsafe-functions",
        /// No subscripts or pointer arithmetic on raw buffers.
        NoUnsafeBuffers = "no-unsafe-buffers",
        /// No global objects whose constructors or destructors run code.
        NoGlobalConstructors = "no-global-constructors",
        /// No implicit `float` to `double` promotion.
        NoDoublePromotion = "no-double-promotion",
        /// No copies where a reference does.
        NoNeedlessCopies = "no-needless-copies",
        /// No implicit conversion that may lose a value.
        NoNarrowing = "no-narrowing",
    }
);

impl LintRule {
    /// Whether the rule's checks look at C++ alone: clang-tidy does not run
    /// them on C files, so in a C package the rule would check nothing.
    pub fn cxx_only(self) -> bool {
        match self {
            LintRule::NoOwningRawPointers
            | LintRule::NoMalloc
            | LintRule::SmartPointerFactories
            | LintRule::NoCCasts
            | LintRule::NoCArrays
            | LintRule::NoPointerArithmetic
            | LintRule::ModernSyntax
            | LintRule::NoGlobalConstructors
            | LintRule::NoNeedlessCopies => true,
            LintRule::NoUnsafeFunctions
            | LintRule::NoUnsafeBuffers
            | LintRule::NoDoublePromotion
            | LintRule::NoNarrowing => false,
        }
    }
}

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
        /// GoogleTest, fetched through its recipe.
        GoogleTest = "googletest",
        /// Catch2, fetched through its recipe.
        Catch2 = "catch2",
        /// doctest, fetched through its recipe, with its implementation and
        /// `main` provided by cuno.
        Doctest = "doctest",
    }
);

choices!(
    /// `[test] isolation`: how tests are run (`docs/en/specs/testing.md`,
    /// "Execution").
    Isolation {
        /// One test to a process.
        Process = "process",
        /// Several tests in turn in one process.
        Batch = "batch",
    }
);

impl Default for Test {
    fn default() -> Test {
        Test {
            framework: Framework::Cuno,
            location: None,
            timeout: DEFAULT_TEST_TIMEOUT,
            isolation: Isolation::Process,
        }
    }
}

// ---- the file as written ----

/// Every profile, the `.build` tables written in one file, and the names
/// that file writes: what `Check::profiles` reads.
type Profiles = (
    BTreeMap<Profile, ProfileTable>,
    BTreeMap<Profile, BuildTable>,
    BTreeSet<Profile>,
);

#[derive(Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
#[serde(expecting = "a table")]
struct RawManifest {
    base: Option<RawBase>,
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
pub(crate) struct RawFmt {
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
pub(crate) struct RawLint {
    preset: Option<String>,
    allow: Option<Vec<String>>,
    warn: Option<Vec<String>>,
    deny: Option<Vec<String>>,
    rules: Option<Vec<String>>,
    exclude: Option<Vec<String>>,
    check_options: Option<BTreeMap<String, toml::Table>>,
}

#[derive(Deserialize, Default)]
#[serde(expecting = "a table")]
struct RawPackage {
    name: Option<Inheritable>,
    version: Option<Inheritable>,
    #[serde(rename = "c-std")]
    c_std: Option<Inheritable>,
    #[serde(rename = "cxx-std")]
    cxx_std: Option<Inheritable>,
    description: Option<Inheritable>,
    license: Option<Inheritable>,
}

/// A `[package]` value as written: a string, or `{ workspace = true }`,
/// taking the workspace's (`docs/en/specs/manifest.md`, "Inherited
/// settings").
#[derive(Debug)]
enum Inheritable {
    Written(String),
    /// `workspace = <bool>`.
    FromWorkspace(bool),
}

impl<'de> Deserialize<'de> for Inheritable {
    fn deserialize<D: serde::Deserializer<'de>>(de: D) -> Result<Inheritable, D::Error> {
        struct Visit;
        impl<'de> serde::de::Visitor<'de> for Visit {
            type Value = Inheritable;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a string, or `{ workspace = true }`")
            }
            fn visit_str<E: serde::de::Error>(self, s: &str) -> Result<Inheritable, E> {
                Ok(Inheritable::Written(s.to_owned()))
            }
            fn visit_map<M: serde::de::MapAccess<'de>>(
                self,
                mut map: M,
            ) -> Result<Inheritable, M::Error> {
                let mut workspace = None;
                while let Some(key) = map.next_key::<String>()? {
                    if key != "workspace" {
                        return Err(serde::de::Error::custom(format!(
                            "`{key}` cannot be written here: a value taken from the workspace is written `{{ workspace = true }}`"
                        )));
                    }
                    workspace = Some(map.next_value::<bool>()?);
                }
                workspace
                    .map(Inheritable::FromWorkspace)
                    .ok_or_else(|| serde::de::Error::custom("expected `{ workspace = true }`"))
            }
        }
        de.deserialize_any(Visit)
    }
}

/// `[base]`, the base settings file a package or a workspace's root names
/// (`docs/en/specs/manifest.md`, "Shared base (`[base]`)").
#[derive(Deserialize, Default)]
#[serde(expecting = "a table")]
pub(crate) struct RawBase {
    git: Option<String>,
    tag: Option<String>,
    rev: Option<String>,
    branch: Option<String>,
    file: Option<String>,
    path: Option<PathBuf>,
}

/// A base settings file from Git, as `[base]` names it
/// (`docs/en/specs/manifest.md`, "Shared base (`[base]`)").
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitBase {
    /// The repository, as written.
    pub url: String,
    /// The `tag`, `rev` or `branch` written for it.
    pub reference: GitReference,
    /// The file in it, a relative path that stays inside it.
    pub file: PathBuf,
}

/// The source of the file for a base from Git: fetched into the cache and
/// recorded in `Cuno.lock`, by a crate that may fetch
/// (`docs/en/specs/manifest.md`, "Fetching and recording").
pub trait BaseFiles {
    /// The file of `base`, named by the `Cuno.toml` in `dir`, beside which
    /// `Cuno.lock` records it.
    fn file(&self, base: &GitBase, dir: &Path) -> Result<PathBuf, ConfigError>;
}

/// A source that gives no base from Git, for reading a `Cuno.toml` that
/// cannot name one, such as a recipe's or a base's own.
pub struct NoBases;

impl BaseFiles for NoBases {
    fn file(&self, base: &GitBase, _: &Path) -> Result<PathBuf, ConfigError> {
        Err(ConfigError {
            message: format!("a base from Git ({}) cannot be read here", base.url),
            location: None,
            help: None,
            quoted: Vec::new(),
        })
    }
}

/// A base settings file: only the tables a base may hold.
#[derive(Deserialize, Default)]
#[serde(expecting = "a table")]
struct RawBaseFile {
    build: Option<RawBuild>,
    toolchain: Option<RawToolchain>,
    fmt: Option<RawFmt>,
    lint: Option<RawLint>,
}

/// `[workspace.package]`, the values a member may take key by key.
#[derive(Deserialize, Default)]
#[serde(expecting = "a table")]
pub(crate) struct RawWorkspacePackage {
    version: Option<String>,
    #[serde(rename = "c-std")]
    c_std: Option<String>,
    #[serde(rename = "cxx-std")]
    cxx_std: Option<String>,
    license: Option<String>,
}

/// The `[package]` keys a member may take from `[workspace.package]`
/// (`docs/en/specs/manifest.md`, "Inherited settings").
const FROM_WORKSPACE: [&str; 4] = ["version", "c-std", "cxx-std", "license"];

#[derive(Deserialize, Default)]
#[serde(expecting = "a table")]
pub(crate) struct RawToolchain {
    compiler: Option<String>,
    version: Option<BTreeMap<String, String>>,
}

/// One struct for every build table: the keys only `[build]` takes are
/// warned about where they appear elsewhere.
#[derive(Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
#[serde(expecting = "a table")]
pub(crate) struct RawBuild {
    warnings: Option<String>,
    warnings_as_errors: Option<bool>,
    hardening: Option<String>,
    defines: Option<Vec<String>>,
    include_dirs: Option<Vec<PathBuf>>,
    links: Option<Vec<String>>,
    lib_dirs: Option<Vec<PathBuf>>,
    link_flags: Option<Vec<String>>,
    runtime: Option<String>,
    linker: Option<String>,
    exceptions: Option<bool>,
    rtti: Option<bool>,
    precompiled_header: Option<PathBuf>,
    unity: Option<bool>,
    unity_exclude: Option<Vec<String>>,
    target_dir: Option<PathBuf>,
    rule: Option<Vec<RawRule>>,
    msvc: Option<RawFlags>,
    clang: Option<RawFlags>,
    #[serde(rename = "clang-cl")]
    clang_cl: Option<RawFlags>,
    gcc: Option<RawFlags>,
}

#[derive(Deserialize, Default)]
#[serde(expecting = "a table")]
struct RawFlags {
    flags: Option<Vec<String>>,
}

/// One `[[build.rule]]` as written.
#[derive(Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
#[serde(expecting = "a table")]
struct RawRule {
    inputs: Option<Vec<String>>,
    command: Option<Vec<String>>,
    commands: Option<Vec<Vec<String>>>,
    outputs: Option<Vec<String>>,
    allow_empty: Option<bool>,
    beside_executables: Option<bool>,
}

#[derive(Deserialize, Default)]
#[serde(expecting = "a table")]
struct RawPlatform {
    build: Option<RawBuild>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
#[serde(expecting = "a table")]
pub(crate) struct RawProfile {
    opt_level: Option<toml::Value>,
    debug_info: Option<bool>,
    debug_assertions: Option<bool>,
    lto: Option<bool>,
    sanitize: Option<Vec<String>>,
    coverage: Option<bool>,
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
    timeout: Option<toml::Value>,
    isolation: Option<String>,
}

/// The keys cuno knows in the table at `parent` of a `Cuno.toml`, a
/// member's or a workspace root's, by the raw type that reads it: what a
/// misspelt key there is compared with (`docs/en/specs/manifest.md`,
/// "Unknown keys"). Empty for a table whose keys are the user's own
/// names, such as `[dependencies]` or `[profile]`.
pub(crate) fn table_keys(parent: &[&str]) -> Vec<&'static str> {
    use crate::read::fields_of;
    // `[workspace.<table>]` holds what a package's `[<table>]` does.
    let (in_workspace, parent) = match parent {
        ["workspace", rest @ ..] if !rest.is_empty() => (true, rest),
        _ => (false, parent),
    };
    // A profile's or a platform's `build` is a build table like `[build]`.
    let parent = match parent {
        ["profile" | "platform", _, rest @ ..] if rest.first() == Some(&"build") => rest,
        _ => parent,
    };
    match parent {
        [] => {
            let mut keys = fields_of::<RawManifest>();
            keys.push("workspace");
            keys
        }
        ["workspace"] => crate::workspace::workspace_keys(),
        ["package"] if in_workspace => fields_of::<RawWorkspacePackage>(),
        ["package"] => fields_of::<RawPackage>(),
        ["base"] => fields_of::<RawBase>(),
        ["toolchain"] => fields_of::<RawToolchain>(),
        ["build"] => fields_of::<RawBuild>(),
        ["build", "msvc" | "clang" | "clang-cl" | "gcc"] => fields_of::<RawFlags>(),
        ["build", "rule", _] => fields_of::<RawRule>(),
        ["platform"] => Os::ALL.iter().map(|(_, name)| *name).collect(),
        ["toolchain", "version"] => CompilerName::ALL.iter().map(|(_, name)| *name).collect(),
        ["platform", _] => fields_of::<RawPlatform>(),
        ["profile", _] => fields_of::<RawProfile>(),
        ["bin", _] => fields_of::<RawBin>(),
        ["lib"] => fields_of::<RawLib>(),
        ["test"] => fields_of::<RawTest>(),
        ["fmt"] => fields_of::<RawFmt>(),
        ["lint"] => fields_of::<RawLint>(),
        ["dependencies", _] => dependency::KNOWN.to_vec(),
        _ => Vec::new(),
    }
}

// ---- reading ----

/// Reads `text` as `Cuno.toml`; `file` is how messages name it, and relative
/// paths resolve against `root`.
pub fn parse_manifest(
    text: &str,
    file: &Path,
    root: &Path,
) -> Result<Loaded<Manifest>, ConfigError> {
    parse(text, file, root, None, &NoBases)
}

/// Reads `text` as a workspace member's `Cuno.toml`, with what its
/// workspace gives it under its own tables (`docs/en/specs/manifest.md`,
/// "Inherited settings").
pub(crate) fn parse_member(
    text: &str,
    file: &Path,
    root: &Path,
    inherited: &Inherited,
    bases: &dyn BaseFiles,
) -> Result<Loaded<Manifest>, ConfigError> {
    parse(text, file, root, Some(inherited), bases)
}

/// Reads `text` as a `Cuno.toml` outside any workspace; `bases` gives the
/// file of a base from Git it names.
pub(crate) fn parse_alone(
    text: &str,
    file: &Path,
    root: &Path,
    bases: &dyn BaseFiles,
) -> Result<Loaded<Manifest>, ConfigError> {
    parse(text, file, root, None, bases)
}

fn parse(
    text: &str,
    file: &Path,
    root: &Path,
    inherited: Option<&Inherited>,
    bases: &dyn BaseFiles,
) -> Result<Loaded<Manifest>, ConfigError> {
    let doc = Doc::parse(text, file)?;
    let (raw, unknown): (RawManifest, _) = doc.deserialize()?;
    let mut check = Check {
        bases,
        doc: &doc,
        root,
        unknown,
        warnings: Vec::new(),
    };
    let manifest = check.manifest(raw, inherited)?;
    let mut warnings = check.warnings;
    warnings.extend(doc.unknowns(&check.unknown, table_keys));
    warnings.sort_by_key(|w| w.location.as_ref().map(|l| (l.line, l.column)));
    Ok(Loaded {
        value: manifest,
        warnings,
    })
}

/// The tables of a workspace's root its members inherit, checked as a
/// member's are, at their places in `doc` and with paths resolved from
/// `root`; `unknown` are the root's keys nothing read, returned among the
/// warnings. A custom rule is refused (`docs/en/specs/manifest.md`,
/// "Inherited settings").
#[allow(clippy::too_many_arguments)]
pub(crate) fn read_inherited(
    doc: &Doc<'_>,
    root: &Path,
    bases: Option<&dyn BaseFiles>,
    unknown: Vec<String>,
    base: Option<RawBase>,
    package: Option<RawWorkspacePackage>,
    dependencies: Option<BTreeMap<String, toml::Value>>,
    build: Option<RawBuild>,
    toolchain: Option<RawToolchain>,
    fmt: Option<RawFmt>,
    lint: Option<RawLint>,
    profile: Option<BTreeMap<String, RawProfile>>,
) -> Result<(Inherited, Vec<ConfigWarning>), ConfigError> {
    let mut check = Check {
        doc,
        root,
        bases: bases.unwrap_or(&NoBases),
        unknown,
        warnings: Vec::new(),
    };
    let package = check.workspace_package(package.unwrap_or_default())?;
    let mut checked = BTreeMap::new();
    for (name, dependency) in dependencies.unwrap_or_default() {
        let parsed = check.dependency("workspace.dependencies", &name, dependency)?;
        checked.insert(name, parsed);
    }
    let mut build = build.unwrap_or_default();
    if build.rule.is_some() {
        return Err(doc.error(
            "workspace.build.rule",
            format!(
                "custom rules cannot be written in [workspace.build] ({})",
                doc.file.display()
            ),
            Some("write it in the member's [[build.rule]]".to_owned()),
        ));
    }
    if build.target_dir.take().is_some() {
        check.ignored(
            "workspace.build.target-dir",
            "a workspace's output directory is `target-dir` in its .cuno/config.toml",
        );
    }
    let compiler_flags = compiler_flags(&mut build);
    let build = check.build_table("workspace.build", build)?;
    let toolchain = toolchain.unwrap_or_default();
    let constraints = check.constraints("workspace.toolchain", toolchain.version)?;
    let fmt = check.fmt_layer("workspace.fmt", fmt.unwrap_or_default())?;
    let lint = check.lint_layer("workspace.lint", lint.unwrap_or_default())?;
    let (profiles, profile_build, _) =
        check.profiles("workspace.profile", profile.unwrap_or_default(), None)?;
    // Read only when the workspace is: finding out whether a directory is
    // one fetches nothing.
    let base = (base.filter(|_| bases.is_some()))
        .map(|named| check.base("base", named))
        .transpose()?;
    let mut warnings = check.warnings;
    warnings.extend(doc.unknowns(&check.unknown, table_keys));
    warnings.sort_by_key(|w| w.location.as_ref().map(|l| (l.line, l.column)));
    // Its own `unity-exclude` is matched from its root, as every path in
    // its tables is; a base's, which holds no paths, stays the package's
    // (`docs/en/specs/build.md`, "Build settings").
    let mut build = build;
    for exclude in build.unity_exclude.iter_mut().flatten() {
        exclude.workspace_root = Some(root.to_owned());
    }
    let own = Inherited {
        root: root.to_owned(),
        package,
        dependencies: checked,
        build,
        compiler_flags,
        compiler: toolchain.compiler,
        base_compiler: None,
        base_file: None,
        constraints,
        fmt,
        lint,
        profiles,
        profile_build,
    };
    // Its base's tables are the layers just below its own.
    let inherited = match base {
        Some(base) => Inherited::over(base, own),
        None => own,
    };
    Ok((inherited, warnings))
}

/// Reads `text`, a base settings file in `dir` that messages call `file`: its
/// `[build]`, `[build.<compiler>]`, `[toolchain]`, `[fmt]` and `[lint]`,
/// checked as a package's are; any other table, a key holding a path, and
/// a custom rule are refused at their places (`docs/en/specs/manifest.md`,
/// "What a base can hold").
pub(crate) fn read_base(
    text: &str,
    file: &Path,
    dir: &Path,
) -> Result<(Inherited, Vec<ConfigWarning>), ConfigError> {
    let doc = Doc::parse(text, file)?;
    let (raw, unknown): (RawBaseFile, Vec<String>) = doc.deserialize()?;
    let refused = |path: &str| {
        doc.error(
            path,
            format!("`{path}` cannot be written in a base ({})", file.display()),
            Some(
                "a base holds [build], [build.<compiler>], [toolchain], [fmt] and [lint], with no path and no rule; write it in the project's Cuno.toml"
                    .to_owned(),
            ),
        )
    };
    const TABLES: [&str; 4] = ["build", "toolchain", "fmt", "lint"];
    if let Some(top) = (unknown.iter())
        .map(|path| path.split('.').next().unwrap_or_default())
        .find(|top| !TABLES.contains(top))
    {
        return Err(refused(top));
    }
    let mut build = raw.build.unwrap_or_default();
    let (fmt, lint) = (raw.fmt.unwrap_or_default(), raw.lint.unwrap_or_default());
    for (path, written) in [
        ("build.include-dirs", build.include_dirs.is_some()),
        ("build.lib-dirs", build.lib_dirs.is_some()),
        ("build.target-dir", build.target_dir.is_some()),
        ("build.rule", build.rule.is_some()),
        ("fmt.exclude", fmt.exclude.is_some()),
        ("lint.exclude", lint.exclude.is_some()),
    ] {
        if written {
            return Err(refused(path));
        }
    }
    let mut check = Check {
        doc: &doc,
        root: dir,
        // A base names no base.
        bases: &NoBases,
        unknown,
        warnings: Vec::new(),
    };
    let compiler_flags = compiler_flags(&mut build);
    let build = check.build_table("build", build)?;
    let toolchain = raw.toolchain.unwrap_or_default();
    let constraints = check.constraints("toolchain", toolchain.version)?;
    let fmt = check.fmt_layer("fmt", fmt)?;
    let lint = check.lint_layer("lint", lint)?;
    let mut warnings = check.warnings;
    warnings.extend(doc.unknowns(&check.unknown, table_keys));
    warnings.sort_by_key(|w| w.location.as_ref().map(|l| (l.line, l.column)));
    Ok((
        Inherited {
            root: dir.to_owned(),
            package: BTreeMap::new(),
            dependencies: BTreeMap::new(),
            build,
            compiler_flags,
            compiler: None,
            base_compiler: toolchain.compiler,
            base_file: Some(file.to_owned()),
            constraints,
            fmt,
            lint,
            // A base holds no profiles (`docs/en/specs/manifest.md`,
            // "What a base can hold").
            profiles: BTreeMap::new(),
            profile_build: BTreeMap::new(),
        },
        warnings,
    ))
}

/// `written`, a path relative to the file messages call `file`, as
/// messages show it: relative to the same place, with `.` and `..`
/// resolved but a `..` that leaves that place kept.
fn shown_beside(file: &Path, written: &Path) -> PathBuf {
    use std::path::Component;
    if written.is_absolute() {
        return written.to_owned();
    }
    let mut shown = PathBuf::new();
    for part in (file.parent().unwrap_or(Path::new("")).components()).chain(written.components()) {
        match part {
            Component::CurDir => {}
            Component::ParentDir
                if matches!(shown.components().next_back(), Some(Component::Normal(_))) =>
            {
                shown.pop();
            }
            other => shown.push(other),
        }
    }
    shown
}

/// The `[build.<compiler>] flags` of a build table, taken out of it.
fn compiler_flags(build: &mut RawBuild) -> BTreeMap<CompilerName, Vec<String>> {
    let mut flags = BTreeMap::new();
    for (name, table) in [
        (CompilerName::Msvc, build.msvc.take()),
        (CompilerName::Clang, build.clang.take()),
        (CompilerName::ClangCl, build.clang_cl.take()),
        (CompilerName::Gcc, build.gcc.take()),
    ] {
        if let Some(written) = table.and_then(|f| f.flags) {
            flags.insert(name, written);
        }
    }
    flags
}

/// `[fmt]` over the workspace's `[workspace.fmt]`, if any: a value written
/// wins, `[fmt.clang-format]` key by key; the workspace's `exclude` stays
/// apart, matched from its root.
fn fmt_over(inherited: Option<&Inherited>, own: FmtLayer) -> Fmt {
    let empty = FmtLayer::default();
    let layered = own.over(inherited.map_or(&empty, |i| &i.fmt));
    Fmt {
        style: layered.style.unwrap_or(FmtStyle::Cuno),
        indent_width: layered.indent_width,
        column_limit: layered.column_limit,
        use_tabs: layered.use_tabs,
        exclude: layered.exclude,
        workspace_exclude: inherited
            .filter(|i| !i.fmt.exclude.is_empty())
            .map(|i| RootedExclude {
                root: i.root.clone(),
                patterns: i.fmt.exclude.clone(),
            }),
        clang_format: layered.clang_format,
    }
}

/// `[lint]` over the workspace's `[workspace.lint]`, if any: `preset`
/// written wins, `allow`, `warn` and `deny` follow the workspace's, and
/// `check-options` are taken option by option; the workspace's `exclude`
/// stays apart, matched from its root.
fn lint_over(inherited: Option<&Inherited>, own: LintLayer) -> Lint {
    let empty = LintLayer::default();
    let layered = own.over(inherited.map_or(&empty, |i| &i.lint));
    Lint {
        preset: layered.preset.unwrap_or(LintPreset::Recommended),
        allow: layered.allow,
        warn: layered.warn,
        deny: layered.deny,
        rules: layered.rules,
        exclude: layered.exclude,
        workspace_exclude: inherited.filter(|i| !i.lint.exclude.is_empty()).map(|i| {
            RootedExclude {
                root: i.root.clone(),
                patterns: i.lint.exclude.clone(),
            }
        }),
        check_options: layered.check_options,
    }
}

/// `[toolchain.version]` over the workspace's, compiler by compiler.
fn constraints_over(inherited: Option<&Inherited>, own: Constraints) -> Constraints {
    let Some(base) = inherited.map(|i| &i.constraints) else {
        return own;
    };
    // Every field named, so a compiler added does not compile until it is
    // taken over too.
    let Constraints {
        msvc,
        clang,
        clang_cl,
        gcc,
        apple_clang,
    } = own;
    Constraints {
        msvc: msvc.or_else(|| base.msvc.clone()),
        clang: clang.or_else(|| base.clang.clone()),
        clang_cl: clang_cl.or_else(|| base.clang_cl.clone()),
        gcc: gcc.or_else(|| base.gcc.clone()),
        apple_clang: apple_clang.or_else(|| base.apple_clang.clone()),
    }
}

struct Check<'a> {
    doc: &'a Doc<'a>,
    root: &'a Path,
    /// The source of the file for a base from Git.
    bases: &'a dyn BaseFiles,
    /// The dotted paths of keys nothing read; turned into warnings at the end.
    unknown: Vec<String>,
    warnings: Vec<ConfigWarning>,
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
            if !check_name(name) {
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
        prefix: &str,
        written: Option<BTreeMap<String, toml::Table>>,
    ) -> Result<BTreeMap<String, BTreeMap<String, String>>, ConfigError> {
        let mut checks = BTreeMap::new();
        for (check, options) in written.unwrap_or_default() {
            let at = format!("{prefix}.check-options.{}", quoted_key(&check));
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
                        // these three, so the whole file would not be read.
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

    /// The profiles `raw` writes under `at` (`profile`, or
    /// `workspace.profile`), each checked, with a member's workspace's
    /// under them: a member's profile with the name of a workspace profile
    /// is laid over it value by value, and cannot change its `inherits`
    /// (`docs/en/specs/manifest.md`, "Inherited settings"). Returns every
    /// profile, the `.build` tables written here, and the names written
    /// here.
    fn profiles(
        &mut self,
        at: &str,
        raw: BTreeMap<String, RawProfile>,
        inherited: Option<&Inherited>,
    ) -> Result<Profiles, ConfigError> {
        let theirs = inherited.map(|i| &i.profiles);
        let mut profiles = theirs.cloned().unwrap_or_default();
        let mut profile_build = BTreeMap::new();
        let defined: BTreeSet<String> = (raw.keys().cloned())
            .chain(profiles.keys().map(|p| p.as_str().to_owned()))
            .collect();
        let written: BTreeSet<Profile> = raw.keys().map(|n| Profile::named(n)).collect();
        // A name that differs only in case from one the workspace writes
        // involves both files, so the error names both.
        if let Some(inherited) = inherited {
            for name in raw.keys() {
                if let Some(theirs) = (inherited.profiles.keys())
                    .find(|p| p.as_str() != name && p.as_str().eq_ignore_ascii_case(name))
                {
                    let prefix = format!("{at}.{}", key(name));
                    return Err(self.error(
                        &prefix,
                        format!(
                            "`{prefix}` in {} differs from `workspace.profile.{}` in {} only in case; they would build in one directory",
                            self.doc.file.display(),
                            key(theirs.as_str()),
                            inherited.root.join("Cuno.toml").display()
                        ),
                    ));
                }
            }
        }
        // Two passes: `inherits` needs every name defined, so the tables
        // are read borrowed first, and their `build` moved out after.
        for (name, table) in &raw {
            let prefix = format!("{at}.{}", key(name));
            let profile = Profile::named(name);
            let workspace = theirs.and_then(|t| t.get(&profile));
            let inherits = match workspace {
                // `dev` and `release` take no `inherits` wherever written.
                _ if profile.is_built_in() => {
                    self.inherits(&prefix, profile, table.inherits.clone(), &defined)?
                }
                Some(_) if table.inherits.is_some() => {
                    return Err(self.doc.error(
                        &format!("{prefix}.inherits"),
                        format!(
                            "`{name}` is a profile of the workspace, whose `inherits` a member cannot change ({})",
                            self.doc.file.display()
                        ),
                        Some(format!("remove `inherits` from [profile.{}]", key(name))),
                    ));
                }
                Some(theirs) => theirs.inherits,
                None => self.inherits(&prefix, profile, table.inherits.clone(), &defined)?,
            };
            let opt_level =
                self.opt_level(&format!("{prefix}.opt-level"), table.opt_level.clone())?;
            let sanitize = match &table.sanitize {
                None => None,
                Some(names) => Some(
                    cuno_toolchain::flags::Sanitizers::parse(names.iter().map(String::as_str))
                        .map_err(|bad| {
                            let path = format!("{prefix}.sanitize");
                            self.error(
                                &path,
                                format!(
                                    "`{path}` holds \"{bad}\" in {}, which is not one of {}",
                                    self.doc.file.display(),
                                    cuno_toolchain::flags::Sanitizers::names_accepted()
                                        .collect::<Vec<_>>()
                                        .join(", ")
                                ),
                            )
                        })?,
                ),
            };
            let below = workspace.cloned().unwrap_or_default();
            profiles.insert(
                profile,
                ProfileTable {
                    opt_level: opt_level.or(below.opt_level),
                    debug_info: table.debug_info.or(below.debug_info),
                    debug_assertions: table.debug_assertions.or(below.debug_assertions),
                    lto: table.lto.or(below.lto),
                    sanitize: sanitize.or(below.sanitize),
                    coverage: table.coverage.or(below.coverage),
                    inherits,
                },
            );
        }
        for (name, table) in raw {
            if let Some(build) = table.build {
                profile_build.insert(
                    Profile::named(&name),
                    self.nested_build(&format!("{at}.{}.build", key(&name)), build)?,
                );
            }
        }
        for profile in profiles.keys() {
            self.inheritance_ends(at, *profile, &profiles)?;
        }
        self.distinct_in_any_case(at, &profiles)?;
        Ok((profiles, profile_build, written))
    }

    /// `[profile.<name>] inherits`, read: none on `dev` and `release`,
    /// one on every other profile, naming one `Cuno.toml` has or a built-in
    /// one; a custom profile's name checked as well
    /// (`docs/en/specs/build.md`, "Profiles").
    fn inherits(
        &self,
        prefix: &str,
        profile: Profile,
        value: Option<toml::Value>,
        defined: &BTreeSet<String>,
    ) -> Result<Option<Profile>, ConfigError> {
        let file = self.doc.file.display();
        if profile.is_built_in() {
            return match value {
                None => Ok(None),
                Some(_) => Err(self.error(
                    &format!("{prefix}.inherits"),
                    format!(
                        "`{prefix}` cannot have `inherits` in {file}: `{}` is built in",
                        profile.as_str()
                    ),
                )),
            };
        }
        let name = profile.as_str();
        let well_formed = name.starts_with(|c: char| c.is_ascii_alphabetic())
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        if !well_formed {
            return Err(self.error(
                prefix,
                format!(
                    "`{name}` in {file} is not a profile name: it starts with an ASCII letter and holds only ASCII letters, digits, `-` and `_`"
                ),
            ));
        }
        if RESERVED_PROFILE_NAMES
            .iter()
            .any(|r| r.eq_ignore_ascii_case(name))
        {
            return Err(self.error(
                prefix,
                format!(
                    "`{name}` in {file} cannot name a profile: `{}` is reserved for a directory in the output directory",
                    name.to_ascii_lowercase()
                ),
            ));
        }
        let path = format!("{prefix}.inherits");
        let Some(value) = value else {
            return Err(self.error(
                prefix,
                format!("`{prefix}` in {file} has no `inherits`; a custom profile builds on `dev`, `release` or another one"),
            ));
        };
        let Some(parent) = value.as_str() else {
            return Err(self.error(&path, format!("`{path}` in {file} is not a profile name")));
        };
        if parent == name {
            return Err(self.error(&path, format!("`{path}` in {file} names its own profile")));
        }
        let parent = Profile::named(parent);
        if !parent.is_built_in() && !defined.contains(parent.as_str()) {
            return Err(self.error(
                &path,
                format!(
                    "`{path}` in {file} names `{}`, which is not a profile",
                    parent.as_str()
                ),
            ));
        }
        Ok(Some(parent))
    }

    /// That no two profiles differ only in case: they would build in one
    /// directory on Windows and macOS (`docs/en/specs/build.md`,
    /// "Profiles").
    fn distinct_in_any_case(
        &self,
        at: &str,
        profiles: &BTreeMap<Profile, ProfileTable>,
    ) -> Result<(), ConfigError> {
        let names: Vec<&str> = profiles.keys().map(|p| p.as_str()).collect();
        for (i, name) in names.iter().enumerate() {
            if let Some(other) = names[..i].iter().find(|o| o.eq_ignore_ascii_case(name)) {
                let prefix = format!("{at}.{}", key(name));
                return Err(self.error(
                    &prefix,
                    format!(
                        "`{prefix}` in {} differs from `{at}.{}` only in case; they would build in one directory",
                        self.doc.file.display(),
                        key(other)
                    ),
                ));
            }
        }
        Ok(())
    }

    /// That `profile`'s `inherits` reach `dev` or `release` without coming
    /// back to a profile on the way.
    fn inheritance_ends(
        &self,
        table: &str,
        profile: Profile,
        profiles: &BTreeMap<Profile, ProfileTable>,
    ) -> Result<(), ConfigError> {
        let mut seen = vec![profile];
        let mut at = profile;
        while let Some(parent) = profiles.get(&at).and_then(|t| t.inherits) {
            if seen.contains(&parent) {
                let path = format!("{table}.{}.inherits", key(profile.as_str()));
                let chain: Vec<&str> = seen.iter().chain([&parent]).map(|p| p.as_str()).collect();
                return Err(self.error(
                    &path,
                    format!(
                        "`{path}` in {} forms a cycle: {}",
                        self.doc.file.display(),
                        chain.join(" -> ")
                    ),
                ));
            }
            seen.push(parent);
            at = parent;
        }
        Ok(())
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

    /// The base `[base]` names at `at`, read: a file on disk, its path
    /// from this `Cuno.toml`; one from Git is not available yet
    /// (`docs/en/specs/manifest.md`, "Shared base (`[base]`)").
    fn base(&mut self, at: &str, raw: RawBase) -> Result<Inherited, ConfigError> {
        let file = self.doc.file.display().to_string();
        if let Some(url) = raw.git {
            if raw.path.is_some() {
                return Err(self.doc.error(
                    at,
                    format!("`{at}` in {file} names both `git` and `path`"),
                    Some("write one of them".to_owned()),
                ));
            }
            return self.git_base(at, url, raw.tag, raw.rev, raw.branch, raw.file);
        }
        for (key, written) in [
            ("tag", raw.tag.is_some()),
            ("rev", raw.rev.is_some()),
            ("branch", raw.branch.is_some()),
            ("file", raw.file.is_some()),
        ] {
            if written {
                let path = format!("{at}.{key}");
                return Err(self.doc.error(
                    &path,
                    format!("`{path}` in {file} is written only with `git`"),
                    Some(format!("remove `{key}`")),
                ));
            }
        }
        let Some(written) = raw.path.filter(|p| !p.as_os_str().is_empty()) else {
            return Err(self.doc.error(
                at,
                format!("`{at}` in {file} names no base"),
                Some("write `path`, the base file's path from this Cuno.toml".to_owned()),
            ));
        };
        let at_path = format!("{at}.path");
        let path = self.path(&at_path, &written)?;
        if path.is_dir() {
            return Err(self.doc.error(
                &at_path,
                format!(
                    "`{at_path}` in {file} names {}, a directory",
                    path.display()
                ),
                Some("name the base file itself".to_owned()),
            ));
        }
        let text = std::fs::read_to_string(&path).map_err(|e| {
            self.doc.error(
                &at_path,
                format!("cannot read the base {}: {e}", path.display()),
                None,
            )
        })?;
        // Shown as this file is, from where cuno runs.
        let shown = shown_beside(self.doc.file, &written);
        let dir = path.parent().unwrap_or(Path::new("."));
        let (base, warnings) = read_base(&text, &shown, dir)?;
        self.warnings.extend(warnings);
        Ok(base)
    }

    /// A base from Git: its reference and file checked as a dependency's
    /// are, its file given by `bases` and read
    /// (`docs/en/specs/manifest.md`, "Where it can point", "Fetching and
    /// recording").
    #[allow(clippy::too_many_arguments)]
    fn git_base(
        &mut self,
        at: &str,
        url: String,
        tag: Option<String>,
        rev: Option<String>,
        branch: Option<String>,
        named: Option<String>,
    ) -> Result<Inherited, ConfigError> {
        let file = self.doc.file.display().to_string();
        for (key, value) in [
            (DependencyKey::Git, Some(&url)),
            (DependencyKey::Tag, tag.as_ref()),
            (DependencyKey::Rev, rev.as_ref()),
            (DependencyKey::Branch, branch.as_ref()),
        ] {
            let Some(value) = value else { continue };
            if let Some(refusal) = dependency_value_refusal(key, value) {
                let path = format!("{at}.{}", key.as_str());
                return Err(self.doc.error(
                    &path,
                    format!("`{path}` in {file} {}", refusal.said_of(value)),
                    refusal.help(key).map(str::to_owned),
                ));
            }
        }
        let reference = match (tag, rev, branch) {
            (Some(tag), None, None) => GitReference::Tag(tag),
            (None, Some(rev), None) => GitReference::Rev(rev),
            (None, None, Some(branch)) => GitReference::Branch(branch),
            (None, None, None) => GitReference::DefaultBranch,
            _ => {
                return Err(self.doc.error(
                    at,
                    format!("`{at}` in {file} gives more than one of `tag`, `rev` and `branch`"),
                    Some("write at most one of them".to_owned()),
                ));
            }
        };
        // In the repository: relative, and no `..` leaving it.
        let named = PathBuf::from(named.unwrap_or_else(|| "cuno-base.toml".to_owned()));
        let mut depth = 0_i32;
        let inside = !named.as_os_str().is_empty()
            && !named.has_root()
            && named.components().all(|part| match part {
                std::path::Component::Normal(_) => {
                    depth += 1;
                    true
                }
                std::path::Component::CurDir => true,
                std::path::Component::ParentDir => {
                    depth -= 1;
                    depth >= 0
                }
                _ => false,
            });
        if !inside {
            let path = format!("{at}.file");
            return Err(self.doc.error(
                &path,
                format!(
                    "`{path}` in {file} names \"{}\", which is not a file inside the repository",
                    named.display()
                ),
                Some("write a path relative to the repository's top, inside it".to_owned()),
            ));
        }
        let base = GitBase {
            url,
            reference,
            file: named,
        };
        let at_git = format!("{at}.git");
        let path = (self.bases.file(&base, self.root)).map_err(|e| ConfigError {
            location: e
                .location
                .clone()
                .or_else(|| Some(self.doc.locate(&at_git))),
            ..e
        })?;
        let text = std::fs::read_to_string(&path).map_err(|e| {
            self.doc.error(
                &at_git,
                format!(
                    "cannot read the base {} in {}: {e}",
                    base.file.display(),
                    base.url
                ),
                None,
            )
        })?;
        let (base, warnings) = read_base(&text, &path, path.parent().unwrap_or(Path::new(".")))?;
        self.warnings.extend(warnings);
        Ok(base)
    }

    fn path(&self, path: &str, value: &Path) -> Result<PathBuf, ConfigError> {
        resolve_path(value, self.root).map_err(|e| ConfigError {
            location: Some(self.doc.locate(path)),
            ..e
        })
    }

    fn manifest(
        &mut self,
        mut raw: RawManifest,
        inherited: Option<&Inherited>,
    ) -> Result<Manifest, ConfigError> {
        // A package's own base is its lowest layer; a member takes its
        // workspace's (`docs/en/specs/manifest.md`, "Where it can point").
        let base;
        let inherited = match (raw.base.take(), inherited) {
            (Some(_), Some(_)) => {
                return Err(self.doc.error(
                    "base",
                    format!(
                        "`[base]` in {} is a member's; a workspace's base is named in its root",
                        self.doc.file.display()
                    ),
                    Some("move it to the workspace root's Cuno.toml".to_owned()),
                ));
            }
            (Some(named), None) => {
                base = self.base("base", named)?;
                Some(&base)
            }
            (None, inherited) => inherited,
        };
        let package = self.package(raw.package, inherited)?;
        let mut dependencies = BTreeMap::new();
        for (name, dependency) in raw.dependencies.unwrap_or_default() {
            let parsed = match &dependency {
                toml::Value::Table(table) if table.contains_key("workspace") => {
                    self.taken_dependency(&name, table, inherited)?
                }
                _ => self.dependency("dependencies", &name, dependency)?,
            };
            dependencies.insert(name, parsed);
        }
        let toolchain = raw.toolchain.unwrap_or_default();
        let constraints = self.constraints("toolchain", toolchain.version)?;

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
        let compiler_flags = compiler_flags(&mut build);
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

        let (profiles, profile_build, written_profiles) =
            self.profiles("profile", raw.profile.unwrap_or_default(), inherited)?;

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

        let raw_test = raw.test.unwrap_or_default();
        let test = Test {
            timeout: self.test_timeout(raw_test.timeout)?,
            isolation: self
                .choice(
                    "test.isolation",
                    raw_test.isolation,
                    Isolation::parse,
                    Isolation::ALL,
                )?
                .unwrap_or(Isolation::Process),
            ..match raw_test.framework {
                None => Test::default(),
                Some(name) => Test {
                    framework: self
                        .choice(
                            "test.framework",
                            Some(name),
                            Framework::parse,
                            Framework::ALL,
                        )?
                        .unwrap_or(Framework::Cuno),
                    location: Some(self.doc.locate("test.framework")),
                    ..Test::default()
                },
            }
        };

        let fmt = self.fmt_layer("fmt", raw.fmt.unwrap_or_default())?;
        let lint = self.lint_layer("lint", raw.lint.unwrap_or_default())?;
        // A rule of C++ alone checks nothing in a C package
        // (`docs/en/specs/dev-tools.md`, "rules").
        if package.lang == Lang::C
            && let Some(i) = lint.rules.iter().position(|r| r.cxx_only())
        {
            return Err(self.doc.error(
                &format!("lint.rules.{i}"),
                format!(
                    "`lint.rules` in {} has \"{}\", which checks C++ alone, and this package is C",
                    self.doc.file.display(),
                    lint.rules[i].as_str()
                ),
                Some("remove it, or give the package a cxx-std".to_owned()),
            ));
        }

        let is_c = package.lang == Lang::C;
        Ok(Manifest {
            package,
            compiler: toolchain.compiler,
            workspace_compiler: inherited.and_then(|i| i.compiler.clone()),
            base_compiler: inherited.and_then(|i| i.base_compiler.clone()),
            base_file: inherited.and_then(|i| i.base_file.clone()),
            constraints: constraints_over(inherited, constraints),
            target_dir,
            build,
            compiler_flags,
            workspace_build: inherited.map(|i| i.build.clone()),
            workspace_compiler_flags: (inherited.map(|i| i.compiler_flags.clone()))
                .unwrap_or_default(),
            platform,
            profile_build,
            workspace_profile_build: (inherited.map(|i| i.profile_build.clone()))
                .unwrap_or_default(),
            profiles,
            written_profiles,
            workspace_root: inherited.map(|i| i.root.clone()),
            bins,
            dependencies,
            lib,
            test,
            fmt: fmt_over(inherited, fmt),
            lint: {
                let mut lint = lint_over(inherited, lint);
                // A rule of C++ alone that a C package inherits, from its
                // workspace or a base file shared with C++ packages, is left
                // out rather than refused: the package cannot remove it, and
                // it would check nothing there (`dev-tools.md`, "rules").
                if is_c {
                    lint.rules.retain(|rule| !rule.cxx_only());
                }
                lint
            },
        })
    }

    /// A `[fmt]` table, `prefix` its path: `[fmt]` or `[workspace.fmt]`.
    fn fmt_layer(&mut self, prefix: &str, raw: RawFmt) -> Result<FmtLayer, ConfigError> {
        for (key, value) in [
            ("indent-width", raw.indent_width),
            ("column-limit", raw.column_limit),
        ] {
            if value == Some(0) {
                let path = format!("{prefix}.{key}");
                return Err(self.error(
                    &path,
                    format!(
                        "`{path}` is 0 in {}, which is not a width",
                        self.doc.file.display()
                    ),
                ));
            }
        }
        let clang_format = raw.clang_format.unwrap_or_default();
        let at = format!("{prefix}.clang-format");
        if let Some((path, why)) = unreadable_by_clang_format(&at, &clang_format) {
            return Err(self.error(
                &path,
                format!("`{path}` in {} {why}", self.doc.file.display()),
            ));
        }
        Ok(FmtLayer {
            style: self.choice(
                &format!("{prefix}.style"),
                raw.style,
                FmtStyle::parse,
                FmtStyle::ALL,
            )?,
            indent_width: raw.indent_width,
            column_limit: raw.column_limit,
            use_tabs: raw.use_tabs,
            exclude: self.globs(&format!("{prefix}.exclude"), raw.exclude)?,
            clang_format,
        })
    }

    /// A `[lint]` table, `prefix` its path: `[lint]` or `[workspace.lint]`.
    fn lint_layer(&mut self, prefix: &str, raw: RawLint) -> Result<LintLayer, ConfigError> {
        Ok(LintLayer {
            preset: self.choice(
                &format!("{prefix}.preset"),
                raw.preset,
                LintPreset::parse,
                LintPreset::ALL,
            )?,
            allow: self.check_names(&format!("{prefix}.allow"), raw.allow)?,
            warn: self.check_names(&format!("{prefix}.warn"), raw.warn)?,
            deny: self.check_names(&format!("{prefix}.deny"), raw.deny)?,
            rules: (raw.rules.unwrap_or_default().into_iter().enumerate())
                .map(|(i, rule)| {
                    self.choice(
                        &format!("{prefix}.rules.{i}"),
                        Some(rule),
                        LintRule::parse,
                        LintRule::ALL,
                    )
                    .map(|rule| rule.expect("a value was given"))
                })
                .collect::<Result<_, _>>()?,
            exclude: self.globs(&format!("{prefix}.exclude"), raw.exclude)?,
            check_options: self.check_options(prefix, raw.check_options)?,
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

    fn package(
        &mut self,
        raw: Option<RawPackage>,
        inherited: Option<&Inherited>,
    ) -> Result<Package, ConfigError> {
        let Some(raw) = raw else {
            return Err(ConfigError {
                message: format!("{} has no `[package]` table", self.doc.file.display()),
                location: Some(self.doc.locate("package")),
                help: Some("add `[package]` with `name` and `version`".to_owned()),
                quoted: Vec::new(),
            });
        };
        let name = self.taken("name", raw.name, inherited)?;
        let version = self.taken("version", raw.version, inherited)?;
        let c_std = self.taken("c-std", raw.c_std, inherited)?;
        let cxx_std = self.taken("cxx-std", raw.cxx_std, inherited)?;
        let description = self.taken("description", raw.description, inherited)?;
        let license = self.taken("license", raw.license, inherited)?;
        let c_std = self.read_standard("package.c-std", "c-std", &c_std, Lang::C)?;
        let cxx_std = self.read_standard("package.cxx-std", "cxx-std", &cxx_std, Lang::Cxx)?;
        let lang = if c_std.is_some() && cxx_std.is_none() {
            Lang::C
        } else {
            Lang::Cxx
        };
        let missing = |key: &str| {
            self.doc.error(
                "package",
                format!("`package.{key}` is missing in {}", self.doc.file.display()),
                None,
            )
        };
        let name = name.ok_or_else(|| missing("name"))?;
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
        let version_text = version.ok_or_else(|| missing("version"))?;
        let version = self.version("package.version", &version_text)?;
        Ok(Package {
            name,
            version,
            lang,
            c_std,
            cxx_std,
            description,
            license,
        })
    }

    /// `[package] <key>` as written, or the workspace's for `{ workspace =
    /// true }`: only the keys [`FROM_WORKSPACE`] names, and only from a
    /// workspace that sets it (`docs/en/specs/manifest.md`, "Inherited
    /// settings").
    fn taken(
        &self,
        key: &str,
        value: Option<Inheritable>,
        inherited: Option<&Inherited>,
    ) -> Result<Option<String>, ConfigError> {
        let path = format!("package.{key}");
        let file = self.doc.file.display();
        match value {
            None => Ok(None),
            Some(Inheritable::Written(text)) => Ok(Some(text)),
            Some(Inheritable::FromWorkspace(false)) => Err(self.doc.error(
                &path,
                format!("`{path}.workspace` is false in {file}"),
                Some(format!("write the value of `{key}` instead")),
            )),
            Some(Inheritable::FromWorkspace(true)) if !FROM_WORKSPACE.contains(&key) => {
                Err(self.doc.error(
                    &path,
                    format!("`{path}` in {file} cannot be taken from the workspace"),
                    Some("`version`, `c-std`, `cxx-std` and `license` can be".to_owned()),
                ))
            }
            Some(Inheritable::FromWorkspace(true)) => {
                let Some(inherited) = inherited else {
                    return Err(self.doc.error(
                        &path,
                        format!(
                            "`{path}` in {file} is taken from a workspace, and the package is in none"
                        ),
                        Some(format!(
                            "write the value of `{key}`, or list the package in a workspace's `members`"
                        )),
                    ));
                };
                match inherited.package.get(key) {
                    Some(value) => Ok(Some(value.clone())),
                    None => Err(self.doc.error(
                        &path,
                        format!(
                            "`{path}` in {file} is taken from the workspace, whose [workspace.package] does not set it"
                        ),
                        Some(format!(
                            "set `{key}` in [workspace.package] in {}",
                            inherited.root.join(crate::MANIFEST).display()
                        )),
                    )),
                }
            }
        }
    }

    /// `text`, the value at `path`, as a Semantic Versioning version.
    fn version(&self, path: &str, text: &str) -> Result<semver::Version, ConfigError> {
        semver::Version::parse(text).map_err(|e| {
            self.doc.error(
                path,
                format!(
                    "`{path}` \"{text}\" in {} is not a version: {e}",
                    self.doc.file.display()
                ),
                Some("write a Semantic Versioning version, such as \"0.1.0\"".to_owned()),
            )
        })
    }

    /// `[workspace.package]`, each value checked as a member's would be at
    /// its place in the root's file.
    fn workspace_package(
        &self,
        raw: RawWorkspacePackage,
    ) -> Result<BTreeMap<&'static str, String>, ConfigError> {
        if let Some(text) = &raw.version {
            self.version("workspace.package.version", text)?;
        }
        self.read_standard("workspace.package.c-std", "c-std", &raw.c_std, Lang::C)?;
        self.read_standard(
            "workspace.package.cxx-std",
            "cxx-std",
            &raw.cxx_std,
            Lang::Cxx,
        )?;
        let RawWorkspacePackage {
            version,
            c_std,
            cxx_std,
            license,
        } = raw;
        Ok(FROM_WORKSPACE
            .into_iter()
            .zip([version, c_std, cxx_std, license])
            .filter_map(|(key, value)| Some((key, value?)))
            .collect())
    }

    /// `key`, the standard of `lang`'s sources, as written: a standard of
    /// the other language is an error naming the key it belongs to.
    fn read_standard(
        &self,
        path: &str,
        key: &str,
        value: &Option<String>,
        lang: Lang,
    ) -> Result<Option<Standard>, ConfigError> {
        let Some(standard) = self.choice(path, value.clone(), Standard::parse, Standard::ALL)?
        else {
            return Ok(None);
        };
        if standard.lang() != lang {
            return Err(self.doc.error(
                path,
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
        prefix: &str,
        raw: Option<BTreeMap<String, String>>,
    ) -> Result<Constraints, ConfigError> {
        let mut constraints = Constraints::default();
        for (name, text) in raw.unwrap_or_default() {
            let path = format!("{prefix}.version.{}", key(&name));
            let slot = match CompilerName::parse(&name).map(CompilerName::kind) {
                Some(kind) => constraints.slot(kind),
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
            // A linker flag with a path in it (`-L/x`) is not a path to a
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
        // An empty flag means nothing, and clang, reading a link's response
        // file, drops it and leaves its `-Xlinker` without a value
        // (manifest.md, `link-flags`).
        if let Some(i) = raw.link_flags.iter().flatten().position(String::is_empty) {
            let path = format!("{prefix}.link-flags.{i}");
            return Err(self.doc.error(
                &path,
                format!(
                    "`{prefix}.link-flags` in {} has an empty flag",
                    self.doc.file.display()
                ),
                Some("remove it".to_owned()),
            ));
        }
        // `""` names none, and as a layer's value turns off a lower
        // layer's: kept as an empty path, which `Manifest::precompiled_header`
        // reads as none.
        let precompiled_header = match raw.precompiled_header {
            Some(header) if header.as_os_str().is_empty() => Some(PathBuf::new()),
            Some(header) => Some(self.path(&format!("{prefix}.precompiled-header"), &header)?),
            None => None,
        };
        Ok(BuildTable {
            warnings: self.choice(
                &format!("{prefix}.warnings"),
                raw.warnings,
                Warnings::parse,
                Warnings::ALL,
            )?,
            warnings_as_errors: raw.warnings_as_errors,
            hardening: self.choice(
                &format!("{prefix}.hardening"),
                raw.hardening,
                Hardening::parse,
                Hardening::ALL,
            )?,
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
            linker: self.choice(
                &format!("{prefix}.linker"),
                raw.linker,
                Linker::parse,
                Linker::ALL,
            )?,
            exceptions: raw.exceptions,
            rtti: raw.rtti,
            rules: self.rules(&format!("{prefix}.rule"), raw.rule)?,
            precompiled_header,
            unity: raw.unity,
            unity_exclude: raw
                .unity_exclude
                .map(|written| self.globs(&format!("{prefix}.unity-exclude"), Some(written)))
                .transpose()?
                .map(|patterns| {
                    (patterns.into_iter())
                        .map(|pattern| UnityExclude {
                            pattern,
                            workspace_root: None,
                        })
                        .collect()
                }),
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
            // `command`, or `commands` run in order: one of them, and no
            // command in them empty (build.md, "Custom rules", "Several
            // commands"). Each with the key path its errors are shown at.
            let commands: Vec<(String, Vec<String>)> = match (raw.command, raw.commands) {
                (Some(_), Some(_)) => {
                    return Err(self.doc.error(
                        &at,
                        format!("the rule in {file} has both `command` and `commands`"),
                        Some("keep one of them".to_owned()),
                    ));
                }
                (None, None) => {
                    return Err(self.error(&at, format!("the rule in {file} has no `command`")));
                }
                (Some(command), None) => {
                    vec![(format!("{at}.command"), required("command", Some(command))?)]
                }
                (None, Some(commands)) => {
                    if commands.is_empty() {
                        return Err(self.error(
                            &format!("{at}.commands"),
                            format!("`commands` of the rule in {file} is empty"),
                        ));
                    }
                    let mut out = Vec::new();
                    for (j, command) in commands.into_iter().enumerate() {
                        if command.is_empty() {
                            return Err(self.error(
                                &format!("{at}.commands.{j}"),
                                format!(
                                    "command {} of `commands` of the rule in {file} is empty",
                                    j + 1
                                ),
                            ));
                        }
                        out.push((format!("{at}.commands.{j}"), command));
                    }
                    out
                }
            };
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
            let mut parsed_commands = Vec::new();
            for (path, command) in &commands {
                let key = path.strip_prefix(&format!("{at}.")).unwrap_or(path);
                let command = command
                    .iter()
                    .enumerate()
                    .map(|(j, arg)| template(key, j, arg))
                    .collect::<Result<Vec<_>, _>>()?;
                // The program is found before any input is known, so it
                // cannot depend on one, and an empty one names nothing.
                let program = &command[0];
                if program.pieces.is_empty() || program.placeholders().next().is_some() {
                    return Err(self.error(
                        &format!("{path}.0"),
                        format!(
                            "the rule's program \"{}\" in {file} is empty or holds a placeholder",
                            program.written
                        ),
                    ));
                }
                parsed_commands.push((path.clone(), command));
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
                && let Some((path, j)) = parsed_commands.iter().find_map(|(path, command)| {
                    (command.iter())
                        .position(|arg| arg.placeholders().any(|p| p == Placeholder::Out))
                        .map(|j| (path, j))
                })
            {
                return Err(self.doc.error(
                    &format!("{path}.{j}"),
                    format!(
                        "the rule in {file} uses `{{out}}` and has {} outputs",
                        outputs.len()
                    ),
                    Some("name each output's path from `{gendir}` instead".to_owned()),
                ));
            }
            rules.push(Rule {
                inputs,
                commands: parsed_commands.into_iter().map(|(_, c)| c).collect(),
                outputs,
                allow_empty: raw.allow_empty.unwrap_or(false),
                beside_executables: raw.beside_executables.unwrap_or(false),
                location: self.doc.locate(&at),
            });
        }
        Ok(rules)
    }

    /// `[test] timeout`: whole seconds, `0` for no limit.
    fn test_timeout(&self, raw: Option<toml::Value>) -> Result<u64, ConfigError> {
        match raw {
            None => Ok(DEFAULT_TEST_TIMEOUT),
            Some(toml::Value::Integer(seconds)) if seconds >= 0 => Ok(seconds.unsigned_abs()),
            Some(other) => Err(self.error(
                "test.timeout",
                format!(
                    "`test.timeout` is {other} in {}, which is not a number of seconds (0 or more)",
                    self.doc.file.display()
                ),
            )),
        }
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

    /// Each table of a `Cuno.toml`, a package's and a workspace root's,
    /// finds the keys it knows, so a key one edit from one of them is
    /// caught wherever it is written (`docs/en/specs/manifest.md`, "Unknown
    /// keys").
    ///
    /// Mutation: drop an arm of `table_keys`, or map a table to another's
    /// keys; this test fails.
    #[test]
    fn every_table_knows_its_keys() {
        for (parent, key) in [
            (&[][..], "dependencies"),
            (&[][..], "workspace"),
            (&["package"][..], "version"),
            (&["workspace", "package"][..], "c-std"),
            (&["workspace"][..], "members"),
            (&["workspace", "build"][..], "defines"),
            (&["base"][..], "branch"),
            (&["toolchain"][..], "compiler"),
            (&["build"][..], "warnings-as-errors"),
            (&["profile", "fast", "build"][..], "unity"),
            (&["platform", "linux", "build"][..], "links"),
            (&["build", "clang-cl"][..], "flags"),
            (&["build", "rule", "0"][..], "outputs"),
            (&["platform", "linux"][..], "build"),
            (&["profile", "fast"][..], "inherits"),
            (&["bin", "0"][..], "subsystem"),
            (&["lib"][..], "public-headers"),
            (&["test"][..], "framework"),
            (&["fmt"][..], "column-limit"),
            (&["lint"][..], "check-options"),
            (&["dependencies", "glfw"][..], "allow-build"),
        ] {
            assert!(table_keys(parent).contains(&key), "{parent:?} lacks {key}");
        }
        assert!(table_keys(&["dependencies"]).is_empty());
        // `[workspace.package]` takes what a member may inherit, not `name`.
        assert!(!table_keys(&["workspace", "package"]).contains(&"name"));
        assert!(table_keys(&["platform"]).contains(&"linux"));
        assert!(table_keys(&["toolchain", "version"]).contains(&"clang-cl"));
        assert!(table_keys(&["workspace", "toolchain", "version"]).contains(&"apple-clang"));
    }

    use cuno_core::ExitClass;

    /// Mutations:
    /// - allow a leading digit, `-` or `_`
    /// - allow another character
    /// - allow an empty name
    /// - refuse `-` or `_` after the first character
    ///
    /// Each makes this test fail.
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
    /// builds with.
    ///
    /// Mutation: map a kind's name to another kind; this test fails.
    #[test]
    fn a_compiler_name_maps_back_to_its_kind() {
        for kind in CompilerKind::ALL {
            assert_eq!(CompilerName::from(kind).kind(), kind, "{}", kind.name());
        }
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
    /// builds with.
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
        let loaded = read(&text).unwrap();
        assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
        let mut constraints = loaded.value.constraints.clone();
        for (i, kind) in CompilerKind::ALL.into_iter().enumerate() {
            let read = constraints.slot(kind).as_ref().map(ToString::to_string);
            assert_eq!(read, Some(format!(">={}", i + 1)), "{}", kind.name());
        }
    }

    pub(super) const MINIMAL: &str = "[package]\nname = \"app\"\nversion = \"0.1.0\"\n";

    pub(super) fn root() -> PathBuf {
        std::env::temp_dir().join("cuno-project")
    }

    pub(super) fn read(text: &str) -> Result<Loaded<Manifest>, ConfigError> {
        parse_manifest(text, Path::new("Cuno.toml"), &root())
    }

    /// `[test] timeout`: 60 seconds unless written, the number written,
    /// and `0` for none (`docs/en/specs/manifest.md`, "`[test]`").
    ///
    /// Mutation: change the default, or ignore the value written; this
    /// test fails.
    #[test]
    fn test_timeout_defaults_to_sixty_seconds() {
        let base = "[package]\nname = \"t\"\nversion = \"0.1.0\"\n";
        assert_eq!(read(base).unwrap().value.test.timeout, 60);
        let with = |text: &str| read(&format!("{base}[test]\n{text}")).unwrap().value.test;
        assert_eq!(with("timeout = 5\n").timeout, 5);
        assert_eq!(with("timeout = 0\n").timeout, 0);
        let both = with("framework = \"doctest\"\ntimeout = 7\n");
        assert_eq!((both.framework, both.timeout), (Framework::Doctest, 7));
    }

    /// `[test] isolation`: one test to a process unless `batch` is written
    /// (`docs/en/specs/manifest.md`, "`[test]`").
    ///
    /// Mutation: default to `batch`, or ignore the value written; this test
    /// fails.
    #[test]
    fn isolation_is_a_process_per_test_unless_batch() {
        let base = "[package]\nname = \"t\"\nversion = \"0.1.0\"\n";
        assert_eq!(read(base).unwrap().value.test.isolation, Isolation::Process);
        let with = |text: &str| read(&format!("{base}[test]\n{text}")).unwrap().value.test;
        assert_eq!(with("isolation = \"batch\"\n").isolation, Isolation::Batch);
        assert_eq!(
            with("isolation = \"process\"\n").isolation,
            Isolation::Process
        );
    }

    /// `[lib]` alone is a static library with `include/` for its public
    /// headers; `public-headers` is resolved against the root, in the order
    /// written; without `[lib]` there is no library.
    ///
    /// An empty `public-headers` is none; `[lib]` is what reserves the
    /// macro.
    ///
    /// Mutations:
    /// - default `kind` to `header-only`
    /// - leave `public-headers` as written
    /// - read `[]` as the default
    /// - refuse the macro without `[lib]`
    ///
    /// Each makes this test fail.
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
        // Without `[lib]`, any code may define the macro.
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

    /// `MINIMAL` and then `rest`.
    pub(super) fn with(rest: &str) -> String {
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
                hardening: None,
                defines: Some(vec!["A=1".into()]),
                include_dirs: Some(vec![r.join("inc")]),
                links: Some(vec!["d3d12".into()]),
                lib_dirs: Some(vec![r.join("lib")]),
                link_flags: Some(vec!["/X".into()]),
                runtime: Some(Runtime::Static),
                linker: None,
                exceptions: Some(false),
                rtti: Some(false),
                rules: Vec::new(),
                precompiled_header: None,
                unity: None,
                unity_exclude: None,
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
            m.profile_build[&Profile::DEV].defines,
            Some(vec!["GAME_DEBUG".into()])
        );
        assert_eq!(
            m.profiles[&Profile::RELEASE],
            ProfileTable {
                opt_level: Some(OptLevel::Size),
                debug_info: Some(true),
                debug_assertions: Some(false),
                lto: Some(true),
                sanitize: None,
                coverage: None,
                inherits: None,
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
            (
                "[package]\nname = \"a\"\nversion = \"1.0.0\"\n[build]\nlink-flags = [\"/X\",\n  \"\"]\n",
                6,
                "`build.link-flags` in Cuno.toml has an empty flag",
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
            ("[test]\nframework = \"unity\"\n", 5, "not one of cuno"),
            (
                "[test]\nisolation = \"thread\"\n",
                5,
                "not one of process, batch",
            ),
            (
                "[test]\ntimeout = -1\n",
                5,
                "is -1 in Cuno.toml, which is not a number of seconds (0 or more)",
            ),
            (
                "[test]\ntimeout = \"60s\"\n",
                5,
                "which is not a number of seconds (0 or more)",
            ),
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
            ("[profile.bench]\nopt-level = 3\n", 4, "has no `inherits`"),
            (
                "[profile.release]\ninherits = \"dev\"\n",
                5,
                "cannot have `inherits`",
            ),
            (
                "[profile.dev]\ninherits = \"release\"\n",
                5,
                "cannot have `inherits`",
            ),
            (
                "[profile.p]\ninherits = \"nope\"\n",
                5,
                "names `nope`, which is not a profile",
            ),
            ("[profile.p]\ninherits = 3\n", 5, "is not a profile name"),
            (
                "[profile.p]\ninherits = \"p\"\n",
                5,
                "names its own profile",
            ),
            (
                "[profile.a]\ninherits = \"b\"\n[profile.b]\ninherits = \"a\"\n",
                5,
                "forms a cycle: a -> b -> a",
            ),
            (
                "[profile.Debug]\ninherits = \"dev\"\n",
                4,
                "`debug` is reserved",
            ),
            (
                "[profile.recipes]\ninherits = \"dev\"\n",
                4,
                "`recipes` is reserved",
            ),
            (
                "[profile.IDE]\ninherits = \"dev\"\n",
                4,
                "`ide` is reserved",
            ),
            (
                "[profile.Cross]\ninherits = \"dev\"\n",
                4,
                "`cross` is reserved",
            ),
            (
                "[profile.NUL]\ninherits = \"dev\"\n",
                4,
                "`nul` is reserved",
            ),
            (
                "[profile.com7]\ninherits = \"dev\"\n",
                4,
                "`com7` is reserved",
            ),
            (
                "[profile.Fast]\ninherits = \"release\"\n[profile.fast]\ninherits = \"dev\"\n",
                6,
                "`profile.fast` in Cuno.toml differs from `profile.Fast` only in case",
            ),
            (
                "[profile.\"日本\"]\ninherits = \"dev\"\n",
                4,
                "is not a profile name: it starts",
            ),
            (
                "[profile.\"pé\"]\ninherits = \"dev\"\n",
                4,
                "is not a profile name: it starts",
            ),
            (
                "[profile.1x]\ninherits = \"dev\"\n",
                4,
                "is not a profile name: it starts",
            ),
            (
                "[profile.\"a b\"]\ninherits = \"dev\"\n",
                4,
                "is not a profile name: it starts",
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

    /// Mutations:
    /// - turn any of these into an error
    /// - drop its warning
    /// - report it on another line
    /// - keep the value it ignores
    ///
    /// Each makes this test fail.
    #[test]
    fn what_is_read_past_is_warned_about_at_its_line() {
        let text = with(concat!(
            "[build]\n",                      // 4
            "unity = true\n",                 // 5
            "precompiled-header = \"p.h\"\n", // 6
            "colour = \"all\"\n",             // 7
            "[toolchain.version]\n",          // 8
            "icx = \">=13\"\n",               // 9
            "nvcc = \">=12\"\n",              // 10
            "[platform.beos.build]\n",        // 11
            "defines = [\"X\"]\n",            // 12
            "[platform.linux.build]\n",       // 13
            "target-dir = \"t\"\n",           // 14
            "[profile.dev.build.msvc]\n",     // 15
            "flags = [\"/W0\"]\n",            // 16
            "[extras]\n",                     // 17
        ));
        let loaded = read(&text).unwrap();
        let got: Vec<(usize, String)> = loaded
            .warnings
            .iter()
            .map(|w| (w.location.as_ref().unwrap().line, w.message.clone()))
            .collect();
        let expect: Vec<(usize, String)> = [
            (7, "unknown key `build.colour` in Cuno.toml, ignored"),
            (9, "unknown key `toolchain.version.icx` in Cuno.toml, ignored"),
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
            (17, "unknown key `extras` in Cuno.toml, ignored"),
        ]
        .iter()
        .map(|(l, m)| (*l, m.to_string()))
        .collect();
        assert_eq!(got, expect);
        let m = loaded.value;
        assert_eq!(m.target_dir, None);
        assert_eq!(m.platform.len(), 1);
        assert_eq!(m.platform[&Os::Linux], BuildTable::default());
        assert_eq!(m.profile_build[&Profile::DEV], BuildTable::default());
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
        let project = crate::Project {
            root: dir.path().to_owned(),
        };
        let loaded = crate::load_package(
            &project,
            None,
            cuno_core::NameCase::host(),
            dir.path(),
            &crate::NoBases,
        )
        .unwrap();
        assert_eq!(loaded.value.package.name, "app");
        assert_eq!(
            loaded.warnings[0].lines(),
            "unknown key `build.nope` in Cuno.toml, ignored\n --> Cuno.toml:5:1"
        );
        let missing = crate::Project {
            root: dir.path().join("none"),
        };
        let err = crate::load_package(
            &missing,
            None,
            cuno_core::NameCase::host(),
            dir.path(),
            &crate::NoBases,
        )
        .unwrap_err();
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
            assert_eq!(m.profiles[&Profile::DEV].opt_level, Some(level), "{text}");
            assert_eq!(m.profiles[&Profile::RELEASE], ProfileTable::default());
            assert_eq!(
                m.profile_build[&Profile::RELEASE].defines,
                Some(vec!["R".into()])
            );
            assert!(!m.profile_build.contains_key(&Profile::DEV));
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
        for (hardening, expected) in [("none", Hardening::None), ("standard", Hardening::Standard)]
        {
            let m = read(&with(&format!("[build]\nhardening = \"{hardening}\"\n"))).unwrap();
            assert_eq!(m.value.build.hardening, Some(expected));
        }
        let refused = read(&with("[build]\nhardening = \"max\"\n"))
            .unwrap_err()
            .to_string();
        assert!(
            refused.contains("`build.hardening` is \"max\"")
                && refused.contains("not one of none, standard"),
            "{refused}"
        );
        for (linker, expected) in [
            ("default", Linker::Default),
            ("mold", Linker::Mold),
            ("lld", Linker::Lld),
        ] {
            let m = read(&with(&format!("[build]\nlinker = \"{linker}\"\n"))).unwrap();
            assert_eq!(m.value.build.linker, Some(expected));
        }
        let refused = read(&with("[build]\nlinker = \"gold\"\n"))
            .unwrap_err()
            .to_string();
        assert!(
            refused.contains("`build.linker` is \"gold\"")
                && ["default", "mold", "lld"]
                    .iter()
                    .all(|v| refused.contains(v)),
            "{refused}"
        );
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
        let m = read(&with("[lint]\npreset = \"strict\"\n")).unwrap().value;
        assert_eq!(m.lint.preset, LintPreset::Strict);
    }

    /// `[lint] rules` takes the rules by name, in order; an unknown name is
    /// refused with its line and the names there are; a rule of C++ alone
    /// in a C package is refused with its line, and one of C and C++ is
    /// taken (`dev-tools.md`, "rules").
    ///
    /// Mutations, each failing this test:
    /// - accept an unknown name, or drop the list of names
    /// - leave the C package's check out, point at another rule's line,
    ///   drop its help, or refuse a rule of C and C++
    /// - refuse a package of both C and C++
    #[test]
    fn lint_rules_are_read_and_checked() {
        let m = read(&with(
            "[lint]\nrules = [\"no-c-casts\", \"no-unsafe-buffers\"]\n",
        ))
        .unwrap()
        .value;
        assert_eq!(
            m.lint.rules,
            [LintRule::NoCCasts, LintRule::NoUnsafeBuffers]
        );
        let unknown = read(&with("[lint]\nrules = [\"no-c-casts\", \"no-goto\"]\n")).unwrap_err();
        let text = unknown.to_string();
        assert!(
            text.contains("`lint.rules.1` is \"no-goto\"")
                && text.contains("no-owning-raw-pointers, no-malloc"),
            "{text}"
        );
        assert!(unknown.location.is_some(), "{unknown:?}");
        let c = |rules: &str| {
            read(&format!(
                "[package]\nname = \"tool\"\nversion = \"1.0.0\"\nc-std = \"c17\"\n\n[lint]\nrules = [{rules}]\n"
            ))
        };
        let refused = c("\n  \"no-unsafe-functions\",\n  \"no-c-casts\",\n").unwrap_err();
        assert!(
            refused
                .message
                .contains("has \"no-c-casts\", which checks C++ alone, and this package is C"),
            "{refused:?}"
        );
        assert_eq!(
            refused.location.as_ref().map(|l| l.line),
            Some(9),
            "{refused:?}"
        );
        assert_eq!(
            refused.help.as_deref(),
            Some("remove it, or give the package a cxx-std")
        );
        // C++ with C sources takes every rule.
        let both = read(
            "[package]\nname = \"tool\"\nversion = \"1.0.0\"\ncxx-std = \"c++20\"\nc-std = \"c17\"\n\n[lint]\nrules = [\"no-c-casts\"]\n",
        )
        .unwrap()
        .value;
        assert_eq!(both.lint.rules, [LintRule::NoCCasts]);
        let taken = c("\"no-unsafe-functions\", \"no-unsafe-buffers\"")
            .unwrap()
            .value;
        assert_eq!(taken.lint.rules.len(), 2);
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

    /// A layer over another, as `[workspace.build]` over a `[base]`'s,
    /// keeps the other's `linker` unless it sets its own
    /// (`manifest.md`, "Settings layering").
    ///
    /// Mutations run, each making this test fail:
    /// - drop the lower layer's `linker`
    /// - let the lower layer's win over the upper's
    #[test]
    fn a_layer_keeps_the_linker_below_unless_it_sets_one() {
        let base = BuildTable {
            linker: Some(Linker::Mold),
            ..BuildTable::default()
        };
        assert_eq!(
            table_over(&base, BuildTable::default()).linker,
            Some(Linker::Mold)
        );
        let own = BuildTable {
            linker: Some(Linker::Lld),
            ..BuildTable::default()
        };
        assert_eq!(table_over(&base, own).linker, Some(Linker::Lld));
    }

    /// A layer over a `[base]` file's keeps its `hardening` unless it sets
    /// one (`manifest.md`, "Settings layering").
    ///
    /// Mutation: take the upper layer's alone; this test fails.
    #[test]
    fn a_layer_keeps_the_hardening_below_unless_it_sets_one() {
        let base = BuildTable {
            hardening: Some(Hardening::Standard),
            ..BuildTable::default()
        };
        assert_eq!(
            table_over(&base, BuildTable::default()).hardening,
            Some(Hardening::Standard)
        );
        let own = BuildTable {
            hardening: Some(Hardening::None),
            ..BuildTable::default()
        };
        assert_eq!(table_over(&base, own).hardening, Some(Hardening::None));
    }

    /// A layer over another keeps `unity` unless it sets it, and appends
    /// its `unity-exclude` to the other's, as every list
    /// (`manifest.md`, "Settings layering").
    ///
    /// Mutations:
    /// - drop the lower layer's exclusions
    /// - let a layer that sets no `unity` turn it off
    /// - drop the lower layer's header
    /// - let the lower layer's header win over a `""`
    ///
    /// Each makes this test fail.
    #[test]
    fn unity_settings_are_laid_over_another_layer() {
        let glob = |w: &str| UnityExclude {
            pattern: Glob::parse(w).unwrap(),
            workspace_root: None,
        };
        let base = BuildTable {
            unity: Some(true),
            unity_exclude: Some(vec![glob("src/a.cpp")]),
            ..BuildTable::default()
        };
        let own = BuildTable {
            unity_exclude: Some(vec![glob("src/b.cpp")]),
            ..BuildTable::default()
        };
        let laid = table_over(&base, own);
        assert_eq!(laid.unity, Some(true));
        assert_eq!(
            laid.unity_exclude,
            Some(vec![glob("src/a.cpp"), glob("src/b.cpp")])
        );
        let off = table_over(
            &base,
            BuildTable {
                unity: Some(false),
                ..BuildTable::default()
            },
        );
        assert_eq!(off.unity, Some(false));

        // The header too: a layer's own wins, `""` (kept empty) included.
        let base = BuildTable {
            precompiled_header: Some(PathBuf::from("r/src/pch.h")),
            ..BuildTable::default()
        };
        let kept = table_over(&base, BuildTable::default());
        assert_eq!(kept.precompiled_header, Some(PathBuf::from("r/src/pch.h")));
        let turned_off = table_over(
            &base,
            BuildTable {
                precompiled_header: Some(PathBuf::new()),
                ..BuildTable::default()
            },
        );
        assert_eq!(turned_off.precompiled_header, Some(PathBuf::new()));
    }

    /// A value `[fmt]` or `[lint]` cannot take is an error at its line, and
    /// an unknown key there is a warning, the rest still read.
    ///
    /// Mutations:
    /// - accept an unknown style or preset
    /// - accept a zero width or a string for `use-tabs`
    /// - accept a `*` in a check option's check
    /// - accept an option name or value type clang-tidy's file cannot hold
    /// - accept a control character or U+FEFF in a value
    /// - show an odd key unquoted in an error's place
    /// - leave a check name's `.` unexplained
    /// - ignore an unknown key silently
    ///
    /// Each makes this test fail.
    #[test]
    fn fmt_and_lint_values_are_checked() {
        for (rest, key) in [
            ("[fmt]\nstyle = \"pretty\"\n", "fmt.style"),
            ("[lint]\npreset = \"loose\"\n", "lint.preset"),
            ("[fmt]\nindent-width = 0\n", "fmt.indent-width"),
            ("[fmt]\ncolumn-limit = 0\n", "fmt.column-limit"),
            ("[fmt]\nexclude = [\"***\"]\n", "is not a pattern"),
            (
                "[build]\nunity-exclude = [\"***\"]\n",
                "`***` in `build.unity-exclude` in Cuno.toml is not a pattern",
            ),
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
            first.commands[0]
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
                .map(|r| r.commands[0][0].written.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            programs(Os::Windows, Profile::RELEASE),
            ["glslc", "rc", "pack"]
        );
        assert_eq!(programs(Os::Windows, Profile::DEV), ["glslc", "rc"]);
        assert_eq!(programs(Os::Linux, Profile::DEV), ["glslc", "x"]);
    }

    /// `commands` is read as the commands to run in order, `command` as a
    /// list of one; both, neither, an empty `commands`, an empty command in
    /// it, or a placeholder in a later command's program are refused at the
    /// rule's key (`build.md`, "Custom rules", "Errors").
    ///
    /// Mutations:
    /// - accept both keys
    /// - accept an empty command
    /// - read only the first of `commands`
    /// - check the program, or `{out}`, of the first command alone
    /// - name a later command's error as `command`'s
    ///
    /// Each makes this test fail.
    #[test]
    fn a_rule_runs_its_commands_in_order() {
        let rule = |keys: &str| {
            read(&with(&format!(
                "[[build.rule]]\ninputs = [\"*.x\"]\noutputs = [\"{{stem}}.y\"]\n{keys}"
            )))
        };
        let programs = |keys: &str| -> Vec<Vec<String>> {
            rule(keys).unwrap().value.build.rules[0]
                .commands
                .iter()
                .map(|c| c.iter().map(|a| a.written.clone()).collect())
                .collect()
        };
        assert_eq!(
            programs("commands = [[\"a\", \"{in}\"], [\"b\", \"{depfile}\"]]\n"),
            [vec!["a", "{in}"], vec!["b", "{depfile}"]]
        );
        assert_eq!(
            programs("command = [\"a\", \"{in}\"]\n"),
            [vec!["a", "{in}"]]
        );
        assert!(
            rule("commands = [[\"a\"], [\"b\", \"{depfile}\"]]\n")
                .unwrap()
                .value
                .build
                .rules[0]
                .uses_depfile()
        );
        for (keys, said) in [
            (
                "command = [\"a\"]\ncommands = [[\"b\"]]\n",
                "has both `command` and `commands`",
            ),
            ("", "has no `command`"),
            (
                "commands = []\n",
                "`commands` of the rule in Cuno.toml is empty",
            ),
            (
                "commands = [[\"a\"], []]\n",
                "command 2 of `commands` of the rule in Cuno.toml is empty",
            ),
            (
                "commands = [[\"a\"], [\"{in}\"]]\n",
                "is empty or holds a placeholder",
            ),
            (
                "commands = [[\"a\"], [\"b\", \"{nope}\"]]\n",
                "in `commands.1` of the rule",
            ),
        ] {
            let error = rule(keys).unwrap_err().to_string();
            assert!(error.contains(said), "{keys}: {error}");
        }
        // `{out}` is one path in a later command too.
        let two = read(&with(
            "[[build.rule]]\ninputs = [\"*.x\"]\noutputs = [\"{stem}.y\", \"{stem}.z\"]\n\
             commands = [[\"a\"], [\"b\", \"{out}\"]]\n",
        ))
        .unwrap_err()
        .to_string();
        assert!(two.contains("uses `{out}` and has 2 outputs"), "{two}");
    }

    /// `allow-empty` and `beside-executables` are read as written, `false`
    /// when they are not; a value that is not a boolean is refused
    /// (`build.md`, "Custom rules").
    ///
    /// Mutation: read it as `true` whatever is written, or ignore it; this
    /// test fails.
    #[test]
    fn a_rule_says_whether_its_inputs_may_match_nothing() {
        let allow = |extra: &str| {
            read(&with(&format!(
                "[[build.rule]]\ninputs = [\"*.x\"]\ncommand = [\"t\", \"{{in}}\"]\n\
                 outputs = [\"{{stem}}.y\"]\n{extra}"
            )))
            .map(|m| m.value.build.rules[0].allow_empty)
        };
        assert!(!allow("").unwrap());
        assert!(allow("allow-empty = true\n").unwrap());
        assert!(!allow("allow-empty = false\n").unwrap());
        assert!(allow("allow-empty = \"yes\"\n").is_err());
        let beside = |extra: &str| {
            read(&with(&format!(
                "[[build.rule]]\ninputs = [\"*.x\"]\ncommand = [\"t\", \"{{in}}\"]\n\
                 outputs = [\"{{stem}}.y\"]\n{extra}"
            )))
            .map(|m| m.value.build.rules[0].beside_executables)
        };
        assert!(!beside("").unwrap());
        assert!(beside("beside-executables = true\n").unwrap());
        assert!(beside("beside-executables = 1\n").is_err());
    }

    /// Every case the spec makes an error when the settings are read is
    /// reported as a configuration error (exit code 3) at the rule's key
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

    /// Mutation: keep or stop warning about a compiler table under a nested
    /// build table; this test fails.
    #[test]
    fn nested_build_tables_take_only_the_shared_keys() {
        for name in ["msvc", "clang", "clang-cl", "gcc"] {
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
    }

    /// Mutations:
    /// - warn about `unity` / `precompiled-header` at their defaults
    /// - report an unknown platform once per key inside it
    /// - split a quoted key at its dot
    /// - report an error in a later `[[bin]]` at the first
    /// - name cuno's own types in a message
    ///
    /// Each makes this test fail.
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
