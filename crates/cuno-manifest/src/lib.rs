//! Loading and validating `Cuno.toml` and `config.toml`.
//!
//! See `docs/en/specs/manifest.md`.

pub mod choose;
mod config;
mod diagnostic;
mod edit;
mod glob;
mod manifest;
mod project;
mod read;
mod rule;
mod settings;
mod workspace;

pub use config::{
    Alias, Config, Layer, LocatedDir, Tool, load_config, parse_config, write_user_compiler,
};
pub use cuno_toolchain::flags::{
    BuildSettings, Hardening, Lang, OptLevel, ProfileSettings, Runtime, Standard, Subsystem,
    Warnings,
};
pub use diagnostic::{ConfigError, ConfigWarning, Location, refuse_misspelt, shown_path};
pub use edit::{WrittenDependency, remove_dependencies, set_dependency, set_vendor_dir};
pub use glob::Glob;
pub use manifest::{
    BaseFiles, Bin, BuildTable, CompilerName, DEFAULT_TEST_TIMEOUT, Dependency, DependencyKey,
    DependencyRefusal, DependencySource, Fmt, FmtStyle, Framework, GitBase, GitReference,
    Inherited, Isolation, Lib, LibKind, Lint, LintPreset, LintRule, Loaded, Manifest,
    NOT_YET_DEPENDENCY_KEYS, NoBases, Os, PUBLIC_HEADERS, Package, Profile, ProfileTable,
    RESERVED_PROFILE_NAMES, RootedExclude, Test, UnityExclude, api_macro, check_name,
    dependency_value_refusal, parse_manifest, standard_key, unreadable_by_clang_format,
    valid_package_name, version_requirement,
};
pub use project::{
    MANIFEST, ManifestIn, Project, find_project, manifest_in, resolve_path, wrong_case,
};
pub use rule::{Piece, Placeholder, Rule, Template, joined};
pub use settings::{
    CliSettings, Compatibility, Inputs, ListedSources, OutputDir, PROJECT_CLANG_FORMAT_IGNORED,
    PackageKind, RecipeBuild, ResolvedPackage, Settings, Term, resolve, resolve_user,
};
pub use workspace::{
    Member, Workspace, find_workspace, load_member, load_package, member_of, parse_package,
    read_workspace,
};
