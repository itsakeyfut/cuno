//! `cuno metadata`: the project, or the workspace, as versioned JSON, for
//! IDEs, editors and other tools (`docs/en/specs/commands.md`, "`cuno
//! metadata`"). The `cuno ide` commands read the same [`Metadata`], so
//! what they name is what this reports.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;

use cuno_build::layout::Layout;
use cuno_core::{Env, Shell};
use cuno_manifest::{ConfigError, LibKind, PackageKind, Profile, ResolvedPackage, Settings};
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

/// The profiles every output is given for: the built-in two, not a
/// package's custom ones (`docs/en/specs/commands.md`, "`cuno metadata`").
const PROFILES: [(&str, Profile); 2] = [("dev", Profile::DEV), ("release", Profile::RELEASE)];

/// The metadata of `settings`'s project, the members `packages` names in a
/// workspace, with the compiler `compiler` would be (`None` when none can
/// be selected).
pub(crate) fn describe(
    settings: &Settings,
    packages: &[String],
    compiler: Option<(CompilerKind, String)>,
    (env, host, target): (&Env, HostOs, Target),
    warnings: &mut Vec<String>,
) -> Result<Metadata, Box<dyn CunoError>> {
    let members = crate::build::chosen(settings, packages)?;
    let mut described = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for member in &members {
        let package = package(
            settings,
            member,
            Some(env),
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

/// Every dependency of `package` not yet `seen`, its own first, into `out`.
fn dependencies_of(
    settings: &Settings,
    package: &ResolvedPackage,
    seen: &mut Vec<String>,
    out: &mut Vec<Package>,
    (host, target): (HostOs, Target),
    kind: Option<CompilerKind>,
    warnings: &mut Vec<String>,
) -> Result<(), cuno_build::BuildError> {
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
            settings, dependency, None, kind, host, target, warnings,
        )?);
    }
    Ok(())
}

