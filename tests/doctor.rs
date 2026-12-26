//! `cuno doctor` run as a process, its whole stderr compared with what the
//! spec says it prints (`docs/en/specs/commands.md`, "What `cuno doctor`
//! prints"). The expected lines are built from cuno's own detection and
//! selection, which `tests/toolchain_detection.rs` already holds to the
//! independent reference; what is tested here is the command: what it
//! chooses, what it prints, and how it exits.

// The helpers and imports of the Windows tests go unused elsewhere; on
// Windows, where every test here compiles, clippy still finds dead code.
#![cfg_attr(not(windows), allow(dead_code, unused_imports))]

mod support;

#[cfg(target_os = "linux")]
use support::here;

use std::path::Path;
use std::process::Command;

use cuno_core::{CunoError, Env};
use cuno_toolchain::gcc::find_gcc;
use cuno_toolchain::llvm::{ExplicitPaths, LlvmTool, Tool, find_llvm_tools};

use cuno_toolchain::msvc::{self, SystemRegistry};
use cuno_toolchain::select::{self, Choices, Constraints, Found, Selected, VersionReq};
use cuno_toolchain::{HostOs, SystemRunner};
use support::compilers::{Compiler, Language, require};
use support::{Project, Run};

/// The environment the tests run cuno in, without `CUNO_*` (as
/// `support::hermetic` leaves it).
fn env() -> Env {
    Env::from_process().without(&["CUNO_COMPILER", "CUNO_TARGET_DIR"])
}

/// What cuno detects here.
fn detected() -> (Vec<msvc::VsInstallation>, Vec<LlvmTool>) {
    let env = env();
    let runner = SystemRunner::new();
    let installs = msvc::find_installations(&env, &runner).unwrap();
    let llvm = find_llvm_tools(
        &env,
        HostOs::Windows,
        &ExplicitPaths::default(),
        &cuno_toolchain::llvm::Tool::ALL,
        &installs,
        &runner,
    )
    .unwrap();
    (installs, llvm)
}

/// What cuno's selection gives for `name` here.
fn selected(name: &str) -> Selected {
    let (installs, llvm) = detected();
    let choices = Choices {
        cli: Some(name.to_owned()),
        ..Default::default()
    };
    let found = Found {
        installs: &installs,
        llvm: &llvm,
        gcc: &[],
        explicit_msvc: None,
    };
    select::select(&choices, found, &Default::default(), HostOs::Windows).unwrap()
}

fn sdk() -> String {
    msvc::find_windows_sdk(&env(), &SystemRegistry)
        .unwrap()
        .version
}

/// The lines for `selected`, chosen by `source`, with no problem.
fn healthy(selected: &Selected, source: &str) -> String {
    let mut out = format!(
        "    Selected {} {} ({source})\n             {}\n",
        selected.kind.name(),
        selected.version,
        selected.executable.display()
    );
    let toolset = selected.msvc.as_ref().unwrap();
    if selected.kind != select::CompilerKind::Msvc {
        out += &format!(
            "       Using MSVC {} ({})\n",
            toolset.cl_version,
            toolset.dir.ancestors().nth(4).unwrap().display()
        );
    }
    out += &format!("       Using Windows SDK {}\n", sdk());
    if selected.kind != select::CompilerKind::Msvc {
        out += "    Accepted by the MSVC standard library\n";
    }
    out + &found_tools() + &others(Some(selected.kind)) + "    Finished no problems found\n"
}

/// The `Found` lines for clang-format and clang-tidy, as found here.
fn found_tools() -> String {
    let (_, llvm) = detected();
    let mut out = String::new();
    for tool in [Tool::ClangFormat, Tool::ClangTidy] {
        let chosen = select::select_tool(tool, &llvm, HostOs::Windows).unwrap();
        out += &format!("       Found {} {}\n", tool.name(), chosen.version);
    }
    out
}

/// The `Info` line for `kind`: MSVC as selected with Visual Studio, a Clang
/// by the copy detected, GCC by what selecting it here would use (it may
/// not be installed).
fn info(kind: select::CompilerKind) -> String {
    let (_, llvm) = detected();
    let version = match kind {
        select::CompilerKind::Gcc => {
            let gcc = find_gcc(&env(), HostOs::Windows, None, &SystemRunner::new()).unwrap();
            let found = Found {
                installs: &[],
                llvm: &[],
                gcc: &gcc,
                explicit_msvc: None,
            };
            return match select::copy_of(kind, found, &Default::default(), HostOs::Windows) {
                Ok((_, version, _)) => format!("        Info gcc {version} (not selected)\n"),
                Err(cuno_toolchain::ToolchainError::CompilerNotFound { .. }) => {
                    "        Info gcc not found\n".to_owned()
                }
                Err(error) => format!("        Info gcc not usable: {error}\n"),
            };
        }
        select::CompilerKind::Msvc => selected("msvc").version,
        select::CompilerKind::Clang => {
            select::select_tool(Tool::Clang, &llvm, HostOs::Windows)
                .unwrap()
                .version
        }
        select::CompilerKind::ClangCl => {
            select::select_tool(Tool::ClangCl, &llvm, HostOs::Windows)
                .unwrap()
                .version
        }
        select::CompilerKind::AppleClang => unreachable!("Apple Clang has no line on Windows"),
    };
    format!("        Info {} {version} (not selected)\n", kind.name())
}

/// The `Info` lines for the compilers other than `selected`.
fn others(selected: Option<select::CompilerKind>) -> String {
    select::CompilerKind::ALL
        .into_iter()
        .filter(|k| Some(*k) != selected)
        // As doctor: only the compilers that build for Windows.
        .filter(|k| k.builds_for(cuno_toolchain::Target::native(HostOs::Windows).unwrap()))
        .map(info)
        .collect()
}

/// Whether clang-format and clang-tidy are here; the tests whose output
/// lists them are skipped without.
fn llvm_tools_here() -> bool {
    let (_, llvm) = detected();
    [Tool::ClangFormat, Tool::ClangTidy]
        .into_iter()
        .all(|t| select::select_tool(t, &llvm, HostOs::Windows).is_ok())
}

/// Outside a project, each compiler named by `--compiler` is diagnosed with
/// its location, version, MSVC toolset, Windows SDK and, for Clang, the
/// standard library check.
///
/// Mutation: change any line's verb, order or text, leave out the probe, or
/// exit non-zero with no problem; this test fails.
#[test]
#[cfg(windows)]
fn each_compiler_is_diagnosed_outside_a_project() {
    for (name, compiler) in [
        ("msvc", Compiler::Msvc),
        ("clang", Compiler::Clang),
        ("clang-cl", Compiler::ClangCl),
    ] {
        if require(compiler, Language::C, "x.c", "x.exe").is_none() {
            continue;
        }
        let expected = healthy(&selected(name), "--compiler");
        Project::new()
            .cuno(&["doctor", "--compiler", name])
            .assert(0, "", &expected);
    }
}

/// Inside a project, the compiler `Cuno.toml` names is diagnosed, and the
/// source says so; with nothing named, MSVC by automatic selection.
///
/// Mutation: ignore the project's layers, or name another source; this test
/// fails.
#[test]
#[cfg(windows)]
fn inside_a_project_its_choice_is_diagnosed() {
    let manifest = "[package]\nname = \"app\"\nversion = \"0.1.0\"\n";
    if require(Compiler::Clang, Language::C, "x.c", "x.exe").is_some() {
        let expected = healthy(&selected("clang"), "[toolchain] compiler in Cuno.toml");
        Project::new()
            .file(
                "Cuno.toml",
                &format!("{manifest}[toolchain]\ncompiler = \"clang\"\n"),
            )
            .cuno(&["doctor"])
            .assert(0, "", &expected);
    }
    if require(Compiler::Msvc, Language::C, "x.c", "x.exe").is_some() {
        let expected = healthy(&selected("msvc"), "automatic selection");
        Project::new()
            .file("Cuno.toml", manifest)
            .cuno(&["doctor"])
            .assert(0, "", &expected);
    }
}

/// A compiler cuno does not know is a problem naming where it was chosen,
/// and the last line counts it.
///
/// Mutation: fall back to automatic selection for an unknown name, or exit
/// 0; this test fails.
#[test]
#[cfg(windows)]
fn an_unknown_compiler_is_a_problem() {
    if !llvm_tools_here() || require(Compiler::Msvc, Language::C, "x.c", "x.exe").is_none() {
        return;
    }
    Project::new()
        .cuno(&["doctor", "--compiler", "nope"])
        .assert(
            1,
            "",
            &format!(
                "error: --compiler names `nope`, which is not a compiler cuno knows\n\
                 help: choose msvc, clang, clang-cl, gcc or apple-clang\n{}{}    \
                 Finished 1 problem found\n",
                found_tools(),
                others(None)
            ),
        );
}

