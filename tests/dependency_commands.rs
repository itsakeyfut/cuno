//! `cuno add`, `remove`, `update`, `tree` and `fetch` on local repositories
//! reached as `file://`, so that no test needs the network. See
//! docs/en/specs/commands.md, "`cuno add`" to "`cuno fetch`".

mod support;

use std::path::Path;
use std::process::Command;

use support::archive;
use support::compilers::{Compiler, Language, require};
use support::{Project, Run};

/// The compiler the tests that build use: MSVC on Windows, GCC on Linux and Apple Clang on macOS.
#[cfg(windows)]
const COMPILER: (&str, Compiler) = ("msvc", Compiler::Msvc);
#[cfg(target_os = "linux")]
const COMPILER: (&str, Compiler) = ("gcc", Compiler::Gcc);
#[cfg(target_os = "macos")]
const COMPILER: (&str, Compiler) = ("apple-clang", Compiler::AppleClang);

/// Runs `git` with `args` in `dir`, as a fixed author, and returns what it
/// printed.
fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args([
            "-c",
            "user.name=cuno",
            "-c",
            "user.email=cuno@example.com",
            "-c",
            "core.autocrlf=false",
            "-c",
            "init.defaultBranch=main",
        ])
        .args(args)
        .current_dir(dir)
        .output()
        .expect("git should run");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

/// A library `name` at `p/<name>`, whose `value()` returns `value`, with
/// `extra` after its `[lib]`; committed and tagged `v1` when `tagged`.
/// Returns its `file://` URL.
fn library(p: &Project, name: &str, value: i32, extra: &str, tagged: bool) -> String {
    let root = p.path().join(name);
    let write = |path: &str, text: &str| {
        let file = root.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    };
    write(
        "Cuno.toml",
        &format!("[package]\nname = \"{name}\"\nversion = \"1.0.0\"\n\n[lib]\n{extra}"),
    );
    write(
        &format!("include/{name}/{name}.h"),
        &format!("#pragma once\n\nnamespace {name} {{\n\nint value();\n\n}} // namespace {name}\n"),
    );
    write(
        &format!("src/{name}.cpp"),
        &format!("#include <{name}/{name}.h>\n\nint {name}::value() {{ return {value}; }}\n"),
    );
    if tagged {
        git(&root, &["init", "--quiet"]);
        git(&root, &["add", "-A"]);
        git(&root, &["commit", "--quiet", "-m", "one"]);
        git(&root, &["tag", "v1"]);
    }
    support::file_url(&root)
}

/// Commits `value` as `name::value()`'s result in `p/<name>` and moves its
/// tag `v1` there. Returns the new commit.
fn move_tag(p: &Project, name: &str, value: i32) -> String {
    let root = p.path().join(name);
    std::fs::write(
        root.join(format!("src/{name}.cpp")),
        format!("#include <{name}/{name}.h>\n\nint {name}::value() {{ return {value}; }}\n"),
    )
    .unwrap();
    git(&root, &["commit", "--quiet", "-am", "moved"]);
    git(&root, &["tag", "--force", "v1"]);
    git(&root, &["rev-parse", "HEAD"])
}

/// cuno with `args` in `p/<dir>`.
fn cuno_in(p: &Project, dir: &str, args: &[&str]) -> Run {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_cuno"));
    cmd.args(args).current_dir(p.path().join(dir));
    p.run_command(cmd)
}

/// A file of `p`.
fn read(p: &Project, path: &str) -> String {
    std::fs::read_to_string(p.path().join(path)).unwrap_or_default()
}

/// Whether [`COMPILER`] is here, which the tests that build use.
fn compiler_here() -> bool {
    require(COMPILER.1, Language::C, "x.c", "x.exe").is_some()
}

/// The package `app`, with a comment and CRLF line endings, as a user's
/// own `Cuno.toml` may have.
const APP: &str = "# the app\r\n[package]\r\nname = \"app\" # its name\r\nversion = \"0.1.0\"\r\n";

