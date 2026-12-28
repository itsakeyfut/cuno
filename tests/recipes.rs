//! Libraries from recipes of a local index, built by CMake and Ninja that
//! cuno keeps in its home, with the package's compiler, and linked into the
//! package (`docs/en/specs/dependencies.md`, "Using existing
//! libraries through recipes"). Nothing reaches the network: each source is
//! a `file://` archive, and the test's cuno home is given the CMake and
//! Ninja on `PATH` where cuno keeps its pinned ones, with `PATH` then
//! cleared of them (on Windows) or shadowed by ones that fail (elsewhere,
//! where they sit beside the compilers), so a build can only have used
//! what cuno keeps. The one exception is SDL3's test, on Linux, which
//! fetches SDL's own release.

mod support;

use std::path::{Path, PathBuf};
use std::process::Command;

use support::archive::{sha256, tar};
use support::compilers::{Compiler, Language, require, require_llvm_tool, require_on_path};
use support::{Project, Run};

/// The compilers of this system: MSVC and clang-cl are Windows'.
const COMPILERS: &[(&str, Compiler)] = &[
    #[cfg(windows)]
    ("msvc", Compiler::Msvc),
    ("clang", Compiler::Clang),
    #[cfg(windows)]
    ("clang-cl", Compiler::ClangCl),
    #[cfg(not(target_os = "macos"))]
    ("gcc", Compiler::Gcc),
    #[cfg(target_os = "macos")]
    ("apple-clang", Compiler::AppleClang),
];

/// The pinned versions' directories, the SHA-256 of this system's archives
/// as cuno records them, and the top directory of its CMake archive.
const CMAKE_DIR: &str = "cmake-4.5.1";
const NINJA_DIR: &str = "ninja-1.13.2";
#[cfg(windows)]
const CMAKE_SHA: &str = "bfe6eadb245dc8213e0d3feea316b520cb2aae92f5667ffd76059ba6b05c430c";
#[cfg(windows)]
const NINJA_SHA: &str = "07fc8261b42b20e71d1720b39068c2e14ffcee6396b76fb7a795fb460b78dc65";
#[cfg(windows)]
const CMAKE_TOP: &str = "cmake-4.5.1-windows-x86_64";
#[cfg(target_os = "linux")]
const CMAKE_SHA: &str = "83b71181fb62b4fe8f26067a9321448572e7a43bd04ff6c7f54a24c33698f16d";
#[cfg(target_os = "linux")]
const NINJA_SHA: &str = "5749cbc4e668273514150a80e387a957f933c6ed3f5f11e03fb30955e2bbead6";
#[cfg(target_os = "linux")]
const CMAKE_TOP: &str = "cmake-4.5.1-linux-x86_64";
#[cfg(target_os = "macos")]
const CMAKE_SHA: &str = "e1fb288543e4eb2a410e385ecebc64323bda51f0205782f2b094ccd5d572ca2d";
#[cfg(target_os = "macos")]
const NINJA_SHA: &str = "c99048673aa765960a99cf10c6ddb9f1fad506099ff0a0e137ad8960a88f321b";
/// On macOS `bin/cmake` sits inside an app bundle, so the directory the
/// link replaces is two levels under the archive's top, and its parent is
/// made first.
#[cfg(target_os = "macos")]
const CMAKE_TOP: &str = "cmake-4.5.1-macos-universal/CMake.app/Contents";

/// A library of the system the linker finds anyway, which a fake
/// installation's recipe names in `links`.
#[cfg(windows)]
const SYSTEM_LINK: &str = "kernel32";
#[cfg(not(windows))]
const SYSTEM_LINK: &str = "m";

/// `mini`'s shared library as CMake installs it, from the build's
/// directory.
#[cfg(windows)]
const INSTALLED_MINI: &str = "install/bin/mini.dll";
#[cfg(not(windows))]
const INSTALLED_MINI: &str = "install/lib/libmini.so";

/// A library's source as it is packed: `<name>-<version>/` holding `files`.
struct Source<'a> {
    name: &'a str,
    version: &'a str,
    files: Vec<(&'a str, String)>,
}

/// `mini`, a shared C++ library whose `mini_answer()` is the `MINI_ANSWER`
/// its recipe sets, and which fails to compile if the user's `CXXFLAGS`
/// reach it; with `extra.h` installed too when `extra`.
fn mini(version: &str, extra: bool) -> Source<'_> {
    let mut files = vec![
        (
            "CMakeLists.txt",
            format!(
                "cmake_minimum_required(VERSION 3.15)\nproject(mini CXX)\n\
                 find_package(Fake QUIET)\n\
                 add_library(mini SHARED mini.cpp)\n\
                 target_compile_definitions(mini PRIVATE MINI_BUILD MINI_ANSWER=${{MINI_ANSWER}})\n\
                 target_include_directories(mini PRIVATE include)\n\
                 install(TARGETS mini RUNTIME DESTINATION bin LIBRARY DESTINATION lib ARCHIVE DESTINATION lib)\n\
                 install(FILES include/mini.h DESTINATION include)\n{}",
                if extra {
                    "install(FILES include/extra.h DESTINATION include)\n"
                } else {
                    ""
                }
            ),
        ),
        (
            "include/mini.h",
            "#pragma once\n#ifndef _WIN32\n#define MINI_EXPORT __attribute__((visibility(\"default\")))\n\
             #elif defined(MINI_BUILD)\n#define MINI_EXPORT __declspec(dllexport)\n#else\n\
             #define MINI_EXPORT __declspec(dllimport)\n#endif\n#ifdef __cplusplus\nextern \"C\" {\n#endif\n\
             MINI_EXPORT int mini_answer(void);\n#ifdef __cplusplus\n}\n#endif\n"
                .to_owned(),
        ),
        (
            "mini.cpp",
            "#include \"mini.h\"\n#include <string>\n#ifdef CUNO_USER_FLAG\n\
             #error the user's flags reached the recipe's build\n#endif\n\
             int mini_answer(void) { return std::stoi(std::to_string(MINI_ANSWER)); }\n"
                .to_owned(),
        ),
    ];
    if extra {
        files.push((
            "include/extra.h",
            "#pragma once\n#define EXTRA 1\n".to_owned(),
        ));
    }
    Source {
        name: "mini",
        version,
        files,
    }
}

/// `stat`, a static C++ library whose `stat_value()` is 7.
fn stat() -> Source<'static> {
    Source {
        name: "stat",
        version: "1.0.0",
        files: vec![
            (
                "CMakeLists.txt",
                "cmake_minimum_required(VERSION 3.15)\nproject(stat CXX)\n\
                 add_library(stat STATIC stat.cpp)\n\
                 install(TARGETS stat ARCHIVE DESTINATION lib)\n\
                 install(FILES stat.h DESTINATION include)\n"
                    .to_owned(),
            ),
            (
                "stat.h",
                "#pragma once\n#ifdef __cplusplus\nextern \"C\" {\n#endif\nint stat_value(void);\n\
                 #ifdef __cplusplus\n}\n#endif\n"
                    .to_owned(),
            ),
            (
                "stat.cpp",
                "#include \"stat.h\"\n#include <string>\n\
                 int stat_value(void) { return static_cast<int>(std::string(\"seven..\").size()); }\n"
                    .to_owned(),
            ),
        ],
    }
}

/// Packs `source` into `p` as `<name>-<version>.tar.gz` and returns the
/// recipe's `[[version]]` entry for it, with `sha` in place of the
/// archive's own when given.
fn pack(p: &Project, source: &Source<'_>, sha: Option<&str>) -> String {
    let dir = format!("{}-{}", source.name, source.version);
    for (file, text) in &source.files {
        let path = p.path().join("pack").join(&dir).join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
    }
    let archive = format!("{dir}.tar.gz");
    tar(
        &p.path().join("pack"),
        &["-czf", &format!("../{archive}"), &dir],
    );
    let file = p.path().join(&archive);
    let sha = sha.map_or_else(|| sha256(&file), str::to_owned);
    let url = support::file_url(&file);
    format!(
        "\n[[version]]\nversion = \"{}\"\nurl = \"{url}\"\nsha256 = \"{sha}\"\n",
        source.version
    )
}

/// Writes `name`'s recipe into the index `idx`, with its `versions`.
fn recipe(p: &Project, name: &str, kind: &str, options: &str, versions: &str) {
    let path = p
        .path()
        .join("idx")
        .join(&name[..2])
        .join(format!("{name}.toml"));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(
        &path,
        format!(
            "name = \"{name}\"\nkind = \"{kind}\"\nbuild-system = \"cmake\"\nlinks = [\"{name}\"]\n\n\
             [options]\n{options}{versions}"
        ),
    )
    .unwrap();
}

/// Names the index `idx` in `p`'s cuno home.
fn set_index(p: &Project) {
    set_index_in(p, p.home());
}

/// Names `p`'s index `idx` in the cuno home `home`.
fn set_index_in(p: &Project, home: &Path) {
    let idx = p
        .path()
        .join("idx")
        .display()
        .to_string()
        .replace('\\', "/");
    std::fs::write(
        home.join("config.toml"),
        format!("[index]\npath = \"{idx}\"\n"),
    )
    .unwrap();
}

/// A project whose `app` (C) depends on `mini = "<requirement>"` alone,
/// printing its answer; `mini` 1.0.0 is packed and in the index, whose
/// recipe gives `sha` when given, and the index is named unless not
/// `index`.
fn project(requirement: &str, sha: Option<&str>, index: bool) -> Project {
    let p = Project::new()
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
    let version = pack(&p, &mini("1.0.0", false), sha);
    recipe(&p, "mini", "shared", "MINI_ANSWER = \"42\"\n", &version);
    if index {
        set_index(&p);
    }
    p
}

/// Gives `p`'s cuno home the CMake and Ninja on `PATH` where cuno keeps its
/// pinned ones, and returns `PATH` without their directories, or `None`
/// when they are not here and the tests may skip.
fn tools(p: &Project) -> Option<String> {
    tools_in(p.home())
}

