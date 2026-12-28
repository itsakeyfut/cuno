//! `cuno new`: every error and exit code, the projects it generates
//! building, testing and running on every compiler here, and when it runs
//! `git init`. See docs/en/specs/commands.md, "`cuno new <path>`". Also the
//! build's refusal of the executable names `cuno new` refuses for a package.

mod support;

use std::path::Path;
use std::process::Command;

use support::assert_compiled_with;
use support::compilers::{Compiler, Language, require};
use support::{Project, Run};

const COMPILERS: &[(&str, Compiler)] = &[
    #[cfg(windows)]
    ("msvc", Compiler::Msvc),
    ("clang", Compiler::Clang),
    #[cfg(windows)]
    ("clang-cl", Compiler::ClangCl),
    #[cfg(not(target_os = "macos"))]
    ("gcc", Compiler::Gcc),
    #[cfg(target_os = "macos")]
    ("apple-clang", Compiler::AppleClang),
];

/// Runs cuno with `args` in `dir`, with the project's hermetic environment
/// and `vars`.
fn cuno_in(p: &Project, dir: &Path, args: &[&str], vars: &[(&str, &str)]) -> Run {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_cuno"));
    cmd.args(args).current_dir(dir);
    p.run_command_with(cmd, vars)
}

fn lf(text: &str) -> String {
    text.replace("\r\n", "\n")
}

/// Every refusal is exit code 2 with the spec's message, and makes
/// nothing (`commands.md`, "`cuno new <path>`").
///
/// Mutations:
/// - change any message, help or exit code
/// - check the name only when given
/// - accept an existing directory
/// - accept an unknown `--std`
/// - accept two C standards (two C++ standards: the unit test
///   `std_reads_one_standard_per_language`)
/// - accept `--std` given twice
///
/// Each of these makes this test fail.
#[test]
fn every_refusal_says_what_to_do() {
    let p = Project::new();
    p.cuno(&["new", "app", "--name", "1app"]).assert(
        2,
        "",
        "error: `1app` is not a valid package name\n\
         help: a package name starts with a letter and has only letters, digits, - and _\n",
    );
    for reserved in ["con", "Com1", "LPT9"] {
        p.cuno(&["new", "dir", "--name", reserved]).assert(
            2,
            "",
            &format!(
                "error: `{reserved}` is a reserved name on Windows\nhelp: choose another name\n"
            ),
        );
    }
    p.cuno(&["new", "my game"]).assert(
        2,
        "",
        "error: `my game` is not a valid package name\n\
         help: a package name starts with a letter and has only letters, digits, - and _\n\
         help: name the package with --name\n",
    );
    p.cuno(&["new", "app", "--std", "c99"]).assert(
        2,
        "",
        "error: `c99` is not a standard cuno knows\n\
         help: use one of c11, c17, c23, c++17, c++20, c++23\n",
    );
    p.cuno(&["new", "app", "--std", "c17,c++20,c23"]).assert(
        2,
        "",
        "error: --std gives two C standards, `c17` and `c23`\n\
         help: give at most one C standard and one C++ standard\n",
    );
    assert!(!p.path().join("app").exists(), "a refusal made nothing");
    std::fs::create_dir(p.path().join("taken")).unwrap();
    p.cuno(&["new", "taken"])
        .assert(2, "", "error: `taken` already exists\n");
    let unknown = p.cuno(&["new", "app", "--std", "rust"]);
    assert_eq!(unknown.code, Some(2), "{}", unknown.stderr);
    // `,` is the only separator (`commands.md`, "`cuno new <path>`").
    let repeated = p.cuno(&["new", "app", "--std", "c17", "--std", "c++20"]);
    assert_eq!(repeated.code, Some(2), "{}", repeated.stderr);
    assert!(!p.path().join("app").exists(), "a refusal made nothing");
}

