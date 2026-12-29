//! Getting a compiler ready to build with: each step once, for every
//! command that compiles. `cuno build` (and the other build commands) take
//! the steps in order through [`ready`], stopping at the first problem;
//! `cuno doctor` calls the same steps one at a time and goes on after one.
//!
//! As a library this reads nothing from the process: the temporary
//! directory, the environment and the host come in as values, and so do the
//! real registry and runner, which the caller chooses (`docs/en/specs/
//! architecture.md`, "Dependencies between crates"). See
//! `docs/en/specs/toolchain.md`.

use std::ffi::OsString;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};

use cuno_core::scratch;
use cuno_core::{CunoError, Env, Shell, boxed};
use cuno_manifest::{Lang, LibKind, Profile, ResolvedPackage, Settings};
use cuno_toolchain::compiler::CompilerKind;
use cuno_toolchain::flags::{Mode, ToolContext, check_standard};
use cuno_toolchain::gcc::find_gcc;
use cuno_toolchain::llvm::{LlvmTool, Tool};

use cuno_toolchain::msvc::Registry;
use cuno_toolchain::prepare::{self, Detected, Needed, Prepared};
use cuno_toolchain::probe::{self as stl, ProbeInputs};
use cuno_toolchain::select::{self, Choices, LlvmChoice, Selected};
use cuno_toolchain::{HostOs, Runner, Target, ToolchainError};

use crate::BuildError;
use crate::bundled;
use crate::input::{CompileSettings, compile_settings, editor_settings};

/// The compiler choices `member` builds with in `settings`: the user's,
/// with the member's own `[toolchain]` in the project's place and the
/// project's `.cuno/config.toml` choice kept. At a workspace's root no
/// package is the project, so each member is treated as if it were
/// (`docs/en/specs/manifest.md`, "What is shared"). Guarded by the workspace
/// test `a_member_s_own_compiler_is_used_from_the_root`.
pub fn member_choices(settings: &Settings, member: &ResolvedPackage) -> Choices {
    let mut choices = settings.compiler.clone();
    choices.project = Some(
        (member.manifest)
            .project_choices((settings.compiler.project.as_ref()).and_then(|p| p.config.clone())),
    );
    choices
}

/// The first member and, after it in order, the first member whose
/// compiler differs from the first's, by kind or by executable: each as its name and
/// `<kind> <version>`, as `BuildError::DifferentCompilers` shows them.
/// A workspace uses one compiler (`docs/en/specs/manifest.md`, "What is
/// shared"). `None` when they all agree.
pub fn differing_compilers(selections: &[(String, Selected)]) -> Option<[(String, String); 2]> {
    let (first_name, first) = selections.first()?;
    let (name, other) = (selections.iter())
        .find(|(_, s)| s.kind != first.kind || s.executable != first.executable)?;
    let shown = |s: &Selected| format!("{} {}", s.kind.name(), s.version);
    Some([
        (first_name.clone(), shown(first)),
        (name.clone(), shown(other)),
    ])
}

/// What the members of a place select together: a workspace uses one
/// compiler whichever member is built (`docs/en/specs/manifest.md`, "What
/// is shared"). Every command that checks a place's compiler reads it from
/// [`agreement`]: the build refuses `failed` and then `differing`, doctor
/// reports them, metadata warns of `differing`.
pub struct Agreement {
    /// The members' selections, those given first, in order; the members
    /// after the first that could not select are not.
    pub selected: Vec<(String, Selected)>,
    /// Why the first member that could not select a compiler could not.
    pub failed: Option<ToolchainError>,
    /// Two members whose compilers differ, among those that selected one.
    pub differing: Option<BuildError>,
}

/// The [`Agreement`] of `known`, the selections a command already made
/// (the members it made ready), with `others`, the place's other members,
/// selected now. Members before one that cannot select are still compared.
pub fn agreement(
    known: Vec<(String, Selected)>,
    others: &[PlaceMember<'_>],
    settings: &Settings,
    env: &Env,
    host: HostOs,
    runner: &dyn Runner,
) -> Agreement {
    let mut selected = known;
    let mut failed = None;
    if !others.is_empty() {
        let rest = select_members(others, settings, env, host, runner);
        failed = rest.failed;
        selected.extend(rest.selected);
    }
    let differing = differing_compilers(&selected).map(|members| BuildError::DifferentCompilers {
        members: Box::new(members),
    });
    Agreement {
        selected,
        failed,
        differing,
    }
}

/// One package of the place a command runs in, with the compiler choices
/// and constraints its build selects with. Every command that selects for
/// a place takes them from [`place_members`], so they select alike.
pub struct PlaceMember<'a> {
    /// The package whose compiler is selected.
    pub package: &'a ResolvedPackage,
    /// As [`member_choices`] gives them.
    pub choices: Choices,
    /// The package's own `[toolchain.version]`.
    pub constraints: &'a select::Constraints,
}

/// The packages whose compiler this place's build selects: every member of
/// a workspace, from its root or from a member, as a workspace uses one
/// compiler (`docs/en/specs/manifest.md`, "What is shared"); the project
/// otherwise. Empty outside a project and for a workspace with no members,
/// where a caller selects with the settings' own choices.
pub fn place_members(settings: &Settings) -> Vec<PlaceMember<'_>> {
    let packages: Vec<&ResolvedPackage> = if settings.workspace.is_some() {
        settings.members.iter().collect()
    } else {
        settings.project.iter().collect()
    };
    (packages.into_iter())
        .map(|package| PlaceMember {
            package,
            choices: member_choices(settings, package),
            constraints: &package.manifest.constraints,
        })
        .collect()
}

/// The member a place's own commands describe: the project, when it is one
/// of `members`, and otherwise the first in the workspace's order, as at
/// its root. `None` only when there are no members, where a caller uses
/// the settings' own choices.
pub fn own_member<'m, 'a>(
    settings: &Settings,
    members: &'m [PlaceMember<'a>],
) -> Option<&'m PlaceMember<'a>> {
    let project = settings.project.as_ref().map(ResolvedPackage::root);
    (members.iter())
        .find(|m| Some(m.package.root()) == project)
        .or(members.first())
}

/// Selects a compiler for `choices` from what `detected` found. When GCC
/// is chosen and cannot be used, the error offers the Clang found on this
/// machine (`docs/en/specs/toolchain.md`, "Linux"). `detected` need not
/// have looked for Clang: `env` and `runner` are used only to detect
/// again in that case. With no `settings`, no `[toolchain.paths]` applies.
pub fn select_one(
    choices: &Choices,
    constraints: &select::Constraints,
    settings: Option<&Settings>,
    detected: &Detected,
    env: &Env,
    host: HostOs,
    runner: &dyn Runner,
) -> Result<Selected, ToolchainError> {
    let found = detected.found(settings.and_then(Settings::msvc_path));
    select::select(choices, found, constraints, host).map_err(|error| {
        prepare::offering_clang(error, choices, constraints, host, detected, &|needed| {
            detect(settings, env, host, runner, needed)
        })
    })
}

/// Each member's selection, in order.
pub struct Selections {
    /// The members selected before the first that could not be, each with
    /// its name, as [`differing_compilers`] takes them.
    pub selected: Vec<(String, Selected)>,
    /// Why the first member that could not select a compiler could not.
    pub failed: Option<ToolchainError>,
}

/// Selects for each of `members`, which [`place_members`] made from
/// `settings`, looking once for what all of them need. Stops at the first
/// member that cannot select a compiler, as the build reports that one;
/// the members before it are kept, so a difference among them is still
/// found by [`differing_compilers`]. No members give no selections.
pub fn select_members(
    members: &[PlaceMember<'_>],
    settings: &Settings,
    env: &Env,
    host: HostOs,
    runner: &dyn Runner,
) -> Selections {
    let needed = needed_by(members.iter().map(|m| &m.choices), host);
    let detected = detect(Some(settings), env, host, runner, &needed);
    let mut selections = Selections {
        selected: Vec::new(),
        failed: None,
    };
    for member in members {
        let name = member.package.manifest.package.name.clone();
        match select_one(
            &member.choices,
            member.constraints,
            Some(settings),
            &detected,
            env,
            host,
            runner,
        ) {
            Ok(selected) => selections.selected.push((name, selected)),
            Err(error) => {
                selections.failed = Some(error);
                break;
            }
        }
    }
    selections
}

/// Detects what `needed` names of Visual Studio, the LLVM tools and GCC,
/// the copies `[toolchain.paths]` names first; none are named when the
/// settings could not be read. A command looks for only what it uses
/// (`docs/en/specs/toolchain.md`, "Detection").
pub fn detect(
    settings: Option<&Settings>,
    env: &Env,
    host: HostOs,
    runner: &dyn Runner,
    needed: &Needed,
) -> Detected {
    let explicit = settings.map(Settings::llvm_paths).unwrap_or_default();
    let mut detected = prepare::detect(env, host, &explicit, needed, runner);
    if needed.looks_for_gcc() {
        detected.gcc = Some(match host {
            // GCC is not available on macOS, where `/usr/bin/gcc` is Apple
            // Clang's shim, which opens an install dialog on a machine
            // without Xcode's tools: none is run, and selection reports why
            // (`docs/en/specs/toolchain.md`, "macOS").
            HostOs::Macos => Ok(Vec::new()),
            HostOs::Windows | HostOs::Linux | HostOs::Other(_) => {
                find_gcc(env, host, settings.and_then(Settings::gcc_path), runner)
            }
        });
    }
    detected
}

/// What a command that selects a compiler from each of `choices` looks
/// for: the compilers they name (`docs/en/specs/toolchain.md`,
/// "Detection"). A name cuno does not know adds nothing: selection reports
/// it.
pub fn needed_by<'a>(choices: impl IntoIterator<Item = &'a Choices>, host: HostOs) -> Needed {
    Needed::compilers(
        (choices.into_iter()).filter_map(|choices| choices.kind(host).ok().map(|(kind, _)| kind)),
    )
}

/// The directory of cuno's bundled headers that a build puts on the
/// include path: under the settings' cuno home, or, when the settings
/// could not be read, the home the environment names. `None` without a
/// home (a problem the configuration already reported). The standard
/// library probe and clang-tidy's check both take it from here, so they
/// analyse with the same include path as each other and as the build.
pub fn bundled_include(settings: Option<&Settings>, env: &Env, host: HostOs) -> Option<PathBuf> {
    let home = settings
        .map(|s| s.home.clone())
        .or_else(|| cuno_core::cuno_home(env, host).ok())?;
    Some(bundled::include_dir(&home))
}

