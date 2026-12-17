//! Git dependencies and `Cuno.lock` through the `cuno` command, on local
//! repositories reached as `file://`, so that no test needs the network. See
//! docs/en/specs/dependencies.md, "Fetching and the cache", "`Cuno.lock`" and
//! "When sources are fetched and what is used".

mod support;

use std::path::Path;
use std::process::Command;

use support::compilers::{Compiler, Language, require};
use support::{Project, Run};

/// The compiler every test that builds uses: MSVC on Windows, GCC
/// on Linux and Apple Clang on macOS.
#[cfg(windows)]
const COMPILER: (&str, Compiler) = ("msvc", Compiler::Msvc);
#[cfg(target_os = "linux")]
const COMPILER: (&str, Compiler) = ("gcc", Compiler::Gcc);
#[cfg(target_os = "macos")]
const COMPILER: (&str, Compiler) = ("apple-clang", Compiler::AppleClang);
const CC: &str = COMPILER.0;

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
    support::file_url(&root)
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

/// Whether [`COMPILER`] is here, which every test that builds uses.
fn compiler_here() -> bool {
    require(COMPILER.1, Language::C, "x.c", "x.exe").is_some()
}

/// A Git dependency named by its tag builds and is locked at the commit the
/// tag names, with a status line for each package locked. Once locked, a
/// moved tag is not followed, online or offline, and `--locked` passes;
/// without the lock, `--locked` fails before anything is fetched and writes
/// nothing, and a plain build locks the tag's new commit.
///
/// Offline and unrecorded, a tag is resolved as the cache last saw it.
///
/// Mutations:
/// - follow the tag when the lock records it
/// - fetch under `--offline`
/// - write the lock under `--locked`
/// - check `--locked` only after fetching
/// - print no `Locking` line
///
/// Each of these makes this test fail.
#[test]
fn a_git_dependency_is_locked_and_the_lock_is_kept() {
    if !compiler_here() {
        return;
    }
    let p = Project::new();
    let url = repository(&p, "fmt", 1, false);
    let first_commit = git(&p.path().join("fmt"), &["rev-parse", "v1"]);
    let p = app(p, &format!("fmt = {{ git = \"{url}\", tag = \"v1\" }}\n"));

    let run = cuno(&p, &["run", "--compiler", CC]);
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
        &["-q", "run", "--compiler", CC][..],
        &["-q", "run", "--offline", "--locked", "--compiler", CC],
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
    let refused = cuno(&p, &["build", "--locked", "--compiler", CC]);
    assert_eq!(refused.code, Some(3), "{}", refused.stderr);
    assert_eq!(lock(&p).as_deref(), Some(locked.as_str()));
    std::fs::write(p.path().join("app/Cuno.toml"), manifest).unwrap();

    // Offline and unrecorded, the tag is what the cache last saw: the
    // commit before it moved.
    std::fs::remove_file(p.path().join("app/Cuno.lock")).unwrap();
    let run = cuno(&p, &["-q", "run", "--offline", "--compiler", CC]);
    assert_eq!(
        (run.code, run.stdout.trim()),
        (Some(0), "1"),
        "{}",
        run.stderr
    );

    std::fs::remove_file(p.path().join("app/Cuno.lock")).unwrap();
    std::fs::remove_dir_all(p.home().join("sources")).unwrap();
    let refused = cuno(&p, &["build", "--locked", "--compiler", CC]);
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

    let run = cuno(&p, &["-q", "run", "--compiler", CC]);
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
    if !compiler_here() {
        return;
    }
    let p = Project::new();
    let url = repository(&p, "fmt", 1, false);
    let first_commit = git(&p.path().join("fmt"), &["rev-parse", "v1"]);
    let p = app(p, &format!("fmt = {{ git = \"{url}\", tag = \"v1\" }}\n"));

    let offline = cuno(&p, &["build", "--offline", "--compiler", CC]);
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

    let built = cuno(&p, &["-q", "build", "--compiler", CC]);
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
    let gone = cuno(&p, &["build", "--compiler", CC]);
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
    if !compiler_here() {
        return;
    }
    let p = Project::new();
    let url = repository(&p, "fmt", 1, true);
    let commit = git(&p.path().join("fmt"), &["rev-parse", "v1"]);
    let p = app(p, &format!("fmt = {{ git = \"{url}\", tag = \"v1\" }}\n"));
    let run = cuno(&p, &["-q", "run", "--compiler", CC]);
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
    let removed = cuno(&p, &["build", "--compiler", CC]);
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
    let refused = cuno(&p, &["build", "--compiler", CC]);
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
    if !compiler_here() {
        return;
    }
    let p = Project::new();
    let url = repository(&p, "fmt", 1, false);
    let p = app(p, &format!("fmt = {{ git = \"{url}\" }}\n"));
    // Windows' own directory, which has no git; elsewhere git sits with
    // everything else, so `PATH` names an empty directory.
    #[cfg(windows)]
    let system = std::path::PathBuf::from(
        std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into()),
    )
    .join("System32");
    #[cfg(not(windows))]
    let system = {
        let empty = p.path().join("empty");
        std::fs::create_dir(&empty).unwrap();
        empty
    };
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_cuno"));
    cmd.args(["build", "--compiler", CC])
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

