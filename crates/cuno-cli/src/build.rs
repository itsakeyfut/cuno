//! `cuno build`, `check` and `run`: resolve the settings, prepare the
//! toolchain, then pass the build to `cuno_build::pipeline`; `run` then
//! runs the program. See `docs/en/specs/commands.md`, "`cuno build` / `cuno
//! check`".

use std::ffi::OsString;
use std::fmt;
use std::path::{Path, PathBuf};
use std::time::Instant;

use cuno_build::exec::SystemSpawner;
use cuno_build::pipeline::{self, Request, Toolchain};
use cuno_build::{bundled, toolchain};
use cuno_core::{CunoError, Env, ExitClass, Shell};
use cuno_manifest::{ConfigError, Profile, ResolvedPackage, Settings};
use cuno_toolchain::msvc::SystemRegistry;
use cuno_toolchain::msvc::{Remembered, Remembering};
use cuno_toolchain::{HostOs, Runner, SystemRunner, Target};

/// The options of `cuno build` (`commands.md`, "Available for build commands
/// (`build` / `run` / `check` / `test` / `bench`)").
#[derive(Debug, Default)]
pub struct BuildArgs {
    /// `--release`.
    pub release: bool,
    /// `--profile`.
    pub profile: Option<String>,
    /// `--target`, reserved.
    pub target: Option<String>,
    /// `--locked` and `--offline`.
    pub fetching: crate::Fetching,
    /// `-p`, the workspace members to build: when empty, the directory the
    /// command runs in decides (`docs/en/specs/manifest.md`, "Locating the
    /// workspace and choosing targets").
    pub packages: Vec<String>,
}

/// The settings of a command that needs a project: build, check, run, test
/// and clean. Outside a project, the missing project is the error, whatever
/// the settings contain, so every such command reports the same error there
/// (`docs/en/specs/commands.md`, "`cuno build` / `cuno check`").
pub(crate) fn in_project(
    resolved: Result<Settings, ConfigError>,
    cwd: &Path,
) -> Result<Settings, Box<dyn CunoError>> {
    match cuno_manifest::find_project(cwd, cuno_core::NameCase::host()) {
        Ok(Some(_)) => {
            let settings = resolved.map_err(boxed)?;
            // A workspace's root holds no package; building every member
            // from it is planned for #786.
            if settings.project.is_none()
                && let Some(workspace) = &settings.workspace
            {
                return Err(Box::new(CommandError::WorkspaceRoot {
                    root: workspace.root.clone(),
                }));
            }
            Ok(settings)
        }
        Ok(None) => Err(Box::new(CommandError::NoProject {
            cwd: cwd.to_owned(),
        })),
        Err(error) => Err(boxed(error)),
    }
}

/// The settings of a build command or `cuno clean`: like [`in_project`],
/// but a workspace root, which holds no package, is accepted too; there the
/// command acts on every member (`docs/en/specs/manifest.md`, "Locating the
/// workspace and choosing targets").
pub(crate) fn in_project_or_workspace(
    resolved: Result<Settings, ConfigError>,
    cwd: &Path,
) -> Result<Settings, Box<dyn CunoError>> {
    match cuno_manifest::find_project(cwd, cuno_core::NameCase::host()) {
        Ok(Some(_)) => resolved.map_err(boxed),
        Ok(None) => Err(Box::new(CommandError::NoProject {
            cwd: cwd.to_owned(),
        })),
        Err(error) => Err(boxed(error)),
    }
}

/// The packages a build command acts on, resolved: outside a workspace, the
/// project. In a workspace, the members `-p` names, or the member the
/// command ran in, or every member at the root
/// (`docs/en/specs/manifest.md`, "Locating the workspace and choosing
/// targets").
pub(crate) fn chosen<'s>(
    settings: &'s Settings,
    packages: &[String],
) -> Result<Vec<&'s ResolvedPackage>, Box<dyn CunoError>> {
    let Some(workspace) = &settings.workspace else {
        if !packages.is_empty() {
            return Err(Box::new(CommandError::PackageOutsideWorkspace));
        }
        let project = settings
            .project
            .as_ref()
            .expect("in_project found the project the settings were read from");
        return Ok(vec![project]);
    };
    acted_on(
        workspace,
        &settings.members,
        settings.project.as_ref(),
        packages,
    )
    .map_err(|e| Box::new(e) as Box<dyn CunoError>)
}

/// The members of `workspace` a command acts on, out of the resolved
/// `members`: those `packages` (`-p`) names, else `project`'s member when
/// the command ran inside one, else every member
/// (`docs/en/specs/manifest.md`, "Locating the workspace and choosing
/// targets"). The same rule decides what is built and what is fetched for
/// it ("What is shared").
pub(crate) fn acted_on<'m>(
    workspace: &cuno_manifest::Workspace,
    members: &'m [ResolvedPackage],
    project: Option<&'m ResolvedPackage>,
    packages: &[String],
) -> Result<Vec<&'m ResolvedPackage>, CommandError> {
    let member = |name: &str| members.iter().find(|m| m.manifest.package.name == name);
    if !packages.is_empty() {
        let mut chosen = Vec::new();
        for name in packages {
            let Some(found) = member(name) else {
                return Err(CommandError::NotAMember {
                    name: name.clone(),
                    root: workspace.root.clone(),
                    members: workspace.members.iter().map(|m| m.name.clone()).collect(),
                });
            };
            if !chosen
                .iter()
                .any(|c: &&ResolvedPackage| std::ptr::eq(*c, found))
            {
                chosen.push(found);
            }
        }
        return Ok(chosen);
    }
    Ok(match project {
        Some(project) => vec![member(&project.manifest.package.name).unwrap_or(project)],
        None => members.iter().collect(),
    })
}

/// The member of `chosen` that `cuno run` runs: the only one with an
/// executable to build. Two or more are a usage error that names them
/// (`docs/en/specs/manifest.md`, "Locating the workspace and choosing
/// targets").
fn runnable<'s>(
    chosen: &[&'s ResolvedPackage],
    settings: &Settings,
    host: HostOs,
) -> Result<&'s ResolvedPackage, Box<dyn CunoError>> {
    // A member whose sources cannot be classified is an error, not a
    // member without a program: taken for one, another member would run.
    let mut with_programs: Vec<&ResolvedPackage> = Vec::new();
    for &package in chosen {
        let sources = cuno_build::sources::classify(
            package.root(),
            &package.manifest,
            &settings.target_dir,
            host,
        )
        .map_err(|e| Box::new(e) as Box<dyn CunoError>)?;
        if !sources.bins.is_empty() {
            with_programs.push(package);
        }
    }
    match with_programs[..] {
        [one] => Ok(one),
        // None has one: return the first, whose build reports the error.
        [] => Ok(chosen[0]),
        _ => Err(Box::new(CommandError::WhichToRun {
            members: (with_programs.iter())
                .map(|p| p.manifest.package.name.clone())
                .collect(),
        })),
    }
}

