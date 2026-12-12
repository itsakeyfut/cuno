//! `cuno metadata`: the project, or the workspace, as versioned JSON
//! (`docs/en/specs/commands.md`, "`cuno metadata`").

mod support;

use std::path::Path;
use std::process::Command;

use serde_json::Value;
use support::compilers::{Compiler, Language, require};
use support::{Project, Run};

/// The compilers of this system, by their `--compiler` names.
const COMPILERS: &[(&str, Compiler)] = &[
    #[cfg(windows)]
    ("msvc", Compiler::Msvc),
    ("clang", Compiler::Clang),
    #[cfg(windows)]
    ("clang-cl", Compiler::ClangCl),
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

/// cuno with `args` in `dir` of `p`.
fn cuno_in(p: &Project, dir: &str, args: &[&str]) -> Run {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_cuno"));
    cmd.args(args).current_dir(p.path().join(dir));
    p.run_command(cmd)
}

/// `cuno metadata`'s JSON in `dir` of `p`, which must succeed.
fn metadata(p: &Project, dir: &str) -> Value {
    let run = cuno_in(p, dir, &["metadata"]);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    serde_json::from_str(&run.stdout).unwrap_or_else(|e| panic!("{e}: {}", run.stdout))
}

/// `path` written as the JSON writes paths.
fn shown(path: &Path) -> String {
    path.display().to_string().replace('\\', "/")
}

/// A package with a program, a library and an integration test is
/// described with each, every output where `cuno build` writes it, the
/// compiler a build selects, and the format's version.
///
/// Mutation: drop a field, a target kind or a profile's output, or name an
/// output `cuno build` does not write; this test fails.
#[test]
fn metadata_describes_a_package() {
    let Some(compiler) = compiler() else {
        return;
    };
    let p = Project::new()
        .file(
            "app/Cuno.toml",
            &format!(
                "[package]\nname = \"app\"\nversion = \"0.2.0\"\nc-std = \"c17\"\n\n[lib]\n\n\
                 [toolchain]\ncompiler = \"{compiler}\"\n"
            ),
        )
        .file("app/include/app.h", "int app_value(void);\n")
        .file("app/src/app.c", "int app_value(void) { return 3; }\n")
        .file(
            "app/src/main.c",
            "#include <app.h>\nint main(void) { return app_value() - 3; }\n",
        )
        .file(
            "app/tests/smoke.c",
            "#include <cuno/test.h>\ncuno_test(\"smoke\") {}\n",
        );
    let json = metadata(&p, "app");
    let root = p.path().join("app");
    assert_eq!(json["version"], 1);
    assert_eq!(json["workspace_root"], Value::Null);
    assert_eq!(json["target_directory"], shown(&root.join("target")));
    assert_eq!(json["compiler"]["name"], compiler);
    assert!(json["compiler"]["version"].is_string());
    let packages = json["packages"].as_array().unwrap();
    assert_eq!(packages.len(), 1);
    let app = &packages[0];
    assert_eq!(app["name"], "app");
    assert_eq!(app["version"], "0.2.0");
    assert_eq!(app["root"], shown(&root));
    assert_eq!(app["manifest_path"], shown(&root.join("Cuno.toml")));
    assert_eq!(app["source"], "root");
    let targets = app["targets"].as_array().unwrap();
    let kinds: Vec<&str> = targets
        .iter()
        .map(|t| t["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["bin", "lib", "test"]);
    assert_eq!(targets[0]["name"], "app");
    assert_eq!(targets[0]["src"], shown(&root.join("src").join("main.c")));
    assert_eq!(targets[2]["name"], "smoke");
    assert_eq!(
        targets[2]["src"],
        shown(&root.join("tests").join("smoke.c"))
    );
    for target in targets {
        assert_eq!(
            target["outputs"]
                .as_object()
                .unwrap()
                .keys()
                .collect::<Vec<_>>(),
            ["dev", "release"],
            "{target}"
        );
    }
    // What cuno build and cuno test write is where the metadata says.
    let built = cuno_in(&p, "app", &["build"]);
    assert_eq!(built.code, Some(0), "{}", built.stderr);
    let tested = cuno_in(&p, "app", &["test"]);
    assert_eq!(tested.code, Some(0), "{}", tested.stderr);
    for target in targets {
        let dev = target["outputs"]["dev"].as_str().unwrap();
        assert!(Path::new(dev).is_file(), "{dev}");
    }
}

/// A workspace lists its members, then each dependency once, a
/// dependency's own before it; a member another uses is `root`, one from
/// outside names where it is, and a dependency's only target is its
/// library.
///
/// Mutation: leave out a member or a dependency, list a dependency before
/// what it depends on, or give a dependency targets other than its
/// library; this test fails.
#[test]
fn metadata_describes_a_workspace_and_its_dependencies() {
    let p = Project::new()
        .file(
            "ws/Cuno.toml",
            "[workspace]\nmembers = [\"engine\", \"game\"]\n",
        )
        .file(
            "ws/engine/Cuno.toml",
            "[package]\nname = \"engine\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n[lib]\n",
        )
        .file("ws/engine/src/engine.c", "int engine(void) { return 1; }\n")
        .file(
            "ws/game/Cuno.toml",
            "[package]\nname = \"game\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n[dependencies]\n\
             engine = { path = \"../engine\" }\nmath = { path = \"../../math\" }\n",
        )
        .file("ws/game/src/main.c", "int main(void) { return 0; }\n")
        .file(
            "math/Cuno.toml",
            "[package]\nname = \"math\"\nversion = \"2.0.0\"\nc-std = \"c17\"\n\n[lib]\n\n\
             [dependencies]\nbits = { path = \"../bits\" }\n",
        )
        .file("math/src/math.c", "int math(void) { return 2; }\n")
        .file("math/src/main.c", "int main(void) { return 0; }\n")
        .file(
            "bits/Cuno.toml",
            "[package]\nname = \"bits\"\nversion = \"0.3.0\"\nc-std = \"c17\"\n\n[lib]\n",
        )
        .file("bits/src/bits.c", "int bits(void) { return 3; }\n");
    let json = metadata(&p, "ws");
    assert_eq!(json["workspace_root"], shown(&p.path().join("ws")));
    let names: Vec<&str> = json["packages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["engine", "game", "bits", "math"]);
    let package = |name: &str| {
        json["packages"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["name"] == name)
            .unwrap()
            .clone()
    };
    let game = package("game");
    let sources: Vec<(String, String)> = game["dependencies"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| {
            (
                d["name"].as_str().unwrap().to_owned(),
                d["source"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    assert_eq!(sources[0], ("engine".to_owned(), "root".to_owned()));
    assert_eq!(sources[1].0, "math");
    assert!(sources[1].1.starts_with("path "), "{sources:?}");
    let math = package("math");
    assert_eq!(math["source"], sources[1].1);
    let kinds: Vec<&str> = math["targets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["lib"]);
    assert_eq!(math["dependencies"][0]["name"], "bits");
}

/// With no compiler that meets the project's constraints, the metadata
/// still describes the project, its compiler `null`.
///
/// Mutation: make a compiler that cannot be selected an error; this test
/// fails.
#[test]
fn metadata_has_no_compiler_where_none_can_be_selected() {
    let p = Project::new()
        .file(
            "app/Cuno.toml",
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n[toolchain]\ncompiler = \"msvc\"\n\n\
             [toolchain.version]\nmsvc = \">=999\"\n",
        )
        .file("app/src/main.c", "int main(void) { return 0; }\n");
    let json = metadata(&p, "app");
    assert_eq!(json["compiler"], Value::Null);
    assert_eq!(json["packages"][0]["name"], "app");
}
