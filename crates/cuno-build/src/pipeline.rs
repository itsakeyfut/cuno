//! The build sequence once the toolchain is ready: classify the sources,
//! plan the graph, write compile_commands.json and run the graph against
//! the records. Every build command goes through [`build`]; reading the
//! settings and readying the toolchain stay with the commands, which share
//! them (`docs/en/specs/architecture.md`).

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::time::Instant;

use cuno_core::{NameCase, Shell};
use cuno_manifest::{
    Lang, LibKind, OptLevel, PackageKind, Profile, ProfileSettings, ResolvedPackage,
};
use cuno_toolchain::flags::{Mode, ToolContext, editor_only_flags};
use cuno_toolchain::{HostOs, Target};

use crate::BuildError;
use crate::compdb;
use crate::exec::{self, Event, Spawner};
use crate::graph::{
    self, BuiltLibrary, DependencyLibrary, FrameworkSources, Graph, Library, Plan, Products,
    Purpose, Step, StepKind,
};
use crate::input::{compile_settings, editor_settings};
use crate::layout::{self, Layout};
use crate::preflight::Preflight;
use crate::rules::{PackageRules, RanRules, dev_rules, include_generated_dirs};
use crate::sources::{self, Bin, Sources};
use crate::state::Records;
use crate::toolchain::ReadyFor;

/// The packages compile_commands.json describes when `chosen` are built or
/// analysed: every member of a workspace, whatever is chosen, else the
/// chosen package (`docs/en/specs/manifest.md`, "What is shared"). The build
/// and `cuno lint` both write the file for these.
pub fn described_members<'a>(
    settings: &'a cuno_manifest::Settings,
    chosen: &[&'a ResolvedPackage],
) -> Vec<&'a ResolvedPackage> {
    match &settings.workspace {
        Some(_) => settings.members.iter().collect(),
        None => chosen.to_vec(),
    }
}

/// Writes compile_commands.json in `dir` for `packages`, as every build
/// writes it, without building. `packages` is either a workspace's members,
/// all of them whatever is built, each laid out from `dir`, the workspace's
/// root where the steps run; or the one package, at its root
/// (`docs/en/specs/manifest.md`, "What is shared"). Returns the sources it
/// holds commands for, each path once, in the plans' order: what `cuno
/// lint` analyses (`docs/en/specs/dev-tools.md`), so lint can never analyse
/// fewer sources than the file describes. `members` are the workspace's members, by
/// directory, whose rules run without `allow-build`. The outer error is a
/// problem with a package's layout or a setting the build refuses
/// (`crate::preflight`); the inner one is the write's failure, which the
/// caller reports as it chooses.
// The host and the target are separate parameters (`cuno_toolchain::Target`).
#[allow(clippy::too_many_arguments)]
pub fn write_compile_commands(
    packages: &[&ResolvedPackage],
    dir: &Path,
    members: &[PathBuf],
    target_dir: &cuno_manifest::OutputDir,
    host: HostOs,
    target: Target,
    tool: &Toolchain<'_>,
    bundled: &Path,
    shell: &mut Shell,
) -> Result<std::io::Result<Vec<PathBuf>>, BuildError> {
    compile_commands(
        packages,
        dir,
        members,
        target_dir,
        (host, target),
        tool,
        bundled,
        &mut |warning| shell.warning(warning),
    )
}

/// [`write_compile_commands`], with each warning handed to `warn` rather
/// than shown, so a build can write the file on a thread of its own and
/// show the warnings once it joins it.
#[allow(clippy::too_many_arguments)]
fn compile_commands(
    packages: &[&ResolvedPackage],
    dir: &Path,
    members: &[PathBuf],
    target_dir: &cuno_manifest::OutputDir,
    (host, target): (HostOs, Target),
    tool: &Toolchain<'_>,
    bundled: &Path,
    warn: &mut dyn FnMut(String),
) -> Result<std::io::Result<Vec<PathBuf>>, BuildError> {
    let mut editors = Graph::default();
    let in_workspace = packages.iter().any(|p| p.root() != dir);
    for package in packages {
        // In a workspace a problem belongs to one member, which is named,
        // as the members' file cannot be written without it.
        let named = |error: BuildError| match in_workspace {
            true => BuildError::InMember {
                package: package.manifest.package.name.clone(),
                error: Box::new(error),
            },
            false => error,
        };
        // Described with the dev profile (build.md, "Output"), refused
        // where a build with it would be.
        let crate::checked::Checked {
            preflight,
            rules,
            sources,
        } = crate::checked::checked(
            package,
            crate::checked::Planning::Editors,
            tool.selected,
            target_dir,
            host,
            target,
            members,
        )
        .map_err(named)?;
        let generated = EditorRules(rules);
        // A file a member holds is read by editors before the root's
        // (`docs/en/specs/manifest.md`, "What is shared").
        let own = package.root().join(compdb::FILE);
        if in_workspace && own.is_file() {
            warn(format!(
                "{} is read by editors before the workspace's {}; remove it",
                own.display(),
                compdb::FILE
            ));
        }
        editors.append(
            editor_graph(
                package, &preflight, target_dir, host, target, tool, bundled, &sources, &generated,
                dir,
            )
            .map_err(named)?,
        );
    }
    let context = ToolContext::of(tool.selected, &tool.include, target);
    Ok(compdb::write(dir, &editors, context).map(|()| described(&editors)))
}

pub use crate::preflight::sanitizer_refusal_of;

/// Whether cuno compiles the library of a package of `kind` itself, and so
/// names its files: one from its sources or from the sources its recipe
/// lists. A recipe's library is built by CMake and named by the recipe; a
/// header-only or installed one is not built (`docs/en/specs/dependencies.md`,
/// "The index and recipes").
pub fn compiled_by_cuno(kind: &cuno_manifest::PackageKind) -> bool {
    use cuno_manifest::PackageKind;
    match kind {
        PackageKind::Sources | PackageKind::Listed(_) => true,
        PackageKind::Recipe(_) | PackageKind::HeaderOnly | PackageKind::Installed => false,
    }
}

/// A package's dev rules as an editor's files describe them, its own and
/// those of the dependencies allowed to run theirs: planned, not run.
pub struct EditorRules<'p>(PackageRules<'p>);

/// `package`'s [`EditorRules`]. The rules' programs are not looked for
/// (`docs/en/specs/commands.md`, "`cuno ide vs`"); any other reason a rule
/// cannot be planned, such as an input that matches no file or a
/// dependency's rules that are not allowed, is an error, as for a build.
/// `members` are the workspace's members, by root.
pub fn editor_rules<'p>(
    package: &'p ResolvedPackage,
    target_dir: &cuno_manifest::OutputDir,
    host: HostOs,
    target: Target,
    members: &[PathBuf],
) -> Result<EditorRules<'p>, BuildError> {
    let programs = crate::rules::Programs::Written;
    dev_rules(package, target_dir, host, target, programs, members).map(EditorRules)
}

/// The settings an editor is told `package` compiles `lang` with for `kind`: the
/// dev build's settings, whatever is built (`editor_settings`), the
/// directories its and its dependencies' `rules` write into (none where
/// they could not be planned), and what only an editor needs.
/// compile_commands.json and `cuno ide vs` both call this, so neither gives
/// an editor less than the other (`docs/en/specs/commands.md`, "`cuno ide
/// vs`").
pub fn editor_compile(
    package: &ResolvedPackage,
    kind: cuno_toolchain::compiler::CompilerKind,
    lang: Lang,
    target: Target,
    bundled: &Path,
    rules: Option<&EditorRules<'_>>,
    env: &cuno_core::Env,
) -> crate::input::CompileSettings {
    let mut settings = editor_settings(Some(package), kind, lang, target, bundled);
    if let Some(rules) = rules {
        include_generated_dirs(
            &mut settings.include_dirs,
            package,
            &rules.0.dependencies,
            Some((&rules.0.gen_dir, &rules.0.steps)),
        );
    }
    // The build is given the SDK in its environment; an editor or a tool
    // reading the settings has none, so they name it
    // (`docs/en/specs/toolchain.md`, "macOS").
    settings
        .build
        .flags
        .extend(editor_only_flags(kind, target, env.get("SDKROOT")));
    settings
}

/// Runs the dev rules that are not up to date, the package's and those of
/// the dependencies allowed to run theirs, and builds the recipes, as a
/// build would, and shows them to `shell` as a build does, under each
/// package's `Compiling` line, a dependency's naming its source from
/// `sources` (`commands.md`, "`cuno lint`"): `cuno lint` analyses sources
/// that may include what they make (`build.md`, "Custom rules", "Commands
/// that run rules"; `dependencies.md`, "Building").
/// It refuses a dependency's rules that are not allowed and removes what
/// no rule makes any more, as a build does; a rule that fails is
/// [`BuildError::Failed`], naming its package, its output already printed.
// The host and the target are separate parameters (`cuno_toolchain::Target`).
#[allow(clippy::too_many_arguments)]
pub fn run_rules(
    package: &ResolvedPackage,
    target_dir: &cuno_manifest::OutputDir,
    host: HostOs,
    target: Target,
    tool: &Toolchain<'_>,
    jobs: usize,
    spawner: &dyn Spawner,
    sources: &std::collections::BTreeMap<String, String>,
    members: &[PathBuf],
    shell: &mut Shell,
) -> Result<(), BuildError> {
    let programs = crate::rules::Programs::Found(&tool.rule_env);
    let rules = dev_rules(package, target_dir, host, target, programs, members)?;
    let case = host.name_case();
    let mut steps = Vec::new();
    for theirs in &rules.dependencies {
        crate::rules::remove_orphans(&theirs.gen_dir, &theirs.steps, case)?;
        steps.extend(theirs.steps.iter().cloned());
    }
    crate::rules::remove_orphans(&rules.gen_dir, &rules.steps, case)?;
    steps.extend(rules.steps);
    // And the recipes, whose install writes headers a source includes
    // (`dependencies.md`, "Building"), as the dev build builds them.
    let mut graph = Graph { steps };
    for dependency in package.dependencies_in_build_order() {
        if let Some(recipe) = dependency.recipe() {
            plan_recipe(
                tool,
                Profile::DEV,
                host,
                target,
                dependency,
                recipe,
                package.manifest.profile_settings(Profile::DEV).sanitize,
                &mut graph,
                &mut Vec::new(),
            )?;
        }
    }
    if graph.steps.is_empty() {
        return Ok(());
    }
    run_graph(
        &GraphRun {
            packages: &[package],
            runs_in: package.root(),
            _claimed: &layout::claim(target_dir),
            tool,
            profile: Profile::DEV,
            records_dir: Layout::new(target_dir, Profile::DEV, package.root(), host, target)
                .profile_dir()
                .to_owned(),
            host,
            target,
            jobs,
            spawner,
            sources,
            verb: "Compiling",
        },
        &graph,
        shell,
    )
}

/// What compile_commands.json describes of `package`: the sources the
/// build accepts, what its rules make among them, with the same settings
/// whatever is built (`editor_settings`), laid out from `runs_in`, where
/// the build's steps run. `preflight` holds what the package's settings
/// allow, as the build checks them.
// The host and the target are separate parameters (`cuno_toolchain::Target`).
#[allow(clippy::too_many_arguments)]
fn editor_graph(
    package: &ResolvedPackage,
    preflight: &Preflight,
    target_dir: &cuno_manifest::OutputDir,
    host: HostOs,
    target: Target,
    tool: &Toolchain<'_>,
    bundled: &Path,
    sources: &Sources,
    rules: &EditorRules<'_>,
    runs_in: &Path,
) -> Result<Graph, BuildError> {
    let (root, manifest) = (package.root(), &package.manifest);
    let for_editors = |lang, _: Purpose| {
        editor_compile(
            package,
            tool.selected.kind,
            lang,
            target,
            bundled,
            Some(rules),
            tool.env,
        )
    };
    // Never linked; the plan takes link settings anyway.
    let link = for_editors(
        manifest.package.lang,
        Purpose {
            test: true,
            mode: Mode::Compile,
        },
    );
    let pch_header = preflight.pch_header();
    // `benches/` too, which `cuno bench` builds (build.md, "Output").
    let benches: Vec<crate::sources::Source> = crate::sources::bench_executables(root, host)?
        .into_iter()
        .map(|b| b.file)
        .collect();
    Ok(graph::plan(&Plan {
        package: &manifest.package.name,
        sources,
        products: Products::CompileCommands { benches: &benches },
        // The test build's objects: what compile_commands.json describes is
        // compiled with `CUNO_TEST` (build.md, "Output").
        layout: &Layout::new(target_dir, Profile::DEV, root, host, target).running_in(runs_in),
        kind: tool.selected.kind,
        version: tool.selected.version,
        program: &tool.selected.executable,
        sanitizer_runtime: tool.sanitizer_runtime,
        compile: &for_editors,
        link: (&link.build, &link.profile),
        // compile_commands.json never carries the color flags.
        color: false,
        // Never linked.
        dependency_libraries: &[],
        run_dirs: &[],
        // compile_commands.json describes each source as written.
        unity: None,
        // Its header force-included, which an editor reads too.
        pch: pch_header.map(|h| (h, manifest.package.lang)),
    }))
}

/// The sources `editors` holds commands for, each path once, in order.
fn described(editors: &Graph) -> Vec<PathBuf> {
    let mut described: Vec<PathBuf> = Vec::new();
    for step in &editors.steps {
        // A match over every kind, so a new kind of step that compiles a
        // source cannot be left out of what lint analyses unnoticed.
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
    described
}

pub use crate::toolchain::Toolchain;

use crate::recipe::{
    hold_recipe_homes, place_recipe_shared_libraries, plan_recipe, recipe_installs,
};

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
    /// `cuno bench`'s build: the benchmark executables, linked with the
    /// program build's body (`docs/en/specs/testing.md`, "Benchmarks").
    Bench,
}

impl Goal<'_> {
    /// What the toolchain is made ready for: a check builds no dependency
    /// but the recipes, and every other goal builds them all
    /// ([`ReadyFor::compiled_dependencies`]).
    pub fn ready_for(self) -> ReadyFor {
        match self {
            Goal::Check { .. } => ReadyFor::Check,
            Goal::Build | Goal::Run { .. } | Goal::Test | Goal::Bench => ReadyFor::Build,
        }
    }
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
    /// Where the steps run: the workspace's root in one, the package's
    /// otherwise (`docs/en/specs/manifest.md`, "What is shared").
    pub runs_in: &'a Path,
    /// The workspace's members, by their directories, whose rules run
    /// without `allow-build`; empty outside a workspace.
    pub members: &'a [PathBuf],
}

