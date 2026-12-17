//! cuno's bundled test headers and runtime (`crates/cuno-build/headers/cuno/`), compiled with
//! each compiler here: tests register, run one at a time and report through
//! the result file, in C, C++17, C++20 and C++23, in one executable; and a normal
//! build of a file holding tests compiles none of them.
//! See docs/en/specs/testing.md.
//!
//! Every compile here turns warnings into errors under the flags the spec
//! promises the headers are silent under ([`PROMISED`]), and no others.

mod support;

use std::path::{Path, PathBuf};
use std::process::Command;

use support::compilers::{Compiler, Language, require_driver};
use support::{Project, Run};

/// The compilers of this system: MSVC and clang-cl are Windows'.
const COMPILERS: &[Compiler] = &[
    #[cfg(windows)]
    Compiler::Msvc,
    Compiler::Clang,
    #[cfg(windows)]
    Compiler::ClangCl,
    Compiler::Gcc,
];

/// The warning flags the headers promise to be silent under, by compiler,
/// in C and then in C++: the table in `docs/en/specs/testing.md`, "Common
/// rules", which [`the_promised_warning_flags_are_the_spec_s`] holds this
/// equal to.
const PROMISED: &[(&str, &[&str], &[&str])] = &[
    ("MSVC", &["/W4", "/permissive-"], &["/W4", "/permissive-"]),
    ("clang-cl", &["/W4", "-Wpedantic"], &["/W4", "-Wpedantic"]),
    (
        "Clang, Apple Clang",
        &[
            "-Wall",
            "-Wextra",
            "-Wpedantic",
            "-Wdouble-promotion",
            "-Wbad-function-cast",
        ],
        &[
            "-Wall",
            "-Wextra",
            "-Wpedantic",
            "-Wdouble-promotion",
            "-Wold-style-cast",
            "-Wzero-as-null-pointer-constant",
        ],
    ),
    (
        "GCC",
        &[
            "-Wall",
            "-Wextra",
            "-Wpedantic",
            "-Wdouble-promotion",
            "-Wbad-function-cast",
        ],
        &[
            "-Wall",
            "-Wextra",
            "-Wpedantic",
            "-Wdouble-promotion",
            "-Wold-style-cast",
            "-Wzero-as-null-pointer-constant",
            "-Wuseless-cast",
        ],
    ),
];

/// The promised flags for `compiler` in `language`. On macOS `gcc` is
/// Apple Clang, and takes Clang's.
fn promised(compiler: Compiler, language: Language) -> &'static [&'static str] {
    let row = match compiler {
        Compiler::Msvc => "MSVC",
        Compiler::ClangCl => "clang-cl",
        Compiler::Clang | Compiler::AppleClang => "Clang, Apple Clang",
        Compiler::Gcc if cfg!(target_os = "macos") => "Clang, Apple Clang",
        Compiler::Gcc => "GCC",
    };
    let (_, c, cxx) = PROMISED
        .iter()
        .find(|(name, _, _)| *name == row)
        .expect("every compiler has a row");
    match language {
        Language::C => c,
        Language::Cxx => cxx,
    }
}

/// The headers in this repository, which cuno embeds and writes to the cuno
/// home unchanged (`crates/cuno-build/src/bundled.rs`).
fn headers() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("crates/cuno-build/headers")
}

#[derive(Clone, Copy, PartialEq)]
enum Std {
    C11,
    Cxx17,
    Cxx20,
    Cxx23,
}

impl Std {
    fn language(self) -> Language {
        match self {
            Std::C11 => Language::C,
            Std::Cxx17 | Std::Cxx20 | Std::Cxx23 => Language::Cxx,
        }
    }
}

/// How a file is compiled.
#[derive(Clone, Copy)]
struct Flags {
    std: Std,
    /// Whether `CUNO_TEST` is defined.
    test: bool,
    /// Whether C++ exceptions are enabled.
    exceptions: bool,
    /// Whether to optimise across files at link time (`lto = true`).
    lto: bool,
}

const TEST: Flags = Flags {
    std: Std::C11,
    test: true,
    exceptions: true,
    lto: false,
};

const CXX17: Flags = Flags {
    std: Std::Cxx17,
    ..TEST
};

const CXX20: Flags = Flags {
    std: Std::Cxx20,
    ..TEST
};

const CXX23: Flags = Flags {
    std: Std::Cxx23,
    ..TEST
};

/// The compile of `source` to `object` with `compiler`, or `None` when the
/// compiler is missing and that is allowed. Sources are UTF-8, as cuno
/// compiles them (`/utf-8`).
fn compile(compiler: Compiler, flags: Flags, source: &Path, object: &str) -> Option<Command> {
    let mut cmd = require_driver(compiler, flags.std.language())?;
    let cxx = flags.std.language() == Language::Cxx;
    let include = headers();
    match compiler {
        Compiler::Msvc | Compiler::ClangCl => {
            cmd.args(["/nologo", "/c", "/WX", "/utf-8"]);
            cmd.args(promised(compiler, flags.std.language()));
            cmd.arg(format!("/I{}", include.display()));
            cmd.arg(match flags.std {
                Std::C11 => "/std:c11",
                Std::Cxx17 => "/std:c++17",
                Std::Cxx20 => "/std:c++20",
                // As cuno passes `cxx-std = "c++23"`: clang-cl ignores
                // `/std:c++23`, so it gets clang's own switch.
                Std::Cxx23 if compiler == Compiler::ClangCl => "/clang:-std=c++23",
                Std::Cxx23 => "/std:c++23",
            });
            if cxx && flags.exceptions {
                cmd.arg("/EHsc");
            }
            if cxx && !flags.exceptions {
                cmd.arg("/D_HAS_EXCEPTIONS=0");
            }
            if flags.test {
                cmd.arg("/DCUNO_TEST");
                // What cuno gives each C file it compiles with cl
                // (testing.md, "Common rules"): a value of its own.
                if compiler == Compiler::Msvc && !cxx {
                    let unit: String = object
                        .chars()
                        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                        .collect();
                    cmd.arg(format!("/DCUNO_TEST_UNIT=u_{unit}"));
                }
            }
            if flags.lto {
                cmd.args(match compiler {
                    Compiler::Msvc => ["/O2", "/GL"],
                    _ => ["/O2", "-flto"],
                });
            }
            cmd.arg(source).arg(format!("/Fo{object}"));
        }
        Compiler::Clang | Compiler::AppleClang | Compiler::Gcc => {
            cmd.args(["-c", "-Werror"]);
            cmd.args(promised(compiler, flags.std.language()));
            cmd.arg("-I");
            cmd.arg(&include);
            cmd.arg(match flags.std {
                Std::C11 => "-std=c11",
                Std::Cxx17 => "-std=c++17",
                Std::Cxx20 => "-std=c++20",
                // As cuno passes it to Apple Clang, which `gcc` is on
                // macOS: `c++23` came with LLVM 17's.
                Std::Cxx23 if cfg!(target_os = "macos") => "-std=c++2b",
                Std::Cxx23 => "-std=c++23",
            });
            if cxx && !flags.exceptions {
                cmd.arg("-fno-exceptions");
            }
            if flags.test {
                cmd.arg("-DCUNO_TEST");
            }
            if flags.lto {
                cmd.args(["-O2", "-flto"]);
            }
            cmd.arg(source).arg("-o").arg(object);
        }
    }
    Some(cmd)
}

/// Compiles each of `sources` (in the project) with its flags, and the
/// runtime when `runtime`, then links them into `exe`, returning the link's
/// result and the executable's path. Panics on any compiler error or
/// warning; `None` when the compiler is missing.
fn compile_and_link(
    p: &Project,
    compiler: Compiler,
    sources: &[(&str, Flags)],
    runtime: bool,
    exe: &str,
) -> Option<(Run, PathBuf)> {
    let main = headers().join("cuno").join("test_main.c");
    let mut all: Vec<(PathBuf, Flags)> = sources
        .iter()
        .map(|(source, flags)| (p.path().join(source), *flags))
        .collect();
    let lto = sources.iter().any(|(_, flags)| flags.lto);
    if runtime {
        all.push((main, Flags { lto, ..TEST }));
    }
    let mut objects = Vec::new();
    for (i, (source, flags)) in all.iter().enumerate() {
        let object = format!("{exe}-{i}.obj");
        let run = p.run_command(compile(compiler, *flags, source, &object)?);
        assert_eq!(
            run.code,
            Some(0),
            "{} {}:\n{}{}",
            compiler.name(),
            source.display(),
            run.stdout,
            run.stderr
        );
        objects.push(object);
    }
    let mut link = require_driver(compiler, Language::Cxx)?;
    let exe = format!("{exe}{}", std::env::consts::EXE_SUFFIX);
    match compiler {
        Compiler::Msvc => {
            link.arg("/nologo").args(&objects).arg(format!("/Fe:{exe}"));
            if lto {
                link.args(["/link", "/LTCG"]);
            }
        }
        Compiler::ClangCl => {
            link.arg("/nologo").args(&objects).arg(format!("/Fe:{exe}"));
            if lto {
                link.arg("-fuse-ld=lld");
            }
        }
        Compiler::Clang | Compiler::AppleClang => {
            link.args(&objects).arg("-o").arg(&exe);
            if lto {
                link.arg("-flto");
                // As cuno links (build.md, "Linking"): lld on Windows, the
                // system's `ld` and Clang's LTO plugin on Linux.
                if cfg!(windows) {
                    link.arg("-fuse-ld=lld");
                }
            }
        }
        Compiler::Gcc => {
            link.args(&objects).arg("-o").arg(&exe);
            if lto {
                link.arg("-flto");
            }
            // MinGW's C++ runtime linked in: the executables here are run
            // directly, without the compiler's directory that cuno puts on
            // `PATH`, so another toolchain's libstdc++-6.dll would be loaded.
            if cfg!(windows) {
                link.args(["-static-libstdc++", "-static-libgcc"]);
            }
        }
    }
    let path = p.path().join(&exe);
    Some((p.run_command(link), path))
}

/// [`compile_and_link`], panicking unless the link succeeds.
fn build(
    p: &Project,
    compiler: Compiler,
    sources: &[(&str, Flags)],
    runtime: bool,
    exe: &str,
) -> Option<PathBuf> {
    let (run, exe) = compile_and_link(p, compiler, sources, runtime, exe)?;
    assert_eq!(
        run.code,
        Some(0),
        "{} link:\n{}{}",
        compiler.name(),
        run.stdout,
        run.stderr
    );
    Some(exe)
}

/// Runs `exe` with `args` as cuno does, with `CUNO_TEST_RESULT` naming
/// `result`, returning its exit code and the records it wrote. Each record's
/// tab-separated fields are joined with spaces, and a file in a `fail` or
/// `test` record is reduced to its name (compilers spell `__FILE__`
/// differently). Also asserts that the file's lines end in LF alone.
fn records(p: &Project, exe: &Path, args: &[&str], result: &Path) -> (Option<i32>, String) {
    let _ = std::fs::remove_file(result);
    let mut cmd = Command::new(exe);
    cmd.args(args);
    let run = p.run_command_with(cmd, &[("CUNO_TEST_RESULT", result.to_str().unwrap())]);
    let bytes = std::fs::read(result).unwrap_or_default();
    assert!(
        !bytes.contains(&b'\r'),
        "{exe:?} {args:?}: a CR in the result file"
    );
    let text = String::from_utf8(bytes).expect("the result file is UTF-8");
    let events: Vec<String> = text
        .lines()
        .map(|line| {
            let mut fields: Vec<&str> = line.split('\t').collect();
            let file = match fields[0] {
                "fail" => 1,
                "test" => 2,
                _ => 0,
            };
            if file != 0 {
                fields[file] = fields[file].rsplit(['/', '\\']).next().unwrap();
            }
            if fields[0] == "fail" {
                // As a failure is shown: `file:line message`.
                return format!("fail {}:{} {}", fields[1], fields[2], fields[3]);
            }
            fields.join(" ")
        })
        .collect();
    (run.code, events.join("\n"))
}

/// Runs one test of `exe` as cuno does: [`records`] of `--exact name`.
fn exact(p: &Project, exe: &Path, name: &str) -> (Option<i32>, String) {
    records(p, exe, &["--exact", name], &p.path().join("result.txt"))
}

/// The `test` records `exe --list` writes, one per line.
fn list(p: &Project, exe: &Path) -> String {
    let (code, text) = records(p, exe, &["--list"], &p.path().join("list.txt"));
    assert_eq!(code, Some(0), "{exe:?} --list");
    text
}

/// The names `exe --list` reports, one per line.
fn names(p: &Project, exe: &Path) -> String {
    list(p, exe)
        .lines()
        .map(|record| {
            // `test <name> <file> <line> <api> <unit>`, where only the
            // name may hold spaces.
            let fields: Vec<&str> = record.rsplitn(5, ' ').collect();
            format!("{}\n", fields[4].strip_prefix("test ").unwrap())
        })
        .collect()
}

const C_TESTS: &str = r#"#include <cuno/test.h>

static int add(int a, int b) { return a + b; }

cuno_test("c_passes") {
    cuno_check_eq(add(1, 2), 3);
    cuno_check(add(1, 1) == 2);
    cuno_check_false(add(1, 1) == 3);
    cuno_check_approx(0.1 + 0.2, 0.3, 1e-9);
    cuno_check_lt(-1, 1u);
    cuno_check_ne((const char *)0, "x");
}

cuno_test("c_check_goes_on") {
    cuno_info("context %d", 7);
    cuno_check_eq(add(1, 2), 4);
    cuno_check_ge(1, 2);
}

cuno_test("c_require_ends") {
    cuno_require_eq(add(0, 0), 1);
    cuno_check(1 == 2);
}

cuno_test("c_skips") {
    cuno_skip("not today");
}
"#;

const CXX17_TESTS: &str = r#"#include <cuno/test.h>
#include <vector>

