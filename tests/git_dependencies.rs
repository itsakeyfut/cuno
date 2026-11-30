//! Git dependencies and `Cuno.lock` through the `cuno` command, on local
//! repositories reached as `file://`, so that no test needs the network. See
//! docs/en/specs/dependencies.md, "Fetching and the cache", "`Cuno.lock`" and
//! "When sources are fetched and what is used".

mod support;

use std::path::{Path, PathBuf};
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

/// A repository at `p/<dir>` holding the library `fmt`, whose `value()`
/// returns `value`, committed and tagged `v1`; with `sub`, a package `sub` in
/// its directory `sub/` that `fmt` depends on by path. Returns its `file://`
/// URL.
fn repository(p: &Project, dir: &str, value: i32, sub: bool) -> String {
    let root = p.path().join(dir);
    let write = |path: &str, text: &str| {
        let file = root.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    };
    let dependency = if sub {
        "\n[dependencies]\nsub = { path = \"sub\" }\n"
    } else {
        ""
    };
    write(
        "Cuno.toml",
        &format!("[package]\nname = \"fmt\"\nversion = \"1.0.0\"\n\n[lib]\n{dependency}"),
    );
    write(
        "include/fmt/fmt.h",
        "#pragma once\n\nnamespace fmt {\n\nint value();\n\n} // namespace fmt\n",
    );
    write(
        "src/fmt.cpp",
        &format!("#include <fmt/fmt.h>\n\nint fmt::value() {{ return {value}; }}\n"),
    );
    if sub {
        write(
            "sub/Cuno.toml",
            "[package]\nname = \"sub\"\nversion = \"0.3.0\"\n\n[lib]\nkind = \"header-only\"\n",
        );
        write("sub/include/sub/sub.h", "#pragma once\n");
    }
    git(&root, &["init", "--quiet"]);
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "--quiet", "-m", "one"]);
    git(&root, &["tag", "v1"]);
    format!("file:///{}", root.display().to_string().replace('\\', "/"))
}

/// Commits `value` as `fmt::value()`'s result in the repository at
/// `p/<dir>` and moves the tag `v1` to it.
fn move_tag(p: &Project, dir: &str, value: i32) {
    let root = p.path().join(dir);
    std::fs::write(
        root.join("src/fmt.cpp"),
        format!("#include <fmt/fmt.h>\n\nint fmt::value() {{ return {value}; }}\n"),
    )
    .unwrap();
    git(&root, &["commit", "--quiet", "-am", "moved"]);
    git(&root, &["tag", "--force", "v1"]);
}

/// The package `app` in `p/app`, printing `fmt::value()`, with
/// `dependencies` as its `[dependencies]`.
fn app(p: Project, dependencies: &str) -> Project {
    p.file(
        "app/Cuno.toml",
        &format!("[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\n{dependencies}"),
    )
    .file(
        "app/src/main.cpp",
        "#include <cstdio>\n\n#include <fmt/fmt.h>\n\nint main() { std::printf(\"%d\\n\", fmt::value()); }\n",
    )
}

/// cuno with `args` in `p/app`.
fn cuno(p: &Project, args: &[&str]) -> Run {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_cuno"));
    cmd.args(args).current_dir(p.path().join("app"));
    p.run_command(cmd)
}

/// `p/app/Cuno.lock`, if any.
fn lock(p: &Project) -> Option<String> {
    std::fs::read_to_string(p.path().join("app/Cuno.lock")).ok()
}

/// Whether MSVC is here, which every test builds with.
fn msvc() -> bool {
    require(Compiler::Msvc, Language::C, "x.c", "x.exe").is_some()
}

