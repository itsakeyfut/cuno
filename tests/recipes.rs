//! A library from a recipe of a local index, built by CMake and Ninja that
//! cuno keeps in its home, with the package's compiler, and linked into the
//! package (`docs/en/specs/dependencies.md`, "Stage 2: using existing
//! libraries through recipes"). Nothing reaches the network: the source is
//! a `file://` archive, and the test's cuno home is given the CMake and
//! Ninja on `PATH` where cuno keeps its pinned ones, with `PATH` then
//! cleared of them, so the build can only have used what cuno keeps.

mod support;

use std::path::{Path, PathBuf};
use std::process::Command;

use support::compilers::{Compiler, Language, require, require_on_path};
use support::{Project, Run};

const COMPILERS: [(&str, Compiler); 4] = [
    ("msvc", Compiler::Msvc),
    ("clang", Compiler::Clang),
    ("clang-cl", Compiler::ClangCl),
    ("gcc", Compiler::Gcc),
];

/// The pinned versions' directories and SHA-256, as cuno records them.
const CMAKE_DIR: &str = "cmake-4.5.1";
const CMAKE_SHA: &str = "bfe6eadb245dc8213e0d3feea316b520cb2aae92f5667ffd76059ba6b05c430c";
const CMAKE_TOP: &str = "cmake-4.5.1-windows-x86_64";
const NINJA_DIR: &str = "ninja-1.13.2";
const NINJA_SHA: &str = "07fc8261b42b20e71d1720b39068c2e14ffcee6396b76fb7a795fb460b78dc65";