/// [`tools`] for the cuno home `home`.
fn tools_in(home: &Path) -> Option<String> {
    let cmake = require_on_path("cmake")?;
    let ninja = require_on_path("ninja")?;
    let tools = home.join("tools");
    let cmake_dir = tools.join(CMAKE_DIR);
    std::fs::create_dir_all(&cmake_dir).unwrap();
    // CMake finds its modules from where its executable is, so the whole
    // installation is reached through a junction (a symbolic link outside
    // Windows).
    let installed = cmake.parent().and_then(Path::parent).unwrap();
    #[cfg(windows)]
    {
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
    }
    #[cfg(not(windows))]
    {
        let link = cmake_dir.join(CMAKE_TOP);
        std::fs::create_dir_all(link.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(installed, link).unwrap();
    }
    std::fs::write(tools.join(format!("{CMAKE_DIR}.id")), CMAKE_SHA).unwrap();
    std::fs::create_dir_all(tools.join(NINJA_DIR)).unwrap();
    let ninja_exe = format!("ninja{}", std::env::consts::EXE_SUFFIX);
    support::copy_executable(&real_exe(&ninja), &tools.join(NINJA_DIR).join(ninja_exe));
    std::fs::write(tools.join(format!("{NINJA_DIR}.id")), NINJA_SHA).unwrap();
    Some(path_without(home, [&cmake, &ninja]))
}

/// `PATH` with no CMake or Ninja a build could run in place of cuno's:
/// on Windows without the directories of `tools`; elsewhere, where they
/// sit beside the compilers, with a directory of `home` first whose
/// `cmake` and `ninja` fail, saying so.
#[cfg(windows)]
fn path_without(_home: &Path, tools: [&PathBuf; 2]) -> String {
    let off: Vec<PathBuf> = tools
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
    std::env::join_paths(kept)
        .unwrap()
        .to_string_lossy()
        .into_owned()
}

/// [`path_without`] elsewhere than Windows.
#[cfg(not(windows))]
fn path_without(home: &Path, _tools: [&PathBuf; 2]) -> String {
    let shadow = home.join("shadowed");
    std::fs::create_dir_all(&shadow).unwrap();
    for tool in ["cmake", "ninja"] {
        let file = shadow.join(tool);
        support::put_executable(
            &file,
            format!("#!/bin/sh\necho \"the {tool} on PATH was run\" >&2\nexit 1\n").as_bytes(),
        );
    }
    let path = std::env::var_os("PATH").unwrap_or_default();
    let dirs = std::iter::once(shadow).chain(std::env::split_paths(&path));
    std::env::join_paths(dirs)
        .unwrap()
        .to_string_lossy()
        .into_owned()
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

/// cuno with `args` in `p/app`; with `path`, `PATH` as it gives it and the
/// user's own flags and CMake settings, which must not reach a recipe's
/// build (`dependencies.md`, "Building"): each would break it if it did,
/// a launcher that does not exist, an install moved under `DESTDIR`, one
/// named in lower case as Windows lets it be, and a package that stops the
/// configure, where `find_package(Fake)` would find it by `Fake_ROOT` or
/// `Fake_DIR`.
fn cuno(p: &Project, args: &[&str], path: Option<&str>) -> Run {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_cuno"));
    cmd.args(args).current_dir(p.path().join("app"));
    let destdir = p.path().join("destdir").display().to_string();
    let fake = p.path().join("fake");
    std::fs::create_dir_all(&fake).unwrap();
    std::fs::write(
        fake.join("FakeConfig.cmake"),
        "message(FATAL_ERROR \"the user's Fake was found\")\n",
    )
    .unwrap();
    let fake = fake.display().to_string();
    match path {
        Some(path) => p.run_command_with(
            cmd,
            &[
                ("PATH", path),
                ("CFLAGS", "-DCUNO_USER_FLAG"),
                ("CXXFLAGS", "-DCUNO_USER_FLAG"),
                ("cmake_cxx_compiler_launcher", "cuno-no-such-launcher"),
                ("DESTDIR", &destdir),
                ("Fake_ROOT", &fake),
                ("Fake_DIR", &fake),
            ],
        ),
        None => p.run_command(cmd),
    }
}

/// The line of `name` in `p`'s CMake cache for `recipe`, after the `=`.
fn cached(p: &Project, recipe: &str, name: &str) -> String {
    let cache =
        std::fs::read_to_string(latest_build(p, recipe).join("build/CMakeCache.txt")).unwrap();
    cache
        .lines()
        .find(|l| l.starts_with(&format!("{name}:")))
        .and_then(|l| l.split_once('='))
        .map(|(_, value)| value.to_owned())
        .unwrap_or_default()
}

/// The builds of `recipe` kept in `p`'s cuno home, one per key.
fn builds(p: &Project, recipe: &str) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(p.home().join("builds")) else {
        return Vec::new();
    };
    entries
        .flatten()
        .map(|e| e.path())
        .filter(|d| {
            d.is_dir()
                && d.file_name()
                    .is_some_and(|n| n.to_string_lossy().starts_with(&format!("{recipe}-")))
        })
        .collect()
}

/// The build of `recipe` configured last.
fn latest_build(p: &Project, recipe: &str) -> PathBuf {
    builds(p, recipe)
        .into_iter()
        .max_by_key(|d| {
            std::fs::metadata(d.join("build/CMakeCache.txt"))
                .and_then(|m| m.modified())
                .ok()
        })
        .expect("a build in cuno home")
}

/// Runs `p`'s built `app` with `PATH` holding only Windows' own directory,
/// or elsewhere with no `LD_LIBRARY_PATH`: what it needs beyond the system
/// has to be beside it.
fn run_alone(p: &Project) -> std::process::Output {
    let exe = format!("app/target/debug/app{}", std::env::consts::EXE_SUFFIX);
    let mut cmd = Command::new(p.path().join(exe));
    #[cfg(windows)]
    {
        let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
        cmd.env("PATH", Path::new(&root).join("System32"));
    }
    #[cfg(not(windows))]
    cmd.env_remove("LD_LIBRARY_PATH");
    cmd.output().unwrap()
}

support::per_compiler! {
    /// A package using a shared and a static C++ library from recipes, and
    /// a path dependency that uses the shared one, builds and runs: `cuno
    /// check` first works on a tree never built; CMake, from cuno's home and
    /// not `PATH`, builds each with the package's compiler, its target,
    /// `RelWithDebInfo`, the package's runtime and the recipe's options,
    /// and none of the user's flags or CMake settings; each has its line;
    /// the program runs with nothing beside it but what cuno put there (no
    /// GCC runtime DLL); `Cuno.lock` records version 2 with `index` and
    /// `sha256`; and a build with nothing changed does not run CMake again.
    ///
    /// Mutations:
    /// - plan no recipe for a check
    /// - build with another compiler or target
    /// - drop the recipe's options, `RelWithDebInfo`, the runtime or the
    ///   compiler's version
    /// - run the `cmake` on `PATH`
    /// - keep the user's variables (in any case, `Fake_ROOT` and `Fake_DIR`
    ///   included)
    /// - let CMake read its package registries
    /// - give GCC no static runtime
    /// - name a static library as a shared one
    /// - let the dependency's compiles not wait
    /// - leave the DLL where CMake installed it
    /// - lock it as version 1
    /// - have the second build configure it again
    ///
    /// Each of these makes this test fail.
    recipe_libraries_are_built_and_linked = built_and_linked,
    [#[cfg(windows)] msvc = Msvc, clang = Clang, #[cfg(windows)] clang_cl = ClangCl, #[cfg(not(target_os = "macos"))] gcc = Gcc, #[cfg(target_os = "macos")] apple_clang = AppleClang]
}

/// `leaky`, a static library of C++ and C whose `leaky_size()` (C++) is 7,
/// whose `leaky_poke(i)` (C) writes element `i` of an 8-byte heap buffer,
/// and whose `leaky_runs()` says whether CMake's run check of a program
/// that leaks succeeded; its CMakeLists sets `CMAKE_C_FLAGS` itself.
fn leaky() -> Source<'static> {
    Source {
        name: "leaky",
        version: "1.0.0",
        files: vec![
            (
                "CMakeLists.txt",
                "cmake_minimum_required(VERSION 3.15)\nproject(leaky C CXX)\n\
                 set(CMAKE_C_FLAGS \"\")\n\
                 include(CheckCSourceRuns)\n\
                 check_c_source_runs(\"#include <stdlib.h>\\nint main(void) { void *p = malloc(16); return p == 0; }\" LEAKY_RUNS)\n\
                 add_library(leaky STATIC leaky.cpp leaky_c.c)\n\
                 target_compile_definitions(leaky PRIVATE LEAKY_RUNS=$<BOOL:${LEAKY_RUNS}>)\n\
                 install(TARGETS leaky ARCHIVE DESTINATION lib)\n\
                 install(FILES leaky.h DESTINATION include)\n"
                    .to_owned(),
            ),
            (
                "leaky.h",
                "#pragma once\n#ifdef __cplusplus\nextern \"C\" {\n#endif\n\
                 int leaky_size(void);\nint leaky_poke(int i);\nint leaky_runs(void);\n\
                 #ifdef __cplusplus\n}\n#endif\n"
                    .to_owned(),
            ),
            (
                "leaky.cpp",
                "#include \"leaky.h\"\n#include <string>\n\
                 int leaky_size(void) { return static_cast<int>(std::string(\"seven..\").size()); }\n\
                 int leaky_runs(void) { return LEAKY_RUNS; }\n"
                    .to_owned(),
            ),
            (
                "leaky_c.c",
                "#include \"leaky.h\"\n#include <stdlib.h>\n\
                 int leaky_poke(int i) {\n\
                 volatile int n = i;\n\
                 char *p;\n\
                 if (n == 9) { volatile int m = 2147483647; volatile int s = m + n; return 0 * s; }\n\
                 p = (char *)malloc(8);\n\
                 int r;\n\
                 p[n] = 1;\n\
                 r = p[0];\n\
                 free(p);\n\
                 return r;\n\
                 }\n"
                    .to_owned(),
            ),
        ],
    }
}

support::per_compiler! {
    /// Under a profile with `sanitize = ["address"]`, a C++ program using a
    /// shared and a static C++ library from recipes links and runs (MSVC's
    /// standard library refuses to link code built with AddressSanitizer
    /// to code built without); an overflow inside the static library's own
    /// C code is reported there, though its CMakeLists sets `CMAKE_C_FLAGS`
    /// itself, so it was built with the sanitizer; CMake's run check of a
    /// program that leaks still succeeds, as it is built without; and the
    /// profile without it keeps a build of its own (`docs/en/specs/
    /// dependencies.md`, "Building").
    ///
    /// The same with UndefinedBehaviorSanitizer added, where the compiler
    /// has it, whose report inside the static library's C code stops the
    /// program.
    ///
    /// Mutations, each failing this test:
    /// - give a recipe's CMake no sanitizer flags, or no link flags for
    ///   clang or clang-cl (AddressSanitizer's libraries or thunk)
    /// - leave the sanitizers out of its key
    /// - give its compile `-fsanitize=` alone, without the stop flag
    recipe_libraries_are_built_with_the_sanitizers = sanitized,
    [#[cfg(windows)] msvc = Msvc, clang = Clang, #[cfg(windows)] clang_cl = ClangCl, #[cfg(not(target_os = "macos"))] gcc = Gcc, #[cfg(target_os = "macos")] apple_clang = AppleClang]
}

/// [`recipe_libraries_are_built_with_the_sanitizers`] on one compiler,
/// when it is here: MinGW's GCC has no sanitizer runtime, and is refused.
fn sanitized(name: &str, compiler: Compiler) {
    if require(compiler, Language::C, "x.c", "x.exe").is_none()
        || (cfg!(windows) && compiler == Compiler::Gcc)
    {
        return;
    }
    let p = Project::new()
        .file(
            "app/Cuno.toml",
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\ncxx-std = \"c++17\"\n\n\
             [dependencies]\nmini = \"1\"\nleaky = \"1\"\n\n\
             [profile.asan]\ninherits = \"dev\"\nsanitize = [\"address\"]\n\n\
             [profile.both]\ninherits = \"dev\"\nsanitize = [\"address\", \"undefined\"]\n",
        )
        .file(
            "app/src/main.cpp",
            "#include <cstdio>\n#include <string>\n#include <mini.h>\n#include <leaky.h>\n\n\
             int main(int argc, char **) {\n\
                 std::string answer = std::to_string(mini_answer());\n\
                 std::printf(\"%s %d %d\\n\", answer.c_str(), leaky_size(), leaky_runs());\n\
                 return argc > 2 ? leaky_poke(9) : argc > 1 ? leaky_poke(8) : 0;\n\
             }\n",
        );
    let version = pack(&p, &mini("1.0.0", false), None);
    recipe(&p, "mini", "shared", "MINI_ANSWER = \"42\"\n", &version);
    let version = pack(&p, &leaky(), None);
    recipe(&p, "leaky", "static", "", &version);
    set_index(&p);
    let Some(path) = tools(&p) else {
        return;
    };
    let run = cuno(
        &p,
        &["run", "--compiler", name, "--profile", "asan"],
        Some(&path),
    );
    assert_eq!(run.code, Some(0), "{name}: {}", run.stderr);
    assert_eq!(run.stdout.trim(), "42 7 1", "{name}");
    let run = cuno(
        &p,
        &["run", "--compiler", name, "--profile", "asan", "--", "poke"],
        Some(&path),
    );
    let err = run.stderr.replace('\\', "/");
    assert!(
        run.code != Some(0)
            && err.contains("ERROR: AddressSanitizer: heap-buffer-overflow")
            && err.contains("leaky_c.c"),
        "{name}: {err}"
    );
    // Without the sanitizer, a build of its own.
    let run = cuno(&p, &["run", "--compiler", name], Some(&path));
    assert_eq!(run.code, Some(0), "{name}: {}", run.stderr);
    assert_eq!(builds(&p, "leaky").len(), 2, "{name}");
    // UndefinedBehaviorSanitizer too, where the compiler has it: its
    // libraries reach the recipes' links.
    if compiler != Compiler::Msvc {
        let run = cuno(
            &p,
            &["run", "--compiler", name, "--profile", "both"],
            Some(&path),
        );
        assert_eq!(run.code, Some(0), "{name}: {}", run.stderr);
        assert_eq!(run.stdout.trim(), "42 7 1", "{name}");
        // Undefined behaviour inside the recipe's own C code stops the
        // program, so the recipe's compile took the stop flag too.
        let run = cuno(
            &p,
            &[
                "run",
                "--compiler",
                name,
                "--profile",
                "both",
                "--",
                "a",
                "b",
            ],
            Some(&path),
        );
        assert!(
            run.code != Some(0)
                && run
                    .stderr
                    .contains("runtime error: signed integer overflow"),
            "{name}: {}",
            run.stderr
        );
    }
}

/// `cuno lint`, which runs the dev build's rules and so builds the recipes
/// a source includes, builds them with the dev profile's sanitizers, as
/// the dev build does: one build of each, not one apiece; and a C package
/// with a C++ recipe is refused UndefinedBehaviorSanitizer alone with the
/// C runtime's DLL on Windows clang, which does not link
/// (`docs/en/specs/build.md`, "Sanitizers").
///
/// Mutation: build the recipes for lint with no sanitizers; leave the
/// dependencies out of what makes a package C++ for the refusal; this test
/// fails.
#[test]
fn recipes_are_built_alike_for_lint_and_build() {
    if require(Compiler::Clang, Language::C, "x.c", "x.exe").is_none()
        || require_llvm_tool("clang-tidy").is_none()
    {
        return;
    }
    let p = Project::new()
        .file(
            "app/Cuno.toml",
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\ncxx-std = \"c++17\"\n\n\
             [dependencies]\nleaky = \"1\"\n\n\
             [profile.dev]\nsanitize = [\"address\"]\n",
        )
        .file(
            "app/src/main.cpp",
            "#include <leaky.h>\nint main() { return leaky_size() == 7 ? 0 : 1; }\n",
        );
    let version = pack(&p, &leaky(), None);
    recipe(&p, "leaky", "static", "", &version);
    set_index(&p);
    let Some(path) = tools(&p) else {
        return;
    };
    let lint = cuno(&p, &["lint", "--compiler", "clang"], Some(&path));
    assert_eq!(lint.code, Some(0), "{}", lint.stderr);
    let build = cuno(&p, &["build", "--compiler", "clang"], Some(&path));
    assert_eq!(build.code, Some(0), "{}", build.stderr);
    assert_eq!(builds(&p, "leaky").len(), 1);
    if cfg!(windows) {
        let c = Project::new()
            .file(
                "app/Cuno.toml",
                "[package]\nname = \"app\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n\
                 [dependencies]\nleaky = \"1\"\n\n\
                 [profile.ub]\ninherits = \"dev\"\nsanitize = [\"undefined\"]\n",
            )
            .file(
                "app/src/main.c",
                "#include <leaky.h>\nint main(void) { return leaky_size() == 7 ? 0 : 1; }\n",
            );
        let version = pack(&c, &leaky(), None);
        recipe(&c, "leaky", "static", "", &version);
        set_index(&c);
        let Some(path) = tools(&c) else {
            return;
        };
        let refused = cuno(
            &c,
            &["build", "--compiler", "clang", "--profile", "ub"],
            Some(&path),
        );
        assert!(
            refused.code == Some(3)
                && refused
                    .stderr
                    .contains("cannot link C++ built with `sanitize = [\"undefined\"]`"),
            "{}",
            refused.stderr
        );
    }
}

/// [`recipe_libraries_are_built_and_linked`] on one compiler, when it is
/// here.
fn built_and_linked(name: &str, compiler: Compiler) {
    if require(compiler, Language::C, "x.c", "x.exe").is_none() {
        return;
    }
    let p = Project::new()
        .file(
            "app/Cuno.toml",
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n\
             [dependencies]\nmini = \"1\"\nstat = \"1\"\nwrap = { path = \"../wrap\" }\n",
        )
        .file(
            "app/src/main.c",
            "#include <stdio.h>\n#include <mini.h>\n#include <stat.h>\n#include <wrap/wrap.h>\n\n\
             int main(void) {\n    printf(\"%d %d %d\\n\", mini_answer(), stat_value(), wrap_answer());\n    return 0;\n}\n",
        )
        .file(
            "wrap/Cuno.toml",
            "[package]\nname = \"wrap\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n[lib]\n\n\
             [dependencies]\nmini = \"1\"\n",
        )
        .file(
            "wrap/include/wrap/wrap.h",
            "#pragma once\nint wrap_answer(void);\n",
        )
        .file(
            "wrap/src/wrap.c",
            "#include <mini.h>\n#include <wrap/wrap.h>\nint wrap_answer(void) { return mini_answer() + 1; }\n",
        );
    let version = pack(&p, &mini("1.0.0", false), None);
    recipe(&p, "mini", "shared", "MINI_ANSWER = \"42\"\n", &version);
    let version = pack(&p, &stat(), None);
    recipe(&p, "stat", "static", "", &version);
    set_index(&p);
    let Some(path) = tools(&p) else {
        return;
    };
    // On a tree never built, with as many jobs as the machine has: `wrap`'s
    // compile could start at once, and must wait for `mini`'s install.
    let run = cuno(&p, &["run", "--compiler", name], Some(&path));
    assert_eq!(run.code, Some(0), "{name}: {}", run.stderr);
    assert_eq!(run.stdout.trim(), "42 7 43", "{name}");
    for line in [
        "Compiling mini v1.0.0 (index)",
        "Compiling stat v1.0.0 (index)",
    ] {
        assert!(run.stderr.contains(line), "{name}: {}", run.stderr);
    }
    let alone = run_alone(&p);
    assert!(
        alone.status.success(),
        "{name}: {:?} {}",
        alone.status,
        String::from_utf8_lossy(&alone.stderr)
    );
    // What CMake was handed.
    let program = match compiler {
        Compiler::Msvc => "cl",
        Compiler::Clang | Compiler::AppleClang => "clang",
        Compiler::ClangCl => "clang-cl",
        Compiler::Gcc => "gcc",
    };
    let program = format!("{program}{}", std::env::consts::EXE_SUFFIX);
    let c = cached(&p, "mini", "CMAKE_C_COMPILER").to_ascii_lowercase();
    assert!(c.ends_with(&program), "{name}: {c}");
    assert_eq!(
        cached(&p, "mini", "CMAKE_BUILD_TYPE"),
        "RelWithDebInfo",
        "{name}"
    );
    // The MSVC runtime is Windows' alone: none is handed to CMake elsewhere.
    assert_eq!(
        cached(&p, "mini", "CMAKE_MSVC_RUNTIME_LIBRARY"),
        if cfg!(windows) {
            "MultiThreadedDLL"
        } else {
            ""
        },
        "{name}"
    );
    assert!(
        !cached(&p, "mini", "CUNO_COMPILER_VERSION").is_empty(),
        "{name}"
    );
    // A package registered on the machine is not looked at.
    for registry in [
        "CMAKE_FIND_USE_PACKAGE_REGISTRY",
        "CMAKE_FIND_USE_SYSTEM_PACKAGE_REGISTRY",
    ] {
        assert_eq!(cached(&p, "mini", registry), "OFF", "{name}: {registry}");
    }
    // Its headers reach the program as system headers, with no macro
    // (`dependencies.md`, "Building together with dependencies").
    let commands = std::fs::read_to_string(p.path().join("app/compile_commands.json")).unwrap();
    let system = if matches!(compiler, Compiler::Msvc | Compiler::ClangCl) {
        "/external:I"
    } else {
        "-isystem"
    };
    assert!(
        commands.contains(system) && commands.contains("recipes"),
        "{name}: {commands}"
    );
    assert!(!commands.contains("MINI_API"), "{name}: {commands}");
    // Clang is given Windows' target there, and no target elsewhere.
    let target = cached(&p, "mini", "CMAKE_CXX_COMPILER_TARGET");
    match compiler {
        Compiler::Clang | Compiler::ClangCl if cfg!(windows) => {
            assert_eq!(target, "x86_64-pc-windows-msvc", "{name}");
        }
        Compiler::Msvc
        | Compiler::Clang
        | Compiler::ClangCl
        | Compiler::Gcc
        | Compiler::AppleClang => assert_eq!(target, "", "{name}"),
    }
    let lock = std::fs::read_to_string(p.path().join("app/Cuno.lock")).unwrap();
    assert!(lock.contains("\nversion = 2\n"), "{name}: {lock}");
    assert!(
        lock.contains("name = \"mini\"\nversion = \"1.0.0\"\nindex = \"cuno\"\nsha256 = \""),
        "{name}: {lock}"
    );
    let again = cuno(&p, &["build", "--compiler", name], Some(&path));
    assert_eq!(again.code, Some(0), "{name}: {}", again.stderr);
    assert!(
        !again.stderr.contains("Compiling mini"),
        "{name}: {}",
        again.stderr
    );
    assert!(
        !again.stderr.contains("Compiling stat"),
        "{name}: {}",
        again.stderr
    );
    // A check on a tree never built builds the recipes too, whose headers
    // its compiles read.
    std::fs::remove_dir_all(p.path().join("app/target")).unwrap();
    let check = cuno(&p, &["check", "--compiler", name], Some(&path));
    assert_eq!(check.code, Some(0), "{name}: {}", check.stderr);
    assert!(
        check.stderr.contains("Checking mini v1.0.0 (index)"),
        "{name}: {}",
        check.stderr
    );
}

/// What a recipe's build gives over time, on the first compiler here: a
/// version the lock records is kept when a newer one is added, `--locked`
/// passes, and `cuno update` names the change; the newer build starts from
/// nothing, so a header only the old version installed is gone and the
/// new DLL replaces the old beside the program; the static runtime reaches
/// CMake (off macOS, which refuses it); and a CMake that fails is `could not compile` with its output,
/// exit code 1 (`dependencies.md`, "Building"). Its output, piped, has no
/// progress line.
///
/// Mutations:
/// - keep the old install
/// - choose the newest version over the locked one
/// - show the same version as an archive digest in `cuno update`
/// - leave a DLL of the same size in place
/// - map the static runtime to the DLL one
/// - report CMake's failure as a link failure
/// - hide its output
/// - draw the progress line when not on a terminal
///
/// Each of these makes this test fail.
#[test]
fn a_recipe_s_build_follows_its_version() {
    let Some((name, _)) = COMPILERS
        .iter()
        .copied()
        .find(|&(_, c)| require(c, Language::C, "x.c", "x.exe").is_some())
    else {
        return;
    };
    let p = project("1", None, true);
    let Some(path) = tools(&p) else {
        return;
    };
    let old = pack(&p, &mini("1.0.0", true), None);
    recipe(&p, "mini", "shared", "MINI_ANSWER = \"1\"\n", &old);
    let uses_extra = "#include <stdio.h>\n#include <mini.h>\n#include <extra.h>\n\n\
                      int main(void) {\n    printf(\"%d\\n\", mini_answer() + EXTRA);\n    return 0;\n}\n";
    let p = p.file("app/src/main.c", uses_extra);
    let run = cuno(&p, &["run", "--compiler", name], Some(&path));
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(run.stdout.trim(), "2");
    // Piped, not a terminal: no progress line, nothing redrawn
    // (`docs/en/specs/dependencies.md`, "Fetching and the cache").
    assert!(
        !run.stderr.contains("[K") && !run.stderr.contains("[configure]"),
        "{:?}",
        run.stderr
    );
    // A newer version, the locked one kept.
    let new = pack(&p, &mini("1.1.0", false), None);
    let both = format!("{old}{new}[version.options]\nMINI_ANSWER = \"5\"\n");
    recipe(&p, "mini", "shared", "MINI_ANSWER = \"1\"\n", &both);
    let locked = cuno(&p, &["build", "--locked", "--compiler", name], Some(&path));
    assert_eq!(locked.code, Some(0), "{}", locked.stderr);
    let update = cuno(&p, &["update"], Some(&path));
    assert_eq!(update.code, Some(0), "{}", update.stderr);
    assert!(
        update.stderr.contains("mini v1.0.0 -> v1.1.0"),
        "{}",
        update.stderr
    );
    // 1.1.0 does not install extra.h, and the old copy has been removed.
    let stale = cuno(&p, &["build", "--compiler", name], Some(&path));
    assert_eq!(stale.code, Some(1), "{}", stale.stderr);
    assert!(stale.stderr.contains("extra.h"), "{}", stale.stderr);
    let p = p.file(
        "app/src/main.c",
        "#include <stdio.h>\n#include <mini.h>\n\nint main(void) {\n    printf(\"%d\\n\", mini_answer());\n    return 0;\n}\n",
    );
    let run = cuno(&p, &["run", "--compiler", name], Some(&path));
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(run.stdout.trim(), "5");
    // The static runtime, which macOS refuses before any recipe is built.
    if !cfg!(target_os = "macos") {
        let toml = std::fs::read_to_string(p.path().join("app/Cuno.toml")).unwrap();
        std::fs::write(
            p.path().join("app/Cuno.toml"),
            toml.replace(
                "[dependencies]",
                "[build]\nruntime = \"static\"\n\n[dependencies]",
            ),
        )
        .unwrap();
        let built = cuno(&p, &["build", "--compiler", name], Some(&path));
        assert_eq!(built.code, Some(0), "{}", built.stderr);
        assert_eq!(
            cached(&p, "mini", "CMAKE_MSVC_RUNTIME_LIBRARY"),
            if cfg!(windows) { "MultiThreaded" } else { "" }
        );
    }
    // A CMake that fails.
    let broken = mini("1.2.0", false);
    let broken = Source {
        files: broken
            .files
            .into_iter()
            .map(|(file, text)| {
                if file == "CMakeLists.txt" {
                    (
                        file,
                        format!("message(FATAL_ERROR \"cuno-broken-recipe\")\n{text}"),
                    )
                } else {
                    (file, text)
                }
            })
            .collect(),
        ..broken
    };
    let all = format!("{both}{}", pack(&p, &broken, None));
    recipe(&p, "mini", "shared", "MINI_ANSWER = \"1\"\n", &all);
    let update = cuno(&p, &["update"], Some(&path));
    assert_eq!(update.code, Some(0), "{}", update.stderr);
    let failed = cuno(&p, &["build", "--compiler", name], Some(&path));
    assert_eq!(failed.code, Some(1), "{}", failed.stderr);
    assert!(
        failed.stderr.contains("cuno-broken-recipe"),
        "{}",
        failed.stderr
    );
    assert!(
        failed.stderr.contains("error: could not compile `mini`"),
        "{}",
        failed.stderr
    );
}

/// A recipe dependency the bundled index has no recipe for, no recipe for
/// its name in a local index, a recipe
/// naming another, no version meeting its requirement, or a source whose
/// SHA-256 is not the recipe's is an error with exit code 3, saying which,
/// and nothing is built; `cuno tree` needs no CMake
/// (`docs/en/specs/dependencies.md`, "The index and recipes").
///
/// Mutations:
/// - read the local index when none is set
/// - skip the name check
/// - take a version that does not meet the requirement
/// - skip the SHA-256 check
/// - fetch the tools to resolve
///
/// Each of these makes this test fail.
#[test]
fn a_recipe_that_cannot_be_used_is_an_error() {
    let wrong = "0".repeat(64);
    for (p, says) in [
        (
            project("1", None, false),
            // No `[index] path`: the bundled index, which has no `mini`.
            "error: the recipe index has no recipe for `mini`",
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
    let file = p.path().join("idx/mi/mini.toml");
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, text.replace("name = \"mini\"", "name = \"other\"")).unwrap();
    let run = cuno(&p, &["build"], None);
    assert_eq!(run.code, Some(3), "{}", run.stderr);
    assert!(
        run.stderr
            .contains("error: the recipe index's recipe for `mini` names `other`"),
        "{}",
        run.stderr
    );
    std::fs::remove_file(&file).unwrap();
    let run = cuno(&p, &["build"], None);
    assert_eq!(run.code, Some(3), "{}", run.stderr);
    assert!(
        run.stderr
            .contains("error: the recipe index has no recipe for `mini`"),
        "{}",
        run.stderr
    );
    // No tools in this home, and none needed to show the graph.
    let p = project("1", None, true);
    let tree = cuno(&p, &["tree"], None);
    assert_eq!(tree.code, Some(0), "{}", tree.stderr);
    assert!(
        tree.stdout.contains("mini v1.0.0 (index)"),
        "{}",
        tree.stdout
    );
    assert!(!p.home().join("tools").exists());
}

/// Whether `run`, a build with `-v`, ran CMake's configure.
fn configured(run: &Run) -> bool {
    run.stderr.contains("--fresh")
}

/// A recipe's build is kept in cuno home by everything handed to it: a
/// second project with the same settings and a build after `cuno clean`
/// run no CMake, while another runtime or another recipe option builds
/// anew in a directory of its own (macOS has one runtime, so there only
/// the option does); a directory whose `.id` names another
/// key is built again; and a build another cuno holds is waited for,
/// saying so (`docs/en/specs/dependencies.md`, "Building").
///
/// Mutations:
/// - build in the project
/// - leave the runtime (off macOS) or the options out of the key
/// - trust a directory by its name without its `.id`
/// - skip the lock
///
/// Each of these makes this test fail.
#[test]
fn a_recipe_build_is_shared_by_its_key() {
    let Some((name, _)) = COMPILERS
        .iter()
        .copied()
        .find(|&(_, c)| require(c, Language::C, "x.c", "x.exe").is_some())
    else {
        return;
    };
    let p = project("1", None, true);
    let Some(path) = tools(&p) else {
        return;
    };
    let toml = std::fs::read_to_string(p.path().join("app/Cuno.toml")).unwrap();
    let main = std::fs::read_to_string(p.path().join("app/src/main.c")).unwrap();
    let p = p
        .file("other/Cuno.toml", &toml.replace("\"app\"", "\"other\""))
        .file("other/src/main.c", &main);
    let in_dir = |dir: &str, args: &[&str]| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_cuno"));
        cmd.args(args).current_dir(p.path().join(dir));
        p.run_command_with(cmd, &[("PATH", path.as_str())])
    };
    let build = ["build", "-v", "--compiler", name];
    let first = in_dir("app", &build);
    assert_eq!(first.code, Some(0), "{}", first.stderr);
    assert!(configured(&first), "{}", first.stderr);
    // Another project, the same settings: nothing to build in cuno home.
    let other = in_dir("other", &build);
    assert_eq!(other.code, Some(0), "{}", other.stderr);
    assert!(!configured(&other), "{}", other.stderr);
    let run = in_dir("other", &["run", "--compiler", name]);
    assert_eq!(run.stdout.trim(), "42", "{}", run.stderr);
    // After cuno clean, a copy and no CMake.
    assert_eq!(in_dir("app", &["clean"]).code, Some(0));
    let cleaned = in_dir("app", &build);
    assert_eq!(cleaned.code, Some(0), "{}", cleaned.stderr);
    assert!(!configured(&cleaned), "{}", cleaned.stderr);
    assert_eq!(builds(&p, "mini").len(), 1);
    // Another runtime: a build of its own; macOS has only the one.
    let runtimes = if cfg!(target_os = "macos") { 1 } else { 2 };
    if runtimes > 1 {
        std::fs::write(
            p.path().join("other/Cuno.toml"),
            toml.replace("\"app\"", "\"other\"").replace(
                "[dependencies]",
                "[build]\nruntime = \"static\"\n\n[dependencies]",
            ),
        )
        .unwrap();
        let static_runtime = in_dir("other", &build);
        assert_eq!(static_runtime.code, Some(0), "{}", static_runtime.stderr);
        assert!(configured(&static_runtime), "{}", static_runtime.stderr);
        assert_eq!(builds(&p, "mini").len(), 2);
    }
    // Another option of the recipe: a build of its own.
    let file = p.path().join("idx/mi/mini.toml");
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(
        &file,
        text.replace("MINI_ANSWER = \"42\"", "MINI_ANSWER = \"43\""),
    )
    .unwrap();
    let option = in_dir("app", &build);
    assert_eq!(option.code, Some(0), "{}", option.stderr);
    assert!(configured(&option), "{}", option.stderr);
    assert_eq!(builds(&p, "mini").len(), runtimes + 1);
    let run = in_dir("app", &["run", "--compiler", name]);
    assert_eq!(run.stdout.trim(), "43", "{}", run.stderr);
    // An `.id` naming another key, while another cuno holds the directory:
    // none of it is touched until the other releases it; then it is emptied
    // and built again, and the wait is reported.
    let dir = latest_build(&p, "mini");
    let mut id = dir.as_os_str().to_owned();
    id.push(".id");
    std::fs::write(PathBuf::from(id), "another key\n").unwrap();
    let marker = dir.join("the-other-cuno-s-work");
    std::fs::write(&marker, "").unwrap();
    let waited = {
        let mut lock = dir.as_os_str().to_owned();
        lock.push(".lock");
        let held = cuno_core::held::open_exclusively(&PathBuf::from(lock)).unwrap();
        std::thread::scope(|scope| {
            let build = scope.spawn(|| in_dir("app", &build));
            std::thread::sleep(std::time::Duration::from_secs(3));
            assert!(marker.is_file(), "the held directory was emptied");
            drop(held);
            build.join().unwrap()
        })
    };
    assert_eq!(waited.code, Some(0), "{}", waited.stderr);
    assert!(configured(&waited), "{}", waited.stderr);
    assert!(!marker.exists());
    assert!(
        waited
            .stderr
            .contains("Waiting for mini v1.0.0, which another cuno is building"),
        "{}",
        waited.stderr
    );
}

/// Every cuno takes the directories of the recipes it builds in one order,
/// their names', whatever order the build reaches them in: here a path
/// dependency reaches `stat` before `mini`, yet a cuno waiting for `mini`
/// holds nothing else, so two cunos never wait for each other
/// (`docs/en/specs/dependencies.md`, "Building").
///
/// Mutation: take them in build order; this test fails.
#[test]
fn recipe_builds_are_held_in_one_order() {
    let Some((name, _)) = COMPILERS
        .iter()
        .copied()
        .find(|&(_, c)| require(c, Language::C, "x.c", "x.exe").is_some())
    else {
        return;
    };
    let p = Project::new()
        .file(
            "app/Cuno.toml",
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n\
             [dependencies]\naaa = { path = \"../aaa\" }\nmini = \"1\"\n",
        )
        .file(
            "app/src/main.c",
            "#include <stdio.h>\n#include <mini.h>\n#include <aaa/aaa.h>\n\n\
             int main(void) {\n    printf(\"%d %d\\n\", mini_answer(), aaa_value());\n    return 0;\n}\n",
        )
        .file(
            "aaa/Cuno.toml",
            "[package]\nname = \"aaa\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n[lib]\n\n\
             [dependencies]\nstat = \"1\"\n",
        )
        .file("aaa/include/aaa/aaa.h", "#pragma once\nint aaa_value(void);\n")
        .file(
            "aaa/src/aaa.c",
            "#include <stat.h>\n#include <aaa/aaa.h>\nint aaa_value(void) { return stat_value(); }\n",
        );
    let version = pack(&p, &mini("1.0.0", false), None);
    recipe(&p, "mini", "shared", "MINI_ANSWER = \"42\"\n", &version);
    let version = pack(&p, &stat(), None);
    recipe(&p, "stat", "static", "", &version);
    set_index(&p);
    let Some(path) = tools(&p) else {
        return;
    };
    let cuno_here = |args: &[&str]| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_cuno"));
        cmd.args(args).current_dir(p.path().join("app"));
        p.run_command_with(cmd, &[("PATH", path.as_str())])
    };
    let first = cuno_here(&["run", "--compiler", name]);
    assert_eq!(first.code, Some(0), "{}", first.stderr);
    assert_eq!(first.stdout.trim(), "42 7");
    let lock_of = |dir: PathBuf| {
        let mut lock = dir.into_os_string();
        lock.push(".lock");
        PathBuf::from(lock)
    };
    let mini_lock = lock_of(latest_build(&p, "mini"));
    let stat_lock = lock_of(latest_build(&p, "stat"));
    // Another cuno holds `mini`; this one, waiting for it, holds nothing.
    let held = cuno_core::held::open_exclusively(&mini_lock).unwrap();
    std::thread::scope(|scope| {
        let build = scope.spawn(|| cuno_here(&["build", "--compiler", name]));
        std::thread::sleep(std::time::Duration::from_secs(3));
        let stat = cuno_core::held::hold(
            &stat_lock,
            Some(std::time::Duration::from_secs(2)),
            &mut || {},
        );
        assert!(stat.is_ok(), "the waiting cuno holds `stat`");
        drop(stat);
        drop(held);
        let build = build.join().unwrap();
        assert_eq!(build.code, Some(0), "{}", build.stderr);
    });
}

/// SDL3's recipe is bundled, and a `Cuno.lock` recording its checked
/// release is used as it is, offline, its archive already in the cache:
/// upstream is not asked while the lock meets `Cuno.toml`.
///
/// Mutation: read nothing bundled, or list upstream's tags though the lock
/// meets the requirement; this test fails.
#[test]
fn the_bundled_index_has_sdl3() {
    let sha = "60311d7eb782ba4db8dcf29c01c25e04071973a464a31dd96016dcdbe3ec9427";
    let p = Project::new()
        .file(
            "app/Cuno.toml",
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n\
             [dependencies]\nsdl3 = \"3\"\n",
        )
        .file(
            "app/Cuno.lock",
            &format!(
                "version = 2\n\n[[package]]\nname = \"app\"\nversion = \"0.1.0\"\n\
                 dependencies = [\"sdl3\"]\n\n[[package]]\nname = \"sdl3\"\n\
                 version = \"3.4.22\"\nindex = \"cuno\"\nsha256 = \"{sha}\"\n"
            ),
        )
        .file("app/src/main.c", "int main(void) { return 0; }\n");
    let cached = p.home().join("sources/url").join(&sha[..16]);
    std::fs::create_dir_all(cached.join("SDL3-3.4.22")).unwrap();
    std::fs::write(p.home().join(format!("sources/url/{}.id", &sha[..16])), sha).unwrap();
    let tree = cuno(&p, &["tree", "--offline"], None);
    assert_eq!(tree.code, Some(0), "{}", tree.stderr);
    assert!(
        tree.stdout.contains("sdl3 v3.4.22 (index)"),
        "{}",
        tree.stdout
    );
}

/// On Linux, `cuno add sdl3@=3.4.22` (the recipe's verified release) and
/// `cuno run` give a program that runs with SDL3, built from its recipe
/// with the first compiler here by the CMake and Ninja in cuno's home,
/// none of the user's flags reaching it, and found beside the program. The
/// recipe is the bundled one, read from a local index; its tags and source
/// are SDL's own, the one repository and archive these tests reach over
/// the network. SDL3's configure needs the X11 and
/// Wayland development headers. On Windows the SDL3 examples
/// (`tests/examples.rs`) do this, by hand.
///
/// Mutation: hand CMake Windows' target, or leave the library where CMake
/// installed it; this test fails.
#[cfg(target_os = "linux")]
#[test]
fn sdl3_is_added_and_runs() {
    let Some((name, _)) = COMPILERS
        .iter()
        .copied()
        .find(|&(_, c)| require(c, Language::C, "x.c", "x").is_some())
    else {
        return;
    };
    let p = Project::new()
        .file(
            "app/Cuno.toml",
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n",
        )
        .file(
            "app/src/main.c",
            "#include <stdio.h>\n#include <SDL3/SDL.h>\n\n\
             int main(void) {\n    printf(\"%d\\n\", SDL_GetVersion());\n    return 0;\n}\n",
        );
    let idx = p.path().join("idx/sd");
    std::fs::create_dir_all(&idx).unwrap();
    std::fs::write(
        idx.join("sdl3.toml"),
        include_str!("../crates/cuno-deps/index/sd/sdl3.toml"),
    )
    .unwrap();
    set_index(&p);
    let Some(path) = tools(&p) else {
        return;
    };
    let add = cuno(&p, &["add", "sdl3@=3.4.22"], Some(&path));
    assert_eq!(add.code, Some(0), "{}", add.stderr);
    assert!(
        add.stderr.contains("Adding sdl3 v3.4.22 (index)"),
        "{}",
        add.stderr
    );
    let run = cuno(&p, &["run", "--compiler", name], Some(&path));
    assert_eq!(run.code, Some(0), "{name}: {}", run.stderr);
    // SDL_VERSIONNUM(3, 4, 22).
    assert_eq!(run.stdout.trim(), "3004022", "{name}");
    let alone = run_alone(&p);
    assert!(
        alone.status.success(),
        "{name}: {:?} {}",
        alone.status,
        String::from_utf8_lossy(&alone.stderr)
    );
}

/// `cuno add <name>` adds the newest version the index has, written as the
/// string it is, and locks it; `<name>@<condition>` writes the condition;
/// an entry already there keeps its form with its source replaced; an
/// unknown name, a condition no version meets, and a name with `--version`
/// are errors that write nothing (`docs/en/specs/commands.md`, "`cuno
/// add`").
///
/// Mutations:
/// - take the oldest version
/// - write the condition when none was given
/// - write `Cuno.toml` before resolving
/// - keep an entry's `path`
/// - accept `--version` with a name
///
/// Each of these makes this test fail.
#[test]
fn a_library_is_added_from_the_index_by_name() {
    const APP: &str = "[package]\nname = \"app\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n";
    let p = Project::new()
        .file("app/Cuno.toml", APP)
        .file("app/src/main.c", "int main(void) { return 0; }\n");
    let versions = format!(
        "{}{}",
        pack(&p, &mini("1.0.0", false), None),
        pack(&p, &mini("1.1.0", false), None)
    );
    recipe(&p, "mini", "shared", "MINI_ANSWER = \"42\"\n", &versions);
    set_index(&p);
    let manifest = |p: &Project| std::fs::read_to_string(p.path().join("app/Cuno.toml")).unwrap();
    let locked =
        |p: &Project| std::fs::read_to_string(p.path().join("app/Cuno.lock")).unwrap_or_default();
    // The newest, as the string it is.
    let add = cuno(&p, &["add", "mini"], None);
    assert_eq!(add.code, Some(0), "{}", add.stderr);
    assert!(
        add.stderr.contains("Adding mini v1.1.0 (index)"),
        "{}",
        add.stderr
    );
    assert_eq!(
        manifest(&p),
        format!("{APP}\n[dependencies]\nmini = \"1.1.0\"\n")
    );
    assert!(
        locked(&p).contains("name = \"mini\"\nversion = \"1.1.0\""),
        "{}",
        locked(&p)
    );
    // A condition, written as given.
    let add = cuno(&p, &["add", "mini@=1.0.0"], None);
    assert_eq!(add.code, Some(0), "{}", add.stderr);
    assert!(
        add.stderr.contains("Replacing mini in Cuno.toml"),
        "{}",
        add.stderr
    );
    assert!(
        manifest(&p).ends_with("mini = \"=1.0.0\"\n"),
        "{}",
        manifest(&p)
    );
    assert!(
        locked(&p).contains("name = \"mini\"\nversion = \"1.0.0\""),
        "{}",
        locked(&p)
    );
    // Nothing written for what cannot be added: `bad` is in the index, but
    // its source fails when resolving, after the entry is made.
    let wrong = format!(
        "\n[[version]]\nversion = \"1.0.0\"\nurl = \"{}\"\nsha256 = \"{}\"\n",
        support::file_url(&p.path().join("mini-1.0.0.tar.gz")),
        "0".repeat(64)
    );
    recipe(&p, "bad", "shared", "", &wrong);
    // Only a pre-release.
    recipe(
        &p,
        "pre",
        "shared",
        "",
        &format!(
            "\n[[version]]\nversion = \"1.0.0-rc.1\"\nurl = \"file:///x.tar.gz\"\nsha256 = \"{}\"\n",
            "0".repeat(64)
        ),
    );
    let (before, lock_before) = (manifest(&p), locked(&p));
    for (args, code, says) in [
        // What follows `@` may be a URL with credentials: never shown.
        (
            &["add", "mini@https://u:secret@h/x"][..],
            3,
            "error: the condition after `mini@` is not a version requirement",
        ),
        // `@` is a condition's mark, not a user.
        (&["add", "@1"][..], 3, "error: `` is not a package name"),
        (
            &["add", "../x"][..],
            3,
            "error: `../x` is not a package name",
        ),
        (
            &["add", "pre"][..],
            3,
            "error: the recipe index has only pre-releases of `pre`",
        ),
        (
            &["add", "bad"][..],
            3,
            "error: the source of `bad` v1.0.0 from file:///",
        ),
        (
            &["add", "nosuch"][..],
            3,
            "error: the recipe index has no recipe for `nosuch`",
        ),
        (
            &["add", "mini@2"][..],
            3,
            "error: the recipe index has no version of `mini` matching ^2",
        ),
        (
            &["add", "mini", "--version", "1"][..],
            2,
            "--version cannot be given with a name",
        ),
    ] {
        let run = cuno(&p, args, None);
        assert_eq!(run.code, Some(code), "{args:?}: {}", run.stderr);
        assert!(run.stderr.contains(says), "{args:?}: {}", run.stderr);
        assert!(!run.stderr.contains("secret"), "{args:?}: {}", run.stderr);
        assert!(
            !run.stderr.contains("credentials"),
            "{args:?}: {}",
            run.stderr
        );
        assert_eq!(manifest(&p), before, "{args:?}");
        assert_eq!(locked(&p), lock_before, "{args:?}");
    }
    // An entry written as a table keeps its form, its source replaced.
    let p = p
        .file(
            "app/Cuno.toml",
            &format!("{APP}\n[dependencies]\nmini = {{ path = \"../m\" }} # mine\n"),
        )
        .file(
            "m/Cuno.toml",
            "[package]\nname = \"mini\"\nversion = \"0.1.0\"\n\n[lib]\nkind = \"header-only\"\n",
        );
    let add = cuno(&p, &["add", "mini"], None);
    assert_eq!(add.code, Some(0), "{}", add.stderr);
    assert_eq!(
        manifest(&p),
        format!("{APP}\n[dependencies]\nmini = {{ version = \"1.1.0\" }} # mine\n")
    );
    // One written as a string keeps its comments and spacing; only the
    // value changes.
    let p = p.file(
        "app/Cuno.toml",
        &format!("{APP}\n[dependencies]\n# lead\nmini   =   \"=1.0.0\"   # trailing\n"),
    );
    let add = cuno(&p, &["add", "mini@1"], None);
    assert_eq!(add.code, Some(0), "{}", add.stderr);
    assert_eq!(
        manifest(&p),
        format!("{APP}\n[dependencies]\n# lead\nmini   =   \"1\"   # trailing\n")
    );
}

/// A library from the index takes a version meeting every requirement on
/// it, wherever in the graph they are (`docs/en/specs/dependencies.md`,
/// "The index and recipes"). `app` reaches `mini` first, as `1`, which
/// alone would take 1.1.0; `zzz`, reached after, needs `=1.0.0`.
///
/// Mutations: keeping the version chosen first (`meet_all` returning the
/// error without setting `restart`) fails the first half; restarting
/// without `zzz`'s requirement (`all` left as `known.requirements`) loops
/// to the cap and fails it too; dropping a dependent from the message
/// fails the second half.
#[test]
fn a_library_takes_one_version_meeting_every_requirement() {
    let p = Project::new()
        .file(
            "app/Cuno.toml",
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\nmini = \"1\"\nzzz = { path = \"../zzz\" }\n",
        )
        .file("app/src/main.c", "int main(void) { return 0; }\n")
        .file(
            "zzz/Cuno.toml",
            "[package]\nname = \"zzz\"\nversion = \"0.1.0\"\n\n[lib]\nkind = \"header-only\"\n\n[dependencies]\nmini = \"=1.0.0\"\n",
        );
    let versions = format!(
        "{}{}",
        pack(&p, &mini("1.0.0", false), None),
        pack(&p, &mini("1.1.0", false), None)
    );
    recipe(&p, "mini", "shared", "", &versions);
    set_index(&p);
    let tree = cuno(&p, &["tree"], None);
    assert_eq!(tree.code, Some(0), "{}", tree.stderr);
    assert!(tree.stdout.contains("mini v1.0.0"), "{}", tree.stdout);
    assert!(!tree.stdout.contains("mini v1.1.0"), "{}", tree.stdout);
    let lock = std::fs::read_to_string(p.path().join("app/Cuno.lock")).unwrap();
    assert!(
        lock.contains("name = \"mini\"\nversion = \"1.0.0\""),
        "{lock}"
    );

    // No version meets both: every requirement and who wrote it.
    let p = p.file(
        "zzz/Cuno.toml",
        "[package]\nname = \"zzz\"\nversion = \"0.1.0\"\n\n[lib]\nkind = \"header-only\"\n\n[dependencies]\nmini = \"=1.2.0\"\n",
    );
    std::fs::remove_file(p.path().join("app/Cuno.lock")).unwrap();
    let tree = cuno(&p, &["tree"], None);
    assert_eq!(tree.code, Some(3), "{}", tree.stderr);
    assert!(
        tree.stderr.contains(
            "error: `mini` is needed as ^1 by app, as =1.2.0 by zzz, and no version in the recipe index meets them all"
        ),
        "{}",
        tree.stderr
    );
    assert!(
        tree.stderr
            .contains("help: change one of these requirements"),
        "{}",
        tree.stderr
    );
}

/// A version chosen for the first requirement and dropped for a later one
/// is never fetched: its archive failing does not fail the run, and
/// `--offline` needs only the version used. `cuno update` chooses anew
/// for every requirement rather than keeping the locked version.
///
/// Mutations: fetching while deciding (`self.deciding` read as false)
/// fails on 1.1.0's digest; `meet_all` reading the old lock without
/// `forgotten` keeps 1.0.0 on `cuno update`; a pass not handed the
/// last one's `seen` downloads `zzz` twice.
#[test]
fn a_version_left_for_another_requirement_is_not_fetched() {
    let zzz = |requirement: &str| {
        format!(
            "[package]\nname = \"zzz\"\nversion = \"0.1.0\"\n\n[lib]\nkind = \"header-only\"\n\n[dependencies]\nmini = \"{requirement}\"\n"
        )
    };
    let p = Project::new()
        .file(
            "app/Cuno.toml",
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\nmini = \"1\"\nzzz = { path = \"../zzz\" }\n",
        )
        .file("app/src/main.c", "int main(void) { return 0; }\n")
        .file("zzz/Cuno.toml", &zzz("=1.0.0"));
    let good = pack(&p, &mini("1.0.0", false), None);
    let wrong = pack(&p, &mini("1.1.0", false), Some(&"0".repeat(64)));
    recipe(&p, "mini", "shared", "", &format!("{good}{wrong}"));
    set_index(&p);
    let tree = cuno(&p, &["tree"], None);
    assert_eq!(tree.code, Some(0), "{}", tree.stderr);
    assert!(!tree.stderr.contains("mini-1.1.0"), "{}", tree.stderr);
    assert!(tree.stdout.contains("mini v1.0.0"), "{}", tree.stdout);
    std::fs::remove_file(p.path().join("app/Cuno.lock")).unwrap();
    let offline = cuno(&p, &["tree", "--offline"], None);
    assert_eq!(offline.code, Some(0), "{}", offline.stderr);

    // Locked at 1.0.0; the newest meeting `1` and `<1.2` is 1.1.0.
    let right = pack(&p, &mini("1.1.0", false), None);
    let newest = pack(&p, &mini("1.2.0", false), None);
    recipe(&p, "mini", "shared", "", &format!("{good}{right}{newest}"));
    let p = p.file("zzz/Cuno.toml", &zzz("<1.2"));
    let update = cuno(&p, &["update"], None);
    assert_eq!(update.code, Some(0), "{}", update.stderr);
    let lock = std::fs::read_to_string(p.path().join("app/Cuno.lock")).unwrap();
    assert!(
        lock.contains("name = \"mini\"\nversion = \"1.1.0\""),
        "{lock}"
    );

    // `zzz` from a URL, read by every pass, is downloaded once.
    let dir = p.path().join("zpack/zzz-0.1.0");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("Cuno.toml"), zzz("=1.0.0")).unwrap();
    tar(
        &p.path().join("zpack"),
        &["-czf", "../zzz.tar.gz", "zzz-0.1.0"],
    );
    let url = support::file_url(&p.path().join("zzz.tar.gz"));
    let p = p.file(
        "app/Cuno.toml",
        &format!(
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\nmini = \"1\"\nzzz = {{ url = \"{url}\" }}\n"
        ),
    );
    std::fs::remove_file(p.path().join("app/Cuno.lock")).unwrap();
    let tree = cuno(&p, &["tree"], None);
    assert_eq!(tree.code, Some(0), "{}", tree.stderr);
    assert!(tree.stdout.contains("mini v1.0.0"), "{}", tree.stdout);
    assert_eq!(
        tree.stderr.matches("zzz.tar.gz").count(),
        1,
        "{}",
        tree.stderr
    );
}

/// A recipe's build directory longer than CMake's builds can use stops the
/// build before anything is compiled, naming the directory and what to do
/// (`docs/en/specs/dependencies.md`, "Building"); one character shorter
/// builds. The directory is `<home>/builds/mini-1.0.0-<16 digits>/build`,
/// 41 characters past the home. The limit is Windows' (its paths'): on
/// Linux both build.
///
/// Mutation: skip the check, allow one character more or less, or check
/// on Linux too; this test fails.
#[test]
fn a_recipe_build_too_deep_for_cmake_stops_first() {
    let Some((name, _)) = COMPILERS
        .iter()
        .copied()
        .find(|&(_, c)| require(c, Language::C, "x.c", "x.exe").is_some())
    else {
        return;
    };
    let p = project("1", None, false);
    // Counted as cuno counts, in UTF-16 units: the temporary directory may
    // hold a user name that is not ASCII.
    let base = p.path().join("h");
    let Some(room) = 109_usize.checked_sub(base.to_string_lossy().encode_utf16().count() + 1)
    else {
        // The temporary directory alone is too deep to test this.
        return;
    };
    let home_of = |pad: usize| base.join("x".repeat(pad));
    for (home, deep) in [(home_of(room + 1), true), (home_of(room), false)] {
        std::fs::create_dir_all(&home).unwrap();
        let Some(path) = tools_in(&home) else {
            return;
        };
        set_index_in(&p, &home);
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_cuno"));
        cmd.args(["build", "--compiler", name])
            .current_dir(p.path().join("app"));
        let home_text = home.display().to_string();
        let run = p.run_command_with(cmd, &[("PATH", &path), ("CUNO_HOME", &home_text)]);
        if deep && cfg!(windows) {
            assert_eq!(run.code, Some(3), "{}", run.stderr);
            assert!(
                run.stderr
                    .contains("error: the build of `mini` would be in ")
                    && run
                        .stderr
                        .contains("which is 151 characters, longer than a CMake build can use"),
                "{}",
                run.stderr
            );
            assert!(
                run.stderr
                    .contains("help: set CUNO_HOME to a shorter directory"),
                "{}",
                run.stderr
            );
            assert!(!run.stderr.contains("Compiling"), "{}", run.stderr);
        } else {
            assert_eq!(run.code, Some(0), "{}", run.stderr);
        }
    }
}

/// A dependency's features turn on the recipe's settings for them, and
/// turning one on builds the library again; features several packages ask
/// of one library are united, whichever reaches it first; `cuno tree`
/// shows them; one the recipe lacks is refused, naming those it has
/// (`docs/en/specs/dependencies.md`, "features (conditional features)").
///
/// Mutations:
/// - ignore the features
/// - keep only those of the package that reaches the library first
/// - leave them out of the build's key
/// - accept one the recipe lacks
///
/// Each of these makes this test fail.
#[test]
fn a_feature_turns_on_the_recipe_s_settings_for_it() {
    let Some((name, _)) = COMPILERS
        .iter()
        .copied()
        .find(|&(_, c)| require(c, Language::C, "x.c", "x.exe").is_some())
    else {
        return;
    };
    let p = project("1", None, true);
    let Some(path) = tools(&p) else {
        return;
    };
    let version = pack(&p, &mini("1.0.0", false), None);
    let features = "\n[features.big]\nMINI_ANSWER = \"7\"\n";
    recipe(
        &p,
        "mini",
        "shared",
        "MINI_ANSWER = \"42\"\n",
        &format!("{features}{version}"),
    );
    let app = |dependencies: &str| {
        format!(
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n[dependencies]\n{dependencies}"
        )
    };
    let run = |p: &Project| cuno(p, &["run", "--compiler", name], Some(&path));
    let tree = |p: &Project| cuno(p, &["tree"], Some(&path)).stdout;

    let off = run(&p);
    assert_eq!(off.code, Some(0), "{}", off.stderr);
    assert_eq!(off.stdout.trim(), "42");
    assert!(tree(&p).contains("mini v1.0.0 (index)\n"), "{}", tree(&p));

    let p = p.file(
        "app/Cuno.toml",
        &app("mini = { version = \"1\", features = [\"big\"] }\n"),
    );
    let on = run(&p);
    assert_eq!(on.code, Some(0), "{}", on.stderr);
    assert_eq!(on.stdout.trim(), "7");
    assert!(
        tree(&p).contains("mini v1.0.0 (index) [big]\n"),
        "{}",
        tree(&p)
    );
    // The recipe's license follows its features (`dependencies.md`,
    // "Linking").
    let file = p.path().join("idx/mi/mini.toml");
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(
        &file,
        text.replace(
            "build-system = \"cmake\"\n",
            "build-system = \"cmake\"\nlicense = \"Zlib\"\n",
        ),
    )
    .unwrap();
    assert!(
        tree(&p).contains("mini v1.0.0 (index) [big] Zlib\n"),
        "{}",
        tree(&p)
    );

    // `app` reaches `mini` first, without features; `zzz` asks for one.
    let p = p
        .file(
            "app/Cuno.toml",
            &app("mini = \"1\"\nzzz = { path = \"../zzz\" }\n"),
        )
        .file(
            "zzz/Cuno.toml",
            "[package]\nname = \"zzz\"\nversion = \"0.1.0\"\n\n[lib]\nkind = \"header-only\"\n\n\
             [dependencies]\nmini = { version = \"1\", features = [\"big\"] }\n",
        );
    let united = run(&p);
    assert_eq!(united.code, Some(0), "{}", united.stderr);
    assert_eq!(united.stdout.trim(), "7");

    let p = p.file(
        "app/Cuno.toml",
        &app("mini = { version = \"1\", features = [\"nope\"] }\n"),
    );
    let unknown = run(&p);
    assert_eq!(unknown.code, Some(3), "{}", unknown.stderr);
    assert!(
        unknown
            .stderr
            .contains("error: the recipe of `mini` has no feature `nope`")
            && unknown.stderr.contains("help: its features: big"),
        "{}",
        unknown.stderr
    );
    // Asked by `zzz`, reached after `app`: shown where `zzz` writes it.
    let p = p
        .file(
            "app/Cuno.toml",
            &app("mini = \"1\"\nzzz = { path = \"../zzz\" }\n"),
        )
        .file(
            "zzz/Cuno.toml",
            "[package]\nname = \"zzz\"\nversion = \"0.1.0\"\n\n[lib]\nkind = \"header-only\"\n\n\
             [dependencies]\nmini = { version = \"1\", features = [\"nope\"] }\n",
        );
    let later = run(&p);
    assert_eq!(later.code, Some(3), "{}", later.stderr);
    assert!(
        later.stderr.contains("has no feature `nope`")
            && later
                .stderr
                .contains(&format!("zzz{}Cuno.toml:9", std::path::MAIN_SEPARATOR)),
        "{}",
        later.stderr
    );
    // A recipe with no features says so.
    recipe(&p, "bare", "shared", "", &version);
    let p = p.file(
        "app/Cuno.toml",
        &app("bare = { version = \"1\", features = [\"x\"] }\n"),
    );
    let none = run(&p);
    assert_eq!(none.code, Some(3), "{}", none.stderr);
    assert!(none.stderr.contains("help: it has none"), "{}", none.stderr);
}

/// Every feature a pass finds asked of a library is gathered before the
/// next, so forty packages each asking a feature of their own resolve in a
/// pass or two rather than one per package
/// (`docs/en/specs/dependencies.md`, "features (conditional features)").
///
/// Mutation: run the resolution again for each package's features as it
/// is met; this test fails on the passes running out.
#[test]
fn features_asked_by_many_packages_are_gathered_in_one_pass() {
    let p = project("1", None, true);
    let version = pack(&p, &mini("1.0.0", false), None);
    let features: String = (0..40)
        .map(|i| format!("\n[features.f{i:02}]\nF{i:02} = \"ON\"\n"))
        .collect();
    recipe(
        &p,
        "mini",
        "shared",
        "MINI_ANSWER = \"42\"\n",
        &format!("{features}{version}"),
    );
    let mut manifest = String::from(
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n[dependencies]\nmini = \"1\"\n",
    );
    let mut p = p;
    for i in 0..40 {
        manifest.push_str(&format!("p{i:02} = {{ path = \"../p{i:02}\" }}\n"));
        p = p.file(
            &format!("p{i:02}/Cuno.toml"),
            &format!(
                "[package]\nname = \"p{i:02}\"\nversion = \"0.1.0\"\n\n[lib]\nkind = \"header-only\"\n\n\
                 [dependencies]\nmini = {{ version = \"1\", features = [\"f{i:02}\"] }}\n"
            ),
        );
    }
    let p = p.file("app/Cuno.toml", &manifest);
    let tree = cuno(&p, &["tree"], None);
    assert_eq!(tree.code, Some(0), "{}", tree.stderr);
    let all: Vec<String> = (0..40).map(|i| format!("f{i:02}")).collect();
    assert!(
        tree.stdout
            .contains(&format!("mini v1.0.0 (index) [{}]", all.join(", "))),
        "{}",
        tree.stdout
    );
}

/// A library used as installed: found by the variable its recipe names,
/// its version read from the installation's directory and checked, its
/// headers and libraries used from there, recorded in `Cuno.lock` as
/// `system = true`, and built again against another installation; each
/// way it cannot be used is its own error (`docs/en/specs/dependencies.md`,
/// "System libraries (Vulkan SDK, etc.)"). The fake installation links
/// [`SYSTEM_LINK`], which the linker finds anyway; the Vulkan SDK test
/// below links from the installation.
///
/// Mutations:
/// - imply `system` for a recipe without versions
/// - skip the version check
/// - read the version from somewhere else
/// - record it as a recipe's
/// - leave the installation's headers out of the build
/// - collect the installation's `src/` as the package's body
///
/// Each of these makes this test fail.
#[test]
fn an_installed_library_is_used_where_its_recipe_says() {
    let Some((compiler, _)) = COMPILERS
        .iter()
        .copied()
        .find(|&(_, c)| require(c, Language::C, "x.c", "x.exe").is_some())
    else {
        return;
    };
    let p = Project::new().file(
        "app/src/main.c",
        "#include <stdio.h>\n#include <fake.h>\n\nint main(void) {\n    printf(\"%d\\n\", FAKE_VALUE);\n    return 0;\n}\n",
    );
    set_index(&p);
    let idx = p.path().join("idx/fa");
    std::fs::create_dir_all(&idx).unwrap();
    std::fs::write(
        idx.join("fake.toml"),
        format!(
            "name = \"fake\"\nkind = \"shared\"\nbuild-system = \"cmake\"\nlicense = \"MIT\"\nlinks = [\"{SYSTEM_LINK}\"]\n\n\
             [system]\nenv = \"FAKE_SDK\"\ninclude = \"Include\"\nlib = \"Lib\"\nversion = \"directory\"\n"
        ),
    )
    .unwrap();
    let install = |version: &str, value: u32| {
        let root = p.path().join("sdk").join(version);
        std::fs::create_dir_all(root.join("Include")).unwrap();
        std::fs::create_dir_all(root.join("Lib")).unwrap();
        std::fs::write(
            root.join("Include/fake.h"),
            format!("#define FAKE_VALUE {value}\n"),
        )
        .unwrap();
        // A `src/` beside them, as `/usr/src` holds kernel sources on a
        // Linux system: an installation is not a cuno package.
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src/stray.c"), "int stray;\n").unwrap();
        root.display().to_string()
    };
    let first = install("1.2.3", 1);
    let second = install("1.3.0.7", 2);
    let too_new = install("2.0.0", 3);
    let unreadable = install("latest", 4);
    let app = |dependency: &str| {
        format!(
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n[dependencies]\n{dependency}\n"
        )
    };
    let run = |p: &Project, args: &[&str], sdk: Option<&str>| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_cuno"));
        cmd.args(args).current_dir(p.path().join("app"));
        let vars: Vec<(&str, &str)> = sdk.map(|s| ("FAKE_SDK", s)).into_iter().collect();
        p.run_command_with(cmd, &vars)
    };
    let build = ["run", "--compiler", compiler];
    let fails = |p: &Project, sdk: Option<&str>, says: &str| {
        let run = run(p, &build, sdk);
        assert_eq!(run.code, Some(3), "{says}: {}", run.stderr);
        assert!(run.stderr.contains(says), "{says}: {}", run.stderr);
    };

    let p = p.file("app/Cuno.toml", &app("fake = \"1.2\""));
    fails(
        &p,
        Some(&first),
        "error: `fake` cannot be built from source",
    );
    fails(
        &p,
        Some(&first),
        "help: write fake = { version = \"^1.2\", system = true }",
    );

    let p = p.file(
        "app/Cuno.toml",
        &app("fake = { version = \"1.2\", system = true }"),
    );
    // Unset, Windows and macOS have nowhere to look; Linux looks under
    // `/usr`, which has no `Include`.
    let unset: [&str; 2] = if !cfg!(target_os = "linux") {
        [
            "error: `fake` is to be the installed one, but FAKE_SDK is not set",
            "help: install fake, or set FAKE_SDK to where it is",
        ]
    } else {
        [
            "error: the installed `fake` at /usr has no Include",
            "help: set FAKE_SDK to where fake is installed",
        ]
    };
    for says in unset {
        fails(&p, None, says);
    }
    let missing = p.path().join("sdk").join("nowhere").display().to_string();
    fails(
        &p,
        Some(&missing),
        &format!("but FAKE_SDK names {missing}, which does not exist"),
    );
    fails(
        &p,
        Some(&too_new),
        &format!("error: the installed `fake` at {too_new} is 2.0.0, which does not meet ^1.2"),
    );
    fails(
        &p,
        Some(&unreadable),
        &format!("error: cannot read the version of the installed `fake` from {unreadable}"),
    );

    let ran = run(&p, &build, Some(&first));
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    assert_eq!(ran.stdout.trim(), "1");
    let lock = std::fs::read_to_string(p.path().join("app/Cuno.lock")).unwrap();
    assert!(
        lock.starts_with(
            "# This file is generated by cuno. Do not edit it by hand.\nversion = 3\n"
        ),
        "{lock}"
    );
    assert!(
        lock.contains("name = \"fake\"\nversion = \"1.2.3\"\nsystem = true\n"),
        "{lock}"
    );
    let tree = run(&p, &["tree"], Some(&first));
    assert!(
        tree.stdout.contains("fake v1.2.3 (system) MIT"),
        "{}",
        tree.stdout
    );

    // Another installation: the lock no longer holds, and the build uses
    // its headers.
    let locked = run(
        &p,
        &["build", "--locked", "--compiler", compiler],
        Some(&second),
    );
    assert_eq!(locked.code, Some(3), "{}", locked.stderr);
    let ran = run(&p, &build, Some(&second));
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    assert_eq!(ran.stdout.trim(), "2");

    // A recipe that does not mention an installation.
    let version = pack(&p, &mini("1.0.0", false), None);
    recipe(&p, "mini", "shared", "", &version);
    let p = p.file(
        "app/Cuno.toml",
        &app("mini = { version = \"1\", system = true }"),
    );
    fails(
        &p,
        Some(&first),
        "error: the recipe of `mini` does not say how to find an installed one",
    );

    // cuno add writes it as installed, with the installed version.
    let p = p.file("app/Cuno.toml", &app(""));
    let add = run(&p, &["add", "fake"], Some(&first));
    assert_eq!(add.code, Some(0), "{}", add.stderr);
    let manifest = std::fs::read_to_string(p.path().join("app/Cuno.toml")).unwrap();
    assert!(
        manifest.contains("fake = { version = \"1.2.3\", system = true }"),
        "{manifest}"
    );
}

