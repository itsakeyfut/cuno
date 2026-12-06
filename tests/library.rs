//! Library packages through the `cuno` command, on every compiler here: a
//! package with `[lib]` builds its static library from the package body and
//! keeps linking its own executable from the body's objects, compiles with
//! its public headers and `<NAME>_API`, and builds, checks and tests with no
//! executable at all. See docs/en/specs/project-layout.md, "Libraries", and
//! docs/en/specs/build.md, "Building a library".
// Written for Windows and its compilers; runs on Linux once #612
// rewrites it for GCC and Clang.
#![cfg(windows)]

mod support;

use std::path::{Path, PathBuf};

use support::compilers::{Compiler, Language, require, require_llvm_tool};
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
/// The package's names (`add`, `twice`) are chosen so that neither is
/// part of the other.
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
    // Whether the compiler is here; the language of the probe is not the
    // point.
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

    // A library that cannot be written where it goes fails as a link.
    std::fs::remove_file(&lib).unwrap();
    std::fs::create_dir(&lib).unwrap();
    std::fs::write(lib.join("in-the-way"), "").unwrap();
    let blocked = p.cuno(&["-q", "build", "--compiler", name]);
    assert_eq!(blocked.code, Some(1), "{name}: {}", blocked.stderr);
    assert!(
        blocked.stderr.contains("could not link `my-lib`"),
        "{name}: {}",
        blocked.stderr
    );
    std::fs::remove_dir_all(&lib).unwrap();

    std::fs::remove_file(p.path().join("src/main.cpp")).unwrap();
    for command in ["check", "test"] {
        let out = p.cuno(&["-q", command, "--compiler", name]);
        assert_eq!(out.code, Some(0), "{name} {command}: {}", out.stderr);
    }
    assert!(!lib.exists(), "{name}: check or test made the library");
    let build = p.cuno(&["-q", "build", "--compiler", name]);
    assert_eq!(build.code, Some(0), "{name}: {}", build.stderr);
    assert!(lib.is_file(), "{name}: no library without an executable");
    let run = p.cuno(&["-q", "run", "--compiler", name]);
    assert_eq!(run.code, Some(3), "{name}: {}", run.stderr);
    assert!(
        run.stderr.contains("no executable to build"),
        "{name}: {}",
        run.stderr
    );
}

support::per_compiler! {
    /// A header-only library builds and runs with nothing made in `lib/`
    /// and an empty `<NAME>_API`; a body source in it is refused, as is a
    /// static library with no body source (exit code 3).
    ///
    /// Mutation: archive a header-only library, give its macro a value,
    /// accept a body source in it, or accept an empty static body; this
    /// test fails.
    a_header_only_library_makes_nothing = header_only,
    [msvc = Msvc, clang = Clang, clang_cl = ClangCl, gcc = Gcc]
}

/// [`a_header_only_library_makes_nothing`] on one compiler, when it is
/// here.
fn header_only(name: &str, compiler: Compiler) {
    if require(compiler, Language::C, "x.c", "x.exe").is_none() {
        return;
    }
    let p = Project::new()
        .file(
            "Cuno.toml",
            "[package]\nname = \"my-lib\"\nversion = \"0.1.0\"\n\n[lib]\nkind = \"header-only\"\n",
        )
        .file(
            "include/my-lib/three.h",
            "#pragma once\n#define TEXT(x) #x\n#define SHOWN(x) TEXT(x)\ninline const char *api() { return \"[\" SHOWN(MY_LIB_API) \"]\"; }\n",
        )
        .file(
            "src/main.cpp",
            "#include <cstdio>\n\n#include <my-lib/three.h>\n\nint main() { std::puts(api()); }\n",
        );
    let run = p.cuno(&["-q", "run", "--compiler", name]);
    assert_eq!(
        (run.code, run.stdout.trim()),
        (Some(0), "[]"),
        "{name}: {}",
        run.stderr
    );
    assert_compiled_with(p.path(), compiler, name);
    assert!(
        !p.path().join("target/debug/lib").exists(),
        "{name}: a header-only library made a file"
    );

    std::fs::write(p.path().join("src/body.cpp"), "int body() { return 0; }\n").unwrap();
    let refused = p.cuno(&["-q", "build", "--compiler", name]);
    assert_eq!(refused.code, Some(3), "{name}: {}", refused.stderr);
    assert!(
        refused
            .stderr
            .contains("but src/body.cpp is a source of the package body"),
        "{name}: {}",
        refused.stderr
    );

    std::fs::remove_file(p.path().join("src/body.cpp")).unwrap();
    std::fs::write(
        p.path().join("Cuno.toml"),
        "[package]\nname = \"my-lib\"\nversion = \"0.1.0\"\n\n[lib]\n",
    )
    .unwrap();
    let empty = p.cuno(&["-q", "build", "--compiler", name]);
    assert_eq!(empty.code, Some(3), "{name}: {}", empty.stderr);
    assert!(
        empty.stderr.contains("the package body has no source"),
        "{name}: {}",
        empty.stderr
    );
}

