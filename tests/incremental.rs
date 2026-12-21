//! A second `cuno build` runs only what changed, on the real compilers
//! (`docs/en/specs/build.md`, "Deciding what changed").

mod support;

use std::path::Path;
use std::process::Command;
use std::time::{Duration, SystemTime};

use support::compilers::{Compiler, Language, require};
use support::{Project, Run};

const COMPILERS: &[(&str, Compiler)] = &[
    #[cfg(windows)]
    ("msvc", Compiler::Msvc),
    ("clang", Compiler::Clang),
    #[cfg(windows)]
    ("clang-cl", Compiler::ClangCl),
    #[cfg(target_os = "linux")]
    ("gcc", Compiler::Gcc),
    #[cfg(target_os = "macos")]
    ("apple-clang", Compiler::AppleClang),
];

/// The compiler a test runs on when what it tests does not depend on the
/// compiler: the host's own, MSVC on Windows, GCC on Linux and Apple Clang on macOS.
#[cfg(windows)]
const HOST: (&str, Compiler) = ("msvc", Compiler::Msvc);
#[cfg(target_os = "linux")]
const HOST: (&str, Compiler) = ("gcc", Compiler::Gcc);
#[cfg(target_os = "macos")]
const HOST: (&str, Compiler) = ("apple-clang", Compiler::AppleClang);

fn here(compiler: Compiler) -> bool {
    require(compiler, Language::C, "x.c", "x.exe").is_some()
}

/// A package whose `main.cpp` reads `inner.h` through `outer.h`, whose
/// `one.cpp` reads it directly, and whose `two.cpp` reads neither. The
/// inner header sits in a directory with a space and a non-ASCII name.
fn package(extra: &str) -> Project {
    Project::new()
        .file(
            "Cuno.toml",
            &format!("[package]\nname = \"app\"\nversion = \"0.1.0\"\n{extra}"),
        )
        .file("src/inc dir/内側.h", "#pragma once\n#define INNER 1\n")
        .file("src/outer.h", "#pragma once\n#include \"inc dir/内側.h\"\n")
        .file(
            "src/main.cpp",
            "#include <cstdio>\n#include \"outer.h\"\nint one();\nint two();\n\
             int main() { std::printf(\"%d %d %d\\n\", INNER, one(), two()); }\n",
        )
        .file(
            "src/one.cpp",
            "#include \"inc dir/内側.h\"\nint one() { return INNER; }\n",
        )
        .file("src/two.cpp", "int two() { return 2; }\n")
}

/// The sources the `-v` output shows compiled, sorted, and whether it
/// shows a link.
fn ran(run: &Run) -> (Vec<&'static str>, bool) {
    let mut compiled = Vec::new();
    let mut linked = false;
    for line in run.stderr.lines().filter(|l| l.contains("Running `")) {
        let compile = line.contains(" /c ") || line.contains(" -c ");
        if !compile {
            linked = true;
            continue;
        }
        for name in ["main", "one", "two"] {
            let source = line.split(' ').any(|arg| {
                let arg = arg.trim_matches('"');
                [".cpp", ".c"]
                    .iter()
                    .any(|ext| arg.ends_with(&native(&format!("/src/{name}{ext}"))))
            });
            if source {
                compiled.push(name);
            }
        }
    }
    compiled.sort();
    (compiled, linked)
}

/// `path`, written with `/`, as the host writes it.
fn native(path: &str) -> String {
    path.replace('/', std::path::MAIN_SEPARATOR_STR)
}

fn build(project: &Project, compiler: &str) -> Run {
    let run = project.cuno(&["-v", "build", "--compiler", compiler]);
    assert_eq!(run.code, Some(0), "{compiler}: {}", run.stderr);
    run
}

fn output(project: &Project) -> String {
    let app = format!("target/debug/app{}", std::env::consts::EXE_SUFFIX);
    let run = project.run(project.path().join(app), &[]);
    run.stdout.replace("\r\n", "\n")
}

/// A second build with nothing changed runs nothing and prints only its
/// `Finished` line; editing a header read through another header
/// recompiles exactly the two sources that read it, and relinks.
///
/// Mutations:
/// - record only the headers a source includes directly
/// - rebuild everything
/// - relink nothing
/// - print `Compiling` when nothing runs
///
/// Each of these makes this test fail.
#[test]
fn only_what_a_change_reaches_is_rebuilt() {
    for &(name, compiler) in COMPILERS {
        if !here(compiler) {
            continue;
        }
        let project = package("");
        assert_eq!(
            ran(&build(&project, name)),
            (vec!["main", "one", "two"], true)
        );

        let again = build(&project, name);
        assert_eq!(ran(&again), (vec![], false), "{name}");
        let lines: Vec<&str> = again.stderr.lines().collect();
        assert_eq!(lines.len(), 1, "{name}: {}", again.stderr);
        assert!(lines[0].starts_with("    Finished `dev` profile"), "{name}");

        std::fs::write(
            project.path().join("src/inc dir/内側.h"),
            "#pragma once\n#define INNER 7\n",
        )
        .unwrap();
        assert_eq!(
            ran(&build(&project, name)),
            (vec!["main", "one"], true),
            "{name}"
        );
        assert_eq!(output(&project), "7 7 2\n", "{name}");
    }
}

