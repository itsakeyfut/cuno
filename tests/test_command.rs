//! `cuno test` on every compiler here: it builds a package's tests, runs them,
//! shows the report, and exits 0 only when every test passed. See
//! docs/en/specs/commands.md, "`cuno test [filter]`", and
//! docs/en/specs/testing.md.
//!
//! The expected paths are each host's as cuno prints them (`target\debug\
//! ...\calc.exe` on Windows, `target/debug/.../calc` on Linux), and so is a
//! crash: an exit code (`0xC0000005`, an access violation) on Windows, a
//! signal (`SIGSEGV`) on Linux.

mod support;

use support::compilers::{Compiler, Language, require};
use support::{Project, assert_compiled_with};

/// The compilers of this system: MSVC and clang-cl are Windows', and GCC
/// is run here on Linux.
const COMPILERS: &[(&str, Compiler)] = &[
    #[cfg(windows)]
    ("msvc", Compiler::Msvc),
    ("clang", Compiler::Clang),
    #[cfg(windows)]
    ("clang-cl", Compiler::ClangCl),
    #[cfg(target_os = "linux")]
    ("gcc", Compiler::Gcc),
    #[cfg(target_os = "macos")]
    ("apple-clang", Compiler::AppleClang),
];

/// `path`, written with `/`, as cuno prints a path on this host.
fn shown(path: &str) -> String {
    path.replace('/', std::path::MAIN_SEPARATOR_STR)
}

fn here(compiler: Compiler) -> bool {
    require(compiler, Language::C, "x.c", "x.exe").is_some()
}

const MANIFEST: &str = "[package]\nname = \"calc\"\nversion = \"0.1.0\"\n";
const MAIN: &str = "int add(int a, int b);\nint main() { return add(1, 2) == 3 ? 0 : 1; }\n";

/// `src/calc.cpp` holding in-source tests: `extra` is added to them, from
/// line 6, which the failure places asserted below count on.
fn calc(extra: &str) -> String {
    format!(
        "#include <cstdio>\n\
         int add(int a, int b) {{ return a + b; }}\n\
         #ifdef CUNO_TEST\n\
         #include <cuno/test.h>\n\
         cuno_test(\"add works\") {{ std::puts(\"from add works\"); cuno_check_eq(add(1, 2), 3); }}\n\
         {extra}\
         #endif\n"
    )
}

const INTEGRATION: &str = "#include <cuno/test.h>\nint add(int, int);\n\
     cuno_test(\"from tests\") { cuno_check_eq(add(1, 1), 2); }\n";

fn project(extra: &str) -> Project {
    Project::new()
        .file("Cuno.toml", MANIFEST)
        .file("src/main.cpp", MAIN)
        .file("src/calc.cpp", &calc(extra))
        .file("tests/adds.cpp", INTEGRATION)
}

/// A package whose tests all pass: both executables run, the report shows
/// each test once, a passing test's output is not shown, and the exit code
/// is 0.
///
/// Mutation: exit with anything but 0 on success, skip the `tests/`
/// executable, or show a passing test's output; this test fails.
#[test]
fn a_passing_package_exits_0() {
    for &(name, compiler) in COMPILERS {
        if !here(compiler) {
            continue;
        }
        let p = project("");
        let run = p.cuno(&["test", "--compiler", name]);
        assert_eq!(run.code, Some(0), "{name}:\n{}", run.stderr);
        let err = run.stderr.replace("\r\n", "\n");
        for line in [
            "test add works ... ok\n",
            "test from tests ... ok\n",
            "test result: ok. 1 passed; 0 failed; 0 skipped; finished in ",
        ] {
            assert!(err.contains(line), "{name}: no {line:?} in\n{err}");
        }
        assert_eq!(err.matches("test add works").count(), 1, "{name}:\n{err}");
        assert!(!err.contains("from add works"), "{name}:\n{err}");
        let exe = shown(&format!(
            "target/debug/test/calc/bin/calc{}",
            std::env::consts::EXE_SUFFIX
        ));
        assert!(err.contains(&format!("Running `{exe}`")), "{name}:\n{err}");
    }
}

/// A test is handed the result file `cuno test` named for it, in a
/// directory named after the run: the names the build's path-length check
/// measured (`cuno_build::pipeline`), handed over by `cuno test`.
///
/// Mutation: give the run another result file name or scratch command
/// than the build's, in `cuno test`; this test fails.
#[test]
fn a_test_writes_where_the_build_measured() {
    let Some(&(name, _)) = COMPILERS.iter().find(|&&(_, c)| here(c)) else {
        return;
    };
    // The second test of the first executable. The directory is the
    // result file's own: the test project's path holds `cuno-test-` too.
    let extra = "cuno_test(\"knows its file\") {\n\
         const char* r = std::getenv(\"CUNO_TEST_RESULT\");\n\
         std::string s = r ? r : \"\";\n\
         std::string end = \"result-0-1.txt\";\n\
         cuno_check(s.size() > end.size() && s.compare(s.size() - end.size(), end.size(), end) == 0);\n\
         std::string dir = s.substr(0, s.size() - end.size() - 1);\n\
         std::string name = dir.substr(dir.find_last_of(\"\\\\/\") + 1);\n\
         cuno_check(name.rfind(\"cuno-test-\", 0) == 0);\n\
         }\n";
    let source = calc(extra).replace(
        "#include <cstdio>\n",
        "#include <cstdio>\n#include <cstdlib>\n#include <string>\n",
    );
    let p = project("").file("src/calc.cpp", &source);
    let run = p.cuno(&["test", "--compiler", name]);
    assert_eq!(run.code, Some(0), "{name}: {}", run.stderr);
    assert!(
        run.stderr.contains("test knows its file ... ok"),
        "{}",
        run.stderr
    );
}

/// A failing test and a crashing one: exit code 1, each reported FAILED
/// with its place, its values and its output, the crash with its exit
/// code on Windows and its signal on Linux, and the other tests still run.
///
/// Mutations:
/// - exit 0 on a failure
/// - trust a crashed test's exit code
/// - drop the name of the crash code or of the signal
/// - count a test killed by a signal as passed
/// - hide a failure's output
///
/// Each of these makes this test fail.
#[test]
fn a_failing_test_exits_1_with_its_output() {
    let extra = "cuno_test(\"add is wrong\") { std::puts(\"said before failing\"); cuno_check_eq(add(2, 2), 5); }\n\
                 cuno_test(\"crashes\") { int *volatile p = nullptr; *p = 1; }\n";
    let crash = if cfg!(windows) {
        "---- crashes ----\nthe test ended without reporting a result (exit code 0xC0000005, access violation)\n"
    } else {
        "---- crashes ----\nthe test ended without reporting a result (killed by signal 11, SIGSEGV)\n"
    };
    for &(name, compiler) in COMPILERS {
        if !here(compiler) {
            continue;
        }
        let p = project(extra);
        let run = p.cuno(&["test", "--compiler", name]);
        assert_eq!(run.code, Some(1), "{name}:\n{}", run.stderr);
        let err = run.stderr.replace("\r\n", "\n");
        for line in [
            "test add works ... ok\n",
            "test add is wrong ... FAILED\n",
            "test crashes ... FAILED\n",
            "---- add is wrong ----\nsrc/calc.cpp:6: eq(add(2, 2), 5) failed\n  left:  4\n  right: 5\nsaid before failing\n",
            crash,
            "test result: FAILED. 1 passed; 2 failed; 0 skipped; finished in ",
            "test from tests ... ok\n",
        ] {
            assert!(err.contains(line), "{name}: no {line:?} in\n{err}");
        }
    }
}

/// The filter applies to every executable, one with no match still shows
/// `running 0 tests`, and `--nocapture` shows a passing test's output.
///
/// Mutation: drop the filter, skip an executable it leaves empty, or ignore
/// `--nocapture`; this test fails.
#[test]
fn the_filter_and_nocapture() {
    for &(name, compiler) in COMPILERS {
        if !here(compiler) {
            continue;
        }
        let p = project("");
        let run = p.cuno(&["test", "--compiler", name, "--nocapture", "works"]);
        assert_eq!(run.code, Some(0), "{name}:\n{}", run.stderr);
        let err = run.stderr.replace("\r\n", "\n");
        assert!(
            err.contains("running 1 test\ntest add works ... ok\nfrom add works\n"),
            "{name}:\n{err}"
        );
        assert!(err.contains("running 0 tests\n"), "{name}:\n{err}");
        assert!(!err.contains("from tests"), "{name}:\n{err}");
    }
}

