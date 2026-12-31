//! The allowed dependencies between cuno's crates, checked against what Cargo
//! actually resolves for every crate under `crates/` and for the binary; and
//! what `src/` and `cuno-cli` hold.
//!
//! Cargo rejects only cycles, so a dependency in a direction the design does
//! not allow would otherwise build without complaint. The allowed directions
//! are read from the table in `docs/en/specs/architecture.md`, "Dependencies
//! between crates", so the spec is the only copy of them: changing the design
//! means changing that table, and this test follows.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

const SPEC: &str = "docs/en/specs/architecture.md";
const SECTION: &str = "## Dependencies between crates";

/// The crates in the spec's table and the `cuno-*` crates each may depend on.
/// `None` means "all" (the `cuno` binary). A row marked "(later)" is a crate
/// that does not exist yet and is read like any other.
fn allowed_from_spec(spec: &str) -> BTreeMap<String, Option<Vec<String>>> {
    let section = spec
        .split_once(SECTION)
        .unwrap_or_else(|| panic!("{SPEC} has no {SECTION:?} section"))
        .1;
    let section = section.split("\n## ").next().unwrap();
    let mut table = BTreeMap::new();
    for row in section.lines().filter(|line| line.starts_with("| `")) {
        let cells: Vec<&str> = row.trim_matches('|').split('|').map(str::trim).collect();
        let [krate, deps] = cells[..] else {
            panic!("unexpected row in {SPEC}: {row}");
        };
        let name = backticked(krate).into_iter().next().unwrap();
        let deps = (deps != "all").then(|| backticked(deps));
        table.insert(name, deps);
    }
    assert!(!table.is_empty(), "no rows read from {SECTION:?} in {SPEC}");
    table
}

/// The names written in backticks in a table cell.
fn backticked(cell: &str) -> Vec<String> {
    cell.split('`')
        .skip(1)
        .step_by(2)
        .map(str::to_owned)
        .collect()
}

/// Every crate under `crates/`, the binary, and the `cuno-*` packages each
/// depends on, as
/// Cargo resolves them: every form of declaring a dependency (inline, table,
/// `.workspace = true`, renamed with `package =`, target-specific) and both
/// normal and build dependencies. Dev-dependencies are left out, since
/// test-only edges do not shape what is built.
fn workspace_crates() -> BTreeMap<String, Vec<String>> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let output = Command::new(env!("CARGO"))
        .args(["metadata", "--format-version", "1", "--no-deps"])
        .current_dir(root)
        .output()
        .expect("cargo metadata should run");
    assert!(output.status.success(), "{output:?}");
    let metadata: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("cargo metadata prints JSON");

    let mut found = BTreeMap::new();
    for package in metadata["packages"].as_array().unwrap() {
        let mut deps: Vec<String> = package["dependencies"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|dep| dep["kind"].as_str() != Some("dev"))
            .map(|dep| dep["name"].as_str().unwrap().to_owned())
            .filter(|name| name.starts_with("cuno-"))
            .collect();
        deps.sort();
        deps.dedup();
        found.insert(package["name"].as_str().unwrap().to_owned(), deps);
    }
    found
}

fn spec() -> String {
    std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(SPEC)).unwrap()
}

/// Mutations:
/// - add `cuno-manifest = { path = "../cuno-manifest" }` to
///   `crates/cuno-toolchain/Cargo.toml`:
///   - under `[dependencies]`
///   - under `[target.'cfg(windows)'.dependencies]`
///   - under `[build-dependencies]`
///   - as `[dependencies.cuno-manifest]`
///   - renamed (`m = { path = ..., package = "cuno-manifest" }`)
/// - give the root `Cargo.toml` a `[dependencies]` entry for `cuno-build`
///
/// Each of these makes this test fail.
#[test]
fn crate_dependencies_follow_architecture() {
    let allowed = allowed_from_spec(&spec());
    let mut violations = Vec::new();
    for (name, deps) in workspace_crates() {
        let Some(Some(permitted)) = allowed.get(&name) else {
            continue; // reported by every_crate_is_in_the_architecture_table
        };
        for dep in deps.iter().filter(|dep| !permitted.contains(dep)) {
            violations.push(format!(
                "{name} depends on {dep}, which {SPEC}, {SECTION:?}, does not allow"
            ));
        }
    }
    assert!(violations.is_empty(), "{}", violations.join("\n"));
}