/// Without Visual Studio, the missing vswhere is one problem with its help,
/// not repeated as "no Visual Studio" by the selection, and doctor still
/// finishes.
///
/// Mutation: stop at the first problem, report the selection's
/// `NoVisualStudio` as well, or exit 0; this test fails.
#[test]
#[cfg(windows)]
fn a_missing_visual_studio_is_reported_not_fatal() {
    let project = Project::new();
    let empty = project.path().join("empty");
    std::fs::create_dir(&empty).unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_cuno"));
    cmd.args(["doctor", "--compiler", "msvc"])
        .env("ProgramFiles(x86)", &empty);
    let run: Run = project.run_command(cmd);
    let vswhere = empty.join(r"Microsoft Visual Studio\Installer\vswhere.exe");
    let help = "help: install Build Tools for Visual Studio with the \"Desktop development with C++\" workload: https://visualstudio.microsoft.com/visual-cpp-build-tools/
";

    // Without Visual Studio its bundled LLVM is not found either (on CI it
    // is the only one), so what is expected is what is found without it.
    let llvm = find_llvm_tools(
        &env(),
        HostOs::Windows,
        &ExplicitPaths::default(),
        &cuno_toolchain::llvm::Tool::ALL,
        &[],
        &SystemRunner::new(),
    )
    .unwrap();
    let mut problems = 1;
    let mut tools = String::new();
    for tool in [Tool::ClangFormat, Tool::ClangTidy] {
        tools += &match select::select_tool(tool, &llvm, HostOs::Windows) {
            Ok(chosen) => format!("       Found {} {}\n", tool.name(), chosen.version),
            Err(error) => {
                use cuno_core::CunoError;
                problems += 1;
                format!("error: {error}\nhelp: {}\n", error.help().unwrap())
            }
        };
    }
    let mut info = String::new();
    for tool in [Tool::Clang, Tool::ClangCl] {
        info += &match select::select_tool(tool, &llvm, HostOs::Windows) {
            Ok(chosen) => format!(
                "        Info {} {} (not selected)\n",
                tool.name(),
                chosen.version
            ),
            Err(_) => format!("        Info {} not found\n", tool.name()),
        };
    }
    info += &self::info(select::CompilerKind::Gcc);
    let finished = if problems == 1 {
        "1 problem found".to_owned()
    } else {
        format!("{problems} problems found")
    };
    run.assert(
        1,
        "",
        &format!(
            // MSVC is the compiler asked for, so it has no Info line.
            "error: vswhere.exe was not found at {}\n{help}{tools}{info}    \
             Finished {finished}\n",
            vswhere.display(),
        ),
    );
}

/// A configuration file cuno cannot read is a problem with its place, and
/// the compiler is still diagnosed.
///
/// Mutation: stop at the configuration error; this test fails.
#[test]
#[cfg(windows)]
fn a_broken_configuration_is_reported_and_diagnosis_goes_on() {
    if require(Compiler::Msvc, Language::C, "x.c", "x.exe").is_none() {
        return;
    }
    let run = Project::new()
        .file("Cuno.toml", "[package]\nname = 1\n")
        .cuno(&["doctor", "--compiler", "msvc"]);
    let expected = healthy(&selected("msvc"), "--compiler").replace(
        "    Finished no problems found\n",
        "    Finished 1 problem found\n",
    );
    let first = "error: invalid type: integer `1`, expected a string, or `{ workspace = true }` in Cuno.toml\n --> Cuno.toml:2:8\n";
    assert_eq!(run.code, Some(1), "{}", run.stderr);
    assert_eq!(run.stderr, format!("{first}{expected}"));
}

/// A manifest for the tests' projects, with `extra` appended.
fn manifest(extra: &str) -> String {
    format!("[package]\nname = \"app\"\nversion = \"0.1.0\"\n{extra}")
}

/// The part of `healthy`'s output before the standard library check.
fn before_check(healthy: &str) -> &str {
    healthy.split_once("    Accepted").unwrap().0
}

/// When a configuration file cannot be read and nothing outside the files
/// names a compiler, the automatic selection says it is not the
/// configuration's choice; `CUNO_COMPILER` still applies.
///
/// Mutation: print the plain `automatic selection`, drop `CUNO_COMPILER`
/// from the fallback, or take an empty one as a name; this test fails.
#[test]
#[cfg(windows)]
fn an_unreadable_configuration_does_not_pass_for_its_choice() {
    let broken = "error: key with no value, expected `=` in .cuno\\config.toml\n --> .cuno\\config.toml:1:4\n";
    let project = || {
        Project::new()
            .file(
                "Cuno.toml",
                &manifest("[toolchain]\ncompiler = \"clang\"\n"),
            )
            .file(".cuno/config.toml", "bad[\n")
    };
    if require(Compiler::Msvc, Language::C, "x.c", "x.exe").is_some() {
        let expected = healthy(
            &selected("msvc"),
            "automatic selection; the configuration could not be read",
        )
        .replace("no problems found", "1 problem found");
        project()
            .cuno(&["doctor"])
            .assert(1, "", &format!("{broken}{expected}"));
        // An empty CUNO_COMPILER counts as unset (manifest.md, "Two levels
        // of settings"), not as a name.
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_cuno"));
        cmd.arg("doctor");
        project()
            .run_command_with(cmd, &[("CUNO_COMPILER", "")])
            .assert(1, "", &format!("{broken}{expected}"));
    }
    if require(Compiler::ClangCl, Language::C, "x.c", "x.exe").is_some() {
        let expected = healthy(&selected("clang-cl"), "CUNO_COMPILER")
            .replace("no problems found", "1 problem found");
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_cuno"));
        cmd.arg("doctor");
        project()
            .run_command_with(cmd, &[("CUNO_COMPILER", "clang-cl")])
            .assert(1, "", &format!("{broken}{expected}"));
    }
}

/// A configuration warning is printed with its place before the diagnosis,
/// and is not a problem.
///
/// Mutation: drop the warnings, or count them as problems; this test fails.
#[test]
#[cfg(windows)]
fn configuration_warnings_come_first() {
    if require(Compiler::Msvc, Language::C, "x.c", "x.exe").is_none() {
        return;
    }
    let expected = healthy(&selected("msvc"), "--compiler");
    Project::new()
        .file("Cuno.toml", &manifest("foo = 1\n"))
        .cuno(&["doctor", "--compiler", "msvc"])
        .assert(
            0,
            "",
            &format!(
                "warning: unknown key `package.foo` in Cuno.toml, ignored\n --> Cuno.toml:4:1\n{expected}"
            ),
        );
}

/// `[toolchain.version]` and `[toolchain.paths]` decide what is diagnosed,
/// as they decide what a build uses. When a configured LLVM path has no
/// file, nothing was looked for, so no Clang is reported missing.
///
/// Mutations:
/// - pass doctor's selection no constraints
/// - pass it no LLVM paths
/// - pass it no MSVC path
/// - print `Info clang not found` after the configured path failed
///
/// Each of these makes this test fail.
#[test]
#[cfg(windows)]
fn the_toolchain_settings_constrain_the_selection() {
    if !llvm_tools_here() || require(Compiler::Clang, Language::C, "x.c", "x.exe").is_none() {
        return;
    }
    // The error cuno's own selection gives here for the same constraint, so
    // the Clangs it lists are every one found, however many this machine
    // has.
    let (installs, llvm) = detected();
    let refused = select::select(
        &Choices {
            cli: Some("clang".to_owned()),
            ..Default::default()
        },
        Found {
            installs: &installs,
            llvm: &llvm,
            gcc: &[],
            explicit_msvc: None,
        },
        &Constraints {
            clang: Some(VersionReq::parse("clang", ">=99").unwrap()),
            ..Default::default()
        },
        HostOs::Windows,
    )
    .expect_err("no clang satisfies >=99");
    Project::new()
        .file(
            "Cuno.toml",
            &manifest("[toolchain.version]\nclang = \">=99\"\n"),
        )
        .cuno(&["doctor", "--compiler", "clang"])
        .assert(
            1,
            "",
            &format!(
                "error: {refused}\nhelp: {}\n{}{}    Finished 1 problem found\n",
                refused.help().unwrap(),
                found_tools(),
                // clang is the compiler asked for, so it has no Info line.
                others(Some(select::CompilerKind::Clang))
            ),
        );
    Project::new()
        .file("Cuno.toml", &manifest(""))
        .file(
            ".cuno/config.toml",
            "[toolchain.paths]\nclang = \"C:/nope/clang.exe\"\nmsvc = \"C:/nope/VS\"\n",
        )
        .cuno(&["doctor", "--compiler", "clang"])
        .assert(
            1,
            "",
            &format!(
                "error: [toolchain.paths] clang is C:/nope/clang.exe, but there is no file there\n\
                 help: correct [toolchain.paths] clang, or remove it to let cuno find the tool\n\
                 error: [toolchain.paths] msvc is C:/nope/VS, but no Visual Studio with the C++ x64 tools is installed there\n\
                 help: correct [toolchain.paths] msvc, or remove it to let cuno find Visual Studio\n{}    \
                 Finished 2 problems found\n",
                info(select::CompilerKind::Gcc)
            ),
        );
}