/// A path dependency's directory is named by the project, not by cuno.
/// Into a pipe, as here, `cuno tree` writes it as it is, for the tool that
/// reads it; on a terminal it would be escaped (`render_tree`'s test)
/// (`docs/en/specs/commands.md`, "Format").
///
/// Mutation: escape the data whatever the output; this test fails.
#[test]
fn a_dependency_s_path_is_written_as_it_is_into_a_pipe() {
    let dir = "li\u{202e}b";
    let p = Project::new()
        .file(
            "app/Cuno.toml",
            &format!("{APP}\r\n[dependencies]\r\nlib = {{ path = \"../{dir}\" }}\r\n"),
        )
        .file("app/src/main.cpp", "int main() { return 0; }\n")
        .file(
            &format!("{dir}/Cuno.toml"),
            "[package]\nname = \"lib\"\nversion = \"0.1.0\"\n[lib]\nkind = \"header-only\"\n",
        )
        .file(&format!("{dir}/include/lib.h"), "#pragma once\n");
    let tree = cuno_in(&p, "app", &["tree"]);
    assert_eq!(tree.code, Some(0), "{}", tree.stderr);
    assert!(
        tree.stdout.contains("lib v0.1.0 (path ../li\u{202e}b)"),
        "{}",
        tree.stdout
    );
}

/// A source holding credentials is refused with exit code 3 and a help
/// line, from `Cuno.toml` and from `cuno add`, and the secret is printed
/// nowhere, `http://` included, whose own error would show the URL
/// (`docs/en/specs/dependencies.md`, "Writing `[dependencies]`").
///
/// Mutations:
/// - drop the check
/// - check it after the `https://` check
/// - give the error no help line
/// - show a name holding credentials given to `cuno add`
///
/// Each of these makes this test fail.
#[test]
fn a_source_holding_credentials_is_refused_unshown() {
    for url in [
        "https://user:SECRET@example.com/x.zip",
        "http://user:SECRET@example.com/x.zip",
    ] {
        let p = Project::new()
            .file(
                "app/Cuno.toml",
                &format!("{APP}\r\n[dependencies]\r\nx = {{ url = \"{url}\" }}\r\n"),
            )
            .file("app/src/main.cpp", "int main() { return 0; }\n");
        let run = cuno_in(&p, "app", &["tree"]);
        assert_eq!(run.code, Some(3), "{url}: {}", run.stderr);
        assert!(
            run.stderr.contains("holds credentials"),
            "{url}: {}",
            run.stderr
        );
        assert!(
            run.stderr.contains("help: download the archive"),
            "{}",
            run.stderr
        );
        assert!(
            !run.stderr.contains("SECRET") && !run.stdout.contains("SECRET"),
            "{}",
            run.stderr
        );
    }
    let p = Project::new()
        .file("app/Cuno.toml", APP)
        .file("app/src/main.cpp", "int main() { return 0; }\n");
    let run = cuno_in(
        &p,
        "app",
        &["add", "--git", "https://SECRET@example.com/x.git"],
    );
    assert_eq!(run.code, Some(3), "{}", run.stderr);
    assert!(
        run.stderr.contains("help: let git supply them"),
        "{}",
        run.stderr
    );
    assert!(
        !run.stderr.contains("SECRET") && !run.stdout.contains("SECRET"),
        "{}",
        run.stderr
    );
    assert_eq!(read(&p, "app/Cuno.toml"), APP);
    // A repository given where the name goes.
    let run = cuno_in(&p, "app", &["add", "https://x:SECRET@example.com/y.git"]);
    assert_eq!(run.code, Some(3), "{}", run.stderr);
    assert!(run.stderr.contains("holds credentials"), "{}", run.stderr);
    assert!(!run.stderr.contains("SECRET"), "{}", run.stderr);
}

