//! The priority a build step runs at (`docs/en/specs/build.md`,
//! "Parallelism and priority"): below normal by default, so a build that
//! uses every core still leaves the application the user is working in to
//! run first.

use std::process::Command;

/// The priority a build step is started at. There is no value above
/// normal: raised, a build would stall the user's own applications, and
/// Linux and macOS allow it only to an administrator.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Priority {
    /// Below normal: Windows' `BELOW_NORMAL_PRIORITY_CLASS`, nice 10
    /// elsewhere.
    #[default]
    Low,
    /// The priority cuno itself runs at.
    Normal,
}

/// The nice value `Priority::Low` gives a step on Linux and macOS.
#[cfg(unix)]
const LOW_NICE: i32 = 10;

impl Priority {
    /// The value as `[build] priority` and `--priority` spell it, or
    /// `None` for any other text.
    pub fn parse(text: &str) -> Option<Priority> {
        match text {
            "low" => Some(Priority::Low),
            "normal" => Some(Priority::Normal),
            _ => None,
        }
    }

    /// Sets this priority on `command`, for the process it starts.
    pub fn apply(self, command: &mut Command) {
        match self {
            Priority::Normal => {}
            Priority::Low => lower(command),
        }
    }
}

#[cfg(windows)]
fn lower(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    command.creation_flags(windows_sys::Win32::System::Threading::BELOW_NORMAL_PRIORITY_CLASS);
}

#[cfg(unix)]
#[allow(unsafe_code)]
fn lower(command: &mut Command) {
    use std::os::unix::process::CommandExt;
    // SAFETY: the closure runs in the child between fork and exec, where
    // only async-signal-safe calls are allowed; it makes two system calls,
    // `getpriority` and `setpriority`, and allocates nothing.
    unsafe {
        command.pre_exec(|| {
            // A process already niced further keeps its value: lowering a
            // nice value needs an administrator, and would fail the start.
            let now = rustix::process::getpriority_process(None)?;
            if now < LOW_NICE {
                rustix::process::setpriority_process(None, LOW_NICE)?;
            }
            Ok(())
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The two values are read as written, and nothing else is a value.
    ///
    /// Mutation: read `high` as a value, or swap the two; this test fails.
    #[test]
    fn the_two_values_are_read_as_written() {
        assert_eq!(Priority::parse("low"), Some(Priority::Low));
        assert_eq!(Priority::parse("normal"), Some(Priority::Normal));
        assert_eq!(Priority::parse("high"), None);
        assert_eq!(Priority::parse("Low"), None);
        assert_eq!(Priority::default(), Priority::Low);
    }

    /// The priority class a child started with `priority` runs at.
    #[cfg(windows)]
    #[allow(unsafe_code)]
    fn child_class(priority: Priority) -> u32 {
        use std::os::windows::io::AsRawHandle;
        let mut command = Command::new("ping");
        command
            .args(["-n", "3", "127.0.0.1"])
            .stdout(std::process::Stdio::null());
        priority.apply(&mut command);
        let mut child = command.spawn().unwrap();
        // SAFETY: the child's own handle, open until `wait` below.
        let class = unsafe {
            windows_sys::Win32::System::Threading::GetPriorityClass(child.as_raw_handle())
        };
        let _ = child.kill();
        let _ = child.wait();
        class
    }

    /// `Low` starts the child below normal and `Normal` leaves it at
    /// normal.
    ///
    /// Mutation: apply nothing for `Low`, or lower `Normal` too; this test
    /// fails.
    #[cfg(windows)]
    #[test]
    fn a_child_runs_at_the_priority_given() {
        use windows_sys::Win32::System::Threading::{
            BELOW_NORMAL_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS,
        };
        assert_eq!(child_class(Priority::Low), BELOW_NORMAL_PRIORITY_CLASS);
        assert_eq!(child_class(Priority::Normal), NORMAL_PRIORITY_CLASS);
    }

    /// `Low` starts the child at nice 10, or at cuno's own where that is
    /// already further, and `Normal` leaves it as cuno's.
    ///
    /// Mutation: apply nothing for `Low`, or lower `Normal` too; this test
    /// fails.
    #[cfg(unix)]
    #[test]
    fn a_child_runs_at_the_priority_given() {
        let nice = |priority: Priority| -> i32 {
            let mut command = Command::new("sh");
            command.args(["-c", "nice"]);
            priority.apply(&mut command);
            let out = command.output().unwrap();
            String::from_utf8(out.stdout)
                .unwrap()
                .trim()
                .parse()
                .unwrap()
        };
        let own = nice(Priority::Normal);
        assert_eq!(nice(Priority::Low), own.max(LOW_NICE));
    }
}
