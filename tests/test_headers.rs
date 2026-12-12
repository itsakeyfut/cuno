//! cuno's bundled test headers and runtime (`crates/cuno-build/headers/cuno/`), compiled with
//! each compiler here: tests register, run one at a time and report through
//! the result file, in C, C++17 and C++20, in one executable; and a normal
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
}

impl Std {
    fn language(self) -> Language {
        match self {
            Std::C11 => Language::C,
            Std::Cxx17 | Std::Cxx20 => Language::Cxx,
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

const CXX20: Flags = Flags {
    std: Std::Cxx20,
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

const CXX20_TESTS: &str = r#"#include <cuno/test.hpp>
#include <string>
#include <vector>

static cuno::test::suite tests = [] {
    using namespace cuno::test;
    test("cxx20 passes", [] {
        std::vector<int> v{1, 2, 3};
        expect(eq(v.size(), 3));
        expect(true);
        expect(approx(0.1 + 0.2, 0.3, 1e-9));
        expect(ne(std::string("a"), "b"));
    });
    test("cxx20 check goes on", [] {
        info("n = ", 42);
        expect(eq(std::string("abc"), "abd"));
        expect(lt(2, 1));
    });
    test("cxx20 require ends", [] {
        require(false);
        expect(false);
    });
    test("cxx20 skips", [] { skip("later"); });
#if defined(__cpp_exceptions) || defined(_CPPUNWIND)
    test("cxx20 exceptions", [] {
        expect(throws<int>([] { throw 1; }));
        expect(nothrow([] {}));
        expect(throws<int>([] {}));
    });
#endif
};
"#;

/// Every test, in C, C++17 and C++20 in one executable (a package
/// may mix the two languages, testing.md, "Common rules"), is listed
/// once, runs alone, and reports through the result file: failures with
/// their place and values, `info`, skips, a `require` that ends the test, and
/// the exit code.
///
/// Mutations, each failing this test:
/// - register nothing in `cuno_test` or in `test` (the list is short);
/// - drop the Clang branch's `constructor` attribute (Clang registers no C
///   test);
/// - let `cuno_test_compare` or `detail::compare` pass a failed comparison;
/// - let a fatal failure return (the check after a `require` reports);
/// - write `done` before running the test, or not at all;
/// - compare a negative signed value as unsigned (`-1 < 1u` fails).
#[test]
fn tests_register_run_and_report_on_every_compiler() {
    for &compiler in COMPILERS {
        let p = Project::new()
            .file("c_tests.c", C_TESTS)
            .file("cxx17_tests.cpp", CXX17_TESTS)
            .file("cxx20_tests.cpp", CXX20_TESTS);
        let c = TEST;
        let cxx17 = Flags {
            std: Std::Cxx17,
            ..TEST
        };
        let cxx20 = Flags {
            std: Std::Cxx20,
            ..TEST
        };
        let Some(exe) = build(
            &p,
            compiler,
            &[
                ("c_tests.c", c),
                ("cxx17_tests.cpp", cxx17),
                ("cxx20_tests.cpp", cxx20),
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
             cxx20 passes\ncxx20 check goes on\ncxx20 require ends\ncxx20 skips\n\
             cxx20 exceptions\n",
            "{who}"
        );
        let expected: [(&str, i32, &str); 11] = [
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
            ("cxx20 passes", 0, "done"),
            (
                "cxx20 check goes on",
                1,
                "info n = 42\n\
                 fail cxx20_tests.cpp:16 eq failed\\n  left:  \"abc\"\\n  right: \"abd\"\n\
                 fail cxx20_tests.cpp:17 lt failed\\n  left:  2\\n  right: 1\n\
                 done",
            ),
            (
                "cxx20 require ends",
                1,
                "fail cxx20_tests.cpp:20 require failed\ndone",
            ),
            ("cxx20 skips", 0, "skip later"),
            (
                "cxx20 exceptions",
                1,
                "fail cxx20_tests.cpp:28 throws failed: nothing was thrown\ndone",
            ),
        ];
        for (name, code, events) in expected {
            assert_eq!(
                exact(&p, &exe, name),
                (Some(code), events.to_owned()),
                "{who}: {name}"
            );
        }
    }
}

/// `require` ends a test with exceptions disabled, as games build
/// (testing.md, "Common rules").
///
/// Mutation: end a fatal failure by throwing; the file does not compile
/// without exceptions, or the check after `require` reports.
#[test]
fn require_ends_a_test_without_exceptions() {
    for &compiler in COMPILERS {
        let p = Project::new().file("t.cpp", CXX20_TESTS);
        let flags = Flags {
            std: Std::Cxx20,
            test: true,
            exceptions: false,
            lto: false,
        };
        let Some(exe) = build(&p, compiler, &[("t.cpp", flags)], true, "t") else {
            continue;
        };
        assert!(
            !names(&p, &exe).contains("exceptions"),
            "{}",
            compiler.name()
        );
        assert_eq!(
            exact(&p, &exe, "cxx20 require ends"),
            (Some(1), "fail t.cpp:20 require failed\ndone".to_owned()),
            "{}",
            compiler.name()
        );
    }
}

const SHARED_HPP: &str = r#"#include <cuno/test.hpp>
inline int twice(int x) { return 2 * x; }
static cuno::test::suite shared_tests = [] {
    cuno::test::test("twice doubles", [] { cuno::test::expect(cuno::test::eq(twice(2), 4)); });
};
"#;

/// `--list` writes a record for every registration, with the place it
/// names and the entry it came through, and leaves telling tests apart to
/// cuno (testing.md, "Common rules"): a C++ test in a header two files
/// include is listed twice from one place, and two tests of one name are
/// listed from their own places. `--exact` runs the first registration.
///
/// Mutation: list each name once, drop a field from the `test` record,
/// mark a `test.hpp` registration `macro`, or number a header's two copies
/// as one translation unit; this test fails.
#[test]
fn every_registration_is_listed_with_its_place() {
    let same = "#include <cuno/test.hpp>\n\
                static cuno::test::suite s = [] { cuno::test::test(\"same\", [] {}); };\n";
    for &compiler in COMPILERS {
        let p = Project::new()
            .file("shared.hpp", SHARED_HPP)
            .file("a.cpp", &format!("#include \"shared.hpp\"\n{same}"))
            .file("b.cpp", &format!("#include \"shared.hpp\"\n\n{same}"));
        let Some(exe) = build(
            &p,
            compiler,
            &[("a.cpp", CXX20), ("b.cpp", CXX20)],
            true,
            "shared",
        ) else {
            continue;
        };
        let who = compiler.name();
        let text = list(&p, &exe);
        // Each record ends with the translation unit that registered it.
        let mut listed: Vec<(&str, &str)> = text
            .lines()
            .map(|record| record.rsplit_once(' ').unwrap())
            .collect();
        listed.sort_unstable();
        let places: Vec<&str> = listed.iter().map(|(place, _)| *place).collect();
        assert_eq!(
            places,
            [
                "test same a.cpp 3 modern",
                "test same b.cpp 4 modern",
                "test twice doubles shared.hpp 4 modern",
                "test twice doubles shared.hpp 4 modern",
            ],
            "{who}"
        );
        // The header's two copies come from the two files' own units, which
        // is what makes them one test rather than one registered twice.
        assert_ne!(listed[2].1, listed[3].1, "{who}: {text}");
        assert!(listed.iter().all(|(_, unit)| *unit != "0"), "{who}: {text}");
        assert_eq!(
            exact(&p, &exe, "twice doubles"),
            (Some(0), "done".to_owned()),
            "{who}"
        );
    }
}

/// On every compiler, in C and C++17, a macro test is named by a string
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
            );
        let cxx17 = Flags {
            std: Std::Cxx17,
            ..TEST
        };
        let Some(exe) = build(
            &p,
            compiler,
            &[("a.c", TEST), ("b.c", TEST), ("c.cpp", cxx17)],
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
            ["b: same line", "c++17: 足し算", "vector push 🧠"],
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

/// The macro API's registrations are marked `macro`, so that cuno can
/// refuse one compiled more than once (a test in a header). Every compiler
/// lists both: on MSVC each C file's registration has a name of its own,
/// made with its `CUNO_TEST_UNIT` (testing.md, "Common rules").
///
/// Mutation: mark a macro registration `modern`, leave `CUNO_TEST_UNIT` out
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

/// Every C and C++ test registers through link-time optimisation, which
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
                "#include <cuno/test.hpp>\n\
                 static cuno::test::suite s = [] { cuno::test::test(\"in cxx\", [] {}); };\n",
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

/// GCC compiles tests and the runtime without a `note:`: a value travels
/// by pointer, since passing or returning the
/// union holding a `long double` by value makes GCC note its ABI change in
/// GCC 4.4 (`-Wpsabi`), which `-Werror` does not stop. Linux only: MinGW's
/// GCC passes that union by reference anyway and notes nothing.
///
/// Mutation: make `cuno_test_format` take its value by value again; GCC
/// notes the ABI change where `test.hpp` calls it and this test fails.
#[cfg(target_os = "linux")]
#[test]
fn gcc_notes_nothing_in_the_headers() {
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
        .file(
            "cxx17.cpp",
            "#include <cuno/test.h>\n\
             cuno_test(\"values\") {\n\
                 long double x = 1.5L;\n\
                 cuno_check_eq(1, 1);\n\
                 cuno_check_eq(2.0f, 2.0f);\n\
                 cuno_check_eq(x, x);\n\
                 cuno_check_approx(1.0, 1.0, 0.1);\n\
             }\n",
        )
        .file(
            "cxx20.cpp",
            "#include <cuno/test.hpp>\n\
             static cuno::test::suite s = [] {\n\
                 using namespace cuno::test;\n\
                 test(\"values\", [] {\n\
                     long double x = 1.5L;\n\
                     expect(eq(1, 1));\n\
                     expect(eq(2.0, 2.0));\n\
                     expect(eq(x, x));\n\
                     expect(approx(1.0, 1.0, 0.1));\n\
                 });\n\
             };\n",
        );
    let main = headers().join("cuno").join("test_main.c");
    let sources = [
        (p.path().join("c.c"), TEST),
        (
            p.path().join("cxx17.cpp"),
            Flags {
                std: Std::Cxx17,
                ..TEST
            },
        ),
        (p.path().join("cxx20.cpp"), CXX20),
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
/// runs no test code: it links without the runtime (testing.md, "Common
/// rules"), and a suite's function is never called.
///
/// Mutation: register in a normal build (the link fails on the runtime's
/// missing symbols), leave out the C++ header's no-op runtime for a normal
/// build (GCC at `-O0` then fails to link), or call the suite's function
/// without `CUNO_TEST` (the program prints); this test fails.
#[test]
fn a_normal_build_compiles_no_test() {
    let program = "int main(void) { return add(1, 2) == 3 ? 0 : 1; }\n";
    for &compiler in COMPILERS {
        let p = Project::new()
            .file("c.c", &format!("{C_TESTS}{program}"))
            .file("cxx17.cpp", &CXX17_TESTS.replace("cxx17_", "normal17_"))
            .file("cxx20.cpp", CXX20_TESTS)
            .file(
                "declares.cpp",
                "#include <cuno/test.hpp>
#include <cstdio>
                 static cuno::test::suite declared = [] { std::puts(\"declared\"); };
",
            );
        let normal = Flags {
            test: false,
            ..TEST
        };
        let Some(exe) = build(
            &p,
            compiler,
            &[
                ("c.c", normal),
                (
                    "cxx17.cpp",
                    Flags {
                        std: Std::Cxx17,
                        ..normal
                    },
                ),
                (
                    "cxx20.cpp",
                    Flags {
                        std: Std::Cxx20,
                        ..normal
                    },
                ),
                (
                    "declares.cpp",
                    Flags {
                        std: Std::Cxx20,
                        ..normal
                    },
                ),
            ],
            false,
            "normal",
        ) else {
            continue;
        };
        let run = p.run(&exe, &[]);
        assert_eq!(run.code, Some(0), "{}", compiler.name());
        assert_eq!(run.stdout, "", "{}: a suite ran", compiler.name());
    }
}

const EDGE_CPP: &str = r#"#include <cuno/test.hpp>
#include <climits>
static cuno::test::suite tests = [] {
    using namespace cuno::test;
    test("signs", [] { expect(eq(-1, UINT_MAX)); expect(lt(-1, 0u)); });
    test("escapes", [] { info("a\tb\\c\rd"); });
    test("floats", [] { expect(approx(1.5, 2.0, 0.25)); expect(eq(0.5, 0.25)); });
    test("null text", [] { const char *p = nullptr; expect(eq(p, "x")); });
    test("other exception", [] { expect(throws<int>([] { throw 1.0; })); });
};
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
/// - compare C++ integers after converting one to the other's type, so
///   `eq(-1, UINT_MAX)` passes;
/// - drop the escaping of a tab, CR or backslash in `cuno_test_field` (the
///   line splits where cuno reads a field);
/// - show floating-point values, or `approx`'s two sides, any other way
///   (MinGW's long double through the UCRT's `snprintf`, or a `cuno_info`
///   of one through its `vsnprintf`, shows garbage);
/// - show a null `const char *` as an empty string;
/// - report an exception of another type in `throws` as anything else.
#[test]
fn failures_show_their_values_and_fields_are_escaped() {
    for &compiler in COMPILERS {
        let p = Project::new()
            .file("edge.cpp", EDGE_CPP)
            .file("edge.c", EDGE_C);
        let cxx20 = Flags {
            std: Std::Cxx20,
            ..TEST
        };
        let Some(exe) = build(
            &p,
            compiler,
            &[("edge.cpp", cxx20), ("edge.c", TEST)],
            true,
            "edge",
        ) else {
            continue;
        };
        let expected: [(&str, i32, &str); 6] = [
            (
                "signs",
                1,
                "fail edge.cpp:5 eq failed\\n  left:  -1\\n  right: 4294967295\ndone",
            ),
            ("escapes", 0, "info a\\tb\\\\c\\rd\ndone"),
            (
                "floats",
                1,
                "fail edge.cpp:7 approx failed\\n  left:  1.5\\n  right: 2\n\
                 fail edge.cpp:7 eq failed\\n  left:  0.5\\n  right: 0.25\n\
                 done",
            ),
            (
                "null text",
                1,
                "fail edge.cpp:8 eq failed\\n  left:  NULL\\n  right: \"x\"\ndone",
            ),
            (
                "other exception",
                1,
                "fail edge.cpp:9 throws failed: an exception of another type was thrown\ndone",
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
            "#include <cuno/test.hpp>\n\
             static cuno::test::suite s = [] {\n\
             cuno::test::test(\"\", [] {});\n\
             cuno::test::test(\"two\\nlines\", [] {});\n\
             };\n",
        );
        let cxx20 = Flags {
            std: Std::Cxx20,
            ..TEST
        };
        let Some(exe) = build(&p, compiler, &[("names.cpp", cxx20)], true, "names") else {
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
            run.stderr.contains("names.cpp:3 ") && run.stderr.contains("names.cpp:4 "),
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
/// Mutations, each failing this test: return 0 for an unknown name; open
/// `CUNO_TEST_RESULT` without checking it is set (the run crashes or writes
/// nothing); accept no arguments.
#[test]
fn a_test_executable_run_by_hand() {
    for &compiler in COMPILERS {
        let p = Project::new().file("edge.cpp", EDGE_CPP);
        let cxx20 = Flags {
            std: Std::Cxx20,
            ..TEST
        };
        let Some(exe) = build(&p, compiler, &[("edge.cpp", cxx20)], true, "hand") else {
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
                .starts_with("usage: --list | --exact <name>\n"),
            "{who}"
        );
        let run = p.run(&exe, &["--exact", "escapes"]);
        assert_eq!(
            (run.code, run.stderr.replace("\r\n", "\n")),
            (Some(0), "info\ta\\tb\\\\c\\rd\ndone\n".to_owned()),
            "{who}"
        );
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
        for file in ["test.h", "test.hpp", "test_main.c"] {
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

const OPS_CPP: &str = r#"#include <cuno/test.hpp>
static cuno::test::suite tests = [] {
    using namespace cuno::test;
    test("cxx ops", [] {
        char c = 'a';
        expect(ne(1, 1));
        expect(le(2, 1));
        expect(gt(1, 2));
        expect(ge(1, 2));
        expect(eq(c, 'b'));
        expect(eq(c, 'a'));
        expect(approx(1.0, 1.5, 0.5));
        expect(ne(1.0, 1.0));
        expect(lt(2.0, 1.0));
        expect(le(2.0, 1.0));
        expect(gt(1.0, 2.0));
        expect(ge(1.0, 2.0));
    });
    test("cxx require ne", [] { require(ne(1, 1)); expect(false); });
    test("cxx skip after failure", [] { expect(false); skip("later"); });
    test("cxx enum", [] {
        enum class color { red = 1, green = 2 };
        expect(eq(color::red, color::green));
    });
};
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

/// Every comparison, in both entries, reports its own failure; a NaN is
/// equal to nothing in C; `approx` holds at its tolerance; C++ compares
/// characters and C compares enums; a `require` of any kind ends the test;
/// and a skip after a failure still fails (testing.md, "Contract between
/// cuno and test executables").
///
/// Mutations, each failing this test:
/// - point any `cuno_check_*` or `cuno_require_*` macro at another
///   operator, or `ne`, `le`, `gt`, `ge` in `test.hpp`;
/// - return SAME for an unordered pair in `cuno_test_order`;
/// - compare `approx` with `<` rather than `<=`;
/// - send a character through `std::cmp_equal` (C++ does not compile);
/// - match `x` itself rather than `1 ? (x) : (x)` in `CUNO_TEST_VALUE`
///   (MSVC does not compile the enum);
/// - map `float` or `long double` to another kind in the `_Generic` table;
/// - let `cuno_require_approx` go on, or `cuno_test_skip` exit 0 after a
///   failure;
/// - in `cuno_test_compare_of` (C++17), compare `&x` with `&x`, swap `&x`
///   and `&y`, or fill `y` from `a`;
/// - give `unsigned long long` the signed kind, or `long long` the
///   unsigned kind, among C++'s `cuno_test_value_of` overloads;
/// - show an enum as 0 rather than its underlying value in `test.hpp`.
#[test]
fn comparisons_report_exactly() {
    for &compiler in COMPILERS {
        let p = Project::new()
            .file("ops.c", OPS_C)
            .file("ops.cpp", OPS_CPP)
            .file("ops17.cpp", OPS_CXX17);
        let cxx17 = Flags {
            std: Std::Cxx17,
            ..TEST
        };
        let Some(exe) = build(
            &p,
            compiler,
            &[("ops.c", TEST), ("ops.cpp", CXX20), ("ops17.cpp", cxx17)],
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
            cxx(6, "ne", "1", "1"),
            cxx(7, "le", "2", "1"),
            cxx(8, "gt", "1", "2"),
            cxx(9, "ge", "1", "2"),
            cxx(10, "eq", "97", "98"),
            cxx(13, "ne", "1", "1"),
            cxx(14, "lt", "2", "1"),
            cxx(15, "le", "2", "1"),
            cxx(16, "gt", "1", "2"),
            cxx(17, "ge", "1", "2"),
        ]
        .concat();
        assert_eq!(
            exact(&p, &exe, "cxx ops"),
            (Some(1), format!("{cxx_ops}done")),
            "{who}"
        );
        assert_eq!(
            exact(&p, &exe, "cxx require ne"),
            (Some(1), format!("{}done", cxx(19, "ne", "1", "1"))),
            "{who}"
        );
        assert_eq!(
            exact(&p, &exe, "cxx skip after failure"),
            (
                Some(1),
                "fail ops.cpp:20 expect failed\nskip later".to_owned()
            ),
            "{who}"
        );
        assert_eq!(
            exact(&p, &exe, "cxx enum"),
            (Some(1), format!("{}done", cxx(23, "eq", "1", "2"))),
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

const POINTERS_CXX20: &str = r#"#include <cuno/test.hpp>
static cuno::test::suite tests = [] {
    using namespace cuno::test;
    test("cxx20 pointers", [] {
        int a[4] = {0, 1, 2, 3};
        expect(eq(&a[0], &a[3]));
        expect(lt(&a[3], &a[0]));
    });
};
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
/// in C, in C++17's macros and in `test.hpp`, and pointers into one array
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
            .file("p20.cpp", POINTERS_CXX20);
        let cxx17 = Flags {
            std: Std::Cxx17,
            ..TEST
        };
        let Some(exe) = build(
            &p,
            compiler,
            &[("p.c", TEST), ("p17.cpp", cxx17), ("p20.cpp", CXX20)],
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
                "cxx20 pointers",
                "fail p20.cpp:6 eq failed",
                "fail p20.cpp:7 lt failed",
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
            "#include <cuno/test.hpp>\n\
             static cuno::test::suite s = [] { cuno::test::test(\"足し算 é\", [] {}); };\n",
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
/// `warnings-as-errors` pass, a test compiles in C and C++17, test build or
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
    for (language, std) in [(Language::C, "-std=c11"), (Language::Cxx, "-std=c++17")] {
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

/// Tests registered from one place keep the order they were registered in,
/// where the registry sorts by file and line (testing.md, "Common rules").
///
/// Mutation: put a registration before those at the same place; this
/// test fails.
#[test]
fn tests_from_one_place_keep_their_order() {
    let source = r#"#include <cuno/test.hpp>
#include <initializer_list>
static cuno::test::suite tests = [] {
    for (const char *name : {"first", "second", "third"}) cuno::test::test(name, [] {});
};
"#;
    for &compiler in COMPILERS {
        let p = Project::new().file("loop.cpp", source);
        let cxx20 = Flags {
            std: Std::Cxx20,
            ..TEST
        };
        let Some(exe) = build(&p, compiler, &[("loop.cpp", cxx20)], true, "loop") else {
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

/// The C macros, used from C++, compile under each compiler's broad
/// warnings, `-Wold-style-cast` and `-Wdouble-promotion` among them, with a
/// `float` compared and approximated (`docs/en/specs/testing.md`, the
/// headers raise no warning).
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
        let Some(cmd) = compile(compiler, CXX20, &p.path().join("c_api.cpp"), "c_api.obj") else {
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
/// Mutation: route `unsigned long long` to the signed helper, `int` or
/// `long long` to the unsigned one, or `double` through `float`, in C's
/// `CUNO_TEST_WIDE`; this test fails.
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