/// M6's criterion: `cuno add --git` adds a library from Git without the
/// user giving a hash, and the build uses it. The rest of `Cuno.toml`,
/// its comments and line endings, stays; the line says what was added.
/// Adding it again replaces its entry; a source that cannot be fetched
/// writes nothing.
///
/// Mutations:
/// - lose a comment or the line endings
/// - write `Cuno.toml` or `Cuno.lock` after a failed fetch
/// - add a second entry for a name already there
/// - print another line
///
/// Each of these makes this test fail.
#[test]
fn a_git_library_is_added_and_built() {
    if !compiler_here() {
        return;
    }
    let p = Project::new();
    let url = library(&p, "mylib", 3, "", true);
    let commit = git(&p.path().join("mylib"), &["rev-parse", "v1"]);
    let p = p.file("app/Cuno.toml", APP).file(
        "app/src/main.cpp",
        "#include <cstdio>\n\n#include <mylib/mylib.h>\n\nint main() { std::printf(\"%d\\n\", mylib::value()); }\n",
    );

    let missing = format!("{}-missing", url);
    let failed = cuno_in(&p, "app", &["add", "--git", &missing]);
    assert_eq!(failed.code, Some(3), "{}", failed.stderr);
    assert_eq!(read(&p, "app/Cuno.toml"), APP);
    assert!(!p.path().join("app/Cuno.lock").exists());

    let added = cuno_in(&p, "app", &["add", "--git", &url, "--tag", "v1"]);
    assert_eq!(added.code, Some(0), "{}", added.stderr);
    for line in [
        format!("Fetching {url}"),
        format!("Adding mylib v1.0.0 (git {url}#{})", &commit[..12]),
        "Locking mylib v1.0.0".to_owned(),
    ] {
        assert!(added.stderr.contains(&line), "{line}: {}", added.stderr);
    }
    assert_eq!(
        read(&p, "app/Cuno.toml"),
        format!("{APP}\r\n[dependencies]\r\nmylib = {{ git = \"{url}\", tag = \"v1\" }}\r\n")
    );
    let run = cuno_in(&p, "app", &["-q", "run", "--compiler", COMPILER.0]);
    assert_eq!(
        (run.code, run.stdout.trim()),
        (Some(0), "3"),
        "{}",
        run.stderr
    );

    let again = cuno_in(&p, "app", &["add", "--git", &url]);
    assert_eq!(again.code, Some(0), "{}", again.stderr);
    assert!(
        again.stderr.contains("Replacing mylib in Cuno.toml"),
        "{}",
        again.stderr
    );
    assert_eq!(read(&p, "app/Cuno.toml").matches("mylib =").count(), 1);
    assert!(read(&p, "app/Cuno.toml").contains(&format!("mylib = {{ git = \"{url}\" }}")));
}

/// A path is resolved from where cuno runs and written from `Cuno.toml`'s
/// directory; `cuno remove` takes the entries out, keeping a comment above
/// one, and updates `Cuno.lock`; a name that is not a dependency removes
/// none.
///
/// Mutations:
/// - write the path as given
/// - drop the comment above a removed entry
/// - remove the names found before a missing one
/// - leave the lock
///
/// Each of these makes this test fail.
#[test]
fn paths_are_added_and_removed() {
    let p = Project::new();
    library(&p, "one", 1, "kind = \"header-only\"\n", false);
    library(&p, "two", 2, "kind = \"header-only\"\n", false);
    let p = p
        .file(
            "app/Cuno.toml",
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\n",
        )
        .file("app/src/main.cpp", "int main() {}\n");
    for name in ["one", "two"] {
        let run = cuno_in(&p, "app/src", &["add", "--path", &format!("../../{name}")]);
        assert_eq!(run.code, Some(0), "{}", run.stderr);
        assert!(
            run.stderr
                .contains(&format!("Adding {name} v1.0.0 (path ../{name})")),
            "{}",
            run.stderr
        );
    }
    let manifest = read(&p, "app/Cuno.toml").replace("one = ", "# the first\none = ");
    std::fs::write(p.path().join("app/Cuno.toml"), &manifest).unwrap();
    assert!(manifest.contains("one = { path = \"../one\" }\ntwo = { path = \"../two\" }"));

    let refused = cuno_in(&p, "app", &["remove", "one", "nope"]);
    assert_eq!(refused.code, Some(3), "{}", refused.stderr);
    assert!(
        refused
            .stderr
            .contains("`nope` is not a dependency in Cuno.toml"),
        "{}",
        refused.stderr
    );
    assert_eq!(read(&p, "app/Cuno.toml"), manifest);

    let removed = cuno_in(&p, "app", &["remove", "one"]);
    assert_eq!(removed.code, Some(0), "{}", removed.stderr);
    for line in ["Removing one from Cuno.toml", "Removing one v1.0.0"] {
        assert!(removed.stderr.contains(line), "{line}: {}", removed.stderr);
    }
    assert!(
        read(&p, "app/Cuno.toml")
            .contains("[dependencies]\n# the first\ntwo = { path = \"../two\" }"),
        "{}",
        read(&p, "app/Cuno.toml")
    );
    assert!(!read(&p, "app/Cuno.lock").contains("name = \"one\""));
}

