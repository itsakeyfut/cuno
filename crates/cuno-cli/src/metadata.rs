//! `cuno metadata`: the project, or the workspace, as versioned JSON, for
//! IDEs, editors and other tools (`docs/en/specs/commands.md`, "`cuno
//! metadata`"). The `cuno ide` commands read the same [`Metadata`], so what
//! they name matches what this reports.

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

/// The version of the format: raised when a field changes its meaning or is
/// removed, not when one is added.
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
    /// The compiler a build selects, when one can be selected.
    pub compiler: Option<Compiler>,
    /// The members the command acts on, then every dependency, each
    /// dependency's own dependencies before it.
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

/// The metadata of `settings`'s project: in a workspace, of the members
/// `packages` names. The compiler is the one `compiler` would select
/// (`None` when none can be selected).
pub(crate) fn describe(
    settings: &Settings,
    packages: &[String],
    compiler: Option<(CompilerKind, String)>,
    (host, target): (HostOs, Target),
    warnings: &mut Vec<String>,
) -> Result<Metadata, Box<dyn CunoError>> {
    let members = crate::build::chosen(settings, packages)?;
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
            settings, dependency, false, kind, host, target, warnings,
        )?);
    }
    Ok(())
}

/// `resolved` described: a member's programs, library and tests, and only
/// the library of a dependency, even one that is a member of the workspace
/// (`commands.md`, "`cuno metadata`"). A `member` whose sources the
/// build would refuse (`cuno_build::sources::accepted`), counting what its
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
) -> Result<Package, cuno_build::BuildError> {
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
        // Rules that cannot be planned (a dependency's rules not allowed, an
        // input not found) leave their outputs out of the count; the
        // package's shape is still reported. The build refuses such rules
        // (`commands.md`, "`cuno metadata`").
        let generated = cuno_build::pipeline::dev_generated_sources(
            resolved,
            &settings.target_dir,
            host,
            target,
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
        // Under another framework, a `tests/` file makes cuno's executable
        // too (`testing.md`, "Requirements for B").
        let beside = resolved.manifest.test.framework != cuno_manifest::Framework::Cuno;
        let exes =
            cuno_build::sources::test_executables(resolved.root(), &name, &sources, beside, host)?;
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
    // cuno names the files of what it compiles itself; a library CMake
    // builds is named by its recipe's `links`, and an installed one is not
    // built by cuno at all.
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

/// What selecting a build's compiler with some settings gives.
enum Selection {
    /// The compiler every member selects.
    Selected(cuno_toolchain::select::Selected),
    /// Two members that select different compilers, which the build
    /// refuses.
    Different([(String, String); 2]),
    /// The error of a member that cannot select one: its compiler's failed
    /// search when there was one, which the build reports first, else its
    /// selection's.
    Failed(cuno_toolchain::ToolchainError),
}

/// The compiler a build with `settings` selects, as the build selects it:
/// every member is checked, as a workspace uses one compiler whichever
/// member is built (`manifest.md`, "What is shared").
fn select(settings: &Settings, env: &Env, host: HostOs) -> Selection {
    let members = cuno_build::toolchain::place_members(settings);
    let runner = cuno_toolchain::SystemRunner::new();
    if members.is_empty() {
        // A workspace with no members is checked against its own settings.
        // Only the compiler it selects is looked for (`toolchain.md`,
        // "Detection").
        let needed = cuno_build::toolchain::needed_by([&settings.compiler], host);
        let detected = cuno_build::toolchain::detect(Some(settings), env, host, &runner, &needed);
        return match cuno_build::toolchain::select_one(
            &settings.compiler,
            &settings.constraints,
            Some(settings),
            &detected,
            env,
            host,
            &runner,
        ) {
            Ok(selected) => Selection::Selected(selected),
            Err(error) => Selection::Failed(
                cuno_build::toolchain::search_error(&settings.compiler, &detected, host)
                    .unwrap_or(error),
            ),
        };
    }
    let selections = cuno_build::toolchain::select_members(&members, settings, env, host, &runner);
    // Members before one that cannot select are still compared.
    if let Some(members) = cuno_build::toolchain::differing_compilers(&selections.selected) {
        return Selection::Different(members);
    }
    if let Some(error) = selections.failed {
        return Selection::Failed(selections.search.unwrap_or(error));
    }
    // Members are not empty and none failed, so each selected one.
    let (_, selected) =
        (selections.selected.into_iter().next()).expect("every member selected a compiler");
    Selection::Selected(selected)
}

/// The compiler a build with `settings` would select, for `cuno metadata`,
/// which passes settings without the tools the project names (`manifest.md`,
/// "A project's settings and trust"). `None` when none can be selected, or
/// when members select different ones; the build refuses that, and
/// `warnings` reports it the same way.
pub(crate) fn selected(
    settings: &Settings,
    env: &Env,
    host: HostOs,
    warnings: &mut Vec<String>,
) -> Option<cuno_toolchain::select::Selected> {
    match select(settings, env, host) {
        Selection::Selected(selected) => Some(selected),
        Selection::Different(members) => {
            warnings.push(crate::build::CommandError::DifferentCompilers { members }.to_string());
            None
        }
        Selection::Failed(_) => None,
    }
}

/// The compiler a build with `settings` selects, or the build's error: for
/// the ide commands, which trust the project's settings as the build does
/// and write debugger settings for that compiler (`manifest.md`, "A
/// project's settings and trust").
pub(crate) fn build_compiler(
    settings: &Settings,
    env: &Env,
    host: HostOs,
) -> Result<cuno_toolchain::select::Selected, Box<dyn CunoError>> {
    match select(settings, env, host) {
        Selection::Selected(selected) => Ok(selected),
        Selection::Different(members) => {
            Err(Box::new(crate::build::CommandError::DifferentCompilers {
                members,
            }))
        }
        Selection::Failed(error) => Err(Box::new(error)),
    }
}

/// What `cuno metadata` reports when it leaves out the tools the project's
/// own layer names (`manifest.md`, "A project's settings and trust").
pub(crate) const PROJECT_TOOLS_IGNORED: &str = "cuno metadata does not run the tools .cuno/config.toml names; the compiler is chosen as if those lines were not there";

/// Writes `text` to `out`. A reader that stops early (`| head`) is not a
/// failure of cuno's. Any other failed write leaves a tool waiting for JSON
/// that never comes, so it is an error (`commands.md`, "`cuno metadata`").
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
// Each argument is a separate input; bundling them in a struct would only
// rename them.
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
    let (settings, dropped) = settings.without_project_tools(host.name_case());
    if !dropped.is_empty() {
        shell.warning(PROJECT_TOOLS_IGNORED);
    }
    let mut warnings = Vec::new();
    let compiler =
        selected(&settings, env, host, &mut warnings).map(|s| (s.kind, s.version.to_string()));
    let metadata = describe(&settings, packages, compiler, (host, target), &mut warnings);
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

    /// A reader that closed early is not a failure; any other failed write
    /// is one, and the error says why (`docs/en/specs/commands.md`, "`cuno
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
