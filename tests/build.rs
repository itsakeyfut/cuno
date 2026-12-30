//! `cuno build` run as a process on the real compilers: what it builds, what
//! it prints and how it exits (`docs/en/specs/commands.md`, "`cuno build` /
//! `cuno check`").

// The helpers and imports of the Windows tests go unused elsewhere; on
// Windows, where every test here compiles, clippy still finds dead code.
#![cfg_attr(not(windows), allow(dead_code, unused_imports))]

mod support;

#[cfg(target_os = "linux")]
use support::here;

use support::compilers::{Compiler, Language, require};
use support::{Project, Run};

const MANIFEST: &str = "[package]\nname = \"app\"\nversion = \"0.1.0\"\n";

/// A package with a body source, a header, the default executable and one
/// in `src/bin/`, each printing what the body computes.
fn package(extra: &str) -> Project {
    Project::new()
        .file("Cuno.toml", &format!("{MANIFEST}{extra}"))
        // C linkage, so the C executable links with the C++ body.
        .file(
            "src/util.h",
            "#pragma once\n#ifdef __cplusplus\nextern \"C\"\n#endif\nint add(int, int);\n",
        )
        .file(
            "src/util.cpp",
            "#include \"util.h\"\nint add(int a, int b) { return a + b; }\n",
        )
        .file(
            "src/main.cpp",
            "#include <cstdio>\n#include \"util.h\"\nint main() { std::printf(\"app %d\\n\", add(2, 3)); }\n",
        )
        .file(
            "src/bin/tool.c",
            "#include <stdio.h>\n#include \"../util.h\"\nint main(void) { printf(\"tool %d\\n\", add(4, 5)); return 0; }\n",
        )
}

const COMPILERS: [(&str, Compiler); 3] = [
    ("msvc", Compiler::Msvc),
    ("clang", Compiler::Clang),
    ("clang-cl", Compiler::ClangCl),
];

fn here(compiler: Compiler) -> bool {
    require(compiler, Language::C, "x.c", "x.exe").is_some()
}

/// `stderr` is exactly a `Compiling` line for `compiler` and a `Finished`
/// line for `profile` described as `optimization`.
fn assert_built(run: &Run, compiler: &str, profile: &str, optimization: &str) {
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let lines: Vec<&str> = run.stderr.lines().collect();
    assert_eq!(lines.len(), 2, "{}", run.stderr);
    assert!(
        lines[0].starts_with(&format!("   Compiling app v0.1.0 ({compiler} "))
            && lines[0].ends_with(')'),
        "{}",
        run.stderr
    );
    let finished = format!("    Finished `{profile}` profile [{optimization}] in ");
    assert!(
        lines[1].starts_with(&finished) && lines[1].ends_with('s'),
        "{}",
        run.stderr
    );
}

/// On every compiler, a package with a body, a header and two executables,
/// one of them C in a C++ package, builds; each executable links the body
/// and runs; and the output is the two lines and nothing else, cl's
/// file-name echo included.
///
/// Mutations:
/// - link a bin without the body
/// - compile the C source as C++
/// - show cl's file-name line
/// - print any line the spec does not
///
/// Each of these makes this test fail.
#[test]
#[cfg(windows)]
fn each_compiler_builds_and_links_every_executable() {
    for (name, compiler) in COMPILERS {
        if !here(compiler) {
            continue;
        }
        let project = package("");
        let run = project.cuno(&["build", "--compiler", name]);
        assert_built(&run, name, "dev", "unoptimized + debuginfo");
        let debug = project.path().join("target/debug");
        for (exe, printed) in [("app.exe", "app 5\n"), ("tool.exe", "tool 9\n")] {
            let run = project.run(debug.join(exe), &[]);
            // The C runtime writes `\n` as `\r\n`.
            assert_eq!(
                (run.code, run.stdout.replace("\r\n", "\n")),
                (Some(0), printed.to_owned()),
                "{name} {exe}"
            );
        }
    }
}

/// `--release` builds into `target/release` and says so; `-q` prints
/// nothing on success.
///
/// Mutation: build release into `debug`, describe it as unoptimized, or
/// print status lines under `-q`; this test fails.
#[test]
#[cfg(windows)]
fn release_and_quiet() {
    if !here(Compiler::Msvc) {
        return;
    }
    let project = package("");
    let run = project.cuno(&["build", "--release", "--compiler", "msvc"]);
    assert_built(&run, "msvc", "release", "optimized");
    assert!(project.path().join("target/release/app.exe").is_file());
    project
        .cuno(&["-q", "build", "--compiler", "msvc"])
        .assert(0, "", "");
}