/// A Git dependency named by its tag builds and is locked at the commit the
/// tag names, with a status line for each package locked. Once locked, a
/// moved tag is not followed, online or offline, and `--locked` passes;
/// without the lock, `--locked` fails before anything is fetched and writes
/// nothing, and a plain build locks the tag's new commit.
///
/// Offline and unrecorded, a tag is resolved as the cache last saw it.
///
/// Mutation: follow the tag when the lock records it, fetch under
/// `--offline`, write the lock under `--locked`, check `--locked` only after
/// fetching, or print no `Locking` line; this test fails.
#[test]
fn a_git_dependency_is_locked_and_the_lock_is_kept() {
    if !msvc() {
        return;
    }
    let p = Project::new();
    let url = repository(&p, "fmt", 1, false);
    let first_commit = git(&p.path().join("fmt"), &["rev-parse", "v1"]);
    let p = app(p, &format!("fmt = {{ git = \"{url}\", tag = \"v1\" }}\n"));

    let run = cuno(&p, &["run", "--compiler", "msvc"]);
    assert_eq!(
        (run.code, run.stdout.trim()),
        (Some(0), "1"),
        "{}",
        run.stderr
    );
    for line in [
        &format!("Fetching fmt ({url})"),
        "Locking app v0.1.0",
        "Locking fmt v1.0.0",
    ] {
        assert!(run.stderr.contains(line), "{line}: {}", run.stderr);
    }
    let locked = lock(&p).expect("Cuno.lock is written");
    assert_eq!(
        locked,
        format!(
            "# This file is generated by cuno. Do not edit it by hand.\nversion = 1\n\n[[package]]\nname = \"app\"\nversion = \"0.1.0\"\ndependencies = [\"fmt\"]\n\n[[package]]\nname = \"fmt\"\nversion = \"1.0.0\"\ngit = \"{url}\"\ntag = \"v1\"\ncommit = \"{first_commit}\"\n"
        )
    );

    move_tag(&p, "fmt", 2);
    for args in [
        &["-q", "run", "--compiler", "msvc"][..],
        &["-q", "run", "--offline", "--locked", "--compiler", "msvc"],
    ] {
        let run = cuno(&p, args);
        assert_eq!(
            (run.code, run.stdout.trim()),
            (Some(0), "1"),
            "{args:?}: {}",
            run.stderr
        );
    }
    assert_eq!(lock(&p).as_deref(), Some(locked.as_str()));

    // A change needing no fetch, the root's version, still fails --locked,
    // and leaves the lock as it was.
    let manifest = std::fs::read_to_string(p.path().join("app/Cuno.toml")).unwrap();
    std::fs::write(
        p.path().join("app/Cuno.toml"),
        manifest.replace("0.1.0", "0.2.0"),
    )
    .unwrap();
    let refused = cuno(&p, &["build", "--locked", "--compiler", "msvc"]);
    assert_eq!(refused.code, Some(3), "{}", refused.stderr);
    assert_eq!(lock(&p).as_deref(), Some(locked.as_str()));
    std::fs::write(p.path().join("app/Cuno.toml"), manifest).unwrap();

    // Offline and unrecorded, the tag is what the cache last saw: the
    // commit before it moved.
    std::fs::remove_file(p.path().join("app/Cuno.lock")).unwrap();
    let run = cuno(&p, &["-q", "run", "--offline", "--compiler", "msvc"]);
    assert_eq!(
        (run.code, run.stdout.trim()),
        (Some(0), "1"),
        "{}",
        run.stderr
    );

    std::fs::remove_file(p.path().join("app/Cuno.lock")).unwrap();
    std::fs::remove_dir_all(p.home().join("sources")).unwrap();
    let refused = cuno(&p, &["build", "--locked", "--compiler", "msvc"]);
    assert_eq!(refused.code, Some(3), "{}", refused.stderr);
    assert!(
        refused
            .stderr
            .contains("Cuno.lock needs to be updated (`fmt` is not recorded as written), but --locked was given"),
        "{}",
        refused.stderr
    );
    assert!(lock(&p).is_none());
    assert!(!p.home().join("sources").exists(), "--locked fetched");

    let run = cuno(&p, &["-q", "run", "--compiler", "msvc"]);
    assert_eq!(
        (run.code, run.stdout.trim()),
        (Some(0), "2"),
        "{}",
        run.stderr
    );
    let second_commit = git(&p.path().join("fmt"), &["rev-parse", "v1"]);
    assert!(lock(&p).unwrap().contains(&second_commit));
}

/// Offline, a dependency not in the cache is an error, and nothing is
/// fetched; a recorded commit gone from the repository is an error naming
/// it, and the lock is kept.
///
/// Mutation: use the network or make the cache under `--offline`, or fetch
/// the tag again when the recorded commit is missing; this test fails.
#[test]
fn what_cannot_be_had_is_an_error() {
    if !msvc() {
        return;
    }
    let p = Project::new();
    let url = repository(&p, "fmt", 1, false);
    let first_commit = git(&p.path().join("fmt"), &["rev-parse", "v1"]);
    let p = app(p, &format!("fmt = {{ git = \"{url}\", tag = \"v1\" }}\n"));

    let offline = cuno(&p, &["build", "--offline", "--compiler", "msvc"]);
    assert_eq!(offline.code, Some(3), "{}", offline.stderr);
    assert!(
        offline.stderr.contains(&format!(
            "`fmt` ({url}) is not in the cache, and the network may not be used"
        )),
        "{}",
        offline.stderr
    );
    assert!(lock(&p).is_none());
    assert!(
        !p.home().join("sources").exists(),
        "--offline made the cache"
    );

    let built = cuno(&p, &["-q", "build", "--compiler", "msvc"]);
    assert_eq!(built.code, Some(0), "{}", built.stderr);
    let locked = lock(&p).unwrap();
    // The commit locked disappears from the repository, rewritten away,
    // and from the cache.
    let repo = p.path().join("fmt");
    std::fs::write(
        repo.join("src/fmt.cpp"),
        "#include <fmt/fmt.h>\n\nint fmt::value() { return 2; }\n",
    )
    .unwrap();
    git(&repo, &["commit", "--quiet", "--amend", "-am", "rewritten"]);
    git(&repo, &["tag", "--force", "v1"]);
    git(&repo, &["reflog", "expire", "--expire=now", "--all"]);
    git(&repo, &["gc", "--quiet", "--prune=now"]);
    std::fs::remove_dir_all(p.home().join("sources")).unwrap();
    let gone = cuno(&p, &["build", "--compiler", "msvc"]);
    assert_eq!(gone.code, Some(3), "{}", gone.stderr);
    assert!(
        gone.stderr.contains(&format!(
            "commit {first_commit} of {url} is not in the repository any more"
        )),
        "{}",
        gone.stderr
    );
    assert!(
        gone.stderr
            .contains("help: run cuno update fmt if the change is expected")
    );
    assert_eq!(lock(&p).as_deref(), Some(locked.as_str()));
}

