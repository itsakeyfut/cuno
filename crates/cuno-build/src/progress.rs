//! The progress line a build draws while its graph runs: the steps done of
//! all of them, and the packages with a step running
//! (`docs/en/specs/commands.md`, "Format").

use crate::exec::Event;
use crate::recipe::recipe_stage;
use cuno_core::Shell;
use cuno_core::progress::Progress;
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// How long a build runs before its line is first drawn: a build that ends
/// sooner draws nothing. The engine's `Tick` while steps run is what draws
/// it when no step reports.
const FIRST_DRAW: Duration = Duration::from_millis(500);

/// The least time between two draws. A no-op build finds thousands of
/// steps up to date in a moment, and a terminal write for each would slow
/// it down. An update held back by it is drawn at the next event or tick.
const REDRAW: Duration = Duration::from_millis(100);

/// What the line shows, and when it was last drawn.
pub(crate) struct BuildProgress {
    line: Progress,
    /// The steps of each package now running.
    running: HashMap<String, usize>,
    done: usize,
    total: usize,
    started: Instant,
    drawn: Option<Instant>,
    /// The line on screen, so an unchanged one is not written again.
    shown: Option<String>,
}

impl BuildProgress {
    /// The line of a build of `total` steps that started at `started`.
    pub(crate) fn new(total: usize, started: Instant) -> BuildProgress {
        let mut line = Progress::default();
        line.steps(0, total);
        BuildProgress {
            line,
            running: HashMap::new(),
            done: 0,
            total,
            started,
            drawn: None,
            shown: None,
        }
    }

    /// Takes in `event`, seen at `now`, and draws the line if it is due.
    pub(crate) fn on(&mut self, event: &Event<'_>, now: Instant, shell: &mut Shell) {
        recipe_stage(&mut self.line, event);
        match event {
            Event::Started(step, _) => {
                *self.running.entry(step.package.clone()).or_default() += 1;
                self.line.package_started(&step.package);
            }
            Event::Finished(step, _) => {
                self.done += 1;
                if let Some(left) = self.running.get_mut(&step.package) {
                    *left = left.saturating_sub(1);
                    if *left == 0 {
                        self.running.remove(&step.package);
                        self.line.package_idle(&step.package);
                    }
                }
            }
            Event::UpToDate(_) => self.done += 1,
            Event::Replayed(..) | Event::Line(..) | Event::DatedAhead(_) | Event::Tick => {}
        }
        self.line.steps(self.done, self.total);
        let due = now.duration_since(self.started) >= FIRST_DRAW
            && self
                .drawn
                .is_none_or(|drawn| now.duration_since(drawn) >= REDRAW);
        if due {
            let line = self.line.line(shell.width());
            if line != self.shown {
                shell.progress(line.clone());
                self.shown = line;
                self.drawn = Some(now);
            }
        }
    }