/// [`chosen`], refusing a workspace with no members: at its root there is
/// nothing to act on (`docs/en/specs/manifest.md`, "Root and members").
pub(crate) fn chosen_members<'s>(
    settings: &'s Settings,
    packages: &[String],
) -> Result<Vec<&'s ResolvedPackage>, Box<dyn CunoError>> {
    let chosen = chosen(settings, packages)?;
    if chosen.is_empty() {
        let root = settings.workspace.as_ref().map(|w| w.root.clone());
        return Err(Box::new(CommandError::NoMembers {
            root: root.expect("only a workspace's root has no package to build"),
        }));
    }
    Ok(chosen)
}

/// Prepares the toolchain for each of `chosen`, each with its own
/// `[toolchain]`, as it would be from inside that member. Refused when a
/// different compiler would be selected for one of them: members built
/// together share one compiler (`docs/en/specs/manifest.md`, "What is
/// shared"). Returns the first member's toolchain.
// Each argument is a separate input; bundling them in a struct would only
// rename them.
#[allow(clippy::too_many_arguments)]
pub(crate) fn ready_members(
    chosen: &[&ResolvedPackage],
    settings: &Settings,
    ready_for: toolchain::ReadyFor,
    profile: Profile,
    env: &Env,
    host: HostOs,
    target: Target,
    temp: &Path,
    runner: &dyn Runner,
    shell: &mut Shell,
) -> Result<toolchain::Ready, Box<dyn CunoError>> {
    let mut readied: Vec<(String, toolchain::Ready)> = Vec::new();
    for package in chosen {
        let mut own = settings.clone();
        own.compiler = toolchain::member_choices(settings, package);
        own.constraints = package.manifest.constraints.clone();
        let ready = toolchain::ready(
            ready_for,
            &own,
            package,
            profile,
            env,
            host,
            target,
            temp,
            runner,
            &SystemRegistry,
            shell,
        )?;
        readied.push((package.manifest.package.name.clone(), ready));
    }
    // Every member's selected compiler, including those that selection
    // alone does not prepare: a workspace uses one compiler, whichever
    // members a command builds (`docs/en/specs/manifest.md`, "What is
    // shared").
    let mut selections: Vec<(String, cuno_toolchain::select::Selected)> = (readied.iter())
        .map(|(name, ready)| (name.clone(), ready.selected.clone()))
        .collect();
    // The members not readied above are selected too, and their
    // selections joined to the readied ones', so the comparison below sees
    // every member.
    let others: Vec<toolchain::PlaceMember<'_>> = (toolchain::place_members(settings).into_iter())
        .filter(|m| !chosen.iter().any(|c| std::ptr::eq(*c, m.package)))
        .collect();
    if !others.is_empty() {
        let unready = toolchain::select_members(&others, settings, env, host, runner);
        if let Some(error) = unready.failed {
            return Err(boxed(error));
        }
        selections.extend(unready.selected);
    }
    if let Some(members) = toolchain::differing_compilers(&selections) {
        return Err(Box::new(CommandError::DifferentCompilers { members }));
    }
    Ok(readied.swap_remove(0).1)
}

/// What a build command does once the project is built.
#[derive(Debug)]
pub enum Goal {
    /// `cuno build`: compile and link.
    Build,
    /// `cuno check`: check the program's sources, the test build's, or both
    /// (`commands.md`, "`cuno build` / `cuno check`").
    Check {
        /// The program's sources.
        programs: bool,
        /// The test build's.
        tests: bool,
    },
    /// `cuno run`: build, then run the executable `bin` names, or the only
    /// one, with `args`.
    Run {
        /// `--bin`.
        bin: Option<String>,
        /// What follows `--`.
        args: Vec<OsString>,
    },
    /// `cuno test`: build the test executables, then run their tests
    /// (`commands.md`, "`cuno test [filter]`").
    Test {
        /// The filter: run only the tests whose names contain it.
        filter: Option<String>,
        /// `--nocapture`.
        nocapture: bool,
        /// `--junit`: where to write the JUnit report, as given; `build`
        /// resolves it against the current directory.
        junit: Option<PathBuf>,
        /// `--timeout`: seconds, overriding each package's `[test]
        /// timeout`.
        timeout: Option<u64>,
        /// `--fail-fast`: stop at the first failed test.
        fail_fast: bool,
    },
    /// `cuno bench`: build the benchmark executables, then run them
    /// (`commands.md`, "`cuno bench [filter]`").
    Bench {
        /// The filter: run only the benchmarks whose names contain it.
        filter: Option<String>,
        /// `--timeout`: seconds, overriding each package's `[test]
        /// timeout`.
        timeout: Option<u64>,
    },
}

/// `goal` with `cuno test --junit`'s path resolved against `cwd` like every
/// path argument, before anything is built or removed: a path that depends
/// on the current drive is refused (`docs/en/specs/testing.md`, "JUnit
/// report").
fn junit_resolved(goal: Goal, cwd: &Path) -> Result<Goal, Box<dyn CunoError>> {
    match goal {
        Goal::Test {
            filter,
            nocapture,
            junit: Some(path),
            timeout,
            fail_fast,
        } => Ok(Goal::Test {
            filter,
            nocapture,
            junit: Some(
                crate::argument_path(&path, cwd).map_err(|e| Box::new(e) as Box<dyn CunoError>)?,
            ),
            timeout,
            fail_fast,
        }),
        goal => Ok(goal),
    }
}

