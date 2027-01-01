//! `cuno lint` run as a process, on each compiler found with clang-tidy:
//! what it analyses, shows, fixes and exits with
//! (`docs/en/specs/commands.md`, "`cuno lint`";
//! `docs/en/specs/dev-tools.md`, "`[lint]`").

mod support;

use support::compilers::{Compiler, Language, require, require_llvm_tool};
use support::{Project, assert_compiled_with};

const MANIFEST: &str = "[package]\nname = \"app\"\nversion = \"0.1.0\"\n";

/// Code with a `modernize-use-nullptr` finding.
const ZERO: &str = "int main() {\n    int* p = 0;\n    return p == 0 ? 0 : 1;\n}\n";

/// The compilers of this system: MSVC and clang-cl are Windows'.
const COMPILERS: &[(&str, Compiler)] = &[
    #[cfg(windows)]
    ("msvc", Compiler::Msvc),
    ("clang", Compiler::Clang),
    #[cfg(windows)]
    ("clang-cl", Compiler::ClangCl),
    #[cfg(not(target_os = "macos"))]
    ("gcc", Compiler::Gcc),
    #[cfg(target_os = "macos")]
    ("apple-clang", Compiler::AppleClang),
];

/// `path` (written with `/`) as cuno shows it on this system.
fn native(path: &str) -> String {
    path.replace('/', std::path::MAIN_SEPARATOR_STR)
}

/// The compilers here, when clang-tidy is too.
fn compilers() -> Vec<&'static str> {
    if require_llvm_tool("clang-tidy").is_none() {
        return Vec::new();
    }
    COMPILERS
        .iter()
        .filter(|(_, c)| require(*c, Language::Cxx, "x.cpp", "x.exe").is_some())
        .map(|(name, _)| *name)
        .collect()
}

fn package(lint: &str) -> Project {
    Project::new()
        .file("Cuno.toml", &format!("{MANIFEST}[lint]\n{lint}"))
        .file("src/main.cpp", ZERO)
        .file(
            "src/third_party/v.cpp",
            "void v() { int* q = 0; (void)q; }\n",
        )
}

/// A preset finding is a warning, exit 0; the same check in `deny` is an
/// error, exit 1; an excluded file is not analysed; the last line counts
/// files and findings.
///
/// Mutation: ignore `deny`, analyse an excluded file, or count a warning
/// as an error; this test fails.
#[test]
fn warnings_pass_and_deny_fails() {
    for name in compilers() {
        let project = package(
            "preset = \"none\"\nwarn = [\"modernize-use-nullptr\"]\nexclude = [\"src/third_party/**\"]\n",
        );
        let run = project.cuno(&["lint", "--compiler", name]);
        assert_eq!(run.code, Some(0), "{name}: {}", run.stderr);
        assert!(
            run.stderr
                .contains("warning: use nullptr [modernize-use-nullptr]"),
            "{name}: {}",
            run.stderr
        );
        assert!(!run.stderr.contains("v.cpp"), "{name}: {}", run.stderr);
        assert!(
            run.stderr
                .ends_with("      Linted 1 file: 2 warnings, 0 errors\n"),
            "{name}: {}",
            run.stderr
        );

        let project = package(
            "preset = \"none\"\ndeny = [\"modernize-use-nullptr\"]\nexclude = [\"src/third_party/**\"]\n",
        );
        let run = project.cuno(&["lint", "--compiler", name]);
        assert_eq!(run.code, Some(1), "{name}: {}", run.stderr);
        assert!(
            run.stderr.contains("error: use nullptr"),
            "{name}: {}",
            run.stderr
        );
        assert!(
            run.stderr.ends_with("0 warnings, 2 errors\n"),
            "{name}: {}",
            run.stderr
        );
    }
}

/// A check's option in `[lint.check-options]` reaches clang-tidy: with
/// `LineThreshold = 1`, `readability-function-size` reports `main`, and
/// without it reports nothing (`docs/en/specs/dev-tools.md`,
/// "check-options").
///
/// Mutation: leave `CheckOptions` out of the configuration written for
/// clang-tidy; this test fails.
#[test]
fn a_check_option_reaches_clang_tidy() {
    let Some(name) = compilers().into_iter().next() else {
        return;
    };
    let lint = "preset = \"none\"\nwarn = [\"readability-function-size\"]\nexclude = [\"src/third_party/**\"]\n";
    let finding = "[readability-function-size]";
    let run = package(lint).cuno(&["lint", "--compiler", name]);
    assert_eq!(run.code, Some(0), "{name}: {}", run.stderr);
    assert!(!run.stderr.contains(finding), "{name}: {}", run.stderr);

    let project = package(&format!(
        "{lint}\n[lint.check-options.readability-function-size]\nLineThreshold = 1\n"
    ));
    let run = project.cuno(&["lint", "--compiler", name]);
    assert_eq!(run.code, Some(0), "{name}: {}", run.stderr);
    assert!(run.stderr.contains(finding), "{name}: {}", run.stderr);
}

