//! Each rule that every command must follow, run through every command.
//!
//! A rule here once lived in each command that needed it, and each new
//! command that needed it was one more place to forget it. One test per rule
//! has a row per command: the arguments it runs, or why the rule does not
//! apply to it. [`every_command_has_a_row_in_every_rule`] reads the commands
//! from `cuno --help`, so a new command fails until each rule says what it
//! does there.

mod support;

use std::process::Command;

use support::{Project, Run};

/// What a rule does for one command.
enum Row {
    /// The command's arguments, after which the rule is asserted.
    Runs(&'static [&'static str]),
    /// The rule does not apply, and why.
    DoesNotApply(&'static str),
}

use Row::{DoesNotApply, Runs};

/// The colour order: `[term] color` colors every command's output, from
/// the settings' own warnings onwards.
const COLOR: &[(&str, Row)] = &[
    ("new", Runs(&["new", "app", "--vcs", "none"])),
    ("init", Runs(&["init", "--vcs", "none"])),
    ("build", Runs(&["build"])),
    ("check", Runs(&["check"])),
    ("run", Runs(&["run"])),
    ("test", Runs(&["test"])),
    ("bench", Runs(&["bench"])),
    ("fmt", Runs(&["fmt"])),
    ("lint", Runs(&["lint"])),
    ("clean", Runs(&["clean"])),
    ("doctor", Runs(&["doctor"])),
    ("add", Runs(&["add", "fmt"])),
    ("remove", Runs(&["remove", "fmt"])),
    ("update", Runs(&["update"])),
    ("tree", Runs(&["tree"])),
    ("fetch", Runs(&["fetch"])),
    ("vendor", Runs(&["vendor"])),
    ("toolchain", Runs(&["toolchain", "list"])),
    ("self", Runs(&["self", "update"])),
    ("metadata", Runs(&["metadata"])),
    ("ide", Runs(&["ide", "vs"])),
];

/// Outside a project the missing project is the error, whatever the
/// settings say.
const OUTSIDE_A_PROJECT: &[(&str, Row)] = &[
    (
        "new",
        DoesNotApply("it creates a package, and needs none around it"),
    ),
    (
        "init",
        DoesNotApply("it makes a package of the directory, and needs none around it"),
    ),
    ("build", Runs(&["build"])),
    ("check", Runs(&["check"])),
    ("run", Runs(&["run"])),
    ("test", Runs(&["test"])),
    ("bench", Runs(&["bench"])),
    ("fmt", Runs(&["fmt"])),
    ("lint", Runs(&["lint"])),
    ("clean", Runs(&["clean"])),
    (
        "doctor",
        DoesNotApply("it diagnoses the environment, in a project or not"),
    ),
    ("add", Runs(&["add", "--path", "x"])),
    ("remove", Runs(&["remove", "fmt"])),
    ("update", Runs(&["update"])),
    ("tree", Runs(&["tree"])),
    ("fetch", Runs(&["fetch"])),
    ("vendor", Runs(&["vendor"])),
    (
        "toolchain",
        DoesNotApply("it lists the machine's compilers, in a project or not"),
    ),
    (
        "self",
        DoesNotApply("it updates cuno itself, in a project or not"),
    ),
    ("metadata", Runs(&["metadata"])),
    ("ide", Runs(&["ide", "vs"])),
];

/// The output directory is judged as the file system names it: a setting
/// that names the project root in another case is the project root.
const OUTPUT_DIRECTORY: &[(&str, Row)] = &[
    ("new", DoesNotApply("it has no output directory")),
    ("init", DoesNotApply("it has no output directory")),
    ("build", Runs(&["build"])),
    ("check", Runs(&["check"])),
    ("run", Runs(&["run"])),
    ("test", Runs(&["test"])),
    ("bench", Runs(&["bench"])),
    ("fmt", Runs(&["fmt"])),
    ("lint", Runs(&["lint"])),
    ("clean", Runs(&["clean"])),
    ("doctor", Runs(&["doctor"])),
    ("add", DoesNotApply("it has no output directory")),
    ("remove", DoesNotApply("it has no output directory")),
    ("update", DoesNotApply("it has no output directory")),
    ("tree", DoesNotApply("it has no output directory")),
    ("fetch", DoesNotApply("it has no output directory")),
    ("vendor", DoesNotApply("it has no output directory")),
    ("toolchain", Runs(&["toolchain", "list"])),
    ("self", DoesNotApply("it has no output directory")),
    ("metadata", Runs(&["metadata"])),
    ("ide", Runs(&["ide", "vs"])),
];

