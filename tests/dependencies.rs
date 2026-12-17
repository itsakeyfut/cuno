//! Path dependencies through the `cuno` command, on every compiler here: a
//! package uses a static library that uses a shared one, and a header-only
//! one; it builds, runs and is relinked when a dependency changes, a package
//! of C uses a static library of C++, a package inside its own dependency
//! builds, and a package with a shared dependency runs its tests. The
//! errors and warnings of a graph reach the user. See
//! docs/en/specs/dependencies.md, "Building together with dependencies".

mod support;

use std::process::Command;

use support::compilers::{Compiler, Language, require};
use support::{Project, Run, assert_compiled_with};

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

/// The compiler the tests that build with one use: MSVC on Windows, GCC
/// on Linux and Apple Clang on macOS.
#[cfg(windows)]
const COMPILER: (&str, Compiler) = ("msvc", Compiler::Msvc);
#[cfg(target_os = "linux")]
const COMPILER: (&str, Compiler) = ("gcc", Compiler::Gcc);
#[cfg(target_os = "macos")]
const COMPILER: (&str, Compiler) = ("apple-clang", Compiler::AppleClang);

/// Where the packages sit in the project: a directory whose name is not
/// ASCII, which GCC's tools cannot open from an absolute path.
const DIR: &str = "日本 語";

/// A library of the system that `geo` names in its `links` and the
/// compiler does not link unasked: its name, what includes it, and a call
/// into it that is true.
#[cfg(windows)]
const SYSTEM_LIB: (&str, &str, &str) = (
    "shlwapi",
    "#include <windows.h>\n#include <shlwapi.h>\n",
    "PathIsRelativeA(\"a\")",
);
#[cfg(target_os = "linux")]
const SYSTEM_LIB: (&str, &str, &str) = (
    "crypt",
    "#include <crypt.h>\n",
    "crypt(\"a\", \"ab\") != nullptr",
);
/// macOS's zlib, in the SDK, which the driver does not link unasked.
#[cfg(target_os = "macos")]
const SYSTEM_LIB: (&str, &str, &str) = ("z", "#include <zlib.h>\n", "zlibVersion() != nullptr");

