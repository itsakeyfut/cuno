//! What differs between test frameworks for the runner: how a test
//! executable is asked for its tests and to run one, and how what it wrote
//! is read (`docs/en/specs/testing.md`, "Policy: A + B"). Every answer is a
//! match with no catch-all, so a framework added is one that answers each.

use std::ffi::OsString;
use std::path::Path;

use crate::record::{self, BadRecord, Registration, Report};

/// The framework a package's `tests/` are written with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Framework {
    /// cuno's own (`cuno/test.h`, `cuno/test.hpp`).
    Cuno,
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
        }
    }

    /// How to run test `name` alone, its result written to `file`.
    pub fn running(self, name: &str, file: &Path) -> Invocation {
        match self {
            Framework::Cuno => Invocation {
                args: vec![OsString::from("--exact"), OsString::from(name)],
                vars: vec![("CUNO_TEST_RESULT", file.as_os_str().to_owned())],
            },
        }
    }

    /// The tests a listing wrote, from the text of its file.
    pub fn parse_registrations(self, text: &str) -> Result<Vec<Registration>, BadRecord> {
        match self {
            Framework::Cuno => record::registrations(text),
        }
    }

    /// What one test reported, from the text of its file, `None` when it
    /// wrote none.
    pub fn parse_report(self, text: Option<&str>) -> Result<Report, BadRecord> {
        match self {
            Framework::Cuno => record::report(text),
        }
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
}