/// A C++23 project is a problem on a cl older than 19.52 and fine on a newer
/// one: what the build would refuse, doctor reports.
///
/// Mutation: check another standard than the project's, or drop the check;
/// this test fails on a cl older than 19.52 (as on CI).
#[test]
#[cfg(windows)]
fn a_standard_the_compiler_lacks_is_a_problem() {
    use cuno_core::CunoError;
    use cuno_toolchain::flags::{Standard, check_standard};
    if require(Compiler::Msvc, Language::C, "x.c", "x.exe").is_none() {
        return;
    }
    let msvc = selected("msvc");
    let healthy = healthy(&msvc, "--compiler");
    let (code, expected) = match check_standard(msvc.kind, msvc.version, Standard::Cxx23) {
        Ok(()) => (0, healthy),
        Err(error) => {
            // After the Selected line and the executable's line.
            let at = healthy.match_indices('\n').nth(1).unwrap().0 + 1;
            let problem = format!("error: {error}\nhelp: {}\n", error.help().unwrap());
            let out = format!("{}{problem}{}", &healthy[..at], &healthy[at..]);
            (1, out.replace("no problems found", "1 problem found"))
        }
    };
    Project::new()
        .file("Cuno.toml", &manifest("cxx-std = \"c++23\"\n"))
        .cuno(&["doctor", "--compiler", "msvc"])
        .assert(code, "", &expected);
}

/// In a C project the standard library check is not made, for the compiler
/// or for clang-tidy (toolchain.md, "Minimum compiler versions"): a
/// `src/yvals_core.h` that would reject both is never read.
///
/// Mutation: make either check in C projects too; this test fails.
#[test]
#[cfg(windows)]
fn a_c_project_is_not_checked_against_the_standard_library() {
    if require(Compiler::Clang, Language::C, "x.c", "x.exe").is_none() {
        return;
    }
    let expected = healthy(&selected("clang"), "--compiler")
        .replace("    Accepted by the MSVC standard library\n", "");
    Project::new()
        .file("Cuno.toml", &manifest("c-std = \"c11\"\n"))
        .file("src/yvals_core.h", STL1000)
        .cuno(&["doctor", "--compiler", "clang"])
        .assert(0, "", &expected);
}

/// The standard library check compiles with the project's dev-profile flags
/// and `src` on the include path: a `src/yvals_core.h` failing with a
/// message that tells the profiles apart is what doctor reports, as a
/// problem whose help points at the flags.
///
/// Mutation: probe with the release profile, without `src`, or treat the
/// probe's failure as passing, for the compiler or for clang-tidy; this
/// test fails.
#[test]
#[cfg(windows)]
fn the_check_uses_the_builds_dev_flags_and_reports_its_failure() {
    if require(Compiler::ClangCl, Language::C, "x.c", "x.exe").is_none() {
        return;
    }
    let run = Project::new()
        .file("Cuno.toml", &manifest(""))
        .file(
            "src/yvals_core.h",
            "#ifdef NDEBUG\n#error release flags reached the probe\n#else\n#error dev flags reached the probe\n#endif\n",
        )
        .cuno(&["doctor", "--compiler", "clang-cl"]);
    let healthy = healthy(&selected("clang-cl"), "--compiler");
    assert_eq!(run.code, Some(1), "{}", run.stderr);
    let rest = run
        .stderr
        .strip_prefix(before_check(&healthy))
        .unwrap_or_else(|| panic!("{}", run.stderr));
    assert!(
        rest.starts_with(
            "error: could not tell whether clang-cl works with the MSVC standard library:\n"
        ),
        "{rest}"
    );
    assert!(
        rest.contains("error: dev flags reached the probe"),
        "{rest}"
    );
    assert!(
        rest.contains(
            "error: could not tell whether clang-tidy works with the MSVC standard library:\n"
        ),
        "{rest}"
    );
    assert_eq!(
        rest.matches("dev flags reached the probe").count(),
        4,
        "{rest}"
    );
    assert_eq!(
        rest.matches("help: check `[build.<compiler>] flags` in Cuno.toml, and the Visual Studio and LLVM installations\n").count(),
        2,
        "{rest}"
    );
    assert!(rest.ends_with("    Finished 2 problems found\n"), "{rest}");
}

/// A temporary directory that does not exist is a problem saying so, with
/// its own help, and is not created.
///
/// Mutation: create the directory with its parents, report it with the
/// probe's help, or name the wrong check; this test fails.
#[test]
#[cfg(windows)]
fn a_missing_temporary_directory_is_reported_not_created() {
    if require(Compiler::Clang, Language::C, "x.c", "x.exe").is_none() {
        return;
    }
    let project = Project::new();
    let missing = project.home().join("missing");
    let temp = missing.join("temp");
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_cuno"));
    cmd.args(["doctor", "--compiler", "clang"])
        .env("TEMP", &temp)
        .env("TMP", &temp);
    let run = project.run_command(cmd);
    let healthy = healthy(&selected("clang"), "--compiler");
    assert_eq!(run.code, Some(1), "{}", run.stderr);
    let rest = run
        .stderr
        .strip_prefix(before_check(&healthy))
        .unwrap_or_else(|| panic!("{}", run.stderr));
    let error = format!("error: cannot create {}\\cuno-doctor-", temp.display());
    assert!(rest.starts_with(&error), "{rest}");
    // Once for the compiler's check, once for clang-tidy's, each named.
    assert_eq!(rest.matches(&error).count(), 2, "{rest}");
    assert_eq!(rest.matches(" to check clang: ").count(), 1, "{rest}");
    assert_eq!(rest.matches(" to check clang-tidy: ").count(), 1, "{rest}");
    assert_eq!(
        rest.matches("help: set TMP and TEMP to a directory that exists and can be written\n")
            .count(),
        2,
        "{rest}"
    );
    assert!(rest.ends_with("    Finished 2 problems found\n"), "{rest}");
    assert!(!missing.exists(), "the temporary directory was created");
}

/// A `src/yvals_core.h` that rejects every compiler as the MSVC standard
/// library does, for a project's checks to read.
const STL1000: &str =
    "#error STL1000: Unexpected compiler version, expected Clang 99.0.0 or newer.\n";

/// clang-tidy is checked against the standard library with the build's
/// flags even when MSVC is selected, and a rejection is a problem with the
/// version to install.
///
/// Mutations:
/// - skip clang-tidy's check
/// - run it only for Clang
/// - give it no `src`
/// - report it as the compiler
///
/// Each of these makes this test fail.
#[test]
#[cfg(windows)]
fn clang_tidy_is_checked_against_the_standard_library() {
    if !llvm_tools_here() || require(Compiler::Msvc, Language::C, "x.c", "x.exe").is_none() {
        return;
    }
    let (_, llvm) = detected();
    let tidy = select::select_tool(Tool::ClangTidy, &llvm, HostOs::Windows)
        .unwrap()
        .version;
    let expected = healthy(&selected("msvc"), "--compiler")
        .replace(
            &format!("       Found clang-tidy {tidy}\n"),
            &format!(
                "       Found clang-tidy {tidy}\n\
                 error: clang-tidy {tidy} is not accepted by the MSVC standard library in use (STL1000)\n\
                 help: install clang-tidy 99.0.0 or newer\n"
            ),
        )
        .replace("no problems found", "1 problem found");
    Project::new()
        .file("Cuno.toml", &manifest(""))
        .file("src/yvals_core.h", STL1000)
        .cuno(&["doctor", "--compiler", "msvc"])
        .assert(1, "", &expected);
}

