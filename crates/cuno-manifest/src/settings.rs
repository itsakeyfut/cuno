//! Resolves every setting once, from every layer. The precedence, highest
//! first, is: command line, environment, `.cuno/config.toml`, `Cuno.toml`,
//! the user-level `config.toml`, defaults
//! (`docs/en/specs/manifest.md`, ".cuno/config.toml";
//! `docs/en/specs/manifest.md`, "Two levels of settings";
//! `docs/en/specs/build.md`, "Output directory").

use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};

use cuno_core::{ColorChoice, CunoError, Env, HostOs, NameCase, cuno_home, paths};
use cuno_toolchain::flags::{BuildSettings, Linker, ProfileSettings, Sanitizers};
use cuno_toolchain::llvm::ExplicitPaths;
use cuno_toolchain::select::{Choices, Constraints, ProjectChoices};

use crate::{
    BaseFiles, BuildTable, CompilerName, Config, ConfigError, ConfigWarning, Layer, Loaded,
    Location, Manifest, OptLevel, Os, Profile, Project, Rule, Runtime, Tool, Warnings, Workspace,
    find_project, find_workspace, load_config, load_package, read_workspace, resolve_path,
    shown_path,
};

/// What the binary gathers from the process for [`resolve`].
#[derive(Clone, Copy)]
pub struct Inputs<'a> {
    /// The current directory.
    pub cwd: &'a Path,
    /// The environment snapshot.
    pub env: &'a Env,
    /// The system cuno runs on, which decides where the cuno home is.
    pub host: HostOs,
    /// The command-line options that are settings.
    pub cli: &'a CliSettings,
    /// How many processors the machine has, which the binary reads: the
    /// number of jobs when no layer sets one.
    pub cores: NonZeroU32,
    /// The source of the file for a base from Git that the project names
    /// (`docs/en/specs/manifest.md`, "Fetching and recording").
    pub bases: &'a dyn BaseFiles,
}

/// The command-line options that are also settings.
#[derive(Clone, Debug, Default)]
pub struct CliSettings {
    /// `--compiler`.
    pub compiler: Option<String>,
    /// `--target-dir`, as written (relative to the current directory).
    pub target_dir: Option<PathBuf>,
    /// `-j, --jobs`.
    pub jobs: Option<NonZeroU32>,
    /// `--priority`.
    pub priority: Option<cuno_core::priority::Priority>,
}

/// A package as the build and every command that reads one take it: where
/// it is and its `Cuno.toml`. One value, so the build, compile_commands.json,
/// doctor and lint are handed the same package, and the dependencies a later
/// milestone adds reach all of them at once.
#[derive(Clone, Debug)]
pub struct ResolvedPackage {
    /// Where the package is.
    pub project: Project,
    /// Its `Cuno.toml`.
    pub manifest: Manifest,
    /// The packages it depends on directly, each resolved with its own
    /// (`docs/en/specs/dependencies.md`, "Resolution"); empty until
    /// `cuno-deps` resolves them.
    pub dependencies: Vec<std::sync::Arc<ResolvedPackage>>,
    /// What kind of package it is, which decides what of it is built
    /// (`docs/en/specs/dependencies.md`, "Using existing libraries
    /// through recipes").
    pub kind: PackageKind,
    /// Where its libraries are loaded from at run time, which the links
    /// that take them record (rpath, RUNPATH): an installed library's
    /// `lib` when a variable named the installation, empty for every
    /// other package (`docs/en/specs/dependencies.md`, "System libraries
    /// (Vulkan SDK, etc.)").
    pub run_dirs: Vec<PathBuf>,
}

/// What kind of package a resolved package is. The readers that decide by
/// kind (which headers are the user's, whether a package has sources to
/// scan, how a dependency is planned) match on it, so a new kind does not
/// compile until each of them handles it. The others ask only whether
/// CMake builds it from a recipe, through [`PackageKind::recipe`]: a new
/// kind that also installs a tree (`lib/`, `bin/`) has to be checked
/// against those by hand, as the compiler will not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PackageKind {
    /// A package cuno builds from its `Cuno.toml` and its sources.
    Sources,
    /// A library from the recipe index that CMake builds from its recipe:
    /// its `manifest` holds only its name, version and `[lib]`.
    Recipe(Box<RecipeBuild>),
    /// A header-only library from the recipe index: its headers, nothing
    /// built (`docs/en/specs/dependencies.md`, "The index and recipes").
    HeaderOnly,
    /// A library from the recipe index installed on the machine
    /// (`system = true`; `docs/en/specs/dependencies.md`, "System libraries
    /// (Vulkan SDK, etc.)").
    Installed,
    /// A library from the recipe index cuno compiles from the sources its
    /// recipe lists (`build-system = "sources"`; `docs/en/specs/
    /// dependencies.md`, "The index and recipes").
    Listed(Box<ListedSources>),
}

impl PackageKind {
    /// How it is built, for a library CMake builds from its recipe.
    pub fn recipe(&self) -> Option<&RecipeBuild> {
        match self {
            PackageKind::Recipe(build) => Some(build.as_ref()),
            PackageKind::Sources
            | PackageKind::HeaderOnly
            | PackageKind::Installed
            | PackageKind::Listed(_) => None,
        }
    }

    /// The recipe's features it is built with, in name order; none for a
    /// package that is not built from a recipe.
    pub fn features(&self) -> &[String] {
        match self {
            PackageKind::Recipe(build) => &build.features,
            PackageKind::Listed(listed) => &listed.features,
            PackageKind::Sources | PackageKind::HeaderOnly | PackageKind::Installed => &[],
        }
    }

    /// Whether it is a library of the recipe index, whose headers the user
    /// cannot edit and which does not use `<NAME>_API`
    /// (`docs/en/specs/dependencies.md`, "Building together with
    /// dependencies").
    pub fn from_index(&self) -> bool {
        match self {
            PackageKind::Sources => false,
            PackageKind::Recipe(_)
            | PackageKind::HeaderOnly
            | PackageKind::Installed
            | PackageKind::Listed(_) => true,
        }
    }
}

/// What a library cuno compiles from its recipe's list is built from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListedSources {
    /// The sources, absolute, in the order the recipe and then its
    /// features list them.
    pub sources: Vec<PathBuf>,
    /// The recipe's features turned on, in name order: their sources are
    /// in `sources`.
    pub features: Vec<String>,
}

/// What a library from a recipe is built from and with, resolved before the
/// compiler is chosen; the build adds the compiler and runs CMake
/// (`docs/en/specs/dependencies.md`, "Building").
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecipeBuild {
    /// The fetched source, the directory holding its `CMakeLists.txt`.
    pub source: PathBuf,
    /// Whether the source may change: a vendored copy, which its user may
    /// edit, rather than a fetched one fixed by its digest
    /// (`docs/en/specs/dependencies.md`, "vendor (dependencies kept in the
    /// repository)").
    pub editable: bool,
    /// This project's copy of what it installs, under the output
    /// directory: `install/` under it.
    pub dir: PathBuf,
    /// Where builds are kept across projects, each in a directory of its
    /// key (`docs/en/specs/dependencies.md`, "Building"): cuno home's
    /// `builds/`.
    pub builds: PathBuf,
    /// The CMake cache variables the recipe sets, in name order.
    pub options: std::collections::BTreeMap<String, String>,
    /// The libraries in the install's `lib/` a dependent links, by name.
    pub links: Vec<String>,
    /// The recipe's features turned on, in name order: their settings are
    /// in `options`.
    pub features: Vec<String>,
    /// The CMake cuno fetched, at its pinned version.
    pub cmake: PathBuf,
    /// The Ninja cuno fetched, at its pinned version.
    pub ninja: PathBuf,
}

impl RecipeBuild {
    /// This project's copy of what CMake installed: its `include/`,
    /// `lib/` and `bin/`.
    pub fn install_dir(&self) -> PathBuf {
        self.dir.join("install")
    }
}

impl ResolvedPackage {
    /// The package at `root` whose `Cuno.toml` is `manifest`, with no
    /// dependencies resolved.
    pub fn new(root: impl Into<PathBuf>, manifest: Manifest) -> ResolvedPackage {
        ResolvedPackage {
            project: Project { root: root.into() },
            manifest,
            dependencies: Vec::new(),
            kind: PackageKind::Sources,
            run_dirs: Vec::new(),
        }
    }

    /// How it is built, for a library CMake builds from its recipe.
    pub fn recipe(&self) -> Option<&RecipeBuild> {
        self.kind.recipe()
    }

    /// The package root.
    pub fn root(&self) -> &Path {
        &self.project.root
    }

    /// Every package this one depends on, directly or not, each once, in
    /// build order: a package after every package it depends on. The
    /// resolution has refused cycles and two packages of one name.
    pub fn dependencies_in_build_order(&self) -> Vec<&ResolvedPackage> {
        fn visit<'a>(package: &'a ResolvedPackage, out: &mut Vec<&'a ResolvedPackage>) {
            for dependency in &package.dependencies {
                if out
                    .iter()
                    .any(|p| p.manifest.package.name == dependency.manifest.package.name)
                {
                    continue;
                }
                visit(dependency, out);
                out.push(dependency);
            }
        }
        let mut out = Vec::new();
        visit(self, &mut out);
        out
    }
}

/// The output directory as `resolve` settled it: in its plain form, never
/// the project root or above it, inside the project when the project's
/// own files chose it, and lexical, so the build's layout, the mark that
/// claims it and `cuno clean` name the same directory (`build.md`,
/// "Output directory"). Only `resolve` makes one, so nothing downstream can
/// be handed a path that skipped those checks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutputDir(PathBuf);

impl OutputDir {
    /// The output directory of the package at `root` when nothing sets
    /// `target-dir`: its `target`. Always inside the package, so it needs
    /// none of the checks a written one does.
    pub fn default_in(root: &Path) -> OutputDir {
        OutputDir(paths::lexical(&root.join("target")))
    }

    /// The directory.
    pub fn as_path(&self) -> &Path {
        &self.0
    }

    /// An output directory taken as it is, for other crates' tests, which
    /// have no project to resolve. Never for production code: the checks
    /// `resolve` makes are what the type stands for.
    #[doc(hidden)]
    pub fn for_tests(path: impl Into<PathBuf>) -> OutputDir {
        OutputDir(path.into())
    }
}

impl AsRef<Path> for OutputDir {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

/// Every setting, resolved once for the commands to share.
#[derive(Clone, Debug)]
pub struct Settings {
    /// The project and its `Cuno.toml`; `None` outside a project, and at a
    /// workspace's root, which holds no package.
    pub project: Option<ResolvedPackage>,
    /// The workspace the project belongs to, or whose root the command ran
    /// in (`manifest.md`, "Workspaces (`[workspace]`)").
    pub workspace: Option<Workspace>,
    /// Every member of the workspace, resolved with its dependencies: empty
    /// until the dependencies are resolved, and outside a workspace.
    pub members: Vec<ResolvedPackage>,
    /// The cuno home.
    pub home: PathBuf,
    /// The compiler named by each layer, for the selector to rank.
    pub compiler: Choices,
    /// `[toolchain.version]` of `Cuno.toml`.
    pub constraints: Constraints,
    /// `[toolchain.paths]`, merged per tool: the project's over the user's.
    pub paths: BTreeMap<Tool, PathBuf>,
    /// `[toolchain.paths]` of the user-level config alone, for `cuno fmt`,
    /// which does not run what a project names (`manifest.md`, "A
    /// project's settings and trust").
    pub user_paths: BTreeMap<Tool, PathBuf>,
    /// The output directory, normalized with `paths::lexical`: every user of
    /// it (the build's layout, the mark claiming it, `cuno clean`) names the
    /// same directory.
    pub target_dir: OutputDir,
    /// `-j`, then `[build] jobs` of the project's and the user's
    /// configuration, then the number of CPU cores.
    pub jobs: NonZeroU32,
    /// `--priority`, then `[build] priority` of the project's and the
    /// user's configuration, then `low` (`docs/en/specs/build.md`,
    /// "Parallelism and priority").
    pub priority: cuno_core::priority::Priority,
    /// `[term] color` of the configuration files. It ranks below `--color`
    /// and above `NO_COLOR`, which are the binary's (`commands.md`,
    /// "Available for all commands").
    pub color: Option<ColorChoice>,
    /// `[term] verbose` of the configuration files.
    pub verbose: bool,
    /// Each dependency's source as `cuno tree` shows it, by name: empty
    /// until the dependencies are resolved, and for a project with none
    /// (`docs/en/specs/commands.md`, "`cuno build` / `cuno check`"). Kept
    /// here, beside [`Settings::project`] that resolving also fills, so the
    /// build is handed it as a value: `cuno-build` may not depend on
    /// `cuno-deps` (`docs/en/specs/architecture.md`).
    pub dependency_sources: BTreeMap<String, String>,
    /// The recipe index `[index] path` names in the user's config, if any
    /// (`docs/en/specs/manifest.md`, "`[index]`").
    pub index: Option<PathBuf>,
    /// `[alias]` of both configs, the project's entry for a name over the
    /// user's (`docs/en/specs/manifest.md`, "`[alias]`").
    pub aliases: BTreeMap<String, crate::Alias>,
    /// Where the project keeps its vendored dependencies, `[vendor] dir` in
    /// its `.cuno/config.toml`, if it does (`docs/en/specs/dependencies.md`,
    /// "vendor (dependencies kept in the repository)").
    pub vendor: Option<PathBuf>,
}

impl Settings {
    /// The LLVM tool paths, for detection.
    pub fn llvm_paths(&self) -> ExplicitPaths {
        let path = |tool| self.paths.get(&tool).cloned();
        ExplicitPaths {
            clang: path(Tool::Clang),
            clang_cl: path(Tool::ClangCl),
            clang_format: path(Tool::ClangFormat),
            clang_tidy: path(Tool::ClangTidy),
            apple_clang: path(Tool::AppleClang),
        }
    }