cuno_test("cxx17_passes") {
    std::vector<int> v{1};
    cuno_check_eq(v.size(), 1u);
    cuno_check_eq(nullptr, nullptr);
}

cuno_test("cxx17_fails") {
    cuno_require_false(true);
}
"#;

/// The macro API's tests for one C++ standard, every name starting with
/// `prefix` (names must differ within one executable). The file stops
/// unless it is compiled as at least `std`, so that a flag the compiler
/// ignored cannot pass as that standard: `_MSVC_LANG` on cl and clang-cl,
/// whose `__cplusplus` stays 199711 without `/Zc:__cplusplus`.
fn cxx_tests(prefix: &str, std: Std) -> String {
    let below = match std {
        Std::Cxx20 => "< 202002L",
        // GCC before 14 calls C++23 202100.
        Std::Cxx23 => "<= 202002L",
        Std::C11 | Std::Cxx17 => unreachable!("C and C++17 have their own sources"),
    };
    CXX_TESTS.replace("cxx_", prefix).replace("BELOW", below)
}

const CXX_TESTS: &str = r#"#include <cuno/test.h>
#include <vector>
#if (defined(_MSVC_LANG) ? _MSVC_LANG : __cplusplus) BELOW
#error "not compiled as the standard this test names"
#endif
cuno_test("cxx_passes") {
    std::vector<int> v{1, 2, 3};
    cuno_check_eq(v.size(), 3u);
    cuno_check(true);
    cuno_check_approx(0.1 + 0.2, 0.3, 1e-9);
    cuno_check_ne(v.data(), nullptr);
}
cuno_test("cxx_check_goes_on") {
    cuno_info("n = %d", 42);
    cuno_check_eq(1 + 2, 4);
    cuno_check_lt(2, 1);
}
cuno_test("cxx_require_ends") {
    cuno_require(false);
    cuno_check(false);
}
cuno_test("cxx_skips") { cuno_skip("later"); }
"#;

/// What [`cxx_tests`] reports, test by test, for the file `file` and the
/// names starting with `prefix`.
fn cxx_expected(file: &str, prefix: &str) -> Vec<(String, i32, String)> {
    [
        ("passes", 0, "done".to_owned()),
        (
            "check_goes_on",
            1,
            format!(
                "info n = 42\n\
                 fail {file}:15 eq(1 + 2, 4) failed\\n  left:  3\\n  right: 4\n\
                 fail {file}:16 lt(2, 1) failed\\n  left:  2\\n  right: 1\n\
                 done"
            ),
        ),
        (
            "require_ends",
            1,
            format!("fail {file}:19 require(false) failed\ndone"),
        ),
        ("skips", 0, "skip later".to_owned()),
    ]
    .into_iter()
    .map(|(name, code, events)| (format!("{prefix}{name}"), code, events))
    .collect()
}

/// Every test, in C, C++17, C++20 and C++23 in one executable (a package
/// may mix the two languages, testing.md, "Common rules"), written with the
/// one macro API, is listed once, runs alone, and reports through the
/// result file: failures with their place and values, `info`, skips, a
/// `require` that ends the test, and the exit code.
///
/// Mutations, each failing this test:
/// - register nothing in `cuno_test`;
/// - drop the Clang branch's `constructor` attribute (Clang registers no C
///   test);
/// - let `cuno_test_compare` pass a failed comparison;
/// - let a fatal failure return (the check after a `require` reports);
/// - write `done` before running the test, or not at all;
/// - compare a negative signed value as unsigned (`-1 < 1u` fails);
/// - in `CUNO_TEST_TRUTH`, add two enumerators of different enumerations
///   (`expected + 0 * (CUNO_TEST_EQ + CUNO_TEST_SIGNED)`), valid C and
///   C++17 that C++20 deprecates: every C++20 and C++23 file stops under
///   the promised flags while C and C++17 still compile.
#[test]
fn tests_register_run_and_report_on_every_compiler() {
    for &compiler in COMPILERS {
        let p = Project::new()
            .file("c_tests.c", C_TESTS)
            .file("cxx17_tests.cpp", CXX17_TESTS)
            .file("cxx20_tests.cpp", &cxx_tests("cxx20_", Std::Cxx20))
            .file("cxx23_tests.cpp", &cxx_tests("cxx23_", Std::Cxx23));
        let Some(exe) = build(
            &p,
            compiler,
            &[
                ("c_tests.c", TEST),
                ("cxx17_tests.cpp", CXX17),
                ("cxx20_tests.cpp", CXX20),
                ("cxx23_tests.cpp", CXX23),
            ],
            true,
            "tests",
        ) else {
            continue;
        };
        let who = compiler.name();
        assert_eq!(
            names(&p, &exe),
            "c_passes\nc_check_goes_on\nc_require_ends\nc_skips\n\
             cxx17_passes\ncxx17_fails\n\
             cxx20_passes\ncxx20_check_goes_on\ncxx20_require_ends\ncxx20_skips\n\
             cxx23_passes\ncxx23_check_goes_on\ncxx23_require_ends\ncxx23_skips\n",
            "{who}"
        );
        let mut expected: Vec<(String, i32, String)> = [
            ("c_passes", 0, "done"),
            (
                "c_check_goes_on",
                1,
                "info context 7\n\
                 fail c_tests.c:16 eq(add(1, 2), 4) failed\\n  left:  3\\n  right: 4\n\
                 fail c_tests.c:17 ge(1, 2) failed\\n  left:  1\\n  right: 2\n\
                 done",
            ),
            (
                "c_require_ends",
                1,
                "fail c_tests.c:21 eq(add(0, 0), 1) failed\\n  left:  0\\n  right: 1\ndone",
            ),
            ("c_skips", 0, "skip not today"),
            ("cxx17_passes", 0, "done"),
            (
                "cxx17_fails",
                1,
                "fail cxx17_tests.cpp:11 require_false(true) failed\ndone",
            ),
        ]
        .into_iter()
        .map(|(name, code, events)| (name.to_owned(), code, events.to_owned()))
        .collect();
        expected.extend(cxx_expected("cxx20_tests.cpp", "cxx20_"));
        expected.extend(cxx_expected("cxx23_tests.cpp", "cxx23_"));
        for (name, code, events) in expected {
            assert_eq!(
                exact(&p, &exe, &name),
                (Some(code), events),
                "{who}: {name}"
            );
        }
    }
}

/// `require` ends a test with exceptions disabled, as games build
/// (testing.md, "Common rules"), in C++20 and C++23.
///
/// Mutation: let a fatal failure return instead of ending the process
/// (the check after `require` reports), or put a `try`/`catch` in the C++
/// comparison helper (the files do not compile without exceptions); this
/// test fails.
#[test]
fn require_ends_a_test_without_exceptions() {
    for &compiler in COMPILERS {
        let p = Project::new()
            .file("t20.cpp", &cxx_tests("cxx20_", Std::Cxx20))
            .file("t23.cpp", &cxx_tests("cxx23_", Std::Cxx23));
        let off = |std| Flags {
            std,
            exceptions: false,
            ..TEST
        };
        let Some(exe) = build(
            &p,
            compiler,
            &[("t20.cpp", off(Std::Cxx20)), ("t23.cpp", off(Std::Cxx23))],
            true,
            "t",
        ) else {
            continue;
        };
        for (file, prefix) in [("t20.cpp", "cxx20_"), ("t23.cpp", "cxx23_")] {
            let name = format!("{prefix}require_ends");
            assert_eq!(
                exact(&p, &exe, &name),
                (
                    Some(1),
                    format!("fail {file}:19 require(false) failed\ndone")
                ),
                "{}: {name}",
                compiler.name()
            );
        }
    }
}

const SHARED_HPP: &str = r#"#include <cuno/test.h>
inline int twice(int x) { return 2 * x; }
cuno_test("twice doubles") { cuno_check_eq(twice(2), 4); }
"#;

/// `--list` writes a record for every registration, with the place it
/// names, `macro` and unit 0, and leaves telling tests apart to cuno
/// (testing.md, "Common rules"): a C++ test in a header two files include
/// is listed twice from one place, and two tests of one name are listed
/// from their own places. `--exact` runs the first registration, here the
/// one that passes.
///
/// Mutations:
/// - list each name once
/// - drop a field from the `test` record
/// - write another api than `macro`, or another unit than 0
/// - run the last registration of a name
///
/// Each of these makes this test fail.
#[test]
fn every_registration_is_listed_with_its_place() {
    for &compiler in COMPILERS {
        let p = Project::new()
            .file("shared.hpp", SHARED_HPP)
            .file(
                "a.cpp",
                "#include \"shared.hpp\"\ncuno_test(\"same\") { cuno_check(1); }\n",
            )
            .file(
                "b.cpp",
                "#include \"shared.hpp\"\n\ncuno_test(\"same\") { cuno_check(0); }\n",
            );
        let Some(exe) = build(
            &p,
            compiler,
            &[("a.cpp", CXX20), ("b.cpp", CXX23)],
            true,
            "shared",
        ) else {
            continue;
        };
        let who = compiler.name();
        let text = list(&p, &exe);
        let mut listed: Vec<&str> = text.lines().collect();
        listed.sort_unstable();
        assert_eq!(
            listed,
            [
                "test same a.cpp 2 macro 0",
                "test same b.cpp 3 macro 0",
                "test twice doubles shared.hpp 3 macro 0",
                "test twice doubles shared.hpp 3 macro 0",
            ],
            "{who}"
        );
        assert_eq!(
            exact(&p, &exe, "same"),
            (Some(0), "done".to_owned()),
            "{who}"
        );
        assert_eq!(
            exact(&p, &exe, "twice doubles"),
            (Some(0), "done".to_owned()),
            "{who}"
        );
    }
}

/// On every compiler, in C, C++17 and C++23, a macro test is named by a string
/// with spaces and non-ASCII characters, and tests on the same line of two
/// files both register and run by that name.
///
/// Mutation: register under the line instead of the name, or drop
/// `CUNO_TEST_UNIT` from the MSVC registration's name; this test fails.
#[test]
fn a_string_name_registers_on_every_compiler() {
    for &compiler in COMPILERS {
        let p = Project::new()
            .file(
                "a.c",
                "#include <cuno/test.h>\ncuno_test(\"vector push 🧠\") { cuno_check(1); }\n",
            )
            .file(
                "b.c",
                "#include <cuno/test.h>\ncuno_test(\"b: same line\") { cuno_check(1); }\n",
            )
            .file(
                "c.cpp",
                "#include <cuno/test.h>\ncuno_test(\"c++17: 足し算\") { cuno_check(1); }\n",
            )
            .file(
                "d.cpp",
                "#include <cuno/test.h>\ncuno_test(\"c++23: 引き算\") { cuno_check(1); }\n",
            );
        let Some(exe) = build(
            &p,
            compiler,
            &[
                ("a.c", TEST),
                ("b.c", TEST),
                ("c.cpp", CXX17),
                ("d.cpp", CXX23),
            ],
            true,
            "s",
        ) else {
            continue;
        };
        let who = compiler.name();
        let mut listed: Vec<String> = names(&p, &exe).lines().map(str::to_owned).collect();
        listed.sort();
        assert_eq!(
            listed,
            [
                "b: same line",
                "c++17: 足し算",
                "c++23: 引き算",
                "vector push 🧠"
            ],
            "{who}"
        );
        for name in &listed {
            assert_eq!(
                exact(&p, &exe, name),
                (Some(0), "done".to_owned()),
                "{who}: {name}"
            );
        }
    }
}

/// A C test build by MSVC without `CUNO_TEST_UNIT`, one made outside cuno,
/// stops with the header's own message rather than with a link error or a
/// test that silently does not register (testing.md, "Common rules").
///
/// Mutation: remove the header's `#error`; this test fails.
#[cfg(windows)] // MSVC is Windows' alone.
#[test]
fn an_msvc_c_test_build_needs_its_unit() {
    let p = Project::new().file(
        "t.c",
        "#include <cuno/test.h>\ncuno_test(\"x\") { cuno_check(1); }\n",
    );
    let Some(mut cmd) = require_driver(Compiler::Msvc, Language::C) else {
        return;
    };
    cmd.args(["/nologo", "/c", "/utf-8", "/DCUNO_TEST"])
        .arg(format!("/I{}", headers().display()))
        .arg(p.path().join("t.c"))
        .arg("/Fot.obj");
    let run = p.run_command(cmd);
    assert_ne!(run.code, Some(0));
    assert!(
        run.stdout
            .contains("cuno_test: CUNO_TEST_UNIT is not defined; build the tests with cuno test"),
        "{}{}",
        run.stdout,
        run.stderr
    );
}

/// The macro API's registrations are marked `macro`, unit 0, so that cuno
/// can refuse one compiled more than once (a test in a header). Every compiler
/// lists both: on MSVC each C file's registration has a name of its own,
/// made with its `CUNO_TEST_UNIT` (testing.md, "Common rules").
///
/// Mutation: mark a registration other than `macro`, leave `CUNO_TEST_UNIT` out
/// of the MSVC name (a link error), or leave it out and make the name
/// `selectany` (one registration silently gone); this test fails.
#[test]
fn a_macro_test_in_a_header_is_listed_or_refused() {
    for &compiler in COMPILERS {
        let p = Project::new()
            .file(
                "shared.h",
                "#include <cuno/test.h>\ncuno_test(\"in_header\") {}\n",
            )
            .file("a.c", "#include \"shared.h\"\n")
            .file("b.c", "#include \"shared.h\"\n");
        let Some((run, exe)) =
            compile_and_link(&p, compiler, &[("a.c", TEST), ("b.c", TEST)], true, "h")
        else {
            continue;
        };
        let who = compiler.name();
        assert_eq!(run.code, Some(0), "{who}: {}{}", run.stdout, run.stderr);
        assert_eq!(
            list(&p, &exe),
            "test in_header shared.h 2 macro 0\ntest in_header shared.h 2 macro 0",
            "{who}"
        );
    }
}