/// Mutation: add a crate under `crates/` without a row in the spec's table, or
/// remove the `cuno-core` row from it; this test fails.
#[test]
fn every_crate_is_in_the_architecture_table() {
    let allowed = allowed_from_spec(&spec());
    let missing: Vec<_> = workspace_crates()
        .into_keys()
        .filter(|name| !allowed.contains_key(name))
        .collect();
    assert!(
        missing.is_empty(),
        "crates with no row in {SPEC}, {SECTION:?}: {missing:?}"
    );
}

/// cuno-core's modules are those the spec lists, in the Modules column of
/// its "What goes in `cuno-core`" table: the crate holds nothing the spec
/// has not decided belongs there.
///
/// Mutation: add a module to `crates/cuno-core/src/lib.rs`, or take a
/// module out of the spec's table; this test fails.
#[test]
fn cuno_core_holds_the_modules_the_spec_lists() {
    let spec = spec();
    let section = spec
        .split_once("### What goes in `cuno-core`")
        .expect("the spec lists what goes in cuno-core")
        .1;
    let section = section.split("\n#").next().unwrap();
    let listed: std::collections::BTreeSet<String> = section
        .lines()
        .filter(|line| line.starts_with("| ") && !line.starts_with("| Item"))
        .flat_map(|row| backticked(row.split('|').nth(2).unwrap()))
        .collect();
    let lib = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("crates/cuno-core/src/lib.rs"),
    )
    .unwrap();
    let modules: std::collections::BTreeSet<String> = lib
        .lines()
        .filter_map(|line| {
            // `mod x;`, `pub mod x;`, `pub(crate) mod x;`, indented or not.
            let (_, name) = line.trim().split_once("mod ")?;
            name.strip_suffix(';').map(str::to_owned)
        })
        .collect();
    assert_eq!(listed, modules, "{SPEC}, \"What goes in `cuno-core`\"");
}

/// Mutation: make `allowed_from_spec` read "all" as an empty list, or drop
/// the "(later)" rows; this test fails.
#[test]
fn the_spec_table_is_read_as_written() {
    let spec = "\
## Dependencies between crates

| Crate | May depend on |
|---|---|
| `cuno-core` | none |
| `cuno-manifest` | `cuno-core`, `cuno-toolchain` |
| `cuno-deps` (later) | `cuno-core` |
| `cuno` (the binary) | all |

## Next
| `ignored` | `ignored` |
";
    let table = allowed_from_spec(spec);
    let expect = |deps: &[&str]| Some(deps.iter().map(|d| d.to_string()).collect());
    assert_eq!(table.len(), 4, "{table:?}");
    assert_eq!(table["cuno-core"], expect(&[]));
    assert_eq!(
        table["cuno-manifest"],
        expect(&["cuno-core", "cuno-toolchain"])
    );
    assert_eq!(table["cuno-deps"], expect(&["cuno-core"]));
    assert_eq!(table["cuno"], None);
}

/// The names in the first column of the table under `heading` in `spec`, up
/// to the next heading.
fn first_column(spec: &str, heading: &str) -> Vec<String> {
    let section = spec
        .split_once(heading)
        .unwrap_or_else(|| panic!("{SPEC} has no {heading:?} section"))
        .1;
    let section = section.split("\n#").next().unwrap();
    section
        .lines()
        .filter(|line| line.starts_with("| `"))
        .map(|row| backticked(row.trim_matches('|').split('|').next().unwrap()).remove(0))
        .collect()
}

/// The modules directly under `dir`: each `.rs` file but `lib.rs`, and each
/// directory, by name. A `main.rs` counts, so a second entry point is
/// reported like any module the spec does not list.
fn modules(dir: &Path) -> Vec<String> {
    let mut found: Vec<String> = std::fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.is_dir() || path.extension().is_some_and(|e| e == "rs"))
        .map(|path| path.file_stem().unwrap().to_string_lossy().into_owned())
        .filter(|name| name != "lib")
        .collect();
    found.sort();
    found
}

/// The binary only collects the process and calls `cuno-cli`, so `src/`
/// holds `main.rs` and nothing else (`architecture.md`, "What goes in
/// `src/` and `cuno-cli`").
///
/// Mutation: add any other `.rs` file or a directory under `src/`; this test
/// fails.
#[test]
fn src_holds_only_main() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut found: Vec<String> = std::fs::read_dir(&src)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    found.sort();
    assert_eq!(found, ["main.rs"], "src/ holds more than main.rs");
}

