//! `cuno test` running GoogleTest, Catch2 and doctest suites: the framework fetched
//! through its recipe and linked into the test build alone, each test of
//! `tests/` listed and run on its own through the framework's interface,
//! and the package's in-source tests still cuno's own
//! (`docs/en/specs/testing.md`, "Requirements for B").
//!
//! Each fetches its framework and builds it with CMake, about a minute a
//! compiler, so CI runs the host's compiler alone; the others are
//! `--ignored`, run by hand.

mod support;

use std::process::Command;

use support::compilers::{Compiler, Language, require};
use support::{Project, Run};

/// The framework, its value of `[test] framework`, and a suite of four
/// tests: one passing, one failing at line 6, one crashing and a fourth
/// with its verdict (skipped, or a failure the framework expected), with
/// their full names, and the counts the run ends with.
struct Suite {
    framework: &'static str,
    source: &'static str,
    passes: &'static str,
    fails: &'static str,
    crashes: &'static str,
    fourth: (&'static str, &'static str),
    counts: &'static str,
}

const GOOGLETEST: Suite = Suite {
    framework: "googletest",
    source: "#include <gtest/gtest.h>\n#include <calc.h>\n#include <cstdlib>\n\n\
             TEST(Calc, Adds) { EXPECT_EQ(add(1, 2), 3); }\n\
             TEST(Calc, Fails) { EXPECT_EQ(add(1, 1), 3); }\n\
             TEST(Calc, Crashes) { std::abort(); }\n\
             TEST(Calc, Later) { GTEST_SKIP() << \"not yet\"; }\n",
    passes: "Calc.Adds",
    fails: "Calc.Fails",
    crashes: "Calc.Crashes",
    fourth: ("Calc.Later", "skipped"),
    counts: "1 passed; 2 failed; 1 skipped",
};

const CATCH2: Suite = Suite {
    framework: "catch2",
    source: "#include <catch2/catch_test_macros.hpp>\n#include <calc.h>\n#include <cstdlib>\n\n\
             TEST_CASE(\"add, of two\") { REQUIRE(add(1, 2) == 3); }\n\
             TEST_CASE(\"add [wrongly]\") { REQUIRE(add(1, 1) == 3); }\n\
             TEST_CASE(\"crashes\") { std::abort(); }\n\
             TEST_CASE(\"later\") { SKIP(\"not yet\"); }\n",
    passes: "add, of two",
    fails: "add [wrongly]",
    crashes: "crashes",
    fourth: ("later", "skipped"),
    counts: "1 passed; 2 failed; 1 skipped",
};

/// doctest has no skip at run time; its fourth fails as it says it will.
/// The passing test's name holds a wildcard, which matches it alone.
const DOCTEST: Suite = Suite {
    framework: "doctest",
    source: "#include <doctest/doctest.h>\n#include <calc.h>\n#include <cstdlib>\n\n\
             TEST_CASE(\"add, of two *\") { CHECK(add(1, 2) == 3); }\n\
             TEST_CASE(\"add wrongly\") { CHECK(add(1, 1) == 3); }\n\
             TEST_CASE(\"crashes\") { std::abort(); }\n\
             TEST_CASE(\"fails as expected\" * doctest::should_fail()) { CHECK(add(1, 1) == 3); }\n",
    passes: "add, of two *",
    fails: "add wrongly",
    crashes: "crashes",
    fourth: ("fails as expected", "ok"),
    counts: "2 passed; 2 failed; 0 skipped",
};

/// A library `calc` whose body holds an in-source test of cuno's own, and
/// whose `tests/calc.cpp` is `suite`'s, with `[test] framework` its
/// framework and a program `src/main.cpp`.
fn project(suite: &Suite) -> Project {
    Project::new()
        .file(
            "Cuno.toml",
            &format!(
                "[package]\nname = \"calc\"\nversion = \"0.1.0\"\n\n[lib]\n\n\
                 [test]\nframework = \"{}\"\n",
                suite.framework
            ),
        )
        .file("include/calc.h", "#pragma once\nint add(int a, int b);\n")
        .file(
            "src/calc.cpp",
            "#include <calc.h>\n#ifdef CUNO_TEST\n#include <cuno/test.h>\n\
             cuno_test(\"in source\") { cuno_check_eq(add(2, 2), 4); }\n#endif\n\
             int add(int a, int b) { return a + b; }\n",
        )
        .file("src/main.cpp", "int main() { return 0; }\n")
        // cuno's tests beside the framework's, in the same file and alone in
        // another; and a file of neither.
        .file(
            "tests/calc.cpp",
            &format!(
                "{}#include <cuno/test.h>\ncuno_test(\"cuno beside\") {{ cuno_check_eq(add(1, 1), 3); }}\n",
                suite.source
            ),
        )
        .file(
            "tests/alone.cpp",
            "#include <calc.h>\n#include <cuno/test.h>\n\
             cuno_test(\"cuno alone\") { cuno_check_eq(add(2, 3), 5); }\n",
        )
        .file("tests/empty.cpp", "int unused() { return 0; }\n")
}

fn cuno(p: &Project, args: &[&str]) -> Run {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_cuno"));
    cmd.args(args).current_dir(p.path());
    p.run_command(cmd)
}

