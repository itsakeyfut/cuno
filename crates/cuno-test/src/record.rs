//! Reading the result file a test executable writes: the `test` records of
//! `--list`, and what one `--exact` run reported. The format is documented
//! at the top of `crates/cuno-build/headers/cuno/test_main.c`, which writes it; see
//! `docs/en/specs/testing.md`, "Contract between cuno and test
//! executables".

use std::fmt;

/// One registration `--list` reported.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Registration {
    /// The test's name.
    pub name: String,
    /// The file it was registered from, as the compiler spelled it.
    pub file: String,
    /// Its line.
    pub line: u32,
    /// Whether it came through the macro API (`cuno/test.h`).
    pub macro_api: bool,
    /// The translation unit it was registered from, numbered from 1; 0 for
    /// the macro API, which does not say.
    pub unit: u32,
    /// For a test expected to crash (`cuno_test_crashes`), the text its
    /// standard error must hold; `None` for one that should end normally.
    pub crash: Option<String>,
}

/// A failed check.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    /// The file, as the compiler spelled it.
    pub file: String,
    /// The line.
    pub line: u32,
    /// What failed, possibly over several lines.
    pub message: String,
}

/// How a test ended, as its result file says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ending {
    /// It ran to its end (`done`).
    Done,
    /// It was skipped, for this reason (`skip`).
    Skipped(String),
    /// The file ends without either: the test did not finish (a crash, a
    /// call to `exit`), or wrote no file at all.
    Unfinished,
}

/// What one test's result file says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    /// Every failed check, in order.
    pub failures: Vec<Failure>,
    /// Every `info`, in order.
    pub infos: Vec<String>,
    /// How it ended.
    pub ending: Ending,
}

/// A line of a result file cuno cannot read: a bug in the runtime, or a
/// runtime from another version of cuno.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BadRecord(pub String);

impl fmt::Display for BadRecord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "a result record cuno cannot read: `{}`", self.0)
    }
}

/// The fields of `line`, unescaped.
fn fields(line: &str) -> Vec<String> {
    line.split('\t').map(unescape).collect()
}

/// `\\`, `\t`, `\r` and `\n` back to what they stand for. Any other escaped
/// character stands for itself, as nothing the runtime writes needs more.
fn unescape(field: &str) -> String {
    let mut out = String::with_capacity(field.len());
    let mut chars = field.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('n') => out.push('\n'),
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    out
}

/// The registrations of a `--list` result file.
pub fn registrations(text: &str) -> Result<Vec<Registration>, BadRecord> {
    text.lines()
        .filter(|line| !line.is_empty())
        .map(|line| {
            let f = fields(line);
            let (f, crash) = match f.as_slice() {
                [head @ .., crash] if f.len() == 7 => (head, Some(crash.clone())),
                all => (all, None),
            };
            match f {
                [kind, name, file, number, api, unit] if kind == "test" => {
                    let line_number = number.parse().map_err(|_| BadRecord(line.to_owned()))?;
                    let unit = unit.parse().map_err(|_| BadRecord(line.to_owned()))?;
                    let macro_api = match api.as_str() {
                        "macro" => true,
                        "modern" => false,
                        _ => return Err(BadRecord(line.to_owned())),
                    };
                    Ok(Registration {
                        name: name.clone(),
                        file: file.clone(),
                        line: line_number,
                        macro_api,
                        unit,
                        crash,
                    })
                }
                _ => Err(BadRecord(line.to_owned())),
            }
        })
        .collect()
}