/// `cuno-cli` holds `lib.rs` and the command modules its table in the spec
/// lists, and no other: what several commands share belongs to another
/// crate (`architecture.md`, "What goes in `src/` and `cuno-cli`").
///
/// Mutation: add a module to `crates/cuno-cli/src/` that the table does not
/// list, or a row to the table with no module; this test fails.
#[test]
fn cli_modules_follow_architecture() {
    const HEADING: &str = "### What goes in `src/` and `cuno-cli`";
    let mut listed = first_column(&spec(), HEADING);
    listed.sort();
    assert!(
        !listed.is_empty(),
        "no modules read from {HEADING:?} in {SPEC}"
    );
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("crates/cuno-cli/src");
    assert_eq!(
        modules(&dir),
        listed,
        "the modules of cuno-cli differ from {SPEC}, {HEADING:?}"
    );
}

/// Mutation: read another column than the first, or read past the next
/// heading; this test fails.
#[test]
fn the_module_table_is_read_as_written() {
    let spec = "### Modules

| Module | Commands |
|---|---|
| `a` | `b`, `c` |
| `d` | `e` |

### Next
| `ignored` | `ignored` |
";
    assert_eq!(first_column(spec, "### Modules"), ["a", "d"]);
}

/// The modules a `crate::` path names in `source`: the first part of each
/// path, and each first part inside `crate::{...}`, a nested group read
/// to its own closing brace. `super::` repeated `depth` times reaches the
/// crate root, so it is read as `crate::`.
fn crate_paths(source: &str, depth: usize) -> Vec<String> {
    let source = source.replace(&"super::".repeat(depth), "crate::");
    let ident = |s: &str| -> String {
        s.trim_start()
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect()
    };
    let mut named = Vec::new();
    for (at, _) in source.match_indices("crate::") {
        let rest = &source[at + "crate::".len()..];
        let Some(group) = rest.strip_prefix('{') else {
            named.push(ident(rest));
            continue;
        };
        // Each name at the group's own level, after its opening brace or a
        // comma there.
        let (mut level, mut start) = (0usize, true);
        for (i, c) in group.char_indices() {
            match c {
                '{' => level += 1,
                '}' if level == 0 => break,
                '}' => level -= 1,
                ',' if level == 0 => start = true,
                c if start && !c.is_whitespace() => {
                    named.push(ident(&group[i..]));
                    start = false;
                }
                _ => {}
            }
        }
    }
    named.retain(|n| !n.is_empty());
    named
}

/// No command module of `cuno-cli` names another: what two commands share
/// belongs to the crate that owns it (`architecture.md`, "What goes in
/// `src/` and `cuno-cli`"). `lib.rs` dispatches to each and may name them
/// all.
///
/// Mutation: add `use crate::build::CommandError;` or
/// `use super::build::CommandError;` to `fmt.rs`; this test fails.
#[test]
fn no_command_module_uses_another() {
    let listed = first_column(&spec(), "### What goes in `src/` and `cuno-cli`");
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("crates/cuno-cli/src");
    let mut found = Vec::new();
    for module in &listed {
        let mut files = Vec::new();
        let tree = dir.join(module);
        if tree.is_dir() {
            rust_files(&tree, &mut files);
        } else {
            files.push(dir.join(format!("{module}.rs")));
        }
        for file in files {
            let source = std::fs::read_to_string(&file).unwrap();
            // `super` from `fmt.rs` or `ide/mod.rs` is the crate root; from
            // `ide/vs.rs`, `super::super` is.
            let below = file.strip_prefix(&dir).unwrap().components().count();
            let depth = below - usize::from(file.ends_with("mod.rs"));
            for named in crate_paths(&source, depth) {
                if named != *module && listed.contains(&named) {
                    found.push(format!("{} names `{named}`", file.display()));
                }
            }
        }
    }
    assert!(found.is_empty(), "{found:#?}");
}