/// A build on Windows remembers cl.exe's output in its output directory,
/// and the next build answers from it without writing it again; a build
/// that fails to compile still keeps it. `cuno metadata`, which does not
/// build, leaves none, and neither does a build into an output directory
/// it did not make, which it does not claim (`toolchain.md`, "Visual
/// Studio / Build Tools").
///
/// Mutations:
/// - never save what the build remembered
/// - never load it, or save it under a version the next build does not read
/// - save it whether or not the build learned anything
/// - save it only when the build succeeded
/// - save it into an output directory the build has not claimed
///
/// Each makes this test fail.
#[test]
#[cfg(windows)]
fn a_build_remembers_cl_in_its_output_directory() {
    if !here(Compiler::Msvc) {
        return;
    }
    let project = package("");
    let remembered = project.path().join("target").join(".cuno-msvc");
    let run = project.cuno(&["metadata"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(!remembered.exists());
    let run = project.cuno(&["build", "--compiler", "msvc"]);
    assert_built(&run, "msvc", "dev", "unoptimized + debuginfo");
    // Dated back, so a build that writes the file again moves its time.
    let back = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
    std::fs::File::options()
        .write(true)
        .open(&remembered)
        .unwrap()
        .set_modified(back)
        .unwrap();
    std::fs::remove_dir_all(project.path().join("target").join("debug")).unwrap();
    let run = project.cuno(&["build", "--compiler", "msvc"]);
    assert_built(&run, "msvc", "dev", "unoptimized + debuginfo");
    let modified = std::fs::metadata(&remembered).unwrap().modified().unwrap();
    assert_eq!(modified, back, "the second build wrote the memory again");

    let broken = Project::new()
        .file("Cuno.toml", MANIFEST)
        .file("src/main.cpp", "int main( {\n");
    let run = broken.cuno(&["build", "--compiler", "msvc"]);
    assert_eq!(run.code, Some(1), "{}", run.stderr);
    assert!(broken.path().join("target").join(".cuno-msvc").is_file());

    let unclaimed = package("").file("target/keep.txt", "");
    let run = unclaimed.cuno(&["build", "--compiler", "msvc"]);
    assert_built(&run, "msvc", "dev", "unoptimized + debuginfo");
    assert!(!unclaimed.path().join("target").join(".cuno-msvc").exists());
}

/// The commands that follow `error: could not <what>` at the end of
/// `stderr`, one per ` --> ` line (`docs/en/specs/commands.md`, "`cuno build`
/// / `cuno check`"); empty when the error is not the last thing, or a line
/// after it is not a command.
fn failed_commands(stderr: &str, what: &str) -> Vec<String> {
    let Some((_, after)) = stderr.rsplit_once(&format!("error: could not {what}\n")) else {
        return Vec::new();
    };
    let commands: Option<Vec<String>> = (after.lines())
        .map(|l| {
            l.strip_prefix(" --> `")
                .and_then(|c| c.strip_suffix('`'))
                .map(str::to_owned)
        })
        .collect();
    commands.unwrap_or_default()
}

/// A compile error shows the compiler's message, then `could not compile`
/// and the command that failed, and exits 1; a missing definition fails
/// the link, `could not link`, followed by the link's command, its
/// response file named and left on disk.
///
/// Mutation: hide the compiler's output, report a link failure as a
/// compile failure, exit with another code, or name no command after the
/// error; this test fails.
#[test]
#[cfg(windows)]
fn failures_show_the_compiler_and_exit_1() {
    for (name, compiler) in COMPILERS {
        if !here(compiler) {
            continue;
        }
        let run = Project::new()
            .file("Cuno.toml", MANIFEST)
            .file("src/main.cpp", "int main() { return undeclared; }\n")
            .cuno(&["build", "--compiler", name]);
        assert_eq!(run.code, Some(1), "{name}: {}", run.stderr);
        assert!(run.stderr.contains("undeclared"), "{name}: {}", run.stderr);
        let commands = failed_commands(&run.stderr, "compile `app`");
        assert!(
            commands.len() == 1 && commands[0].contains("main.cpp"),
            "{name}: {}",
            run.stderr
        );

        let unlinked = Project::new().file("Cuno.toml", MANIFEST).file(
            "src/main.cpp",
            "int missing();\nint main() { return missing(); }\n",
        );
        let run = unlinked.cuno(&["build", "--compiler", name]);
        assert_eq!(run.code, Some(1), "{name}: {}", run.stderr);
        // A link takes its arguments from a response file on Windows,
        // which is named rather than expanded and left to be read whole
        // (`build.md`, "Response files").
        let commands = failed_commands(&run.stderr, "link `app`");
        let file = (commands.first())
            .and_then(|c| c.rsplit_once(" @"))
            .map(|(_, file)| unlinked.path().join(file.trim_end_matches('`')));
        assert!(
            commands.len() == 1 && file.as_ref().is_some_and(|f| f.is_file()),
            "{name}: {}",
            run.stderr
        );

        // Two sources that fail together: each one's command, once.
        let run = Project::new()
            .file("Cuno.toml", MANIFEST)
            .file("src/main.cpp", "int main() { return 0; }\n")
            .file("src/a.cpp", "int a() { return undeclared_a; }\n")
            .file("src/b.cpp", "int b() { return undeclared_b; }\n")
            .cuno(&["build", "-j", "3", "--compiler", name]);
        assert_eq!(run.code, Some(1), "{name}: {}", run.stderr);
        let commands = failed_commands(&run.stderr, "compile `app`");
        for source in ["a.cpp", "b.cpp"] {
            assert_eq!(
                (commands.iter()).filter(|c| c.contains(source)).count(),
                1,
                "{name} {source}: {}",
                run.stderr
            );
        }
    }
}

/// What cannot be built is refused before anything runs, exit 3.
///
/// Mutation: accept another profile or `--target`, or build outside a
/// project; this test fails.
#[test]
#[cfg(windows)]
fn what_cannot_be_built_exits_3() {
    let project = package("");
    project.cuno(&["build", "--profile", "bench"]).assert(
        3,
        "",
        "error: no profile named `bench`\nhelp: use dev or release\n",
    );
    project
        .cuno(&["build", "--target", "aarch64-pc-windows-msvc"])
        .assert(3, "", "error: --target is not supported yet\n");
    let outside = Project::new();
    outside.cuno(&["build"]).assert(
        3,
        "",
        &format!(
            "error: could not find Cuno.toml in {} or any parent directory\n\
             help: run it in a directory that holds a Cuno.toml, or below one\n",
            outside.path().display()
        ),
    );
}

/// The `Dirty` lines a run printed: each step that ran, by its output's
/// file name, with its reason.
fn dirty(run: &Run) -> Vec<(String, String)> {
    (run.stderr.lines())
        .filter_map(|l| l.trim_start().strip_prefix("Dirty "))
        .filter_map(|l| l.split_once(": "))
        .map(|(output, why)| {
            let name = output.rsplit(['/', '\\']).next().unwrap_or(output);
            (name.to_owned(), why.replace('\\', "/"))
        })
        .collect()
}

/// With `-v`, each step that runs says why before its command: no record
/// on a first build, nothing on a build with nothing to do, the header
/// that changed, and a command that changed with a define; without `-v`
/// it says nothing (`build.md`, "Deciding what changed").
///
/// Mutation: show the line without `-v`, for a step that is up to date, or
/// with another reason; this test fails.
#[test]
#[cfg(windows)]
fn verbose_says_why_each_step_runs() {
    let Some((name, _)) = COMPILERS.into_iter().find(|(_, c)| here(*c)) else {
        return;
    };
    let project = package("");
    let build = |verbose: bool| {
        let mut args = vec!["build", "--compiler", name];
        if verbose {
            args.insert(0, "-v");
        }
        let run = project.cuno(&args);
        assert_eq!(run.code, Some(0), "{}", run.stderr);
        run
    };
    let first = dirty(&build(true));
    assert!(
        !first.is_empty()
            && first
                .iter()
                .all(|(_, why)| why == "no record of an earlier build"),
        "{first:?}"
    );
    assert!(dirty(&build(true)).is_empty());

    std::fs::write(
        project.path().join("src/util.h"),
        "#pragma once\n#ifdef __cplusplus\nextern \"C\"\n#endif\nint add(int, int); // edited\n",
    )
    .unwrap();
    assert!(dirty(&build(false)).is_empty(), "shown without -v");
    std::fs::write(
        project.path().join("src/util.h"),
        "#pragma once\n#ifdef __cplusplus\nextern \"C\"\n#endif\nint add(int, int); // again\n",
    )
    .unwrap();
    let header = dirty(&build(true));
    assert!(
        header
            .iter()
            .any(|(out, why)| out.starts_with("util.cpp.") && why == "`src/util.h` changed"),
        "{header:?}"
    );

    let manifest = project.path().join("Cuno.toml");
    let text = std::fs::read_to_string(&manifest).unwrap();
    std::fs::write(
        &manifest,
        format!("{text}\n[build]\ndefines = [\"EXTRA\"]\n"),
    )
    .unwrap();
    let define = dirty(&build(true));
    assert!(
        define.iter().any(|(out, why)| out.starts_with("main.cpp.")
            && why == "the command changed (the compiler, its arguments or its environment)"),
        "{define:?}"
    );
}

/// A header read through a junction is named by the junction when it
/// changes, not by the directory the junction now points to, which did not
/// change (`build.md`, "Deciding what changed").
///
/// Mutation: show the path the file system resolves; this test fails.
#[test]
#[cfg(windows)]
fn a_reason_names_the_path_as_the_step_read_it() {
    let Some((name, _)) = COMPILERS.into_iter().find(|(_, c)| here(*c)) else {
        return;
    };
    let project = Project::new()
        .file(
            "Cuno.toml",
            &format!("{MANIFEST}\n[build]\ninclude-dirs = [\"inc\"]\n"),
        )
        .file("v1/x.h", "#define X 1\n")
        .file("v2/x.h", "#define X 2\n")
        .file("src/main.cpp", "#include <x.h>\nint main() { return X; }\n");
    let junction = |to: &str| {
        let made = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J", "inc", to])
            .current_dir(project.path())
            .output()
            .unwrap();
        assert!(made.status.success(), "{made:?}");
    };
    junction("v1");
    let first = project.cuno(&["-v", "build", "--compiler", name]);
    assert_eq!(first.code, Some(0), "{}", first.stderr);
    std::fs::remove_dir(project.path().join("inc")).unwrap();
    junction("v2");
    let second = project.cuno(&["-v", "build", "--compiler", name]);
    assert_eq!(second.code, Some(0), "{}", second.stderr);
    let reasons = dirty(&second);
    assert!(
        reasons.iter().any(|(_, why)| why == "`inc/x.h` changed"),
        "{reasons:?}"
    );
}

/// A junction made in an earlier include directory to a later one is a
/// new place the compiler now reads first, though it leads to a file that
/// was already there: the compile runs again and the program has the new
/// header's value (`build.md`, "Deciding what changed"; #1085).
///
/// Mutation: compare a record's present places by the file they lead to;
/// this test fails, the build reporting the old value as up to date.
#[test]
#[cfg(windows)]
fn a_junction_made_ahead_on_the_include_path_rebuilds() {
    let Some((name, _)) = COMPILERS.into_iter().find(|(_, c)| here(*c)) else {
        return;
    };
    let project = Project::new()
        .file(
            "Cuno.toml",
            &format!("{MANIFEST}\n[build]\ninclude-dirs = [\"early\", \"mid\", \"late\"]\n"),
        )
        .file("mid/x.h", "#define V 1\n")
        .file("late/x.h", "#define V 2\n")
        .file(
            "src/main.cpp",
            "#include <cstdio>\n#include <x.h>\nint main() { std::printf(\"V=%d\\n\", V); }\n",
        );
    std::fs::create_dir_all(project.path().join("early")).unwrap();
    let run = project.cuno(&["run", "--compiler", name]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(run.stdout.trim(), "V=1", "{}", run.stderr);
    std::fs::remove_dir(project.path().join("early")).unwrap();
    let made = std::process::Command::new("cmd")
        .args(["/c", "mklink", "/J", "early", "late"])
        .current_dir(project.path())
        .output()
        .unwrap();
    assert!(made.status.success(), "{made:?}");
    let run = project.cuno(&["-v", "run", "--compiler", name]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(run.stdout.trim(), "V=2", "{}", run.stderr);
    assert!(
        dirty(&run).iter().any(
            |(_, why)| why == "`early/x.h` appeared where a file the step read is searched for"
        ),
        "{}",
        run.stderr
    );
}

/// With `-v`, each step's command is shown before it runs.
///
/// Mutation: show nothing, or only the links; this test fails.
#[test]
#[cfg(windows)]
fn verbose_shows_each_command() {
    if !here(Compiler::Clang) {
        return;
    }
    let run = package("").cuno(&["-v", "build", "--compiler", "clang"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let running = run
        .stderr
        .lines()
        .filter(|l| l.starts_with("     Running `"))
        .count();
    // Three compiles and two links.
    assert_eq!(running, 5, "{}", run.stderr);
}

/// A setting in `Cuno.toml` reaches `cuno doctor`'s standard library check
/// and the build's compiles alike, since both take their flags from one
/// place: a define written in `[build]` trips a `src/yvals_core.h` in both.
///
/// Mutation: build doctor's check or the build's compiles from other
/// settings; this test fails.
#[test]
#[cfg(windows)]
fn a_setting_reaches_doctor_and_the_build_alike() {
    if !here(Compiler::ClangCl) {
        return;
    }
    let project = package("[build]\ndefines = [\"FROM_SETTINGS\"]\n").file(
        "src/yvals_core.h",
        "#ifdef FROM_SETTINGS\n#error FROM_SETTINGS reached the compile\n#endif\n#include_next <yvals_core.h>\n",
    );
    let doctor = project.cuno(&["doctor", "--compiler", "clang-cl"]);
    assert!(
        doctor.stderr.contains("FROM_SETTINGS reached the compile"),
        "{}",
        doctor.stderr
    );
    let build = project.cuno(&["build", "--compiler", "clang-cl"]);
    assert_eq!(build.code, Some(3), "{}", build.stderr);
    assert!(
        build.stderr.contains("FROM_SETTINGS reached the compile"),
        "{}",
        build.stderr
    );
}

/// A program that prints which of `NDEBUG`, `SNEAKED` and `CFG` it was
/// built with.
const REPORTS_DEFINES: &str = r#"#include <cstdio>
int main() {
#ifdef NDEBUG
    std::puts("NDEBUG");
#endif
#ifdef SNEAKED
    std::puts("SNEAKED");
#endif
#ifdef CFG
    std::puts("CFG");
#endif
    std::puts("ran");
}
"#;

/// The C runtime writes `\n` as `\r\n`.
fn printed(run: &Run) -> String {
    run.stdout.replace("\r\n", "\n")
}

/// `CL`, `_CL_`, `LINK` and the like would add flags no command line
/// shows; the build leaves them out and warns about each, so a dev build
/// stays without `NDEBUG` and a define from the environment does not
/// arrive.
///
/// Mutation: pass them through, or leave them out without a warning; this
/// test fails.
#[test]
#[cfg(windows)]
fn compiler_option_variables_are_left_out_with_a_warning() {
    for (name, compiler) in [("msvc", Compiler::Msvc), ("clang-cl", Compiler::ClangCl)] {
        if !here(compiler) {
            continue;
        }
        let project = Project::new()
            .file("Cuno.toml", MANIFEST)
            .file("src/main.cpp", REPORTS_DEFINES);
        let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_cuno"));
        cmd.args(["build", "--compiler", name])
            .env("CL", "/DSNEAKED")
            .env("_CL_", "/DNDEBUG");
        let run = project.run_command(cmd);
        assert_eq!(run.code, Some(0), "{name}: {}", run.stderr);
        assert!(
            run.stderr.contains(
                "warning: CL is set in the environment and is not used\nhelp: write the flags in Cuno.toml\n\
                 warning: _CL_ is set in the environment and is not used\nhelp: write the flags in Cuno.toml\n"
            ),
            "{name}: {}",
            run.stderr
        );
        let ran = project.run(project.path().join("target/debug/app.exe"), &[]);
        assert_eq!(printed(&ran), "ran\n", "{name}");
    }
}

/// `CCC_OVERRIDE_OPTIONS` edits clang's and clang-cl's own command line
/// (`#^` puts an argument first, `+` adds one last); the build leaves it
/// out and warns, so a dev build stays without `NDEBUG`, and detection
/// leaves it out too, so a MinGW target added to `--version` does not make
/// clang look unusable. `GCC_COMPARE_DEBUG` is left out of GCC's the same
/// way.
///
/// Mutation: drop either from `Child::Compiler`'s list, or detect LLVM in
/// the environment as given; this test fails.
#[test]
#[cfg(windows)]
fn clang_s_override_options_are_left_out_with_a_warning() {
    for (name, compiler) in [("clang", Compiler::Clang), ("clang-cl", Compiler::ClangCl)] {
        if !here(compiler) {
            continue;
        }
        let project = Project::new()
            .file("Cuno.toml", MANIFEST)
            .file("src/main.cpp", REPORTS_DEFINES);
        let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_cuno"));
        cmd.args(["build", "--compiler", name]).env(
            "CCC_OVERRIDE_OPTIONS",
            "#^-DNDEBUG +--target=x86_64-w64-mingw32",
        );
        let run = project.run_command(cmd);
        assert_eq!(run.code, Some(0), "{name}: {}", run.stderr);
        assert!(
            run.stderr.contains(
                "warning: CCC_OVERRIDE_OPTIONS is set in the environment and is not used\nhelp: write the flags in Cuno.toml\n"
            ),
            "{name}: {}",
            run.stderr
        );
        let ran = project.run(project.path().join("target/debug/app.exe"), &[]);
        assert_eq!(printed(&ran), "ran\n", "{name}");
    }
    if here(Compiler::Gcc) {
        let project = Project::new()
            .file("Cuno.toml", MANIFEST)
            .file("src/main.cpp", REPORTS_DEFINES);
        let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_cuno"));
        cmd.args(["build", "--compiler", "gcc"])
            .env("GCC_COMPARE_DEBUG", "1");
        let run = project.run_command(cmd);
        assert_eq!(run.code, Some(0), "gcc: {}", run.stderr);
        assert!(
            run.stderr
                .contains("warning: GCC_COMPARE_DEBUG is set in the environment and is not used\n"),
            "gcc: {}",
            run.stderr
        );
    }
}

/// The build runs the same wherever in the project it is started: a
/// relative path in `[build.<compiler>] flags` means the same to the
/// standard library check and to the compiles.
///
/// Mutation: run the check, or the compiles, in the directory cuno was
/// started in; this test fails.
#[test]
#[cfg(windows)]
fn a_build_started_below_the_root_runs_in_the_root() {
    for (name, compiler, flags) in [
        ("clang", Compiler::Clang, r#"["-include", "src/cfg.h"]"#),
        ("clang-cl", Compiler::ClangCl, r#"["/FIsrc/cfg.h"]"#),
    ] {
        if !here(compiler) {
            continue;
        }
        let project = Project::new()
            .file(
                "Cuno.toml",
                &format!("{MANIFEST}[build.{name}]\nflags = {flags}\n"),
            )
            .file("src/cfg.h", "#define CFG 1\n")
            .file("src/main.cpp", REPORTS_DEFINES);
        let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_cuno"));
        cmd.args(["build", "--compiler", name])
            .current_dir(project.path().join("src"));
        let run = project.run_command(cmd);
        assert_eq!(run.code, Some(0), "{name}: {}", run.stderr);
        let ran = project.run(project.path().join("target/debug/app.exe"), &[]);
        assert_eq!(printed(&ran), "CFG\nran\n", "{name}");
    }
}

/// `--target-dir` puts the build where it says, and `[term] verbose`
/// shows the commands as `-v` does.
///
/// Mutation: ignore `--target-dir`, or `[term] verbose`; this test fails.
#[test]
#[cfg(windows)]
fn target_dir_and_configured_verbosity_apply() {
    if !here(Compiler::Msvc) {
        return;
    }
    let project = package("").file(".cuno/config.toml", "[term]\nverbose = true\n");
    let run = project.cuno(&["build", "--compiler", "msvc", "--target-dir", "out"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(project.path().join("out/debug/app.exe").is_file());
    assert!(!project.path().join("target").exists());
    assert!(run.stderr.contains("     Running `"), "{}", run.stderr);
}

/// `-v` shows the command each step runs: the compiler, the source's
/// language switch and the source.
///
/// Mutation: show another command, or none; this test fails.
#[test]
#[cfg(windows)]
fn verbose_shows_the_command_run() {
    if !here(Compiler::Clang) {
        return;
    }
    let project = package("");
    let run = project.cuno(&["-v", "build", "--compiler", "clang"]);
    let source = project.path().join("src").join("util.cpp");
    let line = run
        .stderr
        .lines()
        .find(|l| l.contains(&source.display().to_string()))
        .unwrap_or_else(|| panic!("{}", run.stderr));
    assert!(line.starts_with("     Running `\""), "{line}");
    assert!(line.contains("clang.exe\" -c "), "{line}");
    assert!(line.contains(" -x c++ "), "{line}");
}

/// A C package builds and runs on every compiler, with no standard library
/// check (it uses no C++ standard library).
///
/// Mutation: link or check a C package as C++; this test fails.
#[test]
#[cfg(windows)]
fn a_c_package_builds_on_every_compiler() {
    for (name, compiler) in COMPILERS {
        if !here(compiler) {
            continue;
        }
        let project = Project::new()
            .file(
                "Cuno.toml",
                &format!("{MANIFEST}c-std = \"c17\"\n"),
            )
            .file("src/yvals_core.h", "#error the C++ check ran\n")
            .file(
                "src/main.c",
                "#include <stdio.h>\nint main(void) { printf(\"c %ld\\n\", __STDC_VERSION__); return 0; }\n",
            );
        let run = project.cuno(&["build", "--compiler", name]);
        assert_built(&run, name, "dev", "unoptimized + debuginfo");
        let ran = project.run(project.path().join("target/debug/app.exe"), &[]);
        assert_eq!(printed(&ran), "c 201710\n", "{name}");
    }
}

/// Each language's sources are compiled with its own key's standard: a
/// C++ package's `.c` with `c-std`, its `.cpp` with `cxx-std`, on every
/// compiler (`docs/en/specs/manifest.md`, "`[package]`").
///
/// Mutation: compile the other language at its default whatever its key
/// says, or give one language the other's key; this test fails.
#[test]
#[cfg(windows)]
fn each_language_is_compiled_with_its_own_standard() {
    // GCC too: each compiler spells the standards its own way.
    let every = COMPILERS.into_iter().chain([("gcc", Compiler::Gcc)]);
    for (name, compiler) in every {
        if !here(compiler) {
            continue;
        }
        let project = Project::new()
            .file(
                "Cuno.toml",
                &format!("{MANIFEST}cxx-std = \"c++17\"\nc-std = \"c11\"\n"),
            )
            .file(
                "src/main.cpp",
                "#include <cstdio>\nextern \"C\" long c_version(void);\n\
                 int main() { std::printf(\"c++ %ld c %ld\\n\", (long)__cplusplus, c_version()); }\n",
            )
            .file(
                "src/version.c",
                "long c_version(void) { return __STDC_VERSION__; }\n",
            );
        let run = project.cuno(&["-q", "run", "--compiler", name]);
        assert_eq!(run.code, Some(0), "{name}: {}", run.stderr);
        assert_eq!(printed(&run), "c++ 201703 c 201112\n", "{name}");
    }
}

/// `-q` keeps what a failure needs: the compiler's message and the error.
///
/// Mutation: hide the compiler's output under `-q`; this test fails.
#[test]
#[cfg(windows)]
fn quiet_still_shows_a_failure() {
    if !here(Compiler::Clang) {
        return;
    }
    let run = Project::new()
        .file("Cuno.toml", MANIFEST)
        .file("src/main.cpp", "int main() { return undeclared; }\n")
        .cuno(&["-q", "build", "--compiler", "clang"]);
    assert_eq!(run.code, Some(1), "{}", run.stderr);
    assert!(run.stderr.contains("undeclared"), "{}", run.stderr);
    assert!(
        !failed_commands(&run.stderr, "compile `app`").is_empty(),
        "{}",
        run.stderr
    );
}

/// Warnings from reading `Cuno.toml` and from classifying the sources are
/// shown, and the build goes on.
///
/// Mutation: drop either kind of warning; this test fails.
#[test]
#[cfg(windows)]
fn warnings_are_shown_and_the_build_goes_on() {
    if !here(Compiler::Msvc) {
        return;
    }
    let run = package("unknown = 1\n[[bin]]\nname = \"app\"\npath = \"src/main.cpp\"\n").cuno(&[
        "build",
        "--compiler",
        "msvc",
    ]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(
        run.stderr
            .contains("warning: unknown key `package.unknown` in Cuno.toml, ignored"),
        "{}",
        run.stderr
    );
    assert!(
        run.stderr.contains(
            "warning: src/bin/tool.c is not built: [[bin]] is written and does not list it"
        ),
        "{}",
        run.stderr
    );
}

/// `--profile release` is the release profile, as `--release` is.
///
/// Mutation: build `--profile release` as dev; this test fails.
#[test]
#[cfg(windows)]
fn profile_release_is_release() {
    if !here(Compiler::Msvc) {
        return;
    }
    let project = package("");
    let run = project.cuno(&["build", "--profile", "release", "--compiler", "msvc"]);
    assert_built(&run, "msvc", "release", "optimized");
}

/// A standard the cl lacks is refused before anything is built (on a cl
/// older than 19.52, as on CI; elsewhere it builds).
///
/// Mutation: build without checking the standard; this test fails on a cl
/// older than 19.52.
#[test]
#[cfg(windows)]
fn a_standard_the_compiler_lacks_is_refused_before_building() {
    if !here(Compiler::Msvc) {
        return;
    }
    let run = package("cxx-std = \"c++23\"\n").cuno(&["build", "--compiler", "msvc"]);
    if run.code == Some(3) {
        assert!(run.stderr.starts_with("error: "), "{}", run.stderr);
        assert!(!run.stderr.contains("Compiling"), "{}", run.stderr);
    } else {
        assert_built(&run, "msvc", "dev", "unoptimized + debuginfo");
    }
}

/// A source whose name is not ASCII builds with cl, and cl's echo of its
/// name, in the console's code page, is not shown.
///
/// Mutation: compare cl's first line as UTF-8; this test fails.
#[test]
#[cfg(windows)]
fn a_non_ascii_source_name_shows_no_echo() {
    if !here(Compiler::Msvc) {
        return;
    }
    let project = package("").file("src/日本語.cpp", "int japanese() { return 1; }\n");
    let run = project.cuno(&["build", "--compiler", "msvc"]);
    assert_built(&run, "msvc", "dev", "unoptimized + debuginfo");
}

/// An output directory that cannot be made is named, not blamed on the
/// compiler.
///
/// Mutation: report it as the compiler failing to run; this test fails.
#[test]
#[cfg(windows)]
fn an_output_directory_that_cannot_be_made_is_named() {
    if !here(Compiler::Msvc) {
        return;
    }
    let project = package("").file("target", "a file\n");
    let run = project.cuno(&["build", "--compiler", "msvc"]);
    assert_eq!(run.code, Some(1), "{}", run.stderr);
    assert!(run.stderr.contains("could not create "), "{}", run.stderr);
    assert!(!run.stderr.contains("could not run"), "{}", run.stderr);
}

/// A program that prints each argument in brackets and then its working
/// directory, and exits 7.
const REPORTS_ITS_RUN: &str = r#"#include <cstdio>
#include <filesystem>
int main(int argc, char** argv) {
    for (int i = 1; i < argc; i++) std::printf("[%s]\n", argv[i]);
    std::printf("%s\n", std::filesystem::current_path().string().c_str());
    return 7;
}
"#;

/// On every compiler, `cuno run` started below the root builds, says what
/// it runs, and runs the program in the project root with the arguments
/// after `--`; the program's exit code is cuno's.
///
/// Mutations:
/// - drop the arguments
/// - run in the target directory
/// - run where cuno was started
/// - return 0
///
/// Each of these makes this test fail.
#[test]
#[cfg(windows)]
fn run_passes_the_arguments_root_and_exit_code() {
    for (name, compiler) in COMPILERS {
        if !here(compiler) {
            continue;
        }
        let project = Project::new()
            .file("Cuno.toml", MANIFEST)
            .file("src/main.cpp", REPORTS_ITS_RUN);
        let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_cuno"));
        cmd.args(["run", "--compiler", name, "--", "a", "b c"])
            .current_dir(project.path().join("src"));
        let run = project.run_command(cmd);
        assert_eq!(run.code, Some(7), "{name}: {}", run.stderr);
        let root = std::fs::canonicalize(project.path()).unwrap();
        let shown = run.stdout.replace("\r\n", "\n");
        let (args, cwd) = shown
            .split_once("]\n[b c]\n")
            .unwrap_or_else(|| panic!("{shown}"));
        assert_eq!(args, "[a", "{name}");
        assert_eq!(
            std::fs::canonicalize(cwd.trim_end()).unwrap(),
            root,
            "{name}"
        );
        let exe = project.path().join("target").join("debug").join("app.exe");
        assert!(
            run.stderr
                .ends_with(&format!("     Running `{}`\n", exe.display())),
            "{name}: {}",
            run.stderr
        );
    }
}

/// Started in the root, the `Running` line names the executable relative
/// to it; `-q` suppresses cuno's own output.
///
/// Mutation: always show the full path, or show it under `-q`; this test
/// fails.
#[test]
#[cfg(windows)]
fn run_shows_the_executable_relative_and_nothing_when_quiet() {
    if !here(Compiler::Clang) {
        return;
    }
    let project = Project::new()
        .file("Cuno.toml", MANIFEST)
        .file("src/main.cpp", "int main() { return 0; }\n");
    let run = project.cuno(&["run", "--compiler", "clang"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(
        run.stderr
            .ends_with("     Running `target\\debug\\app.exe`\n"),
        "{}",
        run.stderr
    );
    project
        .cuno(&["-q", "run", "--compiler", "clang"])
        .assert(0, "", "");
}

/// A program that crashes is reported with its exit code's name, and its
/// code is still `cuno run`'s; one that exits with a code cuno does not
/// name, `3` here, is not reported.
///
/// Mutation: say it for every code that is not 0, or for none; or return
/// another code after a crash; this test fails.
#[test]
#[cfg(windows)]
fn run_names_a_crash_and_passes_its_code_on() {
    let Some((name, _)) = COMPILERS.into_iter().find(|&(_, c)| here(c)) else {
        return;
    };
    let project = Project::new().file("Cuno.toml", MANIFEST).file(
        "src/main.cpp",
        "int main(int argc, char**) {\n    \
         if (argc > 1) return 3;\n    \
         volatile int* p = nullptr;\n    \
         return *p;\n}\n",
    );
    project.cuno(&["-q", "run", "--compiler", name]).assert(
        0xC000_0005_u32 as i32,
        "",
        "error: `target\\debug\\app.exe` ended with exit code 0xC0000005, access violation\n",
    );
    project
        .cuno(&["-q", "run", "--compiler", name, "--", "x"])
        .assert(3, "", "");
}

/// With several executables, `cuno run` needs `--bin`, and refuses a name
/// that is not one, both with the candidates, exit 2, and before building
/// anything; `--bin` runs the one it names.
///
/// Mutation: run the first executable, exit with another code, or build
/// before choosing; this test fails.
#[test]
#[cfg(windows)]
fn run_chooses_with_bin() {
    let Some((name, _)) = COMPILERS.into_iter().find(|&(_, c)| here(c)) else {
        return;
    };
    let project = package("");
    project.cuno(&["run", "--compiler", name]).assert(
        2,
        "",
        "error: several executables can be run; choose one with --bin\n\
         help: available: app, tool\n",
    );
    project
        .cuno(&["run", "--compiler", name, "--bin", "nope"])
        .assert(
            2,
            "",
            "error: no executable named `nope`\nhelp: available: app, tool\n",
        );
    assert!(!project.path().join("target").exists());
    let run = project.cuno(&["run", "--compiler", name, "--bin", "tool"]);
    assert_eq!(
        (run.code, run.stdout.replace("\r\n", "\n")),
        (Some(0), "tool 9\n".to_owned()),
        "{}",
        run.stderr
    );
}

/// On every compiler, `cuno check` reports a compile error with the
/// compiler's message and exit 1; a clean package prints `Checking` and
/// `Finished`, writes no executable, and no object but on MSVC, which checks
/// by compiling (`build.md`, "Always-on flags"); and a second check with
/// nothing changed checks nothing.
///
/// Mutations:
/// - link in check mode
/// - write objects on clang or clang-cl
/// - report success on an error
/// - check everything again
///
/// Each of these makes this test fail.
#[test]
#[cfg(windows)]
fn check_writes_no_object_and_checks_only_what_changed() {
    for (name, compiler) in COMPILERS {
        if !here(compiler) {
            continue;
        }
        let broken = Project::new()
            .file("Cuno.toml", MANIFEST)
            .file("src/main.cpp", "int main() { return undeclared; }\n");
        let run = broken.cuno(&["check", "--compiler", name]);
        assert_eq!(run.code, Some(1), "{name}: {}", run.stderr);
        assert!(run.stderr.contains("undeclared"), "{name}: {}", run.stderr);
        assert!(
            !failed_commands(&run.stderr, "compile `app`").is_empty(),
            "{name}: {}",
            run.stderr
        );

        let project = package("");
        let run = project.cuno(&["check", "--compiler", name]);
        assert_eq!(run.code, Some(0), "{name}: {}", run.stderr);
        let lines: Vec<&str> = run.stderr.lines().collect();
        assert_eq!(lines.len(), 2, "{name}: {}", run.stderr);
        assert!(
            lines[0].starts_with(&format!("    Checking app v0.1.0 ({name} ")),
            "{}",
            run.stderr
        );
        assert!(
            lines[1].starts_with("    Finished `dev` profile"),
            "{}",
            run.stderr
        );
        for project in [&broken, &project] {
            let mut stack = vec![project.path().join("target")];
            while let Some(dir) = stack.pop() {
                for entry in std::fs::read_dir(&dir).unwrap() {
                    let path = entry.unwrap().path();
                    let ext = path.extension().and_then(|e| e.to_str());
                    let object = ext == Some("obj") && compiler != Compiler::Msvc;
                    assert!(!object && ext != Some("exe"), "{name}: {}", path.display());
                    if path.is_dir() {
                        stack.push(path);
                    }
                }
            }
        }

        let again = project.cuno(&["check", "--compiler", name]);
        assert_eq!(again.code, Some(0), "{name}: {}", again.stderr);
        assert_eq!(again.stderr.lines().count(), 1, "{name}: {}", again.stderr);
        assert!(
            again.stderr.starts_with("    Finished "),
            "{}",
            again.stderr
        );
    }
}

/// A `cuno run` whose build fails runs nothing, not even the executable an
/// earlier build left behind.
///
/// Mutation: carry on to the run when the build of `cuno run` fails; this
/// test fails.
#[test]
#[cfg(windows)]
fn run_runs_nothing_when_the_build_fails() {
    for (name, compiler) in COMPILERS {
        if !here(compiler) {
            continue;
        }
        let project = Project::new().file("Cuno.toml", MANIFEST).file(
            "src/main.cpp",
            "#include <cstdio>\nint main() { std::puts(\"old\"); }\n",
        );
        let built = project.cuno(&["build", "--compiler", name]);
        assert_eq!(built.code, Some(0), "{name}: {}", built.stderr);
        std::fs::write(
            project.path().join("src/main.cpp"),
            "int main() { return undeclared; }\n",
        )
        .unwrap();
        let run = project.cuno(&["run", "--compiler", name]);
        assert_eq!(run.code, Some(1), "{name}: {}", run.stderr);
        assert_eq!(run.stdout, "", "{name}");
        assert!(!run.stderr.contains("Running"), "{name}: {}", run.stderr);
    }
}

/// On every compiler, a check reads the headers its compiler reports, so
/// breaking a header after a clean check makes the next check fail.
///
/// Mutation: record a check without its headers; this test fails.
#[test]
#[cfg(windows)]
fn check_sees_a_changed_header() {
    for (name, compiler) in COMPILERS {
        if !here(compiler) {
            continue;
        }
        let project = Project::new()
            .file("Cuno.toml", MANIFEST)
            .file("src/h.h", "#define VALUE 0\n")
            .file(
                "src/main.cpp",
                "#include \"h.h\"\nint main() { return VALUE; }\n",
            );
        let run = project.cuno(&["check", "--compiler", name]);
        assert_eq!(run.code, Some(0), "{name}: {}", run.stderr);
        std::fs::write(project.path().join("src/h.h"), "#define VALUE undeclared\n").unwrap();
        let run = project.cuno(&["check", "--compiler", name]);
        assert_eq!(run.code, Some(1), "{name}: {}", run.stderr);
        assert!(run.stderr.contains("undeclared"), "{name}: {}", run.stderr);
    }
}

/// The program `cuno run` runs gets the environment cuno was given, not
/// the one cuno resolved for the compiler.
///
/// Mutation: run it with no environment, or with the compiler's; this test
/// fails.
#[test]
#[cfg(windows)]
fn run_gives_the_program_cunos_environment() {
    if !here(Compiler::Msvc) {
        return;
    }
    let project = Project::new().file("Cuno.toml", MANIFEST).file(
        "src/main.cpp",
        r#"#include <cstdio>
#include <cstdlib>
int main() {
    std::printf("probe=%s\n", std::getenv("RUN_PROBE") ? std::getenv("RUN_PROBE") : "-");
    std::printf("include=%s\n", std::getenv("INCLUDE") ? "set" : "-");
}
"#,
    );
    let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_cuno"));
    cmd.args(["run", "--compiler", "msvc"])
        .env("RUN_PROBE", "given")
        .env_remove("INCLUDE");
    let run = project.run_command(cmd);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(printed(&run), "probe=given\ninclude=-\n", "{}", run.stderr);
}

/// A build marks the output directory it makes, so `cuno clean` removes
/// it afterwards.
///
/// Mutation: build without marking the output directory; this test fails.
#[test]
#[cfg(windows)]
fn a_build_marks_its_output_directory_for_clean() {
    let Some((name, _)) = COMPILERS.into_iter().find(|&(_, c)| here(c)) else {
        return;
    };
    let project = package("");
    let run = project.cuno(&["build", "--compiler", name]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let run = project.cuno(&["clean"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(!project.path().join("target").exists());
}

/// The compile commands as `compile_commands.json` holds them: each entry's
/// source and arguments.
fn compile_commands(project: &Project) -> Vec<(String, Vec<String>)> {
    let text = std::fs::read_to_string(project.path().join("compile_commands.json"))
        .expect("compile_commands.json should be written");
    let value: serde_json::Value = serde_json::from_str(&text).unwrap();
    value
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| {
            let args = entry["arguments"]
                .as_array()
                .unwrap()
                .iter()
                .map(|a| a.as_str().unwrap().to_owned())
                .collect();
            (entry["file"].as_str().unwrap().to_owned(), args)
        })
        .collect()
}

/// A build writes `.clang-tidy` from `[lint]` at the root, and clang-tidy
/// reads it with the checks `[lint]` asks for (docs/en/specs/dev-tools.md,
/// "Configuration", "`[lint]`").
///
/// Mutation: stop writing it, or write a list clang-tidy refuses; this test
/// fails.
#[test]
#[cfg(windows)]
fn a_build_writes_the_clang_tidy_editors_read() {
    let Some(clang_tidy) = support::compilers::require_llvm_tool("clang-tidy") else {
        return;
    };
    let Some((name, _)) = COMPILERS.iter().find(|(_, c)| here(*c)) else {
        return;
    };
    let project =
        package("[lint]\ndeny = [\"bugprone-*\"]\nallow = [\"bugprone-sizeof-expression\"]\n");
    let run = project.cuno(&["build", "--compiler", name]);
    assert_eq!(run.code, Some(0), "{name}: {}", run.stderr);
    let listed = std::process::Command::new(&clang_tidy)
        .arg("--list-checks")
        .current_dir(project.path())
        .output()
        .unwrap();
    let checks = String::from_utf8_lossy(&listed.stdout);
    assert!(
        listed.status.success(),
        "{}",
        String::from_utf8_lossy(&listed.stderr)
    );
    assert!(checks.contains("bugprone-use-after-move"), "{checks}");
    assert!(
        checks.contains("readability-isolate-declaration"),
        "{checks}"
    );
    assert!(!checks.contains("bugprone-sizeof-expression"), "{checks}");
}

/// A build writes `.clang-format` from `[fmt]` at the root and clang-format
/// reads it, `[fmt.clang-format]` included; a hand-written one is kept and
/// warned about, and one that cannot be written is a warning, the build
/// going on (docs/en/specs/dev-tools.md, "Configuration").
///
/// Mutations:
/// - stop writing it
/// - overwrite a hand-written one
/// - write YAML that clang-format refuses
/// - fail the build on a write error
///
/// Each of these makes this test fail.
#[test]
#[cfg(windows)]
fn a_build_writes_the_clang_format_editors_read() {
    let Some(clang_format) = support::compilers::require_llvm_tool("clang-format") else {
        return;
    };
    let Some((name, _)) = COMPILERS.iter().find(|(_, c)| here(*c)) else {
        return;
    };
    let project =
        package("[fmt]\ncolumn-limit = 90\n[fmt.clang-format]\nIndentCaseLabels = true\n")
            .file(".clang-format", "BasedOnStyle: Google\n");
    let file = project.path().join(".clang-format");
    let run = project.cuno(&["build", "--compiler", name]);
    assert_eq!(run.code, Some(0), "{name}: {}", run.stderr);
    assert!(
        run.stderr
            .contains("warning: kept the hand-written `.clang-format`; "),
        "{}",
        run.stderr
    );
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "BasedOnStyle: Google\n"
    );

    std::fs::remove_file(&file).unwrap();
    let run = project.cuno(&["build", "--compiler", name]);
    assert_eq!(run.code, Some(0), "{name}: {}", run.stderr);
    assert!(!run.stderr.contains("warning"), "{}", run.stderr);
    let dumped = std::process::Command::new(&clang_format)
        .arg("--dump-config")
        .arg(format!("--style=file:{}", file.display()))
        .output()
        .unwrap();
    let config = String::from_utf8_lossy(&dumped.stdout);
    assert!(
        dumped.status.success(),
        "{}",
        String::from_utf8_lossy(&dumped.stderr)
    );
    assert!(config.contains("ColumnLimit:     90"), "{config}");
    assert!(config.contains("IndentWidth:     4"), "{config}");
    assert!(config.contains("IndentCaseLabels: true"), "{config}");

    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir(&file).unwrap();
    let run = project.cuno(&["build", "--compiler", name]);
    assert_eq!(run.code, Some(0), "{name}: {}", run.stderr);
    assert!(
        run.stderr
            .contains("warning: could not write .clang-format: "),
        "{}",
        run.stderr
    );
}

/// On every compiler, `compile_commands.json` lists every source with the
/// `dev` command and `CUNO_TEST` defined, even after a `--release` build,
/// each naming the test build's object as its `output`, and is written when
/// a compile fails (docs/en/specs/build.md, "Output").
///
/// Mutations: write it
/// - from the built profile's graph
/// - without the test define
/// - with the program's objects as the outputs
/// - with a source left out
/// - only after the build succeeds
///
/// Each of these makes this test fail.
#[test]
#[cfg(windows)]
fn compile_commands_hold_the_dev_commands_whatever_is_built() {
    for (name, compiler) in COMPILERS {
        if !here(compiler) {
            continue;
        }
        let project = package("");
        let run = project.cuno(&["build", "--release", "--compiler", name]);
        assert_eq!(run.code, Some(0), "{name}: {}", run.stderr);
        let commands = compile_commands(&project);
        let mut files: Vec<&str> = commands
            .iter()
            .map(|(file, _)| file.rsplit(['/', '\\']).next().unwrap())
            .collect();
        files.sort();
        assert_eq!(files, ["main.cpp", "tool.c", "util.cpp"], "{name}");
        let text = std::fs::read_to_string(project.path().join("compile_commands.json")).unwrap();
        let entries: serde_json::Value = serde_json::from_str(&text).unwrap();
        let test_objects = project
            .path()
            .join("target")
            .join("debug")
            .join("test")
            .join("app");
        for entry in entries.as_array().unwrap() {
            let output = std::path::Path::new(entry["output"].as_str().unwrap());
            assert!(output.starts_with(&test_objects), "{name}: {output:?}");
        }
        for (file, args) in &commands {
            assert!(
                args.iter().any(|a| a.ends_with("DCUNO_TEST")),
                "{name} {file}: {args:?}"
            );
            assert!(
                !args.iter().any(|a| a.contains("NDEBUG")),
                "{name} {file}: {args:?}"
            );
        }

        let broken = Project::new()
            .file("Cuno.toml", MANIFEST)
            .file("src/main.cpp", "int main() { return undeclared; }\n");
        let run = broken.cuno(&["build", "--compiler", name]);
        assert_eq!(run.code, Some(1), "{name}: {}", run.stderr);
        assert_eq!(compile_commands(&broken).len(), 1, "{name}");
    }
}

/// A C++23 program built with errors for warnings, which stops at an
/// `#error` unless it is analysed as C++23 against MSVC 19.50 or newer,
/// with the standard library and the Windows headers.
const ANALYSED_AS_BUILT_CXX: &str = r#"#include <vector>
#include <windows.h>
#if __cplusplus < 202302L
#error analysed below C++23
#endif
#if _MSC_VER < 1950
#error analysed as an older MSVC
#endif
int main() { std::vector<int> v; return (int)v.size(); }
"#;

/// A C23 program that needs clang's own `stddef.h` and `limits.h`, not
/// the Windows SDK's or MSVC's of the same name.
const ANALYSED_AS_BUILT_C: &str = r#"#include <stddef.h>
#include <limits.h>
int main(void) {
    max_align_t m;
    (void)m;
    return LLONG_WIDTH == 64 ? 0 : 1;
}
"#;

/// On every compiler, clang-tidy analyses through `compile_commands.json`
/// alone, with no environment but `SystemRoot` (which Windows programs
/// need to start), the program the build compiled: C++23 against the same
/// MSVC, with the same headers in the same order, and errors for warnings
/// without failing on an argument it does not use. The exit status alone
/// is not enough: a missing header is reported as a diagnostic.
///
/// Mutations:
/// - leave out the include directories
/// - leave out the MSVC version
/// - write `INCLUDE` with `-isystem`
/// - leave cl's `/std:c++23`
/// - write `/c`
///
/// Each of these makes this test fail.
#[test]
#[cfg(windows)]
fn compile_commands_analyse_the_program_that_was_built() {
    let Some(tidy) = support::compilers::require_llvm_tool("clang-tidy") else {
        return;
    };
    for (name, compiler) in COMPILERS {
        if !here(compiler) {
            continue;
        }
        for (manifest, source, text) in [
            (
                format!("{MANIFEST}cxx-std = \"c++23\"\n[build]\nwarnings-as-errors = true\n"),
                "src/main.cpp",
                ANALYSED_AS_BUILT_CXX,
            ),
            (
                format!("{MANIFEST}c-std = \"c23\"\n"),
                "src/main.c",
                ANALYSED_AS_BUILT_C,
            ),
        ] {
            // MSVC's own C library has neither name; the C case is for
            // the compilers that bring clang's headers.
            if compiler == Compiler::Msvc && source.ends_with(".c") {
                continue;
            }
            let project = Project::new()
                .file("Cuno.toml", &manifest)
                .file(source, text);
            let run = project.cuno(&["build", "--compiler", name]);
            assert_eq!(run.code, Some(0), "{name} {source}: {}", run.stderr);
            // One check, so clang-tidy parses each source and reports
            // little but the compiler's own diagnostics.
            let mut cmd = std::process::Command::new(&tidy);
            cmd.args([
                "-p",
                ".",
                source,
                "--checks=-*,readability-braces-around-statements",
            ])
            .env_clear()
            .current_dir(project.path());
            if let Some(root) = std::env::var_os("SystemRoot") {
                cmd.env("SystemRoot", root);
            }
            let out = cmd.output().unwrap();
            let shown = String::from_utf8_lossy(&out.stdout).into_owned()
                + &String::from_utf8_lossy(&out.stderr);
            assert!(out.status.success(), "{name} {source}: {shown}");
            assert!(!shown.contains("error:"), "{name} {source}: {shown}");
        }
    }
}

/// `cuno check` and `cuno run` write the file as `cuno build` does, from
/// the `dev` graph, with each object where the `dev` test build puts it;
/// one that cannot be written is a warning and the build goes on.
///
/// Mutation: write it only for `cuno build`, lay the entries out for the
/// built profile, or drop the warning; this test fails.
#[test]
#[cfg(windows)]
fn compile_commands_are_written_by_every_build_command() {
    let Some((name, _)) = COMPILERS.into_iter().find(|&(_, c)| here(c)) else {
        return;
    };
    for command in ["check", "run"] {
        let project = Project::new()
            .file("Cuno.toml", MANIFEST)
            .file("src/main.cpp", "int main() {}\n");
        let run = project.cuno(&[command, "--release", "--compiler", name]);
        assert_eq!(run.code, Some(0), "{command}: {}", run.stderr);
        let text = std::fs::read_to_string(project.path().join("compile_commands.json"))
            .unwrap_or_else(|e| panic!("{command}: {e}"));
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        let output = value[0]["output"].as_str().unwrap().replace('\\', "/");
        assert!(
            output.contains("/target/debug/test/"),
            "{command}: {output}"
        );
    }

    let project = Project::new()
        .file("Cuno.toml", MANIFEST)
        .file("src/main.cpp", "int main() {}\n")
        .file("compile_commands.json/keep", "");
    let run = project.cuno(&["build", "--compiler", name]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(
        run.stderr
            .contains("warning: could not write compile_commands.json: "),
        "{}",
        run.stderr
    );
}

/// A header the standard library probe includes first that stops when the
/// probe's flags are not the dev build's: release flags (`NDEBUG`) or the
/// test build's (`CUNO_TEST`). The program itself includes nothing.
const PROBE_FLAGS: &str = "#ifdef NDEBUG\n#error probed with release flags\n#endif\n#ifdef CUNO_TEST\n#error probed with test flags\n#endif\n#include_next <yvals_core.h>\n";

/// The build probes the standard library with the flags of the profile
/// it builds, and never with the test build's: a dev build passes the
/// header above, a release build stops at its `NDEBUG` line, exit 3.
///
/// Mutation: probe with the dev profile whatever is built, or with
/// `CUNO_TEST` defined; this test fails.
#[test]
#[cfg(windows)]
fn the_probe_uses_the_built_profiles_flags() {
    if !here(Compiler::ClangCl) {
        return;
    }
    let project = Project::new()
        .file("Cuno.toml", MANIFEST)
        .file("src/yvals_core.h", PROBE_FLAGS)
        .file("src/main.cpp", "int main() {}\n");
    let run = project.cuno(&["build", "--compiler", "clang-cl"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let run = project.cuno(&["build", "--release", "--compiler", "clang-cl"]);
    assert_eq!(run.code, Some(3), "{}", run.stderr);
    assert!(
        run.stderr.contains("probed with release flags"),
        "{}",
        run.stderr
    );
}

/// The build selects the copies `[toolchain.paths]` names: one that is
/// not there is an error naming the setting, exit 3, not another copy.
///
/// Mutation: detect without the settings' paths, or select without the
/// configured Visual Studio; this test fails.
#[test]
#[cfg(windows)]
fn the_build_uses_the_configured_toolchain_paths() {
    if !here(Compiler::Clang) {
        return;
    }
    for (setting, compiler, says) in [
        (
            "clang = \"C:/nope/clang.exe\"",
            "clang",
            "error: [toolchain.paths] clang is C:/nope/clang.exe, but there is no file there\n",
        ),
        (
            "msvc = \"C:/nope/VS\"",
            "msvc",
            "error: [toolchain.paths] msvc is C:/nope/VS, but no Visual Studio with the C++ x64 tools is installed there\n",
        ),
    ] {
        let project = Project::new()
            .file("Cuno.toml", MANIFEST)
            .file(
                ".cuno/config.toml",
                &format!("[toolchain.paths]\n{setting}\n"),
            )
            .file("src/main.cpp", "int main() {}\n");
        let run = project.cuno(&["build", "--compiler", compiler]);
        assert_eq!(run.code, Some(3), "{compiler}: {}", run.stderr);
        assert!(run.stderr.starts_with(says), "{compiler}: {}", run.stderr);
    }
}

/// A `[toolchain.paths]` entry for a tool a command does not run is not
/// checked by it: a missing clang-tidy does not stop a build, and stops
/// `cuno lint`, which runs it, with the setting named
/// (docs/en/specs/toolchain.md, "Detection").
///
/// Mutation: check every configured path whatever the command runs; this
/// test fails.
#[test]
fn a_configured_tool_the_build_does_not_run_does_not_stop_it() {
    // The host's default compiler, which each CI runner has.
    let (name, compiler) = if cfg!(windows) {
        ("msvc", Compiler::Msvc)
    } else if cfg!(target_os = "macos") {
        ("apple-clang", Compiler::AppleClang)
    } else {
        ("gcc", Compiler::Gcc)
    };
    if !here(compiler) {
        return;
    }
    let project = Project::new()
        .file("Cuno.toml", MANIFEST)
        .file("src/main.cpp", "int main() {}\n");
    let missing = project.path().join("nope").join("clang-tidy");
    std::fs::create_dir_all(project.path().join(".cuno")).unwrap();
    std::fs::write(
        project.path().join(".cuno").join("config.toml"),
        format!(
            "[toolchain.paths]\nclang-tidy = \"{}\"\n",
            missing.to_string_lossy().replace('\\', "/")
        ),
    )
    .unwrap();
    let build = project.cuno(&["build", "--compiler", name]);
    assert_eq!(build.code, Some(0), "{}", build.stderr);
    let lint = project.cuno(&["lint", "--compiler", name]);
    assert_eq!(lint.code, Some(3), "{}", lint.stderr);
    assert!(
        lint.stderr.contains("[toolchain.paths] clang-tidy"),
        "{}",
        lint.stderr
    );
}

/// A compiler name cuno does not know is the error reported, not a
/// problem with a configured tool nothing will use, as nothing is looked
/// for (docs/en/specs/toolchain.md, "Detection").
///
/// Mutation: look for every tool when the name is unknown; this test
/// fails.
#[test]
fn an_unknown_compiler_is_reported_before_any_configured_tool() {
    let project = Project::new()
        .file("Cuno.toml", MANIFEST)
        .file("src/main.cpp", "int main() {}\n");
    let missing = project.path().join("nope").join("clang");
    std::fs::create_dir_all(project.path().join(".cuno")).unwrap();
    std::fs::write(
        project.path().join(".cuno").join("config.toml"),
        format!(
            "[toolchain.paths]\nclang = \"{}\"\n",
            missing.to_string_lossy().replace('\\', "/")
        ),
    )
    .unwrap();
    let run = project.cuno(&["build", "--compiler", "tcc"]);
    assert_eq!(run.code, Some(3), "{}", run.stderr);
    assert!(
        run.stderr
            .starts_with("error: --compiler names `tcc`, which is not a compiler cuno knows"),
        "{}",
        run.stderr
    );
}

/// When cuno colors its output, Clang's diagnostics are colored too, and
/// with color off nothing is (docs/en/specs/commands.md, "Format").
///
/// Mutations:
/// - pass Clang no color flags
/// - pass Clang only `-fcolor-diagnostics`, which writes no escape codes
///   through a pipe on Windows
/// - put the color flags after the arguments
/// - leave them out of what `-v` shows
///
/// Each of these makes this test fail.
#[test]
#[cfg(windows)]
fn clangs_diagnostics_are_colored_when_cunos_output_is() {
    for (name, compiler) in [("clang", Compiler::Clang), ("clang-cl", Compiler::ClangCl)] {
        if !here(compiler) {
            continue;
        }
        let project = Project::new()
            .file("Cuno.toml", MANIFEST)
            .file("src/main.cpp", "int main() { return undeclared; }\n");
        let colored = project.cuno(&["--color", "always", "build", "--compiler", name]);
        let diagnostic = colored
            .stderr
            .lines()
            .find(|line| line.contains("undeclared"))
            .unwrap_or_default();
        assert!(diagnostic.contains('\x1b'), "{name}: {}", colored.stderr);
        let plain = project.cuno(&["--color", "never", "build", "--compiler", name]);
        assert!(!plain.stderr.contains('\x1b'), "{name}: {}", plain.stderr);

        // `-v` shows the flags as run, first.
        let shown = project.cuno(&["-v", "--color", "always", "build", "--compiler", name]);
        let running = shown
            .stderr
            .lines()
            .find(|line| line.contains("Running") && line.contains("main.cpp"))
            .unwrap_or_default();
        assert!(
            running.contains(" -fcolor-diagnostics -fansi-escape-codes "),
            "{name}: {running}"
        );

        // A user's own `-fno-color-diagnostics` comes later and wins.
        let opted_out = Project::new()
            .file(
                "Cuno.toml",
                &format!("{MANIFEST}[build.{name}]\nflags = [\"-fno-color-diagnostics\"]\n"),
            )
            .file("src/main.cpp", "int main() { return undeclared; }\n")
            .cuno(&["--color", "always", "build", "--compiler", name]);
        let diagnostic = opted_out
            .stderr
            .lines()
            .find(|line| line.contains("undeclared"))
            .unwrap_or_default();
        assert!(!diagnostic.contains('\x1b'), "{name}: {}", opted_out.stderr);
    }
}

/// MSVC gets no standard library check, but cl writes in the temporary
/// directory too: a missing one stops the build before compiling with
/// cuno's error and help, saying it was to compile, not to check msvc
/// (`architecture.md`, "What goes in `cuno-core`").
///
/// Mutation: make the probe's scratch directory before asking whether the
/// check applies, or drop the check before compiling; this test fails.
#[test]
#[cfg(windows)]
fn msvc_with_a_missing_temporary_directory_stops_before_compiling() {
    if !here(Compiler::Msvc) {
        return;
    }
    let project = Project::new().file("Cuno.toml", MANIFEST).file(
        "src/main.cpp",
        "int main() { return 0; }
",
    );
    let missing = project.home().join("missing");
    let temp = missing.join("temp");
    let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_cuno"));
    cmd.args(["build", "--compiler", "msvc"])
        .env("TEMP", &temp)
        .env("TMP", &temp);
    let run = project.run_command(cmd);
    assert_eq!(run.code, Some(3), "{}", run.stderr);
    assert!(run.stderr.contains(" to compile: "), "{}", run.stderr);
    assert!(!run.stderr.contains("check msvc"), "{}", run.stderr);
    assert!(
        run.stderr.ends_with(
            "help: set TMP and TEMP to a directory that exists and can be written
"
        ),
        "{}",
        run.stderr
    );
    assert!(!missing.exists(), "the temporary directory was created");
}

/// A build whose temporary directory does not exist stops before compiling
/// with a setup problem naming the directory and the check, as doctor
/// reports it, and does not create the directory (`toolchain.md`, "Minimum
/// compiler versions").
///
/// Mutation: hand the build another temporary directory than the process's
/// in `src/main.rs`, or create the missing one with its parents; this test
/// fails.
#[test]
#[cfg(windows)]
fn a_missing_temporary_directory_stops_the_build() {
    if !here(Compiler::Clang) {
        return;
    }
    let project = Project::new()
        .file("Cuno.toml", MANIFEST)
        .file("src/main.cpp", "int main() { return 0; }\n");
    let missing = project.home().join("missing");
    let temp = missing.join("temp");
    let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_cuno"));
    cmd.args(["build", "--compiler", "clang"])
        .env("TEMP", &temp)
        .env("TMP", &temp);
    let run = project.run_command(cmd);
    assert_eq!(run.code, Some(3), "{}", run.stderr);
    let error = format!("error: cannot create {}\\cuno-build-", temp.display());
    assert!(run.stderr.contains(&error), "{}", run.stderr);
    assert!(run.stderr.contains(" to check clang: "), "{}", run.stderr);
    assert!(
        run.stderr
            .contains("help: set TMP and TEMP to a directory that exists and can be written\n"),
        "{}",
        run.stderr
    );
    assert!(!missing.exists(), "the temporary directory was created");
    assert!(!project.path().join("target/debug/app.exe").exists());
}

/// compile_commands.json's clang command names the headers itself: run in
/// an environment whose `INCLUDE` holds a `<vector>` that is an `#error`,
/// it still reads the selected toolset's. clang searches the environment's
/// headers before `-idirafter`, so without `-nostdlibinc` it would read the
/// decoy (`build.md`, "Output").
///
/// Mutation: leave `-nostdlibinc` out of clang's form; this test fails.
#[test]
#[cfg(windows)]
fn compile_commands_for_clang_ignore_the_environments_headers() {
    if !here(Compiler::Clang) {
        return;
    }
    let project = Project::new()
        .file("Cuno.toml", MANIFEST)
        .file(
            "src/main.cpp",
            "#include <vector>\nint main() { return std::vector<int>{1}.size() == 1 ? 0 : 1; }\n",
        )
        .file(
            "decoy/vector",
            "#error the environment's headers were read\n",
        );
    let run = project.cuno(&["build", "--compiler", "clang"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let text = std::fs::read_to_string(project.path().join("compile_commands.json")).unwrap();
    let entries: serde_json::Value = serde_json::from_str(&text).unwrap();
    let arguments: Vec<&str> = entries[0]["arguments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a.as_str().unwrap())
        .collect();
    // The command as written, analysing only, in the decoy environment.
    let mut cmd = std::process::Command::new(arguments[0]);
    cmd.args(
        arguments[1..]
            .iter()
            .map(|&a| if a == "-c" { "-fsyntax-only" } else { a }),
    )
    .env_clear()
    .env("INCLUDE", project.path().join("decoy"))
    .current_dir(project.path());
    if let Some(root) = std::env::var_os("SystemRoot") {
        cmd.env("SystemRoot", root);
    }
    let out = cmd.output().unwrap();
    let shown =
        String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{arguments:?}\n{shown}");
}

/// `-q` wins over `[term] verbose = true`: no step's command and no status
/// line is shown (`commands.md`, "Available for all commands").
///
/// Mutation: let `[term] verbose` override `-q`; this test fails.
#[test]
#[cfg(windows)]
fn quiet_wins_over_configured_verbose() {
    if !here(Compiler::Msvc) {
        return;
    }
    let project = package("").file(".cuno/config.toml", "[term]\nverbose = true\n");
    let run = project.cuno(&["-q", "build", "--compiler", "msvc"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    for line in ["Running", "Compiling", "Finished"] {
        assert!(!run.stderr.contains(line), "{line} in:\n{}", run.stderr);
    }
}

/// The compiler's warning lines in what a build printed.
fn warnings(run: &Run) -> Vec<String> {
    run.stderr
        .lines()
        .filter(|l| l.contains("warning") && l.contains("unused"))
        .map(str::to_owned)
        .collect()
}

/// A second build with nothing changed shows the warnings the first build
/// showed, as the compiler printed them, on every compiler; once the source
/// no longer warns, nothing is shown again (`commands.md`, "Format").
///
/// Mutation: show nothing for an up-to-date step, keep cl's file-name line
/// in what is shown again, or keep the old output when a rebuild prints
/// nothing; this test fails.
#[test]
#[cfg(windows)]
fn an_up_to_date_step_shows_its_last_warnings_again() {
    for (name, compiler) in COMPILERS {
        if !here(compiler) {
            continue;
        }
        let project = Project::new()
            .file("Cuno.toml", MANIFEST)
            .file("src/main.cpp", "int main() { int unused = 0; return 0; }\n");
        let first = project.cuno(&["build", "--compiler", name]);
        assert_eq!(first.code, Some(0), "{name}: {}", first.stderr);
        assert!(!warnings(&first).is_empty(), "{name}: {}", first.stderr);
        let again = project.cuno(&["build", "--compiler", name]);
        assert!(
            !again.stderr.contains("Compiling"),
            "{name}: {}",
            again.stderr
        );
        assert_eq!(warnings(&again), warnings(&first), "{name}");
        assert!(
            !again.stderr.lines().any(|l| l.trim() == "main.cpp"),
            "{name}: {}",
            again.stderr
        );

        std::fs::write(
            project.path().join("src/main.cpp"),
            "int main() { return 0; }\n",
        )
        .unwrap();
        // Dated back, so the rebuild is recorded and the next build skips it.
        std::fs::File::options()
            .write(true)
            .open(project.path().join("src/main.cpp"))
            .unwrap()
            .set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(3600))
            .unwrap();
        let fixed = project.cuno(&["build", "--compiler", name]);
        assert!(warnings(&fixed).is_empty(), "{name}: {}", fixed.stderr);
        let after = project.cuno(&["build", "--compiler", name]);
        assert!(
            !after.stderr.contains("Compiling"),
            "{name}: {}",
            after.stderr
        );
        assert!(warnings(&after).is_empty(), "{name}: {}", after.stderr);
    }
}

/// A warning saved by a colored build is shown again without color when
/// cuno does not color, and where a step that ran would be: after the
/// `Compiling` line when another step runs (`commands.md`, "Format").
///
/// Mutation: replay the saved bytes as they are, or show them as soon as
/// the step is found up to date; this test fails.
#[test]
#[cfg(windows)]
fn a_replayed_warning_follows_the_color_and_the_status_line() {
    if !here(Compiler::Clang) {
        return;
    }
    let project = Project::new()
        .file("Cuno.toml", MANIFEST)
        .file(
            "src/main.cpp",
            "int helper();\nint main() { return helper(); }\n",
        )
        .file(
            "src/util.cpp",
            "int helper() { int unused = 0; return 0; }\n",
        );
    let colored = project.cuno(&["--color", "always", "build", "--compiler", "clang"]);
    assert!(colored.stderr.contains('\x1b'), "{}", colored.stderr);

    let plain = project.cuno(&["--color", "never", "build", "--compiler", "clang"]);
    assert!(!warnings(&plain).is_empty(), "{}", plain.stderr);
    assert!(!plain.stderr.contains('\x1b'), "{:?}", plain.stderr);

    std::fs::write(
        project.path().join("src/main.cpp"),
        "int helper();\nint main() { return helper() + 1; }\n",
    )
    .unwrap();
    // One step at a time, in plan order: the up-to-date body is judged
    // before the entry runs, so a replay printed at once would come first.
    let partial = project.cuno(&[
        "--color",
        "never",
        "build",
        "--compiler",
        "clang",
        "-j",
        "1",
    ]);
    let compiling = partial.stderr.find("Compiling").expect(&partial.stderr);
    let warning = partial.stderr.find("unused").expect(&partial.stderr);
    assert!(compiling < warning, "{}", partial.stderr);
}

/// On MSVC, `cuno check` fails where `cuno build` fails on a diagnostic cl
/// raises only while generating code: C4716 by default, C4715 under
/// `warnings-as-errors` (`build.md`, "Always-on flags").
///
/// Mutation: let MSVC check with `/Zs`; this test fails.
#[test]
#[cfg(windows)]
fn an_msvc_check_fails_where_the_build_does() {
    if !here(Compiler::Msvc) {
        return;
    }
    for (extra, source) in [
        ("", "int f() { }\nint main() { return f(); }\n"),
        (
            "[build]\nwarnings-as-errors = true\n",
            "int f(int x) { if (x) return 1; }\nint main() { return f(0); }\n",
        ),
    ] {
        let project = Project::new()
            .file("Cuno.toml", &format!("{MANIFEST}{extra}"))
            .file("src/main.cpp", source);
        for command in ["check", "build"] {
            let run = project.cuno(&[command, "--compiler", "msvc"]);
            assert_eq!(run.code, Some(1), "{command} {extra:?}: {}", run.stderr);
            assert!(
                !failed_commands(&run.stderr, "compile `app`").is_empty(),
                "{command} {extra:?}: {}",
                run.stderr
            );
        }
    }
}

/// On MSVC, a build after a successful check runs only the link: the check
/// compiled with the build's own commands and objects.
///
/// Mutation: let the check compile with another command or object path
/// than the build; this test fails.
#[test]
#[cfg(windows)]
fn an_msvc_build_after_a_check_only_links() {
    if !here(Compiler::Msvc) {
        return;
    }
    let project = package("");
    let check = project.cuno(&["check", "--compiler", "msvc"]);
    assert_eq!(check.code, Some(0), "{}", check.stderr);
    let build = project.cuno(&["-v", "build", "--compiler", "msvc"]);
    assert_eq!(build.code, Some(0), "{}", build.stderr);
    let running: Vec<&str> = build
        .stderr
        .lines()
        .filter(|l| l.contains("Running `"))
        .collect();
    assert!(!running.is_empty(), "{}", build.stderr);
    assert!(
        running.iter().all(|l| !l.contains(" /c ")),
        "{}",
        build.stderr
    );
}

/// A package whose body, entry and integration test are all valid, with
/// `broken` replaced by a line that does not compile: `entry`, `test`, or
/// `body under CUNO_TEST`.
fn check_targets_package(broken: &str) -> Project {
    let bad = "int bad = undeclared;\n";
    let body = if broken == "body under CUNO_TEST" {
        format!("int helper() {{ return 0; }}\n#ifdef CUNO_TEST\n{bad}#endif\n")
    } else {
        "int helper() { return 0; }\n".to_owned()
    };
    let entry = if broken == "entry" { bad } else { "" };
    let test = if broken == "test" { bad } else { "" };
    Project::new()
        .file("Cuno.toml", MANIFEST)
        .file("src/util.cpp", &body)
        .file(
            "src/main.cpp",
            &format!("{entry}int helper();\nint main() {{ return helper(); }}\n"),
        )
        .file(
            "tests/t.cpp",
            &format!("{test}#include <cuno/test.h>\ncuno_test(\"passes\") {{}}\n"),
        )
}

/// `cuno check` checks the program, `--tests` the test build (`tests/` and
/// the body with `CUNO_TEST`), and `--all-targets` both, as `cargo check`
/// chooses its targets (`commands.md`, "`cuno build` / `cuno check`").
///
/// Mutations:
/// - ignore `--tests` or `--all-targets`
/// - check the tests by default
/// - check the program under `--tests`
/// - check the test build without `CUNO_TEST`
///
/// Each of these makes this test fail.
#[test]
#[cfg(windows)]
fn check_chooses_its_targets_as_cargo_check_does() {
    for (name, compiler) in COMPILERS {
        if !here(compiler) {
            continue;
        }
        for (broken, default, tests, all) in [
            ("test", 0, 1, 1),
            ("body under CUNO_TEST", 0, 1, 1),
            ("entry", 1, 0, 1),
        ] {
            let project = check_targets_package(broken);
            for (flags, want) in [
                (&[][..], default),
                (&["--tests"][..], tests),
                (&["--all-targets"][..], all),
            ] {
                let args = [&["check", "--compiler", name][..], flags].concat();
                let run = project.cuno(&args);
                assert_eq!(
                    run.code,
                    Some(want),
                    "{name}, {broken}, {flags:?}: {}",
                    run.stderr
                );
            }
        }
    }
}

/// On MSVC, `cuno check --tests` compiles as `cuno test` does, so the test
/// run that follows compiles nothing.
///
/// Mutation: let the test check compile with another command or object
/// than `cuno test`; this test fails.
#[test]
#[cfg(windows)]
fn an_msvc_test_run_after_a_test_check_compiles_nothing() {
    if !here(Compiler::Msvc) {
        return;
    }
    let project = check_targets_package("none");
    // A first run installs the bundled headers in the fresh cuno home, just
    // now, inside the margin a step is not recorded in; dated back, they are
    // as a user's long-installed headers are.
    let first = project.cuno(&["check", "--compiler", "msvc"]);
    assert_eq!(first.code, Some(0), "{}", first.stderr);
    let mut dirs = vec![project.home().to_path_buf()];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                dirs.push(path);
            } else {
                std::fs::File::options()
                    .write(true)
                    .open(&path)
                    .unwrap()
                    .set_modified(
                        std::time::SystemTime::now() - std::time::Duration::from_secs(3600),
                    )
                    .unwrap();
            }
        }
    }
    let check = project.cuno(&["check", "--tests", "--compiler", "msvc"]);
    assert_eq!(check.code, Some(0), "{}", check.stderr);
    let test = project.cuno(&["-v", "test", "--compiler", "msvc"]);
    assert_eq!(test.code, Some(0), "{}", test.stderr);
    assert!(
        test.stderr
            .lines()
            .filter(|l| l.contains("Running `"))
            .all(|l| !l.contains(" /c ")),
        "{}",
        test.stderr
    );
}

/// An output directory written with `\\?\` builds and runs on every
/// compiler, MSVC included, whose link driver breaks `\\?\` object paths:
/// cuno uses the directory in its plain form (build.md, "Output
/// directory").
///
/// Mutation: pass the target directory on as written (skip
/// `paths::plain`); this test fails on MSVC with LNK1104.
#[test]
#[cfg(windows)]
fn a_verbatim_output_directory_builds_and_runs() {
    for (name, compiler) in COMPILERS {
        if !here(compiler) {
            continue;
        }
        let p = package("");
        let out = format!(r"\\?\{}", p.path().join("out").display());
        let run = p.cuno(&[
            "-q",
            "run",
            "--bin",
            "app",
            "--compiler",
            name,
            "--target-dir",
            &out,
        ]);
        assert_eq!(
            (run.code, run.stdout.replace("\r\n", "\n")),
            (Some(0), "app 5\n".to_owned()),
            "{name}: {}",
            run.stderr
        );
        assert!(p.path().join(r"out\debug\app.exe").is_file(), "{name}");
    }
}

/// An output directory long enough that the build would write past
/// Windows' 259 characters stops every compiler the same way, exit 3,
/// before anything is compiled or the directory is made (`build.md`,
/// "Output directory").
///
/// The same holds for a unity build, whose batches cuno writes itself.
///
/// Mutation: skip the length check in the pipeline, or write a unity
/// build's batches before it; this test fails (MSVC fails to compile, clang
/// builds an executable it cannot start).
#[test]
#[cfg(windows)]
fn a_build_too_long_for_windows_is_refused_before_it_starts() {
    for (name, compiler) in COMPILERS {
        if !here(compiler) {
            continue;
        }
        for extra in ["", "[build]\nunity = true\n"] {
            let p = package(extra);
            let long = p
                .path()
                .join("d".repeat(90))
                .join("d".repeat(90))
                .join("d".repeat(90));
            let out = long.to_string_lossy().into_owned();
            let run = p.cuno(&["build", "--compiler", name, "--target-dir", &out]);
            assert_eq!(run.code, Some(3), "{name}: {}", run.stderr);
            assert!(
                run.stderr.starts_with("error: the build would write ")
                    && run.stderr.contains(", longer than Windows allows\n")
                    && run
                        .stderr
                        .contains("help: build into a directory with a shorter path"),
                "{name}: {}",
                run.stderr
            );
            assert!(!run.stderr.contains("Compiling"), "{name}: {}", run.stderr);
            assert!(!long.exists(), "{name} {extra}");
        }
    }
}

/// A step's record is written to a partial file beside it, measured at
/// the longest its name can be: an output directory whose records fit but
/// whose deepest partial file would not is refused before anything
/// compiles, naming the partial file (`build.md`, "Output directory").
///
/// Mutation: leave the partial file out of the check; this test fails.
#[test]
#[cfg(windows)]
fn a_build_too_long_for_its_partial_files_is_refused() {
    let Some((name, _)) = COMPILERS.iter().find(|(_, compiler)| here(*compiler)) else {
        return;
    };
    let p = package("");
    // The target directory at 192 characters puts the partial file in the
    // deepest object directory at 260, past the limit, while every record
    // stays shorter.
    let mut target = p.path().join("d".repeat(100));
    let left = 192 - target.as_os_str().len() - 1;
    target.push("e".repeat(left));
    assert_eq!(target.as_os_str().len(), 192);
    let out = target.to_string_lossy().into_owned();
    let run = p.cuno(&["build", "--compiler", name, "--target-dir", &out]);
    assert_eq!(run.code, Some(3), "{}", run.stderr);
    assert!(
        run.stderr
            .contains(r"\debug\obj\app\src\bin\.cuno-partial-4294967295-18446744073709551615, which is 260 characters"),
        "{}",
        run.stderr
    );
    assert!(!target.exists());
}

/// A source whose diagnostic holds escape sequences cannot rewrite the
/// terminal through the compiler's output, with color or without it, on
/// the build that compiles it and on the next one, which replays it
/// (`commands.md`, "Format"). MSVC passes the characters through as they
/// are, so with MSVC each one is shown escaped, the same on the replay:
/// color included, since cuno asks MSVC for none. Clang writes them as
/// `<U+001B>` itself, so with Clang this only holds that none arrives raw.
///
/// Mutation: write a step's output, or a replayed one, with `Shell::raw`;
/// keep color from a step whose compiler cuno did not ask for it; or take
/// color out of the replay of a step whose compiler takes none; this test
/// fails with MSVC.
#[test]
#[cfg(windows)]
fn a_diagnostic_cannot_rewrite_the_terminal() {
    let planted = ["\x1b]0;pwned\x07", "\x1b[8m", "\x1b[2J", "\x1b[31m"];
    for (name, compiler) in COMPILERS {
        if !here(compiler) {
            continue;
        }
        for color in ["never", "always"] {
            let p = package("").file(
                "src/main.cpp",
                "#pragma message(\"a\x1b]0;pwned\x07b\x1b[8mc\x1b[2Jd\x1b[31me\")\nint main() {}\n",
            );
            for build in ["built", "replayed"] {
                let run = p.cuno(&["build", "--compiler", name, "--color", color]);
                let what = format!("{name}, --color {color}, {build}");
                assert_eq!(run.code, Some(0), "{what}: {}", run.stderr);
                assert!(run.stderr.contains("pwned"), "{what}: {}", run.stderr);
                for sequence in planted {
                    assert!(!run.stderr.contains(sequence), "{what}: {:?}", run.stderr);
                }
                if compiler == Compiler::Msvc {
                    assert!(
                        run.stderr
                            .contains(r"a\x1b]0;pwned\x07b\x1b[8mc\x1b[2Jd\x1b[31me"),
                        "{what}: {}",
                        run.stderr
                    );
                }
            }
        }
    }
}

/// `cuno build` and `cuno run` of a plain program work with GCC and with
/// Clang, in both profiles: the link line is Linux's, with no Windows
/// subsystem, lld or lld-link syntax (`docs/en/specs/build.md`,
/// "Linking"). The program built is run directly too.
///
/// Mutation: add `-mconsole` back to a Linux GCC link, or `-fuse-ld=lld`
/// to a Linux Clang link (Ubuntu's Clang has no lld); this test fails.
#[test]
#[cfg(target_os = "linux")]
fn a_plain_program_builds_and_runs_with_gcc_and_clang() {
    let Some(here) = here::here() else { return };
    for name in ["gcc", "clang"] {
        for profile in [&[][..], &["--release"][..]] {
            let p = here::package("");
            let build = here::cuno(
                &p,
                &here,
                &[&["-q", "build", "--compiler", name][..], profile].concat(),
            );
            assert_eq!(build.code, Some(0), "{name} {profile:?}: {}", build.stderr);
            let run = here::cuno(
                &p,
                &here,
                &[&["-q", "run", "--compiler", name][..], profile].concat(),
            );
            assert_eq!(
                (run.code, run.stdout.as_str()),
                (Some(0), "hi\n"),
                "{name} {profile:?}: {}",
                run.stderr
            );
            let dir = if profile.is_empty() {
                "debug"
            } else {
                "release"
            };
            let direct = std::process::Command::new(p.path().join("target").join(dir).join("app"))
                .output()
                .unwrap();
            assert_eq!(direct.stdout, b"hi\n", "{name} {profile:?}: {direct:?}");
        }
    }
}

/// A program killed by a signal is reported with the signal's number, and
/// its name when cuno names it, and `cuno run` exits 128 + that number, as
/// a shell would, with GCC and with Clang (`docs/en/specs/commands.md`,
/// "Exit codes").
///
/// Mutations:
/// - return 1 for a signal
/// - drop the error line
/// - drop the signal's name
/// - give an unnamed signal a name
///
/// Each of these makes this test fail.
#[test]
#[cfg(target_os = "linux")]
fn run_reports_a_signal_and_exits_128_plus_its_number() {
    let Some(here) = here::here() else { return };
    for name in ["gcc", "clang"] {
        for (signal, code, said) in [
            ("SIGSEGV", 139, "signal 11 (SIGSEGV)"),
            ("SIGUSR1", 138, "signal 10"),
        ] {
            let p = here::package("").file(
                "src/main.cpp",
                &format!("#include <csignal>\nint main() {{ std::raise({signal}); }}\n"),
            );
            let run = here::cuno(&p, &here, &["-q", "run", "--compiler", name]);
            let expected = format!("error: `target/debug/app` was killed by {said}\n");
            assert_eq!(
                (run.code, run.stdout.as_str(), run.stderr.as_str()),
                (Some(code), "", expected.as_str()),
                "{name} {signal}"
            );
        }
    }
}

/// A build whose temporary directory cannot hold its work directory stops
/// before compiling, with the help naming `TMPDIR`, the variable that
/// decides it on Linux (`docs/en/specs/architecture.md`, "What goes in
/// `cuno-core`"), with GCC and with Clang.
///
/// Mutation: give the build's check before compiling another host, or the
/// Windows help; this test fails.
#[test]
#[cfg(target_os = "linux")]
fn a_missing_temporary_directory_stops_the_build_naming_tmpdir() {
    let Some(here) = here::here() else { return };
    for name in ["gcc", "clang"] {
        let p = here::package("");
        let temp = p.home().join("missing").join("temp");
        let temp = temp.to_str().unwrap();
        let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_cuno"));
        cmd.args(["-q", "build", "--compiler", name]);
        let run = p.run_command_with(cmd, &[("PATH", here.path.as_str()), ("TMPDIR", temp)]);
        assert_eq!(run.code, Some(3), "{name}: {}", run.stderr);
        assert!(
            run.stderr
                .contains(&format!("error: cannot create {temp}/cuno-build-")),
            "{name}: {}",
            run.stderr
        );
        assert!(
            run.stderr
                .ends_with("help: set TMPDIR to a directory that exists and can be written\n"),
            "{name}: {}",
            run.stderr
        );
    }
}

/// On macOS a build with LTO and debug information keeps the LTO object
/// its debug information points at under `target/`, for each executable,
/// with Apple Clang and LLVM's Clang: `dsymutil` finds every object the
/// debug map names (`docs/en/specs/build.md`, "Linking").
///
/// Mutation: drop `-Wl,-object_path_lto` from the link; the debug map
/// names `/tmp/lto.o`, which is gone, and this test fails.
#[cfg(target_os = "macos")]
#[test]
fn a_macos_lto_build_keeps_its_debug_information() {
    for (name, compiler) in [
        ("apple-clang", Compiler::AppleClang),
        ("clang", Compiler::Clang),
    ] {
        if !here(compiler) {
            continue;
        }
        let p = package("[profile.dev]\ndebug-info = true\nlto = true\n");
        let built = p.cuno(&["build", "--compiler", name]);
        assert_eq!(built.code, Some(0), "{name}: {}", built.stderr);
        for exe in ["app", "tool"] {
            let exe = p.path().join("target/debug").join(exe);
            let map = p.run(
                "/usr/bin/dsymutil",
                &["--dump-debug-map", exe.to_str().unwrap()],
            );
            let objects: Vec<&str> = map
                .stdout
                .lines()
                .filter_map(|l| l.trim().strip_prefix("- filename:"))
                .map(|f| f.trim().trim_matches('\''))
                .collect();
            assert!(!objects.is_empty(), "{name}: {}{}", map.stdout, map.stderr);
            for object in objects {
                assert!(
                    std::path::Path::new(object).is_file(),
                    "{name}: {object} is gone: {}",
                    map.stderr
                );
                assert!(
                    object.contains("/target/debug/obj/app/"),
                    "{name}: {object}"
                );
            }
        }
    }
}

/// On Windows a link and an archive whose arguments pass the 32,767
/// characters a command line holds still build: they go through a
/// response file, read by each compiler's tools, here under a directory
/// whose name holds a space and characters outside ASCII
/// (`docs/en/specs/build.md`, "Response files").
///
/// Mutation: pass the arguments on the command line; the link fails with
/// os error 206 and this test fails.
#[test]
#[cfg(windows)]
fn a_link_and_an_archive_past_the_command_line_limit_build() {
    const COUNT: usize = 320;
    let dir = "src/game_engine_subsystem_rendering_pipeline_components";
    let source =
        |i: usize| format!("{dir}/very_long_translation_unit_name_for_render_component_{i}.cpp");
    let last = COUNT - 1;
    let main = format!(
        "#include <cstdio>\nint f_{last}();\nint main() {{ std::printf(\"%d\\n\", f_{last}()); }}\n"
    );
    for (name, compiler) in COMPILERS.into_iter().chain([("gcc", Compiler::Gcc)]) {
        if !here(compiler) {
            continue;
        }
        for library in ["", "[lib]\nkind = \"static\"\n"] {
            let mut project = Project::new()
                .file("日本 語/Cuno.toml", &format!("{MANIFEST}{library}"))
                .file("日本 語/src/main.cpp", &main);
            for i in 0..COUNT {
                project = project.file(
                    &format!("日本 語/{}", source(i)),
                    &format!("int f_{i}() {{ return {i}; }}\n"),
                );
            }
            let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_cuno"));
            cmd.args(["run", "-q", "--compiler", name])
                .current_dir(project.path().join("日本 語"));
            let run = project.run_command(cmd);
            assert_eq!(run.code, Some(0), "{name} {library:?}: {}", run.stderr);
            assert_eq!(printed(&run), format!("{last}\n"), "{name} {library:?}");
        }
    }
}

/// A custom profile takes what it inherits, its parent's
/// `[profile.<parent>.build]` included, adds its own, and builds in
/// `target/<name>/`; `dev` and `release` are untouched by it
/// (`docs/en/specs/build.md`, "Profiles").
///
/// Mutations:
/// - drop the parent's `[profile.<parent>.build]`
/// - drop the parent's `debug-assertions`
/// - drop the profile's own define
/// - build into the parent's directory
///
/// Each of these makes this test fail.
#[test]
fn a_custom_profile_inherits_its_parent_and_builds_apart() {
    let project = Project::new()
        .file(
            "Cuno.toml",
            &format!(
                "{MANIFEST}\n[profile.release]\ndebug-assertions = true\n\n[profile.release.build]\ndefines = [\"FROM_RELEASE\"]\n\n[profile.profiling]\ninherits = \"release\"\n\n[profile.profiling.build]\ndefines = [\"PROFILING\"]\n"
            ),
        )
        .file(
            "src/main.cpp",
            "#include <cstdio>\n\
             #ifdef NDEBUG\nconst int ndebug = 1;\n#else\nconst int ndebug = 0;\n#endif\n\
             #ifdef FROM_RELEASE\nconst int release = 1;\n#else\nconst int release = 0;\n#endif\n\
             #ifdef PROFILING\nconst int profiling = 1;\n#else\nconst int profiling = 0;\n#endif\n\
             int main() { std::printf(\"ndebug=%d release=%d profiling=%d\\n\", ndebug, release, profiling); }\n",
        );
    for (args, printed) in [
        (
            &["run", "--profile", "profiling"][..],
            "ndebug=0 release=1 profiling=1\n",
        ),
        (
            &["run", "--release"][..],
            "ndebug=0 release=1 profiling=0\n",
        ),
        (&["run"][..], "ndebug=0 release=0 profiling=0\n"),
    ] {
        let run = project.cuno(args);
        assert_eq!(run.code, Some(0), "{args:?}: {}", run.stderr);
        assert_eq!(run.stdout.replace("\r\n", "\n"), printed, "{args:?}");
        if args.contains(&"profiling") {
            assert!(
                run.stderr.contains("Finished `profiling` profile"),
                "{}",
                run.stderr
            );
            assert!(project.path().join("target/profiling").is_dir());
            assert!(!project.path().join("target/release").exists());
        }
    }
}

/// A project under a directory holding `%` builds with clang and
/// clang-cl, whose LLVM linker and archiver cannot write a path holding
/// it: their outputs are named from the project root, below the `%`
/// (`docs/en/specs/toolchain.md`, "Linker").
///
/// Mutation: pass the Clangs' outputs absolute; this test fails.
#[test]
#[cfg(windows)]
fn a_project_under_a_percent_directory_builds_with_the_clangs() {
    for (name, compiler) in [("clang", Compiler::Clang), ("clang-cl", Compiler::ClangCl)] {
        if !here(compiler) {
            continue;
        }
        let p = Project::new()
            .file(
                "dir%dx/app/Cuno.toml",
                "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[lib]\n",
            )
            .file("dir%dx/app/src/a.cpp", "int a() { return 3; }\n")
            .file(
                "dir%dx/app/src/main.cpp",
                "#include <cstdio>\nint a();\nint main() { std::printf(\"%d\\n\", a()); }\n",
            );
        let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_cuno"));
        cmd.args(["run", "-q", "--compiler", name])
            .current_dir(p.path().join("dir%dx/app"));
        let run = p.run_command(cmd);
        assert_eq!(run.code, Some(0), "{name}: {}", run.stderr);
        assert_eq!(run.stdout.replace("\r\n", "\n"), "3\n", "{name}");
    }
}

/// With the Clangs, an output directory holding `%`, inside the project or
/// outside it, is refused before anything compiles, exit 3, naming what
/// would be written, as LLVM's linker could not write into it; MSVC builds
/// it. A `%` in an executable's own name is written, and a build that links
/// nothing (`cuno check`, a header-only library) is not refused
/// (`docs/en/specs/toolchain.md`, "Linker").
///
/// Mutations:
/// - let a `%` directory through to the link
/// - refuse a `%` in a file's name
/// - refuse a build that links nothing
/// - refuse for MSVC
/// - leave clang-cl out
///
/// Each of these makes this test fail.
#[test]
#[cfg(windows)]
fn an_output_directory_holding_percent_is_refused_for_the_clangs() {
    let help = "help: build into a directory whose path has no `%` (--target-dir, CUNO_TARGET_DIR or [build] target-dir), or build with msvc\n";
    for (name, compiler) in [
        ("clang", Compiler::Clang),
        ("clang-cl", Compiler::ClangCl),
        ("msvc", Compiler::Msvc),
    ] {
        if !here(compiler) {
            continue;
        }
        let p = package("");
        let outside = p.path().parent().unwrap().join(format!("o%{name}"));
        let outside_arg = outside.to_string_lossy().into_owned();
        for dir in ["out%x", outside_arg.as_str()] {
            let run = p.cuno(&["build", "--compiler", name, "--target-dir", dir]);
            if name == "msvc" {
                assert_eq!(run.code, Some(0), "{name} {dir}: {}", run.stderr);
                continue;
            }
            assert_eq!(run.code, Some(3), "{name} {dir}: {}", run.stderr);
            assert!(
                run.stderr
                    .starts_with(&format!("error: the build would write {dir}\\")),
                "{name} {dir}: {}",
                run.stderr
            );
            assert!(run.stderr.ends_with(help), "{name}: {}", run.stderr);
            assert!(!run.stderr.contains("Compiling"), "{name}");
        }
        let _ = std::fs::remove_dir_all(&outside);

        let check = p.cuno(&["check", "--compiler", name, "--target-dir", "out%c"]);
        assert_eq!(check.code, Some(0), "{name}: {}", check.stderr);

        let header_only = Project::new()
            .file(
                "Cuno.toml",
                "[package]\nname = \"ho\"\nversion = \"0.1.0\"\n\n[lib]\nkind = \"header-only\"\n",
            )
            .file("include/ho.h", "int ho();\n");
        let run = header_only.cuno(&["build", "--compiler", name, "--target-dir", "out%h"]);
        assert_eq!(run.code, Some(0), "{name}: {}", run.stderr);

        let named = package("").file("src/bin/t%y.c", "int main(void) { return 0; }\n");
        let run = named.cuno(&["build", "--compiler", name]);
        assert_eq!(run.code, Some(0), "{name}: {}", run.stderr);
        assert!(
            named.path().join("target/debug/t%y.exe").is_file(),
            "{name}"
        );
    }
}

/// A C++20 module interface in a package stops `cuno build`, `cuno check`
/// and `cuno lint` with exit code 3 and a message naming it, before
/// anything is compiled (`docs/en/specs/project-layout.md`, "Target
/// files"; #1124).
///
/// Mutation: keep dropping module interfaces in the source walk, or give
/// the error another exit class; this test fails.
#[test]
fn a_module_interface_stops_the_build_before_anything_compiles() {
    let project = Project::new()
        .file(
            "Cuno.toml",
            "[package]\nname = \"modapp\"\nversion = \"0.1.0\"\n",
        )
        .file("src/main.cpp", "import greet;\nint main() { return 0; }\n")
        .file("src/greet.ixx", "export module greet;\n");
    for command in ["build", "check", "lint"] {
        let run = project.cuno(&[command]);
        assert_eq!(run.code, Some(3), "{command}: {}", run.stderr);
        assert!(
            run.stderr.contains(
                "error: `src/greet.ixx` in `modapp` is a C++20 module interface, which cuno does not build yet"
            ),
            "{command}: {}",
            run.stderr
        );
        assert!(
            !run.stderr.contains("Compiling"),
            "{command}: {}",
            run.stderr
        );
    }
    assert!(!project.path().join("target/debug/obj").exists());
}

/// In a workspace, a member holding a module interface stops `cuno run` with
/// its error, rather than being taken for a member without a program, so
/// that the other member's program does not run (#1124 review).
///
/// Mutation: drop a member whose sources cannot be classified from the
/// ones `cuno run` chooses among; this test fails.
#[test]
fn cuno_run_in_a_workspace_stops_on_a_member_s_module_interface() {
    let run = support::workspace_of(&[("a", ""), ("b", "")], "")
        .file("b/src/m.ixx", "export module m;\n")
        .cuno(&["run"]);
    assert_eq!(run.code, Some(3), "{}", run.stderr);
    assert!(
        run.stderr
            .contains("`src/m.ixx` in `b` is a C++20 module interface"),
        "{}",
        run.stderr
    );
    assert!(!run.stderr.contains("Running"), "{}", run.stderr);
}

/// A dependency's module interface in `src/` is warned about, naming the
/// dependency, and not built; the dependency's `tests/` is not looked at
/// for one, and the build goes on (`docs/en/specs/project-layout.md`,
/// "Target files").
///
/// Mutations, each failing this test:
/// - refuse a dependency's module interface as the package's own
/// - look in a dependency's `tests/` too
/// - leave the warning unshown, or without the dependency's name
#[test]
fn a_dependency_s_module_interface_is_warned_about_and_skipped() {
    let run = Project::new()
        .file(
            "Cuno.toml",
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\nlibx = { path = \"libx\" }\n",
        )
        .file("src/main.cpp", "int lib();\nint main() { return lib(); }\n")
        .file(
            "libx/Cuno.toml",
            "[package]\nname = \"libx\"\nversion = \"0.1.0\"\n\n[lib]\n",
        )
        .file("libx/src/lib.cpp", "int lib() { return 0; }\n")
        .file("libx/src/wrap.cppm", "export module wrap;\n")
        .file("libx/tests/t.ixx", "export module t;\n")
        .cuno(&["run"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(
        run.stderr.contains(
            "warning: `src/wrap.cppm` in `libx` is not built: it is a C++20 module interface"
        ),
        "{}",
        run.stderr
    );
    assert!(!run.stderr.contains("t.ixx"), "{}", run.stderr);
}

/// A module interface the package's own rule makes stops the build before
/// anything runs, as one in `src/` does (`docs/en/specs/project-layout.md`,
/// "Target files").
///
/// The error is shown once with any profile: compile_commands.json, which
/// is described with the dev profile, refuses the same file in the dev
/// directory, and that is not repeated as a warning.
///
/// Mutations, each failing this test:
/// - leave out the check of what the rules make (the importer's compile
///   fails instead, with exit code 1)
/// - compare compile_commands.json's error with the build's as text alone
#[test]
fn a_module_interface_a_rule_makes_stops_the_build() {
    let project = Project::new()
        .file(
            "Cuno.toml",
            "[package]\nname = \"rg\"\nversion = \"0.1.0\"\n\n\
             [[build.rule]]\ninputs = [\"mods/*.txt\"]\n\
             command = [\"cmake\", \"-E\", \"copy\", \"{in}\", \"{out}\"]\n\
             outputs = [\"{stem}.ixx\"]\n",
        )
        .file("mods/greet.txt", "export module greet;\n")
        .file("src/main.cpp", "import greet;\nint main() { return 0; }\n");
    for args in [&["build"][..], &["build", "--release"]] {
        let run = project.cuno(args);
        assert_eq!(run.code, Some(3), "{args:?}: {}", run.stderr);
        assert_eq!(
            run.stderr
                .matches("greet.ixx` in `rg` is a C++20 module interface")
                .count(),
            1,
            "{args:?}: {}",
            run.stderr
        );
        assert!(
            !run.stderr.contains("could not write compile_commands.json"),
            "{args:?}: {}",
            run.stderr
        );
    }
}

/// The build's steps run below normal, but the program `cuno run` starts
/// runs at normal priority, so a game or a benchmark is not slowed by the
/// user's other work (`docs/en/specs/build.md`, "Parallelism and
/// priority").
///
/// Mutation: start the program `cuno run` runs at the build's priority;
/// this test fails.
#[test]
#[cfg(windows)]
fn the_program_cuno_run_starts_runs_at_normal_priority() {
    cuno_core::priority::raise_to_normal_for_tests();
    if !here(Compiler::Msvc) {
        return;
    }
    let run = Project::new()
        .file(
            "Cuno.toml",
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n",
        )
        .file(
            "src/main.c",
            "#include <stdio.h>\n#include <windows.h>\n\
             int main(void) { printf(\"%lu\\n\", GetPriorityClass(GetCurrentProcess())); return 0; }\n",
        )
        .cuno(&["-q", "run", "--compiler", "msvc"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    // NORMAL_PRIORITY_CLASS.
    assert_eq!(run.stdout.trim(), "32");
}

/// On Windows a build step, and what it starts, ends when cuno is killed,
/// so it cannot keep its output open against the next build or write it
/// later (`docs/en/specs/build.md`, "Parallelism and priority"; #1122).
/// The step is a rule whose command starts a second program, which writes
/// its process id and sleeps; the test checks that it runs, kills cuno, and
/// checks that it has ended.
///
/// Mutations, each failing this test:
/// - leave out `EndsWithCuno` in the engine's spawn
/// - give the job no `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`
/// - let what a step starts leave the job (`JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK`)
#[test]
#[cfg(windows)]
fn a_step_ends_when_cuno_is_killed() {
    let project = Project::new()
        .file(
            "Cuno.toml",
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n\
             [[build.rule]]\ninputs = [\"data/*.txt\"]\n\
             command = [\"powershell\", \"-NoProfile\", \"-Command\", \
             \"Start-Process powershell -NoNewWindow -Wait -ArgumentList '-NoProfile','-Command','$PID | Out-File -Encoding ascii step.pid; Start-Sleep 60'\"]\n\
             outputs = [\"{stem}.out\"]\n",
        )
        .file("data/a.txt", "x")
        .file("src/main.c", "int main(void) { return 0; }\n");
    let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_cuno"));
    command
        .arg("build")
        .current_dir(project.path())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    support::hermetic(&mut command, std::env::vars_os().map(|(name, _)| name));
    command.env("CUNO_HOME", project.home());
    let mut cuno = command.spawn().expect("cuno should start");
    let file = project.path().join("step.pid");
    let started = std::time::Instant::now();
    let pid = loop {
        if let Some(pid) = std::fs::read_to_string(&file)
            .ok()
            .and_then(|text| text.trim().parse::<u32>().ok())
        {
            break pid;
        }
        assert!(
            started.elapsed() < std::time::Duration::from_secs(60),
            "the step did not start"
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    };
    assert!(alive(pid), "the step is not running before cuno is killed");
    cuno.kill().unwrap();
    let _ = cuno.wait();
    let killed = std::time::Instant::now();
    while alive(pid) && killed.elapsed() < std::time::Duration::from_secs(10) {
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    let left = alive(pid);
    if left {
        let _ = std::process::Command::new("taskkill")
            .args(["/F", "/PID", &pid.to_string()])
            .output();
    }
    assert!(!left, "the step was left running after cuno was killed");
}

/// A program a step starts and leaves running keeps running after a build
/// that ends normally, as a compiler's PDB server or cache server that
/// other builds share must (`docs/en/specs/build.md`, "Parallelism and
/// priority"; #1122). The rule's command starts a sleeper that writes its
/// process id, and returns.
///
/// Mutation: close a step's job without taking off its kill-on-close
/// limit first, or hold one job for the whole run; this test fails.
#[test]
#[cfg(windows)]
fn what_a_step_leaves_running_outlives_a_build_that_ends_normally() {
    let project = Project::new()
        .file(
            "Cuno.toml",
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n\
             [[build.rule]]\ninputs = [\"data/*.txt\"]\n\
             command = [\"powershell\", \"-NoProfile\", \"-Command\", \
             \"Start-Process -WindowStyle Hidden powershell -ArgumentList '-NoProfile','-Command','$PID | Out-File -Encoding ascii helper.pid; Start-Sleep 60'; \
             'x' | Out-File {out}\"]\n\
             outputs = [\"{stem}.out\"]\n",
        )
        .file("data/a.txt", "x")
        .file("src/main.c", "int main(void) { return 0; }\n");
    let run = project.cuno(&["build"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let file = project.path().join("helper.pid");
    let started = std::time::Instant::now();
    let pid = loop {
        if let Some(pid) = std::fs::read_to_string(&file)
            .ok()
            .and_then(|text| text.trim().parse::<u32>().ok())
        {
            break pid;
        }
        assert!(
            started.elapsed() < std::time::Duration::from_secs(60),
            "the helper did not start"
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    };
    // cuno has exited: a job it held closed with it.
    std::thread::sleep(std::time::Duration::from_millis(500));
    let left = alive(pid);
    let _ = std::process::Command::new("taskkill")
        .args(["/F", "/PID", &pid.to_string()])
        .output();
    assert!(left, "the helper the step left running was ended with cuno");
}

/// The program `cuno run` starts is not tied to cuno: it keeps running when
/// cuno is killed, as it did before (`docs/en/specs/build.md`,
/// "Parallelism and priority").
///
/// Mutation: tie the program `cuno run` starts to cuno; this test fails.
#[test]
#[cfg(windows)]
fn the_program_cuno_run_starts_is_not_ended_with_cuno() {
    if !here(Compiler::Msvc) {
        return;
    }
    let project = Project::new()
        .file(
            "Cuno.toml",
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n",
        )
        .file(
            "src/main.c",
            "#include <stdio.h>\n#include <windows.h>\n\
             int main(void) { FILE *f = fopen(\"run.pid\", \"w\"); \
             fprintf(f, \"%lu\", GetCurrentProcessId()); fclose(f); Sleep(60000); return 0; }\n",
        );
    let built = project.cuno(&["build", "--compiler", "msvc"]);
    assert_eq!(built.code, Some(0), "{}", built.stderr);
    let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_cuno"));
    command
        .args(["run", "--compiler", "msvc"])
        .current_dir(project.path())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    support::hermetic(&mut command, std::env::vars_os().map(|(name, _)| name));
    command.env("CUNO_HOME", project.home());
    let mut cuno = command.spawn().expect("cuno should start");
    let file = project.path().join("run.pid");
    let started = std::time::Instant::now();
    let pid = loop {
        if let Some(pid) = std::fs::read_to_string(&file)
            .ok()
            .and_then(|text| text.trim().parse::<u32>().ok())
        {
            break pid;
        }
        assert!(
            started.elapsed() < std::time::Duration::from_secs(60),
            "the program did not start"
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    };
    assert!(
        alive(pid),
        "the program is not running before cuno is killed"
    );
    cuno.kill().unwrap();
    let _ = cuno.wait();
    std::thread::sleep(std::time::Duration::from_millis(1000));
    let left = alive(pid);
    let _ = std::process::Command::new("taskkill")
        .args(["/F", "/PID", &pid.to_string()])
        .output();
    assert!(left, "the program cuno run started was ended with cuno");
}

/// Whether a process with `pid` is running, by `tasklist`, whose output
/// must name it to say so.
#[cfg(windows)]
fn alive(pid: u32) -> bool {
    let list = std::process::Command::new("tasklist")
        .args(["/FI", &format!("PID eq {pid}"), "/NH", "/FO", "CSV"])
        .output()
        .unwrap();
    assert!(list.status.success(), "tasklist failed");
    String::from_utf8_lossy(&list.stdout).contains(&format!("\"{pid}\""))
}

/// An MSVC dev build links its executable incrementally, beside a `.ilk`,
/// and a `kind = "shared"` package's DLL in full, with its own `.ilk` name,
/// so the DLL's link neither shares nor deletes the executable's: the
/// `.ilk` is still there after each rebuild, and the linker prints nothing
/// (`docs/en/specs/build.md`, "Incremental linking").
///
/// Mutations run, each making this test fail:
/// - give the executable's link `/INCREMENTAL:NO` (no `.ilk`)
/// - drop the DLL's `/ILK:` (its link deletes the executable's `.ilk`
///   whenever it finishes after it; the builds run several times so that
///   it does)
#[test]
#[cfg(windows)]
fn an_msvc_dev_build_links_its_executable_incrementally_and_its_dll_in_full() {
    if !here(Compiler::Msvc) {
        return;
    }
    let project = Project::new()
        .file(
            "Cuno.toml",
            "[package]\nname = \"shr\"\nversion = \"0.1.0\"\n\n[lib]\nkind = \"shared\"\n",
        )
        .file(
            "include/shr/shr.h",
            "#pragma once\nSHR_API int area(int a);\n",
        )
        .file(
            "src/shr.cpp",
            "#include <shr/shr.h>\nint area(int a) { return a * 2; }\n",
        )
        .file(
            "src/main.cpp",
            "#include <shr/shr.h>\nint main() { return area(3) == 6 ? 0 : 1; }\n",
        );
    let first = project.cuno(&["build", "--compiler", "msvc"]);
    assert_eq!(first.code, Some(0), "{}", first.stderr);
    let debug = project.path().join("target/debug");
    assert!(debug.join("shr.ilk").is_file(), "the executable's .ilk");
    for times in 3..9 {
        let source = project.path().join("src/shr.cpp");
        std::fs::write(
            &source,
            format!("#include <shr/shr.h>\nint area(int a) {{ return a * {times}; }}\n"),
        )
        .unwrap();
        // Dated back past the settle window, so the build sees the edit.
        std::fs::File::options()
            .write(true)
            .open(&source)
            .unwrap()
            .set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(3))
            .unwrap();
        let again = project.cuno(&["build", "--compiler", "msvc"]);
        assert_eq!(again.code, Some(0), "{}", again.stderr);
        assert!(!again.stderr.contains("LINK"), "{}", again.stderr);
        assert!(debug.join("shr.ilk").is_file(), "the executable's .ilk");
    }
}

/// Replaces `source` with `text` and dates it back past the settle window,
/// so the next build sees the edit at once and builds follow each other
/// within a second or two.
fn edit_now(source: &std::path::Path, text: &str) {
    std::fs::write(source, text).unwrap();
    std::fs::File::options()
        .write(true)
        .open(source)
        .unwrap()
        .set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(3))
        .unwrap();
}

/// A path dependency edited and rebuilt again and again, as fast as the
/// builds go, reaches the program every time on MSVC. link.exe tells a
/// library member's change by a time to the second, so cuno removes the
/// `.ilk` when a library changed and the link is a full one
/// (`docs/en/specs/build.md`, "Incremental linking").
///
/// Mutation: never remove the `.ilk`; this test fails (six of eight
/// builds were stale by hand). The builds must follow within the same
/// second for the mutation to show, which a slow machine may not do.
#[test]
#[cfg(windows)]
fn a_path_dependency_rebuilt_in_quick_succession_reaches_the_program_on_msvc() {
    if !here(Compiler::Msvc) {
        return;
    }
    let project = Project::new()
        .file(
            "Cuno.toml",
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\nlib = { path = \"lib\" }\n",
        )
        .file(
            "lib/Cuno.toml",
            "[package]\nname = \"lib\"\nversion = \"0.1.0\"\n\n[lib]\n",
        )
        .file("lib/include/lib.h", "#pragma once\nint two();\n")
        .file("lib/src/two.cpp", "int two() { return 0; }\n")
        .file(
            "src/main.cpp",
            "#include <cstdio>\n#include <lib.h>\nint main() { std::printf(\"%d\\n\", two()); }\n",
        );
    let first = project.cuno(&["build", "--compiler", "msvc"]);
    assert_eq!(first.code, Some(0), "{}", first.stderr);
    let program = project.path().join("target/debug/app.exe");
    let source = project.path().join("lib/src/two.cpp");
    for value in 1..=8 {
        edit_now(&source, &format!("int two() {{ return {value}; }}\n"));
        let build = project.cuno(&["build", "--compiler", "msvc"]);
        assert_eq!(build.code, Some(0), "{}", build.stderr);
        let run = project.run(&program, &[]);
        assert_eq!(run.stdout.trim(), value.to_string(), "edit {value}");
    }
}

/// A library of `links` found in `lib-dirs`, rebuilt outside the project
/// again and again, reaches the program every time on MSVC: cuno sees its
/// content change wherever it was built (`docs/en/specs/build.md`,
/// "Incremental linking").
///
/// Mutation: never remove the `.ilk`; this test fails (eight of ten were
/// stale by hand). As above, it needs builds within the same second.
#[test]
#[cfg(windows)]
fn a_prebuilt_library_rebuilt_in_quick_succession_reaches_the_program_on_msvc() {
    if !here(Compiler::Msvc) {
        return;
    }
    let maker = Project::new()
        .file(
            "Cuno.toml",
            "[package]\nname = \"pre\"\nversion = \"0.1.0\"\n\n[lib]\n",
        )
        .file("include/pre.h", "#pragma once\nint pvalue();\n")
        .file("src/pre.cpp", "int pvalue() { return 0; }\n");
    let project = Project::new()
        .file(
            "Cuno.toml",
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[build]\nlib-dirs = [\"prebuilt\"]\nlinks = [\"pre\"]\n",
        )
        .file(
            "src/main.cpp",
            "#include <cstdio>\nint pvalue();\nint main() { std::printf(\"%d\\n\", pvalue()); }\n",
        );
    let prebuilt = project.path().join("prebuilt");
    std::fs::create_dir_all(&prebuilt).unwrap();
    let make = |value: i32| {
        edit_now(
            &maker.path().join("src/pre.cpp"),
            &format!("int pvalue() {{ return {value}; }}\n"),
        );
        let made = maker.cuno(&["build", "--compiler", "msvc"]);
        assert_eq!(made.code, Some(0), "{}", made.stderr);
        std::fs::copy(
            maker.path().join("target/debug/lib/pre.lib"),
            prebuilt.join("pre.lib"),
        )
        .unwrap();
    };
    make(0);
    let first = project.cuno(&["build", "--compiler", "msvc"]);
    assert_eq!(first.code, Some(0), "{}", first.stderr);
    let program = project.path().join("target/debug/app.exe");
    for value in 1..=8 {
        make(value);
        let build = project.cuno(&["build", "--compiler", "msvc"]);
        assert_eq!(build.code, Some(0), "{}", build.stderr);
        let run = project.run(&program, &[]);
        assert_eq!(run.stdout.trim(), value.to_string(), "rebuild {value}");
    }
}

/// On Linux and macOS, a build step and what it started end when cuno is
/// sent `SIGTERM`, as an IDE's stop button sends it; what a finished step
/// left running is not ended (`docs/en/specs/build.md`, "Parallelism and
/// priority"; #1171). The step is a rule whose command starts a second
/// program, which writes its process id and sleeps.
///
/// cuno leads its own process group here, as a shell runs it, so the
/// signal reaches the step's own children too.
///
/// Mutations, each failing this test:
/// - leave out passing `SIGTERM` on in cuno's handler
/// - signal the steps alone where cuno leads its group
#[test]
#[cfg(unix)]
fn a_step_ends_when_cuno_is_sent_sigterm() {
    let project = Project::new()
        .file(
            "Cuno.toml",
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n\
             [[build.rule]]\ninputs = [\"data/*.txt\"]\n\
             command = [\"sh\", \"-c\", \"sh -c 'echo $$ > step.pid; exec sleep 60'\"]\n\
             outputs = [\"{stem}.out\"]\n",
        )
        .file("data/a.txt", "x")
        .file("src/main.c", "int main(void) { return 0; }\n");
    let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_cuno"));
    command
        .arg("build")
        .current_dir(project.path())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    support::hermetic(&mut command, std::env::vars_os().map(|(name, _)| name));
    command.env("CUNO_HOME", project.home());
    // A group of its own that cuno leads, as a shell runs it; the signal is
    // sent to cuno alone, so nothing but cuno's own handling ends the step.
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let mut cuno = command.spawn().expect("cuno should start");
    let file = project.path().join("step.pid");
    let started = std::time::Instant::now();
    let pid = loop {
        if let Some(pid) = std::fs::read_to_string(&file)
            .ok()
            .and_then(|text| text.trim().parse::<i32>().ok())
        {
            break pid;
        }
        assert!(
            started.elapsed() < std::time::Duration::from_secs(60),
            "the step did not start"
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    };
    let alive = |pid: i32| {
        std::path::Path::new(&format!("/proc/{pid}")).exists()
            || std::process::Command::new("kill")
                .args(["-0", &pid.to_string()])
                .status()
                .is_ok_and(|s| s.success())
    };
    assert!(
        alive(pid),
        "the step is not running before cuno is sent SIGTERM"
    );
    std::process::Command::new("kill")
        .args(["-TERM", &cuno.id().to_string()])
        .status()
        .unwrap();
    let _ = cuno.wait();
    let ended = std::time::Instant::now();
    while alive(pid) && ended.elapsed() < std::time::Duration::from_secs(10) {
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    let left = alive(pid);
    if left {
        let _ = std::process::Command::new("kill")
            .args(["-9", &pid.to_string()])
            .status();
    }
    assert!(
        !left,
        "the step was left running after cuno was sent SIGTERM"
    );
}

/// On Linux and macOS too, a program a step starts and leaves running keeps
/// running after the build ends normally: nothing is signalled when a step
/// ends (`docs/en/specs/build.md`, "Parallelism and priority"). It holds the
/// behaviour rather than one line: ending only the step's own process when
/// it ends does not reach the program, which has another id.
#[test]
#[cfg(unix)]
fn what_a_step_leaves_running_outlives_a_build_on_unix() {
    let project = Project::new()
        .file(
            "Cuno.toml",
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n\
             [[build.rule]]\ninputs = [\"data/*.txt\"]\n\
             command = [\"sh\", \"-c\", \"sleep 60 > /dev/null 2>&1 < /dev/null & echo $! > helper.pid; : > {out}\"]\n\
             outputs = [\"{stem}.out\"]\n",
        )
        .file("data/a.txt", "x")
        .file("src/main.c", "int main(void) { return 0; }\n");
    let run = project.cuno(&["build"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let pid: i32 = std::fs::read_to_string(project.path().join("helper.pid"))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    std::thread::sleep(std::time::Duration::from_millis(500));
    let alive = std::process::Command::new("kill")
        .args(["-0", &pid.to_string()])
        .status()
        .is_ok_and(|s| s.success());
    let _ = std::process::Command::new("kill")
        .args(["-9", &pid.to_string()])
        .status();
    assert!(alive, "the helper the step left running was ended");
}

/// Where cuno does not lead its process group (a script runs it), the group
/// is its parent's and is not signalled: `SIGTERM` is passed on to the
/// steps alone (`docs/en/specs/build.md`, "Parallelism and priority").
///
/// Mutation: signal the steps only where cuno leads its group, or signal
/// the group whoever leads it (the test process would be ended with it);
/// this test fails.
#[test]
#[cfg(unix)]
fn a_step_ends_on_sigterm_where_cuno_does_not_lead_its_group() {
    let project = Project::new()
        .file(
            "Cuno.toml",
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n\
             [[build.rule]]\ninputs = [\"data/*.txt\"]\n\
             command = [\"sh\", \"-c\", \"echo $$ > step.pid; exec sleep 60\"]\n\
             outputs = [\"{stem}.out\"]\n",
        )
        .file("data/a.txt", "x")
        .file("src/main.c", "int main(void) { return 0; }\n");
    let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_cuno"));
    command
        .arg("build")
        .current_dir(project.path())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    support::hermetic(&mut command, std::env::vars_os().map(|(name, _)| name));
    command.env("CUNO_HOME", project.home());
    // In this test's own process group, which cuno does not lead.
    let mut cuno = command.spawn().expect("cuno should start");
    let file = project.path().join("step.pid");
    let started = std::time::Instant::now();
    let pid = loop {
        if let Some(pid) = std::fs::read_to_string(&file)
            .ok()
            .and_then(|text| text.trim().parse::<i32>().ok())
        {
            break pid;
        }
        assert!(
            started.elapsed() < std::time::Duration::from_secs(60),
            "the step did not start"
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    };
    let alive = |pid: i32| {
        std::process::Command::new("kill")
            .args(["-0", &pid.to_string()])
            .status()
            .is_ok_and(|s| s.success())
    };
    assert!(
        alive(pid),
        "the step is not running before cuno is sent SIGTERM"
    );
    std::process::Command::new("kill")
        .args(["-TERM", &cuno.id().to_string()])
        .status()
        .unwrap();
    let _ = cuno.wait();
    let ended = std::time::Instant::now();
    while alive(pid) && ended.elapsed() < std::time::Duration::from_secs(10) {
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    let left = alive(pid);
    if left {
        let _ = std::process::Command::new("kill")
            .args(["-9", &pid.to_string()])
            .status();
    }
    assert!(
        !left,
        "the step was left running after cuno was sent SIGTERM"
    );
}

/// The terminal's Ctrl+C, sent to cuno's process group, still reaches a
/// step and a Ninja inside it, which ends the jobs it started in groups of
/// their own: the steps stay in cuno's group (`docs/en/specs/build.md`,
/// "Parallelism and priority"; #1171 review). Skipped where no `ninja` is
/// on `PATH`.
///
/// Mutation: start each step in a process group of its own; this test
/// fails.
#[test]
#[cfg(unix)]
fn ctrl_c_ends_what_a_ninja_in_a_step_started() {
    if support::compilers::require_on_path("ninja").is_none() {
        return;
    }
    let project = Project::new()
        .file(
            "Cuno.toml",
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n\
             [[build.rule]]\ninputs = [\"data/*.txt\"]\n\
             command = [\"ninja\", \"-f\", \"job.ninja\"]\n\
             outputs = [\"{stem}.out\"]\n",
        )
        .file(
            "job.ninja",
            // `$$` in a Ninja file is a `$`; `$$$$` reaches the shell as `$$`.
            "rule sleep\n  command = sh -c 'echo $$$$ > job.pid; exec sleep 60'\nbuild never: sleep\n",
        )
        .file("data/a.txt", "x")
        .file("src/main.c", "int main(void) { return 0; }\n");
    let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_cuno"));
    command
        .arg("build")
        .current_dir(project.path())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    support::hermetic(&mut command, std::env::vars_os().map(|(name, _)| name));
    command.env("CUNO_HOME", project.home());
    // cuno leads its group, as a shell's foreground job does.
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let mut cuno = command.spawn().expect("cuno should start");
    let file = project.path().join("job.pid");
    let started = std::time::Instant::now();
    let pid = loop {
        if let Some(pid) = std::fs::read_to_string(&file)
            .ok()
            .and_then(|text| text.trim().parse::<i32>().ok())
        {
            break pid;
        }
        assert!(
            started.elapsed() < std::time::Duration::from_secs(60),
            "Ninja's job did not start"
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    };
    let alive = |pid: i32| {
        std::process::Command::new("kill")
            .args(["-0", &pid.to_string()])
            .status()
            .is_ok_and(|s| s.success())
    };
    assert!(alive(pid), "Ninja's job is not running before Ctrl+C");
    // As the terminal sends Ctrl+C: to the whole foreground group.
    std::process::Command::new("kill")
        .args(["-INT", "--", &format!("-{}", cuno.id())])
        .status()
        .unwrap();
    let _ = cuno.wait();
    let ended = std::time::Instant::now();
    while alive(pid) && ended.elapsed() < std::time::Duration::from_secs(10) {
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    let left = alive(pid);
    if left {
        let _ = std::process::Command::new("kill")
            .args(["-9", &pid.to_string()])
            .status();
    }
    assert!(!left, "what Ninja started was left running after Ctrl+C");
}
