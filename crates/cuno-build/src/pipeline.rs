//! The build sequence once the toolchain is ready: classify the sources,
//! plan the graph, write compile_commands.json and run the graph against
//! the records. Every build command goes through [`build`]; reading the
//! settings and readying the toolchain stay with the commands, which share
//! them (`docs/en/specs/architecture.md`).

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::time::Instant;

use cuno_core::{Env, NameCase, Shell};
use cuno_manifest::{Lang, LibKind, OptLevel, PackageKind, Profile, RecipeBuild, ResolvedPackage};
use cuno_toolchain::flags::{Mode, Runtime, ToolContext};
use cuno_toolchain::flags::{
    cmake_compiler, library_files, shared_library_files, static_library_file,
};
use cuno_toolchain::prepare::Prepared;
use cuno_toolchain::select::Selected;
use cuno_toolchain::{HostOs, Target, TargetOs};

use crate::BuildError;
use crate::compdb;
use crate::exec::{self, Event, Spawner};
use crate::graph::{
    self, DependencyLibrary, Graph, Library, Plan, Products, Purpose, Step, StepKind,
};
use crate::input::{compile_settings, editor_settings};
use crate::layout::{self, Layout};
use crate::sources::{self, Bin, Sources};
use crate::state::Records;

/// Writes compile_commands.json for the package at `root`, as every build
/// writes it, without building, and returns the sources it holds commands
/// for, each path once, in the plan's order: what `cuno lint` analyses (`docs/en/specs/dev-tools.md`),
/// so lint can never analyse fewer sources than the file describes. The
/// outer error is the package's layout, the inner one the write, which the
/// caller reports as it decides.
pub fn write_compile_commands(
    package: &ResolvedPackage,
    target_dir: &cuno_manifest::OutputDir,
    host: HostOs,
    target: Target,
    tool: &Toolchain<'_>,
    bundled: &Path,
) -> Result<std::io::Result<Vec<PathBuf>>, BuildError> {
    let sources = sources::classify(package.root(), &package.manifest, target_dir, host)?;
    let generated = dev_rules(package, target_dir, host, target, tool.env)?;
    let body: Vec<_> = (sources.body.iter().cloned())
        .chain(crate::rules::generated_sources(&generated.steps))
        .collect();
    sources::check_body(package.root(), &package.manifest, &body)?;
    Ok(compile_commands(
        package, target_dir, host, target, tool, bundled, &sources, &generated,
    ))
}

/// The dev build's rules: the package's own steps and where they write,
/// and those of the dependencies allowed to run theirs.
struct DevRules<'p> {
    steps: Vec<Step>,
    gen_dir: PathBuf,
    dependencies: Vec<DependencyRules<'p>>,
}

/// The dev build's rule steps and where they write: what compile_commands.json
/// describes, whatever profile is built, and what `cuno lint` runs.
fn dev_rules<'p>(
    package: &'p ResolvedPackage,
    target_dir: &cuno_manifest::OutputDir,
    host: HostOs,
    target: Target,
    env: &Env,
) -> Result<DevRules<'p>, BuildError> {
    let (root, manifest) = (package.root(), &package.manifest);
    let dependencies = dependency_rules(package, target_dir, Profile::Dev, host, target, env)?;
    let rules = manifest.rules(cuno_manifest::Os::from(target.os()), Profile::Dev);
    let gen_dir =
        Layout::new(target_dir, Profile::Dev, root, host, target).gen_dir(&manifest.package.name);
    let steps = crate::rules::plan(
        &rules,
        root,
        &gen_dir,
        target_dir.as_path(),
        env,
        host.name_case(),
    )?;
    Ok(DevRules {
        steps,
        gen_dir,
        dependencies,
    })
}

/// A dependency whose custom rules run, and what they are in this build.
struct DependencyRules<'p> {
    /// The dependency.
    package: &'p ResolvedPackage,
    /// Its rule steps, run in its own root.
    steps: Vec<Step>,
    /// Where they write: its generated-files directory in the project's
    /// output directory.
    gen_dir: PathBuf,
}

impl DependencyRules<'_> {
    fn name(&self) -> &str {
        &self.package.manifest.package.name
    }
}

/// The rules of `package`'s dependencies for `profile`, planned, for every
/// dependency that has some: each must be allowed by `allow-build` in
/// `package`'s own `[dependencies]`, and one that is not stops any command
/// before anything runs, a check's or a lint's included, which build no
/// dependency (`build.md`, "Custom rules", "A dependency's rules").
fn dependency_rules<'p>(
    package: &'p ResolvedPackage,
    target_dir: &cuno_manifest::OutputDir,
    profile: Profile,
    host: HostOs,
    target: Target,
    env: &Env,
) -> Result<Vec<DependencyRules<'p>>, BuildError> {
    let layout = Layout::new(target_dir, profile, package.root(), host, target);
    let mut planned = Vec::new();
    for dependency in package.dependencies_in_build_order() {
        let rules = dependency
            .manifest
            .rules(cuno_manifest::Os::from(target.os()), profile);
        let Some(rule) = rules.first() else { continue };
        let name = &dependency.manifest.package.name;
        let (message, help) = match package.manifest.dependencies.get(name) {
            Some(entry) if entry.allow_build => (None, String::new()),
            Some(_) => (
                Some(format!(
                    "the dependency `{name}` has custom rules, which run only with `allow-build = true`"
                )),
                format!(
                    "add `allow-build = true` to `{name}` in [dependencies] if you trust what its rules run"
                ),
            ),
            // Only the project's own permission counts (`build.md`,
            // "Custom rules", "A dependency's rules").
            None => (
                Some(format!(
                    "the dependency `{name}` (used by `{}`) has custom rules, which run only when this project allows them",
                    used_by(package, name)
                )),
                format!(
                    "add `{name}` to [dependencies] from the same source, with `allow-build = true`"
                ),
            ),
        };
        if let Some(message) = message {
            return Err(BuildError::Rule(Box::new(cuno_manifest::ConfigError {
                message,
                location: Some(rule.location.clone()),
                help: Some(help),
                quoted: Vec::new(),
            })));
        }
        let gen_dir = layout.gen_dir(name);
        let steps = crate::rules::plan(
            &rules,
            dependency.root(),
            &gen_dir,
            target_dir.as_path(),
            env,
            host.name_case(),
        )?;
        planned.push(DependencyRules {
            package: dependency,
            steps,
            gen_dir,
        });
    }
    Ok(planned)
}

/// The first package of `root`'s graph, in build order, that depends on
/// `name` directly, for a dependency `root` does not name itself; the
/// root's own name is never reached, and only keeps this total.
fn used_by<'p>(root: &'p ResolvedPackage, name: &str) -> &'p str {
    root.dependencies_in_build_order()
        .into_iter()
        .find(|p| {
            p.dependencies
                .iter()
                .any(|d| d.manifest.package.name == name)
        })
        .map_or(root.manifest.package.name.as_str(), |p| {
            p.manifest.package.name.as_str()
        })
}

/// Whether `package` depends on `rules`' package, directly or not, and so
/// has its generated-files directory on its include path. Names identify
/// packages: the resolution keeps one package per name.
fn depends_on(package: &ResolvedPackage, rules: &DependencyRules<'_>) -> bool {
    package
        .dependencies_in_build_order()
        .iter()
        .any(|d| d.manifest.package.name == rules.name())
}

/// Puts the generated-files directory of each of `package`'s dependencies
/// whose rules run on its include path, right before that dependency's
/// public headers, as the dependency compiles itself (`src/`, then its
/// generated files, then its public headers), so a name in both is found
/// in the same place by the library and by the packages that use it
/// (`build.md`, "Default include paths"). A dependency with no public
/// headers in the path gets it before the bundled headers, which `input`
/// puts last; `include-dirs` are not in this list. The build and
/// compile_commands.json both call this, so a header an editor finds is
/// the one compiled.
fn include_dependency_generated(
    include_dirs: &mut Vec<PathBuf>,
    package: &ResolvedPackage,
    rules: &[DependencyRules<'_>],
) {
    for theirs in rules.iter().filter(|r| depends_on(package, r)) {
        let public = (theirs.package.manifest.lib.as_ref())
            .map(|lib| &lib.public_headers[..])
            .unwrap_or_default();
        let at = (include_dirs.iter().position(|dir| public.contains(dir)))
            .unwrap_or(include_dirs.len().saturating_sub(1));
        include_dirs.insert(at, theirs.gen_dir.clone());
    }
}

/// Runs the dev rules that are not up to date, the package's and those of
/// the dependencies allowed to run theirs, and builds the recipes, as a
/// build would, printing what they print to `shell`: `cuno lint` analyses
/// sources that may include what they make (`build.md`, "Custom rules",
/// "Commands that run rules"; `dependencies.md`, "Building").
/// It refuses a dependency's rules that are not allowed and removes what
/// no rule makes any more, as a build does; a rule that fails is
/// [`BuildError::Failed`], naming its package, its output already printed.
// The host and the target travel apart (`cuno_toolchain::Target`).
#[allow(clippy::too_many_arguments)]
pub fn run_rules(
    package: &ResolvedPackage,
    target_dir: &cuno_manifest::OutputDir,
    host: HostOs,
    target: Target,
    tool: &Toolchain<'_>,
    jobs: usize,
    spawner: &dyn Spawner,
    shell: &mut Shell,
) -> Result<(), BuildError> {
    let rules = dev_rules(package, target_dir, host, target, tool.env)?;
    let case = host.name_case();
    let mut steps = Vec::new();
    // Where each package's steps start, in the order they are added, for
    // naming the package whose step failed: the last that starts at or
    // before it.
    let mut owners = Vec::new();
    for theirs in &rules.dependencies {
        crate::rules::remove_orphans(&theirs.gen_dir, &theirs.steps, case)?;
        owners.push((steps.len(), theirs.name().to_owned()));
        steps.extend(theirs.steps.iter().cloned());
    }
    crate::rules::remove_orphans(&rules.gen_dir, &rules.steps, case)?;
    owners.push((steps.len(), package.manifest.package.name.clone()));
    steps.extend(rules.steps);
    // And the recipes, whose install writes headers a source includes
    // (`dependencies.md`, "Building"), as the dev build builds them.
    let mut graph = Graph { steps };
    for dependency in package.dependencies_in_build_order() {
        if let Some(recipe) = dependency.recipe() {
            owners.push((graph.steps.len(), dependency.manifest.package.name.clone()));
            plan_recipe(
                tool,
                Profile::Dev,
                host,
                target,
                dependency,
                recipe,
                &mut graph,
                &mut Vec::new(),
            )?;
        }
    }
    if graph.steps.is_empty() {
        return Ok(());
    }
    // The rules write into the output directory, so it is marked cuno's as a
    // build marks it; one it cannot mark is only one `cuno clean` refuses.
    let _ = layout::claim(target_dir);
    let records = Records::new(
        tool.identity.iter().map(OsString::as_os_str),
        &tool.include,
        host.name_case(),
    );
    let _recipes = hold_recipe_homes(package, tool, Profile::Dev, target, shell)?;
    let mut progress = cuno_core::progress::Progress::default();
    let result = exec::execute(
        &graph,
        tool.env,
        package.root(),
        jobs,
        spawner,
        Some(&records),
        &mut |event| {
            show_progress(&mut progress, shell, &event);
            match event {
                Event::Started(step) => {
                    if shell.verbose() {
                        shell.status("Running", format!("`{}`", command_line(step)));
                    }
                }
                Event::Finished(_, output) => {
                    shell.tool_output(&output.stdout, false);
                    shell.tool_output(&output.stderr, false);
                }
                Event::Replayed(_, saved) => shell.tool_output(saved, false),
                Event::Line(..) | Event::DatedAhead(_) => {}
            }
        },
    );
    shell.progress(None);
    result.map_err(|failed| BuildError::Failed {
        package: owner_of(&owners, failed.0.first().copied())
            .map_or_else(|| package.manifest.package.name.clone(), str::to_owned),
        link: false,
    })
}

/// Puts the generated-files directory on a package's include path second,
/// after `src/`, which `input` puts first for a package (`build.md`,
/// "Compiling"): the build and compile_commands.json both call this, so a
/// header an editor finds is the one compiled. A source in `src/` that
/// includes a name found in both gets `src/`'s.
fn include_generated(include_dirs: &mut Vec<PathBuf>, gen_dir: &Path) {
    let at = include_dirs.len().min(1);
    include_dirs.insert(at, gen_dir.to_path_buf());
}

/// compile_commands.json from sources already classified, with the same
/// settings whatever is built (`editor_settings`); the sources it describes.
// The host and the target travel apart (`cuno_toolchain::Target`).
#[allow(clippy::too_many_arguments)]
fn compile_commands(
    package: &ResolvedPackage,
    target_dir: &cuno_manifest::OutputDir,
    host: HostOs,
    target: Target,
    tool: &Toolchain<'_>,
    bundled: &Path,
    sources: &Sources,
    rules: &DevRules<'_>,
) -> std::io::Result<Vec<PathBuf>> {
    let (root, manifest) = (package.root(), &package.manifest);
    let generated = crate::rules::generated_sources(&rules.steps);
    let mut with_generated = sources.clone();
    with_generated.body.extend(generated.iter().cloned());
    let for_editors = |lang, _: Purpose| {
        let mut settings =
            editor_settings(Some(package), tool.selected.kind, lang, target, bundled);
        include_dependency_generated(&mut settings.include_dirs, package, &rules.dependencies);
        if !rules.steps.is_empty() {
            include_generated(&mut settings.include_dirs, &rules.gen_dir);
        }
        // The build is given the SDK in its environment; an editor or a
        // tool reading this file has none, so the command names it
        // (`docs/en/specs/toolchain.md`, "macOS (M8)").
        match target.os() {
            TargetOs::Macos => {
                if let Some(sdk) = tool.env.get("SDKROOT") {
                    settings.build.flags.push("-isysroot".to_owned());
                    settings
                        .build
                        .flags
                        .push(sdk.to_string_lossy().into_owned());
                }
            }
            TargetOs::Windows | TargetOs::Linux => {}
        }
        settings
    };
    // Never linked; the plan takes link settings all the same.
    let link = for_editors(
        manifest.package.lang,
        Purpose {
            test: true,
            mode: Mode::Compile,
        },
    );
    let editors = graph::plan(&Plan {
        package: &manifest.package.name,
        sources: &with_generated,
        products: Products::CompileCommands,
        // The test build's objects: what compile_commands.json describes is
        // compiled with `CUNO_TEST` (build.md, "Output").
        layout: &Layout::new(target_dir, Profile::Dev, root, host, target),
        kind: tool.selected.kind,
        version: tool.selected.version,
        program: &tool.selected.executable,
        compile: &for_editors,
        link: (&link.build, &link.profile),
        // compile_commands.json never carries the color flags.
        color: false,
        // Never linked.
        dependency_libraries: &[],
        run_dirs: &[],
    });
    let context = ToolContext::of(tool.selected, &tool.include, target);
    compdb::write(root, &editors, context)?;
    let mut described: Vec<PathBuf> = Vec::new();
    for step in &editors.steps {
        // Every kind answers, so a new kind of step that compiles a source
        // cannot be left out of what lint analyses unnoticed.
        let source = match &step.kind {
            StepKind::Compile { source } | StepKind::Check { source } => source,
            StepKind::Link { .. }
            | StepKind::Archive { .. }
            | StepKind::LinkShared { .. }
            | StepKind::Rule { .. }
            | StepKind::Recipe { .. } => {
                continue;
            }
        };
        // A generated source is described too; `cuno lint` analyses only
        // the described sources in the package's code places
        // (`sources::code_files`), which leave the output directory out.
        if !described.contains(source) {
            described.push(source.clone());
        }
    }
    Ok(described)
}

/// The compiler a build runs, once the toolchain is ready.
pub struct Toolchain<'a> {
    /// The compiler: which, its driver, its version and the MSVC toolset
    /// it builds with.
    pub selected: &'a Selected,
    /// The environment it runs in.
    pub env: &'a Env,
    /// The include directories its environment gives
    /// (`cuno_toolchain::prepare::Prepared::include_dirs`), for
    /// compile_commands.json and the build records.
    pub include: Vec<PathBuf>,
    /// What besides a step's arguments identifies its command: the
    /// compiler's version and the environment cuno builds for it.
    pub identity: Vec<OsString>,
}

impl<'a> Toolchain<'a> {
    /// The compiler `selected` names, in the environment `prepared` gives
    /// it: its include directories and identity are taken from that same
    /// environment, so a caller cannot pair one environment with another's
    /// include path.
    pub fn new(selected: &'a Selected, prepared: &'a Prepared) -> Toolchain<'a> {
        let version = selected.version.to_string();
        Toolchain {
            selected,
            env: &prepared.env,
            include: prepared.include_dirs(),
            identity: prepared.identity(&version),
        }
    }
}

/// What a build is for.
#[derive(Clone, Copy, Debug)]
pub enum Goal<'a> {
    /// `cuno build`: compile and link.
    Build,
    /// `cuno check`: check the program's sources, the test build's, or both
    /// (`--tests`, `--all-targets`), without links
    /// (`docs/en/specs/commands.md`, "`cuno build` / `cuno check`").
    Check {
        /// The program's sources: the body and the entry files.
        programs: bool,
        /// The test build's: the body with `CUNO_TEST`, and `tests/`.
        tests: bool,
    },
    /// `cuno run`'s build: compile and link, having chosen the executable
    /// `bin` names, or the only one, before anything runs.
    Run {
        /// `--bin`.
        bin: Option<&'a str>,
    },
    /// `cuno test`'s build: the test executables, every source compiled
    /// with `CUNO_TEST` (`docs/en/specs/testing.md`, "Execution").
    Test,
}

/// One build.
pub struct Request<'a> {
    /// The package, whose root is where every step runs.
    pub package: &'a ResolvedPackage,
    /// The output directory, normalized as `Settings::target_dir` is.
    pub target_dir: &'a cuno_manifest::OutputDir,
    /// The profile built.
    pub profile: Profile,
    /// What for.
    pub goal: Goal<'a>,
    /// The system cuno runs on.
    pub host: HostOs,
    /// What the build makes programs for.
    pub target: Target,
    /// Where cuno's bundled headers are, on every compile's include path.
    pub bundled: &'a Path,
    /// How many steps run at once.
    pub jobs: usize,
    /// When the command started, for the `Finished` line.
    pub started: Instant,
    /// The compiler.
    pub toolchain: Toolchain<'a>,
    /// What runs the steps.
    pub spawner: &'a dyn Spawner,
    /// Each dependency's source as `cuno tree` shows it, by its package
    /// name, for its `Compiling` line; the project itself has no entry
    /// (`docs/en/specs/commands.md`, "`cuno build` / `cuno check`").
    pub sources: &'a std::collections::BTreeMap<String, String>,
}

