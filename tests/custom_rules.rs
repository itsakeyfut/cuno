//! Custom rules, `[[build.rule]]`, end to end: what runs, when it runs
//! again, where its outputs go, and every error found before anything
//! runs or when a rule runs (`docs/en/specs/build.md`, "Custom rules").
//!
//! The rules run `tool`, a small C program built once per test run with
//! cuno itself, then copied into each project as `tools/tool.exe`. It
//! writes its `<in>` argument, as it received it, to a new file of its own
//! under `runs/` in the directory it runs in, then by mode:
//! - `copy <in> <out> [<depfile> <extra>]` copies `<in>` to `<out>`, and
//!   writes `<out>: <in> <extra>` to `<depfile>` when given;
//! - `slow` does the same after waiting 1.5 s;
//! - `two <in> <out> <out2>` copies `<in>` to both;
//! - `half <in> <out> <out2>` copies it to `<out>` alone;
//! - `skip` writes nothing; `fail` prints `boom` and exits 1.

mod support;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};

use support::compilers::{Compiler, Language, require, require_llvm_tool};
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

/// The first compiler here, by its `--compiler` name.
fn compiler() -> Option<&'static str> {
    COMPILERS
        .iter()
        .find(|(_, c)| require(*c, Language::C, "x.c", "x.exe").is_some())
        .map(|(name, _)| *name)
}

/// The tool's executable, built once.
fn tool() -> &'static [u8] {
    support::tool::built(compiler().unwrap())
}

/// `path`, written with `/`, as the host writes it.
fn native(path: &str) -> String {
    path.replace('/', std::path::MAIN_SEPARATOR_STR)
}

/// The tool written to `path`, which may be run: on every host it keeps
/// the name the rules give it, `.exe` included.
fn put_tool(path: &Path) {
    support::put_executable(path, tool());
}

/// A C++ package with `rules` after its `[package]`, `tools/tool.exe`, and
/// `main` as its `main.cpp`.
fn project(rules: &str, main: &str) -> Project {
    let p = Project::new()
        .file(
            "Cuno.toml",
            &format!("[package]\nname = \"app\"\nversion = \"0.1.0\"\n{rules}"),
        )
        .file("src/main.cpp", main);
    let tools = p.path().join("tools");
    std::fs::create_dir_all(&tools).unwrap();
    put_tool(&tools.join("tool.exe"));
    p
}

const MAIN: &str = "int main() { return 0; }\n";

fn build(p: &Project) -> Run {
    p.cuno(&["build", "--compiler", compiler().unwrap()])
}

/// The `<in>` arguments the tool ran with since the log was last taken,
/// exactly as it received them, sorted.
fn runs(p: &Project) -> Vec<String> {
    runs_in(p.path())
}

/// [`runs`] of the tool run in `dir`.
fn runs_in(dir: &Path) -> Vec<String> {
    let dir = dir.join("runs");
    let mut runs = Vec::new();
    for entry in std::fs::read_dir(&dir).into_iter().flatten() {
        let path = entry.unwrap().path();
        runs.extend(
            std::fs::read_to_string(&path)
                .unwrap()
                .lines()
                .map(str::to_owned),
        );
        std::fs::remove_file(&path).unwrap();
    }
    runs.sort();
    runs
}

fn gen_dir(p: &Project) -> PathBuf {
    p.path().join("target/debug/gen/app")
}

/// Writes `contents` to `path` and dates it `ago` seconds back, outside a
/// build's settle margin (`build.md`, "Deciding what changed").
fn rewrite(path: &Path, contents: &str, ago: u64) {
    std::fs::write(path, contents).unwrap();
    std::fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(SystemTime::now() - Duration::from_secs(ago))
        .unwrap();
}

/// A rule runs once per input its patterns match, gets its input as a path
/// from the project root with `/`, puts each output where `{dir}` and
/// `{stem}` say under the generated-files directory, and runs again only
/// for an input that changed or a file its depfile named. A rule with no
/// depfile runs again when its input changes too, the input being recorded
/// by itself.
///
/// Mutation: pass `{in}` as an absolute path; leave the input out of what a
/// rule records; leave the depfile's files out of it; or drop `{dir}` from
/// an output; this test fails.
#[test]
fn a_rule_runs_once_per_input_and_again_only_when_what_it_read_changed() {
    if compiler().is_none() {
        return;
    }
    let p = project(
        "[[build.rule]]\n\
         inputs = [\"shaders/**/*.glsl\"]\n\
         command = [\"tools/tool.exe\", \"copy\", \"{in}\", \"{out}\", \"{depfile}\", \"inc/extra.h\"]\n\
         outputs = [\"{dir}/{stem}.spv\"]\n\
         [[build.rule]]\n\
         inputs = [\"data/*.txt\"]\n\
         command = [\"tools/tool.exe\", \"copy\", \"{in}\", \"{out}\"]\n\
         outputs = [\"{stem}.bin\"]\n",
        MAIN,
    )
    .file("shaders/a.glsl", "a1")
    .file("shaders/ui/b.vert.glsl", "b1")
    .file("inc/extra.h", "x")
    .file("data/d.txt", "d1");
    let first = build(&p);
    assert_eq!(first.code, Some(0), "{}", first.stderr);
    assert_eq!(
        runs(&p),
        ["data/d.txt", "shaders/a.glsl", "shaders/ui/b.vert.glsl"]
    );
    let out = gen_dir(&p);
    assert_eq!(
        std::fs::read_to_string(out.join("shaders/a.spv")).unwrap(),
        "a1"
    );
    assert_eq!(
        std::fs::read_to_string(out.join("shaders/ui/b.vert.spv")).unwrap(),
        "b1"
    );

    assert_eq!(build(&p).code, Some(0));
    assert_eq!(runs(&p), Vec::<String>::new(), "nothing changed");

    rewrite(&p.path().join("data/d.txt"), "d2", 3600);
    assert_eq!(build(&p).code, Some(0));
    assert_eq!(runs(&p), ["data/d.txt"], "a rule with no depfile");

    rewrite(&p.path().join("shaders/a.glsl"), "a2", 3600);
    assert_eq!(build(&p).code, Some(0));
    assert_eq!(runs(&p), ["shaders/a.glsl"]);
    assert_eq!(
        std::fs::read_to_string(out.join("shaders/a.spv")).unwrap(),
        "a2"
    );

    rewrite(&p.path().join("inc/extra.h"), "y", 3500);
    assert_eq!(build(&p).code, Some(0));
    assert_eq!(runs(&p), ["shaders/a.glsl", "shaders/ui/b.vert.glsl"]);
}

/// A rule with several outputs, named from `{gendir}`, `{dir}` and `{stem}`
/// in its command, runs again when one of its later outputs is gone, and
/// fails when it does not write one.
///
/// Mutation: leave a rule's later outputs out of what counts as written,
/// of what is checked after it runs, or of what is removed before; or
/// expand `{gendir}`, `{dir}` or `{stem}` wrongly in a command; this test
/// fails.
#[test]
fn a_rule_with_several_outputs_answers_for_each() {
    if compiler().is_none() {
        return;
    }
    let rules = |mode: &str| {
        format!(
            "[[build.rule]]\ninputs = [\"data/**/*.txt\"]\n\
             command = [\"tools/tool.exe\", \"{mode}\", \"{{in}}\", \"{{gendir}}/{{dir}}/{{stem}}.a\", \"{{gendir}}/{{dir}}/{{stem}}.b\"]\n\
             outputs = [\"{{dir}}/{{stem}}.a\", \"{{dir}}/{{stem}}.b\"]\n"
        )
    };
    let p = project(&rules("two"), MAIN).file("data/x/n.txt", "n");
    let first = build(&p);
    assert_eq!(first.code, Some(0), "{}", first.stderr);
    let second = gen_dir(&p).join("data/x/n.b");
    assert_eq!(std::fs::read_to_string(&second).unwrap(), "n");
    runs(&p);

    std::fs::remove_file(&second).unwrap();
    assert_eq!(build(&p).code, Some(0));
    assert_eq!(runs(&p), ["data/x/n.txt"], "its second output was gone");

    rewrite(
        &p.path().join("Cuno.toml"),
        &format!(
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\n{}",
            rules("half")
        ),
        3600,
    );
    let run = build(&p);
    assert_eq!(run.code, Some(1), "{}", run.stderr);
    assert!(
        run.stderr.contains("did not write") && run.stderr.contains("n.b"),
        "{}",
        run.stderr
    );
}