/// Every C and C++20 test registers through link-time optimisation, which
/// drops what nothing refers to (`lto = true`, build.md). A C package is
/// built on its own: a C++ object in the same executable keeps MSVC's
/// initialiser section alive and would hide the loss.
///
/// Mutation: make the MSVC registration pointer static again (and drop its
/// `/include`); MSVC then lists no C test and this test fails.
#[test]
fn registration_survives_link_time_optimisation() {
    for &compiler in COMPILERS {
        let p = Project::new()
            .file(
                "c.c",
                "#include <cuno/test.h>\ncuno_test(\"in_c\") { cuno_check(1); }\n",
            )
            .file(
                "cxx.cpp",
                "#include <cuno/test.h>\ncuno_test(\"in cxx\") { cuno_check(1); }\n",
            );
        let c = Flags { lto: true, ..TEST };
        let cxx = Flags { lto: true, ..CXX20 };
        let Some(c_exe) = build(&p, compiler, &[("c.c", c)], true, "c") else {
            continue;
        };
        let Some(cxx_exe) = build(&p, compiler, &[("cxx.cpp", cxx)], true, "cxx") else {
            continue;
        };
        let who = compiler.name();
        assert_eq!(names(&p, &c_exe), "in_c\n", "{who}");
        assert_eq!(
            exact(&p, &c_exe, "in_c"),
            (Some(0), "done".to_owned()),
            "{who}"
        );
        assert_eq!(names(&p, &cxx_exe), "in cxx\n", "{who}");
    }
}

/// GCC compiles tests, in C, C++17, C++20 and C++23, and the runtime
/// without a `note:`: a value travels by pointer, since passing or
/// returning the union holding a `long double` by value makes GCC note its
/// ABI change in GCC 4.4 (`-Wpsabi`), which `-Werror` does not stop. Linux
/// only: MinGW's GCC passes that union by reference anyway and notes
/// nothing.
///
/// Mutation: make `cuno_test_format` take its value by value again; GCC
/// notes the ABI change in the runtime and this test fails.
#[cfg(target_os = "linux")]
#[test]
fn gcc_notes_nothing_in_the_headers() {
    let cxx = "#include <cuno/test.h>\n\
               cuno_test(\"values\") {\n\
                   long double x = 1.5L;\n\
                   cuno_check_eq(1, 1);\n\
                   cuno_check_eq(2.0f, 2.0f);\n\
                   cuno_check_eq(x, x);\n\
                   cuno_check_approx(1.0, 1.0, 0.1);\n\
               }\n";
    let p = Project::new()
        .file(
            "c.c",
            "#include <cuno/test.h>\n\
             cuno_test(\"values\") {\n\
                 long double x = 1.5L;\n\
                 cuno_check_eq(1, 1);\n\
                 cuno_check_eq(2.0, 2.0);\n\
                 cuno_check_eq(x, x);\n\
                 cuno_check_approx(1.0, 1.0, 0.1);\n\
             }\n",
        )
        .file("cxx17.cpp", cxx)
        .file("cxx20.cpp", cxx)
        .file("cxx23.cpp", cxx);
    let main = headers().join("cuno").join("test_main.c");
    let sources = [
        (p.path().join("c.c"), TEST),
        (p.path().join("cxx17.cpp"), CXX17),
        (p.path().join("cxx20.cpp"), CXX20),
        (p.path().join("cxx23.cpp"), CXX23),
        (main, TEST),
    ];
    for (i, (source, flags)) in sources.iter().enumerate() {
        let Some(cmd) = compile(Compiler::Gcc, *flags, source, &format!("o{i}.obj")) else {
            return;
        };
        let run = p.run_command(cmd);
        assert_eq!(run.code, Some(0), "{}:\n{}", source.display(), run.stderr);
        assert!(
            !run.stderr.contains("note:"),
            "{}:\n{}",
            source.display(),
            run.stderr
        );
    }
}

/// Without `CUNO_TEST`, a file holding tests compiles with no warning and
/// runs no test code, in C, C++17, C++20 and C++23: it links without the
/// runtime (testing.md, "Common rules").
///
/// Mutation: register in a normal build; the link fails on the runtime's
/// missing symbols and this test fails.
#[test]
fn a_normal_build_compiles_no_test() {
    let program = "int main(void) { return add(1, 2) == 3 ? 0 : 1; }\n";
    for &compiler in COMPILERS {
        let p = Project::new()
            .file("c.c", &format!("{C_TESTS}{program}"))
            .file("cxx17.cpp", CXX17_TESTS)
            .file("cxx20.cpp", &cxx_tests("cxx20_", Std::Cxx20))
            .file("cxx23.cpp", &cxx_tests("cxx23_", Std::Cxx23));
        let normal = |std| Flags {
            std,
            test: false,
            ..TEST
        };
        let Some(exe) = build(
            &p,
            compiler,
            &[
                ("c.c", normal(Std::C11)),
                ("cxx17.cpp", normal(Std::Cxx17)),
                ("cxx20.cpp", normal(Std::Cxx20)),
                ("cxx23.cpp", normal(Std::Cxx23)),
            ],
            false,
            "normal",
        ) else {
            continue;
        };
        let run = p.run(&exe, &[]);
        assert_eq!(run.code, Some(0), "{}", compiler.name());
    }
}

/// A crash declared in a test, in C and in each C++ standard, under the
/// promised warning flags: with `CUNO_TEST` the test writes the `crash`
/// record with its text when it reaches the declaration; without, it
/// compiles to nothing that needs the runtime (testing.md, "Tests that
/// expect a crash", "Common rules").
///
/// Mutations:
/// - write no record, or another text
/// - pass the text through an old-style cast
/// - leave `cuno_expect_crash` undefined without `CUNO_TEST`
///
/// Each of these makes this test fail.
#[test]
fn a_crash_test_registers_and_builds_cleanly() {
    let source = |name: &str| {
        format!("#include <cuno/test.h>\ncuno_test(\"{name}\") {{ cuno_expect_crash(\"why\"); }}\n")
    };
    let main = "int main(void) { return 0; }\n";
    for &compiler in COMPILERS {
        let p = Project::new()
            .file("c.c", &source("c stops"))
            .file("main.c", main)
            .file("cxx17.cpp", &source("cxx17 stops"))
            .file("cxx20.cpp", &source("cxx20 stops"))
            .file("cxx23.cpp", &source("cxx23 stops"));
        let files = |test: bool| {
            [
                (
                    "c.c",
                    Flags {
                        std: Std::C11,
                        test,
                        ..TEST
                    },
                ),
                ("cxx17.cpp", Flags { test, ..CXX17 }),
                ("cxx20.cpp", Flags { test, ..CXX20 }),
                ("cxx23.cpp", Flags { test, ..CXX23 }),
            ]
        };
        let Some(exe) = build(&p, compiler, &files(true), true, "crash") else {
            continue;
        };
        for name in ["c stops", "cxx17 stops", "cxx20 stops", "cxx23 stops"] {
            assert_eq!(
                exact(&p, &exe, name),
                (Some(0), "crash why\ndone".to_owned()),
                "{} {name}",
                compiler.name()
            );
        }
        let mut normal_files = files(false).to_vec();
        normal_files.push((
            "main.c",
            Flags {
                std: Std::C11,
                test: false,
                ..TEST
            },
        ));
        let Some(normal) = build(&p, compiler, &normal_files, false, "normal") else {
            continue;
        };
        assert_eq!(p.run(&normal, &[]).code, Some(0), "{}", compiler.name());
    }
}

const EDGE_CPP: &str = r#"#include <climits>
#include <cuno/test.h>
cuno_test("signs") { unsigned max = UINT_MAX; cuno_check_eq(-1, max); cuno_check_lt(-1, 0u); }
cuno_test("escapes") { cuno_info("a\tb\\c\rd"); }
cuno_test("floats") { cuno_check_approx(1.5, 2.0, 0.25); cuno_check_eq(0.5, 0.25); }
cuno_test("null pointer") { const char *p = nullptr; cuno_check_ne(p, nullptr); }
"#;

const EDGE_C: &str = r#"#include <cuno/test.h>
cuno_test("c_floats") {
    cuno_info("x=%Lg", 1.5L);
    cuno_check_approx(1.5, 2.0, 0.25);
    cuno_check_eq(0.5, 0.25);
}
"#;

/// The values a failure shows, and the result file's escaping, exactly.
///
/// Mutations, each failing this test:
/// - give `int` the unsigned kind among C++'s `cuno_test_value_of`
///   overloads, so `eq(-1, max)` shows another left;
/// - drop the escaping of a tab, CR or backslash in `cuno_test_field` (the
///   line splits where cuno reads a field);
/// - show floating-point values, or `approx`'s two sides, any other way
///   (MinGW's long double through the UCRT's `snprintf`, or a `cuno_info`
///   of one through its `vsnprintf`, shows garbage);
/// - show a null pointer with `%p` rather than as `NULL`.
#[test]
fn failures_show_their_values_and_fields_are_escaped() {
    for &compiler in COMPILERS {
        let p = Project::new()
            .file("edge.cpp", EDGE_CPP)
            .file("edge.c", EDGE_C);
        let Some(exe) = build(
            &p,
            compiler,
            &[("edge.cpp", CXX20), ("edge.c", TEST)],
            true,
            "edge",
        ) else {
            continue;
        };
        let expected: [(&str, i32, &str); 5] = [
            (
                "signs",
                1,
                "fail edge.cpp:3 eq(-1, max) failed\\n  left:  -1\\n  right: 4294967295\ndone",
            ),
            ("escapes", 0, "info a\\tb\\\\c\\rd\ndone"),
            (
                "floats",
                1,
                "fail edge.cpp:5 approx(1.5, 2.0, 0.25) failed\\n  left:  1.5\\n  right: 2\n\
                 fail edge.cpp:5 eq(0.5, 0.25) failed\\n  left:  0.5\\n  right: 0.25\n\
                 done",
            ),
            (
                "null pointer",
                1,
                "fail edge.cpp:6 ne(p, nullptr) failed\\n  left:  NULL\\n  right: NULL\ndone",
            ),
            (
                "c_floats",
                1,
                "info x=1.5\n\
                 fail edge.c:4 approx(1.5, 2.0, 0.25) failed\\n  left:  1.5\\n  right: 2\n\
                 fail edge.c:5 eq(0.5, 0.25) failed\\n  left:  0.5\\n  right: 0.25\n\
                 done",
            ),
        ];
        for (name, code, events) in expected {
            assert_eq!(
                exact(&p, &exe, name),
                (Some(code), events.to_owned()),
                "{}: {name}",
                compiler.name()
            );
        }
    }
}

const TEXT_C: &str = r#"#include <stddef.h>
#include <cuno/test.h>
cuno_test("c_text") {
    char buf[4] = {'a', 'b', 'c', 0};
    const char *none = NULL;
    cuno_check_eq(buf, "abc");
    cuno_check_lt("ab", "abc");
    cuno_check_eq(none, NULL);
    cuno_check_ne(none, "x");
    cuno_check_eq("a\tb\"c\\", "abd");
    cuno_check_eq(none, "x");
}
cuno_test("c_long") {
    char big[301];
    int i;
    for (i = 0; i < 300; i++) {
        big[i] = (char)('a' + i % 26);
    }
    big[300] = 0;
    cuno_check_eq(big, "x");
}
"#;

const SHOWN_CPP: &str = r#"#include <ostream>
#include <string>
#include <string_view>
#include <cuno/test.h>
struct Vec3 { int x, y, z; };
inline bool operator==(const Vec3 &a, const Vec3 &b) { return a.x == b.x && a.y == b.y && a.z == b.z; }
inline std::ostream &operator<<(std::ostream &o, const Vec3 &v) { return o << "(" << v.x << ", " << v.y << ", " << v.z << ")"; }
enum class State : unsigned char { idle, running = 200 };
cuno_test("cxx_text") {
    std::string s = "abc";
    const char *none = nullptr;
    cuno_check_eq(s, "abc");
    cuno_check_eq(std::string_view("abc"), s);
    cuno_check_eq(s.c_str(), s);
    cuno_check_lt(s, std::string("abd"));
    cuno_check_eq(none, nullptr);
    cuno_check_ne(none, s);
    cuno_check_eq(s, std::string("ab\ncd"));
}
cuno_test("cxx_enum") { cuno_check_eq(State::running, State::running); cuno_check_eq(State::idle, State::running); }
cuno_test("cxx_shown") { cuno_check_eq((Vec3{1, 2, 3}), (Vec3{1, 2, 3})); cuno_check_eq((Vec3{1, 2, 3}), (Vec3{1, 2, 4})); }
"#;

const UNSHOWN_CPP: &str = r#"#include <cuno/test.h>
struct Vec2 { int x, y; };
inline bool operator==(const Vec2 &a, const Vec2 &b) { return a.x == b.x && a.y == b.y; }
cuno_test("cxx_unshown") { cuno_check_eq((Vec2{1, 2}), (Vec2{1, 2})); cuno_check_eq((Vec2{1, 2}), (Vec2{1, 3})); }
"#;