/// Mutation: read only the first name of a `crate::{...}` group, stop it
/// at the first closing brace, read a name inside a nested group, read
/// the second part of a path, or leave `super::` unread; this test fails.
#[test]
fn crate_paths_are_read_as_written() {
    let source = "use crate::build::boxed;\nuse crate::{fmt, lint::run};\nlet x = crate::Fetching;";
    assert_eq!(crate_paths(source, 1), ["build", "fmt", "lint", "Fetching"]);
    let nested = "use crate::{\n    ide::{IDE_DIR, IdeError},\n    metadata::X,\n};";
    assert_eq!(crate_paths(nested, 1), ["ide", "metadata"]);
    assert_eq!(crate_paths("use super::build::X;", 1), ["build"]);
    assert_eq!(crate_paths("use super::super::build::X;", 2), ["build"]);
    // One level up from `ide/vs.rs` is `ide`, not the crate root.
    assert!(crate_paths("use super::IdeError;", 2).is_empty());
}

/// Every `.rs` file under `dir`.
fn rust_files(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// Only the binary asks the machine how many processors it has; the
/// library crates take the number as a value, so the default number of
/// jobs is decided in one place, the settings (`architecture.md`, "What
/// goes in `src/` and `cuno-cli`").
///
/// Mutation: read `available_parallelism` in a library crate again; this
/// test fails.
#[test]
fn only_the_binary_reads_the_number_of_processors() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    rust_files(&root.join("crates"), &mut files);
    let readers: Vec<String> = files
        .iter()
        .filter(|path| {
            std::fs::read_to_string(path)
                .unwrap()
                .contains("available_parallelism")
        })
        .map(|path| path.display().to_string())
        .collect();
    assert!(readers.is_empty(), "{readers:?}");
    let main = std::fs::read_to_string(root.join("src/main.rs")).unwrap();
    assert!(main.contains("available_parallelism"));
}

/// Only cuno-toolchain reads `INCLUDE`, MSVC's include path: the others ask
/// `Prepared::include_dirs`, so a compiler with no MSVC toolset never gets
/// it (`docs/en/specs/toolchain.md`, "Environment resolution on Windows").
///
/// Mutation: read `INCLUDE` in cuno-build again; this test fails.
#[test]
fn only_cuno_toolchain_reads_include() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    rust_files(&root.join("crates"), &mut files);
    rust_files(&root.join("src"), &mut files);
    let toolchain = root.join("crates").join("cuno-toolchain");
    let readers: Vec<String> = files
        .iter()
        .filter(|path| !path.starts_with(&toolchain))
        .filter(|path| {
            std::fs::read_to_string(path)
                .unwrap()
                .contains("get(\"INCLUDE\")")
        })
        .map(|path| path.display().to_string())
        .collect();
    assert!(readers.is_empty(), "{readers:?}");
}

/// No crate starts git itself: every git cuno runs goes through
/// `cuno_deps::Git`, which finds it on `PATH` as the spec says and leaves
/// out the variables that point at another repository
/// (`docs/en/specs/dependencies.md`, "Fetching and the cache";
/// `commands.md`, "`cuno new <path>`").
///
/// Mutation: start `git init` in cuno-cli with
/// `std::process::Command::new("git")` again; this test fails.
#[test]
fn only_cuno_deps_runs_git() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    rust_files(&root.join("crates"), &mut files);
    rust_files(&root.join("src"), &mut files);
    let spawning: Vec<String> = files
        .iter()
        // cuno-cli's build script runs at cuno's own build time, not for a
        // user: it asks git for the commit `--version` names. Only that
        // file is left out; `src/build.rs` is the `cuno build` command.
        .filter(|path| **path != root.join("crates").join("cuno-cli").join("build.rs"))
        .filter(|path| {
            std::fs::read_to_string(path)
                .unwrap()
                .contains(concat!("Command::new(", "\"git\")"))
        })
        .map(|path| path.display().to_string())
        .collect();
    assert!(spawning.is_empty(), "{spawning:?}");
}