/// Changing `[build] defines` changes every compile's command line, so
/// every source is recompiled. Whether it then relinks depends on whether
/// the objects changed (`build.md`, "Deciding what changed": inputs are
/// compared by content): on Windows they do, and the link runs again;
/// GCC and Clang on Linux make the same objects, and it need not.
///
/// Mutation: ignore the command line; this test fails.
#[test]
fn a_changed_setting_recompiles_what_it_affects() {
    for &(name, compiler) in COMPILERS {
        if !here(compiler) {
            continue;
        }
        let project = package("");
        build(&project, name);
        std::fs::write(
            project.path().join("Cuno.toml"),
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\n[build]\ndefines = [\"X=1\"]\n",
        )
        .unwrap();
        let (compiled, linked) = ran(&build(&project, name));
        assert_eq!(compiled, ["main", "one", "two"], "{name}");
        if cfg!(windows) {
            assert!(linked, "{name}");
        }
    }
}

/// A source put back with an older time, as a restore from a backup does,
/// is rebuilt: what is recorded is compared, not which file is newer.
///
/// Mutation: judge by "newer than the output"; this test fails.
#[test]
fn a_restored_older_file_is_rebuilt() {
    let (name, compiler) = HOST;
    if !here(compiler) {
        return;
    }
    let project = package("");
    build(&project, name);
    let two = project.path().join("src/two.cpp");
    std::fs::write(&two, "int two() { return 9; }\n").unwrap();
    set_time(&two, SystemTime::now() - Duration::from_secs(86_400 * 365));
    assert_eq!(ran(&build(&project, name)), (vec!["two"], true));
    assert_eq!(output(&project), "1 1 9\n");
}

fn set_time(path: &Path, time: SystemTime) {
    std::fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(time)
        .unwrap();
}

/// Editing a source recompiles it alone, and relinks.
///
/// Mutation: leave the source out of what a compile records; this test
/// fails on clang-cl and msvc, whose dependency files do not name it.
#[test]
fn an_edited_source_alone_is_recompiled() {
    for &(name, compiler) in COMPILERS {
        if !here(compiler) {
            continue;
        }
        let project = package("");
        build(&project, name);
        std::fs::write(
            project.path().join("src/two.cpp"),
            "int two() { return 22; }\n",
        )
        .unwrap();
        assert_eq!(ran(&build(&project, name)), (vec!["two"], true), "{name}");
        assert_eq!(output(&project), "1 1 22\n", "{name}");
    }
}

/// A file read by `#embed` is an input like a header, on clang and
/// clang-cl (cl has no `#embed`).
///
/// Mutation: ask clang-cl for `/showIncludes`, which does not name it, or
/// leave it unable to write the file, so the step runs every time; this
/// test fails.
#[test]
// The Clang 18 of the Linux runner has no `#embed`; the LLVM tested on
// Windows does.
#[cfg(windows)]
fn a_file_read_by_embed_is_an_input() {
    for (name, compiler) in [("clang", Compiler::Clang), ("clang-cl", Compiler::ClangCl)] {
        if !here(compiler) {
            continue;
        }
        let project = Project::new()
            .file(
                "Cuno.toml",
                "[package]\nname = \"app\"\nversion = \"0.1.0\"\nc-std = \"c23\"\n",
            )
            .file("src/data.bin", "A")
            .file(
                "src/main.c",
                "#include <stdio.h>\nstatic const char d[] = {\n#embed \"data.bin\"\n};\n\
                 int main(void) { printf(\"%c\\n\", d[0]); return 0; }\n",
            );
        build(&project, name);
        let data = project.path().join("src/data.bin");
        std::fs::write(&data, "B").unwrap();
        // Out of the margin a build gives a file saved just before it, so
        // the rebuild is recorded (build.md, "Deciding what changed").
        set_time(&data, SystemTime::now() - Duration::from_secs(60));
        assert!(ran(&build(&project, name)).1, "{name}");
        assert_eq!(output(&project), "B\n", "{name}");
        // Recorded with the file, not left to run every time.
        assert_eq!(ran(&build(&project, name)), (vec![], false), "{name}");
    }
}

/// Rebuilding a library of `links` found in `lib-dirs` relinks, without
/// recompiling.
///
/// Mutation: leave the libraries out of what a link reads; this test
/// fails.
#[test]
fn a_rebuilt_library_is_relinked() {
    let (name, compiler) = HOST;
    let Some(cc) = require(compiler, Language::Cxx, "foo.cpp", "foo.exe") else {
        return;
    };
    let project = Project::new()
        .file(
            "Cuno.toml",
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\n[build]\nlinks = [\"foo\"]\nlib-dirs = [\"lib\"]\n",
        )
        .file(
            "src/main.cpp",
            "#include <cstdio>\nint foo();\nint main() { std::printf(\"%d\\n\", foo()); }\n",
        );
    let lib_dir = project.path().join("lib");
    std::fs::create_dir_all(&lib_dir).unwrap();
    let library = |value: u32| {
        std::fs::write(
            lib_dir.join("foo.cpp"),
            format!("int foo() {{ return {value}; }}\n"),
        )
        .unwrap();
        // The host's own compiler and archiver: cl and lib on Windows, GCC
        // and ar elsewhere.
        let (archiver, compile_args, archive_args): (&Path, &[&str], &[&str]) = if cfg!(windows) {
            (
                Path::new("lib.exe"),
                &["/nologo", "/c", "foo.cpp"],
                &["/nologo", "foo.obj"],
            )
        } else {
            (
                Path::new("ar"),
                &["-c", "foo.cpp"],
                &["rcs", "libfoo.a", "foo.o"],
            )
        };
        let mut compile = Command::new(cc.get_program());
        let mut archive = if cfg!(windows) {
            Command::new(Path::new(cc.get_program()).with_file_name(archiver))
        } else {
            Command::new(archiver)
        };
        for cmd in [&mut compile, &mut archive] {
            for (key, value) in cc.get_envs() {
                match value {
                    Some(value) => cmd.env(key, value),
                    None => cmd.env_remove(key),
                };
            }
            cmd.current_dir(&lib_dir);
        }
        let compiled = compile.args(compile_args).output().unwrap();
        assert!(compiled.status.success(), "{compiled:?}");
        let archived = archive.args(archive_args).output().unwrap();
        assert!(archived.status.success(), "{archived:?}");
    };
    library(1);
    build(&project, name);
    assert_eq!(output(&project), "1\n");
    library(2);
    assert_eq!(ran(&build(&project, name)), (vec![], true));
    assert_eq!(output(&project), "2\n");
}

/// A user's `-MP`, which adds a rule per header, does not make every build
/// recompile.
///
/// Mutation: read every rule of the dependency file; this test fails.
#[test]
fn a_users_extra_dependency_rules_are_ignored() {
    if !here(Compiler::Clang) {
        return;
    }
    let project = package("[build.clang]\nflags = [\"-MP\"]\n");
    build(&project, "clang");
    assert_eq!(ran(&build(&project, "clang")), (vec![], false));
}

/// A build started below the root records what a build at the root
/// reads, so nothing runs again.
///
/// Mutation: resolve a relative header against the directory cuno was
/// started in; this test fails.
#[test]
fn a_build_below_the_root_is_up_to_date_with_one_at_it() {
    for &(name, compiler) in COMPILERS {
        if !here(compiler) {
            continue;
        }
        let project = package("");
        let below = |args: &[&str]| {
            let mut cmd = Command::new(env!("CARGO_BIN_EXE_cuno"));
            cmd.args(args).current_dir(project.path().join("src"));
            project.run_command(cmd)
        };
        let first = below(&["-v", "build", "--compiler", name]);
        assert_eq!(first.code, Some(0), "{name}: {}", first.stderr);
        assert_eq!(ran(&build(&project, name)), (vec![], false), "{name}");
        let again = below(&["-v", "build", "--compiler", name]);
        assert_eq!(ran(&again), (vec![], false), "{name}");
    }
}

/// A header created where the search finds it before the one a build read
/// recompiles what read the old one, on every compiler, also when the new
/// header sits in a directory that did not exist, and when its name is in
/// another case; once recorded, nothing runs again
/// (docs/en/specs/build.md, "Deciding what changed").
///
/// Mutation: skip looking for same-named files in `Records::up_to_date`,
/// look for a header by its file name only, or compare names with case on
/// Windows; this test fails.
#[test]
fn a_header_created_ahead_in_the_search_is_compiled_in() {
    for &(name, compiler) in COMPILERS {
        if !here(compiler) {
            continue;
        }
        let project = Project::new()
            .file(
                "Cuno.toml",
                "[package]\nname = \"app\"\nversion = \"0.1.0\"\n[build]\ninclude-dirs = [\"hdr\"]\n",
            )
            .file("hdr/cfg.h", "#define CFG 1\n")
            .file("hdr/sub/deep.h", "#define DEEP 1\n")
            .file(
                "src/main.cpp",
                "#include <cstdio>\n#include \"cfg.h\"\n#include \"sub/deep.h\"\n\
                 int main() { std::printf(\"%d %d\\n\", CFG, DEEP); }\n",
            );
        build(&project, name);
        assert_eq!(output(&project), "1 1\n", "{name}");
        let create = |path: &str, text: &str| {
            let path = project.path().join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, text).unwrap();
            set_time(&path, SystemTime::now() - Duration::from_secs(60));
        };
        // In another case where names compare without it (Windows); as
        // written elsewhere, where `CFG.h` is another file.
        create(
            if cfg!(windows) {
                "src/CFG.h"
            } else {
                "src/cfg.h"
            },
            "#define CFG 2\n",
        );
        assert_eq!(ran(&build(&project, name)), (vec!["main"], true), "{name}");
        assert_eq!(output(&project), "2 1\n", "{name}");
        create("src/sub/deep.h", "#define DEEP 3\n");
        assert_eq!(ran(&build(&project, name)), (vec!["main"], true), "{name}");
        assert_eq!(output(&project), "2 3\n", "{name}");
        assert_eq!(ran(&build(&project, name)), (vec![], false), "{name}");
    }
}

/// A same-named header already later in the search, which the build did
/// not read, does not make every build run again.
///
/// Mutation: count every same-named file found, not only those that
/// appeared since the step was recorded; this test fails.
#[test]
fn a_same_named_header_later_in_the_search_changes_nothing() {
    for &(name, compiler) in COMPILERS {
        if !here(compiler) {
            continue;
        }
        let project = Project::new()
            .file(
                "Cuno.toml",
                "[package]\nname = \"app\"\nversion = \"0.1.0\"\n[build]\ninclude-dirs = [\"a\", \"b\"]\n",
            )
            .file("a/cfg.h", "#define CFG 1\n")
            .file("b/cfg.h", "#define CFG 2\n")
            .file(
                "src/main.cpp",
                "#include <cstdio>\n#include \"cfg.h\"\nint main() { std::printf(\"%d\\n\", CFG); }\n",
            );
        build(&project, name);
        assert_eq!(output(&project), "1\n", "{name}");
        assert_eq!(ran(&build(&project, name)), (vec![], false), "{name}");
    }
}

/// A header created in `include-dirs` under the name a system header was
/// found by (`sys/types.h`, from the compiler's `INCLUDE` on Windows and
/// its own search elsewhere) is compiled in: here it stops the build.
///
/// Mutation: give the records no `INCLUDE` directories, so a system header
/// is looked for by its file name only; this test fails.
#[test]
fn a_header_created_to_shadow_a_system_one_is_compiled_in() {
    for &(name, compiler) in COMPILERS {
        if !here(compiler) {
            continue;
        }
        let project = Project::new()
            .file(
                "Cuno.toml",
                "[package]\nname = \"app\"\nversion = \"0.1.0\"\n[build]\ninclude-dirs = [\"inc\"]\n",
            )
            .file(
                "src/main.cpp",
                "#include <sys/types.h>\nint main() { return 0; }\n",
            );
        build(&project, name);
        let shadow = project.path().join("inc/sys/types.h");
        std::fs::create_dir_all(shadow.parent().unwrap()).unwrap();
        std::fs::write(&shadow, "#error shadowed\n").unwrap();
        set_time(&shadow, SystemTime::now() - Duration::from_secs(60));
        let run = project.cuno(&["build", "--compiler", name]);
        assert_eq!(run.code, Some(1), "{name}: {}", run.stderr);
    }
}

/// A header created in `include-dirs` under the name of one Clang ships
/// with (`cpuid.h`, in `lib/clang/<major>/include`, which is in no
/// `INCLUDE`) is compiled in: here it stops the build. The build gives the
/// records that directory as the compiler's own, and a header there is
/// looked for by its path from it (`docs/en/specs/build.md`, "Deciding
/// what changed").
///
/// Mutation: leave the bundled headers out of the directories the build
/// gives its records; this test fails.
#[cfg(windows)]
#[test]
fn a_header_created_to_shadow_one_clang_ships_with_is_compiled_in() {
    for (name, compiler) in [("clang", Compiler::Clang), ("clang-cl", Compiler::ClangCl)] {
        if !here(compiler) {
            continue;
        }
        let project = Project::new()
            .file(
                "Cuno.toml",
                "[package]\nname = \"app\"\nversion = \"0.1.0\"\n[build]\ninclude-dirs = [\"inc\"]\n",
            )
            .file(
                "src/main.cpp",
                "#include <cpuid.h>\nint main() { return 0; }\n",
            );
        build(&project, name);
        let shadow = project.path().join("inc/cpuid.h");
        std::fs::create_dir_all(shadow.parent().unwrap()).unwrap();
        std::fs::write(&shadow, "#error shadowed\n").unwrap();
        set_time(&shadow, SystemTime::now() - Duration::from_secs(60));
        let run = project.cuno(&["build", "--compiler", name]);
        assert_eq!(run.code, Some(1), "{name}: {}", run.stderr);
    }
}

/// Changing `--color` rebuilds nothing: the color flags are not part of
/// the command a step is judged by (docs/en/specs/commands.md, "Format").
///
/// Mutation: put the color flags among a step's arguments; this test fails.
#[test]
fn changing_the_color_rebuilds_nothing() {
    let compilers = [
        ("clang", Compiler::Clang),
        #[cfg(windows)]
        ("clang-cl", Compiler::ClangCl),
    ];
    for (name, compiler) in compilers {
        if !here(compiler) {
            continue;
        }
        let project = package("");
        let run =
            |color: &str| project.cuno(&["-v", "--color", color, "build", "--compiler", name]);
        // Colored first, read plain second: `ran` reads plain lines.
        assert_eq!(run("always").code, Some(0), "{name}");
        assert_eq!(ran(&run("never")), (vec![], false), "{name}");
    }
}

/// The warning lines a build printed about inputs dated in the future.
fn dated_ahead(run: &Run) -> Vec<&str> {
    run.stderr
        .lines()
        .filter(|l| l.contains("is dated in the future"))
        .collect()
}

/// A source dated a day ahead is compiled on every build, and each build
/// says why, once (`build.md`, "Deciding what changed").
///
/// Mutation: record a step whose input is dated in the future (the second
/// build compiles nothing), or drop the warning; this test fails.
#[test]
fn a_source_dated_in_the_future_is_rebuilt_and_said_so() {
    let (name, compiler) = HOST;
    if !here(compiler) {
        return;
    }
    let project = package("");
    let two = project.path().join("src/two.cpp");
    set_time(&two, SystemTime::now() + Duration::from_secs(86_400));
    for build_number in [1, 2] {
        let run = build(&project, name);
        assert!(
            ran(&run).0.contains(&"two"),
            "build {build_number}: {}",
            run.stderr
        );
        assert_eq!(
            dated_ahead(&run),
            [format!(
                "warning: {} is dated in the future, so what reads it is built again on every build until then",
                native("src/two.cpp")
            )],
            "build {build_number}"
        );
    }
}

/// A header dated a day ahead and read by two sources is warned about once
/// per build, not once per source that read it.
///
/// Mutation: warn once per step instead of once per file; this test
/// fails.
#[test]
fn a_header_dated_in_the_future_is_warned_about_once() {
    let (name, compiler) = HOST;
    if !here(compiler) {
        return;
    }
    let project = package("");
    let inner = project.path().join("src/inc dir/内側.h");
    set_time(&inner, SystemTime::now() + Duration::from_secs(86_400));
    for build_number in [1, 2] {
        let run = build(&project, name);
        assert_eq!(
            dated_ahead(&run),
            [format!(
                "warning: {} is dated in the future, so what reads it is built again on every build until then",
                native("src/inc dir/内側.h")
            )],
            "build {build_number}"
        );
    }
    // The two sources that read it, and only those, run again.
    assert_eq!(ran(&build(&project, name)).0, ["main", "one"]);
}

/// Every file dated in the future that a step read is named, not only the
/// first: `main.cpp` and `outer.h`, which no other step reads.
///
/// Mutation: stop at the first file dated ahead; this test fails.
#[test]
fn every_file_dated_in_the_future_is_named() {
    let (name, compiler) = HOST;
    if !here(compiler) {
        return;
    }
    let project = package("");
    let ahead = SystemTime::now() + Duration::from_secs(86_400);
    set_time(&project.path().join("src/main.cpp"), ahead);
    set_time(&project.path().join("src/outer.h"), ahead);
    let run = build(&project, name);
    let mut named = dated_ahead(&run);
    named.sort();
    assert_eq!(
        named,
        [
            format!(
                "warning: {} is dated in the future, so what reads it is built again on every build until then",
                native("src/main.cpp")
            ),
            format!(
                "warning: {} is dated in the future, so what reads it is built again on every build until then",
                native("src/outer.h")
            ),
        ],
        "{}",
        run.stderr
    );
}

/// A same-named file the search could find, dated in the future, keeps the
/// step unrecorded like an input, and is named the same way: here
/// `inc/outer.h`, while `main.cpp` reads `src/outer.h` beside it.
///
/// Mutation: let a same-named file dated ahead rebuild without a warning;
/// this test fails.
#[test]
fn a_same_named_file_dated_in_the_future_is_named() {
    let (name, compiler) = HOST;
    if !here(compiler) {
        return;
    }
    let project = package("[build]\ninclude-dirs = [\"inc\"]\n")
        .file("inc/outer.h", "#pragma once\n#define UNUSED 1\n");
    set_time(
        &project.path().join("inc/outer.h"),
        SystemTime::now() + Duration::from_secs(86_400),
    );
    for build_number in [1, 2] {
        let run = build(&project, name);
        assert_eq!(
            dated_ahead(&run),
            [format!(
                "warning: {} is dated in the future, so what reads it is built again on every build until then",
                native("inc/outer.h")
            )],
            "build {build_number}: {}",
            run.stderr
        );
    }
    assert_eq!(ran(&build(&project, name)).0, ["main"]);
}

/// The files the `-v` output shows compiled, by name, sorted, a unity
/// batch, named after a hash of its text, shown as `cxx-batch.cpp`. Read
/// from the `Running` lines of a compile (`/c` or `-c`).
fn compiled_files(run: &Run) -> Vec<String> {
    let mut files: Vec<String> = run
        .stderr
        .lines()
        .filter(|l| l.contains("Running `") && (l.contains(" /c ") || l.contains(" -c ")))
        .flat_map(|l| {
            l.split(' ')
                .map(|a| a.trim_matches('"').to_owned())
                .collect::<Vec<_>>()
        })
        .filter(|a| a.ends_with(".cpp") || a.ends_with(".c"))
        .filter_map(|a| {
            Path::new(&a)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
        })
        .map(|n| {
            if n.starts_with("cxx-") && n.len() == "cxx-".len() + 16 + ".cpp".len() {
                "cxx-batch.cpp".to_owned()
            } else {
                n
            }
        })
        .collect();
    files.sort();
    files
}

/// A unity build compiles the body as its batch and the entry alone,
/// builds nothing on a second run, rebuilds only the batch when a source
/// in it changes, and leaves a `unity-exclude` source, whose `static`
/// function would clash in the batch, to compile alone; and
/// `compile_commands.json` names the sources, not the batch
/// (`docs/en/specs/build.md`, "Build settings"). `one.cpp` reads a header
/// through a directory with a space and a non-ASCII name, which the batch
/// must reach as the source does.
///
/// Mutation: rewrite an unchanged batch or date it as it is written, so
/// a second build compiles again; leave an edited source's batch built;
/// batch an excluded source; or describe the batch in
/// `compile_commands.json`; this test fails.
#[test]
fn a_unity_build_rebuilds_only_the_batch_a_change_reaches() {
    for &(name, compiler) in COMPILERS {
        if !here(compiler) {
            continue;
        }
        let project = package("[build]\nunity = true\nunity-exclude = [\"src/three.cpp\"]\n")
            .file("src/one.cpp", "#include \"inc dir/内側.h\"\nstatic int g() { return INNER; }\nint one() { return g(); }\n")
            .file("src/three.cpp", "static int g() { return 3; }\nint three() { return g(); }\n");
        let first = build(&project, name);
        assert_eq!(
            compiled_files(&first),
            ["cxx-batch.cpp", "main.cpp", "three.cpp"],
            "{name}"
        );
        assert_eq!(output(&project), "1 1 2\n", "{name}");

        let again = build(&project, name);
        assert_eq!(
            compiled_files(&again),
            Vec::<String>::new(),
            "{name}: {}",
            again.stderr
        );

        std::fs::write(
            project.path().join("src/two.cpp"),
            "int two() { return 5; }\n",
        )
        .unwrap();
        assert_eq!(
            compiled_files(&build(&project, name)),
            ["cxx-batch.cpp"],
            "{name}"
        );
        assert_eq!(output(&project), "1 1 5\n", "{name}");

        let described =
            std::fs::read_to_string(project.path().join("compile_commands.json")).unwrap();
        for source in ["one.cpp", "two.cpp", "three.cpp", "main.cpp"] {
            assert!(described.contains(source), "{name}: {source}");
        }
        assert!(!described.contains("cxx-"), "{name}: {described}");
    }
}

/// A path dependency's own unity build is written and compiled too: its
/// `[build] unity` decides it, built in the root's profile.
///
/// Mutation: plan a dependency's batches without writing them; this test
/// fails.
#[test]
fn a_dependency_s_unity_build_is_written_and_compiled() {
    let (name, compiler) = HOST;
    if !here(compiler) {
        return;
    }
    let project = Project::new()
        .file(
            "app/Cuno.toml",
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\nlib = { path = \"../lib\" }\n",
        )
        .file(
            "app/src/main.cpp",
            "#include <cstdio>\n#include <lib.h>\nint main() { std::printf(\"%d\\n\", lib()); }\n",
        )
        .file(
            "lib/Cuno.toml",
            "[package]\nname = \"lib\"\nversion = \"0.1.0\"\n\n[lib]\n\n[build]\nunity = true\n",
        )
        .file("lib/include/lib.h", "int lib();\n")
        .file("lib/src/a.cpp", "int a() { return 4; }\n")
        .file("lib/src/b.cpp", "int a();\nint lib() { return a() + 1; }\n");
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_cuno"));
    cmd.args(["-v", "run", "--compiler", name])
        .current_dir(project.path().join("app"));
    let run = project.run_command(cmd);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(run.stdout.replace("\r\n", "\n"), "5\n");
    assert!(
        compiled_files(&run).contains(&"cxx-batch.cpp".to_owned()),
        "{}",
        run.stderr
    );
}

/// A batch whose list of sources changes is compiled again even when its
/// text keeps its length and its newest source: here excluding `a00.cpp`
/// moves `a08.cpp` into the first batch, which, built from the old list,
/// would link `a00.cpp` twice and `a08.cpp` not at all.
///
/// Mutation: name a batch by its place rather than its text, keeping
/// its date as its newest source's, or keep the batches no longer
/// planned; this test fails.
#[test]
fn a_batch_holding_other_sources_is_compiled_again() {
    let (name, compiler) = HOST;
    if !here(compiler) {
        return;
    }
    let manifest = |extra: &str| {
        format!("[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[build]\nunity = true\n{extra}")
    };
    let mut project = Project::new()
        .file("Cuno.toml", &manifest(""))
        .file(
            "src/main.cpp",
            "#include <cstdio>\nint f0();\nint f8();\nint main() { std::printf(\"%d %d\\n\", f0(), f8()); }\n",
        );
    for i in 0..9 {
        project = project.file(
            &format!("src/a0{i}.cpp"),
            &format!("int f{i}() {{ return {}; }}\n", i + 1),
        );
    }
    let old = SystemTime::now() - Duration::from_secs(86_400 * 365);
    for i in 0..9 {
        set_time(&project.path().join(format!("src/a0{i}.cpp")), old);
    }
    set_time(
        &project.path().join("src/a05.cpp"),
        old + Duration::from_secs(60),
    );
    build(&project, name);
    std::fs::write(
        project.path().join("Cuno.toml"),
        manifest("unity-exclude = [\"src/a00.cpp\"]\n"),
    )
    .unwrap();
    build(&project, name);
    assert_eq!(output(&project), "1 9\n");
    // The batch of the old list is gone; only the one built is left.
    let batches: Vec<_> = std::fs::read_dir(project.path().join("target/debug/obj/app/unity"))
        .unwrap()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "cpp"))
        .collect();
    assert_eq!(batches.len(), 1, "{batches:?}");
}