/// A file named `git` that cannot run, earlier on `PATH`, does not hide the
/// git after it: the fetch uses the one a shell would run
/// (`docs/en/specs/toolchain.md`, "Detection").
///
/// Mutation: in `Git::find`, keep the first file named `git` whether or not
/// it can run; this test fails with `Permission denied`.
#[cfg(unix)]
#[test]
fn a_git_that_cannot_run_earlier_on_path_is_passed_over() {
    let p = Project::new();
    let url = repository(&p, "fmt", 1, false);
    let p = app(p, &format!("fmt = {{ git = \"{url}\" }}\n"));
    let shadow = p.path().join("shadow");
    std::fs::create_dir(&shadow).unwrap();
    std::fs::write(shadow.join("git"), "").unwrap();
    let path = std::env::join_paths(
        std::iter::once(shadow).chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
    )
    .unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_cuno"));
    cmd.args(["fetch"]).current_dir(p.path().join("app"));
    let run = p.run_command_with(cmd, &[("PATH", path.to_str().unwrap())]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(
        lock(&p).is_some_and(|lock| lock.contains("name = \"fmt\"")),
        "{:?}",
        lock(&p)
    );
}

/// Each way of naming a commit resolves: a branch, the default branch, a
/// short `rev`, and a `rev` on no branch or tag that the server gives by its
/// hash; two repositories get two places in the cache.
///
/// Mutations:
/// - fetch the wrong refspec for a branch, the default branch or a `rev`
/// - do not fetch a `rev` by its hash
/// - name every repository's cache alike
///
/// Each of these makes this test fail.
#[test]
fn every_reference_resolves() {
    if !compiler_here() {
        return;
    }
    let p = Project::new();
    let url = repository(&p, "fmt", 1, false);
    let repo = p.path().join("fmt");
    let main = git(&repo, &["rev-parse", "HEAD"]);
    git(&repo, &["checkout", "--quiet", "-b", "side"]);
    move_tag(&p, "fmt", 2);
    let side = git(&repo, &["rev-parse", "HEAD"]);
    git(&repo, &["update-ref", "refs/pull/1/head", &side]);
    git(&repo, &["tag", "--force", "v1", &main]);
    git(&repo, &["checkout", "--quiet", "main"]);
    git(&repo, &["branch", "--quiet", "-D", "side"]);
    git(&repo, &["config", "uploadpack.allowAnySHA1InWant", "true"]);
    let other = repository(&p, "other", 3, false);
    let home = p.home().display().to_string();
    for (written, want) in [
        (", branch = \"main\"".to_owned(), main.clone()),
        (String::new(), main.clone()),
        (format!(", rev = \"{}\"", &main[..7]), main.clone()),
        (format!(", rev = \"{side}\""), side.clone()),
    ] {
        let b = app(
            Project::new(),
            &format!("fmt = {{ git = \"{url}\"{written} }}\n"),
        );
        let run = cuno(&b, &["-q", "build", "--compiler", CC]);
        assert_eq!(run.code, Some(0), "{written}: {}", run.stderr);
        let locked = lock(&b).unwrap();
        assert!(
            locked.contains(&format!("commit = \"{want}\"")),
            "{written}: {locked}"
        );
    }
    // One home holding both repositories: two directories.
    for url in [&url, &other] {
        let b = app(Project::new(), &format!("fmt = {{ git = \"{url}\" }}\n"));
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_cuno"));
        cmd.args(["-q", "build", "--compiler", CC])
            .current_dir(b.path().join("app"));
        let run = b.run_command_with(cmd, &[("CUNO_HOME", &home)]);
        assert_eq!(run.code, Some(0), "{}", run.stderr);
    }
    let repositories = std::fs::read_dir(p.home().join("sources/git/db"))
        .unwrap()
        .filter(|e| e.as_ref().unwrap().path().is_dir())
        .count();
    assert_eq!(repositories, 2);
}

/// What the user's git would otherwise change does not reach cuno's: a
/// `GIT_DIR` inherited from a hook leaves the user's repository alone, and
/// `core.autocrlf` does not change a checkout's bytes. A lock git checked out
/// with CRLF passes `--locked` and is not rewritten.
///
/// Mutation: pass `GIT_DIR` to git, check out with the user's line-ending
/// settings, or compare the lock as text; this test fails.
#[test]
fn the_user_s_git_settings_do_not_reach_the_cache() {
    if !compiler_here() {
        return;
    }
    let p = Project::new();
    let url = repository(&p, "fmt", 1, false);
    let repo = p.path().join("fmt");
    let p = app(p, &format!("fmt = {{ git = \"{url}\", tag = \"v1\" }}\n"));
    let git_dir = repo.join(".git").display().to_string();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_cuno"));
    cmd.args(["-q", "run", "--compiler", CC])
        .current_dir(p.path().join("app"));
    let run = p.run_command_with(
        cmd,
        &[
            ("GIT_DIR", git_dir.as_str()),
            ("GIT_CONFIG_COUNT", "1"),
            ("GIT_CONFIG_KEY_0", "core.autocrlf"),
            ("GIT_CONFIG_VALUE_0", "true"),
        ],
    );
    assert_eq!(
        (run.code, run.stdout.trim()),
        (Some(0), "1"),
        "{}",
        run.stderr
    );
    assert_eq!(git(&repo, &["symbolic-ref", "HEAD"]), "refs/heads/main");
    assert_eq!(git(&repo, &["status", "--porcelain"]), "");
    let checkout = std::fs::read_dir(p.home().join("sources/git/co"))
        .unwrap()
        .flat_map(|d| std::fs::read_dir(d.unwrap().path()).unwrap())
        .map(|e| e.unwrap().path())
        .find(|p| p.is_dir())
        .unwrap();
    let source = std::fs::read(checkout.join("src/fmt.cpp")).unwrap();
    assert!(!source.contains(&b'\r'), "a CRLF checkout");

    let crlf = lock(&p).unwrap().replace('\n', "\r\n");
    std::fs::write(p.path().join("app/Cuno.lock"), &crlf).unwrap();
    let locked = cuno(&p, &["-q", "build", "--locked", "--compiler", CC]);
    assert_eq!(locked.code, Some(0), "{}", locked.stderr);
    let plain = cuno(&p, &["-q", "build", "--compiler", CC]);
    assert_eq!(plain.code, Some(0), "{}", plain.stderr);
    assert_eq!(lock(&p).unwrap(), crlf, "an unchanged lock was rewritten");
}

/// One Git dependency used by two packages, written alike, is fetched once;
/// written once by `tag` and once by `rev`, it is two different packages,
/// even for one commit. `--locked` says what would change, only what changed
/// is announced, and a changed `tag` is resolved anew.
///
/// Mutations:
/// - fetch before checking what was found
/// - accept the same dependency written two ways
/// - give `--locked` no reason
/// - announce every package
/// - use the record for a changed reference
///
/// Each of these makes this test fail.
#[test]
fn one_dependency_is_written_one_way() {
    if !compiler_here() {
        return;
    }
    let p = Project::new();
    let url = repository(&p, "fmt", 1, false);
    let v1 = git(&p.path().join("fmt"), &["rev-parse", "v1"]);
    let lib = |name: &str, written: &str| {
        format!(
            "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\n\n[lib]\nkind = \"header-only\"\n\n[dependencies]\nfmt = {{ git = \"{url}\", {written} }}\n"
        )
    };
    let p = app(
        p.file("a/Cuno.toml", &lib("a", "tag = \"v1\""))
            .file("b/Cuno.toml", &lib("b", "tag = \"v1\""))
            .file("c/Cuno.toml", &lib("c", &format!("rev = \"{v1}\""))),
        "a = { path = \"../a\" }\nb = { path = \"../b\" }\n",
    );
    let run = cuno(&p, &["build", "--compiler", CC]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(
        run.stderr.matches("Fetching fmt").count(),
        1,
        "{}",
        run.stderr
    );

    let manifest = |version: &str, second: &str| {
        format!(
            "[package]\nname = \"app\"\nversion = \"{version}\"\n\n[dependencies]\na = {{ path = \"../a\" }}\n{second} = {{ path = \"../{second}\" }}\n"
        )
    };
    std::fs::write(p.path().join("app/Cuno.toml"), manifest("0.1.0", "c")).unwrap();
    let refused = cuno(&p, &["build", "--compiler", CC]);
    assert_eq!(refused.code, Some(3), "{}", refused.stderr);
    assert!(
        refused.stderr.contains(&format!(
            "two different `fmt` are needed: a needs git {url} (tag `v1`), c needs git {url} (rev `{v1}`)"
        )),
        "{}",
        refused.stderr
    );

    // The root's version changes: --locked says what, and a plain build
    // announces the root alone.
    std::fs::write(p.path().join("app/Cuno.toml"), manifest("0.2.0", "b")).unwrap();
    let locked = cuno(&p, &["build", "--locked", "--compiler", CC]);
    assert!(
        locked
            .stderr
            .contains("Cuno.lock needs to be updated (`app` changed), but --locked was given"),
        "{}",
        locked.stderr
    );
    let run = cuno(&p, &["build", "--compiler", CC]);
    assert!(run.stderr.contains("Locking app v0.2.0"), "{}", run.stderr);
    assert!(!run.stderr.contains("Locking fmt"), "{}", run.stderr);

    // A changed tag is resolved anew, though the lock records the old one.
    let repo = p.path().join("fmt");
    move_tag(&p, "fmt", 2);
    git(&repo, &["tag", "v2"]);
    let v2 = git(&repo, &["rev-parse", "v2"]);
    git(&repo, &["tag", "--force", "v1", &v1]);
    for dir in ["a", "b"] {
        std::fs::write(
            p.path().join(dir).join("Cuno.toml"),
            lib(dir, "tag = \"v2\""),
        )
        .unwrap();
    }
    let run = cuno(&p, &["-q", "build", "--compiler", CC]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(lock(&p).unwrap().contains(&format!("commit = \"{v2}\"")));
}

/// `cuno doctor` neither fetches nor writes `Cuno.lock`, and says what the
/// cache lacks; several builds fetching one repository at once all succeed.
///
/// Mutation: let the doctor use the network or write the lock, or let two
/// processes fetch into one repository at once; this test fails.
#[test]
fn the_doctor_reads_and_builds_share_the_cache() {
    if !compiler_here() {
        return;
    }
    let p = Project::new();
    let url = repository(&p, "fmt", 1, false);
    let p = app(p, &format!("fmt = {{ git = \"{url}\", tag = \"v1\" }}\n"));
    let doctor = cuno(&p, &["doctor", "--compiler", CC]);
    let said = format!("{}{}", doctor.stdout, doctor.stderr);
    assert_eq!(doctor.code, Some(1), "{said}");
    assert!(said.contains("is not in the cache"), "{said}");
    assert!(lock(&p).is_none());
    assert!(!p.home().join("sources").exists());

    // Everything cached, and a lock that would change: the doctor leaves it.
    let built = cuno(&p, &["-q", "build", "--compiler", CC]);
    assert_eq!(built.code, Some(0), "{}", built.stderr);
    let locked = lock(&p).unwrap();
    let manifest = std::fs::read_to_string(p.path().join("app/Cuno.toml")).unwrap();
    std::fs::write(
        p.path().join("app/Cuno.toml"),
        manifest.replace("0.1.0", "0.2.0"),
    )
    .unwrap();
    cuno(&p, &["doctor", "--compiler", CC]);
    assert_eq!(lock(&p).as_deref(), Some(locked.as_str()));

    let builds: Vec<Project> = (0..4)
        .map(|_| {
            app(
                Project::new(),
                &format!("fmt = {{ git = \"{url}\", tag = \"v1\" }}\n"),
            )
        })
        .collect();
    let home = p.home().display().to_string();
    let runs: Vec<Run> = std::thread::scope(|scope| {
        let handles: Vec<_> = builds
            .iter()
            .map(|b| {
                let home = home.clone();
                scope.spawn(move || {
                    let mut cmd = Command::new(env!("CARGO_BIN_EXE_cuno"));
                    cmd.args(["-q", "check", "--compiler", CC])
                        .current_dir(b.path().join("app"));
                    b.run_command_with(cmd, &[("CUNO_HOME", home.as_str())])
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    for run in runs {
        assert_eq!(run.code, Some(0), "{}", run.stderr);
    }
}

/// A fetched package's own `Cuno.toml` may name no `file://` source and no
/// repository on this machine: it is somebody else's, and a share there
/// would have Windows sign in to it.
///
/// Mutation: let a fetched package name a `file://` URL or a local
/// repository; this test fails.
#[test]
fn a_fetched_package_names_nothing_on_this_machine() {
    if !compiler_here() {
        return;
    }
    // The start of an absolute path on this system.
    let root = if cfg!(windows) { "C:/" } else { "/" };
    let local = support::file_url(Path::new(&format!("{root}mirror/local.zip")));
    for written in [
        format!("local = {{ url = \"{local}\" }}"),
        format!("local = {{ git = \"{root}repos/local\" }}"),
    ] {
        let p = Project::new();
        let url = repository(&p, "fmt", 1, false);
        let repo = p.path().join("fmt");
        std::fs::write(
            repo.join("Cuno.toml"),
            format!(
                "[package]\nname = \"fmt\"\nversion = \"1.0.0\"\n\n[lib]\n\n[dependencies]\n{written}\n"
            ),
        )
        .unwrap();
        git(&repo, &["commit", "--quiet", "-am", "local"]);
        git(&repo, &["tag", "--force", "v1"]);
        let p = app(p, &format!("fmt = {{ git = \"{url}\", tag = \"v1\" }}\n"));
        let run = cuno(&p, &["build", "--compiler", CC]);
        assert_eq!(run.code, Some(3), "{written}: {}", run.stderr);
        assert!(
            run.stderr.contains("`dependencies.local` in ")
                && run.stderr.contains("which a fetched package may not name"),
            "{written}: {}",
            run.stderr
        );
    }
}

/// A Git cache directory, the repository or a checkout, whose `.id` names
/// something else is never used for what was asked.
///
/// Mutation: decide the repository's or the checkout's hit by its
/// directory alone; this test fails.
#[test]
fn a_git_cache_directory_is_used_only_for_its_id() {
    if !compiler_here() {
        return;
    }
    let p = Project::new();
    let url = repository(&p, "fmt", 1, false);
    let p = app(p, &format!("fmt = {{ git = \"{url}\", tag = \"v1\" }}\n"));
    assert_eq!(cuno(&p, &["-q", "build", "--compiler", CC]).code, Some(0));
    for kind in ["co", "db"] {
        let ids: Vec<std::path::PathBuf> = walk(&p.home().join("sources/git").join(kind))
            .into_iter()
            .filter(|f| f.extension().is_some_and(|e| e == "id"))
            .collect();
        assert!(!ids.is_empty(), "{kind}");
        let kept: Vec<String> = ids
            .iter()
            .map(|f| std::fs::read_to_string(f).unwrap())
            .collect();
        for id in &ids {
            std::fs::write(id, "something else").unwrap();
        }
        // A cached checkout needs no repository: without it, one is read.
        if kind == "db" {
            std::fs::remove_dir_all(p.home().join("sources/git/co")).unwrap();
        }
        let run = cuno(&p, &["build", "--compiler", CC]);
        assert_eq!(run.code, Some(3), "{kind}: {}", run.stderr);
        assert!(
            run.stderr.contains("the cache holds something other than"),
            "{kind}: {}",
            run.stderr
        );
        for (id, text) in ids.iter().zip(kept) {
            std::fs::write(id, text).unwrap();
        }
    }
}

/// An upper-case `commit` in `Cuno.lock` is read as lower case
/// (`docs/en/specs/dependencies.md`, "`Cuno.lock`"): it is fetched from the
/// checkout already cached, offline, `--locked` passes and the lock is left
/// as it was written; a new checkout is named and identified in lower case;
/// and one an earlier cuno identified in upper case is still used. No
/// compiler is needed, so it runs everywhere.
///
/// Mutation: keep the commit's case where `CommitId::parse` reads it,
/// rewrite a lock that differs only in case, or compare a checkout's `.id`
/// as written; this test fails.
#[test]
fn an_upper_case_commit_is_the_same_commit() {
    let p = Project::new();
    let url = repository(&p, "fmt", 1, false);
    let p = app(
        p,
        &format!(
            "fmt = {{ git = \"{url}\", tag = \"v1\" }}
"
        ),
    );
    let first = cuno(&p, &["fetch"]);
    assert_eq!(first.code, Some(0), "{}", first.stderr);
    let commit = git(&p.path().join("fmt"), &["rev-parse", "v1"]);
    let upper = lock(&p)
        .unwrap()
        .replace(&commit, &commit.to_ascii_uppercase());
    std::fs::write(p.path().join("app/Cuno.lock"), &upper).unwrap();

    let offline = cuno(&p, &["fetch", "--offline", "--locked"]);
    assert_eq!(offline.code, Some(0), "{}", offline.stderr);
    assert_eq!(lock(&p).unwrap(), upper);

    let checkouts = p.home().join("sources/git/co");
    std::fs::remove_dir_all(&checkouts).unwrap();
    let fresh = cuno(&p, &["fetch"]);
    assert_eq!(fresh.code, Some(0), "{}", fresh.stderr);
    let ids: Vec<std::path::PathBuf> = walk(&checkouts)
        .into_iter()
        .filter(|f| f.extension().is_some_and(|e| e == "id"))
        .collect();
    assert_eq!(ids.len(), 1, "{ids:?}");
    assert_eq!(std::fs::read_to_string(&ids[0]).unwrap(), commit);
    assert_eq!(ids[0].file_stem().unwrap().to_string_lossy(), &commit[..12]);

    std::fs::write(&ids[0], commit.to_ascii_uppercase()).unwrap();
    let earlier = cuno(&p, &["fetch", "--offline"]);
    assert_eq!(earlier.code, Some(0), "{}", earlier.stderr);
}

/// Every file under `dir`.
fn walk(dir: &Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            out.extend(walk(&path));
        } else {
            out.push(path);
        }
    }
    out
}

/// A repository at `p/base` holding `cuno-base.toml` with `text`, committed
/// and tagged `v1`. Returns its `file://` URL.
fn base_repository(p: &Project, text: &str) -> String {
    let root = p.path().join("base");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("cuno-base.toml"), text).unwrap();
    git(&root, &["init", "--quiet"]);
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "--quiet", "-m", "one"]);
    git(&root, &["tag", "v1"]);
    support::file_url(&root)
}

/// A base from Git is fetched, its settings used, and its commit recorded
/// in `Cuno.lock`; a commit the tag moves to upstream is not used until
/// `cuno update` (`docs/en/specs/manifest.md`, "Fetching and recording").
///
/// Mutation: ignore the commit recorded, record none, or drop it when the
/// graph is written; this test fails.
#[test]
fn a_base_from_git_is_fetched_and_pinned() {
    if require(COMPILER.1, Language::Cxx, "x.cpp", "x.exe").is_none() {
        return;
    }
    let p = Project::new();
    let url = base_repository(&p, "[build]\ndefines = [\"BASE=1\"]\n");
    let p = p
        .file(
            "app/Cuno.toml",
            &format!(
                "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[base]\ngit = \"{url}\"\ntag = \"v1\"\n\n[dependencies]\nhdr = {{ path = \"../hdr\" }}\n"
            ),
        )
        .file(
            "hdr/Cuno.toml",
            "[package]\nname = \"hdr\"\nversion = \"0.1.0\"\n\n[lib]\nkind = \"header-only\"\n",
        )
        .file("hdr/include/hdr/hdr.h", "#pragma once\n")
        .file(
            "app/src/main.cpp",
            "#include <cstdio>\nint main() { std::printf(\"%d\\n\", BASE); }\n",
        );
    let run = cuno(&p, &["run", "-q", "--compiler", CC]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(run.stdout.trim(), "1");
    // The graph written after the base is recorded keeps it.
    let locked = lock(&p).expect("Cuno.lock records the base");
    assert!(
        locked.contains("\n[base]\n") && locked.contains("commit = "),
        "{locked}"
    );
    assert!(locked.contains("name = \"hdr\""), "{locked}");
    // Nothing for `--locked` to refuse: the base and the graph are as
    // recorded.
    let locked_run = cuno(&p, &["build", "--locked", "--compiler", CC]);
    assert_eq!(locked_run.code, Some(0), "{}", locked_run.stderr);

    let root = p.path().join("base");
    std::fs::write(
        root.join("cuno-base.toml"),
        "[build]\ndefines = [\"BASE=2\"]\n",
    )
    .unwrap();
    git(&root, &["commit", "--quiet", "-am", "two"]);
    git(&root, &["tag", "--force", "v1"]);
    let pinned = cuno(&p, &["run", "-q", "--compiler", CC]);
    assert_eq!(pinned.stdout.trim(), "1", "{}", pinned.stderr);
    let update = cuno(&p, &["update"]);
    assert_eq!(update.code, Some(0), "{}", update.stderr);
    let moved = cuno(&p, &["run", "-q", "--compiler", CC]);
    assert_eq!(moved.stdout.trim(), "2", "{}", moved.stderr);
}

/// `cuno fmt` fetches a base it has not got and formats with its `[fmt]`,
/// and a `file` the repository does not hold is an error (exit code 3)
/// (`docs/en/specs/manifest.md`, "Fetching and recording").
///
/// Mutation: let `cuno fmt` read no base from Git; this test fails.
#[test]
fn fmt_fetches_a_base_it_has_not_got() {
    if support::compilers::require_llvm_tool("clang-format").is_none() {
        return;
    }
    let p = Project::new();
    let url = base_repository(&p, "[fmt]\nindent-width = 2\n");
    let manifest = |extra: &str| {
        format!(
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[base]\ngit = \"{url}\"\ntag = \"v1\"\n{extra}"
        )
    };
    let p = p.file("app/Cuno.toml", &manifest("")).file(
        "app/src/main.cpp",
        "int main() {\nif (true) {\nreturn 0;\n}\n}\n",
    );
    let run = cuno(&p, &["fmt"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let formatted = std::fs::read_to_string(p.path().join("app/src/main.cpp")).unwrap();
    assert!(formatted.contains("\n  if (true) {"), "{formatted}");
    let p = p.file("app/Cuno.toml", &manifest("file = \"missing.toml\"\n"));
    let missing = cuno(&p, &["fmt"]);
    assert_eq!(missing.code, Some(3), "{}", missing.stderr);
    assert!(
        missing.stderr.contains("has no missing.toml"),
        "{}",
        missing.stderr
    );
}

/// `--offline` with a base from Git that is not cached is an error (exit
/// code 3) naming it (`docs/en/specs/manifest.md`, "Fetching and
/// recording").
///
/// Mutation: fetch a base offline; this test fails.
#[test]
fn an_uncached_base_offline_is_an_error() {
    let p = Project::new();
    let url = base_repository(&p, "[build]\nwarnings = \"pedantic\"\n");
    let p = p
        .file(
            "app/Cuno.toml",
            &format!("[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[base]\ngit = \"{url}\"\n"),
        )
        .file("app/src/main.cpp", "int main() {}\n");
    let run = cuno(&p, &["build", "--offline", "--compiler", CC]);
    assert_eq!(run.code, Some(3), "{}", run.stderr);
    assert!(
        run.stderr.contains("the network may not be used"),
        "{}",
        run.stderr
    );
}

/// `--locked` with a base from Git that `Cuno.lock` does not record is an
/// error (exit code 3): the base is not resolved anew
/// (`docs/en/specs/manifest.md`, "Fetching and recording").
///
/// Mutation: resolve and record a base under `--locked`; this test fails.
#[test]
fn an_unrecorded_base_under_locked_is_an_error() {
    let p = Project::new();
    let url = base_repository(&p, "[build]\nwarnings = \"pedantic\"\n");
    let p = p
        .file(
            "app/Cuno.toml",
            &format!("[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[base]\ngit = \"{url}\"\n"),
        )
        .file("app/src/main.cpp", "int main() {}\n");
    let run = cuno(&p, &["build", "--locked", "--compiler", CC]);
    assert_eq!(run.code, Some(3), "{}", run.stderr);
    assert!(run.stderr.contains("--locked was given"), "{}", run.stderr);
    assert!(lock(&p).is_none());
}

/// Commits `text` as the base file at `p/base` and tags it `tag`.
fn commit_base(p: &Project, text: &str, tag: &str) {
    let root = p.path().join("base");
    std::fs::write(root.join("cuno-base.toml"), text).unwrap();
    git(&root, &["commit", "--quiet", "-am", tag]);
    git(&root, &["tag", "--force", tag]);
}

/// The package `app` printing `BASE`, naming the base at `url` with
/// `base` beside `git`, and the header-only `hdr` by path.
fn based_app(p: Project, url: &str, base: &str) -> Project {
    p.file(
        "app/Cuno.toml",
        &format!(
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[base]\ngit = \"{url}\"\n{base}\n[dependencies]\nhdr = {{ path = \"../hdr\" }}\n"
        ),
    )
    .file(
        "hdr/Cuno.toml",
        "[package]\nname = \"hdr\"\nversion = \"0.1.0\"\n\n[lib]\nkind = \"header-only\"\n",
    )
    .file("hdr/include/hdr/hdr.h", "#pragma once\n")
    .file(
        "app/src/main.cpp",
        "#include <cstdio>\nint main() { std::printf(\"%d\\n\", BASE); }\n",
    )
}

/// The record follows `Cuno.toml`: another tag written is resolved anew,
/// `cuno update <name>` leaves the base as recorded, a base that is no
/// longer named is removed from `Cuno.lock`, its status lines say what is locked and
/// `-q` leaves them out; a commit lost upstream points at `cuno update`
/// (`docs/en/specs/manifest.md`, "Fetching and recording").
///
/// Mutations:
/// - keep a record whose reference differs
/// - forget the base on `cuno update <name>`
/// - keep a base that is no longer named
/// - show the lines under `-q`
/// - point at `cuno update base`
///
/// Each of these makes this test fail.
#[test]
fn the_base_s_record_follows_cuno_toml() {
    if require(COMPILER.1, Language::Cxx, "x.cpp", "x.exe").is_none() {
        return;
    }
    let p = Project::new();
    let url = base_repository(&p, "[build]\ndefines = [\"BASE=1\"]\n");
    commit_base(&p, "[build]\ndefines = [\"BASE=2\"]\n", "v2");
    let p = based_app(p, &url, "tag = \"v1\"\n");
    let first = cuno(&p, &["run", "--compiler", CC]);
    assert_eq!(first.stdout.trim(), "1", "{}", first.stderr);
    assert!(first.stderr.contains("Locking base "), "{}", first.stderr);

    // Another tag in Cuno.toml is resolved anew, quietly under -q.
    let p = based_app(p, &url, "tag = \"v2\"\n");
    let quiet = cuno(&p, &["run", "-q", "--compiler", CC]);
    assert_eq!(quiet.stdout.trim(), "2", "{}", quiet.stderr);
    assert!(!quiet.stderr.contains("Locking"), "{}", quiet.stderr);

    // `cuno update hdr` does not choose the base again.
    commit_base(&p, "[build]\ndefines = [\"BASE=3\"]\n", "v2");
    let update = cuno(&p, &["update", "hdr"]);
    assert_eq!(update.code, Some(0), "{}", update.stderr);
    let kept = cuno(&p, &["run", "-q", "--compiler", CC]);
    assert_eq!(kept.stdout.trim(), "2", "{}", kept.stderr);

    // A commit lost upstream points at `cuno update`.
    let text = lock(&p).unwrap();
    let commit = text
        .lines()
        .skip_while(|l| *l != "[base]")
        .find_map(|l| l.strip_prefix("commit = "))
        .unwrap()
        .trim_matches('"')
        .to_owned();
    std::fs::write(
        p.path().join("app/Cuno.lock"),
        text.replace(&commit, &"0".repeat(40)),
    )
    .unwrap();
    let lost = cuno(&p, &["build", "--compiler", CC]);
    assert_eq!(lost.code, Some(3), "{}", lost.stderr);
    assert!(
        lost.stderr
            .contains("help: run cuno update if the change is expected"),
        "{}",
        lost.stderr
    );

    // A base that is no longer named is removed from the record.
    let p = p.file(
        "app/Cuno.toml",
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[build]\ndefines = [\"BASE=9\"]\n\n[dependencies]\nhdr = { path = \"../hdr\" }\n",
    );
    let unnamed = cuno(&p, &["build", "--compiler", CC]);
    assert_eq!(unnamed.code, Some(0), "{}", unnamed.stderr);
    let text = lock(&p).unwrap();
    assert!(
        !text.contains("[base]") && !text.contains("version = 4"),
        "{text}"
    );
}

/// `cuno add` and `cuno remove` fetch a base only as `--offline` allows,
/// and keep its record when they write `Cuno.lock`
/// (`docs/en/specs/manifest.md`, "Fetching and recording").
///
/// Mutation: fetch for `add --offline`, or drop the record `add` writes
/// over; this test fails.
#[test]
fn add_and_remove_keep_the_base_and_their_offline() {
    let p = Project::new();
    let url = base_repository(&p, "[build]\nwarnings = \"pedantic\"\n");
    let p = p
        .file(
            "app/Cuno.toml",
            &format!("[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[base]\ngit = \"{url}\"\n"),
        )
        .file("app/src/main.cpp", "int main() {}\n")
        .file(
            "hdr/Cuno.toml",
            "[package]\nname = \"hdr\"\nversion = \"0.1.0\"\n\n[lib]\nkind = \"header-only\"\n",
        )
        .file("hdr/include/hdr/hdr.h", "#pragma once\n");
    let offline = cuno(&p, &["add", "--path", "../hdr", "--offline"]);
    assert_eq!(offline.code, Some(3), "{}", offline.stderr);
    assert!(lock(&p).is_none());
    let added = cuno(&p, &["add", "--path", "../hdr"]);
    assert_eq!(added.code, Some(0), "{}", added.stderr);
    let text = lock(&p).unwrap();
    assert!(
        text.contains("[base]") && text.contains("name = \"hdr\""),
        "{text}"
    );
    let removed = cuno(&p, &["remove", "hdr"]);
    assert_eq!(removed.code, Some(0), "{}", removed.stderr);
    assert!(lock(&p).unwrap().contains("[base]"));
}

/// `cuno doctor` fetches no base: one not cached is a problem pointing at
/// `cuno fetch`, and nothing is written (`docs/en/specs/manifest.md`,
/// "Fetching and recording").
///
/// Mutation: let the doctor fetch, or blame `--offline`; this test fails.
#[test]
fn the_doctor_shows_a_base_it_has_not_got() {
    let p = Project::new();
    let url = base_repository(&p, "[build]\nwarnings = \"pedantic\"\n");
    let p = p.file(
        "app/Cuno.toml",
        &format!("[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[base]\ngit = \"{url}\"\n"),
    );
    let run = cuno(&p, &["doctor"]);
    assert!(
        run.stderr.contains("cuno doctor fetches nothing"),
        "{}",
        run.stderr
    );
    assert!(
        run.stderr.contains("help: run cuno fetch to fetch it"),
        "{}",
        run.stderr
    );
    assert!(lock(&p).is_none());
    assert!(!p.home().join("sources").exists());
}

/// A package depended on by path that names a base from Git is read with
/// the commit its own `Cuno.lock` records, which this build never writes;
/// with none it is an error pointing at building it once
/// (`docs/en/specs/manifest.md`, "Fetching and recording").
///
/// Mutation: resolve such a base anew, or write its lock; this test fails.
#[test]
fn a_dependency_s_base_is_read_from_its_own_lock() {
    if require(COMPILER.1, Language::Cxx, "x.cpp", "x.exe").is_none() {
        return;
    }
    let p = Project::new();
    let url = base_repository(&p, "[build]\ndefines = [\"LIB=1\"]\n");
    let p = p
        .file(
            "lib/Cuno.toml",
            &format!(
                "[package]\nname = \"lib\"\nversion = \"0.1.0\"\n\n[base]\ngit = \"{url}\"\ntag = \"v1\"\n\n[lib]\nkind = \"static\"\n"
            ),
        )
        .file("lib/include/lib/lib.h", "int lib_value();\n")
        .file("lib/src/lib.cpp", "int lib_value() { return LIB; }\n")
        .file(
            "app/Cuno.toml",
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\nlib = { path = \"../lib\" }\n",
        )
        .file(
            "app/src/main.cpp",
            "#include <cstdio>\n#include <lib/lib.h>\nint main() { std::printf(\"%d\\n\", lib_value()); }\n",
        );
    let unrecorded = cuno(&p, &["build", "--compiler", CC]);
    assert_eq!(unrecorded.code, Some(3), "{}", unrecorded.stderr);
    assert!(
        unrecorded.stderr.contains("once to record it"),
        "{}",
        unrecorded.stderr
    );
    assert!(!p.path().join("lib/Cuno.lock").exists());

    let mut cmd = Command::new(env!("CARGO_BIN_EXE_cuno"));
    cmd.args(["build", "--compiler", CC])
        .current_dir(p.path().join("lib"));
    assert_eq!(p.run_command(cmd).code, Some(0));
    commit_base(&p, "[build]\ndefines = [\"LIB=2\"]\n", "v1");
    let run = cuno(&p, &["run", "-q", "--compiler", CC]);
    assert_eq!(run.stdout.trim(), "1", "{}", run.stderr);
    let locked = cuno(&p, &["build", "--locked", "--compiler", CC]);
    assert_eq!(locked.code, Some(0), "{}", locked.stderr);
    assert!(!lock(&p).unwrap().contains("[base]"));
}

/// A fetched package's misspelt key is neither an error nor shown: the user
/// cannot fix the file, and its warnings are not shown either
/// (`docs/en/specs/dependencies.md`, "Writing `[dependencies]`").
///
/// Mutation: refuse a fetched package's misspelling, or show its warnings;
/// this test fails.
#[test]
fn a_fetched_package_s_misspelt_key_is_left_to_it() {
    let p = Project::new();
    let url = repository(&p, "fmt", 1, false);
    let root = p.path().join("fmt");
    let manifest = root.join("Cuno.toml");
    let text = std::fs::read_to_string(&manifest).unwrap();
    std::fs::write(&manifest, format!("{text}\n[biuld]\nunity = true\n")).unwrap();
    git(&root, &["commit", "--quiet", "-am", "misspelt"]);
    git(&root, &["tag", "--force", "v1"]);
    let p = app(p, &format!("fmt = {{ git = \"{url}\", tag = \"v1\" }}\n"));
    let run = cuno(&p, &["metadata"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(!run.stderr.contains("biuld"), "{}", run.stderr);
}
