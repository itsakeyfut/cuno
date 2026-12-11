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
/// that no member or exclusion names, and a member naming its own output
/// directory (`docs/en/specs/manifest.md`, "Workspaces (`[workspace]`)").
///
/// Mutation: build the unlisted package alone, or accept the member's
/// `target-dir`; this test fails.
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

/// The workspace with `editor`, a second program using `engine`.
fn three() -> Project {
    workspace()
        .file(
            "Cuno.toml",
            "[workspace]\nmembers = [\"engine\", \"game\", \"editor\"]\n",
        )
        .file(
            "editor/Cuno.toml",
            "[package]\nname = \"editor\"\nversion = \"0.1.0\"\n\n[dependencies]\nengine = { path = \"../engine\" }\n",
        )
        .file(
            "editor/src/main.cpp",
            "#include <cstdio>\n#include <engine.h>\nint main() { std::printf(\"editor %d\\n\", engine_value()); }\n",
        )
        .file(
            "game/tests/value.cpp",
            "#include <cuno/test.hpp>\n#include <engine.h>\n\
             static cuno::test::suite s = [] { cuno::test::test(\"value\", [] {\n\
             cuno::test::expect(cuno::test::eq(engine_value(), 42)); }); };\n",
        )
}

/// At the root, every member is built in one graph, `engine` once, into
/// the root's `target/`; `-p` builds and runs the members it names; and
/// `cuno test` runs every member's tests (`docs/en/specs/manifest.md`,
/// "Locating the workspace and choosing targets", "What is shared").
///
/// Mutation: build only the first member at the root, compile `engine`
/// once per member, run a member `-p` did not name, or test only one
/// member; this test fails.
#[test]
fn the_root_builds_every_member_once() {
    let Some(name) = compiler() else { return };
    let p = three();
    let run = cuno_in(&p, ".", &["build", "--compiler", name]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    for member in ["engine", "game", "editor"] {
        assert!(
            run.stderr.contains(&format!("Compiling {member} v0.1.0")),
            "{}",
            run.stderr
        );
    }
    assert_eq!(
        run.stderr.matches("Compiling engine").count(),
        1,
        "{}",
        run.stderr
    );
    assert_eq!(run.stderr.matches("Finished").count(), 1, "{}", run.stderr);
    let game = cuno_in(&p, ".", &["-q", "run", "-p", "editor", "--compiler", name]);
    assert_eq!(game.code, Some(0), "{}", game.stderr);
    assert_eq!(game.stdout.trim(), "editor 42");
    let test = cuno_in(&p, ".", &["test", "--compiler", name]);
    assert_eq!(test.code, Some(0), "{}", test.stderr);
    assert!(test.stderr.contains("test value ... ok"), "{}", test.stderr);
}

/// What choosing members refuses: `-p` naming no member (exit code 3) or
/// used outside a workspace (exit code 2), and `cuno run` at the root
/// with two members holding a program and no `-p` (exit code 2)
/// (`docs/en/specs/manifest.md`, "Locating the workspace and choosing
/// targets").
///
/// Mutation: ignore an unknown `-p`, accept `-p` outside a workspace, or
/// let `cuno run` pick a member; this test fails.
#[test]
fn what_choosing_members_refuses() {
    let p = three();
    let unknown = cuno_in(&p, ".", &["build", "-p", "nope"]);
    assert_eq!(unknown.code, Some(3), "{}", unknown.stderr);
    assert!(
        unknown.stderr.contains("`nope` is not a member"),
        "{}",
        unknown.stderr
    );
    let which = cuno_in(&p, ".", &["run"]);
    assert_eq!(which.code, Some(2), "{}", which.stderr);
    assert!(
        which
            .stderr
            .contains("more than one member has a program to run: game, editor"),
        "{}",
        which.stderr
    );
    let alone = Project::new()
        .file(
            "Cuno.toml",
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\n",
        )
        .file("src/main.cpp", "int main() {}\n");
    let outside = cuno_in(&alone, ".", &["build", "-p", "app"]);
    assert_eq!(outside.code, Some(2), "{}", outside.stderr);
}

/// Members built together that disagree on `runtime` for a dependency
/// they share, or both make an executable of one name, are refused before
/// anything is built (`docs/en/specs/manifest.md`, "What is shared").
///
/// Mutation: skip comparing the members' settings, or keep the first of
/// two steps making one output; this test fails.
#[test]
fn members_that_cannot_share_a_build_are_refused() {
    let Some(name) = compiler() else { return };
    let p = three().file(
        "editor/Cuno.toml",
        "[package]\nname = \"editor\"\nversion = \"0.1.0\"\n\n[build]\nruntime = \"static\"\n\n[dependencies]\nengine = { path = \"../engine\" }\n",
    );
    let differ = cuno_in(&p, ".", &["build", "--compiler", name]);
    assert_eq!(differ.code, Some(3), "{}", differ.stderr);
    assert!(
        differ
            .stderr
            .contains("both use `engine`, but would build it with `runtime`"),
        "{}",
        differ.stderr
    );
    let p = three().file(
        "editor/Cuno.toml",
        "[package]\nname = \"editor\"\nversion = \"0.1.0\"\n\n[[bin]]\nname = \"game\"\npath = \"src/main.cpp\"\n\n[dependencies]\nengine = { path = \"../engine\" }\n",
    );
    let clash = cuno_in(&p, ".", &["build", "--compiler", name]);
    assert_eq!(clash.code, Some(3), "{}", clash.stderr);
    assert!(clash.stderr.contains("would both make"), "{}", clash.stderr);
}
