//! Selection on Linux through the `cuno` command, with the GCC and Clang
//! the test support finds (`docs/en/specs/toolchain.md`, "Linux (M8)"):
//! `cuno check`, `cuno doctor`, and building and running a plain program.
//! The versions expected are read here from the compilers themselves,
//! apart from cuno's detection.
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

/// `cuno build` and `cuno run` of a plain program work with GCC and with
/// Clang, in both profiles: the link line is Linux's, with no Windows
/// subsystem, lld or lld-link syntax (`docs/en/specs/build.md`,
/// "Linking"). The program built is run directly too.
///
/// Mutation: add `-mconsole` back to a Linux GCC link, or `-fuse-ld=lld`
/// to a Linux Clang link (Ubuntu's Clang has no lld); this test fails.
#[test]
fn a_plain_program_builds_and_runs_with_gcc_and_clang() {
    let Some(here) = here() else { return };
    for name in ["gcc", "clang"] {
        for profile in [&[][..], &["--release"][..]] {
            let p = package("");
            let build = cuno(
                &p,
                &here,
                &[&["-q", "build", "--compiler", name][..], profile].concat(),
            );
            assert_eq!(build.code, Some(0), "{name} {profile:?}: {}", build.stderr);
            let run = cuno(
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
            let direct = Command::new(p.path().join("target").join(dir).join("app"))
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
/// Mutation: return 1 for a signal, drop the error line or the name, or
/// give an unnamed signal a name; this test fails.
#[test]
fn run_reports_a_signal_and_exits_128_plus_its_number() {
    let Some(here) = here() else { return };
    for name in ["gcc", "clang"] {
        for (signal, code, said) in [
            ("SIGSEGV", 139, "signal 11 (SIGSEGV)"),
            ("SIGUSR1", 138, "signal 10"),
        ] {
            let p = package("").file(
                "src/main.cpp",
                &format!("#include <csignal>\nint main() {{ std::raise({signal}); }}\n"),
            );
            let run = cuno(&p, &here, &["-q", "run", "--compiler", name]);
            let expected = format!("error: `target/debug/app` was killed by {said}\n");
            assert_eq!(
                (run.code, run.stdout.as_str(), run.stderr.as_str()),
                (Some(code), "", expected.as_str()),
                "{name} {signal}"
            );
        }
    }
}

/// A Clang compile on Linux names no `-fms-runtime-lib`, which Clang there
/// reports as unused, so warnings as errors pass, whichever `runtime`
/// (`docs/en/specs/build.md`, "Compiling").
///
/// Mutation: give a Linux Clang compile `-fms-runtime-lib=dll` (or
/// `=static`) again; this test fails.
#[test]
fn clang_builds_with_warnings_as_errors() {
    let Some(here) = here() else { return };
    for runtime in ["dynamic", "static"] {
        let p = package(&format!(
            "\n[build]\nwarnings = \"pedantic\"\nwarnings-as-errors = true\nruntime = \"{runtime}\"\n"
        ));
        let run = cuno(&p, &here, &["-q", "run", "--compiler", "clang"]);
        assert_eq!(run.code, Some(0), "{runtime}: {}", run.stderr);
        let commands = std::fs::read_to_string(p.path().join("compile_commands.json")).unwrap();
        assert!(!commands.contains("-fms-runtime-lib"), "{commands}");
    }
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

/// `cuno toolchain list` on Linux lists msvc and clang-cl as not usable
/// there, with why, rather than not found or left out, and GCC as the
/// compiler automatic selection takes.
///
/// Mutation: in `survey`, map `NotAvailable` to dropping the row; this
/// test fails.
#[test]
fn toolchain_list_says_msvc_and_clang_cl_are_not_available() {
    let Some(here) = here() else { return };
    let run = cuno(&package(""), &here, &["toolchain", "list"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let row = |name: &str| {
        run.stdout
            .lines()
            .find(|l| l.split_whitespace().next() == Some(name))
            .unwrap_or_else(|| panic!("no {name} row:\n{}", run.stdout))
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    };
    for name in ["msvc", "clang-cl"] {
        assert_eq!(
            row(name),
            format!("{name} not usable: `{name}` is not available on Linux")
        );
    }
    assert_eq!(
        row("gcc"),
        format!(
            "gcc {} {} (selected: automatic selection)",
            here.gcc_version,
            here.gcc.display()
        )
    );
}

/// Naming msvc is not selecting it: `cuno toolchain default msvc` on
/// Linux writes it and warns that it is not available here (exit code 0),
/// and `cuno new --compiler msvc` writes it into the new `Cuno.toml`, so
/// that a configuration shared with Windows can be written on Linux.
///
/// Mutation: make `cuno toolchain default` refuse a compiler not
/// available here (`return Err(...)` instead of the warning); this test
/// fails.
#[test]
fn msvc_can_be_named_on_linux() {
    let Some(here) = here() else { return };
    let p = package("");
    cuno(&p, &here, &["toolchain", "default", "msvc"]).assert(
        0,
        "",
        &format!(
            "     Updated [toolchain] compiler = \"msvc\" in {}\n\
             warning: `msvc` is not available on Linux\n\
             help: use gcc or clang\n",
            p.home().join("config.toml").display()
        ),
    );
    let config = std::fs::read_to_string(p.home().join("config.toml")).unwrap();
    assert!(config.contains("compiler = \"msvc\""), "{config}");

    let run = cuno(&p, &here, &["new", "x", "--compiler", "msvc"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let manifest = std::fs::read_to_string(p.path().join("x").join("Cuno.toml")).unwrap();
    assert!(
        manifest.contains("[toolchain]\ncompiler = \"msvc\"\n"),
        "{manifest}"
    );
}

/// `cuno doctor --compiler msvc` on Linux reports msvc as a problem with
/// its help (exit code 1, as for every problem doctor finds), and has
/// `Info` lines for gcc and clang only. clang-format and clang-tidy, which
/// this machine may not have, are left out of what is compared.
///
/// Mutation: give msvc or clang-cl an `Info` line on Linux (drop the
/// `builds_for` filter in `doctor`); this test fails.
#[test]
fn doctor_reports_msvc_as_not_available() {
    let Some(here) = here() else { return };
    let run = cuno(&package(""), &here, &["doctor", "--compiler", "msvc"]);
    assert_eq!(run.code, Some(1), "{}", run.stderr);
    let mut skip_help = false;
    let shown: Vec<&str> = run
        .stderr
        .lines()
        .filter(|l| {
            // A missing clang-format or clang-tidy is an error and a help.
            let tool = l.contains("clang-format") || l.contains("clang-tidy");
            let keep = !tool && !(skip_help && l.starts_with("help: "));
            skip_help = tool && l.starts_with("error: ");
            keep
        })
        .filter(|l| !l.starts_with("    Finished "))
        .collect();
    assert_eq!(
        shown,
        [
            "error: `msvc` is not available on Linux".to_owned(),
            "help: use gcc or clang".to_owned(),
            format!("        Info clang {} (not selected)", here.clang_version),
            format!("        Info gcc {} (not selected)", here.gcc_version),
        ],
        "{}",
        run.stderr
    );
}

/// A build whose temporary directory cannot hold its work directory stops
/// before compiling, with the help naming `TMPDIR`, the variable that
/// decides it on Linux (`docs/en/specs/architecture.md`, "What goes in
/// `cuno-core`"), with GCC and with Clang.
///
/// Mutation: give the build's check before compiling another host, or the
/// Windows help; this test fails.
#[test]
fn a_missing_temporary_directory_stops_the_build_naming_tmpdir() {
    let Some(here) = here() else { return };
    for name in ["gcc", "clang"] {
        let p = package("");
        let temp = p.home().join("missing").join("temp");
        let temp = temp.to_str().unwrap();
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_cuno"));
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
