//! `cuno test` with a profile's `coverage` on every compiler here: the
//! lines the tests ran are counted, kept to the package's `src/`, written as
//! LCOV and summed up; the counting build stays apart from the others. See
//! docs/en/specs/testing.md, "Coverage".

mod support;

use support::Project;
use support::compilers::{Compiler, Language, require};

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

/// A package whose `src/calc.c` has `used` on line 2 and `unused`'s body
/// from line 4, an entry file calling `used`, and the two `tests/` files
/// `a` and `b`, each calling `called` once; `extra` goes into
/// `[profile.cov]`.
fn project(called: &str, extra: &str) -> Project {
    let test = |name: &str| {
        format!(
            "#include <cuno/test.h>\n#include \"calc.h\"\n\
             cuno_test(\"{name}\") {{ cuno_check({called}(1) > 0); }}\n"
        )
    };
    Project::new()
        .file(
            "Cuno.toml",
            &format!(
                "[package]\nname = \"calc\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n\
                 [profile.cov]\ninherits = \"dev\"\ncoverage = true\n{extra}"
            ),
        )
        .file("src/calc.h", "int used(int x);\nint unused(int x);\n")
        .file(
            "src/calc.c",
            "#include \"calc.h\"\nint used(int x) { return x + 1; }\nint unused(int x) {\n    if (x) return 2;\n    return 3;\n}\n",
        )
        .file(
            "src/main.c",
            "#include \"calc.h\"\nint main(void) { return used(1) == 2 ? 0 : 1; }\n",
        )
        .file("tests/a.c", &test("a"))
        .file("tests/b.c", &test("b"))
}

/// The count `lcov` gives `line` of `src/calc.c`.
fn hits(lcov: &str, line: u32) -> Option<u64> {
    let record = lcov
        .split("end_of_record")
        .find(|r| r.contains("SF:src/calc.c\n"))?;
    record
        .lines()
        .filter_map(|l| l.strip_prefix(&format!("DA:{line},")))
        .find_map(|n| n.parse().ok())
}

/// The files under `dir`, at any depth, whose names end in `suffix`.
fn found(dir: &std::path::Path, suffix: &str) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    let mut dirs = vec![dir.to_owned()];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                dirs.push(path);
            } else if path.to_string_lossy().ends_with(suffix) {
                out.push(path);
            }
        }
    }
    out
}