/// Text compares by its characters and other C++ values through their own
/// operators, and a failure shows each as `testing.md`, "Comparing and
/// displaying values", says: text quoted and escaped, cut at 256 bytes
/// with its size; a null text as `NULL`; a scoped enum as its underlying
/// value; a type through `operator<<` where `<ostream>` came first, and as
/// `{?}` where it did not. A pointer against text compares addresses.
///
/// Mutations, each failing this test:
/// - compare two texts by their addresses again (`cuno_test_order`), or
///   drop `char *` from C's `_Generic`, or C++'s text check;
/// - drop the escape of a tab, quote, backslash or newline, or the cut
///   after 256 bytes, in `cuno_test_format_text` (the other escapes are
///   [`the_edges_of_comparing_text_and_cxx_values`]'s);
/// - read a null text rather than comparing it unread;
/// - take a scoped enum other than as its underlying value;
/// - ignore `<ostream>`'s marker (`CUNO_TEST_SHOWS`), or show `{?}` for a
///   type with `operator<<`.
#[test]
fn text_and_cxx_values_compare_and_show_as_they_are() {
    for &compiler in COMPILERS {
        let p = Project::new()
            .file("text.c", TEXT_C)
            .file("shown.cpp", SHOWN_CPP)
            .file("unshown.cpp", UNSHOWN_CPP);
        let Some(exe) = build(
            &p,
            compiler,
            &[
                ("text.c", TEST),
                ("shown.cpp", CXX17),
                ("unshown.cpp", CXX17),
            ],
            true,
            "text",
        ) else {
            continue;
        };
        let alphabet: String = (0..=255u8).map(|i| char::from(b'a' + i % 26)).collect();
        let expected = [
            (
                "c_text",
                r#"fail text.c:10 eq("a\\tb\\"c\\\\", "abd") failed\n  left:  "a\\tb\\"c\\\\"\n  right: "abd"
fail text.c:11 eq(none, "x") failed\n  left:  NULL\n  right: "x"
done"#
                    .to_owned(),
            ),
            (
                "c_long",
                format!(
                    "fail text.c:20 eq(big, \"x\") failed\\n  left:  \"{alphabet}\" ... (300 bytes)\\n  right: \"x\"\ndone"
                ),
            ),
            (
                "cxx_text",
                r#"fail shown.cpp:18 eq(s, std::string("ab\\ncd")) failed\n  left:  "abc"\n  right: "ab\\ncd"
done"#
                    .to_owned(),
            ),
            (
                "cxx_enum",
                "fail shown.cpp:20 eq(State::idle, State::running) failed\\n  left:  0\\n  right: 200\ndone"
                    .to_owned(),
            ),
            (
                "cxx_shown",
                "fail shown.cpp:21 eq((Vec3{1, 2, 3}), (Vec3{1, 2, 4})) failed\\n  left:  (1, 2, 3)\\n  right: (1, 2, 4)\ndone"
                    .to_owned(),
            ),
            (
                "cxx_unshown",
                "fail unshown.cpp:4 eq((Vec2{1, 2}), (Vec2{1, 3})) failed\\n  left:  {?}\\n  right: {?}\ndone"
                    .to_owned(),
            ),
        ];
        for (name, events) in expected {
            assert_eq!(
                exact(&p, &exe, name),
                (Some(1), events),
                "{}: {name}",
                compiler.name()
            );
        }
    }
}

const EDGE_TEXT_C: &str = r#"#include <stddef.h>
#include <cuno/test.h>
static char sized[301];
static const char *filled(char c, int n) {
    int i;
    for (i = 0; i < n; i++) {
        sized[i] = c;
    }
    sized[n] = 0;
    return sized;
}
cuno_test("c_passes") {
    char buf[4] = {'a', 'b', 'c', 0};
    const char *s = buf;
    const char *none = NULL;
    const char *also_none = NULL;
    cuno_check_eq(s, "abc");
    cuno_check_gt("abc", "ab");
    cuno_check_ge("abd", "abc");
    cuno_check_le("abc", "abc");
    cuno_check_eq(none, also_none);
}
cuno_test("c_escapes") { cuno_check_eq("r\r\x01\x7F", "x"); }
cuno_test("c_256") { cuno_check_eq(filled('a', 256), "x"); }
cuno_test("c_widest") {
    static char left[301];
    int i;
    for (i = 0; i < 300; i++) {
        left[i] = 1;
    }
    left[300] = 0;
    cuno_check_eq(left, filled(2, 300));
}
cuno_test("c_text_against_pointer") {
    void *none = NULL;
    cuno_check_eq("abc", none);
}
"#;

/// A type both C++ files compare, with `operator<<` only where
/// `<ostream>` is included.
const PAIR: &str = "struct Pair { int a, b; };\n\
inline bool operator==(const Pair &x, const Pair &y) { return x.a == y.a && x.b == y.b; }\n";

const EDGE_SHOWN_CPP: &str = r#"#include <cstddef>
#include <ostream>
#include <string>
#include <string_view>
#include <vector>
#include <cuno/test.h>
PAIR
inline std::ostream &operator<<(std::ostream &o, const Pair &p) { return o << p.a << "/" << p.b; }
struct Ord { int v; };
inline bool operator==(Ord a, Ord b) { return a.v == b.v; }
inline bool operator!=(Ord a, Ord b) { return a.v != b.v; }
inline bool operator<(Ord a, Ord b) { return a.v < b.v; }
inline bool operator<=(Ord a, Ord b) { return a.v <= b.v; }
inline bool operator>(Ord a, Ord b) { return a.v > b.v; }
inline bool operator>=(Ord a, Ord b) { return a.v >= b.v; }
inline std::ostream &operator<<(std::ostream &o, Ord a) { return o << "ord " << a.v; }
struct Long { int n; };
inline bool operator==(Long a, Long b) { return a.n == b.n; }
inline std::ostream &operator<<(std::ostream &o, Long a) { for (int i = 0; i < a.n; i++) { o << 'x'; } return o; }
enum class Big : unsigned long long { top = 0xFFFFFFFFFFFFFFFFull };
cuno_test("cxx_operators") {
    cuno_check_ne((Ord{1}), (Ord{2}));
    cuno_check_le((Ord{1}), (Ord{1}));
    cuno_check_gt((Ord{2}), (Ord{1}));
    cuno_check_ge((Ord{1}), (Ord{1}));
    cuno_check_ne((Ord{1}), (Ord{1}));
    cuno_check_le((Ord{2}), (Ord{1}));
    cuno_check_gt((Ord{1}), (Ord{2}));
    cuno_check_ge((Ord{1}), (Ord{2}));
}
cuno_test("cxx_kinds") {
    char buf[4] = {'a', 'b', 'c', 0};
    char *mutable_text = buf;
    std::vector<char> v{'a', 'b'};
    cuno_check_eq(std::string_view(), "");
    cuno_check_eq(mutable_text, "abd");
    cuno_check_eq(buf, "abd");
    cuno_check_eq(v, (std::vector<char>{'a', 'c'}));
    cuno_check_eq(std::string("a\0b", 3), "a");
    cuno_check_eq(Big::top, Big{});
    cuno_check_eq((Long{4000}), (Long{1}));
    cuno_check_eq((Pair{1, 2}), (Pair{1, 3}));
}
cuno_test("cxx_require_text") { cuno_require_eq(std::string("a"), "b"); cuno_info("after"); }
cuno_test("cxx_require_type") { cuno_require_eq((Ord{1}), (Ord{2})); cuno_info("after"); }
cuno_test("cxx_null") { const char *none = nullptr; cuno_check_eq(none, NULL); }
"#;

const EDGE_UNSHOWN_CPP: &str = r#"#include <cuno/test.h>
PAIR
cuno_test("cxx_pair_unshown") { cuno_check_eq((Pair{1, 2}), (Pair{1, 3})); }
"#;

/// The edges of comparing text and C++ values (`testing.md`, "Comparing
/// and displaying values"), each with a check that a mutation turns:
/// `gt`, `ge` and `le` on text; two null texts equal; a `const char *` in
/// C; `\r`, control bytes and DEL escaped; exactly 256 bytes uncut; two
/// widest texts shown whole; every operator of a C++ type, passing and
/// failing, under its own name; a `char *` and a `char` array as text; a
/// default `std::string_view` equal to `""`; a `std::vector<char>` not
/// text; a `std::string`'s embedded `\0`; a 64-bit scoped enum; a long
/// `operator<<` cut with `...`; `cuno_require_` stopping the test on text
/// and on a C++ type; a type shown in one file and not in another;
/// `NULL` in C++ under `-Werror` (GCC's `-Wconversion-null`); and text
/// compared with a pointer shown as an address.
///
/// Mutations, each failing this test: in `cuno_test_order`, return `SAME`
/// for a longer text or `UNORDERED` for two nulls; drop `const char *` from
/// C's `_Generic`; drop the `\r` case or `c == 0x7F`; cut at 256 bytes
/// rather than after; shrink the failure message; swap an operator's
/// symbol or index in `CUNO_TEST_OPERATOR`; drop the `char *` or `char[N]`
/// text specialisation, or the `length()` requirement; measure a string
/// type to its first `\0`; take a scoped enum as `int`; drop the
/// streambuf's cut; pass `0` for `fatal`; pass `1` for `Shows`; give an
/// empty string type a null `data`; give `cuno_test_compare_of` its
/// template arguments explicitly; show text against a pointer as text.
#[test]
fn the_edges_of_comparing_text_and_cxx_values() {
    for &compiler in COMPILERS {
        let p = Project::new()
            .file("edge_text.c", EDGE_TEXT_C)
            .file("edge_shown.cpp", &EDGE_SHOWN_CPP.replace("PAIR\n", PAIR))
            .file(
                "edge_unshown.cpp",
                &EDGE_UNSHOWN_CPP.replace("PAIR\n", PAIR),
            );
        let Some(exe) = build(
            &p,
            compiler,
            &[
                ("edge_text.c", TEST),
                ("edge_shown.cpp", CXX17),
                ("edge_unshown.cpp", CXX17),
            ],
            true,
            "edges",
        ) else {
            continue;
        };
        let a256 = "a".repeat(256);
        let ones = "\\\\x01".repeat(256);
        let twos = "\\\\x02".repeat(256);
        let xs = "x".repeat(CUNO_TEST_SHOWN - 4);
        let expected: [(&str, i32, String); 10] = [
            ("c_passes", 0, "done".to_owned()),
            ("cxx_null", 0, "done".to_owned()),
            (
                "c_escapes",
                1,
                r#"fail edge_text.c:23 eq("r\\r\\x01\\x7F", "x") failed\n  left:  "r\\r\\x01\\x7F"\n  right: "x"
done"#
                    .to_owned(),
            ),
            (
                "c_256",
                1,
                format!(
                    "fail edge_text.c:24 eq(filled('a', 256), \"x\") failed\\n  left:  \"{a256}\"\\n  right: \"x\"\ndone"
                ),
            ),
            (
                "c_widest",
                1,
                format!(
                    "fail edge_text.c:32 eq(left, filled(2, 300)) failed\\n  left:  \"{ones}\" ... (300 bytes)\\n  right: \"{twos}\" ... (300 bytes)\ndone"
                ),
            ),
            (
                "cxx_operators",
                1,
                "fail edge_shown.cpp:27 ne((Ord{1}), (Ord{1})) failed\\n  left:  ord 1\\n  right: ord 1\n\
                 fail edge_shown.cpp:28 le((Ord{2}), (Ord{1})) failed\\n  left:  ord 2\\n  right: ord 1\n\
                 fail edge_shown.cpp:29 gt((Ord{1}), (Ord{2})) failed\\n  left:  ord 1\\n  right: ord 2\n\
                 fail edge_shown.cpp:30 ge((Ord{1}), (Ord{2})) failed\\n  left:  ord 1\\n  right: ord 2\n\
                 done"
                    .to_owned(),
            ),
            (
                "cxx_kinds",
                1,
                format!(
                    r#"fail edge_shown.cpp:37 eq(mutable_text, "abd") failed\n  left:  "abc"\n  right: "abd"
fail edge_shown.cpp:38 eq(buf, "abd") failed\n  left:  "abc"\n  right: "abd"
fail edge_shown.cpp:39 eq(v, (std::vector<char>{{'a', 'c'}})) failed\n  left:  {{?}}\n  right: {{?}}
fail edge_shown.cpp:40 eq(std::string("a\\0b", 3), "a") failed\n  left:  "a\\x00b"\n  right: "a"
fail edge_shown.cpp:41 eq(Big::top, Big{{}}) failed\n  left:  18446744073709551615\n  right: 0
fail edge_shown.cpp:42 eq((Long{{4000}}), (Long{{1}})) failed\n  left:  {xs}...\n  right: x
fail edge_shown.cpp:43 eq((Pair{{1, 2}}), (Pair{{1, 3}})) failed\n  left:  1/2\n  right: 1/3
done"#
                ),
            ),
            (
                "cxx_require_text",
                1,
                r#"fail edge_shown.cpp:45 eq(std::string("a"), "b") failed\n  left:  "a"\n  right: "b"
done"#
                    .to_owned(),
            ),
            (
                "cxx_require_type",
                1,
                "fail edge_shown.cpp:46 eq((Ord{1}), (Ord{2})) failed\\n  left:  ord 1\\n  right: ord 2\ndone"
                    .to_owned(),
            ),
            (
                "cxx_pair_unshown",
                1,
                "fail edge_unshown.cpp:4 eq((Pair{1, 2}), (Pair{1, 3})) failed\\n  left:  {?}\\n  right: {?}\ndone"
                    .to_owned(),
            ),
        ];
        for (name, code, events) in expected {
            assert_eq!(
                exact(&p, &exe, name),
                (Some(code), events),
                "{}: {name}",
                compiler.name()
            );
        }
        // Compared by its address, text is shown as one.
        let (code, events) = exact(&p, &exe, "c_text_against_pointer");
        assert!(
            code == Some(1) && events.contains("right: NULL") && !events.contains("left:  \""),
            "{}: {events}",
            compiler.name()
        );
    }
}

/// `CUNO_TEST_SHOWN` in `cuno/test.h`: the room one shown value has.
const CUNO_TEST_SHOWN: usize = 2800;

