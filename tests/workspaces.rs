//! cuno run as a process in a workspace of several packages: what a member
//! builds, where its output and lock go, and what a workspace refuses
//! (`docs/en/specs/manifest.md`, "Workspaces (`[workspace]`)").

mod support;

use std::process::Command;

use support::compilers::{Compiler, Language, require};
use support::{Project, Run};

const COMPILERS: &[(&str, Compiler)] = &[
    #[cfg(windows)]
    ("msvc", Compiler::Msvc),
    ("clang", Compiler::Clang),
    #[cfg(target_os = "linux")]
    ("gcc", Compiler::Gcc),
    #[cfg(target_os = "macos")]
    ("apple-clang", Compiler::AppleClang),
];

/// The first compiler here, by its `--compiler` name.
fn compiler() -> Option<&'static str> {
    COMPILERS
        .iter()
        .find(|(_, c)| require(*c, Language::Cxx, "x.cpp", "x.exe").is_some())
        .map(|(name, _)| *name)
}

/// A workspace of `engine`, a static library, and `game`, which uses it by
/// path.
fn workspace() -> Project {
    Project::new()
        .file("Cuno.toml", "[workspace]\nmembers = [\"engine\", \"game\"]\n")
        .file(
            "engine/Cuno.toml",
            "[package]\nname = \"engine\"\nversion = \"0.1.0\"\n\n[lib]\nkind = \"static\"\n",
        )
        .file("engine/include/engine.h", "int engine_value();\n")
        .file("engine/src/engine.cpp", "int engine_value() { return 42; }\n")
        .file(
            "game/Cuno.toml",
            "[package]\nname = \"game\"\nversion = \"0.1.0\"\n\n[dependencies]\nengine = { path = \"../engine\" }\n",
        )
        .file(
            "game/src/main.cpp",
            "#include <cstdio>\n#include <engine.h>\nint main() { std::printf(\"%d\\n\", engine_value()); }\n",
        )
}

/// cuno with `args` in `dir` of `p`.
fn cuno_in(p: &Project, dir: &str, args: &[&str]) -> Run {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_cuno"));
    cmd.args(args).current_dir(p.path().join(dir));
    p.run_command(cmd)
}

/// Inside a member, the build commands act on that member and what it
/// uses, with the workspace root's `target/` and `Cuno.lock`: nothing is
/// written in the member (`docs/en/specs/manifest.md`, "What is shared").
///
/// Mutation: put the output or the lock in the member, or resolve the
/// member alone; this test fails.
#[test]
fn a_member_builds_into_the_workspace_s_target_and_lock() {
    let Some(name) = compiler() else { return };
    let p = workspace();
    let run = cuno_in(&p, "game", &["-q", "run", "--compiler", name]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(run.stdout.trim(), "42");
    assert!(p.path().join("target").is_dir());
    assert!(!p.path().join("game/target").exists());
    let lock = std::fs::read_to_string(p.path().join("Cuno.lock")).unwrap();
    assert!(
        lock.contains("name = \"engine\"") && lock.contains("name = \"game\""),
        "{lock}"
    );
    assert!(!p.path().join("game/Cuno.lock").exists());
}

/// What a workspace refuses, each with exit code 3: a package inside it
/// that no member or exclusion names, a member naming its own output
/// directory, and, until every member is built from there, a build at the
/// root (`docs/en/specs/manifest.md`, "Workspaces (`[workspace]`)").
///
/// Mutation: build the unlisted package alone, accept the member's
/// `target-dir`, or build nothing at the root and succeed; this test fails.
#[test]
fn what_a_workspace_refuses() {
    let p = workspace().file(
        "stray/Cuno.toml",
        "[package]\nname = \"stray\"\nversion = \"0.1.0\"\n",
    );
    let stray = cuno_in(&p, "stray", &["build"]);
    assert_eq!(stray.code, Some(3), "{}", stray.stderr);
    assert!(
        stray
            .stderr
            .contains("neither its `members` nor its `exclude` names it"),
        "{}",
        stray.stderr
    );
    let root = cuno_in(&p, ".", &["build"]);
    assert_eq!(root.code, Some(3), "{}", root.stderr);
    assert!(
        root.stderr.contains("holds no package of its own"),
        "{}",
        root.stderr
    );

    let p = workspace().file(
        "game/Cuno.toml",
        "[package]\nname = \"game\"\nversion = \"0.1.0\"\n\n[build]\ntarget-dir = \"out\"\n",
    );
    let own = cuno_in(&p, "game", &["build"]);
    assert_eq!(own.code, Some(3), "{}", own.stderr);
    assert!(
        own.stderr.contains("is not used in a workspace"),
        "{}",
        own.stderr
    );
}

/// The dependency commands inside a member resolve the whole workspace
/// too: `cuno fetch`, `cuno update` and `cuno tree` write and read the one
/// `Cuno.lock` at the root, never one in the member, so `--locked` agrees
/// with a build's (`docs/en/specs/manifest.md`, "What is shared").
///
/// Mutation: resolve the member alone in the dependency commands, or write
/// their lock in the member; this test fails.
#[test]
fn the_dependency_commands_keep_the_root_s_lock() {
    let p = workspace();
    for command in [&["fetch"][..], &["update"], &["tree", "--locked"]] {
        let run = cuno_in(&p, "game", command);
        assert_eq!(run.code, Some(0), "{command:?}: {}", run.stderr);
        assert!(p.path().join("Cuno.lock").is_file(), "{command:?}");
        assert!(!p.path().join("game/Cuno.lock").exists(), "{command:?}");
    }
    let tree = cuno_in(&p, "game", &["tree"]);
    assert!(tree.stdout.contains("engine v0.1.0"), "{}", tree.stdout);
}
