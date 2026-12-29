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

/// `cuno metadata`'s run and JSON in `dir` of `p`, with `args`, which
/// must succeed.
fn metadata_with(p: &Project, dir: &str, args: &[&str]) -> (Run, Value) {
    let mut all = vec!["metadata"];
    all.extend_from_slice(args);
    let run = cuno_in(p, dir, &all);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let json = serde_json::from_str(&run.stdout).unwrap_or_else(|e| panic!("{e}: {}", run.stdout));
    (run, json)
}

/// `cuno metadata`'s JSON in `dir` of `p`, which must succeed.
fn metadata(p: &Project, dir: &str) -> Value {
    metadata_with(p, dir, &[]).1
}

/// The executable `name` as this system names it.
fn exe(name: &str) -> String {
    format!("{name}{}", std::env::consts::EXE_SUFFIX)
}

/// The packages of `json`, by name.
fn package<'j>(json: &'j Value, name: &str) -> &'j Value {
    json["packages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == name)
        .unwrap_or_else(|| panic!("no package {name}: {json}"))
}

/// The kinds and names of `package`'s targets.
fn targets(package: &Value) -> Vec<(String, String)> {
    package["targets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| {
            (
                t["kind"].as_str().unwrap().to_owned(),
                t["name"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

/// `path` written as the JSON writes paths.
fn shown(path: &Path) -> String {
    path.display().to_string().replace('\\', "/")
}

/// A package with two programs named apart from it, a library and an
/// integration test is described with each, every output of both profiles
/// exactly where `cuno build` and `cuno test` write it, with `/`, the
/// compiler a build selects with its version, and the format's version.
///
/// Mutation: drop a field, a target kind or a profile; name a program's
/// output after the package; give release the dev output; leave `\` in a
/// path; or report no version; this test fails.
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
            "app/src/bin/first.c",
            "#include <app.h>\nint main(void) { return app_value() - 3; }\n",
        )
        .file("app/src/bin/second.c", "int main(void) { return 0; }\n")
        .file(
            "app/tests/smoke.c",
            "#include <cuno/test.h>\ncuno_test(\"smoke\") {}\n",
        );
    let json = metadata(&p, "app");
    let root = p.path().join("app");
    let target = root.join("target");
    assert_eq!(json["version"], 1);
    assert_eq!(json["workspace_root"], Value::Null);
    assert_eq!(json["target_directory"], shown(&target));
    assert_eq!(json["compiler"]["name"], compiler);
    let version = json["compiler"]["version"].as_str().unwrap();
    assert!(
        version.starts_with(|c: char| c.is_ascii_digit()),
        "{version}"
    );
    let app = package(&json, "app");
    assert_eq!(app["version"], "0.2.0");
    assert_eq!(app["root"], shown(&root));
    assert_eq!(app["manifest_path"], shown(&root.join("Cuno.toml")));
    assert_eq!(app["source"], "root");
    assert_eq!(
        targets(app),
        [
            ("bin".to_owned(), "first".to_owned()),
            ("bin".to_owned(), "second".to_owned()),
            ("lib".to_owned(), "app".to_owned()),
            ("test".to_owned(), "smoke".to_owned()),
        ]
    );
    let t = &app["targets"];
    assert_eq!(t[0]["src"], shown(&root.join("src/bin/first.c")));
    for (profile, dir) in [("dev", "debug"), ("release", "release")] {
        assert_eq!(
            t[0]["outputs"][profile],
            shown(&target.join(dir).join(exe("first"))),
            "{profile}"
        );
        assert_eq!(
            t[1]["outputs"][profile],
            shown(&target.join(dir).join(exe("second"))),
            "{profile}"
        );
    }
    assert_eq!(t[3]["src"], shown(&root.join("tests/smoke.c")));
    for target in t.as_array().unwrap() {
        for output in target["outputs"].as_object().unwrap().values() {
            assert!(!output.as_str().unwrap().contains('\\'), "{output}");
        }
    }
    // What cuno build and cuno test write is where the metadata says, in
    // both profiles.
    for args in [
        &["build"][..],
        &["build", "--release"],
        &["test"],
        &["test", "--release"],
    ] {
        let run = cuno_in(&p, "app", args);
        assert_eq!(run.code, Some(0), "{args:?}: {}", run.stderr);
    }
    for target in t.as_array().unwrap() {
        for profile in ["dev", "release"] {
            let output = target["outputs"][profile].as_str().unwrap();
            assert!(Path::new(output).is_file(), "{output}");
        }
    }
}

/// A shared library's output is its DLL or `.so` beside the executables,
/// where `cuno build` puts it; a library of headers alone has none.
///
/// Mutation: name the shared library otherwise, or give a header-only one
/// outputs; this test fails.
#[test]
fn metadata_names_each_kind_of_library_s_file() {
    let Some(compiler) = compiler() else {
        return;
    };
    let p = Project::new()
        .file(
            "lib/Cuno.toml",
            &format!(
                "[package]\nname = \"dyn\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n[lib]\nkind = \"shared\"\n\n\
                 [toolchain]\ncompiler = \"{compiler}\"\n"
            ),
        )
        .file("lib/include/dyn.h", "DYN_API int dyn(void);\n")
        .file("lib/src/dyn.c", "#include <dyn.h>\nint dyn(void) { return 1; }\n")
        .file(
            "hdr/Cuno.toml",
            "[package]\nname = \"hdr\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n[lib]\nkind = \"header-only\"\n",
        )
        .file("hdr/include/hdr.h", "#define HDR 1\n");
    let json = metadata(&p, "lib");
    let output = json["packages"][0]["targets"][0]["outputs"]["dev"]
        .as_str()
        .unwrap()
        .to_owned();
    let built = cuno_in(&p, "lib", &["build"]);
    assert_eq!(built.code, Some(0), "{}", built.stderr);
    assert!(Path::new(&output).is_file(), "{output}");
    let file = Path::new(&output)
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    assert!(
        [".dll", ".so", ".dylib"].iter().any(|e| file.ends_with(e)),
        "{file}"
    );
    let json = metadata(&p, "hdr");
    assert_eq!(
        targets(&json["packages"][0]),
        [("lib".to_owned(), "hdr".to_owned())]
    );
    assert!(
        json["packages"][0]["targets"][0]["outputs"]
            .as_object()
            .unwrap()
            .is_empty()
    );
}

/// A workspace lists its members, then each dependency once, a
/// dependency's own before it, with its version and where it is; a member
/// that another depends on is `root` and, as a dependency of the member
/// described, its library alone; `-p` narrows the members, and a member's
/// directory gives the workspace's root.
///
/// Mutations:
/// - leave out a member or a dependency
/// - list a dependency before what it depends on
/// - describe a dependency's programs
/// - ignore `-p`
/// - drop a dependency's version
///
/// Each of these makes this test fail.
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
        .file("ws/engine/src/bin/tool.c", "int main(void) { return 0; }\n")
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
    let names = |json: &Value| -> Vec<String> {
        json["packages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["name"].as_str().unwrap().to_owned())
            .collect()
    };
    let json = metadata(&p, "ws");
    let ws = shown(&p.path().join("ws"));
    assert_eq!(json["workspace_root"], ws);
    assert_eq!(names(&json), ["engine", "game", "bits", "math"]);
    assert_eq!(
        targets(package(&json, "engine")),
        [
            ("bin".to_owned(), "tool".to_owned()),
            ("lib".to_owned(), "engine".to_owned()),
        ]
    );
    let game = package(&json, "game");
    let dependencies: Vec<(String, String, String)> = game["dependencies"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| {
            (
                d["name"].as_str().unwrap().to_owned(),
                d["version"].as_str().unwrap().to_owned(),
                d["source"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    assert_eq!(
        dependencies[0],
        ("engine".into(), "0.1.0".into(), "root".into())
    );
    assert_eq!(dependencies[1].0, "math");
    assert_eq!(dependencies[1].1, "2.0.0");
    assert_eq!(dependencies[1].2, "path ../math");
    let math = package(&json, "math");
    assert_eq!(math["source"], "path ../math");
    assert_eq!(targets(math), [("lib".to_owned(), "math".to_owned())]);
    assert_eq!(math["dependencies"][0]["name"], "bits");
    assert_eq!(math["dependencies"][0]["version"], "0.3.0");

    // Narrowed to `game`: `engine` is its dependency, its library alone.
    let (_, json) = metadata_with(&p, "ws", &["-p", "game"]);
    assert_eq!(names(&json), ["game", "engine", "bits", "math"]);
    assert_eq!(package(&json, "engine")["source"], "root");
    assert_eq!(
        targets(package(&json, "engine")),
        [("lib".to_owned(), "engine".to_owned())]
    );
    // From inside a member, the workspace is still the workspace.
    let json = metadata(&p, "ws/game");
    assert_eq!(json["workspace_root"], ws);
    assert_eq!(names(&json)[0], "game");
}

/// A member with no program and no library, which `cuno build` refuses,
/// is described with no targets and the build's reason as a warning; the
/// others are described as ever.
///
/// Mutation: fail the whole command for one such member, or give it
/// targets; this test fails.
#[test]
fn metadata_describes_a_half_made_member() {
    let p = Project::new()
        .file(
            "ws/Cuno.toml",
            "[workspace]\nmembers = [\"made\", \"new\"]\n",
        )
        .file(
            "ws/made/Cuno.toml",
            "[package]\nname = \"made\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n",
        )
        .file("ws/made/src/main.c", "int main(void) { return 0; }\n")
        .file(
            "ws/new/Cuno.toml",
            "[package]\nname = \"new\"\nversion = \"0.1.0\"\n",
        );
    let (run, json) = metadata_with(&p, "ws", &[]);
    assert!(
        package(&json, "new")["targets"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert!(
        run.stderr.contains("warning: `new` has no targets here: "),
        "{}",
        run.stderr
    );
    assert_eq!(
        targets(package(&json, "made")),
        [("bin".to_owned(), "made".to_owned())]
    );
}

/// With no compiler that meets the project's constraints, the metadata
/// still describes the project, its compiler `null`, and a library then
/// has no outputs, as its files' names depend on the compiler.
///
/// Mutation: make a compiler that cannot be selected an error, or name a
/// library's files with no compiler; this test fails.
#[test]
fn metadata_has_no_compiler_where_none_can_be_selected() {
    let p = Project::new()
        .file(
            "app/Cuno.toml",
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n[lib]\n\n\
             [toolchain]\ncompiler = \"msvc\"\n\n[toolchain.version]\nmsvc = \">=999\"\n",
        )
        .file("app/src/app.c", "int app(void) { return 0; }\n");
    let json = metadata(&p, "app");
    assert_eq!(json["compiler"], Value::Null);
    let lib = &json["packages"][0]["targets"][0];
    assert_eq!(lib["kind"], "lib");
    assert!(lib["outputs"].as_object().unwrap().is_empty());
}

/// A member that selects no compiler gives a `null` compiler though the
/// members before it agree, as `cuno build` refuses the workspace.
///
/// Mutation: report the agreeing members' compiler when a later member
/// selects none; this test fails.
#[test]
fn metadata_has_no_compiler_where_a_later_member_selects_none() {
    let Some(name) = first_selected() else { return };
    let member = |name: &str, compiler: &str, extra: &str| {
        format!(
            "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n\
             [toolchain]\ncompiler = \"{compiler}\"\n{extra}"
        )
    };
    let p = Project::new()
        .file("ws/Cuno.toml", "[workspace]\nmembers = [\"a\", \"c\"]\n")
        .file("ws/a/Cuno.toml", &member("a", name, ""))
        .file("ws/a/src/main.c", "int main(void) { return 0; }\n")
        // No version of any compiler meets this.
        .file(
            "ws/c/Cuno.toml",
            &member(
                "c",
                name,
                "\n[toolchain.version]\nmsvc = \">=999\"\nclang = \">=999\"\n\
                 clang-cl = \">=999\"\ngcc = \">=999\"\napple-clang = \">=999\"\n",
            ),
        )
        .file("ws/c/src/main.c", "int main(void) { return 0; }\n");
    assert_eq!(metadata(&p, "ws")["compiler"], Value::Null);
}

/// A workspace with no members is described with the compiler its own
/// settings select (`docs/en/specs/commands.md`, "`cuno metadata`").
///
/// Mutation: select through the members alone, which gives none; this
/// test fails.
#[test]
fn a_workspace_with_no_members_has_its_own_compiler() {
    let Some(name) = first_selected() else { return };
    let p = Project::new().file(
        "ws/Cuno.toml",
        &format!("[workspace]\nmembers = []\n\n[workspace.toolchain]\ncompiler = \"{name}\"\n"),
    );
    assert_eq!(metadata(&p, "ws")["compiler"]["name"], name);
}

/// The first compiler the test support finds that cuno also selects here:
/// one the support finds may be one cuno cannot select, as on macOS.
fn first_selected() -> Option<&'static str> {
    COMPILERS
        .iter()
        .filter(|(_, c)| require(*c, Language::C, "x.c", "x.exe").is_some())
        .map(|(name, _)| *name)
        .find(|name| {
            let p = Project::new()
                .file(
                    "Cuno.toml",
                    &format!(
                        "[package]\nname = \"one\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n\
                         [toolchain]\ncompiler = \"{name}\"\n"
                    ),
                )
                .file("src/main.c", "int main(void) { return 0; }\n");
            metadata(&p, ".")["compiler"] != Value::Null
        })
}

/// Members that select different compilers, which `cuno build` refuses,
/// give a `null` compiler and the build's message as a warning, also when
/// a member after them selects none.
///
/// Mutations:
/// - report the first member's compiler
/// - give up at the member that selects none before comparing the ones
///   before it
/// - let `place_members` list only the project
/// - let `select_members` stop after the first member
///
/// Each makes this test fail.
#[test]
fn metadata_has_no_compiler_where_members_differ() {
    // The compilers cuno itself selects here: one the test support finds
    // may be one cuno cannot select (as on macOS), which gives a `null`
    // compiler and no warning, not members that differ.
    let selected = |compiler: &str| {
        let p = Project::new()
            .file(
                "Cuno.toml",
                &format!(
                    "[package]\nname = \"one\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n\
                     [toolchain]\ncompiler = \"{compiler}\"\n"
                ),
            )
            .file("src/main.c", "int main(void) { return 0; }\n");
        metadata(&p, ".")["compiler"] != Value::Null
    };
    let found: Vec<&str> = COMPILERS
        .iter()
        .filter(|(_, c)| require(*c, Language::C, "x.c", "x.exe").is_some())
        .map(|(name, _)| *name)
        .filter(|name| selected(name))
        .collect();
    let [first, second, ..] = found[..] else {
        return;
    };
    let member = |name: &str, compiler: &str| {
        format!(
            "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n\
             [toolchain]\ncompiler = \"{compiler}\"\n"
        )
    };
    let p = Project::new()
        .file(
            "ws/Cuno.toml",
            "[workspace]\nmembers = [\"a\", \"b\", \"c\"]\n",
        )
        .file("ws/a/Cuno.toml", &member("a", first))
        .file("ws/a/src/main.c", "int main(void) { return 0; }\n")
        .file("ws/b/Cuno.toml", &member("b", second))
        .file("ws/b/src/main.c", "int main(void) { return 0; }\n")
        // No version of any compiler meets this.
        .file(
            "ws/c/Cuno.toml",
            &format!(
                "{}\n[toolchain.version]\nmsvc = \">=999\"\nclang = \">=999\"\n\
                 clang-cl = \">=999\"\ngcc = \">=999\"\napple-clang = \">=999\"\n",
                member("c", first)
            ),
        )
        .file("ws/c/src/main.c", "int main(void) { return 0; }\n");
    let (run, json) = metadata_with(&p, "ws", &["-p", "a"]);
    assert_eq!(json["compiler"], Value::Null);
    assert!(
        run.stderr.contains("select different compilers"),
        "{}",
        run.stderr
    );
}

/// The tools a project's own `.cuno/config.toml` names are not run: the
/// compiler is chosen as if those lines were not there, and a warning says
/// so (`docs/en/specs/manifest.md`, "A project's settings and trust").
///
/// Mutation: choose with the project's tools; this test fails.
#[test]
fn metadata_runs_no_tool_the_project_names() {
    let Some(compiler) = compiler() else {
        return;
    };
    let tool = if compiler == "msvc" { "msvc" } else { compiler };
    let p = Project::new()
        .file(
            "app/Cuno.toml",
            &format!(
                "[package]\nname = \"app\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n\
                 [toolchain]\ncompiler = \"{compiler}\"\n"
            ),
        )
        .file(
            "app/.cuno/config.toml",
            &format!("[toolchain.paths]\n{tool} = \"C:/no/such/{tool}\"\n"),
        )
        .file("app/src/main.c", "int main(void) { return 0; }\n");
    let (run, json) = metadata_with(&p, "app", &[]);
    assert_eq!(json["compiler"]["name"], compiler, "{}", run.stderr);
    assert!(
        run.stderr
            .contains("warning: cuno metadata does not run the tools .cuno/config.toml names"),
        "{}",
        run.stderr
    );
}

/// The warning is given only when a project's tool path differs from the
/// user's: the user's own file spelled in another case is not another
/// path on Windows, where case is ignored; a tool other than clang-format
/// is warned about too (`docs/en/specs/manifest.md`, "A project's settings
/// and trust").
///
/// Mutations, each failing this test:
/// - compare the project's and the user's paths as written
/// - warn for clang-format alone
#[test]
#[cfg(windows)]
fn metadata_warns_only_for_a_tool_path_that_differs() {
    let p = Project::new()
        .file(
            "app/Cuno.toml",
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n",
        )
        .file("app/src/main.c", "int main(void) { return 0; }\n");
    let user = "C:/Tools/LLVM/bin/clang-format.exe";
    std::fs::create_dir_all(p.home()).unwrap();
    std::fs::write(
        p.home().join("config.toml"),
        format!("[toolchain.paths]\nclang-format = \"{user}\"\n"),
    )
    .unwrap();
    let warning = "warning: cuno metadata does not run the tools .cuno/config.toml names";
    let with = |project: &str| {
        std::fs::create_dir_all(p.path().join("app/.cuno")).unwrap();
        std::fs::write(p.path().join("app/.cuno/config.toml"), project).unwrap();
        metadata_with(&p, "app", &[]).0.stderr
    };
    let same = with(&format!(
        "[toolchain.paths]\nclang-format = \"{}\"\n",
        user.to_uppercase()
    ));
    assert!(!same.contains(warning), "{same}");
    let other = with("[toolchain.paths]\nclang-tidy = \"C:/Tools/clang-tidy.exe\"\n");
    assert!(other.contains(warning), "{other}");
}

/// `--offline` reaches resolution: a dependency not in the cache is an
/// error naming the network, not a fetch.
///
/// Mutation: resolve as if no flag were given; this test fails.
#[test]
fn metadata_takes_offline() {
    let p = Project::new()
        .file(
            "app/Cuno.toml",
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n[dependencies]\n\
             far = { url = \"https://127.0.0.1:9/far.zip\" }\n",
        )
        .file("app/src/main.c", "int main(void) { return 0; }\n");
    let run = cuno_in(&p, "app", &["metadata", "--offline"]);
    assert_eq!(run.code, Some(3), "{}", run.stderr);
    assert!(
        run.stderr.contains("the network may not be used"),
        "{}",
        run.stderr
    );
    assert!(run.stdout.is_empty(), "{}", run.stdout);
}

/// A library CMake builds from a recipe is named by the recipe's `links`,
/// not by cuno, so its library target names no files; nothing is built to
/// describe it.
///
/// Mutation: name a recipe library's files as cuno names its own; this
/// test fails.
#[test]
fn metadata_names_no_files_of_a_library_cmake_builds() {
    use support::archive::{sha256, tar};
    let Some(compiler) = compiler() else {
        return;
    };
    let p = Project::new()
        .file(
            "app/Cuno.toml",
            &format!(
                "[package]\nname = \"app\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n\
                 [toolchain]\ncompiler = \"{compiler}\"\n\n[dependencies]\nmini = \"1\"\n"
            ),
        )
        .file("app/src/main.c", "int main(void) { return 0; }\n")
        .file(
            "pack/mini-1.0.0/CMakeLists.txt",
            "message(FATAL_ERROR \"metadata built the recipe\")\n",
        );
    tar(
        &p.path().join("pack"),
        &["-czf", "../mini-1.0.0.tar.gz", "mini-1.0.0"],
    );
    let archive = p.path().join("mini-1.0.0.tar.gz");
    let dir = p.path().join("idx/mi");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("mini.toml"),
        format!(
            "name = \"mini\"\nkind = \"static\"\nbuild-system = \"cmake\"\nlinks = [\"minilib\"]\n\n\
             [[version]]\nversion = \"1.0.0\"\nurl = \"{}\"\nsha256 = \"{}\"\n",
            support::file_url(&archive),
            sha256(&archive)
        ),
    )
    .unwrap();
    let idx = shown(&p.path().join("idx"));
    std::fs::write(
        p.home().join("config.toml"),
        format!("[index]\npath = \"{idx}\"\n"),
    )
    .unwrap();
    let json = metadata(&p, "app");
    let mini = package(&json, "mini");
    assert_eq!(mini["source"], "index");
    assert_eq!(targets(mini), [("lib".to_owned(), "mini".to_owned())]);
    assert!(
        mini["targets"][0]["outputs"]
            .as_object()
            .unwrap()
            .is_empty()
    );
}

/// A package whose executable `cuno build` refuses for its name (`lib`,
/// one of cuno's directories) has no targets, and the build's reason is
/// the warning; no program is described that the build would never make
/// (`docs/en/specs/commands.md`, "`cuno metadata`").
///
/// Mutation: leave the executable-name check out of
/// `cuno_build::sources::accepted`; this test fails.
#[test]
fn metadata_gives_no_targets_for_an_executable_the_build_refuses() {
    let p = Project::new()
        .file(
            "Cuno.toml",
            "[package]\nname = \"lib\"\nversion = \"0.1.0\"\n",
        )
        .file("src/main.cpp", "int main() { return 0; }\n");
    let (run, json) = metadata_with(&p, ".", &[]);
    assert!(
        package(&json, "lib")["targets"]
            .as_array()
            .unwrap()
            .is_empty(),
        "{json}"
    );
    assert!(
        run.stderr
            .contains("warning: `lib` has no targets here: an executable cannot be named `lib`"),
        "{}",
        run.stderr
    );
}

/// A static library whose only source a custom rule makes is described
/// with its library, as `cuno build` builds it: what the rules make is
/// part of the body (`docs/en/specs/build.md`, "Custom rules"). The rule
/// is planned, never run, and its program, here on no `PATH`, is not looked
/// for (`docs/en/specs/commands.md`, "`cuno metadata`").
///
/// Mutations:
/// - give `accepted` no generated sources from `cuno metadata`
/// - look for the rule's program when planning for metadata
///
/// Each makes this test fail.
#[test]
fn metadata_describes_a_library_whose_sources_are_all_generated() {
    if compiler().is_none() {
        return;
    }
    let p = Project::new()
        .file(
            "Cuno.toml",
            "[package]\nname = \"genlib\"\nversion = \"0.1.0\"\n\n[lib]\nkind = \"static\"\n\n\
             [[build.rule]]\ninputs = [\"data/*.txt\"]\ncommand = [\"cuno-no-such-tool\", \"{in}\", \"{out}\"]\n\
             outputs = [\"{stem}.cpp\"]\n",
        )
        .file("data/g.txt", "int g() { return 1; }\n")
        .file("include/genlib.h", "int g();\n");
    let (run, json) = metadata_with(&p, ".", &[]);
    assert!(!run.stderr.contains("warning"), "{}", run.stderr);
    assert_eq!(
        targets(package(&json, "genlib")),
        [("lib".to_owned(), "genlib".to_owned())]
    );
}

/// A member whose rules cannot be planned (here, an input pattern that
/// matches no file) keeps its targets: what the rules make is left
/// uncounted, and nothing is warned; the build reports it
/// (`docs/en/specs/commands.md`, "`cuno metadata`").
///
/// Mutation: give such a member no targets; this test fails.
#[test]
fn metadata_keeps_the_targets_of_a_member_whose_rules_cannot_be_planned() {
    let p = Project::new()
        .file(
            "Cuno.toml",
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n\
             [[build.rule]]\ninputs = [\"data/*.none\"]\ncommand = [\"tools/gen\", \"{in}\", \"{out}\"]\n\
             outputs = [\"{stem}.cpp\"]\n",
        )
        .file("data/g.txt", "x\n")
        .file("src/main.cpp", "int main() { return 0; }\n");
    let (run, json) = metadata_with(&p, ".", &[]);
    assert!(!run.stderr.contains("warning"), "{}", run.stderr);
    assert_eq!(
        targets(package(&json, "app")),
        [("bin".to_owned(), "app".to_owned())]
    );
}

/// A header-only library with a source, which `cuno build` refuses, has no
/// targets, and the build's reason is the warning: metadata checks the body
/// as the build does (`docs/en/specs/project-layout.md`, "Libraries").
///
/// Mutation: leave the body check out of what metadata asks; this test
/// fails.
#[test]
fn metadata_gives_no_targets_for_a_body_the_build_refuses() {
    let p = Project::new()
        .file(
            "Cuno.toml",
            "[package]\nname = \"ho\"\nversion = \"0.1.0\"\n\n[lib]\nkind = \"header-only\"\n",
        )
        .file("include/ho.h", "int ho();\n")
        .file("src/ho.cpp", "int ho() { return 0; }\n");
    let (run, json) = metadata_with(&p, ".", &[]);
    assert!(
        package(&json, "ho")["targets"]
            .as_array()
            .unwrap()
            .is_empty(),
        "{json}"
    );
    assert!(
        run.stderr.contains("warning: `ho` has no targets here: "),
        "{}",
        run.stderr
    );
}

/// A module interface a rule of the package makes is described as the
/// build plans it: the package has no targets, with the build's reason as
/// a warning, and the exit code is 0 (`docs/en/specs/project-layout.md`,
/// "Target files"). Before #1083, metadata planned the rules only to count
/// their outputs and listed the targets.
///
/// Mutation: count what the rules make without refusing a module
/// interface, as metadata did; this test fails.
#[test]
fn metadata_describes_no_targets_for_a_rule_made_module_interface() {
    let p = Project::new()
        .file(
            "app/Cuno.toml",
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n\
             [[build.rule]]\ninputs = [\"mods/*.txt\"]\n\
             command = [\"cmake\", \"-E\", \"copy\", \"{in}\", \"{out}\"]\n\
             outputs = [\"{stem}.ixx\"]\n",
        )
        .file("app/mods/m.txt", "export module m;\n")
        .file("app/src/main.cpp", "int main() { return 0; }\n");
    let (run, json) = metadata_with(&p, "app", &[]);
    assert!(
        run.stderr.contains("`app` has no targets here: ")
            && run
                .stderr
                .contains("m.ixx` in `app` is a C++20 module interface"),
        "{}",
        run.stderr
    );
    assert_eq!(
        json["packages"][0]["targets"],
        serde_json::json!([]),
        "{json}"
    );
}
