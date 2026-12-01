//! Custom rules, `[[build.rule]]`, end to end: what runs, when it runs
//! again, where its outputs go, and every error found before anything
//! runs or when a rule runs (`docs/en/specs/build.md`, "Custom rules").
//!
//! The rules run `tool`, a small C program built once per test run with
//! cuno itself, then copied into each project as `tools/tool.exe`:
//! `tool <mode> <in> <out> [<depfile> <extra>]` appends `<in>` to
//! `runs.log` in the directory it runs in, then in mode `copy` copies `<in>`
//! to `<out>` and writes `<out>: <in> <extra>` to `<depfile>` when given;
//! mode `slow` does the same after waiting 1.5 s; mode `skip` writes
//! nothing; mode `fail` prints `boom` and exits 1.
#![cfg(windows)]

mod support;

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, SystemTime};

use support::compilers::{Compiler, Language, require};
use support::{Project, Run};

const COMPILERS: [(&str, Compiler); 3] = [
    ("msvc", Compiler::Msvc),
    ("clang", Compiler::Clang),
    ("clang-cl", Compiler::ClangCl),
];

const TOOL: &str = r#"#include <stdio.h>
#include <string.h>
#include <windows.h>
int main(int argc, char **argv) {
    if (argc < 4) return 2;
    FILE *log = fopen("runs.log", "a");
    if (log) { fprintf(log, "%s\n", argv[2]); fclose(log); }
    if (strcmp(argv[1], "fail") == 0) { fprintf(stderr, "boom\n"); return 1; }
    if (strcmp(argv[1], "skip") == 0) return 0;
    if (strcmp(argv[1], "slow") == 0) Sleep(1500);
    FILE *in = fopen(argv[2], "rb");
    FILE *out = fopen(argv[3], "wb");
    if (!in || !out) { fprintf(stderr, "cannot open\n"); return 3; }
    char buf[4096];
    size_t n;
    while ((n = fread(buf, 1, sizeof buf, in)) > 0) fwrite(buf, 1, n, out);
    fclose(in);
    fclose(out);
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
/// a `main.cpp` that includes nothing generated unless `main` says so.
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

/// The inputs the tool ran on since the log was last taken, in order.
fn runs(p: &Project) -> Vec<String> {
    let log = p.path().join("runs.log");
    let text = std::fs::read_to_string(&log).unwrap_or_default();
    let _ = std::fs::remove_file(&log);
    let mut runs: Vec<String> = text
        .lines()
        .map(|line| {
            Path::new(line)
                .strip_prefix(p.path())
                .map(|r| r.to_string_lossy().replace('\\', "/"))
                .unwrap_or_else(|_| line.to_owned())
        })
        .collect();
    runs.sort();
    runs
}

fn gen_dir(p: &Project) -> PathBuf {
    p.path().join("target/debug/gen/app")
}

/// A file written now is dated an hour back, as `Project::file` dates
/// them, after a change: a build does not record a step whose input
/// changed within its settle margin (`build.md`, "Deciding what changed").
fn rewrite(path: &Path, contents: &str, ago: u64) {
    std::fs::write(path, contents).unwrap();
    std::fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(SystemTime::now() - Duration::from_secs(ago))
        .unwrap();
}

/// A rule runs once per input its patterns match, puts each output where
/// `{dir}` and `{stem}` say under the output directory, and runs again
/// only for an input that changed or a file its depfile named. A rule
/// with no depfile runs again when its input changes too, the input being
/// recorded by itself.
///
/// Mutation: leave the input out of what a rule records; leave the
/// depfile's files out of it; or drop `{dir}` from an output; this test
/// fails.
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

    rewrite(&p.path().join("data/d.txt"), "d2", 3600);
    assert_eq!(build(&p).code, Some(0));
    assert_eq!(runs(&p), ["data/d.txt"], "a rule with no depfile");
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

/// A header a rule makes is found by the package's sources: the output
/// directory is on their include path, and the rule runs before them. The
/// rule takes 1.5 s, so a compile that did not wait for it would start
/// first and miss the header.
///
/// Mutation: leave the output directory off the include path, or let a
/// compile start before the package's rules; this test fails.
#[test]
fn a_generated_header_is_found_by_the_package_sources() {
    let Some(name) = compiler() else { return };
    let p = project(
        "[[build.rule]]\n\
         inputs = [\"data/*.txt\"]\n\
         command = [\"tools/tool.exe\", \"slow\", \"{in}\", \"{out}\"]\n\
         outputs = [\"{stem}.h\"]\n",
        "#include <cstdio>\n#include \"answer.h\"\nint main() { std::printf(\"%d\\n\", ANSWER); }\n",
    )
    .file("data/answer.txt", "#define ANSWER 42\n");
    let run = p.cuno(&["-q", "run", "--compiler", name]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(run.stdout.trim(), "42");
}

/// What the spec finds when the build is planned stops it with exit code 3,
/// naming the rule's place in `Cuno.toml`, before anything runs.
///
/// Mutation: accept a pattern that matches nothing, two inputs making one
/// output, a program not found, or a C/C++ source as an output; or run
/// rules before planning them all; this test fails.
#[test]
fn what_planning_finds_stops_the_build_before_anything_runs() {
    if compiler().is_none() {
        return;
    }
    let rule = |inputs: &str, program: &str, outputs: &str| {
        format!(
            "[[build.rule]]\ninputs = [\"shaders/*.glsl\"]\n\
             command = [\"tools/tool.exe\", \"copy\", \"{{in}}\", \"{{out}}\"]\noutputs = [\"{{stem}}.spv\"]\n\
             [[build.rule]]\ninputs = [{inputs}]\ncommand = [\"{program}\", \"copy\", \"{{in}}\", \"{{out}}\"]\noutputs = [\"{outputs}\"]\n"
        )
    };
    for (rules, why) in [
        (
            rule("\"none/*.x\"", "tools/tool.exe", "{stem}.y"),
            "`none/*.x` in `inputs` of the rule matches no file",
        ),
        (
            rule("\"a/*.x\", \"b/*.x\"", "tools/tool.exe", "{stem}.y"),
            "would both make",
        ),
        (
            rule("\"a/*.x\"", "no-such-tool-cuno", "{stem}.y"),
            "is not found on PATH",
        ),
        (
            rule("\"a/*.x\"", "tools/tool.exe", "{stem}.cpp"),
            "a C/C++ source",
        ),
    ] {
        let p = project(&rules, MAIN)
            .file("shaders/s.glsl", "s")
            .file("a/x.x", "a")
            .file("b/x.x", "b");
        let run = build(&p);
        assert_eq!(run.code, Some(3), "{why}: {}", run.stderr);
        assert!(run.stderr.contains(why), "{why}: {}", run.stderr);
        assert!(
            run.stderr.contains("--> Cuno.toml:"),
            "{why}: {}",
            run.stderr
        );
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

/// A dependency's rules do not run yet: a dependency that has some stops
/// the build with exit code 3, naming it, before anything runs.
///
/// Mutation: plan a dependency without looking at its rules; this test
/// fails.
#[test]
fn a_dependency_with_rules_is_refused() {
    if compiler().is_none() {
        return;
    }
    let p = project("[dependencies]\nlib = { path = \"lib\" }\n", MAIN)
        .file(
            "lib/Cuno.toml",
            "[package]\nname = \"lib\"\nversion = \"0.1.0\"\n[lib]\n\
             [[build.rule]]\ninputs = [\"*.txt\"]\ncommand = [\"x\", \"{in}\"]\noutputs = [\"{stem}.y\"]\n",
        )
        .file("lib/src/lib.cpp", "int lib() { return 1; }\n")
        .file("lib/include/lib.h", "int lib();\n")
        .file("lib/a.txt", "a");
    let run = build(&p);
    assert_eq!(run.code, Some(3), "{}", run.stderr);
    assert!(
        run.stderr.contains("the dependency `lib` has custom rules"),
        "{}",
        run.stderr
    );
}
