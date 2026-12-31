//! cuno run as a process in a workspace of several packages: what a member
//! builds, where its output and lock go, and what a workspace refuses
//! (`docs/en/specs/manifest.md`, "Workspaces (`[workspace]`)").

mod support;

use std::process::Command;

use support::compilers::{Compiler, Language, require, require_llvm_tool};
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
            "#include <cuno/test.h>\n#include <engine.h>\n\
             cuno_test(\"value\") { cuno_check_eq(engine_value(), 42); }\n",
        )
}

/// At the root, every member is built in one graph, `engine` once, into
/// the root's `target/`; `-p` builds and runs the members it names; and
/// `cuno test` runs every member's tests (`docs/en/specs/manifest.md`,
/// "Locating the workspace and choosing targets", "What is shared").
///
/// Mutations:
/// - build only the first member at the root
/// - compile `engine` once per member
/// - run a member `-p` did not name
/// - test only one member
/// - keep one member's suites alone in the JUnit report
///
/// Each of these makes this test fail.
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
    let test = cuno_in(&p, ".", &["test", "--compiler", name, "--junit", "j.xml"]);
    assert_eq!(test.code, Some(0), "{}", test.stderr);
    assert!(test.stderr.contains("test value ... ok"), "{}", test.stderr);
    // The JUnit report holds every member's suites, not the last one's.
    let report = std::fs::read_to_string(p.path().join("j.xml")).unwrap();
    for member in ["engine", "game", "editor"] {
        assert!(
            report.contains(&format!("<testsuite name=\"{member}\"")),
            "{member}: {report}"
        );
    }
    assert!(report.contains("classname=\"game\""), "{report}");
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

/// Members built together that disagree on `exceptions` for a dependency
/// they share, or both make an executable of one name, are refused before
/// anything is built (`docs/en/specs/manifest.md`, "What is shared"). The
/// workspace's compile_commands.json is still written first
/// (`docs/en/specs/build.md`, "Output").
///
/// Mutation: skip comparing the members' settings, keep the first of two
/// steps making one output, or return the members' refusal before
/// compile_commands.json is written; this test fails.
#[test]
fn members_that_cannot_share_a_build_are_refused() {
    let Some(name) = compiler() else { return };
    let p = three().file(
        "editor/Cuno.toml",
        // `exceptions` rather than `runtime`: macOS refuses a static
        // runtime before the members are compared, compile_commands.json
        // included (`build.md`, "Linking").
        "[package]\nname = \"editor\"\nversion = \"0.1.0\"\n\n[build]\nexceptions = false\n\n[dependencies]\nengine = { path = \"../engine\" }\n",
    );
    let differ = cuno_in(&p, ".", &["build", "--compiler", name]);
    assert_eq!(differ.code, Some(3), "{}", differ.stderr);
    assert!(
        differ
            .stderr
            .contains("both use `engine`, but would build it with `exceptions`"),
        "{}",
        differ.stderr
    );
    assert!(p.path().join("compile_commands.json").is_file());
    let p = three().file(
        "editor/Cuno.toml",
        "[package]\nname = \"editor\"\nversion = \"0.1.0\"\n\n[[bin]]\nname = \"game\"\npath = \"src/main.cpp\"\n\n[dependencies]\nengine = { path = \"../engine\" }\n",
    );
    let clash = cuno_in(&p, ".", &["build", "--compiler", name]);
    assert_eq!(clash.code, Some(3), "{}", clash.stderr);
    assert!(clash.stderr.contains("would both make"), "{}", clash.stderr);
}

/// A workspace with no members has nothing to build at its root: an error
/// saying so (exit code 3), not a crash (`docs/en/specs/manifest.md`, "Root
/// and members").
///
/// Mutation: let the build go on with no member; this test fails (cuno
/// panics, exit code 101).
#[test]
fn a_workspace_with_no_members_says_so() {
    let p = Project::new().file("Cuno.toml", "[workspace]\nmembers = []\n");
    for command in ["build", "check", "test", "run"] {
        let run = cuno_in(&p, ".", &[command]);
        assert_eq!(run.code, Some(3), "{command}: {}", run.stderr);
        assert!(
            run.stderr.contains("has no members to build"),
            "{}",
            run.stderr
        );
    }
}

/// A member that is not built still has to select a compiler, as the
/// workspace builds with one (`docs/en/specs/manifest.md`, "What is
/// shared"): its own `[toolchain.version]` stops a build of another
/// member, and of two that select none, the first is the one reported.
///
/// Mutations:
/// - go on when a member not built selects no compiler
/// - check a member against the root's `[toolchain.version]`
/// - keep selecting after the first member that selects none
///
/// Each makes this test fail.
#[test]
fn a_member_not_built_that_selects_no_compiler_stops_the_build() {
    let Some(name) = compiler() else { return };
    let p = workspace()
        .file(
            "Cuno.toml",
            &format!(
                "[workspace]\nmembers = [\"engine\", \"game\", \"tool\"]\n\n\
                 [workspace.toolchain]\ncompiler = \"{name}\"\n"
            ),
        )
        // No version of any compiler meets this.
        .file(
            "game/Cuno.toml",
            "[package]\nname = \"game\"\nversion = \"0.1.0\"\n\n\
             [dependencies]\nengine = { path = \"../engine\" }\n\n\
             [toolchain.version]\nmsvc = \">=999\"\nclang = \">=999\"\n\
             clang-cl = \">=999\"\ngcc = \">=999\"\napple-clang = \">=999\"\n",
        )
        .file(
            "tool/Cuno.toml",
            "[package]\nname = \"tool\"\nversion = \"0.1.0\"\n\n\
             [toolchain]\ncompiler = \"no-such-compiler\"\n",
        )
        .file("tool/src/main.cpp", "int main() {}\n");
    let run = cuno_in(&p, ".", &["build", "-p", "engine"]);
    assert_eq!(run.code, Some(3), "{}", run.stderr);
    assert!(run.stderr.contains(">=999"), "{}", run.stderr);
    assert!(!run.stderr.contains("no-such-compiler"), "{}", run.stderr);
}

/// Each member's own `[toolchain] compiler` chooses its compiler wherever
/// it is built from, and a workspace whose members choose different ones
/// is refused, even for a member built alone: the root's
/// compile_commands.json describes every member with one compiler
/// (`docs/en/specs/manifest.md`, "What is shared").
///
/// Mutations:
/// - ready every member with the root's settings
/// - skip the comparison
/// - compare only the members built
/// - let `place_members` list only the project
/// - let `select_members` stop after the first member
///
/// Each makes this test fail.
#[test]
fn a_member_s_own_compiler_is_used_from_the_root() {
    let here: Vec<&str> = COMPILERS
        .iter()
        .filter(|(_, c)| require(*c, Language::Cxx, "x.cpp", "x.exe").is_some())
        .map(|(name, _)| *name)
        .collect();
    let [first, second, ..] = here[..] else {
        return;
    };
    let with = |member: &str, compiler: &str| {
        let rest = match member {
            "engine" => "[lib]\nkind = \"static\"\n",
            _ => "[dependencies]\nengine = { path = \"../engine\" }\n",
        };
        (
            format!("{member}/Cuno.toml"),
            format!(
                "[package]\nname = \"{member}\"\nversion = \"0.1.0\"\n\n[toolchain]\ncompiler = \"{compiler}\"\n\n{rest}"
            ),
        )
    };
    let mut p = three();
    for member in ["engine", "game", "editor"] {
        let (file, text) = with(member, second);
        p = p.file(&file, &text);
    }
    let editor = cuno_in(&p, ".", &["build", "-p", "editor"]);
    assert_eq!(editor.code, Some(0), "{}", editor.stderr);
    assert!(
        editor
            .stderr
            .contains(&format!("Compiling editor v0.1.0 ({second} ")),
        "{}",
        editor.stderr
    );
    let (game_file, game_text) = with("game", first);
    let p = p.file(&game_file, &game_text);
    // `game` is not built, and still refused.
    let alone = cuno_in(&p, ".", &["build", "-p", "editor"]);
    assert_eq!(alone.code, Some(3), "{}", alone.stderr);
    assert!(
        alone.stderr.contains("select different compilers"),
        "{}",
        alone.stderr
    );
}

