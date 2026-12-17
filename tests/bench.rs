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

/// A package whose body has `fib`, with a C benchmark of it and of a
/// shuffle the optimiser could drop, and a C++ one of a `std::string`;
/// `extra` goes into `benches/`.
fn project() -> Project {
    Project::new()
        .file(
            "Cuno.toml",
            "[package]\nname = \"calc\"\nversion = \"0.1.0\"\nc-std = \"c17\"\ncxx-std = \"c++17\"\n\n\
             [lib]\nkind = \"static\"\n",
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
             cuno_bench(\"fib 15\") {\n    cuno_bench_loop {\n        cuno_bench_keep(fib(15));\n    }\n}\n\
             cuno_bench(\"shuffle\") {\n    cuno_bench_loop {\n        unsigned x = seed;\n\
                     for (int i = 0; i < 1000; i++) { x ^= x << 13; x ^= x >> 7; x ^= x << 17; }\n\
                     cuno_bench_keep(x);\n    }\n}\n",
        )
        .file(
            "benches/text.cpp",
            "#include <cuno/bench.h>\n#include <string>\n\
             static volatile unsigned seed = 7;\n\
             cuno_bench(\"shuffle in c++\") {\n    cuno_bench_loop {\n        unsigned x = seed;\n\
                     for (int i = 0; i < 1000; i++) { x ^= x << 13; x ^= x >> 7; x ^= x << 17; }\n\
                     cuno_bench_keep(x);\n    }\n}\n\
             cuno_bench(\"string\") {\n    cuno_bench_loop {\n        std::string s(100, 'x');\n        cuno_bench_keep(s);\n    }\n}\n",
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
    /// Mutations: build in `dev` by default; make `cuno_bench_keep` do
    /// nothing, in C or in C++; ignore the filter; leave a file of `benches/` unbuilt; each
    /// fails this test.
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
        for bench in ["fib 15", "shuffle", "string"] {
            assert!(time(&run.stderr, bench).is_some(), "{name}: {bench}\n{}", run.stderr);
        }
        for shuffle in ["shuffle", "shuffle in c++"] {
            assert!(
                time(&run.stderr, shuffle).is_some_and(|ns| ns > 100),
                "{name}: {shuffle} was optimised away\n{}",
                run.stderr
            );
        }
        let fib = run.stderr.find("bench fib 15 ...").unwrap();
        assert!(run.stderr[fib..].contains("bench shuffle ..."), "{name}:\n{}", run.stderr);
        assert!(
            run.stderr.matches("running 2 benchmarks\n").count() == 2
                && run.stderr.contains("\nbench result: ok. 2 measured; 0 failed; finished in "),
            "{name}:\n{}",
            run.stderr
        );

        let only = p.cuno(&["bench", "--compiler", name, "shuf"]);
        assert_eq!(only.code, Some(0), "{name}:\n{}", only.stderr);
        assert!(
            time(&only.stderr, "shuffle").is_some() && time(&only.stderr, "fib 15").is_none(),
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

/// A benchmark that crashes fails alone, its process's end said under
/// `failures:`, while the others measure; one with no `cuno_bench_loop`
/// fails with the reason; the run exits 1.
///
/// Mutation: run every benchmark of a file in one process; take a crash
/// for a measurement; exit 0 on a failure; this test fails.
#[test]
fn a_crashing_benchmark_fails_alone() {
    if require(Compiler::Clang, Language::C, "x.c", "x.exe").is_none() {
        return;
    }
    let p = project().file(
        "benches/bad.c",
        "#include <cuno/bench.h>\n#include <stdlib.h>\n\
         cuno_bench(\"a boom\") {\n    cuno_bench_loop {\n        abort();\n    }\n}\n\
         cuno_bench(\"b fine\") {\n    int x = 1;\n    cuno_bench_loop {\n        cuno_bench_keep(x);\n    }\n}\n\
         cuno_bench(\"c loopless\") {\n    (void)0;\n}\n",
    );
    let run = p.cuno(&["bench", "--compiler", "clang"]);
    assert_eq!(run.code, Some(1), "{}", run.stderr);
    assert!(
        run.stderr.contains("bench a boom ... FAILED\n")
            && time(&run.stderr, "b fine").is_some()
            && run.stderr.contains("bench c loopless ... FAILED\n")
            && run
                .stderr
                .contains("---- c loopless ----\nthe benchmark has no cuno_bench_loop\n")
            && run
                .stderr
                .contains("bench result: FAILED. 1 measured; 2 failed;"),
        "{}",
        run.stderr
    );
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
