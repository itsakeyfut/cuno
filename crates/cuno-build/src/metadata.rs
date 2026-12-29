//! The project as `cuno metadata` reports it, and as the `cuno ide`
//! commands read it, so that what they name matches what it reports
//! (`docs/en/specs/commands.md`, "`cuno metadata`").

use std::collections::BTreeMap;
use std::path::Path;

use cuno_core::{CunoError, boxed};
use cuno_manifest::{LibKind, PackageKind, Profile, ResolvedPackage, Settings};
use cuno_toolchain::compiler::CompilerKind;
use cuno_toolchain::flags::{shared_library_files, static_library_file};
use cuno_toolchain::{HostOs, Target};
use serde::Serialize;

use crate::layout::Layout;

/// The version of the format: raised when a field changes its meaning or is
/// removed, not when one is added.
pub const FORMAT_VERSION: u32 = 1;

/// The project as `cuno metadata` reports it.
#[derive(Debug, Serialize)]
pub struct Metadata {
    /// [`FORMAT_VERSION`].
    pub version: u32,
    /// The workspace's root, when there is one.
    pub workspace_root: Option<String>,
    /// The output directory.
    pub target_directory: String,
    /// The compiler a build selects, when one can be selected.
    pub compiler: Option<Compiler>,
    /// The members the command acts on, then every dependency, each
    /// dependency's own dependencies before it.
    pub packages: Vec<Package>,
}

/// A selected compiler.
#[derive(Debug, Serialize)]
pub struct Compiler {
    /// Its name, as `[toolchain] default` writes it.
    pub name: String,
    /// Its version.
    pub version: String,
}

/// One package.
#[derive(Debug, Serialize)]
pub struct Package {
    /// `[package] name`.
    pub name: String,
    /// `[package] version`.
    pub version: String,
    /// The directory holding its `Cuno.toml`.
    pub root: String,
    /// Its `Cuno.toml`.
    pub manifest_path: String,
    /// `root` for a member, else where it came from, as `cuno tree` shows.
    pub source: String,
    /// What it builds.
    pub targets: Vec<TargetInfo>,
    /// What it depends on directly.
    pub dependencies: Vec<Dependency>,
}

/// What a package builds.
#[derive(Debug, Serialize)]
pub struct TargetInfo {
    /// `bin`, `lib` or `test`.
    pub kind: &'static str,
    /// The program's, the library's or the test's name.
    pub name: String,
    /// The file with its `main`, or the test's source; `None` for a
    /// library.
    pub src: Option<String>,
    /// Each profile's output, by profile name.
    pub outputs: BTreeMap<&'static str, String>,
}

/// A dependency of a package.
#[derive(Debug, Serialize)]
pub struct Dependency {
    /// Its package name.
    pub name: String,
    /// Its version.
    pub version: String,
    /// Where it came from, as for [`Package::source`].
    pub source: String,
}

/// A path as the JSON writes it: `/` between its parts.
fn shown(path: &Path) -> String {
    path.display().to_string().replace('\\', "/")
}

/// The profiles every output is given for: the built-in two, not a
/// package's custom ones (`docs/en/specs/commands.md`, "`cuno metadata`").
const PROFILES: [(&str, Profile); 2] = [("dev", Profile::DEV), ("release", Profile::RELEASE)];

/// The metadata of `settings`'s project: in a workspace, of the members
/// `packages` names. The compiler is the one `compiler` would select
/// (`None` when none can be selected).
pub fn describe(
    settings: &Settings,
    packages: &[String],
    compiler: Option<(CompilerKind, String)>,
    (host, target): (HostOs, Target),
    warnings: &mut Vec<String>,
) -> Result<Metadata, Box<dyn CunoError>> {
    let members = cuno_manifest::choose::chosen(settings, packages)?;
    let mut described = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for member in &members {
        let package = package(
            settings,
            member,
            true,
            compiler.as_ref().map(|c| c.0),
            host,
            target,
            warnings,
        )
        .map_err(boxed)?;
        seen.push(package.name.clone());
        described.push(package);
    }
    for member in &members {
        dependencies_of(
            settings,
            member,
            &mut seen,
            &mut described,
            (host, target),
            compiler.as_ref().map(|c| c.0),
            warnings,
        )
        .map_err(boxed)?;
    }
    Ok(Metadata {
        version: FORMAT_VERSION,
        workspace_root: settings.workspace.as_ref().map(|w| shown(&w.root)),
        target_directory: shown(settings.target_dir.as_path()),
        compiler: compiler.map(|(kind, version)| Compiler {
            name: kind.name().to_owned(),
            version,
        }),
        packages: described,
    })
}

/// Where the package `name` comes from: `root` for a member of the
/// workspace (or the project itself), else as `cuno tree` shows it.
fn source_of(settings: &Settings, name: &str) -> String {
    let member = (settings.members.iter())
        .chain(settings.project.as_ref())
        .any(|m| m.manifest.package.name == name);
    if member {
        return "root".to_owned();
    }
    settings
        .dependency_sources
        .get(name)
        .cloned()
        .unwrap_or_default()
}