/// Without LLVM anywhere cuno looks, clang-format and clang-tidy missing
/// are problems with their help, and the Clangs not selected are only
/// information.
///
/// Mutation: make a missing clang-format or clang-tidy information, or a
/// missing unselected compiler a problem; this test fails.
#[test]
#[cfg(windows)]
fn missing_llvm_tools_are_problems_and_missing_compilers_are_not() {
    let project = Project::new();
    let empty = project.home().join("empty");
    std::fs::create_dir(&empty).unwrap();
    let mut cmd = without_llvm(&empty, None);
    cmd.args(["doctor", "--compiler", "msvc"]);
    let run = project.run_command(cmd);
    let vswhere = empty.join(r"Microsoft Visual Studio\Installer\vswhere.exe");
    let llvm_help = |tool: &str| {
        format!(
            "help: install LLVM (https://github.com/llvm/llvm-project/releases), or write where {tool} is in [toolchain.paths] {tool}\n"
        )
    };
    run.assert(
        1,
        "",
        &format!(
            "error: vswhere.exe was not found at {}\n\
             help: install Build Tools for Visual Studio with the \"Desktop development with C++\" workload: https://visualstudio.microsoft.com/visual-cpp-build-tools/\n\
             error: no clang-format was found\n{}\
             error: no clang-tidy was found\n{}        \
             Info clang not found\n        \
             Info clang-cl not found\n{}    \
             Finished 3 problems found\n",
            vswhere.display(),
            llvm_help("clang-format"),
            llvm_help("clang-tidy"),
            info(select::CompilerKind::Gcc),
        ),
    );
}

/// A batch file standing in for an LLVM tool: it prints `version` (the
/// lines `--version` would) and exits with `code`, whatever it is asked;
/// but given `/?`, it responds as the real tool does (clang-cl prints its
/// option list, the others fail), so cuno takes it for the tool its file
/// name names (`docs/en/specs/toolchain.md`, "LLVM (clang / clang-cl /
/// clang-format / clang-tidy)").
fn fake_tool(version: &str, code: i32) -> String {
    let lines: String = version.lines().map(|l| format!("echo {l}\r\n")).collect();
    format!(
        "@echo off\r\n\
         if \"%~1\"==\"/?\" if /i \"%~n0\"==\"clang-cl\" (echo OVERVIEW: fake& exit /b 0)\r\n\
         if \"%~1\"==\"/?\" exit /b 1\r\n\
         {lines}exit /b {code}\r\n"
    )
}

/// `[toolchain.paths]` entries for `tools` in `project`, each a batch file.
fn configured(project: &Project, tools: &[(&str, &str)]) -> String {
    let mut out = String::from("[toolchain.paths]\n");
    for (tool, _) in tools {
        let path = project.path().join(format!("fake/{tool}.cmd"));
        out += &format!("{tool} = '{}'\n", path.display());
    }
    out
}

/// Each `Found` and `Info` line names the copy that tool's own selection
/// picks: a configured one, even when older than the copy installed, with
/// its version, and never another tool's.
///
/// Mutation: report one tool's copy for another (clang-cl's for clang, or
/// clang-tidy's for clang-format), or let a newer copy found win over the
/// configured one; this test fails.
#[test]
#[cfg(windows)]
fn each_tool_line_names_its_own_configured_copy() {
    if require(Compiler::Msvc, Language::C, "x.c", "x.exe").is_none() {
        return;
    }
    let tools = [
        ("clang-format", "clang-format version 19.1.1"),
        (
            "clang-tidy",
            "LLVM (http://llvm.org/):\n  LLVM version 19.1.2",
        ),
        (
            "clang",
            "clang version 18.1.3\nTarget: x86_64-pc-windows-msvc",
        ),
        (
            "clang-cl",
            "clang version 18.1.4\nTarget: x86_64-pc-windows-msvc",
        ),
    ];
    let mut project = Project::new().file("Cuno.toml", &manifest(""));
    let config = configured(&project, &tools);
    for (tool, version) in tools {
        project = project.file(&format!("fake/{tool}.cmd"), &fake_tool(version, 0));
    }
    let msvc = selected("msvc");
    let expected = format!(
        "    Selected msvc {} (--compiler)\n             {}\n       \
         Using Windows SDK {}\n       \
         Found clang-format 19.1.1\n       \
         Found clang-tidy 19.1.2\n        \
         Info clang 18.1.3 (not selected)\n        \
         Info clang-cl 18.1.4 (not selected)\n{}    \
         Finished no problems found\n",
        msvc.version,
        msvc.executable.display(),
        sdk(),
        info(select::CompilerKind::Gcc)
    );
    project
        .file(".cuno/config.toml", &config)
        .cuno(&["doctor", "--compiler", "msvc"])
        .assert(0, "", &expected);
}

/// A configured clang-tidy that does not run is a problem naming the
/// setting; the clang-tidy installed is not used in its place.
///
/// Mutation: fall back to another copy when the configured one did not
/// run; this test fails.
#[test]
#[cfg(windows)]
fn a_configured_tool_that_does_not_run_is_a_problem() {
    if !llvm_tools_here() || require(Compiler::Msvc, Language::C, "x.c", "x.exe").is_none() {
        return;
    }
    let project = Project::new().file("Cuno.toml", &manifest(""));
    let config = configured(&project, &[("clang-tidy", "")]);
    let fake = project.path().join("fake/clang-tidy.cmd");
    let project = project
        .file("fake/clang-tidy.cmd", &fake_tool("", 1))
        .file(".cuno/config.toml", &config);
    let (_, llvm) = detected();
    let format = select::select_tool(Tool::ClangFormat, &llvm, HostOs::Windows)
        .unwrap()
        .version;
    let healthy = healthy(&selected("msvc"), "--compiler");
    let (before, _) = healthy.split_once("       Found").unwrap();
    let expected = format!(
        "{before}       Found clang-format {format}\n\
         error: [toolchain.paths] clang-tidy is {}, but it did not run\n\
         help: correct [toolchain.paths] clang-tidy, or remove it to let cuno find the tool\n{}    \
         Finished 1 problem found\n",
        fake.display(),
        others(Some(select::CompilerKind::Msvc))
    );
    project
        .cuno(&["doctor", "--compiler", "msvc"])
        .assert(1, "", &expected);
}

/// The standard library checks compile as the project's C++ standard: a
/// `src/yvals_core.h` that fails naming the `__cplusplus` it sees tells
/// which standard reached them.
///
/// Mutation: probe every project as one fixed standard; this test fails.
#[test]
#[cfg(windows)]
fn the_checks_use_the_projects_standard() {
    if !llvm_tools_here() || require(Compiler::Clang, Language::C, "x.c", "x.exe").is_none() {
        return;
    }
    let header = "#if __cplusplus == 201703L\n#error probed as c++17\n\
                  #elif __cplusplus == 202002L\n#error probed as c++20\n\
                  #else\n#error probed as another standard\n#endif\n";
    for (standard, seen) in [("c++17", "probed as c++17"), ("c++20", "probed as c++20")] {
        let run = Project::new()
            .file(
                "Cuno.toml",
                &manifest(&format!("cxx-std = \"{standard}\"\n")),
            )
            .file("src/yvals_core.h", header)
            .cuno(&["doctor", "--compiler", "clang"]);
        assert_eq!(run.code, Some(1), "{}", run.stderr);
        // Once from clang's check, once from clang-tidy's.
        assert_eq!(
            run.stderr.matches(seen).count(),
            4,
            "{standard}: {}",
            run.stderr
        );
        assert!(!run.stderr.contains("another standard"), "{}", run.stderr);
    }
}