/// `cuno update <name>` moves only that dependency and what it brings to
/// its tag's current commit, saying from what to what; `cuno update` moves
/// every one; a name that is not a dependency is an error.
///
/// Mutation: update a dependency other than the one named, keep the
/// record of the one named, or print another line; this test fails.
#[test]
fn update_moves_what_is_named() {
    let p = Project::new();
    let a = library(&p, "a", 1, "kind = \"header-only\"\n", true);
    let b = library(&p, "b", 2, "kind = \"header-only\"\n", true);
    let (a1, b1) = (
        git(&p.path().join("a"), &["rev-parse", "v1"]),
        git(&p.path().join("b"), &["rev-parse", "v1"]),
    );
    let p = p
        .file(
            "app/Cuno.toml",
            &format!(
                "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\na = {{ git = \"{a}\", tag = \"v1\" }}\nb = {{ git = \"{b}\", tag = \"v1\" }}\n"
            ),
        )
        .file("app/src/main.cpp", "int main() {}\n");
    assert_eq!(cuno_in(&p, "app", &["-q", "fetch"]).code, Some(0));
    let (a2, b2) = (move_tag(&p, "a", 10), move_tag(&p, "b", 20));

    let one = cuno_in(&p, "app", &["update", "a"]);
    assert_eq!(one.code, Some(0), "{}", one.stderr);
    assert!(
        one.stderr
            .contains(&format!("Updating a {} -> {}", &a1[..12], &a2[..12])),
        "{}",
        one.stderr
    );
    assert!(!one.stderr.contains("Updating b"), "{}", one.stderr);
    let lock = read(&p, "app/Cuno.lock");
    assert!(lock.contains(&a2) && lock.contains(&b1), "{lock}");

    let all = cuno_in(&p, "app", &["update"]);
    assert!(
        all.stderr
            .contains(&format!("Updating b {} -> {}", &b1[..12], &b2[..12])),
        "{}",
        all.stderr
    );
    assert!(read(&p, "app/Cuno.lock").contains(&b2));

    let nope = cuno_in(&p, "app", &["update", "nope"]);
    assert_eq!(nope.code, Some(3), "{}", nope.stderr);
    assert!(
        nope.stderr
            .contains("`nope` is not a dependency in Cuno.toml")
    );
}

/// `cuno tree` draws the graph from the root, children in name order, a
/// package seen before marked `(*)` with nothing below it; its status lines
/// go to standard error. `cuno fetch` prints only what it fetched and
/// locked, and nothing when there is nothing to do.
///
/// Mutations:
/// - order children otherwise
/// - repeat what lies below a package seen before
/// - print the tree on standard error
/// - print more from `cuno fetch`
///
/// Each of these makes this test fail.
#[test]
fn the_tree_and_fetch_say_what_they_should() {
    let p = Project::new();
    let a = library(&p, "a", 1, "kind = \"header-only\"\n", true);
    let commit = git(&p.path().join("a"), &["rev-parse", "v1"]);
    let p = p
        .file(
            "c/Cuno.toml",
            &format!(
                "[package]\nname = \"c\"\nversion = \"0.3.0\"\n\n[lib]\nkind = \"header-only\"\n\n[dependencies]\na = {{ git = \"{a}\", tag = \"v1\" }}\n"
            ),
        )
        .file(
            "app/Cuno.toml",
            &format!(
                "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\nc = {{ path = \"../c\" }}\na = {{ git = \"{a}\", tag = \"v1\" }}\n"
            ),
        )
        .file("app/src/main.cpp", "int main() {}\n");

    let fetched = cuno_in(&p, "app", &["fetch"]);
    assert_eq!(fetched.code, Some(0), "{}", fetched.stderr);
    let lines: Vec<&str> = fetched.stderr.lines().map(str::trim).collect();
    assert_eq!(
        lines,
        [
            format!("Fetching a ({a})").as_str(),
            "Locking a v1.0.0",
            "Locking app v0.1.0",
            "Locking c v0.3.0",
        ]
    );
    let again = cuno_in(&p, "app", &["fetch"]);
    assert_eq!((again.code, again.stderr.as_str()), (Some(0), ""));

    let tree = cuno_in(&p, "app", &["tree"]);
    assert_eq!(tree.code, Some(0), "{}", tree.stderr);
    let short = &commit[..12];
    assert_eq!(
        tree.stdout,
        format!(
            "app v0.1.0\n├── a v1.0.0 (git {a}#{short})\n└── c v0.3.0 (path ../c)\n    └── a v1.0.0 (git {a}#{short}) (*)\n"
        )
    );
    assert_eq!(tree.stderr, "");
}

