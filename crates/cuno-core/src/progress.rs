//! What is in progress while cuno fetches and builds recipes, as the one
//! line [`crate::Shell::progress`] draws (`docs/en/specs/dependencies.md`,
//! "Fetching and the cache").

/// The recipes being built and the downloads running, each by name, in the
/// order they started.
#[derive(Debug, Default)]
pub struct Progress {
    building: Vec<(String, String)>,
    fetching: Vec<(String, String)>,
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

    /// The line: `Building a [x], b [y]` and `Fetching c 4.2 MiB`, joined
    /// with `; ` when both run, the first verb right-aligned in 12 columns
    /// as a status line's; `None` when nothing is in progress.
    pub fn line(&self) -> Option<String> {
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
        assert_eq!(progress.line(), None);
        progress.building("sdl3", "configure");
        progress.building("glfw", "configure");
        progress.building("sdl3", "build 120/340");
        assert_eq!(
            progress.line().as_deref(),
            Some("    Building sdl3 [build 120/340], glfw [configure]")
        );
        progress.fetching("box2d", 4_404_019);
        assert_eq!(
            progress.line().as_deref(),
            Some("    Building sdl3 [build 120/340], glfw [configure]; Fetching box2d 4.2 MiB")
        );
        progress.done("sdl3");
        progress.done("glfw");
        assert_eq!(
            progress.line().as_deref(),
            Some("    Fetching box2d 4.2 MiB")
        );
        progress.done("box2d");
        assert_eq!(progress.line(), None);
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