/// Runs Windows' `tar` with `args` in `dir`.
fn tar(dir: &Path, args: &[&str]) {
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    let out = Command::new(Path::new(&root).join(r"System32\tar.exe"))
        .args(args)
        .current_dir(dir)
        .output()
        .expect("tar should run");
    assert!(
        out.status.success(),
        "tar {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// The SHA-256 of `file`, from Windows' `certutil`, in lowercase hex.
fn sha256(file: &Path) -> String {
    let out = Command::new("certutil")
        .args(["-hashfile", &file.display().to_string(), "SHA256"])
        .output()
        .expect("certutil should run");
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .nth(1)
        .expect("certutil prints the hash on its second line")
        .replace(' ', "")
        .to_ascii_lowercase()
}

/// A project holding `mini`, a shared CMake library whose `mini_answer()`
/// returns 42, packed as `mini-1.0.0.tar.gz`; an index `idx` with its
/// recipe, whose SHA-256 is `sha` or, when `None`, the archive's; and `app`,
/// depending on `mini = "<requirement>"` and printing the answer. The user's
/// config names the index unless `index` is false.
fn project(requirement: &str, sha: Option<&str>, index: bool) -> Project {
    let p = Project::new()
        .file(
            "pack/mini-1.0.0/CMakeLists.txt",
            "cmake_minimum_required(VERSION 3.15)\nproject(mini C)\n\
             add_library(mini SHARED mini.c)\n\
             target_compile_definitions(mini PRIVATE MINI_BUILD)\n\
             target_include_directories(mini PRIVATE include)\n\
             install(TARGETS mini RUNTIME DESTINATION bin LIBRARY DESTINATION lib ARCHIVE DESTINATION lib)\n\
             install(FILES include/mini.h DESTINATION include)\n",
        )
        .file(
            "pack/mini-1.0.0/include/mini.h",
            "#pragma once\n#ifdef MINI_BUILD\n#define MINI_EXPORT __declspec(dllexport)\n#else\n\
             #define MINI_EXPORT __declspec(dllimport)\n#endif\nMINI_EXPORT int mini_answer(void);\n",
        )
        .file(
            "pack/mini-1.0.0/mini.c",
            "#include \"mini.h\"\n#ifdef CUNO_USER_FLAG\n#error the user's CFLAGS reached the recipe's build\n#endif\nint mini_answer(void) { return 42; }\n",
        )
        .file(
            "app/Cuno.toml",
            &format!(
                "[package]\nname = \"app\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n\
                 [dependencies]\nmini = \"{requirement}\"\n"
            ),
        )
        .file(
            "app/src/main.c",
            "#include <stdio.h>\n#include <mini.h>\n\nint main(void) {\n    printf(\"%d\\n\", mini_answer());\n    return 0;\n}\n",
        );
    tar(
        &p.path().join("pack"),
        &["-czf", "../mini-1.0.0.tar.gz", "mini-1.0.0"],
    );
    let archive = p.path().join("mini-1.0.0.tar.gz");
    let sha = sha.map_or_else(|| sha256(&archive), str::to_owned);
    let url = format!(
        "file:///{}",
        archive.display().to_string().replace('\\', "/")
    );
    let p = p.file(
        "idx/mi/mini.toml",
        &format!(
            "name = \"mini\"\nkind = \"shared\"\nbuild-system = \"cmake\"\nlinks = [\"mini\"]\n\n\
             [[version]]\nversion = \"1.0.0\"\nurl = \"{url}\"\nsha256 = \"{sha}\"\n"
        ),
    );
    if index {
        let idx = p
            .path()
            .join("idx")
            .display()
            .to_string()
            .replace('\\', "/");
        std::fs::write(
            p.home().join("config.toml"),
            format!("[index]\npath = \"{idx}\"\n"),
        )
        .unwrap();
    }
    p
}

/// Gives `p`'s cuno home the CMake and Ninja on `PATH` where cuno keeps its
/// pinned ones, and returns `PATH` without their directories, or `None`
/// when they are not here and the tests may skip.
fn tools(p: &Project) -> Option<String> {
    let cmake = require_on_path("cmake")?;
    let ninja = require_on_path("ninja")?;
    let tools = p.home().join("tools");
    let cmake_dir = tools.join(CMAKE_DIR);
    std::fs::create_dir_all(&cmake_dir).unwrap();
    // CMake finds its modules from where its executable is, so the whole
    // installation is reached through a junction.
    let installed = cmake.parent().and_then(Path::parent).unwrap();
    let junction = Command::new("cmd")
        .args(["/c", "mklink", "/J"])
        .arg(cmake_dir.join(CMAKE_TOP))
        .arg(installed)
        .output()
        .unwrap();
    assert!(
        junction.status.success(),
        "{}",
        String::from_utf8_lossy(&junction.stderr)
    );
    std::fs::write(tools.join(format!("{CMAKE_DIR}.id")), CMAKE_SHA).unwrap();
    std::fs::create_dir_all(tools.join(NINJA_DIR)).unwrap();
    std::fs::copy(real_exe(&ninja), tools.join(NINJA_DIR).join("ninja.exe")).unwrap();
    std::fs::write(tools.join(format!("{NINJA_DIR}.id")), NINJA_SHA).unwrap();
    let off: Vec<PathBuf> = [&cmake, &ninja]
        .iter()
        .filter_map(|tool| tool.parent().map(Path::to_owned))
        .collect();
    let path = std::env::var_os("PATH").unwrap_or_default();
    let kept: Vec<PathBuf> = std::env::split_paths(&path)
        .filter(|dir| {
            !off.iter()
                .any(|o| o.as_os_str().eq_ignore_ascii_case(dir.as_os_str()))
        })
        .collect();
    Some(
        std::env::join_paths(kept)
            .unwrap()
            .to_string_lossy()
            .into_owned(),
    )
}

/// The executable `exe` runs: its target when it is a Chocolatey shim, which
/// stops working once copied; itself otherwise.
fn real_exe(exe: &Path) -> PathBuf {
    let help = Command::new(exe).arg("--shimgen-help").output();
    let text = help
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default();
    text.lines()
        .find_map(|line| line.trim().strip_prefix("Target: '"))
        .and_then(|rest| rest.strip_suffix('\''))
        .map_or_else(|| exe.to_owned(), PathBuf::from)
}

/// cuno with `args` in `p/app`, with `PATH` as `path` gives it.
fn cuno(p: &Project, args: &[&str], path: Option<&str>) -> Run {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_cuno"));
    cmd.args(args).current_dir(p.path().join("app"));
    match path {
        // The user's own flags and CMake settings, which must not reach a
        // recipe's build (`dependencies.md`, "Building").
        Some(path) => p.run_command_with(
            cmd,
            &[
                ("PATH", path),
                ("CFLAGS", "-DCUNO_USER_FLAG"),
                ("CMAKE_BUILD_PARALLEL_LEVEL", "1"),
            ],
        ),
        None => p.run_command(cmd),
    }
}

support::per_compiler! {
    /// A package depending on `mini = "1"` gets the library from the local
    /// index's recipe: CMake, from cuno's home and not `PATH`, builds it with
    /// the package's compiler; its line names the index; the package links it
    /// and runs with its DLL beside it; `Cuno.lock` records version 2 with
    /// `index` and the archive's `sha256`; the user's `CFLAGS` do not reach
    /// CMake; and a build with nothing changed runs CMake no more.
    ///
    /// Mutation: build it with another compiler than the package's, run the
    /// `cmake` on `PATH`, keep the user's variables, leave its DLL where CMake
    /// installed it, lock it as version 1, or have the second build
    /// configure it again; this test fails.
    a_recipe_library_is_built_and_linked = built_and_linked,
    [msvc = Msvc, clang = Clang, clang_cl = ClangCl, gcc = Gcc]
}

/// [`a_recipe_library_is_built_and_linked`] on one compiler, when it is here.
fn built_and_linked(name: &str, compiler: Compiler) {
    if require(compiler, Language::C, "x.c", "x.exe").is_none() {
        return;
    }
    let p = project("1", None, true);
    let Some(path) = tools(&p) else {
        return;
    };
    let run = cuno(&p, &["run", "--compiler", name], Some(&path));
    assert_eq!(run.code, Some(0), "{name}: {}", run.stderr);
    assert_eq!(run.stdout.trim(), "42", "{name}");
    assert!(
        run.stderr.contains("Compiling mini v1.0.0 (index local)"),
        "{name}: {}",
        run.stderr
    );
    // CMake was handed the package's compiler.
    let cache = std::fs::read_to_string(
        p.path()
            .join("app/target/recipes/mini/build/CMakeCache.txt"),
    )
    .unwrap();
    let wanted = match compiler {
        Compiler::Msvc => "cl.exe",
        Compiler::Clang => "clang.exe",
        Compiler::ClangCl => "clang-cl.exe",
        Compiler::Gcc => "gcc.exe",
    };
    let line = cache
        .lines()
        .find(|l| l.starts_with("CMAKE_C_COMPILER:"))
        .unwrap_or_default()
        .to_ascii_lowercase();
    assert!(line.ends_with(wanted), "{name}: {line}");
    let lock = std::fs::read_to_string(p.path().join("app/Cuno.lock")).unwrap();
    assert!(lock.contains("\nversion = 2\n"), "{name}: {lock}");
    assert!(
        lock.contains("name = \"mini\"\nversion = \"1.0.0\"\nindex = \"local\"\nsha256 = \""),
        "{name}: {lock}"
    );
    let again = cuno(&p, &["build", "--compiler", name], Some(&path));
    assert_eq!(again.code, Some(0), "{name}: {}", again.stderr);
    assert!(
        !again.stderr.contains("Compiling mini"),
        "{name}: {}",
        again.stderr
    );
}

/// A recipe dependency with no index set, no recipe for its name, no
/// version meeting its requirement, or a source whose SHA-256 is not the
/// recipe's is an error with exit code 3, saying which, and nothing is
/// built (`docs/en/specs/dependencies.md`, "The index and recipes").
///
/// Mutation: build without an index, take a version that does not meet the
/// requirement, or skip the SHA-256 check; this test fails.
#[test]
fn a_recipe_that_cannot_be_used_is_an_error() {
    let wrong = "0".repeat(64);
    for (p, says) in [
        (
            project("1", None, false),
            "error: `mini` needs a recipe index, and none is set",
        ),
        (
            project("2", None, true),
            "error: the recipe index has no version of `mini` matching ^2",
        ),
        (
            project("1", Some(&wrong), true),
            "error: the source of `mini` v1.0.0 from file:///",
        ),
    ] {
        let run = cuno(&p, &["build"], None);
        assert_eq!(run.code, Some(3), "{says}: {}", run.stderr);
        assert!(run.stderr.contains(says), "{says}: {}", run.stderr);
        assert!(!p.path().join("app/target/recipes").exists(), "{says}");
    }
    let p = project("1", None, true);
    std::fs::remove_file(p.path().join("idx/mi/mini.toml")).unwrap();
    let run = cuno(&p, &["build"], None);
    assert_eq!(run.code, Some(3), "{}", run.stderr);
    assert!(
        run.stderr
            .contains("error: the recipe index has no recipe for `mini`"),
        "{}",
        run.stderr
    );
}