    /// The line as it stands, for a terminal `width` columns wide.
    #[cfg(test)]
    fn current(&self, width: usize) -> Option<String> {
        self.line.line(width)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::exec::Output;
    use crate::graph::{Step, StepKind};
    use crate::pipeline::tests::Screen;
    use cuno_core::Env;
    use std::path::PathBuf;

    fn step(package: &str) -> Step {
        Step {
            package: package.to_owned(),
            kind: StepKind::Compile {
                source: PathBuf::from("a.cpp"),
            },
            program: PathBuf::from("cl.exe"),
            args: Vec::new(),
            output: PathBuf::from("a.obj"),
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

    fn ok() -> Output {
        Output {
            success: true,
            stdout: Vec::new(),
            stderr: Vec::new(),
        }
    }

    fn terminal(screen: &Screen) -> Shell {
        let env = Env::from_pairs(std::iter::empty(), cuno_core::NameCase::Sensitive);
        let mut shell = Shell::new(
            Box::new(screen.clone()),
            Some(cuno_core::ColorChoice::Never),
            &env,
            true,
        );
        shell.set_width(Some(80));
        shell
    }

    fn names(line: &str) -> &str {
        line.split_once(": ").map_or("", |(_, names)| names)
    }

    fn quiet_shell() -> Shell {
        let env = Env::from_pairs(std::iter::empty(), cuno_core::NameCase::Sensitive);
        Shell::new(Box::new(std::io::sink()), None, &env, false)
    }

    fn failed() -> Output {
        Output {
            success: false,
            ..ok()
        }
    }

    /// Steps found up to date, finished or failed count as done, and a
    /// replayed output does not count again; a package is listed while a
    /// step of it runs, in the order packages started, and leaves the list
    /// when its last running step ends; a package only ever up to date is
    /// never listed.
    ///
    /// Mutations:
    /// - count only `Finished`, or only a step that succeeded
    /// - count `Replayed` too
    /// - drop a package on its first finished step
    /// - list a package found up to date
    ///
    /// Each makes this test fail.
    #[test]
    fn steps_done_and_packages_running_are_counted() {
        let mut shell = quiet_shell();
        let at = Instant::now();
        let mut progress = BuildProgress::new(5, at);
        let (a1, a2, b, fresh) = (step("app"), step("app"), step("sdl3"), step("glm"));
        progress.on(&Event::UpToDate(&fresh), at, &mut shell);
        progress.on(&Event::Replayed(&fresh, b"warning\n"), at, &mut shell);
        progress.on(&Event::Started(&a2, None), at, &mut shell);
        progress.on(&Event::Started(&b, None), at, &mut shell);
        progress.on(&Event::Started(&a1, None), at, &mut shell);
        let line = progress.current(200).unwrap();
        assert!(line.contains("] 1/5: "), "{line}");
        assert_eq!(names(&line), "app, sdl3");
        progress.on(&Event::Finished(&a2, &ok()), at, &mut shell);
        assert_eq!(names(&progress.current(200).unwrap()), "app, sdl3");
        progress.on(&Event::Finished(&a1, &failed()), at, &mut shell);
        let line = progress.current(200).unwrap();
        assert!(line.contains("] 3/5: sdl3"), "{line}");
    }

    /// A recipe's stage, from its configure and from Ninja's lines, shows
    /// after its name on the build's line.
    ///
    /// Mutation: leave `recipe_stage` out of `on`; this test fails.
    #[test]
    fn a_recipe_s_stage_shows_on_the_build_line() {
        use crate::graph::{RecipeProgress, RecipeStage};
        let mut shell = quiet_shell();
        let at = Instant::now();
        let mut progress = BuildProgress::new(2, at);
        let build = Step {
            kind: StepKind::Recipe {
                also: Vec::new(),
                clean: Vec::new(),
                stand_ins: Vec::new(),
                progress: Some(RecipeProgress {
                    name: "sdl3".to_owned(),
                    stage: RecipeStage::BuildAndInstall,
                }),
            },
            ..step("sdl3")
        };
        progress.on(&Event::Started(&build, None), at, &mut shell);
        progress.on(&Event::Line(&build, b"[120/340] cc x\n"), at, &mut shell);
        assert_eq!(
            names(&progress.current(200).unwrap()),
            "sdl3 [build 120/340]"
        );
    }

    /// Nothing is drawn before half a second, and then no sooner than a
    /// tenth after the last draw; a tick draws what changed since, and the
    /// line is drawn at the terminal's width.
    ///
    /// Mutations:
    /// - draw from the start, or wait other than half a second
    /// - redraw at another interval, or on every event
    /// - draw at a width other than the terminal's
    ///
    /// Each makes this test fail.
    #[test]
    fn the_line_is_drawn_late_and_seldom() {
        let screen = Screen::default();
        let mut shell = terminal(&screen);
        shell.set_width(Some(40));
        let start = Instant::now();
        let ms = |n: u64| start + Duration::from_millis(n);
        let mut progress = BuildProgress::new(1000, start);
        let s = step("app");
        let text = |screen: &Screen| String::from_utf8(screen.0.lock().unwrap().clone()).unwrap();
        let draws = |screen: &Screen| text(screen).matches("Building").count();
        progress.on(&Event::UpToDate(&s), ms(499), &mut shell);
        assert_eq!(draws(&screen), 0);
        progress.on(&Event::UpToDate(&s), ms(500), &mut shell);
        assert_eq!(draws(&screen), 1);
        assert!(
            text(&screen).ends_with("\r    Building [>                ] 2/1000"),
            "{:?}",
            text(&screen)
        );
        progress.on(&Event::UpToDate(&s), ms(599), &mut shell);
        assert_eq!(draws(&screen), 1);
        progress.on(&Event::Tick, ms(600), &mut shell);
        assert_eq!(draws(&screen), 2, "the tick draws the step held back");
        progress.on(&Event::Tick, ms(800), &mut shell);
        assert_eq!(draws(&screen), 2, "nothing changed");
        for n in 801..900 {
            progress.on(&Event::UpToDate(&s), ms(n), &mut shell);
        }
        assert_eq!(draws(&screen), 3);
    }
}