const WIDE_CPP: &str = r#"#include <string>
#include <cuno/test.h>
cuno_test("wide_pass") {
    wchar_t w[4] = L"abc";
    char16_t u[4] = u"abc";
    char32_t big[4] = U"abc";
    cuno_check_eq(w, L"abc");
    cuno_check_eq(u, u"abc");
    cuno_check_eq(big, U"abc");
    cuno_check_eq(std::wstring(L"abc"), static_cast<const wchar_t *>(w));
    cuno_check_lt(u"ab", u"a\u00E9");
    cuno_check_gt(U"\U0001F600", U"é");
}
static const char16_t *const cafe = u"caf\u00E9\n";
static const char32_t *const smile = U"\U0001F600";
static const wchar_t *const accent = L"\u00E9";
cuno_test("wide_fail") { cuno_check_eq(cafe, u"cafe"); }
cuno_test("wide32_fail") { cuno_check_eq(smile, std::u32string(U"x")); }
cuno_test("wchar_fail") { cuno_check_eq(accent, L"e"); }
static const char16_t *const escapes = u"\"\\\r\t\x01\x7F\u0100\uFFFF z";
static const char32_t boundary[3] = {0xFFFF, 0x10000, 0};
static const char32_t high[2] = {0x80000000u, 0};
static const struct {
    char16_t text[3];
    char16_t after[2];
} packed = {{u'a', u'b', u'c'}, {u'd', 0}};
static char32_t many[301];
cuno_test("wide_more_pass") {
    cuno_check_gt(u"\uFFFF", u"a");
    cuno_check_lt(u"ab", u"abc");
    cuno_check_gt(high, U"a");
    cuno_check_eq(packed.text, u"abc");
    const wchar_t below[2] = {static_cast<wchar_t>(-1), 0};
    if (static_cast<wchar_t>(-1) < 0) {
        cuno_check_lt(below, L"a");
    } else {
        cuno_check_gt(below, L"a");
    }
}
cuno_test("wide_escapes") { cuno_check_eq(escapes, u"x"); }
cuno_test("wide_boundary") { cuno_check_eq(boundary, U"x"); }
cuno_test("wide_zero") { cuno_check_eq(std::u16string(u"a\0b", 3), u"a"); }
cuno_test("wide_long") {
    for (int i = 0; i < 300; i++) {
        many[i] = 0x10FFFF;
    }
    cuno_check_eq(many, U"x");
}
"#;

const WIDE20_CPP: &str = r#"#include <cuno/test.h>
cuno_test("utf8_pass") {
    char8_t a[4] = u8"abc";
    cuno_check_eq(a, u8"abc");
}
cuno_test("utf8_fail") { cuno_check_eq(u8"ab", u8"ac"); }
"#;

const WIDE_C: &str = r#"#include <wchar.h>
#include <cuno/test.h>
cuno_test("c_wide_by_address") {
    wchar_t w[4] = L"abc";
    cuno_check_ne(w, L"abc");
}
"#;

/// In C++, strings of `wchar_t`, `char16_t`, `char32_t` and `char8_t`
/// compare by their units as `char` text does, and a failure shows each
/// unit outside printable ASCII by its number; in C they stay compared by
/// address (`testing.md`, "Comparing and displaying values").
///
/// Mutation: compare wide text by address again; compare units by bytes,
/// or a `char16_t` or `char32_t` unit as signed, or a signed `wchar_t` as
/// unsigned; drop an escape, the `\u` or `\U` display, their boundary, or
/// the cut after 256 units; read an array past its end; compare wide text
/// by content in C; this test fails.
#[test]
fn wide_and_unicode_strings_compare_by_their_units() {
    for &compiler in COMPILERS {
        let p = Project::new()
            .file("wide.cpp", WIDE_CPP)
            .file("wide20.cpp", WIDE20_CPP)
            .file("wide.c", WIDE_C);
        let Some(exe) = build(
            &p,
            compiler,
            &[("wide.cpp", CXX17), ("wide20.cpp", CXX20), ("wide.c", TEST)],
            true,
            "wide",
        ) else {
            continue;
        };
        for (name, code, events) in [
            ("wide_pass", 0, "done"),
            ("c_wide_by_address", 0, "done"),
            ("utf8_pass", 0, "done"),
            (
                "wide_fail",
                1,
                r#"fail wide.cpp:17 eq(cafe, u"cafe") failed\n  left:  "caf\\u00E9\\n"\n  right: "cafe"
done"#,
            ),
            (
                "wide32_fail",
                1,
                r#"fail wide.cpp:18 eq(smile, std::u32string(U"x")) failed\n  left:  "\\U0001F600"\n  right: "x"
done"#,
            ),
            (
                "wchar_fail",
                1,
                r#"fail wide.cpp:19 eq(accent, L"e") failed\n  left:  "\\u00E9"\n  right: "e"
done"#,
            ),
            ("wide_more_pass", 0, "done"),
            (
                "wide_escapes",
                1,
                r#"fail wide.cpp:40 eq(escapes, u"x") failed\n  left:  "\\"\\\\\\r\\t\\u0001\\u007F\\u0100\\uFFFF z"\n  right: "x"
done"#,
            ),
            (
                "wide_boundary",
                1,
                r#"fail wide.cpp:41 eq(boundary, U"x") failed\n  left:  "\\uFFFF\\U00010000"\n  right: "x"
done"#,
            ),
            (
                "wide_zero",
                1,
                r#"fail wide.cpp:42 eq(std::u16string(u"a\\0b", 3), u"a") failed\n  left:  "a\\u0000b"\n  right: "a"
done"#,
            ),
            (
                "utf8_fail",
                1,
                r#"fail wide20.cpp:6 eq(u8"ab", u8"ac") failed\n  left:  "ab"\n  right: "ac"
done"#,
            ),
        ] {
            assert_eq!(
                exact(&p, &exe, name),
                (Some(code), events.to_owned()),
                "{}: {name}",
                compiler.name()
            );
        }
        // 256 units of the widest display, then the count: the room for a
        // shown value holds them.
        let left = format!("\"{}\" ... (300 units)", "\\\\U0010FFFF".repeat(256));
        assert_eq!(
            exact(&p, &exe, "wide_long"),
            (
                Some(1),
                format!(
                    "fail wide.cpp:47 eq(many, U\"x\") failed\\n  left:  {left}\\n  right: \"x\"\ndone"
                )
            ),
            "{}",
            compiler.name()
        );
    }
}

/// Where `wchar_t` is another name for `unsigned short` (MSVC's
/// `/Zc:wchar_t-`), an `unsigned short` pointer stays a pointer, not text
/// read to a zero it may not have.
///
/// Mutation: specialise `cuno_test_char` for `wchar_t` whatever
/// `_NATIVE_WCHAR_T_DEFINED` says; this test fails.
#[test]
fn unsigned_short_is_no_text_where_wchar_t_is_it() {
    for &compiler in COMPILERS {
        if !matches!(compiler, Compiler::Msvc | Compiler::ClangCl) {
            continue;
        }
        let p = Project::new().file(
            "short.cpp",
            "#include <cuno/test.h>\n\
             static_assert(!cuno_test_is_text<unsigned short *>::value, \"unsigned short is text\");\n",
        );
        let Some(mut cmd) = compile(compiler, CXX17, &p.path().join("short.cpp"), "short.obj")
        else {
            continue;
        };
        cmd.arg("/Zc:wchar_t-");
        let run = p.run_command(cmd);
        assert_eq!(
            run.code,
            Some(0),
            "{}:\n{}{}",
            compiler.name(),
            run.stdout,
            run.stderr
        );
    }
}

