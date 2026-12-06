//! URL dependencies through the `cuno` command: archives made with Windows'
//! own `tar` and reached as `file://`, so that no test needs the network. See
//! docs/en/specs/dependencies.md, "Fetching and the cache" and "`Cuno.lock`".
// Written for Windows and its compilers; runs on Linux once #614
// rewrites it for GCC and Clang.
#![cfg(windows)]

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
fn an_archives_own_paths_stay_inside_it() {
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

/// A zip of `files`, stored without compression: written here, since two
/// names differing only in case cannot both be files on Windows.
fn zip_of(files: &[(&str, &str)]) -> Vec<u8> {
    fn crc32(bytes: &[u8]) -> u32 {
        let mut crc = 0xffff_ffffu32;
        for &b in bytes {
            crc ^= u32::from(b);
            for _ in 0..8 {
                crc = if crc & 1 == 1 {
                    (crc >> 1) ^ 0xedb8_8320
                } else {
                    crc >> 1
                };
            }
        }
        !crc
    }
    let (mut out, mut central) = (Vec::new(), Vec::new());
    for (name, text) in files {
        let (name, data) = (name.as_bytes(), text.as_bytes());
        let offset = out.len() as u32;
        let crc = crc32(data);
        let size = data.len() as u32;
        let header = |signature: u32| {
            let mut h = signature.to_le_bytes().to_vec();
            h.extend_from_slice(&20u16.to_le_bytes()); // version needed
            h.extend_from_slice(&0u16.to_le_bytes()); // flags
            h.extend_from_slice(&0u16.to_le_bytes()); // stored
            h.extend_from_slice(&0u32.to_le_bytes()); // time and date
            h.extend_from_slice(&crc.to_le_bytes());
            h.extend_from_slice(&size.to_le_bytes());
            h.extend_from_slice(&size.to_le_bytes());
            h.extend_from_slice(&(name.len() as u16).to_le_bytes());
            h
        };
        out.extend(header(0x0403_4b50));
        out.extend_from_slice(&0u16.to_le_bytes()); // extra
        out.extend_from_slice(name);
        out.extend_from_slice(data);
        let mut c = 0x0201_4b50u32.to_le_bytes().to_vec();
        c.extend_from_slice(&20u16.to_le_bytes()); // version made by
        c.extend(header(0).split_off(4));
        c.extend_from_slice(&[0; 12]); // extra, comment, disk, attributes
        c.extend_from_slice(&offset.to_le_bytes());
        c.extend_from_slice(name);
        central.extend(c);
    }
    let start = out.len() as u32;
    let count = files.len() as u16;
    out.extend(central.iter());
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&(central.len() as u32).to_le_bytes());
    out.extend_from_slice(&start.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

/// What cuno makes of an archive is decided by the archive: one whose
/// first bytes are not the kind its URL names, one holding two names
/// Windows cannot tell apart, and one that is not an archive at all are
/// refused; files dated in the future are extracted with the time of
/// extraction. The cache directory is named by the first 16 digits of the
/// SHA-256, with the full value beside it, and an upper-case SHA-256 in the
/// lock reads as lower case. `tar`'s option variables do not reach it.
///
/// Mutation: check no first bytes, let two names that fold alike through,
/// restore an archive's times, name the directory by another prefix or
/// write no full value, compare the recorded SHA-256 as written, or pass
/// `TAR_READER_OPTIONS` to `tar`; this test fails.
#[test]
fn an_archive_is_read_as_it_is() {
    if !msvc() {
        return;
    }
    let p = Project::new();
    package(&p, "tgz", 2, false);
    // Dated in the future, as an archive of a commit dated so would be.
    let later = std::time::SystemTime::now() + std::time::Duration::from_secs(3600 * 24 * 365);
    for file in ["Cuno.toml", "include/fmt/fmt.h", "src/fmt.cpp"] {
        std::fs::File::options()
            .write(true)
            .open(p.path().join("tgz").join(file))
            .unwrap()
            .set_modified(later)
            .unwrap();
    }
    tar(
        &p.path().join("tgz"),
        &["-czf", "../fmt.tar.gz", "Cuno.toml", "include", "src"],
    );
    std::fs::copy(p.path().join("fmt.tar.gz"), p.path().join("gz-as.zip")).unwrap();
    std::fs::write(p.path().join("garbage.tar.gz"), [0x1f, 0x8b, 0, 0, 1, 2, 3]).unwrap();
    std::fs::write(
        p.path().join("case.zip"),
        zip_of(&[
            (
                "Cuno.toml",
                "[package]\nname = \"fmt\"\nversion = \"1.0.0\"\n\n[lib]\n",
            ),
            ("src/impl.h", "#define IMPL 7\n"),
            ("src/IMPL.h", "#define IMPL 99\n"),
        ]),
    )
    .unwrap();
    for (file, said) in [
        (
            "gz-as.zip",
            "is not a .zip archive: what it serves does not start as one",
        ),
        (
            "case.zip",
            "holds both src/impl.h and src/IMPL.h, which Windows cannot tell apart",
        ),
        ("garbage.tar.gz", "could not extract `fmt` from"),
    ] {
        let q = app(Project::new(), &url_of(&p, file));
        let run = cuno(&q, &["build", "--compiler", "msvc"]);
        assert_eq!(run.code, Some(3), "{file}: {}", run.stderr);
        assert!(run.stderr.contains(said), "{file}: {}", run.stderr);
    }

    let url = url_of(&p, "fmt.tar.gz");
    let sha = sha256(&p.path().join("fmt.tar.gz"));
    let q = app(Project::new(), &url);
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_cuno"));
    cmd.args(["-q", "run", "--compiler", "msvc"])
        .current_dir(q.path().join("app"));
    let run = q.run_command_with(cmd, &[("TAR_READER_OPTIONS", "zip:hdrcharset=NOPE")]);
    assert_eq!(
        (run.code, run.stdout.trim()),
        (Some(0), "2"),
        "{}",
        run.stderr
    );
    let dir = q.home().join("sources/url").join(&sha[..16]);
    let mut id = dir.clone().into_os_string();
    id.push(".id");
    assert_eq!(std::fs::read_to_string(id).unwrap(), sha);
    let extracted = std::fs::metadata(dir.join("src/fmt.cpp"))
        .unwrap()
        .modified()
        .unwrap();
    assert!(
        extracted < later - std::time::Duration::from_secs(3600),
        "a future time was restored"
    );

    let upper = lock(&q).replace(&sha, &sha.to_ascii_uppercase());
    std::fs::write(q.path().join("app/Cuno.lock"), upper).unwrap();
    let run = cuno(&q, &["-q", "run", "--offline", "--compiler", "msvc"]);
    assert_eq!(
        (run.code, run.stdout.trim()),
        (Some(0), "2"),
        "{}",
        run.stderr
    );
}

/// Each way an archive cannot be had says so: a file that is not there,
/// no curl, two URLs for one name, `--locked` with no record or with a
/// record that is a path inside an archive, a URL-fetched package naming a
/// `file://` source, and a `url` cuno does not take.
///
/// Mutation: drop any one of these errors, or take a lock entry with a
/// `path` for the archive itself; this test fails.
#[test]
fn what_an_archive_dependency_cannot_be() {
    if !msvc() {
        return;
    }
    let p = Project::new();
    package(&p, "tgz", 2, false);
    tar(
        &p.path().join("tgz"),
        &["-czf", "../fmt.tar.gz", "Cuno.toml", "include", "src"],
    );
    let url = url_of(&p, "fmt.tar.gz");

    let q = app(Project::new(), &url_of(&p, "missing.zip"));
    let run = cuno(&q, &["build", "--compiler", "msvc"]);
    assert!(
        run.stderr.contains("could not fetch `fmt` from"),
        "{}",
        run.stderr
    );

    let q = app(Project::new(), &url);
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_cuno"));
    cmd.args(["build", "--compiler", "msvc"])
        .current_dir(q.path().join("app"));
    let run = q.run_command_with(cmd, &[("SystemRoot", ""), ("PATH", "")]);
    assert!(
        run.stderr.contains("cannot fetch `fmt` from") && run.stderr.contains("curl"),
        "{}",
        run.stderr
    );

    let refused = cuno(&q, &["build", "--locked", "--compiler", "msvc"]);
    assert!(
        refused
            .stderr
            .contains("Cuno.lock needs to be updated (`fmt` is not recorded as written)"),
        "{}",
        refused.stderr
    );
    assert_eq!(
        cuno(&q, &["-q", "build", "--compiler", "msvc"]).code,
        Some(0)
    );
    let with_path = lock(&q).replacen("\nsha256 = ", "\npath = \"x\"\nsha256 = ", 1);
    std::fs::write(q.path().join("app/Cuno.lock"), &with_path).unwrap();
    let refused = cuno(&q, &["build", "--locked", "--compiler", "msvc"]);
    assert!(
        refused.stderr.contains("`fmt` is not recorded as written"),
        "{}",
        refused.stderr
    );

    // Two URLs for one name.
    let other = url_of(&p, "other.tar.gz");
    std::fs::copy(p.path().join("fmt.tar.gz"), p.path().join("other.tar.gz")).unwrap();
    let r = Project::new()
        .file(
            "a/Cuno.toml",
            &format!("[package]\nname = \"a\"\nversion = \"0.1.0\"\n\n[lib]\nkind = \"header-only\"\n\n[dependencies]\nfmt = {{ url = \"{other}\" }}\n"),
        );
    let r = r.file(
        "app/Cuno.toml",
        &format!("[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\na = {{ path = \"../a\" }}\nfmt = {{ url = \"{url}\" }}\n"),
    )
    .file("app/src/main.cpp", "int main() {}\n");
    let run = cuno(&r, &["build", "--compiler", "msvc"]);
    assert!(
        run.stderr.contains(&format!(
            "two different `fmt` are needed: a needs url {other}, app needs url {url}"
        )) || run.stderr.contains(&format!(
            "two different `fmt` are needed: app needs url {url}, a needs url {other}"
        )),
        "{}",
        run.stderr
    );

    // A package fetched as an archive names a file:// source.
    let s = Project::new();
    package(&s, "zipped/fmt-1.0", 1, false);
    std::fs::write(
        s.path().join("zipped/fmt-1.0/Cuno.toml"),
        "[package]\nname = \"fmt\"\nversion = \"1.0.0\"\n\n[lib]\n\n[dependencies]\nlocal = { url = \"file:///C:/mirror/local.zip\" }\n",
    )
    .unwrap();
    tar(
        &s.path().join("zipped"),
        &["-a", "-cf", "../fmt.zip", "fmt-1.0"],
    );
    let s2 = app(Project::new(), &url_of(&s, "fmt.zip"));
    let run = cuno(&s2, &["build", "--compiler", "msvc"]);
    assert!(
        run.stderr.contains("which a fetched package may not name"),
        "{}",
        run.stderr
    );
}
