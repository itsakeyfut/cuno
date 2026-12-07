//! The GCC and Clang a test on Linux selects from, as the test support
//! finds them, with the versions read from the compilers themselves, apart
//! from cuno's detection (`docs/en/specs/toolchain.md`, "Linux (M8)").

use std::path::PathBuf;
use std::process::Command;

use super::compilers::{Compiler, Language, gcc_dir, require_driver};
use super::{Project, Run};

/// A GCC and a Clang to select from, as the test support found them.
pub struct Here {
    /// `gcc`'s full path.
    pub gcc: PathBuf,
    /// What `gcc -dumpfullversion` prints.
    pub gcc_version: String,
    /// `clang`'s full path.
    pub clang: PathBuf,
    /// The `<n>.<n>.<n>` after `version` on `clang --version`'s first line.
    pub clang_version: String,
    /// `PATH` with GCC's and Clang's directories first, so cuno finds the
    /// copies the versions were read from.
    pub path: String,
}

/// What [`Here`] holds, or `None` when a compiler is missing and the test
/// is skipped.
pub fn here() -> Option<Here> {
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
pub fn package(extra: &str) -> Project {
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
pub fn cuno(p: &Project, here: &Here, args: &[&str]) -> Run {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_cuno"));
    cmd.args(args);
    p.run_command_with(cmd, &[("PATH", &here.path)])
}