/// A path dependency inside a fetched package is locked by the source it
/// came in and its place there; one outside it is refused; a dependency
/// removed from `Cuno.toml` is removed from the lock, with a status line.
///
/// Mutation: record the path from the root, accept a path outside the
/// fetched source, or keep a removed package; this test fails.
#[test]
fn a_fetched_package_s_own_paths_stay_inside_it() {
    if !msvc() {
        return;
    }
    let p = Project::new();
    let url = repository(&p, "fmt", 1, true);
    let commit = git(&p.path().join("fmt"), &["rev-parse", "v1"]);
    let p = app(p, &format!("fmt = {{ git = \"{url}\", tag = \"v1\" }}\n"));
    let run = cuno(&p, &["-q", "run", "--compiler", "msvc"]);
    assert_eq!(
        (run.code, run.stdout.trim()),
        (Some(0), "1"),
        "{}",
        run.stderr
    );
    let locked = lock(&p).unwrap();
    assert!(
        locked.ends_with(&format!(
            "[[package]]\nname = \"sub\"\nversion = \"0.3.0\"\ngit = \"{url}\"\ntag = \"v1\"\ncommit = \"{commit}\"\npath = \"sub\"\n"
        )),
        "{locked}"
    );

    std::fs::write(
        p.path().join("app/Cuno.toml"),
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    std::fs::write(p.path().join("app/src/main.cpp"), "int main() {}\n").unwrap();
    let removed = cuno(&p, &["build", "--compiler", "msvc"]);
    assert_eq!(removed.code, Some(0), "{}", removed.stderr);
    for line in ["Removing fmt v1.0.0", "Removing sub v0.3.0"] {
        assert!(removed.stderr.contains(line), "{line}: {}", removed.stderr);
    }
    assert_eq!(
        lock(&p).unwrap(),
        "# This file is generated by cuno. Do not edit it by hand.\nversion = 1\n\n[[package]]\nname = \"app\"\nversion = \"0.1.0\"\n"
    );

    // A repository whose package reaches outside itself.
    let p = Project::new().file(
        "outside/Cuno.toml",
        "[package]\nname = \"outside\"\nversion = \"1.0.0\"\n\n[lib]\nkind = \"header-only\"\n",
    );
    let url = repository(&p, "fmt", 1, false);
    let repo = p.path().join("fmt");
    std::fs::write(
        repo.join("Cuno.toml"),
        "[package]\nname = \"fmt\"\nversion = \"1.0.0\"\n\n[lib]\n\n[dependencies]\noutside = { path = \"../../../../../outside\" }\n",
    )
    .unwrap();
    git(&repo, &["commit", "--quiet", "-am", "outside"]);
    git(&repo, &["tag", "--force", "v1"]);
    let p = app(p, &format!("fmt = {{ git = \"{url}\", tag = \"v1\" }}\n"));
    let refused = cuno(&p, &["build", "--compiler", "msvc"]);
    assert_eq!(refused.code, Some(3), "{}", refused.stderr);
    assert!(
        refused.stderr.contains("`dependencies.outside` in ")
            && refused
                .stderr
                .contains(&format!("outside what was fetched from {url}")),
        "{}",
        refused.stderr
    );
}

/// Without `git` on `PATH`, a Git dependency is an error saying so.
///
/// Mutation: report a missing git as a failed fetch; this test fails.
#[test]
fn a_missing_git_is_named() {
    if !msvc() {
        return;
    }
    let p = Project::new();
    let url = repository(&p, "fmt", 1, false);
    let p = app(p, &format!("fmt = {{ git = \"{url}\" }}\n"));
    let system =
        PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into()))
            .join("System32");
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_cuno"));
    cmd.args(["build", "--compiler", "msvc"])
        .current_dir(p.path().join("app"));
    let run = p.run_command_with(cmd, &[("PATH", &system.display().to_string())]);
    assert_eq!(run.code, Some(3), "{}", run.stderr);
    assert!(
        run.stderr.contains(&format!(
            "git is needed to fetch `fmt` from {url}, but it was not found"
        )),
        "{}",
        run.stderr
    );
}
