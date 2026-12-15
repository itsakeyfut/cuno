//! Every build option taken through the same life: a first build, a build
//! with nothing changed, a build after one change, and `cuno clean`
//! (`docs/en/specs/build.md`, "Deciding what changed" and "Output
//! directory"). Each option is a row of [`rows!`], and each row a test of
//! its own, so they run in parallel and adding an option is one entry.
//!
//! What a build ran is read from `-v`, as a user sees it: each step's
//! ``Running `...` `` line, named by [`ran`].
//!
//! It runs on one compiler per host, the host's own: the life of a build is
//! what is tested here, not the compilers, which `tests/incremental.rs` and
//! `tests/examples.rs` cover.

mod support;

use std::path::Path;

use support::compilers::{Compiler, Language, require};
use support::{Project, Run};

#[cfg(windows)]
const HOST: (&str, Compiler) = ("msvc", Compiler::Msvc);
#[cfg(target_os = "linux")]
const HOST: (&str, Compiler) = ("gcc", Compiler::Gcc);
#[cfg(target_os = "macos")]
const HOST: (&str, Compiler) = ("apple-clang", Compiler::AppleClang);

/// One build option's life.
struct Row {
    /// The project.
    project: fn() -> Project,
    /// What every build passes after `-v build --compiler <host>`.
    args: &'static [&'static str],
    /// The program run after each build, from the project's root, without
    /// its suffix.
    program: &'static str,
    /// What the first build runs, as [`ran`] names it, sorted.
    builds: &'static [&'static str],
    /// What it prints after the first build.
    first: &'static str,
    /// The one change made before the third build.
    change: fn(&Project),
    /// What the third build runs, as [`ran`] names it, sorted.
    reruns: &'static [&'static str],
    /// What the program prints after it.
    after: &'static str,
}