/// The Vulkan SDK from the bundled index, as installed, on every compiler
/// here: the program calls the loader the driver installed, and no DLL is
/// copied beside it. Skipped where `VULKAN_SDK` is not set; on Linux, where
/// it is not set, the distribution's under `/usr` is used, and skipped
/// where there is none.
///
/// Mutation: copy the loader beside the program, or leave the SDK's
/// library directory off the link; this test fails.
#[test]
fn the_vulkan_sdk_is_used_as_installed() {
    let sdk = std::env::var_os("VULKAN_SDK").map(|s| s.to_string_lossy().into_owned());
    let in_usr =
        cfg!(target_os = "linux") && Path::new("/usr/include/vulkan/vulkan_core.h").is_file();
    if sdk.is_none() && !in_usr {
        return;
    }
    let vars: Vec<(&str, &str)> = sdk.iter().map(|s| ("VULKAN_SDK", s.as_str())).collect();
    for &(name, compiler) in COMPILERS {
        if require(compiler, Language::C, "x.c", "x.exe").is_none() {
            continue;
        }
        let p = Project::new()
            .file(
                "app/Cuno.toml",
                "[package]\nname = \"app\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n\
                 [dependencies]\nvulkan = { version = \"1\", system = true }\n",
            )
            .file(
                "app/src/main.c",
                "#include <stdio.h>\n#include <vulkan/vulkan.h>\n\nint main(void) {\n    uint32_t version = 0;\n    \
                 if (vkEnumerateInstanceVersion(&version) != VK_SUCCESS) {\n        return 1;\n    }\n    \
                 printf(\"%u\\n\", VK_API_VERSION_MAJOR(version));\n    return 0;\n}\n",
            );
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_cuno"));
        cmd.args(["run", "--compiler", name])
            .current_dir(p.path().join("app"));
        let run = p.run_command_with(cmd, &vars);
        assert_eq!(run.code, Some(0), "{name}: {}", run.stderr);
        assert_eq!(run.stdout.trim(), "1", "{name}");
        let copied: Vec<String> = std::fs::read_dir(p.path().join("app/target/debug"))
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|f| f == "vulkan-1.dll" || f.starts_with("libvulkan"))
            .collect();
        assert!(
            copied.is_empty(),
            "{name}: the loader was copied: {copied:?}"
        );
    }
}