/// A program named without a path is found in `PATH`'s directories, with
/// `.exe` added on Windows even when the name has a dot of its own.
///
/// Mutation: never find a program on `PATH`, or add `.exe` only to a name
/// with no dot; this test fails.
#[test]
fn a_program_is_found_on_path() {
    if compiler().is_none() {
        return;
    }
    let p = project(
        "[[build.rule]]\ninputs = [\"data/*.txt\"]\n\
         command = [\"tool3.12\", \"copy\", \"{in}\", \"{out}\"]\noutputs = [\"{stem}.bin\"]\n",
        MAIN,
    )
    .file("data/x.txt", "x");
    let bin = p.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    put_tool(&bin.join(format!("tool3.12{}", std::env::consts::EXE_SUFFIX)));
    let process = std::env::var_os("PATH").unwrap_or_default();
    let path =
        std::env::join_paths(std::iter::once(bin.clone()).chain(std::env::split_paths(&process)))
            .unwrap()
            .into_string()
            .unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_cuno"));
    cmd.args(["build", "--compiler", compiler().unwrap()]);
    let run = p.run_command_with(cmd, &[("PATH", &path)]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(runs(&p), ["data/x.txt"]);
}

/// With MSVC, whose environment puts the Windows SDK's `bin` first on
/// `PATH`, a rule's program named as one the SDK also has (`rc`) is the
/// user's, found on the `PATH` cuno was started with, and run so
/// (`docs/en/specs/build.md`, "Custom rules").
///
/// Mutation: look a rule's program up in the toolchain's environment, or
/// plan the rules with it; this test fails.
#[test]
#[cfg(windows)]
fn a_rule_s_program_is_the_user_s_before_the_compiler_environment_s() {
    if require(Compiler::Msvc, Language::C, "x.c", "x.exe").is_none() || compiler().is_none() {
        return;
    }
    let p = project(
        "[[build.rule]]\ninputs = [\"data/*.txt\"]\n\
         command = [\"rc\", \"copy\", \"{in}\", \"{out}\"]\noutputs = [\"{stem}.bin\"]\n",
        MAIN,
    )
    .file("data/x.txt", "x");
    let bin = p.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    put_tool(&bin.join("rc.exe"));
    let process = std::env::var_os("PATH").unwrap_or_default();
    let path =
        std::env::join_paths(std::iter::once(bin.clone()).chain(std::env::split_paths(&process)))
            .unwrap()
            .into_string()
            .unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_cuno"));
    cmd.args(["build", "--compiler", "msvc"]);
    let run = p.run_command_with(cmd, &[("PATH", &path)]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(runs(&p), ["data/x.txt"]);
}

/// A dependency's allowed rule finds its program as the package's own
/// rules do: the user's `rc` before the Windows SDK's, with MSVC
/// (`docs/en/specs/build.md`, "Custom rules").
///
/// Mutation: plan a dependency's rules in the toolchain's environment; this
/// test fails.
#[test]
#[cfg(windows)]
fn a_dependency_s_rule_program_is_the_user_s_too() {
    if require(Compiler::Msvc, Language::C, "x.c", "x.exe").is_none() || compiler().is_none() {
        return;
    }
    let p = project(
        "[dependencies]\nlib = { path = \"lib\", allow-build = true }\n",
        MAIN,
    )
    .file(
        "lib/Cuno.toml",
        "[package]\nname = \"lib\"\nversion = \"0.1.0\"\n\n[lib]\nkind = \"header-only\"\n\n\
         [[build.rule]]\ninputs = [\"data/*.txt\"]\n\
         command = [\"rc\", \"copy\", \"{in}\", \"{out}\"]\noutputs = [\"{stem}.h\"]\n",
    )
    .file("lib/data/x.txt", "x");
    let bin = p.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    put_tool(&bin.join("rc.exe"));
    let process = std::env::var_os("PATH").unwrap_or_default();
    let path =
        std::env::join_paths(std::iter::once(bin.clone()).chain(std::env::split_paths(&process)))
            .unwrap()
            .into_string()
            .unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_cuno"));
    cmd.args(["build", "--compiler", "msvc"]);
    let run = p.run_command_with(cmd, &[("PATH", &path)]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(runs_in(&p.path().join("lib")), ["data/x.txt"]);
}

/// Off Windows a program is looked for by its name alone, and a file of
/// the name that cannot run is passed over for the one after it on `PATH`
/// (`docs/en/specs/toolchain.md`, "Detection"). The first directory holds a
/// `tool3` that cannot run and a `tool3.exe` that fails; the real `tool3`
/// is after them.
///
/// Mutation: off Windows, take any file of the name, or look for
/// `<name>.exe` first; this test fails.
#[cfg(unix)]
#[test]
fn off_windows_a_program_that_cannot_run_is_passed_over() {
    if compiler().is_none() {
        return;
    }
    let p = project(
        "[[build.rule]]\ninputs = [\"data/*.txt\"]\n\
         command = [\"tool3\", \"copy\", \"{in}\", \"{out}\"]\noutputs = [\"{stem}.bin\"]\n",
        MAIN,
    )
    .file("data/x.txt", "x");
    let (shadow, bin) = (p.path().join("shadow"), p.path().join("bin"));
    for dir in [&shadow, &bin] {
        std::fs::create_dir_all(dir).unwrap();
    }
    std::fs::write(shadow.join("tool3"), "").unwrap();
    support::put_executable(&shadow.join("tool3.exe"), b"#!/bin/sh\nexit 1\n");
    put_tool(&bin.join("tool3"));
    let process = std::env::var_os("PATH").unwrap_or_default();
    let path = std::env::join_paths(
        [shadow, bin]
            .into_iter()
            .chain(std::env::split_paths(&process)),
    )
    .unwrap()
    .into_string()
    .unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_cuno"));
    cmd.args(["build", "--compiler", compiler().unwrap()]);
    let run = p.run_command_with(cmd, &[("PATH", &path)]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(runs(&p), ["data/x.txt"]);
}

/// A header a rule makes is found by the package's sources, in a build and
/// in a check: the generated-files directory is on their include path,
/// and the rule runs before them. The rule takes 1.5 s, so a compile that
/// did not wait for it would start first and miss the header.
///
/// Mutations:
/// - leave the generated-files directory off the include path
/// - let a compile start before the package's rules
/// - let a check start before the package's rules
/// - plan no rules for a check
///
/// Each of these makes this test fail.
#[test]
fn a_generated_header_is_found_by_the_package_sources() {
    let Some(name) = compiler() else { return };
    let rules = "[[build.rule]]\n\
         inputs = [\"data/*.txt\"]\n\
         command = [\"tools/tool.exe\", \"slow\", \"{in}\", \"{out}\"]\n\
         outputs = [\"{stem}.h\"]\n";
    let main = "#include <cstdio>\n#include \"answer.h\"\nint main() { std::printf(\"%d\\n\", ANSWER); }\n";
    let p = project(rules, main).file("data/answer.txt", "#define ANSWER 42\n");
    let run = p.cuno(&["-q", "run", "--compiler", name]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(run.stdout.trim(), "42");

    let checked = project(rules, main).file("data/answer.txt", "#define ANSWER 42\n");
    let run = checked.cuno(&["check", "--compiler", name]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
}

/// What a rule makes no longer, once its input is gone, is removed before
/// the rules run, so an include cannot find it: the source that includes
/// it fails to compile rather than building against it.
///
/// Mutation: keep the generated-files directory as it is; this test fails.
#[test]
fn an_output_no_rule_makes_is_removed() {
    if compiler().is_none() {
        return;
    }
    let p = project(
        "[[build.rule]]\ninputs = [\"data/*.txt\"]\n\
         command = [\"tools/tool.exe\", \"copy\", \"{in}\", \"{out}\"]\noutputs = [\"{stem}.h\"]\n",
        "#include \"a.h\"\nint main() { return A; }\n",
    )
    .file("data/a.txt", "#define A 0\n")
    .file("data/b.txt", "#define B 0\n");
    assert_eq!(build(&p).code, Some(0));
    std::fs::remove_file(p.path().join("data/a.txt")).unwrap();
    let run = build(&p);
    assert!(!gen_dir(&p).join("a.h").exists());
    assert!(gen_dir(&p).join("b.h").exists());
    assert_eq!(run.code, Some(1), "{}", run.stderr);
}

/// Editing a rule's input recompiles nothing that does not include what
/// it makes: a compile waits for the rules, but their outputs are not its
/// inputs.
///
/// Mutation: record a rule's output as an input of every compile that
/// waits for it; this test fails.
#[test]
fn a_rule_s_change_recompiles_only_what_reads_its_output() {
    if compiler().is_none() {
        return;
    }
    let p = project(
        "[[build.rule]]\ninputs = [\"data/*.txt\"]\n\
         command = [\"tools/tool.exe\", \"copy\", \"{in}\", \"{out}\"]\noutputs = [\"{stem}.bin\"]\n",
        MAIN,
    )
    .file("data/x.txt", "x1");
    assert_eq!(build(&p).code, Some(0));
    rewrite(&p.path().join("data/x.txt"), "x2", 3600);
    let run = p.cuno(&["build", "-v", "--compiler", compiler().unwrap()]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(run.stderr.contains("tool.exe"), "{}", run.stderr);
    assert!(!run.stderr.contains("main.cpp"), "{}", run.stderr);
}

/// A rule under `[profile.release.build]` runs in a release build only.
///
/// Mutation: plan `[build]`'s rules alone, or every layer's; this test
/// fails.
#[test]
fn a_profile_s_rule_runs_in_that_profile_only() {
    if compiler().is_none() {
        return;
    }
    let p = project(
        "[[profile.release.build.rule]]\ninputs = [\"data/*.txt\"]\n\
         command = [\"tools/tool.exe\", \"copy\", \"{in}\", \"{out}\"]\noutputs = [\"{stem}.bin\"]\n",
        MAIN,
    )
    .file("data/x.txt", "x");
    assert_eq!(build(&p).code, Some(0));
    assert_eq!(runs(&p), Vec::<String>::new(), "a dev build");
    let run = p.cuno(&["build", "--release", "--compiler", compiler().unwrap()]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(runs(&p), ["data/x.txt"], "a release build");
}

/// A pattern never matches a file in the output directory.
///
/// Mutation: walk into the output directory for inputs; this test fails.
#[test]
fn an_input_is_never_in_the_output_directory() {
    if compiler().is_none() {
        return;
    }
    let p = project(
        "[[build.rule]]\ninputs = [\"**/*.txt\"]\n\
         command = [\"tools/tool.exe\", \"copy\", \"{in}\", \"{out}\"]\noutputs = [\"{dir}/{stem}.bin\"]\n",
        MAIN,
    )
    .file("data/x.txt", "x")
    .file("target/old/y.txt", "y");
    assert_eq!(build(&p).code, Some(0));
    assert_eq!(runs(&p), ["data/x.txt"]);
}

/// What the spec finds when the build is planned stops it with exit code 3,
/// naming the rule's place in `Cuno.toml` and how to fix it, before
/// anything runs.
///
/// Mutation: accept any one of these cases, run rules before planning
/// them all, or drop the help; this test fails.
#[test]
fn what_planning_finds_stops_the_build_before_anything_runs() {
    if compiler().is_none() {
        return;
    }
    let rule = |inputs: &str, program: &str, outputs: &str| {
        format!(
            "[[build.rule]]\ninputs = [\"shaders/*.glsl\"]\n\
             command = [\"tools/tool.exe\", \"copy\", \"{{in}}\", \"{{out}}\"]\noutputs = [\"{{stem}}.spv\"]\n\
             [[build.rule]]\ninputs = [{inputs}]\ncommand = [\"{program}\", \"copy\", \"{{in}}\", \"{{gendir}}\"]\noutputs = [{outputs}]\n"
        )
    };
    for (rules, why) in [
        (
            rule("\"none/*.x\"", "tools/tool.exe", "\"{stem}.y\""),
            "`none/*.x` in `inputs` of the rule matches no file",
        ),
        (
            rule("\"a/*.x\", \"b/*.x\"", "tools/tool.exe", "\"{stem}.y\""),
            "would both make",
        ),
        // One file where names compare without case (Windows).
        #[cfg(windows)]
        (
            rule("\"a/*.x\"", "tools/tool.exe", "\"{stem}.y\", \"{stem}.Y\""),
            "twice for a/x.x",
        ),
        (
            rule("\"shaders/*.glsl\"", "tools/tool.exe", "\"{stem}.spv\""),
            "would both make",
        ),
        (
            rule("\"a/*.x\"", "tools/tool.exe", "\"s.spv/{stem}.y\""),
            "which shaders/s.glsl makes as a file",
        ),
        (
            rule("\"top.x\"", "tools/tool.exe", "\"{dir}\""),
            "is the generated-files directory itself",
        ),
        (
            rule("\"a/*.x\"", "no-such-tool-cuno", "\"{stem}.y\""),
            "is not found on PATH",
        ),
    ] {
        let p = project(&rules, MAIN)
            .file("shaders/s.glsl", "s")
            .file("a/x.x", "a")
            .file("b/x.x", "b")
            .file("top.x", "t");
        let run = build(&p);
        assert_eq!(run.code, Some(3), "{why}: {}", run.stderr);
        assert!(run.stderr.contains(why), "{why}: {}", run.stderr);
        assert!(
            run.stderr.contains("--> Cuno.toml:"),
            "{why}: {}",
            run.stderr
        );
        assert!(run.stderr.contains("\nhelp: "), "{why}: {}", run.stderr);
        assert_eq!(runs(&p), Vec::<String>::new(), "{why}: a rule ran");
    }
}

/// A rule whose command fails, or that succeeds without writing what it
/// declares, fails the build with exit code 1, saying why.
///
/// Mutation: accept a rule's success without its outputs; this test
/// fails.
#[test]
fn a_rule_that_fails_or_writes_nothing_fails_the_build() {
    if compiler().is_none() {
        return;
    }
    for (mode, why) in [("fail", "boom"), ("skip", "did not write")] {
        let p = project(
            &format!(
                "[[build.rule]]\ninputs = [\"data/*.txt\"]\n\
                 command = [\"tools/tool.exe\", \"{mode}\", \"{{in}}\", \"{{out}}\"]\noutputs = [\"{{stem}}.bin\"]\n"
            ),
            MAIN,
        )
        .file("data/x.txt", "x");
        let run = build(&p);
        assert_eq!(run.code, Some(1), "{mode}: {}", run.stderr);
        assert!(run.stderr.contains(why), "{mode}: {}", run.stderr);
    }
}

/// An output left by an earlier run never passes for one this run wrote:
/// a rule starts with none of its outputs.
///
/// Mutation: keep a rule's outputs from before it runs; this test fails.
#[test]
fn an_old_output_does_not_pass_for_a_new_one() {
    if compiler().is_none() {
        return;
    }
    let rules = |mode: &str| {
        format!(
            "[[build.rule]]\ninputs = [\"data/*.txt\"]\n\
             command = [\"tools/tool.exe\", \"{mode}\", \"{{in}}\", \"{{out}}\"]\noutputs = [\"{{stem}}.bin\"]\n"
        )
    };
    let p = project(&rules("copy"), MAIN).file("data/x.txt", "x");
    assert_eq!(build(&p).code, Some(0));
    rewrite(
        &p.path().join("Cuno.toml"),
        &format!(
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\n{}",
            rules("skip")
        ),
        3600,
    );
    let run = build(&p);
    assert_eq!(run.code, Some(1), "{}", run.stderr);
    assert!(run.stderr.contains("did not write"), "{}", run.stderr);
}

/// Rules that turn `gen/*.hin` into headers, `gen/*.cin` into C++
/// sources, and `gen/*.two` into a C++ source and, as its second output, a
/// C source; a `main.cpp` that prints what the generated sources define.
fn generating_project() -> Project {
    project(
        "[[build.rule]]\ninputs = [\"gen/*.hin\"]\n\
         command = [\"tools/tool.exe\", \"copy\", \"{in}\", \"{out}\"]\noutputs = [\"{stem}.h\"]\n\
         [[build.rule]]\ninputs = [\"gen/*.cin\"]\n\
         command = [\"tools/tool.exe\", \"copy\", \"{in}\", \"{out}\"]\noutputs = [\"{stem}.cpp\"]\n\
         [[build.rule]]\ninputs = [\"gen/*.two\"]\n\
         command = [\"tools/tool.exe\", \"two\", \"{in}\", \"{gendir}/{stem}_a.cpp\", \"{gendir}/{stem}_b.c\"]\n\
         outputs = [\"{stem}_a.cpp\", \"{stem}_b.c\"]\n",
        "#include <cstdio>\n#include \"answer.h\"\n\
         int main() { std::printf(\"%d %d %d\\n\", answer(), from_cpp(), from_c()); }\n",
    )
    .file(
        "gen/answer.hin",
        "#pragma once\nint answer();\nint from_cpp();\nextern \"C\" int from_c();\n",
    )
    .file(
        "gen/answer.cin",
        "#include \"answer.h\"\nint answer() { return 42; }\n",
    )
    // One input both outputs are copied from: each defines the function its
    // own language sees, and the other's guard leaves the rest out.
    .file(
        "gen/both.two",
        "#ifdef __cplusplus\nint from_cpp() { return 1; }\n#else\nint from_c(void) { return 2; }\n#endif\n",
    )
}

/// The C++ and C sources rules make, a rule's second output's included,
/// are compiled with the package's body and linked into its program, in
/// every profile, by `cuno check`, and into its tests; also when the output
/// directory is outside the project, where their objects are named from
/// the generated-files directory.
///
/// Mutations:
/// - leave generated sources out of the body
/// - leave them out of a release build or a check
/// - leave out a rule's second output
/// - leave out a rule's C output
/// - add them to compile_commands.json's sources twice
///
/// Each of these makes this test fail.
#[test]
fn a_generated_source_is_compiled_with_the_package() {
    let Some(name) = compiler() else { return };
    let p = generating_project().file(
        "tests/t.cpp",
        "#include <cuno/test.h>\n#include \"answer.h\"\ncuno_test(\"gen\") { cuno_check_eq(answer(), 42); }\n",
    );
    for profile in [&[][..], &["--release"][..]] {
        let mut args = vec!["-q", "run", "--compiler", name];
        args.extend(profile);
        let run = p.cuno(&args);
        assert_eq!(run.code, Some(0), "{profile:?}: {}", run.stderr);
        assert_eq!(run.stdout.trim(), "42 1 2", "{profile:?}");
    }
    for command in ["check", "test"] {
        let run = p.cuno(&[command, "--compiler", name]);
        assert_eq!(run.code, Some(0), "{command}: {}", run.stderr);
    }
    // A check of a project never checked names each source it compiles, so
    // a missing one is a missing line. On `p`, the check above may have
    // left them up to date, and then none is named.
    let fresh = generating_project();
    let run = fresh.cuno(&["check", "-v", "--compiler", name]);
    for source in ["answer.cpp", "both_a.cpp", "both_b.c"] {
        assert!(run.stderr.contains(source), "{source}: {}", run.stderr);
    }

    // compile_commands.json describes each generated source once.
    let compdb = std::fs::read_to_string(p.path().join("compile_commands.json")).unwrap();
    let entries: Vec<serde_json::Value> = serde_json::from_str(&compdb).unwrap();
    let answer = (entries.iter())
        .filter(|e| e["file"].as_str().unwrap().ends_with("answer.cpp"))
        .count();
    assert_eq!(answer, 1, "{compdb}");

    let elsewhere = p.path().parent().unwrap().join("elsewhere");
    let elsewhere = elsewhere.to_string_lossy().into_owned();
    let run = p.cuno(&["-q", "run", "--compiler", name, "--target-dir", &elsewhere]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(run.stdout.trim(), "42 1 2");
}

/// The library body checks count what rules make: a static library whose
/// only source is generated builds, and a header-only library whose rule
/// makes a source is refused, naming it, with exit code 3, by a build and
/// by lint's compile_commands.json alike.
///
/// Mutation: check the body before generated sources are added; this test
/// fails.
#[test]
fn a_library_body_counts_what_rules_make() {
    let Some(name) = compiler() else { return };
    let rule = "[[build.rule]]\ninputs = [\"gen/*.cin\"]\n\
                command = [\"tools/tool.exe\", \"copy\", \"{in}\", \"{out}\"]\noutputs = [\"{stem}.cpp\"]\n";
    let library = |kind: &str| {
        let p = Project::new()
            .file(
                "Cuno.toml",
                &format!(
                    "[package]\nname = \"app\"\nversion = \"0.1.0\"\n[lib]\nkind = \"{kind}\"\n{rule}"
                ),
            )
            .file("include/app/app.h", "int answer();\n")
            .file("gen/answer.cin", "int answer() { return 42; }\n");
        let tools = p.path().join("tools");
        std::fs::create_dir_all(&tools).unwrap();
        put_tool(&tools.join("tool.exe"));
        p
    };
    let p = library("static");
    let run = p.cuno(&["build", "--compiler", name]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let archive = if cfg!(windows) { "app.lib" } else { "libapp.a" };
    assert!(p.path().join("target/debug/lib").join(archive).is_file());

    let p = library("header-only");
    let run = p.cuno(&["build", "--compiler", name]);
    assert_eq!(run.code, Some(3), "{}", run.stderr);
    assert!(
        run.stderr
            .contains("target/debug/gen/app/answer.cpp is a source of the package body"),
        "{}",
        run.stderr
    );
}

/// A rule's program is looked for wherever rules run: `cuno lint` and a
/// dependency's allowed rules stop at a program not on `PATH`, as the
/// package's own rules stop the build; only the editor commands leave it
/// unchecked (`docs/en/specs/build.md`, "Custom rules").
///
/// Mutations:
/// - plan the rules `cuno lint` runs without looking for their programs
/// - plan a dependency's rules for a build without looking for their
///   programs
///
/// Each makes this test fail.
#[test]
fn a_program_not_found_stops_lint_and_a_dependency_s_rules() {
    let Some(name) = compiler() else { return };
    let missing = "[[build.rule]]\ninputs = [\"data/*.txt\"]\n\
                   command = [\"no-such-tool-cuno\", \"{in}\", \"{out}\"]\noutputs = [\"{stem}.h\"]\n";
    if require_llvm_tool("clang-tidy").is_some() {
        let own = project(missing, MAIN).file("data/x.txt", "x");
        let run = own.cuno(&["lint", "--compiler", name]);
        assert_eq!(run.code, Some(3), "{}", run.stderr);
        assert!(
            run.stderr.contains("is not found on PATH"),
            "{}",
            run.stderr
        );
    }
    let dependency = project(
        "[dependencies]\nlib = { path = \"lib\", allow-build = true }\n",
        MAIN,
    )
    .file(
        "lib/Cuno.toml",
        &format!(
            "[package]\nname = \"lib\"\nversion = \"0.1.0\"\n\n[lib]\nkind = \"header-only\"\n\n{missing}"
        ),
    )
    .file("lib/data/x.txt", "x");
    let run = build(&dependency);
    assert_eq!(run.code, Some(3), "{}", run.stderr);
    assert!(
        run.stderr.contains("is not found on PATH"),
        "{}",
        run.stderr
    );
}

/// A build stopped by a rule whose program is not found still writes
/// compile_commands.json, before it reports the error with the same exit
/// code (`docs/en/specs/build.md`, "Output").
///
/// Mutation: return the planning error before compile_commands.json is
/// written; this test fails.
#[test]
fn a_build_stopped_by_a_rule_still_writes_compile_commands() {
    if compiler().is_none() {
        return;
    }
    let p = project(
        "[[build.rule]]\ninputs = [\"data/*.txt\"]\n\
         command = [\"no-such-tool-cuno\", \"{in}\", \"{out}\"]\noutputs = [\"{stem}.h\"]\n",
        MAIN,
    )
    .file("data/v.txt", "v");
    let run = build(&p);
    assert_eq!(run.code, Some(3), "{}", run.stderr);
    assert!(
        run.stderr.contains("is not found on PATH"),
        "{}",
        run.stderr
    );
    let compdb = std::fs::read_to_string(p.path().join("compile_commands.json")).unwrap();
    assert!(compdb.contains("main.cpp"), "{compdb}");
}

/// `cuno lint` runs the rules first, on a project never built, so a source
/// that includes what they make is analysed; compile_commands.json
/// describes the generated source, and the generated-files directory right
/// after `src/` as the build has it; lint does not analyse the generated
/// source, which is not the package's code. A rule no longer made is
/// removed before the rules run, as a build removes it.
///
/// Mutation: run no rules in lint; leave the generated source or the
/// generated-files directory out of compile_commands.json, or put the
/// directory anywhere but after `src/`; analyse the generated source; or
/// leave an output no rule makes; this test fails.
#[test]
fn lint_runs_the_rules_and_leaves_what_they_make_alone() {
    if require_llvm_tool("clang-tidy").is_none() {
        return;
    }
    let Some(name) = compiler() else { return };
    let p = generating_project();
    let run = p.cuno(&["lint", "--compiler", name]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(run.stderr.contains("Linted 1 file"), "{}", run.stderr);

    let text = std::fs::read_to_string(p.path().join("compile_commands.json")).unwrap();
    let commands: serde_json::Value = serde_json::from_str(&text).unwrap();
    let entries = commands.as_array().unwrap();
    let files: Vec<&str> = entries
        .iter()
        .map(|e| e["file"].as_str().unwrap())
        .collect();
    assert!(
        files
            .iter()
            .any(|f| f.ends_with(&native("gen/app/answer.cpp"))),
        "{files:?}"
    );
    // Each entry's include directories, as `/I` (cl) or `-I` (clang) has them.
    let src = p.path().join("src");
    let gen_dir = gen_dir(&p);
    for entry in entries {
        let dirs: Vec<PathBuf> = entry["arguments"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|a| {
                let a = a.as_str()?;
                a.strip_prefix("/I")
                    .or_else(|| a.strip_prefix("-I"))
                    .map(PathBuf::from)
            })
            .collect();
        assert_eq!(dirs[..2], [src.clone(), gen_dir.clone()], "{entry}");
    }

    // The header rule's output renamed: the old header goes.
    let manifest = p.path().join("Cuno.toml");
    let toml = std::fs::read_to_string(&manifest).unwrap();
    std::fs::write(&manifest, toml.replacen("{stem}.h\"", "{stem}.hh\"", 1)).unwrap();
    let run = p.cuno(&["lint", "--compiler", name]);
    assert!(!gen_dir.join("answer.h").exists(), "{}", run.stderr);
    assert!(gen_dir.join("answer.hh").is_file(), "{}", run.stderr);
}

/// A rule that fails stops `cuno lint` with exit code 1 and its output
/// shown, before anything is analysed; compile_commands.json is written
/// all the same, as a build writes it (`build.md`, "Output").
///
/// Mutation: go on past a failed rule; drop its output; or write
/// compile_commands.json only after the rules ran; this test fails.
#[test]
fn a_rule_that_fails_stops_lint_after_compile_commands_is_written() {
    if require_llvm_tool("clang-tidy").is_none() {
        return;
    }
    let Some(name) = compiler() else { return };
    let p = project(
        "[[build.rule]]\ninputs = [\"gen/*.hin\"]\n\
         command = [\"tools/tool.exe\", \"fail\", \"{in}\", \"{out}\"]\noutputs = [\"{stem}.h\"]\n",
        MAIN,
    )
    .file("gen/a.hin", "");
    let run = p.cuno(&["lint", "--compiler", name]);
    assert_eq!(run.code, Some(1), "{}", run.stderr);
    assert!(run.stderr.contains("boom"), "{}", run.stderr);
    assert!(!run.stderr.contains("Linted"), "{}", run.stderr);
    assert!(p.path().join("compile_commands.json").is_file());
}

/// A build of another profile goes on when the dev build's rules cannot be
/// planned, which only compile_commands.json needs, and says why the file
/// was not written.
///
/// Mutation: say nothing when the dev rules cannot be planned; this test
/// fails.
#[test]
fn a_dev_rule_that_cannot_be_planned_only_warns_in_another_profile() {
    let Some(name) = compiler() else { return };
    let p = project(
        "[[profile.dev.build.rule]]\ninputs = [\"none/*.x\"]\n\
         command = [\"tools/tool.exe\", \"copy\", \"{in}\", \"{out}\"]\noutputs = [\"{stem}.h\"]\n",
        MAIN,
    );
    let run = p.cuno(&["build", "--release", "--compiler", name]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(
        run.stderr
            .contains("warning: could not write compile_commands.json")
            && run.stderr.contains("matches no file"),
        "{}",
        run.stderr
    );
}

/// A static library `lib` at `lib/` whose rules make `answer.h`,
/// `which.h` and `answer.cpp`, with its own `tools/tool.exe`, used by a
/// package whose `[dependencies]` entry is `lib = { path = "lib"<entry> }`
/// and whose program prints what the generated source defines, what `lib`
/// does, and whether it finds the `which.h` `lib` finds (1).
fn dependent(entry: &str) -> Project {
    let p = project(
        &format!("[dependencies]\nlib = {{ path = \"lib\"{entry} }}\n"),
        "#include <cstdio>\n#include \"answer.h\"\n#include <lib.h>\n#include <which.h>\n\
         int main() { std::printf(\"%d %d %d\\n\", answer(), lib(), WHICH == which_lib()); }\n",
    );
    with_generating_lib(p, "lib")
}

/// Adds the generating library of [`dependent`] at `dir`. Its header rule
/// is slow, so a compile that does not wait for it fails.
fn with_generating_lib(p: Project, dir: &str) -> Project {
    let p = p
        .file(
            &format!("{dir}/Cuno.toml"),
            "[package]\nname = \"lib\"\nversion = \"0.1.0\"\n[lib]\n\
             [[build.rule]]\ninputs = [\"gen/*.hin\"]\n\
             command = [\"tools/tool.exe\", \"slow\", \"{in}\", \"{out}\"]\noutputs = [\"{stem}.h\"]\n\
             [[build.rule]]\ninputs = [\"gen/*.cin\"]\n\
             command = [\"tools/tool.exe\", \"copy\", \"{in}\", \"{out}\"]\noutputs = [\"{stem}.cpp\"]\n",
        )
        .file(
            &format!("{dir}/src/lib.cpp"),
            "#include \"answer.h\"\n#include <which.h>\n\
             int lib() { return answer() - 41; }\nint which_lib() { return WHICH; }\n",
        )
        .file(&format!("{dir}/include/lib.h"), "int lib();\nint which_lib();\n")
        // A name in both its public headers and its generated files.
        .file(&format!("{dir}/include/which.h"), "#define WHICH 1\n")
        .file(&format!("{dir}/gen/which.hin"), "#define WHICH 2\n")
        .file(&format!("{dir}/gen/answer.hin"), "#pragma once\nint answer();\n")
        .file(
            &format!("{dir}/gen/answer.cin"),
            "#include \"answer.h\"\nint answer() { return 42; }\n",
        );
    let tools = p.path().join(dir).join("tools");
    std::fs::create_dir_all(&tools).unwrap();
    put_tool(&tools.join("tool.exe"));
    p
}

/// A dependency allowed to run its rules runs each once, in its own root
/// with paths from there, into its generated-files directory in the
/// project's output directory; the C++ source they make is compiled into
/// its library, and the package that uses it includes the header they
/// make. Built again, nothing runs.
///
/// Mutation: run a dependency's rules in the project's root; leave what
/// they make out of its body; leave its generated-files directory off the
/// dependent's include path; let a dependent compile before them; or run
/// them again when nothing changed; this test fails.
#[test]
fn an_allowed_dependency_s_rules_run_in_its_own_root() {
    let Some(name) = compiler() else { return };
    let p = dependent(", allow-build = true");
    let run = p.cuno(&["-q", "run", "--compiler", name]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(run.stdout.trim(), "42 1 1");
    assert_eq!(
        runs_in(&p.path().join("lib")),
        ["gen/answer.cin", "gen/answer.hin", "gen/which.hin"]
    );
    assert!(p.path().join("target/debug/gen/lib/answer.h").is_file());

    let run = p.cuno(&["-q", "run", "--compiler", name]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(runs_in(&p.path().join("lib")), Vec::<String>::new());
}

/// `cuno check` and `cuno lint` build no dependency, but run an allowed
/// dependency's rules, so a source that includes what they make is checked
/// and analysed on a project never built; compile_commands.json has the
/// dependency's generated-files directory on the include path.
///
/// Mutation: run no dependency rule in a check, or in lint (where
/// clang-tidy is found); or leave the directory out of
/// compile_commands.json; this test fails.
#[test]
fn check_and_lint_run_an_allowed_dependency_s_rules() {
    let Some(name) = compiler() else { return };
    let p = dependent(", allow-build = true");
    let run = p.cuno(&["check", "--compiler", name]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let commands = std::fs::read_to_string(p.path().join("compile_commands.json")).unwrap();
    // JSON doubles each `\`.
    let generated = native("/gen/lib\"").replace('\\', "\\\\");
    assert!(commands.contains(&generated), "{commands}");

    if require_llvm_tool("clang-tidy").is_none() {
        return;
    }
    let p = dependent(", allow-build = true");
    let run = p.cuno(&["lint", "--compiler", name]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(p.path().join("target/debug/gen/lib/answer.h").is_file());
}

/// `cuno lint` shows the rules it runs as a build does: each package's
/// line, a dependency's with its source as `cuno tree` shows it, before
/// its first step (`docs/en/specs/commands.md`, "`cuno lint`"). The rules
/// run before clang-tidy is looked for, so this holds without it.
///
/// Mutation: run lint's rules without the dependencies' sources, or
/// without the package lines; this test fails.
#[test]
fn lint_shows_the_packages_whose_rules_it_runs() {
    let Some(name) = compiler() else { return };
    let p = dependent(", allow-build = true");
    let run = p.cuno(&["lint", "--compiler", name]);
    assert!(
        run.stderr.contains("   Compiling lib v0.1.0 (path lib)\n"),
        "{}",
        run.stderr
    );
}

/// A dependency with rules and no `allow-build = true` in the project's
/// own `[dependencies]` stops a build, a check and lint before anything
/// runs, with exit code 3, naming it and how to allow it.
///
/// Mutation: run a dependency's rules without the permission, or look for
/// it only when dependencies are built; this test fails.
#[test]
fn a_dependency_s_rules_run_only_when_allowed() {
    let Some(name) = compiler() else { return };
    let lint = require_llvm_tool("clang-tidy").is_some();
    for entry in ["", ", allow-build = false"] {
        let p = dependent(entry);
        for command in ["build", "check", "lint"] {
            if command == "lint" && !lint {
                continue;
            }
            let run = p.cuno(&[command, "--compiler", name]);
            assert_eq!(run.code, Some(3), "{command}: {}", run.stderr);
            assert!(
                run.stderr.contains(
                    "the dependency `lib` has custom rules, which run only with `allow-build = true`"
                ) && run
                    .stderr
                    .contains("add `allow-build = true` to `lib` in [dependencies]"),
                "{command}: {}",
                run.stderr
            );
            assert_eq!(runs_in(&p.path().join("lib")), Vec::<String>::new());
        }
    }
}

/// Only the project's own permission counts: a dependency's dependency
/// allowed by that dependency alone is refused, naming who uses it; named
/// in the project's own `[dependencies]` with `allow-build = true`, its
/// rules run, and what they make is on the include path of every package
/// above it.
///
/// Mutation: count the permission a dependency gives its own dependencies;
/// or put a dependency's generated-files directory only on its direct
/// dependents' include path; this test fails.
#[test]
fn only_the_project_allows_a_dependency_s_dependency() {
    let Some(name) = compiler() else { return };
    let main = "#include <cstdio>\n#include \"answer.h\"\n#include <mid.h>\n\
                int main() { std::printf(\"%d %d\\n\", answer(), mid()); }\n";
    let with_mid = |dependencies: &str| {
        let p = project(dependencies, main)
            .file(
                "mid/Cuno.toml",
                "[package]\nname = \"mid\"\nversion = \"0.1.0\"\n[lib]\n\
                 [dependencies]\nlib = { path = \"../lib\", allow-build = true }\n",
            )
            .file("mid/src/mid.cpp", "int mid() { return 2; }\n")
            .file("mid/include/mid.h", "int mid();\n");
        with_generating_lib(p, "lib")
    };

    let p = with_mid("[dependencies]\nmid = { path = \"mid\" }\n");
    let run = p.cuno(&["build", "--compiler", name]);
    assert_eq!(run.code, Some(3), "{}", run.stderr);
    assert!(
        run.stderr.contains(
            "the dependency `lib` (used by `mid`) has custom rules, which run only when this project allows them"
        ) && run.stderr.contains(
            "add `lib` to [dependencies] from the same source, with `allow-build = true`"
        ),
        "{}",
        run.stderr
    );
    assert_eq!(runs_in(&p.path().join("lib")), Vec::<String>::new());

    let p = with_mid(
        "[dependencies]\nmid = { path = \"mid\" }\nlib = { path = \"lib\", allow-build = true }\n",
    );
    let run = p.cuno(&["-q", "run", "--compiler", name]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(run.stdout.trim(), "42 2");

    // `top` uses `mid`, which uses `lib`: `top` includes what `lib`'s rules
    // make, two levels down.
    let p = with_mid(
        "[dependencies]\ntop = { path = \"top\" }\nlib = { path = \"lib\", allow-build = true }\n",
    )
    .file(
        "top/Cuno.toml",
        "[package]\nname = \"top\"\nversion = \"0.1.0\"\n[lib]\n\
         [dependencies]\nmid = { path = \"../mid\" }\n",
    )
    .file(
        "top/src/top.cpp",
        "#include \"answer.h\"\nint top() { return answer() + 1; }\n",
    )
    .file("top/include/top.h", "int top();\n");
    let run = p.cuno(&["build", "--compiler", name]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
}

/// [`dependent`] with `lib`'s Cuno.toml rewritten by `edit`.
fn dependent_with(edit: impl Fn(&str) -> String) -> Project {
    let p = dependent(", allow-build = true");
    let manifest = p.path().join("lib/Cuno.toml");
    let text = std::fs::read_to_string(&manifest).unwrap();
    std::fs::write(&manifest, edit(&text)).unwrap();
    p
}

/// An allowed dependency's rules follow the build as the package's own
/// do: a release build runs them into the release directory; a rule that
/// fails fails the build and lint naming the dependency, with its output;
/// and an output no rule makes any more is removed before anything
/// compiles, by a build and by lint.
///
/// Mutation: plan a dependency's rules for the dev profile alone; name the
/// project, or nothing, for a dependency's failed rule, in a build or in
/// lint; or keep a dependency's orphans in a build or in lint; this test
/// fails.
#[test]
fn an_allowed_dependency_s_rules_follow_the_build() {
    let Some(name) = compiler() else { return };
    let lint = require_llvm_tool("clang-tidy").is_some();

    let p = dependent(", allow-build = true");
    let run = p.cuno(&["-q", "run", "--release", "--compiler", name]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(p.path().join("target/release/gen/lib/answer.h").is_file());
    assert!(!p.path().join("target/debug/gen/lib").exists());

    let failing = dependent_with(|toml| toml.replacen("\"copy\"", "\"fail\"", 1));
    for command in ["build", "lint"] {
        if command == "lint" && !lint {
            continue;
        }
        let run = failing.cuno(&[command, "--compiler", name]);
        assert_eq!(run.code, Some(1), "{command}: {}", run.stderr);
        assert!(
            run.stderr.contains("boom") && run.stderr.contains("could not compile `lib`"),
            "{command}: {}",
            run.stderr
        );
    }

    for command in ["build", "lint"] {
        if command == "lint" && !lint {
            continue;
        }
        let p = dependent(", allow-build = true");
        let run = p.cuno(&[command, "--compiler", name]);
        assert_eq!(run.code, Some(0), "{command}: {}", run.stderr);
        let gen_dir = p.path().join("target/debug/gen/lib");
        assert!(gen_dir.join("answer.cpp").is_file());
        let manifest = p.path().join("lib/Cuno.toml");
        let text = std::fs::read_to_string(&manifest).unwrap();
        std::fs::write(&manifest, text.replace("{stem}.cpp", "{stem}_gen.cpp")).unwrap();
        let run = p.cuno(&[command, "--compiler", name]);
        assert_eq!(run.code, Some(0), "{command}: {}", run.stderr);
        assert!(!gen_dir.join("answer.cpp").exists(), "{command}");
        assert!(gen_dir.join("answer_gen.cpp").is_file(), "{command}");
    }
}

/// A dependency's generated-files directory is on the include path of the
/// packages that depend on it and of no other, right before that
/// dependency's public headers, in compile_commands.json as in the build;
/// a refusal names the rule's place in the dependency's Cuno.toml.
///
/// Mutation: put a dependency's generated-files directory on every
/// package's include path, or anywhere but right before its public
/// headers; or drop the place from the refusal; this test fails.
#[test]
fn a_dependency_s_generated_files_are_searched_where_it_is() {
    let Some(name) = compiler() else { return };
    let p = dependent(", allow-build = true")
        .file(
            "other/Cuno.toml",
            "[package]\nname = \"other\"\nversion = \"0.1.0\"\n[lib]\n",
        )
        .file("other/src/other.cpp", "int other() { return 3; }\n")
        .file("other/include/other.h", "int other();\n");
    let manifest = p.path().join("Cuno.toml");
    let text = std::fs::read_to_string(&manifest).unwrap();
    std::fs::write(
        &manifest,
        text.replace(
            "[dependencies]\n",
            "[dependencies]\nother = { path = \"other\" }\n",
        ),
    )
    .unwrap();
    let run = p.cuno(&["build", "-v", "--compiler", name]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let other = run
        .stderr
        .lines()
        .find(|line| line.contains("other.cpp"))
        .unwrap_or_else(|| panic!("{}", run.stderr));
    assert!(!other.contains(r"gen\lib"), "{other}");

    let text = std::fs::read_to_string(p.path().join("compile_commands.json")).unwrap();
    let commands: serde_json::Value = serde_json::from_str(&text).unwrap();
    let main = commands
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["file"].as_str().unwrap().ends_with("main.cpp"))
        .unwrap();
    let dirs: Vec<PathBuf> = main["arguments"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|a| {
            let a = a.as_str()?;
            a.strip_prefix("/I")
                .or_else(|| a.strip_prefix("-I"))
                .map(PathBuf::from)
        })
        .collect();
    let at = |dir: PathBuf| dirs.iter().position(|d| *d == dir);
    let generated = at(p.path().join("target/debug/gen/lib")).unwrap_or_else(|| panic!("{dirs:?}"));
    let public = at(p.path().join("lib/include")).unwrap_or_else(|| panic!("{dirs:?}"));
    assert_eq!(generated + 1, public, "{dirs:?}");

    let refused = dependent("");
    let run = refused.cuno(&["build", "--compiler", name]);
    assert_eq!(run.code, Some(3), "{}", run.stderr);
    assert!(
        run.stderr.contains(&native("lib/Cuno.toml")),
        "{}",
        run.stderr
    );
}

/// A rule with `allow-empty = true` whose patterns match no file builds and
/// runs nothing, and runs once a file it matches appears; the same rule
/// without it is refused, naming the pattern (`build.md`, "Custom rules",
/// "Errors").
///
/// Mutation: drop the error for every rule; ignore `allow-empty`; this
/// test fails.
#[test]
fn a_rule_may_be_written_before_its_sources() {
    if compiler().is_none() {
        return;
    }
    let rule = |extra: &str| {
        format!(
            "[[build.rule]]\ninputs = [\"shaders/cs/*.hlsl\"]\n\
             command = [\"tools/tool.exe\", \"copy\", \"{{in}}\", \"{{out}}\"]\noutputs = [\"{{stem}}.cso\"]\n{extra}"
        )
    };
    let p = project(&rule("allow-empty = true\n"), MAIN);
    let run = build(&p);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(runs(&p).is_empty());
    std::fs::create_dir_all(p.path().join("shaders/cs")).unwrap();
    std::fs::write(p.path().join("shaders/cs/blur.hlsl"), "x").unwrap();
    let run = build(&p);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(runs(&p), ["shaders/cs/blur.hlsl"]);

    let strict = project(&rule(""), MAIN);
    let run = build(&strict);
    assert_eq!(run.code, Some(3), "{}", run.stderr);
    assert!(
        run.stderr
            .contains("`shaders/cs/*.hlsl` in `inputs` of the rule matches no file"),
        "{}",
        run.stderr
    );
}

/// A rule's `commands` run in order for each input: the first writes the
/// output, the second only the dependency file, as dxc's two runs do, and
/// the rule runs again when a file the dependency file names changes and
/// not otherwise; editing only the second command runs it again too
/// (`build.md`, "Custom rules", "Several commands").
///
/// Mutation: run only the first command; leave the later commands out of
/// what the rule records; this test fails.
#[test]
fn a_rule_s_commands_run_in_order() {
    if compiler().is_none() {
        return;
    }
    let rule = |extra: &str| {
        format!(
            "[[build.rule]]\ninputs = [\"shaders/*.hlsl\"]\n\
             commands = [[\"tools/tool.exe\", \"copy\", \"{{in}}\", \"{{out}}\"], \
             [\"tools/tool.exe\", \"dep\", \"{{in}}\", \"{{depfile}}\", \"inc/common.h\"{extra}]]\n\
             outputs = [\"{{stem}}.cso\"]\n"
        )
    };
    let p = project(&rule(""), MAIN)
        .file("shaders/blur.hlsl", "b1")
        .file("inc/common.h", "c1");
    rewrite(&p.path().join("inc/common.h"), "c1", 60);
    let first = build(&p);
    assert_eq!(first.code, Some(0), "{}", first.stderr);
    assert_eq!(runs(&p), ["shaders/blur.hlsl", "shaders/blur.hlsl"]);
    assert_eq!(
        std::fs::read_to_string(gen_dir(&p).join("blur.cso")).unwrap(),
        "b1"
    );
    let again = build(&p);
    assert_eq!(again.code, Some(0), "{}", again.stderr);
    assert!(runs(&p).is_empty());
    // The file only the second command's dependency file names.
    rewrite(&p.path().join("inc/common.h"), "c2", 30);
    let changed = build(&p);
    assert_eq!(changed.code, Some(0), "{}", changed.stderr);
    assert_eq!(runs(&p), ["shaders/blur.hlsl", "shaders/blur.hlsl"]);
    // Only the second command edited.
    let p = p.file(
        "Cuno.toml",
        &format!(
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\n{}",
            rule(", \"x\"")
        ),
    );
    let edited = build(&p);
    assert_eq!(edited.code, Some(0), "{}", edited.stderr);
    assert_eq!(runs(&p), ["shaders/blur.hlsl", "shaders/blur.hlsl"]);
}

/// A command of `commands` that fails stops the rule: the later ones do
/// not run, the build fails (exit 1), and the rule is not recorded, so the
/// next build runs it again (`build.md`, "Custom rules", "Errors").
///
/// Mutation: run the rest after the first command fails, or after a later
/// one does; record a failed rule; name another of the rule's commands
/// than the one that failed after the error; this test fails.
#[test]
fn a_failing_command_stops_its_rule() {
    if compiler().is_none() {
        return;
    }
    let p = project(
        "[[build.rule]]\ninputs = [\"data/*.txt\"]\n\
         commands = [[\"tools/tool.exe\", \"fail\", \"{in}\", \"{out}\"], \
         [\"tools/tool.exe\", \"copy\", \"{in}\", \"{out}\"]]\n\
         outputs = [\"{stem}.bin\"]\n",
        MAIN,
    )
    .file("data/d.txt", "d1");
    let run = build(&p);
    assert_eq!(run.code, Some(1), "{}", run.stderr);
    assert_eq!(runs(&p), ["data/d.txt"]);
    assert!(!gen_dir(&p).join("d.bin").exists());
    let again = build(&p);
    assert_eq!(again.code, Some(1), "{}", again.stderr);
    assert_eq!(runs(&p), ["data/d.txt"]);

    // A later command failing stops the ones after it as well.
    let p = project(
        "[[build.rule]]\ninputs = [\"data/*.txt\"]\n\
         commands = [[\"tools/tool.exe\", \"copy\", \"{in}\", \"{out}\"], \
         [\"tools/tool.exe\", \"fail\", \"{in}\", \"{out}\"], \
         [\"tools/tool.exe\", \"copy\", \"{in}\", \"{out}\"]]\n\
         outputs = [\"{stem}.bin\"]\n",
        MAIN,
    )
    .file("data/d.txt", "d1");
    let run = build(&p);
    assert_eq!(run.code, Some(1), "{}", run.stderr);
    assert_eq!(runs(&p), ["data/d.txt", "data/d.txt"]);
    // The error names the command that failed, and neither the one that
    // succeeded before it nor the one that did not run after it
    // (`commands.md`, "`cuno build` / `cuno check`").
    let named: Vec<&str> = (run.stderr.lines())
        .skip_while(|l| !l.starts_with("error: could not compile"))
        .skip(1)
        .collect();
    assert!(
        named.len() == 1 && named[0].starts_with(" --> `") && named[0].contains(" fail "),
        "{}",
        run.stderr
    );
}

/// Each command of `commands` runs its own program, found as `command`'s
/// is: one that is not there is refused before anything runs; a later
/// command's output is shown after the first's, and `-v` shows each
/// command; and replacing only a later command's program runs the rule
/// again (`build.md`, "Custom rules").
///
/// Mutation: run a later command with the first's program; drop a later
/// command's output; show only the first command under `-v`; leave a later
/// command's program out of what the rule records; this test fails.
#[test]
fn each_command_runs_its_own_program() {
    if compiler().is_none() {
        return;
    }
    let rule = |second: &str| {
        format!(
            "[[build.rule]]\ninputs = [\"data/*.txt\"]\n\
             commands = [[\"tools/tool.exe\", \"copy\", \"{{in}}\", \"{{out}}\"], \
             [\"{second}\", \"name\", \"{{in}}\", \"{{out}}\"]]\n\
             outputs = [\"{{stem}}.bin\"]\n"
        )
    };
    let p = project(&rule("tools/other.exe"), MAIN).file("data/d.txt", "d1");
    put_tool(&p.path().join("tools/other.exe"));
    let run = p.cuno(&["build", "-v", "--compiler", compiler().unwrap()]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let written = std::fs::read_to_string(gen_dir(&p).join("d.bin")).unwrap();
    assert!(written.contains("other"), "{written}");
    assert!(
        run.stderr.contains("said data/d.txt") && run.stderr.contains("warned data/d.txt"),
        "{}",
        run.stderr
    );
    let running: Vec<&str> = (run.stderr.lines())
        .filter(|l| l.contains("Running") && l.contains("data/d.txt"))
        .collect();
    assert!(
        running.len() == 2 && running[0].contains("copy") && running[1].contains("name"),
        "{}",
        run.stderr
    );
    runs(&p);
    // Only the later command's program replaced.
    let p = p.file(
        "Cuno.toml",
        &format!(
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\n{}",
            rule("tools/tool.exe")
        ),
    );
    let again = build(&p);
    assert_eq!(again.code, Some(0), "{}", again.stderr);
    assert_eq!(runs(&p), ["data/d.txt", "data/d.txt"]);

    let missing = project(&rule("tools/missing.exe"), MAIN).file("data/d.txt", "d1");
    let run = build(&missing);
    assert_eq!(run.code, Some(3), "{}", run.stderr);
    assert!(
        run.stderr.contains("missing.exe is not there"),
        "{}",
        run.stderr
    );
    assert!(runs(&missing).is_empty());
}

/// A body function that reads `data/x.txt` from its own executable's
/// directory into `out`: 0 when it cannot.
const READS_BESIDE: &str = r#"#include <cstdio>
#include <cstring>
#ifdef _WIN32
#include <windows.h>
static void own_path(char *buffer, unsigned long size) { GetModuleFileNameA(nullptr, buffer, size); }
#else
#include <unistd.h>
static void own_path(char *buffer, unsigned long size) {
    long n = (long)readlink("/proc/self/exe", buffer, size - 1);
    buffer[n > 0 ? n : 0] = 0;
}
#endif
int read_beside(char *out, int size) {
    char path[4096] = {0};
    own_path(path, sizeof path);
    char *slash = std::strrchr(path, '/');
    char *back = std::strrchr(path, '\\');
    if (back > slash) slash = back;
    if (slash) slash[1] = 0;
    std::strcat(path, "data/x.txt");
    std::FILE *file = std::fopen(path, "rb");
    if (!file) return 0;
    std::size_t n = std::fread(out, 1, (std::size_t)size - 1, file);
    out[n] = 0;
    std::fclose(file);
    return 1;
}
"#;

/// A program printing what `read_beside` read, or `missing`.
const PRINTS_BESIDE: &str = r#"#include <cstdio>
int read_beside(char *out, int size);
int main() {
    char text[64];
    if (!read_beside(text, sizeof text)) { std::puts("missing"); return 1; }
    std::printf("read %s\n", text);
    return 0;
}
"#;

/// The rule that makes `data/x.txt` from `assets/x.txt` and copies it
/// beside the executables.
const BESIDE_RULE: &str = "[[build.rule]]\ninputs = [\"assets/*.txt\"]\n\
     command = [\"tools/tool.exe\", \"copy\", \"{in}\", \"{out}\"]\n\
     outputs = [\"data/{stem}.txt\"]\nallow-empty = true\nbeside-executables = true\n";

/// A rule's output with `beside-executables` is copied beside the program,
/// the tests and the benchmarks, so each reads it from its own directory,
/// the program under `cuno run` and run directly; `cuno check` copies
/// nothing; and once the rule no longer makes it, the copy is removed
/// (`build.md`, "Custom rules").
///
/// Mutation: drop the copy; copy beside programs only, or not beside the
/// benchmarks; leave old copies;
/// copy under `cuno check`; this test fails.
#[test]
fn a_rule_s_outputs_are_read_beside_the_executables() {
    let Some(name) = compiler() else {
        return;
    };
    if cfg!(target_os = "macos") {
        return;
    }
    let p = project(BESIDE_RULE, PRINTS_BESIDE)
        .file("src/beside.cpp", READS_BESIDE)
        .file("assets/x.txt", "hello")
        .file(
            "tests/beside.cpp",
            "#include <cuno/test.h>\nint read_beside(char *out, int size);\n\
             cuno_test(\"reads beside\") {\n    char text[64];\n    cuno_require(read_beside(text, sizeof text));\n\
             cuno_check_eq(text[0], 'h');\n}\n",
        );
    let check = p.cuno(&["check", "--compiler", name]);
    assert_eq!(check.code, Some(0), "{}", check.stderr);
    assert!(!p.path().join("target/debug/data/x.txt").exists());

    let run = p.cuno(&["run", "--compiler", name]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(run.stdout.trim_end(), "read hello");
    let exe = p
        .path()
        .join(format!("target/debug/app{}", std::env::consts::EXE_SUFFIX));
    let direct = std::process::Command::new(&exe)
        .current_dir(std::env::temp_dir())
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&direct.stdout).trim_end(),
        "read hello"
    );
    let test = p.cuno(&["test", "--compiler", name]);
    assert_eq!(test.code, Some(0), "{}{}", test.stdout, test.stderr);
    let p = p.file(
        "benches/b.cpp",
        "#include <cuno/bench.h>\ncuno_bench(\"b\") {\n    cuno_bench_loop {\n        cuno_bench_keep(1);\n    }\n}\n",
    );
    let bench = p.cuno(&["bench", "--compiler", name]);
    assert_eq!(bench.code, Some(0), "{}", bench.stderr);
    assert_eq!(
        std::fs::read_to_string(p.path().join("target/release/bench/app/bin/data/x.txt")).unwrap(),
        "hello"
    );

    std::fs::remove_file(p.path().join("assets/x.txt")).unwrap();
    let after = p.cuno(&["build", "--compiler", name]);
    assert_eq!(after.code, Some(0), "{}", after.stderr);
    assert!(!p.path().join("target/debug/data/x.txt").exists());
}

/// Two members whose rules place the same path beside the shared
/// executables' directory are refused before anything runs (exit 3).
///
/// Mutation: drop the check; this test fails.
#[test]
fn two_packages_placing_one_path_are_refused() {
    let Some(name) = compiler() else {
        return;
    };
    let mut p = Project::new().file("Cuno.toml", "[workspace]\nmembers = [\"a\", \"b\"]\n");
    for member in ["a", "b"] {
        p = p
            .file(
                &format!("{member}/Cuno.toml"),
                &format!("[package]\nname = \"{member}\"\nversion = \"0.1.0\"\n{BESIDE_RULE}"),
            )
            .file(&format!("{member}/src/main.cpp"), MAIN)
            .file(&format!("{member}/assets/x.txt"), member);
        let tools = p.path().join(member).join("tools");
        std::fs::create_dir_all(&tools).unwrap();
        put_tool(&tools.join("tool.exe"));
    }
    let run = p.cuno(&["build", "--compiler", name]);
    assert_eq!(run.code, Some(3), "{}", run.stderr);
    assert!(
        run.stderr.contains(
            "error: `data/x.txt` would be placed beside the executables by both `a` and `b`\nhelp: give the outputs of one of their rules another path"
        ),
        "{}",
        run.stderr
    );
    assert!(!p.path().join("target/debug/a").exists() || runs_in(&p.path().join("a")).is_empty());
}

/// Every output of a `beside-executables` rule is copied, and a rule
/// without it copies nothing; an allowed dependency's rule is copied beside
/// its user's executables; a changed output is copied again, and a copy
/// removed by hand is put back; an output named as the program would
/// replace it, and is refused before anything runs (`build.md`, "Custom
/// rules").
///
/// Mutation: copy every rule's outputs; copy only a rule's first output;
/// leave the dependencies' rules out; skip a copy whose time differs; leave
/// out the check against what the build writes; this test fails.
#[test]
fn what_a_rule_places_beside_the_executables() {
    if compiler().is_none() {
        return;
    }
    let p = project(
        "[dependencies]\nlib = { path = \"lib\", allow-build = true }\n\n\
         [[build.rule]]\ninputs = [\"assets/*.txt\"]\n\
         command = [\"tools/tool.exe\", \"two\", \"{in}\", \"{gendir}/data/{stem}.a\", \"{gendir}/data/{stem}.b\"]\n\
         outputs = [\"data/{stem}.a\", \"data/{stem}.b\"]\nbeside-executables = true\n\n\
         [[build.rule]]\ninputs = [\"other/*.txt\"]\n\
         command = [\"tools/tool.exe\", \"copy\", \"{in}\", \"{out}\"]\noutputs = [\"other/{stem}.txt\"]\n",
        MAIN,
    )
    .file("assets/x.txt", "x1")
    .file("other/o.txt", "o")
    .file(
        "lib/Cuno.toml",
        "[package]\nname = \"lib\"\nversion = \"0.1.0\"\n\n[lib]\nkind = \"static\"\n\n\
         [[build.rule]]\ninputs = [\"shaders/*.txt\"]\n\
         command = [\"tools/tool.exe\", \"copy\", \"{in}\", \"{out}\"]\noutputs = [\"shaders/{stem}.txt\"]\n\
         beside-executables = true\n",
    )
    .file("lib/src/lib.cpp", "int lib_one() { return 1; }\n")
    .file("lib/shaders/s.txt", "s");
    std::fs::create_dir_all(p.path().join("lib/tools")).unwrap();
    put_tool(&p.path().join("lib/tools/tool.exe"));
    let out = p.path().join("target/debug");
    let run = build(&p);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    for (file, text) in [
        ("data/x.a", "x1"),
        ("data/x.b", "x1"),
        ("shaders/s.txt", "s"),
    ] {
        assert_eq!(
            std::fs::read_to_string(out.join(file)).unwrap(),
            text,
            "{file}"
        );
    }
    assert!(!out.join("other/o.txt").exists());

    // The same length: only the time tells the copy apart.
    rewrite(&p.path().join("assets/x.txt"), "x2", 30);
    std::fs::remove_file(out.join("shaders/s.txt")).unwrap();
    let again = build(&p);
    assert_eq!(again.code, Some(0), "{}", again.stderr);
    assert_eq!(std::fs::read_to_string(out.join("data/x.a")).unwrap(), "x2");
    assert_eq!(
        std::fs::read_to_string(out.join("shaders/s.txt")).unwrap(),
        "s"
    );

    let over = project(
        &format!(
            "[[build.rule]]\ninputs = [\"assets/*.txt\"]\n\
             command = [\"tools/tool.exe\", \"copy\", \"{{in}}\", \"{{out}}\"]\n\
             outputs = [\"app{}\"]\nbeside-executables = true\n",
            std::env::consts::EXE_SUFFIX
        ),
        MAIN,
    )
    .file("assets/x.txt", "x");
    let run = build(&over);
    assert_eq!(run.code, Some(3), "{}", run.stderr);
    assert!(
        run.stderr.contains(
            "from the rules of `app` would replace a file cuno makes beside the executables"
        ),
        "{}",
        run.stderr
    );
}

/// A rule's command runs at the build's priority, which `--priority`
/// sets over `[build] priority`, and which is low with neither; `cuno
/// lint` runs the rules at the same priority (`docs/en/specs/build.md`,
/// "Parallelism and priority").
///
/// Mutations:
/// - give `cuno build`'s or `cuno lint`'s spawner `Priority::Normal`
///   instead of the settings' priority
/// - drop `--priority` on its way to the settings, for either command
///
/// Each makes this test fail.
#[test]
#[cfg(windows)]
fn a_rule_runs_at_the_priority_the_flag_and_the_setting_give() {
    cuno_core::priority::raise_to_normal_for_tests();
    let Some(name) = compiler() else {
        return;
    };
    let p = project(
        "[[build.rule]]\n\
         inputs = [\"data/a.txt\"]\n\
         command = [\"powershell\", \"-NoProfile\", \"-Command\", \"Set-Content -NoNewline -Value (Get-Process -Id $PID).PriorityClass -Path\", \"{out}\"]\n\
         outputs = [\"a.class\"]\n",
        MAIN,
    )
    .file("data/a.txt", "a");
    let class = |command: &str, args: &[&str]| {
        // Removed so the rule runs again.
        let _ = std::fs::remove_dir_all(p.path().join("target"));
        let mut all = vec![command, "--compiler", name];
        all.extend_from_slice(args);
        let run = p.cuno(&all);
        assert_eq!(run.code, Some(0), "{command} {args:?}: {}", run.stderr);
        let out = (walk(&p.path().join("target")).into_iter())
            .find(|f| f.file_name().is_some_and(|n| n == "a.class"))
            .expect("the rule's output");
        std::fs::read_to_string(out).unwrap()
    };
    assert_eq!(class("build", &[]), "BelowNormal");
    assert_eq!(class("build", &["--priority", "normal"]), "Normal");
    assert_eq!(class("lint", &["--priority", "normal"]), "Normal");
    std::fs::create_dir_all(p.path().join(".cuno")).unwrap();
    std::fs::write(
        p.path().join(".cuno/config.toml"),
        "[build]\npriority = \"normal\"\n",
    )
    .unwrap();
    assert_eq!(class("build", &[]), "Normal");
    assert_eq!(class("build", &["--priority", "low"]), "BelowNormal");
    assert_eq!(class("lint", &["--priority", "low"]), "BelowNormal");
}

/// Every file under `dir`.
#[cfg(windows)]
fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(dir).into_iter().flatten() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files.extend(walk(&path));
        } else {
            files.push(path);
        }
    }
    files
}