/// The package step `index` belongs to: `owners` holds where each
/// package's steps start in the graph, in the order they were planned, so
/// the last start at or before the step is its package. `None` with no
/// step.
fn owner_of(owners: &[(usize, String)], index: Option<usize>) -> Option<&str> {
    let index = index?;
    owners
        .iter()
        .rev()
        .find(|(start, _)| *start <= index)
        .map(|(_, name)| name.as_str())
}

/// What a build made that its command goes on to use.
#[derive(Debug, Default)]
pub struct Built {
    /// For [`Goal::Run`], the executable chosen.
    pub exe: Option<PathBuf>,
    /// For [`Goal::Test`], every test executable, the in-source tests'
    /// first and then one per source under `tests/` in path order.
    pub test_executables: Vec<BuiltTest>,
}

/// A test executable a build made: where
/// [`crate::sources::TestExecutable`] says what one is made from, this says
/// where it ended up, for the command that runs it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuiltTest {
    /// Its name (`docs/en/specs/build.md`, "Output directory").
    pub name: String,
    /// Where it is.
    pub path: PathBuf,
    /// The source under `tests/` it is made from; `None` for the in-source
    /// tests.
    pub file: Option<PathBuf>,
}

/// What [`plan`] settled for a build, before anything runs: the graph to
/// run and what the build reports and returns once it has run.
struct Planned {
    /// Every step, every product set joined.
    graph: Graph,
    /// Each package's first step in `graph`, in order, the dependencies'
    /// before the root's: the package a failed step is reported for.
    owners: Vec<(usize, String)>,
    /// The package's sources, as classified.
    sources: Sources,
    /// Where the build's outputs go: the test build's layout for a test.
    layout: Layout,
    /// Compiling or checking.
    mode: Mode,
    /// The executable `cuno run` runs.
    exe: Option<PathBuf>,
    /// The test executables planned, for `cuno test`.
    executables: Vec<sources::TestExecutable>,
    /// Whether this is the test build.
    test: bool,
}

/// Plans `request` without running any of it: classifies the sources,
/// refuses what the compiler's tools could not open, chooses `--bin`, plans
/// every product set into one graph, and refuses a path Windows cannot
/// hold. Only the sources' warnings reach `shell`. Kept apart from running,
/// so the graph can be had without building (`architecture.md`, "Crate
/// layout").
fn plan(request: &Request<'_>, shell: &mut Shell) -> Result<Planned, BuildError> {
    let Request {
        package,
        target_dir,
        profile,
        goal,
        host,
        target,
        bundled,
        ..
    } = *request;
    let (root, manifest) = (package.root(), &package.manifest);
    let tool = &request.toolchain;
    let test = match goal {
        Goal::Build | Goal::Check { .. } | Goal::Run { .. } => false,
        Goal::Test => true,
    };
    // Whether the test executables are needed: to build them, or to check
    // what they are made of.
    let tests_planned = match goal {
        Goal::Check { tests, .. } => tests,
        Goal::Build | Goal::Run { .. } => false,
        Goal::Test => true,
    };
    // The package's custom rules for this build, and where they write,
    // which its compiles then search for what they generate (`build.md`,
    // "Custom rules").
    let rules = manifest.rules(cuno_manifest::Os::from(target.os()), profile);
    let gen_dir =
        Layout::new(target_dir, profile, root, host, target).gen_dir(&manifest.package.name);
    // The dependencies' rules, refused when not allowed before anything
    // runs, and run by every command, a check's too, which builds no
    // dependency: what they make may be included here.
    let dependency_rules = dependency_rules(package, target_dir, profile, host, target, tool.env)?;
    let compile = |lang: Lang, purpose: Purpose| {
        let mut settings = compile_settings(
            Some(package),
            tool.selected.kind,
            profile,
            lang,
            target,
            bundled,
            purpose.test,
            purpose.mode,
        );
        include_dependency_generated(&mut settings.include_dirs, package, &dependency_rules);
        if !rules.is_empty() {
            include_generated(&mut settings.include_dirs, &gen_dir);
        }
        settings
    };

    let sources = sources::classify(root, manifest, target_dir, host)?;
    sources::check_executable_names(root, &sources.bins)?;
    for warning in &sources.warnings {
        shell.warning(warning);
    }
    let package = &manifest.package.name;
    // The plan takes the program or test variant itself; this one names
    // the executables the build leaves.
    let layout = Layout::new(target_dir, profile, root, host, target);
    let layout = if test { layout.for_tests() } else { layout };
    // What the compiler's tools could not open, refused before anything
    // compiles (toolchain.md, "MinGW (GCC)"). `lib-dirs` and `lto` are the
    // same for every source.
    let link = compile(
        Lang::Cxx,
        Purpose {
            test,
            mode: Mode::Compile,
        },
    );
    // A check links nothing; a test build links no program.
    let linking = |bins| crate::ascii::Linking {
        lib_dirs: &link.build.lib_dirs,
        lto: link.profile.lto,
        bins,
    };
    let linking = match goal {
        Goal::Check { .. } => None,
        Goal::Build | Goal::Run { .. } => Some(linking(&sources.bins[..])),
        Goal::Test => Some(linking(&[][..])),
    };
    crate::ascii::check(tool.selected.kind, &layout, target_dir, linking, tool.env)?;
    static_runtime_available(target, link.build.runtime)?;
    // Chosen, and named, before anything is built, so a wrong `--bin` or
    // two test executables of one name cost nothing.
    let (mode, exe) = match goal {
        Goal::Build | Goal::Test => (Mode::Compile, None),
        Goal::Check { .. } => (Mode::Check, None),
        Goal::Run { bin } => {
            let default = manifest.package.lang.default_entry();
            let exe = layout.exe(&choose(&sources.bins, bin, default, host.name_case())?.name);
            (Mode::Compile, Some(exe))
        }
    };
    let executables = if tests_planned {
        sources::test_executables(root, package, &sources, host)?
    } else {
        Vec::new()
    };
    // The static library made from the body, named after the package
    // (`project-layout.md`, "Libraries"). A match, so a new kind has to say
    // what it makes.
    let library = manifest.lib.as_ref().and_then(|lib| match lib.kind {
        LibKind::Static => Some(Library::Static(package)),
        LibKind::Shared => Some(Library::Shared(package)),
        LibKind::HeaderOnly => None,
    });
    let program_products = Products::Programs { mode, library };
    let runtime = bundled.join("cuno").join("test_main.c");
    let tests_products = Products::Tests {
        executables: &executables,
        runtime: &runtime,
        mode,
    };
    // A match, so a new goal has to say what it makes.
    let products: Vec<Products<'_>> = match goal {
        Goal::Build | Goal::Run { .. } => vec![program_products],
        Goal::Check { programs, tests } => {
            let mut products = Vec::new();
            if programs {
                products.push(program_products);
            }
            if tests {
                products.push(tests_products);
            }
            products
        }
        Goal::Test => vec![tests_products],
    };
    let mut link = compile(
        manifest.package.lang,
        Purpose {
            test,
            mode: Mode::Compile,
        },
    );
    // One graph for all: a check plans no links, so the steps of a second
    // plan wait for none of the first's. The dependencies come first, and a
    // check builds none of them: it links nothing, and their headers are
    // all it reads.
    let mut graph = Graph::default();
    let mut built = Vec::new();
    // Where each package's steps start, for naming the one that failed.
    let mut owners = Vec::new();
    // The dependencies' rule steps, first, each at a range of the graph its
    // dependents' compiles wait for.
    let mut ranges = Vec::new();
    for theirs in &dependency_rules {
        crate::rules::remove_orphans(&theirs.gen_dir, &theirs.steps, host.name_case())?;
        owners.push((graph.steps.len(), theirs.name().to_owned()));
        let start = graph.steps.len();
        graph.steps.extend(theirs.steps.iter().cloned());
        ranges.push(start..graph.steps.len());
    }
    let ran = RanRules {
        rules: &dependency_rules,
        ranges,
    };
    let linking = !matches!(goal, Goal::Check { .. });
    for dependency in request.package.dependencies_in_build_order() {
        // A check compiles no dependency, as their headers are all it reads,
        // except a recipe's: its headers are what its install writes, so a
        // check builds it as a build would (`dependencies.md`, "Building").
        if !linking && dependency.recipe().is_none() {
            continue;
        }
        owners.push((graph.steps.len(), dependency.manifest.package.name.clone()));
        plan_dependency(
            request,
            dependency,
            &mut graph,
            &mut built,
            shell.uses_color(),
            &ran,
        )?;
    }
    owners.push((graph.steps.len(), package.clone()));
    // Before any of the package's compiles, which wait for them all.
    let rule_steps = crate::rules::plan(
        &rules,
        root,
        &gen_dir,
        target_dir.as_path(),
        tool.env,
        host.name_case(),
    )?;
    // What no rule makes any more goes before anything runs, so an include
    // cannot find it (`build.md`, "Custom rules").
    crate::rules::remove_orphans(&gen_dir, &rule_steps, host.name_case())?;
    // What the rules make that is a C/C++ source is compiled with the
    // package's body (`build.md`, "Custom rules"); the sources as classified
    // stay for compile_commands.json, which describes the dev build's.
    let mut with_generated = sources.clone();
    with_generated
        .body
        .extend(crate::rules::generated_sources(&rule_steps));
    sources::check_body(root, &request.package.manifest, &with_generated.body)?;
    let rules_start = graph.steps.len();
    graph.steps.extend(rule_steps);
    let mut rule_indices: Vec<usize> = (rules_start..graph.steps.len()).collect();
    rule_indices.extend(ran.waits_for(request.package));
    rule_indices.extend(recipe_installs(request.package, &built));
    let inputs = link_inputs(request.package, &built, request);
    inputs.add_to(&mut link.build);
    for products in products {
        let offset = graph.steps.len();
        let planned = graph::plan(&Plan {
            package,
            sources: &with_generated,
            products,
            layout: &Layout::new(target_dir, profile, root, host, target),
            kind: tool.selected.kind,
            version: tool.selected.version,
            program: &tool.selected.executable,
            compile: &compile,
            link: (&link.build, &link.profile),
            color: shell.uses_color(),
            dependency_libraries: &inputs.libraries,
            run_dirs: &inputs.run_dirs,
        });
        graph.append(planned);
        make_links_wait(&mut graph, offset, &inputs.waits);
        make_compiles_wait(&mut graph, offset, &rule_indices);
    }

    // Every path the plan would write, measured before anything runs, so a
    // path Windows cannot hold stops every compiler the same way.
    // `cuno test` also writes each run's results under the test directory,
    // named once it runs; the longest those names can be stands in for them.
    let scratch = test.then(|| longest_scratch(&layout));
    if host == HostOs::Windows
        && let Some(error) = too_long(
            graph.steps.iter().flat_map(|step| {
                std::iter::once(step.output.as_path())
                    .chain(step.kind.also_required().iter().map(PathBuf::as_path))
            }),
            scratch,
        )
    {
        return Err(error);
    }
    Ok(Planned {
        graph,
        owners,
        sources,
        layout,
        mode,
        exe,
        executables,
        test,
    })
}

/// A library a dependency planned so far makes, and the step that makes
/// it. A header-only dependency has none.
struct BuiltLibrary {
    /// The dependency's name.
    package: String,
    /// The library as a dependent's link takes it.
    library: DependencyLibrary,
    /// The step that makes its file.
    step: usize,
}

/// What a package's links take from the packages it depends on
/// (`docs/en/specs/dependencies.md`, "Building together with
/// dependencies").
struct LinkInputs {
    /// Their libraries, in link order: a dependent's before its own
    /// dependencies', which GCC's `ld` needs.
    libraries: Vec<DependencyLibrary>,
    /// The steps that make them, which the links wait for.
    waits: Vec<usize>,
    /// Their `links`, then their `lib-dirs`, which the links add to the
    /// package's own.
    links: Vec<String>,
    lib_dirs: Vec<PathBuf>,
    /// Where the installed libraries among them are loaded from, each
    /// once, which a macOS or Linux link records as rpaths (`docs/en/specs/dependencies.md`, "System
    /// libraries (Vulkan SDK, etc.)").
    run_dirs: Vec<PathBuf>,
}

/// What `package`'s links take from the dependencies in `built`. Their
/// `links` and `lib-dirs` are read from their settings as compiled, since
/// `[platform.<OS>.build]` and `[build.<compiler>]` layer them.
fn link_inputs(
    package: &ResolvedPackage,
    built: &[BuiltLibrary],
    request: &Request<'_>,
) -> LinkInputs {
    let tool = &request.toolchain;
    let mut inputs = LinkInputs {
        libraries: Vec::new(),
        waits: Vec::new(),
        links: Vec::new(),
        lib_dirs: Vec::new(),
        run_dirs: Vec::new(),
    };
    for dependency in package.dependencies_in_build_order().into_iter().rev() {
        let name = &dependency.manifest.package.name;
        if let Some(built) = built.iter().find(|b| b.package == *name) {
            inputs.libraries.push(built.library.clone());
            inputs.waits.push(built.step);
        }
        let own = compile_settings(
            Some(dependency),
            tool.selected.kind,
            request.profile,
            dependency.manifest.package.lang,
            request.target,
            request.bundled,
            false,
            Mode::Compile,
        );
        inputs.links.extend(own.build.links);
        // Where an installed library is loaded from, as `cuno_deps` found
        // it; no other package has any, and `lib-dirs` written by hand are
        // not recorded (`dependencies.md`, "System libraries (Vulkan SDK,
        // etc.)"). Each once: two libraries of one SDK share it, and a
        // repeated rpath is at best a linker warning.
        for dir in &dependency.run_dirs {
            if !inputs.run_dirs.contains(dir) {
                inputs.run_dirs.push(dir.clone());
            }
        }
        inputs.lib_dirs.extend(own.build.lib_dirs);
    }
    inputs
}

impl LinkInputs {
    /// `build`, the settings of a package's links, with the dependencies'
    /// `links` and `lib-dirs` after its own.
    fn add_to(&self, build: &mut cuno_toolchain::flags::BuildSettings) {
        build.links.extend(self.links.iter().cloned());
        build.lib_dirs.extend(self.lib_dirs.iter().cloned());
    }
}

/// The dependencies' rule steps once in the graph: each dependency's
/// rules, and the range of indices into `graph.steps` its steps take.
struct RanRules<'a, 'p> {
    rules: &'a [DependencyRules<'p>],
    ranges: Vec<std::ops::Range<usize>>,
}

impl RanRules<'_, '_> {
    /// The rule steps whose outputs `package` may include: those of every
    /// package it depends on, directly or not.
    fn waits_for(&self, package: &ResolvedPackage) -> Vec<usize> {
        self.rules
            .iter()
            .zip(&self.ranges)
            .filter(|(rules, _)| depends_on(package, rules))
            .flat_map(|(_, range)| range.clone())
            .collect()
    }

    /// `package`'s own rules and the indices of their steps in the graph,
    /// when it has some.
    fn own(&self, package: &ResolvedPackage) -> Option<(&DependencyRules<'_>, Vec<usize>)> {
        self.rules
            .iter()
            .zip(&self.ranges)
            .find(|(rules, _)| rules.name() == package.manifest.package.name)
            .map(|(rules, range)| (rules, range.clone().collect()))
    }
}

/// Plans `dependency` into `graph`: its body, with the C/C++ sources its
/// rules make, compiled with its own settings and the root's profile and
/// binary-compatibility settings (which its manifest already carries,
/// `cuno-deps`), into the root's output directory, and its library made;
/// its executables and tests are not built. Its library is recorded in
/// `built` for the packages above it.
fn plan_dependency(
    request: &Request<'_>,
    dependency: &ResolvedPackage,
    graph: &mut Graph,
    built: &mut Vec<BuiltLibrary>,
    color: bool,
    ran: &RanRules<'_, '_>,
) -> Result<(), BuildError> {
    if let Some(recipe) = dependency.recipe() {
        return plan_recipe(
            &request.toolchain,
            request.profile,
            request.host,
            request.target,
            dependency,
            recipe,
            graph,
            built,
        );
    }
    let tool = &request.toolchain;
    let name = &dependency.manifest.package.name;
    // An installed library (`system = true`) has no sources of cuno's: its
    // root is where it is installed, `/usr` on Linux, whose `src/` is not
    // its body (`dependencies.md`, "System libraries (Vulkan SDK, etc.)").
    // A header-only library from the index has none either: its archive's
    // `src/` is not a body of cuno's.
    let scanned = match dependency.kind {
        PackageKind::Sources => true,
        PackageKind::HeaderOnly | PackageKind::Installed => false,
        PackageKind::Recipe(_) => unreachable!("a recipe is planned above"),
    };
    let mut sources = if !scanned {
        sources::Sources {
            bins: Vec::new(),
            body: Vec::new(),
            integration_tests: Vec::new(),
            test_helpers: Vec::new(),
            warnings: Vec::new(),
        }
    } else {
        sources::classify(
            dependency.root(),
            &dependency.manifest,
            request.target_dir,
            request.host,
        )?
    };
    let own = ran.own(dependency);
    if let Some((rules, _)) = &own {
        sources
            .body
            .extend(crate::rules::generated_sources(&rules.steps));
    }
    sources::check_body(dependency.root(), &dependency.manifest, &sources.body)?;
    // Its executables are not built (`dependencies.md`, "Writing
    // `[dependencies]`").
    sources.bins.clear();
    let compile = |lang: Lang, purpose: Purpose| {
        let mut settings = compile_settings(
            Some(dependency),
            tool.selected.kind,
            request.profile,
            lang,
            request.target,
            request.bundled,
            false,
            purpose.mode,
        );
        include_dependency_generated(&mut settings.include_dirs, dependency, ran.rules);
        if let Some((rules, _)) = &own {
            include_generated(&mut settings.include_dirs, &rules.gen_dir);
        }
        settings
    };
    let mut link = compile(
        dependency.manifest.package.lang,
        Purpose {
            test: false,
            mode: Mode::Compile,
        },
    );
    let inputs = link_inputs(dependency, built, request);
    inputs.add_to(&mut link.build);
    // A match, so a new kind has to say what a dependent links.
    let (library, cxx) = match dependency.manifest.lib.as_ref().map(|lib| lib.kind) {
        Some(LibKind::Static) => (
            Some(Library::Static(name)),
            sources.body.iter().any(|s| s.lang == Lang::Cxx),
        ),
        // A DLL is linked with the C++ runtime it needs.
        Some(LibKind::Shared) => (Some(Library::Shared(name)), false),
        Some(LibKind::HeaderOnly) | None => (None, false),
    };
    let offset = graph.steps.len();
    let planned = graph::plan(&Plan {
        package: name,
        sources: &sources,
        products: Products::Programs {
            mode: Mode::Compile,
            library,
        },
        layout: &Layout::new(
            request.target_dir,
            request.profile,
            request.package.root(),
            request.host,
            request.target,
        )
        .for_dependency(dependency.root()),
        kind: tool.selected.kind,
        version: tool.selected.version,
        program: &tool.selected.executable,
        compile: &compile,
        link: (&link.build, &link.profile),
        color,
        dependency_libraries: &inputs.libraries,
        run_dirs: &inputs.run_dirs,
    });
    graph.append(planned);
    make_links_wait(graph, offset, &inputs.waits);
    let mut waits = ran.waits_for(dependency);
    waits.extend(recipe_installs(dependency, built));
    waits.extend(own.map(|(_, steps)| steps).unwrap_or_default());
    make_compiles_wait(graph, offset, &waits);
    for (i, step) in graph.steps.iter().enumerate().skip(offset) {
        let file = match &step.kind {
            StepKind::Archive { .. } => step.output.clone(),
            // Linked through its import library, or, on a target without
            // one, the shared library itself.
            StepKind::LinkShared { import, .. } => {
                import.clone().unwrap_or_else(|| step.output.clone())
            }
            StepKind::Compile { .. }
            | StepKind::Check { .. }
            | StepKind::Link { .. }
            | StepKind::Rule { .. }
            | StepKind::Recipe { .. } => continue,
        };
        built.push(BuiltLibrary {
            package: name.clone(),
            library: DependencyLibrary { file, cxx },
            step: i,
        });
    }
    Ok(())
}