/// `base` (shared) has an executable no build may make. `geo` (static, C++,
/// linking `shlwapi`) uses it and has a C function; `hdr` is header-only.
/// `app` prints `hdr::twice(geo::add(1, 2))`, where `geo::add` is ten times
/// `base::add`; `capp`, of C, prints the length `geo_len` counts in C++;
/// `base/examples/demo`, inside `base`, prints `base::add(2, 2)`.
fn graph() -> Project {
    let files: &[(&str, &str)] = &[
        (
            "base/Cuno.toml",
            "[package]\nname = \"base\"\nversion = \"0.1.0\"\n\n[lib]\nkind = \"shared\"\n",
        ),
        (
            "base/include/base/base.h",
            "#pragma once\n\nnamespace base {\n\nBASE_API int add(int a, int b);\n\n} // namespace base\n",
        ),
        (
            "base/src/base.cpp",
            "#include <base/base.h>\n\nnamespace base {\n\nint add(int a, int b) { return a + b; }\n\n} // namespace base\n",
        ),
        // Links only if a dependency's executables were built.
        (
            "base/src/bin/broken.cpp",
            "int missing();\nint main() { return missing(); }\n",
        ),
        (
            "base/examples/demo/Cuno.toml",
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n\n[dependencies]\nbase = { path = \"../..\" }\n",
        ),
        (
            "base/examples/demo/src/main.cpp",
            "#include <cstdio>\n\n#include <base/base.h>\n\nint main() { std::printf(\"%d\\n\", base::add(2, 2)); }\n",
        ),
        (
            "geo/Cuno.toml",
            &format!(
                "[package]\nname = \"geo\"\nversion = \"0.1.0\"\n\n[lib]\n\n[build]\nlinks = [\"{}\"]\n\n[dependencies]\nbase = {{ path = \"../base\" }}\n",
                SYSTEM_LIB.0
            ),
        ),
        (
            "geo/include/geo/geo.h",
            "#pragma once\n\nnamespace geo {\n\nGEO_API int add(int a, int b);\n\n} // namespace geo\n",
        ),
        (
            "geo/include/geo/c.h",
            "#pragma once\n\n#ifdef __cplusplus\nextern \"C\"\n#endif\n    GEO_API int\n    geo_len(void);\n",
        ),
        (
            "geo/src/geo.cpp",
            &format!(
                "#include <string>\n\n{}\n#include <base/base.h>\n#include <geo/c.h>\n#include <geo/geo.h>\n\nnamespace geo {{\n\nint add(int a, int b) {{ return base::add(a, b) * ({} ? 10 : 0); }}\n\n}} // namespace geo\n\nint geo_len(void) {{ return static_cast<int>(std::string(10, 'x').size()); }}\n",
                SYSTEM_LIB.1, SYSTEM_LIB.2
            ),
        ),
        (
            "geo/tests/geo.cpp",
            "#include <cstdlib>\n#include <cstring>\n\n#include <cuno/test.h>\n\n#include <geo/geo.h>\n\ncuno_test(\"add_reaches_base\") { cuno_check_eq(geo::add(2, 3), 600); }\n\ncuno_test(\"path_is_kept\") {\n    const char *path = std::getenv(\"PATH\");\n    cuno_check(path != nullptr && std::strstr(path, \"cuno-path-marker\") != nullptr);\n}\n",
        ),
        (
            "hdr/Cuno.toml",
            "[package]\nname = \"hdr\"\nversion = \"0.1.0\"\n\n[lib]\nkind = \"header-only\"\n",
        ),
        (
            "hdr/include/hdr/hdr.h",
            "#pragma once\n\nnamespace hdr {\n\ninline int twice(int a) { return a * 2; }\n\n} // namespace hdr\n",
        ),
        (
            "app/Cuno.toml",
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\ngeo = { path = \"../geo\" }\nhdr = { path = \"../hdr\" }\n",
        ),
        (
            "app/src/main.cpp",
            "#include <cstdio>\n\n#include <geo/geo.h>\n#include <hdr/hdr.h>\n\nint main() { std::printf(\"%d\\n\", hdr::twice(geo::add(1, 2))); }\n",
        ),
        (
            "capp/Cuno.toml",
            "[package]\nname = \"capp\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n[dependencies]\ngeo = { path = \"../geo\" }\n",
        ),
        (
            "capp/src/main.c",
            "#include <stdio.h>\n\n#include <geo/c.h>\n\nint main(void) {\n    printf(\"%d\\n\", geo_len());\n    return 0;\n}\n",
        ),
    ];
    files.iter().fold(Project::new(), |p, (path, text)| {
        p.file(&format!("{DIR}/{path}"), text)
    })
}

/// How `base`, a shared library, is marked for `app` in
/// compile_commands.json: imported on Windows, visible on Linux
/// (`docs/en/specs/project-layout.md`, "Libraries").
#[cfg(windows)]
const SHARED_API: &str = "BASE_API=__declspec(dllimport)\"";
#[cfg(not(windows))]
const SHARED_API: &str = "BASE_API=__attribute__((visibility(\\\"default\\\")))\"";

/// cuno with `args`, in the package `dir` of `p`, with `vars` set.
fn cuno_in(p: &Project, dir: &str, args: &[&str], vars: &[(&str, &str)]) -> Run {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_cuno"));
    cmd.args(args).current_dir(p.path().join(DIR).join(dir));
    p.run_command_with(cmd, vars)
}

/// What `cuno run` in `dir` prints, having succeeded.
#[track_caller]
fn runs(p: &Project, dir: &str, name: &str) -> String {
    let run = cuno_in(p, dir, &["-q", "run", "--compiler", name], &[]);
    assert_eq!(run.code, Some(0), "{name} in {dir}: {}", run.stderr);
    run.stdout.trim().to_owned()
}

/// Rewrites `path` in `p`'s packages.
fn write(p: &Project, path: &str, text: &str) {
    std::fs::write(p.path().join(DIR).join(path), text).unwrap();
}

support::per_compiler! {
    /// A package with a static dependency that uses a shared one, and a
    /// header-only one, checks without building them, builds and runs;
    /// changing either dependency's source relinks it; a package of C links
    /// a static library of C++; a package inside its dependency builds; a
    /// package with a shared dependency runs its tests, with the user's
    /// `PATH` kept; compile_commands.json gives each dependency its macro.
    ///
    /// Mutations:
    /// - leave a dependency's public headers off the include path
    /// - give a shared dependency an empty `<NAME>_API`
    /// - give a static or header-only dependency `dllimport`
    /// - link the dependencies in the other order (GCC)
    /// - leave the libraries or a dependency's `links` out of the link
    /// - leave the links unwaited
    /// - build a dependency's executables, or build them for `cuno check`
    /// - link a package of C with a C++ library by `gcc` (GCC)
    /// - write a dependency's paths from its own directory (GCC)
    /// - leave the DLLs' directory or the user's own `PATH` off the tests'
    ///   `PATH`
    ///
    /// Each of these makes this test fail.
    dependencies_build_together = together,
    [#[cfg(windows)] msvc = Msvc, clang = Clang, #[cfg(windows)] clang_cl = ClangCl, #[cfg(not(target_os = "macos"))] gcc = Gcc, #[cfg(target_os = "macos")] apple_clang = AppleClang]
}

/// [`dependencies_build_together`] on one compiler, when it is here.
fn together(name: &str, compiler: Compiler) {
    if require(compiler, Language::C, "x.c", "x.exe").is_none() {
        return;
    }
    let p = graph();
    let check = cuno_in(&p, "app", &["-q", "check", "--compiler", name], &[]);
    assert_eq!(check.code, Some(0), "{name}: {}", check.stderr);
    assert!(
        !p.path().join(DIR).join("app/target/debug/lib").exists(),
        "{name}: cuno check built a dependency"
    );

    assert_eq!(runs(&p, "app", name), "60", "{name}");
    assert_compiled_with(&p.path().join(DIR).join("app"), compiler, name);
    let commands =
        std::fs::read_to_string(p.path().join(DIR).join("app/compile_commands.json")).unwrap();
    for define in [SHARED_API, "GEO_API=\"", "HDR_API=\""] {
        assert!(commands.contains(define), "{name}: {define} in {commands}");
    }

    // The shared dependency changes, then the static one.
    write(
        &p,
        "base/src/base.cpp",
        "#include <base/base.h>\n\nnamespace base {\n\nint add(int a, int b) { return a + b + 1; }\n\n} // namespace base\n",
    );
    assert_eq!(runs(&p, "app", name), "80", "{name}");
    let geo = std::fs::read_to_string(p.path().join(DIR).join("geo/src/geo.cpp")).unwrap();
    write(&p, "geo/src/geo.cpp", &geo.replace("? 10 :", "? 100 :"));
    assert_eq!(runs(&p, "app", name), "800", "{name}");

    assert_eq!(runs(&p, "capp", name), "10", "{name}");
    assert_eq!(runs(&p, "base/examples/demo", name), "5", "{name}");

    // geo's tests find base's library, and the PATH they were given.
    let separator = if cfg!(windows) { ';' } else { ':' };
    let path = format!(
        "{}{separator}{}",
        p.path().join("cuno-path-marker").display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let test = cuno_in(
        &p,
        "geo",
        &["-q", "test", "--compiler", name],
        &[("PATH", &path)],
    );
    assert_eq!(test.code, Some(0), "{name}: {}", test.stderr);
    for passed in ["add_reaches_base ... ok", "path_is_kept ... ok"] {
        assert!(test.stderr.contains(passed), "{name}: {}", test.stderr);
    }
}

/// Each package gets its own `Compiling` line before its first step, a
/// dependency's naming its source as `cuno tree` does, dependencies first
/// with one job;
/// a package with nothing to run gets none, and what an up-to-date step of
/// a package printed last time comes under that package's line
/// (commands.md, "`cuno build` / `cuno check`").
///
/// Mutations:
/// - print only the project's line
/// - give an up-to-date dependency a line
/// - drop a dependency's source
/// - print a replayed warning as soon as any package's line is out
///
/// Each of these makes this test fail.
#[test]
fn each_compiled_package_has_its_own_line() {
    let Some(&(name, _)) = COMPILERS
        .iter()
        .find(|(_, c)| require(*c, Language::C, "x.c", "x.exe").is_some())
    else {
        return;
    };
    // `app` warns of a variable it does not use, every compile.
    let main = |n: u32| {
        format!(
            "#include <lib/lib.h>\nint main(void) {{ int unused; return twice({n}) - {}; }}\n",
            2 * n
        )
    };
    let p = Project::new()
        .file(
            "lib/Cuno.toml",
            "[package]\nname = \"lib\"\nversion = \"0.2.0\"\n\n[lib]\nkind = \"static\"\n",
        )
        .file("lib/include/lib/lib.h", "#pragma once\nint twice(int x);\n")
        .file("lib/src/lib.c", "int twice(int x) { return 2 * x; }\n")
        .file(
            "app/Cuno.toml",
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n\
             [dependencies]\nlib = { path = \"../lib\" }\n",
        )
        .file("app/src/main.c", &main(0));
    // The `Compiling` lines, and `warning` where the warning is.
    let build = |p: &Project| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_cuno"));
        // One job, so steps start in build order and the order of the
        // lines is the spec's rather than the threads'.
        cmd.args(["build", "-j", "1", "--compiler", name])
            .current_dir(p.path().join("app"));
        let run = p.run_command_with(cmd, &[]);
        assert_eq!(run.code, Some(0), "{name}: {}", run.stderr);
        run.stderr
            .lines()
            .filter_map(|l| {
                let l = l.trim_start();
                if l.starts_with("Compiling") {
                    Some(l.split(" (").next().unwrap_or(l).to_owned())
                } else if l.contains("warning") && l.contains("unused") {
                    Some("warning".to_owned())
                } else {
                    None
                }
            })
            .collect::<Vec<_>>()
    };
    let first = build(&p);
    assert_eq!(
        first,
        ["Compiling lib v0.2.0", "Compiling app v0.1.0", "warning"],
        "{name}"
    );
    // Nothing changed: no package has a step to run, and the warning is
    // shown again with no line.
    assert_eq!(build(&p), ["warning"], "{name}");
    // Only the project's source changed: only its line.
    let p = p.file("app/src/main.c", &main(1));
    assert_eq!(build(&p), ["Compiling app v0.1.0", "warning"], "{name}");
    // Only the library changed: `app` only relinks, and its compile's
    // warning, shown again, comes under its own line.
    let p = p.file("lib/src/lib.c", "int twice(int x) { return x + x; }\n");
    assert_eq!(
        build(&p),
        ["Compiling lib v0.2.0", "Compiling app v0.1.0", "warning"],
        "{name}"
    );
    // The source as `cuno tree` shows it.
    let p = p.file("lib/src/lib.c", "int twice(int x) { return x * 2; }\n");
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_cuno"));
    cmd.args(["build", "--compiler", name])
        .current_dir(p.path().join("app"));
    let run = p.run_command_with(cmd, &[]);
    assert!(
        run.stderr.contains("Compiling lib v0.2.0 (path ../lib)\n"),
        "{name}: {}",
        run.stderr
    );
}

/// The errors and warnings of a graph reach the user from each command that
/// resolves it: a dependency that is not there (exit code 3, from `build`,
/// `lint` and `doctor`), one that refuses the compiler selected (exit code
/// 3), one that does not compile (named), and one whose setting the root
/// overrides (a warning).
///
/// Mutations:
/// - swallow a resolution error
/// - resolve none for `lint` or `doctor`
/// - print no warning
/// - check no dependency's `[toolchain.version]`
/// - name the root for a dependency's failed compile
///
/// Each of these makes this test fail.
#[test]
fn a_graph_s_problems_reach_the_user() {
    if require(COMPILER.1, Language::C, "x.c", "x.exe").is_none() {
        return;
    }
    let p = Project::new()
        .file(
            "app/Cuno.toml",
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\ndep = { path = \"../nope\" }\n",
        )
        .file("app/src/main.cpp", "int main() {}\n");
    let app = |args: &[&str]| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_cuno"));
        cmd.args(args).current_dir(p.path().join("app"));
        p.run_command(cmd)
    };
    let missing = "`dependencies.dep` in Cuno.toml points at ";
    for args in [
        &["build", "--compiler", COMPILER.0][..],
        &["lint", "--compiler", COMPILER.0],
    ] {
        let run = app(args);
        assert_eq!(run.code, Some(3), "{args:?}: {}", run.stderr);
        assert!(run.stderr.contains(missing), "{args:?}: {}", run.stderr);
    }
    let doctor = app(&["doctor"]);
    assert!(
        doctor.stderr.contains(missing) || doctor.stdout.contains(missing),
        "{}{}",
        doctor.stdout,
        doctor.stderr
    );

    let p = Project::new()
        .file(
            "app/Cuno.toml",
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\ndep = { path = \"../dep\" }\n",
        )
        .file("app/src/main.cpp", "int main() {}\n")
        .file(
            "dep/Cuno.toml",
            &format!(
                "[package]\nname = \"dep\"\nversion = \"0.1.0\"\n\n[lib]\n\n[build]\nruntime = \"static\"\n\n[toolchain.version]\n{} = \">=999\"\n",
                COMPILER.0
            ),
        )
        .file("dep/src/dep.cpp", "int broken(\n");
    let app = |args: &[&str]| {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_cuno"));
        cmd.args(args).current_dir(p.path().join("app"));
        p.run_command(cmd)
    };
    let refused = app(&["build", "--compiler", COMPILER.0]);
    assert_eq!(refused.code, Some(3), "{}", refused.stderr);
    assert!(
        refused
            .stderr
            .contains(&format!("`dep` needs {} >=999", COMPILER.0)),
        "{}",
        refused.stderr
    );
    assert!(
        refused.stderr.contains(
            "dep sets `runtime = \"static\"`, which the build of app overrides with \"dynamic\""
        ),
        "{}",
        refused.stderr
    );

    std::fs::write(
        p.path().join("dep/Cuno.toml"),
        "[package]\nname = \"dep\"\nversion = \"0.1.0\"\n\n[lib]\n",
    )
    .unwrap();
    let failed = app(&["build", "--compiler", COMPILER.0]);
    assert_eq!(failed.code, Some(1), "{}", failed.stderr);
    assert!(
        failed.stderr.contains("could not compile `dep`"),
        "{}",
        failed.stderr
    );
}

/// A package under `src/` that the package names as a `path` dependency is
/// built as that dependency, with no warning that it is not built, and
/// neither the build nor `cuno fmt` reads it as the package's own code; a
/// package under `src/` that is not a dependency is still warned about
/// (`docs/en/specs/project-layout.md`, "Entry files and package body").
///
/// Runs where [`COMPILER`] and clang-format are, as the other tests here do; the
/// walk itself is guarded on every host by
/// `sources::tests::a_nested_dependency_is_left_out_without_a_warning`.
///
/// Mutation: warn about every package under `src/` (the build's warning
/// assertion fails), treat every one as a dependency (the `src/other`
/// assertion fails), or walk into the dependency for fmt (the `vend.h`
/// assertion fails); this test fails.
#[test]
fn a_path_dependency_under_src_is_built_as_a_dependency() {
    if require(COMPILER.1, Language::C, "x.c", "x.exe").is_none() {
        return;
    }
    let p = Project::new()
        .file(
            "Cuno.toml",
            "[package]
name = \"app\"
version = \"0.1.0\"

[dependencies]
vend = { path = \"src/vend\" }
",
        )
        .file(
            "src/main.cpp",
            "#include <vend/vend.h>

int main() { return vend::value(); }
",
        )
        .file(
            "src/vend/Cuno.toml",
            "[package]
name = \"vend\"
version = \"1.0.0\"

[lib]
kind = \"header-only\"
",
        )
        // Not formatted as clang-format would: the package's fmt must not
        // read it.
        .file(
            "src/vend/include/vend/vend.h",
            "#pragma once
namespace vend { inline int   value( ) { return 0 ; } }
",
        )
        .file(
            "src/other/Cuno.toml",
            "[package]
name = \"other\"
version = \"1.0.0\"
",
        );
    let build = p.cuno(&["build", "--compiler", COMPILER.0]);
    assert_eq!(build.code, Some(0), "{}", build.stderr);
    assert!(
        !build.stderr.contains("src/vend is not built"),
        "{}",
        build.stderr
    );
    assert!(
        build
            .stderr
            .contains("src/other is not built: it has its own Cuno.toml"),
        "{}",
        build.stderr
    );
    let fmt = p.cuno(&["fmt", "--check"]);
    assert!(!fmt.stderr.contains("vend.h"), "{}", fmt.stderr);
    assert!(
        !fmt.stderr.contains("src/vend is not built"),
        "{}",
        fmt.stderr
    );
}

/// Each package's license ends its `cuno tree` line, and a build warns of
/// an LGPL library linked statically and a GPL one however it is linked,
/// unless an `OR` offers another, and of a license it cannot read;
/// none stops it
/// (`docs/en/specs/dependencies.md`, "Linking").
///
/// Mutations:
/// - warn of a shared LGPL library
/// - warn of `GPL OR MIT`
/// - warn of a library with no license
/// - leave the license off `cuno tree`
/// - stop the build
///
/// Each of these makes this test fail.
#[test]
fn a_dependency_s_license_is_shown_and_warned_about() {
    let Some((compiler, _)) = [
        #[cfg(windows)]
        ("msvc", Compiler::Msvc),
        ("clang", Compiler::Clang),
        #[cfg(not(target_os = "macos"))]
        ("gcc", Compiler::Gcc),
        #[cfg(target_os = "macos")]
        ("apple-clang", Compiler::AppleClang),
    ]
    .into_iter()
    .find(|&(_, c)| require(c, Language::C, "x.c", "x.exe").is_some()) else {
        return;
    };
    let lib = |name: &str, kind: &str, license: &str| {
        let license = if license.is_empty() {
            String::new()
        } else {
            format!("license = \"{license}\"\n")
        };
        (
            format!("{DIR}/{name}/Cuno.toml"),
            format!(
                "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n{license}\n[lib]\nkind = \"{kind}\"\n"
            ),
            format!("{DIR}/{name}/src/{name}.c"),
            format!(
                "{}_API int {name}_value(void) {{ return 1; }}\n",
                name.to_ascii_uppercase()
            ),
        )
    };
    let libs = [
        lib("lgstatic", "static", "LGPL-2.1-or-later"),
        lib("lgshared", "shared", "LGPL-2.1-only"),
        lib("gpl", "static", "GPL-3.0-only"),
        lib("either", "static", "GPL-3.0-only OR MIT"),
        lib("both", "static", "LGPL-2.1-only OR GPL-3.0-only"),
        lib("plain", "static", ""),
        // Control characters a dependency's author wrote.
        lib("odd", "static", "MIT\\u001b[2J\\nerror: injected"),
    ];
    let mut p = Project::new()
        .file(
            &format!("{DIR}/app/Cuno.toml"),
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\nc-std = \"c17\"\nlicense = \"MIT\"\n\n[dependencies]\n\
             lgstatic = { path = \"../lgstatic\" }\nlgshared = { path = \"../lgshared\" }\n\
             gpl = { path = \"../gpl\" }\neither = { path = \"../either\" }\nplain = { path = \"../plain\" }\n\
             both = { path = \"../both\" }\nodd = { path = \"../odd\" }\n",
        )
        .file(&format!("{DIR}/app/src/main.c"), "int main(void) { return 0; }\n");
    for (manifest, text, source, body) in &libs {
        p = p.file(manifest, text).file(source, body);
    }
    let tree = cuno_in(&p, "app", &["tree"], &[]);
    assert_eq!(tree.code, Some(0), "{}", tree.stderr);
    for line in [
        "app v0.1.0 MIT",
        "lgstatic v0.1.0 (path ../lgstatic) LGPL-2.1-or-later",
        "either v0.1.0 (path ../either) GPL-3.0-only OR MIT",
        "plain v0.1.0 (path ../plain)\n",
    ] {
        assert!(tree.stdout.contains(line), "{line}: {}", tree.stdout);
    }
    // Into a pipe, as here, the license is written as it is, for the tool
    // that reads it; on a terminal it would be escaped
    // (`docs/en/specs/commands.md`, "Format").
    assert!(
        tree.stdout
            .contains("odd v0.1.0 (path ../odd) MIT\u{1b}[2J\nerror: injected"),
        "{}",
        tree.stdout
    );
    assert!(!tree.stderr.contains("warning: `"), "{}", tree.stderr);

    let build = cuno_in(&p, "app", &["build", "--compiler", compiler], &[]);
    assert_eq!(build.code, Some(0), "{}", build.stderr);
    for expected in [
        "warning: `lgstatic` is under LGPL-2.1-or-later and is linked statically; distributing the program carries obligations under that license\nhelp: check what LGPL-2.1-or-later asks of a program that links it statically\n",
        "warning: `gpl` is under GPL-3.0-only, which extends to a program distributed with it\nhelp: check what GPL-3.0-only asks of a program that links it\n",
        // Every choice carries obligations: the lesser one, LGPL linked
        // statically, is reported.
        "warning: `both` is under LGPL-2.1-only OR GPL-3.0-only and is linked statically;",
        // Not an SPDX expression: reported as such, with the text escaped.
        "warning: cannot read the license of `odd` (MIT\\x1b[2J\\x0aerror: injected) as an SPDX expression\nhelp: check what it asks of a program yourself\n",
    ] {
        assert!(
            build.stderr.contains(expected),
            "{expected}: {}",
            build.stderr
        );
    }
    for quiet in ["`lgshared`", "`either`", "`plain`"] {
        assert!(!build.stderr.contains(quiet), "{quiet}: {}", build.stderr);
    }
}
