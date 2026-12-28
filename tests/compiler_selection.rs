//! Selection and the standard library check on a real machine: the Clang the
//! test support uses, with the real Visual Studio and its standard library;
//! on Linux, `cuno check`'s choice between GCC and Clang.

// The helpers and imports of the Windows tests go unused elsewhere; on
// Windows, where every test here compiles, clippy still finds dead code.
#![cfg_attr(not(windows), allow(dead_code, unused_imports))]

mod support;

#[cfg(target_os = "linux")]
use support::here;

use std::path::PathBuf;

use cuno_core::Env;
use cuno_toolchain::flags::{
    BuildSettings, CompileInput, Lang, Mode, OptLevel, ProfileSettings, Runtime, Standard, Warnings,
};
use cuno_toolchain::llvm::{ExplicitPaths, find_llvm_tools};
use cuno_toolchain::msvc::{self, SystemRegistry};
use cuno_toolchain::probe::{self, ProbeInputs};
use cuno_toolchain::select::{self, Choices, CompilerKind, Constraints, Found, Selected};
use cuno_toolchain::{HostOs, SystemRunner, Target, ToolchainError};
use support::compilers::{Compiler, Language, require};

/// `kind` selected on this machine, with the reference's LLVM first on
/// `PATH`, and the environment it builds in; `None` when skipped.
fn selected(kind: CompilerKind) -> Option<(Selected, Env)> {
    let compiler = match kind {
        CompilerKind::ClangCl => Compiler::ClangCl,
        _ => Compiler::Clang,
    };
    let reference = PathBuf::from(require(compiler, Language::C, "x.c", "x.exe")?.get_program());
    let process = Env::from_process();
    let mut path = vec![reference.parent().unwrap().to_owned()];
    path.extend(std::env::split_paths(
        process.get("PATH").unwrap_or_default(),
    ));
    let env = process.with("PATH", std::env::join_paths(path).unwrap());

    let installs = msvc::find_installations(&env, &SystemRunner::new()).unwrap();
    let llvm = find_llvm_tools(
        &env,
        HostOs::Windows,
        &ExplicitPaths::default(),
        &cuno_toolchain::llvm::Tool::ALL,
        &installs,
        &SystemRunner::new(),
    )
    .unwrap();
    let choices = Choices {
        cli: Some(kind.name().to_owned()),
        ..Default::default()
    };
    let found = Found {
        installs: &installs,
        llvm: &llvm,
        gcc: &[],
        explicit_msvc: None,
    };
    let selected =
        select::select(&choices, found, &Constraints::default(), HostOs::Windows).unwrap();
    let sdk = msvc::find_windows_sdk(&env, &SystemRegistry).unwrap();
    let resolved = msvc::resolve(selected.msvc.as_ref().unwrap(), &sdk);
    Some((selected, resolved.apply(&env)))
}

/// Probes `selected` for a C++20 project with `defines` and, unless
/// `rtti`, RTTI off, as the build would compile it.
fn probe(
    selected: &Selected,
    env: &Env,
    defines: &[&str],
    rtti: bool,
) -> Result<(), ToolchainError> {
    let scratch = tempfile::tempdir().unwrap();
    let build = BuildSettings {
        warnings: Warnings::Default,
        warnings_as_errors: false,
        hardening: cuno_toolchain::flags::Hardening::None,
        defines: defines.iter().map(|d| (*d).to_owned()).collect(),
        include_dirs: vec![],
        links: vec![],
        lib_dirs: vec![],
        link_flags: vec![],
        flags: vec![],
        runtime: Runtime::Dynamic,
        linker: cuno_toolchain::flags::Linker::Default,
        exceptions: true,
        rtti,
    };
    let profile = ProfileSettings {
        opt_level: OptLevel::O0,
        debug_info: false,
        debug_assertions: true,
        lto: false,
        sanitize: Default::default(),
        coverage: false,
    };
    let input = CompileInput {
        kind: selected.kind,
        target: Target::native(HostOs::Windows).unwrap(),
        lang: Lang::Cxx,
        standard: Standard::Cxx20,
        build: &build,
        profile: &profile,
        include_dirs: &[],
        system_include_dirs: &[],
        test: false,
        library: None,
        mode: Mode::Check,
    };
    probe::check(
        selected,
        env,
        ProbeInputs {
            scratch: scratch.path(),
            input: &input,
            cwd: scratch.path(),
        },
        &SystemRunner::new(),
    )
}