/// Each usage error the spec names exits with 2, and a name alone exits
/// with 3 as not available yet.
///
/// Mutations:
/// - accept two sources
/// - accept a reference without `--git`
/// - accept a name with a source
/// - accept `--offline` for `cuno update`
/// - give a name alone another exit code
///
/// Each of these makes this test fail.
#[test]
fn the_commands_refuse_what_the_spec_refuses() {
    let p = Project::new()
        .file(
            "app/Cuno.toml",
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\n",
        )
        .file("app/src/main.cpp", "int main() {}\n");
    for args in [
        &["add"][..],
        &["add", "--git", "x", "--url", "y.zip"],
        &["add", "--tag", "v1", "--path", "."],
        &["add", "--git", "x", "--tag", "a", "--rev", "b"],
        &["add", "fmt", "--git", "x"],
        &["update", "--offline"],
        &["update", "--locked"],
        &["add", "--git", "x", "--locked"],
        &["remove"],
    ] {
        let run = cuno_in(&p, "app", args);
        assert_eq!(run.code, Some(2), "{args:?}: {}", run.stderr);
    }
    let alone = cuno_in(&p, "app", &["add", "fmt"]);
    assert_eq!(alone.code, Some(3), "{}", alone.stderr);
    assert!(
        alone
            .stderr
            .contains("the recipe index has no recipe for `fmt`"),
        "{}",
        alone.stderr
    );
    assert_eq!(
        read(&p, "app/Cuno.toml"),
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n"
    );
}