support::per_compiler! {
    /// Under `coverage = true`, `cuno test` counts the lines of `src/` the
    /// tests ran, `used` by both `tests/` executables and `unused` by none,
    /// writes them to `lcov.info` without the `tests/` files, and prints the
    /// share; the two executables' counts are added (MSVC's tool counts a
    /// line as run or not). A second run after the tests call `unused`
    /// instead counts `used` as not run: the earlier counts are gone. The
    /// dev profile's tests and the coverage profile's program count
    /// nothing (`testing.md`, "Coverage").
    ///
    /// Mutations: drop the compile or the link flags; compile without them
    /// in the test build; keep files outside `src/` in the report; keep the
    /// earlier run's counts; give the program build the compile or the link
    /// flags; list each source under `-q`; each fails this test.
    coverage_counts_the_lines_tests_run = |name: &str, compiler: Compiler| {
        if require(compiler, Language::C, "x.c", "x.exe").is_none() {
            return;
        }
        let p = project("used", "");
        let run = p.cuno(&["test", "--profile", "cov", "--compiler", name]);
        assert_eq!(run.code, Some(0), "{name}:\n{}", run.stderr);
        let lcov_path = p.path().join("target/cov/coverage/lcov.info");
        let lcov = std::fs::read_to_string(&lcov_path).unwrap();
        let expected_used = if compiler == Compiler::Msvc { 1 } else { 2 };
        assert_eq!(hits(&lcov, 2), Some(expected_used), "{name}:\n{lcov}");
        assert_eq!(hits(&lcov, 4), Some(0), "{name}:\n{lcov}");
        assert!(!lcov.contains("SF:tests/"), "{name}:\n{lcov}");
        assert!(
            run.stderr.contains("\ncoverage: ")
                && run.stderr.contains("% of lines (")
                && run.stderr.contains("\n  src/calc.c: ")
                && run.stderr.contains("wrote target"),
            "{name}:\n{}",
            run.stderr
        );

        let p = p
            .file("tests/a.c", "#include <cuno/test.h>\n#include \"calc.h\"\ncuno_test(\"a\") { cuno_check(unused(1) == 2); }\n")
            .file("tests/b.c", "#include <cuno/test.h>\n#include \"calc.h\"\ncuno_test(\"b\") { cuno_check(unused(0) == 3); }\n");
        let again = p.cuno(&["test", "--profile", "cov", "--compiler", name]);
        assert_eq!(again.code, Some(0), "{name}:\n{}", again.stderr);
        let lcov = std::fs::read_to_string(&lcov_path).unwrap();
        assert_eq!(hits(&lcov, 2), Some(0), "{name}:\n{lcov}");
        assert!(hits(&lcov, 4).is_some_and(|n| n > 0), "{name}:\n{lcov}");

        // `-q` keeps the share and leaves each source's out.
        let quiet = p.cuno(&["test", "--profile", "cov", "--compiler", name, "-q"]);
        assert!(
            quiet.stderr.contains("coverage: ") && !quiet.stderr.contains("  src/calc.c: "),
            "{name}:\n{}",
            quiet.stderr
        );

        // Apart: the dev profile's tests and the program count nothing.
        let dev = p.cuno(&["test", "--compiler", name]);
        assert_eq!(dev.code, Some(0), "{name}:\n{}", dev.stderr);
        assert!(!dev.stderr.contains("coverage:"), "{name}:\n{}", dev.stderr);
        assert!(!p.path().join("target/debug/coverage").exists(), "{name}");
        let program = p.cuno(&["run", "--profile", "cov", "--compiler", name, "-v"]);
        assert_eq!(program.code, Some(0), "{name}:\n{}", program.stderr);
        assert!(
            !["-fprofile-instr-generate", "--coverage", "/PROFILE"]
                .iter()
                .any(|flag| program.stderr.contains(flag)),
            "{name}:\n{}",
            program.stderr
        );
        assert!(found(p.path(), ".profraw").iter().all(|f| f.starts_with(p.path().join("target/cov/coverage"))), "{name}");
        assert!(found(&p.path().join("target/cov/obj"), ".gcda").is_empty(), "{name}");
    },
    [
        #[cfg(windows)]
        msvc = Msvc,
        clang = Clang,
        #[cfg(windows)]
        clang_cl = ClangCl,
        #[cfg(target_os = "linux")]
        gcc = Gcc,
        #[cfg(target_os = "macos")]
        apple_clang = AppleClang,
    ]
}