/// A source that does not compile is an error, exit 1.
///
/// Mutation: drop clang-tidy's compile errors as noise; this test fails.
#[test]
fn a_source_that_does_not_compile_fails() {
    for name in compilers() {
        let project = package("")
            .file("src/main.cpp", "int main() { return undeclared; }\n")
            .file("src/third_party/v.cpp", "void v() {}\n");
        let run = project.cuno(&["lint", "--compiler", name]);
        assert_eq!(run.code, Some(1), "{name}: {} {}", run.stderr, run.stderr);
        assert!(run.stderr.contains("undeclared"), "{name}: {}", run.stderr);
    }
}

/// `cuno lint` analyses with `_FORTIFY_SOURCE` turned off on macOS, even
/// where the package defines it, and leaves it as the build has it on
/// other hosts (`dev-tools.md`, "Target files"). The source stops the
/// analysis with `#error` when the macro is not as that says.
///
/// Mutations, each failing this test:
/// - give the arguments on Windows or Linux (fails there)
/// - leave them out of the `.clang-tidy` `cuno lint` runs with, or give
///   them before the database's own flags (`ExtraArgsBefore`): fails on
///   macOS alone, where the arguments are given
#[test]
fn lint_turns_fortify_off_on_macos_alone() {
    let check = if cfg!(target_os = "macos") {
        "#if !defined(_FORTIFY_SOURCE) || _FORTIFY_SOURCE != 0\n#error fortify is on\n#endif\n"
    } else {
        "#if _FORTIFY_SOURCE != 2\n#error fortify is not as the build has it\n#endif\n"
    };
    for name in compilers() {
        let run = Project::new()
            .file(
                "Cuno.toml",
                &format!(
                    "{MANIFEST}\n[build]\ndefines = [\"_FORTIFY_SOURCE=2\"]\n\n\
                     [lint]\npreset = \"none\"\ndeny = [\"modernize-use-nullptr\"]\n"
                ),
            )
            .file(
                "src/main.cpp",
                &format!("{check}int main() {{ return 0; }}\n"),
            )
            .cuno(&["lint", "--compiler", name]);
        assert_eq!(run.code, Some(0), "{name}: {}", run.stderr);
    }
}

/// `[lint] rules` makes each rule's checks errors on every compiler here,
/// MSVC's projects included: a numeric C-style cast (`no-c-casts`), a raw
/// subscript (`no-unsafe-buffers`, clang's warning given to clang-tidy)
/// and a `strcpy` (`no-unsafe-functions`) each fail `cuno lint` with
/// their check named, in C++ and in C. With `preset = "none"` and
/// `no-unsafe-buffers` alone, clang-tidy still runs and reports that alone,
/// even with options for other checks written; a flag that turns warnings
/// off does not hide it; and its finding in an excluded header is not the
/// package's (`dev-tools.md`, "rules").
///
/// Mutations, each failing this test:
/// - leave `-Wunsafe-buffer-usage` out of clang-tidy's arguments
/// - put a rule's checks in `warn`
/// - leave the check that keeps clang-tidy running out, or make it one
///   that reports
/// - keep `-w` or `/w` in what clang-tidy reads
/// - count a promoted warning in another file as a compile error
/// - on macOS, leave the `_FORTIFY_SOURCE` arguments out: the C package's
///   `strcpy` is then a macro for a builtin, and is not reported
#[test]
fn rules_fail_lint_on_every_compiler() {
    for name in compilers() {
        let project = |lint: &str, flags: &str| {
            Project::new()
                .file(
                    "Cuno.toml",
                    &format!("{MANIFEST}[lint]\n{lint}{flags}"),
                )
                .file(
                    "src/main.cpp",
                    "#include <cstring>\n\
                     void copy(char *to, const char *from) { std::strcpy(to, from); }\n\
                     int pick(const int *p, int n) { return p[n]; }\n\
                     int main() { double d = 2.5; int values[2] = {1, (int)d}; return pick(values, 1) - 2; }\n",
                )
        };
        let run = project(
            "preset = \"none\"\nrules = [\"no-c-casts\", \"no-unsafe-buffers\", \"no-unsafe-functions\"]\n",
            "",
        )
        .cuno(&["lint", "--compiler", name]);
        assert_eq!(run.code, Some(1), "{name}: {}", run.stderr);
        assert!(
            run.stderr.contains("google-readability-casting")
                && run.stderr.contains("clang-diagnostic-unsafe-buffer-usage")
                && run
                    .stderr
                    .contains("clang-analyzer-security.insecureAPI.strcpy"),
            "{name}: {}",
            run.stderr
        );
        // Alone, with options for a check that does not run: only the rule.
        let alone = project(
            "preset = \"none\"\nrules = [\"no-unsafe-buffers\"]\n\n\
             [lint.check-options.readability-identifier-naming]\nFunctionCase = \"CamelCase\"\n",
            "",
        )
        .cuno(&["lint", "--compiler", name]);
        assert_eq!(alone.code, Some(1), "{name}: {}", alone.stderr);
        assert!(
            alone
                .stderr
                .contains("clang-diagnostic-unsafe-buffer-usage")
                && alone
                    .stderr
                    .ends_with("Linted 1 file: 0 warnings, 1 error\n"),
            "{name}: {}",
            alone.stderr
        );
        // A flag that turns every warning off stays in the build alone.
        let off = if matches!(name, "msvc" | "clang-cl") {
            "/w"
        } else {
            "-w"
        };
        let silenced = project(
            "preset = \"none\"\nrules = [\"no-unsafe-buffers\"]\n",
            &format!("\n[build.{name}]\nflags = [\"{off}\"]\n"),
        )
        .cuno(&["lint", "--compiler", name]);
        assert_eq!(silenced.code, Some(1), "{name}: {}", silenced.stderr);
        assert!(
            silenced
                .stderr
                .contains("clang-diagnostic-unsafe-buffer-usage"),
            "{name}: {}",
            silenced.stderr
        );
        // A finding in an excluded header is not the package's.
        let vendored = Project::new()
            .file(
                "Cuno.toml",
                &format!(
                    "{MANIFEST}[lint]\npreset = \"none\"\nrules = [\"no-unsafe-buffers\"]\nexclude = [\"src/vendor/**\"]\n"
                ),
            )
            .file("src/vendor/v.h", "inline int at(const int *p, int n) { return p[n]; }\n")
            .file("src/main.cpp", "#include \"vendor/v.h\"\nint main() { return 0; }\n")
            .cuno(&["lint", "--compiler", name]);
        assert_eq!(vendored.code, Some(0), "{name}: {}", vendored.stderr);
        // A C package, with the rules of C and C++.
        let c = Project::new()
            .file(
                "Cuno.toml",
                "[package]\nname = \"tool\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n\
                 [lint]\npreset = \"none\"\nrules = [\"no-unsafe-buffers\", \"no-unsafe-functions\"]\n",
            )
            .file(
                "src/main.c",
                "#include <string.h>\n\
                 static void copy(char *to, const char *from) { strcpy(to, from); }\n\
                 static int pick(const int *p, int n) { return p[n]; }\n\
                 int main(void) { char b[4]; int v[2] = {1, 2}; copy(b, \"a\"); return pick(v, 1) - 2; }\n",
            )
            .cuno(&["lint", "--compiler", name]);
        assert_eq!(c.code, Some(1), "{name}: {}", c.stderr);
        assert!(
            c.stderr.contains("clang-diagnostic-unsafe-buffer-usage")
                && c.stderr
                    .contains("clang-analyzer-security.insecureAPI.strcpy"),
            "{name}: {}",
            c.stderr
        );
    }
}