/// What `cuno add` writes for each source and option: an archive by its
/// URL, recorded by its SHA-256 and found offline once cached; `--rev` and
/// `--branch` under their keys; `--version`, kept on a later add without
/// one and replaced by one with it. A failed resolution, or a read-only
/// `Cuno.toml`, leaves both files as they were, and the read-only one is
/// refused with a help and stays read-only on every host; a source is
/// fetched once; no temporary file is left.
///
/// Mutations:
/// - write `--url` under another key, or record another hash
/// - ignore `--offline`
/// - map `--rev` or `--branch` to another key
/// - drop `--version`, or keep it where it should be dropped
/// - write either file before resolving
/// - write `Cuno.lock` when `Cuno.toml` cannot be written
/// - drop the read-only check (on Linux the file is replaced)
/// - fetch twice
/// - leave the temporary file
///
/// Each of these makes this test fail.
#[test]
fn add_writes_what_it_is_given() {
    let p = Project::new();
    let url = library(&p, "lib", 1, "kind = \"header-only\"\n", true);
    let repo = p.path().join("lib");
    git(&repo, &["branch", "dev"]);
    let commit = git(&repo, &["rev-parse", "HEAD"]);
    archive::zip(&repo, "../lib.zip", &["Cuno.toml", "include"]);
    let zip = support::file_url(&p.path().join("lib.zip"));
    let p = p
        .file(
            "app/Cuno.toml",
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\n",
        )
        .file("app/src/main.cpp", "int main() {}\n");
    let toml = || read(&p, "app/Cuno.toml");

    let added = cuno_in(&p, "app", &["add", "--url", &zip]);
    assert_eq!(added.code, Some(0), "{}", added.stderr);
    assert_eq!(
        added.stderr.matches("Fetching").count(),
        1,
        "{}",
        added.stderr
    );
    assert!(
        added
            .stderr
            .contains(&format!("Adding lib v1.0.0 (url {zip})")),
        "{}",
        added.stderr
    );
    assert!(
        toml().contains(&format!("lib = {{ url = \"{zip}\" }}")),
        "{}",
        toml()
    );
    let offline = cuno_in(&p, "app", &["add", "--url", &zip, "--offline"]);
    assert_eq!(offline.code, Some(0), "{}", offline.stderr);
    assert!(
        offline.stderr.contains("Replacing lib in Cuno.toml"),
        "{}",
        offline.stderr
    );

    let rev = cuno_in(
        &p,
        "app",
        &["add", "--git", &url, "--rev", &commit, "--version", "1"],
    );
    assert_eq!(rev.code, Some(0), "{}", rev.stderr);
    assert!(
        toml().contains(&format!(
            "lib = {{ git = \"{url}\", rev = \"{commit}\", version = \"1\" }}"
        )),
        "{}",
        toml()
    );
    let branch = cuno_in(&p, "app", &["add", "--git", &url, "--branch", "dev"]);
    assert_eq!(branch.code, Some(0), "{}", branch.stderr);
    assert!(
        toml().contains(&format!(
            "lib = {{ git = \"{url}\", version = \"1\", branch = \"dev\" }}"
        )),
        "{}",
        toml()
    );

    let (before, lock) = (toml(), read(&p, "app/Cuno.lock"));
    let unmet = cuno_in(&p, "app", &["add", "--git", &url, "--version", ">=2"]);
    assert_eq!(unmet.code, Some(3), "{}", unmet.stderr);
    assert!(!unmet.stderr.contains("-->"), "{}", unmet.stderr);
    assert_eq!(
        (toml(), read(&p, "app/Cuno.lock")),
        (before.clone(), lock.clone())
    );

    let file = p.path().join("app/Cuno.toml");
    let original = std::fs::metadata(&file).unwrap().permissions();
    let mut read_only = original.clone();
    read_only.set_readonly(true);
    std::fs::set_permissions(&file, read_only).unwrap();
    library(
        &p,
        "other",
        2,
        "kind = \"header-only\"
",
        false,
    );
    let unwritable = cuno_in(&p, "app", &["add", "--path", "../other"]);
    let still_read_only = std::fs::metadata(&file).unwrap().permissions().readonly();
    std::fs::set_permissions(&file, original).unwrap();
    assert_eq!(unwritable.code, Some(3), "{}", unwritable.stderr);
    assert!(
        unwritable.stderr.contains("it is read-only")
            && unwritable
                .stderr
                .contains("help: make it writable to let cuno change it"),
        "{}",
        unwritable.stderr
    );
    assert!(still_read_only);
    assert_eq!((toml(), read(&p, "app/Cuno.lock")), (before, lock));

    let leftovers: Vec<String> = std::fs::read_dir(p.path().join("app"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".tmp"))
        .collect();
    assert!(leftovers.is_empty(), "{leftovers:?}");

    let missing = cuno_in(&p, "app", &["add", "--path", "src"]);
    assert_eq!(missing.code, Some(3), "{}", missing.stderr);
    assert!(
        missing.stderr.contains("has no Cuno.toml"),
        "{}",
        missing.stderr
    );
    let nothing = cuno_in(&p, "app", &["add", "--offline"]);
    assert_eq!(nothing.code, Some(2), "{}", nothing.stderr);
    assert!(
        nothing
            .stderr
            .contains("give one of --git, --url and --path"),
        "{}",
        nothing.stderr
    );
}

