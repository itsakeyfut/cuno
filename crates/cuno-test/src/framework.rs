//! What differs between test frameworks for the runner: how a test
//! executable is asked for its tests and to run one, and how what it wrote
//! is read (`docs/en/specs/testing.md`, "Policy: A + B"). Every answer is a
//! match with no catch-all, so a framework added is one that answers each.

use std::ffi::OsString;
use std::path::Path;

use serde_json::Value;

use crate::record::{self, BadRecord, Ending, Failure, Registration, Report};

/// The framework a package's `tests/` are written with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Framework {
    /// cuno's own (`cuno/test.h`, `cuno/test.hpp`).
    Cuno,
    /// GoogleTest, through its JSON output (`--gtest_output=json`).
    GoogleTest,
    /// Catch2 version 3, through its JSON reporter.
    Catch2,
}

/// How to start a test executable for one question: its arguments, and the
/// variables added to its environment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Invocation {
    /// The arguments.
    pub args: Vec<OsString>,
    /// The variables, set over the environment the tests get.
    pub vars: Vec<(&'static str, OsString)>,
}

impl Framework {
    /// How to ask for the tests, the list written to `file`.
    pub fn listing(self, file: &Path) -> Invocation {
        match self {
            // `testing.md`, "Contract between cuno and test executables".
            Framework::Cuno => Invocation {
                args: vec![OsString::from("--list")],
                vars: vec![("CUNO_TEST_RESULT", file.as_os_str().to_owned())],
            },
            // The list in a file, with each test's file and line, so that
            // nothing the program prints can be read as a test.
            Framework::GoogleTest => Invocation {
                args: vec![OsString::from("--gtest_list_tests"), gtest_output(file)],
                vars: Vec::new(),
            },
            // Catch2 names a test's place only at high verbosity.
            Framework::Catch2 => Invocation {
                args: ["--list-tests", "--verbosity", "high", "--reporter"]
                    .map(OsString::from)
                    .into_iter()
                    .chain([catch2_reporter(file)])
                    .collect(),
                vars: Vec::new(),
            },
        }
    }

    /// How to run test `name` alone, its result written to `file`.
    pub fn running(self, name: &str, file: &Path) -> Invocation {
        match self {
            Framework::Cuno => Invocation {
                args: vec![OsString::from("--exact"), OsString::from(name)],
                vars: vec![("CUNO_TEST_RESULT", file.as_os_str().to_owned())],
            },
            // A test's name is `Suite.Test`, of identifiers, with `/` in a
            // parameterized one: none of the filter's `*`, `?`, `:` or `-`.
            Framework::GoogleTest => Invocation {
                args: vec![
                    OsString::from(format!("--gtest_filter={name}")),
                    gtest_output(file),
                ],
                vars: Vec::new(),
            },
            Framework::Catch2 => Invocation {
                args: vec![
                    OsString::from(catch2_spec(name)),
                    OsString::from("--reporter"),
                    catch2_reporter(file),
                ],
                vars: Vec::new(),
            },
        }
    }

    /// The tests a listing wrote, from the text of its file.
    pub fn parse_registrations(self, text: &str) -> Result<Vec<Registration>, BadRecord> {
        match self {
            Framework::Cuno => record::registrations(text),
            Framework::GoogleTest => {
                let json = parse_json(text)?;
                let mut found = Vec::new();
                for suite in array(&json, "testsuites") {
                    let suite_name = string(suite, "name");
                    for test in array(suite, "testsuite") {
                        found.push(registration(
                            format!("{suite_name}.{}", string(test, "name")),
                            test,
                        ));
                    }
                }
                Ok(found)
            }
            Framework::Catch2 => {
                let json = parse_json(text)?;
                let tests = json.get("listings").map_or(&[][..], |l| array(l, "tests"));
                // Catch2 matches a name without case, so two names that
                // differ only in case cannot be run one at a time.
                let mut seen: Vec<String> = Vec::new();
                for test in tests {
                    let folded = string(test, "name").to_lowercase();
                    if seen.contains(&folded) {
                        return Err(BadRecord(format!(
                            "two tests are named `{}` but for case, which Catch2 does not tell apart",
                            string(test, "name")
                        )));
                    }
                    seen.push(folded);
                }
                Ok(tests
                    .iter()
                    .map(|test| {
                        let place = test.get("source-location").unwrap_or(&Value::Null);
                        Registration {
                            name: string(test, "name").to_owned(),
                            file: string(place, "filename").to_owned(),
                            line: number(place, "line"),
                            macro_api: false,
                            unit: 0,
                        }
                    })
                    .collect())
            }
        }
    }

