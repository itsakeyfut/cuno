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
#![cfg(windows)]

mod support;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::time::{Duration, SystemTime};

use support::compilers::{Compiler, Language, require, require_llvm_tool};
use support::{Project, Run};

const COMPILERS: [(&str, Compiler); 3] = [
    ("msvc", Compiler::Msvc),
    ("clang", Compiler::Clang),
    ("clang-cl", Compiler::ClangCl),
];

const TOOL: &str = r#"#include <stdio.h>
#include <string.h>
#include <windows.h>
static int copy(const char *from, const char *to) {
    FILE *in = fopen(from, "rb");
    FILE *out = fopen(to, "wb");
    if (!in || !out) { fprintf(stderr, "cannot open\n"); return 3; }
    char buf[4096];
    size_t n;
    while ((n = fread(buf, 1, sizeof buf, in)) > 0) fwrite(buf, 1, n, out);
    fclose(in);
    fclose(out);
    return 0;
}
int main(int argc, char **argv) {
    if (argc < 4) return 2;
    /* A file of its own per run, made new: rules run at once, and appends
       from two processes to one file can lose a line on Windows. */
    CreateDirectoryA("runs", NULL);
    for (int i = 0; i < 100000; i++) {
        char name[64];
        snprintf(name, sizeof name, "runs/%d.log", i);
        FILE *log = fopen(name, "wx");
        if (log) { fprintf(log, "%s\n", argv[2]); fclose(log); break; }
    }
    if (strcmp(argv[1], "fail") == 0) { fprintf(stderr, "boom\n"); return 1; }
    if (strcmp(argv[1], "skip") == 0) return 0;
    if (strcmp(argv[1], "half") == 0) return copy(argv[2], argv[3]);
    if (strcmp(argv[1], "two") == 0) {
        int r = copy(argv[2], argv[3]);
        return r ? r : copy(argv[2], argv[4]);
    }
    if (strcmp(argv[1], "slow") == 0) Sleep(1500);
    int r = copy(argv[2], argv[3]);
    if (r) return r;
    if (argc >= 6) {
        FILE *d = fopen(argv[4], "w");
        fprintf(d, "%s: %s %s\n", argv[3], argv[2], argv[5]);
        fclose(d);
    }
    return 0;
}
"#;

/// The first compiler here, by its `--compiler` name.
fn compiler() -> Option<&'static str> {
    COMPILERS
        .iter()
        .find(|(_, c)| require(*c, Language::C, "x.c", "x.exe").is_some())
        .map(|(name, _)| *name)
}

/// The tool's executable, built once.
fn tool() -> &'static [u8] {
    static TOOL_EXE: OnceLock<Vec<u8>> = OnceLock::new();
    TOOL_EXE.get_or_init(|| {
        let p = Project::new()
            .file(
                "Cuno.toml",
                "[package]\nname = \"tool\"\nversion = \"0.1.0\"\nlang = \"c\"\n",
            )
            .file("src/main.c", TOOL);
        let run = p.cuno(&["build", "--compiler", compiler().unwrap()]);
        assert_eq!(run.code, Some(0), "{}", run.stderr);
        std::fs::read(p.path().join("target/debug/tool.exe")).unwrap()
    })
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
    std::fs::write(tools.join("tool.exe"), tool()).unwrap();
    p
}

const MAIN: &str = "int main() { return 0; }\n";

fn build(p: &Project) -> Run {
    p.cuno(&["build", "--compiler", compiler().unwrap()])
}