/// Carries out `goal` for the project around `cwd` and returns the exit
/// code: 0; for `cuno run`, the program's; for `cuno test`, 1 when a test
/// failed or an executable's tests could not be listed. A failed build is
/// an error, which also exits 1. `settings` were resolved before dispatch;
/// their error is reported after the command's own argument errors.
// Each argument is a separate input; bundling them in a struct would only
// rename them.
#[allow(clippy::too_many_arguments)]
pub fn build(
    goal: Goal,
    args: BuildArgs,
    settings: Result<Settings, ConfigError>,
    env: &Env,
    cwd: &Path,
    host: HostOs,
    build_target: Target,
    temp: &Path,
    shell: &mut Shell,
) -> Result<i32, Box<dyn CunoError>> {
    let started = Instant::now();
    refuse_target(args.target.as_deref())?;
    let goal = junit_resolved(goal, cwd)?;
    let profile = profile_named(args.release, args.profile.as_deref());
    let settings = in_project_or_workspace(settings, cwd)?;
    let settings = crate::with_dependencies(
        settings,
        args.fetching,
        crate::Tools::Fetch,
        &args.packages,
        env,
        host,
        build_target,
        cwd,
        shell,
    )
    .map_err(boxed)?;
    // The packages built: in a workspace, those `-p` names, or else the
    // directory the command ran in decides (`docs/en/specs/manifest.md`,
    // "Locating the workspace and choosing targets").
    let mut chosen = chosen_members(&settings, &args.packages)?;
    // `goal` is the command's goal; the pipeline gets its own. The
    // command's goal is still read after the build, for what `cuno run` and
    // `cuno test` do with the result.
    let (pipeline_goal, run) = match &goal {
        Goal::Build => (pipeline::Goal::Build, None),
        Goal::Check { programs, tests } => (
            pipeline::Goal::Check {
                programs: *programs,
                tests: *tests,
            },
            None,
        ),
        Goal::Run { bin, args } => (
            pipeline::Goal::Run {
                bin: bin.as_deref(),
            },
            Some(args),
        ),
        Goal::Test { .. } => (pipeline::Goal::Test, None),
        Goal::Bench { .. } => (pipeline::Goal::Bench, None),
    };
    // `cuno run` builds and runs one member: the one with an executable
    // when several are chosen (commands.md, "`cuno run`").
    if run.is_some() && chosen.len() > 1 {
        chosen = vec![runnable(&chosen, &settings, host)?];
    }
    require_profile(profile, &chosen, settings.workspace.is_some())?;
    // The compiler, its environment, and its pairing with the standard
    // library are checked for every member built, before anything is built
    // (toolchain.md); members built together share one compiler.
    let system = SystemRunner::new();
    // On Windows, cl.exe's output is answered from what the output
    // directory remembers while that cl.exe is unchanged
    // (`docs/en/specs/toolchain.md`, "Visual Studio / Build Tools").
    let memory_path = settings
        .target_dir
        .as_path()
        .join(cuno_build::layout::MSVC_MEMORY);
    let remembered = match host {
        HostOs::Windows => Remembered::load(&memory_path, env!("CARGO_PKG_VERSION")),
        HostOs::Linux | HostOs::Macos | HostOs::Other(_) => Remembered::default(),
    };
    let runner = Remembering::new(&system, remembered);
    let toolchain::Ready {
        selected, prepared, ..
    } = ready_members(
        &chosen,
        &settings,
        pipeline_goal.ready_for(),
        profile,
        env,
        host,
        build_target,
        temp,
        &runner,
        shell,
    )?;
    let (selected, prepared) = (&selected, &prepared);
    // A Windows program built with AddressSanitizer loads its runtime's
    // DLL: `cuno run` and `cuno test` put its directory first on PATH
    // (`build.md`, "Sanitizers"). Settings the compiler refuses are not
    // looked for: planning refuses them with an error (exit code 3) before
    // anything runs, and a warning about a runtime that will not be used
    // would come first. `sanitizer_refusal_of` is the function the
    // refusal asks, so the two cannot disagree.
    let asan_wanted = |p: &&ResolvedPackage| {
        let sanitize = p.manifest.profile_settings(profile).sanitize;
        sanitize.contains(cuno_toolchain::flags::Sanitizer::Address)
            && cuno_build::pipeline::sanitizer_refusal_of(selected.kind, build_target, p, profile)
                .is_none()
    };
    // The first package that wants it stands for all: the DLL's directory
    // depends only on AddressSanitizer being asked for, with the compiler
    // and target every chosen package shares.
    let asan_dir = match chosen.iter().find(|p| asan_wanted(p)) {
        Some(p) => {
            let runtime = (p.manifest.build_settings(
                cuno_manifest::Os::from(build_target.os()),
                cuno_manifest::CompilerName::from(selected.kind),
                profile,
            ))
            .runtime;
            let setup = cuno_toolchain::flags::SanitizerSetup::new(
                selected.kind,
                build_target,
                p.manifest.profile_settings(profile).sanitize,
                runtime,
                &selected.executable,
                prepared.sanitizer_runtime.as_ref(),
            );
            // Not found: the program will not start, so this is reported
            // now rather than left to an exit code from Windows.
            if setup.dll_missing {
                shell.warning(format!(
                    "found no AddressSanitizer runtime (clang_rt.asan_dynamic-x86_64.dll) for {}; a program built with it will not start unless the DLL is on PATH",
                    selected.executable.display()
                ));
            }
            setup.run_dll_dir
        }
        None => None,
    };
    let env = &match &asan_dir {
        Some(dir) => env.with("PATH", cuno_core::program::path_with_first(env, dir, host)),
        None => env.clone(),
    };
    let jobs = settings.jobs.get() as usize;
    let spawner = SystemSpawner {
        priority: settings.priority,
    };
    let bundled = bundled::expand(&settings.home).map_err(boxed)?;
    // A workspace's steps run in its root; its members' rules need no
    // `allow-build` (`docs/en/specs/manifest.md`, "What is shared").
    let members: Vec<PathBuf> = (settings.members.iter())
        .map(|m| m.root().to_owned())
        .collect();
    let runs_in = |package: &ResolvedPackage| -> PathBuf {
        settings
            .workspace
            .as_ref()
            .map_or_else(|| package.root().to_owned(), |w| w.root.clone())
    };
    let roots: Vec<PathBuf> = chosen.iter().map(|p| runs_in(p)).collect();
    let requests: Vec<Request<'_>> = (chosen.iter().zip(&roots))
        .map(|(package, runs_in)| Request {
            package,
            target_dir: &settings.target_dir,
            profile,
            goal: pipeline_goal,
            host,
            target: build_target,
            bundled: &bundled,
            jobs,
            started,
            toolchain: Toolchain::new(selected, prepared),
            spawner: &spawner,
            sources: &settings.dependency_sources,
            runs_in,
            members: &members,
        })
        .collect();
    // Beside compile_commands.json, so editors format and analyse as cuno
    // does (dev-tools.md, "Configuration"). A file that cannot be written,
    // or that belongs to the user, only affects the editor.
    for package in &chosen {
        for warning in cuno_tools::write_editor_files(package.root(), &package.manifest, host) {
            shell.warning(warning);
        }
    }
    // compile_commands.json describes every member of a workspace,
    // whatever is built (`docs/en/specs/manifest.md`, "What is shared").
    let described: Vec<&ResolvedPackage> = match &settings.workspace {
        Some(_) => settings.members.iter().collect(),
        None => chosen.clone(),
    };
    // An earlier run's report is removed before anything is built, so a
    // failed build or a stopped run does not leave one that looks current
    // (`testing.md`, "JUnit report"). A file that cannot be removed is
    // reported by the write, after the tests.
    if let Goal::Test {
        junit: Some(path), ..
    } = &goal
    {
        let _ = std::fs::remove_file(path);
    }
    // Coverage tools are located, and a compiler that cannot count is
    // refused, before anything is built; the earlier run's counts are
    // removed with its report (`testing.md`, "Coverage").
    let coverage_dir = cuno_build::layout::Layout::new(
        &settings.target_dir,
        profile,
        &roots[0],
        host,
        build_target,
    )
    .coverage_dir();
    let mut coverage = match &goal {
        Goal::Test { .. } => prepare_coverage(
            &chosen,
            profile,
            selected,
            &settings.target_dir,
            host,
            build_target,
            &roots[0],
            coverage_dir.clone(),
            env,
        )
        .map_err(boxed)?,
        _ => None,
    };
    match &coverage {
        Some(coverage) => coverage.clear(),
        // A report from an earlier run with coverage is removed so it does
        // not look like this run's (testing.md, "Coverage").
        None if matches!(goal, Goal::Test { .. }) => {
            let _ = std::fs::remove_dir_all(&coverage_dir);
        }
        None => {}
    }
    let built = pipeline::build_members(&requests, &described, shell);
    // Saved here, after the build, because the build is what claims the
    // output directory, and the spec writes the memory only into a claimed
    // one; it never claims the directory for this. It is saved before a
    // failed build's error is returned, so a build that fails to compile
    // still keeps what it learned (`docs/en/specs/toolchain.md`, "Visual
    // Studio / Build Tools"). A write that fails only costs the next build
    // cl.exe's runs.
    if matches!(host, HostOs::Windows)
        && runner.learned()
        && cuno_build::layout::is_claimed(&settings.target_dir)
    {
        let _ = (runner.memory()).save(&memory_path, env!("CARGO_PKG_VERSION"));
    }
    let built = built.map_err(boxed)?;
    if let Goal::Test {
        filter,
        nocapture,
        junit,
        timeout,
        fail_fast,
    } = &goal
    {
        // Each member's tests, run in its own root, in the members' order;
        // 0 only when every member's tests succeeded.
        let mut succeeded = true;
        let mut suites: Vec<cuno_test::junit::Suite> = Vec::new();
        let members = chosen.len();
        // Every test executable as built; coverage reads the counts against
        // them.
        let mut counted: Vec<PathBuf> = Vec::new();
        if let Some(coverage) = coverage.as_mut() {
            coverage.start(env, shell);
        }
        for (position, (package, built)) in chosen.iter().zip(built).enumerate() {
            // Whether members after this one would run.
            let more = position + 1 < members;
            let root = package.root();
            let executables: Vec<cuno_test::TestExecutable> = built
                .test_executables
                .into_iter()
                .map(|test| {
                    let other = test_framework(package.manifest.test.framework);
                    // cuno's own runner runs the sources' tests, and a
                    // `tests/` file's tests beside another framework's; the
                    // framework runs the rest (`testing.md`, "Policy: A +
                    // B").
                    let framework = match (&test.file, test.cuno_beside) {
                        (Some(_), false) => other,
                        (None, _) | (Some(_), true) => cuno_test::Framework::Cuno,
                    };
                    counted.push(test.path.clone());
                    let path = match &coverage {
                        Some(coverage) => coverage.executable(
                            test.path,
                            &package.manifest.package.name,
                            env,
                            shell,
                        ),
                        None => test.path,
                    };
                    cuno_test::TestExecutable {
                        path,
                        framework,
                        beside: test.file.is_some() && other != cuno_test::Framework::Cuno,
                        tests_file: test.file.clone(),
                    }
                })
                .collect();
            // Beside the test build's own output, so `cuno clean` removes
            // whatever an interrupted run leaves; each run creates its own
            // directory there (`build.md`, "Output directory").
            let layout = cuno_build::layout::Layout::new(
                &settings.target_dir,
                profile,
                root,
                host,
                build_target,
            );
            let scratch = layout.for_tests().test_dir();
            // The shared libraries of shared dependencies sit beside the
            // program's executables, not the tests'. On Windows the tests find
            // the DLLs on `PATH`; on Linux each test executable records the
            // directory itself, so the environment is left as given
            // (`docs/en/specs/dependencies.md`, "Building together with
            // dependencies").
            let test_env = match build_target.os() {
                cuno_toolchain::TargetOs::Windows => env.with(
                    "PATH",
                    cuno_core::program::path_with_first(env, layout.profile_dir(), host),
                ),
                // macOS's test executables record it too (`@executable_path`).
                cuno_toolchain::TargetOs::Linux | cuno_toolchain::TargetOs::Macos => env.clone(),
            };
            let test_env = match &coverage {
                Some(coverage) => coverage.env(&test_env),
                None => test_env,
            };
            let worker_env = coverage
                .as_ref()
                .map(|c| move |worker: usize| c.worker_env(worker));
            let summary = cuno_test::run(
                &cuno_test::TestRun {
                    executables: &executables,
                    filter: filter.as_deref(),
                    nocapture: *nocapture,
                    jobs,
                    // The option overrides the package's own setting; `0`
                    // means no limit (testing.md, "Execution").
                    timeout: Some(timeout.unwrap_or(package.manifest.test.timeout))
                        .filter(|&seconds| seconds > 0)
                        .map(std::time::Duration::from_secs),
                    fail_fast: *fail_fast,
                    batch: runs_in_batches(
                        coverage.is_some(),
                        package.manifest.profile_settings(profile).sanitize,
                        package.manifest.test.isolation,
                    ),
                    root,
                    package: &package.manifest.package.name,
                    cwd,
                    // The environment cuno was given, as `cuno run` passes it,
                    // with the DLLs' directory on `PATH` on Windows.
                    env: &test_env,
                    worker_env: worker_env.as_ref().map(|f| f as cuno_test::WorkerEnv<'_>),
                    scratch: &scratch,
                    case: host.name_case(),
                    launcher: &cuno_test::SystemLauncher,
                    tests_dir: cuno_build::sources::TESTS_DIR,
                    scratch_command: cuno_build::pipeline::TEST_SCRATCH_COMMAND,
                    result_file: cuno_build::pipeline::test_result_file,
                },
                shell,
            );
            // commands.md, "`cuno test [filter]`": 0 only when every test
            // that was meant to run ran and none failed.
            succeeded &= summary.succeeded();
            let (stopped, left) = (summary.stopped, summary.left);
            suites.extend(summary.suites);
            // The packages after it do not run either, and the run reports
            // that when anything was left unrun (testing.md, "Execution").
            if stopped {
                if left || more {
                    shell.note(
                        "stopped at the first failure (--fail-fast); the remaining test executables did not run",
                    );
                }
                break;
            }
        }
        if let Some(coverage) = coverage.as_mut() {
            coverage.finish(&counted, env, cwd, shell);
        }
        // Written once every test has run, whatever the results; a file
        // that cannot be written leaves the exit code to the tests
        // (`testing.md`, "JUnit report").
        if let Some(path) = junit
            && let Err(e) = write_whole(path, &cuno_test::junit::xml(&suites))
        {
            shell.warning(format!(
                "cannot write the JUnit report {}: {e}",
                path.display()
            ));
        }
        return Ok(if succeeded { 0 } else { 1 });
    }
    if let Goal::Bench { filter, timeout } = &goal {
        // Each member's benchmarks, run in its own root, in the members'
        // order; 0 only when every benchmark measured (commands.md, "`cuno
        // bench [filter]`").
        let mut succeeded = true;
        for (package, built) in chosen.iter().zip(built) {
            let root = package.root();
            let layout = cuno_build::layout::Layout::new(
                &settings.target_dir,
                profile,
                root,
                host,
                build_target,
            );
            // As for tests, a shared dependency's DLL is beside the
            // program's executables and is found on `PATH` on Windows.
            let bench_env = match build_target.os() {
                cuno_toolchain::TargetOs::Windows => env.with(
                    "PATH",
                    cuno_core::program::path_with_first(env, layout.profile_dir(), host),
                ),
                cuno_toolchain::TargetOs::Linux | cuno_toolchain::TargetOs::Macos => env.clone(),
            };
            let executables: Vec<cuno_test::bench::BenchExecutable> = (built.bench_executables)
                .into_iter()
                .map(|b| cuno_test::bench::BenchExecutable {
                    path: b.path,
                    file: b.file,
                })
                .collect();
            let summary = cuno_test::bench::run(
                &cuno_test::bench::BenchRun {
                    executables: &executables,
                    filter: filter.as_deref(),
                    timeout: Some(timeout.unwrap_or(package.manifest.test.timeout))
                        .filter(|&seconds| seconds > 0)
                        .map(std::time::Duration::from_secs),
                    root,
                    cwd,
                    env: &bench_env,
                    scratch: &layout.bench_dir(),
                    scratch_command: cuno_build::pipeline::BENCH_SCRATCH_COMMAND,
                    launcher: &cuno_test::SystemLauncher,
                    case: host.name_case(),
                },
                shell,
            );
            succeeded &= summary.succeeded();
        }
        return Ok(if succeeded { 0 } else { 1 });
    }
    let root = chosen[0].root();
    let (Some(exe), Some(args)) = (built.into_iter().next().and_then(|b| b.exe), run) else {
        return Ok(0);
    };
    let shown = cuno_core::program::shown(&exe, cwd);
    shell.status("Running", format!("`{}`", shown.display()));
    // The standard streams are left connected (commands.md, "`cuno run`").
    let status = cuno_core::program::command(&exe, args, env, root)
        .status()
        .map_err(|e| {
            Box::new(CommandError::CannotRun {
                exe: exe.clone(),
                reason: e.to_string(),
            }) as Box<dyn CunoError>
        })?;
    // An exit code cuno has a name for, such as a crash or a DLL that
    // failed to load, and a signal are reported. The code is returned
    // either way, a signal's as a shell reports it (commands.md, "Exit
    // codes").
    let terminated = cuno_core::program::Termination::of(status);
    match terminated {
        cuno_core::program::Termination::Exited(code) => {
            if let Some(name) = cuno_core::program::exit_code_name(code) {
                shell.error(format!(
                    "`{}` ended with exit code 0x{:08X}, {name}",
                    shown.display(),
                    code as u32
                ));
            }
        }
        cuno_core::program::Termination::Signaled(n) => {
            let name = cuno_core::program::signal_name(n)
                .map(|name| format!(" ({name})"))
                .unwrap_or_default();
            shell.error(format!(
                "`{}` was killed by signal {n}{name}",
                shown.display()
            ));
        }
    }
    Ok(terminated.exit_code())
}

/// The coverage `packages` ask for in `profile`, or `None` when none does.
/// A compiler that cannot count is refused, and its tools are located,
/// before anything is built (`testing.md`, "Coverage"). `root` is the
/// project's root, or the workspace's.
// Each argument is a separate input; bundling them in a struct would only
// rename them.
#[allow(clippy::too_many_arguments)]
fn prepare_coverage(
    packages: &[&ResolvedPackage],
    profile: Profile,
    selected: &cuno_toolchain::select::Selected,
    target_dir: &cuno_manifest::OutputDir,
    host: HostOs,
    target: Target,
    root: &Path,
    dir: PathBuf,
    env: &Env,
) -> Result<Option<cuno_test::coverage::run::Coverage>, CommandError> {
    use cuno_toolchain::coverage::{CoverageRefusal, CoverageTools};
    let counted: Vec<&&ResolvedPackage> = (packages.iter())
        .filter(|p| p.manifest.profile_settings(profile).coverage)
        .collect();
    if counted.is_empty() {
        return Ok(None);
    }
    let name = profile.as_str().to_owned();
    for package in &counted {
        let settings = package.manifest.profile_settings(profile);
        match cuno_toolchain::coverage::coverage_refusal(selected.kind, &settings) {
            None => {}
            Some(CoverageRefusal::NeedsDebugInfo) => {
                return Err(CommandError::CoverageNeedsDebugInfo { profile: name });
            }
            Some(CoverageRefusal::Lto) => {
                return Err(CommandError::CoverageWithLto { profile: name });
            }
        }
    }
    let xcrun = |tool: &str| -> Option<PathBuf> {
        let output = cuno_core::program::command(
            Path::new("xcrun"),
            &["--find".into(), tool.into()],
            env,
            root,
        )
        .output()
        .ok()
        .filter(|o| o.status.success())?;
        let found = PathBuf::from(String::from_utf8_lossy(&output.stdout).trim());
        found.is_absolute().then_some(found)
    };
    // For a link, such as a distribution's `/usr/bin/clang`, the tools are
    // also looked for beside the link's target.
    let real = std::fs::canonicalize(&selected.executable).ok();
    let tools = cuno_toolchain::coverage::coverage_tools(
        selected.kind,
        &selected.executable,
        real.as_deref(),
        &|p| p.is_file(),
        &xcrun,
    )
    .map_err(|missing| CommandError::CoverageToolMissing {
        missing,
        profile: name,
    })?;
    let tools = match tools {
        CoverageTools::Llvm { profdata, cov } => {
            cuno_test::coverage::run::Tools::Llvm { profdata, cov }
        }
        // Each worker's counts apart on Windows only, where MinGW's libgcov
        // retries a lock once a second (testing.md, "Coverage").
        CoverageTools::Gcov { gcov } => cuno_test::coverage::run::Tools::Gcov {
            gcov_tool: (target.os() == cuno_toolchain::TargetOs::Windows)
                .then(|| cuno_toolchain::coverage::gcov_tool(&gcov, &|p| p.is_file()))
                .flatten(),
            gcov,
        },
        CoverageTools::Microsoft { console } => {
            cuno_test::coverage::run::Tools::Microsoft { console }
        }
    };
    let packages: Vec<(PathBuf, PathBuf)> = (counted.iter())
        .map(|p| {
            let layout =
                cuno_build::layout::Layout::new(target_dir, profile, p.root(), host, target);
            (
                p.root().join(cuno_build::sources::SRC_DIR),
                layout.for_tests().test_dir().join(&p.manifest.package.name),
            )
        })
        .collect();
    cuno_test::coverage::run::Coverage::new(tools, dir, &packages, root, host.name_case())
        .map(Some)
        .map_err(|cuno_test::coverage::run::PercentInPath(dir)| {
            CommandError::CoveragePercentInPath { dir }
        })
}

/// Writes `text` to `path` whole or not at all: into a file beside it,
/// then renamed over it, so an interrupted write never leaves a truncated
/// file at `path` for a CI to read (`testing.md`, "JUnit report").
fn write_whole(path: &Path, text: &str) -> std::io::Result<()> {
    let mut partial = path.as_os_str().to_owned();
    partial.push(".partial");
    let partial = PathBuf::from(partial);
    std::fs::write(&partial, text)?;
    std::fs::rename(&partial, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&partial);
    })
}