support::per_compiler! {
    /// Under `coverage = true`, `isolation = "batch"` runs every test in
    /// its own process, so no test is run twice and counted twice: with a
    /// failing test and one that ends without a result (`exit(0)`), each
    /// line of `src/` is counted as often as the tests ran it. MSVC's tool
    /// counts a line as run or not (`testing.md`, "Coverage").
    ///
    /// Mutation: keep `isolation = "batch"` under coverage; the batch is
    /// rerun and every count doubles, so this test fails.
    coverage_counts_each_test_once_under_batch = |name: &str, compiler: Compiler| {
        if require(compiler, Language::C, "x.c", "x.exe").is_none() {
            return;
        }
        let p = project("used", "\n[test]\nisolation = \"batch\"\n")
            // A file that registers no test is an error, which would end
            // the run with 1 whatever the failing test does.
            .file("tests/b.c", "#include <cuno/test.h>\ncuno_test(\"none\") {}\n")
            .file(
                "tests/a.c",
                "#include <stdlib.h>\n#include <cuno/test.h>\n#include \"calc.h\"\n\
                 cuno_test(\"a\") { cuno_check(used(1) == 2); }\n\
                 cuno_test(\"b\") { cuno_check(used(2) == 3); }\n\
                 cuno_test(\"c fails\") { cuno_check(unused(1) == 3); }\n\
                 cuno_test(\"d exits\") { unused(0); exit(0); }\n",
            );
        let run = p.cuno(&["test", "--profile", "cov", "--compiler", name, "-j", "1"]);
        assert_eq!(run.code, Some(1), "{name}:\n{}", run.stderr);
        let lcov = std::fs::read_to_string(p.path().join("target/cov/coverage/lcov.info")).unwrap();
        // `used` ran twice, `unused`'s test once each way, `return 3;` once.
        let (used, branch, last) = if compiler == Compiler::Msvc { (1, 1, 1) } else { (2, 2, 1) };
        assert_eq!(hits(&lcov, 2), Some(used), "{name}:\n{lcov}");
        assert_eq!(hits(&lcov, 4), Some(branch), "{name}:\n{lcov}");
        assert_eq!(hits(&lcov, 5), Some(last), "{name}:\n{lcov}");
    },
    [
        #[cfg(windows)]
        msvc = Msvc,
        clang = Clang,
        #[cfg(windows)]
        clang_cl = ClangCl,
        #[cfg(target_os = "linux")]
        gcc = Gcc,
        #[cfg(target_os = "macos")]
        apple_clang = AppleClang,
    ]
}

/// On Linux, a test that forks a child counts the lines it ran before the
/// fork once: cuno's test runtime resets the child's counters, on clang
/// and on GCC under `-std=c17`, where GCC does not reset them itself
/// (`testing.md`, "Coverage"). A child that ends with `_exit` writes
/// nothing, so the parent's counts must survive the fork.
///
/// Mutations:
/// - drop the `pthread_atfork` call from `test_main.c` (`used` reads 3);
/// - reset the parent's counters instead of the child's (`used` reads 1).
///
/// Each makes this test fail.
#[cfg(target_os = "linux")]
#[test]
fn coverage_counts_a_forking_test_once() {
    for &(name, compiler) in COMPILERS {
        if require(compiler, Language::C, "x.c", "x.exe").is_none() {
            continue;
        }
        let p = project("used", "")
            .file(
                "tests/b.c",
                "#include <cuno/test.h>\ncuno_test(\"none\") {}\n",
            )
            .file(
                "tests/a.c",
                "#include <stdlib.h>\n#include <sys/wait.h>\n#include <unistd.h>\n\
             #include <cuno/test.h>\n#include \"calc.h\"\n\
             cuno_test(\"forks\") {\n\
             cuno_check(used(1) == 2);\n\
             pid_t pid = fork();\n\
             if (pid == 0) { unused(0); exit(0); }\n\
             int status = 0;\n\
             waitpid(pid, &status, 0);\n\
             cuno_check(WIFEXITED(status));\n\
             }\n\
             cuno_test(\"forks and _exits\") {\n\
             cuno_check(used(1) == 2);\n\
             pid_t pid = fork();\n\
             if (pid == 0) { unused(0); _exit(0); }\n\
             int status = 0;\n\
             waitpid(pid, &status, 0);\n\
             cuno_check(WIFEXITED(status));\n\
             }\n",
            );
        let run = p.cuno(&["test", "--profile", "cov", "--compiler", name]);
        assert_eq!(run.code, Some(0), "{name}:\n{}", run.stderr);
        let lcov = std::fs::read_to_string(p.path().join("target/cov/coverage/lcov.info")).unwrap();
        // `used` ran once in each test's parent. `unused(0)` reached
        // `return 3;` in both children, and only the one that called
        // `exit` wrote its counts: `_exit` writes nothing.
        assert_eq!(hits(&lcov, 2), Some(2), "{name}:\n{lcov}");
        assert_eq!(hits(&lcov, 5), Some(1), "{name}:\n{lcov}");
    }
}