/// The steps the `-v` output of `run` shows, each named by what it is:
/// `c:<source stem>` for a compile (`c:unity` for a unity batch), `pch`
/// for making the precompiled header, `ar` for an archive, `rule` for a
/// custom rule and `link` for a link. Sorted.
fn ran(run: &Run) -> Vec<String> {
    let mut steps: Vec<String> = (run.stderr.lines())
        .filter_map(|line| line.split_once("Running `").map(|(_, rest)| rest))
        .map(|line| {
            // The program comes first, quoted when its path has a space.
            let (program, rest) = match line.strip_prefix('"') {
                Some(quoted) => quoted.split_once('"').unwrap_or((quoted, "")),
                None => line.split_once(' ').unwrap_or((line, "")),
            };
            let args: Vec<&str> = (rest.split(' '))
                .map(|a| a.trim_matches(['"', '`']))
                .collect();
            let program = Path::new(program)
                .file_stem()
                .map(|s| s.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            let makes_pch = args.iter().any(|a| {
                a.starts_with("/Yc")
                    || *a == "c++-header"
                    || *a == "c-header"
                    || a.ends_with(".gch")
            });
            if makes_pch {
                return "pch".to_owned();
            }
            if program == "tool" {
                return "rule".to_owned();
            }
            if ["lib", "ar"].contains(&program.as_str()) {
                return "ar".to_owned();
            }
            if !args.iter().any(|a| *a == "/c" || *a == "-c") {
                return "link".to_owned();
            }
            let source = args
                .iter()
                .map(Path::new)
                .find(|a| {
                    a.extension()
                        .is_some_and(|e| ["c", "cpp", "cc"].contains(&&*e.to_string_lossy()))
                })
                .unwrap_or_else(|| panic!("no source in `{line}`"));
            let unity = source.components().any(|c| c.as_os_str() == "unity");
            if unity {
                "c:unity".to_owned()
            } else {
                format!("c:{}", source.file_stem().unwrap().to_string_lossy())
            }
        })
        .collect();
    steps.sort();
    steps
}

/// `row`'s life on the host's compiler, if it is here.
///
/// Mutation: never rerun a step whose input changed, rerun every step, or
/// claim the output directory without marking it; every row fails. Leave a
/// source out of every unity batch; the unity row fails. Leave a member
/// out of the workspace; the workspace row fails.
fn live(row: &Row) {
    let (name, compiler) = HOST;
    if require(compiler, Language::C, "x.c", "x.exe").is_none() {
        return;
    }
    let project = (row.project)();
    let build = |stage: &str| {
        let args = [&["-v", "build", "--compiler", name][..], row.args].concat();
        let run = project.cuno(&args);
        assert_eq!(run.code, Some(0), "{stage}: {}", run.stderr);
        run
    };
    let printed = |stage: &str| {
        let program =
            project
                .path()
                .join(format!("{}{}", row.program, std::env::consts::EXE_SUFFIX));
        let run = project.run(&program, &[]);
        assert_eq!(run.code, Some(0), "{stage}: {}", run.stderr);
        run.stdout.replace("\r\n", "\n")
    };

    let first = build("first build");
    assert_eq!(ran(&first), row.builds, "first build:\n{}", first.stderr);
    assert_eq!(printed("first build"), row.first);

    let again = build("nothing changed");
    assert_eq!(
        ran(&again),
        Vec::<String>::new(),
        "nothing changed:\n{}",
        again.stderr
    );
    assert!(
        !again.stderr.contains("Compiling"),
        "nothing changed:\n{}",
        again.stderr
    );

    (row.change)(&project);
    let changed = build("one change");
    assert_eq!(ran(&changed), row.reruns, "one change:\n{}", changed.stderr);
    assert_eq!(printed("one change"), row.after);

    let clean = project.cuno(&["clean"]);
    assert_eq!(clean.code, Some(0), "cuno clean: {}", clean.stderr);
    assert!(
        !project.path().join("target").exists(),
        "cuno clean left the output directory: {}",
        clean.stderr
    );
}

fn write(project: &Project, path: &str, text: &str) {
    std::fs::write(project.path().join(path), text).unwrap();
}

fn remove(project: &Project, path: &str) {
    std::fs::remove_file(project.path().join(path)).unwrap();
}

/// A package `app` printing `one()` and `two()`, with `extra` after its
/// `[package]`.
fn package(extra: &str) -> Project {
    Project::new()
        .file(
            "Cuno.toml",
            &format!("[package]\nname = \"app\"\nversion = \"0.1.0\"\n{extra}"),
        )
        .file(
            "src/main.cpp",
            "#include <cstdio>\nint one();\nint two();\n\
             int main() { std::printf(\"%d %d\\n\", one(), two()); }\n",
        )
        .file("src/one.cpp", "int one() { return 1; }\n")
        .file("src/two.cpp", "int two() { return 2; }\n")
}

fn plain() -> Project {
    package("")
}

fn unity() -> Project {
    package("\n[build]\nunity = true\n")
}

/// `one()` returns what the precompiled header defines.
fn pch() -> Project {
    package("\n[build]\nprecompiled-header = \"src/pch.h\"\n")
        .file("src/pch.h", "#pragma once\n#define BASE 1\n")
        .file("src/one.cpp", "int one() { return BASE; }\n")
}

/// A workspace of `app` and `tool`, whose `work()` is in a source of its
/// own.
fn workspace() -> Project {
    let member = |name: &str| format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\n");
    let app = package("");
    let files = ["Cuno.toml", "src/main.cpp", "src/one.cpp", "src/two.cpp"];
    let mut ws = Project::new()
        .file("Cuno.toml", "[workspace]\nmembers = [\"app\", \"tool\"]\n")
        .file("tool/Cuno.toml", &member("tool"))
        .file(
            "tool/src/main.cpp",
            "#include <cstdio>\nint work();\nint main() { std::printf(\"%d\\n\", work()); }\n",
        )
        .file("tool/src/work.cpp", "int work() { return 5; }\n");
    for file in files {
        let text = std::fs::read_to_string(app.path().join(file)).unwrap();
        ws = ws.file(&format!("app/{file}"), &text);
    }
    ws
}

/// A profile `fast` that defines `FAST`, which `one()` returns.
fn profile() -> Project {
    package(
        "\n[profile.fast]\ninherits = \"dev\"\n\n[profile.fast.build]\ndefines = [\"FAST=3\"]\n",
    )
    .file("src/one.cpp", "int one() { return FAST; }\n")
}

/// A rule that copies `data/gen.txt` to two outputs, the source `gen.cpp`
/// and the header `gen.h` it includes, which holds `two()`.
fn rule() -> Project {
    let p = package(
        "\n[[build.rule]]\ninputs = [\"data/*.txt\"]\n\
         command = [\"tools/tool.exe\", \"two\", \"{in}\", \"{gendir}/{stem}.cpp\", \"{gendir}/{stem}.h\"]\n\
         outputs = [\"{stem}.cpp\", \"{stem}.h\"]\n",
    )
    .file("data/gen.txt", &generated(4));
    remove(&p, "src/two.cpp");
    std::fs::create_dir_all(p.path().join("tools")).unwrap();
    support::put_executable(
        &p.path().join("tools/tool.exe"),
        support::tool::built(HOST.0),
    );
    p
}

/// What the rule copies: as `gen.cpp` it includes itself as `gen.h`,
/// which defines `two()` returning `n`.
fn generated(n: u32) -> String {
    format!(
        "#ifndef GEN_ONCE\n#define GEN_ONCE\n#include \"gen.h\"\n#else\n\
         int two() {{ return {n}; }}\n#endif\n"
    )
}

/// A static library `lib`, a path dependency, whose `two()` the program
/// prints.
fn dependency() -> Project {
    let p = package("\n[dependencies]\nlib = { path = \"lib\" }\n")
        .file(
            "lib/Cuno.toml",
            "[package]\nname = \"lib\"\nversion = \"0.1.0\"\n\n[lib]\n",
        )
        .file("lib/include/lib.h", "#pragma once\nint two();\n")
        .file("lib/src/two.cpp", "int two() { return 6; }\n");
    remove(&p, "src/two.cpp");
    p
}

/// One test per row, named after it; a row after `#[ignore = "..."]` is
/// ignored for that reason.
macro_rules! rows {
    ($($(#[$attr:meta])* $name:ident: $row:expr,)+) => {
        $(
            #[test]
            $(#[$attr])*
            fn $name() {
                live(&$row);
            }
        )+
    };
}

rows! {
    a_plain_package: Row {
        project: plain,
        args: &[],
        program: "target/debug/app",
        builds: &["c:main", "c:one", "c:two", "link"],
        first: "1 2\n",
        change: |p| write(p, "src/one.cpp", "int one() { return 11; }\n"),
        reruns: &["c:one", "link"],
        after: "11 2\n",
    },
    // Removing a source changes a batch's list, which a stale batch
    // object once outlived (c428e77).
    a_unity_build: Row {
        project: unity,
        args: &[],
        program: "target/debug/app",
        builds: &["c:main", "c:unity", "link"],
        first: "1 2\n",
        change: |p| {
            remove(p, "src/two.cpp");
            write(
                p,
                "src/main.cpp",
                "#include <cstdio>\nint one();\nint main() { std::printf(\"%d\\n\", one()); }\n",
            );
        },
        reruns: &["c:main", "c:unity", "link"],
        after: "1\n",
    },
    a_precompiled_header: Row {
        project: pch,
        args: &[],
        program: "target/debug/app",
        builds: &["c:main", "c:one", "c:two", "link", "pch"],
        first: "1 2\n",
        change: |p| write(p, "src/pch.h", "#pragma once\n#define BASE 5\n"),
        reruns: &["c:main", "c:one", "c:two", "link", "pch"],
        after: "5 2\n",
    },
    a_workspace: Row {
        project: workspace,
        args: &[],
        program: "target/debug/tool",
        builds: &["c:main", "c:main", "c:one", "c:two", "c:work", "link", "link"],
        first: "5\n",
        change: |p| write(p, "tool/src/work.cpp", "int work() { return 55; }\n"),
        reruns: &["c:work", "link"],
        after: "55\n",
    },
    a_custom_profile: Row {
        project: profile,
        args: &["--profile", "fast"],
        program: "target/fast/app",
        builds: &["c:main", "c:one", "c:two", "link"],
        first: "3 2\n",
        change: |p| write(p, "src/two.cpp", "int two() { return 22; }\n"),
        reruns: &["c:two", "link"],
        after: "3 22\n",
    },
    // A generated source was recompiled by every build within two
    // seconds of the rule writing it (#895).
    a_custom_rule_s_source: Row {
        project: rule,
        args: &[],
        program: "target/debug/app",
        builds: &["c:gen", "c:main", "c:one", "link", "rule"],
        first: "1 4\n",
        change: |p| write(p, "data/gen.txt", &generated(44)),
        reruns: &["c:gen", "link", "rule"],
        after: "1 44\n",
    },
    a_path_dependency: Row {
        project: dependency,
        args: &[],
        program: "target/debug/app",
        builds: &["ar", "c:main", "c:one", "c:two", "link"],
        first: "1 6\n",
        change: |p| write(p, "lib/src/two.cpp", "int two() { return 66; }\n"),
        reruns: &["ar", "c:two", "link"],
        after: "1 66\n",
    },
}
