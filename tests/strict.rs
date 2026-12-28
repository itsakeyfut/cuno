//! cuno's own C files compiled into a package's tests and benchmarks
//! (`test_main.c` and `bench_main.c`) build and run under the strictest
//! settings each compiler here takes: pedantic warnings as errors, a
//! package's own `WIN32_LEAN_AND_MEAN`, release with LTO, `/Zc:wchar_t-`
//! on cl and clang-cl, and each language at its oldest and newest
//! standard. See docs/en/specs/testing.md, "Writing tests: macro API", and
//! docs/en/specs/build.md, "Settings and flags".

mod support;

use support::Project;
use support::compilers::{Compiler, Language, require};

/// The compilers of this system: MSVC and clang-cl are Windows', and GCC
/// is run on Windows (MinGW) and Linux.
const COMPILERS: &[(&str, Compiler)] = &[
    #[cfg(windows)]
    ("msvc", Compiler::Msvc),
    ("clang", Compiler::Clang),
    #[cfg(windows)]
    ("clang-cl", Compiler::ClangCl),
    #[cfg(any(windows, target_os = "linux"))]
    ("gcc", Compiler::Gcc),
    #[cfg(target_os = "macos")]
    ("apple-clang", Compiler::AppleClang),
];

/// A package built with every strict setting, its C at `c_std` and its
/// C++ at `cxx_std`: a C function, a C and a C++ test file, and a C and a
/// C++ benchmark.
fn project(compiler: Compiler, c_std: &str, cxx_std: &str) -> Project {
    // cl and clang-cl take `wchar_t` as a plain `unsigned short` under
    // this, and two `unsigned short` pointers are still compared by address,
    // not read as text (#938).
    let flags = match compiler {
        Compiler::Msvc => "\n[build.msvc]\nflags = [\"/Zc:wchar_t-\"]\n",
        Compiler::ClangCl => "\n[build.clang-cl]\nflags = [\"/Zc:wchar_t-\"]\n",
        _ => "",
    };
    Project::new()
        .file(
            "Cuno.toml",
            &format!(
                "[package]\nname = \"calc\"\nversion = \"0.1.0\"\n\
                 c-std = \"{c_std}\"\ncxx-std = \"{cxx_std}\"\n\n\
                 [lib]\nkind = \"static\"\n\n\
                 [build]\nwarnings = \"pedantic\"\nwarnings-as-errors = true\n\
                 defines = [\"WIN32_LEAN_AND_MEAN\"]\n{flags}\n\
                 [profile.release]\nlto = true\n"
            ),
        )
        .file("src/calc.h", "#ifdef __cplusplus\nextern \"C\"\n#endif\nint twice(int n);\n")
        .file(
            "src/calc.c",
            "#include \"calc.h\"\nint twice(int n) { return n * 2; }\n",
        )
        .file(
            "tests/numbers.c",
            "#include <cuno/test.h>\n#include \"calc.h\"\n\
             cuno_test(\"twice in c\") {\n    cuno_check_eq(twice(2), 4);\n    cuno_check(twice(0) == 0);\n}\n",
        )
        .file(
            "tests/text.cpp",
            "#include <cuno/test.h>\n#include <string>\n#include \"calc.h\"\n\
             cuno_test(\"twice in c++\") {\n    cuno_check_eq(twice(3), 6);\n}\n\
             cuno_test(\"text\") {\n    cuno_check_eq(std::string(\"ab\"), \"ab\");\n\
                 cuno_check_eq(std::wstring(L\"ab\"), L\"ab\");\n}\n\
             static unsigned short first[] = {1, 0};\n\
             static unsigned short second[] = {1, 0};\n\
             cuno_test(\"units by address\") {\n    cuno_check_ne(&first[0], &second[0]);\n}\n",
        )
        .file(
            "benches/numbers.c",
            "#include <cuno/bench.h>\n#include \"calc.h\"\n\
             cuno_bench(\"twice\") {\n    cuno_bench_loop {\n        cuno_bench_keep(twice(5));\n    }\n}\n",
        )
        .file(
            "benches/text.cpp",
            "#include <cuno/bench.h>\n#include <string>\n\
             cuno_bench(\"string\") {\n    cuno_bench_loop {\n        std::string s(16, 'x');\n\
                     cuno_bench_keep(s);\n    }\n}\n",
        )
}