/// An installed library is one library for the whole graph: linked from
/// its installation (a static library built here, which no other directory
/// holds), found by a relative variable from wherever cuno runs, used
/// installed or built but never both, and meeting every package's
/// requirement, each failure reported at the place it is written
/// (`docs/en/specs/dependencies.md`, "System libraries (Vulkan SDK,
/// etc.)").
///
/// Mutations:
/// - leave the installation's library directory off the link
/// - read a relative variable from the project
/// - let a later package's `system` differ from the first's
/// - check only the first package's requirement
/// - give an error an empty help
///
/// Each of these makes this test fail.
#[test]
fn an_installed_library_is_one_library_for_the_graph() {
    let Some((compiler, _)) = COMPILERS
        .iter()
        .copied()
        .find(|&(_, c)| require(c, Language::C, "x.c", "x.exe").is_some())
    else {
        return;
    };
    // The library to install, built with cuno.
    let lib = Project::new()
        .file(
            "Cuno.toml",
            "[package]\nname = \"fakelib\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n[lib]\nkind = \"static\"\n",
        )
        .file("src/fakelib.c", "int fake_lib(void) { return 5; }\n");
    let built = lib.cuno(&["build", "--compiler", compiler]);
    assert_eq!(built.code, Some(0), "{}", built.stderr);
    let archive = std::fs::read_dir(lib.path().join("target/debug/lib"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|f| {
            let name = f.file_name().unwrap().to_string_lossy().into_owned();
            name.contains("fakelib") && (name.ends_with(".lib") || name.ends_with(".a"))
        })
        .expect("the static library");

    let p = Project::new().file(
        "app/src/main.c",
        "#include <stdio.h>\n#include <fake.h>\n\nint main(void) {\n    printf(\"%d\\n\", FAKE_VALUE + fake_lib());\n    return 0;\n}\n",
    );
    set_index(&p);
    let idx = p.path().join("idx/fa");
    std::fs::create_dir_all(&idx).unwrap();
    std::fs::write(
        idx.join("fake.toml"),
        "name = \"fake\"\nkind = \"static\"\nbuild-system = \"cmake\"\nlinks = [\"fakelib\"]\n\n\
         [system]\nenv = \"FAKE_SDK\"\ninclude = \"Include\"\nlib = \"Lib\"\nversion = \"directory\"\n",
    )
    .unwrap();
    let root = p.path().join("sdk").join("1.2.3");
    std::fs::create_dir_all(root.join("Include")).unwrap();
    std::fs::create_dir_all(root.join("Lib")).unwrap();
    std::fs::write(
        root.join("Include/fake.h"),
        "int fake_lib(void);\n#define FAKE_VALUE 1\n",
    )
    .unwrap();
    std::fs::copy(
        &archive,
        root.join("Lib").join(archive.file_name().unwrap()),
    )
    .unwrap();
    let app = |more: &str| {
        format!(
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n[dependencies]\n\
             fake = {{ version = \"1.2\", system = true }}\n{more}"
        )
    };
    let zzz = |fake: &str| {
        format!(
            "[package]\nname = \"zzz\"\nversion = \"0.1.0\"\n\n[lib]\nkind = \"header-only\"\n\n[dependencies]\n{fake}\n"
        )
    };
    let run = |p: &Project, dir: &str, sdk: &str| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_cuno"));
        cmd.args(["run", "--compiler", compiler])
            .current_dir(p.path().join(dir));
        p.run_command_with(cmd, &[("FAKE_SDK", sdk)])
    };

    // From below the project, with the installation named relative to it.
    let p = p.file("app/Cuno.toml", &app(""));
    let ran = run(&p, "app/src", "../../sdk/1.2.3");
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    assert_eq!(ran.stdout.trim(), "6");

    let absolute = root.display().to_string();
    let with_zzz = app("zzz = { path = \"../zzz\" }\n");
    let p = p
        .file("app/Cuno.toml", &with_zzz)
        .file("zzz/Cuno.toml", &zzz("fake = \"1.2\""));
    let mixed = run(&p, "app", &absolute);
    assert_eq!(mixed.code, Some(3), "{}", mixed.stderr);
    assert!(
        mixed.stderr.contains(
            "error: two different `fake` are needed: app needs the installed one, zzz needs it built from its recipe"
        ) && mixed
            .stderr
            .contains("help: write system = true in both, or in neither"),
        "{}",
        mixed.stderr
    );

    let p = p.file(
        "zzz/Cuno.toml",
        &zzz("fake = { version = \"1.3\", system = true }"),
    );
    let unmet = run(&p, "app", &absolute);
    assert_eq!(unmet.code, Some(3), "{}", unmet.stderr);
    assert!(
        unmet.stderr.contains(&format!(
            "error: the installed `fake` at {absolute} is 1.2.3, which does not meet ^1.3"
        )) && unmet
            .stderr
            .contains(&format!("zzz{}Cuno.toml:9", std::path::MAIN_SEPARATOR)),
        "{}",
        unmet.stderr
    );
    assert!(!unmet.stderr.contains("help:"), "{}", unmet.stderr);
}

/// A recipe library's headers are system headers: a warning they trip,
/// at the level the program builds with and with `warnings-as-errors`, does
/// not fail the program, while the same warning in its own code does; and
/// no `<NAME>_API` is defined for it, so the program may use the name
/// (`docs/en/specs/dependencies.md`, "Building together with
/// dependencies"). On every compiler here.
///
/// With exceptions off, they are ordinary headers, so the library's `try`
/// stops the build as the program's own would.
///
/// Mutations:
/// - pass its headers as ordinary include paths
/// - leave out `/external:W0`
/// - define its macro
/// - keep them system headers with exceptions off
///
/// Each of these makes this test fail.
#[test]
fn a_recipe_library_s_headers_do_not_fail_the_program_s_warnings() {
    let mut p = Project::new();
    set_index(&p);
    let idx = p.path().join("idx/fa");
    std::fs::create_dir_all(&idx).unwrap();
    std::fs::write(
        idx.join("fake.toml"),
        format!(
            "name = \"fake\"\nkind = \"shared\"\nbuild-system = \"cmake\"\nlinks = [\"{SYSTEM_LINK}\"]\n\n\
             [system]\nenv = \"FAKE_SDK\"\ninclude = \"Include\"\nlib = \"Lib\"\nversion = \"directory\"\n"
        ),
    )
    .unwrap();
    let root = p.path().join("sdk").join("1.0.0");
    std::fs::create_dir_all(root.join("Include")).unwrap();
    std::fs::create_dir_all(root.join("Lib")).unwrap();
    // An unused parameter: a warning at cuno's default level everywhere.
    std::fs::write(
        root.join("Include/fake.h"),
        "static inline int fake_value(int unused) { return 4; }\n",
    )
    .unwrap();
    std::fs::write(
        root.join("Include/fake_try.hpp"),
        "inline int fake_try(int x) {\n    try {\n        if (x < 0) throw x;\n    } catch (int) {\n        return 0;\n    }\n    return x;\n}\n",
    )
    .unwrap();
    let sdk = root.display().to_string();
    let manifest = "[package]\nname = \"app\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n\
                    [build]\nwarnings-as-errors = true\n\n[dependencies]\nfake = { version = \"1\", system = true }\n";
    let clean = "#include <stdio.h>\n#include <fake.h>\n#define FAKE_API \"mine\"\n\n\
                 int main(void) {\n    printf(\"%d %s\\n\", fake_value(0), FAKE_API);\n    return 0;\n}\n";
    let own = "#include <fake.h>\n\nstatic int mine(int unused) { return 0; }\n\n\
               int main(void) {\n    return mine(0) + fake_value(0) - 4;\n}\n";
    for &(name, compiler) in COMPILERS {
        if require(compiler, Language::C, "x.c", "x.exe").is_none() {
            continue;
        }
        let run = |p: &Project| {
            let mut cmd = Command::new(env!("CARGO_BIN_EXE_cuno"));
            cmd.args(["run", "--compiler", name])
                .current_dir(p.path().join("app"));
            p.run_command_with(cmd, &[("FAKE_SDK", &sdk)])
        };
        p = p
            .file("app/Cuno.toml", manifest)
            .file("app/src/main.c", clean);
        let ran = run(&p);
        assert_eq!(ran.code, Some(0), "{name}: {}", ran.stderr);
        assert_eq!(ran.stdout.trim(), "4 mine", "{name}");
        // The same warning in the program's own code still fails it.
        p = p.file("app/src/main.c", own);
        let failed = run(&p);
        assert_eq!(failed.code, Some(1), "{name}: {}", failed.stderr);
        assert!(
            failed.stderr.contains("main.c"),
            "{name}: {}",
            failed.stderr
        );
        assert!(
            !failed.stderr.contains("fake.h"),
            "{name}: {}",
            failed.stderr
        );
        std::fs::remove_dir_all(p.path().join("app/target")).unwrap();

        // With exceptions off, the library's `try` stops the build as the
        // program's own would: its headers are ordinary ones then.
        std::fs::remove_file(p.path().join("app/src/main.c")).unwrap();
        p = p
            .file(
                "app/Cuno.toml",
                "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[build]\nexceptions = false\n\n\
                 [dependencies]\nfake = { version = \"1\", system = true }\n",
            )
            .file(
                "app/src/main.cpp",
                "#include <fake_try.hpp>\n\nint main() { return fake_try(1) - 1; }\n",
            );
        let stopped = run(&p);
        assert_eq!(stopped.code, Some(1), "{name}: {}", stopped.stderr);
        assert!(
            stopped.stderr.contains("fake_try.hpp"),
            "{name}: {}",
            stopped.stderr
        );
        std::fs::remove_file(p.path().join("app/src/main.cpp")).unwrap();
        std::fs::remove_dir_all(p.path().join("app/target")).unwrap();
    }
}

/// `cuno vendor` copies a recipe library's source and a URL package into
/// `vendor/` and says so in `.cuno/config.toml`; then the project builds
/// with the archives and the source cache gone, from the copies, as edited;
/// running it again refuses to overwrite the edit, and a copy that is
/// missing is named (`docs/en/specs/dependencies.md`, "vendor (dependencies
/// kept in the repository)").
///
/// Mutations:
/// - fetch despite `[vendor]`
/// - read it in cuno update
/// - skip the warning of an ignored config
/// - build a recipe from the fetched source
/// - keep the build of the unedited copy
/// - overwrite an edited copy
/// - leave the record out
///
/// Each of these makes this test fail.
#[test]
fn a_vendored_project_builds_from_its_copies() {
    let Some((name, _)) = COMPILERS
        .iter()
        .copied()
        .find(|&(_, c)| require(c, Language::C, "x.c", "x.exe").is_some())
    else {
        return;
    };
    let p = project("1", None, true);
    let Some(path) = tools(&p) else {
        return;
    };
    // A header-only package from a URL.
    let hdr = p.path().join("hpack/hdr-0.1.0");
    std::fs::create_dir_all(hdr.join("include")).unwrap();
    std::fs::write(
        hdr.join("Cuno.toml"),
        "[package]\nname = \"hdr\"\nversion = \"0.1.0\"\n\n[lib]\nkind = \"header-only\"\n",
    )
    .unwrap();
    std::fs::write(hdr.join("include/hdr.h"), "#define HDR_EXTRA 0\n").unwrap();
    tar(
        &p.path().join("hpack"),
        &["-czf", "../hdr.tar.gz", "hdr-0.1.0"],
    );
    let url = support::file_url(&p.path().join("hdr.tar.gz"));
    let p = p
        .file(
            "app/Cuno.toml",
            &format!(
                "[package]\nname = \"app\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n[dependencies]\n\
                 mini = \"1\"\nhdr = {{ url = \"{url}\" }}\n"
            ),
        )
        .file(
            "app/src/main.c",
            "#include <stdio.h>\n#include <mini.h>\n#include <hdr.h>\n\n\
             int main(void) {\n    printf(\"%d\\n\", mini_answer() + HDR_EXTRA);\n    return 0;\n}\n",
        );
    // A repository that ignores .cuno/, as cuno new's .gitignore does.
    let p = p.file("app/.gitignore", ".cuno/\n");
    let init = Command::new("git")
        .args(["init", "-q"])
        .current_dir(p.path().join("app"))
        .output();
    let git = init.is_ok_and(|o| o.status.success());

    let vendored = cuno(&p, &["vendor"], Some(&path));
    assert_eq!(vendored.code, Some(0), "{}", vendored.stderr);
    if git {
        assert!(
            vendored.stderr.contains(
                "warning: .cuno/config.toml is ignored by Git, so a clone will fetch its dependencies rather than use vendor/\nhelp: commit it with git add -f .cuno/config.toml\n"
            ),
            "{}",
            vendored.stderr
        );
    }
    for line in [
        "Vendoring hdr v0.1.0 (url ",
        "Vendoring mini v1.0.0 (index)",
    ] {
        assert!(
            vendored.stderr.contains(line),
            "{line}: {}",
            vendored.stderr
        );
    }
    let app = p.path().join("app");
    for copy in ["vendor/mini-1.0.0", "vendor/hdr-0.1.0"] {
        assert!(app.join(copy).join(".cuno-vendor").is_file(), "{copy}");
    }
    let config = std::fs::read_to_string(app.join(".cuno/config.toml")).unwrap();
    assert!(config.contains("[vendor]\ndir = \"vendor\""), "{config}");

    // cuno update resolves as written, whatever [vendor] says.
    let update = cuno(&p, &["update"], Some(&path));
    assert_eq!(update.code, Some(0), "{}", update.stderr);

    // Nothing left to fetch from.
    std::fs::remove_file(p.path().join("hdr.tar.gz")).unwrap();
    std::fs::remove_file(p.path().join("mini-1.0.0.tar.gz")).unwrap();
    std::fs::remove_dir_all(p.home().join("sources")).unwrap();
    let run = |p: &Project| cuno(p, &["run", "--offline", "--compiler", name], Some(&path));
    let ran = run(&p);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    assert_eq!(ran.stdout.trim(), "42");

    // An edit to a vendored source is built.
    let source = app.join("vendor/mini-1.0.0/mini-1.0.0/mini.cpp");
    let text = std::fs::read_to_string(&source).unwrap();
    std::fs::write(
        &source,
        text.replace("std::stoi(std::to_string(MINI_ANSWER))", "MINI_ANSWER - 1"),
    )
    .unwrap();
    // CMake's install takes a file of the same size, dated within the same
    // second, as up to date; a person does not edit and build again that
    // fast, but this test does.
    for build in std::fs::read_dir(p.home().join("builds")).unwrap() {
        let dll = build.unwrap().path().join(INSTALLED_MINI);
        if dll.is_file() {
            let earlier = std::time::SystemTime::now() - std::time::Duration::from_secs(10);
            std::fs::File::options()
                .write(true)
                .open(&dll)
                .unwrap()
                .set_modified(earlier)
                .unwrap();
        }
    }
    let edited = run(&p);
    assert_eq!(edited.code, Some(0), "{}", edited.stderr);
    assert_eq!(edited.stdout.trim(), "41");

    let again = cuno(&p, &["vendor", "--offline"], Some(&path));
    assert_eq!(again.code, Some(3), "{}", again.stderr);
    assert!(
        again
            .stderr
            .contains("error: vendor/mini-1.0.0 has changes cuno vendor would overwrite"),
        "{}",
        again.stderr
    );
    // The edit is still there.
    assert!(
        std::fs::read_to_string(&source)
            .unwrap()
            .contains("MINI_ANSWER - 1")
    );

    std::fs::remove_dir_all(app.join("vendor/hdr-0.1.0")).unwrap();
    let missing = run(&p);
    assert_eq!(missing.code, Some(3), "{}", missing.stderr);
    assert!(
        missing
            .stderr
            .contains("error: `hdr` v0.1.0 is not in vendor/")
            && missing.stderr.contains("help: run cuno vendor to copy it"),
        "{}",
        missing.stderr
    );
}

/// A library the distribution installed under `/usr`, found with its
/// variable unset, leaves a C++ program's standard headers working on every
/// compiler here: `/usr/include` is not handed to the compile, where
/// `-isystem` would put the C library's `stdlib.h` before the one
/// libstdc++'s `<cstdlib>` reaches with `#include_next`
/// (`docs/en/specs/dependencies.md`, "System libraries (Vulkan SDK,
/// etc.)"). The library is libxcrypt's, which glibc's development package
/// brings, read as a recipe of a local index; skipped, saying so, where
/// its header is not installed.
///
/// Mutation: in `system_package` or `installed_in`, give the package
/// `/usr/include` as its header directory; this test fails (GCC 13,
/// Clang 18).
#[cfg(target_os = "linux")]
#[test]
fn a_library_under_usr_leaves_the_cxx_headers_working() {
    if !Path::new("/usr/include/crypt.h").is_file() {
        eprintln!("skipped: no /usr/include/crypt.h (libcrypt-dev) to find under /usr");
        return;
    }
    for &(name, compiler) in COMPILERS {
        if require(compiler, Language::Cxx, "x.cpp", "x").is_none() {
            continue;
        }
        let p = Project::new()
            .file(
                "app/Cuno.toml",
                "[package]\nname = \"app\"\nversion = \"0.1.0\"\ncxx-std = \"c++17\"\n\n\
                 [dependencies]\nxcrypt = { version = \"4\", system = true }\n",
            )
            .file(
                "app/src/main.cpp",
                "#include <cstdlib>\n#include <cstdio>\n#include <crypt.h>\n\n\
                 int main() {\n    if (std::getenv(\"CUNO_TEST_NEVER_SET\")) {\n        \
                 std::puts(crypt(\"x\", \"$6$ab\"));\n    }\n    std::printf(\"%d\\n\", std::abs(-3));\n    \
                 return EXIT_SUCCESS;\n}\n",
            )
            .file(
                "idx/xc/xcrypt.toml",
                "name = \"xcrypt\"\nkind = \"shared\"\nbuild-system = \"cmake\"\nlinks = [\"crypt\"]\n\n\
                 [system]\nenv = \"CUNO_TEST_XCRYPT\"\ninclude = \"include\"\nlib = \"lib\"\n\
                 version = \"header\"\nversion-header = \"crypt.h\"\nversion-macro = \"XCRYPT_VERSION_STR\"\n",
            );
        set_index(&p);
        let run = cuno(&p, &["run", "--compiler", name], None);
        assert_eq!(run.code, Some(0), "{name}: {}", run.stderr);
        assert_eq!(run.stdout.trim(), "3", "{name}");
        let commands = std::fs::read_to_string(p.path().join("app/compile_commands.json")).unwrap();
        assert!(!commands.contains("/usr/include"), "{name}: {commands}");
    }
}

/// A shared library package links a static library from a recipe whose
/// code reads a global variable of its own, on every compiler here: the recipe's objects
/// are position-independent, as cuno's own static libraries are
/// (`docs/en/specs/dependencies.md`, "Building").
///
/// Mutation: in `plan_recipe`, leave `CMAKE_POSITION_INDEPENDENT_CODE`
/// off (or set `position_independent` false for Linux in
/// `cmake_compiler`); this test fails (`relocation R_X86_64_PC32 ...
/// recompile with -fPIC`).
#[cfg(target_os = "linux")]
#[test]
fn a_shared_package_links_a_static_recipe() {
    for &(name, compiler) in COMPILERS {
        if require(compiler, Language::C, "x.c", "x").is_none() {
            continue;
        }
        let p = Project::new()
            .file(
                "app/Cuno.toml",
                "[package]\nname = \"app\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n\
                 [dependencies]\nwrap = { path = \"../wrap\" }\n",
            )
            .file(
                "app/src/main.c",
                "#include <stdio.h>\n#include <wrap/wrap.h>\n\n\
                 int main(void) {\n    printf(\"%d\\n\", wrap_answer());\n    return 0;\n}\n",
            )
            .file(
                "wrap/Cuno.toml",
                "[package]\nname = \"wrap\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n\
                 [lib]\nkind = \"shared\"\n\n[dependencies]\nglob = \"1\"\n",
            )
            .file(
                "wrap/include/wrap/wrap.h",
                "#pragma once\nWRAP_API int wrap_answer(void);\n",
            )
            .file(
                "wrap/src/wrap.c",
                "#include <glob_value.h>\n#include <wrap/wrap.h>\n\
                 int wrap_answer(void) { return glob_next(); }\n",
            );
        let source = Source {
            name: "glob",
            version: "1.0.0",
            files: vec![
                (
                    "CMakeLists.txt",
                    "cmake_minimum_required(VERSION 3.15)\nproject(glob C)\n\
                     add_library(glob STATIC glob.c)\n\
                     install(TARGETS glob ARCHIVE DESTINATION lib)\n\
                     install(FILES glob_value.h DESTINATION include)\n"
                        .to_owned(),
                ),
                (
                    "glob_value.h",
                    "#pragma once\nint glob_next(void);\n".to_owned(),
                ),
                (
                    "glob.c",
                    "int glob_counter = 41;\nint glob_next(void) { return ++glob_counter; }\n"
                        .to_owned(),
                ),
            ],
        };
        let version = pack(&p, &source, None);
        recipe(&p, "glob", "static", "", &version);
        set_index(&p);
        let Some(path) = tools(&p) else {
            return;
        };
        let run = cuno(&p, &["run", "--compiler", name], Some(&path));
        assert_eq!(run.code, Some(0), "{name}: {}", run.stderr);
        assert_eq!(run.stdout.trim(), "42", "{name}");
        // After the link, which is what this test is for.
        assert_eq!(
            cached(&p, "glob", "CMAKE_POSITION_INDEPENDENT_CODE"),
            "ON",
            "{name}"
        );
    }
}

/// A recipe whose `links` name two libraries has both linked into the
/// program, in that order, on every compiler here: GoogleTest's
/// `gtest_main` uses `gtest`, and GNU `ld` takes from a library only what
/// the ones before it asked for (`docs/en/specs/dependencies.md`, "Using
/// existing libraries through recipes").
///
/// Mutation: link only the first library a dependency makes, or reverse
/// them (caught by `ld`, on Linux); this test fails (an undefined
/// `twin_b`).
#[test]
fn every_library_a_recipe_names_is_linked() {
    for &(name, compiler) in COMPILERS {
        if require(compiler, Language::C, "x.c", "x.exe").is_none() {
            continue;
        }
        let p = Project::new()
            .file(
                "app/Cuno.toml",
                "[package]\nname = \"app\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n\
                 [dependencies]\ntwin = \"1\"\n",
            )
            .file(
                "app/src/main.c",
                "#include <stdio.h>\n#include <twin.h>\n\n\
                 int main(void) {\n    printf(\"%d\\n\", twin_a());\n    return 0;\n}\n",
            );
        let source = Source {
            name: "twin",
            version: "1.0.0",
            files: vec![
                (
                    "CMakeLists.txt",
                    "cmake_minimum_required(VERSION 3.15)\nproject(twin C)\n\
                     add_library(twin_a STATIC a.c)\nadd_library(twin_b STATIC b.c)\n\
                     install(TARGETS twin_a twin_b ARCHIVE DESTINATION lib)\n\
                     install(FILES twin.h DESTINATION include)\n"
                        .to_owned(),
                ),
                (
                    "twin.h",
                    "#pragma once\nint twin_a(void);\nint twin_b(void);\n".to_owned(),
                ),
                (
                    "a.c",
                    "int twin_b(void);\nint twin_a(void) { return twin_b() + 40; }\n".to_owned(),
                ),
                ("b.c", "int twin_b(void) { return 2; }\n".to_owned()),
            ],
        };
        let version = pack(&p, &source, None);
        let path = p.path().join("idx").join("tw").join("twin.toml");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(
            &path,
            format!(
                "name = \"twin\"\nkind = \"static\"\nbuild-system = \"cmake\"\n\
                 links = [\"twin_a\", \"twin_b\"]\n{version}"
            ),
        )
        .unwrap();
        set_index(&p);
        let Some(path) = tools(&p) else {
            return;
        };
        let run = cuno(&p, &["run", "--compiler", name], Some(&path));
        assert_eq!(run.code, Some(0), "{name}: {}", run.stderr);
        assert_eq!(run.stdout.trim(), "42", "{name}");
    }
}

/// With `runtime = "static"`, a shared C++ library from a recipe links
/// GCC's runtime and the C++ standard library in, on every compiler here,
/// as cuno's own Linux links do: neither `libstdc++.so.6` nor
/// `libgcc_s.so.1` is among what it needs (`docs/en/specs/dependencies.md`,
/// "Building"; `build.md`, "Linking").
///
/// Mutation: in `cmake_compiler`, give Linux no link flags for the static
/// runtime; this test fails.
#[cfg(target_os = "linux")]
#[test]
fn a_static_runtime_reaches_a_recipe_s_link() {
    for &(name, compiler) in COMPILERS {
        if require(compiler, Language::Cxx, "x.cpp", "x").is_none() {
            continue;
        }
        let p = project("1", None, true);
        let toml = std::fs::read_to_string(p.path().join("app/Cuno.toml")).unwrap();
        let p = p.file(
            "app/Cuno.toml",
            &toml.replace(
                "[dependencies]",
                "[build]\nruntime = \"static\"\n\n[dependencies]",
            ),
        );
        let Some(path) = tools(&p) else {
            return;
        };
        let run = cuno(&p, &["run", "--compiler", name], Some(&path));
        assert_eq!(run.code, Some(0), "{name}: {}", run.stderr);
        assert_eq!(run.stdout.trim(), "42", "{name}");
        let library = latest_build(&p, "mini").join(INSTALLED_MINI);
        let dynamic = Command::new("readelf")
            .arg("-d")
            .arg(&library)
            .output()
            .expect("readelf, which binutils brings with GCC");
        assert!(dynamic.status.success(), "{name}: {dynamic:?}");
        let dynamic = String::from_utf8_lossy(&dynamic.stdout);
        let needed: Vec<&str> = dynamic.lines().filter(|l| l.contains("(NEEDED)")).collect();
        assert!(!needed.is_empty(), "{name}: {dynamic}");
        for runtime in ["libstdc++.so", "libgcc_s.so"] {
            assert!(
                !needed.iter().any(|l| l.contains(runtime)),
                "{name}: {runtime} in {needed:?}"
            );
        }
    }
}

/// A program linking an installed library from a directory the system's
/// loader does not search starts, as one linking the Vulkan SDK must: the
/// link records the installation's `lib` (an rpath on macOS, where the
/// `.dylib` is named `@rpath/...` as the SDK's loader is; RUNPATH on
/// Linux) (`docs/en/specs/dependencies.md`, "System libraries (Vulkan SDK,
/// etc.)").
///
/// Mutation: leave the installation's `lib` out of what the link records;
/// dyld stops the program with "Library not loaded", ld.so with "cannot
/// open shared object file", and this test fails.
#[cfg(unix)]
#[test]
fn an_installed_library_loads_from_where_it_is() {
    let Some((compiler, _)) = COMPILERS
        .iter()
        .copied()
        .find(|&(_, c)| require(c, Language::C, "x.c", "x.exe").is_some())
    else {
        return;
    };
    let p = Project::new()
        .file(
            "app/Cuno.toml",
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n[dependencies]\nfake = { version = \"1\", system = true }\n",
        )
        .file(
            "app/src/main.c",
            "#include <stdio.h>\n#include <fake.h>\n\nint main(void) {\n    printf(\"%d\\n\", fake_value());\n    return 0;\n}\n",
        )
        .file("sdk/1.0.0/Include/fake.h", "int fake_value(void);\n")
        .file("fake.c", "int fake_value(void) { return 7; }\n");
    set_index(&p);
    // A recipe needs `kind` and `build-system`, though only `[system]` is
    // used here.
    let idx = p.path().join("idx/fa");
    std::fs::create_dir_all(&idx).unwrap();
    std::fs::write(
        idx.join("fake.toml"),
        "name = \"fake\"\nkind = \"shared\"\nbuild-system = \"cmake\"\nlicense = \"MIT\"\nlinks = [\"fake\"]\n\n\
         [system]\nenv = \"FAKE_SDK\"\ninclude = \"Include\"\nlib = \"Lib\"\nversion = \"directory\"\n",
    )
    .unwrap();
    // The installation's library is built by the system's compiler,
    // whichever builds the program, as an SDK's is built elsewhere.
    let sdk = p.path().join("sdk/1.0.0");
    let lib = sdk.join("Lib");
    std::fs::create_dir_all(&lib).unwrap();
    let source = p.path().join("fake.c");
    let source = source.to_str().unwrap();
    let dylib = if cfg!(target_os = "macos") {
        let out = lib.join("libfake.dylib");
        p.run(
            "/usr/bin/clang",
            &[
                "-dynamiclib",
                "-install_name",
                "@rpath/libfake.dylib",
                source,
                "-o",
                out.to_str().unwrap(),
            ],
        )
    } else {
        let out = lib.join("libfake.so");
        p.run(
            "/usr/bin/cc",
            &[
                "-shared",
                "-fPIC",
                "-Wl,-soname,libfake.so",
                source,
                "-o",
                out.to_str().unwrap(),
            ],
        )
    };
    assert_eq!(dylib.code, Some(0), "{}", dylib.stderr);
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_cuno"));
    cmd.args(["run", "--compiler", compiler])
        .current_dir(p.path().join("app"));
    let ran = p.run_command_with(cmd, &[("FAKE_SDK", sdk.to_str().unwrap())]);
    assert_eq!(ran.code, Some(0), "{}", ran.stderr);
    assert_eq!(ran.stdout.trim(), "7");
}

/// The OS this test runs on, as a recipe's `[platform.<OS>]` names it.
#[cfg(windows)]
const HOST_OS: &str = "windows";
#[cfg(target_os = "linux")]
const HOST_OS: &str = "linux";
#[cfg(target_os = "macos")]
const HOST_OS: &str = "macos";

/// A header-only recipe's `[platform.<OS>]` library reaches the dependent's
/// link on that OS, where the linker looks for it as a system library
/// (`docs/en/specs/dependencies.md`, "The index and recipes"): of the two
/// it names, a real one and then one that does not exist, the second stops
/// the link, naming it.
///
/// Mutation: leave the header-only package's `links` unset, or keep only
/// its first; this test fails.
#[test]
fn a_header_only_recipe_links_what_its_os_needs() {
    let Some(&(name, _)) = COMPILERS
        .iter()
        .find(|&&(_, c)| require(c, Language::C, "x.c", "x.exe").is_some())
    else {
        return;
    };
    let p = Project::new()
        .file(
            "app/Cuno.toml",
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n[dependencies]\nhdr = \"1\"\n",
        )
        .file(
            "app/src/main.c",
            "#include <hdr.h>\n\nint main(void) { return HDR_VALUE - 7; }\n",
        );
    let source = Source {
        name: "hdr",
        version: "1.0.0",
        files: vec![("hdr.h", "#define HDR_VALUE 7\n".to_owned())],
    };
    let versions = pack(&p, &source, None);
    let dir = p.path().join("idx/hd");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("hdr.toml"),
        format!(
            "name = \"hdr\"\nkind = \"header-only\"\ninclude = \".\"\n\n\
             [platform.{HOST_OS}]\nlinks = [\"{SYSTEM_LINK}\", \"cuno_no_such_library\"]\n{versions}"
        ),
    )
    .unwrap();
    set_index(&p);
    let built = cuno(&p, &["build", "--compiler", name], None);
    assert_ne!(built.code, Some(0), "{name}: {}", built.stderr);
    assert!(
        built.stderr.contains("cuno_no_such_library"),
        "{name}: {}",
        built.stderr
    );
}

/// A header-only recipe's headers, the directory its `include` names in
/// the archive (`.` for its top), reach a dependent's compile, and its
/// `compile_commands.json`, as system headers naming that directory, with
/// every compiler here. Nothing is built, so no CMake is fetched or run
/// (its `CMakeLists.txt` would stop a configure) and no build is kept in
/// cuno home. Its license shows in `cuno tree` and `Cuno.lock` records it
/// from the index. A feature asked of it, which it cannot have, an
/// `include` the archive lacks, and one naming a file are each an error
/// (`docs/en/specs/dependencies.md`, "The index and recipes").
///
/// Mutations:
/// - leave the headers off the package
/// - point them at the archive's top
/// - keep a `.` in their path
/// - plan a recipe build for it
/// - skip the directory check, or accept a file
/// - drop its license or its lock record
/// - skip the feature check for it
///
/// Each of these makes this test fail.
#[test]
fn a_header_only_recipe_is_used_with_nothing_built() {
    let source = Source {
        name: "hdr",
        version: "1.0.0",
        files: vec![
            ("src/hdr/hdr.h", "#define HDR_VALUE 7\n".to_owned()),
            // At the top, which `include = "."` names.
            ("top.h", "#define TOP_VALUE 3\n".to_owned()),
            (
                "CMakeLists.txt",
                "message(FATAL_ERROR \"a header-only recipe was configured\")\n".to_owned(),
            ),
        ],
    };
    let write_recipe = |p: &Project, include: &str, versions: &str| {
        let dir = p.path().join("idx/hd");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("hdr.toml"),
            format!(
                "name = \"hdr\"\nkind = \"header-only\"\ninclude = \"{include}\"\nlicense = \"MIT\"\n{versions}"
            ),
        )
        .unwrap();
    };
    let manifest = |dependency: &str| {
        format!(
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n[dependencies]\nhdr = {dependency}\n"
        )
    };
    let main = |header: &str, value: &str| {
        format!(
            "#include <stdio.h>\n#include <{header}>\n\nint main(void) {{\n    printf(\"%d\\n\", {value});\n    return 0;\n}}\n"
        )
    };
    // The directories the compiles are given as system headers, as
    // written in `compile_commands.json`.
    let system_dirs = |p: &Project, compiler: Compiler| -> Vec<String> {
        let flag = if matches!(compiler, Compiler::Msvc | Compiler::ClangCl) {
            "/external:I"
        } else {
            "-isystem"
        };
        let text = std::fs::read_to_string(p.path().join("app/compile_commands.json")).unwrap();
        let entries: serde_json::Value = serde_json::from_str(&text).unwrap();
        let mut dirs = Vec::new();
        for entry in entries.as_array().unwrap() {
            let args: Vec<&str> = entry["arguments"]
                .as_array()
                .unwrap()
                .iter()
                .map(|a| a.as_str().unwrap())
                .collect();
            for (i, arg) in args.iter().enumerate() {
                if *arg == flag {
                    dirs.push(args[i + 1].to_owned());
                } else if let Some(dir) = arg.strip_prefix(flag) {
                    dirs.push(dir.to_owned());
                }
            }
        }
        dirs
    };
    for &(name, compiler) in COMPILERS {
        if require(compiler, Language::C, "x.c", "x.exe").is_none() {
            continue;
        }
        let p = Project::new()
            .file("app/Cuno.toml", &manifest("\"1\""))
            .file("app/src/main.c", &main("hdr/hdr.h", "HDR_VALUE"));
        let versions = pack(&p, &source, None);
        write_recipe(&p, "src", &versions);
        set_index(&p);
        let ran = cuno(&p, &["run", "--compiler", name], None);
        assert_eq!(ran.code, Some(0), "{name}: {}", ran.stderr);
        assert_eq!(ran.stdout.trim(), "7", "{name}");
        assert!(
            !p.home().join("tools").exists(),
            "{name}: CMake was fetched"
        );
        assert!(
            !p.home().join("builds").exists(),
            "{name}: a build was kept"
        );
        let dirs = system_dirs(&p, compiler);
        assert!(
            dirs.iter()
                .any(|d| Path::new(d).ends_with(Path::new("hdr-1.0.0").join("src"))),
            "{name}: {dirs:?}"
        );
        let lock = std::fs::read_to_string(p.path().join("app/Cuno.lock")).unwrap();
        assert!(
            lock.contains("name = \"hdr\"\nversion = \"1.0.0\"\nindex = \"cuno\"\nsha256 = \""),
            "{name}: {lock}"
        );
        let tree = cuno(&p, &["tree"], None);
        assert!(
            tree.stdout
                .lines()
                .any(|l| l.contains("hdr v1.0.0") && l.trim_end().ends_with("MIT")),
            "{name}: {}",
            tree.stdout
        );
        // The archive's top, named without the `.`.
        write_recipe(&p, ".", &versions);
        let p = p.file("app/src/main.c", &main("top.h", "TOP_VALUE"));
        let top = cuno(&p, &["run", "--compiler", name], None);
        assert_eq!(top.code, Some(0), "{name}: {}", top.stderr);
        assert_eq!(top.stdout.trim(), "3", "{name}");
        let dirs = system_dirs(&p, compiler);
        assert!(
            dirs.iter().any(|d| d.ends_with("hdr-1.0.0")),
            "{name}: {dirs:?}"
        );
        // A feature asked of it.
        let p = p.file(
            "app/Cuno.toml",
            &manifest("{ version = \"1\", features = [\"nope\"] }"),
        );
        let feature = cuno(&p, &["build", "--compiler", name], None);
        assert_eq!(feature.code, Some(3), "{name}: {}", feature.stderr);
        assert!(
            feature.stderr.contains("`hdr`") && feature.stderr.contains("nope"),
            "{name}: {}",
            feature.stderr
        );
        let p = p.file("app/Cuno.toml", &manifest("\"1\""));
        // An include the archive does not have, and one naming a file.
        for include in ["include", "top.h"] {
            write_recipe(&p, include, &versions);
            let missing = cuno(&p, &["build", "--compiler", name], None);
            assert_eq!(missing.code, Some(3), "{name}: {}", missing.stderr);
            assert!(
                missing.stderr.contains(&format!(
                    "error: the source of `hdr` v1.0.0 has no directory {include}, which its recipe names as include"
                )),
                "{name}: {}",
                missing.stderr
            );
        }
    }
}

/// Runs `git` with `args` in `dir`, as a fixed author.
fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .args(["-c", "user.name=cuno", "-c", "user.email=cuno@example.com"])
        .args(args)
        .current_dir(dir)
        .output()
        .expect("git should run");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// An `[upstream]` recipe takes its versions from upstream's tags when one
/// is chosen, records the archive's SHA-256 in `Cuno.lock`, and asks
/// upstream nothing while the lock meets `Cuno.toml`; without a condition,
/// `cuno add` stays within the verified release's major version; the
/// verified release is held to the recipe's digest, recorded or not
/// (`docs/en/specs/dependencies.md`, "The index and recipes";
/// `docs/en/specs/commands.md`, "`cuno add`"). Upstream is a local
/// repository tagged `v1.0.0`, `v1.1` (read as 1.1.0), the prerelease
/// `v1.2.0-rc.1` and `v2.0.0`, and each release's archive sits under its
/// tag as written.
///
/// Mutations:
/// - list the tags even when the lock meets the requirement
/// - fetch a recorded version from its tag as the pattern spells it
///   (`v1.1.0`)
/// - list them offline
/// - take the newest of every major version
/// - take the verified release's archive without its digest
/// - accept a recorded digest that is not the verified one
///
/// Each of these makes this test fail.
#[test]
fn an_upstream_recipe_finds_its_releases() {
    let p = Project::new().file(
        "app/Cuno.toml",
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n",
    );
    let up = p.path().join("up");
    std::fs::create_dir_all(&up).unwrap();
    git(&up, &["init", "-q"]);
    git(&up, &["commit", "-q", "--allow-empty", "-m", "start"]);
    let mut digests = Vec::new();
    for (tag, version) in [
        ("v1.0.0", "1.0.0"),
        ("v1.1", "1.1.0"),
        ("v1.2.0-rc.1", "1.2.0-rc.1"),
        ("v2.0.0", "2.0.0"),
    ] {
        git(&up, &["tag", tag]);
        let source = Source {
            name: "hdr",
            version,
            files: vec![("src/hdr.h", format!("#define HDR \"{version}\"\n"))],
        };
        pack(&p, &source, None);
        let packed = p.path().join(format!("hdr-{version}.tar.gz"));
        let release = p.path().join("rel").join(tag).join("hdr.tar.gz");
        std::fs::create_dir_all(release.parent().unwrap()).unwrap();
        std::fs::copy(&packed, &release).unwrap();
        digests.push((version, sha256(&release)));
    }
    let digest = |version: &str| {
        digests
            .iter()
            .find(|(v, _)| *v == version)
            .unwrap()
            .1
            .clone()
    };
    let up_url = support::file_url(&up);
    let rel_url = support::file_url(&p.path().join("rel"));
    let dir = p.path().join("idx/hd");
    std::fs::create_dir_all(&dir).unwrap();
    let write_recipe = |git: &str, verified_sha256: &str| {
        std::fs::write(
            dir.join("hdr.toml"),
            format!(
                "name = \"hdr\"\nkind = \"header-only\"\ninclude = \"src\"\n\n[upstream]\n\
                 git = \"{git}\"\ntag-pattern = \"v{{version}}\"\n\
                 url-pattern = \"{rel_url}/{{tag}}/hdr.tar.gz\"\n\
                 verified = \"1.1.0\"\nverified-sha256 = \"{verified_sha256}\"\n"
            ),
        )
        .unwrap();
    };
    write_recipe(&up_url, &digest("1.1.0"));
    set_index(&p);
    let lock_text = |p: &Project| std::fs::read_to_string(p.path().join("app/Cuno.lock")).unwrap();
    let record = |version: &str, sha: &str| {
        format!("name = \"hdr\"\nversion = \"{version}\"\nindex = \"cuno\"\nsha256 = \"{sha}\"")
    };
    let locked = |p: &Project, version: &str| {
        let lock = lock_text(p);
        assert!(lock.contains(&record(version, &digest(version))), "{lock}");
    };
    let requiring = |p: Project, requirement: &str| {
        p.file(
            "app/Cuno.toml",
            &format!(
                "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\nhdr = \"{requirement}\"\n"
            ),
        )
    };

    // The newest release of the verified one's major version: not the
    // prerelease, not 2.0.0.
    let added = cuno(&p, &["add", "hdr"], None);
    assert_eq!(added.code, Some(0), "{}", added.stderr);
    let manifest = std::fs::read_to_string(p.path().join("app/Cuno.toml")).unwrap();
    assert!(manifest.contains("hdr = \"1.1.0\""), "{manifest}");
    locked(&p, "1.1.0");

    // With upstream gone, the lock is enough.
    std::fs::rename(&up, p.path().join("gone")).unwrap();
    let kept = cuno(&p, &["fetch"], None);
    assert_eq!(kept.code, Some(0), "{}", kept.stderr);
    std::fs::rename(p.path().join("gone"), &up).unwrap();

    // Not cached, the recorded release is fetched from its tag as written.
    std::fs::remove_dir_all(p.home().join("sources")).unwrap();
    let again = cuno(&p, &["fetch"], None);
    assert_eq!(again.code, Some(0), "{}", again.stderr);
    locked(&p, "1.1.0");

    // A recorded digest that is not the verified one.
    let lock = lock_text(&p);
    let other = "0".repeat(64);
    std::fs::write(
        p.path().join("app/Cuno.lock"),
        lock.replace(&digest("1.1.0"), &other),
    )
    .unwrap();
    let recorded = cuno(&p, &["fetch"], None);
    assert_eq!(recorded.code, Some(3), "{}", recorded.stderr);
    assert!(
        recorded.stderr.contains(&format!(
            "error: `hdr` v1.1.0 is recorded in Cuno.lock with sha256 {other}, but cuno verified it as {}",
            digest("1.1.0")
        )),
        "{}",
        recorded.stderr
    );
    std::fs::write(p.path().join("app/Cuno.lock"), lock).unwrap();

    // A requirement the lock does not meet chooses again, in any major
    // version it names.
    let p = requiring(p, "=1.0.0");
    let older = cuno(&p, &["fetch"], None);
    assert_eq!(older.code, Some(0), "{}", older.stderr);
    locked(&p, "1.0.0");
    let p = requiring(p, "2");
    let newer = cuno(&p, &["fetch"], None);
    assert_eq!(newer.code, Some(0), "{}", newer.stderr);
    locked(&p, "2.0.0");

    let missing = cuno(&p, &["add", "hdr@=9.0.0"], None);
    assert_eq!(missing.code, Some(3), "{}", missing.stderr);
    assert!(
        missing.stderr.contains(&format!(
            "error: `hdr` has no release matching =9.0.0 at {up_url}"
        )),
        "{}",
        missing.stderr
    );

    let p = requiring(p, "=1.1.0");
    let offline = cuno(&p, &["fetch", "--offline"], None);
    assert_eq!(offline.code, Some(3), "{}", offline.stderr);
    assert!(
        offline.stderr.contains(
            "error: `hdr` needs a version chosen from upstream, which --offline does not allow"
        ),
        "{}",
        offline.stderr
    );

    // The verified release is held to the recipe's digest on its first
    // fetch, nothing recorded yet.
    write_recipe(&up_url, &other);
    std::fs::remove_file(p.path().join("app/Cuno.lock")).unwrap();
    std::fs::remove_dir_all(p.home().join("sources")).unwrap();
    let replaced = cuno(&p, &["fetch"], None);
    assert_eq!(replaced.code, Some(3), "{}", replaced.stderr);
    assert!(
        replaced
            .stderr
            .contains("error: the source of `hdr` v1.1.0 from")
            && replaced
                .stderr
                .contains("does not match the recipe's sha256"),
        "{}",
        replaced.stderr
    );

    // A repository that cannot be listed says so, with git's output.
    let nowhere = support::file_url(&p.path().join("nowhere"));
    write_recipe(&nowhere, &digest("1.1.0"));
    let unlisted = cuno(&p, &["fetch"], None);
    assert_eq!(unlisted.code, Some(3), "{}", unlisted.stderr);
    assert!(
        unlisted.stderr.contains(&format!(
            "error: cannot list the releases of `hdr` at {nowhere}: "
        )),
        "{}",
        unlisted.stderr
    );
}

/// A recipe of listed sources (`build-system = "sources"`) is compiled by
/// cuno from those files alone, not its archive's `src/`, at the compiler's
/// default warnings; a feature adds its sources, its include directory and
/// the recipes it depends on, each resolved, locked and shown like any
/// dependency, though one's name ends another's; without the feature, none
/// of that is built. Its headers reach the dependent as system headers, and
/// `cuno tree` shows its features and license (`docs/en/specs/
/// dependencies.md`, "The index and recipes").
///
/// Mutations:
/// - compile the archive's `src/` instead of the list
/// - drop a feature's sources or its include
/// - leave its dependencies out of the written manifest, or tell them apart
///   by line text
/// - compile a feature's sources while it is off
/// - count the library as the user's own
/// - compile it with the package's warnings
/// - drop its license
///
/// Each of these makes this test fail.
#[test]
fn a_listed_recipe_is_compiled_from_its_sources_and_features() {
    let Some(&(name, compiler)) = COMPILERS
        .iter()
        .find(|&&(_, c)| require(c, Language::C, "x.c", "x.exe").is_some())
    else {
        return;
    };
    let header = |name: &'static str, value: u32| Source {
        name,
        version: "1.0.0",
        files: vec![(
            if name == "hdr" { "hdr.h" } else { "ahdr.h" },
            format!("#define {}_VALUE {value}\n", name.to_ascii_uppercase()),
        )],
    };
    let listed = Source {
        name: "lst",
        version: "1.0.0",
        files: vec![
            ("inc/lst.h", "int lst_core(void);\n".to_owned()),
            (
                "core/lst.c",
                "int lst_core(void) { return 3; }\n".to_owned(),
            ),
            ("extra/lst_extra.h", "int lst_extra(void);\n".to_owned()),
            (
                "extra/lst_extra.c",
                "#include <ahdr.h>\n#include <hdr.h>\n\
                 int lst_extra(void) { return AHDR_VALUE + HDR_VALUE; }\n"
                    .to_owned(),
            ),
            (
                "src/not_listed.c",
                "#error the archive's src/ is not what the recipe lists\n".to_owned(),
            ),
        ],
    };
    let setup = |dependency: &str, main: &str| {
        let p = Project::new()
            .file(
                "app/Cuno.toml",
                &format!(
                    "[package]\nname = \"app\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n[dependencies]\nlst = {dependency}\n"
                ),
            )
            .file("app/src/main.c", main);
        let mut recipes = Vec::new();
        for (dir, short) in [("hd", "hdr"), ("ah", "ahdr")] {
            let versions = pack(&p, &header(short, if short == "hdr" { 4 } else { 2 }), None);
            recipes.push((
                dir,
                format!("{short}.toml"),
                format!("name = \"{short}\"\nkind = \"header-only\"\ninclude = \".\"\n{versions}"),
            ));
        }
        let lst_versions = pack(&p, &listed, None);
        recipes.push((
            "ls",
            "lst.toml".to_owned(),
            format!(
                "name = \"lst\"\nkind = \"static\"\nbuild-system = \"sources\"\n\
                 sources = [\"core/lst.c\"]\ninclude = \"inc\"\nlicense = \"MIT\"\n\n\
                 [features.extra]\nsources = [\"extra/lst_extra.c\"]\ninclude = \"extra\"\n\
                 dependencies = {{ ahdr = \"1\", hdr = \"1\" }}\n{lst_versions}"
            ),
        ));
        for (dir, file, text) in recipes {
            let dir = p.path().join("idx").join(dir);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join(file), text).unwrap();
        }
        set_index(&p);
        p
    };

    let p = setup(
        "{ version = \"1\", features = [\"extra\"] }",
        "#include <stdio.h>\n#include <lst.h>\n#include <lst_extra.h>\n\n\
         int main(void) {\n    printf(\"%d\\n\", lst_core() + lst_extra());\n    return 0;\n}\n",
    );
    let built = cuno(&p, &["build", "-v", "--compiler", name], None);
    assert_eq!(built.code, Some(0), "{name}: {}", built.stderr);
    // The library's own compiles, at the compiler's default warnings.
    let own: Vec<&str> = (built.stdout.lines().chain(built.stderr.lines()))
        .filter(|l| l.contains("lst.c") || l.contains("lst_extra.c"))
        .collect();
    assert!(!own.is_empty(), "{name}: {}", built.stderr);
    for line in &own {
        assert!(
            !line.contains("/W4") && !line.contains("-Wall"),
            "{name}: {line}"
        );
    }
    let ran = cuno(&p, &["run", "--compiler", name], None);
    assert_eq!(ran.code, Some(0), "{name}: {}", ran.stderr);
    assert_eq!(ran.stdout.trim(), "9", "{name}");
    let lock = std::fs::read_to_string(p.path().join("app/Cuno.lock")).unwrap();
    assert!(lock.contains("name = \"hdr\""), "{lock}");
    assert!(lock.contains("name = \"ahdr\""), "{lock}");
    // The dependent's compile takes its headers as system headers.
    let flag = if matches!(compiler, Compiler::Msvc | Compiler::ClangCl) {
        "/external:I"
    } else {
        "-isystem"
    };
    let commands = std::fs::read_to_string(p.path().join("app/compile_commands.json")).unwrap();
    let inc = Path::new("lst-1.0.0").join("inc").display().to_string();
    let entries: serde_json::Value = serde_json::from_str(&commands).unwrap();
    let args: Vec<String> = entries[0]["arguments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a.as_str().unwrap().to_owned())
        .collect();
    let system: Vec<&String> = args
        .iter()
        .enumerate()
        .filter_map(|(i, a)| {
            if a == flag {
                args.get(i + 1)
            } else {
                a.strip_prefix(flag).map(|_| a)
            }
        })
        .collect();
    assert!(system.iter().any(|d| d.contains(&inc)), "{name}: {args:?}");
    let tree = cuno(&p, &["tree"], None);
    assert!(
        tree.stdout
            .lines()
            .any(|l| l.contains("lst v1.0.0 (index) [extra]") && l.trim_end().ends_with("MIT")),
        "{}",
        tree.stdout
    );
    assert!(
        tree.stdout.contains("hdr v1.0.0 (index)"),
        "{}",
        tree.stdout
    );

    // Off, the feature's source is not compiled: it would not find hdr.h.
    let p = setup(
        "\"1\"",
        "#include <stdio.h>\n#include <lst.h>\n\n\
         int main(void) {\n    printf(\"%d\\n\", lst_core());\n    return 0;\n}\n",
    );
    let ran = cuno(&p, &["run", "--compiler", name], None);
    assert_eq!(ran.code, Some(0), "{name}: {}", ran.stderr);
    assert_eq!(ran.stdout.trim(), "3", "{name}");
    let lock = std::fs::read_to_string(p.path().join("app/Cuno.lock")).unwrap();
    assert!(!lock.contains("name = \"hdr\""), "{lock}");
}