/// The rules for game and engine code fail `cuno lint` on every compiler
/// here: a global `std::string` (`no-global-constructors`), `float` times a
/// `double` literal (`no-double-promotion`), a `std::vector` taken by value
/// (`no-needless-copies`), and `int` put into a `short` and into a
/// `uint8_t` (`no-narrowing`). A `constexpr` global and a function's local
/// static are not global constructors, nor is the registration of cuno's
/// own tests and benchmarks, and a flag that turns warnings off
/// does not hide `no-double-promotion`, written after a rule that needs no
/// warning (`dev-tools.md`, "rules").
///
/// Mutations, each failing this test:
/// - leave `-Wglobal-constructors` out of clang-tidy's arguments
/// - give `no-global-constructors` `-Wexit-time-destructors` as well
/// - drop the pragmas around `CUNO_TEST_REGISTER` or `CUNO_BENCH_REGISTER`
/// - leave `-Wimplicit-int-conversion` out of `no-narrowing`
/// - choose the copy without `-w` and `/w` by `no-unsafe-buffers` alone,
///   by the first rule alone, or only when every rule needs a warning
/// - put a rule's checks in `warn`
#[test]
fn game_rules_fail_lint_on_every_compiler() {
    for name in compilers() {
        let project = |rules: &str, flags: &str, source: &str| {
            Project::new()
                .file(
                    "Cuno.toml",
                    &format!("{MANIFEST}[lint]\npreset = \"none\"\nrules = [{rules}]\n{flags}"),
                )
                .file("src/main.cpp", source)
        };
        let source = "#include <string>\n\
             #include <vector>\n\
             std::string title = \"game\";\n\
             float scale(float v) { return v * 1.5; }\n\
             int count(std::vector<int> v) { return static_cast<int>(v.size()); }\n\
             short narrow(int v) { short s = v; return s; }\n\
             unsigned char pack(int v) { unsigned char c = v; return c; }\n\
             int main() { return count({1}) + narrow(0) + pack(0) - 1 + static_cast<int>(scale(0.0f)) + static_cast<int>(title.size()) - 4; }\n";
        let run = project(
            "\"no-global-constructors\", \"no-double-promotion\", \"no-needless-copies\", \"no-narrowing\"",
            "",
            source,
        )
        .cuno(&["lint", "--compiler", name]);
        assert_eq!(run.code, Some(1), "{name}: {}", run.stderr);
        for check in [
            "clang-diagnostic-global-constructors",
            "clang-diagnostic-double-promotion",
            "performance-unnecessary-value-param",
            "bugprone-narrowing-conversions",
            "clang-diagnostic-implicit-int-conversion",
        ] {
            assert!(run.stderr.contains(check), "{name} {check}: {}", run.stderr);
        }
        // A constant global runs no code at start-up, and a local static
        // is constructed when its function first runs.
        let constant = project(
            "\"no-global-constructors\"",
            "",
            "struct Size { int w; constexpr Size(int v) : w(v) {} };\n\
             constexpr Size screen{640};\n\
             struct Log { Log() {} ~Log() {} };\n\
             Log& log() { static Log l; return l; }\n\
             int main() { log(); return screen.w - 640; }\n",
        )
        .cuno(&["lint", "--compiler", name]);
        assert_eq!(constant.code, Some(0), "{name}: {}", constant.stderr);
        // cuno's own tests and benchmarks register themselves with a
        // global the rule would report at the user's line.
        let tested = project(
            "\"no-global-constructors\"",
            "",
            "int main() { return 0; }\n",
        )
        .file(
            "tests/t.cpp",
            "#include <cuno/test.h>\ncuno_test(\"one\") { cuno_check(true); }\n",
        )
        .file(
            "benches/b.cpp",
            "#include <cuno/bench.h>\ncuno_bench(\"one\") {}\n",
        )
        .cuno(&["lint", "--compiler", name]);
        assert_eq!(tested.code, Some(0), "{name}: {}", tested.stderr);
        // A flag that turns every warning off stays in the build alone.
        let off = if matches!(name, "msvc" | "clang-cl") {
            "/w"
        } else {
            "-w"
        };
        let silenced = project(
            "\"no-c-casts\", \"no-double-promotion\"",
            &format!("\n[build.{name}]\nflags = [\"{off}\"]\n"),
            "float scale(float v) { return v * 1.5; }\nint main() { return static_cast<int>(scale(0.0f)); }\n",
        )
        .cuno(&["lint", "--compiler", name]);
        assert_eq!(silenced.code, Some(1), "{name}: {}", silenced.stderr);
        assert!(
            silenced
                .stderr
                .contains("clang-diagnostic-double-promotion"),
            "{name}: {}",
            silenced.stderr
        );
    }
}