/// What the standard library probe compiles: the build's settings for a
/// C++ input in `profile`, the resolved environment, and where the build
/// runs.
pub struct ProbeCompile {
    /// The resolved Windows environment.
    pub env: Env,
    /// The build's compile settings for a C++ input, from which the probe
    /// makes the build's own command line.
    pub settings: CompileSettings,
    /// Where the build runs: the project root, or the current directory
    /// outside a project, so a relative path in the flags means the same.
    pub cwd: PathBuf,
    /// The dependency whose settings these are, and its `Cuno.toml`, which
    /// a failure names; `None` for the package itself.
    pub dependency: Option<(String, PathBuf)>,
}

/// The packages whose C++ the build compiles against the standard
/// library, each with its own settings: the package itself when it is C++,
/// and every C++ dependency `ready_for` compiles that is not header-only
/// (`toolchain.md`, "Minimum compiler versions").
fn cxx_compilers(package: &ResolvedPackage, ready_for: ReadyFor) -> Vec<&ResolvedPackage> {
    let compiled_cxx = |p: &&ResolvedPackage| {
        p.manifest.package.lang == Lang::Cxx
            && (p.manifest.lib.as_ref()).is_none_or(|lib| lib.kind != LibKind::HeaderOnly)
    };
    let own = (package.manifest.package.lang == Lang::Cxx).then_some(package);
    own.into_iter()
        .chain(
            ready_for
                .compiled_dependencies(package)
                .into_iter()
                .filter(compiled_cxx),
        )
        .collect()
}

/// The probe's compiles: one with each set of C++ settings the build
/// compiles with against the standard library, so each gives the result
/// that compile would, `_ALLOW_COMPILER_AND_STL_VERSION_MISMATCH` and the
/// flags included; none for a package that compiles no C++ (`toolchain.md`,
/// "Minimum compiler versions"). Outside a project, the defaults' settings
/// are used. The
/// probe compiles C++, so the flags are a C++ input's, never the test
/// build's. `cwd` is where it runs only outside a project; in one, it runs
/// in the root, as the build does.
#[allow(clippy::too_many_arguments)]
pub fn probe_compiles(
    selected: &Selected,
    prepared: &Prepared,
    package: Option<&ResolvedPackage>,
    ready_for: ReadyFor,
    profile: Profile,
    cwd: &Path,
    target: Target,
    bundled: &Path,
) -> Vec<ProbeCompile> {
    let compile = |of: Option<&ResolvedPackage>, cwd: &Path| ProbeCompile {
        dependency: of
            .filter(|of| package.is_some_and(|p| !std::ptr::eq(*of, p)))
            .map(|of| {
                (
                    of.manifest.package.name.clone(),
                    of.root().join(cuno_manifest::MANIFEST),
                )
            }),
        env: prepared.env.clone(),
        settings: compile_settings(
            of,
            selected.kind,
            profile,
            Lang::Cxx,
            target,
            bundled,
            false,
            Mode::Check,
        ),
        cwd: cwd.to_owned(),
    };
    match package {
        None => vec![compile(None, cwd)],
        Some(package) => cxx_compilers(package, ready_for)
            .into_iter()
            .map(|of| compile(Some(of), package.root()))
            .collect(),
    }
}

/// What `cuno doctor`'s clang-tidy check analyses: the probe as
/// compile_commands.json would hold it, the settings `cuno lint` runs
/// clang-tidy with (`editor_settings`), and what clang-tidy is told about
/// the compiler (`toolchain.md`, "Minimum compiler versions").
pub struct TidyCompile {
    /// The resolved Windows environment.
    pub env: Env,
    /// compile_commands.json's settings for a C++ input.
    pub settings: CompileSettings,
    /// Where the build runs, as for [`ProbeCompile`].
    pub cwd: PathBuf,
    selected: Selected,
    include: Vec<PathBuf>,
}

impl TidyCompile {
    /// What clang-tidy is told about the compiler, as compile_commands.json
    /// gives it.
    pub fn context(&self) -> ToolContext<'_> {
        ToolContext::of(&self.selected, &self.include, self.settings.target)
    }
}

/// The clang-tidy check's compile, or `None` for a C package, whose own
/// code, which is all that lint analyses, compiles against no C++ standard
/// library, even
/// when a dependency's does (unlike [`probe_compiles`]); with
/// compile_commands.json's settings and the `INCLUDE` and cl version it
/// writes.
pub fn tidy_compile(
    selected: &Selected,
    prepared: &Prepared,
    package: Option<&ResolvedPackage>,
    cwd: &Path,
    target: Target,
    bundled: &Path,
) -> Option<TidyCompile> {
    let project = package.map(|p| (p.root(), &p.manifest));
    // The check is about the MSVC standard library, which GCC does not use.
    // Lint analyses the package's own code alone (`dev-tools.md`, "Target
    // files"), so a C package is skipped even with a C++ dependency,
    // unlike the probe.
    if project.is_some_and(|(_, manifest)| manifest.package.lang == Lang::C)
        || !selected.kind.uses_msvc_stl(target)
    {
        return None;
    }
    Some(TidyCompile {
        env: prepared.env.clone(),
        settings: editor_settings(package, selected.kind, Lang::Cxx, target, bundled),
        cwd: project.map_or_else(|| cwd.to_owned(), |(root, _)| root.to_owned()),
        selected: selected.clone(),
        include: prepared.include_dirs(),
    })
}

/// Whether `chosen`, the clang-tidy selection picked, can analyse this
/// package: runs the standard library check on `tidy`'s compile, in a scratch
/// directory under `temp` named for `command` (`doctor`, `lint`).
/// `cuno doctor` reports the error and `cuno lint` stops on it
/// (`docs/en/specs/toolchain.md`, "Minimum compiler versions").
pub fn tidy_ready(
    chosen: &LlvmChoice,
    tidy: &TidyCompile,
    temp: &Path,
    host: HostOs,
    command: &str,
    runner: &dyn Runner,
) -> Result<(), Box<dyn CunoError>> {
    in_scratch(temp, host, command, "clang-tidy", |scratch| {
        stl::check_tidy(
            chosen,
            &tidy.env,
            tidy.context(),
            ProbeInputs {
                scratch,
                input: &tidy.settings.input(),
                cwd: &tidy.cwd,
            },
            runner,
        )
    })
}

/// Runs the standard library probe of `selected`, in a scratch directory
/// under `temp`, the temporary directory, whose name carries `command`
/// (`build`, `doctor`). Returns Ok, making nothing, for a compiler it does
/// not apply to (`cuno_toolchain::probe::applies` decides), so a caller need
/// not check first; doctor still checks, to print `Accepted` only for a
/// compiler it probed.
pub fn probe(
    selected: &Selected,
    compile: &ProbeCompile,
    temp: &Path,
    host: HostOs,
    command: &str,
    runner: &dyn Runner,
) -> Result<(), Box<dyn CunoError>> {
    // Checked before the scratch directory is made: MSVC is not checked, so
    // an unusable `TEMP` must not stop its build.
    if !stl::applies(selected, compile.settings.target) {
        return Ok(());
    }
    in_scratch(temp, host, command, selected.kind.name(), |dir| {
        stl::check(
            selected,
            &compile.env,
            ProbeInputs {
                scratch: dir,
                input: &compile.settings.input(),
                cwd: &compile.cwd,
            },
            runner,
        )
    })
}

/// A compiler ready to build with.
pub struct Ready {
    /// The compiler.
    pub selected: Selected,
    /// Its environment.
    pub prepared: Prepared,
    /// Every LLVM tool detection found, for clang-format and clang-tidy.
    pub llvm: Vec<LlvmTool>,
}

/// What a toolchain is made ready for: it names the scratch directories
/// (`cuno-build-…`, `cuno-lint-…`), decides what detection looks for, and
/// only a build runs the compiler, which needs the temporary directory
/// itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadyFor {
    /// `cuno build`, `run` and `test`: the compiler runs, on the
    /// dependencies too.
    Build,
    /// `cuno check`: the compiler runs on the package alone, which builds
    /// no dependency.
    Check,
    /// `cuno lint`: only clang-tidy runs.
    Lint,
    /// `cuno lint` with no check enabled: nothing runs, and only
    /// compile_commands.json needs the compiler, so clang-tidy is not
    /// looked for (`docs/en/specs/commands.md`, "`cuno lint`").
    LintNothing,
    /// `cuno doctor`: every compiler is looked for, for its `Info` line.
    Doctor,
}

impl ReadyFor {
    /// The command's name, as used in scratch directory names.
    fn command(self) -> &'static str {
        match self {
            ReadyFor::Build => "build",
            ReadyFor::Check => "check",
            ReadyFor::Lint | ReadyFor::LintNothing => "lint",
            ReadyFor::Doctor => "doctor",
        }
    }

    /// What the command looks for when `chosen` is the compiler it selects
    /// (`docs/en/specs/toolchain.md`, "Detection"): that compiler, with
    /// clang-tidy for lint, and everything for doctor. A compiler name cuno
    /// does not know needs nothing looked for: selection reports the name,
    /// and no problem with an unrelated tool comes before it.
    fn needs(self, chosen: Option<CompilerKind>) -> Needed {
        match (self, chosen) {
            (ReadyFor::Doctor, _) => Needed::every(),
            (_, None) => Needed::compilers([]),
            (ReadyFor::Build | ReadyFor::Check | ReadyFor::LintNothing, Some(kind)) => {
                Needed::compilers([kind])
            }
            (ReadyFor::Lint, Some(kind)) => Needed::compilers([kind]).with_tool(Tool::ClangTidy),
        }
    }

    /// Whether it needs the linker `[build] linker` chooses: a build links,
    /// and doctor reports the linker. Check and lint link nothing.
    fn needs_linker(self) -> bool {
        match self {
            ReadyFor::Build | ReadyFor::Doctor => true,
            ReadyFor::Check | ReadyFor::Lint | ReadyFor::LintNothing => false,
        }
    }

    /// Whether the compiler itself runs afterwards, so the temporary
    /// directory it writes in must be usable: only for a build. Lint runs
    /// clang-tidy, and doctor runs nothing more.
    fn runs_the_compiler(self) -> bool {
        match self {
            ReadyFor::Build | ReadyFor::Check => true,
            ReadyFor::Lint | ReadyFor::LintNothing | ReadyFor::Doctor => false,
        }
    }

    /// The dependencies of `package` the command compiles, direct or not,
    /// in build order: every one for a build, and for doctor, which checks
    /// on a build's behalf; for a check and lint, which compile no
    /// dependency, only those from the recipe index, which they build anyway
    /// (`toolchain.md`, "Minimum compiler versions"; `dependencies.md`,
    /// "Building"). Every check of a package a command compiles takes its
    /// packages from here.
    pub fn compiled_dependencies(self, package: &ResolvedPackage) -> Vec<&ResolvedPackage> {
        let all = package.dependencies_in_build_order();
        match self {
            ReadyFor::Build | ReadyFor::Doctor => all,
            ReadyFor::Check | ReadyFor::Lint | ReadyFor::LintNothing => {
                all.into_iter().filter(|d| d.recipe().is_some()).collect()
            }
        }
    }
}