    /// `[toolchain.paths] msvc`: the only Visual Studio to use, when written.
    pub fn msvc_path(&self) -> Option<&Path> {
        self.paths.get(&Tool::Msvc).map(PathBuf::as_path)
    }

    /// `[toolchain.paths] gcc`: the only GCC to use, when written.
    pub fn gcc_path(&self) -> Option<&Path> {
        self.paths.get(&Tool::Gcc).map(PathBuf::as_path)
    }
}

/// The `[term]` settings, which every command applies before its work.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Term {
    /// `[term] color`.
    pub color: Option<ColorChoice>,
    /// `[term] verbose`.
    pub verbose: bool,
}

/// The cuno home, with its error converted to a configuration error.
fn home_dir(env: &Env, host: HostOs) -> Result<PathBuf, ConfigError> {
    cuno_home(env, host).map_err(|e| ConfigError {
        message: e.to_string(),
        location: None,
        help: e.help(),
        quoted: Vec::new(),
    })
}

/// What `cuno new` reads: the `[term]` of the user's
/// `<cuno home>/config.toml` alone, not any project around `cwd`, which is
/// not the new package's (`docs/en/specs/commands.md`, "Available for all
/// commands"). A file that cannot be read is an error, as for every
/// command; `cwd` only shapes how its path is shown.
pub fn resolve_user(env: &Env, host: HostOs, cwd: &Path) -> Result<Loaded<Term>, ConfigError> {
    let home = home_dir(env, host)?;
    let file = home.join("config.toml");
    let user = load_config(&file, &shown_path(&file, cwd), &home, Layer::User)?;
    crate::refuse_misspelt(&user.warnings)?;
    Ok(Loaded {
        value: Term {
            color: user.value.color,
            verbose: user.value.verbose.unwrap_or(false),
        },
        warnings: user.warnings,
    })
}

/// Reads every layer and resolves every setting. Warnings from all files
/// come back together: `Cuno.toml`'s, then `.cuno/config.toml`'s, then the
/// user-level file's.
pub fn resolve(inputs: Inputs<'_>) -> Result<Loaded<Settings>, ConfigError> {
    let Inputs {
        cwd,
        env,
        host,
        cli,
        cores,
        bases,
    } = inputs;
    // Paths compare as this host's file systems compare names, not as its
    // environment's variable names do (`docs/en/specs/manifest.md`, "File
    // layout").
    let case = host.name_case();
    let home = home_dir(env, host)?;
    let mut warnings: Vec<ConfigWarning> = Vec::new();

    // The nearest `Cuno.toml` is a package's, or a workspace root's; a
    // package's may belong to a workspace above it, whose root then holds
    // the project's `.cuno/config.toml` and output directory
    // (`manifest.md`, "Workspaces (`[workspace]`)").
    let mut workspace = None;
    let project = match find_project(cwd, case)? {
        Some(found) => match read_workspace(&found.root, cwd, case, bases)? {
            Some(root) => {
                warnings.extend(root.warnings);
                workspace = Some(root.value);
                None
            }
            None => {
                // The workspace first: a member is read with what it gives.
                let around = find_workspace(&found.root, cwd, case, bases)?;
                let manifest =
                    load_package(&found, around.as_ref().map(|w| &w.value), case, cwd, bases)?;
                warnings.extend(manifest.warnings);
                if let Some(around) = around {
                    warnings.extend(around.warnings);
                    workspace = Some(around.value);
                }
                Some((found, manifest.value))
            }
        },
        None => None,
    };
    // Where the project's own files are: the workspace's root when the
    // project is in a workspace.
    let project_root: Option<PathBuf> = workspace
        .as_ref()
        .map(|w| w.root.clone())
        .or_else(|| project.as_ref().map(|(p, _)| p.root.clone()));
    let local = match &project_root {
        Some(root) => {
            let file = root.join(".cuno").join("config.toml");
            let config = load_config(&file, &shown_path(&file, cwd), root, Layer::Project)?;
            warnings.extend(config.warnings);
            Some((file, config.value))
        }
        None => None,
    };
    // One output directory for a workspace: a member names none of its own
    // (`manifest.md`, "What is shared").
    if let (Some(_), Some((found, manifest))) = (&workspace, &project)
        && let Some(dir) = &manifest.target_dir
    {
        return Err(ConfigError {
            message: format!(
                "`build.target-dir` in {} is not used in a workspace, which has one output directory",
                shown_path(&found.manifest(), cwd).display()
            ),
            location: Some(dir.location.clone()),
            help: Some(
                "remove it, and set `target-dir` in the workspace root's .cuno/config.toml"
                    .to_owned(),
            ),
            quoted: Vec::new(),
        });
    }
    let user_file = home.join("config.toml");
    // A project whose `.cuno` is the cuno home (one at the user's home
    // directory) has one file for both layers: it is read once, as the
    // project's.
    let same_file = local
        .as_ref()
        .is_some_and(|(file, _)| paths::same(file, &user_file, case));
    let user = if same_file {
        Config::default()
    } else {
        let user = load_config(&user_file, &shown_path(&user_file, cwd), &home, Layer::User)?;
        warnings.extend(user.warnings);
        user.value
    };

    let manifest = project.as_ref().map(|(_, m)| m);
    let local_file = local.as_ref().map(|(file, _)| file.clone());
    let local = local.as_ref().map(|(_, c)| c);
    let from_env = |name| env.set_value(name).map(|value| value.to_owned());

    // Every layer that sets an output directory, highest first: command
    // line, environment, project config, Cuno.toml, user config. Each is
    // checked, winning or not, and the first wins (build.md, "Output
    // directory"): the order they are pushed in is the precedence.
    let guarded = project_root.as_deref().unwrap_or(cwd);
    let in_project = project_root.is_some();
    let mut layers: Vec<(PathBuf, String)> = Vec::new();
    let from_command = [
        ("--target-dir", cli.target_dir.clone()),
        (
            "CUNO_TARGET_DIR",
            from_env("CUNO_TARGET_DIR").map(PathBuf::from),
        ),
    ];
    for (name, dir) in from_command {
        let Some(dir) = dir else { continue };
        let invalid = |why: String| ConfigError {
            message: format!("{name} is `{}`, {why}", dir.display()),
            location: None,
            help: Some(
                "write an absolute path, or a path relative to the current directory".to_owned(),
            ),
            quoted: Vec::new(),
        };
        if dir.as_os_str().is_empty() {
            return Err(invalid("which is empty".to_owned()));
        }
        let resolved = resolve_path(&dir, cwd)
            .map_err(|_| invalid("which depends on the current drive".to_owned()))?;
        let resolved = plain_output_dir(&resolved, name, None)?;
        check_output_dir(&resolved, name, None, guarded, in_project, case)?;
        layers.push((resolved, name.to_owned()));
    }
    let config_file = local
        .zip(local_file)
        .map(|(c, file)| (c.target_dir.clone(), file));
    let manifest_file = project
        .as_ref()
        .map(|(p, m)| (m.target_dir.clone(), p.manifest()));
    let files = config_file
        .into_iter()
        .chain(manifest_file)
        .map(|(dir, file)| (dir, file, true))
        .chain([(user.target_dir.clone(), user_file.clone(), false)]);
    for (dir, file, carried_by_project) in files {
        let Some(dir) = dir else { continue };
        let source = format!("`build.target-dir` in {}", shown_path(&file, cwd).display());
        if dir.written.as_os_str().is_empty() {
            return Err(ConfigError {
                message: format!("{source} is empty"),
                location: Some(dir.location),
                help: Some("write the output directory, such as \"target\"".to_owned()),
                quoted: Vec::new(),
            });
        }
        let resolved = plain_output_dir(&dir.path, &source, Some(&dir.location))?;
        check_output_dir(
            &resolved,
            &source,
            Some(&dir.location),
            guarded,
            in_project,
            case,
        )?;
        // A file a cloned project carries must not make `cuno clean`
        // delete what lies outside it (build.md, "Output directory"). The
        // user's own config, the environment and the command line may.
        if carried_by_project && !paths::within(&resolved, guarded, case) {
            return Err(ConfigError {
                message: format!(
                    "{source} points outside the project: {}",
                    resolved.display()
                ),
                location: Some(dir.location),
                help: Some(
                    "set it in the user-level config, CUNO_TARGET_DIR or --target-dir to put the output outside the project".to_owned(),
                ),
                quoted: Vec::new(),
            });
        }
        layers.push((resolved, source));
    }
    // Normalized once, here, so the build's layout, the mark that claims the
    // directory and `cuno clean` all name the same one: where the system
    // resolves `..` after following a link (Unix, or a `\\?\` path on
    // Windows), `a/link/../out` is another directory than the lexical one the
    // layout fills.
    let target_dir = layers.into_iter().next().map_or_else(
        || OutputDir::default_in(guarded),
        |(dir, _)| OutputDir(paths::lexical(&dir)),
    );

    let mut paths = user.paths.clone();
    if let Some(local) = local {
        paths.extend(local.paths.clone());
    }

    // Inside the project: a dependency's copy the project does not hold
    // would not travel with it (`manifest.md`, "`[vendor]`").
    let vendor = match (local.and_then(|c| c.vendor.clone()), project_root.as_ref()) {
        (Some(dir), Some(project_root)) => {
            let resolved = paths::lexical(&dir.path);
            if !paths::within(&resolved, project_root, case) {
                return Err(ConfigError {
                    message: format!(
                        "`vendor.dir` in .cuno/config.toml points outside the project: {}",
                        resolved.display()
                    ),
                    location: Some(dir.location),
                    help: Some("keep vendored dependencies inside the project".to_owned()),
                    quoted: Vec::new(),
                });
            }
            Some(resolved)
        }
        _ => None,
    };

    let compiler = Choices {
        cli: cli.compiler.clone(),
        env: from_env("CUNO_COMPILER").map(|v| v.to_string_lossy().into_owned()),
        // At a workspace's root no package is the project: its
        // `[workspace.toolchain]` is what every member asks for.
        project: local.map(|c| match manifest {
            Some(m) => m.project_choices(c.compiler.clone()),
            None => ProjectChoices {
                config: c.compiler.clone(),
                manifest: None,
                workspace: (workspace.as_ref())
                    .and_then(|w| w.inherited.compiler().map(str::to_owned)),
                base: (workspace.as_ref())
                    .and_then(|w| w.inherited.base_compiler().map(str::to_owned)),
                base_file: (workspace.as_ref())
                    .and_then(|w| w.inherited.base_file().map(Path::to_owned)),
            },
        }),
        user: user.compiler.clone(),
    };

    let settings = Settings {
        home,
        compiler,
        constraints: (manifest.map(|m| m.constraints.clone()))
            .or_else(|| (workspace.as_ref()).map(|w| w.inherited.constraints().clone()))
            .unwrap_or_default(),
        paths,
        // One file serving both layers is the user's own config, read as
        // the project's above: its tool paths are the user's too.
        user_paths: if same_file {
            local.map(|c| c.paths.clone()).unwrap_or_default()
        } else {
            user.paths.clone()
        },
        target_dir,
        jobs: cli
            .jobs
            .or_else(|| local.and_then(|c| c.jobs))
            .or(user.jobs)
            .unwrap_or(cores),
        priority: cli
            .priority
            .or_else(|| local.and_then(|c| c.priority))
            .or(user.priority)
            .unwrap_or_default(),
        color: local.and_then(|c| c.color).or(user.color),
        verbose: local
            .and_then(|c| c.verbose)
            .or(user.verbose)
            .unwrap_or(false),
        dependency_sources: BTreeMap::new(),
        index: user.index.clone(),
        // Collected in order, a later entry over an earlier: the project's.
        aliases: (user.aliases.iter())
            .chain(local.iter().flat_map(|c| &c.aliases))
            .map(|(name, alias)| (name.clone(), alias.clone()))
            .collect(),
        vendor,
        workspace,
        members: Vec::new(),
        project: project.map(|(project, manifest)| ResolvedPackage {
            project,
            manifest,
            dependencies: Vec::new(),
            kind: PackageKind::Sources,
            run_dirs: Vec::new(),
        }),
    };
    // Every file read here is the user's to fix: a misspelt key in one is
    // an error (`docs/en/specs/manifest.md`, "Unknown keys").
    crate::refuse_misspelt(&warnings)?;
    Ok(Loaded {
        value: settings,
        warnings,
    })
}

