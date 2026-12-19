//! The guides are held to cuno as it is: the testing guide's examples
//! compile and pass under `cuno test`, no guide's "Planned" item names a
//! milestone whose release is out, and the recipe list names every recipe
//! in the bundled index as the recipe file has it. The first two hold the
//! page template in docs/en/guides/README.md.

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

/// One recipe in the bundled index, as the recipe list shows it.
#[derive(Debug, PartialEq)]
struct ListedRecipe {
    name: String,
    /// `verified`, the versions a `[[version]]` recipe lists, or `None` for
    /// a `[system]` recipe, which uses the installed SDK.
    version: Option<String>,
    license: String,
    features: Vec<String>,
}

/// Every recipe in `crates/cuno-deps/index/`, read from its file.
fn index_recipes() -> Vec<ListedRecipe> {
    let mut recipes = Vec::new();
    let index = root().join("crates/cuno-deps/index");
    for dir in std::fs::read_dir(&index).unwrap() {
        for file in std::fs::read_dir(dir.unwrap().path()).unwrap() {
            let path = file.unwrap().path();
            let text = std::fs::read_to_string(&path).unwrap();
            let recipe: toml::Table =
                toml::from_str(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            let text_of = |value: &toml::Value| value.as_str().unwrap().to_string();
            let version = if recipe.contains_key("system") {
                None
            } else if let Some(verified) = recipe
                .get("upstream")
                .and_then(|upstream| upstream.get("verified"))
            {
                Some(text_of(verified))
            } else {
                let listed: Vec<String> = recipe["version"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|version| text_of(&version["version"]))
                    .collect();
                Some(listed.join(", "))
            };
            let mut features: Vec<String> = recipe
                .get("features")
                .and_then(toml::Value::as_table)
                .map(|features| features.keys().cloned().collect())
                .unwrap_or_default();
            features.sort();
            recipes.push(ListedRecipe {
                name: text_of(&recipe["name"]),
                version,
                license: text_of(&recipe["license"]),
                features,
            });
        }
    }
    recipes.sort_by(|a, b| a.name.cmp(&b.name));
    recipes
}

/// The rows of a recipe list page: each recipe as the row shows it, and the
/// `examples/` directory its example link names.
fn listed_recipes(text: &str, installed: &str) -> Vec<(ListedRecipe, String)> {
    const EXAMPLES: &str = "https://github.com/itsakeyfut/cuno/tree/main/";
    let mut rows = Vec::new();
    for line in text.lines().filter(|line| line.starts_with("| `")) {
        let cells: Vec<&str> = line.split('|').map(str::trim).collect();
        let unquote = |cell: &str| cell.trim_matches('`').to_string();
        let version = cells[3];
        let mut features: Vec<String> = match cells[5] {
            "—" => Vec::new(),
            list => list
                .split(['、', ','])
                .map(|feature| unquote(feature.trim()))
                .collect(),
        };
        features.sort();
        let example = cells[6]
            .split_once(EXAMPLES)
            .and_then(|(_, rest)| rest.split_once(')'))
            .map_or_else(|| cells[6].to_string(), |(path, _)| path.to_string());
        rows.push((
            ListedRecipe {
                name: unquote(cells[1]),
                version: (version != installed).then(|| version.to_string()),
                license: cells[4].to_string(),
                features,
            },
            example,
        ));
    }
    rows
}

/// Whether the package at `dir` uses the recipe `name`, in
/// `[dependencies]` or as its `[test] framework`.
fn example_uses(dir: &str, name: &str) -> bool {
    let Ok(text) = std::fs::read_to_string(root().join(dir).join("Cuno.toml")) else {
        return false;
    };
    let manifest: toml::Table = toml::from_str(&text).unwrap();
    let in_dependencies = manifest
        .get("dependencies")
        .and_then(toml::Value::as_table)
        .is_some_and(|dependencies| dependencies.contains_key(name));
    let as_framework = manifest
        .get("test")
        .and_then(|test| test.get("framework"))
        .and_then(toml::Value::as_str)
        == Some(name);
    in_dependencies || as_framework
}

/// The recipe list (`guides/recipes.md`) names every recipe in the bundled
/// index and no other, with the version cuno verified, the license and the
/// features the recipe file has, and an example that uses the recipe; in
/// both languages. A recipe added without a row fails here, so the list
/// does not go stale the way a hand-kept list of names did.
///
/// Mutations, each run and each failing this test with the recipe named:
/// - delete the `doctest` row from `docs/ja/guides/recipes.md`;
/// - add a `nosuchlib` row to `docs/en/guides/recipes.md`;
/// - change `sdl3`'s verified version to `3.4.21` on the English page;
/// - drop `vulkan` from `imgui`'s features on the Japanese page;
/// - point `glm`'s example at `examples/cpp/sdl3`.
#[test]
fn the_recipe_list_matches_the_index() {
    let index = index_recipes();
    assert!(index.len() >= 14, "{index:?}");
    let mut wrong = Vec::new();
    for (lang, installed) in [("ja", "インストール済みの SDK"), ("en", "installed SDK")] {
        let page = format!("docs/{lang}/guides/recipes.md");
        let rows = listed_recipes(&read(&page), installed);
        for recipe in &index {
            match rows.iter().find(|(row, _)| row.name == recipe.name) {
                None => wrong.push(format!("{page}: no row for `{}`", recipe.name)),
                Some((row, _)) if row != recipe => wrong.push(format!(
                    "{page}: `{}` is listed as {row:?}, but its recipe has {recipe:?}",
                    recipe.name
                )),
                Some((_, example)) if !example_uses(example, &recipe.name) => wrong.push(format!(
                    "{page}: `{}` links `{example}`, which does not use the recipe",
                    recipe.name
                )),
                Some(_) => {}
            }
        }
        for (row, _) in &rows {
            if !index.iter().any(|recipe| recipe.name == row.name) {
                wrong.push(format!(
                    "{page}: `{}` is not a recipe in the index",
                    row.name
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