/// On Windows, GCC's counts go to a directory per worker, merged with
/// `gcov-tool` and read as one: four tests at four jobs write to more
/// than one directory, and the report counts each of them (`testing.md`,
/// "Coverage").
///
/// Mutations:
/// - leave the merged counts where they were merged (`used` reads none);
/// - merge only the first worker's directory (`used` reads less than 4).
///
/// Each makes this test fail.
#[cfg(windows)]
#[test]
fn windows_gcc_counts_each_worker_apart_and_merges_them() {
    if require(Compiler::Gcc, Language::C, "x.c", "x.exe").is_none() {
        return;
    }
    let p = project("used", "")
        .file(
            "tests/b.c",
            "#include <cuno/test.h>\ncuno_test(\"none\") {}\n",
        )
        .file(
            "tests/a.c",
            "#include <cuno/test.h>\n#include \"calc.h\"\n\
             cuno_test(\"a\") { cuno_check(used(1) == 2); }\n\
             cuno_test(\"b\") { cuno_check(used(1) == 2); }\n\
             cuno_test(\"c\") { cuno_check(used(1) == 2); }\n\
             cuno_test(\"d\") { cuno_check(used(1) == 2); }\n",
        );
    let run = p.cuno(&["test", "--profile", "cov", "--compiler", "gcc", "-j", "4"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let workers = std::fs::read_dir(p.path().join("target/cov/coverage/gcov"))
        .unwrap()
        .count();
    assert!(workers >= 2, "{workers}");
    let lcov = std::fs::read_to_string(p.path().join("target/cov/coverage/lcov.info")).unwrap();
    assert_eq!(hits(&lcov, 2), Some(4), "{lcov}");
}

/// On Windows, GCC's per-worker counts reach every package of a run and
/// survive a deep project directory: each member of a workspace counts
/// its own tests, and a project 100 characters deep still counts, as the
/// count files' paths leave out the packages' common directory
/// (`testing.md`, "Coverage").
///
/// Mutations:
/// - copy the merged counts back for the first package only (`second`
///   counts none);
/// - strip nothing from the count files' paths (the deep project counts
///   none).
///
/// Each makes this test fail.
#[cfg(windows)]
#[test]
fn windows_gcc_counts_every_member_and_a_deep_project() {
    if require(Compiler::Gcc, Language::C, "x.c", "x.exe").is_none() {
        return;
    }
    let deep = format!("{}/{}", "d".repeat(40), "e".repeat(40));
    let member = |name: &str| {
        format!(
            "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n\
             [lib]\nkind = \"static\"\n\n\
             [profile.cov]\ninherits = \"dev\"\ncoverage = true\n"
        )
    };
    let source = |name: &str| format!("int {name}_one(void) {{ return 1; }}\n");
    let tests = |name: &str| {
        (0..4)
            .map(|i| format!("cuno_test(\"{name}{i}\") {{ cuno_check({name}_one() == 1); }}\n"))
            .fold(
                format!("#include <cuno/test.h>\nint {name}_one(void);\n"),
                |all, t| all + &t,
            )
    };
    let p = Project::new()
        .file(
            &format!("{deep}/Cuno.toml"),
            "[workspace]\nmembers = [\"first\", \"second\"]\n",
        )
        .file(&format!("{deep}/first/Cuno.toml"), &member("first"))
        .file(&format!("{deep}/first/src/first.c"), &source("first"))
        .file(&format!("{deep}/first/tests/t.c"), &tests("first"))
        .file(&format!("{deep}/second/Cuno.toml"), &member("second"))
        .file(&format!("{deep}/second/src/second.c"), &source("second"))
        .file(&format!("{deep}/second/tests/t.c"), &tests("second"));
    let root = p.path().join(&deep);
    let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_cuno"));
    cmd.args(["test", "--profile", "cov", "--compiler", "gcc", "-j", "4"])
        .current_dir(&root);
    let run = p.run_command(cmd);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let lcov = std::fs::read_to_string(root.join("target/cov/coverage/lcov.info")).unwrap();
    for name in ["first", "second"] {
        assert!(
            lcov.contains(&format!("SF:{name}/src/{name}.c\nDA:1,4\n")),
            "{name}:\n{lcov}"
        );
    }
}

/// Tests that wrote no counts give a warning and no report, rather than
/// a share of `0/0`, and the tests' exit code stands: here a file where
/// the counts' directory goes, so none can be written.
///
/// Mutation: report the empty counts as a share; this test fails.
#[test]
fn no_counts_is_a_warning_and_no_report() {
    if require(Compiler::Clang, Language::C, "x.c", "x.exe").is_none() {
        return;
    }
    let p = project("used", "").file("target/cov/coverage", "in the way\n");
    let run = p.cuno(&["test", "--profile", "cov", "--compiler", "clang"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(
        run.stderr
            .contains("warning: the tests wrote no coverage counts, so no report was made")
            && !run.stderr.contains("coverage: "),
        "{}",
        run.stderr
    );
}

/// MSVC's coverage needs the debug information its tool reads: a profile
/// without it is refused before anything is built.
///
/// Mutation: drop the refusal; this test fails.
#[cfg(windows)]
#[test]
fn msvc_coverage_without_debug_information_is_refused() {
    if require(Compiler::Msvc, Language::C, "x.c", "x.exe").is_none() {
        return;
    }
    let p = project("used", "debug-info = false\n");
    let run = p.cuno(&["test", "--profile", "cov", "--compiler", "msvc"]);
    assert_eq!(run.code, Some(3), "{}", run.stderr);
    assert!(
        run.stderr.contains(
            "error: coverage with msvc needs `debug-info = true` in profile `cov`\nhelp: set `debug-info = true` in [profile.cov]"
        ),
        "{}",
        run.stderr
    );
    assert!(!run.stderr.contains("Compiling"), "{}", run.stderr);
}

/// A workspace's report counts every member tested, each member's
/// `src/` named from the workspace's root, with one `lcov.info` in the
/// shared output directory.
///
/// Mutation: read the counts against the first test executable alone;
/// this test fails.
#[test]
fn a_workspace_counts_every_member() {
    if require(Compiler::Clang, Language::C, "x.c", "x.exe").is_none() {
        return;
    }
    let member = |name: &str| {
        format!(
            "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n\
             [lib]\nkind = \"static\"\n\n\
             [profile.cov]\ninherits = \"dev\"\ncoverage = true\n"
        )
    };
    let source = |name: &str| format!("int {name}_one(void) {{ return 1; }}\n");
    let test = |name: &str| {
        format!(
            "#include <cuno/test.h>\nint {name}_one(void);\n\
             cuno_test(\"{name}\") {{ cuno_check({name}_one() == 1); }}\n"
        )
    };
    let p = Project::new()
        .file(
            "Cuno.toml",
            "[workspace]\nmembers = [\"first\", \"second\"]\n",
        )
        .file("first/Cuno.toml", &member("first"))
        .file("first/src/first.c", &source("first"))
        .file("first/tests/t.c", &test("first"))
        .file("second/Cuno.toml", &member("second"))
        .file("second/src/second.c", &source("second"))
        .file("second/tests/t.c", &test("second"));
    let run = p.cuno(&["test", "--profile", "cov", "--compiler", "clang"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let lcov = std::fs::read_to_string(p.path().join("target/cov/coverage/lcov.info")).unwrap();
    for name in ["first", "second"] {
        assert!(
            lcov.contains(&format!("SF:{name}/src/{name}.c\nDA:1,1\n")),
            "{name}:\n{lcov}"
        );
    }
}

/// A profile that no longer asks for coverage removes the earlier report,
/// so a CI does not read it as this run's.
///
/// Mutation: leave the coverage directory when no package counts; this
/// test fails.
#[test]
fn a_profile_without_coverage_removes_the_earlier_report() {
    if require(Compiler::Clang, Language::C, "x.c", "x.exe").is_none() {
        return;
    }
    let p = project("used", "");
    let run = p.cuno(&["test", "--profile", "cov", "--compiler", "clang"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let lcov = p.path().join("target/cov/coverage/lcov.info");
    assert!(lcov.is_file());
    let p = p.file(
        "Cuno.toml",
        "[package]\nname = \"calc\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n\
         [profile.cov]\ninherits = \"dev\"\ncoverage = false\n",
    );
    let off = p.cuno(&["test", "--profile", "cov", "--compiler", "clang"]);
    assert_eq!(off.code, Some(0), "{}", off.stderr);
    assert!(!lcov.exists());
}

/// MSVC counts what nothing calls in an optimised build too, which
/// `/PROFILE` alone would drop from the executable and so from the report;
/// a profile with `lto` is refused, its code moved into the tests'; and a
/// project under a directory holding a space counts, the collector named
/// its file from where it runs.
///
/// Mutation: drop `/OPT:NOREF`; drop the `lto` refusal; give the collector
/// the report's whole path; this test fails.
#[cfg(windows)]
#[test]
fn msvc_counts_optimised_builds_and_refuses_lto() {
    if require(Compiler::Msvc, Language::C, "x.c", "x.exe").is_none() {
        return;
    }
    let p = project("used", "opt-level = 2\n");
    let run = p.cuno(&["test", "--profile", "cov", "--compiler", "msvc"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let lcov = std::fs::read_to_string(p.path().join("target/cov/coverage/lcov.info")).unwrap();
    // `unused`, which nothing calls, is in the report, not run.
    let unused = lcov
        .lines()
        .filter_map(|l| l.strip_prefix("DA:"))
        .filter(|l| l.ends_with(",0"))
        .count();
    assert!(unused > 0, "{lcov}");

    let p = project("used", "lto = true\n");
    let run = p.cuno(&["test", "--profile", "cov", "--compiler", "msvc"]);
    assert_eq!(run.code, Some(3), "{}", run.stderr);
    assert!(
        run.stderr.contains(
            "error: coverage with msvc cannot count a profile with `lto = true` (`cov`)\nhelp: set `lto = false` in [profile.cov], or use clang-cl for coverage"
        ),
        "{}",
        run.stderr
    );

    let mut spaced = Project::new();
    for (file, text) in [
        (
            "Cuno.toml",
            "[package]\nname = \"calc\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n[profile.cov]\ninherits = \"dev\"\ncoverage = true\n",
        ),
        ("src/calc.h", "int used(int x);\n"),
        (
            "src/calc.c",
            "#include \"calc.h\"\nint used(int x) { return x + 1; }\n",
        ),
        (
            "src/main.c",
            "#include \"calc.h\"\nint main(void) { return used(1) == 2 ? 0 : 1; }\n",
        ),
        (
            "tests/a.c",
            "#include <cuno/test.h>\n#include \"calc.h\"\ncuno_test(\"a\") { cuno_check(used(1) == 2); }\n",
        ),
    ] {
        spaced = spaced.file(&format!("with space/{file}"), text);
    }
    let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_cuno"));
    cmd.args(["test", "--profile", "cov", "--compiler", "msvc"])
        .current_dir(spaced.path().join("with space"));
    let started = std::time::Instant::now();
    let run = spaced.run_command(cmd);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(!run.stderr.contains("warning:"), "{}", run.stderr);
    assert!(started.elapsed() < std::time::Duration::from_secs(90));
    let lcov = std::fs::read_to_string(
        spaced
            .path()
            .join("with space/target/cov/coverage/lcov.info"),
    )
    .unwrap();
    assert_eq!(hits(&lcov, 2), Some(1), "{lcov}");
}