/// The `<in>` arguments the tool ran with since the log was last taken,
/// exactly as it received them, sorted.
fn runs(p: &Project) -> Vec<String> {
    let dir = p.path().join("runs");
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
/// `.exe` added even when the name has a dot of its own.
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
    std::fs::write(bin.join("tool3.12.exe"), tool()).unwrap();
    let path = format!(
        "{};{}",
        bin.display(),
        std::env::var("PATH").unwrap_or_default()
    );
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
/// Mutation: leave the generated-files directory off the include path, let
/// a compile or a check start before the package's rules, or plan no rules
/// for a check; this test fails.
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

/// A dependency's rules do not run yet: a dependency that has some stops a
/// build, and a check, which builds no dependency, with exit code 3,
/// naming it, before anything runs.
///
/// Mutation: plan a dependency without looking at its rules, or look only
/// when dependencies are built; this test fails.
#[test]
fn a_dependency_with_rules_is_refused() {
    let Some(name) = compiler() else { return };
    let p = project("[dependencies]\nlib = { path = \"lib\" }\n", MAIN)
        .file(
            "lib/Cuno.toml",
            "[package]\nname = \"lib\"\nversion = \"0.1.0\"\n[lib]\n\
             [[build.rule]]\ninputs = [\"*.txt\"]\ncommand = [\"x\", \"{in}\"]\noutputs = [\"{stem}.y\"]\n",
        )
        .file("lib/src/lib.cpp", "int lib() { return 1; }\n")
        .file("lib/include/lib.h", "int lib();\n")
        .file("lib/a.txt", "a");
    for command in ["build", "check"] {
        let run = p.cuno(&[command, "--compiler", name]);
        assert_eq!(run.code, Some(3), "{command}: {}", run.stderr);
        assert!(
            run.stderr.contains("the dependency `lib` has custom rules"),
            "{command}: {}",
            run.stderr
        );
    }
}

/// Two rules that turn `gen/*.hin` into headers and `gen/*.cin` into C++
/// sources, and a `main.cpp` that calls what the generated source defines.
fn generating_project() -> Project {
    project(
        "[[build.rule]]\ninputs = [\"gen/*.hin\"]\n\
         command = [\"tools/tool.exe\", \"copy\", \"{in}\", \"{out}\"]\noutputs = [\"{stem}.h\"]\n\
         [[build.rule]]\ninputs = [\"gen/*.cin\"]\n\
         command = [\"tools/tool.exe\", \"copy\", \"{in}\", \"{out}\"]\noutputs = [\"{stem}.cpp\"]\n",
        "#include <cstdio>\n#include \"answer.h\"\nint main() { std::printf(\"%d\\n\", answer()); }\n",
    )
    .file("gen/answer.hin", "#pragma once\nint answer();\n")
    .file(
        "gen/answer.cin",
        "#include \"answer.h\"\nint answer() { return 42; }\n",
    )
}

/// A C++ source a rule makes is compiled with the package's body and
/// linked into its program, also when the output directory is outside the
/// project, where its object is named from the generated-files directory.
///
/// Mutation: leave generated sources out of the body, or name their
/// objects from the project root alone; this test fails.
#[test]
fn a_generated_source_is_compiled_with_the_package() {
    let Some(name) = compiler() else { return };
    let p = generating_project();
    let run = p.cuno(&["-q", "run", "--compiler", name]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(run.stdout.trim(), "42");

    let elsewhere = p.path().parent().unwrap().join("elsewhere");
    let elsewhere = elsewhere.to_string_lossy().into_owned();
    let run = p.cuno(&["-q", "run", "--compiler", name, "--target-dir", &elsewhere]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(run.stdout.trim(), "42");
}

/// `cuno lint` runs the rules first, on a project never built, so a source
/// that includes what they make is analysed; compile_commands.json
/// describes the generated source and the generated-files directory, and
/// lint does not analyse the generated source, which is not the package's
/// code.
///
/// Mutation: run no rules in lint; leave the generated source or the
/// generated-files directory out of compile_commands.json; or analyse the
/// generated source; this test fails.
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
    let commands = std::fs::read_to_string(p.path().join("compile_commands.json")).unwrap();
    assert!(commands.contains("answer.cpp"), "{commands}");
    // An argument that ends at the directory is the include path; the
    // generated source's own path goes on past it. JSON doubles each `\`.
    assert!(commands.contains(r#"\\gen\\app""#), "{commands}");
}