/// A batch that cannot be written stops the build with its path and why,
/// exit 3, before anything compiles.
///
/// Mutation: ignore the failed write, or report it as another error;
/// this test fails.
#[test]
fn a_batch_that_cannot_be_written_is_an_error() {
    let (name, compiler) = HOST;
    if !here(compiler) {
        return;
    }
    let project = package("[build]\nunity = true\n").file("target/debug/obj/app/unity", "a file\n");
    let run = project.cuno(&["build", "--compiler", name]);
    assert_eq!(run.code, Some(3), "{}", run.stderr);
    assert!(
        run.stderr.contains("error: could not write "),
        "{}",
        run.stderr
    );
    assert!(run.stderr.contains("unity"), "{}", run.stderr);
}

/// A package with `src/pch.h` as its precompiled header, which reads
/// `src/inc dir/conf.h` through a path with a space, a C++ body source
/// using what the header brings, and a C one it is not given to.
fn pch_package() -> Project {
    Project::new()
        .file(
            "Cuno.toml",
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[build]\nprecompiled-header = \"src/pch.h\"\n",
        )
        .file(
            "src/pch.h",
            "#pragma once\n#include <cstdio>\n#include <vector>\n#include \"inc dir/conf.h\"\n",
        )
        .file("src/inc dir/conf.h", "#pragma once\n#define CONF 7\n")
        .file(
            "src/a.cpp",
            "int a() { std::vector<int> v{1, 2}; return static_cast<int>(v.size()) + CONF; }\n",
        )
        .file("src/c.c", "int c(void) { return 1; }\n")
        .file(
            "src/main.cpp",
            "extern \"C\" int c(void);\nint a();\nint main() { std::printf(\"%d %d\\n\", a(), c()); }\n",
        )
}

