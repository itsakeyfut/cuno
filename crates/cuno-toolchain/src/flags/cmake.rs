//! What CMake is told about a compiler, so that a library it builds from a
//! recipe is built as cuno builds a package with that compiler
//! (`docs/en/specs/dependencies.md`, "Building"). Each compiler's values are
//! defined here, beside the flags cuno itself passes it, so a new compiler
//! is handled in one place.

use std::path::{Path, PathBuf};

use crate::compiler::CompilerKind;
use crate::flags::{Runtime, Sanitizer};
use crate::{BinaryFormat, Target, triple};

/// The compiler settings CMake is given.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CMakeCompiler {
    /// `CMAKE_C_COMPILER`.
    pub c: PathBuf,
    /// `CMAKE_CXX_COMPILER`.
    pub cxx: PathBuf,
    /// `CMAKE_<LANG>_COMPILER_TARGET`: the triple cuno's own compiles name,
    /// for a driver that takes one, so CMake does not build for the
    /// driver's default; none where cuno names none (Linux).
    pub target: Option<&'static str>,
    /// `CMAKE_MSVC_RUNTIME_LIBRARY` for the package's runtime on a Windows
    /// target; it reaches the compilers of the MSVC ABI and is unused by
    /// GCC. None for Linux, which has no MSVC runtime.
    pub msvc_runtime: Option<&'static str>,
    /// `CMAKE_*_LINKER_FLAGS`: on a Windows target, GCC's own runtime
    /// linked statically whatever `runtime` is, as cuno links it, so a DLL
    /// it builds needs no `libstdc++-6.dll` beside the program; on Linux,
    /// with `runtime = "static"`, GCC's runtime and the C++ standard
    /// library linked in, as cuno's own Linux links are, glibc staying
    /// shared (`docs/en/specs/build.md`, "Settings and flags", "Linking").
    /// Driver switches, which CMake puts before the objects, so none names
    /// a library.
    pub link_flags: String,
    /// `CMAKE_POSITION_INDEPENDENT_CODE=ON`: on Linux a static library is
    /// built position-independent, as cuno builds its own, so a shared
    /// library can link it (`docs/en/specs/build.md`, "Settings and
    /// flags"); Windows has no such thing to ask for.
    pub position_independent: bool,
    /// `CMAKE_OSX_ARCHITECTURES`: on macOS the CPU cuno builds for, so
    /// CMake does not take another (`docs/en/specs/dependencies.md`,
    /// "Building"); elsewhere none.
    pub osx_architectures: Option<&'static str>,
}

/// What CMake is told for `kind` at `program` building for `target` with
/// the package's `runtime`.
pub fn cmake_compiler(
    kind: CompilerKind,
    program: &Path,
    target: Target,
    runtime: Runtime,
) -> CMakeCompiler {
    // Exhaustive matches, so a new target or compiler must define what CMake
    // is told.
    let format = target.format();
    let msvc_runtime = match format {
        BinaryFormat::Coff => Some(match runtime {
            Runtime::Dynamic => "MultiThreadedDLL",
            Runtime::Static => "MultiThreaded",
        }),
        BinaryFormat::Elf | BinaryFormat::MachO => None,
    };
    // What cuno's own Linux link takes for `runtime`, C++ included, so a
    // recipe's library is linked as the program using it is.
    let elf_link_flags = super::link::linux_runtime_args(runtime, true).join(" ");
    let (gcc_link_flags, clang_link_flags) = match format {
        // A MinGW DLL statically links GCC's runtime whatever `runtime` is,
        // as cuno's own link does (`gcc_runtime_args`), here with `-static`.
        BinaryFormat::Coff => ("-static".to_owned(), String::new()),
        BinaryFormat::Elf => (elf_link_flags.clone(), elf_link_flags),
        // `runtime = "static"` is refused on macOS before any recipe is
        // built.
        BinaryFormat::MachO => (String::new(), String::new()),
    };
    let position_independent = match format {
        BinaryFormat::Coff => false,
        BinaryFormat::Elf | BinaryFormat::MachO => true,
    };
    let osx_architectures = match format {
        BinaryFormat::MachO => Some("arm64"),
        BinaryFormat::Coff | BinaryFormat::Elf => None,
    };
    let (cxx, target, link_flags) = match kind {
        // The C++ driver cuno's own C++ link takes where it needs one, on
        // Windows too: `clang.exe` gives `clang++.exe`, `clang-18`
        // `clang++-18`, so the library is built by the version cuno chose.
        CompilerKind::Msvc => (program.to_owned(), None, String::new()),
        CompilerKind::ClangCl => (program.to_owned(), triple(target, kind), String::new()),
        CompilerKind::Clang | CompilerKind::AppleClang => (
            kind.cxx_driver(program),
            triple(target, kind),
            clang_link_flags,
        ),
        CompilerKind::Gcc => (kind.cxx_driver(program), None, gcc_link_flags),
    };
    CMakeCompiler {
        c: program.to_owned(),
        cxx,
        target,
        msvc_runtime,
        link_flags,
        position_independent,
        osx_architectures,
    }
}

