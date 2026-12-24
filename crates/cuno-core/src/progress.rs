//! What is in progress while cuno builds, fetches and builds recipes, as
//! the one line [`crate::Shell::progress`] draws
//! (`docs/en/specs/commands.md`, "Format"; `docs/en/specs/dependencies.md`,
//! "Fetching and the cache").

/// The widest the line may be up to the end of its count, as Cargo's is,
/// so that the names after it have room.
const BAR_AND_COUNT: usize = 50;

/// The columns `    Building ` takes, the verb right-aligned in 12.
const VERB: usize = 13;

/// The recipes being built and the downloads running, each by name, in the
/// order they started; during a build, also the build's step count and the
/// packages with a step running, in the order they started.
#[derive(Debug, Default)]
pub struct Progress {
    building: Vec<(String, String)>,
    fetching: Vec<(String, String)>,
    steps: Option<(usize, usize)>,
    running: Vec<String>,
}

impl Progress {
    /// `name` is being built, at `stage` (`configure`, `build 120/340`,
    /// `install`).
    pub fn building(&mut self, name: &str, stage: impl Into<String>) {
        set(&mut self.building, name, stage.into());
    }

    /// `name` is being downloaded, `bytes` of it so far.
    pub fn fetching(&mut self, name: &str, bytes: u64) {
        set(&mut self.fetching, name, amount(bytes));
    }

    /// `name` is no longer in progress.
    pub fn done(&mut self, name: &str) {
        self.building.retain(|(n, _)| n != name);
        self.fetching.retain(|(n, _)| n != name);
    }

    /// A build is running, `done` of its `total` steps finished.
    pub fn steps(&mut self, done: usize, total: usize) {
        self.steps = Some((done, total));
    }

    /// A step of `package` is running; it is listed after those that
    /// started before it.
    pub fn package_started(&mut self, package: &str) {
        if !self.running.iter().any(|p| p == package) {
            self.running.push(package.to_owned());
        }
    }

    /// No step of `package` is running any more.
    pub fn package_idle(&mut self, package: &str) {
        self.running.retain(|p| p != package);
    }

    /// The line, fitted to a terminal `width` columns wide.
    ///
    /// During a build: `Building [====>    ] 12/40: app, sdl3 [build
    /// 120/340]`, the packages running after the count and a recipe's stage
    /// after its name, then `; Fetching ...`; cut with `...` where it does
    /// not fit. Otherwise `Building a [x], b [y]` and `Fetching c 4.2 MiB`,
    /// joined with `; `; `None` when nothing is in progress.
    pub fn line(&self, width: usize) -> Option<String> {
        if let Some((done, total)) = self.steps {
            return Some(self.build_line(done, total, width));
        }
        let building = (!self.building.is_empty()).then(|| {
            let items: Vec<String> = (self.building.iter())
                .map(|(name, stage)| format!("{name} [{stage}]"))
                .collect();
            ("Building", items.join(", "))
        });
        let fetching = (!self.fetching.is_empty()).then(|| {
            let items: Vec<String> = (self.fetching.iter())
                .map(|(name, amount)| format!("{name} {amount}"))
                .collect();
            ("Fetching", items.join(", "))
        });
        let mut parts = building.into_iter().chain(fetching);
        let (verb, items) = parts.next()?;
        let mut line = format!("{verb:>12} {items}");
        for (verb, items) in parts {
            line.push_str(&format!("; {verb} {items}"));
        }
        Some(line)
    }
}

impl Progress {
    /// The line during a build.
    fn build_line(&self, done: usize, total: usize, width: usize) -> String {
        // One column spare, as `Shell::progress` keeps one.
        let fits = width.saturating_sub(1);
        let count = format!(" {done}/{total}");
        let bar_width = BAR_AND_COUNT
            .min(fits)
            .saturating_sub(VERB + 2 + count.len());
        let mut line = format!(
            "{:>12} [{}]{count}",
            "Building",
            bar(done, total, bar_width)
        );
        let stage = |name: &str| {
            (self.building.iter())
                .find(|(n, _)| n == name)
                .map(|(_, stage)| format!("{name} [{stage}]"))
        };
        // Only what runs: a recipe between its configure and its build is
        // not listed, though its stage is kept for when its build starts.
        let names: Vec<String> = (self.running.iter())
            .map(|p| stage(p).unwrap_or_else(|| p.clone()))
            .collect();
        if !names.is_empty() {
            line.push_str(": ");
            line.push_str(&names.join(", "));
        }
        cut(line, fits)
    }
}

/// A bar `width` columns wide: `=` for the share of `done` in `total`,
/// rounded down, headed by `>`, or all `=` once everything is done.
fn bar(done: usize, total: usize, width: usize) -> String {
    if width == 0 {
        return String::new();
    }
    if total == 0 || done >= total {
        return "=".repeat(width);
    }
    let filled = (width * done / total).min(width - 1);
    format!("{}>{}", "=".repeat(filled), " ".repeat(width - filled - 1))
}

/// `line` cut to `fits` characters, ending with `...` where it was cut.
/// Characters are columns for the ASCII the line is written in.
fn cut(line: String, fits: usize) -> String {
    if line.chars().count() <= fits {
        return line;
    }
    let mut cut: String = line.chars().take(fits.saturating_sub(3)).collect();
    cut.push_str("...");
    cut
}

/// Sets `name`'s entry in `list` to `value`, adding it at the end if new.
fn set(list: &mut Vec<(String, String)>, name: &str, value: String) {
    match list.iter_mut().find(|(n, _)| n == name) {
        Some(entry) => entry.1 = value,
        None => list.push((name.to_owned(), value)),
    }
}