/// A configured tool copy that cannot be used is reported by every command
/// that looks for that tool (`docs/en/specs/toolchain.md`, "Detection").
const CONFIGURED_COPY: &[(&str, Row)] = &[
    ("new", DoesNotApply("it runs no tool")),
    ("init", DoesNotApply("it runs no tool")),
    ("build", Runs(&["build", "--compiler", "clang"])),
    ("check", Runs(&["check", "--compiler", "clang"])),
    ("run", Runs(&["run", "--compiler", "clang"])),
    ("test", Runs(&["test", "--compiler", "clang"])),
    ("bench", Runs(&["bench", "--compiler", "clang"])),
    (
        "fmt",
        DoesNotApply("it looks for clang-format alone, not the clang configured here"),
    ),
    ("lint", Runs(&["lint", "--compiler", "clang"])),
    ("clean", DoesNotApply("it runs no tool")),
    ("doctor", Runs(&["doctor", "--compiler", "clang"])),
    (
        "add",
        DoesNotApply("it runs git, curl and tar, never a compiler tool"),
    ),
    (
        "remove",
        DoesNotApply("it runs git, curl and tar, never a compiler tool"),
    ),
    (
        "update",
        DoesNotApply("it runs git, curl and tar, never a compiler tool"),
    ),
    (
        "tree",
        DoesNotApply("it runs git, curl and tar, never a compiler tool"),
    ),
    (
        "fetch",
        DoesNotApply("it runs git, curl and tar, never a compiler tool"),
    ),
    (
        "vendor",
        DoesNotApply("it runs git, curl and tar, never a compiler tool"),
    ),
    (
        "toolchain",
        DoesNotApply(
            "it lists the copy as not usable, with this reason, on stdout; reporting it as a problem is doctor's",
        ),
    ),
    ("self", DoesNotApply("it runs no tool")),
    (
        "metadata",
        DoesNotApply(
            "it reports the compiler a build selects, or null; a copy that cannot be used is doctor's to report",
        ),
    ),
    (
        "ide",
        DoesNotApply(
            "it reports the compiler a build selects, or null; a copy that cannot be used is doctor's to report",
        ),
    ),
];

/// A path argument that depends on the current drive is refused.
const DRIVE_RELATIVE_PATH: &[(&str, Row)] = &[
    ("new", Runs(&["new", "/x"])),
    ("init", Runs(&["init", "/x"])),
    ("build", Runs(&["build", "--target-dir", "/x"])),
    ("check", Runs(&["check", "--target-dir", "/x"])),
    ("run", Runs(&["run", "--target-dir", "/x"])),
    ("test", Runs(&["test", "--target-dir", "/x"])),
    ("bench", Runs(&["bench", "--target-dir", "/x"])),
    ("fmt", DoesNotApply("it takes no path")),
    ("lint", Runs(&["lint", "--target-dir", "/x"])),
    ("clean", Runs(&["clean", "--target-dir", "/x"])),
    ("doctor", DoesNotApply("it takes no path")),
    ("add", Runs(&["add", "--path", "/x"])),
    ("remove", DoesNotApply("it takes no path")),
    ("update", DoesNotApply("it takes no path")),
    ("tree", DoesNotApply("it takes no path")),
    ("fetch", DoesNotApply("it takes no path")),
    ("vendor", DoesNotApply("it takes no path")),
    ("toolchain", DoesNotApply("it takes no path")),
    ("self", DoesNotApply("it takes no path")),
    ("metadata", DoesNotApply("it takes no path")),
    ("ide", DoesNotApply("it takes no path")),
];

/// A dependency value is refused before anything is fetched, as one written
/// in `Cuno.toml` is. Each row needs one value only: which values are
/// refused, and how each is named, `add_refuses_a_value_before_fetching`
/// in `tests/dependency_commands.rs` and the manifest's unit test hold.
const DEPENDENCY_VALUE: &[(&str, Row)] = &[
    ("new", DoesNotApply("it takes no dependency")),
    ("init", DoesNotApply("it takes no dependency")),
    (
        "build",
        DoesNotApply("its dependencies are Cuno.toml's, checked where it is read"),
    ),
    (
        "check",
        DoesNotApply("its dependencies are Cuno.toml's, checked where it is read"),
    ),
    (
        "run",
        DoesNotApply("its dependencies are Cuno.toml's, checked where it is read"),
    ),
    (
        "test",
        DoesNotApply("its dependencies are Cuno.toml's, checked where it is read"),
    ),
    (
        "bench",
        DoesNotApply("its dependencies are Cuno.toml's, checked where it is read"),
    ),
    ("fmt", DoesNotApply("it takes no dependency")),
    (
        "lint",
        DoesNotApply("its dependencies are Cuno.toml's, checked where it is read"),
    ),
    ("clean", DoesNotApply("it takes no dependency")),
    (
        "doctor",
        DoesNotApply("its dependencies are Cuno.toml's, checked where it is read"),
    ),
    ("add", Runs(&["add", "--git", "file:///x", "--tag", "a..b"])),
    ("remove", DoesNotApply("it takes names, not values")),
    ("update", DoesNotApply("it takes a name, not a value")),
    (
        "tree",
        DoesNotApply("its dependencies are Cuno.toml's, checked where it is read"),
    ),
    (
        "fetch",
        DoesNotApply("its dependencies are Cuno.toml's, checked where it is read"),
    ),
    (
        "vendor",
        DoesNotApply("its dependencies are Cuno.toml's, checked where it is read"),
    ),
    ("toolchain", DoesNotApply("it takes no dependency")),
    ("self", DoesNotApply("it takes no dependency")),
    (
        "metadata",
        DoesNotApply("its dependencies are Cuno.toml's, checked where it is read"),
    ),
    (
        "ide",
        DoesNotApply("its dependencies are Cuno.toml's, checked where it is read"),
    ),
];