/// Pushes every dependency of `package` not yet `seen` into `out`, its own
/// dependencies first.
fn dependencies_of(
    settings: &Settings,
    package: &ResolvedPackage,
    seen: &mut Vec<String>,
    out: &mut Vec<Package>,
    (host, target): (HostOs, Target),
    kind: Option<CompilerKind>,
    warnings: &mut Vec<String>,
) -> Result<(), crate::BuildError> {
    for dependency in &package.dependencies {
        let name = &dependency.manifest.package.name;
        if seen.contains(name) {
            continue;
        }
        seen.push(name.clone());
        dependencies_of(
            settings,
            dependency,
            seen,
            out,
            (host, target),
            kind,
            warnings,
        )?;
        out.push(self::package(
            settings, dependency, false, kind, host, target, warnings,
        )?);
    }
    Ok(())
}

/// `resolved` described: a member's programs, library and tests, and only
/// the library of a dependency, even one that is a member of the workspace
/// (`commands.md`, "`cuno metadata`"). A `member` whose sources the
/// build would refuse (`crate::sources::accepted`), counting what its
/// rules make, has no targets, and the reason goes to `warnings`. With
/// `member` false, `resolved` is a dependency: only its library is
/// described, and its rules are neither planned nor counted.
fn package(
    settings: &Settings,
    resolved: &ResolvedPackage,
    member: bool,
    kind: Option<CompilerKind>,
    host: HostOs,
    target: Target,
    warnings: &mut Vec<String>,
) -> Result<Package, crate::BuildError> {
    let manifest = &resolved.manifest;
    let name = manifest.package.name.clone();
    let source = source_of(settings, &name);
    let layout =
        |profile| Layout::new(&settings.target_dir, profile, resolved.root(), host, target);
    let mut targets = Vec::new();
    let sources = if member {
        // An editor needs the package's shape most while the package is
        // half written.
        let members: Vec<_> = (settings.members.iter())
            .map(|m| m.root().to_owned())
            .collect();
        // The sources the build's planning accepts, with rules that cannot
        // be planned left out (`commands.md`, "`cuno metadata`").
        let accepted =
            crate::checked::described(resolved, &settings.target_dir, host, target, &members);
        match accepted {
            Ok(sources) => Some(sources),
            Err(error) => {
                warnings.push(format!("`{name}` has no targets here: {error}"));
                None
            }
        }
    } else {
        None
    };
    if let Some(sources) = sources {
        for bin in &sources.bins {
            targets.push(TargetInfo {
                kind: "bin",
                name: bin.name.clone(),
                src: Some(shown(&bin.entry.path)),
                outputs: PROFILES
                    .iter()
                    .map(|(n, p)| (*n, shown(&layout(*p).exe(&bin.name))))
                    .collect(),
            });
        }
        if let Some(lib) = &manifest.lib {
            targets.push(library(
                &name,
                lib.kind,
                &resolved.kind,
                kind,
                &layout,
                target,
            ));
        }
        // Named as the build names them (`build.md`, "Output directory").
        // Under another framework, a `tests/` file makes cuno's executable
        // too (`testing.md`, "Requirements for B").
        let beside = resolved.manifest.test.framework != cuno_manifest::Framework::Cuno;
        let exes =
            crate::sources::test_executables(resolved.root(), &name, &sources, beside, host)?;
        for exe in exes {
            let Some(file) = exe.file else {
                continue;
            };
            let stem = (file.path.file_stem())
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            targets.push(TargetInfo {
                kind: "test",
                name: stem,
                src: Some(shown(&file.path)),
                outputs: PROFILES
                    .iter()
                    .map(|(n, p)| {
                        (
                            *n,
                            shown(&layout(*p).for_tests().test_exe(&name, &exe.name)),
                        )
                    })
                    .collect(),
            });
        }
    } else if !member && let Some(lib) = &manifest.lib {
        targets.push(library(
            &name,
            lib.kind,
            &resolved.kind,
            kind,
            &layout,
            target,
        ));
    }
    let dependencies = resolved
        .dependencies
        .iter()
        .map(|d| Dependency {
            name: d.manifest.package.name.clone(),
            version: d.manifest.package.version.to_string(),
            source: source_of(settings, &d.manifest.package.name),
        })
        .collect();
    Ok(Package {
        name,
        version: manifest.package.version.to_string(),
        root: shown(resolved.root()),
        manifest_path: shown(&resolved.root().join(cuno_manifest::MANIFEST)),
        source,
        targets,
        dependencies,
    })
}

/// A library's target: its file in each profile, named according to the
/// compiler's kind; none for a header-only library, or when no compiler is
/// known.
fn library(
    name: &str,
    lib: LibKind,
    package: &PackageKind,
    kind: Option<CompilerKind>,
    layout: &dyn Fn(Profile) -> Layout,
    target: Target,
) -> TargetInfo {
    let compiled = crate::pipeline::compiled_by_cuno(package);
    let outputs = match (lib, kind) {
        _ if !compiled => BTreeMap::new(),
        (LibKind::HeaderOnly, _) | (_, None) => BTreeMap::new(),
        (LibKind::Static, Some(kind)) => PROFILES
            .iter()
            .map(|(n, p)| {
                (
                    *n,
                    shown(&layout(*p).library(&static_library_file(target, kind, name))),
                )
            })
            .collect(),
        (LibKind::Shared, Some(kind)) => PROFILES
            .iter()
            .map(|(n, p)| {
                let file = shared_library_files(target, kind, name).shared;
                (*n, shown(&layout(*p).beside_executables(&file)))
            })
            .collect(),
    };
    TargetInfo {
        kind: "lib",
        name: name.to_owned(),
        src: None,
        outputs,
    }
}
