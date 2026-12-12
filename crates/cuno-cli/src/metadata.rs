//! `cuno metadata`: the project, or the workspace, as versioned JSON, for
//! IDEs, editors and other tools (`docs/en/specs/commands.md`, "`cuno
//! metadata`"). The `cuno ide` commands read the same [`Metadata`], so
//! what they name is what this reports.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;

use cuno_build::layout::Layout;
use cuno_core::{Env, Shell};
use cuno_manifest::{ConfigError, LibKind, Profile, ResolvedPackage, Settings};
use cuno_toolchain::compiler::CompilerKind;
use cuno_toolchain::flags::{shared_library_files, static_library_file};
use cuno_toolchain::{HostOs, Target};
use serde::Serialize;

use crate::CunoError;
use crate::build::{boxed, in_project_or_workspace};

/// The version of the format: raised when a field changes its meaning or
/// goes, not when one is added.
pub(crate) const FORMAT_VERSION: u32 = 1;

/// The project as `cuno metadata` reports it.
#[derive(Debug, Serialize)]
pub(crate) struct Metadata {
    /// [`FORMAT_VERSION`].
    pub version: u32,
    /// The workspace's root, when there is one.
    pub workspace_root: Option<String>,
    /// The output directory.
    pub target_directory: String,
    /// The compiler a build selects, when one can be.
    pub compiler: Option<Compiler>,
    /// The members the command acts on, then every dependency, a
    /// dependency's own before it.
    pub packages: Vec<Package>,
}

/// A selected compiler.
#[derive(Debug, Serialize)]
pub(crate) struct Compiler {
    /// Its name, as `[toolchain] default` writes it.
    pub name: String,
    /// Its version.
    pub version: String,
}

/// One package.
#[derive(Debug, Serialize)]
pub(crate) struct Package {
    pub name: String,
    pub version: String,
    pub root: String,
    pub manifest_path: String,
    /// `root` for a member, else where it came from, as `cuno tree` shows.
    pub source: String,
    pub targets: Vec<TargetInfo>,
    pub dependencies: Vec<Dependency>,
}

/// What a package builds.
#[derive(Debug, Serialize)]
pub(crate) struct TargetInfo {
    /// `bin`, `lib` or `test`.
    pub kind: &'static str,
    pub name: String,
    /// The file with its `main`, or the test's source; `None` for a
    /// library.
    pub src: Option<String>,
    /// Each profile's output, by profile name.
    pub outputs: BTreeMap<&'static str, String>,
}

/// A dependency of a package.
#[derive(Debug, Serialize)]
pub(crate) struct Dependency {
    pub name: String,
    pub version: String,
    pub source: String,
}

/// A path as the JSON writes it: `/` between its parts.
fn shown(path: &Path) -> String {
    path.display().to_string().replace('\\', "/")
}

/// The profiles every output is given for.
const PROFILES: [(&str, Profile); 2] = [("dev", Profile::Dev), ("release", Profile::Release)];