/// Every rule's table, named.
const RULES: &[(&str, &[(&str, Row)])] = &[
    ("COLOR", COLOR),
    ("OUTSIDE_A_PROJECT", OUTSIDE_A_PROJECT),
    ("OUTPUT_DIRECTORY", OUTPUT_DIRECTORY),
    ("CONFIGURED_COPY", CONFIGURED_COPY),
    ("DRIVE_RELATIVE_PATH", DRIVE_RELATIVE_PATH),
    ("DEPENDENCY_VALUE", DEPENDENCY_VALUE),
];

/// A package with one source, so that each command has a project to work in.
fn package() -> Project {
    Project::new()
        .file(
            "Cuno.toml",
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\n",
        )
        .file("src/main.cpp", "int main() { return 0; }\n")
}

/// Runs cuno with `args` in `p`, with `vars` added to its environment.
fn cuno(p: &Project, args: &[&str], vars: &[(&str, &str)]) -> Run {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_cuno"));
    cmd.args(args);
    p.run_command_with(cmd, vars)
}

/// The commands `cuno --help` lists, `help` aside.
fn commands() -> Vec<String> {
    let help = Project::new().cuno(&["--help"]).stdout;
    help.lines()
        .skip_while(|line| !line.starts_with("Commands:"))
        .skip(1)
        .take_while(|line| !line.trim().is_empty())
        .filter_map(|line| line.split_whitespace().next())
        .filter(|name| *name != "help")
        .map(str::to_owned)
        .collect()
}

/// Every rule has exactly one row for each command `cuno --help` lists,
/// and a row the rule does not apply to says why.
///
/// Mutation: drop a row from any table, or add a command to the CLI
/// without rows; this test fails, naming the rule and the command.
#[test]
fn every_command_has_a_row_in_every_rule() {
    let commands = commands();
    assert!(commands.contains(&"build".to_owned()), "{commands:?}");
    for (rule, rows) in RULES {
        let mut named: Vec<&str> = rows.iter().map(|(command, _)| *command).collect();
        named.sort_unstable();
        let mut expected: Vec<&str> = commands.iter().map(String::as_str).collect();
        expected.sort_unstable();
        assert_eq!(named, expected, "{rule}: the rows are not the commands");
        for (command, row) in rows.iter() {
            if let DoesNotApply(why) = row {
                assert!(!why.is_empty(), "{rule}: {command} says no reason");
            }
        }
    }
}

/// `[term] color = "always"` in the user's `config.toml` colors every
/// command's output, from the warning the settings raise onwards
/// (`docs/en/specs/commands.md`, "Available for all commands").
///
/// Mutation: dispatch any one command without resolving the settings, or
/// apply `[term] color` after the warnings; this test fails, naming the
/// command.
#[test]
fn the_configured_color_colors_every_command() {
    for (command, row) in COLOR {
        let Runs(args) = row else { continue };
        let p = package();
        // An unknown key, so that there is a warning to color.
        std::fs::write(
            p.home().join("config.toml"),
            "zzz = 1\n[term]\ncolor = \"always\"\n",
        )
        .unwrap();
        let stderr = cuno(&p, args, &[]).stderr;
        assert!(
            stderr.starts_with("\x1b[1;33mwarning\x1b[0m: "),
            "{command}: {stderr}"
        );
    }
}