/// A configured clang is the compiler diagnosed even when an installed
/// one is newer, and one that does not run is a problem naming the setting,
/// not a reason to diagnose another.
///
/// Mutation: let the installed clang win over the configured one, or fall
/// back to it when the configured one does not run; this test fails.
#[test]
#[cfg(windows)]
fn a_configured_compiler_is_the_one_diagnosed() {
    if require(Compiler::Clang, Language::C, "x.c", "x.exe").is_none() {
        return;
    }
    let project = Project::new().file("Cuno.toml", &manifest(""));
    let config = configured(&project, &[("clang", "")]);
    let fake = project.path().join("fake/clang.cmd");
    let run = project
        .file(
            "fake/clang.cmd",
            &fake_tool("clang version 18.1.3\nTarget: x86_64-pc-windows-msvc", 0),
        )
        .file(".cuno/config.toml", &config)
        .cuno(&["doctor", "--compiler", "clang"]);
    let selected = format!(
        "    Selected clang 18.1.3 (--compiler)\n             {}\n",
        fake.display()
    );
    assert!(run.stderr.starts_with(&selected), "{}", run.stderr);

    let project = Project::new().file("Cuno.toml", &manifest(""));
    let config = configured(&project, &[("clang", "")]);
    let fake = project.path().join("fake/clang.cmd");
    let run = project
        .file("fake/clang.cmd", &fake_tool("", 1))
        .file(".cuno/config.toml", &config)
        .cuno(&["doctor", "--compiler", "clang"]);
    let problem = format!(
        "error: [toolchain.paths] clang is {}, but it did not run\n\
         help: correct [toolchain.paths] clang, or remove it to let cuno find the tool\n",
        fake.display()
    );
    assert_eq!(run.code, Some(1), "{}", run.stderr);
    assert!(run.stderr.starts_with(&problem), "{}", run.stderr);
    assert!(!run.stderr.contains("Selected"), "{}", run.stderr);
    // Found by selection and by the Info lines alike, reported once.
    assert_eq!(run.stderr.matches(&problem).count(), 1, "{}", run.stderr);
}

/// A configured clang that cannot be used is a problem even while MSVC is
/// selected, in place of its `Info` line, so it is not first found when
/// switching to it (commands.md, "`cuno doctor`").
///
/// Mutation: list it as `Info clang not found`, or leave it out; this test
/// fails.
#[test]
#[cfg(windows)]
fn an_unusable_configured_compiler_is_a_problem_even_unselected() {
    if !llvm_tools_here() || require(Compiler::Msvc, Language::C, "x.c", "x.exe").is_none() {
        return;
    }
    let project = Project::new().file("Cuno.toml", &manifest(""));
    let config = configured(&project, &[("clang", "")]);
    let fake = project.path().join("fake/clang.cmd");
    let expected = healthy(&selected("msvc"), "--compiler")
        .replace(
            &info(select::CompilerKind::Clang),
            &format!(
                "error: [toolchain.paths] clang is {}, but it did not run\n\
                 help: correct [toolchain.paths] clang, or remove it to let cuno find the tool\n",
                fake.display()
            ),
        )
        .replace("no problems found", "1 problem found");
    project
        .file("fake/clang.cmd", &fake_tool("", 1))
        .file(".cuno/config.toml", &config)
        .cuno(&["doctor", "--compiler", "msvc"])
        .assert(1, "", &expected);
}

/// A configured clang below cuno's minimum is the same problem whether or
/// not clang is the compiler asked for, reported once, and never also
/// listed as an `Info` line.
///
/// Mutation: judge the `Info` lines without cuno's minimum, or give the
/// compiler asked for an `Info` line too; this test fails.
#[test]
#[cfg(windows)]
fn a_configured_clang_below_the_minimum_is_one_problem_either_way() {
    if require(Compiler::Msvc, Language::C, "x.c", "x.exe").is_none() {
        return;
    }
    let project = || {
        let project = Project::new().file("Cuno.toml", &manifest(""));
        let config = configured(&project, &[("clang", "")]);
        let fake = project.path().join("fake/clang.cmd");
        let project = project
            .file(
                "fake/clang.cmd",
                &fake_tool("clang version 16.0.6\nTarget: x86_64-pc-windows-msvc", 0),
            )
            .file(".cuno/config.toml", &config);
        (project, fake)
    };
    let problem = |fake: &Path| {
        format!(
            "error: [toolchain.paths] clang is {}, but 16.0.6 does not satisfy >=17.0.0 (cuno's minimum)\n\
             help: correct [toolchain.paths] clang, or remove it to let cuno find the tool\n",
            fake.display()
        )
    };
    for args in [&["doctor"][..], &["doctor", "--compiler", "clang"][..]] {
        let (project, fake) = project();
        let run = project.cuno(args);
        assert_eq!(run.code, Some(1), "{args:?}: {}", run.stderr);
        assert_eq!(
            run.stderr.matches(&problem(&fake)).count(),
            1,
            "{args:?}: {}",
            run.stderr
        );
        assert!(
            !run.stderr.contains("Info clang "),
            "{args:?}: {}",
            run.stderr
        );
    }
}

/// A `cuno` command that finds no LLVM tool and no Visual Studio: `PATH`
/// without any directory holding one (plus `extra`, first, when given), and
/// the install directories pointed at `empty`.
fn without_llvm(empty: &Path, extra: Option<&Path>) -> Command {
    let path: Vec<_> = extra
        .map(Path::to_path_buf)
        .into_iter()
        .chain(
            std::env::split_paths(&std::env::var_os("PATH").unwrap()).filter(|dir| {
                ![
                    "clang.exe",
                    "clang-cl.exe",
                    "clang-format.exe",
                    "clang-tidy.exe",
                ]
                .iter()
                .any(|tool| dir.join(tool).is_file())
            }),
        )
        .collect();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_cuno"));
    // Removed under the name it is inherited by (`Path` on Windows), or the
    // child would see the original beside the one set here.
    for (name, _) in std::env::vars_os() {
        if name.eq_ignore_ascii_case("PATH") {
            cmd.env_remove(name);
        }
    }
    cmd.env("PATH", std::env::join_paths(path).unwrap())
        .env("ProgramFiles", empty)
        // Windows gives a 64-bit process `ProgramFiles` from this one.
        .env("ProgramW6432", empty)
        .env("ProgramFiles(x86)", empty);
    cmd
}

