//! Running the programs detection queries (vswhere, compilers), behind a
//! trait so that tests can stand in for them.

use cuno_core::priority::Priority;
use std::ffi::OsStr;
#[cfg(test)]
use std::ffi::OsString;
use std::io::{self, Read};
use std::path::Path;
#[cfg(test)]
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use cuno_core::Env;

/// What a finished program returned.
#[derive(Clone, Debug, Default)]
pub struct Output {
    /// Whether it exited with code 0.
    pub success: bool,
    /// Everything it wrote to stdout, as bytes: console programs on Windows
    /// write in the console code page, not UTF-8.
    pub stdout: Vec<u8>,
    /// Everything it wrote to stderr, as bytes.
    pub stderr: Vec<u8>,
}

/// Runs a program and waits for it.
pub trait Runner {
    /// Runs `program` with `args` and exactly the environment `env` (nothing
    /// inherited from the process running cuno); `Err` when it could not be
    /// started, or did not finish in time (`ErrorKind::TimedOut`).
    fn run(&self, program: &Path, args: &[&OsStr], env: &Env) -> std::io::Result<Output>;

    /// [`Runner::run`] in the working directory `cwd`. A runner that does
    /// not start processes may ignore it.
    fn run_in(
        &self,
        program: &Path,
        args: &[&OsStr],
        env: &Env,
        cwd: &Path,
    ) -> std::io::Result<Output> {
        let _ = cwd;
        self.run(program, args, env)
    }
}

/// How long a tool may run before it is stopped (`docs/en/specs/toolchain.md`,
/// "Detection").
pub const TOOL_TIMEOUT: Duration = Duration::from_secs(30);

/// The real [`Runner`], which starts processes and stops any that runs
/// longer than [`TOOL_TIMEOUT`]. The binary passes it in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SystemRunner {
    /// How long a tool may run; [`TOOL_TIMEOUT`] outside this module's tests.
    limit: Duration,
    /// The priority a tool starts at: normal for a probe, the build's for
    /// clang-tidy in `cuno lint` (`docs/en/specs/build.md`, "Parallelism and
    /// priority").
    priority: Priority,
}

impl SystemRunner {
    /// A runner with the limit the spec gives.
    pub const fn new() -> SystemRunner {
        SystemRunner {
            limit: TOOL_TIMEOUT,
            priority: Priority::Normal,
        }
    }

    /// A runner that stops a tool after `limit` instead: for work rather
    /// than a probe, such as clang-tidy analysing a source
    /// (`docs/en/specs/commands.md`, "`cuno lint`").
    pub const fn with_limit(limit: Duration) -> SystemRunner {
        SystemRunner {
            limit,
            priority: Priority::Normal,
        }
    }

    /// This runner, starting each tool at `priority` instead.
    pub const fn at(self, priority: Priority) -> SystemRunner {
        SystemRunner { priority, ..self }
    }
}

impl Default for SystemRunner {
    fn default() -> SystemRunner {
        SystemRunner::new()
    }
}

impl Runner for SystemRunner {
    /// Runs `program` with stdin closed, stopping it once the limit has
    /// passed.
    fn run(&self, program: &Path, args: &[&OsStr], env: &Env) -> io::Result<Output> {
        self.wait(Command::new(program).args(args), env)
    }

    fn run_in(&self, program: &Path, args: &[&OsStr], env: &Env, cwd: &Path) -> io::Result<Output> {
        self.wait(Command::new(program).args(args).current_dir(cwd), env)
    }
}

