//! `cuno toolchain list` and `cuno toolchain default` run as a process,
//! against the compilers installed here (`docs/en/specs/commands.md`,
//! "`cuno toolchain list`" and "`cuno toolchain default <compiler>`").

mod support;

#[cfg(target_os = "linux")]
use support::here;

use std::process::Command;

// The tests that use them run where GCC is, not on macOS.
#[cfg(not(target_os = "macos"))]
use support::compilers::{Compiler, Language, require};
use support::{Project, Run};

/// `cuno toolchain` with `args` in `project`, with `vars` set.
fn toolchain(project: &Project, args: &[&str], vars: &[(&str, &str)]) -> Run {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_cuno"));
    cmd.args(args);
    project.run_command_with(cmd, vars)
}

/// The line of the list that names `name`.
fn line<'a>(run: &'a Run, name: &str) -> &'a str {
    run.stdout
        .lines()
        .find(|l| l.split_whitespace().next() == Some(name))
        .unwrap_or_else(|| panic!("no {name} line in:\n{}", run.stdout))
}

/// One line per compiler and tool, in the spec's order, on stdout even
/// under `-q`, with the compiler selection picks marked with why, and no
/// other line marked.
///
/// Mutations:
/// - print the list to stderr or as status lines
/// - leave a kind out
/// - reorder them
/// - mark another kind
///
/// Each of these makes this test fail.
#[test]
// It selects MSVC, which only Windows has.
#[cfg(windows)]
fn list_names_every_kind_and_marks_the_selected() {
    if require(Compiler::Msvc, Language::C, "x.c", "x.exe").is_none() {
        return;
    }
    let project = Project::new();
    let run = toolchain(
        &project,
        &["-q", "toolchain", "list"],
        &[("CUNO_COMPILER", "msvc")],
    );
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let names: Vec<&str> = run
        .stdout
        .lines()
        .filter_map(|l| l.split_whitespace().next())
        .collect();
    assert_eq!(
        names,
        [
            "msvc",
            "clang",
            "clang-cl",
            "gcc",
            "apple-clang",
            "clang-format",
            "clang-tidy"
        ],
        "{}",
        run.stdout
    );
    assert!(
        line(&run, "msvc").ends_with("(selected: CUNO_COMPILER)"),
        "{}",
        run.stdout
    );
    assert_eq!(
        run.stdout.matches("(selected:").count(),
        1,
        "{}",
        run.stdout
    );
}