/// The runner's framework for the one `[test] framework` names. A match, so
/// every framework the manifest accepts is one the runner can run.
fn test_framework(framework: cuno_manifest::Framework) -> cuno_test::Framework {
    match framework {
        cuno_manifest::Framework::Cuno => cuno_test::Framework::Cuno,
        cuno_manifest::Framework::GoogleTest => cuno_test::Framework::GoogleTest,
        cuno_manifest::Framework::Catch2 => cuno_test::Framework::Catch2,
        cuno_manifest::Framework::Doctest => cuno_test::Framework::Doctest,
    }
}

/// The profile `--release` or `--profile` names, `dev` by default. Each
/// package built is checked for it ([`require_profile`]) once the settings are
/// read (`build.md`, "Profiles").
pub(crate) fn profile_named(release: bool, name: Option<&str>) -> Profile {
    match (release, name) {
        (true, _) => Profile::RELEASE,
        (false, None) => Profile::DEV,
        (false, Some(name)) => Profile::named(name),
    }
}

/// Checks that each of `packages` has `profile`; a workspace member that
/// does not is named, as each member defines its own profiles (`build.md`,
/// "Profiles").
pub(crate) fn require_profile(
    profile: Profile,
    packages: &[&ResolvedPackage],
    workspace: bool,
) -> Result<(), Box<dyn CunoError>> {
    match packages.iter().find(|p| !p.manifest.has_profile(profile)) {
        None => Ok(()),
        Some(package) => Err(unknown_profile(
            profile,
            workspace.then(|| package.manifest.package.name.clone()),
            &[package],
        )),
    }
}