/// What [`run_graph`] runs a graph for.
struct GraphRun<'a, 't> {
    /// The packages built, the members of a workspace or the one project.
    /// They give the packages' lines, the package named when no step is to
    /// blame (the first), and the dependencies that have lines and recipe
    /// homes.
    packages: &'a [&'a ResolvedPackage],
    /// Where the steps run: the workspace's root, or the project's
    /// (`docs/en/specs/manifest.md`, "What is shared").
    runs_in: &'a Path,
    /// The claim on the output directory, held as proof that it was made
    /// before anything runs: a `GraphRun` cannot be built without one, so
    /// keep the field although nothing reads it. The steps write at the
    /// paths their layout gave them (`build.md`, "Output directory").
    _claimed: &'a layout::Claimed,
    /// The compiler, named on the project's line and used by the build
    /// records to judge steps.
    tool: &'a Toolchain<'t>,
    /// The profile whose recipe homes are held.
    profile: Profile,
    /// The profile's directory, where the file the build's records are
    /// gathered in is kept (`build.md`, "Deciding what changed").
    records_dir: PathBuf,
    /// The host, whose way of comparing names the records and a header's
    /// shown path use.
    host: HostOs,
    /// The target, whose recipe homes are held.
    target: Target,
    /// How many steps run at once.
    jobs: usize,
    /// What runs the steps.
    spawner: &'a dyn Spawner,
    /// Each dependency's source as `cuno tree` shows it, by name.
    sources: &'a std::collections::BTreeMap<String, String>,
    /// The word of each package's line: `Compiling` or `Checking`.
    verb: &'static str,
}

/// Runs a planned graph as every command that builds does: marks the
/// output directory cuno's (a directory it cannot mark only makes `cuno
/// clean` refuse it), judges steps by the build records, holds the recipe homes in
/// cuno home until it is done (`dependencies.md`, "Building"), and shows
/// what runs under each package's line ([`PackageLines`]). A step that
/// fails is [`BuildError::Failed`], naming its package.
fn run_graph(run: &GraphRun<'_, '_>, graph: &Graph, shell: &mut Shell) -> Result<(), BuildError> {
    let tool = run.tool;
    // The compiler's own directories, which the records do not look in
    // for headers appearing (`docs/en/specs/build.md`, "Deciding what
    // changed").
    let own: Vec<PathBuf> = (tool.include.iter().cloned())
        .chain(tool.bundled_include.clone())
        .collect();
    let records = Records::new(
        tool.identity.iter().map(OsString::as_os_str),
        &own,
        run.host.name_case(),
    )
    .installed_in(tool.selected.installed())
    .remembering(&run.records_dir);
    let _recipes = hold_recipe_homes(run.packages, tool, run.profile, run.target, shell)?;
    let mut lines = PackageLines::new(run);
    let mut progress =
        crate::progress::BuildProgress::new(graph.steps.len(), std::time::Instant::now());
    // The rules' environment only for a graph with a rule, which alone runs
    // in it: building it resolves every `PATH` entry (#934). With no rule,
    // no step runs in it, so the toolchain's environment stands in.
    let needs_rule_env = (graph.steps.iter()).any(|step| step.kind.runs_in_rule_env());
    let rule_env = if needs_rule_env {
        tool.rule_env.get()
    } else {
        tool.env
    };
    let result = exec::execute(
        graph,
        (tool.env, rule_env),
        run.runs_in,
        run.jobs,
        run.spawner,
        Some(&records),
        &mut |event| {
            progress.on(&event, std::time::Instant::now(), shell);
            lines.show(event, shell);
        },
    );
    shell.progress(None);
    lines.finish(shell);
    // Saved whether or not a step failed: a failed step has no record, and
    // so no entry; the others' entries hold.
    let outputs: Vec<&Path> = graph
        .steps
        .iter()
        .map(|step| step.output.as_path())
        .collect();
    records.save_memory(&outputs);
    let Err(failed) = result else {
        return Ok(());
    };
    let first = failed.0.first().map(|f| &graph.steps[f.step]);
    let link = first.is_some_and(|step| fails_as_link(&step.kind));
    Err(BuildError::Failed {
        package: first.map_or_else(
            || run.packages[0].manifest.package.name.clone(),
            |step| step.package.clone(),
        ),
        link,
        commands: (failed.0.iter())
            .map(|f| failed_command(&graph.steps[f.step], f.command, run))
            .collect(),
    })
}

/// Whether a failed step of `kind` reads "could not link" rather than
/// "could not compile" (`docs/en/specs/commands.md`, "`cuno build` /
/// `cuno check`").
fn fails_as_link(kind: &StepKind) -> bool {
    match kind {
        // A match, so adding a kind requires deciding whether its failure
        // is a link failure (`architecture.md`, "Crate layout"). Making a library is
        // the library's link.
        StepKind::Link { .. } | StepKind::Archive { .. } | StepKind::LinkShared { .. } => true,
        // CMake's failure reads "could not compile", as a recipe's build
        // is its compile (`dependencies.md`, "Building").
        StepKind::Compile { .. }
        | StepKind::Check { .. }
        | StepKind::Rule { .. }
        | StepKind::Recipe { .. } => false,
    }
}

/// What a running graph shows of its steps: each package's line, printed
/// when its first step starts, so a package with nothing to do shows none;
/// the output of each step under it; and, once per file per run, a header
/// dated in the future (`docs/en/specs/commands.md`, "`cuno build` /
/// `cuno check`"; `build.md`, "Deciding what changed").
struct PackageLines {
    verb: &'static str,
    /// Each package's line by its name: the project's names its compiler,
    /// a dependency's its source as `cuno tree` shows it.
    lines: std::collections::BTreeMap<String, String>,
    announced: std::collections::BTreeSet<String>,
    /// What up-to-date steps printed last time, each with whether cuno
    /// requested color from its compiler, held under its package until that
    /// package's line is printed, so it reads as the package's own.
    held: Vec<(String, bool, Vec<u8>)>,
    dated_ahead: std::collections::BTreeSet<PathBuf>,
    root: PathBuf,
    case: NameCase,
    /// The build's job count, which a step that takes every slot is run
    /// with, and so is shown with.
    jobs: usize,
}

impl PackageLines {
    fn new(run: &GraphRun<'_, '_>) -> PackageLines {
        let mut lines = std::collections::BTreeMap::new();
        // Names are unique in a resolved graph (dependencies.md).
        for dependency in (run.packages.iter()).flat_map(|p| p.dependencies_in_build_order()) {
            let package = &dependency.manifest.package;
            let line = match run.sources.get(&package.name) {
                Some(source) => format!("{} v{} ({source})", package.name, package.version),
                None => format!("{} v{}", package.name, package.version),
            };
            lines.insert(package.name.clone(), line);
        }
        // After the dependencies: a member another member uses is shown as
        // what is built, with the compiler.
        for project in run.packages.iter().map(|p| &p.manifest.package) {
            lines.insert(
                project.name.clone(),
                format!(
                    "{} v{} ({} {})",
                    project.name,
                    project.version,
                    run.tool.selected.kind.name(),
                    run.tool.selected.version
                ),
            );
        }
        PackageLines {
            verb: run.verb,
            lines,
            announced: std::collections::BTreeSet::new(),
            held: Vec::new(),
            dated_ahead: std::collections::BTreeSet::new(),
            root: run.runs_in.to_path_buf(),
            case: run.host.name_case(),
            jobs: run.jobs,
        }
    }

    fn show(&mut self, event: Event<'_>, shell: &mut Shell) {
        match event {
            Event::Started(step, stale) => {
                let owner = &step.package;
                if self.announced.insert(owner.clone()) {
                    // Every planner names a package of the graph, so the
                    // bare name is only a fallback that shows something.
                    let line = self.lines.get(owner).unwrap_or(owner);
                    shell.status(self.verb, line);
                    let (mine, others): (Vec<_>, Vec<_>) = std::mem::take(&mut self.held)
                        .into_iter()
                        .partition(|(o, ..)| o == owner);
                    self.held = others;
                    for (_, asked, saved) in mine {
                        shell.tool_output(&saved, asked);
                    }
                }
                if shell.verbose() {
                    if let Some(why) = stale {
                        let shown = |path: &Path| {
                            as_read(path, &self.root, self.case).display().to_string()
                        };
                        shell.status(
                            "Dirty",
                            format!("{}: {}", shown(&step.output), stale_reason(why, &shown)),
                        );
                    }
                    for command in step_commands(step, self.jobs) {
                        shell.status("Running", format!("`{command}`"));
                    }
                }
            }
            // Color passes through only from a step whose compiler cuno
            // asked for color (commands.md, "Format").
            Event::Finished(step, output) => {
                let asked = !step.color.is_empty();
                shell.tool_output(&output.stdout, asked);
                shell.tool_output(&output.stderr, asked);
            }
            // Under its package's line, as a step of it that ran would
            // show it (commands.md, "Format"): now if the line is out, else
            // held until it is.
            Event::Replayed(step, saved) => {
                let asked = !step.color.is_empty();
                if self.announced.contains(&step.package) {
                    shell.tool_output(saved, asked);
                } else {
                    self.held
                        .push((step.package.clone(), asked, saved.to_vec()));
                }
            }
            // Once per file per run, though every step that reads it is left
            // unrecorded (build.md, "Deciding what changed"). A header's
            // path is as its compiler spelled it, so it is shown as the
            // file system names it.
            Event::DatedAhead(path) => {
                let shown = cuno_core::paths::relative(path, &self.root, self.case)
                    .unwrap_or_else(|| cuno_core::paths::lexical(path));
                if self.dated_ahead.insert(shown.clone()) {
                    shell.warning(format!(
                        "{} is dated in the future, so what reads it is built again on every build until then",
                        shown.display()
                    ));
                }
            }
            Event::Line(..) | Event::UpToDate(_) | Event::Tick => {}
        }
    }

    /// A package that ran nothing shows what it printed last time, with no
    /// line of its own.
    fn finish(&mut self, shell: &mut Shell) {
        for (_, asked, saved) in std::mem::take(&mut self.held) {
            shell.tool_output(&saved, asked);
        }
    }
}

/// What a build made that its command goes on to use.
#[derive(Debug, Default)]
pub struct Built {
    /// For [`Goal::Run`], the executable chosen.
    pub exe: Option<PathBuf>,
    /// For [`Goal::Test`], every test executable, the in-source tests'
    /// first and then one per source under `tests/` in path order.
    pub test_executables: Vec<BuiltTest>,
    /// For [`Goal::Bench`], every benchmark executable, one per file of
    /// `benches/` in path order.
    pub bench_executables: Vec<BuiltBench>,
}

/// A benchmark executable a build made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuiltBench {
    /// Its name (`docs/en/specs/build.md`, "Output directory").
    pub name: String,
    /// Where it is.
    pub path: PathBuf,
    /// The file of `benches/` it is made from.
    pub file: PathBuf,
}

/// A test executable a build made. [`crate::sources::TestExecutable`]
/// describes what one is made from; this records where it ended up, for
/// the command that runs it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuiltTest {
    /// Its name (`docs/en/specs/build.md`, "Output directory").
    pub name: String,
    /// Where it is.
    pub path: PathBuf,
    /// The source under `tests/` it is made from; `None` for the in-source
    /// tests.
    pub file: Option<PathBuf>,
    /// Whether it runs a `tests/` file's cuno tests beside another
    /// framework's ([`crate::sources::TestExecutable::cuno_beside`]).
    pub cuno_beside: bool,
}

/// What [`plan`] settled for a build, before anything runs: the graph to
/// run and what the build reports and returns once it has run.
struct Planned {
    /// Every step, every product set joined.
    graph: Graph,
    /// The output directory, claimed once the plan passed its checks (see
    /// where `plan` claims it), handed on to the graph run.
    claimed: layout::Claimed,
    /// Where the build's outputs go: the test build's layout for a test.
    layout: Layout,
    /// Compiling or checking.
    mode: Mode,
    /// The executable `cuno run` runs.
    exe: Option<PathBuf>,
    /// The test executables planned, for `cuno test`.
    executables: Vec<sources::TestExecutable>,
    /// The benchmark executables planned, for `cuno bench`.
    benches: Vec<sources::BenchExecutable>,
    /// Whether this is the test build.
    test: bool,
    /// The `[workspace.build] unity-exclude` patterns that matched no
    /// source this package batches, when it batches: `None` for a build
    /// that does not, which has nothing for them to match.
    unmatched_workspace: Option<Vec<cuno_manifest::UnityExclude>>,
}

