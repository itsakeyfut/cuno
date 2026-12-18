//! The guides are held to cuno as it is: the testing guide's examples
//! compile and pass under `cuno test`, and no guide's "Planned" item names a
//! milestone whose release is out. Both hold the page template in
//! docs/en/guides/README.md.

mod support;

use std::path::Path;

use support::Project;
use support::compilers::{Compiler, Language, require};

/// The repository root.
fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn read(path: &str) -> String {
    std::fs::read_to_string(root().join(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
}

/// One example: the `## ` section it is in, and the files its code blocks
/// write. A block is a file when its first line is `// <path>`.
struct Example {
    section: String,
    files: Vec<(String, String)>,
}

/// The examples of a guide, one per `## ` section that has a file block.
fn examples(text: &str) -> Vec<Example> {
    let mut out: Vec<Example> = Vec::new();
    let mut section = String::new();
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        if let Some(heading) = line.strip_prefix("## ") {
            section = heading.to_owned();
            continue;
        }
        let Some(lang) = line.trim_start().strip_prefix("```") else {
            continue;
        };
        let body: Vec<&str> = lines
            .by_ref()
            .take_while(|l| !l.trim_start().starts_with("```"))
            .collect();
        if !["c", "cpp", "c++", "cc", "cxx", "h", "hpp"].contains(&lang) {
            continue;
        }
        // A C or C++ block that is not checked is a block that can be wrong,
        // so every one names its file and uses a tag this test reads.
        let path = body.first().and_then(|first| first.strip_prefix("// "));
        let (true, Some(path)) = (lang == "c" || lang == "cpp", path) else {
            panic!(
                "a ```{lang} block in \"{section}\" is not a ```c or ```cpp block starting with `// <path>`"
            );
        };
        let contents = body[1..].join("\n") + "\n";
        match out.last_mut() {
            Some(example) if example.section == section => {
                example.files.push((path.to_owned(), contents));
            }
            _ => out.push(Example {
                section: section.clone(),
                files: vec![(path.to_owned(), contents)],
            }),
        }
    }
    out
}

/// Every example in the testing guide, in both languages, builds and
/// passes: written into a package of its own, with an empty `main` beside
/// it, under clang. An example with a file in `benches/` runs under `cuno
/// bench` and every benchmark it writes is measured; any other runs under
/// `cuno test` and every test it writes passes.
///
/// Mutation: change `eq(add(1, 2), 3)` to `eq(add(1, 2), 4)` in
/// `docs/en/guides/testing.md`, or tag the `tests/calc_test.cpp` block
/// ```` ```c++ ````, or change the first `#ifdef CUNO_TEST` to `#ifdef NEVER`, or
/// delete the `cuno_bench_loop` line of `benches/sum.c`; this test fails,
/// naming the section.
#[test]
fn the_testing_guide_examples_pass() {
    if require(Compiler::Clang, Language::Cxx, "x.cpp", "x.exe").is_none() {
        return;
    }
    for path in ["docs/en/guides/testing.md", "docs/ja/guides/testing.md"] {
        let found = examples(&read(path));
        assert!(found.len() >= 3, "{path}: {} examples", found.len());
        for example in found {
            let cxx = example.files.iter().any(|(file, _)| file.ends_with(".cpp"));
            // A package that writes only `c-std` is a C package, whose entry
            // file is src/main.c (docs/en/specs/manifest.md, "`[package]`").
            let (main, std) = if cxx {
                ("src/main.cpp", "")
            } else {
                ("src/main.c", "c-std = \"c17\"\n")
            };
            let manifest = format!("[package]\nname = \"guide\"\nversion = \"0.1.0\"\n{std}");
            let mut project = Project::new()
                .file("Cuno.toml", &manifest)
                .file(main, "int main(void) { return 0; }\n");
            for (file, contents) in &example.files {
                project = project.file(file, contents);
            }
            let bench = example
                .files
                .iter()
                .any(|(file, _)| file.starts_with("benches/"));
            let (command, macro_call, result) = if bench {
                ("bench", "bench(\"", "bench result: ok. ")
            } else {
                ("test", "test(\"", "test result: ok. ")
            };
            let run = project.cuno(&[command, "--compiler", "clang"]);
            // Every test or benchmark the example writes ran and passed:
            // `running 0 tests` is also `ok`, so passing alone would not say
            // it ran.
            let written: usize = example
                .files
                .iter()
                .map(|(_, code)| code.matches(macro_call).count())
                .sum();
            let passed: usize = run
                .stderr
                .lines()
                .filter_map(|line| line.strip_prefix(result))
                .filter_map(|rest| rest.split(' ').next()?.parse::<usize>().ok())
                .sum();
            assert!(
                run.code == Some(0) && written > 0 && passed == written,
                "{path}, \"{}\": cuno {command} exit {:?}, {passed} of {written} passed\n{}",
                example.section,
                run.code,
                run.stderr
            );
        }
    }
}

/// The milestones whose release is out: each roadmap row (`| M8 | … |
/// v0.5.0 | … |`) whose version has a section in `CHANGELOG.md`, and every
/// milestone before the latest such one.
fn milestones_released() -> Vec<u32> {
    let changelog = read("CHANGELOG.md");
    let released = |version: &str| changelog.contains(&format!("## [{version}]"));
    let mut latest = None;
    for line in read("docs/en/roadmap.md").lines() {
        let cells: Vec<&str> = line.split('|').map(str::trim).collect();
        let (Some(m), Some(version)) = (cells.get(1), cells.get(3)) else {
            continue;
        };
        let Some(n) = m.strip_prefix('M').and_then(|n| n.parse::<u32>().ok()) else {
            continue;
        };
        if version.strip_prefix('v').is_some_and(&released) {
            latest = latest.max(Some(n));
        }
    }
    latest.map_or_else(Vec::new, |latest| (0..=latest).collect())
}

/// No guide calls something planned in a milestone whose release is out:
/// once it is released, the page describes it as what cuno does
/// (the page template in docs/en/guides/README.md).
///
/// Mutation: write `Planned (M8, #535)` in `docs/en/guides/testing.md`, or
/// `予定（M7、#535）` in the Japanese one; this test fails, naming the line.
#[test]
fn no_guide_plans_a_released_milestone() {
    let released = milestones_released();
    assert!(released.contains(&8), "{released:?}");
    let mut wrong = Vec::new();
    for (lang, marker) in [("en", "Planned (M"), ("ja", "予定（M")] {
        let dir = root().join("docs").join(lang).join("guides");
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            let text = std::fs::read_to_string(&path).unwrap();
            for (n, line) in text.lines().enumerate() {
                for (i, _) in line.match_indices(marker) {
                    let digits: String = line[i + marker.len()..]
                        .chars()
                        .take_while(char::is_ascii_digit)
                        .collect();
                    if digits.parse().is_ok_and(|m: u32| released.contains(&m)) {
                        wrong.push(format!("{}:{}: {line}", path.display(), n + 1));
                    }
                }
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "planned in a released milestone:\n{}",
        wrong.join("\n")
    );
}