/// Outside a project every command that needs one reports the missing
/// project, and nothing the settings say: here the output directory, which
/// `CUNO_TARGET_DIR=.` puts on the current directory
/// (`docs/en/specs/commands.md`, "`cuno build` / `cuno check`").
///
/// Mutation: report the settings' error first, in any one of these
/// commands; this test fails, naming the command.
#[test]
fn outside_a_project_the_missing_project_is_the_error() {
    for (command, row) in OUTSIDE_A_PROJECT {
        let Runs(args) = row else { continue };
        let p = Project::new();
        let run = cuno(&p, args, &[("CUNO_TARGET_DIR", ".")]);
        assert_eq!(run.code, Some(3), "{command}: {}", run.stderr);
        assert!(
            run.stderr
                .starts_with("error: could not find Cuno.toml in "),
            "{command}: {}",
            run.stderr
        );
    }
}

/// An output directory that names the project root in another case is the
/// project root, and every command that uses the output directory refuses
/// it (`docs/en/specs/build.md`, "Output directory").
///
/// Windows only: elsewhere the project's directory in another case is
/// another directory.
///
/// Mutation: in `check_output_dir`, replace `paths::within(guarded, dir,
/// case)` with `dir.starts_with(guarded)`, comparing the paths as written;
/// this test fails, naming the command.
#[cfg(windows)]
#[test]
fn the_output_directory_is_judged_as_the_file_system_names_it() {
    for (command, row) in OUTPUT_DIRECTORY {
        let Runs(args) = row else { continue };
        let p = package();
        let root = p.path();
        let other_case =
            root.with_file_name(root.file_name().unwrap().to_string_lossy().to_uppercase());
        let run = cuno(
            &p,
            args,
            &[("CUNO_TARGET_DIR", other_case.to_str().unwrap())],
        );
        assert!(
            run.stderr
                .contains("is the project root or a directory above it"),
            "{command}: {}",
            run.stderr
        );
    }
}

/// A `[toolchain.paths]` copy with no file there is reported by every command
/// that looks for that tool: here clang, which each of them looks for as
/// the compiler it selects (`docs/en/specs/toolchain.md`, "Detection"). It
/// is written in the user-level config, which every one of them uses.
///
/// Mutation: skip the check that a configured copy is a file
/// (`ConfiguredToolMissing` in `llvm::detect`); this test fails, naming
/// the command.
#[test]
fn a_configured_copy_is_checked_by_every_command_that_runs_a_tool() {
    for (command, row) in CONFIGURED_COPY {
        let Runs(args) = row else { continue };
        let p = package();
        let missing = p.path().join("nope").join("clang.exe");
        let missing = missing.to_str().unwrap().replace('\\', "/");
        std::fs::write(
            p.home().join("config.toml"),
            format!("[toolchain.paths]\nclang = \"{missing}\"\n"),
        )
        .unwrap();
        let run = cuno(&p, args, &[]);
        assert!(
            run.stderr.contains(&format!(
                "[toolchain.paths] clang is {missing}, but there is no file there"
            )),
            "{command}: {}",
            run.stderr
        );
    }
}

/// A path argument that depends on the current drive is refused by every
/// command that takes one, before anything is made (`docs/en/specs/
/// commands.md`, "`cuno new <path>`"; `docs/en/specs/manifest.md`).
///
/// Windows only: elsewhere `/x` is an absolute path.
///
/// Mutation: join any one command's path argument to the current
/// directory instead of resolving it with `resolve_path`; this test fails,
/// naming the command.
#[cfg(windows)]
#[test]
fn a_drive_relative_path_argument_is_refused() {
    for (command, row) in DRIVE_RELATIVE_PATH {
        let Runs(args) = row else { continue };
        let p = package();
        let run = cuno(&p, args, &[]);
        assert_eq!(run.code, Some(3), "{command}: {}", run.stderr);
        assert!(
            run.stderr.contains("depends on the current drive"),
            "{command}: {}",
            run.stderr
        );
    }
}

/// A dependency value git cannot take is refused before anything is
/// fetched, with the reason `Cuno.toml`'s error gives
/// (`docs/en/specs/commands.md`, "`cuno add`").
///
/// Mutation: skip the value checks in a command that takes a dependency
/// value (today `cuno add`); this test fails, naming the command.
#[test]
fn a_dependency_value_is_refused_before_fetching() {
    for (command, row) in DEPENDENCY_VALUE {
        let Runs(args) = row else { continue };
        let p = package();
        let run = cuno(&p, args, &[]);
        assert_eq!(run.code, Some(3), "{command}: {}", run.stderr);
        assert!(
            run.stderr
                .contains("which git cannot take as a reference name"),
            "{command}: {}",
            run.stderr
        );
        assert!(
            !run.stderr.contains("Fetching"),
            "{command}: {}",
            run.stderr
        );
    }
}