/// `dir`, the output directory `source` gives, without
/// Windows' `\\?\` prefix, or the error when its plain form would name
/// another place (build.md, "Output directory"): MSVC's link driver breaks
/// `\\?\` object paths, so every compiler is given the plain form.
fn plain_output_dir(
    dir: &Path,
    source: &str,
    location: Option<&Location>,
) -> Result<PathBuf, ConfigError> {
    paths::plain(dir).ok_or_else(|| ConfigError {
        message: format!(
            r"{source} is `{}`, which cannot be written without \\?\",
            // A `\\?\` path is absolute, so it is shown as it was written:
            // resolving it against a base leaves it as it is.
            dir.display()
        ),
        location: location.cloned(),
        help: Some(r"write the output directory without \\?\".to_owned()),
        quoted: Vec::new(),
    })
}

/// Refuses an output directory that is the project root, or outside a
/// project the current directory, or a directory above it: `cuno clean`
/// deletes the output directory (build.md, "Output directory").
fn check_output_dir(
    dir: &Path,
    source: &str,
    location: Option<&Location>,
    guarded: &Path,
    has_project: bool,
    case: NameCase,
) -> Result<(), ConfigError> {
    if !paths::within(guarded, dir, case) {
        return Ok(());
    }
    Err(ConfigError {
        message: format!(
            "the output directory `{}` ({source}) is {} or a directory above it",
            dir.display(),
            if has_project { "the project root" } else { "the current directory" },
        ),
        location: location.cloned(),
        help: Some(
            "choose a directory inside the project, such as `target`; `cuno clean` deletes the output directory".to_owned(),
        ),
        quoted: Vec::new(),
    })
}

/// The value of each of these when no layer sets it (`manifest.md`,
/// "`[build]`"): the C runtime, whether exceptions are on, whether RTTI is.
const DEFAULT_RUNTIME: Runtime = Runtime::Dynamic;
const DEFAULT_EXCEPTIONS: bool = true;
const DEFAULT_RTTI: bool = true;

/// The warning `cuno fmt` shows when it drops the clang-format a project
/// names.
pub const PROJECT_CLANG_FORMAT_IGNORED: &str = "cuno fmt does not run the clang-format .cuno/config.toml names; it is chosen as if that line were not there";

impl Settings {
    /// These settings with the user's `[toolchain.paths]` alone, as `cuno
    /// fmt` and `cuno metadata` take them: they run no tool a project names
    /// (`manifest.md`, "A project's settings and trust"). Also returns the
    /// tools, in `Tool` order, whose path this changed, which those commands
    /// warn about. The same file spelled another way (in another case,
    /// where `case` ignores it) is not another path, so it is not reported.
    pub fn without_project_tools(mut self, case: NameCase) -> (Settings, Vec<Tool>) {
        let tools: std::collections::BTreeSet<Tool> =
            (self.paths.keys().chain(self.user_paths.keys()))
                .copied()
                .collect();
        let dropped = tools
            .into_iter()
            .filter(
                |tool| match (self.paths.get(tool), self.user_paths.get(tool)) {
                    (Some(project), Some(user)) => !paths::same(project, user, case),
                    (project, user) => project.is_some() != user.is_some(),
                },
            )
            .collect();
        self.paths = self.user_paths.clone();
        (self, dropped)
    }
}

impl Manifest {
    /// The compiler this package asks for, with `config`, the project
    /// config's: its own `[toolchain] compiler`, then its workspace's.
    pub fn project_choices(&self, config: Option<String>) -> ProjectChoices {
        ProjectChoices {
            config,
            manifest: self.compiler.clone(),
            workspace: self.workspace_compiler.clone(),
            base: self.base_compiler.clone(),
            base_file: self.base_file.clone(),
        }
    }

    /// This manifest, a dependency's, as its build uses it within the build
    /// of `root` for `os`, the OS the build targets (`dependencies.md`,
    /// "Building together with dependencies"): the root's profiles, and the
    /// root's `runtime`, `exceptions`, `rtti` and `linker` in every layer.
    /// Also returns, as the spec words them, a warning for each of its own
    /// `runtime`, `exceptions` and `rtti` that differs from the root's in a
    /// layer the build uses, and for each profile it has. Its own `linker`
    /// is dropped without a warning: it decides only how a program links,
    /// and the program is the root's.
    pub fn as_dependency_of(mut self, root: &Manifest, os: Os) -> (Manifest, Vec<String>) {
        // Every field is named, so that a field added to `Manifest` does not
        // compile until this match decides whether a dependency's build
        // takes it as written or from the root. A field holding build
        // settings that passed through unchecked would let a dependency
        // choose its own C runtime without anyone seeing it.
        let Manifest {
            // As written: what the package is, and what it builds.
            package: _,
            bins: _,
            dependencies: _,
            lib: _,
            test: _,
            fmt: _,
            lint: _,
            // As written: the dependency's own compiler choice and
            // conditions, which selection reads, and its own output
            // directory, which a dependency's build does not use.
            compiler: _,
            workspace_compiler: _,
            base_compiler: _,
            base_file: _,
            constraints: _,
            target_dir: _,
            // Its own flags (`dependencies.md`, "Building together with
            // dependencies"), its workspace's as much as its own.
            compiler_flags: _,
            workspace_compiler_flags: _,
            // Taken from the root below, as `[build]` is.
            workspace_build: _,
            // Taken from the root below.
            build: _,
            platform: _,
            profile_build: _,
            profiles: _,
            // Its own written profiles are warned about below. Its
            // workspace's profile layer is taken below, only within the
            // root's workspace. Where its workspace is stays as written.
            written_profiles: _,
            workspace_profile_build: _,
            workspace_root: _,
        } = &self;
        let name = &self.package.name;
        let root_name = &root.package.name;
        let (own, roots) = (Compatibility::of(&self, os), Compatibility::of(root, os));
        let mut warnings = Vec::new();
        // Each compared with the root's value, or the default where the
        // root sets none.
        let runtime = roots.runtime.unwrap_or(DEFAULT_RUNTIME);
        if let Some(v) = own.runtime
            && v != runtime
        {
            warnings.push(format!(
                "{name} sets `runtime = \"{}\"`, which the build of {root_name} overrides with \"{}\"",
                v.as_str(),
                runtime.as_str()
            ));
        }
        for (key, own, root, default) in [
            (
                "exceptions",
                own.exceptions,
                roots.exceptions,
                DEFAULT_EXCEPTIONS,
            ),
            ("rtti", own.rtti, roots.rtti, DEFAULT_RTTI),
        ] {
            let root = root.unwrap_or(default);
            if let Some(v) = own
                && v != root
            {
                warnings.push(format!(
                    "{name} sets `{key} = {v}`, which the build of {root_name} overrides with {root}"
                ));
            }
        }
        // A `[profile.<name>.build]` is recorded with its `[profile.<name>]`;
        // a workspace's profile is not the dependency's own.
        for profile in &self.written_profiles {
            warnings.push(format!(
                "{name} has [profile.{}], which a dependency's build does not use",
                profile.as_str()
            ));
        }

        self.build = with_root(std::mem::take(&mut self.build), Some(&root.build));
        // The root's workspace layer decides as its `[build]` does, whether
        // or not the dependency is a member too.
        if self.workspace_build.is_some() || root.workspace_build.is_some() {
            let own = self.workspace_build.take().unwrap_or_default();
            self.workspace_build = Some(with_root(own, root.workspace_build.as_ref()));
        }
        let oses: BTreeSet<Os> = self
            .platform
            .keys()
            .chain(root.platform.keys())
            .copied()
            .collect();
        for os in oses {
            let own = self.platform.remove(&os).unwrap_or_default();
            self.platform
                .insert(os, with_root(own, root.platform.get(&os)));
        }
        // The root's profiles, and of its profile build tables only what
        // decides binary compatibility. A member of the root's workspace
        // takes that workspace's profile layer whole, as a member, so its
        // code reads a header's macros as the others do. Any other
        // dependency takes only what decides binary compatibility
        // (`docs/en/specs/manifest.md`, "Inherited settings").
        let same_workspace =
            self.workspace_root.is_some() && self.workspace_root == root.workspace_root;
        self.workspace_profile_build = root
            .workspace_profile_build
            .iter()
            .map(|(profile, table)| {
                let table = match same_workspace {
                    true => table.clone(),
                    false => with_root(BuildTable::default(), Some(table)),
                };
                (*profile, table)
            })
            .collect();
        self.profiles = root.profiles.clone();
        self.profile_build = root
            .profile_build
            .iter()
            .map(|(profile, table)| (*profile, with_root(BuildTable::default(), Some(table))))
            .collect();
        (self, warnings)
    }

    /// `[build]`, then `[platform.<os>.build]`, `[build.<compiler>]` and
    /// `[profile.<profile>.build]`: lists appended, single values overridden
    /// (`manifest.md`, "Settings layering"), then the defaults.
    pub fn build_settings(
        &self,
        os: Os,
        compiler: CompilerName,
        profile: Profile,
    ) -> BuildSettings {
        let mut out = BuildSettings {
            warnings: Warnings::All,
            warnings_as_errors: false,
            hardening: cuno_toolchain::flags::Hardening::None,
            defines: Vec::new(),
            include_dirs: Vec::new(),
            links: Vec::new(),
            lib_dirs: Vec::new(),
            link_flags: Vec::new(),
            flags: Vec::new(),
            runtime: DEFAULT_RUNTIME,
            linker: cuno_toolchain::flags::Linker::Default,
            exceptions: DEFAULT_EXCEPTIONS,
            rtti: DEFAULT_RTTI,
        };
        for layer in self.layers(os, Some(compiler), Some(profile)) {
            let table = match layer {
                BuildLayer::Table(table) => table,
                BuildLayer::CompilerFlags(flags) => {
                    out.flags.extend(flags.iter().cloned());
                    continue;
                }
            };
            if let Some(v) = table.warnings {
                out.warnings = v;
            }
            if let Some(v) = table.warnings_as_errors {
                out.warnings_as_errors = v;
            }
            if let Some(v) = table.hardening {
                out.hardening = v;
            }
            out.defines.extend(table.defines.iter().flatten().cloned());
            out.include_dirs
                .extend(table.include_dirs.iter().flatten().cloned());
            out.links.extend(table.links.iter().flatten().cloned());
            out.lib_dirs
                .extend(table.lib_dirs.iter().flatten().cloned());
            out.link_flags
                .extend(table.link_flags.iter().flatten().cloned());
            if let Some(v) = table.linker {
                out.linker = v;
            }
            if let Some(v) = table.runtime {
                out.runtime = v;
            }
            if let Some(v) = table.exceptions {
                out.exceptions = v;
            }
            if let Some(v) = table.rtti {
                out.rtti = v;
            }
        }
        out
    }

    /// The `[[build.rule]]` a build for `os` in `profile` runs: `[build]`'s,
    /// then `[platform.<os>.build]`'s, then `[profile.<profile>.build]`'s,
    /// added rather than replaced (`build.md`, "Custom rules").
    pub fn rules(&self, os: Os, profile: Profile) -> Vec<&Rule> {
        self.layers(os, None, Some(profile))
            .into_iter()
            .flat_map(|layer| match layer {
                BuildLayer::Table(table) => &table.rules[..],
                BuildLayer::CompilerFlags(_) => &[],
            })
            .collect()
    }

    /// The patterns of the sources a build for `os` in `profile` leaves out
    /// of its unity batches, `Some` (empty when none) when it has a unity
    /// build and `None` when not: `unity` as the layers override it,
    /// `unity-exclude` as they append it (`build.md`, "Build settings").
    pub fn unity(&self, os: Os, profile: Profile) -> Option<Vec<crate::UnityExclude>> {
        let mut on = false;
        let mut exclude = Vec::new();
        for layer in self.layers(os, None, Some(profile)) {
            if let BuildLayer::Table(table) = layer {
                on = table.unity.unwrap_or(on);
                exclude.extend(table.unity_exclude.iter().flatten().cloned());
            }
        }
        on.then_some(exclude)
    }

    /// The header a build for `os` in `profile` precompiles, as the layers
    /// override `precompiled-header`; `""` in a later layer turns off an
    /// earlier layer's (`build.md`, "Build settings").
    pub fn precompiled_header(&self, os: Os, profile: Profile) -> Option<PathBuf> {
        let mut header = None;
        for layer in self.layers(os, None, Some(profile)) {
            if let BuildLayer::Table(table) = layer {
                header = table.precompiled_header.clone().or(header);
            }
        }
        header.filter(|h| !h.as_os_str().is_empty())
    }

    /// The layers of build settings that apply, in the order a later one
    /// wins over or appends to an earlier: `[workspace.build]`, `[build]`,
    /// `[platform.<os>.build]`, `[workspace.build.<compiler>]` and
    /// `[build.<compiler>]` when a compiler is given,
    /// `[profile.<profile>.build]` when a profile is; an absent one is left
    /// out (`manifest.md`, "Settings layering", "Inherited settings").
    /// Every walk of the layers takes them from here, so the order is
    /// written once.
    fn layers(
        &self,
        os: Os,
        compiler: Option<CompilerName>,
        profile: Option<Profile>,
    ) -> Vec<BuildLayer<'_>> {
        let mut layers: Vec<BuildLayer<'_>> = (self.workspace_build.iter())
            .map(BuildLayer::Table)
            .collect();
        layers.push(BuildLayer::Table(&self.build));
        layers.extend(self.platform.get(&os).map(BuildLayer::Table));
        for flags in [&self.workspace_compiler_flags, &self.compiler_flags] {
            layers.extend(
                compiler
                    .and_then(|c| flags.get(&c.flags_table()))
                    .map(|flags| BuildLayer::CompilerFlags(flags)),
            );
        }
        for profile in profile.map(|p| self.lineage(p)).unwrap_or_default() {
            layers.extend((self.workspace_profile_build.get(&profile)).map(BuildLayer::Table));
            layers.extend(self.profile_build.get(&profile).map(BuildLayer::Table));
        }
        layers
    }

    /// `profile` and the profiles it inherits, from the built-in profile the
    /// chain ends at to `profile` itself: the order in which their settings
    /// are layered (`build.md`, "Profiles"). Reading the manifest already
    /// rejected a chain that does not end. A profile the manifest lacks
    /// panics, so the caller checks [`Manifest::has_profile`] first.
    pub fn lineage(&self, profile: Profile) -> Vec<Profile> {
        // Otherwise it would be read as `dev`: a success with the wrong
        // flags.
        assert!(
            self.has_profile(profile),
            "{} has no profile `{}`",
            self.package.name,
            profile.as_str()
        );
        let mut chain = vec![profile];
        while let Some(parent) = self
            .profiles
            .get(&chain[chain.len() - 1])
            .and_then(|t| t.inherits)
        {
            chain.push(parent);
        }
        chain.reverse();
        chain
    }

    /// Whether this manifest has `profile`: a built-in one, or one it
    /// defines.
    pub fn has_profile(&self, profile: Profile) -> bool {
        profile.is_built_in() || self.profiles.contains_key(&profile)
    }

    /// `[profile.<profile>]` over the built-in defaults of `dev` or
    /// `release`, a custom profile's over those of what it inherits.
    pub fn profile_settings(&self, profile: Profile) -> ProfileSettings {
        let chain = self.lineage(profile);
        let mut out = if chain[0] == Profile::RELEASE {
            ProfileSettings {
                opt_level: OptLevel::O3,
                debug_info: false,
                debug_assertions: false,
                lto: false,
                sanitize: Sanitizers::default(),
                coverage: false,
            }
        } else {
            ProfileSettings {
                opt_level: OptLevel::O0,
                debug_info: true,
                debug_assertions: true,
                lto: false,
                sanitize: Sanitizers::default(),
                coverage: false,
            }
        };
        for table in chain.iter().filter_map(|p| self.profiles.get(p)) {
            out.opt_level = table.opt_level.unwrap_or(out.opt_level);
            out.debug_info = table.debug_info.unwrap_or(out.debug_info);
            out.debug_assertions = table.debug_assertions.unwrap_or(out.debug_assertions);
            out.lto = table.lto.unwrap_or(out.lto);
            out.sanitize = table.sanitize.unwrap_or(out.sanitize);
            out.coverage = table.coverage.unwrap_or(out.coverage);
        }
        out
    }
}

