//! Selection on Linux through the `cuno` command, with the GCC and Clang
//! the test support finds (`docs/en/specs/toolchain.md`, "Linux (M8)"):
//! `cuno check`, which compiles without linking, and `cuno doctor`. The
//! versions expected are read here from the compilers themselves, apart
//! from cuno's detection. Linking on Linux comes with #612, so nothing here
//! builds a program.
#![cfg(target_os = "linux")]

mod support;

use std::path::PathBuf;
use std::process::Command;

use support::compilers::{Compiler, Language, gcc_dir, require_driver};
use support::{Project, Run, assert_compiled_with};

/// A GCC and a Clang to select from, as the test support found them.
struct Here {
    /// `gcc`'s full path.
    gcc: PathBuf,
    /// What `gcc -dumpfullversion` prints.
    gcc_version: String,
    /// `clang`'s full path.
    clang: PathBuf,
    /// The `<n>.<n>.<n>` after `version` on `clang --version`'s first line.
    clang_version: String,
    /// `PATH` with GCC's and Clang's directories first, so cuno finds the
    /// copies the versions were read from.
    path: String,
}

/// What [`Here`] holds, or `None` when a compiler is missing and the test
/// is skipped.
fn here() -> Option<Here> {
    let stdout = |mut cmd: Command, arg: &str| {
        let out = cmd.arg(arg).output().expect("the compiler should start");
        assert!(out.status.success(), "{arg}: {out:?}");
        String::from_utf8(out.stdout).unwrap()
    };
    let gcc = require_driver(Compiler::Gcc, Language::C)?;
    let gcc_path = PathBuf::from(gcc.get_program());
    let gcc_version = stdout(gcc, "-dumpfullversion").trim().to_owned();
    let clang = require_driver(Compiler::Clang, Language::C)?;
    let clang_path = PathBuf::from(clang.get_program());
    let clang_dir = clang_path.parent().unwrap().to_owned();
    let banner = stdout(clang, "--version");
    let first = banner.lines().next().unwrap_or_default();
    let clang_version = first
        .split_whitespace()
        .skip_while(|word| *word != "version")
        .nth(1)
        .map(|word| {
            word.chars()
                .take_while(|c| c.is_ascii_digit() || *c == '.')
                .collect::<String>()
        })
        .unwrap_or_else(|| panic!("no version in {first:?}"));
    let process = std::env::var_os("PATH").unwrap_or_default();
    let path = std::env::join_paths(
        [gcc_dir().unwrap(), clang_dir]
            .into_iter()
            .chain(std::env::split_paths(&process)),
    )
    .unwrap()
    .into_string()
    .unwrap();
    Some(Here {
        gcc: gcc_path,
        gcc_version,
        clang: clang_path,
        clang_version,
        path,
    })
}

/// A C++ package, with `extra` added to its `Cuno.toml`.
fn package(extra: &str) -> Project {
    Project::new()
        .file(
            "Cuno.toml",
            &format!(
                "[package]\nname = \"app\"\nversion = \"0.1.0\"\ncxx-std = \"c++20\"\n{extra}"
            ),
        )
        .file(
            "src/main.cpp",
            "#include <cstdio>\nint main() { std::puts(\"hi\"); }\n",
        )
}

/// Runs cuno with `args` in `p`, with [`Here::path`] as `PATH`.
fn cuno(p: &Project, here: &Here, args: &[&str]) -> Run {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_cuno"));
    cmd.args(args);
    p.run_command_with(cmd, &[("PATH", &here.path)])
}

