//! `[build] hardening = "standard"` on every compiler here: a C++ read
//! past the end of a `std::vector` stops the release program, which
//! `"none"` lets run on, and a C `strcpy` past the end of its buffer is
//! reported by `_FORTIFY_SOURCE` where it applies. See
//! docs/en/specs/build.md, "Hardening".

mod support;

use support::Project;
use support::compilers::{Compiler, Language, require};

/// The compilers of this system: MSVC and clang-cl are Windows', and GCC
/// is run on Windows (MinGW) and Linux.
const COMPILERS: &[(&str, Compiler)] = &[
    #[cfg(windows)]
    ("msvc", Compiler::Msvc),
    ("clang", Compiler::Clang),
    #[cfg(windows)]
    ("clang-cl", Compiler::ClangCl),
    #[cfg(any(windows, target_os = "linux"))]
    ("gcc", Compiler::Gcc),
    #[cfg(target_os = "macos")]
    ("apple-clang", Compiler::AppleClang),
];

/// A package whose program, given an argument, reads past a vector's end
/// in C++ (`past`), or copies past a buffer's end in C (`copy`); with none,
/// it prints `fine`.
fn project(hardening: &str) -> Project {
    Project::new()
        .file(
            "Cuno.toml",
            &format!(
                "[package]\nname = \"hard\"\nversion = \"0.1.0\"\ncxx-std = \"c++17\"\nc-std = \"c17\"\n\n\
                 [build]\nhardening = \"{hardening}\"\n"
            ),
        )
        .file(
            "src/copy.c",
            "#include <string.h>\n\
             int copy_past(const char *text) {\n\
                 char buf[4];\n\
                 strcpy(buf, text);\n\
                 return buf[0];\n\
             }\n",
        )
        .file(
            "src/main.cpp",
            "#include <cstdio>\n#include <cstring>\n#include <vector>\n\
             extern \"C\" int copy_past(const char *text);\n\
             int main(int argc, char **argv) {\n\
                 std::vector<int> v(3);\n\
                 volatile int i = 3;\n\
                 if (argc > 1 && std::strcmp(argv[1], \"past\") == 0) {\n\
                     std::printf(\"read %d\\n\", v[i]);\n\
                 } else if (argc > 1) {\n\
                     std::printf(\"copied %d\\n\", copy_past(\"0123456789\"));\n\
                 } else {\n\
                     std::printf(\"fine\\n\");\n\
                 }\n\
                 return 0;\n\
             }\n",
        )
}

support::per_compiler! {
    /// Under `hardening = "standard"`, the release program stops when it
    /// reads past a vector's end, on every compiler, which `"none"` lets
    /// run on; and where `_FORTIFY_SOURCE` applies (not the MSVC STL's C
    /// runtime), a C copy past a buffer's end is reported as a buffer
    /// overflow, not only as a smashed stack. The program without either
    /// runs alike under both.
    ///
    /// Mutations, and the compilers that catch each:
    /// - leave the standard library's define out (every compiler)
    /// - name another library's define (the one using that library)
    /// - leave `_FORTIFY_SOURCE` out (GCC, clang on Linux, Apple Clang)
    /// - turn hardening on for `"none"` (every compiler)
    hardening_stops_a_program_past_its_bounds = |name: &str, compiler: Compiler| {
        if require(compiler, Language::Cxx, "x.cpp", "x.exe").is_none() {
            return;
        }
        let hardened = project("standard");
        let plain = project("none");
        for p in [&hardened, &plain] {
            let run = p.cuno(&["run", "--release", "--compiler", name]);
            assert_eq!(run.code, Some(0), "{name}:\n{}", run.stderr);
            assert_eq!(run.stdout.trim(), "fine", "{name}");
        }
        support::assert_compiled_with(hardened.path(), compiler, name);
        let past = hardened.cuno(&["run", "--release", "--compiler", name, "--", "past"]);
        assert_ne!(past.code, Some(0), "{name}: read past the end ran on\n{}", past.stdout);
        let past = plain.cuno(&["run", "--release", "--compiler", name, "--", "past"]);
        assert_eq!(past.code, Some(0), "{name}:\n{}", past.stderr);
        // `_FORTIFY_SOURCE` belongs to glibc, MinGW and macOS, not to the
        // MSVC STL's C runtime.
        if !matches!(compiler, Compiler::Msvc | Compiler::ClangCl)
            && !(cfg!(windows) && compiler == Compiler::Clang)
        {
            let copy = hardened.cuno(&["run", "--release", "--compiler", name, "--", "copy"]);
            // glibc's and MinGW's `_FORTIFY_SOURCE` say so; macOS's traps
            // (SIGTRAP) without a message, which stack protection, aborting,
            // does not do.
            let fortified = if cfg!(target_os = "macos") {
                copy.stderr.contains("signal 5 (SIGTRAP)")
            } else {
                copy.stderr.contains("buffer overflow detected")
            };
            assert!(
                copy.code != Some(0) && fortified,
                "{name}: the copy was not caught by _FORTIFY_SOURCE\n{}",
                copy.stderr
            );
        }
    },
    [
        #[cfg(windows)]
        msvc = Msvc,
        clang = Clang,
        #[cfg(windows)]
        clang_cl = ClangCl,
        #[cfg(any(windows, target_os = "linux"))]
        gcc = Gcc,
        #[cfg(target_os = "macos")]
        apple_clang = AppleClang,
    ]
}