/// A compiler that is found but cannot be used, and is not the one asked
/// for, is listed as `not usable` with the reason, not as `not found`, and
/// is not reported as a problem.
///
/// Mutation: list it as `not found`, or count it as a problem; this test
/// fails.
#[test]
#[cfg(windows)]
fn a_found_but_unusable_compiler_is_listed_with_its_reason() {
    let project = Project::new();
    let empty = project.home().join("empty");
    let bin = project.home().join("old-llvm");
    std::fs::create_dir_all(&empty).unwrap();
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::write(
        bin.join("fake.c"),
        "#include <stdio.h>
int main(void) { puts(\"clang version 16.0.6\");          puts(\"Target: x86_64-pc-windows-msvc\"); return 0; }
",
    )
    .unwrap();
    let Some(mut compile) = require(Compiler::Msvc, Language::C, "fake.c", "clang.exe") else {
        return;
    };
    let built = compile.current_dir(&bin).output().unwrap();
    assert!(built.status.success(), "{built:?}");

    let mut cmd = without_llvm(&empty, Some(&bin));
    cmd.args(["doctor", "--compiler", "msvc"]);
    let run = project.run_command(cmd);
    assert!(
        run.stderr.contains(
            "        Info clang not usable: no clang found satisfies >=17.0.0 (cuno's minimum); found 16.0.6
"
        ),
        "{}",
        run.stderr
    );
    assert!(
        run.stderr.contains(
            "        Info clang-cl not found
"
        ),
        "{}",
        run.stderr
    );
    // vswhere, clang-format and clang-tidy, not the old clang.
    assert!(
        run.stderr.ends_with(
            "    Finished 3 problems found
"
        ),
        "{}",
        run.stderr
    );
}

/// When clang is asked for and Visual Studio cannot be used, selection
/// stops before it looks at clang, yet a configured clang that cannot be
/// used is still reported; with no Visual Studio at all the MSVC `Info`
/// line says `not found`, and after a wrong `[toolchain.paths] msvc` there
/// is no MSVC line to contradict the error.
///
/// Mutation: skip the configured clang when selection fails at Visual
/// Studio, list a missing Visual Studio as `not usable`, or print an MSVC
/// `Info` line after its configured path was reported; this test fails.
#[test]
#[cfg(windows)]
fn a_configured_clang_is_reported_when_visual_studio_stops_selection() {
    let fake_clang = "clang version 16.0.6\nTarget: x86_64-pc-windows-msvc";
    let below = |fake: &Path| {
        format!(
            "error: [toolchain.paths] clang is {}, but 16.0.6 does not satisfy >=17.0.0 (cuno's minimum)\n",
            fake.display()
        )
    };

    // No Visual Studio at all.
    let project = Project::new().file("Cuno.toml", &manifest(""));
    let config = configured(&project, &[("clang", "")]);
    let fake = project.path().join("fake/clang.cmd");
    let empty = project.home().join("empty");
    std::fs::create_dir_all(&empty).unwrap();
    let project = project
        .file("fake/clang.cmd", &fake_tool(fake_clang, 0))
        .file(".cuno/config.toml", &config);
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_cuno"));
    cmd.args(["doctor", "--compiler", "clang"])
        .env("ProgramFiles(x86)", &empty);
    let run = project.run_command(cmd);
    assert_eq!(run.code, Some(1), "{}", run.stderr);
    assert_eq!(
        run.stderr.matches(&below(&fake)).count(),
        1,
        "{}",
        run.stderr
    );
    assert!(
        run.stderr.contains("        Info msvc not found\n"),
        "{}",
        run.stderr
    );

    // A wrong `[toolchain.paths] msvc`.
    let project = Project::new().file("Cuno.toml", &manifest(""));
    let config = format!(
        "{}msvc = 'C:/nope/VS'\n",
        configured(&project, &[("clang", "")])
    );
    let fake = project.path().join("fake/clang.cmd");
    let run = project
        .file("fake/clang.cmd", &fake_tool(fake_clang, 0))
        .file(".cuno/config.toml", &config)
        .cuno(&["doctor", "--compiler", "clang"]);
    assert_eq!(run.code, Some(1), "{}", run.stderr);
    assert!(
        run.stderr.starts_with(
            "error: [toolchain.paths] msvc is C:/nope/VS, but no Visual Studio with the C++ x64 tools is installed there\n"
        ),
        "{}",
        run.stderr
    );
    assert_eq!(
        run.stderr.matches(&below(&fake)).count(),
        1,
        "{}",
        run.stderr
    );
    assert_eq!(
        run.stderr.matches("[toolchain.paths] msvc is").count(),
        1,
        "{}",
        run.stderr
    );
    assert!(!run.stderr.contains("Info msvc"), "{}", run.stderr);
}

/// `[toolchain.version]` holds only the compiler used: a requirement no
/// installed clang meets changes nothing while MSVC is asked for.
///
/// Mutation: apply `[toolchain.version]` to the `Info` lines; this test
/// fails.
#[test]
#[cfg(windows)]
fn the_info_lines_ignore_toolchain_version() {
    if !llvm_tools_here() || require(Compiler::Msvc, Language::C, "x.c", "x.exe").is_none() {
        return;
    }
    let expected = healthy(&selected("msvc"), "--compiler");
    Project::new()
        .file(
            "Cuno.toml",
            &manifest("[toolchain.version]\nclang = \">=99\"\nclang-cl = \">=99\"\n"),
        )
        .cuno(&["doctor", "--compiler", "msvc"])
        .assert(0, "", &expected);
}

/// The clang-cl asked for is checked like clang when Visual Studio stops
/// selection: a configured clang-cl that cannot be used is reported.
///
/// Mutation: check only clang there, not every LLVM compiler; this test
/// fails.
#[test]
#[cfg(windows)]
fn a_configured_clang_cl_is_reported_when_visual_studio_stops_selection() {
    let project = Project::new().file("Cuno.toml", &manifest(""));
    let config = configured(&project, &[("clang-cl", "")]);
    let fake = project.path().join("fake/clang-cl.cmd");
    let empty = project.home().join("empty");
    std::fs::create_dir_all(&empty).unwrap();
    let project = project
        .file(
            "fake/clang-cl.cmd",
            &fake_tool("clang version 16.0.6\nTarget: x86_64-pc-windows-msvc", 0),
        )
        .file(".cuno/config.toml", &config);
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_cuno"));
    cmd.args(["doctor", "--compiler", "clang-cl"])
        .env("ProgramFiles(x86)", &empty);
    let run = project.run_command(cmd);
    let below = format!(
        "error: [toolchain.paths] clang-cl is {}, but 16.0.6 does not satisfy >=17.0.0 (cuno's minimum)\n",
        fake.display()
    );
    assert_eq!(run.code, Some(1), "{}", run.stderr);
    assert_eq!(run.stderr.matches(&below).count(), 1, "{}", run.stderr);
}

/// The standard library check takes the selected compiler's own
/// `[build.<compiler>] flags`: a define written only there reaches a
/// `src/yvals_core.h` that fails on it, and one written for another
/// compiler does not.
///
/// Mutation: build the probe's flags from another compiler's table; this
/// test fails.
#[test]
#[cfg(windows)]
fn the_check_takes_the_selected_compilers_own_flags() {
    let header = "#ifdef OWN_FLAGS\n#error own flags reached the probe\n#endif\n\
                  #ifdef OTHER_FLAGS\n#error another compiler's flags reached the probe\n#endif\n";
    for (name, compiler, own, other) in [
        ("clang", Compiler::Clang, "-DOWN_FLAGS", "/DOTHER_FLAGS"),
        (
            "clang-cl",
            Compiler::ClangCl,
            "/DOWN_FLAGS",
            "-DOTHER_FLAGS",
        ),
    ] {
        if require(compiler, Language::C, "x.c", "x.exe").is_none() {
            continue;
        }
        let others: String = ["msvc", "clang", "clang-cl"]
            .into_iter()
            .filter(|n| *n != name)
            .map(|n| format!("[build.{n}]\nflags = [\"{other}\"]\n"))
            .collect();
        let run = Project::new()
            .file(
                "Cuno.toml",
                &manifest(&format!("[build.{name}]\nflags = [\"{own}\"]\n{others}")),
            )
            .file("src/yvals_core.h", header)
            .cuno(&["doctor", "--compiler", name]);
        assert_eq!(run.code, Some(1), "{name}: {}", run.stderr);
        assert!(
            run.stderr.contains("own flags reached the probe"),
            "{name}: {}",
            run.stderr
        );
        assert!(
            !run.stderr.contains("another compiler's flags"),
            "{name}: {}",
            run.stderr
        );
    }
}

/// The standard library check takes the host's own `[platform.<os>.build]`
/// layer: an include directory written for Windows, holding a
/// `yvals_core.h` that fails, is what the check reports, and the same
/// written for Linux is not read.
///
/// Mutation: build doctor's check for another host or OS than the one it
/// runs on; this test fails.
#[test]
#[cfg(windows)]
fn the_check_takes_the_hosts_platform_layer() {
    if require(Compiler::ClangCl, Language::C, "x.c", "x.exe").is_none() {
        return;
    }
    let header = "#error poisoned yvals_core.h reached the probe\n";
    let windows = Project::new()
        .file(
            "Cuno.toml",
            &manifest("[platform.windows.build]\ninclude-dirs = [\"poison\"]\n"),
        )
        .file("poison/yvals_core.h", header)
        .cuno(&["doctor", "--compiler", "clang-cl"]);
    assert_eq!(windows.code, Some(1), "{}", windows.stderr);
    assert!(
        windows
            .stderr
            .contains("poisoned yvals_core.h reached the probe"),
        "{}",
        windows.stderr
    );

    let linux = Project::new()
        .file(
            "Cuno.toml",
            &manifest("[platform.linux.build]\ninclude-dirs = [\"poison\"]\n"),
        )
        .file("poison/yvals_core.h", header)
        .cuno(&["doctor", "--compiler", "clang-cl"]);
    assert!(!linux.stderr.contains("poisoned"), "{}", linux.stderr);
    assert!(
        linux
            .stderr
            .contains("    Accepted by the MSVC standard library\n"),
        "{}",
        linux.stderr
    );
}

/// Started below the project root, doctor probes the standard library,
/// with the compiler and with clang-tidy, where the build runs, the root,
/// so a relative path in the project's flags means what it means to the
/// build.
///
/// Mutation: probe, or run clang-tidy's check, in the directory doctor was
/// started in or in the scratch directory; this test fails.
#[test]
#[cfg(windows)]
fn the_probe_runs_in_the_project_root() {
    if require(Compiler::ClangCl, Language::C, "x.c", "x.exe").is_none() {
        return;
    }
    let project = Project::new()
        .file(
            "Cuno.toml",
            &manifest("[build.clang-cl]\nflags = [\"/FIsrc/cfg.h\"]\n"),
        )
        .file("src/cfg.h", "#define CFG 1\n")
        .file("src/main.cpp", "int main() {}\n");
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_cuno"));
    cmd.args(["doctor", "--compiler", "clang-cl"])
        .current_dir(project.path().join("src"));
    let run = project.run_command(cmd);
    assert!(
        run.stderr
            .contains("    Accepted by the MSVC standard library\n"),
        "{}",
        run.stderr
    );
    // clang-tidy's check reads the same flags in the same place.
    if llvm_tools_here() {
        assert!(
            run.stderr.ends_with("Finished no problems found\n"),
            "{}",
            run.stderr
        );
    }
}

/// With MSVC selected, clang-tidy's standard library check reads the
/// build's flags as clang-cl does: a C++23 project built with link-time
/// optimization and errors for warnings reports no problem, where cl's
/// `/std:c++23` or `/GL` would be an unused argument to clang-cl and so an
/// error.
///
/// Mutation: give clang-tidy the cl command without the clang-cl reading,
/// or keep `/GL` in it; this test fails.
#[test]
#[cfg(windows)]
fn clang_tidy_reads_an_msvc_projects_flags_as_clang_cl() {
    if !llvm_tools_here() || require(Compiler::Msvc, Language::C, "x.c", "x.exe").is_none() {
        return;
    }
    let project = Project::new()
        .file(
            "Cuno.toml",
            &manifest(
                "cxx-std = \"c++23\"\n[build]\nwarnings-as-errors = true\n[profile.dev]\nlto = true\n",
            ),
        )
        .file("src/main.cpp", "int main() {}\n");
    let run = project.cuno(&["doctor", "--compiler", "msvc"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(
        run.stderr.ends_with("Finished no problems found\n"),
        "{}",
        run.stderr
    );
}

/// With `-q`, doctor prints only configuration warnings and problems, and
/// nothing when there is no problem (docs/en/specs/commands.md, "What
/// `cuno doctor` prints").
///
/// Mutation: print the findings under `-q`, or drop warnings or problems
/// under it; this test fails.
#[test]
#[cfg(windows)]
fn quiet_shows_only_warnings_and_problems() {
    if require(Compiler::Msvc, Language::C, "x.c", "x.exe").is_none() {
        return;
    }
    Project::new()
        .file("Cuno.toml", &manifest(""))
        .cuno(&["-q", "doctor", "--compiler", "msvc"])
        .assert(0, "", "");
    let run = Project::new()
        .file("Cuno.toml", &manifest("foo = 1\n"))
        .cuno(&["-q", "doctor", "--compiler", "nope"]);

    assert_eq!(run.code, Some(1), "{}", run.stderr);
    let lines: Vec<&str> = run.stderr.lines().collect();
    assert!(
        lines[0].starts_with("warning: unknown key `package.foo`"),
        "{}",
        run.stderr
    );
    assert!(
        lines.iter().any(|l| l.starts_with("error: ")),
        "{}",
        run.stderr
    );
    assert!(
        lines.iter().all(|l| l.starts_with("warning: ")
            || l.starts_with("error: ")
            || l.starts_with("help: ")
            || l.starts_with(" --> ")),
        "{}",
        run.stderr
    );
}

/// A batch file standing in for clang-tidy: it reports `version`, and
/// writes the arguments of every other run to `args.txt` beside itself, and
/// the `INCLUDE` it was run with to `include.txt`.
fn recording_tidy(version: &str) -> String {
    format!(
        "@echo off\r\n\
         if \"%~1\"==\"--version\" (echo LLVM ^(http://llvm.org/^):& echo   LLVM version {version}& exit /b 0)\r\n\
         echo %*>> \"%~dp0args.txt\"\r\n\
         echo %INCLUDE%>> \"%~dp0include.txt\"\r\n\
         exit /b 0\r\n"
    )
}

/// Doctor's clang-tidy check gives clang-tidy the command compile_commands.json
/// holds for a source, which is what `cuno lint` runs it with: `CUNO_TEST`
/// defined, each `INCLUDE` directory after the tool's own headers, and the
/// MSVC version (`docs/en/specs/toolchain.md`, "Minimum compiler
/// versions"); and runs it in the resolved environment, as the build runs.
///
/// Mutations:
/// - build doctor's check from the build's settings (no `CUNO_TEST`)
/// - build it without the include directories
/// - build it without the version compile_commands.json writes
/// - run clang-tidy without the resolved environment
///
/// Each of these makes this test fail.
#[test]
#[cfg(windows)]
fn clang_tidy_is_checked_on_compile_commands_json_s_command() {
    if require(Compiler::Msvc, Language::C, "x.c", "x.exe").is_none() {
        return;
    }
    let project = Project::new()
        .file("Cuno.toml", &manifest(""))
        .file("src/main.cpp", "int main() { return 0; }\n");
    let config = configured(&project, &[("clang-tidy", "")]);
    let project = project
        .file("fake/clang-tidy.cmd", &recording_tidy("22.1.8"))
        .file(".cuno/config.toml", &config);
    let doctor = project.cuno(&["doctor", "--compiler", "msvc"]);
    assert_eq!(doctor.code, Some(0), "{}", doctor.stderr);
    let given =
        std::fs::read_to_string(project.path().join("fake/args.txt")).expect("clang-tidy was run");

    let built = project.cuno(&["build", "--compiler", "msvc"]);
    assert_eq!(built.code, Some(0), "{}", built.stderr);
    let text = std::fs::read_to_string(project.path().join("compile_commands.json")).unwrap();
    let entries: serde_json::Value = serde_json::from_str(&text).unwrap();
    let arguments: Vec<&str> = entries[0]["arguments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a.as_str().unwrap())
        .collect();
    let carried: Vec<&str> = arguments
        .iter()
        .copied()
        .filter(|a| {
            a.starts_with("/imsvc")
                || a.starts_with("-fms-compatibility-version=")
                || a.contains("CUNO_TEST")
        })
        .collect();
    assert!(
        carried.iter().any(|a| a.contains("CUNO_TEST")),
        "{arguments:?}"
    );
    assert!(
        carried.iter().any(|a| a.starts_with("/imsvc")),
        "{arguments:?}"
    );
    assert!(
        carried
            .iter()
            .any(|a| a.starts_with("-fms-compatibility-version=")),
        "{arguments:?}"
    );
    for each in carried {
        assert!(
            given.contains(each),
            "clang-tidy was not given {each}: {given}"
        );
    }
    assert!(given.contains("--driver-mode=cl"), "{given}");
    let include = std::fs::read_to_string(project.path().join("fake/include.txt")).unwrap();
    let first = arguments
        .iter()
        .find_map(|a| a.strip_prefix("/imsvc"))
        .unwrap();
    assert!(include.contains(first), "INCLUDE was {include:?}");
}

/// A GCC cuno finds and selects, but cannot ask where its headers are, is
/// one the build refuses, so doctor reports it: preparing the environment
/// is a step of every compiler, not only of one with an MSVC toolset
/// (commands.md, "`cuno doctor`": "the selected compiler cannot build").
///
/// Mutation: skip preparing the environment when the compiler has no MSVC
/// toolset; this test fails.
#[test]
#[cfg(windows)]
fn a_gcc_the_build_refuses_is_a_problem() {
    let gcc = "@echo off\r\n\
               if \"%~1\"==\"-dumpfullversion\" (echo 15.2.0& exit /b 0)\r\n\
               if \"%~1\"==\"--version\" (echo gcc.exe ^(Rev1, Built by MSYS2 project^) 15.2.0& exit /b 0)\r\n\
               if \"%~1\"==\"-dumpmachine\" (echo x86_64-w64-mingw32& exit /b 0)\r\n\
               if \"%~1\"==\"-dM\" (echo #define _UCRT 1& exit /b 0)\r\n\
               exit /b 1\r\n";
    let project = Project::new().file("Cuno.toml", &manifest(""));
    let fake = project.path().join("fake/gcc.cmd");
    let config = format!("[toolchain.paths]\ngcc = '{}'\n", fake.display());
    let run = project
        .file("fake/gcc.cmd", gcc)
        .file(".cuno/config.toml", &config)
        .cuno(&["doctor", "--compiler", "gcc"]);
    let selected = format!(
        "    Selected gcc 15.2.0 (--compiler)\n             {}\n",
        fake.display()
    );
    assert!(run.stderr.starts_with(&selected), "{}", run.stderr);
    assert!(
        run.stderr.contains("did not say where its headers are"),
        "{}",
        run.stderr
    );
    assert_eq!(run.code, Some(1), "{}", run.stderr);
}

/// A `[toolchain.paths] gcc` with no file there is reported even while
/// another compiler is diagnosed: doctor looks for GCC whatever is asked
/// for, and a setting the user wrote that cannot be used is a problem
/// (commands.md, "`cuno doctor`").
///
/// Mutation: leave GCC's detection error unreported; this test fails.
#[test]
#[cfg(windows)]
fn a_configured_gcc_with_no_file_is_a_problem_whatever_is_diagnosed() {
    if require(Compiler::Msvc, Language::C, "x.c", "x.exe").is_none() {
        return;
    }
    let project = Project::new().file("Cuno.toml", &manifest(""));
    let missing = project.path().join("nowhere/gcc.exe");
    let config = format!("[toolchain.paths]\ngcc = '{}'\n", missing.display());
    let run = project
        .file(".cuno/config.toml", &config)
        .cuno(&["doctor", "--compiler", "msvc"]);
    assert!(
        run.stderr.contains("error: [toolchain.paths] gcc"),
        "{}",
        run.stderr
    );
    assert_eq!(run.code, Some(1), "{}", run.stderr);
}

/// `cuno doctor` on Linux selects GCC with nothing named and names Clang
/// as the other compiler, and with `--compiler clang` the reverse, each
/// with its version and nothing Windows-specific: no Visual Studio, Windows SDK
/// or standard library lines, and no msvc or clang-cl. Its one `Using`
/// line is the linker this machine has. clang-format and clang-tidy, which
/// this machine may not have, are left out of what is compared.
///
/// Mutations:
/// - drop the linker line
/// - give msvc an `Info` line on Linux
/// - give clang-cl an `Info` line on Linux
/// - report a Windows SDK there
/// - report an MSVC toolset there
///
/// Each of these makes this test fail.
#[test]
#[cfg(target_os = "linux")]
fn doctor_names_gcc_and_clang_and_nothing_of_windows() {
    let Some(here) = here::here() else { return };
    // The linker line names what this machine has (`build.md`, "The linker
    // on Linux"): mold, then lld, then the system's ld. GCC before 12.1
    // skips mold.
    let path = Env::from_process();
    let has = |name: &str| path.find_program(&[name], HostOs::Linux).is_some();
    let gcc_takes_mold = here
        .gcc_version
        .split('.')
        .map(|n| n.parse::<u32>().unwrap_or(0))
        .take(2)
        .collect::<Vec<_>>()
        >= vec![12, 1];
    let linker = |takes_mold: bool| match (takes_mold && has("ld.mold"), has("ld.lld")) {
        (true, _) => "       Using linker mold ",
        (false, true) => "       Using linker lld ",
        (false, false) => "       Using linker the system's ld (neither mold nor lld found)",
    };
    for (args, selected, path, linker, other) in [
        (
            &["doctor"][..],
            format!("gcc {} (automatic selection)", here.gcc_version),
            here.gcc.display().to_string(),
            linker(gcc_takes_mold),
            format!("clang {}", here.clang_version),
        ),
        (
            &["doctor", "--compiler", "clang"][..],
            format!("clang {} (--compiler)", here.clang_version),
            here.clang.display().to_string(),
            linker(true),
            format!("gcc {}", here.gcc_version),
        ),
    ] {
        let run = here::cuno(&here::package(""), &here, args);
        let shown: Vec<&str> = run
            .stderr
            .lines()
            .filter(|l| !l.contains("clang-format") && !l.contains("clang-tidy"))
            .filter(|l| !l.starts_with("    Finished "))
            .collect();
        assert_eq!(shown.len(), 4, "{args:?}:\n{}", run.stderr);
        assert_eq!(
            [shown[0], shown[1], shown[3]],
            [
                format!("    Selected {selected}"),
                format!("             {path}"),
                format!("        Info {other} (not selected)"),
            ],
            "{args:?}:\n{}",
            run.stderr
        );
        assert!(shown[2].starts_with(linker), "{args:?}:\n{}", run.stderr);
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

/// `cuno doctor --compiler msvc` on Linux reports msvc as a problem with
/// its help (exit code 1, as for every problem doctor finds), and has
/// `Info` lines for gcc and clang only. clang-format and clang-tidy, which
/// this machine may not have, are left out of what is compared.
///
/// Mutation: give msvc or clang-cl an `Info` line on Linux (drop the
/// `builds_for` filter in `doctor`); this test fails.
#[test]
#[cfg(target_os = "linux")]
fn doctor_reports_msvc_as_not_available() {
    let Some(here) = here::here() else { return };
    let run = here::cuno(&here::package(""), &here, &["doctor", "--compiler", "msvc"]);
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

/// cuno doctor in `dir` of `p`.
fn doctor_in(p: &Project, dir: &str) -> Run {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_cuno"));
    cmd.arg("doctor").current_dir(p.path().join(dir));
    p.run_command(cmd)
}

/// At a workspace's root, doctor diagnoses the compiler the members
/// select, not the one the root's own settings name
/// (`docs/en/specs/commands.md`, "`cuno doctor`").
///
/// Mutation: select for the root's settings rather than the first
/// member's; this test fails.
#[test]
fn at_a_workspace_root_the_members_compiler_is_diagnosed() {
    let [root, member, ..] = &support::selectable_compilers()[..] else {
        return;
    };
    let p = support::workspace_of(
        &[("engine", &format!("[toolchain]\ncompiler = \"{member}\"\n"))],
        &format!("[workspace.toolchain]\ncompiler = \"{root}\"\n"),
    );
    let run = doctor_in(&p, ".");
    assert!(
        run.stderr.contains(&format!("Selected {member} ")),
        "{}",
        run.stderr
    );
}

/// Inside a member, doctor diagnoses that member's compiler; at the root,
/// the first member's (`docs/en/specs/commands.md`, "`cuno doctor`").
///
/// Mutations:
/// - diagnose the first member inside every member
/// - diagnose the last member at the root
///
/// Each makes this test fail.
#[test]
fn inside_a_member_that_member_is_diagnosed() {
    let [first, second, ..] = &support::selectable_compilers()[..] else {
        return;
    };
    let uses = |name: &str| format!("[toolchain]\ncompiler = \"{name}\"\n");
    let p = support::workspace_of(&[("a", &uses(first)), ("b", &uses(second))], "");
    for (dir, selected) in [(".", first), ("a", first), ("b", second)] {
        let run = doctor_in(&p, dir);
        assert!(
            run.stderr.contains(&format!("Selected {selected} ")),
            "{dir}: {}",
            run.stderr
        );
    }
}

/// A member that selects no compiler is reported once, as the build
/// reports it, though another member fails the same way.
///
/// Mutation: report every member's failure; this test fails.
#[test]
fn a_failure_two_members_share_is_reported_once() {
    let unknown = "[toolchain]\ncompiler = \"nonesuch\"\n";
    let p = support::workspace_of(&[("a", unknown), ("b", unknown)], "");
    let run = doctor_in(&p, ".");
    assert_eq!(run.code, Some(1), "{}", run.stderr);
    assert_eq!(
        run.stderr.matches("`nonesuch`").count(),
        1,
        "{}",
        run.stderr
    );
}

/// Members that select different compilers are a problem wherever doctor
/// runs in the workspace, and so is a member that selects none, as the
/// build refuses both (`docs/en/specs/commands.md`, "`cuno doctor`").
///
/// Mutations:
/// - leave out the comparison of the members' compilers
/// - leave out the error of a member that selects none
/// - select only for the member diagnosed
/// - select for the member diagnosed without its own `[toolchain.version]`
///
/// Each makes this test fail.
#[test]
fn members_that_select_different_compilers_are_a_problem() {
    let [first, second, ..] = &support::selectable_compilers()[..] else {
        return;
    };
    let uses = |name: &str| format!("[toolchain]\ncompiler = \"{name}\"\n");
    let p = support::workspace_of(&[("a", &uses(first)), ("b", &uses(second))], "");
    for dir in [".", "a", "b"] {
        let run = doctor_in(&p, dir);
        assert_eq!(run.code, Some(1), "{dir}: {}", run.stderr);
        assert!(
            run.stderr.contains("select different compilers"),
            "{dir}: {}",
            run.stderr
        );
    }
    // No version of any compiler meets this.
    let none = format!(
        "{}\n[toolchain.version]\nmsvc = \">=999\"\nclang = \">=999\"\n\
         clang-cl = \">=999\"\ngcc = \">=999\"\napple-clang = \">=999\"\n",
        uses(first)
    );
    // A member that selects none, diagnosed at the root, where it is the
    // first, and from another member: the error names the version
    // requirement no copy meets.
    let p = support::workspace_of(&[("a", &none), ("b", &uses(first))], "");
    for dir in [".", "b"] {
        let run = doctor_in(&p, dir);
        assert_eq!(run.code, Some(1), "{dir}: {}", run.stderr);
        assert!(run.stderr.contains(">=999"), "{dir}: {}", run.stderr);
    }
}