/// A precompiled header builds and runs on each compiler without its
/// sources including it; a second build runs nothing; editing a header
/// the PCH reads makes it and its users again, and the program sees the
/// change; `compile_commands.json` force-includes the header and uses no
/// PCH (`docs/en/specs/build.md`, "Build settings").
///
/// Mutations:
/// - leave the header out of a source
/// - rebuild the PCH or its users when nothing changed
/// - keep a user built from the old PCH
/// - write the PCH's flags into `compile_commands.json`
///
/// Each of these makes this test fail.
#[test]
fn a_pch_build_runs_and_rebuilds_what_its_header_reaches() {
    for &(name, compiler) in COMPILERS {
        if !here(compiler) {
            continue;
        }
        let project = pch_package();
        build(&project, name);
        assert_eq!(output(&project), "9 1\n", "{name}");
        let again = build(&project, name);
        assert_eq!(
            compiled_files(&again),
            Vec::<String>::new(),
            "{name}: {}",
            again.stderr
        );

        std::fs::write(
            project.path().join("src/inc dir/conf.h"),
            "#pragma once\n#define CONF 8\n",
        )
        .unwrap();
        let rebuilt = build(&project, name);
        assert!(
            compiled_files(&rebuilt).contains(&"a.cpp".to_owned()),
            "{name}: {}",
            rebuilt.stderr
        );
        assert!(
            compiled_files(&rebuilt).contains(&"main.cpp".to_owned()),
            "{name}"
        );
        assert!(
            !compiled_files(&rebuilt).contains(&"c.c".to_owned()),
            "{name}"
        );
        assert_eq!(output(&project), "10 1\n", "{name}");

        let described =
            std::fs::read_to_string(project.path().join("compile_commands.json")).unwrap();
        assert!(described.contains("pch.h"), "{name}: {described}");
        for flag in ["/Yu", "/Yc", "-include-pch", ".gch"] {
            assert!(!described.contains(flag), "{name}: {flag}");
        }
    }
}