/// `resolved` described: a member's programs, library and tests, a
/// dependency's library alone, even one that is a member of the workspace
/// (`commands.md`, "`cuno metadata`"). A member, given with the `env` its
/// rules are planned in, whose sources the build would refuse
/// (`cuno_build::sources::accepted`) has no targets, and the reason goes
/// to `warnings`.
fn package(
    settings: &Settings,
    resolved: &ResolvedPackage,
    member: Option<&Env>,
    kind: Option<CompilerKind>,
    host: HostOs,
    target: Target,
    warnings: &mut Vec<String>,
) -> Result<Package, cuno_build::BuildError> {
    let manifest = &resolved.manifest;
    let name = manifest.package.name.clone();
    let source = source_of(settings, &name);
    let layout =
        |profile| Layout::new(&settings.target_dir, profile, resolved.root(), host, target);
    let mut targets = Vec::new();
    let sources = if let Some(env) = member {
        // An editor wants the shape most while the package is half made.
        let members: Vec<_> = (settings.members.iter())
            .map(|m| m.root().to_owned())
            .collect();
        // Rules that cannot be planned here (a program not on an editor's
        // PATH, a dependency's rules not allowed) leave what they make
        // uncounted, not the package's shape lost; the build refuses them
        // (`commands.md`, "`cuno metadata`").
        let generated = cuno_build::pipeline::dev_generated_sources(
            resolved,
            &settings.target_dir,
            host,
            target,
            env,
            &members,
        )
        .unwrap_or_default();
        let accepted = cuno_build::sources::accepted(
            resolved.root(),
            manifest,
            &settings.target_dir,
            host,
            generated,
        );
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
    } else if member.is_none()
        && let Some(lib) = &manifest.lib
    {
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

/// A library's target: its file in each profile, which the compiler's kind
/// names; none for one of headers alone, or when no compiler is known.
fn library(
    name: &str,
    lib: LibKind,
    package: &PackageKind,
    kind: Option<CompilerKind>,
    layout: &dyn Fn(Profile) -> Layout,
    target: Target,
) -> TargetInfo {
    // cuno names the files of what it compiles itself; a library CMake
    // builds is named by its recipe's `links`, and an installed one is not
    // cuno's at all.
    let compiled = match package {
        PackageKind::Sources | PackageKind::Listed(_) => true,
        PackageKind::Recipe(_) | PackageKind::HeaderOnly | PackageKind::Installed => false,
    };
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

/// The compiler a build would select, chosen without the tools the
/// project's own layer names (`manifest.md`, "A project's settings and
/// trust"): the one every member selects, `None` when none can be, or
/// when members select different ones, which the build refuses and
/// `warnings` says as it does.
pub(crate) fn selected(
    settings: &Settings,
    env: &Env,
    host: HostOs,
    warnings: &mut Vec<String>,
) -> Option<cuno_toolchain::select::Selected> {
    let runner = cuno_toolchain::SystemRunner::new();
    let detected = cuno_build::toolchain::detect(Some(settings), env, host, &runner, true);
    let found = detected.found(settings.msvc_path());
    let config = (settings.compiler.project.as_ref()).and_then(|p| p.config.clone());
    // Every member, as a workspace uses one compiler whichever is built
    // (`manifest.md`, "What is shared"); a workspace of none asks of its
    // settings alone.
    let packages: Vec<&ResolvedPackage> = if settings.workspace.is_some() {
        settings.members.iter().collect()
    } else {
        settings.project.iter().collect()
    };
    if packages.is_empty() {
        return cuno_toolchain::select::select(
            &settings.compiler,
            found,
            &settings.constraints,
            host,
        )
        .ok();
    }
    let mut chosen: Option<(String, cuno_toolchain::select::Selected)> = None;
    for package in packages {
        let mut choices = settings.compiler.clone();
        choices.project = Some(package.manifest.project_choices(config.clone()));
        let selected =
            cuno_toolchain::select::select(&choices, found, &package.manifest.constraints, host)
                .ok()?;
        let name = package.manifest.package.name.clone();
        match &chosen {
            None => chosen = Some((name, selected)),
            Some((first, other))
                if other.kind != selected.kind || other.executable != selected.executable =>
            {
                warnings.push(
                    crate::build::CommandError::DifferentCompilers {
                        members: [
                            (
                                first.clone(),
                                format!("{} {}", other.kind.name(), other.version),
                            ),
                            (
                                name,
                                format!("{} {}", selected.kind.name(), selected.version),
                            ),
                        ],
                    }
                    .to_string(),
                );
                return None;
            }
            Some(_) => {}
        }
    }
    chosen.map(|(_, s)| s)
}

/// What `cuno metadata` says when it leaves out the tools the project's
/// own layer names (`manifest.md`, "A project's settings and trust").
pub(crate) const PROJECT_TOOLS_IGNORED: &str = "cuno metadata does not run the tools .cuno/config.toml names; the compiler is chosen as if those lines were not there";

/// `text` written to `out`. A reader that stops early (`| head`) is no
/// failure of cuno's; any other write that fails leaves a tool waiting for
/// JSON with none, and is an error (`commands.md`, "`cuno metadata`").
fn written(out: &mut dyn Write, text: &str) -> Result<(), crate::build::CommandError> {
    match writeln!(out, "{text}").and_then(|()| out.flush()) {
        Err(e) if e.kind() != std::io::ErrorKind::BrokenPipe => {
            Err(crate::build::CommandError::Unwritable {
                what: "the metadata",
                reason: e.to_string(),
            })
        }
        _ => Ok(()),
    }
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
    // An editor may run this on opening a folder, before anyone has read
    // its settings: no tool the project names is run.
    if settings.paths != settings.user_paths {
        shell.warning(PROJECT_TOOLS_IGNORED);
    }
    let (settings, _) = settings.without_project_tools(host.name_case());
    let mut warnings = Vec::new();
    let compiler =
        selected(&settings, env, host, &mut warnings).map(|s| (s.kind, s.version.to_string()));
    let metadata = describe(
        &settings,
        packages,
        compiler,
        (env, host, target),
        &mut warnings,
    );
    for warning in warnings {
        shell.warning(warning);
    }
    let text = serde_json::to_string_pretty(&metadata?).expect("the metadata is JSON");
    written(out, &text).map_err(|e| Box::new(e) as Box<dyn CunoError>)?;
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A writer that fails every write with `kind`.
    struct Failing(std::io::ErrorKind);

    impl Write for Failing {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(self.0.into())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// A reader that closed early is no failure; any other write that
    /// fails is one, saying why (`docs/en/specs/commands.md`, "`cuno
    /// metadata`").
    ///
    /// Mutation: ignore every write error, or none; this test fails.
    #[test]
    fn only_a_closed_reader_is_no_failure() {
        assert!(written(&mut Failing(std::io::ErrorKind::BrokenPipe), "{}").is_ok());
        let error = written(&mut Failing(std::io::ErrorKind::StorageFull), "{}").unwrap_err();
        assert!(
            error.to_string().starts_with("cannot write the metadata: "),
            "{error}"
        );
        assert_eq!(error.exit_class(), cuno_core::ExitClass::Setup);
        let mut out = Vec::new();
        written(&mut out, "{}").unwrap();
        assert_eq!(out, b"{}\n");
    }
}