/// `cuno update <name>` updates every package `Cuno.lock` says it reaches,
/// one it shares with another dependency too, whatever the order of names;
/// an archive's record is shown by 16 digits, a path's by its version, and
/// a record that did not move is `Locking`, never `x -> x`. `cuno remove`
/// takes several names, each once. `cuno tree` shows a package inside a
/// source with its place there, and `├──` continues with `│`; `cuno fetch`
/// keeps resolution's warnings to itself, which `cuno tree` shows.
///
/// Mutations:
/// - decide what to update while walking
/// - show another number of digits, or no `v`
/// - print `Updating` for a record that did not move
/// - remove only the first name, or print a name twice
/// - drop the place inside a source
/// - draw the wrong continuation
/// - show warnings from `cuno fetch`, or hide them from `cuno tree`
///
/// Each of these makes this test fail.
#[test]
fn update_tree_and_remove_follow_the_graph() {
    let p = Project::new();
    let fmt = library(&p, "fmt", 1, "kind = \"header-only\"\n", true);
    let first = git(&p.path().join("fmt"), &["rev-parse", "v1"]);
    let dependent = |name: &str| {
        format!(
            "[package]\nname = \"{name}\"\nversion = \"1.0.0\"\n\n[lib]\nkind = \"header-only\"\n\n[build]\nruntime = \"static\"\n\n[dependencies]\nfmt = {{ git = \"{fmt}\", tag = \"v1\" }}\n"
        )
    };
    let p = p
        .file("a/Cuno.toml", &dependent("a"))
        .file("b/Cuno.toml", &dependent("b"))
        .file(
            "app/Cuno.toml",
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\na = { path = \"../a\" }\nb = { path = \"../b\" }\n",
        )
        .file("app/src/main.cpp", "int main() {}\n");
    let fetched = cuno_in(&p, "app", &["fetch"]);
    assert_eq!(fetched.code, Some(0), "{}", fetched.stderr);
    assert!(!fetched.stderr.contains("warning"), "{}", fetched.stderr);
    let second = move_tag(&p, "fmt", 2);

    // `fmt` is reached first through `a`; updating `b` still updates it.
    let updated = cuno_in(&p, "app", &["update", "b"]);
    assert!(
        updated.stderr.contains(&format!(
            "Updating fmt {} -> {}",
            &first[..12],
            &second[..12]
        )),
        "{}",
        updated.stderr
    );

    // A path dependency's version moves.
    std::fs::write(
        p.path().join("a/Cuno.toml"),
        dependent("a").replace("1.0.0", "1.1.0"),
    )
    .unwrap();
    let moved = cuno_in(&p, "app", &["update"]);
    assert!(
        moved.stderr.contains("Updating a v1.0.0 -> v1.1.0"),
        "{}",
        moved.stderr
    );
    assert!(!moved.stderr.contains("Updating fmt"), "{}", moved.stderr);

    let tree = cuno_in(&p, "app", &["tree"]);
    let short = &second[..12];
    assert_eq!(
        tree.stdout,
        format!(
            "app v0.1.0\n├── a v1.1.0 (path ../a)\n│   └── fmt v1.0.0 (git {fmt}#{short})\n└── b v1.0.0 (path ../b)\n    └── fmt v1.0.0 (git {fmt}#{short}) (*)\n"
        )
    );
    assert!(
        tree.stderr.contains("warning: a sets `runtime"),
        "{}",
        tree.stderr
    );

    // `b` drops its dependency and keeps its version: its record changes,
    // what `Updating` would show does not.
    std::fs::write(
        p.path().join("b/Cuno.toml"),
        "[package]
name = \"b\"
version = \"1.0.0\"

[lib]
kind = \"header-only\"
",
    )
    .unwrap();
    let relocked = cuno_in(&p, "app", &["update"]);
    assert!(
        relocked.stderr.contains("Locking b v1.0.0"),
        "{}",
        relocked.stderr
    );
    assert!(
        !relocked.stderr.contains("Updating b"),
        "{}",
        relocked.stderr
    );

    let removed = cuno_in(&p, "app", &["remove", "a", "b", "a"]);
    assert_eq!(removed.code, Some(0), "{}", removed.stderr);
    assert_eq!(
        removed.stderr.matches("Removing a from Cuno.toml").count(),
        1
    );
    assert!(
        removed.stderr.contains("Removing b from Cuno.toml"),
        "{}",
        removed.stderr
    );
    assert!(!read(&p, "app/Cuno.toml").contains("path"));
}

/// A package inside a fetched archive is shown with its place there, and
/// an archive's record by the first 16 digits of its SHA-256.
///
/// Mutation: drop the place inside the source, or show another number of
/// digits; this test fails.
#[test]
fn an_archive_is_shown_by_its_record_and_place() {
    let p = Project::new();
    library(&p, "inner", 1, "kind = \"header-only\"\n", false);
    std::fs::write(
        p.path().join("inner/Cuno.toml"),
        "[package]\nname = \"outer\"\nversion = \"1.0.0\"\n\n[lib]\nkind = \"header-only\"\n\n[dependencies]\ninner = { path = \"libs/inner\" }\n",
    )
    .unwrap();
    let inner = p.path().join("inner/libs/inner");
    std::fs::create_dir_all(inner.join("include/inner")).unwrap();
    std::fs::write(
        inner.join("Cuno.toml"),
        "[package]\nname = \"inner\"\nversion = \"0.2.0\"\n\n[lib]\nkind = \"header-only\"\n",
    )
    .unwrap();
    std::fs::write(inner.join("include/inner/inner.h"), "#pragma once\n").unwrap();
    archive::zip(
        &p.path().join("inner"),
        "../outer.zip",
        &["Cuno.toml", "include", "libs"],
    );
    let zip = support::file_url(&p.path().join("outer.zip"));
    let p = p
        .file(
            "app/Cuno.toml",
            &format!("[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\nouter = {{ url = \"{zip}\" }}\n"),
        )
        .file("app/src/main.cpp", "int main() {}\n");
    let tree = cuno_in(&p, "app", &["-q", "tree"]);
    assert_eq!(
        tree.stdout,
        format!(
            "app v0.1.0\n└── outer v1.0.0 (url {zip})\n    └── inner v0.2.0 (url {zip}:libs/inner)\n"
        ),
        "{}",
        tree.stderr
    );
    let sha = read(&p, "app/Cuno.lock")
        .lines()
        .find_map(|l| {
            l.strip_prefix("sha256 = \"")
                .map(|s| s.trim_end_matches('"').to_owned())
        })
        .unwrap();
    // The archive changes; `cuno update` shows both records by 16 digits.
    std::fs::write(
        inner.join("include/inner/inner.h"),
        "#pragma once\n// two\n",
    )
    .unwrap();
    archive::zip(
        &p.path().join("inner"),
        "../outer.zip",
        &["Cuno.toml", "include", "libs"],
    );
    let updated = cuno_in(&p, "app", &["update"]);
    let line = updated
        .stderr
        .lines()
        .find(|l| l.contains("Updating outer"))
        .unwrap_or_else(|| panic!("{}", updated.stderr));
    assert!(line.contains(&format!("{} -> ", &sha[..16])), "{line}");
    assert_eq!(line.split(" -> ").nth(1).unwrap().len(), 16, "{line}");
}

/// `cuno add` gives its values the checks `Cuno.toml`'s `[dependencies]`
/// gets, before anything is fetched, and names the option
/// (`docs/en/specs/commands.md`, "`cuno add`"): nothing is fetched into the
/// cache and nothing is written.
///
/// Mutation: fetch before checking, skip any one of the checks, or name
/// another option than the one given; this test fails, naming the
/// arguments.
#[test]
fn add_refuses_a_value_before_fetching() {
    let p = Project::new();
    let url = library(&p, "lib", 1, "kind = \"header-only\"\n", true);
    let p = p
        .file(
            "app/Cuno.toml",
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\n",
        )
        .file("app/src/main.cpp", "int main() {}\n");
    let before = read(&p, "app/Cuno.toml");
    let cases: &[(&[&str], &str)] = &[
        (
            &["--git", &url, "--tag", "a..b"],
            "error: --tag is \"a..b\", which git cannot take as a reference name",
        ),
        (&["--git", &url, "--tag", ""], "error: --tag is empty"),
        (
            &["--git", &url, "--rev", "a..b"],
            "error: --rev is \"a..b\", which git cannot take as a reference name",
        ),
        (
            &["--git", &url, "--branch", "a b"],
            "error: --branch is \"a b\", which git cannot take as a reference name",
        ),
        (&["--git", " "], "error: --git is empty"),
        (&["--url", ""], "error: --url is empty"),
        (
            &["--git=-x"],
            "error: --git is \"-x\", which git cannot take as a repository",
        ),
        (
            &["--url", "http://127.0.0.1:9/x.zip"],
            "error: --url is \"http://127.0.0.1:9/x.zip\", which is not an https:// or file:// URL",
        ),
        (
            &["--git", &url, "--version", "not a req"],
            "error: --version \"not a req\" is not a version requirement: ",
        ),
        // Paths only Windows reads from the current drive.
        #[cfg(windows)]
        (
            &["--path", "/x"],
            "error: the path is `/x`, which depends on the current drive",
        ),
        #[cfg(windows)]
        (
            &["--path", "C:x"],
            "error: the path is `C:x`, which depends on the current drive",
        ),
        (
            &["--git", &url, "--version", ""],
            "error: --version \"\" is not a version requirement: ",
        ),
    ];
    for &(given, said) in cases {
        let mut args = vec!["add"];
        args.extend_from_slice(given);
        let run = cuno_in(&p, "app", &args);
        assert_eq!(run.code, Some(3), "{given:?}: {}", run.stderr);
        assert!(run.stderr.starts_with(said), "{given:?}: {}", run.stderr);
        assert!(
            !run.stderr.contains("Fetching"),
            "{given:?}: {}",
            run.stderr
        );
        assert!(!p.home().join("sources").exists(), "{given:?}");
        assert_eq!(read(&p, "app/Cuno.toml"), before, "{given:?}");
    }
}