support::per_compiler! {
    /// Every standard `cuno new --lib` takes gives a library that builds,
    /// passes both its in-source test and its integration test, and is
    /// formatted and clean under lint, with no warning even at the strictest
    /// settings a user may add (`commands.md`, "Files generated with
    /// `--lib`").
    ///
    /// A package named `test` builds and tests too.
    ///
    /// Mutation: put an unused variable in a template, have the integration
    /// test include the public header by a name it does not have, or bring
    /// in `cuno::test` with `using namespace`; a test here fails. (What the files hold is held by the unit
    /// test `a_library_package_has_a_public_header_and_no_main`.)
    every_generated_library_builds_tests_and_lints = generated_library,
    [msvc = Msvc, clang = Clang, clang_cl = ClangCl, gcc = Gcc]
}

/// [`every_generated_library_builds_tests_and_lints`] on one compiler, when
/// it is here.
fn generated_library(name: &str, compiler: Compiler) {
    if require(compiler, Language::C, "x.c", "x.exe").is_none() {
        return;
    }
    for (standard, tests) in [
        (
            "c++20",
            ["test add adds ... ok", "test add is public ... ok"],
        ),
        (
            "c++23",
            ["test add adds ... ok", "test add is public ... ok"],
        ),
        (
            "c++17",
            ["test add adds ... ok", "test add is public ... ok"],
        ),
        ("c11", ["test add adds ... ok", "test add is public ... ok"]),
        ("c17", ["test add adds ... ok", "test add is public ... ok"]),
        ("c23", ["test add adds ... ok", "test add is public ... ok"]),
    ] {
        let at = format!("{standard} {name}");
        let p = Project::new();
        let made = p.cuno(&["new", "my-lib", "--lib", "--std", standard, "--vcs", "none"]);
        assert_eq!(made.code, Some(0), "{at}: {}", made.stderr);
        let lib = p.path().join("my-lib");
        let manifest = std::fs::read_to_string(lib.join("Cuno.toml")).unwrap();
        // As strict as a user may make it: C++ without exceptions or RTTI
        // too, which neither the samples nor cuno's test runtime need.
        let strict = if standard.starts_with("c++") {
            "\n[build]\nwarnings = \"pedantic\"\nwarnings-as-errors = true\nexceptions = false\nrtti = false\n"
        } else {
            "\n[build]\nwarnings = \"pedantic\"\nwarnings-as-errors = true\n"
        };
        std::fs::write(lib.join("Cuno.toml"), format!("{manifest}{strict}")).unwrap();
        // Run in the package, a directory below the project's.
        let cuno = |args: &[&str]| {
            let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_cuno"));
            cmd.args(args).current_dir(&lib);
            p.run_command(cmd)
        };
        let test = cuno(&["-q", "test", "--compiler", name]);
        assert_eq!(test.code, Some(0), "{at}:\n{}", test.stderr);
        assert_compiled_with(&lib, compiler, &at);
        let out = test.stderr.replace("\r\n", "\n");
        for line in tests {
            assert!(out.contains(line), "{at}: {line}\n{out}");
        }
        for args in [
            &["-q", "build", "--compiler", name][..],
            &["-q", "fmt", "--check"][..],
            &["-q", "lint", "--compiler", name][..],
        ] {
            let run = cuno(args);
            assert_eq!(run.code, Some(0), "{at} {args:?}:\n{}", run.stderr);
            assert!(
                !run.stderr.contains("warning"),
                "{at} {args:?}:\n{}",
                run.stderr
            );
        }
        assert!(
            lib.join("target/debug/lib").is_dir(),
            "{at}: no library was built"
        );
    }

    // A package named as cuno's test API is: the samples name each part of
    // it in full, so nothing collides.
    let p = Project::new();
    let made = p.cuno(&["new", "test", "--lib", "--vcs", "none"]);
    assert_eq!(made.code, Some(0), "{name}: {}", made.stderr);
    let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_cuno"));
    cmd.args(["-q", "test", "--compiler", name])
        .current_dir(p.path().join("test"));
    let test = p.run_command(cmd);
    assert_eq!(test.code, Some(0), "{name} test:\n{}", test.stderr);
}