/// Built with one compiler and then another into one output directory,
/// each makes its own PCH: cl's is written by `/Fp`, no step's output,
/// and clang's step must not take it for its own.
///
/// Mutation: give cl's PCH clang's name; this test fails.
#[test]
#[cfg(windows)]
fn compilers_one_after_another_each_make_their_own_pch() {
    if !here(Compiler::Msvc) || !here(Compiler::Clang) {
        return;
    }
    let project = pch_package();
    for name in ["msvc", "clang", "msvc", "clang"] {
        build(&project, name);
        assert_eq!(output(&project), "9 1\n", "{name}");
    }
}

/// A precompiled header that is not there stops the build, exit 3,
/// naming it.
///
/// Mutation: build without it, or report another error; this test fails.
#[test]
fn a_precompiled_header_that_is_not_there_is_an_error() {
    let (name, compiler) = HOST;
    if !here(compiler) {
        return;
    }
    let project = package("[build]\nprecompiled-header = \"src/gone.h\"\n");
    let run = project.cuno(&["build", "--compiler", name]);
    assert_eq!(run.code, Some(3), "{}", run.stderr);
    assert!(
        run.stderr.contains("the precompiled header "),
        "{}",
        run.stderr
    );
    assert!(
        run.stderr.contains("gone.h is not a file"),
        "{}",
        run.stderr
    );
    assert!(
        run.stderr
            .contains("help: write `precompiled-header` as the path of a header file"),
        "{}",
        run.stderr
    );
}

