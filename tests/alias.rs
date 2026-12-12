//! `[alias]` run as a process: an alias stands for a cuno command and its
//! arguments, the project's over the user's, and one that would replace a
//! command or run another alias is refused (`docs/en/specs/manifest.md`,
//! "`[alias]`"). `cuno clean` is the command aliased, as it needs no
//! compiler.

mod support;

use std::path::Path;

use support::Project;

const MANIFEST: &str = "[package]\nname = \"app\"\nversion = \"0.1.0\"\n";

/// A project with `dev` and `release` output and the marker a build
/// leaves, its `.cuno/config.toml` holding `config`.
fn project(config: &str) -> Project {
    Project::new()
        .file("Cuno.toml", MANIFEST)
        .file("src/main.cpp", "int main() {}\n")
        .file(".cuno/config.toml", config)
        .file("target/.cuno-target", "")
        .file("target/debug/app.exe", "")
        .file("target/release/app.exe", "")
}

fn exists(p: &Project, path: &str) -> bool {
    p.path().join(Path::new(path)).exists()
}

/// An alias runs its command with what it stands for, then the arguments
/// that follow it; a list keeps each entry as one argument.
///
/// Mutation: drop the arguments after the alias, put them before the
/// expansion, or leave the alias unexpanded; this test fails.
#[test]
fn an_alias_runs_its_command_with_the_rest_of_the_arguments() {
    let p = project("[alias]\nc = [\"clean\", \"--profile\"]\n");
    p.cuno(&["c", "dev", "-q"]).assert(0, "", "");
    assert!(!exists(&p, "target/debug"));
    assert!(exists(&p, "target/release/app.exe"));
}

/// The project's alias of a name replaces the user's, which still applies
/// where the project has none.
///
/// Mutation: read the user's over the project's, or drop the user's;
/// this test fails.
#[test]
fn a_project_alias_replaces_the_user_s() {
    let p = project("[alias]\nc = \"clean --release\"\n");
    std::fs::write(
        p.home().join("config.toml"),
        "[alias]\nc = \"clean\"\nd = \"clean --profile dev\"\n",
    )
    .unwrap();
    p.cuno(&["c", "-q"]).assert(0, "", "");
    assert!(!exists(&p, "target/release"));
    assert!(exists(&p, "target/debug/app.exe"));
    p.cuno(&["d", "-q"]).assert(0, "", "");
    assert!(!exists(&p, "target/debug"));
}

/// An alias cannot take a command's name, which is refused whichever
/// command runs, nor run what is not a command, another alias included;
/// each is an error at the entry, exit 3.
///
/// Mutation: let an alias replace a command, check only when an alias
/// runs, or let an alias run another; this test fails.
#[test]
fn an_alias_cannot_shadow_a_command_or_name_an_alias() {
    let shadow = project("[alias]\nclean = \"build\"\n");
    let run = shadow.cuno(&["clean"]);
    assert_eq!(run.code, Some(3), "{}", run.stderr);
    assert!(
        run.stderr
            .starts_with("error: alias `clean` cannot take the name of a built-in command\n"),
        "{}",
        run.stderr
    );
    assert!(
        run.stderr
            .ends_with("help: rename the alias; a built-in command cannot be replaced\n"),
        "{}",
        run.stderr
    );
    assert!(exists(&shadow, "target/debug/app.exe"));

    let chained = project("[alias]\nb = \"clean\"\nbb = \"b --release\"\n");
    let run = chained.cuno(&["bb"]);
    assert_eq!(run.code, Some(3), "{}", run.stderr);
    assert!(
        run.stderr
            .starts_with("error: alias `bb` runs `b`, which is not a built-in command\n"),
        "{}",
        run.stderr
    );
    assert!(
        run.stderr.contains(".cuno"),
        "the entry is shown: {}",
        run.stderr
    );
    assert!(
        run.stderr
            .ends_with("help: an alias expands to a built-in command, not to another alias\n"),
        "{}",
        run.stderr
    );
    assert!(exists(&chained, "target/release/app.exe"));
}

/// A first argument that is neither a command nor an alias is clap's
/// usage error, exit 2, as without `[alias]`.
///
/// Mutation: report an unknown word as an alias error, or run something
/// for it; this test fails.
#[test]
fn a_word_that_is_no_alias_is_a_usage_error() {
    let p = project("[alias]\nc = \"clean\"\n");
    let run = p.cuno(&["nope"]);
    assert_eq!(run.code, Some(2), "{}", run.stderr);
    assert!(
        run.stderr.contains("unrecognized subcommand 'nope'"),
        "{}",
        run.stderr
    );
    assert!(exists(&p, "target/debug/app.exe"));
}

/// A user's alias works outside any project: it runs its command, which
/// then says there is no project, rather than being an unknown word.
///
/// Mutation: read aliases only inside a project; this test fails.
#[test]
fn a_user_alias_works_outside_a_project() {
    let outside = Project::new();
    std::fs::write(
        outside.home().join("config.toml"),
        "[alias]\nc = \"clean\"\n",
    )
    .unwrap();
    let run = outside.cuno(&["c"]);
    assert_eq!(run.code, Some(3), "{}", run.stderr);
    assert!(
        run.stderr
            .starts_with("error: could not find Cuno.toml in "),
        "{}",
        run.stderr
    );
}

/// The options every command takes may come before an alias, as before a
/// command, `--color`'s value in either form.
///
/// Mutation: look for the alias only in the first argument, or step over
/// `--color` without its value; this test fails.
#[test]
fn options_before_an_alias_are_kept() {
    for options in [
        &["-q"][..],
        &["--color", "never", "-q"],
        &["--color=never", "-q"],
    ] {
        let p = project("[alias]\nc = [\"clean\", \"--profile\"]\n");
        let mut args = options.to_vec();
        args.extend(["c", "dev"]);
        p.cuno(&args).assert(0, "", "");
        assert!(!exists(&p, "target/debug"), "{options:?}");
        assert!(exists(&p, "target/release/app.exe"), "{options:?}");
    }
}

/// `help` is a command's name an alias cannot take.
///
/// Mutation: leave `help` out of the commands' names; this test fails.
#[test]
fn an_alias_cannot_be_named_help() {
    let p = project("[alias]\nhelp = \"clean\"\n");
    let run = p.cuno(&["clean"]);
    assert_eq!(run.code, Some(3), "{}", run.stderr);
    assert!(
        run.stderr
            .starts_with("error: alias `help` cannot take the name of a built-in command\n"),
        "{}",
        run.stderr
    );
}

/// A config that cannot be read stops a word that may be its alias, exit
/// 3, but not `--help`, which looks for no alias.
///
/// Mutation: read the configs for an option, or let a word through when
/// they cannot be read; this test fails.
#[test]
fn a_config_that_cannot_be_read_stops_only_an_alias() {
    let p = project("[alias]\nx = 3\n");
    let run = p.cuno(&["nope"]);
    assert_eq!(run.code, Some(3), "{}", run.stderr);
    assert!(
        run.stderr
            .contains("is neither a string nor a list of strings"),
        "{}",
        run.stderr
    );
    let help = p.cuno(&["--help"]);
    assert_eq!(help.code, Some(0), "{}", help.stderr);
}
