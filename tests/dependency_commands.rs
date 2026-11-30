//! `cuno add`, `remove`, `update`, `tree` and `fetch` on local repositories
//! reached as `file://`, so that no test needs the network. See
//! docs/en/specs/commands.md, "`cuno add`" to "`cuno fetch`".

mod support;

use std::path::Path;
use std::process::Command;

use support::compilers::{Compiler, Language, require};
use support::{Project, Run};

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
    format!("file:///{}", root.display().to_string().replace('\\', "/"))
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

/// Whether MSVC is here, which the tests that build use.
fn msvc() -> bool {
    require(Compiler::Msvc, Language::C, "x.c", "x.exe").is_some()
}

/// The package `app`, with a comment and CRLF line endings, as a user's
/// own `Cuno.toml` may have.
const APP: &str = "# the app\r\n[package]\r\nname = \"app\" # its name\r\nversion = \"0.1.0\"\r\n";

/// M6's criterion: `cuno add --git` adds a library from Git without the
/// user giving a hash, and the build uses it. The rest of `Cuno.toml`,
/// its comments and line endings, stays; the line says what was added.
/// Adding it again replaces its entry; a source that cannot be fetched
/// writes nothing.
///
/// Mutation: lose a comment or the line endings, write `Cuno.toml` or
/// `Cuno.lock` after a failed fetch, add a second entry for a name already
/// there, or print another line; this test fails.
#[test]
fn a_git_library_is_added_and_built() {
    if !msvc() {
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
    let run = cuno_in(&p, "app", &["-q", "run", "--compiler", "msvc"]);
    assert_eq!(
        (run.code, run.stdout.trim()),
        (Some(0), "3"),
        "{}",
        run.stderr
    );

    let again = cuno_in(&p, "app", &["add", "--git", &url]);
    assert_eq!(again.code, Some(0), "{}", again.stderr);
    assert!(
        again.stderr.contains("Updating mylib in Cuno.toml"),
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
/// Mutation: write the path as given, drop the comment above a removed
/// entry, remove the names found before a missing one, or leave the lock;
/// this test fails.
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
/// Mutation: order children otherwise, repeat what lies below a package
/// seen before, print the tree on standard error, or print more from
/// `cuno fetch`; this test fails.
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
/// Mutation: accept two sources, a reference without `--git`, a name with
/// a source, or `--offline` for `cuno update`; or give a name alone
/// another exit code; this test fails.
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
            .contains("adding `fmt` by its name alone is not available yet"),
        "{}",
        alone.stderr
    );
    assert_eq!(
        read(&p, "app/Cuno.toml"),
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n"
    );
}