/// Which environment variables a child program does not receive is
/// decided in cuno-core's `child.rs` alone: no other production code names a
/// variable from its lists. One name from each list stands for it; test
/// modules keep their own copies on purpose, as oracles that notice a
/// name dropped from a list (`docs/en/specs/architecture.md`, "What goes
/// in `cuno-core`", its "Environment of a child program" row).
///
/// Mutation: write any of the lists back into the crate that runs the
/// program, whole, as they were; this test fails. A list copied in part,
/// without its name here, is not caught: one name per list is a sample.
#[test]
fn only_cuno_core_lists_what_a_child_is_not_given() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let child = root.join("crates/cuno-core/src/child.rs");
    let mut files = Vec::new();
    rust_files(&root.join("crates"), &mut files);
    rust_files(&root.join("src"), &mut files);
    // One name from each list: the compiler's, the Developer Command
    // Prompt's, CMake's, git's, tar's and unzip's.
    let names = [
        "SUNPRO_DEPENDENCIES",
        "EXTERNAL_INCLUDE",
        "HIPSYCL_TARGETS",
        "GIT_NAMESPACE",
        "TAR_READER_OPTIONS",
        "ZIPINFOOPT",
    ];
    let mut found = Vec::new();
    for path in files.iter().filter(|path| **path != child) {
        let text = std::fs::read_to_string(path).unwrap();
        let production = text.split("#[cfg(test)]\nmod tests").next().unwrap();
        for name in names {
            if production.contains(&format!("\"{name}\"")) {
                found.push(format!("{}: {name}", path.display()));
            }
        }
    }
    assert!(found.is_empty(), "{found:?}");
    let listed = std::fs::read_to_string(&child).unwrap();
    for name in names {
        assert!(listed.contains(&format!("\"{name}\"")), "{name}");
    }
}

/// Build steps and tools start through `cuno_core::program::start`, which
/// sets their priority, environment, standard streams and tie to cuno in
/// one place (`architecture.md`, "What goes in `cuno-core`"): the production
/// code of cuno-engine and cuno-toolchain, where they are started, starts
/// no process of its own, by `spawn`, `output` or `status`.
///
/// Mutation: call `.spawn()` or `.output()` in `cuno-toolchain/src/run.rs`
/// again; this test fails.
#[test]
fn steps_and_tools_start_through_one_function() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("crates");
    let mut files = Vec::new();
    rust_files(&root.join("cuno-engine").join("src"), &mut files);
    rust_files(&root.join("cuno-toolchain").join("src"), &mut files);
    assert!(!files.is_empty());
    let spawning: Vec<String> = files
        .iter()
        .filter(|path| {
            let text = std::fs::read_to_string(path).unwrap();
            let production = text.split("#[cfg(test)]\nmod tests").next().unwrap();
            // `output` and `status` start a process too, with none of it.
            [".spawn()", ".output()", ".status()"]
                .iter()
                .any(|start| production.contains(start))
        })
        .map(|path| path.display().to_string())
        .collect();
    assert!(spawning.is_empty(), "{spawning:?}");
}

/// Paths compare as the host's file systems compare names,
/// `HostOs::name_case()`. `NameCase::host()` and `Env::case()` say how the
/// process environment's variable names compare, which differs on macOS,
/// and only `crates/cuno-core/src/env.rs` asks them in production code
/// (`docs/en/specs/manifest.md`, "File layout"; #1207). Each file is read
/// up to its test module, where both build fixtures. The commands' choice
/// of the project takes a `HostOs`, so passing either there does not
/// compile.
///
/// Mutations:
/// - pass `cuno_core::NameCase::host()` to `install::method` in
///   `crates/cuno-cli/src/self_cmd.rs`
/// - pass `env.case()` there instead
///
/// Each makes this test fail.
#[test]
fn paths_compare_by_the_host_s_file_systems() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    rust_files(&root.join("src"), &mut files);
    for entry in std::fs::read_dir(root.join("crates")).unwrap() {
        rust_files(&entry.unwrap().path().join("src"), &mut files);
    }
    let allowed = root.join("crates/cuno-core/src/env.rs");
    assert!(files.contains(&allowed));
    let asking: Vec<String> = (files.iter())
        .filter(|path| **path != allowed)
        .filter(|path| {
            let text = std::fs::read_to_string(path).unwrap();
            let production = text.split("mod tests {").next().unwrap();
            production.contains("NameCase::host()") || production.contains(".case()")
        })
        .map(|path| path.display().to_string())
        .collect();
    assert!(asking.is_empty(), "{asking:#?}");
}