    /// What test `name` reported, from the text of its file, `None` when it
    /// wrote none. A file that does not name the test is an error: a filter
    /// that matched nothing ran nothing, and is no pass.
    pub fn parse_report(self, name: &str, text: Option<&str>) -> Result<Report, BadRecord> {
        let (Framework::GoogleTest | Framework::Catch2, Some(text)) = (self, text) else {
            return match self {
                Framework::Cuno => record::report(text),
                // No file: it ended before writing one, a crash.
                Framework::GoogleTest | Framework::Catch2 => record::report(None),
            };
        };
        let json = parse_json(text)?;
        let not_run = || BadRecord(format!("the framework's result does not name `{name}`"));
        match self {
            Framework::Cuno => unreachable!("cuno's own report returned above"),
            Framework::GoogleTest => {
                let test = (array(&json, "testsuites").iter())
                    .flat_map(|suite| {
                        let suite_name = string(suite, "name");
                        array(suite, "testsuite").iter().map(move |test| {
                            (format!("{suite_name}.{}", string(test, "name")), test)
                        })
                    })
                    .find(|(full, _)| full == name)
                    .map(|(_, test)| test)
                    .ok_or_else(not_run)?;
                let failures = (array(test, "failures").iter())
                    .map(|f| gtest_failure(string(f, "failure")))
                    .collect();
                // A disabled test (`DISABLED_`) is listed and asked for, and
                // runs nothing: it is no pass.
                let ending = match (string(test, "status"), string(test, "result")) {
                    ("NOTRUN", _) => Ending::Skipped(String::from("disabled")),
                    (_, "SKIPPED") => Ending::Skipped(String::new()),
                    _ => Ending::Done,
                };
                Ok(Report {
                    failures,
                    infos: Vec::new(),
                    ending,
                })
            }
            Framework::Catch2 => {
                let run = json.get("test-run").unwrap_or(&Value::Null);
                // One test is asked for: a run of others besides would blame
                // it for what they did.
                if array(run, "test-cases").len() > 1 {
                    return Err(BadRecord(format!(
                        "Catch2 ran more tests than `{name}` when asked for it alone"
                    )));
                }
                let case = (array(run, "test-cases").iter())
                    .find(|c| {
                        c.get("test-info")
                            .is_some_and(|info| string(info, "name") == name)
                    })
                    .ok_or_else(not_run)?;
                // A failed assertion Catch2 counts as expected (`[!shouldfail]`,
                // `[!mayfail]`) fails nothing: the run's own count says.
                let failed = (run.pointer("/totals/test-cases/failed"))
                    .and_then(Value::as_u64)
                    .is_some_and(|n| n > 0);
                let mut failures = Vec::new();
                if failed {
                    for run in array(case, "runs") {
                        catch2_failures(array(run, "path"), &mut failures);
                    }
                }
                let skipped = (case.pointer("/totals/assertions/skipped"))
                    .and_then(Value::as_u64)
                    .is_some_and(|n| n > 0);
                Ok(Report {
                    failures,
                    infos: Vec::new(),
                    ending: if skipped {
                        Ending::Skipped(String::new())
                    } else {
                        Ending::Done
                    },
                })
            }
        }
    }

    /// Whether a test that reported no failure ended as it should: with 0,
    /// or with the code the framework gives a run of skipped tests alone
    /// (Catch2's 4).
    pub fn ended_cleanly(self, report: &Report, code: Option<i32>) -> bool {
        match self {
            Framework::Cuno | Framework::GoogleTest => code == Some(0),
            Framework::Catch2 => {
                code == Some(0) || (matches!(report.ending, Ending::Skipped(_)) && code == Some(4))
            }
        }
    }
}

/// `--gtest_output` writing JSON to `file`.
fn gtest_output(file: &Path) -> OsString {
    let mut arg = OsString::from("--gtest_output=json:");
    arg.push(file);
    arg
}

/// Catch2's JSON reporter writing to `file`.
fn catch2_reporter(file: &Path) -> OsString {
    let mut arg = OsString::from("json::out=");
    arg.push(file);
    arg
}

/// A Catch2 test spec matching the test named `name` alone: the characters
/// a spec gives a meaning (a list, a tag, a wildcard, a negation, a quote)
/// escaped.
fn catch2_spec(name: &str) -> String {
    let mut spec = String::with_capacity(name.len() + 1);
    // A spec starting `exclude:` excludes what follows, escaped or quoted;
    // a leading wildcard takes the name as written.
    if name.starts_with("exclude:") {
        spec.push('*');
    }
    for c in name.chars() {
        if matches!(c, '\\' | ',' | '[' | ']' | '*' | '~' | '"') {
            spec.push('\\');
        }
        spec.push(c);
    }
    spec
}

fn parse_json(text: &str) -> Result<Value, BadRecord> {
    serde_json::from_str(text).map_err(|e| BadRecord(format!("the framework's JSON: {e}")))
}

fn array<'v>(value: &'v Value, key: &str) -> &'v [Value] {
    value
        .get(key)
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

