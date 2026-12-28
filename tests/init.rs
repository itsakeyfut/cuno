//! `cuno init`: what it writes for each kind of directory, what it refuses,
//! and the `.gitignore` it leaves. See docs/en/specs/commands.md, "`cuno
//! init [path]`".

mod support;

use std::path::Path;

use support::compilers::{Compiler, Language, require};
use support::{Project, Run};

const GITIGNORE: &str = "# What cuno makes, which is not edited by hand: the build's output, its\n\
                         # local settings, and the files it writes for editors, fmt, lint and\n\
                         # Visual Studio (cuno ide vs).\n\
                         target/\n.cuno/\ncompile_commands.json\n.clang-format\n.clang-tidy\n/*.sln\n";

/// The compiler a test builds with when what it tests does not depend on
/// the compiler: the host's own, MSVC on Windows, GCC on Linux and Apple Clang on macOS.
#[cfg(windows)]
const HOST: (&str, Compiler) = ("msvc", Compiler::Msvc);
#[cfg(target_os = "linux")]
const HOST: (&str, Compiler) = ("gcc", Compiler::Gcc);
#[cfg(target_os = "macos")]
const HOST: (&str, Compiler) = ("apple-clang", Compiler::AppleClang);

/// The static library `name` as the host's compilers name it.
fn static_library(name: &str) -> String {
    if cfg!(windows) {
        format!("{name}.lib")
    } else {
        format!("lib{name}.a")
    }
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// The files under `dir`, by their path from it with `/`, sorted; `.git`
/// left out.
fn files(dir: &Path) -> Vec<String> {
    fn walk(dir: &Path, from: &str, out: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name == ".git" {
                continue;
            }
            let relative = if from.is_empty() {
                name
            } else {
                format!("{from}/{name}")
            };
            if entry.file_type().unwrap().is_dir() {
                walk(&entry.path(), &relative, out);
            } else {
                out.push(relative);
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, "", &mut out);
    out.sort();
    out
}

/// `cuno init` with `args`, in `p`'s directory.
fn init(p: &Project, args: &[&str]) -> Run {
    let mut all = vec!["init"];
    all.extend_from_slice(args);
    p.cuno(&all)
}

/// A directory holding a C program in cuno's layout gets a `Cuno.toml`
/// that says C, and nothing else of the sample; it then builds and runs.
///
/// Mutation: decide C++ whatever the sources, or write the sample too;
/// this test fails.
#[test]
fn c_sources_in_place_get_a_c_manifest_that_builds() {
    if require(HOST.1, Language::C, "x.c", "x.exe").is_none() {
        return;
    }
    let p = Project::new()
        .file(
            "src/main.c",
            "int add(int, int);\nint main(void) { return add(1, 2) == 3 ? 0 : 1; }\n",
        )
        .file("src/add.c", "int add(int a, int b) { return a + b; }\n");
    let run = init(&p, &["--vcs", "none", "--name", "calc"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let manifest = read(&p.path().join("Cuno.toml"));
    assert!(manifest.contains("c-std = \"c17\"\n"), "{manifest}");
    assert_eq!(files(p.path()), ["Cuno.toml", "src/add.c", "src/main.c"]);
    let run = p.cuno(&["run", "--compiler", HOST.0]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
}

/// The language: C++ when any source in `src/` is C++, even beside C;
/// `--std` over what the sources say.
///
/// Mutation: call mixed sources C, or let the sources decide over
/// `--std`; this test fails.
#[test]
fn the_language_comes_from_the_sources_unless_given() {
    let mixed = || {
        Project::new()
            // An entry in src/bin/, which is one whatever the language.
            .file("src/bin/app.cpp", "int main() { return 0; }\n")
            .file("src/more.c", "int more(void) { return 0; }\n")
    };
    for (args, lang, standard) in [
        (&[][..], "c++", "c++20"),
        (&["--std", "c17"][..], "c", "c17"),
        (&["--std", "c11"][..], "c", "c11"),
    ] {
        let p = mixed();
        let mut all = vec!["--vcs", "none", "--name", "app"];
        all.extend_from_slice(args);
        let run = init(&p, &all);
        assert_eq!(run.code, Some(0), "{args:?}: {}", run.stderr);
        let manifest = read(&p.path().join("Cuno.toml"));
        assert!(
            manifest.contains(&format!(
                "{} = \"{standard}\"\n",
                if lang == "c" { "c-std" } else { "cxx-std" }
            )),
            "{args:?}: {manifest}"
        );
    }
}

/// `--std` with a C and a C++ standard writes both keys, C++'s first:
/// over sources, the manifest alone, and in an empty directory, the sample
/// of C++ calling C that `cuno new` writes (`commands.md`, "`cuno init
/// [path]`").
///
/// Mutation: write only the key of the package's language, or give the
/// empty directory the C++ sample; this test fails.
#[test]
fn a_c_and_a_cxx_standard_are_both_written() {
    let both = "cxx-std = \"c++20\"\nc-std = \"c17\"\n\n[build]\nhardening = \"standard\"\n";
    let p = Project::new()
        .file("src/bin/app.cpp", "int main() { return 0; }\n")
        .file("src/more.c", "int more(void) { return 0; }\n");
    let run = init(
        &p,
        &["--vcs", "none", "--name", "app", "--std", "c17,c++20"],
    );
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let manifest = read(&p.path().join("Cuno.toml"));
    assert!(manifest.ends_with(both), "{manifest}");
    assert_eq!(
        files(p.path()),
        ["Cuno.toml", "src/bin/app.cpp", "src/more.c"]
    );

    let p = Project::new();
    let run = init(
        &p,
        &["--vcs", "none", "--name", "app", "--std", "c++20,c17"],
    );
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let manifest = read(&p.path().join("Cuno.toml"));
    assert!(manifest.ends_with(both), "{manifest}");
    assert_eq!(
        files(p.path()),
        ["Cuno.toml", "src/calc.c", "src/calc.h", "src/main.cpp"]
    );
}

/// Programs in `src/bin/` alone are entry files too: the package is made
/// and builds. A capitalised `Src/` is `src/` on Windows, as for the build;
/// elsewhere it is another directory, and only `src/bin/` is tried.
///
/// Mutation: require `src/main.*`, or tell `src/` apart by its spelling;
/// this test fails.
#[test]
fn programs_in_src_bin_or_a_capitalised_src_are_enough() {
    if require(HOST.1, Language::Cxx, "x.cpp", "x.exe").is_none() {
        return;
    }
    let entries = [
        "src/bin/tool.cpp",
        #[cfg(windows)]
        "Src/main.cpp",
    ];
    for entry in entries {
        let p = Project::new().file(entry, "int main() { return 0; }\n");
        let run = init(&p, &["--vcs", "none", "--name", "tools"]);
        assert_eq!(run.code, Some(0), "{entry}: {}", run.stderr);
        assert!(read(&p.path().join("Cuno.toml")).contains("cxx-std = \"c++20\"\n"));
        let run = p.cuno(&["build", "--compiler", HOST.0]);
        assert_eq!(run.code, Some(0), "{entry}: {}", run.stderr);
    }
}

/// A directory with no sources gets `cuno new`'s sample; sources in
/// `target/`, in a hidden directory or in another package do not count.
///
/// Mutations:
/// - write only `Cuno.toml` there
/// - look in `target/`
/// - look in a hidden directory
/// - look in another package
///
/// Each of these makes this test fail.
#[test]
fn a_directory_with_no_sources_of_its_own_gets_the_sample() {
    let p = Project::new()
        .file("target/old.cpp", "")
        .file(".vscode/x.cpp", "")
        .file(
            "vendor/Cuno.toml",
            "[package]\nname = \"v\"\nversion = \"0.1.0\"\n",
        )
        .file("vendor/src/main.cpp", "");
    let run = init(&p, &["--vcs", "none", "--name", "app"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(
        run.stderr.contains("Created `app` package"),
        "{}",
        run.stderr
    );
    for sample in ["src/calc.cpp", "src/calc.h", "src/main.cpp"] {
        assert!(p.path().join(sample).is_file(), "{sample}");
    }
}

/// Inside `src/` init sees what the build sees: a source in a hidden
/// directory there counts, so the sample is not written beside it and the
/// missing entry file is the error. Outside `src/`, the top-level `target/`
/// is not looked in, in any case Windows takes for it, nor is a link; a
/// `target` deeper down is an ordinary directory (`docs/en/specs/commands.md`,
/// "`cuno init [path]`").
///
/// Mutations:
/// - look in `src/` by a walk that skips hidden directories
/// - compare `target` as written
/// - skip `target` at any depth
/// - follow links outside `src/`
///
/// Each of these makes this test fail.
#[test]
fn inside_src_init_sees_what_the_build_sees() {
    let hidden = Project::new().file("src/.gen/helper.c", "");
    let run = init(&hidden, &["--vcs", "none", "--name", "app"]);
    assert_eq!(run.code, Some(2), "{}", run.stderr);
    assert!(
        run.stderr
            .starts_with("error: src/ has no executable to build"),
        "{}",
        run.stderr
    );
    assert_eq!(files(hidden.path()), ["src/.gen/helper.c"]);

    // `Target/` is the output directory where names compare without case
    // (Windows), `target/` elsewhere: what is in it is not the package's,
    // so the directory has no sources and gets the sample.
    let target = Project::new().file(
        if cfg!(windows) {
            "Target/gen/old.cpp"
        } else {
            "target/gen/old.cpp"
        },
        "",
    );
    let run = init(&target, &["--vcs", "none", "--name", "app"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(target.path().join("src/main.cpp").is_file());

    let nested = Project::new().file("docs/target/x.cpp", "");
    let run = init(&nested, &["--vcs", "none", "--name", "app"]);
    assert_eq!(run.code, Some(2), "{}", run.stderr);
    assert!(
        run.stderr
            .starts_with("error: sources found outside src/: docs/target/x.cpp"),
        "{}",
        run.stderr
    );

    // A link outside `src/` leads somewhere that is not the package's.
    let outside = Project::new().file("x.cpp", "");
    let linked = Project::new();
    #[cfg(windows)]
    {
        let made = std::process::Command::new("cmd")
            .arg("/c")
            .arg("mklink")
            .arg("/J")
            .arg(linked.path().join("lib"))
            .arg(outside.path())
            .output()
            .unwrap();
        assert!(made.status.success(), "{made:?}");
    }
    #[cfg(not(windows))]
    std::os::unix::fs::symlink(outside.path(), linked.path().join("lib")).unwrap();
    let run = init(&linked, &["--vcs", "none", "--name", "app"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(linked.path().join("src/main.cpp").is_file());
}

/// What makes `dir` unreadable to this account, and what undoes it: a
/// denial by `icacls` on Windows, mode 000 elsewhere.
fn closer(dir: &Path) -> (impl Fn() + '_, impl Fn() + '_) {
    #[cfg(windows)]
    {
        let user = std::env::var("USERNAME").unwrap();
        let icacls = move |args: &[String]| {
            let out = std::process::Command::new("icacls")
                .arg(dir)
                .args(args)
                .output()
                .unwrap();
            assert!(out.status.success(), "{out:?}");
        };
        let deny = format!("{user}:(RX)");
        let icacls2 = icacls;
        (
            move || icacls(&["/deny".to_owned(), deny.clone()]),
            move || icacls2(&["/remove:d".to_owned(), user.clone()]),
        )
    }
    #[cfg(not(windows))]
    {
        use std::os::unix::fs::PermissionsExt;
        let set = move |mode: u32| {
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(mode)).unwrap()
        };
        (move || set(0o000), move || set(0o755))
    }
}

/// As in the build, `src/` with its own `Cuno.toml`, or a directory in
/// `src/` that cannot be read, stops init before anything is written, ahead
/// of other mistakes such as a standard of another language
/// (`docs/en/specs/commands.md`, "`cuno init [path]`").
///
/// Mutation: check `src/` for a manifest only when it holds sources, or
/// skip a directory that cannot be read; this test fails.
#[test]
fn src_that_the_build_would_refuse_stops_init() {
    let package = Project::new().file("src/Cuno.toml", "");
    let run = init(
        &package,
        &["--vcs", "none", "--name", "app", "--std", "c++20"],
    );
    assert_eq!(run.code, Some(3), "{}", run.stderr);
    assert!(
        run.stderr
            .starts_with("error: src/ has its own Cuno.toml, which would make it another package"),
        "{}",
        run.stderr
    );
    assert_eq!(files(package.path()), ["src/Cuno.toml"]);

    let closed = Project::new().file("src/d/o.c", "");
    let dir = closed.path().join("src/d");
    let (close, open) = closer(&dir);
    close();
    // An account that may read past a denial (an administrator with the
    // backup privilege, as CI runners are, or root) cannot make it
    // unreadable: this half then proves nothing, and says so rather than
    // failing.
    if std::fs::read_dir(&dir).is_ok() {
        open();
        eprintln!("skipped: {} stays readable to this account", dir.display());
        return;
    }
    let run = init(&closed, &["--vcs", "none", "--name", "app"]);
    open();
    assert_eq!(run.code, Some(3), "{}", run.stderr);
    assert!(
        run.stderr.starts_with("error: cannot read src"),
        "{}",
        run.stderr
    );
    assert!(!closed.path().join("Cuno.toml").exists());
}

/// The path given is the directory made into a package, named after it.
///
/// Mutation: make the current directory the package, or name it otherwise;
/// this test fails.
#[test]
fn the_path_given_is_the_package_and_names_it() {
    let p = Project::new();
    std::fs::create_dir(p.path().join("calc")).unwrap();
    let run = init(&p, &["calc", "--vcs", "none"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(!p.path().join("Cuno.toml").exists());
    let manifest = read(&p.path().join("calc").join("Cuno.toml"));
    assert!(manifest.contains("name = \"calc\"\n"), "{manifest}");
    assert!(
        run.stderr.contains("Created `calc` package"),
        "{}",
        run.stderr
    );
}

/// Outside a repository, `git init` makes one and the `.gitignore` is
/// cuno's; inside one, there is no `git init`, and the `.gitignore` is
/// made all the same.
///
/// Mutation: run anything but `git init`, or take the directory as outside
/// the repository it is in; this test fails.
#[test]
fn git_is_initialised_only_outside_a_repository() {
    let p = Project::new();
    let run = init(&p, &["--name", "app"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(p.path().join(".git").is_dir());
    assert_eq!(read(&p.path().join(".gitignore")), GITIGNORE);

    let p = Project::new();
    std::fs::create_dir(p.path().join(".git")).unwrap();
    std::fs::create_dir(p.path().join("sub")).unwrap();
    let run = init(&p, &["sub", "--name", "app"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(!p.path().join("sub").join(".git").exists());
    assert_eq!(read(&p.path().join("sub").join(".gitignore")), GITIGNORE);
}

/// A `GIT_DIR` inherited from a git hook does not redirect `git init`: the
/// directory gets its own repository and the other is left alone
/// (`commands.md`, "`cuno new <path>`").
///
/// Mutation: in `init`, start `git init` with the process environment
/// again; this test fails.
#[test]
fn git_init_ignores_an_inherited_git_dir() {
    let p = Project::new();
    std::fs::create_dir(p.path().join("other")).unwrap();
    let other = init(&p, &["other", "--name", "other"]);
    assert_eq!(other.code, Some(0), "{}", other.stderr);
    let other_git = p.path().join("other").join(".git");
    let config = std::fs::read(other_git.join("config")).unwrap();
    std::fs::create_dir(p.path().join("pkg")).unwrap();
    let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_cuno"));
    cmd.args(["init", "pkg", "--name", "app"])
        .current_dir(p.path());
    let run = p.run_command_with(cmd, &[("GIT_DIR", other_git.to_str().unwrap())]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(p.path().join("pkg").join(".git").is_dir(), "{}", run.stderr);
    assert_eq!(std::fs::read(other_git.join("config")).unwrap(), config);
}

/// Every refusal is exit code 2 with the spec's message and help, and
/// writes nothing.
///
/// Mutation: write anything before refusing (`Cuno.toml` before the
/// `.gitignore` is found unusable, or the sample before a file there is
/// found), stop naming at 5 sources, or change a message; this test
/// fails.
#[test]
fn every_refusal_writes_nothing() {
    // The files the directory holds, the arguments, the error, and its help.
    type Case<'a> = (&'a [(&'a str, &'a [u8])], &'a [&'a str], &'a str, &'a str);
    let cases: [Case; 10] = [
        (
            &[("main.cpp", b""), ("lib/util.cpp", b"")],
            &[],
            "error: sources found outside src/: lib/util.cpp, main.cpp\n",
            "help: move them under src/, with the program's main in src/main.cpp (or src/main.c)\n",
        ),
        (
            &[
                ("a1.c", b""),
                ("a2.c", b""),
                ("a3.c", b""),
                ("a4.c", b""),
                ("a5.c", b""),
                ("a6.c", b""),
                ("a7.c", b""),
            ],
            &[],
            "error: sources found outside src/: a1.c, a2.c, a3.c, a4.c, a5.c and 2 more\n",
            "help: move them under src/, with the program's main in src/main.cpp (or src/main.c)\n",
        ),
        (
            &[("src/a.cpp", b"")],
            &[],
            "error: src/ has no executable to build\n",
            "help: put the program's main in src/main.cpp (or src/main.c), or each program in src/bin/\n",
        ),
        (
            &[("src/calc.h", b"// mine\n")],
            &[],
            "error: src/calc.h already exists\n",
            "help: cuno init writes no file that is there; move it aside, or add Cuno.toml by hand\n",
        ),
        (
            &[("src", b"not a directory")],
            &[],
            "error: src already exists\n",
            "help: cuno init writes no file that is there; move it aside, or add Cuno.toml by hand\n",
        ),
        (
            &[("Cuno.toml", b"# mine\n")],
            &[],
            "error: `.` already has a Cuno.toml\n",
            "",
        ),
        (
            &[(".gitignore/x", b"")],
            &["--vcs", "git"],
            "error: cannot add to .gitignore: it is not a file\n",
            "help: make it a text file in UTF-8, or use --vcs none\n",
        ),
        (
            &[(".gitignore", b"\xff\xfet\x00")],
            &["--vcs", "git"],
            "error: cannot add to .gitignore: stream did not contain valid UTF-8\n",
            "help: make it a text file in UTF-8, or use --vcs none\n",
        ),
        (
            &[],
            &["--name", "1app"],
            "error: `1app` is not a valid package name\n",
            "help: a package name starts with a letter and has only letters, digits, - and _\n",
        ),
        (
            &[],
            &["--name", "con"],
            "error: `con` is a reserved name on Windows\n",
            "help: choose another name\n",
        ),
    ];
    for (held, args, error, help) in cases {
        let p = Project::new();
        for (path, bytes) in held {
            let full = p.path().join(path);
            std::fs::create_dir_all(full.parent().unwrap()).unwrap();
            std::fs::write(&full, bytes).unwrap();
        }
        let before = files(p.path());
        // No version control and the name `app`, unless the case says.
        let mut all = Vec::new();
        if !args.contains(&"--vcs") {
            all.extend(["--vcs", "none"]);
        }
        if !args.contains(&"--name") {
            all.extend(["--name", "app"]);
        }
        all.extend_from_slice(args);
        let run = init(&p, &all);
        assert_eq!(run.code, Some(2), "{error}{}", run.stderr);
        assert_eq!(run.stderr, format!("{error}{help}"), "{error}");
        assert_eq!(files(p.path()), before, "{error}");
        assert!(!p.path().join(".git").exists(), "{error}");
    }

    let p = Project::new().file("notes.txt", "");
    let run = init(&p, &["notes.txt"]);
    assert_eq!(run.code, Some(2), "{}", run.stderr);
    assert_eq!(run.stderr, "error: `notes.txt` is not a directory\n");
    let run = init(&p, &["nowhere"]);
    assert_eq!(run.code, Some(2), "{}", run.stderr);
    assert_eq!(
        run.stderr,
        "error: `nowhere` does not exist\nhelp: use cuno new to create a package in a new directory\n"
    );
    // A name from the directory says how to give one.
    std::fs::create_dir(p.path().join("my proj")).unwrap();
    let run = init(&p, &["my proj", "--vcs", "none"]);
    assert_eq!(run.code, Some(2), "{}", run.stderr);
    assert!(
        run.stderr.ends_with("help: name the package with --name\n"),
        "{}",
        run.stderr
    );
    assert!(!p.path().join("my proj").join("Cuno.toml").exists());
}

/// What the build itself refuses about `src/` is refused here, before
/// anything is written: two executables of one name.
///
/// Mutation: let the build's other refusals through; this test fails.
#[test]
fn the_builds_own_refusals_stop_it() {
    let p = Project::new()
        .file("src/main.cpp", "int main() { return 0; }\n")
        .file("src/bin/app.cpp", "int main() { return 0; }\n");
    let before = files(p.path());
    let run = init(&p, &["--vcs", "none", "--name", "app"]);
    assert_ne!(run.code, Some(0), "{}", run.stderr);
    assert!(run.stderr.starts_with("error: "), "{}", run.stderr);
    assert_eq!(files(p.path()), before);
}

/// An existing `.gitignore` keeps its lines, CRLF endings and all, and
/// gains only cuno's lines it lacked, in its own line ending; one that has
/// them all, spaces around them or not, is left as it is.
///
/// Mutations:
/// - write the template over it
/// - add every line
/// - add them with LF
/// - compare lines with their spaces
///
/// Each of these makes this test fail.
#[test]
fn an_existing_gitignore_gains_only_the_missing_lines() {
    let p = Project::new()
        .file(".gitignore", "build/\r\ntarget/")
        .file("src/main.cpp", "int main() { return 0; }\n");
    std::fs::create_dir(p.path().join(".git")).unwrap();
    let run = init(&p, &["--name", "app"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(
        read(&p.path().join(".gitignore")),
        "build/\r\ntarget/\r\n.cuno/\r\ncompile_commands.json\r\n.clang-format\r\n.clang-tidy\r\n/*.sln\r\n"
    );

    // No newline at its end, which nothing should add when nothing is missing.
    let complete = "target/  \n.cuno/\ncompile_commands.json\n.clang-format\n.clang-tidy\n/*.sln";
    let p = Project::new()
        .file(".gitignore", complete)
        .file("src/main.cpp", "int main() { return 0; }\n");
    std::fs::create_dir(p.path().join(".git")).unwrap();
    let run = init(&p, &["--name", "app"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(read(&p.path().join(".gitignore")), complete);
}

/// With `--lib`: an empty directory in a repository gets the library
/// package `cuno new --lib` makes and cuno's `.gitignore`; one holding
/// library sources in `src/`, with no executable, gets only a `Cuno.toml`
/// with `[lib]` and builds its library; one with an entry file beside them
/// is a library with an executable; one whose `src/` holds only an entry
/// file is refused as the build refuses a static library with no source,
/// and one with sources only outside `src/` as without `--lib`, each
/// writing nothing. (The build is checked with MSVC alone: which compiler
/// builds the library is the build's own tests' concern.)
///
/// Mutations:
/// - drop `--lib` in `cuno init`
/// - still require an executable
/// - refuse an entry file beside the library
/// - skip the `.gitignore` with `--lib`
/// - write the sample beside sources outside `src/`
///
/// Each of these makes this test fail.
#[test]
fn lib_makes_a_library_package_or_a_manifest_for_one() {
    if require(HOST.1, Language::C, "x.c", "x.exe").is_none() {
        return;
    }
    // A repository already: the `.gitignore` is made without `git init`.
    let empty = Project::new().file(".git/HEAD", "");
    let run = init(&empty, &["--lib", "--name", "calc"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(
        files(empty.path()),
        [
            ".gitignore",
            "Cuno.toml",
            "include/calc/calc.h",
            "src/calc.cpp",
            "tests/calc.cpp"
        ]
    );

    let sources = Project::new().file("src/add.c", "int add(int a, int b) { return a + b; }\n");
    let run = init(&sources, &["--lib", "--vcs", "none", "--name", "calc"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(files(sources.path()), ["Cuno.toml", "src/add.c"]);
    let manifest = read(&sources.path().join("Cuno.toml"));
    assert!(
        manifest.ends_with("\n[lib]\nkind = \"static\"\n\n[build]\nhardening = \"standard\"\n"),
        "{manifest}"
    );
    let build = sources.cuno(&["-q", "build", "--compiler", HOST.0]);
    assert_eq!(build.code, Some(0), "{}", build.stderr);
    assert!(
        sources
            .path()
            .join("target/debug/lib")
            .join(static_library("calc"))
            .is_file()
    );

    let both = Project::new()
        .file("src/add.c", "int add(int a, int b) { return a + b; }\n")
        .file(
            "src/main.c",
            "int add(int, int);\nint main(void) { return add(1, 2) == 3 ? 0 : 1; }\n",
        );
    let run = init(&both, &["--lib", "--vcs", "none", "--name", "calc"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let run = both.cuno(&["-q", "run", "--compiler", HOST.0]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(
        both.path()
            .join("target/debug/lib")
            .join(static_library("calc"))
            .is_file()
    );

    let outside = Project::new().file("lib/a.c", "int a(void) { return 0; }\n");
    let run = init(&outside, &["--lib", "--vcs", "none", "--name", "calc"]);
    assert_eq!(run.code, Some(2), "{}", run.stderr);
    assert!(
        run.stderr.contains("sources found outside src/: lib/a.c"),
        "{}",
        run.stderr
    );
    assert_eq!(files(outside.path()), ["lib/a.c"]);

    let entry = Project::new().file("src/main.c", "int main(void) { return 0; }\n");
    let run = init(&entry, &["--lib", "--vcs", "none", "--name", "calc"]);
    assert_eq!(run.code, Some(3), "{}", run.stderr);
    assert!(
        run.stderr.contains("the package body has no source"),
        "{}",
        run.stderr
    );
    assert_eq!(files(entry.path()), ["src/main.c"]);
}

/// `--std` decides the package of an empty directory, whose sample cuno
/// writes, and of a library, as it does where there are sources.
///
/// Mutation: let an empty directory or `--lib` take the default standard
/// whatever `--std` says; this test fails.
#[test]
fn std_decides_an_empty_directory_and_a_library() {
    for (args, written, sample) in [
        (
            &["--std", "c++17"][..],
            "cxx-std = \"c++17\"\n",
            "src/main.cpp",
        ),
        (&["--lib", "--std", "c11"][..], "c-std = \"c11\"\n", ".c"),
    ] {
        let p = Project::new();
        let mut all = vec!["--vcs", "none", "--name", "app"];
        all.extend_from_slice(args);
        let run = init(&p, &all);
        assert_eq!(run.code, Some(0), "{args:?}: {}", run.stderr);
        let manifest = read(&p.path().join("Cuno.toml"));
        assert!(manifest.contains(written), "{args:?}: {manifest}");
        let made = files(p.path());
        assert!(
            made.iter().any(|f| f.ends_with(sample)),
            "{args:?}: {made:?}"
        );
    }
}

/// A hand-written `.clang-format` taken in formats as the file did: code
/// clang-format laid out with it passes `cuno fmt --check`, and the file is
/// now cuno's (`docs/en/specs/commands.md`, "`cuno init [path]`").
///
/// Mutation: drop a key while taking it in, or keep the hand-written
/// file; this test fails.
#[test]
fn a_hand_written_clang_format_is_taken_in() {
    let Some(clang_format) = support::compilers::require_llvm_tool("clang-format") else {
        return;
    };
    let style = "BasedOnStyle: Google\nIndentWidth: 3\nBreakBeforeBraces: Custom\nBraceWrapping:\n  AfterFunction: true\n";
    let p = Project::new().file(".clang-format", style).file(
        "src/main.cpp",
        "int value(int a){if(a){return 1;}return 2;}\nint main(){return value(0);}\n",
    );
    // Laid out by clang-format with the hand-written file.
    let laid = std::process::Command::new(&clang_format)
        .args(["-i", "src/main.cpp"])
        .current_dir(p.path())
        .status()
        .unwrap();
    assert!(laid.success());
    let run = init(&p, &[]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(
        run.stderr.contains("Imported .clang-format into [fmt]"),
        "{}",
        run.stderr
    );
    let manifest = read(&p.path().join("Cuno.toml"));
    assert!(manifest.contains("\n\n[fmt]\n"), "{manifest}");
    let written = read(&p.path().join(".clang-format"));
    assert!(written.starts_with("# Generated by cuno"), "{written}");
    let check = p.cuno(&["fmt", "--check"]);
    assert_eq!(check.code, Some(0), "{}", check.stderr);
}

/// A hand-written `.clang-tidy` taken in analyses as the file did: a
/// check's option reaches clang-tidy, and a key `[lint]` has not is named
/// (`docs/en/specs/commands.md`, "`cuno init [path]`").
///
/// Mutation: drop `CheckOptions` while taking it in; this test fails.
#[test]
fn a_hand_written_clang_tidy_is_taken_in() {
    if require(HOST.1, Language::Cxx, "x.cpp", "x.exe").is_none()
        || support::compilers::require_llvm_tool("clang-tidy").is_none()
    {
        return;
    }
    let p = Project::new()
        .file(
            ".clang-tidy",
            "Checks: '-*,readability-function-size'\nCheckOptions:\n  - key: readability-function-size.StatementThreshold\n    value: '2'\nHeaderFilterRegex: '.*'\n",
        )
        .file(
            "src/main.cpp",
            "int main() {\n    int a = 1;\n    int b = 2;\n    int c = 3;\n    return a + b + c;\n}\n",
        );
    let run = init(&p, &[]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(
        run.stderr.contains("Imported .clang-tidy into [lint]"),
        "{}",
        run.stderr
    );
    assert!(
        run.stderr
            .contains("`HeaderFilterRegex` in .clang-tidy is not taken in"),
        "{}",
        run.stderr
    );
    let lint = p.cuno(&["lint", "--compiler", HOST.0]);
    assert!(
        lint.stderr.contains("readability-function-size"),
        "{}",
        lint.stderr
    );
}

/// A hand-written `.clang-format` that is not YAML stops `cuno init` with
/// exit code 3, and nothing is written (`docs/en/specs/commands.md`,
/// "`cuno init [path]`").
///
/// Mutation: write Cuno.toml before reading the file; this test fails.
#[test]
fn an_unreadable_clang_format_writes_nothing() {
    let p = Project::new()
        .file(".clang-format", "BasedOnStyle: [Google\n")
        .file("src/main.cpp", "int main() {}\n");
    let run = init(&p, &[]);
    assert_eq!(run.code, Some(3), "{}", run.stderr);
    assert!(
        run.stderr.contains("cannot take .clang-format in"),
        "{}",
        run.stderr
    );
    assert!(!p.path().join("Cuno.toml").exists());
    assert!(
        run.stderr
            .contains("help: correct .clang-format, or move it aside"),
        "{}",
        run.stderr
    );
}

/// A hand-written `.clang-tidy` that is not UTF-8 (what PowerShell's `>`
/// writes) stops `cuno init` too, rather than being passed over and left
/// for editors to read (`docs/en/specs/commands.md`, "`cuno init [path]`").
///
/// Mutation: pass over a file that cannot be read as text; this test
/// fails.
#[test]
fn a_clang_tidy_not_in_utf8_writes_nothing() {
    let p = Project::new().file("src/main.cpp", "int main() {}\n");
    let utf16: Vec<u8> = "\u{feff}Checks: 'misc-*'\n"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    std::fs::write(p.path().join(".clang-tidy"), utf16).unwrap();
    let run = init(&p, &[]);
    assert_eq!(run.code, Some(3), "{}", run.stderr);
    assert!(
        run.stderr
            .contains("cannot take .clang-tidy in: it is not UTF-8 text"),
        "{}",
        run.stderr
    );
    assert!(!p.path().join("Cuno.toml").exists());
}