/// A file under `tests/` that registers no test with cuno, as one written
/// for another framework does, fails the run with its name instead of
/// passing having run nothing, on every compiler; the other executables
/// still run (`testing.md`, "Output").
///
/// Mutation: drop the check; this test fails.
#[test]
fn a_tests_file_with_no_test_fails() {
    for &(name, compiler) in COMPILERS {
        if !here(compiler) {
            continue;
        }
        // Stands in for a GoogleTest file: it uses the package, so it
        // links, and registers nothing with cuno.
        let p = project("").file(
            "tests/calc_test.cpp",
            "int add(int a, int b);\n
             static int registered = add(1, 1);\n",
        );
        let run = p.cuno(&["test", "--compiler", name]);
        assert_eq!(run.code, Some(1), "{name}:\n{}", run.stderr);
        let err = run.stderr.replace("\r\n", "\n");
        for line in [
            "error: `tests/calc_test.cpp` registers no test with cuno\n",
            "help: write its tests with cuno/test.h, or set [test] framework to the one they are written with\n",
            "test add works ... ok\n",
            "test from tests ... ok\n",
        ] {
            assert!(err.contains(line), "{name}: {line:?}\n{err}");
        }
        // Filtered to nothing, the file is still refused.
        let filtered = p.cuno(&["test", "--compiler", name, "works"]);
        assert_eq!(filtered.code, Some(1), "{name}:\n{}", filtered.stderr);
    }
}

/// A test build that does not compile exits 1 and runs nothing, as a
/// failed `cuno build` does (`commands.md`, "`cuno test [filter]`").
///
/// Mutation: run the tests after a failed build, or exit 0; this test
/// fails.
#[test]
fn a_failed_build_exits_1() {
    for &(name, compiler) in COMPILERS {
        if !here(compiler) {
            continue;
        }
        let p = project("cuno_test(\"broken\") { this does not compile; }\n");
        let run = p.cuno(&["test", "--compiler", name]);
        assert_eq!(run.code, Some(1), "{name}:\n{}", run.stderr);
        assert!(
            run.stderr.contains("error: could not compile `calc`"),
            "{name}:\n{}",
            run.stderr
        );
        // No executable listed: nothing ran.
        assert!(!run.stderr.contains("running "), "{name}:\n{}", run.stderr);
    }
}

/// An executable whose tests cannot be listed (here, one name at two
/// places) makes `cuno test` exit 1 although no test failed
/// (`commands.md`, "`cuno test [filter]`").
///
/// Mutation: exit by failed tests alone, ignoring executables that could
/// not be listed; this test fails.
#[test]
fn an_unlisted_executable_exits_1() {
    for &(name, compiler) in COMPILERS {
        if !here(compiler) {
            continue;
        }
        let p = project("").file(
            "src/more.cpp",
            "#ifdef CUNO_TEST\n#include <cuno/test.h>\n\
             cuno_test(\"add works\") {}\n#endif\n",
        );
        let run = p.cuno(&["test", "--compiler", name]);
        assert_eq!(run.code, Some(1), "{name}:\n{}", run.stderr);
        assert!(
            run.stderr
                .contains("error: two tests are named `add works`: "),
            "{name}:\n{}",
            run.stderr
        );
    }
}

/// Tests that declare a crash: a null dereference with no text and an
/// `abort` with its text, alone or amid other output, pass, naming how the
/// process ended, the last declaration counting, and one that skips is
/// skipped; one that stops before declaring, one that ends normally (by
/// returning or by `exit(0)`), one that fails a check first, a `require`
/// that ends it, and an `abort` without the text all fail, each saying why
/// (`testing.md`, "Tests that expect a crash").
///
/// Mutations:
/// - pass a test that ends normally or with exit code 0
/// - ignore the text, or match it only at the start
/// - take a failed check or a `require` for a crash
/// - fail a skip
/// - keep the first declaration
/// - take a stop before the declaration for the expected one
///
/// Each of these makes this test fail.
#[test]
fn a_test_that_expects_a_crash() {
    let crashes = r#"#include <cstdio>
#include <cstdlib>
#include <cuno/test.h>
cuno_test("null") { cuno_expect_crash(""); int *volatile p = nullptr; *p = 1; }
cuno_test("aborts") { cuno_expect_crash("bad state"); std::fputs("bad state\n", stderr); std::abort(); }
cuno_test("aborts otherwise") { cuno_expect_crash("bad state"); std::fputs("something else went wrong\n", stderr); std::abort(); }
cuno_test("returns") { cuno_expect_crash(""); }
cuno_test("exits 0") { cuno_expect_crash(""); std::exit(0); }
cuno_test("fails a check") { cuno_expect_crash(""); cuno_check(false); int *volatile p = nullptr; *p = 1; }
cuno_test("requires") { cuno_expect_crash(""); cuno_require(false); }
cuno_test("says it amid") { cuno_expect_crash("bad state"); std::fputs("first, bad state, then more\n", stderr); std::abort(); }
cuno_test("skips") { cuno_expect_crash(""); cuno_skip("not here"); }
cuno_test("too early") { int *volatile p = nullptr; *p = 1; cuno_expect_crash(""); }
cuno_test("last one counts") { cuno_expect_crash("first"); cuno_expect_crash("second"); std::fputs("second\n", stderr); std::abort(); }
"#;
    let (null, abort) = if cfg!(windows) {
        ("exit code 0xC0000005, access violation", "exit code 3")
    } else {
        (
            "killed by signal 11, SIGSEGV",
            "killed by signal 6, SIGABRT",
        )
    };
    for &(name, compiler) in COMPILERS {
        if !here(compiler) {
            continue;
        }
        let p = project("").file("tests/crashes.cpp", crashes);
        let run = p.cuno(&["test", "--compiler", name]);
        let err = run.stderr.replace("\r\n", "\n");
        assert_eq!(run.code, Some(1), "{name}:\n{err}");
        for line in [
            format!("test null ... ok ({null})\n"),
            format!("test aborts ... ok ({abort})\n"),
            format!("test says it amid ... ok ({abort})\n"),
            format!("test last one counts ... ok ({abort})\n"),
            "test too early ... FAILED\n".to_owned(),
            format!("---- too early ----\nthe test ended without reporting a result ({null})\n"),
            "test skips ... skipped (not here)\n".to_owned(),
            "test aborts otherwise ... FAILED\n".to_owned(),
            "test returns ... FAILED\n".to_owned(),
            "test exits 0 ... FAILED\n".to_owned(),
            "test fails a check ... FAILED\n".to_owned(),
            "test requires ... FAILED\n".to_owned(),
            format!(
                "---- aborts otherwise ----\nthe test ended abnormally ({abort}), but its standard error does not contain `bad state`\n"
            ),
            "---- returns ----\nthe test was expected to crash, but ran to its end\n".to_owned(),
            "---- exits 0 ----\nthe test was expected to crash, but ended with exit code 0\n"
                .to_owned(),
            "---- fails a check ----\ntests/crashes.cpp:9: check(false) failed\n".to_owned(),
            "---- requires ----\ntests/crashes.cpp:10: require(false) failed\n".to_owned(),
            "test result: FAILED. 4 passed; 6 failed; 1 skipped; finished in ".to_owned(),
        ] {
            assert!(err.contains(&line), "{name}: no {line:?} in\n{err}");
        }
    }
}