/// What [`steps`] reports as it goes: the build commands stop at the first
/// problem, `cuno doctor` prints each and goes on.
pub trait Steps {
    /// What a step found: `Selected` (and the executable, with an empty
    /// label), `Using`, `Accepted` (`docs/en/specs/commands.md`, "What
    /// `cuno doctor` prints").
    fn status(&mut self, label: &'static str, line: String);
    /// A variable left out of the compiler's environment
    /// (`docs/en/specs/toolchain.md`, "How it is resolved").
    fn ignored(&mut self, name: &str);
    /// A step failed. `Break` ends [`steps`] with the error; `Continue`
    /// goes on with the steps that do not need the one that failed. [`ready`]
    /// relies on its sink always returning `Break`: it has no `Ready` to
    /// return after continuing past a problem.
    fn problem(&mut self, error: Box<dyn CunoError>) -> ControlFlow<Box<dyn CunoError>>;
}

/// The build commands' [`Steps`]: the first problem is the result, and
/// each ignored variable is warned about.
struct StopAtFirst<'a> {
    shell: &'a mut Shell,
}

impl Steps for StopAtFirst<'_> {
    fn status(&mut self, _: &'static str, _: String) {}

    fn ignored(&mut self, name: &str) {
        self.shell
            .warning(format!("{name} is set in the environment and is not used"));
        self.shell.help("write the flags in Cuno.toml");
    }

    fn problem(&mut self, error: Box<dyn CunoError>) -> ControlFlow<Box<dyn CunoError>> {
        ControlFlow::Break(error)
    }
}

/// What [`steps`] leaves for the caller.
pub struct Surveyed {
    /// What detection found, for the `Info` lines (`select::survey`).
    pub detected: Detected,
    /// The compiler wanted, if its name is one cuno knows.
    pub wanted: Option<CompilerKind>,
    /// Whether selection reported the Visual Studio in `[toolchain.paths]
    /// msvc` as unusable.
    pub vs_reported: bool,
    /// The compiler, when it was selected and its environment prepared.
    /// A problem the sink continued past in another step (the standard, the
    /// probe) leaves it `Some`; one in selection or preparing leaves it
    /// `None`, and is always reported to the sink first.
    pub ready: Option<Ready>,
}

/// Hands `error` to `sink`: `Err` when it stops the steps.
fn report(sink: &mut dyn Steps, error: Box<dyn CunoError>) -> Result<(), Box<dyn CunoError>> {
    match sink.problem(error) {
        ControlFlow::Break(error) => Err(error),
        ControlFlow::Continue(()) => Ok(()),
    }
}

/// Every step a compiler takes before it builds, in order: detect, select,
/// check the standards (the package's and its dependencies'), prepare the
/// environment, probe the standard library, and, for a build, check the
/// temporary directory. Each finding goes to
/// `sink`, which decides whether a problem stops the rest; a step that
/// needs one that failed does not run. The build commands take these
/// through [`ready`] and `cuno doctor` directly, so the two cannot disagree
/// about what a compiler needs. `settings` is `None` when the
/// configuration could not be read, and `choices` is then what does not
/// come from a file. The probe runs in `cwd` outside a project, and its
/// scratch directory is made under `temp`. Returns `Err` only when the sink
/// returned `Break`; with `Continue`, every problem has gone to the sink
/// and the result is `Ok`.
// Each argument is a separate input; bundling them in a struct would only rename them.
#[allow(clippy::too_many_arguments)]
pub fn steps(
    ready_for: ReadyFor,
    settings: Option<&Settings>,
    choices: &Choices,
    package: Option<&ResolvedPackage>,
    profile: Profile,
    cwd: &Path,
    env: &Env,
    host: HostOs,
    target: Target,
    temp: &Path,
    runner: &dyn Runner,
    registry: &dyn Registry,
    sink: &mut dyn Steps,
) -> Result<Surveyed, Box<dyn CunoError>> {
    let project = package.map(|p| (p.root(), &p.manifest));
    // The requested compiler decides what it needs: one with no MSVC
    // toolset builds without Visual Studio, and GCC is searched only when
    // it is wanted. A name cuno does not know is reported by selection,
    // below.
    let wanted = choices.kind(host).ok().map(|(kind, _)| kind);
    let detected = detect(settings, env, host, runner, &ready_for.needs(wanted));
    if let Err(error) = &detected.installs
        && wanted.is_none_or(|kind| kind.uses_msvc_toolset(host))
    {
        report(sink, boxed(error.clone()))?;
    }
    if let Err(error) = &detected.llvm {
        report(sink, boxed(error.clone()))?;
    }
    if let Some(Err(error)) = &detected.gcc {
        report(sink, boxed(error.clone()))?;
    }

    let mut surveyed = Surveyed {
        detected,
        wanted,
        vs_reported: false,
        ready: None,
    };
    let found = surveyed
        .detected
        .found(settings.and_then(Settings::msvc_path));
    let constraints = settings.map(|s| s.constraints.clone()).unwrap_or_default();
    let selected = match select_one(
        choices,
        &constraints,
        settings,
        &surveyed.detected,
        env,
        host,
        runner,
    ) {
        Ok(selected) => selected,
        Err(error) => {
            let vs_reported = matches!(error, ToolchainError::VisualStudioNotAt { .. });
            let vs_error = vs_reported || matches!(error, ToolchainError::NoVisualStudio);
            // Already reported: detection fails only when there is no
            // Visual Studio, and it reported that. Selection requires
            // Visual Studio only for a compiler that uses a toolset, which
            // is the case detection reports the failure for.
            if !(surveyed.detected.installs.is_err()
                && matches!(error, ToolchainError::NoVisualStudio))
            {
                report(sink, boxed(error))?;
            }
            // Selection stops at Visual Studio before it looks at the copy
            // of the requested compiler, which has no `Info` line: a
            // configured one that cannot be used is reported here, or
            // nowhere.
            if vs_error
                && let Some(kind) = wanted
                && let Err(unusable @ ToolchainError::ConfiguredToolUnusable { .. }) =
                    select::copy_of(kind, found, &constraints, host)
            {
                report(sink, boxed(unusable))?;
            }
            surveyed.vs_reported = vs_reported;
            return Ok(surveyed);
        }
    };
    // Without a readable configuration, automatic selection is not what the
    // configuration chose (commands.md, "`cuno doctor`").
    let source = match (selected.source, settings) {
        (select::Source::Automatic, None) => {
            "automatic selection; the configuration could not be read".to_owned()
        }
        (source, _) => source.to_string(),
    };
    sink.status(
        "Selected",
        format!("{} {} ({source})", selected.kind.name(), selected.version),
    );
    // The executable, on the line under `Selected`, with no label.
    sink.status("", selected.executable.display().to_string());

    if let Some((_, manifest)) = project {
        for error in unsupported_standards(&selected, &manifest.package) {
            report(sink, boxed(error))?;
        }
    }
    for dependency in package.map_or_else(Vec::new, ResolvedPackage::dependencies_in_build_order) {
        if let Err(error) = dependency_accepts(dependency, &selected, cwd) {
            report(sink, boxed(error))?;
        }
    }
    for error in dependency_standards(package, &selected, cwd) {
        report(sink, boxed(error))?;
    }
    // A Clang borrows a toolset, named here; cl's own is its `Selected`
    // line.
    if let Some(toolset) = &selected.msvc
        && selected.kind.borrows_msvc_toolset()
    {
        sink.status(
            "Using",
            format!(
                "MSVC {} ({})",
                toolset.cl_version,
                toolset.install_dir().display()
            ),
        );
    }
    let prepared = match prepare::prepare(&selected, env, host, target, registry, runner) {
        Ok(prepared) => prepared,
        Err(error) => {
            report(sink, boxed(error))?;
            return Ok(surveyed);
        }
    };
    for name in &prepared.ignored {
        sink.ignored(name);
    }
    if let Some(sdk) = &prepared.sdk {
        sink.status("Using", format!("Windows SDK {}", sdk.version));
    }
    // The linker the project chose, refused before anything compiles where
    // it cannot link; doctor also says which it is (`docs/en/specs/build.md`,
    // "The linker on Linux").
    if let Some(package) = package.filter(|_| ready_for.needs_linker()) {
        let manifest = &package.manifest;
        let build = manifest.build_settings(
            cuno_manifest::Os::from(target.os()),
            cuno_manifest::CompilerName::from(selected.kind),
            profile,
        );
        let lto = manifest.profile_settings(profile).lto;
        match prepare::chosen_linker(
            &selected,
            target,
            build.linker,
            lto,
            profile.as_str(),
            &prepared.env,
            host,
            runner,
        ) {
            Ok(Some(path)) if ready_for == ReadyFor::Doctor => {
                let name = build.linker.as_str();
                let described = prepare::linker_description(name, &path, &prepared.env, runner);
                sink.status("Using", format!("linker {described}"));
            }
            Ok(_) => {}
            Err(error) => report(sink, boxed(error))?,
        }
    }

    // The probe compiles with the build's include path, so its command line
    // is the build's. The headers are written there only later, by the
    // build, and need not exist yet: the probe includes none of them, and a
    // missing include directory is not an error for any compiler. Without a cuno
    // home there is no such path, and no probe.
    if let Some(bundled) = bundled_include(settings, env, host)
        && stl::applies(&selected, target)
    {
        let compiles = probe_compiles(
            &selected, &prepared, package, ready_for, profile, cwd, target, &bundled,
        );
        let mut accepted = !compiles.is_empty();
        for compile in &compiles {
            if let Err(error) = probe(&selected, compile, temp, host, ready_for.command(), runner) {
                accepted = false;
                let error = match &compile.dependency {
                    Some((name, manifest)) => boxed(InDependency {
                        name: name.clone(),
                        manifest: cuno_manifest::shown_path(manifest, cwd).to_path_buf(),
                        error,
                    }),
                    None => error,
                };
                report(sink, error)?;
            }
        }
        if accepted {
            sink.status("Accepted", "by the MSVC standard library".to_owned());
        }
    }
    // A compiler with no check still writes in the temporary directory (cl
    // stops with D8050 when it cannot), so the build checks that it can
    // before compiling, and reports how to fix it in cuno's words, not the
    // compiler's (`architecture.md`, "What goes in `cuno-core`").
    if ready_for.runs_the_compiler()
        && !stl::applies(&selected, target)
        && let Err(error) = scratch::in_temp(temp, host, ready_for.command(), "compile")
    {
        report(sink, boxed(error))?;
    }
    let llvm = surveyed.detected.llvm.clone().unwrap_or_default();
    surveyed.ready = Some(Ready {
        selected,
        prepared,
        llvm,
    });
    Ok(surveyed)
}