/// `default` writes the user's default, which selection then follows where
/// no other layer chooses: the list, which marks what selection picks,
/// marks it as chosen by the user-level config.toml.
///
/// Mutation: write the project's config, or another key, or under another
/// table; this test fails.
#[test]
fn default_is_what_selection_picks_afterwards() {
    let project = Project::new();
    let run = toolchain(&project, &["toolchain", "default", "clang-cl"], &[]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(
        run.stderr
            .contains("Updated [toolchain] compiler = \"clang-cl\" in "),
        "{}",
        run.stderr
    );
    let config = std::fs::read_to_string(project.home().join("config.toml")).unwrap();
    assert!(config.contains("compiler = \"clang-cl\""), "{config}");

    let list = toolchain(&project, &["toolchain", "list"], &[]);
    assert!(
        line(&list, "clang-cl").contains("compiler in the user-level config.toml"),
        "{}",
        list.stdout
    );
}

/// A name `--compiler` would refuse is refused the same way (exit 3), and
/// the user's config is left as it was.
///
/// Mutation: write before judging the name; this test fails.
#[test]
fn default_refuses_an_unknown_name_and_writes_nothing() {
    let project = Project::new();
    let config = project.home().join("config.toml");
    std::fs::create_dir_all(project.home()).unwrap();
    std::fs::write(&config, "# mine\n").unwrap();
    let run = toolchain(&project, &["toolchain", "default", "cc"], &[]);
    assert_eq!(run.code, Some(3), "{}", run.stderr);
    assert!(
        run.stderr.contains("not a compiler cuno knows"),
        "{}",
        run.stderr
    );
    assert_eq!(std::fs::read_to_string(&config).unwrap(), "# mine\n");
}

/// A read-only config is refused as `cuno add` refuses a read-only
/// `Cuno.toml` (exit 3, with a help), and is left as it was
/// (`docs/en/specs/commands.md`, "`cuno toolchain default <compiler>`").
///
/// Mutation: write the config without `cuno_core::rewrite`, or drop its
/// read-only check; this test fails.
#[test]
fn default_refuses_a_read_only_config() {
    let project = Project::new();
    let config = project.home().join("config.toml");
    std::fs::create_dir_all(project.home()).unwrap();
    std::fs::write(&config, "# mine\n").unwrap();
    let writable = std::fs::metadata(&config).unwrap().permissions();
    let mut read_only = writable.clone();
    read_only.set_readonly(true);
    std::fs::set_permissions(&config, read_only).unwrap();
    let run = toolchain(&project, &["toolchain", "default", "clang"], &[]);
    let still_read_only = std::fs::metadata(&config).unwrap().permissions().readonly();
    std::fs::set_permissions(&config, writable).unwrap();
    assert_eq!(run.code, Some(3), "{}", run.stderr);
    assert!(
        run.stderr.contains(&format!(
            "error: cannot write {}: it is read-only",
            config.display()
        )),
        "{}",
        run.stderr
    );
    assert!(
        run.stderr
            .contains("help: make it writable to let cuno change it"),
        "{}",
        run.stderr
    );
    assert!(still_read_only);
    assert_eq!(std::fs::read_to_string(&config).unwrap(), "# mine\n");
}

/// Where a project chooses another compiler, the default is written and a
/// warning says what selects instead, and from where.
///
/// Mutation: drop the warning, or name the default as what selects; this
/// test fails.
#[test]
fn default_warns_when_a_project_selects_another() {
    let project = Project::new().file(
        "Cuno.toml",
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[toolchain]\ncompiler = \"clang\"\n",
    );
    let run = toolchain(&project, &["toolchain", "default", "msvc"], &[]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(
        run.stderr.contains(
            "warning: msvc is the default, but here [toolchain] compiler in Cuno.toml selects clang"
        ),
        "{}",
        run.stderr
    );
}

/// A default this machine cannot build with is written, and the warning
/// gives the reason a build would give: here, a configured clang that does
/// not run.
///
/// Mutation: drop the warning, or its `help:`; this test fails.
#[test]
fn default_warns_when_the_compiler_cannot_be_used_here() {
    let project = Project::new().file("fake/clang.cmd", "@echo off\r\nexit /b 1\r\n");
    let fake = project.path().join("fake").join("clang.cmd");
    std::fs::create_dir_all(project.home()).unwrap();
    std::fs::write(
        project.home().join("config.toml"),
        format!("[toolchain.paths]\nclang = '{}'\n", fake.display()),
    )
    .unwrap();
    let run = toolchain(&project, &["toolchain", "default", "clang"], &[]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(
        run.stderr.contains("warning: [toolchain.paths] clang is"),
        "{}",
        run.stderr
    );
    assert!(
        run.stderr.contains(
            "
help: correct [toolchain.paths] clang"
        ),
        "{}",
        run.stderr
    );
    let config = std::fs::read_to_string(project.home().join("config.toml")).unwrap();
    assert!(config.contains("compiler = \"clang\""), "{config}");
    assert!(config.contains("[toolchain.paths]"), "{config}");
}

/// A default this machine can build with, chosen by nothing above it, is
/// written without a warning. GCC is run to be found only when it is the
/// default, and then it is.
///
/// Mutation: warn even when the user's layer is what selects, or leave
/// GCC unsearched for its own default or for the list; this test fails.
#[test]
// GCC is not available on macOS.
#[cfg(not(target_os = "macos"))]
fn a_default_that_selects_and_works_here_is_written_quietly() {
    if require(Compiler::Gcc, Language::C, "x.c", "x.exe").is_none() {
        return;
    }
    let project = Project::new();
    let run = toolchain(&project, &["toolchain", "default", "gcc"], &[]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(!run.stderr.contains("warning:"), "{}", run.stderr);
    // The list searches for GCC too, and finds the one selection picks.
    let list = toolchain(&project, &["toolchain", "list"], &[]);
    assert!(
        line(&list, "gcc").ends_with("(selected: compiler in the user-level config.toml)"),
        "{}",
        list.stdout
    );
}

/// A name no layer can select is warned about, and the list is printed
/// all the same.
///
/// Mutation: drop the warning, or stop before printing; this test fails.
#[test]
fn list_warns_about_a_name_it_cannot_select_and_still_lists() {
    let project = Project::new();
    let run = toolchain(&project, &["toolchain", "list"], &[("CUNO_COMPILER", "cc")]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(
        run.stderr.contains("warning: CUNO_COMPILER names `cc`"),
        "{}",
        run.stderr
    );
    assert_eq!(run.stdout.lines().count(), 7, "{}", run.stdout);
}

/// A layer above the default that names no compiler cuno knows is what
/// selection meets here, and the warning says so.
///
/// Mutation: stay silent when that layer cannot be read as a compiler;
/// this test fails.
#[test]
fn default_warns_when_a_layer_above_names_no_compiler() {
    let project = Project::new();
    let run = toolchain(
        &project,
        &["toolchain", "default", "msvc"],
        &[("CUNO_COMPILER", "cc")],
    );
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(
        run.stderr
            .contains("warning: msvc is the default, but here CUNO_COMPILER names `cc`"),
        "{}",
        run.stderr
    );
}

/// `cuno toolchain list` on Linux lists msvc and clang-cl as not usable
/// there, with why, rather than not found or left out, and GCC as the
/// compiler automatic selection takes.
///
/// Mutation: in `survey`, map `NotAvailable` to dropping the row; this
/// test fails.
#[test]
#[cfg(target_os = "linux")]
fn toolchain_list_says_msvc_and_clang_cl_are_not_available() {
    let Some(here) = here::here() else { return };
    let run = here::cuno(&here::package(""), &here, &["toolchain", "list"]);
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
#[cfg(target_os = "linux")]
fn msvc_can_be_named_on_linux() {
    let Some(here) = here::here() else { return };
    let p = here::package("");
    here::cuno(&p, &here, &["toolchain", "default", "msvc"]).assert(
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

    let run = here::cuno(&p, &here, &["new", "x", "--compiler", "msvc"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let manifest = std::fs::read_to_string(p.path().join("x").join("Cuno.toml")).unwrap();
    assert!(
        manifest.contains("[toolchain]\ncompiler = \"msvc\"\n"),
        "{manifest}"
    );
}

/// At a workspace's root, the list marks the compiler the members select,
/// and none, with the build's message as a warning, where they select
/// different ones (`docs/en/specs/commands.md`, "`cuno toolchain list`").
///
/// Mutations:
/// - mark the compiler the root's own settings select
/// - mark the first member's compiler where the members differ
/// - leave out the warning
///
/// Each makes this test fail.
#[test]
fn list_marks_the_compiler_the_members_select() {
    let [root, member, ..] = &support::selectable_compilers()[..] else {
        return;
    };
    let uses = |name: &str| format!("[toolchain]\ncompiler = \"{name}\"\n");
    let agree = support::workspace_of(
        &[("engine", &uses(member))],
        &format!("[workspace.toolchain]\ncompiler = \"{root}\"\n"),
    );
    let run = toolchain(&agree, &["toolchain", "list"], &[]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(line(&run, member).contains("(selected:"), "{}", run.stdout);
    assert!(!line(&run, root).contains("selected"), "{}", run.stdout);

    let differ = support::workspace_of(&[("a", &uses(root)), ("b", &uses(member))], "");
    let run = toolchain(&differ, &["toolchain", "list"], &[]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(!run.stdout.contains("selected"), "{}", run.stdout);
    assert!(
        run.stderr.contains("select different compilers"),
        "{}",
        run.stderr
    );
}

/// A member that selects no compiler, which the build refuses, leaves
/// every line unmarked, with the build's error as a warning
/// (`docs/en/specs/commands.md`, "`cuno toolchain list`").
///
/// Mutation: mark the other members' compiler and leave the failure out;
/// this test fails.
#[test]
fn list_marks_no_compiler_where_a_member_selects_none() {
    let p = support::workspace_of(
        &[("a", ""), ("b", "[toolchain]\ncompiler = \"nonesuch\"\n")],
        "",
    );
    let run = toolchain(&p, &["toolchain", "list"], &[]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(!run.stdout.contains("selected"), "{}", run.stdout);
    assert!(run.stderr.contains("`nonesuch`"), "{}", run.stderr);
}

/// A member whose `Cuno.toml` misspells a key is an error to the list and
/// to the default, as it is to every command that reads the member, and
/// the default is not written (`docs/en/specs/manifest.md`, "Unknown
/// keys").
///
/// Mutation: warn about the misspelt key rather than refuse it; this test
/// fails.
#[test]
fn a_member_with_a_misspelt_key_is_an_error() {
    let p = support::workspace_of(&[("a", "[toolchain]\ncompilr = \"clang\"\n")], "");
    let run = toolchain(&p, &["toolchain", "list"], &[]);
    assert_eq!(run.code, Some(3), "{}", run.stderr);
    let run = toolchain(&p, &["toolchain", "default", "clang"], &[]);
    assert_eq!(run.code, Some(3), "{}", run.stderr);
    assert!(!run.stderr.contains("Updated"), "{}", run.stderr);
}

/// A default that a member's own `[toolchain]` overrides is warned about
/// at the workspace's root, once though two members override it
/// (`docs/en/specs/commands.md`, "`cuno toolchain default <compiler>`").
///
/// Mutations:
/// - check only the root's own settings
/// - warn about every member that overrides it
///
/// Each makes this test fail.
#[test]
fn default_warns_when_a_member_selects_another() {
    let [default, member, ..] = &support::selectable_compilers()[..] else {
        return;
    };
    let uses = format!("[toolchain]\ncompiler = \"{member}\"\n");
    let p = support::workspace_of(&[("engine", &uses), ("game", &uses)], "");
    let run = toolchain(&p, &["toolchain", "default", default], &[]);
    assert_eq!(
        run.stderr.matches("is the default").count(),
        1,
        "{}",
        run.stderr
    );
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(
        run.stderr.contains(&format!(
            "warning: {default} is the default, but here [toolchain] compiler in Cuno.toml selects {member}"
        )),
        "{}",
        run.stderr
    );
}