/// `bytes` as shown: whole KiB below a MiB, then MiB with one decimal.
pub fn amount(bytes: u64) -> String {
    const KIB: u64 = 1024;
    const MIB: u64 = 1024 * 1024;
    if bytes < MIB {
        format!("{} KiB", bytes / KIB)
    } else {
        // Exact enough for a size shown to a tenth.
        #[allow(clippy::cast_precision_loss)]
        let mib = bytes as f64 / MIB as f64;
        format!("{mib:.1} MiB")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Everything in progress is listed, builds then downloads, each in the
    /// order it started. A finished entry is removed, and when nothing is
    /// left there is no line.
    ///
    /// Mutations:
    /// - list only the last entry
    /// - drop the `; ` join
    /// - keep a finished entry
    /// - return a line when nothing is in progress
    ///
    /// Each makes this test fail.
    #[test]
    fn the_line_lists_everything_in_progress() {
        let mut progress = Progress::default();
        assert_eq!(progress.line(200), None);
        progress.building("sdl3", "configure");
        progress.building("glfw", "configure");
        progress.building("sdl3", "build 120/340");
        assert_eq!(
            progress.line(200).as_deref(),
            Some("    Building sdl3 [build 120/340], glfw [configure]")
        );
        progress.fetching("box2d", 4_404_019);
        assert_eq!(
            progress.line(200).as_deref(),
            Some("    Building sdl3 [build 120/340], glfw [configure]; Fetching box2d 4.2 MiB")
        );
        progress.done("sdl3");
        progress.done("glfw");
        assert_eq!(
            progress.line(200).as_deref(),
            Some("    Fetching box2d 4.2 MiB")
        );
        progress.done("box2d");
        assert_eq!(progress.line(200), None);
    }

    /// During a build the line is the bar and the step count, up to 50
    /// columns, then the packages running in the order they started, a
    /// recipe's stage after its name. A recipe between its configure and
    /// its build is not running and is not listed.
    ///
    /// Mutations:
    /// - leave the count out
    /// - let the line run past 50 columns before the names
    /// - put a recipe's stage before its name
    /// - list the packages in another order
    /// - list a recipe whose step is not running
    ///
    /// Each makes this test fail.
    #[test]
    fn a_build_line_counts_steps_and_names_what_runs() {
        let mut progress = Progress::default();
        progress.steps(1234, 5004);
        assert_eq!(
            progress.line(80).as_deref(),
            Some("    Building [======>                  ] 1234/5004")
        );
        progress.package_started("app");
        progress.package_started("sdl3");
        progress.building("sdl3", "build 120/340");
        assert_eq!(
            progress.line(80).as_deref(),
            Some("    Building [======>                  ] 1234/5004: app, sdl3 [build 120/340]")
        );
        progress.package_idle("app");
        progress.building("box2d", "configure");
        assert!(
            progress
                .line(200)
                .unwrap()
                .ends_with("] 1234/5004: sdl3 [build 120/340]"),
            "box2d is not running"
        );
    }

    /// The bar fills in proportion, rounded down, with `>` at its head, and
    /// is all `=` once everything is done; an empty build reads as done,
    /// and a bar with no room is empty.
    ///
    /// Mutations:
    /// - round up, or to the nearest
    /// - head it with `>` when done
    /// - drop the guard for no room (it underflows)
    ///
    /// Each makes this test fail.
    #[test]
    fn the_bar_fills_in_proportion() {
        assert_eq!(bar(0, 10, 10), ">         ");
        assert_eq!(bar(1, 4, 10), "==>       ");
        assert_eq!(bar(5, 10, 10), "=====>    ");
        assert_eq!(bar(9, 10, 10), "=========>");
        assert_eq!(bar(10, 10, 10), "==========");
        assert_eq!(bar(0, 0, 4), "====");
        assert_eq!(bar(1, 2, 0), "");
    }

    /// On a terminal narrower than 50 columns the bar shrinks so the line
    /// fits, one column spare; names that do not fit are cut with `...`,
    /// and a line that fits exactly is not cut.
    ///
    /// Mutations:
    /// - size the bar without the terminal's width
    /// - cut without `...`
    /// - cut a line that fits exactly
    ///
    /// Each makes this test fail.
    #[test]
    fn a_build_line_fits_the_terminal() {
        let mut progress = Progress::default();
        progress.steps(1, 2);
        assert_eq!(
            progress.line(40).as_deref(),
            Some("    Building [==========>         ] 1/2")
        );
        progress.package_started("a-long-package-name");
        progress.package_started("another-long-package-name");
        let line = progress.line(60).unwrap();
        assert_eq!(line.chars().count(), 59, "{line}");
        assert!(line.ends_with("..."), "{line}");
        let exact = progress.line(200).unwrap();
        let fits = exact.chars().count() + 1;
        assert_eq!(progress.line(fits).unwrap(), exact);
    }

    /// A size is whole KiB below a MiB, then MiB to a tenth.
    ///
    /// Mutation: drop the unit, or show MiB below a MiB; this test fails.
    #[test]
    fn an_amount_is_kib_then_mib() {
        assert_eq!(amount(0), "0 KiB");
        assert_eq!(amount(512 * 1024), "512 KiB");
        assert_eq!(amount(1024 * 1024), "1.0 MiB");
        assert_eq!(amount(4_404_019), "4.2 MiB");
    }
}