/// Whether `dependency`'s `[toolchain.version]` accepts `selected`, the
/// compiler the root selected (`docs/en/specs/dependencies.md`, "Writing
/// `[dependencies]`"): its constraint does not choose the compiler, which
/// is the root's to choose.
fn dependency_accepts(
    dependency: &ResolvedPackage,
    selected: &Selected,
    cwd: &Path,
) -> Result<(), cuno_manifest::ConfigError> {
    let Some(requirement) = dependency.manifest.constraints.of(selected.kind) else {
        return Ok(());
    };
    if requirement.matches(&selected.version) {
        return Ok(());
    }
    let name = selected.kind.name();
    Err(cuno_manifest::ConfigError {
        message: format!(
            "`{}` needs {name} {requirement} ([toolchain.version] in {}), but {name} {} is selected",
            dependency.manifest.package.name,
            cuno_manifest::shown_path(&dependency.root().join(cuno_manifest::MANIFEST), cwd)
                .display(),
            selected.version
        ),
        location: None,
        help: Some(format!(
            "select a {name} it accepts, or another compiler, with --compiler or [toolchain] compiler"
        )),
        quoted: Vec::new(),
    })
}

/// A probe's failure with a dependency's settings, named with the
/// dependency and its `Cuno.toml`, as a refused standard of it is
/// (`toolchain.md`, "Minimum compiler versions").
#[derive(Debug)]
struct InDependency {
    name: String,
    manifest: PathBuf,
    error: Box<dyn CunoError>,
}

impl std::fmt::Display for InDependency {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "`{}` ({}): {}",
            self.name,
            self.manifest.display(),
            self.error
        )
    }
}

impl std::error::Error for InDependency {}

impl CunoError for InDependency {
    fn exit_class(&self) -> cuno_core::ExitClass {
        self.error.exit_class()
    }

    fn help(&self) -> Option<String> {
        self.error.help()
    }

    fn helps(&self) -> Vec<String> {
        self.error.helps()
    }

    fn detail(&self) -> Vec<String> {
        self.error.detail()
    }
}

/// The standards of `package`'s dependencies, direct or not, that
/// `selected` refuses, each named: their sources compile with their own
/// standards, which the compiler has to accept as it does the root's. A
/// header-only dependency is skipped, since nothing compiles at its standard
/// (`toolchain.md`, "Language standards").
fn dependency_standards(
    package: Option<&ResolvedPackage>,
    selected: &Selected,
    cwd: &Path,
) -> Vec<cuno_manifest::ConfigError> {
    let compiled = |dependency: &&ResolvedPackage| {
        (dependency.manifest.lib.as_ref()).is_none_or(|lib| lib.kind != LibKind::HeaderOnly)
    };
    // What a build compiles, whatever the command: a standard no build can
    // use is reported by whichever command runs first, a check or a lint too
    // (`toolchain.md`, "Language standards").
    package
        .map_or_else(Vec::new, |p| ReadyFor::Build.compiled_dependencies(p))
        .into_iter()
        .filter(compiled)
        .flat_map(|dependency| {
            unsupported_standards(selected, &dependency.manifest.package)
                .into_iter()
                .map(move |error| in_dependency(dependency, cwd, &error))
        })
        .collect()
}

/// `error`, about a standard `dependency` names, with its name and the
/// place of its `Cuno.toml` before it (`toolchain.md`, "Language
/// standards").
fn in_dependency(
    dependency: &ResolvedPackage,
    cwd: &Path,
    error: &ToolchainError,
) -> cuno_manifest::ConfigError {
    cuno_manifest::ConfigError {
        message: format!(
            "`{}` ({}): {error}",
            dependency.manifest.package.name,
            cuno_manifest::shown_path(&dependency.root().join(cuno_manifest::MANIFEST), cwd)
                .display()
        ),
        location: None,
        help: error.help(),
        // What the error quotes keeps its lines (`commands.md`, "Format").
        quoted: error.detail(),
    }
}

/// Prepares the toolchain for each of `chosen`, each with its own
/// `[toolchain]`, as it would be from inside that member. Refused when a
/// different compiler would be selected for one of them: members built
/// together share one compiler (`docs/en/specs/manifest.md`, "What is
/// shared"). Returns the first member's toolchain.
// Each argument is a separate input; bundling them in a struct would only
// rename them.
#[allow(clippy::too_many_arguments)]
pub fn ready_members(
    chosen: &[&ResolvedPackage],
    settings: &Settings,
    ready_for: ReadyFor,
    profile: Profile,
    env: &Env,
    host: HostOs,
    target: Target,
    temp: &Path,
    runner: &dyn Runner,
    registry: &dyn Registry,
    shell: &mut Shell,
) -> Result<Ready, Box<dyn CunoError>> {
    let mut readied: Vec<(String, Ready)> = Vec::new();
    for package in chosen {
        let mut own = settings.clone();
        own.compiler = member_choices(settings, package);
        own.constraints = package.manifest.constraints.clone();
        let ready = ready(
            ready_for, &own, package, profile, env, host, target, temp, runner, registry, shell,
        )?;
        readied.push((package.manifest.package.name.clone(), ready));
    }
    // Every member's selected compiler, including those that selection
    // alone does not prepare: a workspace uses one compiler, whichever
    // members a command builds (`docs/en/specs/manifest.md`, "What is
    // shared").
    let selections: Vec<(String, Selected)> = (readied.iter())
        .map(|(name, ready)| (name.clone(), ready.selected.clone()))
        .collect();
    // The members not readied above are selected too, and their
    // selections joined to the readied ones', so the comparison below sees
    // every member.
    let others: Vec<PlaceMember<'_>> = (place_members(settings).into_iter())
        .filter(|m| !chosen.iter().any(|c| std::ptr::eq(*c, m.package)))
        .collect();
    // A member that selects none is refused first, then members that
    // differ.
    let agreed = agreement(selections, &others, settings, env, host, runner);
    if let Some(error) = agreed.failed {
        return Err(boxed(error));
    }
    if let Some(error) = agreed.differing {
        return Err(Box::new(error));
    }
    Ok(readied.swap_remove(0).1)
}

/// Every step a build takes before compiling ([`steps`]), stopping at the
/// first problem, which is returned for the caller to report. Each
/// variable left out of the environment is warned about as the build
/// prepares it.
// Each argument is a separate input; bundling them in a struct would only rename them.
#[allow(clippy::too_many_arguments)]
pub fn ready(
    ready_for: ReadyFor,
    settings: &Settings,
    package: &ResolvedPackage,
    profile: Profile,
    env: &Env,
    host: HostOs,
    target: Target,
    temp: &Path,
    runner: &dyn Runner,
    registry: &dyn Registry,
    shell: &mut Shell,
) -> Result<Ready, Box<dyn CunoError>> {
    let project = (package.root(), &package.manifest);
    let surveyed = steps(
        ready_for,
        Some(settings),
        &settings.compiler,
        Some(package),
        profile,
        project.0,
        env,
        host,
        target,
        temp,
        runner,
        registry,
        &mut StopAtFirst { shell },
    )?;
    Ok(surveyed
        .ready
        .expect("`StopAtFirst` breaks at every problem, and only a problem leaves no `Ready`"))
}

/// Runs the check of `what` with a scratch directory of this process's own
/// under `temp`, the temporary directory of `host`, removed afterwards. `command`
/// names the directory, so a reader of the temporary directory can tell
/// which cuno command left one behind.
pub fn in_scratch(
    temp: &Path,
    host: HostOs,
    command: &str,
    what: &'static str,
    check: impl FnOnce(&Path) -> Result<(), ToolchainError>,
) -> Result<(), Box<dyn CunoError>> {
    let scratch = scratch::in_temp(temp, host, command, &format!("check {what}")).map_err(boxed)?;
    check(scratch.path()).map_err(boxed)
}

/// The standards `package` requires that `selected` refuses
/// (`docs/en/specs/toolchain.md`, "Language standards"): its language's,
/// and the other language's when written, since a source of each is
/// compiled with its own key.
fn unsupported_standards(
    selected: &Selected,
    package: &cuno_manifest::Package,
) -> Vec<ToolchainError> {
    package
        .required_standards()
        .into_iter()
        .filter_map(|standard| check_standard(selected.kind, selected.version, standard).err())
        .collect()
}

/// The environment a custom rule's program is found and run in: `env`,
/// with `user_path`, the `PATH` cuno was started with, before the
/// directories `env` added (`docs/en/specs/build.md`, "Custom rules"). It is
/// built on first use: with a `user_path`, building it resolves every
/// `PATH` entry, which took most of a no-op build under WSL, and a build
/// with no rule never needs it (#934).
pub struct RuleEnv<'a> {
    env: &'a Env,
    user_path: Option<&'a std::ffi::OsStr>,
    built: std::sync::OnceLock<Env>,
}

impl<'a> RuleEnv<'a> {
    /// The rules' environment for `env` and `user_path`, not yet built.
    /// With no `user_path`, it is `env` as it is.
    pub fn new(env: &'a Env, user_path: Option<&'a std::ffi::OsStr>) -> RuleEnv<'a> {
        RuleEnv {
            env,
            user_path,
            built: std::sync::OnceLock::new(),
        }
    }

    /// The environment, built the first time it is asked for: the one place
    /// it is built, which a reader calls only to plan or run a rule.
    pub fn get(&self) -> &Env {
        self.built
            .get_or_init(|| self.env.with_path_first(self.user_path))
    }

    /// Whether it has been built, for the tests to tell.
    #[cfg(test)]
    pub(crate) fn is_built(&self) -> bool {
        self.built.get().is_some()
    }
}