/// Every file under `dir`, for a step that reads them all.
fn files_under(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if entry.file_type().is_ok_and(|t| t.is_dir()) {
            files_under(&path, out);
        } else {
            out.push(path);
        }
    }
}

/// Where `dependency`'s build is kept in cuno home for `tool` and `profile`,
/// and the key it is kept by: every input of the build, one per line
/// (`docs/en/specs/dependencies.md`, "Building"). The directory is named by
/// the key's first 16 digits; the whole key is its `.id`.
fn recipe_home(
    tool: &Toolchain<'_>,
    profile: Profile,
    target: Target,
    dependency: &ResolvedPackage,
    recipe: &RecipeBuild,
) -> (PathBuf, String) {
    let package = &dependency.manifest.package;
    let kind = dependency
        .manifest
        .lib
        .as_ref()
        .map(|lib| lib.kind.as_str());
    let mut key = vec![
        format!("kind {}", kind.unwrap_or("")),
        format!("links {}", recipe.links.join(" ")),
    ];
    key.extend((recipe.options.iter()).map(|(k, v)| format!("option {k}={v}")));
    // Their settings are among the options; a feature that sets none, or
    // what is set already, still names another build.
    key.extend((recipe.features.iter()).map(|feature| format!("feature {feature}")));
    key.push(format!("version {}", package.version));
    // The archive's SHA-256 is in the source's directory name.
    key.push(format!("source {}", recipe.source.display()));
    key.push(format!("compiler {}", tool.selected.kind.name()));
    key.push(format!("program {}", tool.selected.executable.display()));
    key.push(format!("compiler-version {}", tool.selected.version));
    key.extend((tool.identity.iter()).map(|i| format!("identity {}", i.to_string_lossy())));
    key.push(format!(
        "runtime {:?}",
        recipe_runtime(tool, profile, target, dependency)
    ));
    // Their versions are in their directories' names.
    key.push(format!("cmake {}", recipe.cmake.display()));
    key.push(format!("ninja {}", recipe.ninja.display()));
    let key = key.join("\n") + "\n";
    let digits = format!("{:016x}", crate::state::fnv(key.as_bytes()));
    let dir = (recipe.builds).join(format!("{}-{}-{digits}", package.name, package.version));
    (dir, key)
}

/// The runtime the package's compiles use for `dependency`: the root's,
/// which the dependency was given when it was resolved.
fn recipe_runtime(
    tool: &Toolchain<'_>,
    profile: Profile,
    target: Target,
    dependency: &ResolvedPackage,
) -> cuno_toolchain::flags::Runtime {
    (dependency.manifest)
        .build_settings(
            cuno_manifest::Os::from(target.os()),
            cuno_manifest::CompilerName::from(tool.selected.kind),
            profile,
        )
        .runtime
}

/// Makes `dir`'s `.id` say `key`: a directory made for another key whose
/// first digits are the same is emptied first, so nothing of it is used.
/// Called with `dir` held, so it never empties one another cuno is building
/// in; the `.id` is written whole through a file beside it, so another cuno
/// never reads half of it.
fn claim_recipe_home(dir: &Path, key: &str) -> Result<(), BuildError> {
    let mut id = dir.as_os_str().to_owned();
    id.push(".id");
    let id = PathBuf::from(id);
    if std::fs::read_to_string(&id).is_ok_and(|made_for| made_for == key) {
        return Ok(());
    }
    let unwritable = |path: &Path, e: std::io::Error| {
        BuildError::HomeUnwritable(cuno_core::held::HomeUnwritable::new(path, e))
    };
    if let Err(e) = std::fs::remove_dir_all(dir)
        && e.kind() != std::io::ErrorKind::NotFound
    {
        return Err(unwritable(dir, e));
    }
    // One left as a directory, by hand or by accident, would be refused for
    // ever.
    if id.is_dir() {
        std::fs::remove_dir_all(&id).map_err(|e| unwritable(&id, e))?;
    }
    if let Some(parent) = id.parent() {
        std::fs::create_dir_all(parent).map_err(|e| unwritable(parent, e))?;
    }
    let mut written = id.as_os_str().to_owned();
    written.push(format!(".tmp-{}", std::process::id()));
    let written = PathBuf::from(written);
    std::fs::write(&written, key).map_err(|e| unwritable(&written, e))?;
    std::fs::rename(&written, &id).map_err(|e| unwritable(&id, e))
}

/// Holds the cuno-home build of every recipe `package` uses until the
/// guards are dropped, so two cunos never build one at once; one another
/// cuno holds is waited for, saying so (`docs/en/specs/dependencies.md`,
/// "Building"). Held, each is then claimed for its key. They are taken in
/// the order of their directories' names, the same in every cuno, so two
/// cunos each holding one never wait for each other.
fn hold_recipe_homes(
    package: &ResolvedPackage,
    tool: &Toolchain<'_>,
    profile: Profile,
    target: Target,
    shell: &mut Shell,
) -> Result<Vec<std::fs::File>, BuildError> {
    let mut homes: Vec<(PathBuf, String, &cuno_manifest::Package)> = package
        .dependencies_in_build_order()
        .into_iter()
        .filter_map(|dependency| {
            let recipe = dependency.recipe()?;
            let (dir, key) = recipe_home(tool, profile, target, dependency, recipe);
            Some((dir, key, &dependency.manifest.package))
        })
        .collect();
    homes.sort_by(|a, b| a.0.cmp(&b.0));
    homes.dedup_by(|a, b| a.0 == b.0);
    let mut held = Vec::new();
    for (dir, key, package) in homes {
        let file = cuno_core::held::hold_home_dir(&dir, None, &mut || {
            shell.status(
                "Waiting",
                format!(
                    "for {} v{}, which another cuno is building",
                    package.name, package.version
                ),
            );
        })
        .map_err(BuildError::HomeUnwritable)?;
        held.push(file);
        claim_recipe_home(&dir, &key)?;
    }
    Ok(held)
}

/// What `event` changes in the progress line of the recipes building:
/// each one's stage, from its configure starting to its build and install
/// ending, and Ninja's count while it builds (`docs/en/specs/dependencies.md`,
/// "Fetching and the cache"). Every other step leaves it as it is.
fn show_progress(
    progress: &mut cuno_core::progress::Progress,
    shell: &mut Shell,
    event: &Event<'_>,
) {
    use crate::graph::RecipeStage;
    let shown = |step: &Step| match &step.kind {
        StepKind::Recipe {
            progress: Some(shown),
            ..
        } => Some(shown.clone()),
        _ => None,
    };
    // `Some` when the line has to be drawn again. A configure that
    // succeeded changes nothing: its recipe stays `[configure]` until its
    // build starts, a moment later.
    let changed = match event {
        Event::Started(step) => shown(step).map(|s| {
            let stage = match s.stage {
                RecipeStage::Configure => "configure",
                RecipeStage::BuildAndInstall => "build",
            };
            progress.building(&s.name, stage);
        }),
        Event::Line(step, line) => shown(step)
            .filter(|s| s.stage == RecipeStage::BuildAndInstall)
            .and_then(|s| {
                let stage = exec::ninja_stage(line)?;
                progress.building(&s.name, stage);
                Some(())
            }),
        // Done once built and installed, or as soon as a stage fails.
        Event::Finished(step, output) => shown(step)
            .filter(|s| s.stage == RecipeStage::BuildAndInstall || !output.success)
            .map(|s| progress.done(&s.name)),
        Event::Replayed(..) | Event::DatedAhead(_) => None,
    };
    if changed.is_some() {
        shell.progress(progress.line());
    }
}

/// `runtime` refused for `target` where it cannot be had: `static` on
/// macOS, whose C runtime and libc++ are the system's shared libraries
/// (`docs/en/specs/build.md`, "Linking").
fn static_runtime_available(target: Target, runtime: Runtime) -> Result<(), BuildError> {
    match (target.os(), runtime) {
        (TargetOs::Macos, Runtime::Static) => Err(BuildError::StaticRuntimeOnMacos),
        (TargetOs::Macos, Runtime::Dynamic) | (TargetOs::Windows | TargetOs::Linux, _) => Ok(()),
    }
}

/// The longest a recipe's build directory may be: CMake fails at an
/// object path over 250 characters, and this leaves 100 for the library's
/// own paths under it.
const RECIPE_BUILD_LIMIT: usize = 150;

/// The error for a recipe `name` built in `build_dir` when, on a Windows
/// `host`, the directory leaves CMake too little room (`dependencies.md`,
/// "Building"): its length in UTF-16 units, as Windows counts.
fn recipe_too_deep(name: &str, build_dir: &Path, host: HostOs) -> Option<BuildError> {
    let length = build_dir.to_string_lossy().encode_utf16().count();
    (host == HostOs::Windows && length > RECIPE_BUILD_LIMIT).then(|| {
        BuildError::RecipeBuildTooDeep {
            name: name.to_owned(),
            dir: build_dir.to_owned(),
            length,
        }
    })
}

/// Plans `dependency`, a library from a recipe, as CMake's configure and its
/// build and install, with the package's compiler and runtime, optimized
/// with debug information whatever the profile; what it installs is linked
/// like a library cuno built (`docs/en/specs/dependencies.md`, "Building").
/// The configure starts afresh whenever it runs, so a cache another
/// compiler left is never reused.
// The host and the target travel apart (`cuno_toolchain::Target`).
#[allow(clippy::too_many_arguments)]
fn plan_recipe(
    tool: &Toolchain<'_>,
    profile: Profile,
    host: HostOs,
    target: Target,
    dependency: &ResolvedPackage,
    recipe: &RecipeBuild,
    graph: &mut Graph,
    built: &mut Vec<BuiltLibrary>,
) -> Result<(), BuildError> {
    let kind = tool.selected.kind;
    let name = &dependency.manifest.package.name;
    let shared = dependency
        .manifest
        .lib
        .as_ref()
        .is_some_and(|lib| lib.kind == LibKind::Shared);
    let runtime = recipe_runtime(tool, profile, target, dependency);
    let compiler = cmake_compiler(kind, &tool.selected.executable, target, runtime);
    // Built and installed in cuno home, under the build's key, then copied
    // into the project (`dependencies.md`, "Building").
    // Claimed for its key once it is held, when the build runs.
    let (home, _) = recipe_home(tool, profile, target, dependency, recipe);
    let build_dir = home.join("build");
    if let Some(error) = recipe_too_deep(name, &build_dir, host) {
        return Err(error);
    }
    let install = home.join("install");
    let copy = recipe.install_dir();
    let define = |key: &str, value: &dyn AsRef<std::ffi::OsStr>| {
        let mut arg = OsString::from(format!("-D{key}="));
        arg.push(value.as_ref());
        arg
    };
    let mut args: Vec<OsString> = vec![
        "--fresh".into(),
        "--no-warn-unused-cli".into(),
        "--log-level=WARNING".into(),
        "-S".into(),
        recipe.source.clone().into(),
        "-B".into(),
        build_dir.clone().into(),
        "-G".into(),
        "Ninja".into(),
        define("CMAKE_MAKE_PROGRAM", &recipe.ninja),
        define("CMAKE_C_COMPILER", &compiler.c),
        define("CMAKE_CXX_COMPILER", &compiler.cxx),
        define("CMAKE_BUILD_TYPE", &"RelWithDebInfo"),
        // Honoured whatever minimum version the library asks for.
        define("CMAKE_POLICY_DEFAULT_CMP0091", &"NEW"),
        define("CMAKE_INSTALL_PREFIX", &install),
        // On the command line a step is judged by, so a new compiler at the
        // same path builds the library again.
        define("CUNO_COMPILER_VERSION", &tool.selected.version.to_string()),
        // Packages registered on the machine are not the recipe's
        // (`docs/en/specs/dependencies.md`, "Building").
        define("CMAKE_FIND_USE_PACKAGE_REGISTRY", &"OFF"),
        define("CMAKE_FIND_USE_SYSTEM_PACKAGE_REGISTRY", &"OFF"),
    ];
    if let Some(runtime) = compiler.msvc_runtime {
        args.push(define("CMAKE_MSVC_RUNTIME_LIBRARY", &runtime));
    }
    if let Some(target) = compiler.target {
        args.push(define("CMAKE_C_COMPILER_TARGET", &target));
        args.push(define("CMAKE_CXX_COMPILER_TARGET", &target));
    }
    if compiler.position_independent {
        args.push(define("CMAKE_POSITION_INDEPENDENT_CODE", &"ON"));
    }
    // On macOS the SDK and CPU cuno's own build uses, named rather than
    // left to CMake's defaults (`dependencies.md`, "Building"). `SDKROOT`
    // is always set for a macOS build: the toolchain stops without an SDK.
    if let Some(architectures) = compiler.osx_architectures {
        args.push(define("CMAKE_OSX_ARCHITECTURES", &architectures));
        if let Some(sdk) = tool.env.get("SDKROOT") {
            args.push(define("CMAKE_OSX_SYSROOT", &sdk));
        }
    }
    if !compiler.link_flags.is_empty() {
        for what in ["EXE", "SHARED", "MODULE"] {
            args.push(define(
                &format!("CMAKE_{what}_LINKER_FLAGS"),
                &compiler.link_flags,
            ));
        }
    }
    // The recipe's own, which may not name what cuno sets above (`recipe`
    // refuses them).
    args.extend((recipe.options.iter()).map(|(key, value)| define(key, value)));
    let shown = |stage| {
        Some(crate::graph::RecipeProgress {
            name: name.clone(),
            stage,
        })
    };
    let step = |args: Vec<OsString>,
                output: PathBuf,
                after: Vec<usize>,
                also: Vec<PathBuf>,
                clean: Vec<PathBuf>,
                stand_ins: Vec<(PathBuf, Vec<PathBuf>)>,
                progress: Option<crate::graph::RecipeProgress>| Step {
        kind: StepKind::Recipe {
            also,
            clean,
            stand_ins,
            progress,
        },
        program: recipe.cmake.clone(),
        args,
        output,
        after,
        echo: None,
        headers: None,
        reads: Vec::new(),
        searched: Vec::new(),
        looked_for: Vec::new(),
        color: Vec::new(),
        takes_color: false,
        dependency: Vec::new(),
    };
    let configure = graph.steps.len();
    // A configure starts from nothing: what an earlier version, compiler or
    // option set built or installed is never taken for this one's.
    graph.steps.push(step(
        args,
        build_dir.join("CMakeCache.txt"),
        Vec::new(),
        Vec::new(),
        vec![build_dir.clone(), install.clone()],
        Vec::new(),
        shown(crate::graph::RecipeStage::Configure),
    ));
    // What each name is installed as on this compiler, as cuno names its
    // own libraries.
    let file = |link: &str| {
        let name = if shared {
            let files = shared_library_files(target, kind, link);
            files.import.unwrap_or(files.shared)
        } else {
            static_library_file(target, kind, link)
        };
        install.join("lib").join(name)
    };
    // The recipe names at least one (`recipe` refuses none).
    let mut libraries = recipe.links.iter().map(|l| file(l));
    let first = libraries
        .next()
        .expect("a recipe links at least one library");
    let also: Vec<PathBuf> = libraries.collect();
    // A MinGW import library the install named otherwise is taken as `ld`
    // would take it for `-l<name>`, a static archive `lib<name>.a`
    // included, as `ld` takes one (`docs/en/specs/dependencies.md`,
    // "Building").
    let stand_ins: Vec<(PathBuf, Vec<PathBuf>)> = if shared
        && target.os() == TargetOs::Windows
        && kind == cuno_toolchain::compiler::CompilerKind::Gcc
    {
        (recipe.links.iter())
            .map(|link| {
                let expected = file(link);
                // In `ld`'s order, without the name cuno expects itself.
                let others = library_files(target, kind, link)
                    .into_iter()
                    .map(|name| install.join("lib").join(name))
                    .filter(|other| *other != expected)
                    .collect();
                (expected, others)
            })
            .collect()
    } else {
        Vec::new()
    };
    // The same files in the project's copy.
    let copied = |file: &Path| copy.join(file.strip_prefix(&install).expect("installed under it"));
    let install_step = graph.steps.len();
    graph.steps.push(step(
        vec![
            "--build".into(),
            build_dir.clone().into(),
            "--target".into(),
            "install".into(),
        ],
        first.clone(),
        vec![configure],
        also.clone(),
        Vec::new(),
        stand_ins,
        shown(crate::graph::RecipeStage::BuildAndInstall),
    ));
    // An edited vendored source builds again; Ninja then rebuilds what the
    // edit touched, and configures again for an edited `CMakeLists.txt`.
    if recipe.editable {
        let mut files = Vec::new();
        files_under(&recipe.source, &mut files);
        files.sort();
        graph.steps[install_step].reads = files;
    }
    // The copy starts from an empty directory, so nothing an earlier key
    // installed is used; it runs again whenever the install in cuno home
    // changed, which it waits for.
    let copy_step = graph.steps.len();
    graph.steps.push(step(
        vec![
            "-E".into(),
            "copy_directory".into(),
            install.clone().into(),
            copy.clone().into(),
        ],
        copied(&first),
        vec![install_step],
        also.iter().map(|f| copied(f)).collect(),
        vec![copy.clone()],
        Vec::new(),
        None,
    ));
    // An edit may change only what the import library does not show, a
    // DLL's body, so on Windows the copy reads the DLLs too. Elsewhere the
    // shared library is the file linked, which the copy already makes.
    if recipe.editable && shared && target.os() == TargetOs::Windows {
        // The DLLs an earlier install left, by their own names, which a
        // library may give otherwise than its links (GLFW's `glfw3.dll`
        // beside `glfw3dll.lib`); before any install, the names the links
        // give, which are missing and so make the copy run.
        let bin = install.join("bin");
        let mut installed: Vec<PathBuf> = std::fs::read_dir(&bin)
            .map(|entries| {
                entries
                    .filter_map(Result::ok)
                    .map(|entry| entry.path())
                    .filter(|path| {
                        path.extension()
                            .is_some_and(|e| e.eq_ignore_ascii_case("dll"))
                    })
                    .collect()
            })
            .unwrap_or_default();
        // Sorted, so the record does not follow the directory's order.
        installed.sort();
        graph.steps[copy_step].reads = if installed.is_empty() {
            (recipe.links.iter())
                .map(|link| bin.join(shared_library_files(target, kind, link).shared))
                .collect()
        } else {
            installed
        };
    }
    for file in std::iter::once(&first).chain(&also) {
        built.push(BuiltLibrary {
            package: name.clone(),
            // A DLL took in the C++ runtime it needs; a static library may
            // hold C++, which only GCC's link has to be told.
            library: DependencyLibrary {
                file: copied(file),
                cxx: !shared,
            },
            step: copy_step,
        });
    }
    Ok(())
}

