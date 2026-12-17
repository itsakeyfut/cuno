//! Running benchmark executables and reporting their timings: each
//! benchmark runs in its own process, one at a time, in name order; its
//! samples are read from its result file and summarized as a median and a
//! spread (`docs/en/specs/testing.md`, "Benchmarks").

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use cuno_core::{Env, NameCase, Shell, Style};

use crate::{
    Launcher, ProcessOutput, TIMEOUT_HELP, ended_with, own_directory, raw_lines, read_text, seconds,
};

/// The variable naming the file a benchmark executable writes its records
/// to (the contract in `cuno/bench_main.c`).
const RESULT_VAR: &str = "CUNO_BENCH_RESULT";

/// A benchmark executable to run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BenchExecutable {
    /// Where it is.
    pub path: PathBuf,
    /// The file of `benches/` it is made from.
    pub file: PathBuf,
}

/// What one `cuno bench` run of a package's benchmark executables is given.
pub struct BenchRun<'a> {
    /// The executables, in the order to run them.
    pub executables: &'a [BenchExecutable],
    /// Run only the benchmarks whose names contain this.
    pub filter: Option<&'a str>,
    /// How long one benchmark may run before it is stopped and fails, `None`
    /// for no limit.
    pub timeout: Option<Duration>,
    /// The project's root, where the benchmarks run.
    pub root: &'a Path,
    /// The current directory, which executables' paths are shown relative
    /// to.
    pub cwd: &'a Path,
    /// The environment the benchmarks get, as cuno was given it.
    pub env: &'a Env,
    /// A directory of cuno's in which the run makes a directory of its own
    /// for the result files, removed when it ends.
    pub scratch: &'a Path,
    /// The command the run's own directory in `scratch` is named after.
    pub scratch_command: &'a str,
    /// What starts the executables.
    pub launcher: &'a dyn Launcher,
    /// How the host compares names, for paths shown relative to the root.
    pub case: NameCase,
}

/// How a run went.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BenchSummary {
    /// Benchmarks that measured.
    pub measured: usize,
    /// Benchmarks that did not: a crash, a time limit, no usable samples.
    pub failed: usize,
    /// Executables whose benchmarks could not be listed.
    pub unlisted: usize,
}

impl BenchSummary {
    /// Whether every benchmark measured and every executable listed
    /// (`commands.md`, "`cuno bench [filter]`").
    pub fn succeeded(&self) -> bool {
        self.failed == 0 && self.unlisted == 0
    }
}

/// One sample: the loop's body ran `iterations` times in `nanoseconds`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    /// How many times the body ran.
    pub iterations: u64,
    /// How long that took.
    pub nanoseconds: f64,
}

/// The median time of one iteration over `samples`, and half their
/// interquartile range as the spread (`testing.md`, "Benchmarks"); `None`
/// for no samples.
pub fn statistics(samples: &[Sample]) -> Option<(f64, f64)> {
    let mut each: Vec<f64> = (samples.iter())
        .filter(|s| s.iterations > 0)
        .map(|s| s.nanoseconds / s.iterations as f64)
        .collect();
    if each.is_empty() {
        return None;
    }
    each.sort_by(f64::total_cmp);
    let at = |fraction: f64| {
        // Linear between the two nearest, as a quantile is usually taken.
        let position = fraction * (each.len() - 1) as f64;
        let (low, high) = (position.floor() as usize, position.ceil() as usize);
        each[low] + (each[high] - each[low]) * (position - low as f64)
    };
    Some((at(0.5), (at(0.75) - at(0.25)) / 2.0))
}