/// `--fix` fixes the source and does not count what it fixed.
///
/// Mutation: skip `--fix`, or count a fixed finding as an error; this test
/// fails.
#[test]
fn fix_fixes_the_source() {
    let Some(name) = compilers().first().copied() else {
        return;
    };
    let project = package("preset = \"none\"\ndeny = [\"modernize-use-nullptr\"]\n");
    let run = project.cuno(&["lint", "--fix", "--compiler", name]);
    assert_eq!(run.code, Some(0), "{name}: {} {}", run.stderr, run.stderr);
    let fixed = std::fs::read_to_string(project.path().join("src/main.cpp")).unwrap();
    assert!(fixed.contains("int* p = nullptr;"), "{fixed}");
}

/// A fix clang-tidy could not write, the source being read-only, fails the
/// run with `could not lint`, whichever stream clang-tidy reported it on;
/// it is not counted as linted (`commands.md`, "`cuno lint`").
///
/// Mutation: look for the failed write in standard error only, or take
/// any line holding the words for one; this test fails.
// Windows only: on Linux and macOS clang-tidy replaces the file through
// its directory, which a read-only file does not stop, so the fix is
// written there.
#[cfg(windows)]
#[test]
fn a_fix_that_cannot_be_written_fails() {
    let Some(name) = compilers().first().copied() else {
        return;
    };
    let project = package("preset = \"none\"\nwarn = [\"modernize-use-nullptr\"]\n");
    let main = project.path().join("src/main.cpp");
    let mut permissions = std::fs::metadata(&main).unwrap().permissions();
    permissions.set_readonly(true);
    std::fs::set_permissions(&main, permissions).unwrap();
    let run = project.cuno(&["lint", "--fix", "--compiler", name]);
    let mut permissions = std::fs::metadata(&main).unwrap().permissions();
    #[allow(clippy::permissions_set_readonly_false)]
    permissions.set_readonly(false);
    std::fs::set_permissions(&main, permissions).unwrap();
    assert_eq!(run.code, Some(1), "{name}: {}", run.stderr);
    assert!(
        run.stderr.contains("could not lint `src/main.cpp`"),
        "{name}: {}",
        run.stderr
    );
    let kept = std::fs::read_to_string(&main).unwrap();
    assert!(kept.contains("int* p = 0;"), "{kept}");
    // A source line that holds the words is not a failed write, with or
    // without `--fix`.
    let worded = package("preset = \"none\"\nwarn = [\"modernize-use-nullptr\"]\n").file(
        "src/main.cpp",
        "int main() {\n    int* p = 0; // unable to overwrite file\n    return p == 0 ? 0 : 1;\n}\n",
    );
    let run = worded.cuno(&["lint", "--compiler", name]);
    assert_eq!(run.code, Some(0), "{name}: {}", run.stderr);
    let run = worded.cuno(&["lint", "--fix", "--compiler", name]);
    assert_eq!(run.code, Some(0), "{name}: {}", run.stderr);
}

