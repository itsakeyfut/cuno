//! Path dependencies through the `cuno` command, on every compiler here: a
//! package uses a static library that uses a shared one, and a header-only
//! one; it builds, runs and is relinked when a dependency changes, and a
//! package with a shared dependency runs its tests. See
//! docs/en/specs/dependencies.md, "Building together with dependencies".

mod support;

use std::process::Command;

use support::compilers::{Compiler, Language, require};
use support::{Project, Run, assert_compiled_with};

const COMPILERS: [(&str, Compiler); 4] = [
    ("msvc", Compiler::Msvc),
    ("clang", Compiler::Clang),
    ("clang-cl", Compiler::ClangCl),
    ("gcc", Compiler::Gcc),
];

/// `app` uses `geo` (static), which uses `base` (shared), and `hdr`
/// (header-only). It prints `hdr::twice(geo::add(1, 2))`, where `geo::add`
/// is ten times `base::add`.
fn graph() -> Project {
    Project::new()
        .file(
            "base/Cuno.toml",
            "[package]\nname = \"base\"\nversion = \"0.1.0\"\n\n[lib]\nkind = \"shared\"\n",
        )
        .file(
            "base/include/base/base.h",
            "#pragma once\n\nnamespace base {\n\nBASE_API int add(int a, int b);\n\n} // namespace base\n",
        )
        .file(
            "base/src/base.cpp",
            "#include <base/base.h>\n\nnamespace base {\n\nint add(int a, int b) { return a + b; }\n\n} // namespace base\n",
        )
        .file(
            "geo/Cuno.toml",
            "[package]\nname = \"geo\"\nversion = \"0.1.0\"\n\n[lib]\n\n[dependencies]\nbase = { path = \"../base\" }\n",
        )
        .file(
            "geo/include/geo/geo.h",
            "#pragma once\n\nnamespace geo {\n\nGEO_API int add(int a, int b);\n\n} // namespace geo\n",
        )
        .file(
            "geo/src/geo.cpp",
            "#include <base/base.h>\n#include <geo/geo.h>\n\nnamespace geo {\n\nint add(int a, int b) { return base::add(a, b) * 10; }\n\n} // namespace geo\n",
        )
        .file(
            "geo/tests/geo.cpp",
            "#include <cuno/test.h>\n\n#include <geo/geo.h>\n\ncuno_test(add_reaches_base) { cuno_check_eq(geo::add(2, 3), 60); }\n",
        )
        .file(
            "hdr/Cuno.toml",
            "[package]\nname = \"hdr\"\nversion = \"0.1.0\"\n\n[lib]\nkind = \"header-only\"\n",
        )
        .file(
            "hdr/include/hdr/hdr.h",
            "#pragma once\n\nnamespace hdr {\n\ninline int twice(int a) { return a * 2; }\n\n} // namespace hdr\n",
        )
        .file(
            "app/Cuno.toml",
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\ngeo = { path = \"../geo\" }\nhdr = { path = \"../hdr\" }\n",
        )
        .file(
            "app/src/main.cpp",
            "#include <cstdio>\n\n#include <geo/geo.h>\n#include <hdr/hdr.h>\n\nint main() { std::printf(\"%d\\n\", hdr::twice(geo::add(1, 2))); }\n",
        )
}

/// cuno with `args`, in the package `dir` of `p`.
fn cuno_in(p: &Project, dir: &str, args: &[&str]) -> Run {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_cuno"));
    cmd.args(args).current_dir(p.path().join(dir));
    p.run_command(cmd)
}

support::per_compiler! {
    /// A package with a static dependency that uses a shared one, and a
    /// header-only one, builds and runs; changing the shared dependency's
    /// source relinks it; a package with a shared dependency runs its tests;
    /// compile_commands.json imports the shared dependency's macro.
    ///
    /// Mutation: leave a dependency's public headers off the include path,
    /// give the shared dependency an empty `<NAME>_API`, link the
    /// dependencies in the other order (GCC), leave the libraries out of the
    /// link or the steps unwaited, or leave the DLLs' directory off the
    /// tests' `PATH`; this test fails.
    dependencies_build_together = together,
    [msvc = Msvc, clang = Clang, clang_cl = ClangCl, gcc = Gcc]
}

/// [`dependencies_build_together`] on one compiler, when it is here.
fn together(name: &str, compiler: Compiler) {
    if require(compiler, Language::C, "x.c", "x.exe").is_none() {
        return;
    }
    let p = graph();
    let run = cuno_in(&p, "app", &["-q", "run", "--compiler", name]);
    assert_eq!(
        (run.code, run.stdout.trim()),
        (Some(0), "60"),
        "{name}: {}",
        run.stderr
    );
    assert_compiled_with(&p.path().join("app"), compiler, name);
    let commands = std::fs::read_to_string(p.path().join("app/compile_commands.json")).unwrap();
    assert!(
        commands.contains("BASE_API=__declspec(dllimport)"),
        "{name}: {commands}"
    );

    std::fs::write(
        p.path().join("base/src/base.cpp"),
        "#include <base/base.h>\n\nnamespace base {\n\nint add(int a, int b) { return a + b + 1; }\n\n} // namespace base\n",
    )
    .unwrap();
    let again = cuno_in(&p, "app", &["-q", "run", "--compiler", name]);
    assert_eq!(
        (again.code, again.stdout.trim()),
        (Some(0), "80"),
        "{name}: {}",
        again.stderr
    );

    // `base::add` now adds one: geo's test sees it through base.dll.
    let test = cuno_in(&p, "geo", &["-q", "test", "--compiler", name]);
    assert_eq!(test.code, Some(0), "{name}: {}", test.stderr);
    assert!(
        test.stderr.contains("test add_reaches_base ... ok"),
        "{name}: {}",
        test.stderr
    );
}