/// A path dependency builds with its own precompiled header, which its
/// sources rely on without including it.
///
/// Mutation: plan a dependency without its header; this test fails.
#[test]
fn a_dependency_builds_with_its_own_pch() {
    let (name, compiler) = HOST;
    if !here(compiler) {
        return;
    }
    let project = Project::new()
        .file(
            "app/Cuno.toml",
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\nlib = { path = \"../lib\" }\n",
        )
        .file(
            "app/src/main.cpp",
            "#include <cstdio>\n#include <lib.h>\nint main() { std::printf(\"%d\\n\", lib()); }\n",
        )
        .file(
            "lib/Cuno.toml",
            "[package]\nname = \"lib\"\nversion = \"0.1.0\"\n\n[lib]\n\n[build]\nprecompiled-header = \"src/pch.h\"\n",
        )
        .file("lib/include/lib.h", "int lib();\n")
        .file("lib/src/pch.h", "#pragma once\n#define LIB_VALUE 6\n")
        .file("lib/src/lib.cpp", "int lib() { return LIB_VALUE; }\n");
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_cuno"));
    cmd.args(["run", "-q", "--compiler", name])
        .current_dir(project.path().join("app"));
    let run = project.run_command(cmd);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(run.stdout.replace("\r\n", "\n"), "6\n");
}

/// MSVC's test build of a C package with a precompiled header runs its
/// tests clean under `warnings-as-errors`: there the header is only
/// force-included, as each source defines its own `CUNO_TEST_UNIT`.
///
/// Mutation: use a PCH in MSVC's test build of C (C4651 on every source),
/// or describe the package's sources for editors in another language than
/// its header's; this test fails.
#[test]
#[cfg(windows)]
fn msvc_tests_a_c_package_with_a_pch() {
    if !here(Compiler::Msvc) {
        return;
    }
    let project = Project::new()
        .file(
            "Cuno.toml",
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\nc-std = \"c11\"\n\n[build]\nprecompiled-header = \"src/pch.h\"\nwarnings-as-errors = true\n",
        )
        .file("src/pch.h", "#pragma once\n#define K 3\n")
        .file("src/a.c", "int a(void) { return K; }\n")
        .file("src/main.c", "int a(void);\nint main(void) { return a() - K; }\n")
        .file(
            "tests/t.c",
            "#include <cuno/test.h>\nint a(void);\ncuno_test(\"k\") { cuno_check_eq(a(), K); }\n",
        );
    let run = project.cuno(&["test", "--compiler", "msvc"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(!run.stderr.contains("C4651"), "{}", run.stderr);
    // The editors' commands force-include the C package's header too.
    let described = std::fs::read_to_string(project.path().join("compile_commands.json")).unwrap();
    assert!(described.contains("pch.h"), "{described}");
}

/// A PCH that is gone, or whose header was only touched, is made again or
/// used as it is, and the build goes on: cl's `.pch`, which `/Fp` writes
/// beside its step's object, and clang's, which records its inputs' times.
///
/// Mutation: leave cl's step done when its `.pch` is gone, or let clang
/// record the header's time; this test fails.
#[test]
#[cfg(windows)]
fn a_pch_gone_or_its_header_touched_does_not_stop_the_build() {
    for (name, compiler) in [
        ("msvc", Compiler::Msvc),
        ("clang", Compiler::Clang),
        ("clang-cl", Compiler::ClangCl),
    ] {
        if !here(compiler) {
            continue;
        }
        let project = pch_package();
        build(&project, name);
        let pch = project.path().join("target/debug/obj/app/pch");
        if name != "clang" {
            std::fs::remove_file(pch.join("pch.h.cl.pch")).unwrap();
        }
        set_time(
            &project.path().join("src/inc dir/conf.h"),
            SystemTime::now() - Duration::from_secs(3600),
        );
        std::fs::write(
            project.path().join("src/a.cpp"),
            "int a() { return CONF + 1; }\n",
        )
        .unwrap();
        set_time(
            &project.path().join("src/a.cpp"),
            SystemTime::now() - Duration::from_secs(60),
        );
        build(&project, name);
        assert_eq!(output(&project), "8 1\n", "{name}");
    }
}

/// A first build that writes files of its own before its steps run (unity
/// batches; cl's precompiled-header source) still marks its output
/// directory cuno's, so `cuno clean` removes it (`docs/en/specs/build.md`,
/// "Output directory").
///
/// Mutation: write those files before the output directory is claimed;
/// this test fails.
#[test]
fn cuno_clean_removes_a_first_unity_or_pch_build() {
    for &(name, compiler) in COMPILERS {
        if !here(compiler) {
            continue;
        }
        for setting in ["unity = true\n", "precompiled-header = \"src/outer.h\"\n"] {
            let project = package(&format!("[build]\n{setting}"));
            build(&project, name);
            let run = project.cuno(&["clean", "-q"]);
            assert_eq!(run.code, Some(0), "{name} {setting}: {}", run.stderr);
            assert!(!project.path().join("target").exists(), "{name} {setting}");
        }
    }
}

/// A header a rule rewrites with the same time and size, as `tar` does when
/// it keeps a member's stored time, is still seen as changed by the compile
/// that reads it, on each compiler. The rule's output is `Data.H` and the
/// source includes `data.h`: MSVC reports the header in lowercase and the
/// Clangs as the `#include` spells it, so on every compiler the compile's
/// spelling differs from the rule's, and the two must be one path for the
/// rule's new hash to reach the compile (#1061). Windows only: it needs a
/// file system that ignores case, and `tar` (`C:\Windows\System32\tar.exe`
/// ships with Windows).
///
/// Mutation: never join spellings that differ in their bytes; this test
/// fails.
#[test]
#[cfg(windows)]
fn a_header_a_rule_rewrites_unchanged_in_time_is_recompiled() {
    for (name, compiler) in [
        ("msvc", Compiler::Msvc),
        ("clang", Compiler::Clang),
        ("clang-cl", Compiler::ClangCl),
    ] {
        if !here(compiler) {
            continue;
        }
        let project = Project::new()
            .file(
                "Cuno.toml",
                "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[[build.rule]]\n\
                 inputs = [\"assets/*.tar\"]\n\
                 command = [\"tar\", \"-xf\", \"{in}\", \"-C\", \"{gendir}\"]\n\
                 outputs = [\"Data.H\"]\n",
            )
            .file(
                "src/main.cpp",
                "#include <cstdio>\n#include \"data.h\"\nint main() { std::printf(\"%d\\n\", LEVEL); }\n",
            );
        // Two archives whose one member has the same size and stored time,
        // so the extracted header's time and size do not tell them apart.
        let stored = SystemTime::UNIX_EPOCH + Duration::from_secs(1_577_836_800);
        for level in [1, 2] {
            let dir = project.path().join(format!("v{level}"));
            std::fs::create_dir_all(&dir).unwrap();
            let header = dir.join("Data.H");
            std::fs::write(&header, format!("#define LEVEL {level}\n")).unwrap();
            let file = std::fs::File::options().write(true).open(&header).unwrap();
            file.set_modified(stored).unwrap();
            drop(file);
            let made = Command::new("tar")
                .args(["-cf", &format!("../v{level}.tar"), "Data.H"])
                .current_dir(&dir)
                .output()
                .unwrap();
            assert!(made.status.success(), "{made:?}");
        }
        let use_level = |level: u32| {
            std::fs::create_dir_all(project.path().join("assets")).unwrap();
            std::fs::copy(
                project.path().join(format!("v{level}.tar")),
                project.path().join("assets/data.tar"),
            )
            .unwrap();
        };
        // Built from the project's path as written and from its short name:
        // MSVC reports long names, so a project reached through a short one
        // (as a temporary directory on CI is) spells every directory
        // differently from cuno.
        for dir in [project.path().to_owned(), short_name(project.path())] {
            let _ = std::fs::remove_dir_all(project.path().join("target"));
            let build_in = || {
                let mut cmd = Command::new(env!("CARGO_BIN_EXE_cuno"));
                cmd.args(["build", "--compiler", name]).current_dir(&dir);
                let run = project.run_command(cmd);
                assert_eq!(run.code, Some(0), "{name}: {}", run.stderr);
            };
            use_level(1);
            build_in();
            assert_eq!(output(&project), "1\n", "{name} in {}", dir.display());
            use_level(2);
            build_in();
            assert_eq!(
                output(&project),
                "2\n",
                "{name} in {}: the compile kept the old header",
                dir.display()
            );
        }
    }
}

/// `path` with each directory that has a short (8.3) name written by it,
/// as `cmd`'s `%~s` gives it; `path` itself when none has one.
#[cfg(windows)]
fn short_name(path: &Path) -> std::path::PathBuf {
    use std::os::windows::process::CommandExt;
    // `cmd` reads its own quoting, which `arg` would escape.
    let out = Command::new("cmd")
        .raw_arg(format!(
            "/C for %I in (\"{}\") do @echo %~sI",
            path.display()
        ))
        .output()
        .unwrap();
    let short = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    if out.status.success() && !short.is_empty() {
        std::path::PathBuf::from(short)
    } else {
        path.to_owned()
    }
}

/// Every `.cuno-state` file under `dir`.
fn records_under(dir: &Path) -> Vec<std::path::PathBuf> {
    let mut found = Vec::new();
    let mut dirs = vec![dir.to_owned()];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                dirs.push(path);
            } else if path.to_string_lossy().ends_with(".cuno-state") {
                found.push(path);
            }
        }
    }
    found
}