/// `--junit` writes, once every test has run and though one failed, a
/// JUnit file that parses: one `testsuite` per executable that ran, one
/// `testcase` per test, with a failure's place and values and its output,
/// a crash as an error naming how it ended, and a skip with its reason;
/// a relative path is the current directory's, and the exit code is the
/// tests'. A file that cannot be written is a warning and the exit code
/// stays the tests' (`testing.md`, "JUnit report").
///
/// A failed build leaves no report, an earlier one removed before it.
///
/// Mutations:
/// - drop the failure or the error element
/// - drop a failure's `info` or its standard error
/// - time a test as anything but its own seconds
/// - skip writing when a test failed
/// - resolve the path from the project's root
/// - write no report for an absolute path
/// - fail the run when the file cannot be written
/// - leave an earlier report in place before building
///
/// Each of these makes this test fail.
#[test]
fn junit_reports_every_test() {
    let Some(&(name, _)) = COMPILERS.iter().find(|&&(_, c)| here(c)) else {
        return;
    };
    let extra = "#include <chrono>\n#include <thread>\n\
                 cuno_test(\"add is wrong\") { std::puts(\"said before failing\"); std::fputs(\"to stderr\\n\", stderr); cuno_info(\"why\"); cuno_check_eq(add(2, 2), 5); }\n\
                 cuno_test(\"crashes\") { int *volatile p = nullptr; *p = 1; }\n\
                 cuno_test(\"later\") { cuno_skip(\"not yet\"); }\n\
                 cuno_test(\"waits\") { std::this_thread::sleep_for(std::chrono::milliseconds(300)); }\n";
    let p = project(extra).file("sub/.keep", "");
    let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_cuno"));
    cmd.args(["test", "--compiler", name, "--junit", "report.xml"])
        .current_dir(p.path().join("sub"));
    let run = p.run_command(cmd);
    assert_eq!(run.code, Some(1), "{}", run.stderr);
    let text = std::fs::read_to_string(p.path().join("sub/report.xml"))
        .unwrap_or_else(|e| panic!("{e}\n{}", run.stderr));
    let doc = roxmltree::Document::parse(&text).unwrap_or_else(|e| panic!("{e}\n{text}"));
    let root = doc.root_element();
    assert_eq!(root.tag_name().name(), "testsuites");
    let attr = |n: roxmltree::Node<'_, '_>, k: &str| n.attribute(k).unwrap_or_default().to_owned();
    assert_eq!(
        ["tests", "failures", "errors", "skipped"].map(|k| attr(root, k)),
        ["6", "1", "1", "1"],
        "{text}"
    );
    let suites: Vec<String> = (root.children())
        .filter(|n| n.has_tag_name("testsuite"))
        .map(|n| attr(n, "name"))
        .collect();
    assert_eq!(suites, ["calc", "tests-adds"], "{text}");
    let case = |test: &str| {
        (root.descendants())
            .find(|n| n.has_tag_name("testcase") && n.attribute("name") == Some(test))
            .unwrap_or_else(|| panic!("no {test} in\n{text}"))
    };
    fn child<'a, 'i>(n: roxmltree::Node<'a, 'i>, tag: &str) -> Option<roxmltree::Node<'a, 'i>> {
        n.children().find(|c| c.has_tag_name(tag))
    }
    assert_eq!(attr(case("add works"), "classname"), "calc");
    assert!(
        case("add works").children().all(|n| !n.is_element()),
        "{text}"
    );
    let failure = child(case("add is wrong"), "failure").expect("a failure element");
    assert!(
        failure.text().unwrap_or_default().contains("info: why"),
        "{text}"
    );
    assert!(
        child(case("add is wrong"), "system-err")
            .and_then(|n| n.text())
            .is_some_and(|err| err.contains("to stderr")),
        "{text}"
    );
    // Each test's own time, in seconds.
    let waited: f64 = attr(case("waits"), "time").parse().unwrap();
    assert!((0.3..10.0).contains(&waited), "{waited}\n{text}");
    assert_eq!(
        attr(failure, "message"),
        "src/calc.cpp:8: eq(add(2, 2), 5) failed"
    );
    assert!(
        failure
            .text()
            .unwrap_or_default()
            .contains("  left:  4\n  right: 5"),
        "{text}"
    );
    assert!(
        child(case("add is wrong"), "system-out")
            .and_then(|n| n.text())
            .is_some_and(|out| out.contains("said before failing")),
        "{text}"
    );
    let error = child(case("crashes"), "error").expect("an error element");
    let crash = if cfg!(windows) {
        "exit code 0xC0000005, access violation"
    } else {
        "killed by signal 11, SIGSEGV"
    };
    assert_eq!(attr(error, "type"), crash, "{text}");
    let skipped = child(case("later"), "skipped").expect("a skipped element");
    assert_eq!(attr(skipped, "message"), "not yet");

    // A build that fails leaves no report: the green one of an earlier run
    // is removed before the build, not left looking current.
    let green = p.cuno(&[
        "test",
        "--compiler",
        name,
        "add works",
        "--junit",
        "green.xml",
    ]);
    assert_eq!(green.code, Some(0), "{}", green.stderr);
    assert!(p.path().join("green.xml").is_file());
    std::fs::write(p.path().join("src/broken.cpp"), "this does not compile;\n").unwrap();
    let broken = p.cuno(&["test", "--compiler", name, "--junit", "green.xml"]);
    assert_eq!(broken.code, Some(1), "{}", broken.stderr);
    assert!(!p.path().join("green.xml").exists(), "{}", broken.stderr);
    std::fs::remove_file(p.path().join("src/broken.cpp")).unwrap();

    // A path that cannot be written: a warning, and the tests' exit code.
    let run = p.cuno(&[
        "test",
        "--compiler",
        name,
        "add works",
        "--junit",
        "no/such/dir/r.xml",
    ]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(
        run.stderr
            .contains("warning: cannot write the JUnit report "),
        "{}",
        run.stderr
    );

    // An absolute path is written where it names, outside the current
    // directory, replacing an earlier file there.
    let absolute = p.path().join("sub/absolute.xml");
    std::fs::write(&absolute, "earlier\n").unwrap();
    let run = p.cuno(&[
        "test",
        "--compiler",
        name,
        "add works",
        "--junit",
        absolute.to_str().unwrap(),
    ]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let text = std::fs::read_to_string(&absolute).unwrap();
    assert!(text.contains("<testsuites "), "{text}");
}

/// A package with `[profile.tsan] sanitize = ["thread"]`: on Linux clang
/// and Apple Clang, `cuno test --profile tsan` reports a test whose threads
/// race as failed, ThreadSanitizer's report in its standard error. On
/// Windows every compiler refuses `"thread"` with exit code 3, and
/// `"address"` with `"thread"` is refused as incompatible, naming the
/// profile, whatever the compiler (`docs/en/specs/build.md`, "Sanitizers").
/// GCC is left out: its ThreadSanitizer may stop at start on the kernel a
/// runner has.
///
/// Mutations, and the hosts that catch them:
/// - leave `-fsanitize=thread` out of the compile or the link (Linux,
///   macOS)
/// - let a Windows compiler take `"thread"` (Windows)
/// - let `"address"` and `"thread"` through to the compiler (every host)
#[test]
fn a_thread_sanitizer_profile_reports_a_race() {
    let manifest = |set: &str| {
        format!(
            "[package]\nname = \"racy\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n\
             [profile.tsan]\ninherits = \"dev\"\nsanitize = [{set}]\n"
        )
    };
    let test = "#include <pthread.h>\n#include <cuno/test.h>\n\
                static int counter;\n\
                static void *bump(void *unused) {\n\
                (void)unused;\n\
                for (int i = 0; i < 100000; ++i) counter++;\n\
                return 0;\n\
                }\n\
                cuno_test(\"races\") {\n\
                pthread_t a, b;\n\
                pthread_create(&a, 0, bump, 0);\n\
                pthread_create(&b, 0, bump, 0);\n\
                pthread_join(a, 0);\n\
                pthread_join(b, 0);\n\
                cuno_check(counter > 0);\n\
                }\n";
    let project = |set: &str| {
        Project::new()
            .file("Cuno.toml", &manifest(set))
            .file("src/main.c", "int main(void) { return 0; }\n")
            .file("tests/race.c", test)
    };
    for &(name, compiler) in COMPILERS {
        if !here(compiler) || cfg!(windows) || compiler == Compiler::Gcc {
            continue;
        }
        let run = project("\"thread\"").cuno(&["test", "--profile", "tsan", "--compiler", name]);
        assert_eq!(run.code, Some(1), "{name}:\n{}", run.stderr);
        assert!(
            run.stderr.contains("ThreadSanitizer: data race"),
            "{name}:\n{}",
            run.stderr
        );
    }
    #[cfg(windows)]
    for &(name, compiler) in COMPILERS {
        if !here(compiler) {
            continue;
        }
        let run = project("\"thread\"").cuno(&["test", "--profile", "tsan", "--compiler", name]);
        assert_eq!(run.code, Some(3), "{name}:\n{}", run.stderr);
        assert!(
            run.stderr.contains(&format!(
                "error: {name} does not support `sanitize = [\"thread\"]` in profile `tsan`"
            )) && run.stderr.contains(
                "help: use clang or gcc on Linux, or Apple Clang on macOS, for \"thread\""
            ),
            "{name}:\n{}",
            run.stderr
        );
    }
    // On every system, whatever the compiler.
    for &(name, compiler) in COMPILERS {
        if !here(compiler) {
            continue;
        }
        let run = project("\"address\", \"thread\"").cuno(&[
            "test",
            "--profile",
            "tsan",
            "--compiler",
            name,
        ]);
        assert_eq!(run.code, Some(3), "{name}:\n{}", run.stderr);
        assert!(
            run.stderr.contains(
                "error: `sanitize` in profile `tsan` cannot hold both \"address\" and \"thread\""
            ) && run.stderr.contains(
                "help: use one of them in this profile, and the other in a profile of its own"
            ),
            "{name}:\n{}",
            run.stderr
        );
    }
}

/// A package with `[profile.asan] sanitize = ["address"]`, on every
/// compiler here that has AddressSanitizer: `cuno test --profile asan`
/// runs a test that overflows a heap buffer and one that copies over
/// overlapping ranges (which MSVC reports only with `/Oi`), each stopping
/// as it declared, and
/// `cuno run --profile asan` shows the report with the source's line, the
/// runtime's DLL found and put on `PATH` on Windows. MinGW's GCC and
/// MSVC's `"undefined"` are refused with exit code 3, naming the compiler,
/// the sanitizer and the profile; for GCC's `"address"`, no runtime is
/// reported missing (`build.md`, "Sanitizers").
///
/// `cuno lint`'s compile_commands.json, of the dev profile, refuses the
/// same.
///
/// Mutations:
/// - leave the sanitizer flag out of the compile, or out of the clang and
///   clang-cl link
/// - leave `/Oi` off cl's compile
/// - leave the DLL off `PATH`
/// - let MSVC take `"undefined"`, or MinGW's GCC `"address"`
/// - write compile_commands.json without refusing
/// - look for the runtime for settings the compiler refuses (only the
///   MinGW GCC case notices: MSVC's `"undefined"` never asks for it)
///
/// Each of these makes this test fail.
#[test]
fn a_sanitizer_profile_catches_an_overflow() {
    let manifest = |extra: &str| {
        format!(
            "[package]\nname = \"over\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n\
             [profile.asan]\ninherits = \"dev\"\nsanitize = [{extra}]\n"
        )
    };
    let program = "#include <stdlib.h>\n\
                   int main(int argc, char **argv) {\n\
                   (void)argv;\n\
                   char *p = malloc(8);\n\
                   p[7 + argc] = 1;\n\
                   free(p);\n\
                   return 0;\n\
                   }\n";
    let test = "#include <stdlib.h>\n#include <string.h>\n#include <cuno/test.h>\n\
                cuno_test(\"overflows\") {\n\
                cuno_expect_crash(\"heap-buffer-overflow\");\n\
                volatile int n = 8;\n\
                char *p = malloc(8);\n\
                p[n] = 1;\n\
                free(p);\n\
                }\n\
                cuno_test(\"overlaps\") {\n\
                cuno_expect_crash(\"memcpy-param-overlap\");\n\
                volatile size_t n = 16;\n\
                char *b = malloc(32);\n\
                memset(b, 'x', 32);\n\
                memcpy(b + 4, b, n);\n\
                free(b);\n\
                }\n";
    let project = |extra: &str| {
        Project::new()
            .file("Cuno.toml", &manifest(extra))
            .file("src/main.c", program)
            .file("tests/overflow.c", test)
    };
    for &(name, compiler) in COMPILERS {
        if !here(compiler) {
            continue;
        }
        let p = project("\"address\"");
        let run = p.cuno(&["test", "--profile", "asan", "--compiler", name]);
        assert_eq!(run.code, Some(0), "{name}:\n{}", run.stderr);
        for test in ["overflows", "overlaps"] {
            assert!(
                run.stderr.contains(&format!("test {test} ... ok (")),
                "{name}: {test}\n{}",
                run.stderr
            );
        }
        let run = p.cuno(&["run", "--profile", "asan", "--compiler", name]);
        assert_ne!(run.code, Some(0), "{name}:\n{}", run.stderr);
        let err = run.stderr.replace('\\', "/");
        assert!(
            err.contains("ERROR: AddressSanitizer: heap-buffer-overflow")
                && err.contains("main.c:5"),
            "{name}:\n{err}"
        );
    }
    #[cfg(windows)]
    {
        let refused = [
            ("msvc", Compiler::Msvc, "\"undefined\"", "undefined"),
            ("gcc", Compiler::Gcc, "\"address\"", "address"),
        ];
        for (name, compiler, extra, sanitizer) in refused {
            if !here(compiler) {
                continue;
            }
            let run = project(extra).cuno(&["test", "--profile", "asan", "--compiler", name]);
            assert_eq!(run.code, Some(3), "{name}:\n{}", run.stderr);
            // The refusal alone: no runtime is looked for, so none is
            // reported missing (`docs/en/specs/build.md`, "Sanitizers").
            assert!(
                !run.stderr.contains("found no AddressSanitizer runtime"),
                "{name}:\n{}",
                run.stderr
            );
            // compile_commands.json, which `cuno lint` writes, describes the
            // dev profile and refuses it alike.
            let dev = Project::new()
                .file(
                    "Cuno.toml",
                    &format!(
                        "[package]\nname = \"over\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n\
                         [profile.dev]\nsanitize = [{extra}]\n"
                    ),
                )
                .file("src/main.c", program);
            let lint = dev.cuno(&["lint", "--compiler", name]);
            assert_eq!(lint.code, Some(3), "{name}:\n{}", lint.stderr);
            assert!(
                lint.stderr.contains(&format!(
                    "error: {name} does not support `sanitize = [\"{sanitizer}\"]` in profile `dev`"
                )),
                "{name}:\n{}",
                lint.stderr
            );
            assert!(
                run.stderr.contains(&format!(
                    "error: {name} does not support `sanitize = [\"{sanitizer}\"]` in profile `asan`"
                )),
                "{name}:\n{}",
                run.stderr
            );
        }
        // clang and clang-cl: UndefinedBehaviorSanitizer alone for C++ with
        // the C runtime's DLL is refused, as it does not link; with the
        // static C runtime, or with AddressSanitizer too, it runs; C alone
        // is not refused.
        for name in ["clang", "clang-cl"] {
            let compiler = if name == "clang" {
                Compiler::Clang
            } else {
                Compiler::ClangCl
            };
            if !here(compiler) {
                continue;
            }
            let cxx = |extra: &str| {
                Project::new()
                    .file(
                        "Cuno.toml",
                        &format!(
                            "[package]\nname = \"ub\"\nversion = \"0.1.0\"\n\n{extra}\
                             [profile.ub]\ninherits = \"dev\"\nsanitize = [\"undefined\"]\n\n\
                             [profile.both]\ninherits = \"dev\"\nsanitize = [\"address\", \"undefined\"]\n"
                        ),
                    )
                    .file("src/main.cpp", "#include <string>\nint main() { return std::string(\"a\").size() == 1 ? 0 : 1; }\n")
            };
            let refused = cxx("").cuno(&["run", "--profile", "ub", "--compiler", name]);
            assert_eq!(refused.code, Some(3), "{name}:\n{}", refused.stderr);
            assert!(
                refused.stderr.contains(&format!(
                    "error: {name} cannot link C++ built with `sanitize = [\"undefined\"]` in profile `ub` to the C runtime's DLL"
                )) && refused.stderr.contains(
                    "help: set `runtime = \"static\"` in [build], or add \"address\" to `sanitize`"
                ),
                "{name}:\n{}",
                refused.stderr
            );
            let static_runtime = cxx("[build]\nruntime = \"static\"\n\n").cuno(&[
                "run",
                "--profile",
                "ub",
                "--compiler",
                name,
            ]);
            assert_eq!(
                static_runtime.code,
                Some(0),
                "{name}:\n{}",
                static_runtime.stderr
            );
            let both = cxx("").cuno(&["run", "--profile", "both", "--compiler", name]);
            assert_eq!(both.code, Some(0), "{name}:\n{}", both.stderr);
            let c =
                project("\"undefined\"").cuno(&["build", "--profile", "asan", "--compiler", name]);
            assert_eq!(c.code, Some(0), "{name}:\n{}", c.stderr);
        }
    }
}

/// Under `sanitize = ["undefined"]`, UndefinedBehaviorSanitizer stops the
/// program at its first report: a test that overflows a signed integer
/// fails with the report in its output, and one that expects that report
/// as its crash passes, on every compiler here that has the sanitizer
/// (`build.md`, "Sanitizers"), with LTO as without. Before, the report was
/// printed and the test passed, its output not shown (#1162).
///
/// Mutations, each failing this test:
/// - leave `-fno-sanitize-recover=undefined` out of the compile
/// - leave it out of the link (GCC on Linux, with LTO)
#[test]
fn an_undefined_behaviour_sanitizer_stops_a_test() {
    let p = Project::new()
        .file(
            "Cuno.toml",
            "[package]\nname = \"ub\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n\
             [lib]\nkind = \"static\"\n\n\
             [profile.ub]\ninherits = \"dev\"\nsanitize = [\"undefined\"]\n\n\
             [profile.ublto]\ninherits = \"release\"\nsanitize = [\"undefined\"]\nlto = true\n",
        )
        .file("src/add.c", "int add(int a, int b) { return a + b; }\n")
        .file(
            "tests/add.c",
            "#include <cuno/test.h>\n#include <limits.h>\nint add(int a, int b);\n\
             cuno_test(\"overflows\") { volatile int m = INT_MAX; cuno_check(add(m, 1) != 0); }\n\
             cuno_test(\"expects it\") {\n\
             cuno_expect_crash(\"signed integer overflow\");\n\
             volatile int m = INT_MAX;\n\
             cuno_check(add(m, 1) != 0);\n\
             }\n",
        );
    for &(name, compiler) in COMPILERS {
        // MSVC has no UndefinedBehaviorSanitizer, and MinGW's GCC no
        // runtime for it; both are refused (`a_sanitizer_profile_catches_an_overflow`).
        if !here(compiler)
            || matches!(compiler, Compiler::Msvc)
            || (cfg!(windows) && compiler == Compiler::Gcc)
        {
            continue;
        }
        // With LTO too, where GCC emits the check at link time.
        for profile in ["ub", "ublto"] {
            let run = p.cuno(&["test", "--profile", profile, "--compiler", name]);
            assert_eq!(run.code, Some(1), "{name} {profile}:\n{}", run.stderr);
            assert!(
                run.stderr.contains("test overflows ... FAILED")
                    && run.stderr.contains("test expects it ... ok")
                    && run
                        .stderr
                        .contains("runtime error: signed integer overflow"),
                "{name} {profile}:\n{}",
                run.stderr
            );
        }
    }
}

/// On Linux, a C package that links its path dependency's shared C++
/// library is linked by the C++ driver, so AddressSanitizer reports a
/// `new[]` freed with `delete` inside the library: `cuno run` exits with
/// the report and `cuno test` fails the test that calls it, on clang as on
/// GCC (`build.md`, "Linking"). With clang's C driver the run printed its
/// result and the test passed.
///
/// Mutation: in `plan_dependency`, count a shared library as C++ never;
/// this test fails on clang.
#[cfg(target_os = "linux")]
#[test]
fn a_c_program_reports_an_error_in_a_shared_cxx_library() {
    let p = Project::new()
        .file(
            "shl/Cuno.toml",
            "[package]\nname = \"shl\"\nversion = \"0.1.0\"\ncxx-std = \"c++17\"\n\n\
             [lib]\nkind = \"shared\"\n",
        )
        .file(
            "shl/include/shl.h",
            "#ifdef __cplusplus\nextern \"C\" {\n#endif\nSHL_API int shl_sum(int n);\n\
             #ifdef __cplusplus\n}\n#endif\n",
        )
        .file(
            "shl/src/shl.cpp",
            "#include \"shl.h\"\n\
             extern \"C\" SHL_API int shl_sum(int n) {\n\
             int *v = new int[n];\n\
             for (int i = 0; i < n; i++) v[i] = i;\n\
             int s = v[n - 1];\n\
             delete v;\n\
             return s;\n\
             }\n",
        )
        .file(
            "app/Cuno.toml",
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n\
             [dependencies]\nshl = { path = \"../shl\" }\n\n\
             [profile.asan]\ninherits = \"dev\"\nsanitize = [\"address\"]\n",
        )
        .file(
            "app/src/main.c",
            "#include <stdio.h>\n#include <shl.h>\n\
             int main(void) { printf(\"sum %d\\n\", shl_sum(5)); return 0; }\n",
        )
        .file(
            "app/tests/sums.c",
            "#include <cuno/test.h>\n#include <shl.h>\n\
             cuno_test(\"sums\") { cuno_check_eq(shl_sum(5), 4); }\n",
        );
    let in_app = |args: &[&str]| {
        let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_cuno"));
        cmd.args(args).current_dir(p.path().join("app"));
        p.run_command(cmd)
    };
    for &(name, compiler) in COMPILERS {
        if !here(compiler) {
            continue;
        }
        let run = in_app(&["run", "--profile", "asan", "--compiler", name]);
        assert!(
            run.code != Some(0) && run.stderr.contains("alloc-dealloc-mismatch"),
            "{name}: {:?}\n{}\n{}",
            run.code,
            run.stdout,
            run.stderr
        );
        let test = in_app(&["test", "--profile", "asan", "--compiler", name]);
        assert!(
            test.code != Some(0) && test.stderr.contains("test sums ... FAILED"),
            "{name}: {:?}\n{}",
            test.code,
            test.stderr
        );
    }
}

/// With the debug C runtime (`/MDd`), whose reports otherwise open a
/// window that waits for a click, `abort` and `assert` write to standard
/// error and the test ends at once: the debug runtime's own "abort() has
/// been called" is there to match (`testing.md`, "Tests that expect a
/// crash").
///
/// Mutation: leave the debug runtime's reports where they were (a window
/// opens, nothing reaches standard error); this test fails.
#[cfg(windows)]
#[test]
fn a_crash_under_the_debug_runtime_opens_no_window() {
    let source = r#"#include <cassert>
#include <cstdlib>
#include <cuno/test.h>
cuno_test("abort") { cuno_expect_crash("abort() has been called"); std::abort(); }
cuno_test("assert") { cuno_expect_crash("x == 1"); int x = 0; assert(x == 1); }
"#;
    for (name, compiler) in [("msvc", Compiler::Msvc), ("clang-cl", Compiler::ClangCl)] {
        if !here(compiler) {
            continue;
        }
        let p = Project::new()
            .file(
                "Cuno.toml",
                &format!("{MANIFEST}\n[build.{name}]\nflags = [\"/MDd\"]\n"),
            )
            .file("src/main.cpp", "int main() { return 0; }\n")
            .file("src/t.cpp", source);
        let run = p.cuno(&["test", "--compiler", name]);
        let err = run.stderr.replace("\r\n", "\n");
        assert_eq!(run.code, Some(0), "{name}:\n{err}");
        assert!(
            err.contains("test abort ... ok (exit code 3)\n"),
            "{name}:\n{err}"
        );
        assert!(
            err.contains("test assert ... ok (exit code 3)\n"),
            "{name}:\n{err}"
        );
    }
}

/// A test in a header two sources include is refused when listed, with
/// its place and how to fix it, and the run exits 1; the same header in one
/// source alone runs its test once (`testing.md`, "Common rules").
///
/// Mutation: merge a header's copies into one test, or let `cuno test`
/// succeed past the refusal; this test fails.
#[test]
fn a_test_in_a_header_two_sources_include_is_refused() {
    let header = "#pragma once\n#include <cuno/test.h>\ncuno_test(\"in header\") {}\n";
    for &(name, compiler) in COMPILERS {
        if !here(compiler) {
            continue;
        }
        let twice = project("")
            .file("src/shared.h", header)
            .file("src/one.cpp", "#include \"shared.h\"\n")
            .file("src/two.cpp", "#include \"shared.h\"\n");
        let run = twice.cuno(&["test", "--compiler", name]);
        assert_eq!(run.code, Some(1), "{name}:\n{}", run.stderr);
        let err = run.stderr.replace('\\', "/");
        assert!(
            err.contains("src/shared.h:3 is compiled more than once")
                && err.contains(
                    "help: cuno_test does not support tests in headers; move it into a source file"
                ),
            "{name}:\n{err}"
        );
        assert!(!err.contains("test in header ... ok"), "{name}:\n{err}");

        let once = project("")
            .file("src/shared.h", header)
            .file("src/one.cpp", "#include \"shared.h\"\n");
        let run = once.cuno(&["test", "--compiler", name]);
        assert_eq!(run.code, Some(0), "{name}:\n{}", run.stderr);
        assert_eq!(
            run.stderr.matches("test in header ... ok").count(),
            1,
            "{name}:\n{}",
            run.stderr
        );
    }
}

/// Run from a subdirectory with `--release` and `-q`: the release build's tests
/// run in the project root with the environment cuno was given, no `Running`
/// line is shown, and no directory of results is left behind; without `-q`, the
/// `Running` path is absolute, the executable not being under the current
/// directory (`commands.md`, "`cuno test [filter]`"; `build.md`, "Output
/// directory").
///
/// Mutations:
/// - run the tests elsewhere than the root
/// - hand them another environment
/// - build `dev` whatever the profile
/// - show `Running` under `-q`, or relative to the root
/// - leave the run's directory
///
/// Each of these makes this test fail.
#[test]
fn a_release_run_from_a_subdirectory() {
    let probe = "cuno_test(\"sees its world\") {\n\
                 const char *v = std::getenv(\"CALC_PROBE\");\n\
                 cuno_require(v != nullptr);\n\
                 cuno_check(std::string(v) == \"given\");\n\
                 std::FILE *f = std::fopen(\"Cuno.toml\", \"r\");\n\
                 cuno_check(f != nullptr);\n\
                 if (f) std::fclose(f);\n\
                 }\n";
    for &(name, compiler) in COMPILERS {
        if !here(compiler) {
            continue;
        }
        let p = project(probe).file(
            "src/calc_headers.h",
            "#include <cstdlib>\n#include <string>\n",
        );
        let source = std::fs::read_to_string(p.path().join("src/calc.cpp")).unwrap();
        std::fs::write(
            p.path().join("src/calc.cpp"),
            format!("#include \"calc_headers.h\"\n{source}"),
        )
        .unwrap();
        let run_in_src = |args: &[&str]| {
            let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_cuno"));
            cmd.args(args).current_dir(p.path().join("src"));
            p.run_command_with(cmd, &[("CALC_PROBE", "given")])
        };
        let quiet = run_in_src(&["-q", "test", "--release", "--compiler", name]);
        assert_eq!(quiet.code, Some(0), "{name}:\n{}", quiet.stderr);
        assert!(
            !quiet.stderr.contains("Running"),
            "{name}:\n{}",
            quiet.stderr
        );
        assert!(
            quiet.stderr.contains("test sees its world ... ok"),
            "{name}:\n{}",
            quiet.stderr
        );
        let left: Vec<_> = std::fs::read_dir(p.path().join("target/release/test"))
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(left, [std::ffi::OsString::from("calc")], "{name}");

        let shown = run_in_src(&["test", "--release", "--compiler", name]);
        let exe = p
            .path()
            .join("target")
            .join("release")
            .join("test")
            .join("calc")
            .join("bin")
            .join(format!("calc{}", std::env::consts::EXE_SUFFIX));
        assert!(
            shown
                .stderr
                .contains(&format!("Running `{}`", exe.display())),
            "{name}:\n{}",
            shown.stderr
        );
    }
}

/// Two in-source tests in `calc.c`, written with the C header.
const C_CALC: &str = "#include <cuno/test.h>\n\
     int add(int a, int b) { return a + b; }\n\
     cuno_test(\"adds\") { cuno_check_eq(add(1, 2), 3); }\n\
     cuno_test(\"adds_zero\") { cuno_check_eq(add(0, 0), 0); }\n";

/// Two in-source tests in `calc.cpp`, written in C++.
const CXX_CALC: &str = "int add(int a, int b) { return a + b; }\n\
     #ifdef CUNO_TEST\n\
     #include <cuno/test.h>\n\
     cuno_test(\"adds\") { cuno_check_eq(add(1, 2), 3); }\n\
     cuno_test(\"adds zero\") { cuno_check_eq(add(0, 0), 0); }\n\
     #endif\n";

/// A package's files, as `(path, contents)`.
type Files = &'static [(&'static str, &'static str)];

/// The shapes a package's tests come in: its `lang`, and its files, each
/// with two in-source tests and one under `tests/`.
const SHAPES: [(&str, &str, Files); 3] = [
    (
        "c",
        "c-std = \"c17\"\n",
        &[
            (
                "src/main.c",
                "int add(int a, int b);\nint main(void) { return add(1, 2) == 3 ? 0 : 1; }\n",
            ),
            ("src/calc.c", C_CALC),
            (
                "tests/adds.c",
                "#include <cuno/test.h>\nint add(int a, int b);\ncuno_test(\"adds_from_tests\") { cuno_check_eq(add(1, 1), 2); }\n",
            ),
        ],
    ),
    (
        "c++",
        "",
        &[
            ("src/main.cpp", MAIN),
            ("src/calc.cpp", CXX_CALC),
            ("tests/adds.cpp", INTEGRATION),
        ],
    ),
    (
        "c in c++",
        "",
        &[
            (
                "src/main.cpp",
                "extern \"C\" int add(int a, int b);\nint main() { return add(1, 2) == 3 ? 0 : 1; }\n",
            ),
            ("src/calc.c", C_CALC),
            (
                "tests/adds.cpp",
                "#include <cuno/test.h>\nextern \"C\" int add(int, int);\n\
             cuno_test(\"from tests\") { cuno_check_eq(add(1, 1), 2); }\n",
            ),
        ],
    ),
];

/// The builds tests are run in: the flags `cuno test` is given, and what
/// the manifest adds.
const BUILDS: [(&str, &[&str], &str); 3] = [
    ("dev", &[], ""),
    ("release", &["--release"], ""),
    (
        "release with lto",
        &["--release"],
        "[profile.release]\nlto = true\n",
    ),
];

support::per_compiler! {
    /// Every shape of package, in every build, on every compiler: `cuno test`
    /// runs both in-source tests in the package's executable and the one test
    /// in the `tests/` executable, and says so in the `test result:` lines.
    /// The ways tests have been lost before each have a guard of their own;
    /// this one holds the count through cuno's own flags, `lto` included
    /// (`testing.md`, "Execution").
    ///
    /// Mutations, each failing a test here, naming the shape, build and
    /// compiler: drop the `/include` pragma that keeps a C registration in
    /// `crates/cuno-build/headers/cuno/test.h` (`c, release with lto, msvc`,
    /// in `no_test_is_lost_in_any_build::msvc`); compile the test build without `CUNO_TEST`, with the
    /// assert in `graph::plan` removed (every combination); run only the
    /// first test executable (the `tests/` line missing).
    no_test_is_lost_in_any_build = no_test_is_lost,
    [
        #[cfg(windows)] msvc = Msvc,
        clang = Clang,
        #[cfg(windows)] clang_cl = ClangCl,
        #[cfg(target_os = "linux")] gcc = Gcc,
        #[cfg(target_os = "macos")] apple_clang = AppleClang,
    ]
}

/// [`no_test_is_lost_in_any_build`] on one compiler, when it is here.
fn no_test_is_lost(name: &str, compiler: Compiler) {
    if !here(compiler) {
        return;
    }
    let want = "ok. 2 passed; 0 failed; 0 skipped\nok. 1 passed; 0 failed; 0 skipped\n";
    for (shape, lang, files) in SHAPES {
        for (build, flags, profile) in BUILDS {
            let manifest = format!("{MANIFEST}{lang}{profile}");
            let p = files.iter().fold(
                Project::new().file("Cuno.toml", &manifest),
                |p, (path, text)| p.file(path, text),
            );
            let at = format!("{shape}, {build}, {name}");
            let run = p.cuno(&[&["-q", "test", "--compiler", name][..], flags].concat());
            let err = run.stderr.replace("\r\n", "\n");
            assert_eq!(run.code, Some(0), "{at}:\n{err}");
            assert_compiled_with(p.path(), compiler, &at);
            let results: String = err
                .lines()
                .filter_map(|line| line.strip_prefix("test result: "))
                .map(|line| {
                    let kept = line.split_once("; finished in ").map_or(line, |(k, _)| k);
                    format!("{kept}\n")
                })
                .collect();
            assert_eq!(results, want, "{at}:\n{err}");
        }
    }
}

/// Under the debug C runtime, a C or C++ test that allocates nothing, and
/// whose checks pass, has no leak reported, whether it asks
/// `_CrtDumpMemoryLeaks` during the test or at exit, and a test that leaks
/// 42 bytes has exactly that block reported:
/// the runtime leaves none of its own behind (`docs/en/specs/testing.md`,
/// "Common rules", "Bundled runtime").
///
/// Mutations:
/// - allocate the registration in `cuno_test_register`
/// - allocate it again in C++'s registration
/// - allocate in a check that passes
/// - free the argument copies after the test runs rather than before
///
/// Each of these makes this test fail.
#[cfg(windows)]
#[test]
fn the_runtime_leaves_no_leak_of_its_own() {
    let manifest = "[package]\nname = \"leak\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n\
                    [build.msvc]\nflags = [\"/MDd\"]\n\n\
                    [build.clang-cl]\nflags = [\"/MDd\"]\n";
    let test = "#include <crtdbg.h>\n#include <stdlib.h>\n#include <cuno/test.h>\n\
                cuno_test(\"dumped now\") {\n\
                cuno_check_eq(_CrtDumpMemoryLeaks(), 0);\n\
                }\n\
                cuno_test(\"checked at exit\") {\n\
                _CrtSetDbgFlag(_CRTDBG_ALLOC_MEM_DF | _CRTDBG_LEAK_CHECK_DF);\n\
                cuno_check(1);\n\
                cuno_check_eq(1, 1);\n\
                cuno_check_ne(\"a\", \"b\");\n\
                cuno_check_approx(1.0, 1.0, 0.1);\n\
                cuno_info(\"no leak\");\n\
                }\n\
                cuno_test(\"leaks 42 bytes\") {\n\
                _CrtSetDbgFlag(_CRTDBG_ALLOC_MEM_DF | _CRTDBG_LEAK_CHECK_DF);\n\
                void *p = malloc(42);\n\
                (void)p;\n\
                }\n";
    let p = Project::new()
        .file("Cuno.toml", manifest)
        .file("src/main.c", "int main(void) { return 0; }\n")
        .file("tests/leak.c", test)
        .file(
            "tests/leak_cxx.cpp",
            "#include <crtdbg.h>\n#include <cuno/test.h>\n\
             cuno_test(\"C++ dumped now\") {\n\
             cuno_check_eq(_CrtDumpMemoryLeaks(), 0);\n\
             }\n\
             cuno_test(\"C++ checked at exit\") {\n\
             _CrtSetDbgFlag(_CRTDBG_ALLOC_MEM_DF | _CRTDBG_LEAK_CHECK_DF);\n\
             cuno_check_eq(1, 1);\n\
             }\n",
        );
    for &(name, compiler) in COMPILERS {
        if !matches!(compiler, Compiler::Msvc | Compiler::ClangCl) || !here(compiler) {
            continue;
        }
        let run = p.cuno(&["test", "--compiler", name, "--nocapture"]);
        assert_eq!(run.code, Some(0), "{name}:\n{}", run.stderr);
        for test in ["dumped now", "C++ dumped now"] {
            assert!(
                run.stderr.contains(&format!("test {test} ... ok")),
                "{name}: {test}\n{}",
                run.stderr
            );
        }
        // The one report is the leaking test's, and holds its block alone.
        assert_eq!(
            (
                run.stderr.matches("Detected memory leaks!").count(),
                run.stderr.matches("normal block").count(),
            ),
            (1, 1),
            "{name}:\n{}",
            run.stderr
        );
        assert!(
            run.stderr.contains(" 42 bytes long"),
            "{name}:\n{}",
            run.stderr
        );
    }
}

/// A test that runs past its time limit is stopped and fails, with the
/// limit and how to raise it, while the test beside it passes and the run
/// ends long before the stopped test would have: the test's own process
/// and the one it started through `system`, which holds its output open
/// (`docs/en/specs/testing.md`, "Execution"). `--timeout` sets the limit,
/// `[test] timeout` does when it is not given, and `0` is none.
///
/// Mutation: never stop at the deadline; stop the test but not what it
/// started; ignore `--timeout`, or `[test] timeout`; take `0` as a limit
/// of nothing; this test fails.
#[test]
fn a_test_past_its_time_limit_is_stopped() {
    let test = "#include <stdlib.h>\n#include <cuno/test.h>\n\
                #ifdef _WIN32\n#include <windows.h>\n\
                #define PAUSE(s) Sleep((s) * 1000)\n\
                #define CHILD \"ping -n 4 127.0.0.1 > nul & echo x> grandchild.txt\"\n\
                #else\n#include <unistd.h>\n\
                #define PAUSE(s) sleep(s)\n\
                #define CHILD \"sleep 3; touch grandchild.txt\"\n\
                #endif\n\
                cuno_test(\"sleeps\") { PAUSE(30); }\n\
                cuno_test(\"waits for a child\") { cuno_check(system(CHILD) == 0); }\n\
                cuno_test(\"pauses briefly\") { PAUSE(2); }\n\
                cuno_test(\"quick\") { cuno_check(1); }\n";
    let manifest = |extra: &str| {
        format!("[package]\nname = \"slow\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n{extra}")
    };
    for &(name, compiler) in COMPILERS {
        if !here(compiler) {
            continue;
        }
        let p = Project::new()
            .file("Cuno.toml", &manifest(""))
            .file("src/main.c", "int main(void) { return 0; }\n")
            .file("tests/slow.c", test);
        // Built first, running only the quick test, so the time below is
        // the time limit's and not the compile's, which a slow runner can
        // stretch past the bound.
        let built = p.cuno(&["test", "--compiler", name, "quick"]);
        assert!(
            built.code == Some(0) && built.stderr.contains("test quick ... ok"),
            "{name}:\n{}",
            built.stderr
        );
        let started = std::time::Instant::now();
        let run = p.cuno(&["test", "--compiler", name, "--timeout", "1"]);
        let took = started.elapsed();
        assert_eq!(run.code, Some(1), "{name}:\n{}", run.stderr);
        for line in [
            "test sleeps ... FAILED",
            "test waits for a child ... FAILED",
            "test pauses briefly ... FAILED",
            "test quick ... ok",
            "the test did not finish within 1 second and was stopped",
            "help: raise `timeout` in [test] of Cuno.toml, or pass --timeout <seconds>",
        ] {
            assert!(run.stderr.contains(line), "{name}: {line}\n{}", run.stderr);
        }
        assert!(
            took < std::time::Duration::from_secs(25),
            "{name}: {took:?}\n{}",
            run.stderr
        );
        // The shell `system` started was ended with the test, before it
        // could write its file.
        std::thread::sleep(std::time::Duration::from_secs(5));
        assert!(
            !p.path().join("grandchild.txt").exists(),
            "{name}: what the test started kept running"
        );
        // `[test] timeout` when the option is not given; `0` for none.
        std::fs::write(
            p.path().join("Cuno.toml"),
            manifest("\n[test]\ntimeout = 1\n"),
        )
        .unwrap();
        let run = p.cuno(&["test", "--compiler", name, "pauses"]);
        assert!(
            run.code == Some(1) && run.stderr.contains("test pauses briefly ... FAILED"),
            "{name}:\n{}",
            run.stderr
        );
        let run = p.cuno(&["test", "--compiler", name, "--timeout", "0", "pauses"]);
        assert!(
            run.code == Some(0) && run.stderr.contains("test pauses briefly ... ok"),
            "{name}:\n{}",
            run.stderr
        );
    }
}

/// Ctrl+C stops the tests that are running, though each runs in a process
/// group of its own that the terminal's signal does not reach: cuno ends
/// them before it exits, as a process ended by the signal (130).
///
/// Mutation: do not end the running groups on the signal; this test fails.
#[cfg(unix)]
#[test]
fn an_interrupted_run_stops_its_tests() {
    let p = Project::new()
        .file(
            "Cuno.toml",
            "[package]\nname = \"stuck\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n",
        )
        .file("src/main.c", "int main(void) { return 0; }\n")
        .file(
            "tests/stuck.c",
            "#include <stdio.h>\n#include <unistd.h>\n#include <cuno/test.h>\n\
             cuno_test(\"stuck\") {\n\
             sleep(6);\n\
             FILE *f = fopen(\"late.txt\", \"w\");\n\
             if (f != NULL) { fclose(f); }\n\
             }\n",
        );
    // Built first, by a run that stops the test at once, so that the
    // signal lands while the test runs.
    let build = p.cuno(&["test", "--timeout", "1"]);
    assert_eq!(build.code, Some(1), "{}", build.stderr);
    let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_cuno"));
    cmd.args(["test"]).current_dir(p.path());
    support::hermetic(&mut cmd, std::env::vars_os().map(|(name, _)| name));
    cmd.env("CUNO_HOME", p.home())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    let mut cuno = cmd.spawn().unwrap();
    std::thread::sleep(std::time::Duration::from_secs(3));
    rustix::process::kill_process(
        rustix::process::Pid::from_child(&cuno),
        rustix::process::Signal::INT,
    )
    .unwrap();
    let status = cuno.wait().unwrap();
    assert_eq!(status.code(), Some(130), "{status:?}");
    std::thread::sleep(std::time::Duration::from_secs(6));
    assert!(
        !p.path().join("late.txt").exists(),
        "the test kept running after cuno stopped"
    );
}

/// `cuno test --fail-fast` starts nothing after the first failed test: the
/// rest of its executable are counted as not run, the executables after it
/// do not run, the run says so and exits 1; without it every test runs
/// (`docs/en/specs/testing.md`, "Execution").
///
/// Mutation: ignore `--fail-fast`, or keep running later packages and
/// executables; this test fails.
#[test]
fn fail_fast_stops_at_the_first_failure() {
    let Some(&(name, _)) = COMPILERS.iter().find(|(_, c)| here(*c)) else {
        return;
    };
    let p = Project::new()
        .file(
            "Cuno.toml",
            "[package]\nname = \"ff\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n",
        )
        .file("src/main.c", "int main(void) { return 0; }\n")
        .file(
            "tests/a.c",
            "#include <cuno/test.h>\n\
             cuno_test(\"a fails\") { cuno_check(0); }\n\
             cuno_test(\"a after\") { cuno_check(1); }\n",
        )
        .file(
            "tests/b.c",
            "#include <cuno/test.h>\ncuno_test(\"b runs\") { cuno_check(1); }\n",
        );
    let run = p.cuno(&["test", "--compiler", name, "-j", "1", "--fail-fast"]);
    assert_eq!(run.code, Some(1), "{}", run.stderr);
    for line in [
        "test a fails ... FAILED",
        "0 passed; 1 failed; 0 skipped; 1 not run; finished in",
        "note: stopped at the first failure (--fail-fast); the remaining test executables did not run",
    ] {
        assert!(run.stderr.contains(line), "{line}\n{}", run.stderr);
    }
    assert!(!run.stderr.contains("b runs"), "{}", run.stderr);
    let run = p.cuno(&["test", "--compiler", name, "-j", "1"]);
    assert!(
        run.code == Some(1)
            && run.stderr.contains("test b runs ... ok")
            && run.stderr.contains("test a after ... ok")
            && !run.stderr.contains("note:"),
        "{}",
        run.stderr
    );
    // A failure with nothing after it: no note, as nothing was left.
    let alone = Project::new()
        .file(
            "Cuno.toml",
            "[package]\nname = \"alone\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n",
        )
        .file("src/main.c", "int main(void) { return 0; }\n")
        .file(
            "tests/a.c",
            "#include <cuno/test.h>\ncuno_test(\"only\") { cuno_check(0); }\n",
        );
    let run = alone.cuno(&["test", "--compiler", name, "--fail-fast"]);
    assert!(
        run.code == Some(1) && !run.stderr.contains("note:"),
        "{}",
        run.stderr
    );
    // The packages after it in a workspace do not run either, and the run
    // reports this even though no part of the failing package was left.
    let member = |name: &str, test: &str| {
        (
            format!("{name}/Cuno.toml"),
            format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n"),
            format!("{name}/tests/t.c"),
            format!("#include <cuno/test.h>\ncuno_test(\"{name} test\") {{ {test} }}\n"),
        )
    };
    let mut w = Project::new().file(
        "Cuno.toml",
        "[workspace]\nmembers = [\"first\", \"second\"]\n",
    );
    for (manifest, text, test, source) in [
        member("first", "cuno_check(0);"),
        member("second", "cuno_check(1);"),
    ] {
        let main = manifest.replace("Cuno.toml", "src/main.c");
        w = w
            .file(&manifest, &text)
            .file(&test, &source)
            .file(&main, "int main(void) { return 0; }\n");
    }
    let run = w.cuno(&["test", "--compiler", name, "-j", "1", "--fail-fast"]);
    assert!(
        run.code == Some(1)
            && run.stderr.contains("test first test ... FAILED")
            && !run.stderr.contains("second test")
            && run
                .stderr
                .contains("note: stopped at the first failure (--fail-fast)"),
        "{}",
        run.stderr
    );
}

/// Under `[test] isolation = "batch"`, tests run several to a process: 200
/// passing tests take far fewer processes; a crash in a group fails that
/// test alone, the tests after it still run and pass; a test expecting a
/// crash passes; a hung test is stopped and fails alone; and a test that
/// relies on state another left passes together and fails alone, the
/// documented trade-off (`docs/en/specs/testing.md`, "Execution model:
/// running tests together").
///
/// Mutation: ignore `isolation`; take a crashing group's verdicts; drop
/// the rerun; this test fails.
#[test]
fn batch_runs_tests_several_to_a_process() {
    let Some(&(name, _)) = COMPILERS.iter().find(|(_, c)| here(*c)) else {
        return;
    };
    let mut many = String::from(
        "#define _CRT_SECURE_NO_WARNINGS\n#include <stdio.h>\n#include <cuno/test.h>\n\
         #ifdef _WIN32\n#include <process.h>\n#define PID _getpid()\n\
         #else\n#include <unistd.h>\n#define PID getpid()\n#endif\n\
         static void note_pid(void) {\n\
         char name[64];\n\
         FILE *f;\n\
         snprintf(name, sizeof name, \"pid-%d.txt\", (int)PID);\n\
         f = fopen(name, \"a\");\n\
         if (f != NULL) { fputs(\"x\\n\", f); fclose(f); }\n\
         }\n",
    );
    for i in 0..200 {
        many.push_str(&format!("cuno_test(\"m{i:03}\") {{ note_pid(); }}\n"));
    }
    let state = "#include <cuno/test.h>\n\
                 static int shared;\n\
                 cuno_test(\"s1 sets\") { shared = 1; }\n\
                 cuno_test(\"s2 relies\") { cuno_check_eq(shared, 1); }\n";
    let edges = "#include <stdlib.h>\n#include <cuno/test.h>\n\
                 #ifdef _WIN32\n#include <windows.h>\n#define PAUSE() Sleep(30000)\n\
                 #else\n#include <unistd.h>\n#define PAUSE() sleep(30)\n#endif\n\
                 cuno_test(\"e1 first\") { cuno_check(1); }\n\
                 cuno_test(\"e2 crashes\") { abort(); }\n\
                 cuno_test(\"e3 after the crash\") { cuno_check(1); }\n\
                 cuno_test(\"e4 expects a crash\") { cuno_expect_crash(\"\"); abort(); }\n\
                 cuno_test(\"e5 hangs\") { PAUSE(); }\n\
                 cuno_test(\"e6 last\") { cuno_check(1); }\n";
    let manifest = |isolation: &str| {
        format!(
            "[package]\nname = \"batch\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n\
             [test]\nisolation = \"{isolation}\"\n"
        )
    };
    let p = Project::new()
        .file("Cuno.toml", &manifest("batch"))
        .file("src/main.c", "int main(void) { return 0; }\n")
        .file("tests/many.c", &many)
        .file("tests/state.c", state)
        .file("tests/edges.c", edges);
    let run = p.cuno(&["test", "--compiler", name, "-j", "1", "--timeout", "3"]);
    assert_eq!(run.code, Some(1), "{}", run.stderr);
    for line in [
        "200 passed; 0 failed",
        "test s2 relies ... ok",
        "test e1 first ... ok",
        "test e2 crashes ... FAILED",
        "test e3 after the crash ... ok",
        "test e4 expects a crash ... ok (",
        "test e5 hangs ... FAILED",
        "test e6 last ... ok",
        "4 passed; 2 failed",
    ] {
        assert!(run.stderr.contains(line), "{line}\n{}", run.stderr);
    }
    // A file per process, a line per test in it: 200 tests, one job, in
    // groups of at most 64.
    let (mut processes, mut tests) = (0, 0);
    for entry in std::fs::read_dir(p.path()).unwrap().map(Result::unwrap) {
        if entry.file_name().to_string_lossy().starts_with("pid-") {
            processes += 1;
            tests += std::fs::read_to_string(entry.path())
                .unwrap()
                .lines()
                .count();
        }
    }
    assert_eq!((processes, tests), (4, 200));
    // Alone, the test that relied on another's state fails.
    std::fs::write(p.path().join("Cuno.toml"), manifest("process")).unwrap();
    let run = p.cuno(&["test", "--compiler", name, "relies"]);
    assert!(
        run.code == Some(1) && run.stderr.contains("test s2 relies ... FAILED"),
        "{}",
        run.stderr
    );
}

support::per_compiler! {
    /// A package that defines `WIN32_LEAN_AND_MEAN` itself, as Windows
    /// projects often do, builds its tests with warnings as errors: cuno's
    /// test runtime does not define it again.
    ///
    /// Mutation: define it in `cuno/test_main.c` without `#ifndef`; this
    /// test fails.
    a_package_s_own_win32_lean_and_mean_is_kept = |name: &str, compiler: Compiler| {
        if !here(compiler) {
            return;
        }
        let p = project("").file(
            "Cuno.toml",
            &format!(
                "{MANIFEST}\n[build]\nwarnings-as-errors = true\ndefines = [\"WIN32_LEAN_AND_MEAN\"]\n"
            ),
        );
        let run = p.cuno(&["test", "--compiler", name]);
        assert_eq!(run.code, Some(0), "{name}:\n{}", run.stderr);
    },
    [
        #[cfg(windows)] msvc = Msvc,
        clang = Clang,
        #[cfg(windows)] clang_cl = ClangCl,
        #[cfg(target_os = "linux")] gcc = Gcc,
        #[cfg(target_os = "macos")] apple_clang = AppleClang,
    ]
}

/// The build's steps run below normal, but the test programs `cuno test`
/// runs run at normal priority, so a test that measures time is not slowed
/// by the user's other work (`docs/en/specs/build.md`, "Parallelism and
/// priority").
///
/// Mutation: start a test program at the build's priority; this test
/// fails.
#[test]
#[cfg(windows)]
fn a_test_program_runs_at_normal_priority() {
    cuno_core::priority::raise_to_normal_for_tests();
    if !here(Compiler::Msvc) {
        return;
    }
    let p = Project::new()
        .file("Cuno.toml", MANIFEST)
        .file("src/main.cpp", MAIN)
        .file("src/calc.cpp", "int add(int a, int b) { return a + b; }\n")
        .file(
            "tests/priority.cpp",
            "#include <cuno/test.h>\n#include <windows.h>\n\
             cuno_test(\"normal\") { cuno_check_eq((unsigned long)GetPriorityClass(GetCurrentProcess()), (unsigned long)NORMAL_PRIORITY_CLASS); }\n",
        );
    let run = p.cuno(&["test", "--compiler", "msvc"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
}

/// A `--junit` path that depends on the current drive (`C:x.xml`, or a
/// rooted `/x.xml`) is refused like every path argument, exit 3, before
/// anything is built and with an earlier report left where it is; it is
/// refused before `Cuno.toml` is read, as a command's own argument errors
/// are (`docs/en/specs/testing.md`, "JUnit report").
///
/// Mutations:
/// - resolve `--junit` with `cwd.join` instead of `argument_path`
/// - join a rooted path to the current directory, and resolve only the
///   rest
/// - resolve `--junit` after the settings and dependencies are read
///
/// Each of these makes this test fail.
// A drive-relative path is a Windows thing.
#[cfg(windows)]
#[test]
fn a_drive_relative_junit_path_is_refused() {
    let p = Project::new()
        .file(
            "Cuno.toml",
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\n",
        )
        .file("src/main.cpp", "int main() { return 0; }\n")
        .file("x.xml", "earlier\n");
    // The drive the project is on: its per-drive current directory is the
    // project itself, so a path accepted by mistake lands here. The rooted
    // path names a directory that does not exist, so that it cannot write
    // to the drive's root.
    let drive = p.path().to_string_lossy().chars().next().unwrap();
    let refused = |p: &Project, path: &str| {
        let expected = format!(
            "error: the path is `{path}`, which depends on the current drive\n\
             help: write an absolute path, or a path relative to the current directory\n"
        );
        p.cuno(&["test", "--junit", path]).assert(3, "", &expected);
    };
    for path in [
        format!("{drive}:x.xml"),
        "/cuno-no-such-dir/x.xml".to_owned(),
    ] {
        refused(&p, &path);
        assert!(
            !p.path().join("target").exists(),
            "{path}: nothing was built"
        );
        assert_eq!(
            std::fs::read_to_string(p.path().join("x.xml")).unwrap(),
            "earlier\n",
            "{path}"
        );
    }
    // A broken Cuno.toml is not read first.
    std::fs::write(p.path().join("Cuno.toml"), "[package\n").unwrap();
    refused(&p, &format!("{drive}:x.xml"));
}