/// The `runtime`, `exceptions`, `rtti` and `linker` a manifest sets in the
/// layers a build for one OS uses outside a profile: a member's `[workspace.build]`,
/// `[build]`, then `[platform.<OS>.build]`, as [`Manifest::build_settings`]
/// layers them.
/// `[build.<compiler>]` holds only flags, and a dependency's profiles are
/// not used, so neither is read here. A dependency is built with its
/// root's, so two roots sharing it must agree on them
/// (`docs/en/specs/manifest.md`, "What is shared").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Compatibility {
    /// `runtime`, if written.
    pub runtime: Option<Runtime>,
    /// `exceptions`, if written.
    pub exceptions: Option<bool>,
    /// `rtti`, if written.
    pub rtti: Option<bool>,
    /// `linker`, if written: it decides how a shared library the roots
    /// share is linked, not its binary compatibility.
    pub linker: Option<Linker>,
}

impl Manifest {
    /// What a dependency of this package, as its root, is built with for
    /// `os` ([`Compatibility`]).
    pub fn compatibility(&self, os: Os) -> Compatibility {
        Compatibility::of(self, os)
    }
}

impl Compatibility {
    fn of(manifest: &Manifest, os: Os) -> Compatibility {
        let mut out = Compatibility {
            runtime: None,
            exceptions: None,
            rtti: None,
            linker: None,
        };
        for layer in manifest.layers(os, None, None) {
            let BuildLayer::Table(table) = layer else {
                continue;
            };
            out.runtime = table.runtime.or(out.runtime);
            out.exceptions = table.exceptions.or(out.exceptions);
            out.rtti = table.rtti.or(out.rtti);
            out.linker = table.linker.or(out.linker);
        }
        out
    }
}