/// The Clang the test support uses (on CI the pinned LLVM) is accepted by
/// the installed MSVC standard library, through clang and clang-cl alike,
/// including for a project built without RTTI; one pretending to be Clang 1
/// is rejected with the version the library asks for, unless the project
/// allows the mismatch as the library permits.
///
/// Mutation: treat the probe's failure as passing, or drop the build's flags
/// from the probe; this test fails.
#[test]
#[cfg(windows)]
fn the_standard_library_decides_which_clang_it_accepts() {
    for kind in [CompilerKind::Clang, CompilerKind::ClangCl] {
        let Some((selected, env)) = selected(kind) else {
            continue;
        };
        probe(&selected, &env, &[], true).unwrap_or_else(|e| panic!("{kind:?}: {e}"));
        probe(&selected, &env, &["_HAS_STATIC_RTTI=0"], false)
            .unwrap_or_else(|e| panic!("{kind:?} without RTTI: {e}"));

        let err = probe(&selected, &env, &["__clang_major__=1"], true).unwrap_err();
        assert!(
            matches!(
                &err,
                ToolchainError::RejectedByStl {
                    needed: Some(_),
                    ..
                }
            ),
            "{kind:?}: {err:?}"
        );
        probe(
            &selected,
            &env,
            &[
                "__clang_major__=1",
                "_ALLOW_COMPILER_AND_STL_VERSION_MISMATCH",
            ],
            true,
        )
        .unwrap_or_else(|e| panic!("{kind:?}: {e}"));
    }
}

/// `cuno check` with no compiler named checks with GCC, by automatic
/// selection, and `--compiler clang` with Clang, each the version the
/// compiler itself reports; neither needs Visual Studio.
///
/// Mutation: give Linux another default than GCC, or ask a Linux GCC for
/// `_mingw.h` (it is then judged not to run); this test fails.
#[test]
#[cfg(target_os = "linux")]
fn check_selects_gcc_by_default_and_clang_when_asked() {
    let Some(here) = here::here() else { return };
    let p = here::package("");
    let run = here::cuno(&p, &here, &["check"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let line = format!("    Checking app v0.1.0 (gcc {})\n", here.gcc_version);
    assert!(run.stderr.starts_with(&line), "{}", run.stderr);
    support::assert_compiled_with(p.path(), Compiler::Gcc, "no compiler named");

    let run = here::cuno(&p, &here, &["check", "--compiler", "clang"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let line = format!("    Checking app v0.1.0 (clang {})\n", here.clang_version);
    assert!(run.stderr.starts_with(&line), "{}", run.stderr);
    support::assert_compiled_with(p.path(), Compiler::Clang, "--compiler clang");
}

/// `msvc` and `clang-cl` asked for on Linux are an error naming the
/// compiler (exit code 3), from `--compiler` and from `Cuno.toml` alike,
/// with GCC and Clang there to fall back to.
///
/// Mutations:
/// - fall back to GCC for `msvc`
/// - fall back to GCC for `clang-cl`
/// - reword the error
/// - reword its help
///
/// Each of these makes this test fail.
#[test]
#[cfg(target_os = "linux")]
fn msvc_and_clang_cl_are_not_available() {
    let Some(here) = here::here() else { return };
    for name in ["msvc", "clang-cl"] {
        let expected =
            format!("error: `{name}` is not available on Linux\nhelp: use gcc or clang\n");
        here::cuno(&here::package(""), &here, &["check", "--compiler", name])
            .assert(3, "", &expected);
        let p = here::package(&format!("\n[toolchain]\ncompiler = \"{name}\"\n"));
        here::cuno(&p, &here, &["check"]).assert(3, "", &expected);
    }
}

/// `[toolchain.version] gcc` that the GCC found does not satisfy is an
/// error naming both (exit code 3); one it satisfies checks with it.
///
/// Mutation: skip `[toolchain.version]` for GCC; this test fails.
#[test]
#[cfg(target_os = "linux")]
fn a_gcc_version_requirement_is_held_to() {
    let Some(here) = here::here() else { return };
    let p = here::package("\n[toolchain.version]\ngcc = \">99\"\n");
    here::cuno(&p, &here, &["check"]).assert(
        3,
        "",
        &format!(
            "error: no gcc found satisfies >=10.0.0 (cuno's minimum) and >99 ([toolchain.version] gcc); found {}\n\
             help: install a gcc that satisfies it, or change [toolchain.version] gcc\n",
            here.gcc_version
        ),
    );
    let p = here::package(&format!(
        "\n[toolchain.version]\ngcc = \"={}\"\n",
        here.gcc_version
    ));
    let run = here::cuno(&p, &here, &["check"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
}