/// A dependency two members share that would be built two ways is named:
/// a member another uses, with other binary-compatibility settings, or a
/// dependency each member's profile would build otherwise
/// (`docs/en/specs/manifest.md`, "What is shared").
///
/// Mutation: leave a member out of what the members share, or report a
/// differently built dependency as two packages making one output; this
/// test fails.
#[test]
fn a_dependency_built_two_ways_is_named() {
    let Some(name) = compiler() else { return };
    let p = three().file(
        "engine/Cuno.toml",
        "[package]\nname = \"engine\"\nversion = \"0.1.0\"\n\n[lib]\nkind = \"static\"\n\n[build]\nruntime = \"static\"\n",
    );
    let member = cuno_in(&p, ".", &["build", "--compiler", name]);
    assert_eq!(member.code, Some(3), "{}", member.stderr);
    assert!(
        member
            .stderr
            .contains("both use `engine`, but would build it with `runtime`"),
        "{}",
        member.stderr
    );
    let p = three().file(
        "editor/Cuno.toml",
        "[package]\nname = \"editor\"\nversion = \"0.1.0\"\n\n[profile.dev]\nopt-level = 2\n\n[dependencies]\nengine = { path = \"../engine\" }\n",
    );
    let profile = cuno_in(&p, ".", &["build", "--compiler", name]);
    assert_eq!(profile.code, Some(3), "{}", profile.stderr);
    assert!(
        profile
            .stderr
            .contains("`engine` would be built differently"),
        "{}",
        profile.stderr
    );
}

/// A member's program runs in that member's directory, `-p` naming one
/// member twice runs it once, a failing test in one member fails
/// `cuno test` though another's pass, and `cuno clean` at the root removes
/// the workspace's output (`docs/en/specs/manifest.md`, "What is shared").
///
/// Mutations:
/// - run the program where cuno ran
/// - count `-p editor -p editor` as two members
/// - let the last member's tests decide the exit code
/// - refuse `cuno clean` at the root
///
/// Each of these makes this test fail.
#[test]
fn members_run_and_test_in_their_own_root() {
    let Some(name) = compiler() else { return };
    let p = three()
        .file(
            "editor/src/main.cpp",
            "#include <cstdio>\n#include <filesystem>\n#include <engine.h>\n\
             int main() { std::printf(\"%s\\n\", std::filesystem::current_path().filename().string().c_str()); }\n",
        )
        .file(
            // In the first member, so a later member's passing tests cannot
            // decide the exit code.
            "engine/tests/fails.cpp",
            "#include <cuno/test.h>\n\
             cuno_test(\"fails\") { cuno_check_eq(1, 2); }\n",
        );
    let run = cuno_in(
        &p,
        ".",
        &[
            "-q",
            "run",
            "-p",
            "editor",
            "-p",
            "editor",
            "--compiler",
            name,
        ],
    );
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(run.stdout.trim(), "editor");
    let test = cuno_in(&p, ".", &["test", "--compiler", name]);
    assert_eq!(test.code, Some(1), "{}", test.stderr);
    assert!(test.stderr.contains("test value ... ok"), "{}", test.stderr);
    let clean = cuno_in(&p, ".", &["clean"]);
    assert_eq!(clean.code, Some(0), "{}", clean.stderr);
    assert!(!p.path().join("target").exists());
}