/// `suite` under `cuno test` with `compiler`, if it is here.
///
/// Mutations:
/// - list or run through cuno's `--list` and `--exact`
/// - run every test in one process
/// - link cuno's runtime with its `main` into a `tests/` executable
/// - leave the registrations out of it
/// - read a skip as done
/// - drop a failure's place
/// - take a filter that ran nothing for a pass
/// - leave the framework out of `cuno check --tests`
/// - give the program's build its headers
/// - build no cuno executable beside the framework's
/// - refuse a file with cuno's tests alone
/// - accept a file of neither
/// - leave doctest's main or its implementation out of either executable
///
/// Each of these makes this test fail.
fn run(suite: &Suite, name: &str, compiler: Compiler) {
    if require(compiler, Language::Cxx, "x.cpp", "x.exe").is_none() {
        return;
    }
    let p = project(suite);
    // `cuno metadata` names both executables of a `tests/` file, as the
    // build makes them.
    let metadata = cuno(&p, &["metadata"]);
    assert!(
        metadata.stdout.contains("tests-calc-cuno"),
        "{}",
        metadata.stdout
    );
    // A check of the tests, first, builds the framework to compile them
    // against.
    let check = cuno(&p, &["check", "--tests", "--compiler", name]);
    assert_eq!(check.code, Some(0), "{}", check.stderr);
    let run = cuno(&p, &["test", "--compiler", name]);
    let out = run.stderr.replace('\\', "/");
    assert_eq!(run.code, Some(1), "{out}");
    // The in-source test, under cuno's runtime.
    assert!(out.contains("test in source ... ok"), "{out}");
    for (test, verdict) in [
        (suite.passes, "ok"),
        (suite.fails, "FAILED"),
        (suite.crashes, "FAILED"),
        suite.fourth,
    ] {
        assert!(
            out.contains(&format!("test {test} ... {verdict}")),
            "{test}: {out}"
        );
    }
    assert!(out.contains("tests/calc.cpp:6"), "{out}");
    assert!(out.contains(suite.counts), "{out}");
    // cuno's tests in `tests/` run beside the framework's, and a file of
    // neither is refused.
    assert!(out.contains("test cuno beside ... FAILED"), "{out}");
    assert!(out.contains("test cuno alone ... ok"), "{out}");
    assert!(out.contains("`tests/empty.cpp` registers no test"), "{out}");
    assert!(
        !out.contains("`tests/alone.cpp` registers no test"),
        "{out}"
    );
    assert!(!out.contains("`tests/calc.cpp` registers no test"), "{out}");

    // One test chosen by name: it alone runs, and the run fails all the
    // same, as `tests/empty.cpp` is refused whatever the filter.
    let run = cuno(&p, &["test", suite.passes, "--compiler", name]);
    assert_eq!(run.code, Some(1), "{}", run.stderr);
    assert!(
        run.stderr
            .contains(&format!("test {} ... ok", suite.passes))
    );
    assert!(!run.stderr.contains(suite.fails), "{}", run.stderr);

    // The program's build neither builds nor links the framework, nor
    // searches its headers.
    let build = cuno(&p, &["-v", "build", "--compiler", name]);
    assert_eq!(build.code, Some(0), "{}", build.stderr);
    let shown = build.stderr.replace('\\', "/");
    for library in ["gtest", "Catch2"] {
        assert!(
            !shown.contains(&format!("{library}.lib"))
                && !shown.contains(&format!("lib{library}.a")),
            "{shown}"
        );
    }
    assert!(
        !shown.contains(&format!("recipes/{}", suite.framework)),
        "{shown}"
    );
}

/// A workspace member's framework is resolved with it: offline, with
/// nothing cached, the member's `[test] framework` is what cannot be
/// resolved, not left out (`docs/en/specs/testing.md`, "Requirements for
/// B").
///
/// Mutation: resolve a workspace's members without their framework; this
/// test fails.
#[test]
fn a_workspace_member_s_framework_is_resolved_with_it() {
    let p = Project::new()
        .file("Cuno.toml", "[workspace]\nmembers = [\"a\", \"b\"]\n")
        .file(
            "a/Cuno.toml",
            "[package]\nname = \"a\"\nversion = \"0.1.0\"\n\n[test]\nframework = \"catch2\"\n",
        )
        .file("a/src/main.cpp", "int main() { return 0; }\n")
        .file(
            "b/Cuno.toml",
            "[package]\nname = \"b\"\nversion = \"0.1.0\"\n",
        )
        .file("b/src/main.cpp", "int main() { return 0; }\n");
    let run = cuno(&p, &["metadata", "--offline"]);
    let err = run.stderr.replace('\\', "/");
    assert_eq!(run.code, Some(3), "{err}");
    assert!(
        err.contains("`catch2`") && err.contains("a/Cuno.toml:6:1"),
        "{err}"
    );
}

#[cfg(windows)]
const HOST: (&str, Compiler) = ("msvc", Compiler::Msvc);
#[cfg(target_os = "linux")]
const HOST: (&str, Compiler) = ("gcc", Compiler::Gcc);
#[cfg(target_os = "macos")]
const HOST: (&str, Compiler) = ("apple-clang", Compiler::AppleClang);

#[test]
fn a_googletest_suite_runs_on_the_host_s_compiler() {
    run(&GOOGLETEST, HOST.0, HOST.1);
}

#[test]
fn a_catch2_suite_runs_on_the_host_s_compiler() {
    run(&CATCH2, HOST.0, HOST.1);
}

#[test]
fn a_doctest_suite_runs_on_the_host_s_compiler() {
    run(&DOCTEST, HOST.0, HOST.1);
}

/// The other compilers here, run by hand: each builds its framework.
#[test]
#[ignore = "fetches and builds GoogleTest and Catch2 per compiler; run with --ignored"]
fn every_suite_runs_on_every_compiler() {
    let others: &[(&str, Compiler)] = &[
        #[cfg(windows)]
        ("clang-cl", Compiler::ClangCl),
        ("clang", Compiler::Clang),
        #[cfg(windows)]
        ("gcc", Compiler::Gcc),
    ];
    for &(name, compiler) in others {
        run(&GOOGLETEST, name, compiler);
        run(&CATCH2, name, compiler);
        run(&DOCTEST, name, compiler);
    }
}