/// The error for `--profile` naming `profile`. With `package`, it is the
/// workspace member being built that lacks it; without, no package of the
/// project has it. The help lists the profiles of `having`: that member for
/// a build, every package for `cuno clean`.
pub(crate) fn unknown_profile(
    profile: Profile,
    package: Option<String>,
    having: &[&ResolvedPackage],
) -> Box<dyn CunoError> {
    let mut names: Vec<&str> = Profile::BUILT_IN.iter().map(|p| p.as_str()).collect();
    for package in having {
        for custom in package.manifest.profiles.keys() {
            if !names.contains(&custom.as_str()) {
                names.push(custom.as_str());
            }
        }
    }
    let names = match names.split_last() {
        Some((last, [])) => (*last).to_owned(),
        Some((last, rest)) => format!("{} or {last}", rest.join(", ")),
        None => String::new(),
    };
    Box::new(CommandError::UnknownProfile {
        name: profile.as_str().to_owned(),
        package,
        names,
    })
}

/// `--target`, which the build commands and lint accept and nothing
/// supports yet (`docs/en/specs/commands.md`, "Available for build commands
/// (`build` / `run` / `check` / `test` / `bench`)").
pub(crate) fn refuse_target(target: Option<&str>) -> Result<(), Box<dyn CunoError>> {
    match target {
        Some(_) => Err(Box::new(CommandError::TargetNotSupported)),
        None => Ok(()),
    }
}