/// One compile_commands.json, at the root, describes every member
/// whatever is built, its commands written from the root where the build
/// runs them; no member has a file of its own
/// (`docs/en/specs/manifest.md`, "What is shared").
///
/// Mutation: describe only the members built, write the file in the
/// member, or lay the commands out from the member; this test fails.
#[test]
fn compile_commands_at_the_root_describes_every_member() {
    let Some(name) = compiler() else { return };
    let p = three();
    let run = cuno_in(&p, ".", &["build", "-p", "game", "--compiler", name]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let file = std::fs::read_to_string(p.path().join("compile_commands.json")).unwrap();
    let entries: Vec<serde_json::Value> = serde_json::from_str(&file).unwrap();
    for source in ["engine.cpp", "main.cpp"] {
        assert!(
            entries
                .iter()
                .any(|e| e["file"].as_str().unwrap().ends_with(source)),
            "{source}: {file}"
        );
    }
    // `editor` too, though only `game` was built.
    assert!(
        entries
            .iter()
            .any(|e| e["file"].as_str().unwrap().contains("editor")),
        "{file}"
    );
    let root = p.path().display().to_string();
    for entry in &entries {
        assert_eq!(entry["directory"].as_str().unwrap(), root, "{file}");
        // Absolute for some compilers, relative to the root for others:
        // either way in the root's `target/`.
        let output = p.path().join(entry["output"].as_str().unwrap());
        assert!(output.starts_with(p.path().join("target")), "{file}");
    }
    for member in ["engine", "game", "editor"] {
        assert!(!p.path().join(member).join("compile_commands.json").exists());
    }
}

/// `cuno fmt` at the root formats every member's files, each with its own
/// settings, and `-p` only the members it names
/// (`docs/en/specs/manifest.md`, "Locating the workspace and choosing
/// targets").
///
/// Mutation: format only the first member, or ignore `-p`; this test fails.
#[test]
fn fmt_acts_on_the_chosen_members() {
    if support::compilers::require_llvm_tool("clang-format").is_none() {
        return;
    }
    let p = three()
        .file(
            "engine/src/engine.cpp",
            "int engine_value(){return   42;}\n",
        )
        .file("game/src/main.cpp", "int main(){return   0;}\n")
        .file("editor/src/main.cpp", "int main(){return   0;}\n");
    let all = cuno_in(&p, ".", &["fmt", "--check"]);
    assert_eq!(all.code, Some(1), "{}", all.stderr);
    for file in ["engine", "game", "editor"] {
        assert!(
            all.stderr.contains(&format!("`{file}")),
            "{file}: {}",
            all.stderr
        );
    }
    let one = cuno_in(&p, ".", &["fmt", "--check", "-p", "game"]);
    assert_eq!(one.code, Some(1), "{}", one.stderr);
    assert!(one.stderr.contains("`game"), "{}", one.stderr);
    assert!(!one.stderr.contains("`engine"), "{}", one.stderr);
}

/// `cuno lint` at the root analyses every member's sources against the
/// root's compile_commands.json, counted on one line
/// (`docs/en/specs/manifest.md`, "Locating the workspace and choosing
/// targets").
///
/// Mutation: analyse only the first member; this test fails.
#[test]
fn lint_analyses_every_member() {
    let Some(name) = compiler() else { return };
    if support::compilers::require_llvm_tool("clang-tidy").is_none() {
        return;
    }
    let p = three();
    let run = cuno_in(&p, ".", &["lint", "--compiler", name]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(run.stderr.matches("Linted").count(), 1, "{}", run.stderr);
    assert!(run.stderr.contains("Linted 4 files"), "{}", run.stderr);
}

/// A member's `[lint]` is its own: a member without checks is left out,
/// another's findings are shown, a member's deny finding fails the whole
/// run, and `-p` lints only the members it names
/// (`docs/en/specs/manifest.md`, "Locating the workspace and choosing
/// targets").
///
/// Mutation: lint a member whose checks are off, ignore `-p`, or leave a
/// member's errors out of the exit code; this test fails.
#[test]
fn lint_follows_each_member_s_lint() {
    let Some(name) = compiler() else { return };
    if support::compilers::require_llvm_tool("clang-tidy").is_none() {
        return;
    }
    let null = "int *pointer() { return 0; }\n";
    let p = three()
        .file(
            "engine/Cuno.toml",
            "[package]\nname = \"engine\"\nversion = \"0.1.0\"\n\n[lib]\nkind = \"static\"\n\n[lint]\npreset = \"none\"\ndeny = [\"modernize-use-nullptr\"]\n",
        )
        .file("engine/src/null.cpp", null)
        .file(
            "editor/Cuno.toml",
            "[package]\nname = \"editor\"\nversion = \"0.1.0\"\n\n[dependencies]\nengine = { path = \"../engine\" }\n\n[lint]\npreset = \"none\"\n",
        )
        .file("editor/src/null.cpp", null);
    let all = cuno_in(&p, ".", &["lint", "--compiler", name]);
    assert_eq!(all.code, Some(1), "{}", all.stderr);
    assert_eq!(
        all.stderr.matches("use nullptr").count(),
        1,
        "{}",
        all.stderr
    );
    assert!(all.stderr.contains("null.cpp"), "{}", all.stderr);
    assert!(all.stderr.contains("1 error"), "{}", all.stderr);
    let game = cuno_in(&p, ".", &["lint", "-p", "game", "--compiler", name]);
    assert_eq!(game.code, Some(0), "{}", game.stderr);
    assert!(!game.stderr.contains("use nullptr"), "{}", game.stderr);
    let editor = cuno_in(&p, ".", &["lint", "-p", "editor", "--compiler", name]);
    assert_eq!(editor.code, Some(0), "{}", editor.stderr);
    assert!(
        editor.stderr.contains("no checks are enabled"),
        "{}",
        editor.stderr
    );
}

/// A `compile_commands.json` a member holds, which editors and clang-tidy
/// read before the workspace's, is warned of and left; lint analyses
/// against the root's all the same (`docs/en/specs/manifest.md`, "What is
/// shared").
///
/// Mutation: run clang-tidy in the member's root, or drop the warning;
/// this test fails.
#[test]
fn a_member_s_own_compile_commands_is_warned_of() {
    let Some(name) = compiler() else { return };
    if support::compilers::require_llvm_tool("clang-tidy").is_none() {
        return;
    }
    let p = three()
        .file(
            "game/Cuno.toml",
            "[package]\nname = \"game\"\nversion = \"0.1.0\"\n\n[dependencies]\nengine = { path = \"../engine\" }\n\n[lint]\npreset = \"none\"\nwarn = [\"modernize-use-nullptr\"]\n",
        )
        .file("game/src/null.cpp", "int *pointer() { return 0; }\n")
        .file("game/compile_commands.json", "[]");
    let run = cuno_in(&p, ".", &["lint", "-p", "game", "--compiler", name]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(run.stderr.contains("use nullptr"), "{}", run.stderr);
    assert!(
        run.stderr
            .contains("is read by editors before the workspace's"),
        "{}",
        run.stderr
    );
    assert!(p.path().join("game/compile_commands.json").is_file());
}

/// A build warns of a member's own `compile_commands.json` too: the build
/// writes the root's on a thread of its own and shows what that thread
/// warned of once it joins it (`docs/en/specs/manifest.md`, "What is
/// shared").
///
/// Mutation: drop the warnings the thread writing compile_commands.json
/// collects; this test fails.
#[test]
fn a_build_warns_of_a_member_s_own_compile_commands() {
    let Some(name) = compiler() else { return };
    let p = three().file("game/compile_commands.json", "[]");
    let run = cuno_in(&p, ".", &["build", "-p", "game", "--compiler", name]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(
        run.stderr
            .contains("is read by editors before the workspace's"),
        "{}",
        run.stderr
    );
}

/// A member's problem that keeps the root's compile_commands.json from
/// being written names the member, whichever member a command chose
/// (`docs/en/specs/manifest.md`, "What is shared").
///
/// Mutation: report the problem without the member's name; this test
/// fails.
#[test]
fn a_member_s_problem_names_the_member() {
    let Some(name) = compiler() else { return };
    let p = three().file(
        "editor/Cuno.toml",
        "[package]\nname = \"editor\"\nversion = \"0.1.0\"\n\n[[bin]]\nname = \"x\"\npath = \"missing.cpp\"\n",
    );
    let build = cuno_in(&p, ".", &["build", "-p", "game", "--compiler", name]);
    assert_eq!(build.code, Some(0), "{}", build.stderr);
    assert!(
        build
            .stderr
            .contains("could not write compile_commands.json: `editor`:"),
        "{}",
        build.stderr
    );
}

/// `cuno fmt` formats each member with its own `[fmt]`, its exclusions
/// included (`docs/en/specs/dev-tools.md`, "Target files").
///
/// Mutation: format every member with the first member's settings; this
/// test fails.
#[test]
fn fmt_uses_each_member_s_fmt() {
    if support::compilers::require_llvm_tool("clang-format").is_none() {
        return;
    }
    let code = "int value() {\nif (true) {\nreturn 1;\n}\nreturn 0;\n}\n";
    let p = three()
        .file(
            "engine/Cuno.toml",
            "[package]\nname = \"engine\"\nversion = \"0.1.0\"\n\n[lib]\nkind = \"static\"\n\n[fmt]\nindent-width = 2\nexclude = [\"src/skip.cpp\"]\n",
        )
        .file("engine/src/value.cpp", code)
        .file("engine/src/skip.cpp", code)
        .file("game/src/value.cpp", code);
    let run = cuno_in(&p, ".", &["fmt"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let read = |file: &str| std::fs::read_to_string(p.path().join(file)).unwrap();
    assert!(
        read("engine/src/value.cpp").contains("\n  if (true) {"),
        "{}",
        read("engine/src/value.cpp")
    );
    assert!(
        read("game/src/value.cpp").contains("\n    if (true) {"),
        "{}",
        read("game/src/value.cpp")
    );
    assert_eq!(read("engine/src/skip.cpp"), code);
}

/// `[workspace.build]` reaches every member's build, a member built as
/// another's dependency included, and the root's compile_commands.json;
/// its `warnings-as-errors` stops a member's build
/// (`docs/en/specs/manifest.md`, "Inherited settings").
///
/// Mutation: leave the workspace's layer out, or read a member another
/// uses by path without its workspace; this test fails.
#[test]
fn the_workspace_s_build_reaches_every_member() {
    let Some(name) = compiler() else { return };
    let root = "[workspace]\nmembers = [\"engine\", \"game\"]\n[workspace.build]\ndefines = [\"ENGINE_VALUE=42\"]\n";
    let p = workspace().file("Cuno.toml", root).file(
        "engine/src/engine.cpp",
        "int engine_value() { return ENGINE_VALUE; }\n",
    );
    let run = cuno_in(&p, "game", &["run", "--compiler", name]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(run.stdout.trim(), "42");
    let file = std::fs::read_to_string(p.path().join("compile_commands.json")).unwrap();
    assert_eq!(file.matches("ENGINE_VALUE=42").count(), 2, "{file}");
    let p = p
        .file("Cuno.toml", &format!("{root}warnings-as-errors = true\n"))
        .file("game/src/extra.cpp", "int f(int x) { if (x) return 1; }\n");
    let run = cuno_in(&p, ".", &["build", "-p", "game", "--compiler", name]);
    assert_eq!(run.code, Some(1), "{}", run.stderr);
}

/// `[workspace.toolchain] compiler` chooses the compiler of a member that
/// chooses none, built alone (`docs/en/specs/manifest.md`, "Inherited
/// settings").
///
/// Mutation: drop the workspace's compiler; this test fails.
#[test]
fn the_workspace_s_compiler_is_every_member_s() {
    let here: Vec<&str> = COMPILERS
        .iter()
        .filter(|(_, c)| require(*c, Language::Cxx, "x.cpp", "x.exe").is_some())
        .map(|(name, _)| *name)
        .collect();
    // The second, so that it is not the one chosen without a word.
    let [_, second, ..] = here[..] else {
        return;
    };
    let p = three().file(
        "Cuno.toml",
        &format!(
            "[workspace]\nmembers = [\"engine\", \"game\", \"editor\"]\n[workspace.toolchain]\ncompiler = \"{second}\"\n"
        ),
    );
    let run = cuno_in(&p, ".", &["build", "-p", "editor"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(
        run.stderr
            .contains(&format!("Compiling editor v0.1.0 ({second} ")),
        "{}",
        run.stderr
    );
}

/// `[workspace.lint]` and `[workspace.fmt]` reach every member, an
/// `exclude` there matched from the root (`docs/en/specs/manifest.md`,
/// "Inherited settings").
///
/// Mutation: drop the workspace's lint or fmt table, match its `exclude`
/// from the member, or drop lint's; this test fails.
#[test]
fn the_workspace_s_lint_and_fmt_reach_every_member() {
    let code = "int value() {\nif (true) {\nreturn 1;\n}\nreturn 0;\n}\n";
    let p = workspace()
        .file(
            "Cuno.toml",
            "[workspace]\nmembers = [\"engine\", \"game\"]\n\
             [workspace.lint]\npreset = \"none\"\ndeny = [\"modernize-use-nullptr\"]\nexclude = [\"engine/src/null.cpp\"]\n\
             [workspace.fmt]\nindent-width = 2\nexclude = [\"engine/src/skip.cpp\"]\n",
        )
        .file("game/src/null.cpp", "int *pointer() { return 0; }\n")
        .file("engine/src/null.cpp", "int *other() { return 0; }\n")
        .file("game/src/value.cpp", code)
        .file("engine/src/skip.cpp", code);
    if support::compilers::require_llvm_tool("clang-format").is_some() {
        let run = cuno_in(&p, ".", &["fmt"]);
        assert_eq!(run.code, Some(0), "{}", run.stderr);
        let read = |file: &str| std::fs::read_to_string(p.path().join(file)).unwrap();
        assert!(
            read("game/src/value.cpp").contains("\n  if (true) {"),
            "{}",
            read("game/src/value.cpp")
        );
        assert_eq!(read("engine/src/skip.cpp"), code);
    }
    let Some(name) = compiler() else { return };
    if support::compilers::require_llvm_tool("clang-tidy").is_none() {
        return;
    }
    let run = cuno_in(&p, ".", &["lint", "--compiler", name]);
    assert_eq!(run.code, Some(1), "{}", run.stderr);
    // `engine`'s is left out by the workspace's `exclude`.
    assert_eq!(
        run.stderr.matches("use nullptr").count(),
        1,
        "{}",
        run.stderr
    );
}

/// A package depended on by path that is a member of another workspace is
/// built with that workspace's tables, as it is built there
/// (`docs/en/specs/manifest.md`, "Inherited settings").
///
/// Mutation: read a path dependency without its own workspace; this test
/// fails.
#[test]
fn a_dependency_in_another_workspace_is_read_with_it() {
    let Some(name) = compiler() else { return };
    let p = Project::new()
        .file("ws/Cuno.toml", "[workspace]\nmembers = [\"game\"]\n")
        .file(
            "ws/game/Cuno.toml",
            "[package]\nname = \"game\"\nversion = \"0.1.0\"\n\n[dependencies]\nother = { path = \"../../ws2/other\" }\n",
        )
        .file(
            "ws/game/src/main.cpp",
            "#include <cstdio>\n#include <other.h>\nint main() { std::printf(\"%d\\n\", other_value()); }\n",
        )
        .file(
            "ws2/Cuno.toml",
            "[workspace]\nmembers = [\"other\"]\n[workspace.build]\ndefines = [\"OTHER_VALUE=7\"]\n",
        )
        .file(
            "ws2/other/Cuno.toml",
            "[package]\nname = \"other\"\nversion = \"0.1.0\"\n\n[lib]\nkind = \"static\"\n",
        )
        .file("ws2/other/include/other.h", "int other_value();\n")
        .file("ws2/other/src/other.cpp", "int other_value() { return OTHER_VALUE; }\n");
    let run = cuno_in(&p, "ws/game", &["run", "--compiler", name]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(run.stdout.trim(), "7");
}

/// At the root, where no package is the project, `cuno toolchain list`
/// selects with `[workspace.toolchain]` as every member's build does, and
/// a compiler cuno does not know is named as the workspace's
/// (`docs/en/specs/manifest.md`, "Inherited settings").
///
/// Mutation: leave the workspace's compiler out at the root, or name it as
/// the member's `[toolchain]`; this test fails.
#[test]
fn the_root_selects_with_the_workspace_s_toolchain() {
    let Some(name) = compiler() else { return };
    let p = workspace().file(
        "Cuno.toml",
        &format!("[workspace]\nmembers = [\"engine\", \"game\"]\n[workspace.toolchain]\ncompiler = \"{name}\"\n"),
    );
    let run = cuno_in(&p, ".", &["toolchain", "list"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(
        run.stdout.contains("[workspace.toolchain] compiler"),
        "{}",
        run.stdout
    );
    let p = p.file(
        "Cuno.toml",
        "[workspace]\nmembers = [\"engine\", \"game\"]\n[workspace.toolchain]\ncompiler = \"nocc\"\n",
    );
    let run = cuno_in(&p, "game", &["build"]);
    assert_eq!(run.code, Some(3), "{}", run.stderr);
    assert!(
        run.stderr
            .contains("[workspace.toolchain] compiler in the workspace's Cuno.toml names `nocc`"),
        "{}",
        run.stderr
    );
}

/// A member writing `version.workspace = true` is built at the workspace's
/// version, and a package in no workspace asking for one is refused with
/// exit code 3 (`docs/en/specs/manifest.md`, "Inherited settings").
///
/// Mutation: take no key from `[workspace.package]`; this test fails.
#[test]
fn a_member_is_built_at_the_workspace_s_version() {
    let Some(name) = compiler() else { return };
    let p = workspace()
        .file(
            "Cuno.toml",
            "[workspace]\nmembers = [\"engine\", \"game\"]\n[workspace.package]\nversion = \"0.3.0\"\n",
        )
        .file(
            "game/Cuno.toml",
            "[package]\nname = \"game\"\nversion.workspace = true\n\n[dependencies]\nengine = { path = \"../engine\" }\n",
        );
    let run = cuno_in(&p, ".", &["build", "-p", "game", "--compiler", name]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(
        run.stderr.contains("Compiling game v0.3.0"),
        "{}",
        run.stderr
    );
    let alone = Project::new().file(
        "Cuno.toml",
        "[package]\nname = \"alone\"\nversion.workspace = true\n",
    );
    let run = cuno_in(&alone, ".", &["build", "--compiler", name]);
    assert_eq!(run.code, Some(3), "{}", run.stderr);
    assert!(
        run.stderr.contains("the package is in none"),
        "{}",
        run.stderr
    );
}

/// Two members using `util = { workspace = true }` build the one package
/// the workspace names, its `path` read from the root, and the root's
/// `Cuno.lock` holds it once (`docs/en/specs/manifest.md`,
/// "`[workspace.dependencies]`").
///
/// Mutation: resolve the workspace's `path` from the member, or re-read a
/// member `cuno remove` rewrote without its workspace; this test fails.
#[test]
fn two_members_share_a_workspace_dependency() {
    let Some(name) = compiler() else { return };
    let uses = |member: &str| {
        format!(
            "[package]\nname = \"{member}\"\nversion = \"0.1.0\"\n\n[dependencies]\nutil = {{ workspace = true }}\n"
        )
    };
    let main = "#include <cstdio>\n#include <util.h>\nint main() { std::printf(\"%d\\n\", util_value()); }\n";
    let p = Project::new()
        .file(
            "Cuno.toml",
            "[workspace]\nmembers = [\"game\", \"editor\"]\nexclude = [\"libs\"]\n\n[workspace.dependencies]\nutil = { path = \"libs/util\" }\n",
        )
        .file(
            "libs/util/Cuno.toml",
            "[package]\nname = \"util\"\nversion = \"0.1.0\"\n\n[lib]\nkind = \"static\"\n",
        )
        .file("libs/util/include/util.h", "int util_value();\n")
        .file("libs/util/src/util.cpp", "int util_value() { return 5; }\n")
        .file("game/Cuno.toml", &uses("game"))
        .file("game/src/main.cpp", main)
        .file("editor/Cuno.toml", &uses("editor"))
        .file("editor/src/main.cpp", main);
    let run = cuno_in(&p, ".", &["run", "-p", "game", "--compiler", name]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(run.stdout.trim(), "5");
    let build = cuno_in(&p, ".", &["build", "--compiler", name]);
    assert_eq!(build.code, Some(0), "{}", build.stderr);
    let lock = std::fs::read_to_string(p.path().join("Cuno.lock")).unwrap();
    assert_eq!(lock.matches("name = \"util\"").count(), 1, "{lock}");
    // `cuno remove` in a member reads the rewritten Cuno.toml with its
    // workspace, as the member was read first.
    let p = p.file(
        "game/Cuno.toml",
        &format!("{}other = {{ path = \"../libs/util\" }}\n", uses("game")),
    );
    let removed = cuno_in(&p, "game", &["remove", "other"]);
    assert_eq!(removed.code, Some(0), "{}", removed.stderr);
}

/// A problem resolving a dependency a member takes from the workspace is
/// reported at the workspace's entry, by the workspace's table
/// (`docs/en/specs/manifest.md`, "`[workspace.dependencies]`").
///
/// Mutation: name the entry as the member's `dependencies`; this test
/// fails.
#[test]
fn a_taken_dependency_s_problem_names_the_workspace_s_entry() {
    let p = Project::new()
        .file(
            "Cuno.toml",
            "[workspace]\nmembers = [\"game\"]\n\n[workspace.dependencies]\nutil = { path = \"nonexist\" }\n",
        )
        .file(
            "game/Cuno.toml",
            "[package]\nname = \"game\"\nversion = \"0.1.0\"\n\n[dependencies]\nutil = { workspace = true }\n",
        )
        .file("game/src/main.cpp", "int main() {}\n");
    let run = cuno_in(&p, "game", &["tree"]);
    assert_eq!(run.code, Some(3), "{}", run.stderr);
    assert!(
        run.stderr
            .contains("error: `workspace.dependencies.util` in "),
        "{}",
        run.stderr
    );
    assert!(run.stderr.contains("Cuno.toml:5:1"), "{}", run.stderr);
}

/// The `Finished` bracket says how the members built together were built
/// when they agree, and is left out when they differ
/// (`docs/en/specs/commands.md`, "`cuno build` / `cuno check`").
///
/// Mutation: show the first member's bracket; this test fails.
#[test]
fn the_finished_line_follows_the_members_built() {
    let Some(name) = compiler() else { return };
    // `editor` shares nothing, so its own profile builds nothing another
    // member uses.
    let p = three()
        .file(
            "editor/Cuno.toml",
            "[package]\nname = \"editor\"\nversion = \"0.1.0\"\n\n[profile.dev]\nopt-level = 2\n",
        )
        .file("editor/src/main.cpp", "int main() { return 0; }\n");
    let all = cuno_in(&p, ".", &["build", "--compiler", name]);
    assert_eq!(all.code, Some(0), "{}", all.stderr);
    assert!(
        all.stderr.contains("Finished `dev` profile in "),
        "{}",
        all.stderr
    );
    let editor = cuno_in(&p, ".", &["build", "-p", "editor", "--compiler", name]);
    assert_eq!(editor.code, Some(0), "{}", editor.stderr);
    assert!(
        editor
            .stderr
            .contains("Finished `dev` profile [optimized + debuginfo] in "),
        "{}",
        editor.stderr
    );
    let game = cuno_in(&p, ".", &["build", "-p", "game", "--compiler", name]);
    assert!(
        game.stderr
            .contains("Finished `dev` profile [unoptimized + debuginfo] in "),
        "{}",
        game.stderr
    );
}

/// The compiler a base names is the one selected, for a package and at a
/// workspace's root, and is named as the base's (`docs/en/specs/manifest.md`,
/// "Shared base (`[base]`)").
///
/// Mutation: leave the base's compiler out of a package's choices, or out
/// of the root's; this test fails.
#[test]
fn the_base_s_compiler_is_selected() {
    let Some(name) = compiler() else { return };
    let base = format!("[toolchain]\ncompiler = \"{name}\"\n");
    let p = Project::new()
        .file("company/cuno-base.toml", &base)
        .file(
            "app/Cuno.toml",
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\n[base]\npath = \"../company/cuno-base.toml\"\n",
        )
        .file("app/src/main.cpp", "int main() {}\n")
        .file(
            "ws/Cuno.toml",
            "[workspace]\nmembers = [\"m\"]\n[base]\npath = \"../company/cuno-base.toml\"\n",
        )
        .file(
            "ws/m/Cuno.toml",
            "[package]\nname = \"m\"\nversion = \"0.1.0\"\n",
        )
        .file("ws/m/src/main.cpp", "int main() {}\n");
    for dir in ["app", "ws"] {
        let run = cuno_in(&p, dir, &["toolchain", "list"]);
        assert_eq!(run.code, Some(0), "{dir}: {}", run.stderr);
        assert!(
            run.stdout.contains("[toolchain] compiler in the base"),
            "{dir}: {}",
            run.stdout
        );
    }
}

/// Two packages naming one base file build with its settings, and a
/// package's own setting wins over it (`docs/en/specs/manifest.md`,
/// "Shared base (`[base]`)").
///
/// Mutation: ignore the base, or put it above the package's own tables;
/// this test fails.
#[test]
fn two_packages_build_with_one_base() {
    let Some(name) = compiler() else { return };
    let warned = "int f(int x) { if (x) return 1; }\nint main() { return f(0); }\n";
    let package = |name: &str, own: &str| {
        format!(
            "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\n[base]\npath = \"../company/cuno-base.toml\"\n{own}"
        )
    };
    let project = Project::new()
        .file(
            "company/cuno-base.toml",
            "[build]\nwarnings-as-errors = true\n",
        )
        .file("a/Cuno.toml", &package("a", ""))
        .file("a/src/main.cpp", warned)
        .file("b/Cuno.toml", &package("b", ""))
        .file("b/src/main.cpp", warned)
        .file(
            "c/Cuno.toml",
            &package("c", "[build]\nwarnings-as-errors = false\n"),
        )
        .file("c/src/main.cpp", warned);
    let build = |dir: &str| cuno_in(&project, dir, &["build", "--compiler", name]);
    for dir in ["a", "b"] {
        let run = build(dir);
        assert_eq!(run.code, Some(1), "{dir}: {}", run.stderr);
    }
    let run = build("c");
    assert_eq!(run.code, Some(0), "{}", run.stderr);
}

/// Each member defines its own custom profile: a member built with one it
/// does not define is named, and a member's dependency builds with the
/// profile of the member that uses it (`docs/en/specs/build.md`,
/// "Profiles").
///
/// Mutation: accept a profile only some members define, or build a
/// dependency without the profile of the member using it; this test
/// fails.
#[test]
fn a_member_without_the_profile_is_named() {
    let p = workspace().file(
        "game/Cuno.toml",
        "[package]\nname = \"game\"\nversion = \"0.1.0\"\n\n[dependencies]\nengine = { path = \"../engine\" }\n\n[profile.profiling]\ninherits = \"release\"\n",
    );
    let refused = cuno_in(&p, ".", &["build", "--profile", "profiling"]);
    assert_eq!(refused.code, Some(3), "{}", refused.stderr);
    assert!(
        refused.stderr.ends_with(
            "error: no profile named `profiling` in `engine`\nhelp: use dev or release\n"
        ),
        "{}",
        refused.stderr
    );
    let Some(compiler) = compiler() else { return };
    let run = cuno_in(
        &p,
        ".",
        &[
            "build",
            "-p",
            "game",
            "--profile",
            "profiling",
            "--compiler",
            compiler,
        ],
    );
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(p.path().join("target/profiling").is_dir());
}

/// A member whose dev `precompiled-header` is not a file leaves the
/// workspace's compile_commands.json unwritable: building another member
/// warns, naming the member, writes no file, and succeeds; building the
/// whole workspace fails on the header and shows it once
/// (`docs/en/specs/build.md`, "Build settings", "Output").
///
/// Mutations, each failing this test:
/// - leave the member's name off the error from compile_commands.json
/// - stop checking the header there
/// - warn of the file's error when it is the member's error the build
///   reports
#[test]
fn a_member_s_missing_precompiled_header_is_named_when_compile_commands_is_written() {
    let Some(name) = compiler() else { return };
    let p = workspace()
        .file(
            "Cuno.toml",
            "[workspace]\nmembers = [\"engine\", \"game\", \"editor\"]\n",
        )
        .file(
            "editor/Cuno.toml",
            "[package]\nname = \"editor\"\nversion = \"0.1.0\"\n\n[profile.dev.build]\nprecompiled-header = \"src/pch.h\"\n",
        )
        .file("editor/src/main.cpp", "int main() { return 0; }\n");
    let run = p.cuno(&["build", "-p", "engine", "--compiler", name]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(
        run.stderr.lines().any(|l| l.starts_with(
            "warning: could not write compile_commands.json: `editor`: the precompiled header "
        )),
        "{}",
        run.stderr
    );
    assert!(!p.path().join("compile_commands.json").exists());
    // Building the member itself fails on its header, which is shown once:
    // the file's error is the same check, failed once.
    let run = p.cuno(&["build", "--compiler", name]);
    assert_eq!(run.code, Some(3), "{}", run.stderr);
    assert_eq!(
        run.stderr.matches("the precompiled header ").count(),
        1,
        "{}",
        run.stderr
    );
}

/// `[workspace.build] unity-exclude` is matched from the workspace's root,
/// as every path in a workspace's table is, a member's own from its root;
/// a pattern that matches no source batched is warned about, a
/// workspace's only when every member is built and none matched it
/// (`docs/en/specs/build.md`, "Build settings").
///
/// A member that batches nothing (`unity = false`) has nothing for them
/// to match, and a check or a test build batches nothing, so warns of
/// none.
///
/// Mutations:
/// - match the workspace's patterns from the member's root
/// - warn of a pattern that matched
/// - leave out either warning
/// - warn of the workspace's with `-p`, or twice
/// - let a member that does not batch keep it from being warned of
/// - warn in a check or a test build
///
/// Each of these makes this test fail.
#[test]
fn a_workspace_s_unity_exclude_is_matched_from_its_root_and_warned_when_it_matches_nothing() {
    let Some(name) = compiler() else { return };
    let p = Project::new()
        .file(
            "Cuno.toml",
            "[workspace]\nmembers = [\"engine\", \"app\", \"tool\"]\n\n[workspace.build]\nunity = true\n\
             unity-exclude = [\"engine/src/b.cpp\", \"nothing/*.cpp\"]\n",
        )
        .file(
            "engine/Cuno.toml",
            "[package]\nname = \"engine\"\nversion = \"0.1.0\"\n\n[build]\nunity-exclude = [\"src/typo.cpp\"]\n",
        )
        .file(
            "engine/src/main.cpp",
            "int a(); int b();\nint main() { return a() + b(); }\n",
        )
        // Each defines `helper`: in one batch they would not compile.
        .file(
            "engine/src/a.cpp",
            "static int helper() { return 0; }\nint a() { return helper(); }\n",
        )
        .file(
            "engine/src/b.cpp",
            "static int helper() { return 0; }\nint b() { return helper(); }\n",
        )
        .file(
            "app/Cuno.toml",
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\n",
        )
        .file("app/src/main.cpp", "int main() { return 0; }\n")
        .file(
            "tool/Cuno.toml",
            "[package]\nname = \"tool\"\nversion = \"0.1.0\"\n\n[build]\nunity = false\n",
        )
        .file("tool/src/main.cpp", "int main() { return 0; }\n");
    let typo = format!(
        "warning: `src/typo.cpp` in unity-exclude of engine{}Cuno.toml matches no source that is batched\n",
        std::path::MAIN_SEPARATOR
    );
    let nothing = "warning: `nothing/*.cpp` in unity-exclude of Cuno.toml matches no source that is batched\n";
    let run = p.cuno(&["build", "--compiler", name]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(run.stderr.contains(&typo), "{}", run.stderr);
    assert_eq!(run.stderr.matches(nothing).count(), 1, "{}", run.stderr);
    assert!(!run.stderr.contains("engine/src/b.cpp"), "{}", run.stderr);
    for command in ["check", "test"] {
        let run = p.cuno(&[command, "--compiler", name]);
        assert_eq!(run.code, Some(0), "{command}: {}", run.stderr);
        assert!(
            !run.stderr.contains("unity-exclude"),
            "{command}: {}",
            run.stderr
        );
    }

    let one = p.cuno(&["build", "-p", "engine", "--compiler", name]);
    assert_eq!(one.code, Some(0), "{}", one.stderr);
    assert!(one.stderr.contains(&typo), "{}", one.stderr);
    assert!(!one.stderr.contains("nothing/*.cpp"), "{}", one.stderr);
}

/// A base's `unity-exclude` is matched from each package's root, as it was
/// before workspaces' patterns were matched from theirs: a base holds no
/// paths (`docs/en/specs/build.md`, "Build settings").
///
/// Mutation: match the patterns a base gives a workspace from the
/// workspace's root; this test fails.
#[test]
fn a_base_s_unity_exclude_is_matched_from_the_package_s_root() {
    let Some(name) = compiler() else { return };
    let p = Project::new()
        .file(
            "company/cuno-base.toml",
            "[build]\nunity = true\nunity-exclude = [\"src/b.cpp\"]\n",
        )
        .file(
            "ws/Cuno.toml",
            "[workspace]\nmembers = [\"engine\"]\n[base]\npath = \"../company/cuno-base.toml\"\n",
        )
        .file(
            "ws/engine/Cuno.toml",
            "[package]\nname = \"engine\"\nversion = \"0.1.0\"\n",
        )
        .file(
            "ws/engine/src/main.cpp",
            "int a(); int b();\nint main() { return a() + b(); }\n",
        )
        // Each defines `helper`: in one batch they would not compile.
        .file(
            "ws/engine/src/a.cpp",
            "static int helper() { return 0; }\nint a() { return helper(); }\n",
        )
        .file(
            "ws/engine/src/b.cpp",
            "static int helper() { return 0; }\nint b() { return helper(); }\n",
        );
    let run = cuno_in(&p, "ws", &["build", "--compiler", name]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(!run.stderr.contains("unity-exclude"), "{}", run.stderr);
}

/// A workspace of a library member `core` that refuses to compile unless
/// `SHIPPING` is defined, and an app that uses it, with `profile` written
/// at the workspace's root as given; `outside` is a path dependency of the
/// app beyond the workspace that refuses to compile if it is defined.
fn shipping_workspace(profile: &str) -> Project {
    Project::new()
        .file(
            "ws/Cuno.toml",
            &format!("[workspace]\nmembers = [\"core\", \"app\"]\n\n{profile}"),
        )
        .file(
            "ws/core/Cuno.toml",
            "[package]\nname = \"core\"\nversion = \"0.1.0\"\n\n[lib]\nkind = \"static\"\n",
        )
        .file("ws/core/include/core.h", "int core_value();\n")
        .file(
            "ws/core/src/core.cpp",
            "#ifndef SHIPPING\n#error SHIPPING is not defined for core\n#endif\nint core_value() { return 1; }\n",
        )
        .file(
            "ws/app/Cuno.toml",
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\ncore = { path = \"../core\" }\noutside = { path = \"../../outside\" }\n",
        )
        .file(
            "ws/app/src/main.cpp",
            "#include <core.h>\n#include <outside.h>\nint main() { return core_value() + outside_value() - 3; }\n",
        )
        .file(
            "outside/Cuno.toml",
            "[package]\nname = \"outside\"\nversion = \"0.1.0\"\n\n[lib]\nkind = \"static\"\n",
        )
        .file("outside/include/outside.h", "int outside_value();\n")
        .file(
            "outside/src/outside.cpp",
            "#ifdef SHIPPING\n#error SHIPPING reached a dependency outside the workspace\n#endif\nint outside_value() { return 2; }\n",
        )
}

/// A profile written once in `[workspace.profile.<name>]` is every
/// member's: built from the root and with `-p`, its `.build` definitions
/// reach a member built as another member's dependency, and not a
/// dependency outside the workspace (`docs/en/specs/manifest.md`,
/// "Inherited settings"). The same holds for `[workspace.profile.release]`.
///
/// Mutation: leave the workspace's profile layer out of a member's layers,
/// out of a dependency member's, or give it to every dependency; this test
/// fails.
#[test]
fn a_workspace_profile_is_every_member_s_and_reaches_its_member_dependencies() {
    let Some(name) = compiler() else { return };
    let p = shipping_workspace(
        "[workspace.profile.shipping]\ninherits = \"release\"\n\n\
         [workspace.profile.shipping.build]\ndefines = [\"SHIPPING=1\"]\n",
    );
    for args in [&[][..], &["-p", "app"][..]] {
        let mut all = vec!["build", "--profile", "shipping", "--compiler", name];
        all.extend(args);
        let run = cuno_in(&p, "ws", &all);
        assert_eq!(run.code, Some(0), "{args:?}: {}", run.stderr);
    }

    let release =
        shipping_workspace("[workspace.profile.release.build]\ndefines = [\"SHIPPING=1\"]\n");
    let run = cuno_in(&release, "ws", &["build", "--release", "--compiler", name]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
}

/// A member's own profile of a workspace profile's name is laid over it,
/// its definitions added; changing `inherits` there is refused, naming the
/// member's file; and a `[profile]` at the workspace's root, which builds
/// nothing of its own, is refused, exit 3 (`docs/en/specs/manifest.md`,
/// "Inherited settings").
///
/// Mutation: let a member's profile replace the workspace's, accept its
/// `inherits`, or read a root `[profile]` as an unknown key again; this test
/// fails.
#[test]
fn a_member_adds_to_a_workspace_profile_and_a_root_profile_is_refused() {
    let Some(name) = compiler() else { return };
    let ws = "[workspace.profile.shipping]\ninherits = \"release\"\n\n\
              [workspace.profile.shipping.build]\ndefines = [\"SHIPPING=1\"]\n";
    let p = shipping_workspace(ws).file(
        "ws/app/Cuno.toml",
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\ncore = { path = \"../core\" }\noutside = { path = \"../../outside\" }\n\n\
         [profile.shipping.build]\ndefines = [\"APP_ONLY=1\"]\n",
    );
    let run = cuno_in(
        &p,
        "ws",
        &["build", "-v", "--profile", "shipping", "--compiler", name],
    );
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let app_compile = run
        .stderr
        .lines()
        .find(|l| l.contains("Running") && l.contains("main.cpp"))
        .unwrap_or_else(|| panic!("{}", run.stderr));
    assert!(
        app_compile.contains("SHIPPING=1") && app_compile.contains("APP_ONLY=1"),
        "{app_compile}"
    );

    let inherits = shipping_workspace(ws).file(
        "ws/app/Cuno.toml",
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[profile.shipping]\ninherits = \"dev\"\n",
    );
    let run = cuno_in(&inherits, "ws", &["build", "--compiler", name]);
    assert_eq!(run.code, Some(3), "{}", run.stderr);
    assert!(
        run.stderr.starts_with(
            "error: `shipping` is a profile of the workspace, whose `inherits` a member cannot change ("
        ) && run
            .stderr
            .contains("help: remove `inherits` from [profile.shipping]\n"),
        "{}",
        run.stderr
    );

    let root = shipping_workspace("[profile.shipping]\ninherits = \"release\"\n");
    let run = cuno_in(&root, "ws", &["build", "--compiler", name]);
    assert_eq!(run.code, Some(3), "{}", run.stderr);
    assert!(
        run.stderr
            .starts_with("error: `profile` cannot be written at a workspace's root\n")
            && run.stderr.contains(
                "help: write [workspace.profile.<name>] for every member, or [profile.<name>] in a member\n"
            ),
        "{}",
        run.stderr
    );
}

/// `cuno lint` at a workspace's root writes the editors' files in every
/// member, one with checks and one with none, as the build does
/// (`docs/en/specs/commands.md`, "`cuno lint`").
///
/// Mutation: write `.clang-format` / `.clang-tidy` for the members with
/// checks alone; this test fails.
#[test]
fn lint_writes_the_editors_files_in_every_member() {
    if compiler().is_none() {
        return;
    }
    let p = Project::new()
        .file("Cuno.toml", "[workspace]\nmembers = [\"a\", \"b\"]\n")
        .file(
            "a/Cuno.toml",
            "[package]\nname = \"a\"\nversion = \"0.1.0\"\n",
        )
        .file("a/src/main.cpp", "int main() { return 0; }\n")
        .file(
            "b/Cuno.toml",
            "[package]\nname = \"b\"\nversion = \"0.1.0\"\n\n[lint]\npreset = \"none\"\n",
        )
        .file("b/src/main.cpp", "int main() { return 0; }\n");
    // Member `a`'s analysis needs clang-tidy, so its exit code is not
    // asserted; the files are written before it runs.
    let run = cuno_in(&p, ".", &["lint"]);
    for member in ["a", "b"] {
        for file in [".clang-format", ".clang-tidy"] {
            assert!(
                p.path().join(member).join(file).is_file(),
                "{member}/{file} not written: {}",
                run.stderr
            );
        }
    }
    assert!(
        p.path().join("compile_commands.json").is_file(),
        "{}",
        run.stderr
    );
}

/// The commands that read a workspace's members and build nothing (`cuno
/// fmt`, `cuno clean --profile`) refuse a member's misspelt key from the
/// root, as the build does, and warn once of a key close to none
/// (`docs/en/specs/manifest.md`, "Unknown keys").
///
/// Mutation: read the members without refusing their misspellings, without
/// showing their warnings, or read again the member the command runs in;
/// this test fails.
#[test]
fn what_reads_members_without_building_refuses_their_misspellings() {
    let with = |fmt: &str| {
        Project::new()
            .file("Cuno.toml", "[workspace]\nmembers = [\"a\", \"b\"]\n")
            .file(
                "a/Cuno.toml",
                "[package]\nname = \"a\"\nversion = \"0.1.0\"\n",
            )
            .file("a/src/main.cpp", "int main() { return 0; }\n")
            .file(
                "b/Cuno.toml",
                &format!("[package]\nname = \"b\"\nversion = \"0.1.0\"\n\n[fmt]\n{fmt} = 8\n"),
            )
            .file("b/src/main.cpp", "int main() { return 0; }\n")
    };
    let p = with("indent-widht");
    for args in [
        &["fmt"][..],
        &["fmt", "--check"],
        &["clean", "--profile", "dev"],
    ] {
        let run = cuno_in(&p, ".", args);
        let err = run.stderr.replace('\\', "/");
        assert_eq!(run.code, Some(3), "{args:?}: {err}");
        assert!(
            err.contains("error: unknown key `fmt.indent-widht` in b/Cuno.toml")
                && err.contains("help: did you mean `indent-width`?"),
            "{args:?}: {err}"
        );
    }
    let p = with("zzzzzzzzzz");
    for args in [&["fmt", "--check"][..], &["clean", "--profile", "dev"]] {
        let run = cuno_in(&p, ".", args);
        assert_eq!(
            run.stderr.matches("unknown key `fmt.zzzzzzzzzz`").count(),
            1,
            "{args:?}: {}",
            run.stderr
        );
    }
    assert_eq!(
        cuno_in(&p, ".", &["clean", "--profile", "dev"]).code,
        Some(0)
    );
    // Plain `cuno clean` reads no member, so it has nothing to refuse.
    assert_eq!(
        cuno_in(&with("indent-widht"), ".", &["clean"]).code,
        Some(0)
    );
    // Inside a member, its settings were read already: the member is not
    // read, or warned of, a second time.
    for args in [
        &["fmt", "--check"][..],
        &["clean", "--profile", "dev"],
        &["toolchain", "list"],
    ] {
        let run = cuno_in(&p, "b", args);
        assert_eq!(
            run.stderr.matches("unknown key `fmt.zzzzzzzzzz`").count(),
            1,
            "inside b, {args:?}: {}",
            run.stderr
        );
    }
}

/// A misspelt key is an error, naming the file it is in and the key meant,
/// in every file cuno reads: a member's read from the root, a path
/// dependency's, a base file and `.cuno/config.toml`; a key close to none
/// stays a warning naming its file (`docs/en/specs/manifest.md`, "Unknown
/// keys").
///
/// Mutations:
/// - drop the members' warnings
/// - take every unknown key for a warning
/// - suggest nothing
/// - show a warning that was read twice two times
/// - compare no OS names
/// - place an error at its table rather than its key
///
/// Each of these makes this test fail.
#[test]
fn a_misspelt_key_is_an_error_in_every_file_read() {
    let package = |name: &str, extra: &str| {
        format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\n{extra}")
    };
    let check = |p: &Project, dir: &str| {
        let run = cuno_in(p, dir, &["metadata"]);
        (run.code, run.stderr.replace('\\', "/"))
    };
    // A member's, from the root.
    let p = Project::new()
        .file("Cuno.toml", "[workspace]\nmembers = [\"app\"]\n")
        .file(
            "app/Cuno.toml",
            &package("app", "\n[depedencies]\nfoo = \"1\"\n"),
        )
        .file("app/src/main.cpp", "int main() { return 0; }\n");
    let (code, err) = check(&p, ".");
    assert_eq!(code, Some(3), "{err}");
    assert!(
        err.contains("error: unknown key `depedencies` in app/Cuno.toml\n --> app/Cuno.toml:5:2\n")
            && err.contains("help: did you mean `dependencies`?"),
        "{err}"
    );
    // A key close to none: a warning, the member's file named.
    let p = Project::new()
        .file("Cuno.toml", "[workspace]\nmembers = [\"app\"]\n")
        .file(
            "app/Cuno.toml",
            &package("app", "\n[future-table]\nx = 1\n"),
        )
        .file("app/src/main.cpp", "int main() { return 0; }\n");
    let (code, err) = check(&p, ".");
    assert_eq!(code, Some(0), "{err}");
    assert!(
        err.contains("warning: unknown key `future-table` in app/Cuno.toml, ignored"),
        "{err}"
    );
    // A path dependency's.
    let p = Project::new()
        .file(
            "app/Cuno.toml",
            &package("app", "\n[dependencies]\nlib = { path = \"../lib\" }\n"),
        )
        .file("app/src/main.cpp", "int main() { return 0; }\n")
        .file(
            "lib/Cuno.toml",
            &package("lib", "\n[lib]\n\n[biuld]\nunity = true\n"),
        )
        .file("lib/src/lib.cpp", "int lib() { return 0; }\n");
    let (code, err) = check(&p, "app");
    assert_eq!(code, Some(3), "{err}");
    assert!(
        err.contains("unknown key `biuld` in ")
            && err.contains("lib/Cuno.toml\n")
            && err.contains("did you mean `build`?"),
        "{err}"
    );
    // A path dependency's key close to none: a warning, shown once.
    let p = Project::new()
        .file(
            "app/Cuno.toml",
            &package("app", "\n[dependencies]\nlib = { path = \"../lib\" }\n"),
        )
        .file("app/src/main.cpp", "int main() { return 0; }\n")
        .file(
            "lib/Cuno.toml",
            &package("lib", "\n[lib]\n\n[future-table]\nx = 1\n"),
        )
        .file("lib/src/lib.cpp", "int lib() { return 0; }\n");
    let (code, err) = check(&p, "app");
    assert_eq!(code, Some(0), "{err}");
    assert_eq!(
        err.matches("unknown key `future-table`").count(),
        1,
        "{err}"
    );
    // Each warning once, though a member another member uses by path, and a
    // package two packages use, are each read twice.
    let p = Project::new()
        .file("Cuno.toml", "[workspace]\nmembers = [\"m1\", \"m2\"]\n")
        .file(
            "m1/Cuno.toml",
            &package(
                "m1",
                "\n[lib]\n\n[one-table]\nx = 1\n\n[dependencies]\nx = { path = \"../x\" }\n",
            ),
        )
        .file("m1/src/m1.cpp", "int m1() { return 0; }\n")
        .file(
            "m2/Cuno.toml",
            &package(
                "m2",
                "\n[dependencies]\nm1 = { path = \"../m1\" }\nx = { path = \"../x\" }\n",
            ),
        )
        .file("m2/src/main.cpp", "int main() { return 0; }\n")
        .file(
            "x/Cuno.toml",
            &package("x", "\n[lib]\n\n[other-table]\nx = 1\n"),
        )
        .file("x/src/x.cpp", "int x() { return 0; }\n");
    let (code, err) = check(&p, ".");
    assert_eq!(code, Some(0), "{err}");
    assert_eq!(err.matches("unknown key `one-table`").count(), 1, "{err}");
    assert_eq!(err.matches("unknown key `other-table`").count(), 1, "{err}");
    // A misspelt OS name is a table ignored whole.
    let p = Project::new()
        .file(
            "app/Cuno.toml",
            &package("app", "\n[platform.linxu.build]\ndefines = [\"A\"]\n"),
        )
        .file("app/src/main.cpp", "int main() { return 0; }\n");
    let (code, err) = check(&p, "app");
    assert_eq!(code, Some(3), "{err}");
    assert!(err.contains("did you mean `linux`?"), "{err}");
    // A base file.
    let p = Project::new()
        .file(
            "app/Cuno.toml",
            &package("app", "\n[base]\npath = \"../base.toml\"\n"),
        )
        .file("app/src/main.cpp", "int main() { return 0; }\n")
        .file("base.toml", "[build]\nwarnigns = \"all\"\n");
    let (code, err) = check(&p, "app");
    assert_eq!(code, Some(3), "{err}");
    assert!(
        err.contains("unknown key `build.warnigns`") && err.contains("did you mean `warnings`?"),
        "{err}"
    );
    // The project's config.toml.
    let p = Project::new()
        .file("app/Cuno.toml", &package("app", ""))
        .file("app/src/main.cpp", "int main() { return 0; }\n")
        .file("app/.cuno/config.toml", "[term]\ncolr = \"never\"\n");
    let (code, err) = check(&p, "app");
    assert_eq!(code, Some(3), "{err}");
    assert!(
        err.contains("unknown key `term.colr`")
            && err.contains("config.toml:2:1\n")
            && err.contains("did you mean `color`?"),
        "{err}"
    );
}

/// A workspace whose member `b` holds a C++20 module interface, which cuno
/// refuses and which enables no check, beside a member `a` with the given
/// `[lint]`.
fn with_unbuildable_member(lint: &str) -> Project {
    Project::new()
        .file("Cuno.toml", "[workspace]\nmembers = [\"a\", \"b\"]\n")
        .file(
            "a/Cuno.toml",
            &format!("[package]\nname = \"a\"\nversion = \"0.1.0\"\n\n[lint]\n{lint}\n"),
        )
        .file("a/src/main.cpp", "int main() { return 0; }\n")
        .file(
            "b/Cuno.toml",
            "[package]\nname = \"b\"\nversion = \"0.1.0\"\n\n[lint]\npreset = \"none\"\n",
        )
        .file("b/src/main.cpp", "int main() { return 0; }\n")
        .file("b/src/m.ixx", "export module m;\n")
}

/// With no check enabled, `cuno lint` in member `a` is not stopped by member
/// `b`, which compile_commands.json cannot describe: as the build, it warns,
/// writes the editors' files and exits 0 (`docs/en/specs/commands.md`,
/// "`cuno lint`"; #1206).
///
/// Mutation: make `CompdbFor::LintNothing` return every error in
/// `settle_compile_commands`; this test fails.
#[test]
fn lint_with_no_checks_warns_where_an_unchosen_member_cannot_be_described() {
    let Some(name) = compiler() else { return };
    let p = with_unbuildable_member("preset = \"none\"");
    let run = cuno_in(&p, "a", &["lint", "--compiler", name]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(
        run.stderr.contains(
            "warning: could not write compile_commands.json: `b`: `src/m.ixx` in `b` is a C++20 module interface"
        ),
        "{}",
        run.stderr
    );
    assert!(p.path().join("a/.clang-format").is_file(), "{}", run.stderr);
}

/// With a check enabled, clang-tidy reads compile_commands.json, so member
/// `b`, which the file cannot describe, stops `cuno lint` in member `a`
/// with exit code 3 (`docs/en/specs/project-layout.md`, "Target files").
///
/// Mutation: make `CompdbFor::Lint` warn as `LintNothing` does for another
/// member; this test fails.
#[test]
fn lint_with_checks_stops_where_an_unchosen_member_cannot_be_described() {
    let Some(name) = compiler() else { return };
    if require_llvm_tool("clang-tidy").is_none() {
        return;
    }
    let p = with_unbuildable_member("preset = \"recommended\"");
    let run = cuno_in(&p, "a", &["lint", "--compiler", name]);
    assert_eq!(run.code, Some(3), "{}", run.stderr);
    assert!(
        run.stderr
            .contains("error: `b`: `src/m.ixx` in `b` is a C++20 module interface"),
        "{}",
        run.stderr
    );
}

/// With no check enabled, a module interface in the chosen member still
/// stops `cuno lint` with exit code 3: describing the chosen packages is
/// lint's own planning (`docs/en/specs/project-layout.md`, "Target files").
///
/// Mutation: drop the `chosen` test in `CompdbFor::LintNothing`, so every
/// member's error is a warning; this test fails.
#[test]
fn lint_with_no_checks_stops_on_a_chosen_package_s_module_interface() {
    let Some(name) = compiler() else { return };
    let p = with_unbuildable_member("preset = \"none\"");
    let run = cuno_in(&p, "b", &["lint", "--compiler", name]);
    assert_eq!(run.code, Some(3), "{}", run.stderr);
    assert!(
        run.stderr
            .contains("error: `b`: `src/m.ixx` in `b` is a C++20 module interface"),
        "{}",
        run.stderr
    );
}