/// Plans `request` without running any of it: classifies the sources,
/// refuses what the compiler's tools could not open, chooses `--bin`, plans
/// every product set into one graph, and refuses a path Windows cannot
/// hold. Only the sources' warnings reach `shell`. Kept separate from
/// running, so the graph is available without building (`architecture.md`, "Crate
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
    let crate::checked::Checked {
        preflight,
        rules:
            crate::rules::PackageRules {
                steps: rule_steps,
                gen_dir,
                dependencies: dependency_rules,
            },
        sources,
    } = crate::checked::checked(
        package,
        crate::checked::Planning::Build {
            profile,
            rule_env: &tool.rule_env,
        },
        tool.selected,
        target_dir,
        host,
        target,
        request.members,
    )?;
    let test = match goal {
        Goal::Build | Goal::Check { .. } | Goal::Run { .. } | Goal::Bench => false,
        Goal::Test => true,
    };
    // Whether the test executables are needed: to build them, or to check
    // what they are made of.
    let tests_planned = match goal {
        Goal::Check { tests, .. } => tests,
        Goal::Build | Goal::Run { .. } | Goal::Bench => false,
        Goal::Test => true,
    };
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
        include_generated_dirs(
            &mut settings.include_dirs,
            package,
            &dependency_rules,
            Some((&gen_dir, &rule_steps)),
        );
        settings
    };

    for warning in &sources.warnings {
        shell.warning(warning);
    }
    let package = &manifest.package.name;
    // The plan takes the program or test variant itself; this one names
    // the executables the build leaves.
    let layout = Layout::new(target_dir, profile, root, host, target).running_in(request.runs_in);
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
        Goal::Test | Goal::Bench => Some(linking(&[][..])),
    };
    crate::ascii::check(tool.selected.kind, &layout, target_dir, linking, tool.env)?;
    // Chosen, and named, before anything is built, so a wrong `--bin` or
    // two test executables with the same name cost nothing.
    let (mode, exe) = match goal {
        Goal::Build | Goal::Test | Goal::Bench => (Mode::Compile, None),
        Goal::Check { .. } => (Mode::Check, None),
        Goal::Run { bin } => {
            let default = manifest.package.lang.default_entry();
            let exe = layout.exe(&choose(&sources.bins, bin, default, host.name_case())?.name);
            (Mode::Compile, Some(exe))
        }
    };
    // Under another framework, each `tests/` file also makes an executable
    // of cuno's own, for the cuno tests written beside the framework's
    // (`testing.md`, "Requirements for B").
    let beside = match manifest.test.framework {
        cuno_manifest::Framework::Cuno => false,
        cuno_manifest::Framework::GoogleTest
        | cuno_manifest::Framework::Catch2
        | cuno_manifest::Framework::Doctest => true,
    };
    let executables = if tests_planned {
        sources::test_executables(root, package, &sources, beside, host)?
    } else {
        Vec::new()
    };
    // One executable per file of `benches/`, named before anything is
    // built (`testing.md`, "Benchmarks").
    let benches = match goal {
        Goal::Bench => sources::bench_executables(root, host)?,
        Goal::Build | Goal::Run { .. } | Goal::Check { .. } | Goal::Test => Vec::new(),
    };
    let bench_runtime = bundled.join("cuno").join("bench_main.c");
    // The static library made from the body, named after the package
    // (`project-layout.md`, "Libraries"). A match, so adding a kind
    // requires deciding what it makes.
    let library = manifest.lib.as_ref().and_then(|lib| match lib.kind {
        LibKind::Static => Some(Library::Static(package)),
        LibKind::Shared => Some(Library::Shared(package)),
        LibKind::HeaderOnly => None,
    });
    let program_products = Products::Programs { mode, library };
    // The in-source tests are cuno's own under every framework; the
    // executables of `tests/` take the runtime the framework requires. A
    // match, so adding a framework the manifest accepts requires deciding
    // what its tests link (`testing.md`, "Policy: A + B", "Requirements for B").
    let runtime = bundled.join("cuno").join("test_main.c");
    let tests_runtime = match manifest.test.framework {
        cuno_manifest::Framework::Cuno => runtime.clone(),
        cuno_manifest::Framework::GoogleTest
        | cuno_manifest::Framework::Catch2
        | cuno_manifest::Framework::Doctest => bundled.join("cuno").join("test_registry.c"),
    };
    // A header-only framework is compiled from cuno's sources: doctest's
    // implementation and its main.
    let framework_sources = match manifest.test.framework {
        cuno_manifest::Framework::Cuno
        | cuno_manifest::Framework::GoogleTest
        | cuno_manifest::Framework::Catch2 => None,
        cuno_manifest::Framework::Doctest => Some(FrameworkSources {
            implementation: bundled.join("cuno").join("doctest_impl.cpp"),
            main: bundled.join("cuno").join("doctest_main.cpp"),
        }),
    };
    let tests_products = Products::Tests {
        executables: &executables,
        runtime: &runtime,
        tests_runtime: &tests_runtime,
        framework_sources: framework_sources.as_ref(),
        mode,
    };
    // A match, so adding a goal requires deciding what it makes.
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
        Goal::Bench => vec![Products::Benches {
            executables: &benches,
            runtime: &bench_runtime,
        }],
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
    // What cuno writes before the steps run, written once the paths are
    // measured.
    let mut before = Vec::new();
    // The dependencies' rule steps, first, each at a range of the graph its
    // dependents' compiles wait for.
    let mut ranges = Vec::new();
    for theirs in &dependency_rules {
        crate::rules::remove_orphans(&theirs.gen_dir, &theirs.steps, host.name_case())?;
        let start = graph.steps.len();
        graph.steps.extend(theirs.steps.iter().cloned());
        ranges.push(start..graph.steps.len());
    }
    let ran = RanRules {
        rules: &dependency_rules,
        ranges,
    };
    // A check compiles no dependency, as their headers are all it reads,
    // except a recipe's: its headers are what its install writes, so a
    // check builds it as a build would (`dependencies.md`, "Building").
    // The test framework belongs to the test build alone: a build of the program
    // neither builds nor links it (`testing.md`, "Requirements for B").
    let tests_built = match goal {
        Goal::Test | Goal::Check { tests: true, .. } => true,
        Goal::Build | Goal::Run { .. } | Goal::Check { tests: false, .. } | Goal::Bench => false,
    };
    let for_tests_alone = |dependency: &ResolvedPackage| {
        (request.package.manifest.dependencies)
            .get(&dependency.manifest.package.name)
            .is_some_and(|d| d.table == "test")
    };
    for dependency in goal.ready_for().compiled_dependencies(request.package) {
        if !tests_built && for_tests_alone(dependency) {
            continue;
        }
        plan_dependency(
            request,
            dependency,
            &mut graph,
            &mut before,
            &mut built,
            shell,
            &ran,
        )?;
    }
    // What no rule makes any more goes before anything runs, so an include
    // cannot find it (`build.md`, "Custom rules").
    crate::rules::remove_orphans(&gen_dir, &rule_steps, host.name_case())?;
    let rules_start = graph.steps.len();
    // Cloned: the compiles' settings still check whether there are any.
    graph.steps.extend(rule_steps.iter().cloned());
    let mut rule_indices: Vec<usize> = (rules_start..graph.steps.len()).collect();
    rule_indices.extend(ran.waits_for(request.package));
    rule_indices.extend(recipe_installs(request.package, &built));
    let inputs = link_inputs(request.package, &built, request);
    inputs.add_to(&mut link.build);
    let unity = manifest.unity(cuno_manifest::Os::from(target.os()), profile);
    let pch_header = preflight.pch_header();
    let mut unmatched: Option<Vec<cuno_manifest::UnityExclude>> = None;
    for products in products {
        let offset = graph.steps.len();
        let plan = Plan {
            package,
            sources: &sources,
            products,
            layout: &Layout::new(target_dir, profile, root, host, target)
                .running_in(request.runs_in),
            kind: tool.selected.kind,
            version: tool.selected.version,
            program: &tool.selected.executable,
            sanitizer_runtime: tool.sanitizer_runtime,
            compile: &compile,
            link: (&link.build, &link.profile),
            color: shell.uses_color(),
            dependency_libraries: &inputs.libraries,
            run_dirs: &inputs.run_dirs,
            unity: unity.as_deref(),
            pch: pch_header.map(|h| (h, manifest.package.lang)),
        };
        // A program build is the one batched plan of a package.
        if graph::batches(&plan) {
            unmatched = Some(
                (graph::unmatched_unity_excludes(&plan).into_iter())
                    .cloned()
                    .collect(),
            );
        }
        before.push(before_steps(&plan));
        let planned = graph::plan(&plan);
        graph.append(planned);
        make_links_wait(&mut graph, offset, &inputs.waits);
        make_compiles_wait(&mut graph, offset, &rule_indices);
    }
    // The package warns about its own patterns here; the workspace's
    // patterns, matched against every member's sources, are warned about
    // for the workspace (`build.md`, "Build settings").
    let (unmatched_workspace, own): (Vec<_>, Vec<_>) =
        (unmatched.clone().into_iter().flatten()).partition(|e| e.workspace_root.is_some());
    for exclude in own {
        shell.warning(unmatched_unity_exclude(&exclude, root, request.runs_in));
    }
    let unmatched_workspace = unmatched.map(|_| unmatched_workspace);

    // Every path the plan would write, measured before anything runs, so a
    // path Windows cannot hold stops every compiler the same way.
    // `cuno test` also writes each run's results under the test directory,
    // named once it runs; the longest those names can be stands in for them.
    let scratch = match goal {
        Goal::Test => Some(longest_scratch(&layout)),
        Goal::Bench => Some(longest_bench_scratch(&layout)),
        Goal::Build | Goal::Run { .. } | Goal::Check { .. } => None,
    };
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
    // What LLVM links or archives, which it cannot write into a directory
    // holding `%` (toolchain.md, "Linker"): a build that links nothing is
    // left alone.
    crate::ascii::check_percent(
        tool.selected.kind,
        &layout,
        graph.steps.iter().flat_map(|step| match step.kind {
            StepKind::Link { .. } | StepKind::Archive { .. } | StepKind::LinkShared { .. } => {
                std::iter::once(step.output.as_path())
                    .chain(step.kind.also_required().iter().map(PathBuf::as_path))
                    .collect::<Vec<_>>()
            }
            StepKind::Compile { .. }
            | StepKind::Check { .. }
            | StepKind::Rule { .. }
            | StepKind::Recipe { .. } => Vec::new(),
        }),
    )?;
    // Claimed only now, after the checks: a build they refuse writes
    // nothing (`build.md`, "Output directory").
    let claimed = layout::claim(target_dir);
    write_before_steps(&before, &claimed)?;
    Ok(Planned {
        graph,
        layout,
        mode,
        exe,
        executables,
        benches,
        test,
        unmatched_workspace,
        claimed,
    })
}

/// The warning for a `unity-exclude` pattern of the package at `root`, or
/// of its workspace, that matches no source batched, its file named from
/// `runs_in` (`docs/en/specs/build.md`, "Build settings").
fn unmatched_unity_exclude(
    exclude: &cuno_manifest::UnityExclude,
    root: &Path,
    runs_in: &Path,
) -> String {
    let file = exclude
        .workspace_root
        .as_deref()
        .unwrap_or(root)
        .join("Cuno.toml");
    format!(
        "`{}` in unity-exclude of {} matches no source that is batched",
        exclude.pattern,
        cuno_manifest::shown_path(&file, runs_in).display()
    )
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
    /// once, which a macOS or Linux link records as rpaths
    /// (`docs/en/specs/dependencies.md`, "System libraries (Vulkan SDK,
    /// etc.)").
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
        // Every library it makes: a recipe may install several, each
        // named in its `links` (`dependencies.md`, "Using existing
        // libraries through recipes").
        for built in built.iter().filter(|b| b.package == *name) {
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

/// What cuno writes for one plan before its steps run: the unity batches,
/// with the directory they are kept in, and the precompiled header's
/// files. Collected while the build is planned and written only once every
/// path it would write is measured, so a build refused for a path Windows
/// cannot hold leaves nothing behind (`docs/en/specs/build.md`, "Output
/// directory").
struct BeforeSteps {
    unity_dir: PathBuf,
    unity: Vec<graph::UnityFile>,
    pch: Option<graph::PchFiles>,
}

/// What `plan` has cuno write before its steps run.
fn before_steps(plan: &Plan<'_>) -> BeforeSteps {
    BeforeSteps {
        unity_dir: plan.layout.unity_dir(plan.package),
        unity: graph::unity_files(plan),
        pch: graph::pch_files(plan, graph::purpose(plan)),
    }
}

/// Writes `all`, which lie under the output directory. `_claimed` is the
/// proof that it was marked before they land in it, and is not read: a
/// fresh directory holding these files and no mark would be one `cuno
/// clean` refuses.
fn write_before_steps(all: &[BeforeSteps], _claimed: &layout::Claimed) -> Result<(), BuildError> {
    for one in all {
        write_unity_files(&one.unity_dir, &one.unity)?;
        if let Some(files) = &one.pch {
            write_pch_stub(files)?;
        }
    }
    Ok(())
}

/// Readies what `plan`'s precompiled header is made from. A step that
/// made cl's PCH whose `.pch` is gone is made to run again: `/Fp` writes it
/// beside the step's output, the object, so the record alone would leave
/// the step done while every source using the PCH fails to open it. The
/// file cuno writes for the step, where it writes one, is also written
/// here. Its text is fixed for its name, so it is dated long ago, since one
/// written just before its step would be too new for the step to be
/// recorded (`docs/en/specs/build.md`, "Deciding what changed").
fn write_pch_stub(files: &graph::PchFiles) -> Result<(), BuildError> {
    if files.made && files.output != files.pch && !files.pch.is_file() {
        let _ = std::fs::remove_file(crate::state::state_path(&files.output));
    }
    let Some(text) = files.written.as_ref().filter(|_| files.made) else {
        return Ok(());
    };
    if std::fs::read_to_string(&files.source).is_ok_and(|held| held == *text) {
        return Ok(());
    }
    let written = files
        .source
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| std::fs::write(&files.source, text))
        .and_then(|()| {
            std::fs::File::options()
                .write(true)
                .open(&files.source)
                // A day after the epoch, which every file system can hold.
                .and_then(|f| {
                    f.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(86_400))
                })
        });
    written.map_err(|e| BuildError::Unwritten {
        file: files.source.display().to_string(),
        reason: e.to_string(),
    })
}