fn string<'v>(value: &'v Value, key: &str) -> &'v str {
    value.get(key).and_then(Value::as_str).unwrap_or_default()
}

fn number(value: &Value, key: &str) -> u32 {
    (value.get(key).and_then(Value::as_u64)).map_or(0, |n| u32::try_from(n).unwrap_or(0))
}

fn registration(name: String, test: &Value) -> Registration {
    Registration {
        name,
        file: string(test, "file").to_owned(),
        line: number(test, "line"),
        macro_api: false,
        unit: 0,
    }
}

/// A GoogleTest failure, `<file>:<line>\n<message>`, or the message alone
/// when it names no place.
fn gtest_failure(text: &str) -> Failure {
    let (first, rest) = text.split_once('\n').unwrap_or((text, ""));
    match first
        .rsplit_once(':')
        .map(|(file, line)| (file, line.parse::<u32>()))
    {
        Some((file, Ok(line))) => Failure {
            file: file.to_owned(),
            line,
            message: rest.trim_end().to_owned(),
        },
        _ => Failure {
            file: String::new(),
            line: 0,
            message: text.trim_end().to_owned(),
        },
    }
}

/// The failed assertions of a Catch2 run's `path`, sections included.
fn catch2_failures(path: &[Value], out: &mut Vec<Failure>) {
    for node in path {
        if string(node, "kind") == "assertion" && node.get("status") == Some(&Value::Bool(false)) {
            let place = node.get("source-location").unwrap_or(&Value::Null);
            out.push(Failure {
                file: string(place, "filename").to_owned(),
                line: number(place, "line"),
                message: String::from("an assertion failed"),
            });
        }
        catch2_failures(array(node, "path"), out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// cuno's own tests are listed with `--list` and run with `--exact`,
    /// the file named by `CUNO_TEST_RESULT` (`testing.md`, "Contract
    /// between cuno and test executables").
    ///
    /// Mutation: change either argument or the variable; this test fails.
    #[test]
    fn cuno_tests_are_listed_with_list_and_run_with_exact() {
        let file = Path::new("r.txt");
        let var = vec![("CUNO_TEST_RESULT", OsString::from("r.txt"))];
        assert_eq!(
            Framework::Cuno.listing(file),
            Invocation {
                args: vec![OsString::from("--list")],
                vars: var.clone(),
            }
        );
        assert_eq!(
            Framework::Cuno.running("a b", file),
            Invocation {
                args: vec![OsString::from("--exact"), OsString::from("a b")],
                vars: var,
            }
        );
    }

    /// GoogleTest's list names each test `Suite.Test` with its file and
    /// line; its result for one test gives the failure's place and message,
    /// a skip, and is an error when the filter ran nothing (as GoogleTest
    /// 1.18 writes them).
    ///
    /// Mutation: name a test without its suite, drop a failure's line,
    /// read a skip as done, or take an empty result for a pass; this test
    /// fails.
    #[test]
    fn googletest_s_list_and_result_are_read() {
        let list = r#"{"testsuites":[{"name":"Math","testsuite":[
            {"name":"Adds","file":"C:\\p\\tests\\math.cpp","line":3}]}]}"#;
        let found = Framework::GoogleTest.parse_registrations(list).unwrap();
        assert_eq!(found[0].name, "Math.Adds");
        assert_eq!(
            (found[0].file.as_str(), found[0].line),
            ("C:\\p\\tests\\math.cpp", 3)
        );
        let failed = r#"{"testsuites":[{"name":"Math","testsuite":[{"name":"Fails",
            "result":"COMPLETED","failures":[{"failure":"C:\\p\\m.cpp:4\nExpected equality\n"}]}]}]}"#;
        let report = Framework::GoogleTest
            .parse_report("Math.Fails", Some(failed))
            .unwrap();
        assert_eq!(report.failures[0].file, "C:\\p\\m.cpp");
        assert_eq!(report.failures[0].line, 4);
        assert_eq!(report.failures[0].message, "Expected equality");
        let skipped =
            r#"{"testsuites":[{"name":"Math","testsuite":[{"name":"Later","result":"SKIPPED"}]}]}"#;
        let report = Framework::GoogleTest
            .parse_report("Math.Later", Some(skipped))
            .unwrap();
        assert!(matches!(report.ending, Ending::Skipped(_)));
        let none = r#"{"tests":0,"testsuites":[]}"#;
        assert!(
            Framework::GoogleTest
                .parse_report("Math.Adds", Some(none))
                .is_err()
        );
    }

    /// Catch2's list gives each test's place at high verbosity; its result
    /// gives each failed assertion's place, a skip, and is an error when it
    /// does not name the test; a run of one skipped test ends with 4, which
    /// is clean (as Catch2 3.16 writes them).
    ///
    /// Mutation: drop the place, miss an assertion in a section, read a skip
    /// as done, take an unnamed result for a pass, or take 4 for a failure;
    /// this test fails.
    #[test]
    fn catch2_s_list_and_result_are_read() {
        let list = r#"{"listings":{"tests":[{"name":"adds","source-location":
            {"filename":"C:\\p\\tests\\a.cpp","line":3}}]}}"#;
        let found = Framework::Catch2.parse_registrations(list).unwrap();
        assert_eq!((found[0].name.as_str(), found[0].line), ("adds", 3));
        assert_eq!(found[0].file, "C:\\p\\tests\\a.cpp");
        let failed = r#"{"test-run":{"test-cases":[{"test-info":{"name":"fails"},
            "runs":[{"path":[{"kind":"section","path":[{"kind":"assertion",
            "source-location":{"filename":"a.cpp","line":4},"status":false}]}]}],
            "totals":{"assertions":{"skipped":0}}}],"totals":{"test-cases":{"failed":1}}}}"#;
        let report = Framework::Catch2
            .parse_report("fails", Some(failed))
            .unwrap();
        assert_eq!(
            (report.failures[0].file.as_str(), report.failures[0].line),
            ("a.cpp", 4)
        );
        let skipped = r#"{"test-run":{"test-cases":[{"test-info":{"name":"skips"},"runs":[],
            "totals":{"assertions":{"skipped":1}}}]}}"#;
        let report = Framework::Catch2
            .parse_report("skips", Some(skipped))
            .unwrap();
        assert!(matches!(report.ending, Ending::Skipped(_)));
        assert!(Framework::Catch2.ended_cleanly(&report, Some(4)));
        assert!(!Framework::GoogleTest.ended_cleanly(&report, Some(4)));
        assert!(
            Framework::Catch2
                .parse_report("other", Some(skipped))
                .is_err()
        );
    }

    /// A Catch2 name is matched as written: the characters a test spec
    /// reads are escaped.
    ///
    /// Mutation: escape nothing; this test fails.
    #[test]
    fn a_catch2_name_is_matched_as_written() {
        assert_eq!(
            catch2_spec(r#"a, [b] *c* ~d "e" \f"#),
            r#"a\, \[b\] \*c\* \~d \"e\" \\f"#
        );
    }

    /// A disabled GoogleTest test (`DISABLED_`) is asked for and runs
    /// nothing: a skip, not a pass.
    ///
    /// Mutation: read it as done; this test fails.
    #[test]
    fn a_disabled_googletest_test_is_no_pass() {
        let disabled = r#"{"testsuites":[{"name":"Math","testsuite":[{"name":"DISABLED_Old",
            "status":"NOTRUN","result":"SUPPRESSED"}]}]}"#;
        let report = Framework::GoogleTest.parse_report("Math.DISABLED_Old", Some(disabled));
        assert!(matches!(report.unwrap().ending, Ending::Skipped(_)));
    }

    /// Catch2's own verdict stands: a failed assertion it expected
    /// (`[!shouldfail]`) fails nothing; a run of another test besides the
    /// one asked for is not blamed on it; two names that differ only in
    /// case, which Catch2 cannot tell apart, are refused; a name starting
    /// `exclude:` is matched as a name; and exit code 4 is clean only for a
    /// skip.
    ///
    /// Mutation: count an expected failure, take a crowded run for the
    /// test's own, list two names that differ in case, take `exclude:` as
    /// an exclusion, or take 4, 1 or no code for clean after a test that
    /// ran; this test fails.
    #[test]
    fn catch2_s_own_verdict_stands() {
        let expected = r#"{"test-run":{"test-cases":[{"test-info":{"name":"sf"},
            "runs":[{"path":[{"kind":"assertion","status":false}]}]}],
            "totals":{"test-cases":{"failed":0,"fail-but-ok":1}}}}"#;
        let report = Framework::Catch2
            .parse_report("sf", Some(expected))
            .unwrap();
        assert!(report.failures.is_empty());
        let crowded = r#"{"test-run":{"test-cases":[{"test-info":{"name":"a"}},{"test-info":{"name":"b"}}]}}"#;
        assert!(Framework::Catch2.parse_report("a", Some(crowded)).is_err());
        let twins = r#"{"listings":{"tests":[{"name":"Adds"},{"name":"adds"}]}}"#;
        assert!(Framework::Catch2.parse_registrations(twins).is_err());
        assert_eq!(catch2_spec("exclude:x"), "*exclude:x");
        let done = Report {
            failures: Vec::new(),
            infos: Vec::new(),
            ending: Ending::Done,
        };
        for code in [Some(4), Some(1), None] {
            assert!(!Framework::Catch2.ended_cleanly(&done, code), "{code:?}");
        }
        assert!(Framework::Catch2.ended_cleanly(&done, Some(0)));
    }
}
