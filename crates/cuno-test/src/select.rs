//! Which tests of one executable cuno runs. Registrations are distinguished
//! by name and place, and places are compared through the file system
//! rather than by how the compiler spelled them. An executable made from
//! `tests/` runs only the tests placed under `tests/`, and only those the
//! filter selects. See `docs/en/specs/testing.md`, "Common rules" and
//! "Execution".

use std::fmt;
use std::path::Path;

use cuno_core::NameCase;
use cuno_core::paths::{self, Place};

use crate::record::Registration;

/// Why an executable's list cannot be used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ListError {
    /// One name at two places.
    SameName {
        /// The name.
        name: String,
        /// The two places, as shown (`src/a.cpp:3`).
        places: [String; 2],
    },
    /// A test registered more than once from one place by one translation
    /// unit, in a record that numbers its unit. Only the C++20 API, which
    /// cuno no longer ships, wrote such records; the record's fields stay
    /// for one release (`docs/en/specs/testing.md`, "Contract between cuno
    /// and test executables").
    RegisteredTwice {
        /// The name.
        name: String,
        /// Its place, as shown.
        place: String,
    },
    /// A macro-API test registered more than once from one place, because
    /// it is in a header that several files include.
    InHeader {
        /// The name.
        name: String,
        /// Its place, as shown.
        place: String,
    },
    /// A file under `tests/` that registers no test with cuno, such as one
    /// written for another framework, which would otherwise pass having run
    /// nothing.
    NoTest {
        /// The file, as shown.
        file: String,
    },
}

impl fmt::Display for ListError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ListError::SameName { name, places } => write!(
                f,
                "two tests are named `{name}`: {} and {}",
                places[0], places[1]
            ),
            ListError::RegisteredTwice { name, place } => {
                write!(f, "test `{name}` is registered more than once from {place}")
            }
            ListError::InHeader { name, place } => {
                write!(f, "the test `{name}` at {place} is compiled more than once")
            }
            ListError::NoTest { file } => write!(f, "`{file}` registers no test with cuno"),
        }
    }
}

impl ListError {
    /// How to fix it, for a `help:` line.
    pub fn help(&self) -> &'static str {
        match self {
            ListError::SameName { .. } => "give one of them another name",
            ListError::RegisteredTwice { .. } => {
                "give each registration its own name, such as with the loop's index"
            }
            ListError::InHeader { .. } => {
                "cuno_test does not support tests in headers; move it into a source file"
            }
            ListError::NoTest { .. } => {
                "write its tests with cuno/test.h, or set [test] framework to the one they are written with"
            }
        }
    }
}