/// `cuno check` with no compiler named checks with GCC, by automatic
/// selection, and `--compiler clang` with Clang, each the version the
/// compiler itself reports; neither needs Visual Studio.
///
/// Mutation: give Linux another default than GCC, or ask a Linux GCC for
/// `_mingw.h` (it is then judged not to run); this test fails.
#[test]
fn check_selects_gcc_by_default_and_clang_when_asked() {
    let Some(here) = here() else { return };
    let p = package("");
    let run = cuno(&p, &here, &["check"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let line = format!("    Checking app v0.1.0 (gcc {})\n", here.gcc_version);
    assert!(run.stderr.starts_with(&line), "{}", run.stderr);
    assert_compiled_with(p.path(), Compiler::Gcc, "no compiler named");

    let run = cuno(&p, &here, &["check", "--compiler", "clang"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let line = format!("    Checking app v0.1.0 (clang {})\n", here.clang_version);
    assert!(run.stderr.starts_with(&line), "{}", run.stderr);
    assert_compiled_with(p.path(), Compiler::Clang, "--compiler clang");
}

/// `msvc` and `clang-cl` asked for on Linux are an error naming the
/// compiler (exit code 3), from `--compiler` and from `Cuno.toml` alike,
/// with GCC and Clang there to fall back to.
///
/// Mutation: fall back to GCC for `msvc` or `clang-cl`, or reword the
/// error or its help; this test fails.
#[test]
fn msvc_and_clang_cl_are_not_available() {
    let Some(here) = here() else { return };
    for name in ["msvc", "clang-cl"] {
        let expected =
            format!("error: `{name}` is not available on Linux\nhelp: use gcc or clang\n");
        cuno(&package(""), &here, &["check", "--compiler", name]).assert(3, "", &expected);
        let p = package(&format!("\n[toolchain]\ncompiler = \"{name}\"\n"));
        cuno(&p, &here, &["check"]).assert(3, "", &expected);
    }
}

/// `[toolchain.version] gcc` that the GCC found does not satisfy is an
/// error naming both (exit code 3); one it satisfies checks with it.
///
/// Mutation: skip `[toolchain.version]` for GCC; this test fails.
#[test]
fn a_gcc_version_requirement_is_held_to() {
    let Some(here) = here() else { return };
    let p = package("\n[toolchain.version]\ngcc = \">99\"\n");
    cuno(&p, &here, &["check"]).assert(
        3,
        "",
        &format!(
            "error: no gcc found satisfies >=10.0.0 (cuno's minimum) and >99 ([toolchain.version] gcc); found {}\n\
             help: install a gcc that satisfies it, or change [toolchain.version] gcc\n",
            here.gcc_version
        ),
    );
    let p = package(&format!(
        "\n[toolchain.version]\ngcc = \"={}\"\n",
        here.gcc_version
    ));
    let run = cuno(&p, &here, &["check"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
}

/// `cuno doctor` on Linux selects GCC with nothing named and names Clang
/// as the other compiler, and with `--compiler clang` the reverse, each
/// with its version and nothing of Windows: no Visual Studio, Windows SDK
/// or standard library lines, and no msvc or clang-cl. clang-format and
/// clang-tidy, which this machine may not have, are left out of what is
/// compared.
///
/// Mutation: give msvc or clang-cl an `Info` line on Linux, or report a
/// Windows SDK or an MSVC toolset there; this test fails.
#[test]
fn doctor_names_gcc_and_clang_and_nothing_of_windows() {
    let Some(here) = here() else { return };
    for (args, selected, path, other) in [
        (
            &["doctor"][..],
            format!("gcc {} (automatic selection)", here.gcc_version),
            here.gcc.display().to_string(),
            format!("clang {}", here.clang_version),
        ),
        (
            &["doctor", "--compiler", "clang"][..],
            format!("clang {} (--compiler)", here.clang_version),
            here.clang.display().to_string(),
            format!("gcc {}", here.gcc_version),
        ),
    ] {
        let run = cuno(&package(""), &here, args);
        let shown: Vec<&str> = run
            .stderr
            .lines()
            .filter(|l| !l.contains("clang-format") && !l.contains("clang-tidy"))
            .filter(|l| !l.starts_with("    Finished "))
            .collect();
        assert_eq!(
            shown,
            [
                format!("    Selected {selected}"),
                format!("             {path}"),
                format!("        Info {other} (not selected)"),
            ],
            "{args:?}:\n{}",
            run.stderr
        );
        assert!(
            run.stderr
                .lines()
                .last()
                .unwrap()
                .starts_with("    Finished "),
            "{}",
            run.stderr
        );
    }
}