/// A build gathers the profile's records in `target/debug/.cuno-records`
/// once they have settled, and a later build answers its checks from that
/// file: with a step's own record garbled, its time and size kept, the step
/// is still found up to date, as only the gathered file could say
/// (`build.md`, "Deciding what changed", "The file that collects the
/// records").
///
/// Mutations:
/// - never open the gathered file for a build
/// - never save it
/// - keep it in a directory other than the profile's
///
/// Each makes this test fail.
#[test]
fn a_build_answers_from_the_gathered_records() {
    let (name, compiler) = HOST;
    if !here(compiler) {
        return;
    }
    let project = package("");
    build(&project, name);
    let debug = project.path().join("target").join("debug");
    // Dated an hour back, so they are settled when the next build reads them.
    let back = SystemTime::now() - Duration::from_secs(3600);
    for record in records_under(&debug) {
        let file = std::fs::File::options().write(true).open(&record).unwrap();
        file.set_modified(back).unwrap();
    }
    assert_eq!(ran(&build(&project, name)), (vec![], false));
    assert!(debug.join(".cuno-records").is_file());
    let main_record = records_under(&debug)
        .into_iter()
        .find(|r| r.to_string_lossy().contains("main.cpp"))
        .unwrap();
    let size = std::fs::metadata(&main_record).unwrap().len() as usize;
    std::fs::write(&main_record, "x".repeat(size)).unwrap();
    let file = std::fs::File::options()
        .write(true)
        .open(&main_record)
        .unwrap();
    file.set_modified(back).unwrap();
    drop(file);
    assert_eq!(ran(&build(&project, name)), (vec![], false));
}