/// A feature of a listed library that a dependent reached later asks for
/// is built in, though an earlier one asked for none: the library is
/// built once with every feature asked of it (`docs/en/specs/
/// dependencies.md`, "features (conditional features)").
///
/// Mutation: read the features a listed library was built with as none,
/// or leave the features gathered across the graph off it; this test
/// fails.
#[test]
fn a_listed_feature_a_later_dependent_asks_for_is_built_in() {
    let Some(&(name, _)) = COMPILERS
        .iter()
        .find(|&&(_, c)| require(c, Language::C, "x.c", "x.exe").is_some())
    else {
        return;
    };
    let p = Project::new()
        .file(
            "app/Cuno.toml",
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n\
             [dependencies]\nlst = \"1\"\nmid = { path = \"../mid\" }\n",
        )
        .file(
            "app/src/main.c",
            "#include <stdio.h>\n#include <lst.h>\n#include <mid.h>\n\n\
             int main(void) {\n    printf(\"%d\\n\", lst_core() + mid());\n    return 0;\n}\n",
        )
        .file(
            "mid/Cuno.toml",
            "[package]\nname = \"mid\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n[lib]\n\n\
             [dependencies]\nlst = { version = \"1\", features = [\"extra\"] }\n",
        )
        .file("mid/include/mid.h", "int mid(void);\n")
        .file(
            "mid/src/mid.c",
            "#include <lst_extra.h>\n#include <mid.h>\nint mid(void) { return lst_extra(); }\n",
        );
    let source = Source {
        name: "lst",
        version: "1.0.0",
        files: vec![
            ("lst.h", "int lst_core(void);\n".to_owned()),
            ("lst.c", "int lst_core(void) { return 3; }\n".to_owned()),
            ("extra/lst_extra.h", "int lst_extra(void);\n".to_owned()),
            (
                "extra/lst_extra.c",
                "int lst_extra(void) { return 4; }\n".to_owned(),
            ),
        ],
    };
    let versions = pack(&p, &source, None);
    let dir = p.path().join("idx/ls");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("lst.toml"),
        format!(
            "name = \"lst\"\nkind = \"static\"\nbuild-system = \"sources\"\n\
             sources = [\"lst.c\"]\ninclude = \".\"\n\n\
             [features.extra]\nsources = [\"extra/lst_extra.c\"]\ninclude = \"extra\"\n{versions}"
        ),
    )
    .unwrap();
    set_index(&p);
    let ran = cuno(&p, &["run", "--compiler", name], None);
    assert_eq!(ran.code, Some(0), "{name}: {}", ran.stderr);
    assert_eq!(ran.stdout.trim(), "7", "{name}");
    let tree = cuno(&p, &["tree"], None);
    assert!(
        tree.stdout.contains("lst v1.0.0 (index) [extra]"),
        "{}",
        tree.stdout
    );
}

