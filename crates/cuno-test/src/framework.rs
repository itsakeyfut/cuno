//! What differs between test frameworks for the runner: how a test
//! executable is asked for its tests and to run one, and how its output is
//! read (`docs/en/specs/testing.md`, "Policy: A + B"). Every such method is
//! a match with no catch-all, so adding a framework requires handling each
//! one.

use std::ffi::OsString;
use std::path::Path;

use serde_json::Value;

use crate::record::{self, BadRecord, Ending, Failure, Registration, Report};

/// The framework a package's `tests/` are written with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Framework {
    /// cuno's own (`cuno/test.h`).
    Cuno,
    /// GoogleTest, through its JSON output (`--gtest_output=json`).
    GoogleTest,
    /// Catch2 version 3, through its JSON reporter.
    Catch2,
    /// doctest, through its XML reporter: it writes no JSON.
    Doctest,
}

/// How to start a test executable for one request: its arguments, and the
/// variables added to its environment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Invocation {
    /// The arguments.
    pub args: Vec<OsString>,
    /// The variables, set over the environment the tests get.
    pub vars: Vec<(&'static str, OsString)>,
}

impl Framework {
    /// How to ask for the list of tests, written to `file`.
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
            Framework::Doctest => Invocation {
                args: doctest_args("--list-test-cases", file),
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
            // A test's name is `Suite.Test`, made of identifiers, with `/`
            // in a parameterized one: it contains none of the filter's `*`,
            // `?`, `:` or `-`.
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
            Framework::Doctest => Invocation {
                args: doctest_args(&format!("--test-case={}", doctest_filter(name)), file),
                vars: Vec::new(),
            },
        }
    }

    /// How to run `names` one after another in one process, their results
    /// written to `file` (`testing.md`, "Execution model: running tests
    /// together"). Each name is one that [`Framework::can_run_together`]
    /// accepted.
    pub fn running_together(self, names: &[&str], file: &Path) -> Invocation {
        match self {
            Framework::Cuno => Invocation {
                args: (names.iter())
                    .flat_map(|name| [OsString::from("--exact"), OsString::from(name)])
                    .collect(),
                vars: vec![("CUNO_TEST_RESULT", file.as_os_str().to_owned())],
            },
            Framework::GoogleTest => Invocation {
                args: vec![
                    OsString::from(format!("--gtest_filter={}", names.join(":"))),
                    gtest_output(file),
                ],
                vars: Vec::new(),
            },
            Framework::Catch2 => Invocation {
                args: vec![
                    OsString::from(
                        (names.iter())
                            .map(|name| catch2_spec(name))
                            .collect::<Vec<_>>()
                            .join(","),
                    ),
                    OsString::from("--reporter"),
                    catch2_reporter(file),
                ],
                vars: Vec::new(),
            },
            Framework::Doctest => Invocation {
                args: doctest_args(
                    &format!(
                        "--test-case={}",
                        (names.iter())
                            .map(|name| doctest_filter(name))
                            .collect::<Vec<_>>()
                            .join(",")
                    ),
                    file,
                ),
                vars: Vec::new(),
            },
        }
    }

    /// Whether test `name` can run with others, so that its name in a list
    /// of several selects only that test. It cannot when a character in it
    /// is the framework's separator or a wildcard the framework cannot
    /// escape.
    pub fn can_run_together(self, name: &str) -> bool {
        match self {
            Framework::Cuno | Framework::Catch2 => true,
            Framework::GoogleTest => !name.contains([':', '*', '?', '-']),
            Framework::Doctest => !name.contains(['*', '?']),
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
            Framework::Doctest => {
                let xml = parse_xml(text)?;
                Ok((xml.root_element().descendants())
                    .filter(|n| n.has_tag_name("TestCase"))
                    .map(|test| Registration {
                        name: test.attribute("name").unwrap_or_default().to_owned(),
                        file: test.attribute("filename").unwrap_or_default().to_owned(),
                        line: attribute_number(test, "line"),
                        macro_api: false,
                        unit: 0,
                    })
                    .collect())
            }
        }
    }

    /// What test `name` reported, from the text of its file; `None` when it
    /// wrote none. A file that does not name the test is an error: a filter
    /// that matched nothing ran nothing, which is not a pass.
    pub fn parse_report(self, name: &str, text: Option<&str>) -> Result<Report, BadRecord> {
        self.parse_report_of(name, text, false)
    }

    /// [`Framework::parse_report`] for test `name` among several that ran
    /// together (`together`), so the file also holds the others.
    pub fn parse_report_of(
        self,
        name: &str,
        text: Option<&str>,
        together: bool,
    ) -> Result<Report, BadRecord> {
        if self == Framework::Cuno && together {
            return record::report(text.and_then(|text| record::part_of(text, name)).as_deref());
        }
        let (Framework::GoogleTest | Framework::Catch2 | Framework::Doctest, Some(text)) =
            (self, text)
        else {
            return match self {
                Framework::Cuno => record::report(text),
                // No file: the test ended before writing one, which is a
                // crash.
                Framework::GoogleTest | Framework::Catch2 | Framework::Doctest => {
                    record::report(None)
                }
            };
        };
        let not_run = || BadRecord(format!("the framework's result does not name `{name}`"));
        if self == Framework::Doctest {
            return doctest_report(name, text, together, not_run);
        }
        let json = parse_json(text)?;
        match self {
            Framework::Cuno | Framework::Doctest => {
                unreachable!("cuno's own and doctest's reports returned above")
            }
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
                // A disabled test (`DISABLED_`) is listed and requested,
                // and runs nothing, so it is not a pass.
                let ending = match (string(test, "status"), string(test, "result")) {
                    ("NOTRUN", _) => Ending::Skipped(String::from("disabled")),
                    (_, "SKIPPED") => Ending::Skipped(String::new()),
                    _ => Ending::Done,
                };
                Ok(Report {
                    failures,
                    infos: Vec::new(),
                    ending,
                    crash: None,
                })
            }
            Framework::Catch2 => {
                let run = json.get("test-run").unwrap_or(&Value::Null);
                // Only one test was requested: if others ran too, this test
                // would be blamed for their results.
                if !together && array(run, "test-cases").len() > 1 {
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
                // A failed assertion that Catch2 counts as expected
                // (`[!shouldfail]`, `[!mayfail]`) is not a failure; the
                // run's own count decides.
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
                    crash: None,
                })
            }
        }
    }

    /// Whether a test that reported no failure ended as it should: with 0,
    /// or with the code the framework gives a run of skipped tests alone
    /// (Catch2's 4).
    pub fn ended_cleanly(self, report: &Report, code: Option<i32>) -> bool {
        match self {
            Framework::Cuno | Framework::GoogleTest | Framework::Doctest => code == Some(0),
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

/// A Catch2 test spec that matches only the test named `name`: the
/// characters a spec gives a meaning (a list, a tag, a wildcard, a
/// negation, a quote) are escaped.
fn catch2_spec(name: &str) -> String {
    let mut spec = String::with_capacity(name.len() + 1);
    // A spec starting with `exclude:` excludes what follows, escaped or
    // quoted; a leading wildcard makes the name match as written.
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

/// doctest's arguments for `question`, matched case-sensitively as cuno's
/// own names are, with the XML written to `file`.
fn doctest_args(question: &str, file: &Path) -> Vec<OsString> {
    let mut out = OsString::from("--out=");
    out.push(file);
    vec![
        OsString::from(question),
        OsString::from("--case-sensitive=true"),
        OsString::from("--reporters=xml"),
        out,
    ]
}

/// A doctest filter for the test named `name`, with its list separator and
/// escape character escaped. `*` and `?` stay wildcards, since doctest
/// cannot escape them; a name they make match another test runs both, and
/// [`doctest_report`] refuses that.
fn doctest_filter(name: &str) -> String {
    let mut filter = String::with_capacity(name.len());
    for c in name.chars() {
        if matches!(c, ',' | '\\') {
            filter.push('\\');
        }
        filter.push(c);
    }
    filter
}

/// What test `name` reported in doctest's XML `text`. Every test is in it,
/// and those not requested are marked skipped. doctest's own verdict for
/// the test (`test_case_success`) decides, so a failure it expected
/// (`should_fail`, `may_fail`, `expected_failures`) is not a failure.
fn doctest_report(
    name: &str,
    text: &str,
    together: bool,
    not_run: impl Fn() -> BadRecord,
) -> Result<Report, BadRecord> {
    let xml = parse_xml(text)?;
    let ran: Vec<roxmltree::Node<'_, '_>> = (xml.root_element().descendants())
        .filter(|n| n.has_tag_name("TestCase") && n.attribute("skipped") != Some("true"))
        .collect();
    if !together && ran.len() > 1 {
        return Err(BadRecord(format!(
            "doctest ran more tests than `{name}` when asked for it alone"
        )));
    }
    let case = (ran.into_iter())
        .find(|c| c.attribute("name") == Some(name))
        .ok_or_else(not_run)?;
    let succeeded = (case.children())
        .find(|n| n.has_tag_name("OverallResultsAsserts"))
        .and_then(|n| n.attribute("test_case_success"))
        .ok_or_else(|| BadRecord(format!("doctest's result for `{name}` has no verdict")))?
        == "true";
    let mut failures = Vec::new();
    if !succeeded {
        let place = |n: roxmltree::Node<'_, '_>| {
            (
                n.attribute("filename").unwrap_or_default().to_owned(),
                attribute_number(n, "line"),
            )
        };
        for node in case.descendants() {
            let failed_check = node.has_tag_name("Expression")
                && node.attribute("success") == Some("false")
                && !node
                    .attribute("type")
                    .unwrap_or_default()
                    .starts_with("WARN");
            let text = |tag: &str| {
                (node.children())
                    .find(|n| n.has_tag_name(tag))
                    .and_then(|n| n.text())
                    .unwrap_or_default()
                    .trim()
                    .to_owned()
            };
            if failed_check {
                let (file, line) = place(node);
                let mut message = format!(
                    "{}({}) failed",
                    node.attribute("type").unwrap_or_default(),
                    text("Original")
                );
                // What it expanded to, or the exception it did not expect.
                for detail in [text("Expanded"), text("Exception")] {
                    if !detail.is_empty() {
                        message.push_str(&format!(": {detail}"));
                    }
                }
                failures.push(Failure {
                    file,
                    line,
                    message,
                });
            } else if node.has_tag_name("Message")
                && node.attribute("type").is_some_and(|t| t.ends_with("ERROR"))
            {
                // `FAIL` and `FAIL_CHECK`, with their messages.
                let (file, line) = place(node);
                failures.push(Failure {
                    file,
                    line,
                    message: text("Text"),
                });
            } else if node.has_tag_name("Exception")
                && !node.parent().is_some_and(|n| n.has_tag_name("Expression"))
            {
                // doctest catches a crash as it does an exception, and
                // reports which it was. One inside a check belongs to that
                // check.
                let what = match node.attribute("crash") {
                    Some("true") => "crashed",
                    _ => "an exception was thrown",
                };
                let (file, line) = place(case);
                failures.push(Failure {
                    file,
                    line,
                    message: format!("{what}: {}", node.text().unwrap_or_default().trim()),
                });
            }
        }
        // Failed with no check to point at: the test case is the location.
        if failures.is_empty() {
            let (file, line) = place(case);
            // Why doctest failed it without a check: its time limit, or a
            // test that should fail passing.
            let message = match (case.attribute("timeout"), case.attribute("should_fail")) {
                (Some(limit), _) => format!("the test ran past its time limit of {limit} s"),
                (None, Some("true")) => String::from("the test passed, though it should fail"),
                (None, _) => String::from("the test failed"),
            };
            failures.push(Failure {
                file,
                line,
                message,
            });
        }
    }
    Ok(Report {
        failures,
        infos: Vec::new(),
        ending: Ending::Done,
        crash: None,
    })
}

fn parse_xml(text: &str) -> Result<roxmltree::Document<'_>, BadRecord> {
    roxmltree::Document::parse(text).map_err(|e| BadRecord(format!("the framework's XML: {e}")))
}

fn attribute_number(node: roxmltree::Node<'_, '_>, key: &str) -> u32 {
    (node.attribute(key))
        .and_then(|n| n.parse().ok())
        .unwrap_or(0)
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
    /// line. Its result for one test gives the failure's place and message,
    /// or a skip, and is an error when the filter ran nothing (as
    /// GoogleTest 1.18 writes them).
    ///
    /// Mutations:
    /// - name a test without its suite
    /// - drop a failure's line
    /// - read a skip as done
    /// - treat an empty result as a pass
    ///
    /// Each makes this test fail.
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

    /// Several tests run together: each framework is given them in one
    /// request, a name its filter cannot express is left to run alone, and
    /// a result naming them all is read test by test (`testing.md`,
    /// "Execution model: running tests together").
    ///
    /// Mutation: join the names differently; let a GoogleTest name with `:`
    /// or a doctest name with `*` run with others; or keep refusing a
    /// Catch2 or doctest result of several tests when they ran together;
    /// this test fails.
    #[test]
    fn several_tests_run_together_in_each_framework() {
        let file = Path::new("r");
        let args = |framework: Framework| -> Vec<String> {
            (framework
                .running_together(&["a b", "c,d"], file)
                .args
                .iter())
            .map(|a| a.to_string_lossy().into_owned())
            .collect()
        };
        assert_eq!(args(Framework::Cuno), ["--exact", "a b", "--exact", "c,d"]);
        assert_eq!(args(Framework::GoogleTest)[0], "--gtest_filter=a b:c,d");
        assert_eq!(args(Framework::Catch2)[0], "a b,c\\,d");
        assert_eq!(args(Framework::Doctest)[0], "--test-case=a b,c\\,d");
        for (framework, name, together) in [
            (Framework::Cuno, "a:b*?", true),
            (Framework::GoogleTest, "S.a", true),
            (Framework::GoogleTest, "S.a:b", false),
            (Framework::GoogleTest, "S.a*", false),
            (Framework::GoogleTest, "S.a?", false),
            (Framework::GoogleTest, "S.a-b", false),
            (Framework::Catch2, "a, [b] *", true),
            (Framework::Doctest, "a, b", true),
            (Framework::Doctest, "a*", false),
            (Framework::Doctest, "a?", false),
        ] {
            assert_eq!(
                framework.can_run_together(name),
                together,
                "{framework:?} {name}"
            );
        }
        let catch2 = r#"{"test-run":{"test-cases":[
            {"test-info":{"name":"a"},"runs":[],"totals":{"assertions":{"skipped":0}}},
            {"test-info":{"name":"b"},"runs":[],"totals":{"assertions":{"skipped":0}}}],
            "totals":{"test-cases":{"failed":0}}}}"#;
        for name in ["a", "b"] {
            let report = Framework::Catch2
                .parse_report_of(name, Some(catch2), true)
                .unwrap();
            assert_eq!(report.ending, Ending::Done);
        }
        assert!(Framework::Catch2.parse_report("a", Some(catch2)).is_err());
        let doctest = r#"<?xml version="1.0" encoding="UTF-8"?>
<doctest version="2.5.3">
  <TestSuite>
    <TestCase name="a" filename="a.cpp" line="2"><OverallResultsAsserts successes="1" failures="0" test_case_success="true"/></TestCase>
    <TestCase name="b" filename="a.cpp" line="3"><OverallResultsAsserts successes="1" failures="0" test_case_success="true"/></TestCase>
  </TestSuite>
</doctest>"#;
        for name in ["a", "b"] {
            let report = Framework::Doctest
                .parse_report_of(name, Some(doctest), true)
                .unwrap();
            assert_eq!(report.ending, Ending::Done);
        }
        assert!(Framework::Doctest.parse_report("a", Some(doctest)).is_err());
    }

    /// Catch2's list gives each test's place at high verbosity. Its result
    /// gives each failed assertion's place, or a skip, and is an error when
    /// it does not name the test. A run of one skipped test ends with 4,
    /// which is clean (as Catch2 3.16 writes them).
    ///
    /// Mutations:
    /// - drop the place
    /// - miss an assertion in a section
    /// - read a skip as done
    /// - treat an unnamed result as a pass
    /// - treat 4 as a failure
    ///
    /// Each makes this test fail.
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

    /// doctest is listed and run through its XML reporter,
    /// case-sensitively. Its list gives each test's place. A run's result
    /// names every test, with those not requested marked skipped, nested in
    /// test suites. Its own verdict decides, so a failure it expected is
    /// not a failure, and a `WARN` is not a failure either. A failed check,
    /// an exception and a crash each give the place and what happened. A
    /// run that includes more than the requested test, or does not include
    /// it, is an error (as doctest 2.5.3 writes them).
    ///
    /// Mutations:
    /// - match case-insensitively
    /// - read only the top level
    /// - take a skipped test for the requested one
    /// - read the failures when doctest reports the test succeeded
    /// - count a `WARN`
    /// - drop an exception or a crash
    /// - accept a run of two
    /// - treat an unnamed result as a pass
    ///
    /// Each makes this test fail.
    #[test]
    fn doctest_s_list_and_result_are_read() {
        let listing = Framework::Doctest.listing(Path::new("l.xml"));
        assert!(
            listing
                .args
                .contains(&OsString::from("--case-sensitive=true"))
        );
        assert!(listing.args.contains(&OsString::from("--list-test-cases")));
        let list = r#"<?xml version="1.0" encoding="UTF-8"?>
<doctest version="2.5.3">
  <Options case_sensitive="true"/>
  <TestCase name="adds" filename="C:\p\tests\a.cpp" line="3" skipped="false"/>
  <TestCase name="in suite" testsuite="s" filename="C:\p\tests\a.cpp" line="5" skipped="false"/>
  <OverallResultsTestCases unskipped="2"/>
</doctest>"#;
        let found = Framework::Doctest.parse_registrations(list).unwrap();
        let names: Vec<(&str, &str, u32)> = (found.iter())
            .map(|r| (r.name.as_str(), r.file.as_str(), r.line))
            .collect();
        assert_eq!(
            names,
            [
                ("adds", r"C:\p\tests\a.cpp", 3),
                ("in suite", r"C:\p\tests\a.cpp", 5)
            ]
        );
        let result = |cases: &str| {
            format!(
                r#"<?xml version="1.0" encoding="UTF-8"?>
<doctest version="2.5.3">
  <TestSuite>
    <TestCase name="other" filename="a.cpp" line="2" skipped="true"/>
    {cases}
  </TestSuite>
</doctest>"#
            )
        };
        let failed = result(
            r#"<TestCase name="fails" filename="a.cpp" line="4">
      <Expression success="false" type="WARN_EQ" filename="a.cpp" line="5"><Original>w</Original></Expression>
      <SubCase name="one" filename="a.cpp" line="6">
        <Expression success="false" type="CHECK" filename="a.cpp" line="7">
          <Original>x == 3</Original><Expanded>2 == 3</Expanded>
        </Expression>
      </SubCase>
      <Exception crash="false">boom</Exception>
      <Exception crash="true">SIGABRT</Exception>
      <OverallResultsAsserts successes="0" failures="1" test_case_success="false"/>
    </TestCase>"#,
        );
        let report = Framework::Doctest
            .parse_report("fails", Some(&failed))
            .unwrap();
        let failures: Vec<(&str, u32, &str)> = (report.failures.iter())
            .map(|f| (f.file.as_str(), f.line, f.message.as_str()))
            .collect();
        assert_eq!(
            failures,
            [
                ("a.cpp", 7, "CHECK(x == 3) failed: 2 == 3"),
                ("a.cpp", 4, "an exception was thrown: boom"),
                ("a.cpp", 4, "crashed: SIGABRT"),
            ]
        );
        let expected = result(
            r#"<TestCase name="expected" filename="a.cpp" line="4" should_fail="true">
      <Expression success="false" type="CHECK" filename="a.cpp" line="5"/>
      <OverallResultsAsserts successes="0" failures="1" test_case_success="true"/>
    </TestCase>"#,
        );
        let report = Framework::Doctest
            .parse_report("expected", Some(&expected))
            .unwrap();
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        assert!(matches!(report.ending, Ending::Done));
        assert!(Framework::Doctest.ended_cleanly(&report, Some(0)));
        assert!(!Framework::Doctest.ended_cleanly(&report, Some(1)));
        // The requested test was not run (only skipped there), or was run
        // with another test.
        assert!(
            Framework::Doctest
                .parse_report("other", Some(&expected))
                .is_err()
        );
        let two = result(
            r#"<TestCase name="a*" filename="a.cpp" line="4">
      <OverallResultsAsserts test_case_success="true"/>
    </TestCase>
    <TestCase name="abc" filename="a.cpp" line="5">
      <OverallResultsAsserts test_case_success="true"/>
    </TestCase>"#,
        );
        let err = Framework::Doctest
            .parse_report("a*", Some(&two))
            .unwrap_err();
        assert!(err.0.contains("ran more tests than `a*`"), "{err:?}");
    }

    /// A failed doctest test reports why: the messages of `FAIL` and
    /// `FAIL_CHECK`, the exception a check did not expect (once, as that
    /// check's), and, with no check to point at, its time limit or that it
    /// should have failed (as doctest 2.5.3 writes them).
    ///
    /// Mutations:
    /// - leave out a message
    /// - list a check's exception again on its own
    /// - report only that the test failed
    /// - report nothing when there is nothing more to report
    ///
    /// Each makes this test fail.
    #[test]
    fn a_failed_doctest_test_says_why() {
        let report = |case: &str, name: &str| {
            let text =
                format!(r#"<doctest version="2.5.3"><TestSuite>{case}</TestSuite></doctest>"#);
            let report = Framework::Doctest.parse_report(name, Some(&text)).unwrap();
            (report.failures.into_iter())
                .map(|f| (f.line, f.message))
                .collect::<Vec<(u32, String)>>()
        };
        assert_eq!(
            report(
                r#"<TestCase name="t" filename="a.cpp" line="4">
  <Message type="FATAL ERROR" filename="a.cpp" line="5"><Text>
    custom message
  </Text></Message>
  <Message type="WARNING" filename="a.cpp" line="6"><Text>w</Text></Message>
  <Expression success="false" type="CHECK_NOTHROW" filename="a.cpp" line="7">
    <Original>f()</Original><Exception>"unknown exception"</Exception>
  </Expression>
  <OverallResultsAsserts test_case_success="false"/>
</TestCase>"#,
                "t"
            ),
            [
                (5, String::from("custom message")),
                (
                    7,
                    String::from(r#"CHECK_NOTHROW(f()) failed: "unknown exception""#)
                ),
            ]
        );
        assert_eq!(
            report(
                r#"<TestCase name="slow" filename="a.cpp" line="4" timeout="0.05">
  <OverallResultsAsserts test_case_success="false"/>
</TestCase>"#,
                "slow"
            ),
            [(
                4,
                String::from("the test ran past its time limit of 0.05 s")
            )]
        );
        assert_eq!(
            report(
                r#"<TestCase name="should" filename="a.cpp" line="4" should_fail="true">
  <OverallResultsAsserts test_case_success="false"/>
</TestCase>"#,
                "should"
            ),
            [(4, String::from("the test passed, though it should fail"))]
        );
        assert_eq!(
            report(
                r#"<TestCase name="plain" filename="a.cpp" line="4">
  <OverallResultsAsserts test_case_success="false"/>
</TestCase>"#,
                "plain"
            ),
            [(4, String::from("the test failed"))]
        );
    }

    /// A test that wrote no result ended before it could: that is a crash,
    /// never a pass, whatever the framework. A doctest result that gives no
    /// verdict for the test is not a pass either.
    ///
    /// Mutation: read a missing file as a finished test for any framework,
    /// or take doctest's verdict for success when it is not there; this
    /// test fails.
    #[test]
    fn a_result_not_written_or_without_a_verdict_is_no_pass() {
        for framework in [
            Framework::Cuno,
            Framework::GoogleTest,
            Framework::Catch2,
            Framework::Doctest,
        ] {
            let report = framework.parse_report("t", None).unwrap();
            assert!(matches!(report.ending, Ending::Unfinished), "{framework:?}");
        }
        let text = r#"<doctest version="2.5.3"><TestSuite>
  <TestCase name="t" filename="a.cpp" line="4"></TestCase>
</TestSuite></doctest>"#;
        let err = Framework::Doctest
            .parse_report("t", Some(text))
            .unwrap_err();
        assert!(err.0.contains("has no verdict"), "{err:?}");
    }

    /// A doctest name is matched as written, except for `*` and `?`, which
    /// doctest cannot escape: its list separator and escape character are
    /// escaped.
    ///
    /// Mutation: escape nothing, or only one of `,` and `\`; this test
    /// fails.
    #[test]
    fn a_doctest_name_is_escaped_for_its_filter() {
        assert_eq!(doctest_filter(r"a, b\c *?"), r"a\, b\\c *?");
        let running = Framework::Doctest.running("x, y", Path::new("r.xml"));
        assert_eq!(running.args[0], OsString::from(r"--test-case=x\, y"));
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

    /// A disabled GoogleTest test (`DISABLED_`) is requested and runs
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

    /// Catch2's own verdict decides: a failed assertion it expected
    /// (`[!shouldfail]`) is not a failure; a run of another test besides
    /// the requested one is not blamed on it; two names that differ only in
    /// case, which Catch2 cannot distinguish, are refused; a name starting
    /// with `exclude:` is matched as a name; and exit code 4 is clean only
    /// for a skip.
    ///
    /// Mutations:
    /// - count an expected failure
    /// - take a run of several tests as the requested test's own
    /// - list two names that differ in case
    /// - treat `exclude:` as an exclusion
    /// - treat 4, 1 or no exit code as clean after a test that ran
    ///
    /// Each makes this test fail.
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
            crash: None,
        };
        for code in [Some(4), Some(1), None] {
            assert!(!Framework::Catch2.ended_cleanly(&done, code), "{code:?}");
        }
        assert!(Framework::Catch2.ended_cleanly(&done, Some(0)));
    }
}