/// The steps that install the recipes `package` uses, directly or not: its
/// compiles wait for them, as they include what they install.
fn recipe_installs(package: &ResolvedPackage, built: &[BuiltLibrary]) -> Vec<usize> {
    let recipes: Vec<String> = package
        .dependencies_in_build_order()
        .into_iter()
        .filter(|d| d.recipe().is_some())
        .map(|d| d.manifest.package.name.clone())
        .collect();
    let mut steps: Vec<usize> = built
        .iter()
        .filter(|b| recipes.contains(&b.package))
        .map(|b| b.step)
        .collect();
    steps.dedup();
    steps
}

/// Puts the shared libraries every recipe installed beside the executables
/// of `layout`, as a shared dependency cuno built is
/// (`docs/en/specs/dependencies.md`, "Building"): on Windows the DLLs of
/// its `install/bin`, on Linux the `*.so` and `*.so.*` of its
/// `install/lib`, each link of them copied as the file it leads to
/// (`docs/en/specs/build.md`, "Output"). One there already with the same
/// size and time is left alone.
fn place_recipe_shared_libraries(
    package: &ResolvedPackage,
    layout: &Layout,
) -> Result<(), BuildError> {
    let (dir, is_shared_library): (&str, fn(&str) -> bool) = match layout.target().os() {
        TargetOs::Windows => ("bin", |name| {
            Path::new(name)
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("dll"))
        }),
        TargetOs::Linux => ("lib", |name| name.ends_with(".so") || name.contains(".so.")),
        // A recipe's `.dylib`, with CMake's `@rpath/` install name.
        TargetOs::Macos => ("lib", |name| name.ends_with(".dylib")),
    };
    for dependency in package.dependencies_in_build_order() {
        let Some(recipe) = dependency.recipe() else {
            continue;
        };
        let dir = recipe.install_dir().join(dir);
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let from = entry.path();
            if !is_shared_library(&entry.file_name().to_string_lossy()) {
                continue;
            }
            let to = layout.beside_executables(&entry.file_name().to_string_lossy());
            let same = |a: &Path, b: &Path| {
                let (Ok(a), Ok(b)) = (std::fs::metadata(a), std::fs::metadata(b)) else {
                    return false;
                };
                a.len() == b.len() && a.modified().ok() == b.modified().ok()
            };
            if same(&from, &to) {
                continue;
            }
            if let Some(dir) = to.parent() {
                std::fs::create_dir_all(dir).map_err(|e| BuildError::NotPlaced {
                    file: dir.display().to_string(),
                    reason: e.to_string(),
                })?;
            }
            let not_placed = |e: std::io::Error| BuildError::NotPlaced {
                file: to.display().to_string(),
                reason: e.to_string(),
            };
            // A copy cannot be written over a read-only one, as the copy of
            // an installed library may be: the old copy goes first.
            if to.symlink_metadata().is_ok() {
                std::fs::remove_file(&to).map_err(not_placed)?;
            }
            std::fs::copy(&from, &to).map_err(not_placed)?;
            // The copy keeps the original's time, so the next build finds
            // it the same: Windows' copy keeps it itself; elsewhere it is
            // set through a handle opened for reading, which a read-only
            // copy allows its owner, where one opened for writing is
            // refused.
            #[cfg(not(windows))]
            if let Ok(modified) = std::fs::metadata(&from).and_then(|m| m.modified()) {
                std::fs::File::open(&to)
                    .and_then(|file| file.set_modified(modified))
                    .map_err(not_placed)?;
            }
        }
    }
    Ok(())
}

/// Makes every link from `offset` on in `graph` wait for `steps`, indices
/// into the same graph, which make the library files it takes from another
/// plan. [`Graph::append`] keeps an earlier plan's indices as they are.
fn make_links_wait(graph: &mut Graph, offset: usize, steps: &[usize]) {
    for step in graph.steps.iter_mut().skip(offset) {
        // A match, so a new kind has to say whether it links.
        match step.kind {
            StepKind::Link { .. } | StepKind::LinkShared { .. } => {
                step.after.extend_from_slice(steps);
            }
            StepKind::Compile { .. }
            | StepKind::Check { .. }
            | StepKind::Archive { .. }
            | StepKind::Rule { .. }
            | StepKind::Recipe { .. } => {}
        }
    }
}

/// Makes every compile and check from `offset` on in `graph` wait for
/// `steps`, the rule steps of the package and of the packages it depends
/// on, whose outputs it may include.
fn make_compiles_wait(graph: &mut Graph, offset: usize, steps: &[usize]) {
    for step in graph.steps.iter_mut().skip(offset) {
        // A match, so a new kind has to say whether it reads what rules make.
        match step.kind {
            StepKind::Compile { .. } | StepKind::Check { .. } => {
                step.after.extend_from_slice(steps);
            }
            StepKind::Link { .. }
            | StepKind::Archive { .. }
            | StepKind::LinkShared { .. }
            | StepKind::Rule { .. }
            | StepKind::Recipe { .. } => {}
        }
    }
}

/// Builds `request`, printing what a build prints to `shell`
/// (`docs/en/specs/commands.md`, "`cuno build` / `cuno check`").
pub fn build(request: &Request<'_>, shell: &mut Shell) -> Result<Built, BuildError> {
    let Request {
        package,
        target_dir,
        profile,
        host,
        target,
        bundled,
        ..
    } = *request;
    let (root, manifest) = (package.root(), &package.manifest);
    let tool = &request.toolchain;
    let Planned {
        graph,
        owners,
        sources,
        layout,
        mode,
        exe,
        executables,
        test,
    } = plan(request, shell)?;
    let package = &manifest.package.name;
    let verb = match mode {
        Mode::Compile => "Compiling",
        Mode::Check => "Checking",
    };

    // Written before anything runs, so it is current even when a compile
    // fails.
    let include = &tool.include;
    let written = dev_rules(request.package, target_dir, host, target, tool.env).map(|generated| {
        compile_commands(
            request.package,
            target_dir,
            host,
            target,
            tool,
            bundled,
            &sources,
            &generated,
        )
    });
    // The dev build's rules may fail to plan where this build's did not;
    // compile_commands.json is the editors', so this build goes on.
    let written = written.map_err(|e| e.to_string());
    if let Err(e) = written.and_then(|written| written.map_err(|e| e.to_string())) {
        shell.warning(format!("could not write {}: {e}", compdb::FILE));
    }

    // So that `cuno clean` knows the output directory is cuno's; one it
    // cannot mark is only one `cuno clean` will refuse. Normalized again, as
    // the layout normalizes it, so a caller that hands a path as written
    // still marks the directory the layout fills.
    let _ = layout::claim(target_dir);
    let records = Records::new(
        tool.identity.iter().map(OsString::as_os_str),
        include,
        host.name_case(),
    );
    // Each package's line, printed when its first step starts, so a package
    // with nothing to do shows none and a build with nothing to do only its
    // Finished line: the project's names its compiler, a dependency its
    // source as `cuno tree` shows it (commands.md, "`cuno build` / `cuno check`").
    let own_line = format!(
        "{package} v{} ({} {})",
        manifest.package.version,
        tool.selected.kind.name(),
        tool.selected.version
    );
    // Names are unique in a resolved graph (dependencies.md), so a
    // dependency is found, and its source looked up, by name; every owner
    // but the project is one of `dependencies_in_build_order`, so its
    // version is always there.
    let dependency_line = |name: &str| {
        let version = request
            .package
            .dependencies_in_build_order()
            .into_iter()
            .find(|d| d.manifest.package.name == name)
            .map(|d| d.manifest.package.version.to_string())
            .unwrap_or_default();
        match request.sources.get(name) {
            Some(source) => format!("{name} v{version} ({source})"),
            None => format!("{name} v{version}"),
        }
    };
    // The step's index in the graph: `exec` hands back one of
    // `graph.steps`, so its address finds it.
    let index_of = |step: &Step| graph.steps.iter().position(|s| std::ptr::eq(s, step));
    let mut announced = std::collections::BTreeSet::new();
    let mut dated_ahead = std::collections::BTreeSet::new();
    // What up-to-date steps printed last time, each with whether cuno
    // asked its compiler for color, held under its package until that
    // package's line is printed, so it reads as the package's own.
    let mut held: Vec<(String, bool, Vec<u8>)> = Vec::new();
    // Until the build is done, so no other cuno builds a recipe this one is
    // building in cuno home (`dependencies.md`, "Building").
    let _recipes = hold_recipe_homes(request.package, tool, profile, target, shell)?;
    let mut progress = cuno_core::progress::Progress::default();
    let result = exec::execute(
        &graph,
        tool.env,
        root,
        request.jobs,
        request.spawner,
        Some(&records),
        &mut |event| {
            show_progress(&mut progress, shell, &event);
            match event {
                Event::Started(step) => {
                    let owner = owner_of(&owners, index_of(step)).unwrap_or(package);
                    if announced.insert(owner.to_owned()) {
                        let line = if owner == package {
                            own_line.clone()
                        } else {
                            dependency_line(owner)
                        };
                        shell.status(verb, line);
                        let (mine, others): (Vec<_>, Vec<_>) = std::mem::take(&mut held)
                            .into_iter()
                            .partition(|(o, ..)| o == owner);
                        held = others;
                        for (_, asked, saved) in mine {
                            shell.tool_output(&saved, asked);
                        }
                    }
                    if shell.verbose() {
                        shell.status("Running", format!("`{}`", command_line(step)));
                    }
                }
                // Color passes only from a step whose compiler cuno asked
                // for it (commands.md, "Format").
                Event::Finished(step, output) => {
                    let asked = !step.color.is_empty();
                    shell.tool_output(&output.stdout, asked);
                    shell.tool_output(&output.stderr, asked);
                }
                // Under its package's line, as a step of it that ran would
                // show it (commands.md, "Format"): now if the line is out,
                // else held until it is.
                Event::Replayed(step, saved) => {
                    let asked = !step.color.is_empty();
                    let owner = owner_of(&owners, index_of(step)).unwrap_or(package);
                    if announced.contains(owner) {
                        shell.tool_output(saved, asked);
                    } else {
                        held.push((owner.to_owned(), asked, saved.to_vec()));
                    }
                }
                // Once a file per build, though every step that reads it is
                // left unrecorded (build.md, "Deciding what changed").
                // A header's path is as its compiler spelled it, so it is shown
                // as the file system names it.
                Event::DatedAhead(path) => {
                    let shown = cuno_core::paths::relative(path, root, host.name_case())
                        .unwrap_or_else(|| cuno_core::paths::lexical(path));
                    if dated_ahead.insert(shown.clone()) {
                        shell.warning(format!(
                        "{} is dated in the future, so what reads it is built again on every build until then",
                        shown.display()
                    ));
                    }
                }
                Event::Line(..) => {}
            }
        },
    );
    shell.progress(None);
    // A package that ran nothing shows what it printed before the Finished
    // line, with no line of its own.
    for (_, asked, saved) in held {
        shell.tool_output(&saved, asked);
    }
    if let Err(failed) = result {
        let first = failed.0.first().copied();
        // The package of the step that failed, a dependency's included.
        let failed_package =
            owner_of(&owners, first).map_or_else(|| package.clone(), str::to_owned);
        let link = first
            .as_ref()
            // A match, so a new kind has to say whether its failure is a
            // link's (`architecture.md`, "Crate layout").
            .is_some_and(|&i| match graph.steps[i].kind {
                // Making a library is the library's link: its failure reads
                // "could not link".
                StepKind::Link { .. } | StepKind::Archive { .. } | StepKind::LinkShared { .. } => {
                    true
                }
                // CMake's failure reads "could not compile", as a recipe's
                // build is its compile (`dependencies.md`, "Building").
                StepKind::Compile { .. }
                | StepKind::Check { .. }
                | StepKind::Rule { .. }
                | StepKind::Recipe { .. } => false,
            });
        return Err(BuildError::Failed {
            package: failed_package,
            link,
        });
    }
    // Beside the executables of the profile, where the tests find them
    // too, as a shared dependency cuno built is.
    place_recipe_shared_libraries(
        request.package,
        &Layout::new(target_dir, profile, root, host, target),
    )?;

    let settings = manifest.profile_settings(profile);
    let optimized = match settings.opt_level {
        OptLevel::O0 => "unoptimized",
        OptLevel::O1 | OptLevel::O2 | OptLevel::O3 | OptLevel::Size => "optimized",
    };
    let debuginfo = if settings.debug_info {
        " + debuginfo"
    } else {
        ""
    };
    shell.status(
        "Finished",
        format!(
            "`{}` profile [{optimized}{debuginfo}] in {:.2}s",
            profile.as_str(),
            request.started.elapsed().as_secs_f64()
        ),
    );
    // Only a test build leaves executables; a check of the tests links none.
    let test_executables = executables
        .into_iter()
        .filter(|_| test)
        .map(|exe| BuiltTest {
            path: layout.test_exe(package, &exe.name),
            name: exe.name,
            file: exe.file.map(|f| f.path),
        })
        .collect();
    Ok(Built {
        exe,
        test_executables,
    })
}

/// The name of the file a `cuno test` run writes the result of the
/// `position`th test of the `index`th executable to, in its scratch
/// directory. Decided here, where the path-length check measures it, and
/// handed to `cuno_test` with the run, since cuno-build may not depend on
/// it.
pub fn test_result_file(index: usize, position: usize) -> String {
    format!("result-{index}-{position}.txt")
}

/// The command `cuno test` names its scratch directory after
/// (`cuno_core::scratch`), handed to `cuno_test` with the run as the result
/// file's name is.
pub const TEST_SCRATCH_COMMAND: &str = "test";

/// The most test executables, and tests in one, that the path-length check
/// counts on. An assumption, not a limit anything enforces: a run past it
/// writes a result file name one digit longer than the check measured.
const MOST_TESTS: usize = 99_999;

/// The longest result file a test run of `layout` can write, in the
/// scratch directory it makes under the test directory.
fn longest_scratch(layout: &Layout) -> PathBuf {
    layout
        .test_dir()
        .join(cuno_core::scratch::longest_name(TEST_SCRATCH_COMMAND))
        .join(test_result_file(MOST_TESTS, MOST_TESTS))
}

/// The longest path among `outputs`, the records kept beside each, the
/// longest partial file a record is written to in each one's directory,
/// and a test run's longest `scratch` file that is over 259 characters (UTF-16
/// units), the most Windows holds whatever `LongPathsEnabled` says
/// (`build.md`, "Output directory"); `None` when everything fits. A
/// directory's own limit, 247, needs no check: a record is its output's
/// name with 12 characters added, so with the separator and at least one
/// character of the name it is at least 14 characters longer than its
/// directory.
fn too_long<'a>(
    outputs: impl IntoIterator<Item = &'a Path>,
    scratch: Option<PathBuf>,
) -> Option<BuildError> {
    const LIMIT: usize = 259;
    outputs
        .into_iter()
        .flat_map(|output| {
            let [state, printed] = crate::state::kept_beside(output);
            let partial = crate::state::longest_partial(output);
            [output.to_owned(), state, printed, partial]
        })
        .chain(scratch)
        .map(|path| (path.to_string_lossy().encode_utf16().count(), path))
        .filter(|(length, _)| *length > LIMIT)
        .max_by_key(|(length, _)| *length)
        .map(|(length, path)| BuildError::PathTooLong { path, length })
}

/// The executable `cuno run` runs: the one `bin` names, compared as `case`
/// compares the names classification found unique
/// (`docs/en/specs/commands.md`, "`cuno run`"), or the only one. A library
/// with no executable builds, and has nothing to run: that is
/// [`BuildError::NoExecutable`], naming `default`, the entry file looked
/// for (`project-layout.md`, "Libraries").
fn choose<'a>(
    bins: &'a [Bin],
    bin: Option<&str>,
    default: &str,
    case: NameCase,
) -> Result<&'a Bin, BuildError> {
    if bins.is_empty() {
        return Err(BuildError::NoExecutable {
            default: default.to_owned(),
        });
    }
    let available = || {
        bins.iter()
            .map(|b| b.name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    };
    match (bin, bins) {
        (Some(name), _) => bins
            .iter()
            .find(|b| case.same(&b.name, name))
            .ok_or_else(|| BuildError::NoSuchBin {
                name: name.to_owned(),
                available: available(),
            }),
        (None, [only]) => Ok(only),
        (None, [_, _, ..]) => Err(BuildError::SeveralBins {
            available: available(),
        }),
        (None, []) => unreachable!("no executable is refused above"),
    }
}

