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
/// sooner draws nothing.
const FIRST_DRAW: Duration = Duration::from_millis(500);

/// The least time between two draws. A no-op build finds thousands of
/// steps up to date in a moment, and a terminal write for each would slow
/// it down.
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
        }
    }

    /// Takes in `event`, seen at `now`, and draws the line if it is due.
    pub(crate) fn on(&mut self, event: &Event<'_>, now: Instant, shell: &mut Shell) {
        recipe_stage(&mut self.line, event);
        match event {
            Event::Started(step) => {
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
            Event::Replayed(..) | Event::Line(..) | Event::DatedAhead(_) => {}
        }
        self.line.steps(self.done, self.total);
        let due = now.duration_since(self.started) >= FIRST_DRAW
            && self
                .drawn
                .is_none_or(|drawn| now.duration_since(drawn) >= REDRAW);
        if due {
            shell.progress(self.line.line(shell.width()));
            self.drawn = Some(now);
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

    /// Steps found up to date and steps finished both count as done; a
    /// package is listed while a step of it runs, in the order packages
    /// started, and leaves the list when its last running step ends.
    ///
    /// Mutations:
    /// - count only `Finished`
    /// - drop a package on its first finished step
    /// - list packages in another order
    ///
    /// Each makes this test fail.
    #[test]
    fn steps_done_and_packages_running_are_counted() {
        let env = Env::from_pairs(std::iter::empty(), cuno_core::NameCase::Sensitive);
        let mut shell = Shell::new(Box::new(std::io::sink()), None, &env, false);
        let at = Instant::now();
        let mut progress = BuildProgress::new(4, at);
        let (a1, a2, b) = (step("app"), step("app"), step("sdl3"));
        progress.on(&Event::UpToDate(&a1), at, &mut shell);
        progress.on(&Event::Started(&a2), at, &mut shell);
        progress.on(&Event::Started(&b), at, &mut shell);
        progress.on(&Event::Started(&a1), at, &mut shell);
        let line = progress.current(200).unwrap();
        assert!(line.contains("] 1/4: "), "{line}");
        assert_eq!(names(&line), "app, sdl3");
        progress.on(&Event::Finished(&a2, &ok()), at, &mut shell);
        assert_eq!(names(&progress.current(200).unwrap()), "app, sdl3");
        progress.on(&Event::Finished(&a1, &ok()), at, &mut shell);
        let line = progress.current(200).unwrap();
        assert!(line.contains("] 3/4: sdl3"), "{line}");
    }

    /// Nothing is drawn in the build's first half second; after it, at most
    /// once every tenth of a second, however many events arrive.
    ///
    /// Mutations: draw from the start; draw on every event; each makes
    /// this test fail.
    #[test]
    fn the_line_is_drawn_late_and_seldom() {
        let screen = Screen::default();
        let mut shell = terminal(&screen);
        let start = Instant::now();
        let mut progress = BuildProgress::new(1000, start);
        let s = step("app");
        let draws = |screen: &Screen| {
            let text = String::from_utf8(screen.0.lock().unwrap().clone()).unwrap();
            text.matches("Building").count()
        };
        for ms in 0..400 {
            progress.on(
                &Event::UpToDate(&s),
                start + Duration::from_millis(ms),
                &mut shell,
            );
        }
        assert_eq!(draws(&screen), 0);
        for ms in 500..800 {
            progress.on(
                &Event::UpToDate(&s),
                start + Duration::from_millis(ms),
                &mut shell,
            );
        }
        assert_eq!(draws(&screen), 3);
    }
}