pub(crate) fn boxed<E: CunoError + 'static>(error: E) -> Box<dyn CunoError> {
    Box::new(error)
}

/// What stops a build command, beyond the errors of the crates it calls.
#[derive(Debug)]
pub enum CommandError {
    /// Run outside a project.
    NoProject {
        /// Where it was run.
        cwd: PathBuf,
    },
    /// `--profile` names a profile a package built does not have.
    UnknownProfile {
        /// The name given.
        name: String,
        /// The member without it, in a workspace.
        package: Option<String>,
        /// The profiles that member has, as the help lists them.
        names: String,
    },
    /// `--target`, reserved for cross-compiling.
    TargetNotSupported,
    /// `-p` outside a workspace.
    PackageOutsideWorkspace,
    /// A workspace with no members, built from its root.
    NoMembers {
        /// The workspace's root.
        root: PathBuf,
    },
    /// `-p` naming a package that is not a member.
    NotAMember {
        /// The name given.
        name: String,
        /// The workspace's root.
        root: PathBuf,
        /// Its members' names.
        members: Vec<String>,
    },
    /// `cuno run` with several members holding an executable, and no `-p`.
    WhichToRun {
        /// Their names.
        members: Vec<String>,
    },
    /// Members built together for which different compilers are selected.
    DifferentCompilers {
        /// Two of them, each with its compiler as shown.
        members: [(String, String); 2],
    },
    /// What a command prints could not be written (`cuno metadata`).
    Unwritable {
        /// What it was.
        what: &'static str,
        /// Why.
        reason: String,
    },
    /// Run at a workspace's root, which holds no package.
    WorkspaceRoot {
        /// The workspace's root.
        root: PathBuf,
    },
    /// A tool the compiler's coverage needs is missing (`testing.md`,
    /// "Coverage").
    CoverageToolMissing {
        /// What was looked for, and where.
        missing: cuno_toolchain::coverage::MissingCoverageTool,
        /// The profile asking for coverage.
        profile: String,
    },
    /// MSVC's coverage in a profile without debug information.
    CoverageNeedsDebugInfo {
        /// The profile.
        profile: String,
    },
    /// MSVC's coverage in a profile with `lto`, whose whole-program
    /// optimisation leaves no `src/` code to count.
    CoverageWithLto {
        /// The profile.
        profile: String,
    },
    /// The coverage directory holds `%`, which LLVM reads as a pattern in
    /// the file name its counts are written to.
    CoveragePercentInPath {
        /// The directory.
        dir: PathBuf,
    },
    /// The built executable could not be started.
    CannotRun {
        /// The executable.
        exe: PathBuf,
        /// Why.
        reason: String,
    },
}