/// The report of an `--exact` result file; `None` for no file, which is
/// a test that did not finish.
pub fn report(text: Option<&str>) -> Result<Report, BadRecord> {
    let mut report = Report {
        failures: Vec::new(),
        infos: Vec::new(),
        ending: Ending::Unfinished,
    };
    for line in text.unwrap_or("").lines().filter(|line| !line.is_empty()) {
        let f = fields(line);
        match f.as_slice() {
            [kind, file, number, message] if kind == "fail" => report.failures.push(Failure {
                file: file.clone(),
                line: number.parse().map_err(|_| BadRecord(line.to_owned()))?,
                message: message.clone(),
            }),
            [kind, text] if kind == "info" => report.infos.push(text.clone()),
            [kind, reason] if kind == "skip" => report.ending = Ending::Skipped(reason.clone()),
            [kind] if kind == "done" => report.ending = Ending::Done,
            _ => return Err(BadRecord(line.to_owned())),
        }
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every field of a `test` record is read, escapes undone, and the API
    /// told apart; a seventh field is a crash test's text, empty or not,
    /// and its absence a test that should end normally.
    ///
    /// Mutation: swap two fields, drop an escape, read `macro` as
    /// `modern`, or read an empty crash text as none; this test fails.
    #[test]
    fn registrations_are_read_field_by_field() {
        let text = "test\tadd works\tC:\\\\p\\\\src\\\\a.cpp\t3\tmodern\t2\n\
                    test\ttab\\there\tb.c\t12\tmacro\t0\n\
                    test\tstops\tc.c\t4\tmacro\t0\tbad\\tstate\n\
                    test\tany stop\tc.c\t5\tmacro\t0\t\n";
        assert_eq!(
            registrations(text).unwrap(),
            [
                Registration {
                    name: "add works".into(),
                    file: "C:\\p\\src\\a.cpp".into(),
                    line: 3,
                    macro_api: false,
                    unit: 2,
                    crash: None,
                },
                Registration {
                    name: "tab\there".into(),
                    file: "b.c".into(),
                    line: 12,
                    macro_api: true,
                    unit: 0,
                    crash: None,
                },
                Registration {
                    name: "stops".into(),
                    file: "c.c".into(),
                    line: 4,
                    macro_api: true,
                    unit: 0,
                    crash: Some("bad\tstate".into()),
                },
                Registration {
                    name: "any stop".into(),
                    file: "c.c".into(),
                    line: 5,
                    macro_api: true,
                    unit: 0,
                    crash: Some(String::new()),
                },
            ]
        );
    }

    /// A record cuno does not know is an error naming it, not something
    /// skipped.
    ///
    /// Mutation: skip unknown records, accept a line number that is not
    /// one, or accept a registration without its unit; this test fails.
    #[test]
    fn an_unknown_record_is_refused() {
        assert_eq!(
            registrations("test\ta\tb.c\tx\tmodern\t1\n"),
            Err(BadRecord("test\ta\tb.c\tx\tmodern\t1".into()))
        );
        assert!(registrations("test\ta\tb.c\t1\tother\t1\n").is_err());
        // The unit is part of a registration: without it, or not a number.
        assert!(registrations("test\ta\tb.c\t1\tmodern\n").is_err());
        assert!(registrations("test\ta\tb.c\t1\tmodern\tx\n").is_err());
        assert!(report(Some("pass\n")).is_err());
    }

    /// Failures, infos and the ending are read in order; a file with no
    /// ending, or no file, is a test that did not finish.
    ///
    /// Mutation: take a missing ending as done, read `skip` as done, or
    /// drop an escape; this test fails.
    #[test]
    fn a_report_says_how_the_test_ended() {
        let r = report(Some(
            "info\tn = 1\nfail\tsrc/a.cpp\t4\teq failed\\n  left:  1\\n  right: 2\ndone\n",
        ))
        .unwrap();
        assert_eq!(r.infos, ["n = 1"]);
        assert_eq!(
            r.failures,
            [Failure {
                file: "src/a.cpp".into(),
                line: 4,
                message: "eq failed\n  left:  1\n  right: 2".into(),
            }]
        );
        assert_eq!(r.ending, Ending::Done);
        assert_eq!(
            report(Some("skip\tlater\n")).unwrap().ending,
            Ending::Skipped("later".into())
        );
        assert_eq!(
            report(Some("fail\ta.c\t1\tx\n")).unwrap().ending,
            Ending::Unfinished
        );
        assert_eq!(report(None).unwrap().ending, Ending::Unfinished);
    }

    /// Every escape is undone, every failure and info is kept in order,
    /// blank lines are nothing, and a failure with no line number is a
    /// record cuno cannot read.
    ///
    /// Mutation: undo `\r` as anything else, keep only the last failure or
    /// info or reverse them, refuse a blank line, or accept a failure's bad
    /// line number; this test fails.
    #[test]
    fn records_are_read_whole_and_in_order() {
        let r = report(Some(
            "\nfail\ta.c\t1\tfirst\\r\nfail\ta.c\t2\tsecond\ninfo\tone\ninfo\ttwo\ndone\n",
        ))
        .unwrap();
        let messages: Vec<&str> = r.failures.iter().map(|f| f.message.as_str()).collect();
        assert_eq!(messages, ["first\r", "second"]);
        assert_eq!(r.infos, ["one", "two"]);
        assert_eq!(registrations("\n").unwrap(), []);
        assert!(report(Some("fail\ta.c\tx\tm\n")).is_err());
    }
}
