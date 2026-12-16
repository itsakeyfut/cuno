//! The JUnit report of a run: what `cuno test --junit` writes, one
//! `testsuite` per test executable and one `testcase` per test that ran
//! (`docs/en/specs/testing.md`, "JUnit report").

use std::fmt::Write as _;

/// One test executable's part of the report.
#[derive(Clone, Debug, PartialEq)]
pub struct Suite {
    /// The executable's name, without its extension.
    pub name: String,
    /// The tests that ran, in the order they ended.
    pub cases: Vec<Case>,
    /// Why its tests could not be listed, when they could not: a suite of
    /// no case with one error.
    pub error: Option<String>,
}

/// One test that ran.
#[derive(Clone, Debug, PartialEq)]
pub struct Case {
    /// The test's name.
    pub name: String,
    /// The package it belongs to (`classname`).
    pub class: String,
    /// How long it took, in seconds.
    pub seconds: f64,
    /// How it went.
    pub result: CaseResult,
    /// What it wrote to standard output, kept for a failure alone.
    pub stdout: String,
    /// What it wrote to standard error, kept for a failure alone.
    pub stderr: String,
}

/// How one test went, as JUnit tells it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CaseResult {
    /// It passed, or stopped as it expected to.
    Passed,
    /// It was skipped, for this reason (possibly empty).
    Skipped(String),
    /// A check failed, or cuno could not read its result.
    Failed {
        /// The first line of `details`.
        message: String,
        /// What the terminal shows below the test's name, its output aside.
        details: String,
    },
    /// It ended without reporting a result.
    Errored {
        /// How it ended ("exit code 0xC0000005, access violation").
        kind: String,
        /// cuno's sentence about it.
        message: String,
    },
}

/// The report's XML.
pub fn xml(suites: &[Suite]) -> String {
    let count = |of: &dyn Fn(&CaseResult) -> bool| -> usize {
        suites
            .iter()
            .flat_map(|s| &s.cases)
            .filter(|c| of(&c.result))
            .count()
    };
    let failures = |r: &CaseResult| matches!(r, CaseResult::Failed { .. });
    let errors = |r: &CaseResult| matches!(r, CaseResult::Errored { .. });
    let skipped = |r: &CaseResult| matches!(r, CaseResult::Skipped(_));
    let unlisted = suites.iter().filter(|s| s.error.is_some()).count();
    let tests: usize = suites.iter().map(|s| s.cases.len()).sum();
    let time: f64 = suites
        .iter()
        .flat_map(|s| &s.cases)
        .map(|c| c.seconds)
        .sum();
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    let _ = writeln!(
        out,
        "<testsuites tests=\"{tests}\" failures=\"{}\" errors=\"{}\" skipped=\"{}\" time=\"{time:.3}\">",
        count(&failures),
        count(&errors) + unlisted,
        count(&skipped),
    );
    for suite in suites {
        let in_suite = |of: &dyn Fn(&CaseResult) -> bool| -> usize {
            suite.cases.iter().filter(|c| of(&c.result)).count()
        };
        let suite_time: f64 = suite.cases.iter().map(|c| c.seconds).sum();
        let _ = write!(
            out,
            "  <testsuite name=\"{}\" tests=\"{}\" failures=\"{}\" errors=\"{}\" skipped=\"{}\" time=\"{suite_time:.3}\"",
            attribute(&suite.name),
            suite.cases.len(),
            in_suite(&failures),
            in_suite(&errors) + usize::from(suite.error.is_some()),
            in_suite(&skipped),
        );
        if suite.cases.is_empty() && suite.error.is_none() {
            out.push_str("/>\n");
            continue;
        }
        out.push_str(">\n");
        for case in &suite.cases {
            case_xml(&mut out, case);
        }
        if let Some(error) = &suite.error {
            let _ = writeln!(out, "    <system-err>{}</system-err>", text(error));
        }
        out.push_str("  </testsuite>\n");
    }
    out.push_str("</testsuites>\n");
    out
}

fn case_xml(out: &mut String, case: &Case) {
    let _ = write!(
        out,
        "    <testcase name=\"{}\" classname=\"{}\" time=\"{:.3}\"",
        attribute(&case.name),
        attribute(&case.class),
        case.seconds
    );
    match &case.result {
        CaseResult::Passed => {
            out.push_str("/>\n");
            return;
        }
        CaseResult::Skipped(reason) => {
            let _ = writeln!(
                out,
                ">\n      <skipped message=\"{}\"/>\n    </testcase>",
                attribute(reason)
            );
            return;
        }
        CaseResult::Failed { message, details } => {
            let _ = writeln!(
                out,
                ">\n      <failure message=\"{}\">{}</failure>",
                attribute(message),
                text(details)
            );
        }
        CaseResult::Errored { kind, message } => {
            let _ = writeln!(
                out,
                ">\n      <error type=\"{}\" message=\"{}\"/>",
                attribute(kind),
                attribute(message)
            );
        }
    }
    if !case.stdout.is_empty() {
        let _ = writeln!(out, "      <system-out>{}</system-out>", text(&case.stdout));
    }
    if !case.stderr.is_empty() {
        let _ = writeln!(out, "      <system-err>{}</system-err>", text(&case.stderr));
    }
    out.push_str("    </testcase>\n");
}