/// The compiler a build runs, once the toolchain is ready.
pub struct Toolchain<'a> {
    /// The compiler: which, its driver, its version and the MSVC toolset
    /// it builds with.
    pub selected: &'a Selected,
    /// The environment it runs in.
    pub env: &'a Env,
    /// The environment a custom rule's program is found and run in.
    pub rule_env: RuleEnv<'a>,
    /// The include directories its environment gives
    /// (`cuno_toolchain::prepare::Prepared::include_dirs`), for
    /// compile_commands.json and the build records.
    pub include: Vec<PathBuf>,
    /// The headers the compiler ships with outside `include`
    /// (`cuno_toolchain::prepare::Prepared::bundled_include`): the build
    /// records' alone, as compile_commands.json names no compiler's own
    /// headers.
    pub bundled_include: Option<PathBuf>,
    /// What besides a step's arguments identifies its command: the
    /// compiler's version and the environment cuno builds for it.
    pub identity: Vec<OsString>,
    /// Linux clang's shared sanitizer runtimes that honour a program's own
    /// options, which a set of sanitizers uses when the one it links is
    /// among them (`cuno_toolchain::prepare::Prepared::sanitizer_runtime`).
    pub sanitizer_runtime: Option<&'a cuno_toolchain::flags::SharedSanitizerRuntime>,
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
            rule_env: RuleEnv::new(&prepared.env, prepared.user_path.as_deref()),
            include: prepared.include_dirs(),
            bundled_include: prepared.bundled_include.clone(),
            identity: prepared.identity(&version),
            sanitizer_runtime: prepared.sanitizer_runtime.as_ref(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An empty file standing in for `gcc` on `PATH`, made executable off
    /// Windows, since a file that cannot run is not found there
    /// (`docs/en/specs/toolchain.md`, "Detection").
    fn gcc_stand_in(path: &Path) {
        std::fs::write(path, "").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    }
    use cuno_core::ExitClass;
    use cuno_core::NameCase;
    use cuno_manifest::Manifest;
    use cuno_toolchain::Version;
    use cuno_toolchain::msvc::MsvcToolset;
    use cuno_toolchain::select::Source;

    fn selected() -> Selected {
        Selected {
            kind: CompilerKind::Clang,
            executable: "clang.exe".into(),
            version: Version::find_in("22.1.8").unwrap(),
            msvc: Some(MsvcToolset {
                dir: "C:/msvc".into(),
                cl_version: Version::find_in("19.52.37029").unwrap(),
            }),
            source: Source::CommandLine,
        }
    }

    /// Members agree only when they use one compiler, by kind and executable: two of
    /// one kind at different paths differ, and the first member and the
    /// first that differs are named with `<kind> <version>`
    /// (`docs/en/specs/manifest.md`, "What is shared").
    ///
    /// Mutation: compare by kind alone, or by executable alone, or name the
    /// wrong pair; this test fails.
    #[test]
    fn members_differ_by_kind_or_by_executable() {
        let at = |path: &str| Selected {
            executable: path.into(),
            ..selected()
        };
        let named = |s: Selected| ("m".to_owned(), s);
        assert_eq!(differing_compilers(&[]), None);
        assert_eq!(
            differing_compilers(&[("a".to_owned(), selected()), named(selected())]),
            None
        );
        assert_eq!(
            differing_compilers(&[
                ("a".to_owned(), selected()),
                ("b".to_owned(), selected()),
                ("c".to_owned(), at("D:/llvm/clang.exe")),
            ]),
            Some([
                ("a".to_owned(), "clang 22.1.8".to_owned()),
                ("c".to_owned(), "clang 22.1.8".to_owned()),
            ])
        );
        let gcc = Selected {
            kind: CompilerKind::Gcc,
            version: Version::find_in("15.2.0").unwrap(),
            ..selected()
        };
        assert_eq!(
            differing_compilers(&[("a".to_owned(), selected()), named(gcc)]),
            Some([
                ("a".to_owned(), "clang 22.1.8".to_owned()),
                ("m".to_owned(), "gcc 15.2.0".to_owned()),
            ])
        );
    }

    /// A cl older than C23 refuses the C standard a C++ package writes,
    /// naming its key, as well as its own language's; a C package's
    /// unwritten C++ default is not checked.
    ///
    /// Mutation: check only the package's language, or the other language's
    /// default too; this test fails.
    #[test]
    fn the_other_language_s_written_standard_is_checked() {
        let cl = Selected {
            kind: CompilerKind::Msvc,
            version: Version::find_in("19.36.0").unwrap(),
            ..selected()
        };
        let refused = |keys: &str| -> Vec<String> {
            let m = manifest(&format!(
                "[package]\nname = \"app\"\nversion = \"0.1.0\"\n{keys}"
            ));
            unsupported_standards(&cl, &m.package)
                .iter()
                .map(ToString::to_string)
                .collect()
        };
        assert_eq!(
            refused("cxx-std = \"c++23\"\nc-std = \"c23\"\n"),
            [
                "msvc 19.36.0 does not support cxx-std = \"c++23\"",
                "msvc 19.36.0 does not support c-std = \"c23\""
            ]
        );
        assert_eq!(
            refused("cxx-std = \"c++20\"\nc-std = \"c23\"\n"),
            ["msvc 19.36.0 does not support c-std = \"c23\""]
        );
        assert_eq!(refused("c-std = \"c17\"\n"), Vec::<String>::new());
    }

    fn prepared() -> Prepared {
        Prepared {
            sanitizer_runtime: None,
            env: Env::from_pairs(
                [("INCLUDE".into(), "C:/msvc/include;C:/sdk/ucrt".into())],
                NameCase::Insensitive,
            ),
            user_path: None,
            // An environment with INCLUDE is one prepared for a toolset,
            // which always has its SDK.
            sdk: Some(cuno_toolchain::msvc::WindowsSdk {
                dir: "C:/sdk".into(),
                version: "10.0.28000.0".to_owned(),
            }),
            ignored: Vec::new(),
            gcc: None,
            driver_include: Vec::new(),
            bundled_include: None,
            macos_identity: Vec::new(),
        }
    }

    fn manifest(toml: &str) -> Manifest {
        cuno_manifest::parse_manifest(toml, Path::new("Cuno.toml"), Path::new("C:/p"))
            .unwrap()
            .value
    }

    /// Both compiles a probe is made from run where the build would: in a
    /// project, its root; outside one, the current directory. A C package
    /// gets neither (`toolchain.md`, "Minimum compiler versions").
    ///
    /// Mutation: run either outside a project somewhere other than the
    /// current directory, run it in the current directory inside one, or
    /// check a C package; this test fails.
    #[test]
    fn the_probes_run_where_the_build_would() {
        let (selected, prepared) = (selected(), prepared());
        let cwd = Path::new("C:/here");
        let bundled = Path::new("C:/home/include");
        let cxx = manifest("[package]\nname = \"app\"\nversion = \"0.1.0\"\n");
        let c = manifest("[package]\nname = \"app\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n");
        let root = Path::new("C:/p");
        let cxx_package = ResolvedPackage::new(root, cxx.clone());
        let probes = |project| {
            probe_compiles(
                &selected,
                &prepared,
                project,
                ReadyFor::Build,
                Profile::DEV,
                cwd,
                Target::native(HostOs::Windows).unwrap(),
                bundled,
            )
        };
        for (project, want) in [(None, cwd), (Some(&cxx_package), root)] {
            let stl = probes(project);
            assert_eq!(stl.len(), 1);
            assert_eq!(stl[0].cwd, want);
            let tidy = tidy_compile(
                &selected,
                &prepared,
                project,
                cwd,
                Target::native(HostOs::Windows).unwrap(),
                bundled,
            )
            .unwrap();
            assert_eq!(tidy.cwd, want);
        }
        let c_package = ResolvedPackage::new(root, c.clone());
        let project = Some(&c_package);
        assert!(probes(project).is_empty());
        assert!(
            tidy_compile(
                &selected,
                &prepared,
                project,
                cwd,
                Target::native(HostOs::Windows).unwrap(),
                bundled
            )
            .is_none()
        );
        // A C package with a C++ dependency: the probe runs with the
        // dependency's settings, its own flags and defines and not the
        // package's, in the root; lint's clang-tidy check still does not.
        let mut with_cxx = ResolvedPackage::new(
            root,
            manifest(
                "[package]\nname = \"app\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\
                 [build.clang]\nflags = [\"-std=gnu17\"]\n",
            ),
        );
        with_cxx
            .dependencies
            .push(std::sync::Arc::new(ResolvedPackage::new(
                "C:/dep",
                manifest(
                    "[package]\nname = \"dep\"\nversion = \"0.1.0\"\n[lib]\n\
                     [build]\ndefines = [\"DEP_ONLY\"]\n",
                ),
            )));
        let stl = probes(Some(&with_cxx));
        assert_eq!(stl.len(), 1);
        assert_eq!(stl[0].cwd, root);
        // Named for the dependency, which a failure reports.
        assert_eq!(
            stl[0].dependency,
            Some(("dep".to_owned(), Path::new("C:/dep").join("Cuno.toml")))
        );
        assert_eq!(probes(Some(&cxx_package))[0].dependency, None);
        // A check builds no dependency: nothing to check for it.
        let checked = probe_compiles(
            &selected,
            &prepared,
            Some(&with_cxx),
            ReadyFor::Check,
            Profile::DEV,
            cwd,
            Target::native(HostOs::Windows).unwrap(),
            bundled,
        );
        assert!(checked.is_empty());
        // A failure with a dependency's settings names it, and keeps the
        // failure's own help and exit code.
        let named = InDependency {
            name: "dep".to_owned(),
            manifest: PathBuf::from("dep/Cuno.toml"),
            error: boxed(ToolchainError::UnknownCompiler {
                name: "x".to_owned(),
                source: "--compiler".to_owned(),
            }),
        };
        assert_eq!(
            named.to_string(),
            "`dep` (dep/Cuno.toml): --compiler names `x`, which is not a compiler cuno knows"
        );
        assert_eq!(named.help(), named.error.help());
        assert_eq!(named.exit_class(), named.error.exit_class());
        // And the lines a failure quotes, and every help, pass through.
        let quoting = InDependency {
            name: "dep".to_owned(),
            manifest: PathBuf::from("dep/Cuno.toml"),
            error: boxed(ToolchainError::ProbeFailed {
                compiler: "clang",
                output: "fatal error: x\nnote: y".to_owned(),
            }),
        };
        assert_eq!(quoting.detail(), ["fatal error: x", "note: y"]);
        #[derive(Debug)]
        struct TwoHelps;
        impl std::fmt::Display for TwoHelps {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("two")
            }
        }
        impl std::error::Error for TwoHelps {}
        impl CunoError for TwoHelps {
            fn exit_class(&self) -> cuno_core::ExitClass {
                cuno_core::ExitClass::Setup
            }
            fn helps(&self) -> Vec<String> {
                vec!["first".into(), "second".into()]
            }
        }
        let helping = InDependency {
            name: "dep".to_owned(),
            manifest: PathBuf::from("dep/Cuno.toml"),
            error: boxed(TwoHelps),
        };
        assert_eq!(helping.helps(), ["first", "second"]);
        assert!(
            stl[0]
                .settings
                .build
                .defines
                .iter()
                .any(|d| d == "DEP_ONLY"),
            "{:?}",
            stl[0].settings.build.defines
        );
        assert!(
            !format!("{:?}", stl[0].settings).contains("gnu17"),
            "{:?}",
            stl[0].settings
        );
        assert!(
            tidy_compile(
                &selected,
                &prepared,
                Some(&with_cxx),
                cwd,
                Target::native(HostOs::Windows).unwrap(),
                bundled
            )
            .is_none()
        );
    }

    /// clang-tidy is told the `INCLUDE` and cl version the prepared
    /// environment and the toolset give, as compile_commands.json is.
    ///
    /// Mutation: give the context no include directories, another order,
    /// or no version; this test fails.
    #[test]
    fn the_tidy_context_is_compile_commands_json_s() {
        // `INCLUDE` as the host writes a list of directories.
        let dirs = if cfg!(windows) {
            ["C:/msvc/include", "C:/sdk/ucrt"]
        } else {
            ["/msvc/include", "/sdk/ucrt"]
        }
        .map(PathBuf::from);
        let prepared = Prepared {
            env: Env::from_pairs(
                [("INCLUDE".into(), std::env::join_paths(&dirs).unwrap())],
                NameCase::Insensitive,
            ),
            ..prepared()
        };
        let tidy = tidy_compile(
            &selected(),
            &prepared,
            None,
            Path::new("C:/here"),
            Target::native(HostOs::Windows).unwrap(),
            Path::new("C:/home/include"),
        )
        .unwrap();
        let context = tidy.context();
        assert_eq!(context.kind, CompilerKind::Clang);
        assert_eq!(context.include, dirs);
        assert_eq!(
            context.msvc.map(ToString::to_string).as_deref(),
            Some("19.52.37029")
        );
    }

    /// The scratch directory is made under the temporary directory the
    /// caller gives, named for the command, and removed afterwards.
    ///
    /// Mutation: make it under `std::env::temp_dir()` instead of `temp`,
    /// leave the process id out of its name, or leave it behind; this test
    /// fails.
    #[test]
    fn the_scratch_directory_is_made_under_the_given_temporary_directory() {
        let temp = tempfile::tempdir().unwrap();
        let mut seen = None;
        in_scratch(temp.path(), HostOs::Windows, "build", "clang", |dir| {
            assert!(dir.is_dir(), "{}", dir.display());
            seen = Some(dir.to_owned());
            Ok(())
        })
        .unwrap();
        let seen = seen.unwrap();
        assert_eq!(seen.parent(), Some(temp.path()));
        let name = seen.file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!(name, format!("cuno-build-{}-0", std::process::id()));
        assert!(!seen.exists(), "the scratch directory was left behind");
    }

    /// A directory a killed run left under the name this one would take, its
    /// process id reused, is skipped and left alone; the check still
    /// runs.
    ///
    /// Mutation: fail on a name already taken, or take it over; this test
    /// fails.
    #[test]
    fn a_name_left_by_a_killed_run_is_passed_over() {
        let temp = tempfile::tempdir().unwrap();
        let left = temp
            .path()
            .join(format!("cuno-doctor-{}-0", std::process::id()));
        std::fs::create_dir(&left).unwrap();
        std::fs::write(left.join("theirs"), "").unwrap();
        let mut seen = None;
        in_scratch(
            temp.path(),
            HostOs::Windows,
            "doctor",
            "clang-tidy",
            |dir| {
                seen = Some(dir.to_owned());
                Ok(())
            },
        )
        .unwrap();
        assert_ne!(seen.as_deref(), Some(left.as_path()));
        assert!(left.join("theirs").is_file());
    }

    /// A temporary directory that does not exist is a setup problem naming
    /// the check, with the help of the host it was given, and the check
    /// does not run.
    ///
    /// Mutation: create the directory with its parents, run the check
    /// anyway, or hand `in_temp` another host than the one given; this test
    /// fails.
    #[test]
    fn a_missing_temporary_directory_is_a_setup_problem() {
        let temp = tempfile::tempdir().unwrap();
        let missing = temp.path().join("missing");
        for (host, variable) in [(HostOs::Windows, "TMP and TEMP"), (HostOs::Linux, "TMPDIR")] {
            let err = in_scratch(&missing, host, "doctor", "clang-tidy", |_| {
                panic!("the check ran without a scratch directory")
            })
            .unwrap_err();
            assert_eq!(err.exit_class(), ExitClass::Setup);
            assert!(err.to_string().contains(" to check clang-tidy: "), "{err}");
            assert_eq!(
                err.help(),
                Some(format!(
                    "set {variable} to a directory that exists and can be written"
                ))
            );
        }
        assert!(!missing.exists());
    }

    /// For a Linux target nothing checks the MSVC standard library, even for a
    /// Clang given a toolset: lint's clang-tidy check has no compile, and
    /// the probe of a Linux compile runs nothing, not even its scratch
    /// directory under a temporary directory that does not exist.
    ///
    /// Mutation: in `tidy_compile`, call `uses_msvc_stl` with a Windows
    /// target, or in `probe`, call `stl::applies` with one; this test fails.
    #[test]
    fn a_linux_compile_asks_nothing_of_the_msvc_standard_library() {
        let linux = Target::native(HostOs::Linux).unwrap();
        let (selected, prepared) = (selected(), prepared());
        let (cwd, bundled) = (Path::new("C:/here"), Path::new("C:/home/include"));
        assert!(tidy_compile(&selected, &prepared, None, cwd, linux, bundled).is_none());
        let compiles = probe_compiles(
            &selected,
            &prepared,
            None,
            ReadyFor::Build,
            Profile::DEV,
            cwd,
            linux,
            bundled,
        );
        assert_eq!(compiles.len(), 1);
        let temp = tempfile::tempdir().unwrap();
        let missing = temp.path().join("missing");
        let run = Gcc10 {
            asked_headers: false.into(),
        };
        if let Err(error) = probe(
            &selected,
            &compiles[0],
            &missing,
            HostOs::Windows,
            "build",
            &run,
        ) {
            panic!("{error}");
        }
    }

    /// Stands in for a GCC 10.2 building for Linux, too old for
    /// `cxx-std = "c++23"`, and records whether it was queried for its
    /// header directories, which only preparing its environment does; it
    /// cannot report them.
    struct Gcc10 {
        asked_headers: std::cell::Cell<bool>,
    }

    impl Runner for Gcc10 {
        fn run(
            &self,
            _: &Path,
            args: &[&std::ffi::OsStr],
            _: &Env,
        ) -> std::io::Result<cuno_toolchain::Output> {
            let says = |text: &str| cuno_toolchain::Output {
                success: true,
                stdout: text.as_bytes().to_vec(),
                stderr: Vec::new(),
            };
            Ok(match args[0].to_str().unwrap() {
                "-dumpfullversion" => says("10.2.0\n"),
                "--version" => says("gcc 10.2.0\n"),
                "-dumpmachine" => says("x86_64-linux-gnu\n"),
                "-dM" => says("#define _UCRT 1\n"),
                asked => {
                    if asked == "-E" {
                        self.asked_headers.set(true);
                    }
                    cuno_toolchain::Output {
                        success: false,
                        stdout: Vec::new(),
                        stderr: Vec::new(),
                    }
                }
            })
        }
    }

    /// Records the problems and the labels of the statuses, and goes on
    /// after a problem or not.
    #[derive(Default)]
    struct Recording {
        go_on: bool,
        problems: usize,
        statuses: Vec<&'static str>,
    }

    impl Steps for Recording {
        fn status(&mut self, label: &'static str, _: String) {
            self.statuses.push(label);
        }

        fn ignored(&mut self, _: &str) {}

        fn problem(&mut self, error: Box<dyn CunoError>) -> ControlFlow<Box<dyn CunoError>> {
            self.problems += 1;
            if self.go_on {
                ControlFlow::Continue(())
            } else {
                ControlFlow::Break(error)
            }
        }
    }

    /// Answers `clang --version` as a Clang building for Linux, and nothing
    /// else.
    struct LinuxClang;
    impl Runner for LinuxClang {
        fn run(
            &self,
            program: &Path,
            _: &[&std::ffi::OsStr],
            _: &Env,
        ) -> std::io::Result<cuno_toolchain::Output> {
            match program.file_name().and_then(std::ffi::OsStr::to_str) {
                Some("clang") => Ok(cuno_toolchain::Output {
                    success: true,
                    stdout: b"clang version 18.1.0\nTarget: x86_64-pc-linux-gnu\n".to_vec(),
                    stderr: Vec::new(),
                }),
                _ => Err(std::io::Error::other("not answered")),
            }
        }
    }

    /// On Linux, a build that selects GCC, by default, where none is found
    /// still offers the Clang it finds, though it looked for GCC alone:
    /// Clang is looked for once GCC is missing (`docs/en/specs/toolchain.md`,
    /// "Linux").
    ///
    /// Mutation: report the selection's error as it is, without looking for
    /// Clang; this test fails.
    #[test]
    fn a_missing_gcc_on_linux_offers_the_clang_found() {
        let dir = tempfile::tempdir().unwrap();
        gcc_stand_in(&dir.path().join("clang"));
        let env = Env::from_pairs(
            [("PATH".into(), dir.path().as_os_str().to_owned())],
            NameCase::host(),
        );
        let error = steps(
            ReadyFor::Build,
            None,
            &Choices::default(),
            None,
            Profile::DEV,
            dir.path(),
            &env,
            HostOs::Linux,
            Target::native(HostOs::Linux).unwrap(),
            dir.path(),
            &LinuxClang,
            &cuno_toolchain::msvc::SystemRegistry,
            &mut Recording::default(),
        )
        .err()
        .expect("no GCC stops the build");
        let help = error.helps().join("\n");
        assert!(help.contains("build with the clang found"), "{help}");
    }

    /// After a problem the sink continues past (a standard GCC 10 cannot
    /// build), the steps that do not need the failed one still run, so
    /// doctor also sees the environment fail; a sink that stops (the
    /// build's) ends at the first problem and runs nothing after it.
    ///
    /// Mutation: return after the standard's problem whatever the sink
    /// returns, or go on after a `Break`; this test fails.
    #[test]
    fn the_steps_go_on_only_when_the_sink_does() {
        let dir = tempfile::tempdir().unwrap();
        gcc_stand_in(&dir.path().join("gcc"));
        let env = Env::from_pairs(
            [("PATH".into(), dir.path().as_os_str().to_owned())],
            NameCase::host(),
        );
        let cxx23 =
            manifest("[package]\nname = \"app\"\nversion = \"0.1.0\"\ncxx-std = \"c++23\"\n");
        let choices = Choices {
            cli: Some("gcc".to_owned()),
            ..Default::default()
        };
        for go_on in [true, false] {
            let runner = Gcc10 {
                asked_headers: false.into(),
            };
            let mut sink = Recording {
                go_on,
                ..Recording::default()
            };
            let result = steps(
                ReadyFor::Doctor,
                None,
                &choices,
                Some(&ResolvedPackage::new(dir.path(), cxx23.clone())),
                Profile::DEV,
                dir.path(),
                &env,
                HostOs::Linux,
                Target::native(HostOs::Linux).unwrap(),
                dir.path(),
                &runner,
                &cuno_toolchain::msvc::SystemRegistry,
                &mut sink,
            );
            match result {
                Ok(surveyed) => {
                    assert!(go_on);
                    assert!(surveyed.ready.is_none());
                    assert!(runner.asked_headers.get());
                    assert_eq!(sink.problems, 2);
                }
                Err(error) => {
                    assert!(!go_on);
                    assert!(error.to_string().contains("c++23"), "{error}");
                    assert!(!runner.asked_headers.get());
                    assert_eq!(sink.problems, 1);
                }
            }
        }
    }

    /// Responds as a Visual Studio with its bundled Clang would, and counts
    /// what runs that Clang other than for its version: the standard
    /// library probe.
    struct BundledClang {
        compiles: std::cell::Cell<u32>,
        vswhere: Vec<u8>,
    }

    impl Runner for BundledClang {
        fn run(
            &self,
            program: &Path,
            args: &[&std::ffi::OsStr],
            _: &Env,
        ) -> std::io::Result<cuno_toolchain::Output> {
            let says = |text: &[u8]| cuno_toolchain::Output {
                success: true,
                stdout: text.to_vec(),
                stderr: Vec::new(),
            };
            let program = program.to_string_lossy().replace('\\', "/");
            Ok(if program.ends_with("vswhere.exe") {
                says(&self.vswhere)
            } else if program.ends_with("cl.exe") {
                says(b"Microsoft (R) C/C++ Optimizing Compiler Version 19.52.1 for x64")
            } else if args == ["--version"] {
                says(b"clang version 22.1.8\nTarget: x86_64-pc-windows-msvc\n")
            } else {
                self.compiles.set(self.compiles.get() + 1);
                says(b"")
            })
        }
    }

    /// A registry that names `dir` as the Windows Kits root.
    struct Kits(PathBuf);

    impl Registry for Kits {
        fn local_machine_string(&self, _: &str, _: &str) -> Option<std::ffi::OsString> {
            Some(self.0.clone().into())
        }
    }

    /// Making a Clang with a toolset ready to build for Linux runs no
    /// standard library probe, even with cuno's home given, and does not
    /// report that the MSVC standard library accepted it. Instead, as for
    /// any compiler with no probe, it checks whether the temporary
    /// directory can be written, and reports one that cannot. The build's target decides, not the
    /// host's.
    ///
    /// Mutation: in `steps`, call `stl::applies` with a Windows target before
    /// the probe, or before the temporary directory's check; this test
    /// fails.
    #[test]
    fn a_clang_building_for_linux_is_not_probed() {
        let root = tempfile::tempdir().unwrap();
        let installer = root.path().join("x86/Microsoft Visual Studio/Installer");
        std::fs::create_dir_all(&installer).unwrap();
        std::fs::write(installer.join("vswhere.exe"), "").unwrap();
        let vs = root.path().join("VS");
        let cl_dir = vs.join("VC/Tools/MSVC/14.52.1/bin/Hostx64/x64");
        let llvm_dir = vs.join("VC/Tools/Llvm/x64/bin");
        for dir in [&cl_dir, &llvm_dir] {
            std::fs::create_dir_all(dir).unwrap();
        }
        std::fs::write(cl_dir.join("cl.exe"), "").unwrap();
        std::fs::write(llvm_dir.join("clang.exe"), "").unwrap();
        let kits = root.path().join("Kits");
        for (dir, file) in [("um", "windows.h"), ("ucrt", "stdio.h")] {
            let include = kits.join("Include/10.0.28000.0").join(dir);
            std::fs::create_dir_all(&include).unwrap();
            std::fs::write(include.join(file), "").unwrap();
            std::fs::create_dir_all(kits.join("Lib/10.0.28000.0").join(dir).join("x64")).unwrap();
        }
        let env = Env::from_pairs(
            [
                (
                    "ProgramFiles(x86)".into(),
                    root.path().join("x86").into_os_string(),
                ),
                (
                    "CUNO_HOME".into(),
                    root.path().join("home").into_os_string(),
                ),
            ],
            NameCase::Insensitive,
        );
        let vswhere = serde_json::to_vec(&serde_json::json!([{
            "installationPath": vs,
            "isPrerelease": false,
            "isComplete": true,
            "isLaunchable": true,
        }]))
        .unwrap();
        let choices = Choices {
            cli: Some("clang".to_owned()),
            ..Default::default()
        };
        let temp = root.path().join("temp");
        std::fs::create_dir(&temp).unwrap();
        for (temp, problems) in [(temp.clone(), 0), (temp.join("missing"), 1)] {
            let runner = BundledClang {
                compiles: 0.into(),
                vswhere: vswhere.clone(),
            };
            let mut sink = Recording {
                go_on: true,
                ..Recording::default()
            };
            let surveyed = steps(
                ReadyFor::Build,
                None,
                &choices,
                None,
                Profile::DEV,
                root.path(),
                &env,
                HostOs::Windows,
                Target::native(HostOs::Linux).unwrap(),
                &temp,
                &runner,
                &Kits(kits.clone()),
                &mut sink,
            )
            .unwrap_or_else(|e| panic!("{e}"));
            let ready = surveyed.ready.expect("a Clang ready to build");
            assert!(ready.selected.msvc.is_some(), "{:?}", ready.selected);
            assert_eq!(runner.compiles.get(), 0, "{}", temp.display());
            assert!(!sink.statuses.contains(&"Accepted"), "{:?}", sink.statuses);
            assert_eq!(sink.problems, problems, "{}", temp.display());
        }
    }

    /// The standard library is checked with the settings of every package
    /// whose C++ the build compiles: a C++ package's own, and each compiled
    /// C++ dependency's, direct or not, one with no `[lib]` included; not a
    /// C package's, a C dependency's or a header-only one's.
    ///
    /// Mutations:
    /// - check the package's own language alone
    /// - count a header-only dependency
    /// - leave out one with no `[lib]`
    /// - check only direct ones
    ///
    /// Each makes this test fail.
    #[test]
    fn the_standard_library_is_checked_for_each_cxx_compile() {
        let dir = tempfile::tempdir().unwrap();
        let package = |name: &str, keys: &str| {
            ResolvedPackage::new(
                dir.path().join(name),
                manifest(&format!(
                    "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\n{keys}"
                )),
            )
        };
        let names = |p: &ResolvedPackage| -> Vec<String> {
            cxx_compilers(p, ReadyFor::Build)
                .iter()
                .map(|p| p.manifest.package.name.clone())
                .collect()
        };
        assert_eq!(names(&package("app", "")), ["app"]);
        let mut app = package("app", "c-std = \"c17\"\n");
        app.dependencies.push(std::sync::Arc::new(package(
            "clib",
            "c-std = \"c17\"\n[lib]\n",
        )));
        app.dependencies.push(std::sync::Arc::new(package(
            "headers",
            "[lib]\nkind = \"header-only\"\n",
        )));
        app.dependencies
            .push(std::sync::Arc::new(package("nolib", "")));
        let mut mid = package("mid", "c-std = \"c17\"\n[lib]\n");
        mid.dependencies
            .push(std::sync::Arc::new(package("deep", "[lib]\n")));
        app.dependencies.push(std::sync::Arc::new(mid));
        assert_eq!(names(&app), ["nolib", "deep"]);
        assert!(names(&package("app", "c-std = \"c17\"\n")).is_empty());
    }

    /// Every dependency's standards are checked, direct or not, each refusal
    /// named, a dependency with two refused standards giving two; an old cl
    /// refuses them as it refuses the root's; a header-only dependency is
    /// skipped, since nothing compiles at its standard.
    ///
    /// Mutations:
    /// - check only the first dependency, or only direct ones
    /// - stop at a dependency's first refusal
    /// - check a header-only dependency
    /// - check on some compilers only
    ///
    /// Each makes this test fail.
    #[test]
    fn every_compiled_dependency_s_standards_are_checked() {
        let cl = Selected {
            kind: CompilerKind::Msvc,
            version: Version::find_in("19.36.0").unwrap(),
            ..selected()
        };
        let dir = tempfile::tempdir().unwrap();
        let package = |name: &str, keys: &str| {
            ResolvedPackage::new(
                dir.path().join(name),
                manifest(&format!(
                    "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\n{keys}"
                )),
            )
        };
        // app -> first; app -> fine -> deep; app -> headers. Only `deep` is
        // refused, twice;
        // `headers` would be, were it compiled.
        let mut fine = package("fine", "cxx-std = \"c++20\"\n[lib]\n");
        fine.dependencies.push(std::sync::Arc::new(package(
            "deep",
            "cxx-std = \"c++23\"\nc-std = \"c23\"\n[lib]\n",
        )));
        let headers = package(
            "headers",
            "cxx-std = \"c++23\"\n[lib]\nkind = \"header-only\"\n",
        );
        let mut app = package("app", "");
        // First in build order, so the refused one is not.
        app.dependencies.push(std::sync::Arc::new(package(
            "first",
            "c-std = \"c17\"\n[lib]\n",
        )));
        app.dependencies.push(std::sync::Arc::new(fine));
        app.dependencies.push(std::sync::Arc::new(headers));
        let shown = |name: &str| {
            cuno_manifest::shown_path(&dir.path().join(name).join("Cuno.toml"), dir.path())
                .display()
                .to_string()
        };
        let refused: Vec<String> = dependency_standards(Some(&app), &cl, dir.path())
            .iter()
            .map(|e| e.message.clone())
            .collect();
        assert_eq!(
            refused,
            [
                format!(
                    "`deep` ({}): msvc 19.36.0 does not support cxx-std = \"c++23\"",
                    shown("deep")
                ),
                format!(
                    "`deep` ({}): msvc 19.36.0 does not support c-std = \"c23\"",
                    shown("deep")
                ),
            ]
        );
    }

    /// A dependency's standard the compiler cannot take stops the build as
    /// the root's would, naming the dependency and its `Cuno.toml`, though
    /// the root's own standard is one it takes.
    ///
    /// Mutation: check the root's standards alone, or leave the dependency
    /// unnamed; this test fails.
    #[test]
    fn a_dependency_s_standard_is_checked_too() {
        let dir = tempfile::tempdir().unwrap();
        gcc_stand_in(&dir.path().join("gcc"));
        let env = Env::from_pairs(
            [("PATH".into(), dir.path().as_os_str().to_owned())],
            NameCase::host(),
        );
        let lib_root = dir.path().join("lib");
        let lib = ResolvedPackage::new(
            &lib_root,
            manifest(
                "[package]\nname = \"lib\"\nversion = \"0.1.0\"\ncxx-std = \"c++23\"\n[lib]\n",
            ),
        );
        let mut root = ResolvedPackage::new(
            dir.path(),
            manifest("[package]\nname = \"app\"\nversion = \"0.1.0\"\n"),
        );
        root.dependencies.push(std::sync::Arc::new(lib));
        let choices = Choices {
            cli: Some("gcc".to_owned()),
            ..Default::default()
        };
        let runner = Gcc10 {
            asked_headers: false.into(),
        };
        let mut sink = Recording::default();
        let error = steps(
            ReadyFor::Doctor,
            None,
            &choices,
            Some(&root),
            Profile::DEV,
            dir.path(),
            &env,
            HostOs::Linux,
            Target::native(HostOs::Linux).unwrap(),
            dir.path(),
            &runner,
            &cuno_toolchain::msvc::SystemRegistry,
            &mut sink,
        )
        .err()
        .expect("the dependency's C++23 stops it");
        let shown = cuno_manifest::shown_path(&lib_root.join("Cuno.toml"), dir.path());
        assert_eq!(
            error.to_string(),
            format!(
                "`lib` ({}): gcc 10.2.0 does not support cxx-std = \"c++23\"",
                shown.display()
            )
        );
        assert_eq!(
            error.help().as_deref(),
            Some("use gcc 11.0.0 or newer, or choose another standard or compiler")
        );
    }

    /// What each command makes ready decides what it looks for and whether
    /// the temporary directory is checked for the compiler: a build and a
    /// check look for the compiler they select alone, lint for it and
    /// clang-tidy, doctor for everything; a command whose compiler is a name
    /// cuno does not know looks for nothing, as selection reports the name;
    /// only a build runs the compiler afterwards
    /// (`docs/en/specs/toolchain.md`, "Detection").
    ///
    /// Mutations:
    /// - look for everything when building or checking
    /// - leave clang-tidy out for lint
    /// - look for the selected compiler alone for doctor
    /// - look for everything when the name is unknown
    /// - check the temporary directory for lint or doctor
    /// - look for clang-tidy for a lint with nothing to analyse
    ///
    /// Each makes this test fail.
    #[test]
    fn what_each_command_makes_ready_for() {
        let msvc = Some(CompilerKind::Msvc);
        let answers: Vec<(ReadyFor, Needed, bool)> = [
            ReadyFor::Build,
            ReadyFor::Check,
            ReadyFor::Lint,
            ReadyFor::LintNothing,
            ReadyFor::Doctor,
        ]
        .into_iter()
        .map(|r| (r, r.needs(msvc), r.runs_the_compiler()))
        .collect();
        let alone = Needed::compilers([CompilerKind::Msvc]);
        assert_eq!(
            answers,
            [
                (ReadyFor::Build, alone.clone(), true),
                (ReadyFor::Check, alone.clone(), true),
                (
                    ReadyFor::Lint,
                    alone.clone().with_tool(Tool::ClangTidy),
                    false
                ),
                (ReadyFor::LintNothing, alone.clone(), false),
                (ReadyFor::Doctor, Needed::every(), false),
            ]
        );
        assert_eq!(ReadyFor::Build.needs(None), Needed::compilers([]));
        assert_eq!(ReadyFor::Doctor.needs(None), Needed::every());
    }

    /// A command that selects from several choices looks for each compiler
    /// they select, the automatic default included; a name cuno does not
    /// know adds nothing, as selection reports it
    /// (`docs/en/specs/toolchain.md`, "Detection").
    ///
    /// Mutations:
    /// - look for everything whatever is chosen
    /// - look for everything, or for nothing, when one name is unknown
    ///
    /// Each makes this test fail.
    #[test]
    fn what_is_needed_follows_every_choice() {
        let named = |name: &str| Choices {
            cli: Some(name.to_owned()),
            ..Choices::default()
        };
        assert_eq!(
            needed_by([&named("gcc"), &Choices::default()], HostOs::Windows),
            Needed::compilers([CompilerKind::Gcc, CompilerKind::Msvc])
        );
        assert_eq!(
            needed_by([&named("gcc"), &named("tcc")], HostOs::Windows),
            Needed::compilers([CompilerKind::Gcc])
        );
    }

    /// A check and lint build the recipes a package uses, so they check the
    /// standard library with the compiled ones as a build does, in build
    /// order, and with no other dependency and no headers-only recipe
    /// (`toolchain.md`, "Minimum compiler versions").
    ///
    /// Mutations: let a check or lint check
    /// - no dependency
    /// - every dependency
    /// - a headers-only recipe
    /// - in another order
    ///
    /// Each makes this test fail.
    #[test]
    fn a_check_asks_about_the_recipes_it_builds() {
        let (selected, prepared) = (selected(), prepared());
        let package = |name: &str, lib: &str| {
            ResolvedPackage::new(
                format!("C:/{name}"),
                manifest(&format!(
                    "[package]\nname = \"{name}\"\nversion = \"1.0.0\"\n[lib]\n{lib}"
                )),
            )
        };
        let recipe = |mut package: ResolvedPackage| {
            package.kind =
                cuno_manifest::PackageKind::Recipe(Box::new(cuno_manifest::RecipeBuild {
                    source: package.root().join("source"),
                    editable: false,
                    dir: package.root().join("copy"),
                    builds: PathBuf::from("C:/home/builds"),
                    options: Default::default(),
                    links: vec!["x".to_owned()],
                    features: Vec::new(),
                    cmake: PathBuf::from("cmake"),
                    ninja: PathBuf::from("ninja"),
                }));
            package
        };
        let mut app = ResolvedPackage::new(
            "C:/app",
            manifest("[package]\nname = \"app\"\nversion = \"0.1.0\"\n"),
        );
        // `boxed` is built after `sdl`, which it uses; `glm` is headers only.
        let mut boxed = recipe(package("boxed", ""));
        boxed
            .dependencies
            .push(std::sync::Arc::new(recipe(package("sdl", ""))));
        app.dependencies
            .push(std::sync::Arc::new(package("lib", "")));
        app.dependencies.push(std::sync::Arc::new(boxed));
        app.dependencies.push(std::sync::Arc::new(recipe(package(
            "glm",
            "kind = \"header-only\"\n",
        ))));
        let asked = |ready_for| -> Vec<Option<String>> {
            probe_compiles(
                &selected,
                &prepared,
                Some(&app),
                ready_for,
                Profile::DEV,
                Path::new("C:/here"),
                Target::native(HostOs::Windows).unwrap(),
                Path::new("C:/home/include"),
            )
            .into_iter()
            .map(|c| c.dependency.map(|(name, _)| name))
            .collect()
        };
        let some = |name: &str| Some(name.to_owned());
        for ready_for in [ReadyFor::Check, ReadyFor::Lint] {
            assert_eq!(asked(ready_for), [None, some("sdl"), some("boxed")]);
        }
        assert_eq!(
            asked(ReadyFor::Build),
            [None, some("lib"), some("sdl"), some("boxed")]
        );
    }

    /// A check is made ready for a check; every goal that links, for a
    /// build. Every goal is listed, so a new one has to be too.
    ///
    /// Mutation: make a `cuno run` or `cuno test` ready for a check, or a
    /// check for a build; this test fails.
    #[test]
    fn each_goal_is_ready_for_its_command() {
        use crate::pipeline::Goal;
        let goals = [
            (Goal::Build, ReadyFor::Build),
            (
                Goal::Check {
                    programs: true,
                    tests: false,
                },
                ReadyFor::Check,
            ),
            (Goal::Run { bin: None }, ReadyFor::Build),
            (Goal::Test, ReadyFor::Build),
        ];
        for (goal, ready_for) in goals {
            assert_eq!(goal.ready_for(), ready_for, "{goal:?}");
        }
    }

    /// A build and doctor compile every dependency; a check and lint only
    /// those from the recipe index, which they build. Every command is
    /// listed, so a new one has to be too.
    ///
    /// Mutation: return every dependency for a check or lint, none of them,
    /// or only the direct ones for a build; this test fails.
    #[test]
    fn which_dependencies_each_command_compiles() {
        let mut app = ResolvedPackage::new(
            "C:/app",
            manifest("[package]\nname = \"app\"\nversion = \"0.1.0\"\n"),
        );
        let mut lib = ResolvedPackage::new(
            "C:/lib",
            manifest("[package]\nname = \"lib\"\nversion = \"0.1.0\"\n[lib]\n"),
        );
        let mut sdl = ResolvedPackage::new(
            "C:/sdl",
            manifest("[package]\nname = \"sdl\"\nversion = \"3.4.0\"\n[lib]\n"),
        );
        sdl.kind = cuno_manifest::PackageKind::Recipe(Box::new(cuno_manifest::RecipeBuild {
            source: PathBuf::from("C:/sdl/source"),
            editable: false,
            dir: PathBuf::from("C:/app/target/recipes/sdl"),
            builds: PathBuf::from("C:/home/builds"),
            options: Default::default(),
            links: vec!["SDL3".to_owned()],
            features: Vec::new(),
            cmake: PathBuf::from("cmake"),
            ninja: PathBuf::from("ninja"),
        }));
        // `sdl` only through `lib`, so a command that took only the direct
        // dependencies would miss it.
        lib.dependencies.push(std::sync::Arc::new(sdl));
        app.dependencies.push(std::sync::Arc::new(lib));
        let names = |ready_for: ReadyFor| -> Vec<String> {
            ready_for
                .compiled_dependencies(&app)
                .into_iter()
                .map(|d| d.manifest.package.name.clone())
                .collect()
        };
        assert_eq!(names(ReadyFor::Build), ["sdl", "lib"]);
        assert_eq!(names(ReadyFor::Doctor), ["sdl", "lib"]);
        assert_eq!(names(ReadyFor::Check), ["sdl"]);
        assert_eq!(names(ReadyFor::Lint), ["sdl"]);
    }
}