/// Writes each unity file `plan` compiles that is not there yet, and
/// removes those of the directory it no longer plans
/// (`docs/en/specs/build.md`, "Build settings").
fn write_unity_files(dir: &Path, files: &[graph::UnityFile]) -> Result<(), BuildError> {
    // A batch no longer planned is removed, with what its step left beside it,
    // so the directory holds only the batches this build compiles.
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            let batch = files.iter().any(|f| {
                path.file_name()
                    .zip(f.path.file_name())
                    .is_some_and(|(held, planned)| {
                        held.to_string_lossy()
                            .starts_with(&*planned.to_string_lossy())
                    })
            });
            if !batch {
                let _ = std::fs::remove_file(&path);
            }
        }
    }
    for file in files {
        let text = file.text();
        // A batch is named after its text, so one already there holds that
        // text; it is read anyway, so one left half written is written again.
        if std::fs::read_to_string(&file.path).is_ok_and(|held| held == text) {
            continue;
        }
        // Dated as its newest source, so it is not newer than what it
        // holds: written just before its step, it would otherwise be too new
        // to record, and the batch would compile again on the next build.
        // Safe because a batch's name is a hash of its text: a file of one
        // name never holds another list.
        let newest = (file.sources.iter())
            .filter_map(|s| std::fs::metadata(s).and_then(|m| m.modified()).ok())
            .max();
        let written = file
            .path
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(&file.path, &text))
            .and_then(|()| match newest {
                Some(time) => std::fs::File::options()
                    .write(true)
                    .open(&file.path)
                    .and_then(|f| f.set_modified(time)),
                None => Ok(()),
            });
        if let Err(e) = written {
            return Err(BuildError::Unwritten {
                file: file.path.display().to_string(),
                reason: e.to_string(),
            });
        }
    }
    Ok(())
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
    before: &mut Vec<BeforeSteps>,
    built: &mut Vec<BuiltLibrary>,
    shell: &mut Shell,
    ran: &RanRules<'_, '_>,
) -> Result<(), BuildError> {
    let color = shell.uses_color();
    // An installed library (`system = true`) has no sources of cuno's: its
    // root is where it is installed, `/usr` on Linux, whose `src/` is not
    // its body (`dependencies.md`, "System libraries (Vulkan SDK, etc.)").
    // A header-only library from the index has none either: its archive's
    // `src/` is not a body of cuno's.
    let scanned = match &dependency.kind {
        PackageKind::Recipe(recipe) => {
            return plan_recipe(
                &request.toolchain,
                request.profile,
                request.host,
                request.target,
                dependency,
                recipe,
                // The root package's, which its program is built with.
                request
                    .package
                    .manifest
                    .profile_settings(request.profile)
                    .sanitize,
                graph,
                built,
            );
        }
        PackageKind::Sources => true,
        PackageKind::HeaderOnly | PackageKind::Installed | PackageKind::Listed(_) => false,
    };
    let tool = &request.toolchain;
    let name = &dependency.manifest.package.name;
    let mut sources = if !scanned {
        // A library whose recipe lists its sources is built from those
        // alone, each a C or C++ source, which `recipe::read` checked.
        let listed = match &dependency.kind {
            PackageKind::Listed(listed) => listed.sources.as_slice(),
            _ => &[],
        };
        sources::Sources {
            bins: Vec::new(),
            body: listed
                .iter()
                .map(|path| sources::Source {
                    lang: sources::language(path).expect("a recipe lists only C and C++ sources"),
                    path: path.clone(),
                })
                .collect(),
            integration_tests: Vec::new(),
            test_helpers: Vec::new(),
            warnings: Vec::new(),
        }
    } else {
        sources::classify_dependency(
            dependency.root(),
            &dependency.manifest,
            request.target_dir,
            request.host,
        )?
    };
    for warning in &sources.warnings {
        if matches!(warning.why, sources::NotBuilt::ModuleInterface(_)) {
            shell.warning(warning);
        }
    }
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
        include_generated_dirs(
            &mut settings.include_dirs,
            dependency,
            ran.rules,
            own.as_ref()
                .map(|(rules, _)| (rules.gen_dir.as_path(), &rules.steps[..])),
        );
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
    // A match, so adding a kind requires deciding what a dependent links.
    // A library holding C++ counts as C++ for the dependent's link, static
    // or shared: the C++ driver brings what a shared library cannot link
    // itself, such as clang's sanitizer runtime for C++
    // (`docs/en/specs/build.md`, "Linking").
    let holds_cxx = sources.body.iter().any(|s| s.lang == Lang::Cxx);
    let (library, cxx) = match dependency.manifest.lib.as_ref().map(|lib| lib.kind) {
        Some(LibKind::Static) => (Some(Library::Static(name)), holds_cxx),
        Some(LibKind::Shared) => (Some(Library::Shared(name)), holds_cxx),
        Some(LibKind::HeaderOnly) | None => (None, false),
    };
    let offset = graph.steps.len();
    // A dependency's precompiled header and unity build are its own, in
    // the root's profile. Its runtime and sanitizers are the root's, which
    // the root's `preflight` checked, so its header is checked here alone.
    let pch_header = crate::preflight::precompiled_header(
        &dependency.manifest,
        request.target,
        request.profile,
    )?;
    let unity = dependency.manifest.unity(
        cuno_manifest::Os::from(request.target.os()),
        request.profile,
    );
    let plan = Plan {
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
        .running_in(request.runs_in)
        .for_dependency(dependency.root()),
        kind: tool.selected.kind,
        version: tool.selected.version,
        program: &tool.selected.executable,
        sanitizer_runtime: tool.sanitizer_runtime,
        compile: &compile,
        link: (&link.build, &link.profile),
        color,
        dependency_libraries: &inputs.libraries,
        run_dirs: &inputs.run_dirs,
        unity: unity.as_deref(),
        pch: pch_header
            .as_deref()
            .map(|h| (h, dependency.manifest.package.lang)),
    };
    before.push(before_steps(&plan));
    let planned = graph::plan(&plan);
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

/// Makes every link from `offset` on in `graph` wait for `steps`, indices
/// into the same graph, which make the library files it takes from another
/// plan. [`Graph::append`] keeps an earlier plan's indices as they are.
fn make_links_wait(graph: &mut Graph, offset: usize, steps: &[usize]) {
    for step in graph.steps.iter_mut().skip(offset) {
        // A match, so adding a kind requires deciding whether it links.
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
        // A match, so adding a kind requires deciding whether it reads what
        // rules make.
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
    let mut built = build_members(std::slice::from_ref(request), &[request.package], shell)?;
    Ok(built.remove(0))
}

/// Builds every one of `requests`, a workspace's members, as one graph:
/// each planned as a root is, and a step two of them plan, a dependency
/// they share, kept once; then one `Finished` line. Members sharing a
/// dependency that would build it with different binary-compatibility
/// settings are refused before anything runs (`docs/en/specs/manifest.md`,
/// "What is shared"). Every request shares the output directory, the
/// profile, the toolchain and where its steps run. compile_commands.json
/// describes `described`: every member of the workspace, whatever is built.
/// It is written whether the build succeeds, fails, or cannot be planned
/// (`docs/en/specs/build.md`, "Output"). Returns what each one built, in the
/// order of `requests`.
pub fn build_members(
    requests: &[Request<'_>],
    described: &[&ResolvedPackage],
    shell: &mut Shell,
) -> Result<Vec<Built>, BuildError> {
    let first = &requests[0];
    let Request {
        target_dir,
        profile,
        host,
        target,
        bundled,
        ..
    } = *first;
    let tool = &first.toolchain;
    // compile_commands.json, built from plans of the editors' own (the dev
    // build's), with the warnings that building it gave. The dev build's
    // rules may fail to plan where this build's did not; the file is the
    // editors', so that failure is only a warning. Used below both when
    // planning fails and on the thread that runs alongside the graph.
    let describe = || {
        let mut warnings = Vec::new();
        let written = compile_commands(
            described,
            first.runs_in,
            first.members,
            target_dir,
            (host, target),
            tool,
            bundled,
            &mut |warning| warnings.push(warning),
        );
        (written, warnings)
    };
    // A planning error comes after the compiler is decided, so the editors'
    // file can still be written. Nothing else runs then, so it is written
    // here, before the error is reported (`docs/en/specs/build.md`,
    // "Output").
    let planned = same_compatibility(requests).and_then(|()| {
        (requests.iter())
            .map(|request| plan(request, shell))
            .collect::<Result<Vec<_>, _>>()
    });
    let plans = match planned {
        Ok(plans) => plans,
        Err(error) => {
            show_compile_commands(describe(), Some(&error), shell);
            return Err(error);
        }
    };
    // A workspace's pattern is warned about when it matched no member's
    // sources, which only a build of every member can determine
    // (`build.md`, "Build settings").
    let every_member = !first.members.is_empty() && requests.len() == first.members.len();
    // A member that batches nothing has nothing for them to match; a
    // build in which none batches has nothing to report.
    let unmatched: Vec<_> = (plans.iter())
        .filter_map(|p| p.unmatched_workspace.clone())
        .collect();
    if every_member && !unmatched.is_empty() {
        let mut warned: Vec<&cuno_manifest::UnityExclude> = Vec::new();
        for exclude in unmatched.iter().flatten() {
            if unmatched.iter().all(|u| u.contains(exclude)) && !warned.contains(&exclude) {
                warned.push(exclude);
                shell.warning(unmatched_unity_exclude(
                    exclude,
                    first.package.root(),
                    first.runs_in,
                ));
            }
        }
    }
    // Once the build is planned, compile_commands.json is written on a
    // thread of its own while the graph runs, and joined before the build
    // reports, whether the build failed or not (`docs/en/specs/build.md`,
    // "Output").
    let (ran, written) = std::thread::scope(|scope| {
        let written = scope.spawn(describe);
        let ran = (|| -> Result<_, BuildError> {
            let mut graph = Graph::default();
            // Each output in `graph`, so another member's step making it is
            // kept once.
            let mut made: std::collections::HashMap<PathBuf, usize> =
                std::collections::HashMap::new();
            let mut members = Vec::new();
            let mut mode = Mode::Compile;
            // Every request carries the settings' one output directory, so the
            // first plan's claim stands for every member's.
            let mut claimed = None;
            for planned in plans {
                claimed.get_or_insert(planned.claimed);
                mode = planned.mode;
                join(&mut graph, &mut made, planned.graph)?;
                members.push((
                    planned.layout,
                    planned.exe,
                    planned.executables,
                    planned.test,
                    planned.benches,
                ));
            }
            let verb = match mode {
                Mode::Compile => "Compiling",
                Mode::Check => "Checking",
            };
            // What rules copy beside the executables, and where: settled now, so
            // two packages placing one path stop the build before anything runs
            // (`build.md`, "Custom rules", `beside-executables`). A check makes no
            // executable, and so copies nothing.
            let beside_targets: Vec<(PathBuf, Vec<String>)> = match mode {
                Mode::Check => Vec::new(),
                Mode::Compile => requests
                    .iter()
                    .filter_map(|request| {
                        let name = &request.package.manifest.package.name;
                        let layout =
                            Layout::new(target_dir, profile, request.package.root(), host, target);
                        let dir = match request.goal {
                            Goal::Build | Goal::Run { .. } => layout.profile_dir().to_owned(),
                            Goal::Test => layout.for_tests().test_dir().join(name).join("bin"),
                            Goal::Bench => layout.bench_dir().join(name).join("bin"),
                            Goal::Check { .. } => return None,
                        };
                        let packages = std::iter::once(name.clone())
                            .chain(
                                (request.package.dependencies_in_build_order().into_iter())
                                    .map(|d| d.manifest.package.name.clone()),
                            )
                            .collect();
                        Some((dir, packages))
                    })
                    .collect(),
            };
            let gen_dir = |package: &str| {
                Layout::new(target_dir, profile, first.package.root(), host, target)
                    .gen_dir(package)
            };
            let placements = crate::beside::placements(&graph, &beside_targets, &gen_dir)?;
            let packages: Vec<&ResolvedPackage> = requests.iter().map(|r| r.package).collect();
            run_graph(
                &GraphRun {
                    packages: &packages,
                    runs_in: first.runs_in,
                    _claimed: claimed
                        .as_ref()
                        .expect("a build plans at least one package"),
                    tool,
                    profile,
                    // The profile's directory is the same for every member,
                    // whose root does not enter it.
                    records_dir: Layout::new(
                        target_dir,
                        profile,
                        first.package.root(),
                        host,
                        target,
                    )
                    .profile_dir()
                    .to_owned(),
                    host,
                    target,
                    jobs: first.jobs,
                    spawner: first.spawner,
                    sources: first.sources,
                    verb,
                },
                &graph,
                shell,
            )?;
            Ok((members, beside_targets, placements))
        })();
        let written = written
            .join()
            .unwrap_or_else(|panic| std::panic::resume_unwind(panic));
        (ran, written)
    });
    show_compile_commands(written, None, shell);
    let (members, beside_targets, placements) = ran?;
    // Beside the executables of the profile, where the tests find them
    // too, as a shared dependency cuno built is.
    for request in requests {
        place_recipe_shared_libraries(
            request.package,
            &Layout::new(target_dir, profile, request.package.root(), host, target),
        )?;
    }
    // A package the project still has keeps its copies when it was not
    // built this time; one it no longer has (renamed, or a dependency
    // dropped) has them removed.
    let known: std::collections::HashSet<String> = (described.iter().copied())
        .chain(requests.iter().map(|r| r.package))
        .flat_map(|p| {
            std::iter::once(p.manifest.package.name.clone()).chain(
                (p.dependencies_in_build_order().into_iter())
                    .map(|d| d.manifest.package.name.clone()),
            )
        })
        .collect();
    crate::beside::place(&beside_targets, &placements, &|p| known.contains(p))?;

    let settings: Vec<ProfileSettings> = (requests.iter())
        .map(|r| r.package.manifest.profile_settings(profile))
        .collect();
    let bracket = bracket(&settings)
        .map(|b| format!("{b} "))
        .unwrap_or_default();
    shell.status(
        "Finished",
        format!(
            "`{}` profile {bracket}in {:.2}s",
            profile.as_str(),
            first.started.elapsed().as_secs_f64()
        ),
    );
    Ok((requests.iter().zip(members))
        .map(|(request, (layout, exe, executables, test, benches))| {
            let package = &request.package.manifest.package.name;
            // Only a test build leaves executables; a check of the tests
            // links none.
            let test_executables = executables
                .into_iter()
                .filter(|_| test)
                .map(|exe| BuiltTest {
                    path: layout.test_exe(package, &exe.name),
                    name: exe.name,
                    file: exe.file.map(|f| f.path),
                    cuno_beside: exe.cuno_beside,
                })
                .collect();
            let bench_executables = benches
                .into_iter()
                .map(|bench| BuiltBench {
                    path: layout.bench_exe(package, &bench.name),
                    name: bench.name,
                    file: bench.file.path,
                })
                .collect();
            Built {
                exe,
                test_executables,
                bench_executables,
            }
        })
        .collect())
}

/// Shows what writing compile_commands.json warned of, and its failure
/// as a warning too: the file is the editors', so a build never stops for
/// it (`docs/en/specs/build.md`, "Output"). A failure for the same reason
/// as `reported`, the error the build is about to report, is not shown:
/// it would repeat that error as a warning.
fn show_compile_commands(
    (written, warnings): (
        Result<std::io::Result<Vec<PathBuf>>, BuildError>,
        Vec<String>,
    ),
    reported: Option<&BuildError>,
    shell: &mut Shell,
) {
    for warning in warnings {
        shell.warning(warning);
    }
    // In a workspace the file's error names the member, and the build's
    // does not: the same check, failed once, is the member's own error.
    let own = match &written {
        Err(BuildError::InMember { error, .. }) => Some(error.to_string()),
        _ => None,
    };
    // A module interface a rule makes is refused for the file's dev profile
    // and for the build's; the two name the same file in each profile's
    // directory, and are one reason.
    let module = |error: &BuildError| match error {
        BuildError::ModuleInterface { package, .. } => Some(package.clone()),
        BuildError::InMember { error, .. } => match error.as_ref() {
            BuildError::ModuleInterface { package, .. } => Some(package.clone()),
            _ => None,
        },
        _ => None,
    };
    if let (Err(file), Some(reported)) = (&written, reported)
        && module(file).is_some()
        && module(file) == module(reported)
    {
        return;
    }
    let written = written.map_err(|e| e.to_string());
    if let Err(e) = written.and_then(|written| written.map_err(|e| e.to_string()))
        && reported.is_none_or(|reported| {
            let reported = reported.to_string();
            reported != e && own.as_ref() != Some(&reported)
        })
    {
        shell.warning(format!("could not write {}: {e}", compdb::FILE));
    }
}

/// Adds `other`'s steps to `graph`, except a step `graph` already has,
/// making the same output, which `made` records. That step, a dependency
/// another member planned too, is kept, and what waited on the duplicate
/// waits on it. A different step making the same output, such as two
/// members' executables with the same name, is an error
/// (`docs/en/specs/manifest.md`, "What is shared").
fn join(
    graph: &mut Graph,
    made: &mut std::collections::HashMap<PathBuf, usize>,
    other: Graph,
) -> Result<(), BuildError> {
    let mut index = Vec::with_capacity(other.steps.len());
    for mut step in other.steps {
        for after in &mut step.after {
            *after = index[*after];
        }
        if let Some(&kept) = made.get(&step.output) {
            let kept_step = &graph.steps[kept];
            if *kept_step != step {
                // One package's step, planned differently for another member:
                // a dependency they share, built with each root's profile.
                if kept_step.package == step.package {
                    return Err(BuildError::BuiltDifferently {
                        package: step.package,
                    });
                }
                return Err(BuildError::SameOutput {
                    output: step.output,
                    packages: [kept_step.package.clone(), step.package],
                });
            }
            index.push(kept);
            continue;
        }
        let at = graph.steps.len();
        made.insert(step.output.clone(), at);
        index.push(at);
        graph.steps.push(step);
    }
    Ok(())
}

/// Refuses members built together that would build a dependency they share
/// with different `runtime`, `exceptions` or `rtti`, or link a shared
/// library they share with different `linker`s: a dependency is built
/// once, with its root's settings (`docs/en/specs/manifest.md`, "What is
/// shared"). A static library has no link, so a different `linker` does
/// not change it.
fn same_compatibility(requests: &[Request<'_>]) -> Result<(), BuildError> {
    for (i, a) in requests.iter().enumerate() {
        for b in &requests[i + 1..] {
            let os = cuno_manifest::Os::from(a.target.os());
            let (ours, theirs) = (
                a.package.manifest.compatibility(os),
                b.package.manifest.compatibility(os),
            );
            if ours == theirs {
                continue;
            }
            // What each builds: itself and its dependencies, so a member
            // that is another's dependency counts as shared too.
            let names = |p: &ResolvedPackage| -> Vec<String> {
                (p.dependencies_in_build_order().iter())
                    .map(|d| d.manifest.package.name.clone())
                    .chain([p.manifest.package.name.clone()])
                    .collect()
            };
            let theirs_use = names(b.package);
            let linked = |name: &str| {
                (a.package.dependencies_in_build_order().into_iter())
                    .chain([a.package])
                    .find(|p| p.manifest.package.name == name)
                    .and_then(|p| p.manifest.lib.as_ref())
                    .is_some_and(|lib| lib.kind == cuno_manifest::LibKind::Shared)
            };
            let only_linker = cuno_manifest::Compatibility {
                linker: theirs.linker,
                ..ours
            } == theirs;
            let Some(shared) = names(a.package)
                .into_iter()
                .filter(|n| theirs_use.contains(n))
                .find(|n| !only_linker || linked(n))
            else {
                continue;
            };
            // The value as written in `Cuno.toml`, or `unset` when it is not
            // written.
            fn shown<T: std::fmt::Debug>(value: Option<T>) -> String {
                value.map_or_else(|| "unset".to_owned(), |v| format!("{v:?}").to_lowercase())
            }
            let (setting, x, y) = if ours.runtime != theirs.runtime {
                ("runtime", shown(ours.runtime), shown(theirs.runtime))
            } else if ours.exceptions != theirs.exceptions {
                (
                    "exceptions",
                    shown(ours.exceptions),
                    shown(theirs.exceptions),
                )
            } else if ours.rtti != theirs.rtti {
                ("rtti", shown(ours.rtti), shown(theirs.rtti))
            } else {
                ("linker", shown(ours.linker), shown(theirs.linker))
            };
            return Err(BuildError::MembersDisagree {
                shared,
                setting,
                members: Box::new([
                    (a.package.manifest.package.name.clone(), x),
                    (b.package.manifest.package.name.clone(), y),
                ]),
            });
        }
    }
    Ok(())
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
fn longest_bench_scratch(layout: &Layout) -> PathBuf {
    layout
        .bench_dir()
        .join(cuno_core::scratch::longest_name(BENCH_SCRATCH_COMMAND))
        .join(test_result_file(MOST_TESTS, MOST_TESTS))
}

/// The command a `cuno bench` run's scratch directory is named for.
pub const BENCH_SCRATCH_COMMAND: &str = "bench";

fn longest_scratch(layout: &Layout) -> PathBuf {
    layout
        .test_dir()
        .join(cuno_core::scratch::longest_name(TEST_SCRATCH_COMMAND))
        .join(test_result_file(MOST_TESTS, MOST_TESTS))
}

/// The longest path among `outputs`, the records kept beside each, the
/// longest partial file a record is written to in each one's directory,
/// and a test run's longest `scratch` file that is over 259 characters
/// (UTF-16 units), the longest path Windows holds whatever
/// `LongPathsEnabled` is set to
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
            let [state, printed, started] = crate::state::kept_beside(output);
            let partial = crate::state::longest_partial(output);
            [output.to_owned(), state, printed, started, partial]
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

/// Why a step runs, as `-v` says it on its `Dirty` line
/// (`docs/en/specs/build.md`, "Deciding what changed"), each path shown by
/// `shown`. A match, so a new reason cannot be left without words.
fn stale_reason(why: &crate::state::Stale, shown: &dyn Fn(&Path) -> String) -> String {
    use crate::state::Stale;
    match why {
        Stale::NoRecord => "no record of an earlier build".to_owned(),
        Stale::CommandChanged => {
            "the command changed (the compiler, its arguments or its environment)".to_owned()
        }
        Stale::Missing(path) => format!("`{}` is missing", shown(path)),
        Stale::Changed(path) => format!("`{}` changed", shown(path)),
        Stale::Unreadable(path) => format!("`{}` cannot be read", shown(path)),
        Stale::Appeared(path) => {
            format!(
                "`{}` appeared where a file the step read is searched for",
                shown(path)
            )
        }
    }
}

/// `path` as the step read it, from `root` when it lies there: compared by
/// its parts as written, with `case`'s rule, and not through the links it
/// passes, so a file read through a junction is named by the junction and
/// not by where it now points. The root is tried as given and as the file
/// system spells it, since a compiler writes the long form of a root given
/// in its short form (`RUNNER~1`) or the other way round; resolving the
/// root passes through no link below it.
fn as_read(path: &Path, root: &Path, case: NameCase) -> PathBuf {
    let path = cuno_core::paths::lexical(path);
    let same = |a: &OsStr, b: &OsStr| match case {
        NameCase::Sensitive => a == b,
        NameCase::Insensitive => {
            a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
        }
    };
    let under = |root: &Path| -> Option<PathBuf> {
        let mut rest = path.components();
        for part in root.components() {
            match rest.next() {
                Some(next) if same(next.as_os_str(), part.as_os_str()) => {}
                _ => return None,
            }
        }
        Some(rest.as_path().to_path_buf())
    };
    let spelled = (std::fs::canonicalize(root).ok()).and_then(|r| cuno_core::paths::plain(&r));
    under(&cuno_core::paths::lexical(root))
        .or_else(|| spelled.and_then(|r| under(&r)))
        .unwrap_or_else(|| path.clone())
}

/// The commands `step` runs, as `-v` shows them: its own, and a rule's
/// later commands after it, each as it will run.
fn step_commands(step: &Step, jobs: usize) -> Vec<String> {
    let mut out = vec![command_line(&step.as_run(jobs))];
    if let StepKind::Rule { then, .. } = &step.kind {
        for (program, args) in then {
            let next = Step {
                program: program.clone(),
                args: args.clone(),
                color: Vec::new(),
                dependency: Vec::new(),
                response: None,
                ..step.clone()
            };
            out.push(command_line(&next));
        }
    }
    out
}

/// A step's command as `-v` shows it: the program and its arguments,
/// each quoted when it holds a space.
/// The command of `step` that failed, `command` as [`exec::FailedStep`]
/// numbers it, as a failure names it (`docs/en/specs/commands.md`, "`cuno
/// build` / `cuno check`"): as `-v` shows it, except that a response file
/// is named as `@<path>` rather than expanded, the file being left where it
/// was written for the command to be read whole.
fn failed_command(step: &Step, command: usize, run: &GraphRun<'_, '_>) -> String {
    if command > 0 {
        return (step_commands(step, run.jobs).into_iter().nth(command))
            .unwrap_or_else(|| command_line(step));
    }
    let ran = step.as_run(run.jobs);
    if ran.response.is_none() {
        return command_line(&ran);
    }
    let file = exec::response_path(&ran);
    let shown =
        cuno_core::paths::relative(&file, run.runs_in, run.host.name_case()).unwrap_or(file);
    let listed = Step {
        args: vec![format!("@{}", shown.display()).into()],
        dependency: Vec::new(),
        ..ran.into_owned()
    };
    command_line(&listed)
}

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

/// The `Finished` line's bracket, `[optimized + debuginfo]` and the like,
/// for the packages built together: `None` when they differ in it
/// (`docs/en/specs/commands.md`, "`cuno build` / `cuno check`").
fn bracket(settings: &[ProfileSettings]) -> Option<String> {
    let of = |s: &ProfileSettings| {
        let optimized = match s.opt_level {
            OptLevel::O0 => "unoptimized",
            OptLevel::O1 | OptLevel::O2 | OptLevel::O3 | OptLevel::Size => "optimized",
        };
        let debuginfo = if s.debug_info { " + debuginfo" } else { "" };
        format!("[{optimized}{debuginfo}]")
    };
    let first = of(settings.first()?);
    settings.iter().all(|s| of(s) == first).then_some(first)
}

// Crate-visible so recipe.rs's tests share these fixtures (`package`,
// `clang`, `Screen` and the Unix recipe fixtures) rather than copy them.
// Recipe tests that check what `plan` makes of a recipe stay here.
#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// cuno compiles, and names the files of, a package built from its
    /// sources; a header-only or installed library is not built, so neither
    /// the build nor `cuno metadata` names a file for it. (A recipe's and a
    /// listed one's kinds need a fetched recipe to make, and are held by the
    /// exhaustive match.)
    ///
    /// Mutation: count an installed or a header-only library as compiled,
    /// or a package of sources as not; this test fails.
    #[test]
    fn cuno_compiles_a_package_of_sources_and_not_an_installed_one() {
        use cuno_manifest::PackageKind;
        assert!(compiled_by_cuno(&PackageKind::Sources));
        assert!(!compiled_by_cuno(&PackageKind::HeaderOnly));
        assert!(!compiled_by_cuno(&PackageKind::Installed));
    }

    /// The `Finished` bracket is the packages' when they agree on it,
    /// whatever else differs, and none when they differ
    /// (`docs/en/specs/commands.md`, "`cuno build` / `cuno check`").
    ///
    /// Mutation: take the first package's bracket, or compare every
    /// setting; this test fails.
    #[test]
    fn the_finished_bracket_is_left_out_when_packages_differ() {
        let of = |opt_level, debug_info, lto| ProfileSettings {
            opt_level,
            debug_info,
            debug_assertions: true,
            lto,
            sanitize: Default::default(),
            coverage: false,
        };
        let dev = of(OptLevel::O0, true, false);
        assert_eq!(
            bracket(&[dev]).as_deref(),
            Some("[unoptimized + debuginfo]")
        );
        // `lto` is not shown, so it does not make them differ.
        assert_eq!(
            bracket(&[dev, of(OptLevel::O0, true, true)]).as_deref(),
            Some("[unoptimized + debuginfo]")
        );
        assert_eq!(
            bracket(&[
                of(OptLevel::O2, false, false),
                of(OptLevel::O3, false, false)
            ])
            .as_deref(),
            Some("[optimized]")
        );
        assert_eq!(bracket(&[dev, of(OptLevel::O2, true, false)]), None);
        assert_eq!(bracket(&[dev, of(OptLevel::O0, false, false)]), None);
    }
    use cuno_core::{Env, Verbosity};

    /// [`write_compile_commands`] for one package, outside a workspace.
    fn write_compile_commands_of(
        package: &ResolvedPackage,
        target_dir: &cuno_manifest::OutputDir,
        host: HostOs,
        target: Target,
        tool: &Toolchain<'_>,
        bundled: &Path,
    ) -> Result<std::io::Result<Vec<PathBuf>>, BuildError> {
        let env = Env::from_pairs([], NameCase::Insensitive);
        let mut shell = Shell::new(Box::new(std::io::sink()), None, &env, false);
        write_compile_commands(
            &[package],
            package.root(),
            &[],
            target_dir,
            host,
            target,
            tool,
            bundled,
            &mut shell,
        )
    }

    /// A writer a test reads back after the shell wrote to it.
    #[derive(Clone, Default)]
    pub(crate) struct Screen(pub(crate) std::sync::Arc<std::sync::Mutex<Vec<u8>>>);

    impl std::io::Write for Screen {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().write(buf)
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    fn shown(program: &str, args: &[&str]) -> String {
        command_line(&Step {
            package: "app".to_owned(),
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
            response: None,
            whole_machine: None,
            incremental: None,
        })
    }

    /// A step of `package`, for what [`PackageLines`] shows of it.
    fn step_of(package: &str) -> Step {
        Step {
            package: package.to_owned(),
            kind: StepKind::Link { bin: "x".into() },
            program: "tool".into(),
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
            response: None,
            whole_machine: None,
            incremental: None,
        }
    }

    /// The lines of a run whose project is `app` and whose dependency is
    /// `lib`, shown on a screen a test reads back.
    fn package_lines() -> (PackageLines, Shell, Screen) {
        let screen = Screen::default();
        let shell = Shell::new(
            Box::new(screen.clone()),
            Some(cuno_core::ColorChoice::Never),
            &Env::from_pairs([], NameCase::Sensitive),
            false,
        );
        let lines = PackageLines {
            verb: "Compiling",
            lines: [
                ("app".to_owned(), "app v0.1.0 (clang 22.1.8)".to_owned()),
                ("lib".to_owned(), "lib v1.0.0 (path ../lib)".to_owned()),
            ]
            .into(),
            announced: Default::default(),
            held: Vec::new(),
            dated_ahead: Default::default(),
            root: PathBuf::from("root"),
            case: NameCase::Sensitive,
            jobs: 3,
        };
        (lines, shell, screen)
    }

    fn screen_text(screen: &Screen) -> String {
        String::from_utf8(screen.0.lock().unwrap().clone()).unwrap()
    }

    /// `-v` shows a step that takes every slot as it runs, with the
    /// build's job count (`docs/en/specs/commands.md`, "Available for all
    /// commands").
    ///
    /// Mutation: show the step as planned, without the count; this test
    /// fails.
    #[test]
    fn verbose_shows_the_job_count_a_step_runs_with() {
        let (mut lines, mut shell, screen) = package_lines();
        shell.configure(None, true);
        let whole = Step {
            whole_machine: Some("--parallel".into()),
            incremental: None,
            args: vec!["--build".into(), "b".into()],
            ..step_of("app")
        };
        lines.show(Event::Started(&whole, None), &mut shell);
        let out = screen_text(&screen);
        assert!(out.contains("--build b --parallel 3`"), "{out}");
    }

    /// Output replayed from a package's up-to-date step is shown under that
    /// package's line once it is printed, not under the line printed
    /// before it; a package that runs nothing shows its output at the end
    /// with no line (`commands.md`, "`cuno build` / `cuno check`").
    ///
    /// Mutation: print replayed output at once, attribute it to the package
    /// announced first, or drop what is held at the end; this test fails.
    #[test]
    fn replayed_output_waits_for_its_package_s_line() {
        let (mut lines, mut shell, screen) = package_lines();
        let (app, lib) = (step_of("app"), step_of("lib"));
        let other = step_of("other");
        lines.show(Event::Replayed(&app, b"app's warning\n"), &mut shell);
        lines.show(Event::Replayed(&other, b"other's warning\n"), &mut shell);
        lines.show(Event::Started(&lib, None), &mut shell);
        lines.show(Event::Replayed(&lib, b"lib's warning\n"), &mut shell);
        lines.show(Event::Started(&app, None), &mut shell);
        lines.finish(&mut shell);
        assert_eq!(
            screen_text(&screen),
            "   Compiling lib v1.0.0 (path ../lib)\n\
             lib's warning\n\
             \x20  Compiling app v0.1.0 (clang 22.1.8)\n\
             app's warning\n\
             other's warning\n"
        );
    }

    /// In a workspace a member's steps run in the workspace's root, so the
    /// paths GCC is given are relative to there, the member's directory
    /// first (`docs/en/specs/manifest.md`, "What is shared").
    ///
    /// Mutation: lay a member out from its own root whatever `runs_in`
    /// is; this test fails.
    #[test]
    fn a_member_s_paths_are_written_from_the_workspace_s_root() {
        let (root, manifest) = package();
        let package = ResolvedPackage::new(root.path(), manifest);
        let gcc: &'static Selected = Box::leak(Box::new(Selected {
            kind: CompilerKind::Gcc,
            executable: PathBuf::from("gcc.exe"),
            version: Version::find_in("14.2.0").unwrap(),
            msvc: None,
            source: cuno_toolchain::select::Source::CommandLine,
        }));
        let env = Env::from_pairs([], NameCase::Insensitive);
        let fake = Fake::default();
        let workspace = root.path().parent().unwrap();
        let request = Request {
            package: &package,
            target_dir: &cuno_manifest::OutputDir::for_tests(workspace.join("target")),
            profile: Profile::DEV,
            goal: Goal::Build,
            host: HostOs::Windows,
            target: Target::native(HostOs::Windows).unwrap(),
            bundled: Path::new(BUNDLED),
            jobs: 1,
            started: Instant::now(),
            toolchain: Toolchain {
                sanitizer_runtime: None,
                selected: gcc,
                env: &env,
                rule_env: crate::toolchain::RuleEnv::new(&env, None),
                include: Vec::new(),
                bundled_include: None,
                identity: Vec::new(),
            },
            spawner: &fake,
            sources: &std::collections::BTreeMap::new(),
            runs_in: workspace,
            members: &[],
        };
        let mut shell = Shell::new(Box::new(Captured::default()), None, &env, false);
        let planned = plan(&request, &mut shell).unwrap();
        // The object, in the workspace's `target/`, from the workspace's root.
        let object = Path::new("target/debug/obj/app/src/main.cpp.obj");
        assert!(
            (planned.graph.steps.iter()).any(|s| s.args.iter().any(|a| Path::new(a) == object)),
            "{:?}",
            planned
                .graph
                .steps
                .iter()
                .map(|s| &s.args)
                .collect::<Vec<_>>()
        );
    }

    /// Joining a second member's plan keeps a step the first already made
    /// once, points what waited on it at the kept one, and refuses a
    /// different step making the same output (`docs/en/specs/manifest.md`,
    /// "What is shared").
    ///
    /// Mutation: append every step, or keep the first of two steps making
    /// one output whatever they are; this test fails.
    #[test]
    fn a_shared_step_is_kept_once() {
        let step = |package: &str, output: &str, after: &[usize]| Step {
            output: PathBuf::from(output),
            after: after.to_vec(),
            ..step_of(package)
        };
        let mut graph = Graph::default();
        let mut made = std::collections::HashMap::new();
        join(
            &mut graph,
            &mut made,
            Graph {
                steps: vec![
                    step("engine", "engine.lib", &[]),
                    step("game", "game.exe", &[0]),
                ],
            },
        )
        .unwrap();
        join(
            &mut graph,
            &mut made,
            Graph {
                // `engine.lib` second here, so what waits on it is moved to
                // where the first member put it.
                steps: vec![
                    step("editor", "editor.res", &[]),
                    step("engine", "engine.lib", &[]),
                    step("editor", "editor.exe", &[0, 1]),
                ],
            },
        )
        .unwrap();
        let outputs: Vec<&Path> = graph.steps.iter().map(|s| s.output.as_path()).collect();
        assert_eq!(
            outputs,
            [
                Path::new("engine.lib"),
                Path::new("game.exe"),
                Path::new("editor.res"),
                Path::new("editor.exe")
            ]
        );
        assert_eq!(graph.steps[3].after, [2, 0]);
        let clash = join(
            &mut graph,
            &mut made,
            Graph {
                steps: vec![step("tool", "game.exe", &[])],
            },
        );
        assert!(
            matches!(clash, Err(BuildError::SameOutput { .. })),
            "{clash:?}"
        );
    }

    /// Making a program or a library fails as a link; compiling, checking,
    /// a rule and a recipe's build fail as a compile. Every kind is covered.
    ///
    /// Mutation: report a shared library's link as a compile, or a recipe
    /// as a link; this test fails.
    #[test]
    fn which_failures_read_as_a_link() {
        let path = PathBuf::new;
        let kinds = [
            (StepKind::Compile { source: path() }, false),
            (StepKind::Check { source: path() }, false),
            (StepKind::Link { bin: "a".into() }, true),
            (StepKind::Archive { lib: "a".into() }, true),
            (
                StepKind::LinkShared {
                    lib: "a".into(),
                    import: None,
                    api_macro: "A_API".into(),
                },
                true,
            ),
            (
                StepKind::Rule {
                    input: path(),
                    also: Vec::new(),
                    then: Vec::new(),
                    beside: false,
                    dir: path(),
                },
                false,
            ),
            (
                StepKind::Recipe {
                    also: Vec::new(),
                    clean: Vec::new(),
                    stand_ins: Vec::new(),
                    progress: None,
                },
                false,
            ),
        ];
        for (kind, link) in kinds {
            assert_eq!(fails_as_link(&kind), link, "{kind:?}");
        }
    }

    /// Output replayed from a step whose compiler cuno requested color from
    /// keeps its color when cuno colors; any other step's output is the
    /// project's text, shown escaped (`commands.md`, "Format").
    ///
    /// Mutation: replay every step's output as if color had been
    /// requested, or none; this test fails.
    #[test]
    fn replayed_color_passes_only_from_a_step_asked_for_it() {
        let screen = Screen::default();
        let mut shell = Shell::new(
            Box::new(screen.clone()),
            Some(cuno_core::ColorChoice::Always),
            &Env::from_pairs([], NameCase::Sensitive),
            false,
        );
        let (mut lines, ..) = package_lines();
        let red = b"\x1b[31mred\x1b[0m\n";
        let mut asked = step_of("app");
        asked.color = vec!["-fcolor-diagnostics".into()];
        // Its line out first, so what is replayed is shown at once.
        lines.show(Event::Started(&step_of("app"), None), &mut shell);
        lines.show(Event::Replayed(&asked, red), &mut shell);
        assert!(screen_text(&screen).contains("\x1b[31mred"));
        let before = screen_text(&screen).len();
        lines.show(Event::Replayed(&step_of("app"), red), &mut shell);
        assert!(!screen_text(&screen)[before..].contains('\x1b'));
    }

    /// `cuno lint` runs the rules as a build does, and shows them as it
    /// does: the package's line before the first step it runs, its output
    /// under it (`commands.md`, "`cuno lint`").
    ///
    /// Mutation: run the rules without the package lines; this test fails.
    #[test]
    fn running_rules_shows_the_package_s_line() {
        struct Says;
        impl Spawner for Says {
            fn run(&self, step: &Step, _env: &Env, _cwd: &Path) -> io::Result<Output> {
                std::fs::create_dir_all(step.output.parent().unwrap())?;
                std::fs::write(&step.output, "made")?;
                Ok(Output {
                    success: true,
                    stdout: b"the rule says hello\n".to_vec(),
                    stderr: Vec::new(),
                })
            }
        }
        let (root, manifest) = package_with(
            "[[build.rule]]\ninputs = [\"data/*.txt\"]\n\
             command = [\"tools/tool.exe\", \"{in}\", \"{out}\"]\noutputs = [\"{stem}.h\"]\n",
            &[],
        );
        for (file, text) in [("tools/tool.exe", ""), ("data/x.txt", "x")] {
            let path = root.path().join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        let env = Env::from_pairs([], NameCase::host());
        let tool = Toolchain {
            sanitizer_runtime: None,
            selected: clang(Version::find_in("22.1.8").unwrap()),
            env: &env,
            rule_env: crate::toolchain::RuleEnv::new(&env, None),
            include: Vec::new(),
            bundled_include: None,
            identity: vec![OsString::from("22.1.8")],
        };
        let screen = Screen::default();
        let mut shell = Shell::new(
            Box::new(screen.clone()),
            Some(cuno_core::ColorChoice::Never),
            &env,
            false,
        );
        let host = HostOs::current();
        run_rules(
            &ResolvedPackage::new(root.path(), manifest),
            &cuno_manifest::OutputDir::for_tests(root.path().join("target")),
            host,
            Target::native(host).unwrap(),
            &tool,
            1,
            &Says,
            &std::collections::BTreeMap::new(),
            &[],
            &mut shell,
        )
        .unwrap();
        assert_eq!(
            screen_text(&screen),
            "   Compiling app v0.1.0 (clang 22.1.8)\nthe rule says hello\n"
        );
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
    use cuno_manifest::RecipeBuild;
    use cuno_toolchain::Version;
    use cuno_toolchain::compiler::CompilerKind;
    use cuno_toolchain::select::Selected;

    use crate::exec::Output;
    use crate::input::tests::BUNDLED;

    /// Stands in for clang: writes each step's output, and a compile's
    /// dependency file naming its source, and fails when told to. It notes
    /// how many steps ran at once.
    #[derive(Default)]
    struct Fake {
        runs: AtomicUsize,
        fail: AtomicBool,
        running: AtomicUsize,
        most: AtomicUsize,
        hold: Duration,
        compiles: Mutex<Vec<Vec<OsString>>>,
    }

    impl Spawner for Fake {
        fn run(&self, step: &Step, _env: &Env, _cwd: &Path) -> io::Result<Output> {
            self.runs.fetch_add(1, Ordering::SeqCst);
            if matches!(step.kind, StepKind::Compile { .. }) {
                self.compiles.lock().unwrap().push(step.args.clone());
            }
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
    pub(crate) fn package_with(extra: &str, sources: &[&str]) -> (tempfile::TempDir, Manifest) {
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
    pub(crate) fn clang(version: Version) -> &'static Selected {
        Box::leak(Box::new(Selected {
            kind: CompilerKind::Clang,
            executable: PathBuf::from("clang.exe"),
            version,
            msvc: None,
            source: cuno_toolchain::select::Source::CommandLine,
        }))
    }

    pub(crate) fn package() -> (tempfile::TempDir, Manifest) {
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
        /// Whether the shell writes to a terminal, which alone draws the
        /// progress line.
        terminal: bool,
        /// The system built on and for.
        host: HostOs,
    }

    impl Default for Options<'_> {
        fn default() -> Self {
            Options {
                goal: Goal::Build,
                profile: Profile::DEV,
                jobs: 1,
                verbose: false,
                quiet: true,
                ago: Duration::ZERO,
                terminal: false,
                host: HostOs::Windows,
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
            host: options.host,
            target: Target::native(options.host).unwrap(),
            bundled: Path::new(BUNDLED),
            jobs: options.jobs,
            started: Instant::now() - options.ago,
            toolchain: Toolchain {
                sanitizer_runtime: None,
                selected: clang(version),
                env: &env,
                rule_env: crate::toolchain::RuleEnv::new(&env, None),
                include: Vec::new(),
                bundled_include: None,
                identity: vec![OsString::from("22.1.8")],
            },
            spawner: fake,
            sources: &std::collections::BTreeMap::new(),
            runs_in: package.root(),
            members: &[],
        };
        let out = Captured::default();
        let mut shell = Shell::new(Box::new(out.clone()), None, &env, options.terminal);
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

    /// Builds the package at `root` as `build_with` does, and says whether
    /// the rules' environment was built on the way.
    fn builds_the_rule_env(root: &Path, manifest: &Manifest) -> bool {
        let env = Env::from_pairs([], NameCase::Insensitive);
        let package = ResolvedPackage::new(root, manifest.clone());
        let fake = Fake::default();
        let request = Request {
            package: &package,
            target_dir: &cuno_manifest::OutputDir::for_tests(root.join("target")),
            profile: Profile::DEV,
            goal: Goal::Build,
            host: HostOs::Windows,
            target: Target::native(HostOs::Windows).unwrap(),
            bundled: Path::new(BUNDLED),
            jobs: 1,
            started: Instant::now(),
            toolchain: Toolchain {
                sanitizer_runtime: None,
                selected: clang(Version::find_in("22.1.8").unwrap()),
                env: &env,
                rule_env: crate::toolchain::RuleEnv::new(&env, None),
                include: Vec::new(),
                bundled_include: None,
                identity: vec![OsString::from("22.1.8")],
            },
            spawner: &fake,
            sources: &std::collections::BTreeMap::new(),
            runs_in: package.root(),
            members: &[],
        };
        let mut shell = Shell::new(Box::new(Captured::default()), None, &env, false);
        build(&request, &mut shell).unwrap();
        request.toolchain.rule_env.is_built()
    }

    /// A rule step runs in the rules' environment, with the user's `PATH`
    /// before the toolchain's, while a compile runs in the toolchain's
    /// (`docs/en/specs/build.md`, "Custom rules").
    ///
    /// Mutation: give the graph's rule steps the toolchain's environment;
    /// this test fails.
    #[test]
    fn a_rule_step_runs_with_the_user_s_path_first() {
        struct Paths(Mutex<Vec<(bool, Option<std::ffi::OsString>)>>);
        impl Spawner for Paths {
            fn run(&self, step: &Step, env: &Env, _cwd: &Path) -> io::Result<Output> {
                let rule = matches!(step.kind, StepKind::Rule { .. });
                (self.0.lock().unwrap()).push((rule, env.get("PATH").map(OsStr::to_owned)));
                std::fs::create_dir_all(step.output.parent().unwrap())?;
                std::fs::write(&step.output, "made")?;
                Ok(Output {
                    success: true,
                    stdout: Vec::new(),
                    stderr: Vec::new(),
                })
            }
        }
        let (root, manifest) = package_with(
            "[[build.rule]]\ninputs = [\"data/*.txt\"]\n\
             command = [\"tools/tool.exe\", \"{in}\", \"{out}\"]\noutputs = [\"{stem}.h\"]\n",
            &[],
        );
        for (file, text) in [("tools/tool.exe", ""), ("data/x.txt", "x")] {
            let path = root.path().join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        let (toolchain_dir, user_dir) = (root.path().join("toolchain"), root.path().join("user"));
        let env = Env::from_pairs(
            [("PATH".into(), toolchain_dir.clone().into_os_string())],
            NameCase::Insensitive,
        );
        let package = ResolvedPackage::new(root.path(), manifest);
        let spawner = Paths(Mutex::new(Vec::new()));
        let request = Request {
            package: &package,
            target_dir: &cuno_manifest::OutputDir::for_tests(root.path().join("target")),
            profile: Profile::DEV,
            goal: Goal::Build,
            host: HostOs::Windows,
            target: Target::native(HostOs::Windows).unwrap(),
            bundled: Path::new(BUNDLED),
            jobs: 1,
            started: Instant::now(),
            toolchain: Toolchain {
                sanitizer_runtime: None,
                selected: clang(Version::find_in("22.1.8").unwrap()),
                env: &env,
                rule_env: crate::toolchain::RuleEnv::new(&env, Some(user_dir.as_os_str())),
                include: Vec::new(),
                bundled_include: None,
                identity: vec![OsString::from("22.1.8")],
            },
            spawner: &spawner,
            sources: &std::collections::BTreeMap::new(),
            runs_in: package.root(),
            members: &[],
        };
        let mut shell = Shell::new(Box::new(Captured::default()), None, &env, false);
        build(&request, &mut shell).unwrap();
        let first = |path: &Option<std::ffi::OsString>| {
            std::env::split_paths(path.as_deref().unwrap())
                .next()
                .unwrap()
        };
        let ran = spawner.0.into_inner().unwrap();
        assert!(ran.iter().any(|(rule, _)| *rule), "{ran:?}");
        for (rule, path) in &ran {
            let expected = if *rule { &user_dir } else { &toolchain_dir };
            assert_eq!(&first(path), expected, "rule: {rule}");
        }
    }

    /// The rules' environment is built only for a build with a rule: a
    /// build without one never resolves the `PATH` it is made of (#934).
    ///
    /// Mutations:
    /// - build it in `Toolchain::new` or in `RuleEnv::new`
    /// - never build it, giving a rule the toolchain's environment
    ///
    /// Each makes this test fail.
    #[test]
    fn the_rule_environment_is_built_only_for_a_rule() {
        let (root, manifest) = package();
        assert!(!builds_the_rule_env(root.path(), &manifest));
        let (root, manifest) = package_with(
            "[[build.rule]]\ninputs = [\"data/*.txt\"]\n\
             command = [\"tools/tool.exe\", \"{in}\", \"{out}\"]\noutputs = [\"{stem}.h\"]\n",
            &[],
        );
        for (file, text) in [("tools/tool.exe", ""), ("data/x.txt", "x")] {
            let path = root.path().join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        assert!(builds_the_rule_env(root.path(), &manifest));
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
    /// Mutations:
    /// - give no stand-ins to GCC
    /// - give them to another compiler, to Linux or to a static recipe
    /// - look in another directory
    /// - change their order
    /// - name only the first library's
    /// - give a recipe's steps another package
    ///
    /// Each makes this test fail.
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
            // A recipe's steps are its package's, whose line they show under.
            assert!(
                (planned.graph.steps.iter())
                    .filter(|s| matches!(s.kind, StepKind::Recipe { .. }))
                    .all(|s| s.package == "g")
            );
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
    /// a DLL's body copies it again. A DLL named differently from its
    /// import library (GLFW's `glfw3.dll` for `glfw3dll`) is read under its
    /// own name, not the name the import library would give, and only DLLs
    /// are read, of either case. On Linux, where the shared library is the
    /// file linked, it reads none.
    ///
    /// Mutations:
    /// - read the names the links give whatever was installed
    /// - read every file, or only lower-case `.dll`
    /// - leave them unsorted
    /// - read on Linux
    ///
    /// Each makes this test fail.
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
        // Beside a file that is not a DLL; NTFS lists `b.dll` before `C.DLL`,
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
            profile: Profile::DEV,
            goal: Goal::Build,
            host: HostOs::Windows,
            target,
            bundled: Path::new(BUNDLED),
            jobs: 1,
            started: Instant::now(),
            toolchain: Toolchain {
                sanitizer_runtime: None,
                selected,
                env: &env,
                rule_env: crate::toolchain::RuleEnv::new(&env, None),
                include: Vec::new(),
                bundled_include: None,
                identity: Vec::new(),
            },
            spawner: &fake,
            sources: &std::collections::BTreeMap::new(),
            runs_in: package.root(),
            members: &[],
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

    /// A C package that links a library holding C++, static or shared,
    /// cuno's own or a recipe's, links with the C++ driver; one whose own
    /// libraries hold only C keeps the C driver, and a CMake recipe's
    /// library, whose language is not declared, counts as C++ (`docs/en/specs/build.md`,
    /// "Linking"). Under clang's sanitizers only the C++ driver brings
    /// the runtime's C++ part.
    ///
    /// Mutations:
    /// - in `plan_dependency`, count a shared library as C++ never;
    /// - in `plan_recipe`, count a shared recipe library as C++ never;
    /// - count every shared library as C++;
    /// - count a static library of cuno's own as C++ never.
    ///
    /// Each makes this test fail.
    #[test]
    fn a_c_package_links_a_shared_cxx_library_with_the_cxx_driver() {
        let driver = |kind: &str, own_cxx: bool, recipe: bool| -> String {
            let lib = format!("[lib]\nkind = \"{kind}\"\n");
            let (root, manifest) = package_with("c-std = \"c17\"\n", &[]);
            std::fs::remove_file(root.path().join("src/main.cpp")).unwrap();
            std::fs::write(
                root.path().join("src/main.c"),
                "int main(void) { return 0; }\n",
            )
            .unwrap();
            let mut app = ResolvedPackage::new(root.path(), manifest);
            let source = if own_cxx { "geo.cpp" } else { "geo.c" };
            let (dir, geo) = package_with(&lib, &[source]);
            std::fs::remove_file(dir.path().join("src/main.cpp")).unwrap();
            let mut geo = ResolvedPackage::new(dir.path(), geo);
            geo.manifest.package.name = "geo".into();
            app.dependencies.push(std::sync::Arc::new(geo));
            let (recipes, mini) = package_with(&lib, &[]);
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
            if recipe {
                app.dependencies.push(std::sync::Arc::new(mini));
            }
            let planned = planned_for(&app, Target::native(HostOs::Linux).unwrap());
            let link = (planned.graph.steps.iter())
                .find(|s| matches!(&s.kind, StepKind::Link { .. }))
                .unwrap();
            link.program
                .file_name()
                .unwrap()
                .to_string_lossy()
                .into_owned()
        };
        for kind in ["shared", "static"] {
            assert_eq!(
                driver(kind, true, false),
                "clang++.exe",
                "{kind}: cuno's own C++ library"
            );
            assert_eq!(
                driver(kind, false, false),
                "clang.exe",
                "{kind}: cuno's own C library"
            );
            assert_eq!(
                driver(kind, false, true),
                "clang++.exe",
                "{kind}: a CMake recipe"
            );
        }
    }

    /// A package depending on a shared recipe library `mini`, its two
    /// directories, the recipe's install directory and a Linux layout.
    #[cfg(unix)]
    pub(crate) fn with_shared_recipe() -> ([tempfile::TempDir; 2], ResolvedPackage, PathBuf, Layout)
    {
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
            Profile::DEV,
            root.path(),
            HostOs::Linux,
            Target::native(HostOs::Linux).unwrap(),
        );
        ([root, recipes], app, install, layout)
    }

    /// Writes `contents` to `path` as a read-only file (`0444`) of time
    /// `seconds` since the epoch, as an installed library may be.
    #[cfg(unix)]
    pub(crate) fn read_only(path: &Path, contents: &str, seconds: u64) -> std::time::SystemTime {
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

    /// A recipe built for a Linux target gives CMake no compiler target:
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
    /// etc.)"). Which packages have run directories is tested in
    /// `cuno_deps` (`an_installed_library_s_package_links_what_its_os_table_says`),
    /// and how each format's link records them in `flags::link`
    /// (`a_link_records_where_installed_libraries_are`); the plan here is
    /// for macOS, and Linux's takes the same.
    ///
    /// Mutations:
    /// - in `link_inputs`, take every dependency's `lib-dirs` instead
    /// - in `link_inputs`, take none
    /// - in `link_inputs`, record a directory twice
    /// - give the shared library's link (`graph::plan`) or a dependency's
    ///   (`plan_dependency`) no run directories
    ///
    /// Each makes this test fail.
    #[test]
    fn a_link_records_only_installed_libraries_run_dirs() {
        let (root, manifest) = package_with("[lib]\nkind = \"shared\"\n", &["body.cpp"]);
        // An installed library has run directories, as `cuno_deps` gives
        // one that names a variable; the others have `lib-dirs` alone.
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
                    import: None,
                    api_macro: "MID_API".into(),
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

    /// A recipe built for macOS passes CMake arm64 and the SDK the build's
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
            sanitizer_runtime: None,
            selected: clang(Version::find_in("18.1.3").unwrap()),
            env: &env,
            rule_env: crate::toolchain::RuleEnv::new(&env, None),
            include: vec![
                PathBuf::from("/usr/include/c++/13"),
                PathBuf::from("/usr/include"),
            ],
            bundled_include: None,
            identity: Vec::new(),
        };
        write_compile_commands_of(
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

    /// compile_commands.json is written alongside the graph, and the build
    /// joins that write before it reports: a failed compile still leaves
    /// the file current, and a write that fails is still reported
    /// (`build.md`, "Output").
    ///
    /// Mutations:
    /// - return the run's failure before the write's warnings are shown
    /// - leave out the write's error once it is joined
    ///
    /// Each makes this test fail.
    #[test]
    fn compile_commands_are_written_and_reported_when_a_compile_fails() {
        let (root, manifest) = package();
        let fake = Fake::default();
        fake.fail.store(true, Ordering::SeqCst);
        let failed = |result: &Result<Built, BuildError>| {
            matches!(result, Err(BuildError::Failed { link: false, .. }))
        };
        let (result, _) = build_with(root.path(), &manifest, &fake, Options::default());
        assert!(failed(&result), "{result:?}");
        assert!(root.path().join(compdb::FILE).is_file());

        let file = root.path().join(compdb::FILE);
        std::fs::remove_file(&file).unwrap();
        std::fs::create_dir(&file).unwrap();
        std::fs::write(file.join("keep"), "").unwrap();
        let (result, shown) = build_with(root.path(), &manifest, &fake, Options::default());
        assert!(failed(&result), "{result:?}");
        assert!(
            shown.contains("warning: could not write compile_commands.json: "),
            "{shown}"
        );
    }

    /// A build that cannot be planned, here a rule whose program is not
    /// found, still writes compile_commands.json before it reports the
    /// error: the editors' plan does not look for the program
    /// (`build.md`, "Output").
    ///
    /// Mutation: return the planning error before compile_commands.json
    /// is written; this test fails.
    #[test]
    fn a_build_that_cannot_be_planned_still_writes_compile_commands() {
        let (root, manifest) = package_with(
            "[[build.rule]]\ninputs = [\"data/*.txt\"]\n\
             command = [\"cuno-no-such-tool\", \"{in}\", \"{out}\"]\noutputs = [\"{stem}.h\"]\n",
            &[],
        );
        std::fs::create_dir_all(root.path().join("data")).unwrap();
        std::fs::write(root.path().join("data/v.txt"), "v").unwrap();
        let fake = Fake::default();
        let (result, shown) = build_with(root.path(), &manifest, &fake, Options::default());
        assert!(
            matches!(result, Err(BuildError::Rule(_))),
            "{result:?}\n{shown}"
        );
        assert_eq!(fake.runs.load(Ordering::SeqCst), 0, "nothing ran");
        let compdb = std::fs::read_to_string(root.path().join(compdb::FILE)).unwrap();
        assert!(compdb.contains("main.cpp"), "{compdb}");
    }

    /// compile_commands.json refuses what the build refuses for the
    /// package's settings, through the same check: the static runtime on
    /// macOS, a sanitizer the compiler lacks, and a precompiled header that
    /// is not there (`build.md`, "Linking", "Sanitizers" and "Build
    /// settings").
    ///
    /// Mutation: leave `static_runtime_available`, `refuse_sanitizers` or
    /// `precompiled_header` out of `preflight`; this test fails.
    #[test]
    fn the_editors_files_refuse_what_the_build_refuses() {
        let env = Env::from_pairs([], NameCase::Insensitive);
        let tool = Toolchain {
            sanitizer_runtime: None,
            selected: clang(Version::find_in("22.1.8").unwrap()),
            env: &env,
            rule_env: crate::toolchain::RuleEnv::new(&env, None),
            include: Vec::new(),
            bundled_include: None,
            identity: vec![OsString::from("22.1.8")],
        };
        let refused = |extra: &str, host: HostOs| {
            let (root, manifest) = package_with(extra, &[]);
            let package = ResolvedPackage::new(root.path(), manifest);
            let target_dir = cuno_manifest::OutputDir::for_tests(root.path().join("target"));
            let target = Target::native(host).unwrap();
            let editors = write_compile_commands_of(
                &package,
                &target_dir,
                host,
                target,
                &tool,
                Path::new(BUNDLED),
            )
            .map(|_| ())
            .unwrap_err();
            let build = crate::preflight::preflight(tool.selected, target, &package, Profile::DEV)
                .map(|_| ())
                .unwrap_err();
            assert_eq!(editors.to_string(), build.to_string());
            assert!(!root.path().join(compdb::FILE).exists());
            editors
        };
        assert!(matches!(
            refused("[build]\nruntime = \"static\"\n", HostOs::Macos),
            BuildError::StaticRuntimeOnMacos
        ));
        assert!(matches!(
            refused("[profile.dev]\nsanitize = [\"thread\"]\n", HostOs::Windows),
            BuildError::SanitizerNotSupported { .. }
        ));
        assert!(matches!(
            refused(
                "[profile.dev.build]\nprecompiled-header = \"src/pch.h\"\n",
                HostOs::Windows
            ),
            BuildError::NoPrecompiledHeader { .. }
        ));
    }

    /// The build refuses what the package's settings refuse, for the profile
    /// it builds and through its layers: the static runtime on macOS from
    /// `[build]`, `[platform.macos.build]` or the profile's own table, and
    /// the profile's own precompiled header; the
    /// same settings elsewhere, or in another profile, are not refused
    /// (`build.md`, "Linking" and "Build settings").
    ///
    /// Mutations, each failing this test:
    /// - plan without `preflight`'s runtime check
    /// - read the runtime for the dev profile, or for Windows
    /// - check the dev profile's precompiled header whatever is built
    #[test]
    fn the_build_refuses_its_own_profile_s_settings() {
        let fake = Fake::default();
        let refusal = |extra: &str, host: HostOs, profile: Profile| {
            let (root, manifest) = package_with(extra, &[]);
            let (result, _) = build_with(
                root.path(),
                &manifest,
                &fake,
                Options {
                    host,
                    profile,
                    ..Options::default()
                },
            );
            result.err()
        };
        let static_on_macos = |extra: &str, profile: Profile| {
            matches!(
                refusal(extra, HostOs::Macos, profile),
                Some(BuildError::StaticRuntimeOnMacos)
            )
        };
        assert!(static_on_macos(
            "[build]\nruntime = \"static\"\n",
            Profile::DEV
        ));
        assert!(static_on_macos(
            "[platform.macos.build]\nruntime = \"static\"\n",
            Profile::DEV
        ));
        let release_only = "[profile.release.build]\nruntime = \"static\"\n";
        assert!(static_on_macos(release_only, Profile::RELEASE));
        assert!(!static_on_macos(release_only, Profile::DEV));
        assert!(!matches!(
            refusal(
                "[platform.macos.build]\nruntime = \"static\"\n",
                HostOs::Windows,
                Profile::DEV
            ),
            Some(BuildError::StaticRuntimeOnMacos)
        ));
        let release_header = "[profile.release.build]\nprecompiled-header = \"src/pch.h\"\n";
        let header = |profile| {
            matches!(
                refusal(release_header, HostOs::Windows, profile),
                Some(BuildError::NoPrecompiledHeader { .. })
            )
        };
        assert!(header(Profile::RELEASE));
        assert!(!header(Profile::DEV));
    }

    /// compile_commands.json refuses a hardened package on an MSVC STL too
    /// old for it, as the build does (`build.md`, "Hardening").
    ///
    /// Mutation: give compile_commands.json's `preflight` a compiler with no
    /// toolset known; this test fails.
    #[test]
    fn the_editors_files_refuse_hardening_on_an_old_stl() {
        let env = Env::from_pairs([], NameCase::Insensitive);
        let cl = Version::find_in("19.43.34808").unwrap();
        let selected: &'static Selected = Box::leak(Box::new(Selected {
            kind: CompilerKind::Msvc,
            executable: PathBuf::from("cl.exe"),
            version: cl,
            msvc: Some(cuno_toolchain::msvc::MsvcToolset {
                dir: PathBuf::from("VC/Tools/MSVC/14.43.34808"),
                cl_version: cl,
            }),
            source: cuno_toolchain::select::Source::CommandLine,
        }));
        let tool = Toolchain {
            sanitizer_runtime: None,
            selected,
            env: &env,
            rule_env: crate::toolchain::RuleEnv::new(&env, None),
            include: Vec::new(),
            bundled_include: None,
            identity: vec![OsString::from("19.43")],
        };
        let (root, manifest) = package_with("[build]\nhardening = \"standard\"\n", &[]);
        let package = ResolvedPackage::new(root.path(), manifest);
        let target_dir = cuno_manifest::OutputDir::for_tests(root.path().join("target"));
        let written = write_compile_commands_of(
            &package,
            &target_dir,
            HostOs::Windows,
            Target::native(HostOs::Windows).unwrap(),
            &tool,
            Path::new(BUNDLED),
        );
        assert!(
            matches!(written, Err(BuildError::HardeningNeedsNewerStl { .. })),
            "{written:?}"
        );
        assert!(!root.path().join(compdb::FILE).exists());
    }

    /// When a build cannot be planned, a failure to write
    /// compile_commands.json is warned of, unless it fails for the reason
    /// the build reports: a precompiled header that is not there stops the
    /// editors' plan too, and the error is shown once. Another reason, here
    /// a directory where the file goes, is warned of before the build's
    /// error (`build.md`, "Output").
    ///
    /// Mutations:
    /// - warn of the file's failure whatever its reason
    /// - drop what writing the file warned of when the build cannot be
    ///   planned
    ///
    /// Each makes this test fail.
    #[test]
    fn a_planning_error_is_shown_once_and_another_failure_is_warned_of() {
        let fake = Fake::default();
        // Warnings are shown only when the build is not quiet.
        let options = || Options {
            quiet: false,
            ..Options::default()
        };
        let (root, manifest) = package_with(
            "[profile.dev.build]\nprecompiled-header = \"src/pch.h\"\n",
            &[],
        );
        let (result, shown) = build_with(root.path(), &manifest, &fake, options());
        assert!(
            matches!(result, Err(BuildError::NoPrecompiledHeader { .. })),
            "{result:?}\n{shown}"
        );
        assert!(!shown.contains("compile_commands.json"), "{shown}");
        assert!(!root.path().join(compdb::FILE).exists());

        let (root, manifest) = package_with(
            "[[build.rule]]\ninputs = [\"data/*.txt\"]\n\
             command = [\"cuno-no-such-tool\", \"{in}\", \"{out}\"]\noutputs = [\"{stem}.h\"]\n",
            &[],
        );
        std::fs::create_dir_all(root.path().join("data")).unwrap();
        std::fs::write(root.path().join("data/v.txt"), "v").unwrap();
        std::fs::create_dir_all(root.path().join(compdb::FILE).join("keep")).unwrap();
        let (result, shown) = build_with(root.path(), &manifest, &fake, options());
        assert!(
            matches!(result, Err(BuildError::Rule(_))),
            "{result:?}\n{shown}"
        );
        assert!(
            shown.contains("warning: could not write compile_commands.json: "),
            "{shown}"
        );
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

    /// `--bin` is chosen before anything runs or the output directory is
    /// written, compile_commands.json aside, and the build for `cuno run`
    /// names the executable it chose.
    ///
    /// Mutation: choose the executable after building, return none for a
    /// run, or skip compile_commands.json when the choice fails; this test
    /// fails.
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
        // The output directory is not written; compile_commands.json, the
        // editors', is (`build.md`, "Output").
        assert!(!root.path().join("target").exists());
        assert!(root.path().join(compdb::FILE).is_file());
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

    /// A build on a terminal draws its progress line while a long step
    /// runs, with the graph's step count and the package running, and
    /// clears it before `Finished` (`docs/en/specs/commands.md`, "Format").
    ///
    /// Mutations:
    /// - leave the progress out of the graph's events in `run_graph`
    /// - count no steps
    /// - do not clear the line after the graph runs
    /// - send no tick while steps run
    ///
    /// Each makes this test fail.
    #[test]
    fn a_build_draws_its_progress_while_a_step_runs() {
        let (root, manifest) = package();
        let fake = Fake {
            hold: Duration::from_millis(800),
            ..Fake::default()
        };
        let options = Options {
            quiet: false,
            terminal: true,
            ..Options::default()
        };
        let (result, out) = build_with(root.path(), &manifest, &fake, options);
        result.unwrap();
        assert!(out.contains("    Building [>"), "{out:?}");
        assert!(out.contains("] 0/2: app"), "{out:?}");
        let before = out.split("Finished").next().unwrap();
        assert!(before.ends_with("\r\x1b[K\x1b[1;32m    "), "{out:?}");
        // Nothing drawn again after the build's last line.
        assert!(out.ends_with("s\n"), "{out:?}");
    }

    /// As many steps run at once as `jobs` allows, and no more.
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

    /// Without `-q`, a build reports what it builds with, each command
    /// under `-v` after why it runs, and how long the whole command took; with `-q` it reports
    /// none of it, `-v` or not (`commands.md`, "Output").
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
        assert_eq!(
            lines[1],
            "       Dirty target\\debug\\obj\\app\\src\\main.cpp.obj: no record of an earlier build"
                .replace('\\', std::path::MAIN_SEPARATOR_STR),
            "{out}"
        );
        assert!(lines[2].starts_with("     Running `clang.exe "), "{out}");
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
    /// source under `tests/`, in their own place, and reports where; it
    /// compiles everything with `CUNO_TEST`, the entry file not at all, and
    /// nothing of the program's (`build.md`, "Output directory").
    ///
    /// Mutations:
    /// - plan the programs for `Goal::Test`
    /// - compile a test source without `CUNO_TEST`, or the body twice
    /// - report no executables, or another path
    /// - drop the `tests/` file from what one is made from
    ///
    /// Each makes this test fail.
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
                    cuno_beside: false,
                },
                BuiltTest {
                    name: "tests-t".into(),
                    path: bin.join("tests-t.exe"),
                    file: Some(root.path().join("tests").join("t.cpp")),
                    cuno_beside: false,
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
                profile: Profile::RELEASE,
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
            sanitizer_runtime: None,
            selected: clang(version),
            env: &env,
            rule_env: crate::toolchain::RuleEnv::new(&env, None),
            include: Vec::new(),
            bundled_include: None,
            identity: vec![OsString::from("22.1.8")],
        };
        let write = |root: &Path, manifest: &Manifest| {
            write_compile_commands_of(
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
    /// have; elsewhere none is named (`toolchain.md`, "macOS").
    ///
    /// Mutation: leave `-isysroot` out on macOS, or write it for another
    /// target; this test fails.
    #[test]
    fn compile_commands_name_the_sdk_on_macos() {
        let (root, manifest) = package_with("", &[]);
        let env = Env::from_pairs([("SDKROOT".into(), "/sdk".into())], NameCase::Sensitive);
        let version = Version::find_in("22.1.8").unwrap();
        let tool = Toolchain {
            sanitizer_runtime: None,
            selected: clang(version),
            env: &env,
            rule_env: crate::toolchain::RuleEnv::new(&env, None),
            include: Vec::new(),
            bundled_include: None,
            identity: vec![OsString::from("22.1.8")],
        };
        for (host, names) in [(HostOs::Macos, true), (HostOs::Linux, false)] {
            write_compile_commands_of(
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
            sanitizer_runtime: None,
            selected: clang(version),
            env: &env,
            rule_env: crate::toolchain::RuleEnv::new(&env, None),
            include: Vec::new(),
            bundled_include: None,
            identity: vec![OsString::from("22.1.8")],
        };
        let returned = write_compile_commands_of(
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

    /// Two test executables with the same name stop the build before anything
    /// runs or the output directory is written (`build.md`, "Output
    /// directory"); compile_commands.json is still written.
    ///
    /// Mutation: name the test executables after the build has run, or not
    /// at all, or skip compile_commands.json when two share a name; this
    /// test fails.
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
        // The output directory is not written; compile_commands.json, the
        // editors', is (`build.md`, "Output").
        assert!(!root.path().join("target").exists());
        assert!(root.path().join(compdb::FILE).is_file());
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
    /// can show whether the scratch file was measured; this test guards
    /// that assumption.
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
            Profile::DEV,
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
}
