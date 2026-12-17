//! `cuno bench` on every compiler here: it builds each file of `benches/`
//! with the package, in `release` unless told otherwise, runs each
//! benchmark in a process of its own, and prints a time per benchmark. See
//! docs/en/specs/commands.md, "`cuno bench [filter]`", and
//! docs/en/specs/testing.md, "Benchmarks".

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

/// A package whose body has `fib`, built with warnings as errors and a
/// define a Windows project often has, with a C file of benchmarks whose
/// computations the optimiser could drop (an integer and a floating-point
/// shuffle), registered out of name order, and keeping values of every kind
/// C takes (an array, a bit-field, a `long double`); and a C++ file with a
/// shuffle, a `std::string` and a value written with a comma.
fn project() -> Project {
    Project::new()
        .file(
            "Cuno.toml",
            "[package]\nname = \"calc\"\nversion = \"0.1.0\"\nc-std = \"c17\"\ncxx-std = \"c++17\"\n\n\
             [lib]\nkind = \"static\"\n\n\
             [build]\nwarnings-as-errors = true\ndefines = [\"WIN32_LEAN_AND_MEAN\"]\n",
        )
        .file("src/calc.h", "#ifdef __cplusplus\nextern \"C\"\n#endif\nint fib(int n);\n")
        .file(
            "src/calc.c",
            "#include \"calc.h\"\nint fib(int n) { return n < 2 ? n : fib(n - 1) + fib(n - 2); }\n",
        )
        .file(
            "benches/numbers.c",
            "#include <cuno/bench.h>\n#include \"calc.h\"\n\
             static volatile unsigned seed = 7;\n\
             static volatile double start = 0.5;\n\
             struct bits { unsigned a : 3; };\n\
             cuno_bench(\"shuffle\") {\n    cuno_bench_loop {\n        unsigned x = seed;\n\
                     for (int i = 0; i < 1000; i++) { x ^= x << 13; x ^= x >> 7; x ^= x << 17; }\n\
                     cuno_bench_keep(x);\n    }\n}\n\
             cuno_bench(\"fib 15\") {\n    cuno_bench_loop {\n        cuno_bench_keep(fib(15));\n    }\n}\n\
             cuno_bench(\"floating\") {\n    cuno_bench_loop {\n        double x = start;\n\
                     for (int i = 0; i < 1000; i++) { x = x * 1.0000001 + 0.25; }\n\
                     cuno_bench_keep(x);\n    }\n}\n\
             cuno_bench(\"kinds\") {\n    char buffer[8] = {0};\n    struct bits b = {5};\n\
                     long double wide = 1.5L;\n    cuno_bench_loop {\n        cuno_bench_keep(buffer);\n\
                     cuno_bench_keep(b.a);\n        cuno_bench_keep(wide);\n    }\n}\n",
        )
        .file(
            "benches/text.cpp",
            "#include <cuno/bench.h>\n#include <string>\n#include <utility>\n\
             static volatile unsigned seed = 7;\n\
             cuno_bench(\"shuffle in c++\") {\n    cuno_bench_loop {\n        unsigned x = seed;\n\
                     for (int i = 0; i < 1000; i++) { x ^= x << 13; x ^= x >> 7; x ^= x << 17; }\n\
                     cuno_bench_keep(x);\n    }\n}\n\
             cuno_bench(\"string\") {\n    cuno_bench_loop {\n        std::string s(100, 'x');\n        cuno_bench_keep(s);\n\
                     cuno_bench_keep(std::pair<int, int>{1, 2});\n    }\n}\n",
        )
}

/// The time `stderr` gives benchmark `name`, in nanoseconds.
fn time(stderr: &str, name: &str) -> Option<u64> {
    let line = stderr
        .lines()
        .find(|l| l.starts_with(&format!("bench {name} ... ")))?;
    let digits: String = line
        .split(" ... ")
        .nth(1)?
        .split(" ns/iter")
        .next()?
        .chars()
        .filter(char::is_ascii_digit)
        .collect();
    digits.parse().ok()
}