/// Comparing strings of two character types is refused at compile time,
/// as C++ refuses `==` between them.
///
/// Mutation: drop the `static_assert` on the character types, or give two
/// character types one id; this test fails.
#[test]
fn strings_of_two_character_types_are_refused() {
    for &compiler in COMPILERS {
        for (pair, flags) in [
            (r#""a", u"a""#, CXX17),
            (r#"L"a", u"a""#, CXX17),
            (r#"U"a", u"a""#, CXX17),
            (r#"L"a", U"a""#, CXX17),
            (r#"u8"a", "a""#, CXX20),
        ] {
            let p = Project::new().file(
                "mixed.cpp",
                &format!(
                    "#include <cuno/test.h>\ncuno_test(\"mixed\") {{ cuno_check_eq({pair}); }}\n"
                ),
            );
            let Some(cmd) = compile(compiler, flags, &p.path().join("mixed.cpp"), "mixed.obj")
            else {
                continue;
            };
            let run = p.run_command(cmd);
            let out = format!("{}{}", run.stdout, run.stderr);
            assert_ne!(run.code, Some(0), "{}: {pair}:\n{out}", compiler.name());
            assert!(
                out.contains("compares strings of different character types"),
                "{}: {pair}:\n{out}",
                compiler.name()
            );
        }
    }
}

/// Comparing two values of a C++ type with no operator for the comparison
/// is a compile error that says so, not one from inside the header.
///
/// Mutation: drop the `static_assert` in `cuno_test_operator`; this test
/// fails.
#[test]
fn a_type_without_the_operator_is_refused_by_name() {
    for &compiler in COMPILERS {
        let p = Project::new().file(
            "none.cpp",
            "#include <cuno/test.h>\nstruct P { int x; };\n\
             cuno_test(\"none\") { cuno_check_lt((P{1}), (P{2})); }\n",
        );
        let Some(cmd) = compile(compiler, CXX17, &p.path().join("none.cpp"), "none.obj") else {
            continue;
        };
        let run = p.run_command(cmd);
        let out = format!("{}{}", run.stdout, run.stderr);
        assert_ne!(run.code, Some(0), "{}:\n{out}", compiler.name());
        assert!(
            out.contains(
                "cuno_check_lt / cuno_require_lt: the two values have no < to compare them with"
            ),
            "{}:\n{out}",
            compiler.name()
        );
    }
}

const OUTSIDE_C: &str = r#"#include <stdio.h>
#include <string.h>
#include <cuno/test.h>
void type_check(void);
int main(int argc, char **argv) {
    const char *what = argc > 1 ? argv[1] : "";
    if (strcmp(what, "pass") == 0) { cuno_check(1); }
    if (strcmp(what, "fail") == 0) { cuno_check(0); }
    if (strcmp(what, "eq") == 0) { cuno_check_eq(1, 2); }
    if (strcmp(what, "eq_pass") == 0) { cuno_check_eq(1, 1); }
    if (strcmp(what, "approx") == 0) { cuno_require_approx(1.0, 1.0, 0.1); }
    if (strcmp(what, "info") == 0) { cuno_info("x"); }
    if (strcmp(what, "skip") == 0) { cuno_skip("x"); }
    if (strcmp(what, "crash") == 0) { cuno_expect_crash("x"); }
    if (strcmp(what, "type") == 0) { type_check(); }
    if (strcmp(what, "direct") == 0) { cuno_test_fail("helper.c", 7, "x", 0); }
    puts("survived");
    return 0;
}
"#;

const OUTSIDE_CPP: &str = r#"#include <cuno/test.h>
struct Pair { int a, b; };
inline bool operator==(const Pair &x, const Pair &y) { return x.a == y.a && x.b == y.b; }
extern "C" void type_check(void) { cuno_check_eq((Pair{1, 2}), (Pair{1, 2})); }
"#;

/// cuno's macros run outside a cuno test (here, a program of the user's
/// linked with `cuno/test_registry.c`, as another framework's test
/// executable is) end the process with exit code 2 and a line naming the
/// macro, passing or failing, on every compiler (`testing.md`, "Common
/// rules", "Calls outside a test").
///
/// Mutation: drop the `cuno_test_running` call from any one entry point
/// (`cuno_test_truth`, `cuno_test_fail`, `cuno_test_compare`,
/// `cuno_test_approx`, `cuno_test_info`, `cuno_test_skip`,
/// `cuno_test_expect_crash`) or `cuno_test_inside` from C++'s operator
/// path; this test fails.
#[test]
fn cuno_macros_outside_a_test_end_the_process() {
    let registry = headers().join("cuno");
    for &compiler in COMPILERS {
        let mut p = Project::new()
            .file("user.c", OUTSIDE_C)
            .file("user_type.cpp", OUTSIDE_CPP);
        for name in ["test_registry.c", "test_main.c", "test.h"] {
            p = p.file(name, &std::fs::read_to_string(registry.join(name)).unwrap());
        }
        let Some(exe) = build(
            &p,
            compiler,
            &[
                ("user.c", TEST),
                ("user_type.cpp", CXX17),
                ("test_registry.c", TEST),
            ],
            false,
            "user",
        ) else {
            continue;
        };
        // Each check's place, as its file name and line: compilers spell
        // the path in `__FILE__` differently.
        for (arg, said) in [
            ("pass", "user.c:7 ran outside a cuno test"),
            ("fail", "user.c:8 ran outside a cuno test"),
            ("eq", "user.c:9 ran outside a cuno test"),
            ("eq_pass", "user.c:10 ran outside a cuno test"),
            ("approx", "user.c:11 ran outside a cuno test"),
            ("info", "error: cuno_info ran outside a cuno test"),
            ("skip", "error: cuno_skip ran outside a cuno test"),
            ("crash", "error: cuno_expect_crash ran outside a cuno test"),
            ("type", "user_type.cpp:4 ran outside a cuno test"),
            (
                "direct",
                "error: a cuno check at helper.c:7 ran outside a cuno test",
            ),
        ] {
            let mut cmd = Command::new(&exe);
            cmd.arg(arg);
            let run = p.run_command(cmd);
            assert!(
                run.code == Some(2)
                    && run.stderr.contains("error: ")
                    && run.stderr.contains(said)
                    && run
                        .stderr
                        .contains("cuno's checks work only in a test that cuno_test defines")
                    && !run.stdout.contains("survived"),
                "{}: {arg}: {:?}\n{}{}",
                compiler.name(),
                run.code,
                run.stdout,
                run.stderr
            );
        }
    }
}

/// A check in a static initialiser of a test executable runs before any
/// test, and ends `--list` the same way.
///
/// Mutation: drop the `cuno_test_running` call from `cuno_test_truth`;
/// this test fails.
#[test]
fn a_check_before_any_test_ends_the_listing() {
    for &compiler in COMPILERS {
        let p = Project::new().file(
            "early.cpp",
            "#include <cuno/test.h>\nint early = (cuno_check(1), 0);\ncuno_test(\"t\") {}\n",
        );
        let Some(exe) = build(&p, compiler, &[("early.cpp", CXX17)], true, "early") else {
            continue;
        };
        let mut cmd = Command::new(&exe);
        cmd.arg("--list");
        let run = p.run_command(cmd);
        assert!(
            run.code == Some(2) && run.stderr.contains("error: a cuno check at "),
            "{}: {:?}\n{}",
            compiler.name(),
            run.code,
            run.stderr
        );
    }
}

/// `cuno/test_registry.c` compiles cleanly optimised, as a release test
/// build compiles it: nothing there writes through a result stream that
/// is never set, which GCC's `-Wnonnull` reported at `-O3` (#919).
///
/// Mutation: put back the runtime from before #919, which compiled the
/// record writers here with a stream never set; this test fails on GCC.
#[test]
fn the_registry_compiles_cleanly_optimised() {
    let source = headers().join("cuno").join("test_registry.c");
    for &compiler in COMPILERS {
        let p = Project::new();
        let Some(mut cmd) = compile(compiler, TEST, &source, "registry.obj") else {
            continue;
        };
        match compiler {
            Compiler::Msvc | Compiler::ClangCl => cmd.args(["/O2", "/DNDEBUG"]),
            _ => cmd.args(["-O3", "-DNDEBUG"]),
        };
        let run = p.run_command(cmd);
        assert_eq!(
            run.code,
            Some(0),
            "{}:\n{}{}",
            compiler.name(),
            run.stdout,
            run.stderr
        );
    }
}

/// In-source tests linked with `cuno/test_registry.c` under link-time
/// optimisation, as another framework's test executable of a package with
/// `lto = true` links them, build without a warning: the registry's
/// refusal is not something the optimiser can see through into the
/// package's own tests, where cl would report the code after each check
/// unreachable (C4702) at `/LTCG`.
///
/// Mutation: make `CUNO_TEST_RUNNING` the constant `0` under
/// `CUNO_TEST_NO_MAIN`; this test fails on MSVC.
#[test]
fn the_registry_keeps_optimised_in_source_tests_clean() {
    let registry = headers().join("cuno");
    let lto = Flags { lto: true, ..TEST };
    for &compiler in COMPILERS {
        let mut p = Project::new()
            .file(
                "body.c",
                "#include <cuno/test.h>\nint twice(int x) { return 2 * x; }\n\
                 cuno_test(\"twice\") { cuno_check(twice(1) == 2); cuno_check_eq(twice(2), 4); }\n",
            )
            .file(
                "framework.c",
                "int twice(int x);\nint main(void) { return twice(1) == 2 ? 0 : 1; }\n",
            );
        for name in ["test_registry.c", "test_main.c", "test.h"] {
            p = p.file(name, &std::fs::read_to_string(registry.join(name)).unwrap());
        }
        if build(
            &p,
            compiler,
            &[
                ("body.c", lto),
                ("framework.c", lto),
                ("test_registry.c", lto),
            ],
            false,
            "framework",
        )
        .is_none()
        {
            continue;
        }
    }
}

/// A test whose name is empty or spans lines would break the `--list`
/// protocol, so the executable refuses to start (testing.md, "Contract
/// between cuno and test executables").
///
/// Mutation: drop the name check in `cuno_test_check_registry`; this test
/// fails.
#[test]
fn a_test_name_must_be_one_nonempty_line() {
    for &compiler in COMPILERS {
        let p = Project::new().file(
            "names.cpp",
            "#include <cuno/test.h>\n\
             cuno_test(\"\") {}\n\
             cuno_test(\"two\\nlines\") {}\n",
        );
        let Some(exe) = build(&p, compiler, &[("names.cpp", CXX20)], true, "names") else {
            continue;
        };
        let run = p.run(&exe, &["--list"]);
        assert_eq!(run.code, Some(1), "{}", compiler.name());
        let says = "has a name that is empty or spans lines";
        assert_eq!(
            run.stderr.matches(says).count(),
            2,
            "{}: {}",
            compiler.name(),
            run.stderr
        );
        assert!(
            run.stderr.contains("names.cpp:2 ") && run.stderr.contains("names.cpp:3 "),
            "{}: {}",
            compiler.name(),
            run.stderr
        );
    }
}

/// Run by hand, a test executable says how it is used, refuses a name it
/// does not have, and without `CUNO_TEST_RESULT` writes the result to
/// stderr.
///
/// With `--exact` more than once it runs each, its records after a
/// `start` naming it, a name given twice once and with no `start`; a later
/// name it does not have, an argument that is not `--exact`, or one left
/// without its name is refused (`testing.md`, "Contract between cuno and
/// test executables").
///
/// Mutations, each failing this test: return 0 for an unknown name, first
/// or later; open `CUNO_TEST_RESULT` without checking it is set (the run
/// crashes or writes nothing); accept no arguments, a stray argument or one
/// left without its name; count a name given twice twice; write `start`
/// for one test.
#[test]
fn a_test_executable_run_by_hand() {
    for &compiler in COMPILERS {
        let p = Project::new().file("edge.cpp", EDGE_CPP);
        let Some(exe) = build(&p, compiler, &[("edge.cpp", CXX23)], true, "hand") else {
            continue;
        };
        let who = compiler.name();
        // The C runtime ends lines with CRLF on Windows.
        let unknown = p.run(&exe, &["--exact", "nope"]);
        assert_eq!(
            (unknown.code, unknown.stderr.replace("\r\n", "\n")),
            (Some(2), "error: no test named `nope`\n".to_owned()),
            "{who}"
        );
        let usage = p.run(&exe, &[]);
        assert_eq!(usage.code, Some(2), "{who}");
        assert!(
            usage
                .stderr
                .replace("\r\n", "\n")
                .starts_with("usage: --list | --exact <name> [--exact <name>]...\n"),
            "{who}"
        );
        let run = p.run(&exe, &["--exact", "escapes"]);
        assert_eq!(
            (run.code, run.stderr.replace("\r\n", "\n")),
            (Some(0), "info\ta\\tb\\\\c\\rd\ndone\n".to_owned()),
            "{who}"
        );
        let twice = p.run(&exe, &["--exact", "escapes", "--exact", "escapes"]);
        assert_eq!(
            (twice.code, twice.stderr.replace("\r\n", "\n")),
            (Some(0), "info\ta\\tb\\\\c\\rd\ndone\n".to_owned()),
            "{who}"
        );
        let both = p.run(&exe, &["--exact", "escapes", "--exact", "signs"]);
        let both_err = both.stderr.replace("\r\n", "\n");
        // In the order they are registered, each after its `start`.
        assert!(
            both.code == Some(1)
                && both_err.starts_with("start\tsigns\nfail\t")
                && both_err.ends_with("done\nstart\tescapes\ninfo\ta\\tb\\\\c\\rd\ndone\n"),
            "{who}: {both_err}"
        );
        let later = p.run(&exe, &["--exact", "escapes", "--exact", "nope"]);
        assert_eq!(
            (later.code, later.stderr.replace("\r\n", "\n")),
            (Some(2), "error: no test named `nope`\n".to_owned()),
            "{who}"
        );
        for args in [
            &["--exact", "escapes", "--bogus", "signs"][..],
            &["--exact", "escapes", "--exact"][..],
        ] {
            let refused = p.run(&exe, args);
            assert!(
                refused.code == Some(2) && refused.stderr.starts_with("usage: "),
                "{who}: {args:?}: {}",
                refused.stderr
            );
        }
        // The list, too, never goes to stdout, which is the user's.
        let listed = p.run(&exe, &["--list"]);
        assert_eq!(listed.code, Some(0), "{who}");
        assert_eq!(listed.stdout, "", "{who}");
        assert!(
            listed.stderr.contains("test\tescapes\t"),
            "{who}: {}",
            listed.stderr
        );
    }
}

/// `cuno build` writes the bundled headers to the cuno home and puts them on
/// the include path, so a normal build of a file including `cuno/test.h`
/// succeeds (build.md, "Default include paths").
///
/// Mutation: drop `bundled::expand` from the build, or the bundled
/// directory from the include path; this test fails.
#[test]
fn a_build_finds_the_bundled_headers() {
    for &(name, compiler) in &[
        #[cfg(windows)]
        ("msvc", Compiler::Msvc),
        ("clang", Compiler::Clang),
        #[cfg(windows)]
        ("clang-cl", Compiler::ClangCl),
    ] {
        if require_driver(compiler, Language::C).is_none() {
            continue;
        }
        let p = Project::new()
            .file(
                "Cuno.toml",
                "[package]\nname = \"app\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n",
            )
            .file(
                "src/main.c",
                "#include <stdio.h>\n#include <cuno/test.h>\n\
                 cuno_test(\"t\") { cuno_check(1); }\n\
                 int main(void) { puts(\"ran\"); return 0; }\n",
            );
        let run = p.cuno(&["-q", "run", "--compiler", name]);
        // The program's own line ending is the C runtime's: CRLF on Windows.
        assert_eq!(
            (
                run.code,
                run.stdout.replace("\r\n", "\n"),
                run.stderr.as_str()
            ),
            (Some(0), "ran\n".to_owned(), ""),
            "{name}"
        );
        let dir = p
            .home()
            .join("include")
            .join(env!("CARGO_PKG_VERSION"))
            .join("cuno");
        for file in ["test.h", "test_main.c"] {
            assert_eq!(
                std::fs::read(dir.join(file)).unwrap(),
                std::fs::read(headers().join("cuno").join(file)).unwrap(),
                "{file}"
            );
        }
    }
}

const OPS_C: &str = r#"#include <math.h>
#include <cuno/test.h>
enum color { RED, GREEN };
cuno_test("c_ops") {
    char c = 'x';
    enum color e = GREEN;
    cuno_check_ne(1, 1);
    cuno_check_le(2, 1);
    cuno_check_gt(1, 2);
    cuno_check_lt(1.5f, 1.0f);
    cuno_check_eq(0.5L, 0.25L);
    cuno_check_eq(-5LL, 5ULL);
    cuno_check_eq(c, 'y');
    cuno_check_eq(e, RED);
    cuno_check_approx(1.0, 1.5, 0.5);
}
cuno_test("c_nan") {
    cuno_check_ne(NAN, NAN);
    cuno_check_eq(NAN, 1.0);
    cuno_check_le(NAN, 1.0);
    cuno_check_ge(NAN, 1.0);
}
cuno_test("c_require_ne") { cuno_require_ne(1, 1); cuno_check(0); }
cuno_test("c_require_approx") { cuno_require_approx(1.0, 2.0, 0.5); cuno_check(0); }
cuno_test("c_skip_after_failure") { cuno_check(0); cuno_skip("later"); }
"#;

const OPS_CPP: &str = r#"#include <cuno/test.h>
cuno_test("cxx_ops") {
    char c = 'a';
    cuno_check_ne(1, 1);
    cuno_check_le(2, 1);
    cuno_check_gt(1, 2);
    cuno_check_ge(1, 2);
    cuno_check_eq(c, 'b');
    cuno_check_eq(c, 'a');
    cuno_check_approx(1.0, 1.5, 0.5);
    cuno_check_ne(1.0, 1.0);
    cuno_check_lt(2.0, 1.0);
    cuno_check_le(2.0, 1.0);
    cuno_check_gt(1.0, 2.0);
    cuno_check_ge(1.0, 2.0);
}
cuno_test("cxx_require_ne") { cuno_require_ne(1, 1); cuno_check(false); }
cuno_test("cxx_skip_after_failure") { cuno_check(false); cuno_skip("later"); }
"#;

const OPS_CXX17: &str = r#"#include <climits>
#include <cuno/test.h>
cuno_test("cxx17_ops") {
    long long lo = LLONG_MIN;
    unsigned long long hi = ULLONG_MAX;
    cuno_check_eq(1, 2);
    cuno_check_lt(2u, 1);
    cuno_check_eq(-1LL, 1ULL);
    cuno_check_eq(lo, hi);
    cuno_check_eq(-1LL, hi);
    cuno_check_gt(lo, 0);
}
"#;

const TYPES_CPP: &str = r#"#include <climits>
#include <cuno/test.h>
enum color { RED, GREEN };
cuno_test("cxx_types") {
    signed char sc = -3;
    short s = -4;
    long l = -5;
    unsigned long ul = ULONG_MAX;
    cuno_check_eq(sc, 3);
    cuno_check_eq(s, 4);
    cuno_check_eq(l, 5);
    cuno_check_eq(ul, 0);
    cuno_check_eq(GREEN, RED);
}
cuno_test("cxx_require_lt") { cuno_require_lt(2, 1); cuno_check(false); }
cuno_test("cxx_require_le") { cuno_require_le(2, 1); cuno_check(false); }
cuno_test("cxx_require_gt") { cuno_require_gt(1, 2); cuno_check(false); }
cuno_test("cxx_require_ge") { cuno_require_ge(1, 2); cuno_check(false); }
"#;

/// In C++, every integer type keeps its sign through a comparison (a
/// negative `signed char`, `short` or `long`, an `unsigned long` at its
/// maximum) and an unscoped enum compares as its value; and each ordering
/// `require` fails on its own operator and ends the test, in C++20 and
/// C++23 (testing.md, "Writing tests: macro API").
///
/// Mutations:
/// - among C++'s `cuno_test_value_of` overloads, give `signed char`, `short`
///   or `long` the unsigned kind
/// - among the same overloads, give `unsigned long` the signed kind (where
///   `long` is 64 bits)
/// - point any of `cuno_require_lt`, `_le`, `_gt`, `_ge` at another operator
/// - make any of them go on after failing
///
/// Each of these makes this test fail.
#[test]
fn cxx_value_types_and_ordering_requires_report_exactly() {
    let ulong_max = if cfg!(windows) {
        u64::from(u32::MAX)
    } else {
        u64::MAX
    };
    for &compiler in COMPILERS {
        for (flags, tag) in [(CXX20, "20"), (CXX23, "23")] {
            let p = Project::new().file("types.cpp", TYPES_CPP);
            let Some(exe) = build(&p, compiler, &[("types.cpp", flags)], true, "types") else {
                continue;
            };
            let who = format!("{} c++{tag}", compiler.name());
            let fail = |line: u32, what: &str, left: &str, right: &str| {
                format!(
                    "fail types.cpp:{line} {what} failed\\n  left:  {left}\\n  right: {right}\n"
                )
            };
            let types = [
                fail(9, "eq(sc, 3)", "-3", "3"),
                fail(10, "eq(s, 4)", "-4", "4"),
                fail(11, "eq(l, 5)", "-5", "5"),
                fail(12, "eq(ul, 0)", &ulong_max.to_string(), "0"),
                fail(13, "eq(GREEN, RED)", "1", "0"),
            ]
            .concat();
            assert_eq!(
                exact(&p, &exe, "cxx_types"),
                (Some(1), format!("{types}done")),
                "{who}"
            );
            for (name, line, what, left, right) in [
                ("cxx_require_lt", 15, "lt(2, 1)", "2", "1"),
                ("cxx_require_le", 16, "le(2, 1)", "2", "1"),
                ("cxx_require_gt", 17, "gt(1, 2)", "1", "2"),
                ("cxx_require_ge", 18, "ge(1, 2)", "1", "2"),
            ] {
                assert_eq!(
                    exact(&p, &exe, name),
                    (Some(1), format!("{}done", fail(line, what, left, right))),
                    "{who} {name}"
                );
            }
        }
    }
}

/// Every comparison, in C, C++17 and C++20, reports its own failure; a NaN is
/// equal to nothing in C; `approx` holds at its tolerance; C++ compares
/// characters and C compares enums; a `require` of any kind ends the test;
/// and a skip after a failure still fails (testing.md, "Contract between
/// cuno and test executables").
///
/// Mutations, each failing this test:
/// - point any `cuno_check_*` or `cuno_require_*` macro at another
///   operator;
/// - return SAME for an unordered pair in `cuno_test_order`;
/// - compare `approx` with `<` rather than `<=`;
/// - match `x` itself rather than `1 ? (x) : (x)` in `CUNO_TEST_VALUE`
///   (MSVC does not compile the enum);
/// - map `float` or `long double` to another kind in the `_Generic` table;
/// - let `cuno_require_approx` go on, or `cuno_test_skip` exit 0 after a
///   failure;
/// - in `cuno_test_compare_of` (C++17), compare `&x` with `&x`, swap `&x`
///   and `&y`, or fill `y` from `a`;
/// - give `unsigned long long` the signed kind, or `long long` the
///   unsigned kind, among C++'s `cuno_test_value_of` overloads.
#[test]
fn comparisons_report_exactly() {
    for &compiler in COMPILERS {
        let p = Project::new()
            .file("ops.c", OPS_C)
            .file("ops.cpp", OPS_CPP)
            .file("ops17.cpp", OPS_CXX17);
        let Some(exe) = build(
            &p,
            compiler,
            &[("ops.c", TEST), ("ops.cpp", CXX20), ("ops17.cpp", CXX17)],
            true,
            "ops",
        ) else {
            continue;
        };
        let who = compiler.name();
        let fail = |line: u32, what: &str, left: &str, right: &str| {
            format!("fail ops.c:{line} {what} failed\\n  left:  {left}\\n  right: {right}\n")
        };
        let c_ops = [
            fail(7, "ne(1, 1)", "1", "1"),
            fail(8, "le(2, 1)", "2", "1"),
            fail(9, "gt(1, 2)", "1", "2"),
            fail(10, "lt(1.5f, 1.0f)", "1.5", "1"),
            fail(11, "eq(0.5L, 0.25L)", "0.5", "0.25"),
            fail(12, "eq(-5LL, 5ULL)", "-5", "5"),
            fail(13, "eq(c, 'y')", "120", "121"),
            fail(14, "eq(e, RED)", "1", "0"),
        ]
        .concat();
        assert_eq!(
            exact(&p, &exe, "c_ops"),
            (Some(1), format!("{c_ops}done")),
            "{who}"
        );
        let (code, nan) = exact(&p, &exe, "c_nan");
        let failed: Vec<&str> = nan
            .lines()
            .filter(|l| l.starts_with("fail"))
            // The operator: NAN is a macro, so what follows is the C
            // library's spelling of it.
            .map(|l| &l.split(' ').nth(2).unwrap()[..3])
            .collect();
        assert_eq!(
            (code, failed),
            (Some(1), vec!["eq(", "le(", "ge("]),
            "{who}: {nan}"
        );
        assert_eq!(
            exact(&p, &exe, "c_require_ne"),
            (Some(1), format!("{}done", fail(23, "ne(1, 1)", "1", "1"))),
            "{who}"
        );
        assert_eq!(
            exact(&p, &exe, "c_require_approx"),
            (
                Some(1),
                format!("{}done", fail(24, "approx(1.0, 2.0, 0.5)", "1", "2"))
            ),
            "{who}"
        );
        assert_eq!(
            exact(&p, &exe, "c_skip_after_failure"),
            (
                Some(1),
                "fail ops.c:25 check(0) failed\nskip later".to_owned()
            ),
            "{who}"
        );

        let cxx = |line: u32, what: &str, left: &str, right: &str| {
            format!("fail ops.cpp:{line} {what} failed\\n  left:  {left}\\n  right: {right}\n")
        };
        let cxx_ops = [
            cxx(4, "ne(1, 1)", "1", "1"),
            cxx(5, "le(2, 1)", "2", "1"),
            cxx(6, "gt(1, 2)", "1", "2"),
            cxx(7, "ge(1, 2)", "1", "2"),
            cxx(8, "eq(c, 'b')", "97", "98"),
            cxx(11, "ne(1.0, 1.0)", "1", "1"),
            cxx(12, "lt(2.0, 1.0)", "2", "1"),
            cxx(13, "le(2.0, 1.0)", "2", "1"),
            cxx(14, "gt(1.0, 2.0)", "1", "2"),
            cxx(15, "ge(1.0, 2.0)", "1", "2"),
        ]
        .concat();
        assert_eq!(
            exact(&p, &exe, "cxx_ops"),
            (Some(1), format!("{cxx_ops}done")),
            "{who}"
        );
        assert_eq!(
            exact(&p, &exe, "cxx_require_ne"),
            (Some(1), format!("{}done", cxx(17, "ne(1, 1)", "1", "1"))),
            "{who}"
        );
        assert_eq!(
            exact(&p, &exe, "cxx_skip_after_failure"),
            (
                Some(1),
                "fail ops.cpp:18 check(false) failed\nskip later".to_owned()
            ),
            "{who}"
        );

        let fail17 = |line: u32, what: &str, left: &str, right: &str| {
            format!("fail ops17.cpp:{line} {what} failed\\n  left:  {left}\\n  right: {right}\n")
        };
        let (min, max) = ("-9223372036854775808", "18446744073709551615");
        let cxx17_ops = [
            fail17(6, "eq(1, 2)", "1", "2"),
            fail17(7, "lt(2u, 1)", "2", "1"),
            fail17(8, "eq(-1LL, 1ULL)", "-1", "1"),
            fail17(9, "eq(lo, hi)", min, max),
            fail17(10, "eq(-1LL, hi)", "-1", max),
            fail17(11, "gt(lo, 0)", min, "0"),
        ]
        .concat();
        assert_eq!(
            exact(&p, &exe, "cxx17_ops"),
            (Some(1), format!("{cxx17_ops}done")),
            "{who}"
        );
    }
}

const CXX17_CONVERTS: &str = r#"#include <atomic>
#include <cuno/test.h>
struct counter {
    int n;
    explicit counter(int v) : n(v) {}
    counter(const counter &) = delete;
    counter &operator=(const counter &) = delete;
    operator int() const { return n; }
};
struct flags {
    unsigned bits : 3;
};
cuno_test("converts") {
    std::atomic<int> n{3};
    counter c{3};
    flags f{};
    int a[2] = {1, 2};
    f.bits = 5;
    cuno_check_eq(n, 3);
    cuno_check_eq(c, 3);
    cuno_check_eq(f.bits, 5u);
    cuno_check_ne(a, nullptr);
    cuno_check_eq(n, 4);
    cuno_check_eq(c, 4);
}
"#;

/// In C++17, the macros compare a value that converts to a number but
/// cannot be copied (`std::atomic<int>`, a class with a deleted copy
/// constructor and `operator int()`) as it compared before values went by
/// pointer, alongside a bit-field and an array.
///
/// Mutation: make `cuno_test_compare_of` take its operands by value; the
/// file does not compile and this test fails.
#[test]
fn cxx17_compares_what_cannot_be_copied() {
    for &compiler in COMPILERS {
        let p = Project::new().file("converts.cpp", CXX17_CONVERTS);
        let cxx17 = Flags {
            std: Std::Cxx17,
            ..TEST
        };
        let Some(exe) = build(&p, compiler, &[("converts.cpp", cxx17)], true, "converts") else {
            continue;
        };
        assert_eq!(
            exact(&p, &exe, "converts"),
            (
                Some(1),
                "fail converts.cpp:23 eq(n, 4) failed\\n  left:  3\\n  right: 4\n\
                 fail converts.cpp:24 eq(c, 4) failed\\n  left:  3\\n  right: 4\n\
                 done"
                    .to_owned()
            ),
            "{}",
            compiler.name()
        );
    }
}

const POINTERS_C: &str = r#"#include <cuno/test.h>
cuno_test("c_pointers") {
    int a[4] = {0, 1, 2, 3};
    cuno_check_eq(&a[0], &a[3]);
    cuno_check_lt(&a[3], &a[0]);
}
"#;

/// The two addresses a `fail` record shows, read as `%p` writes them: in
/// hexadecimal, with a `0x` or without. Panics on anything else.
fn shown_addresses(record: &str) -> (u64, u64) {
    let address = |text: &str| {
        let hex = text
            .strip_prefix("0x")
            .or_else(|| text.strip_prefix("0X"))
            .unwrap_or(text);
        u64::from_str_radix(hex, 16).unwrap_or_else(|_| panic!("not an address: {record}"))
    };
    let (_, values) = record
        .split_once("\\n  left:  ")
        .unwrap_or_else(|| panic!("no left: {record}"));
    let (left, right) = values
        .split_once("\\n  right: ")
        .unwrap_or_else(|| panic!("no right: {record}"));
    (address(left), address(right))
}

/// A failed comparison of two non-null pointers shows each as its address,
/// in C, C++17 and C++23, and pointers into one array
/// compare by their order. `%p` differs between C runtimes, so the shape is
/// checked rather than the digits: both sides read as hexadecimal
/// addresses, neither null, `&a[3]` three `int`s above `&a[0]`.
///
/// Mutations, each failing this test: show a pointer as `"PTR"` rather
/// than with `%p` in `cuno_test_format`; give C's `cuno_test_pointer` the
/// unsigned kind (a decimal number, or a file that does not compile).
#[test]
fn pointers_show_their_addresses() {
    let int = 4; // sizeof(int) on every compiler here.
    for &compiler in COMPILERS {
        let p = Project::new()
            .file("p.c", POINTERS_C)
            .file(
                "p17.cpp",
                &POINTERS_C.replace("c_pointers", "cxx17_pointers"),
            )
            .file(
                "p23.cpp",
                &POINTERS_C.replace("c_pointers", "cxx23_pointers"),
            );
        let Some(exe) = build(
            &p,
            compiler,
            &[("p.c", TEST), ("p17.cpp", CXX17), ("p23.cpp", CXX23)],
            true,
            "pointers",
        ) else {
            continue;
        };
        let who = compiler.name();
        for (name, eq, lt) in [
            (
                "c_pointers",
                "fail p.c:4 eq(&a[0], &a[3]) failed",
                "fail p.c:5 lt(&a[3], &a[0]) failed",
            ),
            (
                "cxx17_pointers",
                "fail p17.cpp:4 eq(&a[0], &a[3]) failed",
                "fail p17.cpp:5 lt(&a[3], &a[0]) failed",
            ),
            (
                "cxx23_pointers",
                "fail p23.cpp:4 eq(&a[0], &a[3]) failed",
                "fail p23.cpp:5 lt(&a[3], &a[0]) failed",
            ),
        ] {
            let (code, text) = exact(&p, &exe, name);
            let lines: Vec<&str> = text.lines().collect();
            assert_eq!(code, Some(1), "{who}: {name}: {text}");
            assert_eq!(lines.len(), 3, "{who}: {name}: {text}");
            assert!(lines[0].starts_with(eq), "{who}: {text}");
            assert!(lines[1].starts_with(lt), "{who}: {text}");
            assert_eq!(lines[2], "done", "{who}: {text}");
            let (first, last) = shown_addresses(lines[0]);
            assert!(first != 0, "{who}: {text}");
            assert_eq!(last.wrapping_sub(first), 3 * int, "{who}: {text}");
            let (last, first) = shown_addresses(lines[1]);
            assert_eq!(last.wrapping_sub(first), 3 * int, "{who}: {text}");
        }
    }
}

/// A test named in characters outside the Windows code page can be listed
/// and chosen, and its result written under such a path (testing.md,
/// "Contract between cuno and test executables").
///
/// Mutation: take the arguments from `argv` rather than the UTF-16 command
/// line, or the path through `getenv`/`fopen`; this test fails.
#[test]
fn names_and_paths_need_not_fit_the_code_page() {
    for &compiler in COMPILERS {
        let p = Project::new().file(
            "u.cpp",
            "#include <cuno/test.h>\ncuno_test(\"足し算 é\") {}\n",
        );
        let Some(exe) = build(&p, compiler, &[("u.cpp", CXX20)], true, "u") else {
            continue;
        };
        let who = compiler.name();
        assert_eq!(names(&p, &exe), "足し算 é\n", "{who}");
        let dir = p.path().join("dé");
        std::fs::create_dir(&dir).unwrap();
        assert_eq!(
            records(&p, &exe, &["--exact", "足し算 é"], &dir.join("r.txt")),
            (Some(0), "done".to_owned()),
            "{who}"
        );
    }
}

/// Tests made by one macro on one line, and a test on the same line as one
/// in an included file, each register on every compiler, in C and C++17,
/// and in a normal build compile (testing.md, "Common rules").
///
/// Mutation: make the internal names from `__LINE__` instead of
/// `__COUNTER__`; this test fails.
#[test]
fn tests_made_by_a_macro_or_an_include_each_register() {
    let x = "#include <cuno/test.h>\n\
             #define ROUNDTRIP(T) cuno_test(\"roundtrip \" #T) { cuno_check(sizeof(T) > 0); }\n\
             #define TYPES(X) X(int) X(long)\n\
             TYPES(ROUNDTRIP)\n";
    for &compiler in COMPILERS {
        let p = Project::new()
            .file("x.c", x)
            .file("x17.cpp", x)
            .file(
                "h.inc",
                "#include <cuno/test.h>\ncuno_test(\"in inc\") {}\n",
            )
            .file("i.c", "#include \"h.inc\"\ncuno_test(\"includer\") {}\n");
        let cxx17 = Flags {
            std: Std::Cxx17,
            ..TEST
        };
        let Some(exe) = build(
            &p,
            compiler,
            &[("x.c", TEST), ("x17.cpp", cxx17), ("i.c", TEST)],
            true,
            "m",
        ) else {
            continue;
        };
        let who = compiler.name();
        let mut listed: Vec<String> = names(&p, &exe).lines().map(str::to_owned).collect();
        listed.sort();
        assert_eq!(
            listed,
            [
                "in inc",
                "includer",
                "roundtrip int",
                "roundtrip int",
                "roundtrip long",
                "roundtrip long"
            ],
            "{who}"
        );
        let normal = Flags {
            test: false,
            ..TEST
        };
        for source in ["x.c", "i.c"] {
            let object = format!("normal-{source}.obj");
            let run =
                p.run_command(compile(compiler, normal, &p.path().join(source), &object).unwrap());
            assert_eq!(
                run.code,
                Some(0),
                "{who} {source}: {}{}",
                run.stdout,
                run.stderr
            );
        }
    }
}

/// Under Clang's `-Wpedantic -Werror`, which `warnings = "pedantic"` and
/// `warnings-as-errors` pass, a test compiles in C, C++17, C++20 and C++23, test build or
/// not: `cuno_test` silences Clang's warning about `__COUNTER__` around
/// itself (testing.md, "Common rules").
///
/// Mutation: drop the `_Pragma` that silences `-Wc2y-extensions`; this test
/// fails.
#[test]
fn a_test_is_quiet_under_clangs_pedantic() {
    let p = Project::new().file(
        "p.c",
        "#include <cuno/test.h>\ncuno_test(\"plain\") { cuno_check(1); }\n",
    );
    for (language, std) in [
        (Language::C, "-std=c11"),
        (Language::Cxx, "-std=c++17"),
        (Language::Cxx, "-std=c++20"),
        // Apple Clang before LLVM 17's spells it `c++2b`, as cuno does.
        (
            Language::Cxx,
            if cfg!(target_os = "macos") {
                "-std=c++2b"
            } else {
                "-std=c++23"
            },
        ),
    ] {
        for test in [true, false] {
            let Some(mut cmd) = require_driver(Compiler::Clang, language) else {
                return;
            };
            if language == Language::Cxx {
                cmd.args(["-x", "c++"]);
            }
            cmd.args([std, "-Wpedantic", "-Werror", "-fsyntax-only", "-I"])
                .arg(headers())
                .arg(p.path().join("p.c"));
            if test {
                cmd.arg("-DCUNO_TEST");
            }
            let run = p.run_command(cmd);
            assert_eq!(
                run.code,
                Some(0),
                "{std} test={test}: {}{}",
                run.stdout,
                run.stderr
            );
        }
    }
}

/// Tests registered from one place, here three made by one macro on one
/// line in C++20, keep the order they were registered in, where the
/// registry sorts by file and line (testing.md, "Common rules").
///
/// Mutation: put a registration before those at the same place; this
/// test fails.
#[test]
fn tests_from_one_place_keep_their_order() {
    let source = "#include <cuno/test.h>\n\
                  #define THREE cuno_test(\"first\") {} cuno_test(\"second\") {} cuno_test(\"third\") {}\n\
                  THREE\n";
    for &compiler in COMPILERS {
        let p = Project::new().file("three.cpp", source);
        let Some(exe) = build(&p, compiler, &[("three.cpp", CXX20)], true, "three") else {
            continue;
        };
        assert_eq!(
            names(&p, &exe),
            "first\nsecond\nthird\n",
            "{}",
            compiler.name()
        );
    }
}

/// The C macros, used from C++17, C++20 and C++23, compile under each
/// compiler's broad warnings, `-Wold-style-cast` and `-Wdouble-promotion`
/// among them, with a `float` compared and approximated
/// (`docs/en/specs/testing.md`, the headers raise no warning).
///
/// Mutation: cast with `(long double)` in C++'s `CUNO_TEST_APPROX` (fails
/// on Clang and GCC), or with `static_cast<long double>` there (fails on
/// GCC, `-Wuseless-cast` on a `long double` call or literal); this test
/// fails.
#[test]
fn the_c_macros_compile_cleanly_in_cxx() {
    let p = Project::new().file(
        "c_api.cpp",
        "#include <cuno/test.h>\n\n\
         static long double half(void) { return 0.5L; }\n\n\
         cuno_test(\"c api in c++\") {\n    \
         float f = 1.5f;\n    \
         cuno_check_approx(f, 1.5, 0.1);\n    \
         cuno_check_approx(half(), 0.5L, 0.1L);\n    \
         cuno_check_eq(f, 1.5f);\n\
         }\n",
    );
    for &compiler in COMPILERS {
        for flags in [CXX17, CXX20, CXX23] {
            let Some(cmd) = compile(compiler, flags, &p.path().join("c_api.cpp"), "c_api.obj")
            else {
                continue;
            };
            let run = p.run_command(cmd);
            assert_eq!(
                run.code,
                Some(0),
                "{}:\n{}{}",
                compiler.name(),
                run.stdout,
                run.stderr
            );
        }
    }
}

/// The C approximation widens its arguments without a warning: a call
/// returning an integer, which a cast would make GCC's and Clang's
/// `-Wbad-function-cast`, and `float`, `double` and `long double` values
/// (`docs/en/specs/testing.md`, the headers raise no warning).
///
/// Mutation: cast with `(long double)` in C's `CUNO_TEST_APPROX`; this test
/// fails on Clang and GCC.
#[test]
fn the_c_approximation_widens_without_warnings() {
    let p = Project::new().file(
        "approx.c",
        "#include <cuno/test.h>\n\n\
         static int three(void) { return 3; }\n\n\
         enum level { low = 1 };\n\n\
         cuno_test(\"approx\") {\n    \
         float f = 1.5f;\n    \
         double d = 1.5;\n    \
         cuno_check_approx(three(), 3, 1);\n    \
         cuno_check_approx(f, d, 0.1f);\n    \
         cuno_check_approx(1.0L, low, 0.5L);\n\
         }\n",
    );
    for &compiler in COMPILERS {
        let Some(cmd) = compile(compiler, TEST, &p.path().join("approx.c"), "approx.obj") else {
            continue;
        };
        let run = p.run_command(cmd);
        assert_eq!(
            run.code,
            Some(0),
            "{}:\n{}{}",
            compiler.name(),
            run.stdout,
            run.stderr
        );
    }
}

/// An approximation compares each argument's own value, widened by its
/// type: an `unsigned long long` above `LLONG_MAX` stays positive, a
/// negative `int` and `long long` stay negative, a `double` keeps the
/// digits a `float` would lose, and C++ widens the same. Every check here
/// holds only if that is so, so the test passes with nothing failed.
///
/// Mutations: in C's `CUNO_TEST_WIDE`,
/// - route `unsigned long long` to the signed helper
/// - route `int` or `long long` to the unsigned one
/// - route `double` through `float`
///
/// Each of these makes this test fail.
#[test]
fn an_approximation_compares_each_type_s_own_value() {
    const C: &str = "#include <cuno/test.h>\n#include <limits.h>\n\n\
         cuno_test(\"approx_holds\") {\n    \
         unsigned long long big = ULLONG_MAX - 1;\n    \
         int negative = -5;\n    \
         long long very = -9000000000LL;\n    \
         double fine = 1.0 + 1e-12;\n    \
         unsigned u = 3000000000u;\n    \
         cuno_check_approx(big, 18446744073709551614.0L, 1e6L);\n    \
         cuno_check_approx(negative, -5.0, 0.5);\n    \
         cuno_check_approx(very, -9000000000.0, 0.5);\n    \
         cuno_check_approx(fine, 1.000000000001, 1e-15);\n    \
         cuno_check_approx(u, 3000000000.0, 0.5);\n\
         }\n";
    const CXX: &str = "#include <cuno/test.h>\n#include <climits>\n\n\
         cuno_test(\"approx_holds_cxx\") {\n    \
         unsigned long long big = ULLONG_MAX - 1;\n    \
         long long very = -9000000000LL;\n    \
         double fine = 1.0 + 1e-12;\n    \
         cuno_check_approx(big, 18446744073709551614.0L, 1e6L);\n    \
         cuno_check_approx(very, -9000000000.0, 0.5);\n    \
         cuno_check_approx(fine, 1.000000000001, 1e-15);\n\
         }\n";
    for &compiler in COMPILERS {
        let p = Project::new().file("approx.c", C).file("approx.cpp", CXX);
        let Some(exe) = build(
            &p,
            compiler,
            &[("approx.c", TEST), ("approx.cpp", CXX20)],
            true,
            "approx",
        ) else {
            continue;
        };
        for name in ["approx_holds", "approx_holds_cxx"] {
            let (code, records) = exact(&p, &exe, name);
            assert_eq!(code, Some(0), "{} {name}:\n{records}", compiler.name());
            assert!(
                !records.contains("fail"),
                "{} {name}:\n{records}",
                compiler.name()
            );
        }
    }
}

/// The table of flags the spec promises the headers are silent under, by
/// compiler, as `(name, C flags, C++ flags)`.
fn spec_table() -> Vec<(String, Vec<String>, Vec<String>)> {
    let spec = Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/en/specs/testing.md");
    let text = std::fs::read_to_string(&spec).expect("the spec is in the repository");
    let after = text
        .split("| Compiler | C | C++ |")
        .nth(1)
        .expect("testing.md has the table of promised flags");
    let flags = |cell: &str| -> Vec<String> {
        cell.split('`')
            .skip(1)
            .step_by(2)
            .map(str::to_owned)
            .collect()
    };
    after
        .lines()
        .skip(2)
        .map(str::trim)
        .take_while(|l| l.starts_with('|'))
        .map(|row| {
            let cells: Vec<&str> = row.trim_matches('|').split('|').map(str::trim).collect();
            (cells[0].to_owned(), flags(cells[1]), flags(cells[2]))
        })
        .collect()
}

/// The headers are compiled under exactly the warning flags the spec
/// promises they are silent under, per compiler and language.
///
/// Mutation: drop or add a flag in `PROMISED`, or in the spec's table;
/// this test fails.
#[test]
fn the_promised_warning_flags_are_the_spec_s() {
    let code: Vec<(String, Vec<String>, Vec<String>)> = PROMISED
        .iter()
        .map(|(name, c, cxx)| {
            let owned = |f: &[&str]| f.iter().map(|s| (*s).to_owned()).collect();
            ((*name).to_owned(), owned(c), owned(cxx))
        })
        .collect();
    assert_eq!(code, spec_table());
}

/// The C++20 API (`cuno/test.hpp`, `cuno::test::suite`) is gone from what
/// describes cuno as it is and what it ships: the specs, the guides, the
/// README, the examples, the `cuno new` sources and templates and the
/// bundled headers name it nowhere; the testing spec says only that the
/// lambda API was retired (`docs/en/specs/testing.md`, "Requirements for
/// A"). The roadmap and the changelog, which record what each milestone
/// and release delivered, still may.
///
/// Mutations: write `#include <cuno/test.hpp>` back into
/// - a template
/// - an example
/// - a guide
/// - the README
/// - `cuno new`'s source
///
/// Each of these makes this test fail.
#[test]
fn the_cxx20_api_is_named_nowhere() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let dirs = [
        "docs/en/specs",
        "docs/ja/specs",
        "docs/en/guides",
        "docs/ja/guides",
        "examples",
        "crates/cuno-cli/templates",
        "crates/cuno-cli/src",
        "crates/cuno-build/headers",
    ];
    let mut found = Vec::new();
    let readme = std::fs::read_to_string(root.join("README.md")).unwrap();
    if readme.contains("test.hpp") || readme.contains("cuno::test") {
        found.push("README.md".to_owned());
    }
    let mut stack: Vec<PathBuf> = dirs.iter().map(|d| root.join(d)).collect();
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).unwrap().map(Result::unwrap) {
            let path = entry.path();
            let name = entry.file_name();
            if path.is_dir() {
                // Build output an example's run may leave.
                if name != "target" {
                    stack.push(path);
                }
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            for needle in ["test.hpp", "cuno::test"] {
                if text.contains(needle) {
                    found.push(format!("{}: {needle}", path.display()));
                }
            }
        }
    }
    assert!(found.is_empty(), "{found:#?}");
}