/// `file` relative to `root` with `/` separators when it is under `root`,
/// as messages show a place; otherwise as spelled.
pub fn shown(file: &str, root: &Path, case: NameCase) -> String {
    match paths::relative(Path::new(file), root, case) {
        Some(relative) => relative
            .components()
            .map(|c| c.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/"),
        None => file.to_owned(),
    }
}

/// Whether `file` itself registers one of `registrations`, as a `tests/`
/// file must (a helper under `tests/` linked in does not count).
pub fn registers(registrations: &[Registration], file: &Path, case: NameCase) -> bool {
    let file = Place::of(file, case);
    (registrations.iter()).any(|r| Place::of(Path::new(&r.file), case).same(&file))
}

/// The names to run, in the order first registered: every test of
/// `registrations` whose name contains `filter`. For an executable made
/// from `tests_file`, a file under `tests/`, only the tests placed under
/// `root`'s `tests_dir` (the name the build gives that directory) are
/// included. A `tests_file` that registers no test itself, before the
/// filter is applied, is an error whatever its helpers register, unless it
/// `may_be_empty`: it is one of two executables built from the file, and
/// the other may hold its tests (`testing.md`, "Output", "Requirements for
/// B").
pub fn tests_to_run(
    registrations: &[Registration],
    tests_file: Option<&Path>,
    may_be_empty: bool,
    filter: Option<&str>,
    root: &Path,
    tests_dir: &str,
    case: NameCase,
) -> Result<Vec<String>, ListError> {
    let place = |r: &Registration| (Place::of(Path::new(&r.file), case), r.line);
    let at = |r: &Registration| format!("{}:{}", shown(&r.file, root, case), r.line);
    let tests_place = Place::of(&root.join(tests_dir), case);
    let mut names: Vec<String> = Vec::new();
    for (i, r) in registrations.iter().enumerate() {
        let earlier = &registrations[..i];
        let Some(first) = earlier.iter().find(|e| e.name == r.name) else {
            names.push(r.name.clone());
            continue;
        };
        let (a, b) = (place(first), place(r));
        if !(a.0.same(&b.0) && a.1 == b.1) {
            return Err(ListError::SameName {
                name: r.name.clone(),
                places: [at(first), at(r)],
            });
        }
        // One place twice from one numbered unit: the later one would never
        // run. Only the retired C++20 API numbered its units; the macro API
        // writes 0.
        if r.unit != 0 && earlier.iter().any(|e| e.name == r.name && e.unit == r.unit) {
            return Err(ListError::RegisteredTwice {
                name: r.name.clone(),
                place: at(r),
            });
        }
        // The macro API does not support a test in a header, and the error
        // says so.
        if first.macro_api || r.macro_api {
            return Err(ListError::InHeader {
                name: r.name.clone(),
                place: at(r),
            });
        }
    }
    let placed: Vec<String> = names
        .into_iter()
        .filter(|name| {
            let r = registrations
                .iter()
                .find(|r| &r.name == name)
                .expect("a name comes from a registration");
            tests_file.is_none() || Place::of(Path::new(&r.file), case).within(&tests_place)
        })
        .collect();
    // The file itself must register a test: a helper under `tests/` that
    // registers one is linked into every such executable, and would hide a
    // file that registers none (one written for another framework).
    if let Some(file) = tests_file
        && !may_be_empty
        && !registers(registrations, file, case)
    {
        return Err(ListError::NoTest {
            file: shown(&file.to_string_lossy(), root, case),
        });
    }
    Ok(placed
        .into_iter()
        .filter(|name| filter.is_none_or(|f| name.contains(f)))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A registration. A record of the retired C++20 API comes from its own
    /// translation unit, as a header's copies did; a macro record reports
    /// no unit.
    fn registration(name: &str, file: &str, line: u32, macro_api: bool) -> Registration {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);
        let unit = if macro_api {
            0
        } else {
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        };
        in_unit(name, file, line, macro_api, unit)
    }

    fn in_unit(name: &str, file: &str, line: u32, macro_api: bool, unit: u32) -> Registration {
        Registration {
            name: name.into(),
            file: file.into(),
            line,
            macro_api,
            unit,
        }
    }

    /// One translation unit registering one name from one place twice is a
    /// repeated registration, refused with the place. The same pair from
    /// different units is a header's copies, which count as one test, even
    /// when a third copy repeats in its own unit.
    ///
    /// Mutation: compare without the unit, compare only with the first
    /// registration of the name, or merge as before; this test fails.
    #[test]
    fn one_unit_registering_one_place_twice_is_an_error() {
        let root = Path::new(ROOT);
        let twice = [
            in_unit("same", "C:/p/src/loop.cpp", 3, false, 1),
            in_unit("same", "C:/p/src/loop.cpp", 3, false, 1),
        ];
        let err = tests_to_run(&twice, None, false, None, root, "tests", CASE).unwrap_err();
        assert_eq!(
            err.to_string(),
            "test `same` is registered more than once from src/loop.cpp:3"
        );
        assert_eq!(
            err.help(),
            "give each registration its own name, such as with the loop's index"
        );

        let copies = [
            in_unit("shared", "C:/p/src/h.hpp", 3, false, 1),
            in_unit("shared", "C:/p/src/h.hpp", 3, false, 2),
        ];
        assert_eq!(
            tests_to_run(&copies, None, false, None, root, "tests", CASE).unwrap(),
            ["shared"]
        );
        let again_in_the_second = [
            in_unit("shared", "C:/p/src/h.hpp", 3, false, 1),
            in_unit("shared", "C:/p/src/h.hpp", 3, false, 2),
            in_unit("shared", "C:/p/src/h.hpp", 3, false, 2),
        ];
        assert!(matches!(
            tests_to_run(&again_in_the_second, None, false, None, root, "tests", CASE),
            Err(ListError::RegisteredTwice { .. })
        ));
    }

    const ROOT: &str = "C:/p";
    const CASE: NameCase = NameCase::Insensitive;

    /// A test registered by several files from one place is one test,
    /// however its file is spelled; one name at two places is an error
    /// naming both (`testing.md`, "Common rules").
    ///
    /// Mutation: compare files as spelled, keep a duplicate, or ignore a
    /// second place; this test fails.
    #[test]
    fn a_test_is_its_name_and_place() {
        let list = [
            registration("shared", "C:/p/src/util.h", 4, false),
            registration("shared", "C:/p/tests/../src/UTIL.h", 4, false),
            registration("own", "C:/p/src/a.cpp", 9, false),
        ];
        assert_eq!(
            tests_to_run(&list, None, false, None, Path::new(ROOT), "tests", CASE).unwrap(),
            ["shared", "own"]
        );
        let clash = [
            registration("same", "C:/p/src/a.cpp", 2, false),
            registration("same", "C:/p/src/b.cpp", 3, false),
        ];
        let err =
            tests_to_run(&clash, None, false, None, Path::new(ROOT), "tests", CASE).unwrap_err();
        assert_eq!(
            err.to_string(),
            "two tests are named `same`: src/a.cpp:2 and src/b.cpp:3"
        );
        assert_eq!(err.help(), "give one of them another name");
    }

    /// A macro-API test registered twice from one place is in a header,
    /// which that API does not support.
    ///
    /// Mutation: merge macro registrations as the retired C++20 API's were;
    /// this test fails.
    #[test]
    fn a_macro_test_in_a_header_is_an_error() {
        let list = [
            registration("in_header", "C:/p/src/h.h", 2, true),
            registration("in_header", "C:/p/src/h.h", 2, true),
        ];
        let err =
            tests_to_run(&list, None, false, None, Path::new(ROOT), "tests", CASE).unwrap_err();
        assert_eq!(
            err.to_string(),
            "the test `in_header` at src/h.h:2 is compiled more than once"
        );
        assert!(
            err.help()
                .starts_with("cuno_test does not support tests in headers")
        );
    }

    /// An executable made from `tests/` runs only the tests placed under
    /// `tests/`, so the in-source tests it also holds run once, from the
    /// in-source tests' executable (`testing.md`, "Execution").
    ///
    /// Mutation: run every registration from a `tests/` executable, compare
    /// the place as spelled, or ignore the directory name given; this test
    /// fails.
    #[test]
    fn a_tests_executable_runs_its_own_tests() {
        let list = [
            registration("adds", "C:/p/Tests/adds.cpp", 3, false),
            registration("in source", "C:/p/src/calc.cpp", 7, false),
            registration("helper", "C:/p/tests/common/h.cpp", 1, false),
        ];
        assert_eq!(
            tests_to_run(
                &list,
                Some(Path::new("C:/p/tests/adds.cpp")),
                false,
                None,
                Path::new(ROOT),
                "tests",
                CASE
            )
            .unwrap(),
            ["adds", "helper"]
        );
        assert_eq!(
            tests_to_run(&list, None, false, None, Path::new(ROOT), "tests", CASE).unwrap(),
            ["adds", "in source", "helper"]
        );
        // The directory is the one the build names, not `tests` by itself
        // (here `src`, so the executable's own file is one under it).
        assert_eq!(
            tests_to_run(
                &list,
                Some(Path::new("C:/p/src/calc.cpp")),
                false,
                None,
                Path::new(ROOT),
                "src",
                CASE
            )
            .unwrap(),
            ["in source"]
        );
    }

    /// A file under `tests/` that places no test, counted before the
    /// filter, is an error naming the file. A filter that leaves no test is
    /// not an error, and neither is a sources executable with no tests
    /// (`testing.md`, "Output").
    ///
    /// Mutations:
    /// - count after the filter
    /// - check the sources executable too
    /// - count a helper's test as the file's own
    /// - compare the file as spelled
    /// - show it without the host's case
    /// - let it pass
    ///
    /// Each makes this test fail.
    #[test]
    fn a_tests_file_with_no_test_is_refused() {
        let root = Path::new(ROOT);
        let file = Path::new("C:/p/tests/calc_test.cpp");
        let in_source = [registration("in source", "C:/p/src/calc.cpp", 7, false)];
        for list in [&in_source[..], &[][..]] {
            let err = tests_to_run(list, Some(file), false, None, root, "tests", CASE).unwrap_err();
            assert_eq!(
                err,
                ListError::NoTest {
                    file: "tests/calc_test.cpp".to_owned()
                }
            );
            assert_eq!(
                err.to_string(),
                "`tests/calc_test.cpp` registers no test with cuno"
            );
            assert!(
                err.help()
                    .contains("set [test] framework to the one they are written with")
            );
        }
        // A helper's test does not stand in for the file's own.
        let helper_only = [registration("h", "C:/p/tests/common/h.cpp", 1, false)];
        assert!(matches!(
            tests_to_run(&helper_only, Some(file), false, None, root, "tests", CASE),
            Err(ListError::NoTest { .. })
        ));
        // Spelled in another case on a case-insensitive host, it is the same
        // file, and shown relative to the root.
        let spelled = Path::new("C:/P/Tests/Calc_Test.cpp");
        assert_eq!(
            tests_to_run(
                &helper_only,
                Some(spelled),
                false,
                None,
                root,
                "tests",
                CASE
            )
            .unwrap_err(),
            ListError::NoTest {
                file: "Tests/Calc_Test.cpp".to_owned()
            }
        );
        let own = [registration("adds", "C:/p/Tests/calc_test.cpp", 3, false)];
        assert!(tests_to_run(&own, Some(file), false, None, root, "tests", CASE).is_ok());
        let placed = [registration("adds", "C:/p/tests/calc_test.cpp", 3, false)];
        assert_eq!(
            tests_to_run(
                &placed,
                Some(file),
                false,
                Some("nothing matches"),
                root,
                "tests",
                CASE
            ),
            Ok(Vec::<String>::new())
        );
        assert_eq!(
            tests_to_run(&[], None, false, None, root, "tests", CASE),
            Ok(Vec::<String>::new())
        );
    }

    /// The filter keeps the names containing it.
    ///
    /// Mutation: ignore the filter, or match whole names only; this test
    /// fails.
    #[test]
    fn the_filter_keeps_names_containing_it() {
        let list = [
            registration("add works", "C:/p/src/a.cpp", 1, false),
            registration("parse", "C:/p/src/a.cpp", 2, false),
        ];
        assert_eq!(
            tests_to_run(
                &list,
                None,
                false,
                Some("add"),
                Path::new(ROOT),
                "tests",
                CASE
            )
            .unwrap(),
            ["add works"]
        );
    }

    /// A place is a file and a line: the same name in the same file at
    /// another line, or at the same line of another file, is two tests. A
    /// pair in which only one came through the macro API is still refused
    /// as compiled twice, with the full help.
    ///
    /// Mutation: compare files only or lines only, require both
    /// registrations to be macro ones, or cut the help short; this test
    /// fails.
    #[test]
    fn a_place_is_a_file_and_a_line() {
        let root = Path::new(ROOT);
        let lines = [
            registration("x", "C:/p/src/a.cpp", 1, false),
            registration("x", "C:/p/src/a.cpp", 2, false),
        ];
        assert!(matches!(
            tests_to_run(&lines, None, false, None, root, "tests", CASE),
            Err(ListError::SameName { .. })
        ));
        let files = [
            registration("x", "C:/p/src/a.cpp", 1, false),
            registration("x", "C:/p/src/b.cpp", 1, false),
        ];
        assert!(matches!(
            tests_to_run(&files, None, false, None, root, "tests", CASE),
            Err(ListError::SameName { .. })
        ));
        let mixed = [
            registration("x", "C:/p/src/h.h", 1, false),
            registration("x", "C:/p/src/h.h", 1, true),
        ];
        let err = tests_to_run(&mixed, None, false, None, root, "tests", CASE).unwrap_err();
        assert_eq!(
            err.help(),
            "cuno_test does not support tests in headers; move it into a source file"
        );
    }

    /// A place outside the root is shown as the compiler spelled it.
    ///
    /// Mutation: show nothing, or a path relative to somewhere else; this
    /// test fails.
    #[test]
    fn a_place_outside_the_root_is_shown_as_spelled() {
        assert_eq!(
            shown("D:/other/x.cpp", Path::new(ROOT), CASE),
            "D:/other/x.cpp"
        );
        assert_eq!(shown("C:/p/src/x.cpp", Path::new(ROOT), CASE), "src/x.cpp");
    }
}