/// A listed recipe's `[platform.<OS>]` libraries reach the dependent's
/// link on that OS, and a feature's dependency on an installed library is
/// used as installed (`system = true`), its headers reaching the
/// library's compile (`docs/en/specs/dependencies.md`, "The index and
/// recipes").
///
/// Mutation: leave the platform links off the library, or write the
/// feature's installed dependency as one to build; this test fails.
#[test]
fn a_listed_recipe_links_its_os_libraries_and_uses_an_installed_one() {
    let Some(&(name, _)) = COMPILERS
        .iter()
        .find(|&&(_, c)| require(c, Language::C, "x.c", "x.exe").is_some())
    else {
        return;
    };
    let p = Project::new()
        .file(
            "app/Cuno.toml",
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n\
             [dependencies]\nlst = { version = \"1\", features = [\"sdk\"] }\n",
        )
        .file(
            "app/src/main.c",
            "#include <stdio.h>\n#include <lst.h>\n\n\
             int main(void) {\n    printf(\"%d\\n\", lst());\n    return 0;\n}\n",
        );
    let source = Source {
        name: "lst",
        version: "1.0.0",
        files: vec![
            ("lst.h", "int lst(void);\n".to_owned()),
            (
                "lst.c",
                "#include <fake.h>\nint lst(void) { return FAKE_VALUE; }\n".to_owned(),
            ),
        ],
    };
    let versions = pack(&p, &source, None);
    let write = |platform: &str| {
        for (dir, file, text) in [
            (
                "ls",
                "lst.toml",
                format!(
                    "name = \"lst\"\nkind = \"static\"\nbuild-system = \"sources\"\n\
                     sources = [\"lst.c\"]\ninclude = \".\"\n\n\
                     [features.sdk]\ndependencies = {{ fake = {{ version = \"1\", system = true }} }}\n\
                     {platform}{versions}"
                ),
            ),
            (
                "fa",
                "fake.toml",
                format!(
                    "name = \"fake\"\nkind = \"shared\"\nbuild-system = \"cmake\"\nlinks = [\"{SYSTEM_LINK}\"]\n\n\
                     [system]\nenv = \"FAKE_SDK\"\ninclude = \"Include\"\nlib = \"Lib\"\nversion = \"directory\"\n"
                ),
            ),
        ] {
            let dir = p.path().join("idx").join(dir);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join(file), text).unwrap();
        }
    };
    let sdk = p.path().join("sdk").join("1.2.3");
    std::fs::create_dir_all(sdk.join("Include")).unwrap();
    std::fs::create_dir_all(sdk.join("Lib")).unwrap();
    std::fs::write(sdk.join("Include/fake.h"), "#define FAKE_VALUE 5\n").unwrap();
    let sdk = sdk.display().to_string();
    set_index(&p);
    let run = |p: &Project| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_cuno"));
        cmd.args(["run", "--compiler", name])
            .current_dir(p.path().join("app"));
        p.run_command_with(cmd, &[("FAKE_SDK", sdk.as_str())])
    };

    write("");
    let ran = run(&p);
    assert_eq!(ran.code, Some(0), "{name}: {}", ran.stderr);
    assert_eq!(ran.stdout.trim(), "5", "{name}");
    let lock = std::fs::read_to_string(p.path().join("app/Cuno.lock")).unwrap();
    assert!(
        lock.contains("name = \"fake\"\nversion = \"1.2.3\"\nsystem = true\n"),
        "{lock}"
    );

    write(&format!(
        "\n[platform.{HOST_OS}]\nlinks = [\"{SYSTEM_LINK}\", \"cuno_no_such_library\"]\n"
    ));
    let ran = run(&p);
    assert_ne!(ran.code, Some(0), "{name}: {}", ran.stderr);
    assert!(
        ran.stderr.contains("cuno_no_such_library"),
        "{name}: {}",
        ran.stderr
    );
}