/// The newest standard `compiler` takes of each pair: `newest` itself,
/// unless cuno refuses it for the compiler's version, and then `older`. A
/// refusal is taken only in cuno's own words for that key, so a build that
/// fails for another reason is not passed off as an old compiler.
fn newest(name: &str, p: &Project, key: &str, newest: &str, older: &str) -> String {
    let run = p.cuno(&["build", "--compiler", name]);
    let refused = format!("does not support {key} = \"{newest}\"");
    if run.code == Some(3) && run.stderr.contains(&refused) {
        // Written to the process's stderr, which the test harness does not
        // capture, so a passing run still says which standard it fell back
        // from.
        use std::io::Write;
        let _ = writeln!(
            std::io::stderr(),
            "{name}: {key} = \"{newest}\" is refused here, so \"{older}\" is used"
        );
        return older.to_owned();
    }
    assert_eq!(run.code, Some(0), "{name}:\n{}", run.stderr);
    newest.to_owned()
}

support::per_compiler! {
    /// The runtimes build and run under the strictest settings: C11 with
    /// C++23, then C23 with C++17, each through `cuno test`, `cuno test
    /// --release` (with LTO) and `cuno bench`, with every test reported
    /// passed and every benchmark measured. A newest standard cuno refuses
    /// for an old compiler falls back to the one before it, only on cuno's
    /// own refusal.
    ///
    /// Mutations, and the compiler that catches each:
    /// - #950, `WIN32_LEAN_AND_MEAN` defined unguarded in `test_main.c`
    ///   (MSVC, clang-cl, clang on Windows)
    /// - #938, `wchar_t` taken as text under `/Zc:wchar_t-`, which reads
    ///   two `unsigned short` pointers as equal text (MSVC, clang-cl)
    /// - #970, `_POSIX_C_SOURCE` in `bench_main.c` lowered to `199309L`,
    ///   below which macOS does not declare `snprintf` (Apple Clang, on the
    ///   macOS job of CI)
    ///
    /// `test_registry.c` is built only beside another framework's `main`,
    /// which this package does not use. Its defects under these settings
    /// (#919, and the refusal made a constant again, 591aaa2) are caught by
    /// `the_registry_compiles_cleanly_optimised` and
    /// `the_registry_keeps_optimised_in_source_tests_clean` in
    /// `tests/test_headers.rs`.
    the_runtimes_build_under_the_strictest_settings = |name: &str, compiler: Compiler| {
        if require(compiler, Language::Cxx, "x.cpp", "x.exe").is_none() {
            return;
        }
        let probe = project(compiler, "c11", "c++23");
        let cxx_newest = newest(name, &probe, "cxx-std", "c++23", "c++20");
        let probe = project(compiler, "c23", "c++17");
        let c_newest = newest(name, &probe, "c-std", "c23", "c17");
        for (c_std, cxx_std) in [("c11", cxx_newest.as_str()), (c_newest.as_str(), "c++17")] {
            let p = project(compiler, c_std, cxx_std);
            let at = format!("{name} {c_std} {cxx_std}");
            for args in [&["test"][..], &["test", "--release"]] {
                let run = p.cuno(&[args, &["--compiler", name]].concat());
                assert_eq!(run.code, Some(0), "{at} {args:?}:\n{}", run.stderr);
                // A setting cuno does not take is a warning, and the build
                // would run without it.
                assert!(!run.stderr.contains("warning:"), "{at} {args:?}:\n{}", run.stderr);
                for test in ["twice in c", "twice in c++", "text", "units by address"] {
                    assert!(
                        run.stderr.contains(&format!("test {test} ... ok")),
                        "{at} {args:?}: {test}\n{}",
                        run.stderr
                    );
                }
                assert!(
                    run.stderr.contains("test result: ok. 1 passed; 0 failed")
                        && run.stderr.contains("test result: ok. 3 passed; 0 failed"),
                    "{at} {args:?}:\n{}",
                    run.stderr
                );
            }
            support::assert_compiled_with(p.path(), compiler, &at);
            let bench = p.cuno(&["bench", "--compiler", name]);
            assert_eq!(bench.code, Some(0), "{at} bench:\n{}", bench.stderr);
            for b in ["twice", "string"] {
                assert!(
                    bench.stderr.contains(&format!("bench {b} ... ")),
                    "{at} bench: {b}\n{}",
                    bench.stderr
                );
            }
        }
    },
    [
        #[cfg(windows)]
        msvc = Msvc,
        clang = Clang,
        #[cfg(windows)]
        clang_cl = ClangCl,
        #[cfg(any(windows, target_os = "linux"))]
        gcc = Gcc,
        #[cfg(target_os = "macos")]
        apple_clang = AppleClang,
    ]
}