/// A header edited through another of its names (a hard link outside the
/// project's sources), keeping its size, is recompiled into what reads it,
/// with the gathered records file in use. A directory listing reports the
/// link's old time and size; the records' stat must not.
///
/// Mutation: compare an input by its size alone in `read_meta` (time 0);
/// this test fails.
#[test]
fn a_header_edited_through_a_hard_link_is_recompiled() {
    let (name, compiler) = HOST;
    if !here(compiler) {
        return;
    }
    let project = package("");
    let header = project.path().join("src/inc dir/内側.h");
    let shared = project.path().join("shared.h");
    std::fs::rename(&header, &shared).unwrap();
    std::fs::hard_link(&shared, &header).unwrap();
    build(&project, name);
    let debug = project.path().join("target").join("debug");
    // Dated an hour back, so they are settled when the next build reads them.
    let back = SystemTime::now() - Duration::from_secs(3600);
    for record in records_under(&debug) {
        set_time(&record, back);
    }
    assert_eq!(ran(&build(&project, name)), (vec![], false));
    assert!(debug.join(".cuno-records").is_file());
    std::fs::write(&shared, "#pragma once\n#define INNER 7\n").unwrap();
    assert_eq!(ran(&build(&project, name)), (vec!["main", "one"], true));
    assert_eq!(output(&project), "7 7 2\n");
}