impl SystemRunner {
    /// Starts `command` with exactly `env` and stdin closed, and waits for
    /// it, stopping it once the limit has passed.
    fn wait(&self, command: &mut Command, env: &Env) -> io::Result<Output> {
        let limit = self.limit;
        self.priority.apply(command);
        cuno_core::program::EndsWithCuno::prepare(command);
        let mut child = command
            .env_clear()
            .envs(env.vars())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let _tied = cuno_core::program::EndsWithCuno::of(&child);
        let timed_out = || {
            io::Error::new(
                io::ErrorKind::TimedOut,
                format!(
                    "did not finish within {} seconds and was stopped",
                    limit.as_secs_f64()
                ),
            )
        };
        // Each pipe is drained on its own thread, so a child that fills one
        // cannot stall waiting for cuno to read it. The bytes come back over a
        // channel rather than by joining, so that waiting for them is bounded
        // by the same deadline: a process the tool started can keep a pipe open
        // after the tool itself has exited.
        let drain = |pipe: Option<Box<dyn Read + Send>>| {
            let (send, receive) = mpsc::channel();
            std::thread::spawn(move || {
                let mut bytes = Vec::new();
                if let Some(mut pipe) = pipe {
                    let _ = pipe.read_to_end(&mut bytes);
                }
                let _ = send.send(bytes);
            });
            receive
        };
        let stdout = drain(child.stdout.take().map(|p| Box::new(p) as _));
        let stderr = drain(child.stderr.take().map(|p| Box::new(p) as _));
        let deadline = Instant::now() + limit;
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) => {}
                // Not left running when its state cannot be read.
                Err(e) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(e);
                }
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                return Err(timed_out());
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        let collect = |pipe: mpsc::Receiver<Vec<u8>>| {
            pipe.recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .map_err(|_| timed_out())
        };
        Ok(Output {
            success: status.success(),
            stdout: collect(stdout)?,
            stderr: collect(stderr)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(windows)]
    use cuno_core::NameCase;

    /// Mutation: drop `env_clear`, or the `envs` call; this test fails (the
    /// child would see the test process's environment, or not the given one).
    #[cfg(windows)]
    #[test]
    fn the_child_sees_exactly_the_given_environment() {
        let comspec = std::env::var_os("ComSpec").expect("ComSpec is set on Windows");
        let root = std::env::var_os("SystemRoot").expect("SystemRoot is set on Windows");
        let env = Env::from_pairs(
            [
                ("SystemRoot".into(), root),
                ("CUNO_RUN_PROBE".into(), "given".into()),
            ],
            NameCase::Insensitive,
        );
        let out = SystemRunner::new()
            .run(
                comspec.as_ref(),
                &["/d".as_ref(), "/c".as_ref(), "set".as_ref()],
                &env,
            )
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(text.lines().any(|l| l == "CUNO_RUN_PROBE=given"), "{text}");
        assert!(
            !text
                .lines()
                .any(|l| l.to_ascii_uppercase().starts_with("PATH=")),
            "{text}"
        );
    }

    /// The helpers below run as child processes of the tests: the test binary
    /// runs itself with `--ignored --exact <helper>`, and each helper does its
    /// work only when its variable is set, so `cargo test -- --ignored` stays
    /// harmless.
    fn helper(name: &str) -> (PathBuf, Vec<OsString>) {
        let args = ["--ignored", "--exact", name, "--nocapture"]
            .map(OsString::from)
            .to_vec();
        (std::env::current_exe().unwrap(), args)
    }

    fn run_helper(runner: SystemRunner, name: &str, env: &Env) -> io::Result<Output> {
        let (program, args) = helper(name);
        let args: Vec<&OsStr> = args.iter().map(|a| a.as_os_str()).collect();
        runner.run(&program, &args, env)
    }

    fn limited(limit: Duration) -> SystemRunner {
        SystemRunner::with_limit(limit)
    }

    /// A runner `at` a priority starts its tools at it, as clang-tidy in
    /// `cuno lint` is started (`docs/en/specs/build.md`, "Parallelism and
    /// priority"); a runner made without it starts them at normal.
    ///
    /// Mutation: leave the priority off the command in `wait`; this test
    /// fails.
    #[test]
    #[cfg(windows)]
    fn a_runner_starts_its_tools_at_its_priority() {
        cuno_core::priority::raise_to_normal_for_tests();
        let class = |runner: SystemRunner| {
            let out = runner
                .run(
                    Path::new("powershell"),
                    &[
                        "-NoProfile",
                        "-Command",
                        "(Get-Process -Id $PID).PriorityClass",
                    ]
                    .map(OsStr::new),
                    &Env::from_process(),
                )
                .unwrap();
            String::from_utf8_lossy(&out.stdout).trim().to_owned()
        };
        assert_eq!(class(SystemRunner::new().at(Priority::Low)), "BelowNormal");
        assert_eq!(class(SystemRunner::new()), "Normal");
    }

    /// Sleeps, then writes the file `CUNO_SLEEP_MARKER` names.
    #[test]
    #[ignore]
    fn sleeps_then_marks() {
        if let Some(marker) = std::env::var_os("CUNO_SLEEP_MARKER") {
            std::thread::sleep(Duration::from_secs(3));
            std::fs::write(marker, "finished").unwrap();
        }
    }

    /// Writes its process id to `CUNO_PID_FILE`, then sleeps a minute.
    #[test]
    #[ignore]
    fn writes_its_id_and_sleeps() {
        if let Some(file) = std::env::var_os("CUNO_PID_FILE") {
            std::fs::write(file, std::process::id().to_string()).unwrap();
            std::thread::sleep(Duration::from_secs(60));
        }
    }

    /// Runs [`writes_its_id_and_sleeps`] through a [`SystemRunner`], as cuno
    /// runs clang-tidy, so that the test can kill this process mid-run.
    #[test]
    #[ignore]
    fn runs_a_sleeper_through_the_runner() {
        if std::env::var_os("CUNO_RUN_SLEEPER").is_some() {
            let env = Env::from_process();
            let _ = run_helper(
                SystemRunner::new(),
                "run::tests::writes_its_id_and_sleeps",
                &env,
            );
        }
    }

    /// On Windows a tool the runner started ends when the process that
    /// started it is killed (`docs/en/specs/build.md`, "Parallelism and
    /// priority"; #1122).
    ///
    /// Mutation: leave out `EndsWithCuno` in `SystemRunner::wait`; this
    /// test fails.
    #[test]
    #[cfg(windows)]
    fn a_tool_ends_when_its_runner_is_killed() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("tool.pid");
        let (program, args) = helper("run::tests::runs_a_sleeper_through_the_runner");
        let mut middle = Command::new(program)
            .args(args)
            .env("CUNO_RUN_SLEEPER", "1")
            .env("CUNO_PID_FILE", &file)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let started = Instant::now();
        let pid = loop {
            if let Some(pid) = std::fs::read_to_string(&file)
                .ok()
                .and_then(|t| t.trim().parse::<u32>().ok())
            {
                break pid;
            }
            assert!(
                started.elapsed() < Duration::from_secs(60),
                "the tool did not start"
            );
            std::thread::sleep(Duration::from_millis(20));
        };
        let alive = |pid: u32| {
            let list = Command::new("tasklist")
                .args(["/FI", &format!("PID eq {pid}"), "/NH", "/FO", "CSV"])
                .output()
                .unwrap();
            assert!(list.status.success(), "tasklist failed");
            String::from_utf8_lossy(&list.stdout).contains(&format!("\"{pid}\""))
        };
        assert!(
            alive(pid),
            "the tool is not running before its runner is killed"
        );
        middle.kill().unwrap();
        let _ = middle.wait();
        let killed = Instant::now();
        while alive(pid) && killed.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(100));
        }
        let left = alive(pid);
        if left {
            let _ = Command::new("taskkill")
                .args(["/F", "/PID", &pid.to_string()])
                .output();
        }
        assert!(!left, "the tool was left running");
    }

    /// Starts [`sleeps_then_marks`] with this process's stdout, then exits at
    /// once, leaving the pipe open behind it.
    #[test]
    #[ignore]
    fn exits_leaving_a_sleeper() {
        if std::env::var_os("CUNO_LEAVE_SLEEPER").is_some() {
            let (program, args) = helper("run::tests::sleeps_then_marks");
            // Deliberately not waited for: leaving it running is the point.
            #[allow(clippy::zombie_processes)]
            Command::new(program)
                .args(args)
                .stdout(Stdio::inherit())
                .spawn()
                .unwrap();
        }
    }

    /// Writes more than a pipe holds to both streams, then fails.
    #[test]
    #[ignore]
    fn floods_both_streams_then_fails() {
        if std::env::var_os("CUNO_FLOOD").is_some() {
            use std::io::Write;
            let line = "0123456789abcdef".repeat(64);
            for _ in 0..200 {
                println!("out {line}");
                let _ = writeln!(io::stderr(), "err {line}");
            }
            std::process::exit(3);
        }
    }

    /// Reads stdin to its end, then prints that it did.
    #[test]
    #[ignore]
    fn reads_stdin_to_the_end() {
        if std::env::var_os("CUNO_READ_STDIN").is_some() {
            let mut input = Vec::new();
            io::stdin().read_to_end(&mut input).unwrap();
            println!("stdin ended");
        }
    }

    /// Runs [`reads_stdin_to_the_end`] through a runner, as a child whose
    /// own stdin the test keeps open, and reports what came back.
    #[test]
    #[ignore]
    fn runs_a_reader_of_stdin() {
        if std::env::var_os("CUNO_RUN_READER").is_some() {
            let env = Env::from_process()
                .without(&["CUNO_RUN_READER"])
                .with("CUNO_READ_STDIN", "1".into());
            match run_helper(
                limited(Duration::from_secs(5)),
                "run::tests::reads_stdin_to_the_end",
                &env,
            ) {
                Ok(out) => println!(
                    "reader: {}",
                    String::from_utf8_lossy(&out.stdout).contains("stdin ended")
                ),
                Err(e) => println!("reader: {e}"),
            }
        }
    }

    /// Mutation: change the limit the spec gives, or have `SystemRunner`
    /// default to another; this test fails.
    #[test]
    fn the_system_runner_stops_tools_after_thirty_seconds() {
        assert_eq!(TOOL_TIMEOUT, Duration::from_secs(30));
        assert_eq!(SystemRunner::new().limit, TOOL_TIMEOUT);
        assert_eq!(SystemRunner::default(), SystemRunner::new());
    }

    /// Mutation: wait without a deadline, run with another limit than the
    /// runner's, or return at the deadline without stopping the tool; this
    /// test fails (it returns late, or the tool finishes and writes its
    /// marker).
    #[test]
    fn a_tool_past_the_limit_is_stopped() {
        let dir = tempfile::tempdir().unwrap();
        let marker = dir.path().join("marker");
        let env = Env::from_process().with("CUNO_SLEEP_MARKER", marker.clone().into());
        let started = Instant::now();
        let err = run_helper(
            limited(Duration::from_millis(300)),
            "run::tests::sleeps_then_marks",
            &env,
        )
        .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::TimedOut, "{err}");
        assert!(err.to_string().contains("0.3 seconds"), "{err}");
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "{:?}",
            started.elapsed()
        );
        std::thread::sleep(Duration::from_secs(4));
        assert!(!marker.exists(), "the tool kept running after the limit");
    }

    /// Mutation: wait for the output without the deadline (join the readers);
    /// this test fails (it returns only when the left-behind process exits).
    #[test]
    fn output_held_open_after_exit_is_waited_for_only_until_the_limit() {
        let dir = tempfile::tempdir().unwrap();
        let env = Env::from_process()
            .with("CUNO_SLEEP_MARKER", dir.path().join("marker").into())
            .with("CUNO_LEAVE_SLEEPER", "1".into());
        let started = Instant::now();
        let err = run_helper(
            limited(Duration::from_millis(1500)),
            "run::tests::exits_leaving_a_sleeper",
            &env,
        )
        .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::TimedOut, "{err}");
        assert!(
            started.elapsed() < Duration::from_millis(2500),
            "{:?}",
            started.elapsed()
        );
    }

    /// Mutation: report every run as a success, drop or swap stderr, or read
    /// the pipes only after the tool exits (it then blocks on a full pipe
    /// until the limit); this test fails.
    #[test]
    fn a_failing_tool_returns_both_streams_in_full() {
        let env = Env::from_process().with("CUNO_FLOOD", "1".into());
        let out = run_helper(
            limited(Duration::from_secs(20)),
            "run::tests::floods_both_streams_then_fails",
            &env,
        )
        .unwrap();
        assert!(!out.success);
        let count = |bytes: &[u8], prefix: &str| {
            String::from_utf8_lossy(bytes)
                .lines()
                .filter(|l| l.starts_with(prefix))
                .count()
        };
        assert_eq!(count(&out.stdout, "out "), 200);
        assert_eq!(count(&out.stderr, "err "), 200);
        assert_eq!(count(&out.stdout, "err "), 0);
    }

    /// Mutation: let the tool inherit cuno's stdin instead of closing it;
    /// this test fails (a tool reading its input then waits until the
    /// limit, here on a pipe the test keeps open).
    #[test]
    fn a_tool_sees_its_stdin_closed() {
        let (program, args) = helper("run::tests::runs_a_reader_of_stdin");
        let mut middle = Command::new(program)
            .args(args)
            .env("CUNO_RUN_READER", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let _open = middle.stdin.take();
        let mut text = String::new();
        middle
            .stdout
            .take()
            .unwrap()
            .read_to_string(&mut text)
            .unwrap();
        middle.wait().unwrap();
        assert!(text.contains("reader: true"), "{text}");
    }
}