/// `nanoseconds` rounded to a whole number, with `,` every three digits.
pub fn grouped(nanoseconds: f64) -> String {
    let digits = format!("{}", nanoseconds.round().max(0.0) as u64);
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// What one benchmark's records report.
#[derive(Debug, PartialEq)]
enum Outcome {
    /// It measured.
    Measured(Vec<Sample>),
    /// It could not, and why.
    Failed(String),
}

/// The outcome a benchmark's result file `text` holds, `None` for no file:
/// measured only when it ends with `done` and holds samples.
fn outcome(text: Option<&str>) -> Outcome {
    let Some(text) = text else {
        return Outcome::Failed("the benchmark ended without writing a result".to_owned());
    };
    let mut samples = Vec::new();
    let mut done = false;
    for line in text.lines() {
        let fields = crate::record::fields(line);
        match fields.first().map(String::as_str) {
            Some("sample") => {
                let number = |i: usize| fields.get(i).and_then(|f| f.parse::<f64>().ok());
                if let (Some(iterations), Some(nanoseconds)) = (number(1), number(2)) {
                    samples.push(Sample {
                        iterations: iterations as u64,
                        nanoseconds,
                    });
                }
            }
            Some("error") => {
                return Outcome::Failed(fields.get(1).cloned().unwrap_or_default());
            }
            Some("done") => done = true,
            _ => {}
        }
    }
    if done && !samples.is_empty() {
        Outcome::Measured(samples)
    } else {
        Outcome::Failed("the benchmark ended without writing a result".to_owned())
    }
}

/// Lists and runs every executable's benchmarks, printing as it goes.
pub fn run(r: &BenchRun<'_>, shell: &mut Shell) -> BenchSummary {
    let mut summary = BenchSummary::default();
    if r.executables.is_empty() {
        return summary;
    }
    let results = match own_directory(r.scratch, r.scratch_command) {
        Ok(results) => results,
        Err(e) => {
            shell.error(format!(
                "cannot make a directory for the benchmark results in {}: {e}",
                r.scratch.display()
            ));
            summary.unlisted = r.executables.len();
            return summary;
        }
    };
    for (index, exe) in r.executables.iter().enumerate() {
        let shown = cuno_core::program::shown(&exe.path, r.cwd)
            .display()
            .to_string();
        shell.status("Running", format!("`{shown}`"));
        let names = match list(r, results.path(), index, exe, &shown) {
            Ok(names) => names,
            Err((message, output, help)) => {
                summary.unlisted += 1;
                if let Some(output) = output {
                    raw_lines(shell, &output.stdout);
                    raw_lines(shell, &output.stderr);
                }
                shell.error(message);
                if let Some(help) = help {
                    shell.help(help);
                }
                continue;
            }
        };
        run_executable(
            r,
            results.path(),
            index,
            &exe.path,
            &shown,
            &names,
            shell,
            &mut summary,
        );
    }
    drop(results);
    summary
}

/// A listing that failed: the message, the process's output, and help.
type ListFailure = (String, Option<ProcessOutput>, Option<&'static str>);

/// The names of `bench`'s benchmarks the filter keeps, in name order. A
/// file that registers none, and two benchmarks of one name, are failures
/// of the listing, as for tests: the first would report success for
/// nothing measured, and `--exact` would run only one of the two
/// (`testing.md`, "Benchmarks").
fn list(
    r: &BenchRun<'_>,
    results: &Path,
    index: usize,
    bench: &BenchExecutable,
    shown: &str,
) -> Result<Vec<String>, ListFailure> {
    let exe = bench.path.as_path();
    let file = results.join(format!("list-{index}.txt"));
    let env = r.env.with(RESULT_VAR, file.clone().into_os_string());
    let args: Vec<OsString> = vec!["--list".into()];
    let output = (r.launcher)
        .launch(exe, &args, &env, r.root, r.timeout)
        .map_err(|e| (format!("cannot run {shown}: {e}"), None, None))?;
    if output.timed_out {
        return Err((
            format!(
                "{shown} did not list its benchmarks within {} and was stopped",
                seconds(r.timeout)
            ),
            Some(output),
            Some(TIMEOUT_HELP),
        ));
    }
    if output.code != Some(0) {
        return Err((
            format!("{shown} {} listing its benchmarks", ended_with(&output)),
            Some(output),
            None,
        ));
    }
    let text = read_text(&file).map_err(|e| {
        (
            format!("{shown} wrote no list of its benchmarks that cuno can read: {e}"),
            Some(output.clone()),
            None,
        )
    })?;
    // Each registration: its name and where it is, as shown.
    let registered: Vec<(String, String)> = text
        .lines()
        .map(crate::record::fields)
        .filter(|f| f.first().map(String::as_str) == Some("bench"))
        .filter_map(|f| {
            let place = format!(
                "{}:{}",
                crate::select::shown(f.get(2)?, r.root, r.case),
                f.get(3)?
            );
            Some((f.get(1)?.clone(), place))
        })
        .collect();
    if registered.is_empty() {
        let file = crate::select::shown(&bench.file.to_string_lossy(), r.root, r.case);
        return Err((
            format!("`{file}` registers no benchmark"),
            None,
            Some("write its benchmarks with cuno_bench from cuno/bench.h"),
        ));
    }
    for (i, (name, place)) in registered.iter().enumerate() {
        if let Some((_, first)) = registered[..i].iter().find(|(n, _)| n == name) {
            return Err((
                format!("two benchmarks are named `{name}`: {first} and {place}"),
                None,
                Some("rename one of them"),
            ));
        }
    }
    let mut names: Vec<String> = (registered.into_iter())
        .map(|(name, _)| name)
        .filter(|name| r.filter.is_none_or(|filter| name.contains(filter)))
        .collect();
    names.sort();
    Ok(names)
}

/// Runs `names` of `exe` one at a time and prints their lines, failures and
/// result.
// Each argument is a separate input; bundling them in a struct would only
// rename them.
#[allow(clippy::too_many_arguments)]
fn run_executable(
    r: &BenchRun<'_>,
    results: &Path,
    index: usize,
    exe: &Path,
    shown: &str,
    names: &[String],
    shell: &mut Shell,
    summary: &mut BenchSummary,
) {
    let started = Instant::now();
    shell.raw(
        format!(
            "running {} benchmark{}\n",
            names.len(),
            if names.len() == 1 { "" } else { "s" }
        )
        .as_bytes(),
    );
    let mut failures: Vec<(String, String, ProcessOutput)> = Vec::new();
    let (mut measured, mut failed) = (0, 0);
    for (position, name) in names.iter().enumerate() {
        let file = results.join(format!("result-{index}-{position}.txt"));
        let env = r.env.with(RESULT_VAR, file.clone().into_os_string());
        let args: Vec<OsString> = vec!["--exact".into(), name.into()];
        let launched = r.launcher.launch(exe, &args, &env, r.root, r.timeout);
        let (reason, output) = match launched {
            Err(e) => (Some(format!("cannot run {shown}: {e}")), None),
            Ok(output) if output.timed_out => (
                Some(format!(
                    "the benchmark did not finish within {} and was stopped\nhelp: {TIMEOUT_HELP}",
                    seconds(r.timeout)
                )),
                Some(output),
            ),
            Ok(output) => {
                let text = read_text(&file).ok();
                match outcome(text.as_deref()) {
                    Outcome::Measured(samples) if output.code == Some(0) => {
                        let (median, spread) =
                            statistics(&samples).expect("a measured benchmark has samples");
                        shell.raw(
                            format!(
                                "bench {name} ... {} ns/iter (+/- {})\n",
                                grouped(median),
                                grouped(spread)
                            )
                            .as_bytes(),
                        );
                        measured += 1;
                        continue;
                    }
                    Outcome::Measured(_) => (
                        Some(format!("the benchmark {}", ended_with(&output))),
                        Some(output),
                    ),
                    Outcome::Failed(why) if output.code == Some(0) || output.code == Some(1) => {
                        (Some(why), Some(output))
                    }
                    Outcome::Failed(why) => (
                        Some(format!("{why} ({})", ended_with(&output))),
                        Some(output),
                    ),
                }
            }
        };
        failed += 1;
        shell.raw(format!("bench {name} ... {}\n", shell.styled(Style::Bad, "FAILED")).as_bytes());
        failures.push((
            name.clone(),
            reason.unwrap_or_default(),
            output.unwrap_or_default(),
        ));
    }
    if !failures.is_empty() {
        shell.raw(b"\nfailures:\n");
        for (name, reason, output) in &failures {
            shell.raw(format!("---- {name} ----\n").as_bytes());
            for line in reason.lines() {
                shell.text(line);
                shell.raw(b"\n");
            }
            raw_lines(shell, &output.stdout);
            raw_lines(shell, &output.stderr);
        }
    }
    let verdict = if failed == 0 {
        shell.styled(Style::Good, "ok")
    } else {
        shell.styled(Style::Bad, "FAILED")
    };
    shell.raw(
        format!(
            "\nbench result: {verdict}. {measured} measured; {failed} failed; finished in {:.2}s\n",
            started.elapsed().as_secs_f64()
        )
        .as_bytes(),
    );
    summary.measured += measured;
    summary.failed += failed;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn samples(each: &[f64]) -> Vec<Sample> {
        each.iter()
            .map(|&ns| Sample {
                iterations: 10,
                nanoseconds: ns * 10.0,
            })
            .collect()
    }

    /// The median of the per-iteration times, and half their interquartile
    /// range, taken between the nearest values; none for no samples.
    ///
    /// Mutation: take the mean; take the whole range; forget to divide by
    /// the iterations; this test fails.
    #[test]
    fn a_benchmark_is_its_median_and_half_its_quartiles() {
        // 1..=9 with one far value: the median and the quartiles ignore it.
        let (median, spread) =
            statistics(&samples(&[9.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 1000.0])).unwrap();
        assert_eq!(median, 5.0);
        assert_eq!(spread, (7.0 - 3.0) / 2.0);
        let (median, _) = statistics(&samples(&[1.0, 2.0, 3.0, 4.0])).unwrap();
        assert_eq!(median, 2.5);
        assert_eq!(statistics(&[]), None);
    }

    /// Times are whole nanoseconds with `,` every three digits.
    ///
    /// Mutation: drop the separator, or group from the left; this test
    /// fails.
    #[test]
    fn times_are_grouped_by_thousands() {
        assert_eq!(grouped(0.4), "0");
        assert_eq!(grouped(999.5), "1,000");
        assert_eq!(grouped(1234.0), "1,234");
        assert_eq!(grouped(98765.0), "98,765");
        assert_eq!(grouped(1234567.0), "1,234,567");
    }

    /// A result counts as measured only when it ends with `done` and holds
    /// samples. An `error` record gives the reason. No file, or no `done`,
    /// means the benchmark did not finish.
    ///
    /// Mutation: take samples without `done`; ignore `error`; this test
    /// fails.
    #[test]
    fn a_result_file_reads_as_its_outcome() {
        assert_eq!(
            outcome(Some("sample\t4\t400\nsample\t4\t800\ndone\n")),
            Outcome::Measured(vec![
                Sample {
                    iterations: 4,
                    nanoseconds: 400.0
                },
                Sample {
                    iterations: 4,
                    nanoseconds: 800.0
                },
            ])
        );
        assert_eq!(
            outcome(Some("error\tthe benchmark has no cuno_bench_loop\n")),
            Outcome::Failed("the benchmark has no cuno_bench_loop".to_owned())
        );
        let unfinished = Outcome::Failed("the benchmark ended without writing a result".to_owned());
        assert_eq!(outcome(Some("sample\t4\t400\n")), unfinished);
        assert_eq!(outcome(None), unfinished);
    }
}