/// `--fix` never rewrites a file outside the package: a source whose fix
/// would also change a declaration in an `include-dirs` header is left
/// unfixed and reported as unfixed; a compile error in such a header is shown and
/// fails the run.
///
/// Mutation: apply fixes without looking where they go, or drop a foreign
/// compile error; this test fails.
#[test]
fn fix_leaves_other_packages_alone_and_their_errors_show() {
    let Some(name) = compilers().first().copied() else {
        return;
    };
    let vend = "#include <string>\nvoid f(std::string s);\n";
    let project = Project::new()
        .file(
            "Cuno.toml",
            &format!(
                "{MANIFEST}[build]\ninclude-dirs = [\"vend\"]\n[lint]\npreset = \"none\"\nwarn = [\"performance-unnecessary-value-param\"]\n"
            ),
        )
        .file("vend/v.h", vend)
        .file(
            "src/main.cpp",
            "#include \"v.h\"\nvoid f(std::string s) { (void)s.size(); }\nint main() { return 0; }\n",
        );
    let run = project.cuno(&["lint", "--fix", "--compiler", name]);
    assert!(
        run.stderr
            .contains("warning: `src/main.cpp` is not fixed: a fix would change `"),
        "{name}: {}",
        run.stderr
    );
    assert_eq!(
        std::fs::read_to_string(project.path().join("vend/v.h")).unwrap(),
        vend
    );

    std::fs::write(project.path().join("vend/v.h"), "#include \"nope.h\"\n").unwrap();
    let run = project.cuno(&["lint", "--compiler", name]);
    assert_eq!(run.code, Some(1), "{name}: {}", run.stderr);
    assert!(
        run.stderr.contains("'nope.h' file not found"),
        "{name}: {}",
        run.stderr
    );
}

