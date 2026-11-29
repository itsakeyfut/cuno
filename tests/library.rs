//! Library packages through the `cuno` command, on every compiler here: a
//! package with `[lib]` builds its static library from the package body and
//! keeps linking its own executable from the body's objects, compiles with
//! its public headers and `<NAME>_API`, and builds, checks and tests with no
//! executable at all. See docs/en/specs/project-layout.md, "Libraries", and
//! docs/en/specs/build.md, "Building a library".

mod support;

use std::path::{Path, PathBuf};

use support::compilers::{Compiler, Language, require};
use support::{Project, assert_compiled_with};

const COMPILERS: [(&str, Compiler); 4] = [
    ("msvc", Compiler::Msvc),
    ("clang", Compiler::Clang),
    ("clang-cl", Compiler::ClangCl),
    ("gcc", Compiler::Gcc),
];

/// `my-lib`: a static library of `add` and `twice`, declared in its public
/// header with `MY_LIB_API`, with an in-source test and an executable that
/// includes the header as a dependent would.
fn package() -> Project {
    Project::new()
        .file(
            "Cuno.toml",
            "[package]\nname = \"my-lib\"\nversion = \"0.1.0\"\n\n[lib]\n",
        )
        .file(
            "include/my-lib/add.h",
            "#pragma once\nMY_LIB_API int add(int a, int b);\nMY_LIB_API int twice(int a);\n",
        )
        .file(
            "src/add.cpp",
            "#include <my-lib/add.h>\n\nint add(int a, int b) { return a + b; }\n\n#ifdef CUNO_TEST\n#include <cuno/test.hpp>\n\nstatic cuno::test::suite tests = [] {\n    using namespace cuno::test;\n    test(\"add adds\", [] { expect(eq(add(1, 2), 3)); });\n};\n#endif\n",
        )
        .file(
            "src/twice.cpp",
            "#include <my-lib/add.h>\n\nint twice(int a) { return add(a, a); }\n",
        )
        .file(
            "src/main.cpp",
            "#include <cstdio>\n\n#include <my-lib/add.h>\n\nint main() { std::printf(\"%d\\n\", twice(add(1, 2))); }\n",
        )
}

/// Where `compiler` writes the static library of `my-lib` in the `dev`
/// profile (build.md, "Building a library").
fn library(p: &Project, compiler: Compiler) -> PathBuf {
    let file = match compiler {
        Compiler::Msvc | Compiler::Clang | Compiler::ClangCl => "my-lib.lib",
        Compiler::Gcc => "libmy-lib.a",
    };
    p.path().join("target").join("debug").join("lib").join(file)
}

/// Whether the bytes of `archive` hold `name`: the name of a member's
/// object, and of the symbol it defines.
fn holds(archive: &Path, name: &str) -> bool {
    let bytes = std::fs::read(archive).unwrap();
    bytes.windows(name.len()).any(|w| w == name.as_bytes())
}

support::per_compiler! {
    /// `cuno run` builds the static library beside the executable, which
    /// still links the body's objects and compiles with `include/` and an
    /// empty `MY_LIB_API`; the library is an archive of the body's objects,
    /// not made again when nothing changed and made without a source that
    /// was removed; with the executable removed too, `cuno build`, `cuno
    /// check` and `cuno test` succeed and `cuno run` has nothing to run.
    ///
    /// Mutation: plan no archive, rerun it on every build, leave `ar`'s old
    /// archive in place, leave `MY_LIB_API` undefined or the public headers
    /// off the include path, or refuse a package with `[lib]` and no
    /// executable; this test fails.
    a_static_library_builds_beside_its_program = static_library,
    [msvc = Msvc, clang = Clang, clang_cl = ClangCl, gcc = Gcc]
}

/// [`a_static_library_builds_beside_its_program`] on one compiler, when it
/// is here.
fn static_library(name: &str, compiler: Compiler) {
    if require(compiler, Language::C, "x.c", "x.exe").is_none() {
        return;
    }
    let p = package();
    let run = p.cuno(&["-q", "run", "--compiler", name]);
    assert_eq!(
        (run.code, run.stdout.trim()),
        (Some(0), "6"),
        "{name}: {}",
        run.stderr
    );
    assert_compiled_with(p.path(), compiler, name);

    let lib = library(&p, compiler);
    let bytes = std::fs::read(&lib).unwrap_or_else(|e| panic!("{name}: {}: {e}", lib.display()));
    assert!(bytes.starts_with(b"!<arch>\n"), "{name}: not an archive");
    assert!(holds(&lib, "add") && holds(&lib, "twice"), "{name}");

    let made = std::fs::metadata(&lib).unwrap().modified().unwrap();
    let again = p.cuno(&["-q", "build", "--compiler", name]);
    assert_eq!(again.code, Some(0), "{name}: {}", again.stderr);
    let kept = std::fs::metadata(&lib).unwrap().modified().unwrap();
    assert_eq!(made, kept, "{name}: the library was made again");

    // `main` calls `twice`; the library is made again without it.
    std::fs::write(
        p.path().join("src/main.cpp"),
        "#include <cstdio>\n\n#include <my-lib/add.h>\n\nint main() { std::printf(\"%d\\n\", add(1, 2)); }\n",
    )
    .unwrap();
    std::fs::remove_file(p.path().join("src/twice.cpp")).unwrap();
    let without = p.cuno(&["-q", "build", "--compiler", name]);
    assert_eq!(without.code, Some(0), "{name}: {}", without.stderr);
    assert!(holds(&lib, "add"), "{name}");
    assert!(
        !holds(&lib, "twice"),
        "{name}: a removed source is still in the library"
    );

    std::fs::remove_file(p.path().join("src/main.cpp")).unwrap();
    std::fs::remove_file(&lib).unwrap();
    for command in ["build", "check", "test"] {
        let out = p.cuno(&["-q", command, "--compiler", name]);
        assert_eq!(out.code, Some(0), "{name} {command}: {}", out.stderr);
    }
    assert!(lib.is_file(), "{name}: no library without an executable");
    let run = p.cuno(&["-q", "run", "--compiler", name]);
    assert_eq!(run.code, Some(3), "{name}: {}", run.stderr);
    assert!(
        run.stderr.contains("no executable to build"),
        "{name}: {}",
        run.stderr
    );
}