/// A package name its executable could not have, one of the directories a
/// build keeps beside the executables in any case, is refused by `cuno
/// new` and `cuno init` on every system, exit 2 as the other names they
/// refuse are, with nothing written; a `--lib` package, with no default
/// executable, may be so named (`commands.md`, "`cuno new <path>`").
///
/// Mutations:
/// - delete either call of `profile_subdir_named` in `new.rs`
/// - compare with case
/// - refuse the name with `--lib` too
/// - give it another exit code
///
/// Each of these makes this test fail.
#[test]
fn a_name_of_cuno_s_directories_is_refused_by_new_and_init() {
    let p = Project::new();
    for (name, dir) in [
        ("test", "test"),
        ("Lib", "lib"),
        ("bench", "bench"),
        ("Coverage", "coverage"),
    ] {
        p.cuno(&["new", name, "--vcs", "none"]).assert(
            2,
            "",
            &format!(
                "error: `{name}` cannot name a package: its executable would take the name of cuno's `{dir}` directory\n\
                 help: choose another name; bench, coverage, gen, lib, obj and test are cuno's\n\
                 help: name the package with --name\n"
            ),
        );
        assert!(!p.path().join(name).exists(), "a refusal made {name}");
    }
    p.cuno(&["new", "app", "--name", "OBJ", "--vcs", "none"]).assert(
        2,
        "",
        "error: `OBJ` cannot name a package: its executable would take the name of cuno's `obj` directory\n\
         help: choose another name; bench, coverage, gen, lib, obj and test are cuno's\n",
    );
    assert!(!p.path().join("app").exists(), "a refusal made app");
    std::fs::create_dir(p.path().join("gen")).unwrap();
    p.cuno(&["init", "gen", "--vcs", "none"]).assert(
        2,
        "",
        "error: `gen` cannot name a package: its executable would take the name of cuno's `gen` directory\n\
         help: choose another name; bench, coverage, gen, lib, obj and test are cuno's\n\
         help: name the package with --name\n",
    );
    let written: Vec<_> = std::fs::read_dir(p.path().join("gen")).unwrap().collect();
    assert!(written.is_empty(), "init wrote {written:?}");
    std::fs::create_dir(p.path().join("coverage")).unwrap();
    p.cuno(&["init", "coverage", "--vcs", "none"]).assert(
        2,
        "",
        "error: `coverage` cannot name a package: its executable would take the name of cuno's `coverage` directory\n\
         help: choose another name; bench, coverage, gen, lib, obj and test are cuno's\n\
         help: name the package with --name\n",
    );
    let lib = p.cuno(&["new", "test", "--lib", "--vcs", "none"]);
    assert_eq!(lib.code, Some(0), "{}", lib.stderr);
}

/// The build refuses the same names for an executable that `cuno new`
/// refuses for a package, on every system, exit 3 with the entry file
/// named (`project-layout.md`, "Entry files and package body"): a project
/// that builds on one system builds on the others.
///
/// Mutation: delete the `check_executable_names` call in `pipeline.rs`, or
/// refuse the names only on Linux; this test fails.
#[test]
fn the_build_refuses_an_executable_named_as_cuno_s_directory() {
    let (compiler, name, exe) = if cfg!(windows) {
        (Compiler::Msvc, "msvc", "x.exe")
    } else if cfg!(target_os = "macos") {
        (Compiler::AppleClang, "apple-clang", "x")
    } else {
        (Compiler::Gcc, "gcc", "x")
    };
    if require(compiler, Language::Cxx, "x.cpp", exe).is_none() {
        return;
    }
    let p = Project::new()
        .file(
            "Cuno.toml",
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[[bin]]\nname = \"test\"\npath = \"src/main.cpp\"\n",
        )
        .file("src/main.cpp", "int main() { return 0; }\n");
    for command in ["build", "check"] {
        p.cuno(&[command, "--compiler", name]).assert(
            3,
            "",
            "error: an executable cannot be named `test`, as cuno keeps its `test` directory beside the executables (src/main.cpp)\n\
             help: name the executable otherwise with [[bin]] name; bench, coverage, gen, lib, obj and test are cuno's\n",
        );
    }
    assert!(!p.path().join("target/debug/test").exists());
}