/// One layer of build settings (`manifest.md`, "Settings layering").
#[derive(Debug, PartialEq)]
enum BuildLayer<'a> {
    /// `[build]`, `[platform.<os>.build]` or `[profile.<profile>.build]`.
    Table(&'a BuildTable),
    /// `[build.<compiler>]`, which holds only flags.
    CompilerFlags(&'a [String]),
}

/// `own`, a layer of a dependency's, with the keys that decide binary
/// compatibility, and the linker, taken from `root`, the root's same
/// layer. Every field is
/// named, so a key added to `[build]` does not compile until it is placed
/// on one side or the other.
fn with_root(own: BuildTable, root: Option<&BuildTable>) -> BuildTable {
    let BuildTable {
        warnings,
        warnings_as_errors,
        hardening: _,
        defines,
        include_dirs,
        links,
        lib_dirs,
        link_flags,
        runtime: _,
        linker: _,
        exceptions: _,
        rtti: _,
        rules,
        precompiled_header,
        unity,
        unity_exclude,
    } = own;
    let empty = BuildTable::default();
    let root = root.unwrap_or(&empty);
    BuildTable {
        warnings,
        warnings_as_errors,
        // The root's: the standard library's inline functions are linked
        // once into the program, so a dependency hardened apart from the
        // root keeps whichever copy the linker picks (`manifest.md`,
        // `hardening`).
        hardening: root.hardening,
        defines,
        include_dirs,
        links,
        lib_dirs,
        link_flags,
        runtime: root.runtime,
        // A dependency's shared library is part of the root's program and
        // links as the program does (`dependencies.md`, "Building together
        // with dependencies").
        linker: root.linker,
        exceptions: root.exceptions,
        rtti: root.rtti,
        // A package's rules are its own, run where it is (`build.md`,
        // "Custom rules", "A dependency's rules").
        rules,
        // Its precompiled header is its own, as are its sources.
        precompiled_header,
        // So is whether its sources are compiled in batches: the root's
        // `unity` has no effect on a dependency, since its batches change
        // nothing a dependent links against.
        unity,
        unity_exclude,
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    /// The processor count the tests use: a number no layer in them writes,
    /// so a test can tell that a value came from here.
    const CORES: NonZeroU32 = NonZeroU32::new(3).unwrap();

    use cuno_core::NameCase;

    use super::*;

    /// A library cuno compiles from its recipe's list is one of the index,
    /// whose headers dependents take as system headers and which does not
    /// use `<NAME>_API`, and it reports the features it is built with
    /// (`docs/en/specs/dependencies.md`, "Building together with
    /// dependencies").
    ///
    /// Mutation: count a listed library as the user's own, or report no
    /// features for it; this test fails.
    #[test]
    fn a_listed_library_is_one_of_the_index() {
        let listed = PackageKind::Listed(Box::new(ListedSources {
            sources: Vec::new(),
            features: vec!["glfw".to_owned()],
        }));
        assert!(listed.from_index());
        assert_eq!(listed.features(), ["glfw"]);
        assert!(!PackageKind::Sources.from_index());
        assert!(PackageKind::HeaderOnly.from_index());
        assert!(PackageKind::Sources.features().is_empty());
    }

    const MANIFEST: &str = "[package]\nname = \"app\"\nversion = \"0.1.0\"\n";

    /// A temporary project, a cuno home beside it, and a directory outside both.
    struct Fixture {
        _dir: tempfile::TempDir,
        root: PathBuf,
        home: PathBuf,
        outside: PathBuf,
    }

    impl Fixture {
        fn new() -> Fixture {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path().join("project");
            let home = dir.path().join("home");
            let outside = dir.path().join("outside");
            for d in [&root, &home, &outside] {
                std::fs::create_dir_all(d).unwrap();
            }
            let fixture = Fixture {
                _dir: dir,
                root,
                home,
                outside,
            };
            fixture.write("project/Cuno.toml", MANIFEST);
            fixture
        }

        fn write(&self, relative: &str, text: &str) {
            let path = self.root.parent().unwrap().join(relative);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }

        fn env(&self, extra: &[(&str, &str)]) -> Env {
            Env::from_pairs(
                [("CUNO_HOME".into(), self.home.clone().into_os_string())]
                    .into_iter()
                    .chain(extra.iter().map(|(k, v)| ((*k).into(), (*v).into()))),
                NameCase::Insensitive,
            )
        }

        fn resolve(&self, cwd: &Path, env: &Env, cli: &CliSettings) -> Loaded<Settings> {
            resolve(Inputs {
                cwd,
                env,
                host: HostOs::current(),
                cli,
                cores: CORES,
                bases: &crate::NoBases,
            })
            .unwrap()
        }
    }

    /// A directory holding only `cuno.toml` is the project on Windows and
    /// macOS, whose file systems open it as `Cuno.toml`, and a manifest in
    /// the wrong case on Linux, for `resolve` and for the commands' choice
    /// of the project alike (`docs/en/specs/manifest.md`, "File layout";
    /// #1207). The Windows and macOS rows run only on a file system that
    /// ignores case, which is the only kind they describe.
    ///
    /// Mutations:
    /// - compute `resolve`'s `case` from `env.case()`
    /// - have `in_project_or_workspace` or `in_project` find the project
    ///   with `NameCase::Sensitive`, or with `NameCase::Insensitive`
    ///
    /// Each makes this test fail on Windows.
    #[test]
    fn a_lowercase_manifest_is_the_project_where_names_ignore_case() {
        let f = Fixture::new();
        f.write("lower/cuno.toml", MANIFEST);
        let lower = f.root.parent().unwrap().join("lower");
        let ignores_case = lower.join("Cuno.toml").is_file();
        // The process environment of a host whose variable names keep case.
        let env = Env::from_pairs(
            [("CUNO_HOME".into(), f.home.clone().into_os_string())],
            NameCase::Sensitive,
        );
        let cli = CliSettings::default();
        let resolved = |host: HostOs| {
            resolve(Inputs {
                cwd: &lower,
                env: &env,
                host,
                cli: &cli,
                cores: CORES,
                bases: &crate::NoBases,
            })
            .map(|loaded| loaded.value)
        };
        if ignores_case {
            for host in [HostOs::Windows, HostOs::Macos] {
                let settings = resolved(host).unwrap_or_else(|e| panic!("{host:?}: {e}"));
                assert!(settings.project.is_some(), "{host:?}");
                crate::choose::in_project_or_workspace(Ok(settings.clone()), &lower, host)
                    .unwrap_or_else(|e| panic!("{host:?}: {e}"));
                crate::choose::in_project(Ok(settings), &lower, host)
                    .unwrap_or_else(|e| panic!("{host:?}: {e}"));
            }
        }
        let refused = resolved(HostOs::Linux).unwrap_err();
        assert!(refused.to_string().contains("cuno.toml"), "{refused}");
        // Handed settings that resolved, the choice itself refuses the
        // directory for Linux.
        let settings = resolved(HostOs::Windows).ok();
        if let Some(settings) = settings {
            for chosen in [
                crate::choose::in_project_or_workspace(Ok(settings.clone()), &lower, HostOs::Linux),
                crate::choose::in_project(Ok(settings), &lower, HostOs::Linux),
            ] {
                let error = chosen.map(|_| ()).unwrap_err().to_string();
                assert!(error.starts_with("found cuno.toml in "), "{error}");
            }
        }
    }

    /// In a workspace, a member and the root both read the root's
    /// `.cuno/config.toml` and put their output in the root's `target/`; a
    /// member's own `.cuno/config.toml` is not read, and a member naming an
    /// output directory of its own is refused (`manifest.md`, "What is
    /// shared").
    ///
    /// Mutation: read the member's own `.cuno/config.toml`, put the output
    /// in the member, or accept its `target-dir`; this test fails.
    #[test]
    fn a_workspace_shares_its_root_s_config_and_output() {
        let f = Fixture::new();
        f.write("project/Cuno.toml", "[workspace]\nmembers = [\"game\"]\n");
        f.write("project/game/Cuno.toml", MANIFEST);
        f.write(
            "project/.cuno/config.toml",
            "[build]\njobs = 3\n[vendor]\ndir = \"vendor\"\n",
        );
        f.write("project/game/.cuno/config.toml", "[build]\njobs = 5\n");
        let env = f.env(&[]);
        let cli = CliSettings::default();
        let member = f.resolve(&f.root.join("game"), &env, &cli).value;
        assert_eq!(member.workspace.as_ref().unwrap().root, f.root);
        assert_eq!(member.project.as_ref().unwrap().root(), f.root.join("game"));
        assert_eq!(member.target_dir.as_path(), f.root.join("target"));
        assert_eq!(member.jobs.get(), 3);
        // The root's vendored copies, inside the workspace if not inside
        // the member.
        assert_eq!(
            member.vendor.as_deref(),
            Some(f.root.join("vendor").as_path())
        );
        let root = f.resolve(&f.root, &env, &cli).value;
        assert!(root.project.is_none());
        assert_eq!(root.workspace.as_ref().unwrap().members[0].name, "app");
        assert_eq!(root.target_dir.as_path(), f.root.join("target"));

        f.write(
            "project/game/Cuno.toml",
            &format!("{MANIFEST}[build]\ntarget-dir = \"out\"\n"),
        );
        let err = resolve(Inputs {
            cwd: &f.root.join("game"),
            env: &env,
            host: HostOs::current(),
            cli: &cli,
            cores: CORES,
            bases: &crate::NoBases,
        })
        .unwrap_err();
        assert!(
            err.message.contains("is not used in a workspace"),
            "{}",
            err.message
        );
    }

    /// Mutation: swap any two levels of the output directory's precedence,
    /// resolve the command line's or `CUNO_TARGET_DIR`'s relative path against
    /// anything but the current directory, or change the default; this test
    /// fails.
    #[test]
    fn each_output_directory_level_beats_every_level_below_it() {
        // Highest first. Each level writes a different directory name, so
        // the result shows which level won.
        let levels = ["cli", "env", "local", "manifest", "user"];
        for top in 0..=levels.len() {
            let f = Fixture::new();
            let cwd = f.root.join("src");
            std::fs::create_dir_all(&cwd).unwrap();
            let set = |i: usize| i >= top;
            let cli = CliSettings {
                target_dir: set(0).then(|| "cli".into()),
                ..Default::default()
            };
            let env_pairs: Vec<(&str, &str)> = if set(1) {
                vec![("CUNO_TARGET_DIR", "env")]
            } else {
                vec![]
            };
            if set(2) {
                f.write(
                    "project/.cuno/config.toml",
                    "[build]\ntarget-dir = \"local\"\n",
                );
            }
            f.write(
                "project/Cuno.toml",
                &if set(3) {
                    format!("{MANIFEST}[build]\ntarget-dir = \"manifest\"\n")
                } else {
                    MANIFEST.to_owned()
                },
            );
            if set(4) {
                f.write("home/config.toml", "[build]\ntarget-dir = \"user\"\n");
            }
            let settings = f.resolve(&cwd, &f.env(&env_pairs), &cli).value;
            let expected = match levels.get(top) {
                Some(&"cli") => cwd.join("cli"),
                Some(&"env") => cwd.join("env"),
                Some(&"local") => f.root.join("local"),
                Some(&"manifest") => f.root.join("manifest"),
                Some(&"user") => f.home.join("user"),
                _ => f.root.join("target"),
            };
            assert_eq!(settings.target_dir.as_path(), expected, "top level {top}");
        }
    }

    /// An output directory written with `.` and `..` is resolved once,
    /// lexically, so everything that uses it names the same directory.
    ///
    /// Mutation: leave the chosen output directory as written; this test
    /// fails.
    #[test]
    fn the_output_directory_is_normalized_once() {
        let f = Fixture::new();
        let cwd = f.root.join("src");
        std::fs::create_dir_all(&cwd).unwrap();
        let cli = CliSettings {
            target_dir: Some("../out/./x/..".into()),
            ..Default::default()
        };
        let settings = f.resolve(&cwd, &f.env(&[]), &cli).value;
        assert_eq!(settings.target_dir.as_path(), f.root.join("out"));
    }

    /// Mutations:
    /// - swap the precedence of `jobs`, `color`, `verbose` or a tool path
    /// - merge `[toolchain.paths]` as a whole table instead of per tool
    /// - change a default
    /// - let the processors win over a layer's `jobs`
    /// - set `user_paths` from the merged paths
    ///
    /// Each makes this test fail.
    #[test]
    fn the_other_settings_follow_the_same_order() {
        let f = Fixture::new();
        f.write(
            "project/.cuno/config.toml",
            "[build]\njobs = 4\n[term]\ncolor = \"never\"\n[toolchain.paths]\nclang = \"local-clang\"\n",
        );
        f.write(
            "home/config.toml",
            "[build]\njobs = 8\n[term]\ncolor = \"always\"\nverbose = true\n[toolchain.paths]\nclang = \"user-clang\"\nclang-tidy = \"user-tidy\"\nmsvc = \"vs\"\ngcc = \"user-gcc\"\n",
        );
        let s = f
            .resolve(&f.root, &f.env(&[]), &CliSettings::default())
            .value;
        assert_eq!(s.jobs, NonZeroU32::new(4).unwrap());
        assert_eq!(s.color, Some(ColorChoice::Never));
        assert!(s.verbose);
        let llvm = s.llvm_paths();
        assert_eq!(llvm.clang, Some(f.root.join("local-clang")));
        assert_eq!(llvm.clang_tidy, Some(f.home.join("user-tidy")));
        assert_eq!(llvm.clang_cl, None);
        assert_eq!(s.msvc_path(), Some(f.home.join("vs").as_path()));
        assert_eq!(s.gcc_path(), Some(f.home.join("user-gcc").as_path()));
        // What cuno fmt uses: the user's paths alone, without the project's
        // clang.
        assert_eq!(
            s.user_paths.get(&Tool::Clang),
            Some(&f.home.join("user-clang"))
        );
        assert_eq!(s.user_paths.len(), 4);

        let cli = CliSettings {
            jobs: NonZeroU32::new(2),
            ..Default::default()
        };
        assert_eq!(
            f.resolve(&f.root, &f.env(&[]), &cli).value.jobs,
            NonZeroU32::new(2).unwrap()
        );

        let bare = Fixture::new();
        let s = bare
            .resolve(&bare.root, &bare.env(&[]), &CliSettings::default())
            .value;
        // With no layer setting it, the number of jobs is the machine's
        // processors, last.
        assert_eq!((s.jobs, s.color, s.verbose), (CORES, None, false));
        assert!(s.paths.is_empty());
    }

    /// `--priority` wins over the project's `[build] priority`, which wins
    /// over the user's, and with none of them it is `low`
    /// (`docs/en/specs/build.md`, "Parallelism and priority").
    ///
    /// Mutations:
    /// - swap the project's and the user's layers
    /// - let a layer win over the flag
    /// - default to `normal`
    ///
    /// Each makes this test fail.
    #[test]
    fn the_priority_follows_the_flag_then_the_layers_then_low() {
        use cuno_core::priority::Priority;
        let bare = Fixture::new();
        let none = bare.resolve(&bare.root, &bare.env(&[]), &CliSettings::default());
        assert_eq!(none.value.priority, Priority::Low);
        let f = Fixture::new();
        f.write("home/config.toml", "[build]\npriority = \"normal\"\n");
        let user = f.resolve(&f.root, &f.env(&[]), &CliSettings::default());
        assert_eq!(user.value.priority, Priority::Normal);
        f.write("project/.cuno/config.toml", "[build]\npriority = \"low\"\n");
        let project = f.resolve(&f.root, &f.env(&[]), &CliSettings::default());
        assert_eq!(project.value.priority, Priority::Low);
        let flag = |priority| CliSettings {
            priority: Some(priority),
            ..Default::default()
        };
        let with = |cli: &CliSettings| f.resolve(&f.root, &f.env(&[]), cli).value.priority;
        assert_eq!(with(&flag(Priority::Normal)), Priority::Normal);
        f.write(
            "project/.cuno/config.toml",
            "[build]\npriority = \"normal\"\n",
        );
        assert_eq!(with(&flag(Priority::Low)), Priority::Low);
    }

    /// Mutation: put any layer's compiler in another layer's place, read an
    /// empty `CUNO_COMPILER` as a name, or take `[toolchain.version]` from
    /// anywhere but `Cuno.toml`; this test fails.
    #[test]
    fn every_layer_gives_its_compiler_to_the_selector() {
        let f = Fixture::new();
        f.write(
            "project/Cuno.toml",
            &format!(
                "{MANIFEST}[toolchain]\ncompiler = \"msvc\"\n[toolchain.version]\nclang = \">=18\"\n"
            ),
        );
        f.write(
            "project/.cuno/config.toml",
            "[toolchain]\ncompiler = \"clang-cl\"\n",
        );
        f.write("home/config.toml", "[toolchain]\ncompiler = \"clang\"\n");
        let cli = CliSettings {
            compiler: Some("gcc".into()),
            ..Default::default()
        };
        let s = f
            .resolve(&f.root, &f.env(&[("CUNO_COMPILER", "apple-clang")]), &cli)
            .value;
        let project = s.compiler.project.as_ref().unwrap();
        assert_eq!(
            (
                s.compiler.cli.as_deref(),
                s.compiler.env.as_deref(),
                project.config.as_deref(),
                project.manifest.as_deref(),
                s.compiler.user.as_deref(),
            ),
            (
                Some("gcc"),
                Some("apple-clang"),
                Some("clang-cl"),
                Some("msvc"),
                Some("clang")
            )
        );
        assert_eq!(s.constraints.clang.unwrap().to_string(), ">=18");
        let s = f
            .resolve(
                &f.root,
                &f.env(&[("CUNO_COMPILER", "")]),
                &CliSettings::default(),
            )
            .value;
        assert_eq!(s.compiler.env, None);
    }

    /// Mutation: read a project's files from outside it, or base the default
    /// output directory on anything but the current directory there; this test
    /// fails.
    #[test]
    fn outside_a_project_only_the_user_layer_and_above_apply() {
        let f = Fixture::new();
        f.write(
            "outside/.cuno/config.toml",
            "[toolchain]\ncompiler = \"clang-cl\"\n",
        );
        f.write("home/config.toml", "[toolchain]\ncompiler = \"clang\"\n");
        let s = f
            .resolve(&f.outside, &f.env(&[]), &CliSettings::default())
            .value;
        assert!(s.project.is_none());
        assert!(s.compiler.project.is_none());
        assert_eq!(s.compiler.user.as_deref(), Some("clang"));
        assert_eq!(s.target_dir.as_path(), f.outside.join("target"));
        assert_eq!(s.constraints, Constraints::default());
    }

    /// Mutation: drop any file's warnings, or report them in another order;
    /// this test fails.
    #[test]
    fn warnings_from_every_file_come_back_in_order() {
        let f = Fixture::new();
        f.write("project/Cuno.toml", &format!("{MANIFEST}a = 1\n"));
        f.write("project/.cuno/config.toml", "b = 1\n");
        f.write("home/config.toml", "c = 1\n");
        let warnings = f
            .resolve(&f.root, &f.env(&[]), &CliSettings::default())
            .warnings;
        let keys: Vec<&str> = warnings
            .iter()
            .map(|w| w.message.split('`').nth(1).unwrap())
            .collect();
        assert_eq!(keys, ["package.a", "b", "c"]);
        assert!(
            warnings[1].lines().contains(".cuno"),
            "{}",
            warnings[1].lines()
        );
    }

    /// Mutation: invent a home when none can be found; this test fails.
    #[test]
    fn without_a_home_resolution_is_a_setup_error() {
        let f = Fixture::new();
        let env = Env::from_pairs([], NameCase::Insensitive);
        let err = resolve(Inputs {
            cwd: &f.root,
            env: &env,
            host: HostOs::current(),
            cli: &CliSettings::default(),
            cores: CORES,
            bases: &crate::NoBases,
        })
        .unwrap_err();
        assert!(err.help.unwrap().contains("CUNO_HOME"));
    }

    /// A custom profile lays what it inherits under its own, down a chain
    /// of two: `release`'s defaults, then `release`'s table, then each
    /// profile's in turn, and their `[profile.<name>.build]` the same way
    /// (`build.md`, "Profiles").
    ///
    /// A name may hold `-` and `_`.
    ///
    /// Mutations:
    /// - lay only the profile's own table
    /// - refuse `-` or `_` in a name
    /// - take `dev`'s defaults for a chain ending at `release`
    /// - lay the build tables in the other order
    ///
    /// Each makes this test fail.
    #[test]
    fn a_custom_profile_lays_its_chain_in_order() {
        let m = manifest(
            "app",
            "[profile.release]\nopt-level = 2\ndebug-info = true\n[profile.release.build]\ndefines = [\"R\"]\n\
             [profile.my-fast_2]\ninherits = \"release\"\nlto = true\n[profile.my-fast_2.build]\ndefines = [\"F\"]\n\
             [profile.probe]\ninherits = \"my-fast_2\"\nopt-level = 1\n[profile.probe.build]\ndefines = [\"P\"]\n",
        );
        let probe = Profile::named("probe");
        assert_eq!(
            m.lineage(probe),
            [Profile::RELEASE, Profile::named("my-fast_2"), probe]
        );
        assert_eq!(m.lineage(Profile::DEV), [Profile::DEV]);
        assert_eq!(
            m.profile_settings(probe),
            ProfileSettings {
                opt_level: OptLevel::O1,
                debug_info: true,
                debug_assertions: false,
                lto: true,
                sanitize: Sanitizers::default(),
                coverage: false,
            }
        );
        assert_eq!(
            m.profile_settings(Profile::named("my-fast_2")).opt_level,
            OptLevel::O2
        );
        assert_eq!(
            m.build_settings(Os::Linux, CompilerName::Gcc, probe)
                .defines,
            ["R", "F", "P"]
        );
        assert!(m.has_profile(probe) && m.has_profile(Profile::DEV));
        assert!(!m.has_profile(Profile::named("other")));
    }

    /// The precompiled header is read from the package root, the latest
    /// layer that names one winning; `""`, the default as written, names
    /// none; a dependency's is its own (`build.md`, "Build settings").
    ///
    /// Mutations:
    /// - read it from another directory
    /// - let an earlier layer win
    /// - take `""` for a path
    /// - let a later `""` leave an earlier header on
    /// - give a dependency the root's
    ///
    /// Each makes this test fail.
    #[test]
    fn the_precompiled_header_follows_the_layers() {
        let m = manifest(
            "app",
            "[build]\nprecompiled-header = \"src/pch.h\"\n\
             [profile.release.build]\nprecompiled-header = \"src/fast.h\"\n",
        );
        let r = Path::new("r");
        assert_eq!(
            m.precompiled_header(Os::Linux, Profile::DEV),
            Some(r.join("src/pch.h"))
        );
        assert_eq!(
            m.precompiled_header(Os::Linux, Profile::RELEASE),
            Some(r.join("src/fast.h"))
        );
        let none = manifest("app", "[build]\nprecompiled-header = \"\"\n");
        assert_eq!(none.precompiled_header(Os::Linux, Profile::DEV), None);
        let off = manifest(
            "app",
            "[build]\nprecompiled-header = \"src/pch.h\"\n[profile.release.build]\nprecompiled-header = \"\"\n",
        );
        assert_eq!(off.precompiled_header(Os::Linux, Profile::RELEASE), None);
        assert_eq!(
            off.precompiled_header(Os::Linux, Profile::DEV),
            Some(r.join("src/pch.h"))
        );
        let (dep, _) = manifest("dep", "").as_dependency_of(&m, Os::Linux);
        assert_eq!(dep.precompiled_header(Os::Linux, Profile::DEV), None);
    }

    /// A unity build is on as the layers override `unity`, and leaves out
    /// what every layer's `unity-exclude` lists; off, it has nothing to
    /// leave out (`build.md`, "Build settings").
    ///
    /// Mutations:
    /// - take only `[build]`'s `unity` or its `unity-exclude`
    /// - let a later `unity = false` lose
    /// - read `unity` for another OS or profile
    /// - give a dependency the root's or none
    ///
    /// Each makes this test fail.
    #[test]
    fn a_unity_build_follows_the_layers() {
        let m = manifest(
            "app",
            "[build]\nunity = true\nunity-exclude = [\"src/a.cpp\"]\n\
             [platform.windows.build]\nunity-exclude = [\"src/w/*\"]\n\
             [profile.dev.build]\nunity = false\n",
        );
        let globs = |written: &[&str]| -> Vec<crate::UnityExclude> {
            written
                .iter()
                .map(|w| crate::UnityExclude {
                    pattern: crate::Glob::parse(w).unwrap(),
                    workspace_root: None,
                })
                .collect()
        };
        assert_eq!(
            m.unity(Os::Windows, Profile::RELEASE),
            Some(globs(&["src/a.cpp", "src/w/*"]))
        );
        assert_eq!(
            m.unity(Os::Linux, Profile::RELEASE),
            Some(globs(&["src/a.cpp"]))
        );
        assert_eq!(m.unity(Os::Windows, Profile::DEV), None);
        assert_eq!(manifest("app", "").unity(Os::Linux, Profile::RELEASE), None);

        // A dependency's is its own, whatever the root sets.
        let root = manifest("root", "[build]\nunity = true\n");
        let (dep, _) = manifest("dep", "[build]\nunity-exclude = [\"src/x.cpp\"]\n")
            .as_dependency_of(&root, Os::Linux);
        assert_eq!(dep.unity(Os::Linux, Profile::DEV), None);
        let (dep, _) = manifest("dep", "[build]\nunity = true\n")
            .as_dependency_of(&manifest("root", ""), Os::Linux);
        assert_eq!(dep.unity(Os::Linux, Profile::DEV), Some(Vec::new()));
    }

    /// A dependency is hardened as its root is, in every layer, whatever it
    /// sets itself: the standard library's inline functions are linked once
    /// into the program (`manifest.md`, `hardening`).
    ///
    /// Mutations, each failing this test:
    /// - keep the dependency's own value
    /// - take neither (`None`)
    #[test]
    fn a_dependency_is_hardened_as_its_root() {
        use cuno_toolchain::flags::Hardening;
        let hardening = |root: &str, dep: &str, os: Os, profile: Profile| {
            let (dep, _) = manifest("dep", dep).as_dependency_of(&manifest("root", root), os);
            dep.build_settings(os, CompilerName::Gcc, profile).hardening
        };
        let standard = "[build]\nhardening = \"standard\"\n";
        let none = "[build]\nhardening = \"none\"\n";
        assert_eq!(
            hardening(standard, none, Os::Linux, Profile::DEV),
            Hardening::Standard
        );
        assert_eq!(
            hardening("", standard, Os::Linux, Profile::DEV),
            Hardening::None
        );
        assert_eq!(
            hardening(
                "[platform.linux.build]\nhardening = \"standard\"\n",
                "",
                Os::Linux,
                Profile::DEV
            ),
            Hardening::Standard
        );
        assert_eq!(
            hardening(
                "[profile.release.build]\nhardening = \"standard\"\n",
                none,
                Os::Linux,
                Profile::RELEASE
            ),
            Hardening::Standard
        );
    }

    /// `coverage` is read and layers as other profile keys do: through
    /// `inherits`, and a later layer turning it off.
    ///
    /// Mutation: ignore `coverage`, or take a profile's own over what it
    /// inherits only when set; this test fails.
    #[test]
    fn coverage_is_read_and_layered() {
        let m = manifest(
            "app",
            "[profile.cov]\ninherits = \"dev\"\ncoverage = true\n\
             [profile.still]\ninherits = \"cov\"\n\
             [profile.off]\ninherits = \"cov\"\ncoverage = false\n",
        );
        assert!(m.profile_settings(Profile::named("cov")).coverage);
        assert!(m.profile_settings(Profile::named("still")).coverage);
        assert!(!m.profile_settings(Profile::named("off")).coverage);
        assert!(!m.profile_settings(Profile::DEV).coverage);
    }

    /// `sanitize` names its sanitizers, layers as other profile keys do,
    /// and a later layer's `[]` clears what an earlier one asked for. A
    /// value that is not a known sanitizer is rejected, naming the key and
    /// what it may be
    /// (`manifest.md`, "`[profile.<name>]`").
    ///
    /// Mutation: ignore `sanitize`, take an inherited one over the
    /// profile's own `[]`, or accept an unknown value; this test fails.
    #[test]
    fn sanitize_names_and_layers_its_sanitizers() {
        let m = manifest(
            "app",
            "[profile.asan]\ninherits = \"dev\"\nsanitize = [\"address\", \"undefined\"]\n\
             [profile.plain]\ninherits = \"asan\"\nsanitize = []\n\
             [profile.still]\ninherits = \"asan\"\nopt-level = 1\n",
        );
        let both = [
            cuno_toolchain::flags::Sanitizer::Address,
            cuno_toolchain::flags::Sanitizer::Undefined,
        ]
        .into_iter()
        .collect::<cuno_toolchain::flags::Sanitizers>();
        assert_eq!(m.profile_settings(Profile::named("asan")).sanitize, both);
        assert_eq!(m.profile_settings(Profile::named("still")).sanitize, both);
        assert!(!m.profile_settings(Profile::named("plain")).sanitize.any());
        assert!(!m.profile_settings(Profile::DEV).sanitize.any());
        let err = crate::parse_manifest(
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\n[profile.dev]\nsanitize = [\"memory\"]\n",
            Path::new("Cuno.toml"),
            Path::new("r"),
        )
        .unwrap_err();
        assert!(
            err.message
                .contains("`profile.dev.sanitize` holds \"memory\"")
                && err
                    .message
                    .contains("which is not one of address, undefined, thread"),
            "{err}"
        );
    }

    fn manifest(name: &str, rest: &str) -> Manifest {
        let text = format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\n{rest}");
        crate::parse_manifest(&text, Path::new("Cuno.toml"), Path::new("r"))
            .unwrap()
            .value
    }

    /// A dependency's `runtime`, `exceptions` and `rtti` are compared with
    /// the root's, or the defaults where the root sets none, in the layers
    /// a build for the OS it targets uses, `[platform.<os>.build]` over
    /// `[build]`. The root's values are put in every layer, including a
    /// platform layer only the root has.
    ///
    /// Mutations:
    /// - compare in another OS's layers
    /// - take `[build]` over the platform layer for any of the three
    /// - change a default
    /// - leave out a platform layer only the root has
    ///
    /// Each makes this test fail.
    #[test]
    fn a_dependency_s_build_takes_the_root_s_compatibility() {
        let root = manifest(
            "app",
            "[build]\nexceptions = false\n[platform.linux.build]\nrtti = false\n",
        );
        let dep = manifest(
            "dep",
            "[build]\nexceptions = true\nrtti = false\nruntime = \"static\"\n\
             [platform.windows.build]\nexceptions = false\nrtti = true\nruntime = \"dynamic\"\n",
        );

        let (windows, said) = dep.clone().as_dependency_of(&root, Os::Windows);
        assert_eq!(said, Vec::<String>::new());
        let (_, said) = dep.clone().as_dependency_of(&root, Os::Linux);
        assert_eq!(
            said,
            [
                "dep sets `runtime = \"static\"`, which the build of app overrides with \"dynamic\"",
                "dep sets `exceptions = true`, which the build of app overrides with false",
            ]
        );
        let (_, said) =
            manifest("dep", "[build]\nrtti = false\n").as_dependency_of(&root, Os::Macos);
        assert_eq!(
            said,
            ["dep sets `rtti = false`, which the build of app overrides with true"]
        );

        assert_eq!(windows.build.exceptions, Some(false));
        assert_eq!(windows.build.runtime, None);
        assert_eq!(windows.platform[&Os::Windows].exceptions, None);
        assert_eq!(windows.platform[&Os::Windows].runtime, None);
        assert_eq!(windows.platform[&Os::Linux].rtti, Some(false));
    }

    /// A dependency builds with the root's custom profile, chain and all:
    /// it has the profile, its settings are the root's, and so is what its
    /// `[profile.<name>.build]` decides of binary compatibility
    /// (`build.md`, "Profiles").
    ///
    /// Mutation: give a dependency only the built-in profiles, or only
    /// their build tables; this test fails.
    #[test]
    fn a_dependency_takes_the_root_s_custom_profile() {
        let root = manifest(
            "app",
            "[profile.release]\nopt-level = 2\n\
             [profile.fast]\ninherits = \"release\"\nlto = true\n\
             [profile.fast.build]\nruntime = \"static\"\n",
        );
        let fast = Profile::named("fast");
        let (dep, _) = manifest("dep", "").as_dependency_of(&root, Os::Windows);
        assert!(dep.has_profile(fast));
        assert_eq!(dep.profile_settings(fast), root.profile_settings(fast));
        assert_eq!(dep.profile_settings(fast).opt_level, OptLevel::O2);
        assert!(dep.profile_settings(fast).lto);
        assert_eq!(
            dep.build_settings(Os::Windows, CompilerName::Msvc, fast)
                .runtime,
            Runtime::Static
        );
    }

    /// Asking a manifest for a profile it does not have is a mistake in
    /// cuno, not a request for `dev`'s settings: callers check
    /// [`Manifest::has_profile`] first.
    ///
    /// Mutation: drop the check in `lineage`; this test fails.
    #[test]
    #[should_panic(expected = "has no profile `nope`")]
    fn a_profile_the_manifest_lacks_is_not_read_as_dev() {
        manifest("app", "").profile_settings(Profile::named("nope"));
    }

    fn layered() -> Manifest {
        let text = concat!(
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\n",
            "[build]\nwarnings = \"pedantic\"\ndefines = [\"B\"]\nrtti = false\n",
            "[build.clang]\nflags = [\"-fc\"]\n",
            "[build.msvc]\nflags = [\"/m\"]\n",
            "[platform.windows.build]\ndefines = [\"W\"]\nwarnings = \"default\"\nruntime = \"static\"\n",
            "[profile.release.build]\ndefines = [\"R\"]\nwarnings = \"all\"\n",
            "[profile.release]\nopt-level = 2\nlto = true\n",
        );
        crate::parse_manifest(text, Path::new("Cuno.toml"), Path::new("r"))
            .unwrap()
            .value
    }

    /// The layers come in the documented order, `[build]`, the platform's,
    /// the compiler's flags, the profile's, each only when it is written
    /// and asked for (`manifest.md`, "Settings layering").
    ///
    /// Mutation: swap two layers, put the compiler's flags after the
    /// profile's, or keep an absent or unasked one; this test fails.
    #[test]
    fn the_layers_come_in_the_documented_order() {
        let m = layered();
        let kinds = |layers: Vec<BuildLayer<'_>>| -> Vec<String> {
            layers
                .into_iter()
                .map(|layer| match layer {
                    BuildLayer::Table(table) => table.defines.iter().flatten().cloned().collect(),
                    BuildLayer::CompilerFlags(flags) => flags.join(" "),
                })
                .collect()
        };
        let all = m.layers(
            Os::Windows,
            Some(CompilerName::Clang),
            Some(Profile::RELEASE),
        );
        assert_eq!(kinds(all), ["B", "W", "-fc", "R"]);
        // No platform table for Linux, no `[profile.dev.build]`.
        let some = m.layers(Os::Linux, Some(CompilerName::Clang), Some(Profile::DEV));
        assert_eq!(kinds(some), ["B", "-fc"]);
        // Neither compiler nor profile asked for.
        assert_eq!(kinds(m.layers(Os::Windows, None, None)), ["B", "W"]);
    }

    /// Mutations:
    /// - override a list instead of appending it
    /// - append a single value instead of overriding it
    /// - take the layers in another order
    /// - take another compiler's flags
    /// - change a default
    ///
    /// Each makes this test fail.
    #[test]
    fn build_settings_are_layered_in_the_documented_order() {
        let m = layered();
        let release = m.build_settings(Os::Windows, CompilerName::Clang, Profile::RELEASE);
        assert_eq!(release.defines, ["B", "W", "R"]);
        assert_eq!(release.warnings, Warnings::All);
        assert_eq!(release.runtime, Runtime::Static);
        assert_eq!(release.flags, ["-fc"]);
        assert!(!release.rtti);
        assert!(release.exceptions);
        let dev = m.build_settings(Os::Linux, CompilerName::Msvc, Profile::DEV);
        assert_eq!(dev.defines, ["B"]);
        assert_eq!(dev.warnings, Warnings::Pedantic);
        assert_eq!(dev.runtime, Runtime::Dynamic);
        assert_eq!(dev.flags, ["/m"]);
        let windows_dev = m.build_settings(Os::Windows, CompilerName::ClangCl, Profile::DEV);
        assert_eq!(windows_dev.warnings, Warnings::Default);
        assert!(windows_dev.flags.is_empty());

        let bare = crate::parse_manifest(MANIFEST, Path::new("Cuno.toml"), Path::new("r"))
            .unwrap()
            .value;
        assert_eq!(
            bare.build_settings(Os::Windows, CompilerName::Msvc, Profile::DEV),
            BuildSettings {
                warnings: Warnings::All,
                warnings_as_errors: false,
                hardening: cuno_toolchain::flags::Hardening::None,
                defines: vec![],
                include_dirs: vec![],
                links: vec![],
                lib_dirs: vec![],
                link_flags: vec![],
                flags: vec![],
                runtime: Runtime::Dynamic,
                linker: cuno_toolchain::flags::Linker::Default,
                exceptions: true,
                rtti: true,
            }
        );
    }

    /// Mutation: change a profile's default, or ignore what `[profile.<name>]`
    /// says; this test fails.
    #[test]
    fn profiles_start_from_their_defaults() {
        let m = layered();
        assert_eq!(
            m.profile_settings(Profile::DEV),
            ProfileSettings {
                opt_level: OptLevel::O0,
                debug_info: true,
                debug_assertions: true,
                lto: false,
                sanitize: Sanitizers::default(),
                coverage: false,
            }
        );
        assert_eq!(
            m.profile_settings(Profile::RELEASE),
            ProfileSettings {
                opt_level: OptLevel::O2,
                debug_info: false,
                debug_assertions: false,
                lto: true,
                sanitize: Sanitizers::default(),
                coverage: false,
            }
        );
        let bare = crate::parse_manifest(MANIFEST, Path::new("Cuno.toml"), Path::new("r"))
            .unwrap()
            .value;
        assert_eq!(
            bare.profile_settings(Profile::RELEASE),
            ProfileSettings {
                opt_level: OptLevel::O3,
                debug_info: false,
                debug_assertions: false,
                lto: false,
                sanitize: Sanitizers::default(),
                coverage: false,
            }
        );
    }

    fn resolve_err(_f: &Fixture, cwd: &Path, env: &Env, cli: &CliSettings) -> ConfigError {
        resolve(Inputs {
            cwd,
            env,
            host: HostOs::current(),
            cli,
            cores: CORES,
            bases: &crate::NoBases,
        })
        .unwrap_err()
    }

    /// Mutation: let the output directory be the project root or above it, by
    /// any layer or spelling, or name another source in the message; this test
    /// fails.
    #[test]
    fn the_output_directory_never_holds_the_project() {
        let f = Fixture::new();
        let src = f.root.join("src");
        std::fs::create_dir_all(&src).unwrap();
        let none = CliSettings::default();

        f.write(
            "project/Cuno.toml",
            &format!("{MANIFEST}[build]\ntarget-dir = \".\"\n"),
        );
        let err = resolve_err(&f, &f.root, &f.env(&[]), &none);
        assert!(
            err.message
                .contains("(`build.target-dir` in Cuno.toml) is the project root"),
            "{err}"
        );
        assert!(err.help.unwrap().contains("cuno clean"));
        f.write("project/Cuno.toml", MANIFEST);

        f.write(
            "project/.cuno/config.toml",
            "[build]\ntarget-dir = \"a/../..\"\n",
        );
        let err = resolve_err(&f, &f.root, &f.env(&[]), &none);
        assert!(err.message.contains(".cuno"), "{err}");
        std::fs::remove_file(f.root.join(".cuno/config.toml")).unwrap();

        let cli = |dir: &str| CliSettings {
            target_dir: Some(dir.into()),
            ..Default::default()
        };
        let err = resolve_err(&f, &src, &f.env(&[]), &cli(".."));
        assert!(
            err.message.contains("(--target-dir) is the project root"),
            "{err}"
        );
        let err = resolve_err(&f, &f.outside, &f.env(&[]), &cli("."));
        assert!(err.message.contains("is the current directory"), "{err}");
        let err = resolve_err(&f, &src, &f.env(&[("CUNO_TARGET_DIR", "..")]), &none);
        assert!(err.message.contains("(CUNO_TARGET_DIR)"), "{err}");

        // Inside the project, below its root, is fine.
        let s = f.resolve(&src, &f.env(&[]), &cli("out")).value;
        assert_eq!(s.target_dir.as_path(), src.join("out"));
    }

    /// Mutation: accept an empty output directory from the command line or a
    /// file, take an empty `CUNO_TARGET_DIR` as one, or describe a bad
    /// command-line path as written in a file; this test fails.
    #[test]
    fn an_empty_or_drive_dependent_output_directory_is_an_error() {
        let f = Fixture::new();
        let src = f.root.join("src");
        std::fs::create_dir_all(&src).unwrap();
        let cli = CliSettings {
            target_dir: Some("".into()),
            ..Default::default()
        };
        let err = resolve_err(&f, &src, &f.env(&[]), &cli);
        assert_eq!(err.message, "--target-dir is ``, which is empty");
        assert!(
            err.help
                .unwrap()
                .contains("relative to the current directory")
        );

        f.write(
            "project/.cuno/config.toml",
            "\n[build]\ntarget-dir = \"\"\n",
        );
        let err = resolve_err(&f, &f.root, &f.env(&[]), &CliSettings::default());
        assert!(err.message.contains("is empty"), "{err}");
        assert_eq!(err.location.unwrap().line, 3);
        std::fs::remove_file(f.root.join(".cuno/config.toml")).unwrap();

        // An empty CUNO_TARGET_DIR counts as unset, not as an empty output
        // directory (manifest.md, "Two levels of settings").
        let s = f
            .resolve(
                &f.root,
                &f.env(&[("CUNO_TARGET_DIR", "")]),
                &CliSettings::default(),
            )
            .value;
        assert_eq!(s.target_dir.as_path(), f.root.join("target"));

        f.write(
            "project/Cuno.toml",
            &format!("{MANIFEST}[build]\ntarget-dir = \"\"\n"),
        );
        let err = resolve_err(&f, &f.root, &f.env(&[]), &CliSettings::default());
        assert_eq!(err.location.unwrap().line, 5);
        f.write("project/Cuno.toml", MANIFEST);

        if cfg!(windows) {
            let err = resolve_err(
                &f,
                &src,
                &f.env(&[("CUNO_TARGET_DIR", "C:x")]),
                &CliSettings::default(),
            );
            assert_eq!(
                err.message,
                "CUNO_TARGET_DIR is `C:x`, which depends on the current drive"
            );
        }
    }

    /// An output directory written with `\\?\`, on the command line or in a
    /// file, is used in its plain form; one whose plain form would name
    /// another place is an error naming where it was written, even from a
    /// layer that does not win; and the root check sees the plain form
    /// (build.md, "Output directory").
    ///
    /// Mutation: skip `plain_output_dir` for either kind of layer, check
    /// the root against the value as written, or resolve a verbatim `..`
    /// lexically; this test fails.
    #[cfg(windows)]
    #[test]
    fn a_verbatim_output_directory_is_used_plain_or_refused() {
        let f = Fixture::new();
        let verbatim = |p: &Path| PathBuf::from(format!(r"\\?\{}", p.display()));
        let cli = CliSettings {
            target_dir: Some(verbatim(&f.root.join("out"))),
            ..Default::default()
        };
        let s = f.resolve(&f.root, &f.env(&[]), &cli).value;
        assert_eq!(s.target_dir.as_path(), f.root.join("out"));

        // Each file's value too, written with `\\?\`: used plain, and
        // checked plain against the project.
        f.write(
            "project/Cuno.toml",
            &format!(
                "{MANIFEST}[build]\ntarget-dir = '{}'\n",
                verbatim(&f.root.join("from-manifest")).display()
            ),
        );
        let s = f
            .resolve(&f.root, &f.env(&[]), &CliSettings::default())
            .value;
        assert_eq!(s.target_dir.as_path(), f.root.join("from-manifest"));
        f.write("project/Cuno.toml", MANIFEST);
        f.write(
            "home/config.toml",
            &format!(
                "[build]\ntarget-dir = '{}'\n",
                verbatim(&f.outside.join("from-user")).display()
            ),
        );
        let s = f
            .resolve(&f.root, &f.env(&[]), &CliSettings::default())
            .value;
        assert_eq!(s.target_dir.as_path(), f.outside.join("from-user"));
        std::fs::remove_file(f.home.join("config.toml")).unwrap();

        // The error names the command line as the source.
        let shared = CliSettings {
            target_dir: Some(PathBuf::from(r"\\?\UNC\server")),
            ..Default::default()
        };
        let err = resolve_err(&f, &f.root, &f.env(&[]), &shared);
        assert_eq!(
            err.message,
            r"--target-dir is `\\?\UNC\server`, which cannot be written without \\?\"
        );

        let dotted = format!(r"\\?\{}\a\..\b", f.root.display());
        let err = resolve_err(
            &f,
            &f.root,
            &f.env(&[("CUNO_TARGET_DIR", &dotted)]),
            &CliSettings::default(),
        );
        assert_eq!(
            err.message,
            format!(r"CUNO_TARGET_DIR is `{dotted}`, which cannot be written without \\?\")
        );
        assert_eq!(
            err.help.as_deref(),
            Some(r"write the output directory without \\?\")
        );

        // A file's value, in a layer the command line outranks.
        f.write(
            "project/.cuno/config.toml",
            &format!(
                "\n[build]\ntarget-dir = '{}'\n",
                verbatim(&f.root.join("out.")).display()
            ),
        );
        let err = resolve_err(&f, &f.root, &f.env(&[]), &cli);
        assert!(
            err.message.starts_with("`build.target-dir` in ")
                && err
                    .message
                    .ends_with(r"which cannot be written without \\?\"),
            "{err}"
        );
        assert_eq!(err.location.unwrap().line, 3);
        std::fs::remove_file(f.root.join(".cuno/config.toml")).unwrap();

        // The project root itself, written with `\\?\`, is still the root.
        let root = CliSettings {
            target_dir: Some(verbatim(&f.root)),
            ..Default::default()
        };
        let err = resolve_err(&f, &f.root, &f.env(&[]), &root);
        assert!(!err.message.contains(r"\\?\"), "{err}");
    }

    /// Mutation: read the project's `.cuno/config.toml` again as the user-level
    /// file when the cuno home is that `.cuno`; this test fails.
    #[test]
    fn one_file_serving_both_layers_is_read_once() {
        let f = Fixture::new();
        f.write("project/.cuno/config.toml", "[build]\nnope = 1\n");
        let home = f.root.join(".cuno");
        let env = Env::from_pairs(
            [("CUNO_HOME".into(), home.into_os_string())],
            NameCase::Insensitive,
        );
        let loaded = f.resolve(&f.root, &env, &CliSettings::default());
        assert_eq!(loaded.warnings.len(), 1, "{:?}", loaded.warnings);
    }

    /// For `cuno fmt` and `cuno metadata` the user's tool paths replace the
    /// merged ones, and every tool whose path that changes is reported, in
    /// `Tool` order: not one the project names as the user's own file
    /// spelled in another case where case is ignored, nor one no layer
    /// names (`manifest.md`, "A project's settings and trust").
    ///
    /// Mutations, each failing this test:
    /// - keep the project's paths
    /// - compare the paths as written
    /// - report clang-format alone, or not report a dropped one
    #[test]
    fn fmt_takes_the_user_s_tool_paths_alone() {
        let f = Fixture::new();
        let with = |project: Option<&str>, user: Option<&str>, case: NameCase| {
            let mut s = f
                .resolve(&f.root, &f.env(&[]), &CliSettings::default())
                .value;
            s.paths.clear();
            s.user_paths.clear();
            if let Some(p) = project {
                s.paths.insert(Tool::ClangFormat, PathBuf::from(p));
                s.paths.insert(Tool::Clang, PathBuf::from("C:/p/clang.exe"));
            }
            if let Some(u) = user {
                s.user_paths.insert(Tool::ClangFormat, PathBuf::from(u));
            }
            let (s, dropped) = s.without_project_tools(case);
            (s.paths, dropped.contains(&Tool::ClangFormat), dropped)
        };
        let user = "C:/u/clang-format.exe";
        let (paths, dropped, all) = with(
            Some("C:/p/clang-format.exe"),
            Some(user),
            NameCase::Insensitive,
        );
        assert!(dropped);
        // The project's clang, which the user does not name, is dropped too.
        assert_eq!(all, [Tool::Clang, Tool::ClangFormat]);
        assert_eq!(
            paths,
            BTreeMap::from([(Tool::ClangFormat, PathBuf::from(user))])
        );
        assert!(
            !with(
                Some("C:/U/CLANG-FORMAT.EXE"),
                Some(user),
                NameCase::Insensitive
            )
            .1
        );
        assert!(
            with(
                Some("C:/U/CLANG-FORMAT.EXE"),
                Some(user),
                NameCase::Sensitive
            )
            .1
        );
        assert!(with(Some(user), None, NameCase::Insensitive).1);
        assert!(!with(None, None, NameCase::Insensitive).1);
        assert!(with(None, None, NameCase::Insensitive).2.is_empty());
    }

    /// When the cuno home is the project's `.cuno`, its one file is the
    /// user-level config, so its tool paths are the user's as well, which
    /// is what `cuno fmt` uses.
    ///
    /// Mutation: take `user_paths` from the user layer that is not read in
    /// that case; this test fails.
    #[test]
    fn one_file_serving_both_layers_gives_the_user_its_tool_paths() {
        let f = Fixture::new();
        // Absolute on any host; a literal string keeps a Windows path's
        // backslashes.
        let tool = f.outside.join("clang-format");
        f.write(
            "project/.cuno/config.toml",
            &format!("[toolchain.paths]\nclang-format = '{}'\n", tool.display()),
        );
        let home = f.root.join(".cuno");
        let env = Env::from_pairs(
            [("CUNO_HOME".into(), home.into_os_string())],
            NameCase::Insensitive,
        );
        let s = f.resolve(&f.root, &env, &CliSettings::default()).value;
        assert_eq!(s.user_paths.get(&Tool::ClangFormat), Some(&tool));
    }

    /// Mutation: lose why the cuno home cannot be used; this test fails.
    #[test]
    fn a_relative_cuno_home_stops_resolution() {
        let f = Fixture::new();
        let env = Env::from_pairs([("CUNO_HOME".into(), "rel".into())], NameCase::Insensitive);
        let err = resolve_err(&f, &f.root, &env, &CliSettings::default());
        assert_eq!(
            err.message,
            "CUNO_HOME is `rel`, which is not an absolute path"
        );
        assert!(err.help.unwrap().contains("absolute path"));
    }

    /// Mutation: drop the project's `verbose` in favour of the user's, or leave
    /// out the clang-format path; this test fails.
    #[test]
    fn the_project_config_wins_for_verbose_and_every_tool() {
        let f = Fixture::new();
        f.write(
            "project/.cuno/config.toml",
            "[term]\nverbose = false\n[toolchain.paths]\nclang-format = \"fmt\"\n",
        );
        f.write("home/config.toml", "[term]\nverbose = true\n");
        let s = f
            .resolve(&f.root, &f.env(&[]), &CliSettings::default())
            .value;
        assert!(!s.verbose);
        assert_eq!(s.llvm_paths().clang_format, Some(f.root.join("fmt")));
    }

    /// Mutation: drop any list from the layering, or let a layer's boolean be
    /// ignored; this test fails.
    #[test]
    fn every_build_key_is_layered() {
        let text = concat!(
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\n",
            "[build]\ninclude-dirs = [\"i1\"]\nlinks = [\"l1\"]\nlib-dirs = [\"d1\"]\nlink-flags = [\"f1\"]\nwarnings-as-errors = true\nexceptions = false\n",
            "[platform.windows.build]\ninclude-dirs = [\"i2\"]\nlinks = [\"l2\"]\nlib-dirs = [\"d2\"]\nlink-flags = [\"f2\"]\nhardening = \"standard\"\n",
            "[profile.dev.build]\ninclude-dirs = [\"i3\"]\nwarnings-as-errors = false\nexceptions = true\nhardening = \"none\"\n",
        );
        let m = crate::parse_manifest(text, Path::new("Cuno.toml"), Path::new("r"))
            .unwrap()
            .value;
        let r = Path::new("r");
        let dev = m.build_settings(Os::Windows, CompilerName::Msvc, Profile::DEV);
        assert_eq!(dev.include_dirs, [r.join("i1"), r.join("i2"), r.join("i3")]);
        assert_eq!(dev.links, ["l1", "l2"]);
        assert_eq!(dev.lib_dirs, [r.join("d1"), r.join("d2")]);
        assert_eq!(dev.link_flags, ["f1", "f2"]);
        assert!(!dev.warnings_as_errors);
        assert!(dev.exceptions);
        // The profile's own overrides the platform's, which overrides none.
        assert_eq!(dev.hardening, cuno_toolchain::flags::Hardening::None);
        let windows_release = m.build_settings(Os::Windows, CompilerName::Msvc, Profile::RELEASE);
        assert_eq!(
            windows_release.hardening,
            cuno_toolchain::flags::Hardening::Standard
        );
        let release = m.build_settings(Os::Linux, CompilerName::Msvc, Profile::RELEASE);
        assert_eq!(release.hardening, cuno_toolchain::flags::Hardening::None);
        assert!(release.warnings_as_errors);
        assert!(!release.exceptions);
        assert_eq!(release.include_dirs, [r.join("i1")]);
    }

    /// Mutation: ignore `debug-info` or `debug-assertions` in either profile;
    /// this test fails.
    #[test]
    fn every_profile_key_overrides_its_default() {
        let text = concat!(
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\n",
            "[profile.dev]\nopt-level = 3\ndebug-info = false\ndebug-assertions = false\n",
            "[profile.release]\ndebug-info = true\ndebug-assertions = true\n",
        );
        let m = crate::parse_manifest(text, Path::new("Cuno.toml"), Path::new("r"))
            .unwrap()
            .value;
        let dev = m.profile_settings(Profile::DEV);
        assert_eq!(
            (dev.opt_level, dev.debug_info, dev.debug_assertions),
            (OptLevel::O3, false, false)
        );
        let release = m.profile_settings(Profile::RELEASE);
        assert_eq!((release.debug_info, release.debug_assertions), (true, true));
    }

    /// Every layer that sets an output directory is checked, winning or not:
    /// `"."` in `Cuno.toml` and `""` in `.cuno/config.toml` are errors even
    /// when the command line or the environment wins.
    ///
    /// Mutation: check only the winning layer, or stop at the first layer
    /// that sets one; this test fails.
    #[test]
    fn a_losing_layer_is_checked_too() {
        let f = Fixture::new();
        let cli = CliSettings {
            target_dir: Some("out".into()),
            ..Default::default()
        };
        f.write(
            "project/Cuno.toml",
            &format!("{MANIFEST}[build]\ntarget-dir = \".\"\n"),
        );
        let err = resolve_err(&f, &f.root, &f.env(&[]), &cli);
        assert!(
            err.message
                .contains("(`build.target-dir` in Cuno.toml) is the project root"),
            "{err}"
        );
        assert_eq!(err.location.unwrap().line, 5);
        f.write("project/Cuno.toml", MANIFEST);

        f.write("project/.cuno/config.toml", "[build]\ntarget-dir = \"\"\n");
        let err = resolve_err(
            &f,
            &f.root,
            &f.env(&[("CUNO_TARGET_DIR", "out")]),
            &CliSettings::default(),
        );
        assert!(err.message.ends_with("is empty"), "{err}");
        assert_eq!(err.location.unwrap().line, 2);
    }

    /// `[vendor] dir` in the project's config is the project's own
    /// directory, and may not point outside it (`manifest.md`, "`[vendor]`").
    ///
    /// Mutation: accept a directory outside the project, or drop the
    /// setting; this test fails.
    #[test]
    fn the_vendor_dir_stays_inside_the_project() {
        let f = Fixture::new();
        let none = CliSettings::default();
        f.write("project/.cuno/config.toml", "[vendor]\ndir = \"vendor\"\n");
        assert_eq!(
            f.resolve(&f.root, &f.env(&[]), &none).value.vendor,
            Some(f.root.join("vendor"))
        );
        f.write(
            "project/.cuno/config.toml",
            "[vendor]\ndir = \"../elsewhere\"\n",
        );
        let err = resolve_err(&f, &f.root, &f.env(&[]), &none);
        assert!(
            err.message
                .starts_with("`vendor.dir` in .cuno/config.toml points outside the project: "),
            "{err}"
        );
        assert_eq!(err.location.map(|l| l.line), Some(2));
    }

    /// A file the project carries may not put the output outside the project,
    /// from `Cuno.toml` or `.cuno/config.toml`, winning or not; the user's own
    /// config, the environment and the command line may.
    ///
    /// Mutation: accept a project file's directory outside the project, check
    /// only `.cuno/config.toml`, or refuse the user config; this test fails.
    #[test]
    fn only_the_users_own_layers_may_point_outside_the_project() {
        let f = Fixture::new();
        let none = CliSettings::default();
        for (file, text) in [
            (
                "project/Cuno.toml",
                format!("{MANIFEST}[build]\ntarget-dir = \"../out\"\n"),
            ),
            (
                "project/.cuno/config.toml",
                "[build]\ntarget-dir = \"../out\"\n".to_owned(),
            ),
        ] {
            f.write(file, &text);
            let err = resolve_err(&f, &f.root, &f.env(&[("CUNO_TARGET_DIR", "out")]), &none);
            assert!(
                err.message.contains("points outside the project: "),
                "{file}: {err}"
            );
            assert!(err.location.is_some(), "{file}");
            assert!(
                err.help
                    .as_deref()
                    .unwrap()
                    .contains("user-level config, CUNO_TARGET_DIR or --target-dir"),
                "{file}"
            );
            if file.ends_with("Cuno.toml") {
                f.write(file, MANIFEST);
            } else {
                std::fs::remove_file(f.root.join(".cuno/config.toml")).unwrap();
            }
        }

        let outside = f.outside.join("out");
        let written = outside.display().to_string().replace('\\', "/");
        f.write(
            "home/config.toml",
            &format!("[build]\ntarget-dir = \"{written}\"\n"),
        );
        assert_eq!(
            f.resolve(&f.root, &f.env(&[]), &none)
                .value
                .target_dir
                .as_path(),
            outside
        );
        std::fs::remove_file(f.home.join("config.toml")).unwrap();
        let s = f
            .resolve(&f.root, &f.env(&[("CUNO_TARGET_DIR", &written)]), &none)
            .value;
        assert_eq!(s.target_dir.as_path(), outside);
        let cli = CliSettings {
            target_dir: Some(outside.clone()),
            ..Default::default()
        };
        assert_eq!(
            f.resolve(&f.root, &f.env(&[]), &cli)
                .value
                .target_dir
                .as_path(),
            outside
        );
    }

    /// The user's config and the environment are checked as the project's
    /// files are, winning or not: a user config naming a directory above the
    /// project is refused with its file and line, and so is `CUNO_TARGET_DIR`
    /// at the root when the command line wins. An empty `target-dir` in
    /// `Cuno.toml` is reported as empty.
    ///
    /// Mutations:
    /// - check only the project's files
    /// - skip the environment when the command line is given
    /// - name no file for the user config
    /// - let an empty `Cuno.toml` value fall through to the root check
    ///
    /// Each makes this test fail.
    #[test]
    fn the_users_layers_are_checked_too() {
        let f = Fixture::new();
        let above = f
            .root
            .parent()
            .unwrap()
            .display()
            .to_string()
            .replace('\\', "/");
        f.write(
            "home/config.toml",
            &format!("[build]\ntarget-dir = \"{above}\"\n"),
        );
        let err = resolve_err(&f, &f.root, &f.env(&[]), &CliSettings::default());
        assert!(
            err.message.contains("config.toml) is the project root"),
            "{err}"
        );
        assert_eq!(err.location.unwrap().line, 2);
        std::fs::remove_file(f.home.join("config.toml")).unwrap();

        let cli = CliSettings {
            target_dir: Some("out".into()),
            ..Default::default()
        };
        let err = resolve_err(&f, &f.root, &f.env(&[("CUNO_TARGET_DIR", ".")]), &cli);
        assert!(err.message.contains("(CUNO_TARGET_DIR)"), "{err}");

        f.write(
            "project/Cuno.toml",
            &format!("{MANIFEST}[build]\ntarget-dir = \"\"\n"),
        );
        let err = resolve_err(&f, &f.root, &f.env(&[]), &cli);
        assert_eq!(err.message, "`build.target-dir` in Cuno.toml is empty");
    }

    /// A directory inside the project, spelled in another case or not made
    /// yet, is inside it: the comparison is the file system's, not the
    /// spelling's.
    ///
    /// Mutation: compare the part that does not exist yet as written, with
    /// case; this test fails.
    #[cfg(windows)]
    #[test]
    fn a_directory_inside_the_project_in_another_case_is_inside() {
        let f = Fixture::new();
        let upper = f
            .root
            .display()
            .to_string()
            .replace('\\', "/")
            .to_uppercase();
        f.write(
            "project/Cuno.toml",
            &format!("{MANIFEST}[build]\ntarget-dir = \"{upper}/out\"\n"),
        );
        let s = f.resolve(&f.root, &f.env(&[]), &CliSettings::default());
        assert!(!f.root.join("out").exists());
        assert!(
            s.value
                .target_dir
                .as_path()
                .to_string_lossy()
                .ends_with("out"),
            "{}",
            s.value.target_dir.as_path().display()
        );
    }

    /// Makes `link` a junction to `target`, which needs no privilege on Windows.
    #[cfg(windows)]
    fn junction(link: &Path, target: &Path) {
        let made = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(link)
            .arg(target)
            .output()
            .unwrap();
        assert!(made.status.success(), "{made:?}");
    }

    /// An output directory written inside the project that reaches outside it
    /// through a junction is outside the project, and a project file may not
    /// set it (`project-layout.md`, "Source collection and linking").
    ///
    /// Mutation: compare the output directory as written, without following
    /// links; this test fails.
    #[cfg(windows)]
    #[test]
    fn a_junction_inside_the_project_to_outside_it_is_outside() {
        let f = Fixture::new();
        junction(&f.root.join("link"), &f.outside);
        f.write(
            "project/Cuno.toml",
            &format!(
                "{MANIFEST}[build]
target-dir = \"link/out\"
"
            ),
        );
        let err = resolve_err(&f, &f.root, &f.env(&[]), &CliSettings::default());
        assert!(
            err.message.contains("points outside the project: "),
            "{err}"
        );
    }

    /// Apple Clang takes `[build.clang]`'s flags, its own version
    /// constraint is `[toolchain.version] apple-clang`, and a
    /// `[build.apple-clang]` is an unknown key, not a table of flags
    /// (`docs/en/specs/manifest.md`, "`[build.<compiler>]`").
    ///
    /// Mutation: read Apple Clang's flags from a table of its own, or its
    /// constraint into `clang`'s; this test fails.
    #[test]
    fn apple_clang_takes_clang_s_flags_and_its_own_version() {
        let text = "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\
                    [toolchain.version]\napple-clang = \">=16\"\n\
                    [build.clang]\nflags = [\"-fcolor-diagnostics\"]\n\
                    [build.apple-clang]\nflags = [\"-x\"]\n";
        let loaded = crate::parse_manifest(text, Path::new("Cuno.toml"), Path::new("r")).unwrap();
        assert!(
            loaded
                .warnings
                .iter()
                .any(|w| w.message.contains("build.apple-clang")),
            "{:?}",
            loaded
                .warnings
                .iter()
                .map(|w| &w.message)
                .collect::<Vec<_>>()
        );
        let m = loaded.value;
        let apple = m.build_settings(Os::Macos, CompilerName::AppleClang, Profile::DEV);
        assert_eq!(apple.flags, ["-fcolor-diagnostics"]);
        assert!(m.constraints.apple_clang.is_some());
        assert!(m.constraints.clang.is_none());
    }

    /// `linker` layers as the other single values do, defaults to the
    /// driver's own, and a dependency links with the root's, whatever it
    /// writes, without a warning (`docs/en/specs/manifest.md`, "`[build]`";
    /// `docs/en/specs/dependencies.md`, "Building together with
    /// dependencies").
    ///
    /// Mutations run, each making this test fail:
    /// - leave `linker` out of the layering
    /// - keep a dependency's own `linker`
    #[test]
    fn linker_layers_and_a_dependency_takes_the_root_s() {
        use cuno_toolchain::flags::Linker;
        let m = manifest(
            "app",
            "[platform.linux.build]\nlinker = \"mold\"\n\
             [profile.release.build]\nlinker = \"lld\"\n",
        );
        let at =
            |m: &Manifest, os, profile| m.build_settings(os, CompilerName::Gcc, profile).linker;
        assert_eq!(at(&m, Os::Linux, Profile::DEV), Linker::Mold);
        assert_eq!(at(&m, Os::Linux, Profile::RELEASE), Linker::Lld);
        assert_eq!(at(&m, Os::Windows, Profile::DEV), Linker::Default);
        let dep = manifest("dep", "[build]\nlinker = \"lld\"\n");
        let (taken, said) = dep.as_dependency_of(&m, Os::Linux);
        assert_eq!(said, Vec::<String>::new());
        assert_eq!(at(&taken, Os::Linux, Profile::DEV), Linker::Mold);
        assert_eq!(at(&taken, Os::Linux, Profile::RELEASE), Linker::Lld);
    }
}
