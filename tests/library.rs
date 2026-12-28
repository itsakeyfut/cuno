//! Library packages through the `cuno` command, on every compiler here: a
//! package with `[lib]` builds its static library from the package body and
//! keeps linking its own executable from the body's objects, compiles with
//! its public headers and `<NAME>_API`, and builds, checks and tests with no
//! executable at all; a shared library is found by the programs that use
//! it. See docs/en/specs/project-layout.md, "Libraries", and
//! docs/en/specs/build.md, "Building a library".

mod support;

use std::path::{Path, PathBuf};

#[cfg(windows)]
use support::compilers::require_llvm_tool;
use support::compilers::{Compiler, Language, require};
use support::{Project, assert_compiled_with};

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
            "#include <my-lib/add.h>\n\nint add(int a, int b) { return a + b; }\n\n#ifdef CUNO_TEST\n#include <cuno/test.h>\n\ncuno_test(\"add adds\") { cuno_check_eq(add(1, 2), 3); }\n#endif\n",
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
/// profile (build.md, "Building a library"): on Linux, `ar`'s name for
/// every compiler.
fn library(p: &Project, compiler: Compiler) -> PathBuf {
    let file = match compiler {
        _ if !cfg!(windows) => "libmy-lib.a",
        Compiler::Msvc | Compiler::Clang | Compiler::ClangCl => "my-lib.lib",
        Compiler::Gcc | Compiler::AppleClang => "libmy-lib.a",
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
    /// Mutations:
    /// - plan no archive
    /// - rerun it on every build
    /// - leave `ar`'s old archive in place
    /// - leave `MY_LIB_API` undefined
    /// - leave the public headers off the include path
    /// - refuse a package with `[lib]` and no executable
    ///
    /// Each of these makes this test fail.
    a_static_library_builds_beside_its_program = static_library,
    [#[cfg(windows)] msvc = Msvc, clang = Clang, #[cfg(windows)] clang_cl = ClangCl, #[cfg(not(target_os = "macos"))] gcc = Gcc, #[cfg(target_os = "macos")] apple_clang = AppleClang]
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
    /// Mutations:
    /// - archive a header-only library
    /// - give its macro a value
    /// - accept a body source in it
    /// - accept an empty static body
    ///
    /// Each of these makes this test fail.
    a_header_only_library_makes_nothing = header_only,
    [#[cfg(windows)] msvc = Msvc, clang = Clang, #[cfg(windows)] clang_cl = ClangCl, #[cfg(not(target_os = "macos"))] gcc = Gcc, #[cfg(target_os = "macos")] apple_clang = AppleClang]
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

// Formats and lints, which on Linux come with #613.
#[cfg(windows)]
support::per_compiler! {
    /// Every standard `cuno new --lib` takes gives a library that builds,
    /// passes both its in-source test and its integration test, and is
    /// formatted and clean under lint, with no warning even at the strictest
    /// settings a user may add (`commands.md`, "Files generated with
    /// `--lib`").
    ///
    /// A package named `test` builds and tests too.
    ///
    /// A C++ library that calls C builds too, named `c` as well, where a
    /// private `src/c/c.h` would hide the public `<c/c.h>`.
    ///
    /// Mutations:
    /// - put an unused variable in a template
    /// - have the integration test include the public header by a name it
    ///   does not have
    /// - drop `extern "C"` from the C helper's header
    /// - put the C helper in `src/c/`
    ///
    /// Each makes a test here fail. (What the files hold is held by the
    /// unit tests `a_library_package_has_a_public_header_and_no_main` and
    /// `both_languages_give_cxx_calling_c`.)
    every_generated_library_builds_tests_and_lints = generated_library,
    [msvc = Msvc, clang = Clang, clang_cl = ClangCl, #[cfg(not(target_os = "macos"))] gcc = Gcc, #[cfg(target_os = "macos")] apple_clang = AppleClang]
}

/// [`every_generated_library_builds_tests_and_lints`] on one compiler, when
/// it is here.
#[cfg(windows)]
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
        // C++ whose `add` calls C (`commands.md`, "Files generated with
        // `--lib`").
        (
            "c17,c++20",
            ["test add adds ... ok", "test add is public ... ok"],
        ),
    ] {
        let at = format!("{standard} {name}");
        let p = Project::new();
        let made = p.cuno(&["new", "my-lib", "--lib", "--std", standard, "--vcs", "none"]);
        assert_eq!(made.code, Some(0), "{at}: {}", made.stderr);
        let lib = p.path().join("my-lib");
        let manifest = std::fs::read_to_string(lib.join("Cuno.toml")).unwrap();
        for one in standard.split(',') {
            let key = if one.starts_with("c++") {
                "cxx-std"
            } else {
                "c-std"
            };
            assert!(
                manifest.contains(&format!("{key} = \"{one}\"\n")),
                "{at}: {manifest}"
            );
        }
        // As strict as a user may make it: C++ without exceptions or RTTI
        // too, which neither the samples nor cuno's test runtime need.
        // They join the `[build]` table `cuno new` writes.
        let strict = if standard.contains("c++") {
            "[build]\nwarnings = \"pedantic\"\nwarnings-as-errors = true\nexceptions = false\nrtti = false\n"
        } else {
            "[build]\nwarnings = \"pedantic\"\nwarnings-as-errors = true\n"
        };
        assert!(manifest.contains("[build]\n"), "{at}: {manifest}");
        std::fs::write(lib.join("Cuno.toml"), manifest.replace("[build]\n", strict)).unwrap();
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

    // A C++ library calling C, named as a directory under `src/` would be
    // if the C helper were put in one (`commands.md`, "Files generated
    // with `--lib`").
    let p = Project::new();
    let made = p.cuno(&["new", "c", "--lib", "--std", "c17,c++20", "--vcs", "none"]);
    assert_eq!(made.code, Some(0), "{name}: {}", made.stderr);
    let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_cuno"));
    cmd.args(["-q", "test", "--compiler", name])
        .current_dir(p.path().join("c"));
    let test = p.run_command(cmd);
    assert_eq!(test.code, Some(0), "{name} c:\n{}", test.stderr);
}

// Windows' shared library: a DLL, its import library and PE exports. Its
// Linux counterpart is `a_linux_shared_library_is_found_beside_its_programs`.
#[cfg(windows)]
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
    /// Mutations:
    /// - plan no DLL
    /// - put it in `lib/`
    /// - leave `<NAME>_API` empty for shared
    /// - drop the import-library flag
    /// - judge the step by the DLL alone
    /// - show link.exe's line
    /// - accept a DLL with no import library
    /// - report a failed link as one that exports nothing
    /// - drop what that link printed
    /// - tell every executable to write no import library
    ///
    /// Each of these makes this test fail.
    a_shared_library_builds_a_dll_and_its_import_library = shared_library,
    [msvc = Msvc, clang = Clang, clang_cl = ClangCl, #[cfg(not(target_os = "macos"))] gcc = Gcc, #[cfg(target_os = "macos")] apple_clang = AppleClang]
}

/// [`a_shared_library_builds_a_dll_and_its_import_library`] on one
/// compiler, when it is here.
#[cfg(windows)]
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
        Compiler::AppleClang => unreachable!("Apple Clang does not build for Windows"),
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
        // A flag link.exe warns about and ignores, so the link prints a
        // warning of its own (LNK4044); with no executable, only the DLL's
        // link prints it.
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
#[cfg(windows)]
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

/// `app` (C) uses `geo`, a shared library that uses `base`, another; each
/// library also has a function it does not mark with its `<NAME>_API`.
/// `app` prints `geo_area(2, 3)`; its tests check it, and that `PATH`
/// starts with `/cuno-path-marker:`.
#[cfg(target_os = "linux")]
fn linux_shared_graph() -> Project {
    Project::new()
        .file(
            "base/Cuno.toml",
            "[package]\nname = \"base\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n[lib]\nkind = \"shared\"\n",
        )
        .file(
            "base/include/base/base.h",
            "#pragma once\nBASE_API int base_add(int a, int b);\n",
        )
        .file(
            "base/src/base.c",
            "#include <base/base.h>\nint base_unmarked(int a);\nint base_unmarked(int a) { return a; }\nint base_add(int a, int b) { return base_unmarked(a) + b; }\n",
        )
        .file(
            "geo/Cuno.toml",
            "[package]\nname = \"geo\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n[lib]\nkind = \"shared\"\n\n[dependencies]\nbase = { path = \"../base\" }\n",
        )
        .file(
            "geo/include/geo/geo.h",
            "#pragma once\nGEO_API int geo_area(int w, int h);\n",
        )
        .file(
            "geo/src/geo.c",
            "#include <base/base.h>\n#include <geo/geo.h>\nint geo_unmarked(void);\nint geo_unmarked(void) { return 0; }\nint geo_area(int w, int h) { return base_add(w * h, geo_unmarked()); }\n",
        )
        .file(
            "app/Cuno.toml",
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n[dependencies]\ngeo = { path = \"../geo\" }\n",
        )
        .file(
            "app/src/main.c",
            "#include <stdio.h>\n#include <geo/geo.h>\nint main(void) { printf(\"%d\\n\", geo_area(2, 3)); return 0; }\n",
        )
        .file(
            "app/tests/area.c",
            "#include <stdlib.h>\n#include <string.h>\n#include <cuno/test.h>\n#include <geo/geo.h>\ncuno_test(\"area\") { cuno_check_eq(geo_area(2, 3), 6); }\ncuno_test(\"path_is_as_given\") {\n    const char *path = getenv(\"PATH\");\n    cuno_check(path != NULL && strncmp(path, \"/cuno-path-marker:\", 18) == 0);\n}\n",
        )
}

/// What `tool` (`readelf`, `nm`) prints for `args`, having succeeded.
#[cfg(target_os = "linux")]
fn binutils(tool: &str, args: &[&str], file: &Path) -> String {
    let out = std::process::Command::new(tool)
        .args(args)
        .arg(file)
        .output()
        .unwrap_or_else(|e| panic!("{tool}: {e}"));
    assert!(out.status.success(), "{tool} {}: {out:?}", file.display());
    String::from_utf8(out.stdout).unwrap()
}

#[cfg(target_os = "linux")]
support::per_compiler! {
    /// On Linux a shared library is `lib<name>.so` beside the programs that
    /// use it, found by them wherever they are started from: the program
    /// needs the bare name and records `$ORIGIN`, each `.so` records its
    /// own name and `$ORIGIN` for the `.so` it uses in turn, and a test
    /// executable records the profile's directory from its own. A function
    /// without `<NAME>_API` is not exported; one with it is
    /// (`docs/en/specs/build.md`, "Output" and "Linking").
    ///
    /// Mutations:
    /// - drop the executable's `-Wl,-rpath,$ORIGIN`
    /// - drop the shared library's `-soname` or its rpath
    /// - give the test executables `""` for the profile's directory
    /// - drop `-fvisibility=hidden`
    /// - put the profile's directory on the tests' `PATH` as on Windows
    ///
    /// Each of these makes this test fail.
    a_linux_shared_library_is_found_beside_its_programs = linux_shared_library,
    [clang = Clang, #[cfg(not(target_os = "macos"))] gcc = Gcc, #[cfg(target_os = "macos")] apple_clang = AppleClang]
}

/// [`a_linux_shared_library_is_found_beside_its_programs`] on one compiler,
/// when it is here.
#[cfg(target_os = "linux")]
fn linux_shared_library(name: &str, compiler: Compiler) {
    if require(compiler, Language::C, "x.c", "x").is_none() {
        return;
    }
    let p = linux_shared_graph();
    let app = p.path().join("app");
    let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_cuno"));
    cmd.args(["-q", "build", "--compiler", name])
        .current_dir(&app);
    let built = p.run_command(cmd);
    assert_eq!(built.code, Some(0), "{name}: {}", built.stderr);
    assert_compiled_with(&app, compiler, name);
    let debug = app.join("target/debug");

    // The program needs `libgeo.so` by that name alone, and looks for it
    // beside itself.
    let dynamic = binutils("readelf", &["-d"], &debug.join("app"));
    assert!(
        dynamic.contains("(NEEDED)") && dynamic.contains("Shared library: [libgeo.so]"),
        "{name}: {dynamic}"
    );
    for line in dynamic.lines().filter(|l| l.contains("(NEEDED)")) {
        assert!(!line.contains('/'), "{name}: a path is needed: {line}");
    }
    assert!(
        dynamic.contains("[$ORIGIN]") && dynamic.contains("(RUNPATH)"),
        "{name}: {dynamic}"
    );
    // Each library names itself, and looks beside itself for what it uses.
    for lib in ["libgeo.so", "libbase.so"] {
        let dynamic = binutils("readelf", &["-d"], &debug.join(lib));
        assert!(
            dynamic.contains(&format!("Library soname: [{lib}]")),
            "{name} {lib}: {dynamic}"
        );
        assert!(dynamic.contains("[$ORIGIN]"), "{name} {lib}: {dynamic}");
    }

    // Started directly, from a directory other than the project's.
    let elsewhere = p.path().parent().unwrap();
    let run = std::process::Command::new(debug.join("app"))
        .current_dir(elsewhere)
        .env_remove("LD_LIBRARY_PATH")
        .output()
        .unwrap();
    assert!(run.status.success(), "{name}: {run:?}");
    assert_eq!(String::from_utf8_lossy(&run.stdout).trim(), "6", "{name}");

    // Only what `<NAME>_API` marks is exported.
    for (lib, marked, unmarked) in [
        ("libgeo.so", "geo_area", "geo_unmarked"),
        ("libbase.so", "base_add", "base_unmarked"),
    ] {
        let symbols = binutils("nm", &["-D", "--defined-only"], &debug.join(lib));
        let names: Vec<&str> = symbols
            .lines()
            .filter_map(|l| l.split_whitespace().last())
            .collect();
        assert!(names.contains(&marked), "{name} {lib}: {symbols}");
        assert!(!names.contains(&unmarked), "{name} {lib}: {symbols}");
    }

    // The tests find the libraries too, through `cuno test` and started
    // directly from elsewhere.
    let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_cuno"));
    cmd.args(["-q", "test", "--compiler", name])
        .current_dir(&app)
        .env_remove("LD_LIBRARY_PATH");
    // `PATH` reaches the tests as given: on Linux nothing is put on it.
    let path = format!(
        "/cuno-path-marker:{}",
        std::env::var("PATH").unwrap_or_default()
    );
    let test = p.run_command_with(cmd, &[("PATH", &path)]);
    assert_eq!(test.code, Some(0), "{name}: {}", test.stderr);
    assert!(
        test.stderr.contains("area ... ok") && test.stderr.contains("path_is_as_given ... ok"),
        "{name}: {}",
        test.stderr
    );
    let tests = debug.join("test/app/bin/tests-area");
    let direct = std::process::Command::new(&tests)
        .current_dir(elsewhere)
        .env_remove("LD_LIBRARY_PATH")
        .output()
        .unwrap();
    // Started without cuno, it may say how to be run; it must load.
    let said = String::from_utf8_lossy(&direct.stderr);
    assert!(
        !said.contains("error while loading shared libraries"),
        "{name}: {direct:?}"
    );
}

#[cfg(target_os = "linux")]
support::per_compiler! {
    /// On Linux, `app` (C) uses `geo`, a C++ shared library, which links in
    /// `base`, a static C library whose global data `geo` reads: the static
    /// library's sources are position-independent, so the `.so` links,
    /// and the C++ shared library is linked with the C++ driver, so it
    /// needs the C++ standard library itself and the C program that uses
    /// it links and runs (`docs/en/specs/build.md`, "Compiling" and
    /// "Linking").
    ///
    /// Mutation: drop `-fPIC` for a static library's sources (the `.so`
    /// fails to link: `recompile with -fPIC`), or link a shared library
    /// with the Windows target's driver in `graph.rs` (Clang's `.so`
    /// needs no `libstdc++` and the program fails to link); this test
    /// fails.
    a_cxx_shared_library_links_a_static_one_in = cxx_shared_over_static,
    [clang = Clang, #[cfg(not(target_os = "macos"))] gcc = Gcc, #[cfg(target_os = "macos")] apple_clang = AppleClang]
}

/// [`a_cxx_shared_library_links_a_static_one_in`] on one compiler, when it
/// is here.
#[cfg(target_os = "linux")]
fn cxx_shared_over_static(name: &str, compiler: Compiler) {
    if require(compiler, Language::Cxx, "x.cpp", "x").is_none() {
        return;
    }
    let p = Project::new()
        .file(
            "base/Cuno.toml",
            "[package]\nname = \"base\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n[lib]\nkind = \"static\"\n",
        )
        .file(
            "base/include/base/base.h",
            "#pragma once\n#ifdef __cplusplus\nextern \"C\" {\n#endif\nextern BASE_API int base_scale;\nBASE_API int base_add(int a, int b);\n#ifdef __cplusplus\n}\n#endif\n",
        )
        .file(
            "base/src/base.c",
            "#include <base/base.h>\nint base_scale = 10;\nint base_add(int a, int b) { return a * base_scale + b; }\n",
        )
        .file(
            "geo/Cuno.toml",
            "[package]\nname = \"geo\"\nversion = \"0.1.0\"\n\n[lib]\nkind = \"shared\"\n\n[dependencies]\nbase = { path = \"../base\" }\n",
        )
        .file(
            "geo/include/geo/geo.h",
            "#pragma once\n#ifdef __cplusplus\nextern \"C\" {\n#endif\nGEO_API int geo_label(int n);\n#ifdef __cplusplus\n}\n#endif\n",
        )
        .file(
            "geo/src/geo.cpp",
            "#include <string>\n#include <vector>\n#include <base/base.h>\n#include <geo/geo.h>\nint geo_label(int n) {\n    std::vector<std::string> labels(static_cast<std::size_t>(n), std::string(\"x\"));\n    return static_cast<int>(labels.size()) * base_scale + base_add(1, 2);\n}\n",
        )
        .file(
            "app/Cuno.toml",
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n\n[dependencies]\ngeo = { path = \"../geo\" }\n",
        )
        .file(
            "app/src/main.c",
            "#include <stdio.h>\n#include <geo/geo.h>\nint main(void) { printf(\"%d\\n\", geo_label(3)); return 0; }\n",
        );
    let app = p.path().join("app");
    let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_cuno"));
    cmd.args(["-q", "build", "--compiler", name])
        .current_dir(&app);
    let built = p.run_command(cmd);
    assert_eq!(built.code, Some(0), "{name}: {}", built.stderr);
    let debug = app.join("target/debug");
    let dynamic = binutils("readelf", &["-d"], &debug.join("libgeo.so"));
    assert!(
        dynamic.contains("Shared library: [libstdc++.so"),
        "{name}: {dynamic}"
    );
    let run = std::process::Command::new(debug.join("app"))
        .env_remove("LD_LIBRARY_PATH")
        .output()
        .unwrap();
    assert!(run.status.success(), "{name}: {run:?}");
    assert_eq!(String::from_utf8_lossy(&run.stdout).trim(), "42", "{name}");
}