/// What a recipe's CMake build is given for the root package's
/// `sanitizers`, so that its code is checked as the package's is and links
/// with it (`docs/en/specs/dependencies.md`, "Building").
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CMakeSanitizers {
    /// The sanitizer flags cuno's own compiles take, without cl's
    /// `/Oi /wd5072`, as one CMake list (`;` between them) for the recipe's
    /// C and C++.
    pub compile: Option<String>,
    /// What the recipe's links of shared libraries and programs take, each
    /// one argument (`docs/en/specs/build.md`, "Sanitizers").
    pub link: Vec<String>,
}

/// [`CMakeSanitizers`] for `kind` building for `target` with `runtime`;
/// `sanitizer_dir` is the runtime directory a recipe's link names: clang-cl's
/// AddressSanitizer libraries on Windows, the shared runtime on Linux.
pub(crate) fn cmake_sanitizers(
    kind: CompilerKind,
    target: Target,
    runtime: Runtime,
    sanitizers: crate::flags::Sanitizers,
    sanitizer_dir: Option<&Path>,
) -> CMakeSanitizers {
    let Some(compile) = super::sanitize::sanitize_flag(kind, sanitizers) else {
        return CMakeSanitizers::default();
    };
    let link = match (kind, target.format()) {
        // link.exe finds the libraries from the objects.
        (CompilerKind::Msvc, _) => Vec::new(),
        // CMake links clang-cl's objects with lld-link itself, not through
        // clang-cl, which would add AddressSanitizer's libraries by name and
        // its thunk for the C runtime. The objects name
        // UndefinedBehaviorSanitizer's libraries themselves.
        (CompilerKind::ClangCl, BinaryFormat::Coff) => (sanitizers.iter())
            .flat_map(|sanitizer| match sanitizer {
                Sanitizer::Address => sanitizer_dir.map_or_else(Vec::new, |dir| {
                    let thunk = match runtime {
                        Runtime::Dynamic => "clang_rt.asan_dynamic_runtime_thunk-x86_64.lib",
                        Runtime::Static => "clang_rt.asan_static_runtime_thunk-x86_64.lib",
                    };
                    vec![
                        dir.join("clang_rt.asan_dynamic-x86_64.lib")
                            .display()
                            .to_string(),
                        format!("/wholearchive:{}", dir.join(thunk).display()),
                    ]
                }),
                // clang-cl has no ThreadSanitizer; it is refused before.
                Sanitizer::Undefined | Sanitizer::Thread => Vec::new(),
            })
            .collect(),
        (CompilerKind::ClangCl, _) => Vec::new(),
        // CMake links through the driver, which takes its flag; Linux
        // clang's links use the shared runtime, as cuno's own do, and the
        // recipe's helper programs find it through RUNPATH too. The RUNPATH
        // is one `SHELL:` item, as CMake merges repeated `-Xlinker` options
        // and a `-Wl,` one would split a comma in the directory.
        (CompilerKind::Clang | CompilerKind::AppleClang | CompilerKind::Gcc, _) => {
            // GCC emits most UndefinedBehaviorSanitizer checks at link time
            // under LTO, and reads the link's setting for them.
            let mut link = vec![compile.clone()];
            link.extend(super::sanitize::stop_on_undefined(sanitizers).map(str::to_owned));
            let shared =
                super::sanitize::shared_runtime_args(target, kind, sanitizers, sanitizer_dir);
            if let (false, Some(dir)) = (shared.is_empty(), sanitizer_dir) {
                link.push("-shared-libsan".to_owned());
                link.push(format!(
                    "SHELL:-Xlinker -rpath -Xlinker \"{}\"",
                    dir.display()
                ));
            }
            link
        }
    };
    // The compile options are one CMake list, which `add_compile_options`
    // takes as one option each.
    let compile = std::iter::once(compile.as_str())
        .chain(super::sanitize::stop_on_undefined(sanitizers))
        .collect::<Vec<_>>()
        .join(";");
    CMakeSanitizers {
        compile: Some(compile),
        link,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each compiler's C++ driver, target and runtime link flags, and the
    /// runtime's name for every compiler of the MSVC ABI.
    ///
    /// Mutations:
    /// - give clang its C driver for C++
    /// - give GCC no static runtime
    /// - leave a target off clang or clang-cl
    /// - swap the runtimes
    ///
    /// Each makes this test fail.
    #[test]
    fn each_compiler_tells_cmake_what_cuno_compiles_with() {
        let at = |name: &str| Path::new("C:/T").join(name);
        let msvc = cmake_compiler(
            CompilerKind::Msvc,
            &at("cl.exe"),
            windows(),
            Runtime::Dynamic,
        );
        assert_eq!(
            (msvc.cxx, msvc.target, msvc.link_flags.as_str()),
            (at("cl.exe"), None, "")
        );
        assert_eq!(msvc.msvc_runtime, Some("MultiThreadedDLL"));
        let clang = cmake_compiler(
            CompilerKind::Clang,
            &at("clang.exe"),
            windows(),
            Runtime::Static,
        );
        assert_eq!(clang.cxx, at("clang++.exe"));
        assert_eq!(clang.target, Some("x86_64-pc-windows-msvc"));
        assert_eq!(clang.msvc_runtime, Some("MultiThreaded"));
        let clang_cl = cmake_compiler(
            CompilerKind::ClangCl,
            &at("clang-cl.exe"),
            windows(),
            Runtime::Dynamic,
        );
        assert_eq!(
            (clang_cl.cxx, clang_cl.target),
            (at("clang-cl.exe"), Some("x86_64-pc-windows-msvc"))
        );
        let gcc = cmake_compiler(
            CompilerKind::Gcc,
            &at("gcc.exe"),
            windows(),
            Runtime::Dynamic,
        );
        assert_eq!((gcc.c, gcc.cxx), (at("gcc.exe"), at("g++.exe")));
        assert_eq!((gcc.target, gcc.link_flags.as_str()), (None, "-static"));
    }

    /// CMake's C++ compiler is the driver cuno's own C++ link names, on
    /// every target: a versioned Windows `clang-18.exe` is `clang++-18.exe`
    /// as on Linux, and GCC's is `g++` named as `gcc` is
    /// ([`CompilerKind::cxx_driver`]).
    ///
    /// Mutation: name Windows Clang's C++ driver without `cxx_driver` (the
    /// plain `clang++` beside it); this test fails.
    #[test]
    fn cmake_s_cxx_driver_is_the_link_s() {
        let windows_clang = cmake_compiler(
            CompilerKind::Clang,
            Path::new("C:/T/clang-18.exe"),
            windows(),
            Runtime::Dynamic,
        );
        assert_eq!(windows_clang.cxx, Path::new("C:/T/clang++-18.exe"));
        for host in [crate::HostOs::Windows, crate::HostOs::Linux] {
            let target = Target::native(host).unwrap();
            for (kind, program) in [
                (CompilerKind::Gcc, "/T/gcc-13"),
                (CompilerKind::Clang, "/T/clang-18"),
            ] {
                let program = Path::new(program);
                assert_eq!(
                    cmake_compiler(kind, program, target, Runtime::Dynamic).cxx,
                    kind.cxx_driver(program),
                    "{kind:?} {host:?}"
                );
            }
        }
    }

    fn windows() -> Target {
        Target::native(crate::HostOs::Windows).unwrap()
    }

    /// On Linux CMake is told no target for either Clang, as cuno's own
    /// compiles name none.
    ///
    /// Mutation: give a Linux clang or clang-cl `x86_64-pc-windows-msvc`;
    /// this test fails.
    #[test]
    fn cmake_is_told_no_target_on_linux() {
        let linux = Target::native(crate::HostOs::Linux).unwrap();
        for kind in CompilerKind::ALL {
            let told = cmake_compiler(kind, Path::new("/usr/bin/cc"), linux, Runtime::Dynamic);
            assert_eq!(told.target, None, "{kind:?}");
        }
    }

    /// On macOS CMake is told arm64 and no target, for both Clangs, with
    /// the C++ driver beside each, no MSVC runtime and position-independent
    /// code; elsewhere no architecture is named (`docs/en/specs/dependencies.md`,
    /// "Building").
    ///
    /// Mutation: leave `CMAKE_OSX_ARCHITECTURES` out on macOS, name one
    /// elsewhere, or give macOS a target; this test fails.
    #[test]
    fn cmake_is_told_arm64_on_macos() {
        let macos = Target::native(crate::HostOs::Macos).unwrap();
        for kind in [CompilerKind::AppleClang, CompilerKind::Clang] {
            let told = cmake_compiler(kind, Path::new("/usr/bin/clang"), macos, Runtime::Dynamic);
            assert_eq!(told.osx_architectures, Some("arm64"), "{kind:?}");
            assert_eq!(told.target, None, "{kind:?}");
            assert_eq!(told.cxx, Path::new("/usr/bin/clang++"), "{kind:?}");
            assert_eq!(told.msvc_runtime, None, "{kind:?}");
            assert!(told.position_independent, "{kind:?}");
        }
        for host in [crate::HostOs::Windows, crate::HostOs::Linux] {
            let target = Target::native(host).unwrap();
            let told = cmake_compiler(
                CompilerKind::Clang,
                Path::new("clang"),
                target,
                Runtime::Dynamic,
            );
            assert_eq!(told.osx_architectures, None, "{host:?}");
        }
    }

    /// On Linux GCC and Clang link GCC's runtime and the C++ standard
    /// library into what they build with `runtime = "static"` and nothing
    /// with `dynamic`, as cuno's own Linux links do (glibc is never linked
    /// statically); every static library is position-independent; no MSVC
    /// runtime is named (`docs/en/specs/dependencies.md`, "Building").
    ///
    /// Mutations:
    /// - give Linux GCC `-static`
    /// - leave the static runtime off either compiler
    /// - link the static runtime for `dynamic`
    /// - drop the position-independent code on Linux, or ask for it on Windows
    /// - name an MSVC runtime on Linux
    ///
    /// Each makes this test fail.
    #[test]
    fn linux_links_the_runtime_as_cuno_does() {
        let linux = Target::native(crate::HostOs::Linux).unwrap();
        for kind in [CompilerKind::Gcc, CompilerKind::Clang] {
            for (runtime, flags) in [
                (Runtime::Dynamic, ""),
                (Runtime::Static, "-static-libgcc -static-libstdc++"),
            ] {
                let told = cmake_compiler(kind, Path::new("/usr/bin/gcc"), linux, runtime);
                assert_eq!(
                    (
                        told.link_flags.as_str(),
                        told.msvc_runtime,
                        told.position_independent
                    ),
                    (flags, None, true),
                    "{kind:?} {runtime:?}"
                );
            }
        }
        for kind in CompilerKind::ALL {
            let told = cmake_compiler(kind, Path::new("C:/T/cl.exe"), windows(), Runtime::Static);
            assert!(!told.position_independent, "{kind:?}");
        }
    }

    /// On Linux CMake's C++ compiler for Clang is the `clang++` of the
    /// version cuno chose, as cuno's own C++ link uses.
    ///
    /// Mutation: name the unversioned `clang++` beside it; this test fails.
    #[test]
    fn a_linux_clang_builds_cxx_with_its_own_version() {
        let linux = Target::native(crate::HostOs::Linux).unwrap();
        let told = cmake_compiler(
            CompilerKind::Clang,
            Path::new("/usr/bin/clang-22"),
            linux,
            Runtime::Dynamic,
        );
        assert_eq!(
            (told.c, told.cxx),
            (
                PathBuf::from("/usr/bin/clang-22"),
                PathBuf::from("/usr/bin/clang++-22")
            )
        );
    }

    /// A recipe's CMake is given the root package's sanitizers. Every
    /// compiler gets the compile flag, for address and undefined alike. At
    /// link:
    /// - MSVC gets nothing, because its link finds the libraries itself.
    /// - clang-cl, which CMake links with lld-link, gets AddressSanitizer's
    ///   library and the thunk for the C runtime by name, and nothing for
    ///   UndefinedBehaviorSanitizer alone, whose libraries its objects name.
    /// - The drivers CMake links through, Apple's included, get the
    ///   driver's flag.
    ///
    /// Without sanitizers, nothing is given at all.
    ///
    /// Mutations:
    /// - drop a compiler's flags
    /// - pick the wrong thunk
    /// - give clang-cl AddressSanitizer's libraries for undefined alone
    /// - give Apple clang none
    /// - leave UndefinedBehaviorSanitizer's stop out of the compile or out of
    ///   a driver's link
    /// - give Linux clang's recipes no `-shared-libsan` or no RUNPATH, or
    ///   give them to GCC
    ///
    /// Each makes this test fail.
    #[test]
    fn recipes_take_the_sanitizers_as_each_compiler_links_them() {
        use crate::flags::Sanitizers;
        let address = [crate::flags::Sanitizer::Address]
            .into_iter()
            .collect::<crate::flags::Sanitizers>();
        let undefined = [crate::flags::Sanitizer::Undefined]
            .into_iter()
            .collect::<crate::flags::Sanitizers>();
        let both = [
            crate::flags::Sanitizer::Address,
            crate::flags::Sanitizer::Undefined,
        ]
        .into_iter()
        .collect::<crate::flags::Sanitizers>();
        let dir = Path::new("C:/Program Files/LLVM/lib/clang/22/lib/windows");
        let given = |kind, target, runtime, sanitizers| {
            cmake_sanitizers(kind, target, runtime, sanitizers, Some(dir))
        };
        let linux = Target::native(crate::HostOs::Linux).unwrap();
        let macos = Target::native(crate::HostOs::Macos).unwrap();
        let msvc = given(CompilerKind::Msvc, windows(), Runtime::Dynamic, address);
        assert_eq!(
            (msvc.compile.as_deref(), msvc.link),
            (Some("/fsanitize=address"), Vec::<String>::new())
        );
        let lib = dir
            .join("clang_rt.asan_dynamic-x86_64.lib")
            .display()
            .to_string();
        let thunk = |name: &str| format!("/wholearchive:{}", dir.join(name).display());
        for (runtime, name) in [
            (
                Runtime::Dynamic,
                "clang_rt.asan_dynamic_runtime_thunk-x86_64.lib",
            ),
            (
                Runtime::Static,
                "clang_rt.asan_static_runtime_thunk-x86_64.lib",
            ),
        ] {
            let clang_cl = given(CompilerKind::ClangCl, windows(), runtime, address);
            assert_eq!(clang_cl.compile.as_deref(), Some("-fsanitize=address"));
            assert_eq!(clang_cl.link, [lib.clone(), thunk(name)]);
            // With UndefinedBehaviorSanitizer too, AddressSanitizer's
            // libraries are named all the same.
            let clang_cl = given(CompilerKind::ClangCl, windows(), runtime, both);
            assert_eq!(clang_cl.link, [lib.clone(), thunk(name)]);
        }
        let clang_cl = given(
            CompilerKind::ClangCl,
            windows(),
            Runtime::Dynamic,
            undefined,
        );
        assert_eq!(
            (clang_cl.compile.as_deref(), clang_cl.link),
            (
                Some("-fsanitize=undefined;-fno-sanitize-recover=undefined"),
                Vec::<String>::new()
            )
        );
        for (kind, target) in [
            (CompilerKind::Clang, windows()),
            (CompilerKind::Gcc, linux),
            (CompilerKind::AppleClang, macos),
        ] {
            let told = given(kind, target, Runtime::Dynamic, both);
            assert_eq!(
                (told.compile.as_deref(), told.link),
                (
                    Some("-fsanitize=address,undefined;-fno-sanitize-recover=undefined"),
                    vec![
                        "-fsanitize=address,undefined".to_owned(),
                        "-fno-sanitize-recover=undefined".to_owned()
                    ]
                ),
                "{kind:?}"
            );
        }
        // Linux clang's links use the shared runtime, its directory in
        // RUNPATH as one `SHELL:` item, for one sanitizer alone too; with
        // no directory found, the driver's flag alone, as before.
        for sanitizers in [both, address, undefined] {
            let flags: Vec<String> = std::iter::once(
                crate::flags::sanitize::sanitize_flag(CompilerKind::Clang, sanitizers).unwrap(),
            )
            .chain(crate::flags::sanitize::stop_on_undefined(sanitizers).map(str::to_owned))
            .collect();
            let mut shared = flags.clone();
            shared.extend([
                "-shared-libsan".to_owned(),
                format!("SHELL:-Xlinker -rpath -Xlinker \"{}\"", dir.display()),
            ]);
            assert_eq!(
                given(CompilerKind::Clang, linux, Runtime::Dynamic, sanitizers).link,
                shared
            );
            assert_eq!(
                cmake_sanitizers(
                    CompilerKind::Clang,
                    linux,
                    Runtime::Dynamic,
                    sanitizers,
                    None
                )
                .link,
                flags
            );
        }
        assert_eq!(
            given(
                CompilerKind::Clang,
                windows(),
                Runtime::Dynamic,
                Sanitizers::default()
            ),
            CMakeSanitizers::default()
        );
    }
}