/// A step's command as `-v` shows it: the program and its arguments,
/// each quoted when it holds a space.
fn command_line(step: &Step) -> String {
    // Quoted as the Windows command line reads it back: an argument with a
    // space, a tab or a quote, or an empty one, in quotes, with each quote
    // escaped and the backslashes before it doubled.
    let quote = |s: &OsStr| {
        let s = s.to_string_lossy();
        if !s.is_empty() && !s.contains([' ', '\t', '"']) {
            return s.into_owned();
        }
        let mut quoted = String::from('"');
        let mut backslashes = 0;
        for c in s.chars() {
            match c {
                '\\' => backslashes += 1,
                '"' => {
                    quoted.push_str(&"\\".repeat(backslashes * 2 + 1));
                    backslashes = 0;
                }
                _ => {
                    quoted.push_str(&"\\".repeat(backslashes));
                    backslashes = 0;
                }
            }
            if c != '\\' {
                quoted.push(c);
            }
        }
        quoted.push_str(&"\\".repeat(backslashes * 2));
        quoted.push('"');
        quoted
    };
    // As it runs: the color flags first (`commands.md`, "Format").
    std::iter::once(quote(step.program.as_os_str()))
        .chain(step.color.iter().chain(step.run_args()).map(|a| quote(a)))
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {

    /// A recipe's build directory is measured in UTF-16 units and only on
    /// Windows: 150 units pass and 151 do not, whatever bytes they take in
    /// UTF-8, and a character outside the BMP counts twice.
    ///
    /// Mutation: count bytes or chars, check on every host, or move the
    /// limit; this test fails.
    #[test]
    fn a_recipe_build_directory_is_measured_as_windows_counts() {
        let dir = |text: String| PathBuf::from(format!("C:/{text}"));
        let too_deep = |path: &PathBuf, host| recipe_too_deep("mini", path, host).is_some();
        // "C:/" is 3 units.
        let ascii_151 = dir("a".repeat(148));
        assert!(!too_deep(&dir("a".repeat(147)), HostOs::Windows));
        assert!(too_deep(&ascii_151, HostOs::Windows));
        // 150 units, 444 bytes.
        assert!(!too_deep(&dir("\u{65e5}".repeat(147)), HostOs::Windows));
        // Outside the BMP: 74 characters are 148 units, 151 with "C:/".
        assert!(too_deep(&dir("\u{1f600}".repeat(74)), HostOs::Windows));
        assert!(!too_deep(
            &dir("\u{1f600}".repeat(73) + "a"),
            HostOs::Windows
        ));
        assert!(!too_deep(&ascii_151, HostOs::Linux));
        match recipe_too_deep("mini", &ascii_151, HostOs::Windows) {
            Some(BuildError::RecipeBuildTooDeep { name, dir, length }) => {
                assert_eq!((name.as_str(), dir, length), ("mini", ascii_151, 151));
            }
            other => panic!("{other:?}"),
        }
    }
    use super::*;
    use cuno_core::Verbosity;

    /// A writer a test reads back after the shell wrote to it.
    #[derive(Clone, Default)]
    struct Screen(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);

    impl std::io::Write for Screen {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().write(buf)
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// The progress line a recipe's steps give: `configure` when its
    /// configure starts, `build` when its build starts, Ninja's count and
    /// `install` from that step's lines (not the configure's), gone once
    /// built; a failed configure leaves too (`docs/en/specs/dependencies.md`,
    /// "Fetching and the cache").
    ///
    /// Mutation: name the configure `build`, read the configure's lines,
    /// keep a recipe whose configure failed, or keep one built; this test
    /// fails.
    #[test]
    fn a_recipe_s_steps_move_its_progress() {
        use crate::graph::{RecipeProgress, RecipeStage};
        let screen = Screen::default();
        let env = Env::from_pairs(std::iter::empty(), cuno_core::NameCase::Sensitive);
        let mut shell = Shell::new(
            Box::new(screen.clone()),
            Some(cuno_core::ColorChoice::Never),
            &env,
            true,
        );
        shell.set_width(Some(200));
        let step = |name: &str, stage| Step {
            kind: StepKind::Recipe {
                also: Vec::new(),
                clean: Vec::new(),
                stand_ins: Vec::new(),
                progress: Some(RecipeProgress {
                    name: name.to_owned(),
                    stage,
                }),
            },
            program: PathBuf::from("cmake"),
            args: Vec::new(),
            output: PathBuf::new(),
            after: Vec::new(),
            echo: None,
            headers: None,
            reads: Vec::new(),
            searched: Vec::new(),
            looked_for: Vec::new(),
            color: Vec::new(),
            takes_color: false,
            dependency: Vec::new(),
        };
        let ok = exec::Output {
            success: true,
            stdout: Vec::new(),
            stderr: Vec::new(),
        };
        let failed = exec::Output {
            success: false,
            ..ok.clone()
        };
        let configure = step("sdl3", RecipeStage::Configure);
        let build = step("sdl3", RecipeStage::BuildAndInstall);
        let other = step("glfw", RecipeStage::Configure);
        let mut progress = cuno_core::progress::Progress::default();
        let mut last = |event: Event<'_>, progress: &mut cuno_core::progress::Progress| {
            show_progress(progress, &mut shell, &event);
            progress.line()
        };
        let line = |s: &str| Some(s.to_owned());
        assert_eq!(
            last(Event::Started(&configure), &mut progress),
            line("    Building sdl3 [configure]")
        );
        // A configure's own lines are not Ninja's.
        assert_eq!(
            last(Event::Line(&configure, b"[1/2] x\n"), &mut progress),
            line("    Building sdl3 [configure]")
        );
        assert_eq!(
            last(Event::Finished(&configure, &ok), &mut progress),
            line("    Building sdl3 [configure]")
        );
        assert_eq!(
            last(Event::Started(&build), &mut progress),
            line("    Building sdl3 [build]")
        );
        assert_eq!(
            last(Event::Line(&build, b"[120/340] y\n"), &mut progress),
            line("    Building sdl3 [build 120/340]")
        );
        assert_eq!(
            last(Event::Started(&other), &mut progress),
            line("    Building sdl3 [build 120/340], glfw [configure]")
        );
        assert_eq!(
            last(Event::Finished(&other, &failed), &mut progress),
            line("    Building sdl3 [build 120/340]")
        );
        assert_eq!(
            last(
                Event::Line(&build, b"-- Install configuration: x\n"),
                &mut progress
            ),
            line("    Building sdl3 [install]")
        );
        assert_eq!(last(Event::Finished(&build, &ok), &mut progress), None);
        drop(last);
        let text = String::from_utf8(screen.0.lock().unwrap().clone()).unwrap();
        assert!(text.ends_with("\r\x1b[K"), "{text:?}");
    }

    /// A recipe's build in the cuno home whose claim cannot be written is
    /// the cuno home's error, naming the file that could not be written
    /// (`docs/en/specs/dependencies.md`, "Fetching and the cache").
    ///
    /// Mutation: give the claim its own error again, or name the build's
    /// directory instead of the file; this test fails.
    #[test]
    fn a_claim_that_cannot_be_written_names_its_file_in_the_cuno_home() {
        let home = tempfile::tempdir().unwrap();
        let dir = home.path().join("x");
        // Where the claim is written first, taken by a directory.
        let written = home.path().join(format!("x.id.tmp-{}", std::process::id()));
        std::fs::create_dir(&written).unwrap();
        let refused = claim_recipe_home(&dir, "key").unwrap_err();
        let BuildError::HomeUnwritable(e) = &refused else {
            panic!("{refused:?}");
        };
        assert_eq!(e.path, written);
        assert!(
            refused.to_string().contains("in the cuno home: "),
            "{refused}"
        );
    }

    fn shown(program: &str, args: &[&str]) -> String {
        command_line(&Step {
            kind: StepKind::Link { bin: "app".into() },
            program: program.into(),
            args: args.iter().map(OsString::from).collect(),
            output: PathBuf::new(),
            after: Vec::new(),
            echo: None,
            headers: None,
            reads: Vec::new(),
            searched: Vec::new(),
            looked_for: Vec::new(),
            color: Vec::new(),
            takes_color: false,
            dependency: Vec::new(),
        })
    }

    /// `-v` shows each argument as the Windows command line would read it
    /// back: plain when it can be, otherwise quoted with its quotes escaped
    /// and the backslashes before a quote doubled.
    ///
    /// Mutation: quote only on a space, leave inner quotes as they are, or
    /// drop an empty argument; this test fails.
    #[test]
    fn verbose_quotes_as_the_command_line_reads() {
        assert_eq!(shown("cl.exe", &["/c", "a.cpp"]), "cl.exe /c a.cpp");
        assert_eq!(
            shown(r"C:\Program Files\cl.exe", &[r#"/DGREETING="hi there""#]),
            r#""C:\Program Files\cl.exe" "/DGREETING=\"hi there\"""#
        );
        assert_eq!(shown("x", &[r"C:\a b\"]), r#"x "C:\a b\\""#);
        assert_eq!(shown("x", &["a\tb", ""]), "x \"a\tb\" \"\"");
    }

    use std::io::{self, Write};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use cuno_core::NameCase;
    use cuno_core::paths;
    use cuno_manifest::Manifest;
    use cuno_toolchain::Version;
    use cuno_toolchain::compiler::CompilerKind;

    use crate::exec::Output;
    use crate::input::tests::BUNDLED;

    /// Stands in for clang: writes each step's output, and a compile's
    /// dependency file naming its source, and fails when told to. It notes
    /// whether compile_commands.json was there when the first step ran, and
    /// how many steps ran at once.
    #[derive(Default)]
    struct Fake {
        runs: AtomicUsize,
        fail: AtomicBool,
        compdb_first: Mutex<Option<bool>>,
        running: AtomicUsize,
        most: AtomicUsize,
        hold: Duration,
        compiles: Mutex<Vec<Vec<OsString>>>,
    }

    impl Spawner for Fake {
        fn run(&self, step: &Step, _env: &Env, cwd: &Path) -> io::Result<Output> {
            self.runs.fetch_add(1, Ordering::SeqCst);
            if matches!(step.kind, StepKind::Compile { .. }) {
                self.compiles.lock().unwrap().push(step.args.clone());
            }
            self.compdb_first
                .lock()
                .unwrap()
                .get_or_insert_with(|| cwd.join(compdb::FILE).is_file());
            let now = self.running.fetch_add(1, Ordering::SeqCst) + 1;
            self.most.fetch_max(now, Ordering::SeqCst);
            std::thread::sleep(self.hold);
            self.running.fetch_sub(1, Ordering::SeqCst);
            std::fs::create_dir_all(step.output.parent().unwrap())?;
            std::fs::write(&step.output, "out")?;
            if let (Some(headers), StepKind::Compile { source }) = (&step.headers, &step.kind) {
                std::fs::write(headers.file(), format!("out: {}\n", source.display()))?;
            }
            Ok(Output {
                success: !self.fail.load(Ordering::SeqCst),
                stdout: Vec::new(),
                stderr: Vec::new(),
            })
        }
    }

    /// What a shell wrote, for reading back.
    #[derive(Clone, Default)]
    struct Captured(Arc<Mutex<Vec<u8>>>);

    impl Write for Captured {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl Captured {
        fn text(&self) -> String {
            String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
        }
    }

    /// A package of `src/main.cpp` and the `sources` named besides it, with
    /// `extra` appended to its `Cuno.toml`, dated an hour back so a build
    /// may record it (`build.md`, "Deciding what changed").
    fn package_with(extra: &str, sources: &[&str]) -> (tempfile::TempDir, Manifest) {
        let root = tempfile::tempdir().unwrap();
        for name in std::iter::once("main.cpp").chain(sources.iter().copied()) {
            let source = root.path().join("src").join(name);
            std::fs::create_dir_all(source.parent().unwrap()).unwrap();
            std::fs::write(&source, "int x;\n").unwrap();
            std::fs::File::options()
                .write(true)
                .open(&source)
                .unwrap()
                .set_modified(std::time::SystemTime::now() - Duration::from_secs(3600))
                .unwrap();
        }
        let toml = format!("[package]\nname = \"app\"\nversion = \"0.1.0\"\n{extra}");
        let manifest =
            cuno_manifest::parse_manifest(&toml, &root.path().join("Cuno.toml"), root.path())
                .unwrap()
                .value;
        (root, manifest)
    }

    /// A Clang without a toolset, as the plan's tests build with; leaked,
    /// since a test's `Toolchain` borrows it for the whole test.
    fn clang(version: Version) -> &'static Selected {
        Box::leak(Box::new(Selected {
            kind: CompilerKind::Clang,
            executable: PathBuf::from("clang.exe"),
            version,
            msvc: None,
            source: cuno_toolchain::select::Source::CommandLine,
        }))
    }

    fn package() -> (tempfile::TempDir, Manifest) {
        package_with("", &[])
    }

    /// How a test runs a build.
    struct Options<'a> {
        goal: Goal<'a>,
        profile: Profile,
        jobs: usize,
        verbose: bool,
        quiet: bool,
        /// How long ago the command started.
        ago: Duration,
    }

    impl Default for Options<'_> {
        fn default() -> Self {
            Options {
                goal: Goal::Build,
                profile: Profile::Dev,
                jobs: 1,
                verbose: false,
                quiet: true,
                ago: Duration::ZERO,
            }
        }
    }

    /// Builds the package at `root` with `fake`, returning the result and
    /// what the shell printed, uncolored.
    fn build_with(
        root: &Path,
        manifest: &Manifest,
        fake: &Fake,
        options: Options<'_>,
    ) -> (Result<Built, BuildError>, String) {
        let env = Env::from_pairs([], NameCase::Insensitive);
        let version = Version::find_in("22.1.8").unwrap();
        let target = root.join("target");
        let package = ResolvedPackage::new(root, manifest.clone());
        let request = Request {
            package: &package,
            target_dir: &cuno_manifest::OutputDir::for_tests(&target),
            profile: options.profile,
            goal: options.goal,
            host: HostOs::Windows,
            target: Target::native(HostOs::Windows).unwrap(),
            bundled: Path::new(BUNDLED),
            jobs: options.jobs,
            started: Instant::now() - options.ago,
            toolchain: Toolchain {
                selected: clang(version),
                env: &env,
                include: Vec::new(),
                identity: vec![OsString::from("22.1.8")],
            },
            spawner: fake,
            sources: &std::collections::BTreeMap::new(),
        };
        let out = Captured::default();
        let mut shell = Shell::new(Box::new(out.clone()), None, &env, false);
        shell.set_verbosity(if options.quiet {
            Verbosity::Quiet
        } else if options.verbose {
            Verbosity::Verbose
        } else {
            Verbosity::Normal
        });
        let result = build(&request, &mut shell);
        (result, out.text())
    }

    fn run(
        root: &Path,
        manifest: &Manifest,
        goal: Goal<'_>,
        fake: &Fake,
    ) -> Result<Built, BuildError> {
        let options = Options {
            goal,
            ..Options::default()
        };
        build_with(root, manifest, fake, options).0
    }

    /// `package`'s build planned for `target` on a Windows host, nothing
    /// run.
    fn planned_for(package: &ResolvedPackage, target: Target) -> Planned {
        planned_with(package, target, Env::from_pairs([], NameCase::Insensitive))
    }

    /// A shared recipe planned for Windows with GCC names, for each of its
    /// libraries, the files `ld` would take for `-l<name>` in place of
    /// `lib<name>.dll.a`, in `ld`'s order, in the install's `lib`; with
    /// another compiler (Clang, MSVC, clang-cl), on Linux, or for a static
    /// recipe, none (`docs/en/specs/dependencies.md`, "Building").
    ///
    /// Mutation: give no stand-ins to GCC, give them to another compiler,
    /// to Linux or to a static recipe, look in another directory, change
    /// their order, or name only the first library's; this test fails.
    #[test]
    fn a_mingw_recipe_names_what_stands_in_for_its_import_library() {
        let windows = Target::native(HostOs::Windows).unwrap();
        let gcc: &'static Selected = Box::leak(Box::new(Selected {
            kind: CompilerKind::Gcc,
            executable: PathBuf::from("gcc.exe"),
            version: Version::find_in("14.2.0").unwrap(),
            msvc: None,
            source: cuno_toolchain::select::Source::CommandLine,
        }));
        let selected = |kind, exe: &str| -> &'static Selected {
            Box::leak(Box::new(Selected {
                kind,
                executable: PathBuf::from(exe),
                version: Version::find_in("19.40.0").unwrap(),
                msvc: None,
                source: cuno_toolchain::select::Source::CommandLine,
            }))
        };
        let stand_ins_on = |target: Target, kind: &str, selected: &'static Selected| {
            let (root, manifest) = package();
            let (recipes, mut lib) = package_with(&format!("[lib]\nkind = \"{kind}\"\n"), &[]);
            lib.package.name = "g".into();
            let mut lib = ResolvedPackage::new(recipes.path(), lib);
            lib.kind = PackageKind::Recipe(Box::new(RecipeBuild {
                source: recipes.path().join("source"),
                editable: false,
                dir: recipes.path().join("recipes/g"),
                builds: recipes.path().join("builds"),
                options: Default::default(),
                links: vec!["g3dll".to_owned(), "h".to_owned()],
                features: Vec::new(),
                cmake: PathBuf::from("H/tools/cmake-4.5.1/cmake.exe"),
                ninja: PathBuf::from("H/tools/ninja-1.13.2/ninja.exe"),
            }));
            let mut app = ResolvedPackage::new(root.path(), manifest);
            app.dependencies.push(std::sync::Arc::new(lib));
            let env = Env::from_pairs([], NameCase::Insensitive);
            let planned = planned_by(&app, target, env, selected);
            // Each as `<directory>/<file>`, the directory being the install's.
            let names = |paths: &[PathBuf]| -> Vec<String> {
                paths
                    .iter()
                    .map(|p| {
                        let dir = p.parent().unwrap().file_name().unwrap().to_string_lossy();
                        format!("{dir}/{}", p.file_name().unwrap().to_string_lossy())
                    })
                    .collect()
            };
            (planned.graph.steps.iter())
                .filter_map(|s| match &s.kind {
                    StepKind::Recipe { stand_ins, .. } => Some(stand_ins.clone()),
                    _ => None,
                })
                .flatten()
                .map(|(expected, others)| (names(&[expected])[0].clone(), names(&others)))
                .collect::<Vec<_>>()
        };
        let stand_ins = |kind: &str, selected| stand_ins_on(windows, kind, selected);
        let mingw = stand_ins("shared", gcc);
        assert_eq!(
            mingw[0],
            (
                "lib/libg3dll.dll.a".to_owned(),
                [
                    "lib/g3dll.dll.a",
                    "lib/libg3dll.a",
                    "lib/g3dll.lib",
                    "lib/libg3dll.lib",
                    "lib/libg3dll.dll",
                    "lib/g3dll.dll"
                ]
                .map(str::to_owned)
                .to_vec()
            )
        );
        assert_eq!(mingw[1].0, "lib/libh.dll.a");
        assert_eq!(mingw.len(), 2);
        assert_eq!(stand_ins("static", gcc), []);
        for other in [
            clang(Version::find_in("22.1.8").unwrap()),
            selected(CompilerKind::Msvc, "cl.exe"),
            selected(CompilerKind::ClangCl, "clang-cl.exe"),
        ] {
            assert_eq!(stand_ins("shared", other), [], "{:?}", other.kind);
        }
        let linux = Target::native(HostOs::Linux).unwrap();
        assert_eq!(stand_ins_on(linux, "shared", gcc), []);
    }

    /// On Windows an editable recipe's copy reads the DLLs its install
    /// left, by their own names and in order, so an edit that changes only
    /// a DLL's body copies it again: a DLL named otherwise than its link
    /// (GLFW's `glfw3.dll` for `glfw3dll`) is read, not the name the link
    /// would give, and only DLLs, of either case. On Linux, where the
    /// shared library is the file linked, it reads none.
    ///
    /// Mutation: read the names the links give whatever was installed,
    /// read every file or only lower-case `.dll`, leave them unsorted, or
    /// read on Linux; this test fails.
    #[test]
    fn an_editable_recipe_s_copy_reads_the_dlls_its_install_left() {
        let windows = Target::native(HostOs::Windows).unwrap();
        let (root, manifest) = package();
        let (recipes, mut lib) = package_with("[lib]\nkind = \"shared\"\n", &[]);
        lib.package.name = "g".into();
        let mut lib = ResolvedPackage::new(recipes.path(), lib);
        lib.kind = PackageKind::Recipe(Box::new(RecipeBuild {
            source: recipes.path().join("source"),
            editable: true,
            dir: recipes.path().join("recipes/g"),
            builds: recipes.path().join("builds"),
            options: Default::default(),
            links: vec!["g3dll".to_owned()],
            features: Vec::new(),
            cmake: PathBuf::from("H/tools/cmake-4.5.1/cmake.exe"),
            ninja: PathBuf::from("H/tools/ninja-1.13.2/ninja.exe"),
        }));
        let mut app = ResolvedPackage::new(root.path(), manifest);
        app.dependencies.push(std::sync::Arc::new(lib));
        let copy_reads = |planned: &Planned| -> Vec<PathBuf> {
            let recipe_steps: Vec<&Step> = (planned.graph.steps.iter())
                .filter(|s| matches!(s.kind, StepKind::Recipe { .. }))
                .collect();
            recipe_steps.last().expect("the copy step").reads.clone()
        };
        let first = planned_for(&app, windows);
        // Before any install: the name the link gives.
        let before = copy_reads(&first);
        assert_eq!(before.len(), 1);
        assert!(before[0].ends_with("bin/g3dll.dll"), "{before:?}");
        let bin = before[0].parent().unwrap().to_path_buf();
        std::fs::create_dir_all(&bin).unwrap();
        // Beside a file that is no DLL; NTFS lists `b.dll` before `C.DLL`,
        // which sort the other way by their bytes.
        for file in ["b.dll", "C.DLL", "g3.pdb"] {
            std::fs::write(bin.join(file), "x").unwrap();
        }
        let after = copy_reads(&planned_for(&app, windows));
        assert_eq!(after, [bin.join("C.DLL"), bin.join("b.dll")]);
        let linux = Target::native(HostOs::Linux).unwrap();
        assert_eq!(copy_reads(&planned_for(&app, linux)), Vec::<PathBuf>::new());
    }

    /// [`planned_for`] with `env` as the toolchain's environment.
    fn planned_with(package: &ResolvedPackage, target: Target, env: Env) -> Planned {
        planned_by(
            package,
            target,
            env,
            clang(Version::find_in("22.1.8").unwrap()),
        )
    }

    /// [`planned_with`] by the compiler `selected`.
    fn planned_by(
        package: &ResolvedPackage,
        target: Target,
        env: Env,
        selected: &'static Selected,
    ) -> Planned {
        let fake = Fake::default();
        let request = Request {
            package,
            target_dir: &cuno_manifest::OutputDir::for_tests(package.root().join("target")),
            profile: Profile::Dev,
            goal: Goal::Build,
            host: HostOs::Windows,
            target,
            bundled: Path::new(BUNDLED),
            jobs: 1,
            started: Instant::now(),
            toolchain: Toolchain {
                selected,
                env: &env,
                include: Vec::new(),
                identity: Vec::new(),
            },
            spawner: &fake,
            sources: &std::collections::BTreeMap::new(),
        };
        let mut shell = Shell::new(Box::new(Captured::default()), None, &env, false);
        match plan(&request, &mut shell) {
            Ok(planned) => planned,
            Err(e) => panic!("{e}"),
        }
    }

    /// For a Linux target, a package links a shared dependency, one cuno
    /// builds or one a recipe installs, through the `.so` itself, having no
    /// import library to take (`docs/en/specs/build.md`, "Output").
    ///
    /// Mutation: in `plan_dependency` or `plan_recipe`, take the import
    /// library or nothing (`unwrap_or_default()`) for a shared library
    /// without one; this test fails.
    #[test]
    fn a_linux_dependent_links_a_shared_dependency_s_so() {
        let (root, manifest) = package();
        let (dir, geo) = package_with("[lib]\nkind = \"shared\"\n", &["geo.cpp"]);
        let mut geo = ResolvedPackage::new(dir.path(), geo);
        geo.manifest.package.name = "geo".into();
        let mut app = ResolvedPackage::new(root.path(), manifest);
        app.dependencies.push(std::sync::Arc::new(geo));
        let (recipes, mini) = package_with("[lib]\nkind = \"shared\"\n", &[]);
        let mut mini = ResolvedPackage::new(recipes.path(), mini);
        mini.manifest.package.name = "mini".into();
        mini.kind = PackageKind::Recipe(Box::new(RecipeBuild {
            source: recipes.path().join("source"),
            editable: false,
            dir: recipes.path().join("recipes/mini"),
            builds: recipes.path().join("builds"),
            options: Default::default(),
            links: vec!["mini".to_owned()],
            features: Vec::new(),
            cmake: PathBuf::from("H/tools/cmake-4.5.1/cmake.exe"),
            ninja: PathBuf::from("H/tools/ninja-1.13.2/ninja.exe"),
        }));
        app.dependencies.push(std::sync::Arc::new(mini));
        let planned = planned_for(&app, Target::native(HostOs::Linux).unwrap());
        let so = root.path().join("target/debug/libgeo.so");
        let shared = (planned.graph.steps.iter())
            .find(|s| matches!(s.kind, StepKind::LinkShared { .. }))
            .unwrap();
        assert_eq!(paths::lexical(&shared.output), so);
        let link = (planned.graph.steps.iter())
            .find(|s| matches!(&s.kind, StepKind::Link { .. }))
            .unwrap();
        let installed = recipes.path().join("recipes/mini/install/lib/libmini.so");
        for file in [so, installed] {
            assert!(
                link.args
                    .iter()
                    .any(|a| paths::lexical(Path::new(a)) == file),
                "{file:?} in {:?}",
                link.args
            );
        }
    }

    /// For a Linux target, the `*.so` and `*.so.*` a recipe installed in
    /// `install/lib` are put beside the executables, a link as the file it
    /// leads to and each with its original's time, and nothing else is
    /// (`docs/en/specs/build.md`, "Output"); for a Windows target, the
    /// DLLs of `install/bin`.
    ///
    /// Mutation: read `install/bin` on Linux, take only `*.so` (or every
    /// file), or keep the copy's own time; this test fails.
    #[cfg(unix)]
    #[test]
    fn a_linux_recipe_s_shared_libraries_are_put_beside_the_executables() {
        let (root, manifest) = package();
        let mut app = ResolvedPackage::new(root.path(), manifest);
        let (recipes, mini) = package_with("[lib]\nkind = \"shared\"\n", &[]);
        let mut mini = ResolvedPackage::new(recipes.path(), mini);
        mini.kind = PackageKind::Recipe(Box::new(RecipeBuild {
            source: recipes.path().join("source"),
            editable: false,
            dir: recipes.path().join("recipes/mini"),
            builds: recipes.path().join("builds"),
            options: Default::default(),
            links: vec!["mini".to_owned()],
            features: Vec::new(),
            cmake: PathBuf::from("H/tools/cmake-4.5.1/cmake"),
            ninja: PathBuf::from("H/tools/ninja-1.13.2/ninja"),
        }));
        let install = mini.recipe().unwrap().install_dir();
        std::fs::create_dir_all(install.join("lib")).unwrap();
        std::fs::create_dir_all(install.join("bin")).unwrap();
        std::fs::write(install.join("lib/libmini.so.1.2"), "so").unwrap();
        std::os::unix::fs::symlink("libmini.so.1.2", install.join("lib/libmini.so.1")).unwrap();
        std::os::unix::fs::symlink("libmini.so.1", install.join("lib/libmini.so")).unwrap();
        std::fs::write(install.join("lib/libmini.a"), "a").unwrap();
        std::fs::write(install.join("bin/libother.so"), "elsewhere").unwrap();
        let old = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000);
        std::fs::File::options()
            .write(true)
            .open(install.join("lib/libmini.so.1.2"))
            .unwrap()
            .set_modified(old)
            .unwrap();
        app.dependencies.push(std::sync::Arc::new(mini));
        let layout = Layout::new(
            &cuno_manifest::OutputDir::for_tests(root.path().join("target")),
            Profile::Dev,
            root.path(),
            HostOs::Linux,
            Target::native(HostOs::Linux).unwrap(),
        );
        place_recipe_shared_libraries(&app, &layout).unwrap();
        let mut placed: Vec<String> = std::fs::read_dir(layout.profile_dir())
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        placed.sort();
        assert_eq!(placed, ["libmini.so", "libmini.so.1", "libmini.so.1.2"]);
        for name in &placed {
            let path = layout.profile_dir().join(name);
            assert!(!path.is_symlink(), "{name} is a link");
            assert_eq!(std::fs::read_to_string(&path).unwrap(), "so");
            let modified = std::fs::metadata(&path).unwrap().modified().unwrap();
            assert_eq!(modified, old, "{name}");
        }
    }

    /// A package depending on a shared recipe library `mini`, its two
    /// directories, the recipe's install directory and a Linux layout.
    #[cfg(unix)]
    fn with_shared_recipe() -> ([tempfile::TempDir; 2], ResolvedPackage, PathBuf, Layout) {
        let (root, manifest) = package();
        let mut app = ResolvedPackage::new(root.path(), manifest);
        let (recipes, mini) = package_with("[lib]\nkind = \"shared\"\n", &[]);
        let mut mini = ResolvedPackage::new(recipes.path(), mini);
        mini.kind = PackageKind::Recipe(Box::new(RecipeBuild {
            source: recipes.path().join("source"),
            editable: false,
            dir: recipes.path().join("recipes/mini"),
            builds: recipes.path().join("builds"),
            options: Default::default(),
            links: vec!["mini".to_owned()],
            features: Vec::new(),
            cmake: PathBuf::from("H/tools/cmake-4.5.1/cmake"),
            ninja: PathBuf::from("H/tools/ninja-1.13.2/ninja"),
        }));
        let install = mini.recipe().unwrap().install_dir();
        std::fs::create_dir_all(install.join("lib")).unwrap();
        app.dependencies.push(std::sync::Arc::new(mini));
        let layout = Layout::new(
            &cuno_manifest::OutputDir::for_tests(root.path().join("target")),
            Profile::Dev,
            root.path(),
            HostOs::Linux,
            Target::native(HostOs::Linux).unwrap(),
        );
        ([root, recipes], app, install, layout)
    }

    /// Writes `contents` to `path` as a read-only file (`0444`) of time
    /// `seconds` since the epoch, as an installed library may be.
    #[cfg(unix)]
    fn read_only(path: &Path, contents: &str, seconds: u64) -> std::time::SystemTime {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::remove_file(path);
        std::fs::write(path, contents).unwrap();
        let time = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(seconds);
        std::fs::File::open(path)
            .unwrap()
            .set_modified(time)
            .unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o444)).unwrap();
        time
    }

    /// A recipe's read-only `.so` is placed, its copy read-only too and
    /// with the original's time, and a second build leaves it alone.
    ///
    /// Mutation: set the copy's time through a handle opened for writing;
    /// this test fails.
    #[cfg(unix)]
    #[test]
    fn a_read_only_recipe_library_is_placed() {
        let (_dirs, app, install, layout) = with_shared_recipe();
        let old = read_only(&install.join("lib/libmini.so"), "so", 1_000_000);
        place_recipe_shared_libraries(&app, &layout).unwrap();
        let to = layout.beside_executables("libmini.so");
        assert_eq!(std::fs::read_to_string(&to).unwrap(), "so");
        let placed = std::fs::metadata(&to).unwrap();
        assert!(placed.permissions().readonly());
        assert_eq!(placed.modified().unwrap(), old);
        place_recipe_shared_libraries(&app, &layout).unwrap();
    }

    /// A recipe's `.so` that changed is copied again over its read-only
    /// copy from an earlier build.
    ///
    /// Mutation: copy over the old copy without removing it first; this
    /// test fails.
    #[cfg(unix)]
    #[test]
    fn a_read_only_copy_is_replaced_when_its_library_changes() {
        let (_dirs, app, install, layout) = with_shared_recipe();
        let from = install.join("lib/libmini.so");
        read_only(&from, "so", 1_000_000);
        place_recipe_shared_libraries(&app, &layout).unwrap();
        let new = read_only(&from, "so, rebuilt", 2_000_000);
        place_recipe_shared_libraries(&app, &layout).unwrap();
        let to = layout.beside_executables("libmini.so");
        assert_eq!(std::fs::read_to_string(&to).unwrap(), "so, rebuilt");
        assert_eq!(std::fs::metadata(&to).unwrap().modified().unwrap(), new);
    }

    /// A recipe built for a Linux target tells CMake no compiler target:
    /// the compiler's default is the one cuno builds for, where a Windows
    /// target's Clang is told the MSVC one.
    ///
    /// Mutation: in `plan_recipe`, pass a Windows target to
    /// `cmake_compiler`; this test fails.
    #[test]
    fn a_linux_recipe_tells_cmake_no_compiler_target() {
        let (root, manifest) = package();
        let (recipes, mini) = package_with("[lib]\nkind = \"static\"\n", &[]);
        let mut mini = ResolvedPackage::new(recipes.path(), mini);
        mini.manifest.package.name = "mini".into();
        mini.kind = PackageKind::Recipe(Box::new(RecipeBuild {
            source: recipes.path().join("source"),
            editable: false,
            dir: recipes.path().join("recipes/mini"),
            builds: recipes.path().join("builds"),
            options: Default::default(),
            links: vec!["mini".to_owned()],
            features: Vec::new(),
            cmake: PathBuf::from("H/tools/cmake-4.5.1/cmake.exe"),
            ninja: PathBuf::from("H/tools/ninja-1.13.2/ninja.exe"),
        }));
        let mut app = ResolvedPackage::new(root.path(), manifest);
        app.dependencies.push(std::sync::Arc::new(mini));
        let told = |target| -> Vec<String> {
            let planned = planned_for(&app, target);
            (planned.graph.steps.iter())
                .filter(|s| matches!(s.kind, StepKind::Recipe { .. }))
                .flat_map(|s| s.args.iter().map(|a| a.to_string_lossy().into_owned()))
                .filter(|a| a.contains("_COMPILER_TARGET="))
                .collect()
        };
        assert_eq!(
            told(Target::native(HostOs::Linux).unwrap()),
            Vec::<String>::new()
        );
        assert_eq!(
            told(Target::native(HostOs::Windows).unwrap()),
            [
                "-DCMAKE_C_COMPILER_TARGET=x86_64-pc-windows-msvc",
                "-DCMAKE_CXX_COMPILER_TARGET=x86_64-pc-windows-msvc",
            ]
        );
    }

    /// Every link that takes an installed library, the program's, the
    /// package's own shared library and a dependency's, is given the run
    /// directories `cuno_deps` set on it, each once though two libraries
    /// of one SDK share one; a package's own `lib-dirs` are not
    /// (`docs/en/specs/dependencies.md`, "System libraries (Vulkan SDK,
    /// etc.)"). Which packages have run directories is `cuno_deps`'s
    /// (`an_installed_library_s_package_links_what_its_os_table_says`), and
    /// how each format's link records them is `flags::link`'s
    /// (`a_link_records_where_installed_libraries_are`); the plan here is
    /// for macOS, and Linux's takes the same.
    ///
    /// Mutation: in `link_inputs`, take every dependency's `lib-dirs`
    /// instead, none, or record a directory twice; give the shared
    /// library's link (`graph::plan`) or a dependency's (`plan_dependency`)
    /// no run directories; this test fails.
    #[test]
    fn a_link_records_only_installed_libraries_run_dirs() {
        let (root, manifest) = package_with("[lib]\nkind = \"shared\"\n", &["body.cpp"]);
        // An installed library has run directories, as `cuno_deps` gives
        // one a variable named; the others have `lib-dirs` alone.
        let dependency = |name: &str, lib: &str, installed: bool| {
            let (dir, mut found) = package_with("[lib]\nkind = \"header-only\"\n", &[]);
            found.package.name = name.into();
            found.build.lib_dirs = Some(vec![PathBuf::from(lib)]);
            let mut resolved = ResolvedPackage::new(dir.path(), found);
            resolved.kind = if installed {
                PackageKind::Installed
            } else {
                PackageKind::Sources
            };
            if installed {
                resolved.run_dirs = vec![PathBuf::from(lib)];
            }
            (dir, resolved)
        };
        // Two installed libraries in one SDK, as Vulkan and shaderc are.
        let (_sdk_dir, sdk) = dependency("sdk", "/opt/sdk/lib", true);
        let (_shader_dir, shader) = dependency("shader", "/opt/sdk/lib", true);
        let (_own_dir, own) = dependency("own", "/opt/own/lib", false);
        let sdk = std::sync::Arc::new(sdk);
        // A shared library of a package cuno builds, linking the SDK itself.
        let (mid_dir, mut mid) = package_with("[lib]\nkind = \"shared\"\n", &["mid.cpp"]);
        mid.package.name = "mid".into();
        let mut mid = ResolvedPackage::new(mid_dir.path(), mid);
        mid.dependencies.push(sdk.clone());
        let mut app = ResolvedPackage::new(root.path(), manifest);
        app.dependencies.push(sdk);
        for d in [shader, own, mid] {
            app.dependencies.push(std::sync::Arc::new(d));
        }
        let planned = planned_for(&app, Target::native(HostOs::Macos).unwrap());
        let links: Vec<&Step> = (planned.graph.steps.iter())
            .filter(|s| matches!(s.kind, StepKind::Link { .. } | StepKind::LinkShared { .. }))
            .collect();
        // The program, the package's own library and `mid`'s.
        assert!(links.len() >= 3, "{links:?}");
        assert!(
            links.iter().any(|s| s.kind
                == StepKind::LinkShared {
                    lib: "mid".into(),
                    import: None
                }),
            "{links:?}"
        );
        for link in links {
            let args: Vec<String> = link
                .args
                .iter()
                .map(|a| a.to_string_lossy().into_owned())
                .collect();
            let recorded: Vec<&str> = args
                .windows(4)
                .filter(|w| w[0] == "-Xlinker" && w[1] == "-rpath" && w[2] == "-Xlinker")
                .map(|w| w[3].as_str())
                .collect();
            assert_eq!(recorded, ["/opt/sdk/lib"], "{:?}: {args:?}", link.kind);
        }
    }

    /// A recipe built for macOS tells CMake arm64 and the SDK the build's
    /// environment names, a path with a space kept as one argument; other
    /// targets name neither (`docs/en/specs/dependencies.md`, "Building").
    ///
    /// Mutation: in `plan_recipe`, leave out `CMAKE_OSX_ARCHITECTURES` or
    /// `CMAKE_OSX_SYSROOT`, or pass them for a Linux target; this test
    /// fails.
    #[test]
    fn a_macos_recipe_tells_cmake_the_sdk_and_arm64() {
        let (root, manifest) = package();
        let (recipes, mini) = package_with("[lib]\nkind = \"static\"\n", &[]);
        let mut mini = ResolvedPackage::new(recipes.path(), mini);
        mini.manifest.package.name = "mini".into();
        mini.kind = PackageKind::Recipe(Box::new(RecipeBuild {
            source: recipes.path().join("source"),
            editable: false,
            dir: recipes.path().join("recipes/mini"),
            builds: recipes.path().join("builds"),
            options: Default::default(),
            links: vec!["mini".to_owned()],
            features: Vec::new(),
            cmake: PathBuf::from("H/tools/cmake-4.5.1/cmake"),
            ninja: PathBuf::from("H/tools/ninja-1.13.2/ninja"),
        }));
        let mut app = ResolvedPackage::new(root.path(), manifest);
        app.dependencies.push(std::sync::Arc::new(mini));
        let sdk = "/Apps/My SDK/MacOSX.sdk";
        let told = |target| -> Vec<String> {
            let env = Env::from_pairs([("SDKROOT".into(), sdk.into())], NameCase::Sensitive);
            let planned = planned_with(&app, target, env);
            (planned.graph.steps.iter())
                .filter(|s| matches!(s.kind, StepKind::Recipe { .. }))
                .flat_map(|s| s.args.iter().map(|a| a.to_string_lossy().into_owned()))
                .filter(|a| a.contains("_OSX_"))
                .collect()
        };
        assert_eq!(
            told(Target::native(HostOs::Macos).unwrap()),
            [
                "-DCMAKE_OSX_ARCHITECTURES=arm64".to_owned(),
                format!("-DCMAKE_OSX_SYSROOT={sdk}"),
            ]
        );
        assert_eq!(
            told(Target::native(HostOs::Linux).unwrap()),
            Vec::<String>::new()
        );
    }

    /// compile_commands.json for a Linux Clang carries the compile as it
    /// runs: no target and none of the include directories its
    /// environment gave, which a tool finds as the driver does.
    ///
    /// Mutation: in `compile_commands`, pass a Windows target to
    /// `ToolContext::of`; this test fails.
    #[test]
    fn a_linux_clang_s_compile_commands_name_no_target_or_include_list() {
        let (root, manifest) = package();
        let package = ResolvedPackage::new(root.path(), manifest);
        let env = Env::from_pairs([], NameCase::Insensitive);
        let tool = Toolchain {
            selected: clang(Version::find_in("18.1.3").unwrap()),
            env: &env,
            include: vec![
                PathBuf::from("/usr/include/c++/13"),
                PathBuf::from("/usr/include"),
            ],
            identity: Vec::new(),
        };
        write_compile_commands(
            &package,
            &cuno_manifest::OutputDir::for_tests(root.path().join("target")),
            HostOs::Windows,
            Target::native(HostOs::Linux).unwrap(),
            &tool,
            Path::new(BUNDLED),
        )
        .unwrap()
        .unwrap();
        let written = std::fs::read_to_string(root.path().join(compdb::FILE)).unwrap();
        assert!(written.contains("main.cpp"), "{written}");
        for absent in ["--target", "-nostdlibinc", "-idirafter", "/usr/include"] {
            assert!(!written.contains(absent), "{absent} in {written}");
        }
    }

    /// A Linux target's build runs the rules of `[platform.linux.build]`,
    /// and a Windows target's does not (`docs/en/specs/build.md`, "Custom
    /// rules").
    ///
    /// Mutation: in `plan`, read the rules of `Os::Windows` whatever the
    /// target; this test fails.
    #[test]
    fn a_linux_target_runs_the_linux_rules() {
        let (root, manifest) = package_with(
            "[[platform.linux.build.rule]]\n\
             inputs = [\"gen/*.x\"]\n\
             command = [\"tools/x\", \"{in}\"]\n\
             outputs = [\"{stem}.c\"]\n",
            &[],
        );
        for dir in ["gen", "tools"] {
            std::fs::create_dir_all(root.path().join(dir)).unwrap();
        }
        std::fs::write(root.path().join("gen/a.x"), "").unwrap();
        std::fs::write(root.path().join("tools/x"), "").unwrap();
        let package = ResolvedPackage::new(root.path(), manifest);
        let rules = |target| {
            (planned_for(&package, target).graph.steps.iter())
                .filter(|s| matches!(s.kind, StepKind::Rule { .. }))
                .count()
        };
        assert_eq!(rules(Target::native(HostOs::Linux).unwrap()), 1);
        assert_eq!(rules(Target::native(HostOs::Windows).unwrap()), 0);
    }

    /// compile_commands.json is written before anything runs, so a failed
    /// compile still leaves it current (`build.md`, "Output").
    ///
    /// Mutation: write compile_commands.json after the graph has run,
    /// whether before or after the failure returns; this test fails.
    #[test]
    fn compile_commands_are_written_before_anything_runs() {
        let (root, manifest) = package();
        let fake = Fake::default();
        fake.fail.store(true, Ordering::SeqCst);
        let result = run(root.path(), &manifest, Goal::Build, &fake);
        assert!(
            matches!(result, Err(BuildError::Failed { link: false, .. })),
            "{result:?}"
        );
        assert_eq!(*fake.compdb_first.lock().unwrap(), Some(true));
    }

    /// Every compile, and compile_commands.json, has cuno's bundled headers
    /// on the include path (`build.md`, "Default include paths").
    ///
    /// Mutation: drop `bundled` from either `compile_settings` call in
    /// `build`; this test fails.
    #[test]
    fn the_bundled_headers_are_on_every_include_path() {
        let (root, manifest) = package();
        let fake = Fake::default();
        run(root.path(), &manifest, Goal::Build, &fake).unwrap();
        let flag = OsString::from(format!("-I{BUNDLED}"));
        let compiles = fake.compiles.lock().unwrap();
        assert!(!compiles.is_empty());
        for args in compiles.iter() {
            assert!(args.contains(&flag), "{args:?}");
        }
        let compdb = std::fs::read_to_string(root.path().join(compdb::FILE)).unwrap();
        assert!(compdb.contains(&format!("-I{BUNDLED}")), "{compdb}");
    }

    /// A build runs against the records: what the last one did is not done
    /// again.
    ///
    /// Mutation: execute without the records; this test fails.
    #[test]
    fn a_second_build_with_nothing_changed_runs_nothing() {
        let (root, manifest) = package();
        let fake = Fake::default();
        run(root.path(), &manifest, Goal::Build, &fake).unwrap();
        let first = fake.runs.load(Ordering::SeqCst);
        assert_eq!(first, 2, "a compile and a link");
        run(root.path(), &manifest, Goal::Build, &fake).unwrap();
        assert_eq!(fake.runs.load(Ordering::SeqCst), first);
    }

    /// `--bin` compares names as the host's duplicate check does: without
    /// regard to case on Windows, exactly elsewhere (`commands.md`, "`cuno
    /// run`").
    ///
    /// Mutation: compare with `==`, ignore `case`, or have the build pass
    /// another case than the host's; this test fails.
    #[test]
    fn bin_names_are_compared_as_the_host_compares_them() {
        let (root, manifest) = package();
        let built = run(
            root.path(),
            &manifest,
            Goal::Run { bin: Some("APP") },
            &Fake::default(),
        )
        .unwrap();
        assert!(built.exe.unwrap().ends_with("app.exe"));
        let bins = [Bin {
            name: "app".to_owned(),
            entry: crate::sources::Source {
                path: root.path().join("src/main.cpp"),
                lang: Lang::Cxx,
            },
            subsystem: cuno_toolchain::flags::Subsystem::Console,
        }];
        assert_eq!(
            choose(&bins, Some("APP"), "src/main.cpp", NameCase::Insensitive)
                .unwrap()
                .name,
            "app"
        );
        assert!(matches!(
            choose(&bins, Some("APP"), "src/main.cpp", NameCase::Sensitive),
            Err(BuildError::NoSuchBin { .. })
        ));
    }

    /// `--bin` is chosen before anything is written or run, and the build
    /// for `cuno run` names the executable it chose.
    ///
    /// Mutation: choose the executable after building, or return none for a
    /// run; this test fails.
    #[test]
    fn the_executable_to_run_is_chosen_before_anything_runs() {
        let (root, manifest) = package();
        let fake = Fake::default();
        let wrong = run(
            root.path(),
            &manifest,
            Goal::Run { bin: Some("nope") },
            &fake,
        );
        assert!(
            matches!(wrong, Err(BuildError::NoSuchBin { .. })),
            "{wrong:?}"
        );
        assert_eq!(fake.runs.load(Ordering::SeqCst), 0);
        assert!(!root.path().join(compdb::FILE).exists());
        let built = run(root.path(), &manifest, Goal::Run { bin: None }, &fake).unwrap();
        assert_eq!(
            built.exe.as_deref(),
            Some(
                root.path()
                    .join("target")
                    .join("debug")
                    .join("app.exe")
                    .as_path()
            )
        );
    }

    /// Steps run as many at once as `jobs` says, and no more.
    ///
    /// Mutation: run the graph with one job whatever was asked, or ignore
    /// the limit; this test fails.
    #[test]
    fn as_many_steps_run_at_once_as_jobs_says() {
        for jobs in [1, 2] {
            let (root, manifest) = package_with("", &["a.cpp"]);
            let fake = Fake {
                hold: Duration::from_millis(300),
                ..Fake::default()
            };
            let options = Options {
                jobs,
                ..Options::default()
            };
            build_with(root.path(), &manifest, &fake, options)
                .0
                .unwrap();
            assert_eq!(fake.most.load(Ordering::SeqCst), jobs, "jobs {jobs}");
        }
    }

    /// Without `-q`, a build says what it builds with, each command under
    /// `-v`, and how long the whole command took; with `-q` it says none of
    /// it, `-v` or not (`commands.md`, "Output").
    ///
    /// Mutation: drop or change the first status line, show `Running` under
    /// `-q`, or time the Finished line from anything but the command's
    /// start; this test fails.
    #[test]
    fn what_a_build_prints_and_what_quiet_leaves_out() {
        let (root, manifest) = package();
        let options = Options {
            verbose: true,
            quiet: false,
            ago: Duration::from_secs(90),
            ..Options::default()
        };
        let (result, out) = build_with(root.path(), &manifest, &Fake::default(), options);
        result.unwrap();
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines[0], "   Compiling app v0.1.0 (clang 22.1.8)", "{out}");
        assert!(lines[1].starts_with("     Running `clang.exe "), "{out}");
        let finished = lines.last().unwrap();
        assert!(
            finished.starts_with("    Finished `dev` profile [unoptimized + debuginfo] in 90."),
            "{out}"
        );

        let (root, manifest) = package();
        let options = Options {
            verbose: true,
            quiet: true,
            ..Options::default()
        };
        let (result, out) = build_with(root.path(), &manifest, &Fake::default(), options);
        result.unwrap();
        assert_eq!(out, "");
    }

    /// The Finished line calls every optimization level but 0 optimized
    /// (`commands.md`, "Output").
    ///
    /// Mutation: call any of levels 1, 2, 3 or "s" unoptimized, or 0
    /// optimized; this test fails.
    #[test]
    fn the_finished_line_names_each_optimization_level() {
        for (level, label) in [
            ("0", "unoptimized"),
            ("1", "optimized"),
            ("2", "optimized"),
            ("3", "optimized"),
            ("\"s\"", "optimized"),
        ] {
            let (root, manifest) =
                package_with(&format!("\n[profile.dev]\nopt-level = {level}\n"), &[]);
            let options = Options {
                quiet: false,
                ..Options::default()
            };
            let (result, out) = build_with(root.path(), &manifest, &Fake::default(), options);
            result.unwrap();
            assert!(
                out.contains(&format!("profile [{label} + debuginfo] in ")),
                "opt-level {level}: {out}"
            );
        }
    }

    /// Writes `file` under the project at `root`, dated an hour back.
    fn write_old(root: &Path, file: &str) {
        let path = root.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "int y;\n").unwrap();
        std::fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(std::time::SystemTime::now() - Duration::from_secs(3600))
            .unwrap();
    }

    /// `cuno test`'s build makes the in-source tests' executable and one per
    /// source under `tests/`, in their own place, and says where; it
    /// compiles everything with `CUNO_TEST`, the entry file not at all, and
    /// nothing of the program's (`build.md`, "Output directory").
    ///
    /// Mutation: plan the programs for `Goal::Test`, compile a test source
    /// without `CUNO_TEST` or the body twice, report no executables or
    /// another path, or drop the `tests/` file from what one is made from;
    /// this test fails.
    #[test]
    fn a_test_build_makes_and_names_the_test_executables() {
        let (root, manifest) = package_with("", &["a.cpp"]);
        write_old(root.path(), "tests/t.cpp");
        let fake = Fake::default();
        let built = run(root.path(), &manifest, Goal::Test, &fake).unwrap();
        let bin = cuno_core::paths::lexical(root.path()).join("target/debug/test/app/bin");
        assert_eq!(
            built.test_executables,
            [
                BuiltTest {
                    name: "app".into(),
                    path: bin.join("app.exe"),
                    file: None,
                },
                BuiltTest {
                    name: "tests-t".into(),
                    path: bin.join("tests-t.exe"),
                    file: Some(root.path().join("tests").join("t.cpp")),
                },
            ]
        );
        for test in &built.test_executables {
            assert!(test.path.is_file(), "{}", test.path.display());
        }
        let target = root.path().join("target").join("debug");
        assert!(!target.join("app.exe").exists());
        // Nothing of the program's.
        assert!(!target.join("obj").exists());
        let compiles = fake.compiles.lock().unwrap();
        // The body once, the test file and the runtime.
        assert_eq!(compiles.len(), 3);
        for args in compiles.iter() {
            assert!(args.contains(&OsString::from("-DCUNO_TEST")), "{args:?}");
            assert!(
                !args
                    .iter()
                    .any(|a| a.to_string_lossy().ends_with("main.cpp")),
                "{args:?}"
            );
        }
    }

    /// `cuno test --release` builds the test executables with the release
    /// profile's settings, in the release profile's directory.
    ///
    /// Mutation: lay out or compile a test build in `dev` whatever the
    /// profile; this test fails.
    #[test]
    fn a_release_test_build_is_a_release_build() {
        let (root, manifest) = package_with("", &["a.cpp"]);
        write_old(root.path(), "tests/t.cpp");
        let fake = Fake::default();
        let built = build_with(
            root.path(),
            &manifest,
            &fake,
            Options {
                goal: Goal::Test,
                profile: Profile::Release,
                ..Options::default()
            },
        )
        .0
        .unwrap();
        let release = paths::lexical(root.path()).join("target/release/test/app/bin");
        for test in &built.test_executables {
            assert!(test.path.starts_with(&release), "{}", test.path.display());
        }
        for args in fake.compiles.lock().unwrap().iter() {
            assert!(args.contains(&OsString::from("-O3")), "{args:?}");
        }
    }

    /// compile_commands.json lists the sources under `tests/` and leaves
    /// out cuno's runtime, whatever is built (`build.md`, "Output").
    ///
    /// Mutation: plan the editors' file as the test build, or leave the
    /// sources under `tests/` out of it; this test fails.
    #[test]
    fn compile_commands_list_the_tests_and_not_the_runtime() {
        let (root, manifest) = package();
        write_old(root.path(), "tests/t.cpp");
        for goal in [Goal::Build, Goal::Test] {
            run(root.path(), &manifest, goal, &Fake::default()).unwrap();
            let compdb = std::fs::read_to_string(root.path().join(compdb::FILE)).unwrap();
            assert!(compdb.contains("t.cpp"), "{goal:?}: {compdb}");
            assert!(compdb.contains("main.cpp"), "{goal:?}: {compdb}");
            assert!(!compdb.contains("test_main"), "{goal:?}: {compdb}");
        }
    }

    /// `write_compile_commands` alone writes the file a build writes, byte for
    /// byte, and a layout the build refuses is its error too.
    ///
    /// Mutation: plan the file with another profile, without the manifest's
    /// settings, or without classifying; this test fails.
    #[test]
    fn compile_commands_are_written_alone_as_a_build_writes_them() {
        let (root, manifest) = package_with(
            "[build]
defines = [\"X=1\"]
",
            &[],
        );
        write_old(root.path(), "tests/t.cpp");
        run(root.path(), &manifest, Goal::Build, &Fake::default()).unwrap();
        let file = root.path().join(compdb::FILE);
        let built = std::fs::read_to_string(&file).unwrap();
        // What both describe: the manifest's settings, and the dev profile's
        // test objects (`build.md`, "Output").
        assert!(built.contains("X=1"), "{built}");
        // A backslash, a Windows path's, is escaped in JSON.
        let dir = if cfg!(windows) {
            r"target\\debug"
        } else {
            "target/debug"
        };
        assert!(built.contains(dir), "{built}");
        assert!(!built.contains("release"), "{built}");
        std::fs::remove_file(&file).unwrap();
        let env = Env::from_pairs([], NameCase::Insensitive);
        let version = Version::find_in("22.1.8").unwrap();
        let tool = Toolchain {
            selected: clang(version),
            env: &env,
            include: Vec::new(),
            identity: vec![OsString::from("22.1.8")],
        };
        let write = |root: &Path, manifest: &Manifest| {
            write_compile_commands(
                &ResolvedPackage::new(root, manifest.clone()),
                &cuno_manifest::OutputDir::for_tests(root.join("target")),
                HostOs::Windows,
                Target::native(HostOs::Windows).unwrap(),
                &tool,
                Path::new(BUNDLED),
            )
        };
        write(root.path(), &manifest).unwrap().unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), built);

        let (empty, manifest) = package_with("", &[]);
        std::fs::remove_dir_all(empty.path().join("src")).unwrap();
        let result = write(empty.path(), &manifest);
        assert!(
            matches!(result, Err(BuildError::NoExecutable { .. })),
            "{result:?}"
        );
    }

    /// On macOS each command in compile_commands.json names the SDK the
    /// build is given in `SDKROOT`, which a tool reading the file does not
    /// have; elsewhere none is named (`toolchain.md`, "macOS (M8)").
    ///
    /// Mutation: leave `-isysroot` out on macOS, or write it for another
    /// target; this test fails.
    #[test]
    fn compile_commands_name_the_sdk_on_macos() {
        let (root, manifest) = package_with("", &[]);
        let env = Env::from_pairs([("SDKROOT".into(), "/sdk".into())], NameCase::Sensitive);
        let version = Version::find_in("22.1.8").unwrap();
        let tool = Toolchain {
            selected: clang(version),
            env: &env,
            include: Vec::new(),
            identity: vec![OsString::from("22.1.8")],
        };
        for (host, names) in [(HostOs::Macos, true), (HostOs::Linux, false)] {
            write_compile_commands(
                &ResolvedPackage::new(root.path(), manifest.clone()),
                &cuno_manifest::OutputDir::for_tests(root.path().join("target")),
                host,
                Target::native(host).unwrap(),
                &tool,
                Path::new(BUNDLED),
            )
            .unwrap()
            .unwrap();
            let written = std::fs::read_to_string(root.path().join(compdb::FILE)).unwrap();
            assert_eq!(
                written.contains(r#""-isysroot""#) && written.contains(r#""/sdk""#),
                names,
                "{host:?}: {written}"
            );
        }
    }

    /// The sources `write_compile_commands` returns are exactly those the
    /// file it wrote has entries for: entry files, the body, the tests in
    /// `tests/` and their helpers, so lint analyses no fewer and no more.
    ///
    /// Mutation: return no sources, or leave compiles out of those returned;
    /// this test fails.
    #[test]
    fn the_sources_returned_are_the_files_entries() {
        let (root, manifest) = package_with("", &["util.cpp", "bin/tool.cpp"]);
        write_old(root.path(), "tests/t.cpp");
        write_old(root.path(), "tests/support/help.cpp");
        let env = Env::from_pairs([], NameCase::Insensitive);
        let version = Version::find_in("22.1.8").unwrap();
        let tool = Toolchain {
            selected: clang(version),
            env: &env,
            include: Vec::new(),
            identity: vec![OsString::from("22.1.8")],
        };
        let returned = write_compile_commands(
            &ResolvedPackage::new(root.path(), manifest.clone()),
            &cuno_manifest::OutputDir::for_tests(root.path().join("target")),
            HostOs::Windows,
            Target::native(HostOs::Windows).unwrap(),
            &tool,
            Path::new(BUNDLED),
        )
        .unwrap()
        .unwrap();
        let text = std::fs::read_to_string(root.path().join(compdb::FILE)).unwrap();
        let entries: serde_json::Value = serde_json::from_str(&text).unwrap();
        let mut in_file: Vec<PathBuf> = entries
            .as_array()
            .unwrap()
            .iter()
            .map(|e| PathBuf::from(e["file"].as_str().unwrap()))
            .collect();
        let mut returned = returned;
        in_file.sort();
        returned.sort();
        assert_eq!(returned, in_file);
        let names: Vec<String> = returned
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        for name in ["main.cpp", "util.cpp", "tool.cpp", "t.cpp", "help.cpp"] {
            assert!(names.iter().any(|n| n == name), "{name} in {names:?}");
        }
    }

    /// Two test executables of one name stop the build before anything
    /// runs or is written (`build.md`, "Output directory").
    ///
    /// Mutation: name the test executables after the build has run, or not
    /// at all; this test fails.
    #[test]
    fn two_test_executables_of_one_name_stop_the_build_first() {
        let (root, manifest) = package();
        write_old(root.path(), "tests/foo.c");
        write_old(root.path(), "tests/foo.cpp");
        let fake = Fake::default();
        let result = run(root.path(), &manifest, Goal::Test, &fake);
        assert!(
            matches!(result, Err(BuildError::DuplicateTestName { .. })),
            "{result:?}"
        );
        assert_eq!(fake.runs.load(Ordering::SeqCst), 0);
        assert!(!root.path().join(compdb::FILE).exists());
    }

    /// `dir` and a file `name` in it whose `.cuno-output` record is
    /// exactly `record` characters long.
    fn sized(dir: &str, record: usize) -> PathBuf {
        let used = dir.chars().count() + 1 + ".obj.cuno-output".len();
        PathBuf::from(format!(r"{dir}\{}.obj", "f".repeat(record - used)))
    }

    /// [`too_long`] of `outputs` alone, as for a build that is not a test.
    fn too_long_of<'a>(outputs: impl IntoIterator<Item = &'a Path>) -> Option<BuildError> {
        too_long(outputs, None)
    }

    /// A test run's scratch file is measured as it is, with no records
    /// beside it, and named when it is the longest over the limit
    /// (`build.md`, "Output directory").
    ///
    /// Mutation: leave the scratch file out, or add records beside it; this
    /// test fails.
    #[test]
    fn a_test_runs_scratch_file_is_measured_as_it_is() {
        let output = sized(r"C:	", 200);
        let fits = PathBuf::from(format!(r"C:\{}", "s".repeat(259 - 3)));
        assert!(too_long([output.as_path()], Some(fits)).is_none());
        let over = PathBuf::from(format!(r"C:\{}", "s".repeat(260 - 3)));
        match too_long([output.as_path()], Some(over.clone())) {
            Some(BuildError::PathTooLong { path, length }) => {
                assert_eq!((path, length), (over, 260));
            }
            other => panic!("{other:?}"),
        }
    }

    /// A test run's scratch file is never the longest path a test build
    /// writes: the partial file beside the shortest object it can have, a
    /// one-letter package's source at the project root, is longer. So the
    /// path-length check is decided by the partial files, and no build
    /// can tell whether the scratch file was measured; this holds that.
    ///
    /// Mutation: make the scratch file's longest name, or the result
    /// file's, one character longer, or the partial file's name one
    /// shorter; this test fails.
    #[test]
    fn a_test_runs_scratch_file_is_shorter_than_its_partial_files() {
        let root = Path::new(if cfg!(windows) { r"C:\" } else { "/" });
        let target = cuno_manifest::OutputDir::for_tests(root.join("t"));
        let host = HostOs::current();
        let layout = Layout::new(
            &target,
            Profile::Dev,
            &root.join("p"),
            host,
            Target::native(host).unwrap(),
        )
        .for_tests();
        let object = layout.object("a", &root.join("p").join("a.c"));
        let partial = crate::state::longest_partial(&object);
        let scratch = longest_scratch(&layout);
        let length = |path: &Path| path.as_os_str().len();
        assert!(
            length(&partial) > length(&scratch),
            "{} is not longer than {}",
            partial.display(),
            scratch.display()
        );
    }

    /// The partial file a record is written to is measured at its
    /// longest, in the output's own directory: a short output in a long
    /// directory, whose records fit, is too long for its partial file
    /// (`build.md`, "Output directory").
    ///
    /// Mutation: leave the partial file out of the check; this test fails.
    #[test]
    fn a_records_partial_file_is_measured_beside_its_output() {
        let root = if cfg!(windows) { r"C:\" } else { "/" };
        let output = Path::new(root)
            .join("d".repeat(214 - root.len()))
            .join("a.obj");
        match too_long_of([output.as_path()]) {
            Some(BuildError::PathTooLong { path, length }) => {
                assert_eq!(length, 260);
                assert_eq!(path, crate::state::longest_partial(&output));
            }
            other => panic!("{other:?}"),
        }
        let fits = Path::new(root)
            .join("d".repeat(213 - root.len()))
            .join("a.obj");
        assert!(too_long_of([fits.as_path()]).is_none());
    }

    /// A record of 259 characters fits and one of 260 does not, and the
    /// longest file over the limit is the one named: the `.cuno-output`
    /// beside the output, longer than the output itself (`build.md`,
    /// "Output directory").
    ///
    /// Mutation: leave the records out, take the shortest over the limit,
    /// or move the limit by one; this test fails.
    #[test]
    fn a_record_past_259_characters_is_too_long() {
        assert!(too_long_of([sized(r"C:\t", 259).as_path()]).is_none());
        assert!(matches!(
            too_long_of([sized(r"C:\t", 260).as_path()]),
            Some(BuildError::PathTooLong { length: 260, .. })
        ));
        let long = sized(r"C:\t", 265);
        let shorter = sized(r"C:\t", 261);
        match too_long_of([
            shorter.as_path(),
            long.as_path(),
            sized(r"C:\t", 200).as_path(),
        ]) {
            Some(BuildError::PathTooLong { path, length }) => {
                assert_eq!(length, 265);
                assert_eq!(path, crate::state::kept_beside(&long)[1]);
            }
            other => panic!("{other:?}"),
        }
    }

    /// Why no directory limit is checked: every record is at least 14
    /// characters longer than its directory (a separator, a one-character
    /// name and `.cuno-output`), so a directory past 247 always has a
    /// record past 259 (`build.md`, "Output directory").
    ///
    /// Mutation: shorten a record's suffix below 12 characters; this test
    /// fails.
    #[test]
    fn a_record_is_always_14_characters_longer_than_its_directory() {
        let output = Path::new(r"C:\dir\a");
        let longest = crate::state::kept_beside(output)
            .iter()
            .map(|p| p.as_os_str().len())
            .max()
            .unwrap();
        assert!(longest >= r"C:\dir".len() + 14, "{longest}");
    }

    /// Lengths are UTF-16 units, as Windows counts them, not bytes: a path
    /// of 259 units in non-ASCII names fits though its UTF-8 is longer.
    ///
    /// Mutation: count bytes; this test fails.
    #[test]
    fn lengths_are_counted_in_utf16_units() {
        let dir = format!(r"C:\{}", "日".repeat(100));
        assert!(too_long_of([sized(&dir, 259).as_path()]).is_none());
    }

    /// Every input of a recipe's build changes the directory it is kept in,
    /// one at a time: its options, links and version, its source, the
    /// compiler's kind, path, version and environment, the runtime, and
    /// CMake and Ninja; the same inputs give the same directory, and the
    /// whole key is what its `.id` checks (`dependencies.md`, "Building").
    ///
    /// Mutation: leave any of these out of the key; this test fails.
    #[test]
    fn a_recipe_s_key_holds_every_input_of_its_build() {
        let dir = tempfile::tempdir().unwrap();
        let versioned = |version: &str, extra: &str| {
            let toml = format!(
                "[package]\nname = \"mini\"\nversion = \"{version}\"\n\n[lib]\nkind = \"shared\"\n{extra}"
            );
            cuno_manifest::parse_manifest(&toml, &dir.path().join("Cuno.toml"), dir.path())
                .unwrap()
                .value
        };
        let manifest = |extra: &str| versioned("1.0.0", extra);
        let recipe = RecipeBuild {
            source: PathBuf::from("H/sources/url/0123/mini-1.0.0"),
            editable: false,
            dir: PathBuf::from("T/recipes/mini"),
            builds: PathBuf::from("H/builds"),
            options: [("A".to_owned(), "1".to_owned())].into_iter().collect(),
            links: vec!["mini".to_owned()],
            features: Vec::new(),
            cmake: PathBuf::from("H/tools/cmake-4.5.1/cmake.exe"),
            ninja: PathBuf::from("H/tools/ninja-1.13.2/ninja.exe"),
        };
        let env = Env::from_pairs([], NameCase::Insensitive);
        let toolchain = |selected: &'static Selected, identity: &str| Toolchain {
            selected,
            env: Box::leak(Box::new(env.clone())),
            include: Vec::new(),
            identity: vec![OsString::from(identity)],
        };
        let base = clang(Version::find_in("22.1.8").unwrap());
        let key = |tool: &Toolchain<'_>, manifest: Manifest, recipe: &RecipeBuild| {
            let package = ResolvedPackage::new(dir.path(), manifest);
            recipe_home(
                tool,
                Profile::Dev,
                Target::native(HostOs::Windows).unwrap(),
                &package,
                recipe,
            )
        };
        let (home, text) = key(&toolchain(base, "INCLUDE=a"), manifest(""), &recipe);
        assert_eq!(
            key(&toolchain(base, "INCLUDE=a"), manifest(""), &recipe).0,
            home
        );
        assert!(home.starts_with("H/builds"), "{}", home.display());
        assert!(
            home.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("mini-1.0.0-")
        );
        assert!(text.contains("INCLUDE=a"), "{text}");
        let other_compiler = |kind: CompilerKind, exe: &str, version: &str| -> &'static Selected {
            Box::leak(Box::new(Selected {
                kind,
                executable: PathBuf::from(exe),
                version: Version::find_in(version).unwrap(),
                msvc: None,
                source: cuno_toolchain::select::Source::CommandLine,
            }))
        };
        let with = |change: &dyn Fn(&mut RecipeBuild)| {
            let mut changed = recipe.clone();
            change(&mut changed);
            changed
        };
        let changes: Vec<(&str, PathBuf)> = vec![
            (
                "an option",
                key(
                    &toolchain(base, "INCLUDE=a"),
                    manifest(""),
                    &with(&|r| {
                        r.options
                            .insert("A".to_owned(), "2".to_owned())
                            .map_or((), |_| ())
                    }),
                )
                .0,
            ),
            (
                "a feature that sets nothing",
                key(
                    &toolchain(base, "INCLUDE=a"),
                    manifest(""),
                    &with(&|r| r.features.push("quiet".to_owned())),
                )
                .0,
            ),
            (
                "links",
                key(
                    &toolchain(base, "INCLUDE=a"),
                    manifest(""),
                    &with(&|r| r.links.push("more".to_owned())),
                )
                .0,
            ),
            (
                "the source",
                key(
                    &toolchain(base, "INCLUDE=a"),
                    manifest(""),
                    &with(&|r| r.source = PathBuf::from("H/sources/url/4567/mini-1.0.0")),
                )
                .0,
            ),
            (
                "CMake",
                key(
                    &toolchain(base, "INCLUDE=a"),
                    manifest(""),
                    &with(&|r| r.cmake = PathBuf::from("H/tools/cmake-4.6.0/cmake.exe")),
                )
                .0,
            ),
            (
                "Ninja",
                key(
                    &toolchain(base, "INCLUDE=a"),
                    manifest(""),
                    &with(&|r| r.ninja = PathBuf::from("H/tools/ninja-1.14.0/ninja.exe")),
                )
                .0,
            ),
            (
                "the compiler's environment",
                key(&toolchain(base, "INCLUDE=b"), manifest(""), &recipe).0,
            ),
            (
                "the compiler's version",
                key(
                    &toolchain(
                        other_compiler(CompilerKind::Clang, "clang.exe", "22.1.9"),
                        "INCLUDE=a",
                    ),
                    manifest(""),
                    &recipe,
                )
                .0,
            ),
            (
                "the compiler's path",
                key(
                    &toolchain(
                        other_compiler(CompilerKind::Clang, "C:/other/clang.exe", "22.1.8"),
                        "INCLUDE=a",
                    ),
                    manifest(""),
                    &recipe,
                )
                .0,
            ),
            (
                "the compiler",
                key(
                    &toolchain(
                        other_compiler(CompilerKind::ClangCl, "clang.exe", "22.1.8"),
                        "INCLUDE=a",
                    ),
                    manifest(""),
                    &recipe,
                )
                .0,
            ),
            (
                "the runtime",
                key(
                    &toolchain(base, "INCLUDE=a"),
                    manifest("\n[build]\nruntime = \"static\"\n"),
                    &recipe,
                )
                .0,
            ),
            (
                "the version",
                key(
                    &toolchain(base, "INCLUDE=a"),
                    versioned("1.0.1", ""),
                    &recipe,
                )
                .0,
            ),
        ];
        for (what, changed) in changes {
            assert_ne!(changed, home, "{what} is not in the key");
        }
    }

    /// `runtime = "static"` is refused on macOS, in the spec's words
    /// (`build.md`, "Linking"), and taken on Windows and Linux.
    ///
    /// Mutation: let it through on macOS, or refuse it elsewhere; this
    /// test fails.
    #[test]
    fn a_static_runtime_is_refused_on_macos_only() {
        use cuno_core::CunoError;
        let target = |host| Target::native(host).unwrap();
        let refused = static_runtime_available(target(HostOs::Macos), Runtime::Static).unwrap_err();
        assert_eq!(
            refused.to_string(),
            "`runtime = \"static\"` is not available on macOS"
        );
        assert_eq!(
            refused.help().as_deref(),
            Some(
                "set runtime = \"dynamic\" for macOS, in [platform.macos.build] to keep \"static\" elsewhere"
            )
        );
        assert!(static_runtime_available(target(HostOs::Macos), Runtime::Dynamic).is_ok());
        for host in [HostOs::Windows, HostOs::Linux] {
            assert!(static_runtime_available(target(host), Runtime::Static).is_ok());
        }
    }
}