impl fmt::Display for CommandError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CommandError::NoProject { cwd } => write!(
                f,
                "could not find Cuno.toml in {} or any parent directory",
                cwd.display()
            ),
            CommandError::UnknownProfile {
                name,
                package: None,
                ..
            } => write!(f, "no profile named `{name}`"),
            CommandError::UnknownProfile {
                name,
                package: Some(package),
                ..
            } => write!(f, "no profile named `{name}` in `{package}`"),
            CommandError::TargetNotSupported => f.write_str("--target is not supported yet"),
            CommandError::PackageOutsideWorkspace => {
                f.write_str("-p picks members of a workspace, and this project is in none")
            }
            CommandError::NoMembers { root } => write!(
                f,
                "the workspace at {} has no members to build",
                root.display()
            ),
            CommandError::NotAMember { name, root, .. } => write!(
                f,
                "`{name}` is not a member of the workspace at {}",
                root.display()
            ),
            CommandError::WhichToRun { members } => write!(
                f,
                "more than one member has a program to run: {}",
                members.join(", ")
            ),
            CommandError::DifferentCompilers {
                members: [(a, x), (b, y)],
            } => write!(
                f,
                "the members `{a}` and `{b}` select different compilers ({x} and {y}), and a workspace uses one"
            ),
            CommandError::Unwritable { what, reason } => {
                write!(f, "cannot write {what}: {reason}")
            }
            CommandError::WorkspaceRoot { root } => write!(
                f,
                "{} is a workspace's root, which holds no package of its own",
                root.display()
            ),
            CommandError::CannotRun { exe, reason } => {
                write!(f, "could not run {}: {reason}", exe.display())
            }
            CommandError::CoverageToolMissing { missing, .. } => {
                write!(f, "{}", missing.message())
            }
            CommandError::CoverageNeedsDebugInfo { profile } => write!(
                f,
                "coverage with msvc needs `debug-info = true` in profile `{profile}`"
            ),
            CommandError::CoverageWithLto { profile } => write!(
                f,
                "coverage with msvc cannot count a profile with `lto = true` (`{profile}`)"
            ),
            CommandError::CoveragePercentInPath { dir } => write!(
                f,
                "the coverage directory {} holds `%`, which LLVM reads as a pattern",
                dir.display()
            ),
        }
    }
}

impl std::error::Error for CommandError {}

impl CunoError for CommandError {
    fn exit_class(&self) -> ExitClass {
        match self {
            // The program cuno built would not start: a problem with what
            // was built, not with the setup (commands.md, "Exit codes").
            CommandError::CannotRun { .. } => ExitClass::Failure,
            CommandError::NoProject { .. }
            | CommandError::UnknownProfile { .. }
            | CommandError::TargetNotSupported
            | CommandError::WorkspaceRoot { .. }
            | CommandError::NotAMember { .. }
            | CommandError::NoMembers { .. }
            | CommandError::DifferentCompilers { .. }
            | CommandError::CoverageToolMissing { .. }
            | CommandError::CoverageNeedsDebugInfo { .. }
            | CommandError::CoverageWithLto { .. }
            | CommandError::CoveragePercentInPath { .. }
            | CommandError::Unwritable { .. } => ExitClass::Setup,
            CommandError::PackageOutsideWorkspace | CommandError::WhichToRun { .. } => {
                ExitClass::Usage
            }
        }
    }

    fn help(&self) -> Option<String> {
        match self {
            CommandError::NoProject { .. } => {
                Some("run it in a directory that holds a Cuno.toml, or below one".to_owned())
            }
            CommandError::UnknownProfile { names, .. } => Some(format!("use {names}")),
            CommandError::WorkspaceRoot { .. } => {
                Some("run it in the directory of the member to build".to_owned())
            }
            CommandError::PackageOutsideWorkspace => Some("remove -p".to_owned()),
            CommandError::NoMembers { .. } => {
                Some("list the packages' directories in `members`".to_owned())
            }
            CommandError::NotAMember { members, .. } => {
                Some(format!("its members are {}", members.join(", ")))
            }
            CommandError::WhichToRun { .. } => Some("choose one with -p".to_owned()),
            CommandError::DifferentCompilers { .. } => {
                Some("select one compiler in every member's [toolchain]".to_owned())
            }
            CommandError::CoverageToolMissing { missing, profile } => Some(missing.help(profile)),
            CommandError::CoverageNeedsDebugInfo { profile } => {
                Some(format!("set `debug-info = true` in [profile.{profile}]"))
            }
            CommandError::CoverageWithLto { profile } => Some(format!(
                "set `lto = false` in [profile.{profile}], or use clang-cl for coverage"
            )),
            CommandError::CoveragePercentInPath { .. } => {
                Some("use an output directory whose path has no `%`".to_owned())
            }
            CommandError::TargetNotSupported
            | CommandError::CannotRun { .. }
            | CommandError::Unwritable { .. } => None,
        }
    }
}