/// `s` as XML character data: markup escaped, and each character XML 1.0
/// cannot hold (a control character other than tab, LF and CR) replaced
/// with U+FFFD.
fn text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\t' | '\n' | '\r' => out.push(c),
            c if allowed(c) => out.push(c),
            _ => out.push('\u{FFFD}'),
        }
    }
    out
}

/// `s` as an attribute's value in double quotes: as [`text`], with quotes
/// and line breaks escaped too, so a parser reads them back as written.
fn attribute(s: &str) -> String {
    text(s)
        .replace('"', "&quot;")
        .replace('\t', "&#9;")
        .replace('\n', "&#10;")
        .replace('\r', "&#13;")
}

/// Whether XML 1.0 can hold `c`.
fn allowed(c: char) -> bool {
    matches!(c, '\u{20}'..='\u{D7FF}' | '\u{E000}'..='\u{FFFD}' | '\u{10000}'..)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn case(name: &str, result: CaseResult) -> Case {
        Case {
            name: name.into(),
            class: "calc".into(),
            seconds: 0.25,
            result,
            stdout: String::new(),
            stderr: String::new(),
        }
    }

    /// Each result is its own element, the counts add up per suite and in
    /// all, a failure keeps its output, and markup, quotes, line breaks and
    /// characters XML cannot hold are escaped so the file parses back to
    /// what was written.
    ///
    /// Mutation: drop the failure or error element, count a skip as a
    /// failure, leave `<` or `"` unescaped, or keep a control character;
    /// this test fails.
    #[test]
    fn a_report_holds_each_result_and_parses() {
        let suites = [
            Suite {
                name: "tests-calc".into(),
                cases: vec![
                    case("adds", CaseResult::Passed),
                    Case {
                        stdout: "out <&>\u{1}\n".into(),
                        ..case(
                            "a \"quoted\" <name>",
                            CaseResult::Failed {
                                message: "a.cpp:6: eq(a < b) failed".into(),
                                details: "a.cpp:6: eq(a < b) failed\n  left:  1".into(),
                            },
                        )
                    },
                    case(
                        "crashes",
                        CaseResult::Errored {
                            kind: "exit code 0xC0000005, access violation".into(),
                            message: "the test ended without reporting a result".into(),
                        },
                    ),
                    case("later", CaseResult::Skipped("not yet".into())),
                ],
                error: None,
            },
            Suite {
                name: "tests-broken".into(),
                cases: Vec::new(),
                error: Some("cannot list its tests".into()),
            },
        ];
        let text = xml(&suites);
        let doc = roxmltree::Document::parse(&text).unwrap_or_else(|e| panic!("{e}\n{text}"));
        let root = doc.root_element();
        let attr =
            |n: roxmltree::Node<'_, '_>, k: &str| n.attribute(k).unwrap_or_default().to_owned();
        assert_eq!(
            ["tests", "failures", "errors", "skipped"].map(|k| attr(root, k)),
            ["4", "1", "2", "1"]
        );
        let first = root.children().find(|n| n.is_element()).unwrap();
        assert_eq!(attr(first, "errors"), "1");
        let cases: Vec<roxmltree::Node<'_, '_>> = first
            .children()
            .filter(|n| n.has_tag_name("testcase"))
            .collect();
        assert_eq!(attr(cases[1], "name"), "a \"quoted\" <name>");
        let failure = cases[1]
            .children()
            .find(|n| n.has_tag_name("failure"))
            .unwrap();
        assert_eq!(attr(failure, "message"), "a.cpp:6: eq(a < b) failed");
        assert_eq!(
            failure.text(),
            Some("a.cpp:6: eq(a < b) failed\n  left:  1")
        );
        let out = cases[1]
            .children()
            .find(|n| n.has_tag_name("system-out"))
            .unwrap();
        assert_eq!(out.text(), Some("out <&>\u{FFFD}\n"));
        let error = cases[2]
            .children()
            .find(|n| n.has_tag_name("error"))
            .unwrap();
        assert_eq!(
            attr(error, "type"),
            "exit code 0xC0000005, access violation"
        );
        let skipped = cases[3]
            .children()
            .find(|n| n.has_tag_name("skipped"))
            .unwrap();
        assert_eq!(attr(skipped, "message"), "not yet");
        assert!(cases[0].children().all(|n| !n.is_element()));
        let broken = root.children().filter(|n| n.is_element()).nth(1).unwrap();
        assert_eq!(attr(broken, "errors"), "1");
        assert_eq!(
            broken
                .children()
                .find(|n| n.has_tag_name("system-err"))
                .and_then(|n| n.text()),
            Some("cannot list its tests")
        );
    }
}