/// A source a recipe lists that its archive lacks stops the build before
/// anything is compiled, naming the library, its version and the file,
/// and so does an include directory it lacks
/// (`docs/en/specs/dependencies.md`, "The index and recipes").
///
/// Mutation: skip either check, so that the compiler fails later naming
/// no recipe; this test fails.
#[test]
fn a_listed_source_the_archive_lacks_is_an_error() {
    let p = Project::new()
        .file(
            "app/Cuno.toml",
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n[dependencies]\nlst = \"1\"\n",
        )
        .file("app/src/main.c", "int main(void) { return 0; }\n");
    let source = Source {
        name: "lst",
        version: "1.0.0",
        files: vec![("lst.c", "int lst(void) { return 1; }\n".to_owned())],
    };
    let versions = pack(&p, &source, None);
    let dir = p.path().join("idx/ls");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("lst.toml"),
        format!(
            "name = \"lst\"\nkind = \"static\"\nbuild-system = \"sources\"\n\
             sources = [\"lst.c\", \"gone/missing.c\"]\ninclude = \".\"\n{versions}"
        ),
    )
    .unwrap();
    set_index(&p);
    let built = cuno(&p, &["build"], None);
    assert_eq!(built.code, Some(3), "{}", built.stderr);
    assert!(
        built.stderr.contains(
            "error: the source of `lst` v1.0.0 has no file gone/missing.c, which its recipe lists in sources"
        ),
        "{}",
        built.stderr
    );
    std::fs::write(
        dir.join("lst.toml"),
        format!(
            "name = \"lst\"\nkind = \"static\"\nbuild-system = \"sources\"\n\
             sources = [\"lst.c\"]\ninclude = \"nope\"\n{versions}"
        ),
    )
    .unwrap();
    let built = cuno(&p, &["build"], None);
    assert_eq!(built.code, Some(3), "{}", built.stderr);
    assert!(
        built.stderr.contains(
            "error: the source of `lst` v1.0.0 has no directory nope, which its recipe names as include"
        ),
        "{}",
        built.stderr
    );
}