support::per_compiler! {
    /// A package fresh from `cuno new`, C or C++, lints clean: nothing in the
    /// templates or in cuno's bundled test headers is a finding under the
    /// default preset.
    ///
    /// Mutation: put `bugprone-exception-escape` back in the preset, or drop
    /// the NOLINT on `CUNO_TEST_VALUE`'s conditional; the test of each
    /// compiler here fails.
    a_fresh_package_lints_clean = fresh_package_lints_clean,
    [#[cfg(windows)] msvc = Msvc, clang = Clang, #[cfg(windows)] clang_cl = ClangCl, #[cfg(not(target_os = "macos"))] gcc = Gcc, #[cfg(target_os = "macos")] apple_clang = AppleClang]
}

/// [`a_fresh_package_lints_clean`] on one compiler, when it and clang-tidy
/// are here: what `compilers()` asks of each compiler, asked of this one.
fn fresh_package_lints_clean(name: &str, compiler: Compiler) {
    if require_llvm_tool("clang-tidy").is_none()
        || require(compiler, Language::Cxx, "x.cpp", "x.exe").is_none()
    {
        return;
    }
    for lang in ["c++", "c"] {
        let parent = Project::new();
        let made = parent.cuno(&[
            "new",
            "app",
            "--std",
            if lang == "c" { "c17" } else { "c++20" },
            "--vcs",
            "none",
        ]);
        assert_eq!(made.code, Some(0), "{}", made.stderr);
        let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_cuno"));
        cmd.args(["lint", "--compiler", name])
            .current_dir(parent.path().join("app"));
        let run = parent.run_command(cmd);
        assert_eq!(
            (run.code, run.stderr.as_str()),
            (Some(0), "      Linted 2 files: 0 warnings, 0 errors\n"),
            "{name} {lang}"
        );
        assert_compiled_with(
            &parent.path().join("app"),
            compiler,
            &format!("{name} {lang}"),
        );
    }
}

/// With no check enabled, nothing runs: a warning, exit 0. The editors'
/// files are written all the same (`commands.md`, "`cuno lint`"). lint
/// takes no profile.
///
/// Mutation: run clang-tidy with no checks, write no editor file when none
/// is enabled, or accept `--release` or `--profile`, even hidden from the
/// help; this test fails.
#[test]
fn no_checks_and_no_profile() {
    let project = package("preset = \"none\"\n");
    project.cuno(&["lint"]).assert(
        0,
        "",
        "warning: no checks are enabled ([lint] preset = \"none\" and no warn / deny); nothing was analysed\n",
    );
    for file in [".clang-format", ".clang-tidy", "compile_commands.json"] {
        assert!(project.path().join(file).is_file(), "{file} not written");
    }
    for refused in [&["--release"][..], &["--profile", "release"]] {
        let run = project.cuno(&[&["lint"][..], refused].concat());
        assert_eq!(run.code, Some(2), "{refused:?}: {}", run.stderr);
    }
}

/// With no check enabled, nothing reads compile_commands.json, so a file
/// that cannot be written is a warning, as for the build
/// (`docs/en/specs/build.md`, "Output"), and lint still exits 0.
///
/// Mutation: let the failed write stop lint before the no-checks return;
/// this test fails.
#[test]
fn no_checks_and_an_unwritable_compile_commands_warns() {
    let project = package("preset = \"none\"\n");
    std::fs::create_dir(project.path().join("compile_commands.json")).unwrap();
    let run = project.cuno(&["lint"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(
        run.stderr
            .contains("warning: could not write compile_commands.json: ")
            && run.stderr.contains("nothing was analysed"),
        "{}",
        run.stderr
    );
}

/// With a check enabled, clang-tidy reads compile_commands.json, so a file
/// that cannot be written stops lint with exit code 3
/// (`docs/en/specs/commands.md`, "`cuno lint`"; #1206).
///
/// Mutation: choose `CompdbFor::LintNothing` whatever the checks; this test
/// fails.
#[test]
fn checks_and_an_unwritable_compile_commands_stops() {
    let Some(name) = compilers().into_iter().next() else {
        return;
    };
    let project = package("preset = \"recommended\"\n");
    std::fs::create_dir(project.path().join("compile_commands.json")).unwrap();
    let run = project.cuno(&["lint", "--compiler", name]);
    assert_eq!(run.code, Some(3), "{}", run.stderr);
    assert!(
        run.stderr
            .contains("error: could not write compile_commands.json: "),
        "{}",
        run.stderr
    );
}

/// With no check enabled, clang-tidy is not looked for, so a
/// `[toolchain.paths] clang-tidy` that names nothing is no error; the
/// package's rules run all the same, as the dev build runs them, since
/// editors read what they make (`docs/en/specs/commands.md`, "`cuno
/// lint`").
///
/// Mutation: look for clang-tidy with no check, or run the rules of the
/// checked packages alone; this test fails.
#[test]
fn no_checks_runs_the_rules_and_needs_no_clang_tidy() {
    let project = Project::new()
        .file(
            "Cuno.toml",
            &format!(
                "{MANIFEST}[lint]\npreset = \"none\"\n\n\
                 [[build.rule]]\ninputs = [\"data/*.txt\"]\n\
                 command = [\"cmake\", \"-E\", \"copy\", \"{{in}}\", \"{{out}}\"]\n\
                 outputs = [\"{{stem}}.h\"]\n"
            ),
        )
        .file("data/gen.txt", "#define GEN 1\n")
        .file("src/main.cpp", "int main() { return 0; }\n")
        .file(
            ".cuno/config.toml",
            "[toolchain.paths]\nclang-tidy = \"nope/clang-tidy.exe\"\n",
        );
    let run = project.cuno(&["lint"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let mut found = Vec::new();
    let mut dirs = vec![project.path().join("target")];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                dirs.push(path);
            } else if path.file_name().is_some_and(|n| n == "gen.h") {
                found.push(path);
            }
        }
    }
    assert_eq!(
        found.len(),
        1,
        "the rule's output: {found:?}\n{}",
        run.stderr
    );
}

/// lint's help lists the build commands' `--compiler`, `--target`,
/// `--target-dir` and `-j`, and not `--release` or `--profile`
/// (`dev-tools.md`, "Target files"); the tests below run each.
///
/// Mutation: drop any of the four from `Command::Lint`, or give it a
/// visible `--release`; this test fails.
#[test]
fn lint_help_lists_the_build_commands_options() {
    let run = Project::new().cuno(&["lint", "--help"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    for option in [
        "--compiler <NAME>",
        "--target <TRIPLE>",
        "--target-dir <PATH>",
        "-j, --jobs <N>",
    ] {
        assert!(run.stdout.contains(option), "{option}:\n{}", run.stdout);
    }
    for refused in ["--release", "--profile"] {
        assert!(!run.stdout.contains(refused), "{refused}:\n{}", run.stdout);
    }
}

/// `--target-dir` reaches the commands lint writes to compile_commands.json,
/// as it does a build's, instead of the default `target/`; `-j` is taken and
/// changes nothing in what is reported.
///
/// Mutation: leave `target_dir` out of the settings lint resolves; this
/// test fails. How many clang-tidy processes `-j` runs at once cannot be
/// seen from outside, so leaving `jobs` out fails nothing here.
#[test]
fn lint_writes_compile_commands_for_the_target_dir_it_is_given() {
    let Some(name) = compilers().into_iter().next() else {
        return;
    };
    let project = package("exclude = [\"src/third_party/**\"]\n");
    let run = project.cuno(&["lint", "--compiler", name, "--target-dir", "out", "-j", "1"]);
    assert_eq!(run.code, Some(0), "{name}: {}", run.stderr);
    let compdb = std::fs::read_to_string(project.path().join("compile_commands.json")).unwrap();
    // A Windows path has its separators escaped in the JSON.
    let json = |path: &str| native(path).replace('\\', r"\\");
    assert!(compdb.contains(&json("out/debug")), "{name}: {compdb}");
    assert!(!compdb.contains(&json("target/debug")), "{name}: {compdb}");
    let parallel = project.cuno(&["lint", "--compiler", name, "--target-dir", "out", "-j", "2"]);
    assert_eq!(
        (parallel.code, parallel.stderr.as_str()),
        (run.code, run.stderr.as_str()),
        "{name}"
    );
}

/// The `--target-dir` lint is given is left out of what it analyses, as a
/// build leaves it out of what it compiles: an output directory inside
/// `src/` holding a C++ file with a finding is not analysed.
///
/// Mutation: leave `target_dir` out of the settings lint resolves; this
/// test fails. lint analyses only the sources compile_commands.json has
/// commands for, so its own walk leaving out the default directory instead
/// changes nothing observable, and fails nothing here.
#[test]
fn lint_does_not_analyse_the_target_dir_it_is_given() {
    let Some(name) = compilers().into_iter().next() else {
        return;
    };
    let project = package("exclude = [\"src/third_party/**\"]\n").file(
        "src/out/stray.cpp",
        "void stray() { int* p = 0; (void)p; }\n",
    );
    let run = project.cuno(&["lint", "--compiler", name, "--target-dir", "src/out"]);
    assert_eq!(run.code, Some(0), "{name}: {}", run.stderr);
    assert!(!run.stderr.contains("stray.cpp"), "{name}: {}", run.stderr);
    assert!(
        run.stderr
            .ends_with("      Linted 1 file: 2 warnings, 0 errors\n"),
        "{name}: {}",
        run.stderr
    );
}

/// `--target` is reserved for lint as for the build commands: exit 3 with
/// the same message, before anything is written.
///
/// Mutation: accept `--target` and ignore it, or refuse it as an unknown
/// option (exit 2); this test fails.
#[test]
fn lint_refuses_target_as_the_build_commands_do() {
    let project = package("");
    project
        .cuno(&["lint", "--target", "x86_64-pc-windows-msvc"])
        .assert(3, "", "error: --target is not supported yet\n");
    assert!(!project.path().join("compile_commands.json").exists());
}

/// A temporary directory that does not exist stops lint, at its first
/// check (the compiler's or clang-tidy's), with the shared help, in a
/// directory named for lint, and never says it was to compile: lint runs
/// no compiler (`architecture.md`, "What goes in `cuno-core`"). Lint's own
/// directory for analysing comes after those checks, so a missing
/// temporary directory never reaches it.
///
/// Mutations:
/// - name lint's directories `cuno-build-`
/// - run the build's check before compiling for lint
/// - drop the help
/// - give Linux the Windows help (`TMP` and `TEMP`)
///
/// Each of these makes this test fail.
#[test]
fn a_missing_temporary_directory_stops_lint_with_the_shared_help() {
    for compiler in compilers() {
        let project = package("");
        let temp = project.home().join("missing").join("temp");
        let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_cuno"));
        cmd.args(["lint", "--compiler", compiler])
            .env("TEMP", &temp)
            .env("TMP", &temp)
            .env("TMPDIR", &temp);
        let run = project.run_command(cmd);
        assert_eq!(run.code, Some(3), "{compiler}: {}", run.stderr);
        assert!(
            run.stderr.contains(&format!(
                "error: cannot create {}{}cuno-lint-",
                temp.display(),
                std::path::MAIN_SEPARATOR
            )),
            "{compiler}: {}",
            run.stderr
        );
        assert!(
            !run.stderr.contains(" to compile: "),
            "{compiler}: {}",
            run.stderr
        );
        let help = if cfg!(windows) {
            "help: set TMP and TEMP to a directory that exists and can be written\n"
        } else {
            "help: set TMPDIR to a directory that exists and can be written\n"
        };
        assert!(run.stderr.ends_with(help), "{compiler}: {}", run.stderr);
    }
}

/// Files are analysed and shown in path order, entry file or not, and a
/// file two `[[bin]]` name is analysed and counted once (`commands.md`,
/// "`cuno lint`").
///
/// Mutation: analyse in the plan's order (the body first), or count a file
/// once per `[[bin]]` that names it; this test fails.
#[test]
fn files_are_analysed_once_each_in_path_order() {
    let Some(compiler) = compilers().into_iter().next() else {
        return;
    };
    let project = Project::new()
        .file(
            "Cuno.toml",
            &format!(
                "{MANIFEST}[[bin]]
name = \"a\"
path = \"src/main.cpp\"
                 [[bin]]
name = \"b\"
path = \"src/main.cpp\"
"
            ),
        )
        .file("src/main.cpp", ZERO)
        // The body: the plan compiles it before the entry file, so only a
        // name after `main.cpp` tells path order from the plan's.
        .file("src/z.cpp", "void z() { int* q = 0; (void)q; }\n")
        .file("tests/t.cpp", "void t() { int* r = 0; (void)r; }\n");
    let run = project.cuno(&["lint", "--compiler", compiler]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let files = ["src/main.cpp:", "src/z.cpp:", "tests/t.cpp:"].map(native);
    let order: Vec<&str> = files
        .iter()
        .map(String::as_str)
        .filter(|file| run.stderr.contains(file))
        .collect();
    assert_eq!(order.len(), 3, "{}", run.stderr);
    let at = |file: &str| run.stderr.find(file).unwrap();
    assert!(
        at(order[0]) < at(order[1]) && at(order[1]) < at(order[2]),
        "{}",
        run.stderr
    );
    assert!(run.stderr.contains("Linted 3 files: "), "{}", run.stderr);
}

/// A source that is a link to another of the package's files is analysed,
/// and under `--fix` left as it is and warned about, while the file it
/// names is fixed: whether a source is a link is asked of its own path, not
/// of where it leads, which the two share (`commands.md`, "`cuno lint`").
/// Skipped where this account may not make file links.
///
/// Mutation: decide "is a link" by where a path leads, leave links out of
/// what is analysed, or fix through links; this test fails.
#[test]
fn a_link_is_analysed_and_left_by_fix_and_its_target_is_fixed() {
    let Some(compiler) = compilers().into_iter().next() else {
        return;
    };
    let project = Project::new()
        .file("Cuno.toml", MANIFEST)
        .file(
            "src/main.cpp",
            "int main() { return 0; }
",
        )
        .file(
            "tests/a.cpp",
            "void a() { int* p = 0; (void)p; }
",
        );
    let real = project.path().join("tests/a.cpp");
    if !make_file_link(&project.path().join("tests/b.cpp"), &real) {
        eprintln!("skipped: this account cannot make file links");
        return;
    }
    let run = project.cuno(&["lint", "--compiler", compiler]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(
        run.stderr.contains("Linted 3 files: 2 warnings"),
        "{}",
        run.stderr
    );

    let run = project.cuno(&["lint", "--fix", "--compiler", compiler]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(
        run.stderr
            .contains("warning: `tests/b.cpp` is a link; cuno lint --fix leaves it"),
        "{}",
        run.stderr
    );
    assert!(
        !run.stderr.contains("`tests/a.cpp` is a link"),
        "{}",
        run.stderr
    );
    assert!(
        std::fs::read_to_string(&real).unwrap().contains("nullptr"),
        "the file the link names was not fixed"
    );
}

/// Makes `link` a symbolic link to the file `to`; `false` where this
/// account may not make one (Windows without the right to).
#[cfg(windows)]
fn make_file_link(link: &std::path::Path, to: &std::path::Path) -> bool {
    std::os::windows::fs::symlink_file(to, link).is_ok()
}

/// Makes `link` a symbolic link to the file `to`; any account may, so it
/// always does (and panics if it cannot).
#[cfg(unix)]
fn make_file_link(link: &std::path::Path, to: &std::path::Path) -> bool {
    std::os::unix::fs::symlink(to, link).unwrap();
    true
}

/// A `precompiled-header` that is not a file is refused by `cuno lint` as
/// by a build: the build's error, exit 3, and no compile_commands.json
/// written (`docs/en/specs/build.md`, "Build settings").
///
/// Mutation: read the header for compile_commands.json without the check
/// the build makes; this test fails.
#[test]
fn lint_refuses_a_precompiled_header_that_is_not_a_file() {
    for name in compilers() {
        let project = Project::new()
            .file(
                "Cuno.toml",
                &format!("{MANIFEST}[build]\nprecompiled-header = \"src/pch.h\"\n"),
            )
            .file("src/main.cpp", ZERO);
        let run = project.cuno(&["lint", "--compiler", name]);
        assert_eq!(run.code, Some(3), "{name}: {}", run.stderr);
        assert!(
            run.stderr.starts_with("error: the precompiled header ")
                && run.stderr.contains("is not a file\n"),
            "{name}: {}",
            run.stderr
        );
        assert!(
            !project.path().join("compile_commands.json").exists(),
            "{name}"
        );
    }
}

/// An executable `cuno build` refuses for its name is refused by `cuno
/// lint` with the build's error and exit 3: compile_commands.json describes
/// only what the build accepts (`docs/en/specs/project-layout.md`, "Entry
/// files and package body").
///
/// Mutation: classify compile_commands.json's sources without
/// `cuno_build::sources::accepted`; this test fails.
#[test]
fn lint_refuses_an_executable_named_as_cuno_s_directories() {
    for name in compilers() {
        let project = Project::new()
            .file(
                "Cuno.toml",
                "[package]\nname = \"lib\"\nversion = \"0.1.0\"\n",
            )
            .file("src/main.cpp", ZERO);
        let run = project.cuno(&["lint", "--compiler", name]);
        assert_eq!(run.code, Some(3), "{name}: {}", run.stderr);
        assert!(
            run.stderr
                .starts_with("error: an executable cannot be named `lib`"),
            "{name}: {}",
            run.stderr
        );
    }
}

/// `cuno lint` refuses a module interface a rule makes, as the build does,
/// before anything is analysed: both plan the package through one checked
/// step (`docs/en/specs/project-layout.md`, "Target files"; #1082).
///
/// Mutation: refuse a rule's module interface in the build's planning
/// alone, not in the step compile_commands.json shares; this test fails.
#[test]
fn lint_refuses_a_module_interface_a_rule_makes() {
    for name in compilers() {
        let run = Project::new()
            .file(
                "Cuno.toml",
                "[package]\nname = \"rg\"\nversion = \"0.1.0\"\n\n\
                 [[build.rule]]\ninputs = [\"mods/*.txt\"]\n\
                 command = [\"cmake\", \"-E\", \"copy\", \"{in}\", \"{out}\"]\n\
                 outputs = [\"{stem}.ixx\"]\n",
            )
            .file("mods/greet.txt", "export module greet;\n")
            .file("src/main.cpp", "int main() { return 0; }\n")
            .cuno(&["lint", "--compiler", name]);
        assert_eq!(run.code, Some(3), "{name}: {}", run.stderr);
        assert!(
            run.stderr
                .contains("greet.ixx` in `rg` is a C++20 module interface"),
            "{name}: {}",
            run.stderr
        );
    }
}