/// No crate but cuno-toolchain decides anything by naming a compiler kind
/// (`architecture.md`, "Dependencies between crates"): each asks
/// cuno-toolchain, where each decision is one match over every kind, so a
/// new kind does not compile until it answers. Each file is read up to its
/// `#[cfg(test)]` test module, because tests build fixtures for each kind.
/// A variant is caught when written as a path (`CompilerKind::Msvc`) or
/// imported (`use ...::CompilerKind::{..}`); `CompilerKind::ALL`, the list
/// of every kind, is not a decision. Text in a string literal is reported
/// too, which fails loudly rather than letting a comparison pass.
///
/// Two places name a kind by design, each line of them in `allowed` with
/// its reason. A line is allowed only when it is the allowed text exactly,
/// so another comparison in the same file is still caught, and an allowed
/// line that is no longer there fails, so the list holds no stale
/// exception.
///
/// Mutations:
/// - put `p.kind == CompilerKind::Msvc` back into
///   `crates/cuno-build/src/graph.rs`
/// - put `matches!(kind, Some(CompilerKind::Msvc))` back into
///   `crates/cuno-cli/src/ide/vscode.rs`
/// - import `CompilerKind::{Msvc}` at the top of a file
/// - put a `#[cfg(test)]` statement above such a comparison
/// - give `allowed` an entry for a line that does not exist
/// - compare another kind on a line that holds an allowed line's text
///
/// Each makes this test fail.
#[test]
fn no_crate_but_cuno_toolchain_names_a_compiler_kind() {
    // Each allowed line: its file, its text with the indentation trimmed,
    // and why it names a kind.
    let names = ["Msvc", "Clang", "ClangCl", "Gcc", "AppleClang"];
    let manifest = "crates/cuno-manifest/src/manifest/mod.rs";
    let mapping = "the mapping between a compiler's name in Cuno.toml and its kind, \
                   one exhaustive match each way";
    let mut allowed: Vec<(&str, String, &str)> = (names.iter())
        .flat_map(|n| {
            [
                (
                    manifest,
                    format!("CompilerKind::{n} => CompilerName::{n},"),
                    mapping,
                ),
                (
                    manifest,
                    format!("CompilerName::{n} => CompilerKind::{n},"),
                    mapping,
                ),
            ]
        })
        .collect();
    allowed.push((
        "crates/cuno-cli/src/ide/vs.rs",
        "CompilerKind::Msvc,".to_owned(),
        "a Visual Studio solution describes cl's compile to IntelliSense \
         (commands.md, \"`cuno ide vs`\")",
    ));
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut found = Vec::new();
    let mut used = vec![false; allowed.len()];
    let mut files: Vec<PathBuf> = std::fs::read_dir(root.join("crates"))
        .unwrap()
        .map(|e| e.unwrap().path().join("src"))
        .filter(|dir| !dir.starts_with(root.join("crates/cuno-toolchain")))
        .collect();
    while let Some(path) = files.pop() {
        if path.is_dir() {
            files.extend(std::fs::read_dir(&path).unwrap().map(|e| e.unwrap().path()));
            continue;
        }
        if path.extension().is_none_or(|e| e != "rs") {
            continue;
        }
        let shown = path
            .strip_prefix(root)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        let text = std::fs::read_to_string(&path).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        for (n, line) in lines.iter().enumerate() {
            // The test module, not any item under `#[cfg(test)]`.
            let next = lines.get(n + 1).map_or("", |l| l.trim_start());
            if line.trim_start().starts_with("#[cfg(test)]")
                && (next.starts_with("mod ") || next.starts_with("pub(crate) mod "))
            {
                break;
            }
            let code = line.split("//").next().unwrap_or_default();
            // A variant or an import of variants, not a method such as
            // `CompilerKind::found_by_running` or the list `ALL`.
            let variant = code.match_indices("CompilerKind::").any(|(i, m)| {
                let rest = &code[i + m.len()..];
                !rest.starts_with("ALL")
                    && rest.starts_with(|c: char| c.is_ascii_uppercase() || c == '{' || c == '*')
            });
            if !variant {
                continue;
            }
            match (allowed.iter()).position(|(file, text, _)| shown == *file && code.trim() == text)
            {
                Some(i) => used[i] = true,
                None => found.push(format!("{shown}:{}: {}", n + 1, line.trim())),
            }
        }
    }
    assert!(
        found.is_empty(),
        "a crate other than cuno-toolchain names compiler kinds; ask cuno-toolchain instead:\n{}",
        found.join("\n")
    );
    for ((file, text, why), used) in allowed.iter().zip(used) {
        assert!(
            used,
            "{file} no longer names a kind on a line with {text:?} ({why}); remove the entry"
        );
    }
}