support::per_compiler! {
    /// `cuno bench` builds `benches/` in `release`, C and C++ alike, and
    /// prints each benchmark's time in name order with a `bench result:`
    /// line; `cuno_bench_keep` keeps a computation whose result is
    /// otherwise unused (1,000 rounds of a shuffle take more than a few
    /// nanoseconds); a filter runs only the benchmarks it names; and
    /// `--profile dev` builds that profile instead (`testing.md`,
    /// "Benchmarks").
    ///
    /// The project builds with warnings as errors and `WIN32_LEAN_AND_MEAN`
    /// already defined, and keeps an array, a bit-field, a `long double`
    /// and a value written with a comma.
    ///
    /// Mutations: build in `dev` by default; make `cuno_bench_keep` do
    /// nothing, in C (integers or floating point) or in C++; ignore the
    /// filter; leave a file of `benches/` unbuilt; run in registration
    /// order; leave out the spread, the `Running` line or the singular;
    /// define `WIN32_LEAN_AND_MEAN` unguarded; take `__typeof__` of the value
    /// itself; give the C++ keep one parameter; each fails this test.
    benchmarks_run_and_report = |name: &str, compiler: Compiler| {
        if require(compiler, Language::C, "x.c", "x.exe").is_none() {
            return;
        }
        let p = project();
        let run = p.cuno(&["bench", "--compiler", name]);
        assert_eq!(run.code, Some(0), "{name}:\n{}", run.stderr);
        assert!(run.stderr.contains("`release` profile"), "{name}:\n{}", run.stderr);
        assert!(p.path().join("target/release/bench/calc/bin").is_dir(), "{name}");
        assert!(!p.path().join("target/debug").exists(), "{name}");
        for bench in ["fib 15", "shuffle", "floating", "kinds", "string"] {
            assert!(time(&run.stderr, bench).is_some(), "{name}: {bench}\n{}", run.stderr);
        }
        for shuffle in ["shuffle", "floating", "shuffle in c++"] {
            assert!(
                time(&run.stderr, shuffle).is_some_and(|ns| ns > 100),
                "{name}: {shuffle} was optimised away\n{}",
                run.stderr
            );
        }
        // Name order, not the order they are registered in.
        let fib = run.stderr.find("bench fib 15 ...").unwrap();
        assert!(
            run.stderr[fib..].contains("bench floating ...")
                && run.stderr[fib..].contains("bench shuffle ..."),
            "{name}:\n{}",
            run.stderr
        );
        assert!(
            run.stderr.contains("running 4 benchmarks\n")
                && run.stderr.contains("running 2 benchmarks\n")
                && run.stderr.contains("     Running `")
                && run.stderr.contains(" ns/iter (+/- ")
                && run.stderr.contains("\nbench result: ok. 4 measured; 0 failed; finished in "),
            "{name}:\n{}",
            run.stderr
        );

        let only = p.cuno(&["bench", "--compiler", name, "shuf"]);
        assert_eq!(only.code, Some(0), "{name}:\n{}", only.stderr);
        assert!(
            time(&only.stderr, "shuffle").is_some()
                && time(&only.stderr, "fib 15").is_none()
                && only.stderr.contains("running 1 benchmark\n"),
            "{name}:\n{}",
            only.stderr
        );

        let dev = p.cuno(&["bench", "--compiler", name, "--profile", "dev", "fib"]);
        assert_eq!(dev.code, Some(0), "{name}:\n{}", dev.stderr);
        assert!(p.path().join("target/debug/bench/calc/bin").is_dir(), "{name}");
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

/// A benchmark that crashes fails alone, and how its process ended is shown
/// under `failures:`, while the others measure; one with no `cuno_bench_loop`,
/// one with two, and one that leaves its loop with `break` fail with their
/// reasons; one that runs past `--timeout` is stopped; the run exits 1.
///
/// Mutation: run every benchmark of a file in one process; take a crash
/// for a measurement; leave out how the process ended; let `break` through
/// as a measurement; drop the two-loop or the left-early check; ignore
/// `--timeout`; exit 0 on a failure; this test fails.
#[test]
fn failing_benchmarks_fail_alone() {
    if require(Compiler::Clang, Language::C, "x.c", "x.exe").is_none() {
        return;
    }
    let p = project().file(
        "benches/bad.c",
        "#include <cuno/bench.h>\n#include <stdlib.h>\n#include \"calc.h\"\n\
         static volatile int spin = 1;\n\
         cuno_bench(\"a boom\") {\n    cuno_bench_loop {\n        abort();\n    }\n}\n\
         cuno_bench(\"b fine\") {\n    int x = 1;\n    cuno_bench_loop {\n        cuno_bench_keep(x);\n    }\n}\n\
         cuno_bench(\"c loopless\") {\n    (void)0;\n}\n\
         cuno_bench(\"d twice\") {\n    cuno_bench_loop {\n        cuno_bench_keep(1);\n    }\n\
                 cuno_bench_loop {\n        cuno_bench_keep(2);\n    }\n}\n\
         cuno_bench(\"e break\") {\n    cuno_bench_loop {\n        cuno_bench_keep(fib(20));\n        break;\n    }\n}\n\
         cuno_bench(\"f hang\") {\n    cuno_bench_loop {\n        while (spin) {\n        }\n    }\n}\n",
    );
    let run = p.cuno(&["bench", "--compiler", "clang", "--timeout", "2"]);
    assert_eq!(run.code, Some(1), "{}", run.stderr);
    assert!(time(&run.stderr, "b fine").is_some(), "{}", run.stderr);
    for (name, reason) in [
        ("a boom", "the benchmark ended without writing a result ("),
        ("c loopless", "the benchmark has no cuno_bench_loop\n"),
        (
            "d twice",
            "the benchmark has more than one cuno_bench_loop\n",
        ),
        (
            "e break",
            "the benchmark left its cuno_bench_loop before it ended\n",
        ),
        (
            "f hang",
            "the benchmark did not finish within 2 seconds and was stopped\n",
        ),
    ] {
        assert!(
            run.stderr.contains(&format!("bench {name} ... FAILED\n"))
                && run.stderr.contains(&format!("---- {name} ----\n{reason}")),
            "{name}:\n{}",
            run.stderr
        );
    }
    assert!(
        run.stderr
            .contains("bench result: FAILED. 1 measured; 5 failed;"),
        "{}",
        run.stderr
    );
}

/// A file of `benches/` that registers no benchmark, and two benchmarks of
/// one name, cannot be listed: each is an `error:` with help, the other
/// files still run, and the run exits 1; in a workspace, a member's failure
/// is the run's even when a later member succeeds.
///
/// Mutation: list a file with no benchmark as empty; keep one of two of a
/// name; exit 0 when a listing failed; take the last member's result for
/// the run's; this test fails.
#[test]
fn what_cannot_be_listed_fails_the_run() {
    if require(Compiler::Clang, Language::C, "x.c", "x.exe").is_none() {
        return;
    }
    let p = project()
        .file("benches/empty.c", "int helper(void) { return 1; }\n")
        .file(
            "benches/twice.c",
            "#include <cuno/bench.h>\n\
             cuno_bench(\"same\") {\n    cuno_bench_loop {\n        cuno_bench_keep(1);\n    }\n}\n\
             cuno_bench(\"same\") {\n    cuno_bench_loop {\n        cuno_bench_keep(2);\n    }\n}\n",
        );
    let run = p.cuno(&["bench", "--compiler", "clang"]);
    assert_eq!(run.code, Some(1), "{}", run.stderr);
    assert!(
        run.stderr.contains(
            "error: `benches/empty.c` registers no benchmark\nhelp: write its benchmarks with cuno_bench from cuno/bench.h"
        ) && run.stderr.contains(
            "error: two benchmarks are named `same`: benches/twice.c:2 and benches/twice.c:7\nhelp: rename one of them"
        ) && time(&run.stderr, "shuffle").is_some(),
        "{}",
        run.stderr
    );

    let member = |name: &str, bench: &str| {
        (
            format!("{name}/Cuno.toml"),
            format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n"),
            format!("{name}/benches/b.c"),
            format!("#include <cuno/bench.h>\n#include <stdlib.h>\n{bench}\n"),
        )
    };
    let mut w = Project::new().file(
        "Cuno.toml",
        "[workspace]\nmembers = [\"first\", \"second\"]\n",
    );
    for (manifest, text, file, source) in [
        member(
            "first",
            "cuno_bench(\"boom\") {\n    cuno_bench_loop {\n        abort();\n    }\n}",
        ),
        member(
            "second",
            "cuno_bench(\"fine\") {\n    cuno_bench_loop {\n        cuno_bench_keep(1);\n    }\n}",
        ),
    ] {
        w = w.file(&manifest, &text).file(&file, &source).file(
            &manifest.replace("Cuno.toml", "src/main.c"),
            "int main(void) { return 0; }\n",
        );
    }
    let run = w.cuno(&["bench", "--compiler", "clang"]);
    assert_eq!(run.code, Some(1), "{}", run.stderr);
    assert!(time(&run.stderr, "fine").is_some(), "{}", run.stderr);
}

/// The files of `benches/` are in compile_commands.json, so editors and
/// `cuno lint` see them as cuno builds them (`build.md`, "Output").
///
/// Mutation: leave `benches/` out of what compile_commands.json describes;
/// this test fails.
#[test]
fn benches_are_in_compile_commands() {
    if require(Compiler::Clang, Language::C, "x.c", "x.exe").is_none() {
        return;
    }
    let p = project();
    let run = p.cuno(&["build", "--compiler", "clang"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let commands = std::fs::read_to_string(p.path().join("compile_commands.json")).unwrap();
    assert!(
        commands.contains("numbers.c") && commands.contains("text.cpp"),
        "{commands}"
    );
}
