//! Running a planned graph and showing what it does: the `Compiling`
//! lines, the steps' output, `-v`'s `Dirty` and `Running` lines, and the
//! commands a failure names (`docs/en/specs/commands.md`, "`cuno build` /
//! `cuno check`"). Planning is [`super`]'s; a backend that runs the graph
//! another way would replace this module alone.

use super::*;
use crate::exec::Event;
use crate::state::Records;

/// What [`run_graph`] runs a graph for.
pub(super) struct GraphRun<'a, 't> {
    /// The packages built, the members of a workspace or the one project.
    /// They give the packages' lines, the package named when no step is to
    /// blame (the first), and the dependencies that have lines and recipe
    /// homes.
    pub(super) packages: &'a [&'a ResolvedPackage],
    /// Where the steps run: the workspace's root, or the project's
    /// (`docs/en/specs/manifest.md`, "What is shared").
    pub(super) runs_in: &'a Path,
    /// The claim on the output directory, held as proof that it was made
    /// before anything runs: a `GraphRun` cannot be built without one, so
    /// keep the field although nothing reads it. The steps write at the
    /// paths their layout gave them (`build.md`, "Output directory").
    pub(super) _claimed: &'a layout::Claimed,
    /// The compiler, named on the project's line and used by the build
    /// records to judge steps.
    pub(super) tool: &'a Toolchain<'t>,
    /// The profile whose recipe homes are held.
    pub(super) profile: Profile,
    /// The profile's directory, where the file the build's records are
    /// gathered in is kept (`build.md`, "Deciding what changed").
    pub(super) records_dir: PathBuf,
    /// The host, whose way of comparing names the records and a header's
    /// shown path use.
    pub(super) host: HostOs,
    /// The target, whose recipe homes are held.
    pub(super) target: Target,
    /// How many steps run at once.
    pub(super) jobs: usize,
    /// What runs the steps.
    pub(super) spawner: &'a dyn Spawner,
    /// Each dependency's source as `cuno tree` shows it, by name.
    pub(super) sources: &'a std::collections::BTreeMap<String, String>,
    /// The word of each package's line: `Compiling` or `Checking`.
    pub(super) verb: &'static str,
}

/// Runs a planned graph as every command that builds does: marks the
/// output directory cuno's (a directory it cannot mark only makes `cuno
/// clean` refuse it), judges steps by the build records, holds the recipe homes in
/// cuno home until it is done (`dependencies.md`, "Building"), and shows
/// what runs under each package's line ([`PackageLines`]). A step that
/// fails is [`BuildError::Failed`], naming its package.
pub(super) fn run_graph(
    run: &GraphRun<'_, '_>,
    graph: &Graph,
    shell: &mut Shell,
) -> Result<(), BuildError> {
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
    use super::*;
    use crate::pipeline::tests::{Screen, screen_text, step_of};
    use cuno_core::Env;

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
}