/// Whether a package's tests run in batches: as `isolation` asks, except
/// under coverage, where a batch that is rerun would add its counts to the
/// reruns' (`docs/en/specs/testing.md`, "Coverage"), and under
/// ThreadSanitizer, where a race between two tests of a batch fails the
/// batch and its reruns one at a time would all pass ("Execution model:
/// running tests together").
fn runs_in_batches(
    coverage: bool,
    sanitize: cuno_toolchain::flags::Sanitizers,
    isolation: cuno_manifest::Isolation,
) -> bool {
    !coverage
        && !sanitize.contains(cuno_toolchain::flags::Sanitizer::Thread)
        && isolation == cuno_manifest::Isolation::Batch
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Tests run in batches only when `isolation = "batch"` asks and the
    /// profile counts no coverage and has no ThreadSanitizer
    /// (`docs/en/specs/testing.md`, "Execution model: running tests
    /// together").
    ///
    /// Mutation: batch under ThreadSanitizer or under coverage, or batch
    /// with `isolation = "process"`; this test fails.
    #[test]
    fn tests_run_in_batches_only_where_a_rerun_cannot_hide_a_failure() {
        use cuno_manifest::Isolation::{Batch, Process};
        use cuno_toolchain::flags::Sanitizers;
        let set = |names: &[&str]| Sanitizers::parse(names.iter().copied()).unwrap();
        assert!(runs_in_batches(false, set(&[]), Batch));
        assert!(runs_in_batches(false, set(&["address"]), Batch));
        assert!(!runs_in_batches(false, set(&[]), Process));
        assert!(!runs_in_batches(true, set(&[]), Batch));
        assert!(!runs_in_batches(false, set(&["thread"]), Batch));
        assert!(!runs_in_batches(
            false,
            set(&["undefined", "thread"]),
            Batch
        ));
    }

    /// A missing coverage tool is named with where it was looked for and
    /// what to do: MSVC's as part of Visual Studio, and GCC's help naming
    /// its own tool (`docs/en/specs/testing.md`, "Coverage").
    ///
    /// Mutation: name MSVC's as beside `cl.exe`; give GCC LLVM's help;
    /// exit with another code than 3; this test fails.
    #[test]
    fn a_missing_coverage_tool_says_what_to_do() {
        use cuno_toolchain::compiler::CompilerKind;
        let missing =
            |compiler: CompilerKind, tool: &str, beside: &str| CommandError::CoverageToolMissing {
                missing: cuno_toolchain::coverage::MissingCoverageTool {
                    compiler,
                    tool: tool.to_owned(),
                    beside: PathBuf::from(beside),
                },
                profile: "cov".to_owned(),
            };
        assert_eq!(
            missing(CompilerKind::Clang, "llvm-cov", "/usr/bin/clang").exit_class(),
            ExitClass::Setup
        );
        let said = |e: CommandError| (e.to_string(), e.help().unwrap());
        assert_eq!(
            said(missing(CompilerKind::Clang, "llvm-cov", "/usr/bin/clang")),
            (
                "coverage with clang needs llvm-cov, which is not beside /usr/bin/clang".to_owned(),
                "install LLVM's tools beside the compiler, or remove `coverage` from profile `cov`"
                    .to_owned()
            )
        );
        assert_eq!(
            said(missing(CompilerKind::Gcc, "gcov-13", "/usr/bin/gcc-13")).1,
            "install GCC's gcov beside the compiler, or remove `coverage` from profile `cov`"
        );
        assert_eq!(
            said(missing(CompilerKind::Msvc, "Microsoft.CodeCoverage.Console", "C:/VS/cl.exe")),
            (
                "coverage with msvc needs Microsoft.CodeCoverage.Console, which this Visual Studio does not have".to_owned(),
                "use clang-cl, or a Visual Studio that includes code coverage".to_owned()
            )
        );
    }

    /// A command acts on the members `-p` names, else on the member it ran
    /// in, else on every member; what it fetches follows the same rule
    /// (`docs/en/specs/manifest.md`, "Locating the workspace and choosing
    /// targets", "What is shared").
    ///
    /// Mutation: act on every member whatever `-p` or the directory says;
    /// this test fails.
    #[test]
    fn a_command_acts_on_the_members_chosen() {
        let package = |name: &str| {
            let text = format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\n");
            let root = Path::new("w").join(name);
            let manifest = cuno_manifest::parse_manifest(&text, Path::new("Cuno.toml"), &root)
                .unwrap()
                .value;
            ResolvedPackage::new(root, manifest)
        };
        let members = vec![package("game"), package("editor")];
        let workspace = cuno_manifest::Workspace {
            root: "w".into(),
            members: (members.iter())
                .map(|m| cuno_manifest::Member {
                    name: m.manifest.package.name.clone(),
                    root: m.root().to_owned(),
                })
                .collect(),
            inherited: cuno_manifest::Inherited::default(),
        };
        let names = |chosen: Vec<&ResolvedPackage>| -> Vec<String> {
            chosen
                .iter()
                .map(|m| m.manifest.package.name.clone())
                .collect()
        };
        let at_root = acted_on(&workspace, &members, None, &[]).unwrap();
        assert_eq!(names(at_root), ["game", "editor"]);
        let named = acted_on(&workspace, &members, None, &["editor".to_owned()]).unwrap();
        assert_eq!(names(named), ["editor"]);
        let inside = package("game");
        let within = acted_on(&workspace, &members, Some(&inside), &[]).unwrap();
        assert_eq!(names(within), ["game"]);
        assert!(acted_on(&workspace, &members, None, &["nope".to_owned()]).is_err());
    }

    /// `--release` selects `release`, no option selects `dev`, and
    /// `--profile` selects the profile it names. Each package built must
    /// have it; a workspace member that does not is named, and the help
    /// lists the profiles that package has (`build.md`, "Profiles").
    ///
    /// Mutations:
    /// - let `--release` lose to `--profile`
    /// - accept a profile a package does not define
    /// - name the member outside a workspace
    /// - leave a custom profile out of the help, or list a built-in one
    ///   twice
    ///
    /// Each makes this test fail.
    #[test]
    fn a_profile_is_one_each_package_built_has() {
        let package = |name: &str, profiles: &str| {
            let text = format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\n{profiles}");
            let root = Path::new("w").join(name);
            let manifest = cuno_manifest::parse_manifest(&text, Path::new("Cuno.toml"), &root)
                .unwrap()
                .value;
            ResolvedPackage::new(root, manifest)
        };
        assert_eq!(profile_named(false, None), Profile::DEV);
        assert_eq!(profile_named(true, None), Profile::RELEASE);
        assert_eq!(profile_named(true, Some("dev")), Profile::RELEASE);
        assert_eq!(profile_named(false, Some("release")), Profile::RELEASE);
        assert_eq!(
            profile_named(false, Some("profiling")).as_str(),
            "profiling"
        );

        let game = package(
            "game",
            "[profile.release]\nlto = true\n[profile.profiling]\ninherits = \"release\"\n",
        );
        let editor = package("editor", "");
        let profiling = Profile::named("profiling");
        assert!(require_profile(profiling, &[&game], false).is_ok());
        for profile in Profile::BUILT_IN {
            assert!(require_profile(profile, &[&game, &editor], true).is_ok());
        }
        let refused = require_profile(profiling, &[&game, &editor], true).unwrap_err();
        assert_eq!(
            refused.to_string(),
            "no profile named `profiling` in `editor`"
        );
        assert_eq!(refused.help().as_deref(), Some("use dev or release"));
        let refused = require_profile(Profile::named("bench"), &[&game], false).unwrap_err();
        assert_eq!(refused.to_string(), "no profile named `bench`");
        assert_eq!(
            refused.help().as_deref(),
            Some("use dev, release or profiling")
        );
        assert_eq!(refused.exit_class(), ExitClass::Setup);
    }
}