/// A path that depends on the current drive (`C:np`) is refused by `cuno
/// new` and `cuno init` alike, exit 3, with nothing created, as every path
/// the user writes is (`commands.md`, "`cuno new <path>`").
///
/// Mutation: join the path to the current directory as written; this test
/// fails (the package is created, and success reported).
// A drive-relative path is a Windows thing.
#[cfg(windows)]
#[test]
fn a_drive_relative_path_is_refused_by_new_and_init() {
    let p = Project::new();
    // The drive the project is on: its per-drive current directory is the
    // project itself, so a path accepted by mistake lands here, not
    // somewhere else on the machine.
    let drive = p.path().to_string_lossy().chars().next().unwrap();
    let path = format!("{drive}:np");
    let expected = format!(
        "error: the path is `{path}`, which depends on the current drive\n\
         help: write an absolute path, or a path relative to the current directory\n"
    );
    p.cuno(&["new", &path, "--vcs", "none"])
        .assert(3, "", &expected);
    p.cuno(&["init", &path, "--vcs", "none"])
        .assert(3, "", &expected);
    assert!(!p.path().join("np").exists(), "a refusal made nothing");
}

support::per_compiler! {
    /// Every standard `cuno new` takes gives a package that builds, passes its
    /// tests and runs on every compiler, and with no warning even at the
    /// strictest settings a user may add (pedantic, warnings as errors, and for
    /// C++ no exceptions or RTTI): the sample is code cuno wrote into their
    /// package. Each sample's tests are the macro API's, which C++20 and
    /// C++23 build and run like C and C++17 (`testing.md`, "Recommended
    /// split and the `cuno new` sample").
    ///
    /// Mutations:
    /// - break the macro API under C++20 only
    /// - put a warning in a sample
    /// - put the tests in the entry file
    /// - map a standard to another
    /// - have `main` print anything else
    /// - drop the C++23 sample's `std::format` fallback (GCC 13's libstdc++
    ///   has no `<print>`)
    ///
    /// Each of these makes a test here fail.
    every_generated_package_builds_tests_and_runs = generated_package,
    [#[cfg(windows)] msvc = Msvc, clang = Clang, #[cfg(windows)] clang_cl = ClangCl, #[cfg(not(target_os = "macos"))] gcc = Gcc, #[cfg(target_os = "macos")] apple_clang = AppleClang]
}

/// [`every_generated_package_builds_tests_and_runs`] on one compiler, when
/// it is here.
fn generated_package(name: &str, compiler: Compiler) {
    let exe = format!("x{}", std::env::consts::EXE_SUFFIX);
    if require(compiler, Language::C, "x.c", &exe).is_none() {
        return;
    }
    for (standard, test_line) in [
        ("c++20", "test add adds ... ok"),
        ("c++23", "test add adds ... ok"),
        ("c++17", "test add adds ... ok"),
        ("c11", "test add adds ... ok"),
        ("c17", "test add adds ... ok"),
        ("c23", "test add adds ... ok"),
        // C++ calling C (`commands.md`, "Generated files").
        ("c11,c++17", "test add adds ... ok"),
        ("c17,c++20", "test add adds ... ok"),
        ("c23,c++23", "test add adds ... ok"),
    ] {
        let p = Project::new();
        let made = p.cuno(&["new", "app", "--std", standard, "--vcs", "none"]);
        assert_eq!(made.code, Some(0), "{standard}: {}", made.stderr);
        let app = p.path().join("app");
        // Listed, not opened: the file system here opens either case.
        let names: Vec<String> = std::fs::read_dir(&app)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert!(
            names.contains(&"Cuno.toml".to_owned()),
            "{standard}: {names:?}"
        );
        let manifest = std::fs::read_to_string(app.join("Cuno.toml")).unwrap();
        for one in standard.split(',') {
            assert!(
                manifest.contains(&format!(
                    "{} = \"{one}\"\n",
                    if one.starts_with("c++") {
                        "cxx-std"
                    } else {
                        "c-std"
                    }
                )),
                "{standard}: {manifest}"
            );
        }
        // The generated `[build]` is hardened (`commands.md`, "`cuno new
        // <path>`"); the strict settings join that table.
        let hardened = "[build]\nhardening = \"standard\"\n";
        assert!(manifest.contains(hardened), "{standard}: {manifest}");
        let strict = if standard.contains("c++") {
            "warnings = \"pedantic\"\nwarnings-as-errors = true\nexceptions = false\nrtti = false\n"
        } else {
            "warnings = \"pedantic\"\nwarnings-as-errors = true\n"
        };
        let manifest = manifest.replace(hardened, &format!("{hardened}{strict}"));
        std::fs::write(app.join("Cuno.toml"), manifest).unwrap();
        let test = cuno_in(&p, &app, &["-q", "test", "--compiler", name], &[]);
        assert_eq!(test.code, Some(0), "{standard} {name}:\n{}", test.stderr);
        assert_compiled_with(&app, compiler, &format!("{standard} {name}"));
        let out = lf(&test.stderr);
        assert!(out.contains(test_line), "{standard} {name}:\n{out}");
        assert!(!out.contains("warning"), "{standard} {name}:\n{out}");
        let run = cuno_in(&p, &app, &["-q", "run", "--compiler", name], &[]);
        assert_eq!(
            (run.code, lf(&run.stdout), lf(&run.stderr)),
            (Some(0), "1 + 2 = 3\n".to_owned(), String::new()),
            "{standard} {name}"
        );
    }
}

/// The package gets a repository and a `.gitignore` of cuno's outputs,
/// except inside a repository, where it gets the `.gitignore` alone; with
/// `--vcs none`, or no git, neither; with no git, a warning
/// (`commands.md`, "`cuno new <path>`").
///
/// Mutations:
/// - run `git init` inside a repository
/// - skip it outside one
/// - write a `.gitignore` under `--vcs none` or with no git
/// - change what it ignores
/// - stay silent with no git
///
/// Each of these makes this test fail.
#[test]
fn git_is_initialised_where_it_should_be() {
    let p = Project::new();
    let made = p.cuno(&["new", "fresh"]);
    assert_eq!(made.code, Some(0), "{}", made.stderr);
    assert_eq!(lf(&made.stderr), "     Created `fresh` package\n");
    assert!(p.path().join("fresh/.git").is_dir());
    assert_eq!(
        lf(&std::fs::read_to_string(p.path().join("fresh/.gitignore")).unwrap()),
        "# What cuno makes, which is not edited by hand: the build's output, its\n\
         # local settings, and the files it writes for editors, fmt, lint and\n\
         # Visual Studio (cuno ide vs).\n\
         target/\n.cuno/\ncompile_commands.json\n.clang-format\n.clang-tidy\n/*.sln\n"
    );

    std::fs::create_dir_all(p.path().join("repo/.git")).unwrap();
    let inside = p.cuno(&["new", "repo/app"]);
    assert_eq!(inside.code, Some(0), "{}", inside.stderr);
    assert!(!p.path().join("repo/app/.git").exists());
    assert!(p.path().join("repo/app/.gitignore").is_file());

    let none = p.cuno(&["new", "plain", "--vcs", "none"]);
    assert_eq!(none.code, Some(0), "{}", none.stderr);
    assert!(!p.path().join("plain/.git").exists());
    assert!(!p.path().join("plain/.gitignore").exists());

    let missing = cuno_in(&p, p.path(), &["new", "nogit"], &[("PATH", "")]);
    assert_eq!(missing.code, Some(0), "{}", missing.stderr);
    assert_eq!(
        lf(&missing.stderr),
        "warning: git was not found; the package is not under version control\n     Created `nogit` package\n"
    );
    assert!(!p.path().join("nogit/.git").exists());
    assert!(!p.path().join("nogit/.gitignore").exists());
    assert!(p.path().join("nogit/Cuno.toml").is_file());
}

/// `-q` leaves out the `Created` line.
///
/// Mutation: print it under `-q`; this test fails.
#[test]
fn quiet_creates_silently() {
    let p = Project::new();
    p.cuno(&["-q", "new", "app", "--vcs", "none"])
        .assert(0, "", "");
}

/// `--name` names the package whatever the directory is called; the
/// package's directory is found with `..` resolved, so it is not taken to
/// be inside a repository it only passes through on the way.
///
/// Mutation: write the directory's name into `Cuno.toml`, or walk up the
/// path as written; this test fails.
#[test]
fn the_name_and_the_place_are_the_packages() {
    let p = Project::new();
    let named = p.cuno(&["new", "dir", "--name", "other", "--vcs", "none"]);
    assert_eq!(lf(&named.stderr), "     Created `other` package\n");
    let manifest = std::fs::read_to_string(p.path().join("dir/Cuno.toml")).unwrap();
    assert!(manifest.contains("name = \"other\"\n"), "{manifest}");

    std::fs::create_dir_all(p.path().join("repo/.git")).unwrap();
    std::fs::create_dir_all(p.path().join("repo/sub")).unwrap();
    std::fs::create_dir_all(p.path().join("elsewhere")).unwrap();
    let run = cuno_in(
        &p,
        &p.path().join("repo/sub"),
        &["new", "../../elsewhere/app"],
        &[],
    );
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(
        p.path().join("elsewhere/app/.git").is_dir(),
        "git init was skipped"
    );
}

/// A `GIT_DIR` inherited from a git hook does not redirect `git init`:
/// the package gets its own repository and the other is left alone, as
/// for every git cuno runs (`commands.md`, "`cuno new <path>`").
///
/// Mutation: pass the process environment to `git init` again (start git
/// with `std::process::Command::new("git")`); this test fails.
#[test]
fn git_init_ignores_an_inherited_git_dir() {
    let p = Project::new();
    let other = p.cuno(&["new", "other"]);
    assert_eq!(other.code, Some(0), "{}", other.stderr);
    let other_git = p.path().join("other/.git");
    let config = std::fs::read(other_git.join("config")).unwrap();
    let made = cuno_in(
        &p,
        p.path(),
        &["new", "app"],
        &[("GIT_DIR", other_git.to_str().unwrap())],
    );
    assert_eq!(made.code, Some(0), "{}", made.stderr);
    assert!(p.path().join("app/.git").is_dir(), "{}", made.stderr);
    assert!(p.path().join("app/.gitignore").is_file());
    assert_eq!(std::fs::read(other_git.join("config")).unwrap(), config);
}

/// When `git init` fails, a warning carries git's own message and no
/// `.gitignore` is written; a warning survives `-q`; a file that cannot be
/// written is exit code 3 naming it (`commands.md`, "`cuno new <path>`").
///
/// Mutations:
/// - drop the warning of a failed `git init`
/// - write a `.gitignore` anyway
/// - hide warnings under `-q`
/// - change the exit code of a write that fails
///
/// Each of these makes this test fail.
#[test]
fn failures_are_said_and_left_to_see() {
    let p = Project::new();
    // A global configuration git cannot read fails every git command.
    std::fs::write(p.path().join("bad.cfg"), "[[[\n").unwrap();
    let bad_config = p.path().join("bad.cfg");
    let failed = cuno_in(
        &p,
        p.path(),
        &["new", "app"],
        &[("GIT_CONFIG_GLOBAL", bad_config.to_str().unwrap())],
    );
    assert_eq!(failed.code, Some(0), "{}", failed.stderr);
    assert!(
        lf(&failed.stderr).starts_with("warning: git init failed: fatal: "),
        "{}",
        failed.stderr
    );
    assert!(!p.path().join("app/.gitignore").exists());

    let quiet = cuno_in(&p, p.path(), &["-q", "new", "quiet"], &[("PATH", "")]);
    assert_eq!(
        lf(&quiet.stderr),
        "warning: git was not found; the package is not under version control\n"
    );

    std::fs::write(p.path().join("afile"), "").unwrap();
    let blocked = p.cuno(&["new", "afile/sub"]);
    assert_eq!(blocked.code, Some(3), "{}", blocked.stderr);
    assert!(
        blocked.stderr.starts_with("error: cannot write "),
        "{}",
        blocked.stderr
    );
}

/// Writes the user's `<cuno home>/config.toml`.
fn user_config(p: &Project, contents: &str) {
    std::fs::write(p.home().join("config.toml"), contents).unwrap();
}

/// `cuno new` follows the user's `[term] color`, as every command does
/// (`commands.md`, "Available for all commands").
///
/// Mutation: dispatch `new` without reading the user's settings; this test
/// fails.
#[test]
fn the_users_term_color_applies() {
    let p = Project::new();
    user_config(&p, "[term]\ncolor = \"always\"\n");
    let run = p.cuno(&["new", "app", "--vcs", "none"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(run.stderr.contains("\u{1b}["), "{:?}", run.stderr);
}

/// `cuno new` reads no project: inside one whose `Cuno.toml` is broken it
/// still creates the package.
///
/// Mutation: resolve every layer for `new`, the surrounding project
/// included; this test fails.
#[test]
fn a_surrounding_project_is_not_read() {
    let p = Project::new().file("Cuno.toml", "[package\n");
    let run = p.cuno(&["new", "app", "--vcs", "none"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(p.path().join("app").join("Cuno.toml").is_file());
}

/// A user `config.toml` that cannot be read stops `cuno new` with exit 3,
/// before anything is created.
///
/// Mutation: let `new` go on when the user's settings fail; this test
/// fails.
#[test]
fn a_broken_user_config_stops_it() {
    let p = Project::new();
    user_config(&p, "[term\n");
    let run = p.cuno(&["new", "app", "--vcs", "none"]);
    assert_eq!(run.code, Some(3), "{}", run.stderr);
    assert!(run.stderr.contains("config.toml"), "{}", run.stderr);
    assert!(!p.path().join("app").exists());
}

/// `--lib` keeps what `--vcs` does: inside a repository the library package
/// gets cuno's `.gitignore`, as any package does.
///
/// Mutation: skip the `.gitignore` with `--lib`; this test fails.
#[test]
fn a_library_package_gets_the_gitignore() {
    let p = Project::new().file(".git/HEAD", "");
    let made = p.cuno(&["new", "my-lib", "--lib"]);
    assert_eq!(made.code, Some(0), "{}", made.stderr);
    assert!(p.path().join("my-lib/.gitignore").is_file());
    assert!(p.path().join("my-lib/include/my-lib/my-lib.h").is_file());
}

/// `cuno new --help` and `cuno init --help` show `--std` and `--compiler`,
/// with the key each standard is written under.
///
/// Mutation: drop either option from the help, or which key a standard is
/// written under; this test fails.
#[test]
fn the_help_shows_std_and_compiler() {
    let p = Project::new();
    for command in ["new", "init"] {
        let run = p.cuno(&[command, "--help"]);
        assert_eq!(run.code, Some(0), "{command}: {}", run.stderr);
        assert!(
            run.stdout.contains("--std <STANDARD>") && run.stdout.contains("--compiler <NAME>"),
            "{command}: {}",
            run.stdout
        );
        assert!(
            run.stdout.contains("written as c-std")
                && run.stdout.contains("written as cxx-std")
                && run.stdout.contains("one of each, comma-separated"),
            "{command}: {}",
            run.stdout
        );
    }
}

/// `--compiler` is written to `[toolchain] compiler`, which then chooses
/// the compiler; without it no `[toolchain]` is written; an unknown name
/// is the build commands' error, exit code 3, and nothing is made.
/// `cuno init` takes it the same way.
///
/// Mutation: write a compiler when none was given, drop the one given
/// (by `cuno new`, or by `cuno init` over sources), or accept an unknown
/// name; this test fails.
#[test]
fn compiler_is_written_only_when_given() {
    let p = Project::new();
    let made = p.cuno(&["new", "app", "--compiler", "clang", "--vcs", "none"]);
    assert_eq!(made.code, Some(0), "{}", made.stderr);
    let manifest = std::fs::read_to_string(p.path().join("app/Cuno.toml")).unwrap();
    assert!(
        manifest.ends_with("\n[toolchain]\ncompiler = \"clang\"\n"),
        "{manifest}"
    );
    if require(Compiler::Clang, Language::Cxx, "x.cpp", "x.exe").is_some() {
        let mut doctor = Command::new(env!("CARGO_BIN_EXE_cuno"));
        doctor.arg("doctor").current_dir(p.path().join("app"));
        let said = p.run_command(doctor).stderr;
        assert!(
            said.contains("([toolchain] compiler in Cuno.toml)"),
            "{said}"
        );
    }

    let made = p.cuno(&["new", "plain", "--vcs", "none"]);
    assert_eq!(made.code, Some(0), "{}", made.stderr);
    let manifest = std::fs::read_to_string(p.path().join("plain/Cuno.toml")).unwrap();
    assert!(!manifest.contains("[toolchain]"), "{manifest}");

    let error = "error: --compiler names `nope`, which is not a compiler cuno knows";

    // `cuno new` makes no directory.
    let run = p.cuno(&["new", "new-nope", "--compiler", "nope", "--vcs", "none"]);
    assert_eq!(run.code, Some(3), "new: {}", run.stderr);
    assert!(run.stderr.starts_with(error), "new: {}", run.stderr);
    assert!(!p.path().join("new-nope").exists());

    // `cuno init` writes nothing into the directory it was given.
    let target = p.path().join("init-nope");
    std::fs::create_dir_all(&target).unwrap();
    let run = p.cuno(&[
        "init",
        &target.to_string_lossy(),
        "--compiler",
        "nope",
        "--vcs",
        "none",
    ]);
    assert_eq!(run.code, Some(3), "init: {}", run.stderr);
    assert!(run.stderr.starts_with(error), "init: {}", run.stderr);
    assert_eq!(std::fs::read_dir(&target).unwrap().count(), 0);

    // `cuno init` writes it too, over sources already there as well as in
    // an empty directory.
    for (dir, held) in [("from-init", None), ("over-sources", Some("src/main.cpp"))] {
        let dir = p.path().join(dir);
        std::fs::create_dir_all(&dir).unwrap();
        if let Some(source) = held {
            std::fs::create_dir_all(dir.join("src")).unwrap();
            std::fs::write(dir.join(source), "int main() { return 0; }\n").unwrap();
        }
        let run = p.cuno(&[
            "init",
            &dir.to_string_lossy(),
            "--compiler",
            "gcc",
            "--vcs",
            "none",
        ]);
        assert_eq!(run.code, Some(0), "{held:?}: {}", run.stderr);
        let manifest = std::fs::read_to_string(dir.join("Cuno.toml")).unwrap();
        assert!(
            manifest.ends_with("\n[toolchain]\ncompiler = \"gcc\"\n"),
            "{held:?}: {manifest}"
        );
    }
}