/// What goes wrong with a dependency a feature brings is shown at the
/// entry in the user's `Cuno.toml` that turned the feature on, not in the
/// manifest cuno writes for the library, which is on no disk
/// (`docs/en/specs/dependencies.md`, "The index and recipes").
///
/// Mutation: keep the written manifest's locations; this test fails.
#[test]
fn a_feature_dependency_is_shown_at_the_entry_turning_it_on() {
    let p = Project::new()
        .file(
            "app/Cuno.toml",
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n\
             [dependencies]\nlst = { version = \"1\", features = [\"f\"] }\n",
        )
        .file("app/src/main.c", "int main(void) { return 0; }\n");
    let source = Source {
        name: "lst",
        version: "1.0.0",
        files: vec![("lst.c", "int lst(void) { return 1; }\n".to_owned())],
    };
    let versions = pack(&p, &source, None);
    let dir = p.path().join("idx/ls");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("lst.toml"),
        format!(
            "name = \"lst\"\nkind = \"static\"\nbuild-system = \"sources\"\n\
             sources = [\"lst.c\"]\ninclude = \".\"\n\n\
             [features.f]\ndependencies = {{ nothere = \"1\" }}\n{versions}"
        ),
    )
    .unwrap();
    set_index(&p);
    let built = cuno(&p, &["build"], None);
    assert_eq!(built.code, Some(3), "{}", built.stderr);
    assert!(
        built
            .stderr
            .contains("the recipe index has no recipe for `nothere`"),
        "{}",
        built.stderr
    );
    assert!(
        built.stderr.contains("--> Cuno.toml:7:1"),
        "{}",
        built.stderr
    );
}

/// An archive holding symbolic links is extracted on Windows without them,
/// which Windows' `tar` cannot create, however many there are, and the
/// library in it builds (`docs/en/specs/dependencies.md`, "Fetching and
/// the cache").
///
/// Mutation: extract the links too on Windows, pass each on the command
/// line, or leave the list of them behind; this test fails.
#[test]
fn an_archive_holding_links_is_used_without_them() {
    use support::archive::{TarEntry, tar_gz_of};
    let Some(&(name, _)) = COMPILERS
        .iter()
        .find(|&&(_, c)| require(c, Language::C, "x.c", "x.exe").is_some())
    else {
        return;
    };
    let p = Project::new()
        .file(
            "app/Cuno.toml",
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n[dependencies]\nlst = \"1\"\n",
        )
        .file(
            "app/src/main.c",
            "#include <stdio.h>\n#include <lst.h>\n\n\
             int main(void) {\n    printf(\"%d\\n\", lst());\n    return 0;\n}\n",
        );
    let write = |links: &[String]| {
        let archive = p.path().join("lst-1.0.0.tar.gz");
        let mut entries = vec![
            TarEntry::File("lst-1.0.0/lst.h", b"int lst(void);\n"),
            TarEntry::File("lst-1.0.0/lst.c", b"int lst(void) { return 8; }\n"),
            TarEntry::File("lst-1.0.0/old/Makefile.dev", b"all:\n"),
        ];
        entries.extend(links.iter().map(|l| TarEntry::Link(l, "Makefile.dev")));
        std::fs::write(&archive, tar_gz_of(&entries)).unwrap();
        let dir = p.path().join("idx/ls");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("lst.toml"),
            format!(
                "name = \"lst\"\nkind = \"static\"\nbuild-system = \"sources\"\n\
                 sources = [\"lst.c\"]\ninclude = \".\"\n\n\
                 [[version]]\nversion = \"1.0.0\"\nurl = \"{}\"\nsha256 = \"{}\"\n",
                support::file_url(&archive),
                sha256(&archive)
            ),
        )
        .unwrap();
    };
    set_index(&p);
    // Enough, with long names, to pass Windows' command line of 32767.
    let many: Vec<String> = (0..600)
        .map(|i| format!("lst-1.0.0/old/{i:04}_{}", "n".repeat(60)))
        .collect();
    write(&many);
    let ran = cuno(&p, &["run", "--compiler", name], None);
    assert_eq!(ran.code, Some(0), "{name}: {}", ran.stderr);
    assert_eq!(ran.stdout.trim(), "8", "{name}");
    // The list of links left out is not left behind.
    let leftover: Vec<_> = std::fs::read_dir(p.home().join("sources/url"))
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .filter(|n| n.to_string_lossy().ends_with(".links"))
        .collect();
    assert!(leftover.is_empty(), "{leftover:?}");
}

/// A listed recipe's `defines` reach its own compiles and no dependent's:
/// its source stops without the definition, the dependent's with it
/// (`docs/en/specs/dependencies.md`, "The index and recipes").
///
/// Mutation: leave the definitions off the library, or give them to its
/// dependents; this test fails.
#[test]
fn a_listed_recipe_defines_reach_only_its_own_compiles() {
    let Some(&(name, _)) = COMPILERS
        .iter()
        .find(|&&(_, c)| require(c, Language::C, "x.c", "x.exe").is_some())
    else {
        return;
    };
    let p = Project::new()
        .file(
            "app/Cuno.toml",
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n[dependencies]\nlst = \"1\"\n",
        )
        .file(
            "app/src/main.c",
            "#include <stdio.h>\n#include <lst.h>\n#ifdef LST_OWN\n#error the library's definition reached its dependent\n#endif\n\n\
             int main(void) {\n    printf(\"%d\\n\", lst());\n    return 0;\n}\n",
        );
    let source = Source {
        name: "lst",
        version: "1.0.0",
        files: vec![
            ("lst.h", "int lst(void);\n".to_owned()),
            (
                "lst.c",
                "#ifndef LST_OWN\n#error the library is compiled without its definition\n#endif\n\
                 int lst(void) { return LST_VALUE; }\n"
                    .to_owned(),
            ),
        ],
    };
    let versions = pack(&p, &source, None);
    let dir = p.path().join("idx/ls");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("lst.toml"),
        format!(
            "name = \"lst\"\nkind = \"static\"\nbuild-system = \"sources\"\n\
             sources = [\"lst.c\"]\ninclude = \".\"\ndefines = [\"LST_OWN\", \"LST_VALUE=6\"]\n{versions}"
        ),
    )
    .unwrap();
    set_index(&p);
    let ran = cuno(&p, &["run", "--compiler", name], None);
    assert_eq!(ran.code, Some(0), "{name}: {}", ran.stderr);
    assert_eq!(ran.stdout.trim(), "6", "{name}");
}

/// `strict`, a shared C library whose own link refuses undefined symbols
/// (`-Wl,--no-undefined`, as SDL3's does), which runs a helper program of
/// its own while it builds, and which overflows a heap buffer
/// (`strict_poke`) and a signed integer (`strict_add`).
#[cfg(target_os = "linux")]
fn strict() -> Source<'static> {
    Source {
        name: "strict",
        version: "1.0.0",
        files: vec![
            (
                "CMakeLists.txt",
                "cmake_minimum_required(VERSION 3.15)\nproject(strict C)\n\
                 add_executable(gen gen.c)\n\
                 add_custom_command(OUTPUT gen.h COMMAND gen ${CMAKE_CURRENT_BINARY_DIR}/gen.h DEPENDS gen)\n\
                 add_library(strict SHARED strict.c gen.h)\n\
                 target_include_directories(strict PRIVATE ${CMAKE_CURRENT_BINARY_DIR})\n\
                 target_link_options(strict PRIVATE -Wl,--no-undefined)\n\
                 install(TARGETS strict LIBRARY DESTINATION lib)\n\
                 install(FILES strict.h DESTINATION include)\n"
                    .to_owned(),
            ),
            (
                "gen.c",
                "#include <stdio.h>\nint main(int argc, char **argv) {\n\
                 FILE *f = argc > 1 ? fopen(argv[1], \"w\") : 0;\n\
                 if (!f) return 1;\n\
                 fputs(\"#define STRICT_SIZE 8\\n\", f);\n\
                 return fclose(f);\n}\n"
                    .to_owned(),
            ),
            (
                "strict.h",
                "#pragma once\n__attribute__((visibility(\"default\"))) int strict_poke(int i);\n\
                 __attribute__((visibility(\"default\"))) int strict_add(int a, int b);\n"
                    .to_owned(),
            ),
            (
                "strict.c",
                "#include \"strict.h\"\n#include \"gen.h\"\n#include <stdlib.h>\n\
                 int strict_poke(int i) {\n\
                 volatile int n = i;\n\
                 char *p = (char *)malloc(STRICT_SIZE);\n\
                 int r;\n\
                 p[n] = 1;\n\
                 r = p[0];\n\
                 free(p);\n\
                 return r;\n}\n\
                 int strict_add(int a, int b) { return a + b; }\n"
                    .to_owned(),
            ),
        ],
    }
}

/// A clang here whose shared sanitizer runtime honours a program's own
/// options, the newest first: its runtime lists a relocation for
/// `__asan_default_options` (Ubuntu's clang 18's does not).
#[cfg(target_os = "linux")]
fn clang_with_a_shared_runtime() -> Option<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir("/usr/lib")
        .ok()?
        .filter_map(Result::ok)
        .filter(|e| e.file_name().to_string_lossy().starts_with("llvm-"))
        .map(|e| e.path().join("bin/clang"))
        .filter(|clang| clang.is_file())
        .collect();
    found.sort();
    found.into_iter().rev().find(|clang| {
        let dir = Command::new(clang).arg("-print-runtime-dir").output().ok();
        let dir = dir.map(|o| PathBuf::from(String::from_utf8_lossy(&o.stdout).trim()));
        dir.map(|d| d.join("libclang_rt.asan-x86_64.so"))
            .and_then(|so| Command::new("readelf").arg("-rW").arg(so).output().ok())
            .is_some_and(|o| String::from_utf8_lossy(&o.stdout).contains("__asan_default_options"))
    })
}

/// On Linux, a clang whose shared sanitizer runtime honours a program's
/// own options builds a shared recipe whose own link refuses undefined
/// symbols, under AddressSanitizer and UndefinedBehaviorSanitizer, by
/// linking every link to the shared runtime with its directory in
/// RUNPATH: the recipe and its helper program link and run, an error
/// inside the library is reported through `cuno run`, and the program
/// run directly finds the runtime too (`docs/en/specs/build.md`,
/// "Sanitizers"). Skipped where no such clang is installed (Ubuntu 24.04's
/// clang 18 links the static runtime).
///
/// Mutations:
/// - give the recipe's link no `-shared-libsan` (its `--no-undefined`
///   link fails);
/// - write no RUNPATH (the helper program, then the program, does not
///   start).
///
/// Each makes this test fail.
#[cfg(target_os = "linux")]
#[test]
fn a_recipe_that_refuses_undefined_symbols_links_under_clang_s_sanitizers() {
    let Some(clang) = clang_with_a_shared_runtime() else {
        return;
    };
    let p = Project::new()
        .file(
            "app/Cuno.toml",
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n\
             [dependencies]\nstrict = \"1\"\n\n\
             [profile.asan]\ninherits = \"dev\"\nsanitize = [\"address\"]\n\n\
             [profile.ub]\ninherits = \"dev\"\nsanitize = [\"undefined\"]\n",
        )
        .file(
            "app/.cuno/config.toml",
            &format!("[toolchain.paths]\nclang = \"{}\"\n", clang.display()),
        )
        .file(
            "app/src/main.c",
            "#include <limits.h>\n#include <stdio.h>\n#include <string.h>\n#include <strict.h>\n\
             int main(int argc, char **argv) {\n\
             if (argc > 1 && strcmp(argv[1], \"poke\") == 0) return strict_poke(8);\n\
             if (argc > 1 && strcmp(argv[1], \"add\") == 0) printf(\"%d\\n\", strict_add(INT_MAX, 1));\n\
             else printf(\"%d\\n\", strict_add(2, 3));\n\
             return 0;\n}\n",
        );
    let version = pack(&p, &strict(), None);
    recipe(&p, "strict", "shared", "", &version);
    set_index(&p);
    let Some(path) = tools(&p) else {
        return;
    };
    let run = cuno(
        &p,
        &["run", "--compiler", "clang", "--profile", "asan"],
        Some(&path),
    );
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(run.stdout.trim(), "5");
    let poke = cuno(
        &p,
        &[
            "run",
            "--compiler",
            "clang",
            "--profile",
            "asan",
            "--",
            "poke",
        ],
        Some(&path),
    );
    assert!(
        poke.code != Some(0)
            && poke
                .stderr
                .contains("ERROR: AddressSanitizer: heap-buffer-overflow")
            && poke.stderr.contains("strict.c"),
        "{}",
        poke.stderr
    );
    // Run directly, without `cuno run`: RUNPATH finds the runtime.
    let direct = p.run(p.path().join("app/target/asan/app"), &["poke"]);
    assert!(
        direct
            .stderr
            .contains("ERROR: AddressSanitizer: heap-buffer-overflow"),
        "{:?}: {}",
        direct.code,
        direct.stderr
    );
    let add = cuno(
        &p,
        &["run", "--compiler", "clang", "--profile", "ub", "--", "add"],
        Some(&path),
    );
    assert!(
        add.stderr.contains("strict.c") && add.stderr.contains("signed integer overflow"),
        "{:?}: {}",
        add.code,
        add.stderr
    );
}