/// The metadata of `settings`'s project, the members `packages` names in a
/// workspace, with the compiler `compiler` would be (`None` when none can
/// be selected).
pub(crate) fn describe(
    settings: &Settings,
    packages: &[String],
    compiler: Option<(CompilerKind, String)>,
    host: HostOs,
    target: Target,
) -> Result<Metadata, Box<dyn CunoError>> {
    let members = crate::build::chosen(settings, packages)?;
    let mut described = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for member in &members {
        let package = package(
            settings,
            member,
            "root",
            compiler.as_ref().map(|c| c.0),
            host,
            target,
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
            host,
            target,
            compiler.as_ref().map(|c| c.0),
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

/// Every dependency of `package` not yet `seen`, its own first, into `out`.
fn dependencies_of(
    settings: &Settings,
    package: &ResolvedPackage,
    seen: &mut Vec<String>,
    out: &mut Vec<Package>,
    host: HostOs,
    target: Target,
    kind: Option<CompilerKind>,
) -> Result<(), cuno_build::BuildError> {
    for dependency in &package.dependencies {
        let name = &dependency.manifest.package.name;
        if seen.contains(name) {
            continue;
        }
        seen.push(name.clone());
        dependencies_of(settings, dependency, seen, out, host, target, kind)?;
        let source = source_of(settings, name);
        out.push(self::package(
            settings, dependency, &source, kind, host, target,
        )?);
    }
    Ok(())
}

/// `resolved` described, from `source`: a member's programs, library and
/// tests, a dependency's library alone (`commands.md`, "`cuno metadata`").
fn package(
    settings: &Settings,
    resolved: &ResolvedPackage,
    source: &str,
    kind: Option<CompilerKind>,
    host: HostOs,
    target: Target,
) -> Result<Package, cuno_build::BuildError> {
    let manifest = &resolved.manifest;
    let name = manifest.package.name.clone();
    let member = source == "root";
    let layout =
        |profile| Layout::new(&settings.target_dir, profile, resolved.root(), host, target);
    let mut targets = Vec::new();
    if member {
        let sources =
            cuno_build::sources::classify(resolved.root(), manifest, &settings.target_dir, host)?;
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
            targets.push(library(&name, lib.kind, kind, &layout, target));
        }
        // Named as the build names them (`build.md`, "Output directory").
        let exes = cuno_build::sources::test_executables(resolved.root(), &name, &sources, host)?;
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
    } else if let Some(lib) = &manifest.lib {
        targets.push(library(&name, lib.kind, kind, &layout, target));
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
        source: source.to_owned(),
        targets,
        dependencies,
    })
}

/// A library's target: its file in each profile, which the compiler's kind
/// names; none for one of headers alone, or when no compiler is known.
fn library(
    name: &str,
    lib: LibKind,
    kind: Option<CompilerKind>,
    layout: &dyn Fn(Profile) -> Layout,
    target: Target,
) -> TargetInfo {
    let outputs = match (lib, kind) {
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

/// The compiler a build of the first member `packages` names would select,
/// as `cuno doctor` reports it; `None` when none can be.
fn selected(
    settings: &Settings,
    packages: &[String],
    env: &Env,
    host: HostOs,
) -> Option<cuno_toolchain::select::Selected> {
    let members = crate::build::chosen(settings, packages).ok()?;
    let member = members.first()?;
    let runner = cuno_toolchain::SystemRunner::new();
    let detected = cuno_build::toolchain::detect(Some(settings), env, host, &runner, true);
    let found = detected.found(settings.msvc_path());
    let mut choices = settings.compiler.clone();
    choices.project = Some(
        (member.manifest)
            .project_choices((settings.compiler.project.as_ref()).and_then(|p| p.config.clone())),
    );
    cuno_toolchain::select::select(&choices, found, &member.manifest.constraints, host).ok()
}

/// `cuno metadata`: the JSON on `out`.
// Each argument answers its own question; a struct would only rename them.
#[allow(clippy::too_many_arguments)]
pub(crate) fn metadata(
    fetching: crate::Fetching,
    packages: &[String],
    settings: Result<Settings, ConfigError>,
    env: &Env,
    host: HostOs,
    target: Target,
    cwd: &Path,
    out: &mut dyn Write,
    shell: &mut Shell,
) -> Result<i32, Box<dyn CunoError>> {
    let settings = in_project_or_workspace(settings, cwd)?;
    let settings = crate::with_dependencies(
        settings,
        fetching,
        crate::Tools::Leave,
        packages,
        env,
        host,
        target,
        cwd,
        shell,
    )
    .map_err(boxed)?;
    let compiler =
        selected(&settings, packages, env, host).map(|s| (s.kind, s.version.to_string()));
    let metadata = describe(&settings, packages, compiler, host, target)?;
    let text = serde_json::to_string_pretty(&metadata).expect("the metadata is JSON");
    // Output nobody reads (a closed pipe) is no failure of cuno's.
    let _ = writeln!(out, "{text}");
    let _ = out.flush();
    Ok(0)
}
