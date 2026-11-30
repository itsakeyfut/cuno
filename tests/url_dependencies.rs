//! URL dependencies through the `cuno` command: archives made with Windows'
//! own `tar` and reached as `file://`, so that no test needs the network. See
//! docs/en/specs/dependencies.md, "Fetching and the cache" and "`Cuno.lock`".

mod support;

use std::path::Path;
use std::process::Command;

use support::compilers::{Compiler, Language, require};
use support::{Project, Run};

/// Windows' own `tar`, which writes both kinds.
fn tar(dir: &Path, args: &[&str]) {
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    let out = Command::new(Path::new(&root).join(r"System32\tar.exe"))
        .args(args)
        .current_dir(dir)
        .output()
        .expect("tar should run");
    assert!(
        out.status.success(),
        "tar {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// The SHA-256 of `file`, from Windows' `certutil`, in lowercase hex.
fn sha256(file: &Path) -> String {
    let out = Command::new("certutil")
        .args(["-hashfile", &file.display().to_string(), "SHA256"])
        .output()
        .expect("certutil should run");
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .nth(1)
        .expect("certutil prints the hash on its second line")
        .replace(' ', "")
        .to_ascii_lowercase()
}

/// The package `fmt`, whose `value()` returns `value`, written at
/// `p/<dir>`; with `sub`, also a header-only `sub` in its `libs/sub`, which
/// `fmt` depends on by path.
fn package(p: &Project, dir: &str, value: i32, sub: bool) {
    let root = p.path().join(dir);
    let write = |path: &str, text: &str| {
        let file = root.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    };
    let dependency = if sub {
        "\n[dependencies]\nsub = { path = \"libs/sub\" }\n"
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
            "libs/sub/Cuno.toml",
            "[package]\nname = \"sub\"\nversion = \"0.3.0\"\n\n[lib]\nkind = \"header-only\"\n",
        );
        write("libs/sub/include/sub/sub.h", "#pragma once\n");
    }
}

/// The package `app` in `p/app`, printing `fmt::value()`, depending on the
/// archive at `url`.
fn app(p: Project, url: &str) -> Project {
    p.file(
        "app/Cuno.toml",
        &format!(
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\nfmt = {{ url = \"{url}\" }}\n"
        ),
    )
    .file(
        "app/src/main.cpp",
        "#include <cstdio>\n\n#include <fmt/fmt.h>\n\nint main() { std::printf(\"%d\\n\", fmt::value()); }\n",
    )
}

/// `file` in `p` as a `file://` URL.
fn url_of(p: &Project, file: &str) -> String {
    format!(
        "file:///{}",
        p.path().join(file).display().to_string().replace('\\', "/")
    )
}

/// cuno with `args` in `p/app`.
fn cuno(p: &Project, args: &[&str]) -> Run {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_cuno"));
    cmd.args(args).current_dir(p.path().join("app"));
    p.run_command(cmd)
}

/// `p/app/Cuno.lock`.
fn lock(p: &Project) -> String {
    std::fs::read_to_string(p.path().join("app/Cuno.lock")).unwrap_or_default()
}

/// Whether MSVC is here, which every test builds with.
fn msvc() -> bool {
    require(Compiler::Msvc, Language::C, "x.c", "x.exe").is_some()
}

/// A `.zip` holding its package in one top directory, as GitHub's are, and
/// a `.tar.gz` holding it at the top, each build; `Cuno.lock` records the
/// SHA-256 of the archive downloaded. Once cached, the recorded archive is
/// used without fetching, offline too.
///
/// Mutation: record the hash of something other than the archive, look for
/// the package only at the top, or fetch what is recorded and cached; this
/// test fails.
#[test]
fn an_archive_is_locked_by_its_hash() {
    if !msvc() {
        return;
    }
    let p = Project::new();
    package(&p, "zip/fmt-1.0", 1, false);
    tar(
        &p.path().join("zip"),
        &["-a", "-cf", "../fmt.zip", "fmt-1.0"],
    );
    package(&p, "tgz", 2, false);
    tar(
        &p.path().join("tgz"),
        &["-czf", "../fmt.tar.gz", "Cuno.toml", "include", "src"],
    );
    for (file, value) in [("fmt.zip", "1"), ("fmt.tar.gz", "2")] {
        let url = url_of(&p, file);
        let q = app(Project::new(), &url);
        let run = cuno(&q, &["run", "--compiler", "msvc"]);
        assert_eq!(
            (run.code, run.stdout.trim()),
            (Some(0), value),
            "{file}: {}",
            run.stderr
        );
        assert!(
            run.stderr.contains(&format!("Fetching fmt ({url})")),
            "{}",
            run.stderr
        );
        let want = format!(
            "url = \"{url}\"\nsha256 = \"{}\"\n",
            sha256(&p.path().join(file))
        );
        assert!(lock(&q).contains(&want), "{file}: {}", lock(&q));
        let again = cuno(&q, &["run", "--offline", "--locked", "--compiler", "msvc"]);
        assert_eq!(
            (again.code, again.stdout.trim()),
            (Some(0), value),
            "{}",
            again.stderr
        );
        assert!(!again.stderr.contains("Fetching"), "{}", again.stderr);
    }
}

/// An archive that changed at the same URL is refused, with the spec's
/// message, and the lock is kept; one not in the cache is refused offline;
/// an `http://` URL, or an archive cuno cannot read, is refused.
///
/// Mutation: skip the hash check, fetch under `--offline`, or accept another
/// scheme or kind of archive; this test fails.
#[test]
fn an_archive_that_changed_is_refused() {
    if !msvc() {
        return;
    }
    let p = Project::new();
    package(&p, "tgz", 2, false);
    let tgz = p.path().join("tgz");
    tar(
        &tgz,
        &["-czf", "../fmt.tar.gz", "Cuno.toml", "include", "src"],
    );
    let url = url_of(&p, "fmt.tar.gz");
    let first = sha256(&p.path().join("fmt.tar.gz"));
    let p = app(p, &url);

    let offline = cuno(&p, &["build", "--offline", "--compiler", "msvc"]);
    assert_eq!(offline.code, Some(3), "{}", offline.stderr);
    assert!(
        offline.stderr.contains("is not in the cache"),
        "{}",
        offline.stderr
    );

    assert_eq!(
        cuno(&p, &["-q", "build", "--compiler", "msvc"]).code,
        Some(0)
    );
    let locked = lock(&p);
    std::fs::write(
        tgz.join("src/fmt.cpp"),
        "#include <fmt/fmt.h>\n\nint fmt::value() { return 3; }\n",
    )
    .unwrap();
    tar(
        &tgz,
        &["-czf", "../fmt.tar.gz", "Cuno.toml", "include", "src"],
    );
    let second = sha256(&p.path().join("fmt.tar.gz"));
    std::fs::remove_dir_all(p.home().join("sources")).unwrap();
    let refused = cuno(&p, &["build", "--compiler", "msvc"]);
    assert_eq!(refused.code, Some(3), "{}", refused.stderr);
    assert!(
        refused.stderr.contains(&format!(
            "error: {url} no longer matches Cuno.lock (sha256 {first} expected, {second} found)"
        )),
        "{}",
        refused.stderr
    );
    assert!(
        refused
            .stderr
            .contains("help: run cuno update fmt if the change is expected"),
        "{}",
        refused.stderr
    );
    assert_eq!(lock(&p), locked);

    for (written, said) in [
        (
            "http://example.com/fmt.zip",
            "which is not an https:// or file:// URL",
        ),
        (
            "file:///C:/fmt.7z",
            "file:///C:/fmt.7z is not a .zip or .tar.gz archive",
        ),
    ] {
        let q = app(Project::new(), written);
        let run = cuno(&q, &["build", "--compiler", "msvc"]);
        assert_eq!(run.code, Some(3), "{written}: {}", run.stderr);
        assert!(run.stderr.contains(said), "{written}: {}", run.stderr);
    }
}

/// A path dependency inside an archive is locked by the archive and its
/// place there.
///
/// Mutation: record the path from the root, or leave the place in the
/// archive out; this test fails.
#[test]
fn an_archive_s_own_paths_stay_inside_it() {
    if !msvc() {
        return;
    }
    let p = Project::new();
    package(&p, "zip/fmt-1.0", 1, true);
    tar(
        &p.path().join("zip"),
        &["-a", "-cf", "../fmt.zip", "fmt-1.0"],
    );
    let url = url_of(&p, "fmt.zip");
    let sha = sha256(&p.path().join("fmt.zip"));
    let p = app(p, &url);
    let run = cuno(&p, &["-q", "run", "--compiler", "msvc"]);
    assert_eq!(
        (run.code, run.stdout.trim()),
        (Some(0), "1"),
        "{}",
        run.stderr
    );
    assert!(
        lock(&p).ends_with(&format!(
            "[[package]]\nname = \"sub\"\nversion = \"0.3.0\"\nurl = \"{url}\"\nsha256 = \"{sha}\"\npath = \"fmt-1.0/libs/sub\"\n"
        )),
        "{}",
        lock(&p)
    );
}