support::per_compiler! {
    /// A shared library builds its DLL beside the package's executables,
    /// exporting what `<NAME>_API` marks, and its import library in `lib/`;
    /// the package's executable still runs from the body's objects; nothing
    /// is made again when nothing changed, and both are made again when the
    /// import library is gone. No line on the import library reaches the
    /// output. With MSVC, a DLL that exports nothing fails its link.
    ///
    /// A link that fails shows its own error. A program package whose
    /// `link-flags` ask for an import library gets it, on every compiler.
    ///
    /// Mutation: plan no DLL, put it in `lib/`, leave `<NAME>_API` empty for
    /// shared, drop the import-library flag, judge the step by the DLL alone,
    /// show link.exe's line, accept a DLL with no import library, call a
    /// failed link one that exports nothing, drop what that link printed,
    /// or tell every executable to write no import library; this test
    /// fails.
    a_shared_library_builds_a_dll_and_its_import_library = shared_library,
    [msvc = Msvc, clang = Clang, clang_cl = ClangCl, gcc = Gcc]
}

/// [`a_shared_library_builds_a_dll_and_its_import_library`] on one
/// compiler, when it is here.
fn shared_library(name: &str, compiler: Compiler) {
    if require(compiler, Language::C, "x.c", "x.exe").is_none() {
        return;
    }
    let Some(readobj) = require_llvm_tool("llvm-readobj") else {
        return;
    };
    let p = package();
    let manifest = std::fs::read_to_string(p.path().join("Cuno.toml")).unwrap();
    std::fs::write(
        p.path().join("Cuno.toml"),
        manifest.replace("[lib]\n", "[lib]\nkind = \"shared\"\n"),
    )
    .unwrap();
    let run = p.cuno(&["run", "--compiler", name]);
    assert_eq!(
        (run.code, run.stdout.trim()),
        (Some(0), "6"),
        "{name}: {}",
        run.stderr
    );
    assert_compiled_with(p.path(), compiler, name);
    // What a step prints reaches stderr.
    assert!(!run.stderr.contains("my-lib.exp"), "{name}: {}", run.stderr);

    let debug = p.path().join("target").join("debug");
    let dll = debug.join("my-lib.dll");
    let import = debug.join("lib").join(match compiler {
        Compiler::Msvc | Compiler::Clang | Compiler::ClangCl => "my-lib.lib",
        Compiler::Gcc => "libmy-lib.dll.a",
    });
    assert!(import.is_file(), "{name}: {}", import.display());
    let exports = std::process::Command::new(&readobj)
        .arg("--coff-exports")
        .arg(&dll)
        .output()
        .unwrap();
    let exports = String::from_utf8_lossy(&exports.stdout);
    assert!(
        exports.contains("add") && exports.contains("twice"),
        "{name}: {exports}"
    );

    let made = std::fs::metadata(&dll).unwrap().modified().unwrap();
    let again = p.cuno(&["-q", "build", "--compiler", name]);
    assert_eq!(again.code, Some(0), "{name}: {}", again.stderr);
    assert_eq!(
        made,
        std::fs::metadata(&dll).unwrap().modified().unwrap(),
        "{name}"
    );
    std::fs::remove_file(&import).unwrap();
    let back = p.cuno(&["-q", "build", "--compiler", name]);
    assert_eq!(back.code, Some(0), "{name}: {}", back.stderr);
    assert!(
        import.is_file(),
        "{name}: the import library was not made again"
    );

    // A link that fails keeps its own error: here, a symbol no object
    // defines.
    let twice = p.path().join("src/twice.cpp");
    let body = std::fs::read_to_string(&twice).unwrap();
    std::fs::write(
        &twice,
        "#include <my-lib/add.h>\n\nint missing(int a);\n\nint twice(int a) { return missing(a); }\n",
    )
    .unwrap();
    let broken = p.cuno(&["-q", "build", "--compiler", name]);
    assert_eq!(broken.code, Some(1), "{name}: {}", broken.stderr);
    let said = format!("{}{}", broken.stdout, broken.stderr);
    assert!(said.contains("missing"), "{name}: {said}");
    assert!(!said.contains("exports nothing"), "{name}: {said}");
    std::fs::write(&twice, body).unwrap();

    if compiler == Compiler::Msvc {
        let header = p.path().join("include/my-lib/add.h");
        let text = std::fs::read_to_string(&header).unwrap();
        std::fs::write(&header, text.replace("MY_LIB_API ", "")).unwrap();
        // A flag link.exe warns about and ignores, so the link has
        // something of its own to say (LNK4044); with no executable, only
        // the DLL's link says it.
        std::fs::remove_file(p.path().join("src/main.cpp")).unwrap();
        let manifest = std::fs::read_to_string(p.path().join("Cuno.toml")).unwrap();
        std::fs::write(
            p.path().join("Cuno.toml"),
            format!("{manifest}\n[build]\nlink-flags = [\"/CUNOUNKNOWN\"]\n"),
        )
        .unwrap();
        let none = p.cuno(&["-q", "build", "--compiler", name]);
        assert_eq!(none.code, Some(1), "{name}: {}", none.stderr);
        let said = format!("{}{}", none.stdout, none.stderr);
        assert!(
            said.contains("exports nothing, so no import library was made: mark what it exports with MY_LIB_API"),
            "{name}: {said}"
        );
        assert!(
            said.contains("LNK4044"),
            "{name}: the link's own warning is gone: {said}"
        );
    }

    // `/IMPLIB` is link.exe's and lld-link's; GCC's `ld` takes another.
    if compiler != Compiler::Gcc {
        user_import_library(name);
    }
}

/// [`a_shared_library_builds_a_dll_and_its_import_library`]'s last part: a
/// program that exports for its plugins, without `[lib]`, gets the import
/// library its `link-flags` ask for.
fn user_import_library(name: &str) {
    let p = Project::new()
        .file(
            "Cuno.toml",
            "[package]\nname = \"host\"\nversion = \"0.1.0\"\n\n[build]\nlink-flags = [\"/IMPLIB:host-api.lib\"]\n",
        )
        .file(
            "src/main.cpp",
            "__declspec(dllexport) int host_api() { return 1; }\n\nint main() { return host_api() - 1; }\n",
        );
    let built = p.cuno(&["-q", "build", "--compiler", name]);
    assert_eq!(built.code, Some(0), "{name}: {}", built.stderr);
    assert!(
        p.path().join("host-api.lib").is_file(),
        "{name}: the import library link-flags ask for was not made"
    );
}
