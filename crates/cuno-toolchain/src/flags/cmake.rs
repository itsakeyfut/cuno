//! What CMake is told about a compiler, so that a library it builds from a
//! recipe is built as cuno builds a package with that compiler
//! (`docs/en/specs/dependencies.md`, "Building"). Each compiler's answer is
//! here, beside the flags cuno gives it itself, so a new compiler answers
//! once.

use std::path::{Path, PathBuf};

use crate::compiler::CompilerKind;
use crate::flags::Runtime;
use crate::{BinaryFormat, Target, triple};

/// A compiler as CMake is to use it.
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
    pub link_flags: &'static str,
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
    // Matches, so a new target or compiler has to say what CMake is told.
    let format = target.format();
    let msvc_runtime = match format {
        BinaryFormat::Coff => Some(match runtime {
            Runtime::Dynamic => "MultiThreadedDLL",
            Runtime::Static => "MultiThreaded",
        }),
        BinaryFormat::Elf | BinaryFormat::MachO => None,
    };
    let elf_link_flags = match runtime {
        Runtime::Dynamic => "",
        Runtime::Static => "-static-libgcc -static-libstdc++",
    };
    let (gcc_link_flags, clang_link_flags) = match format {
        BinaryFormat::Coff => ("-static", ""),
        BinaryFormat::Elf => (elf_link_flags, elf_link_flags),
        // `runtime = "static"` is refused on macOS before any recipe is
        // built.
        BinaryFormat::MachO => ("", ""),
    };
    // The C++ driver cuno's own C++ link uses: on Linux `clang-18` gives
    // `clang++-18`, so the library is built by the version cuno chose.
    let clang_cxx = match format {
        BinaryFormat::Coff => sibling(program, "clang++"),
        BinaryFormat::Elf | BinaryFormat::MachO => kind.link_driver(target, program, true),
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
        CompilerKind::Msvc => (program.to_owned(), None, ""),
        CompilerKind::ClangCl => (program.to_owned(), triple(target, kind), ""),
        CompilerKind::Clang | CompilerKind::AppleClang => {
            (clang_cxx, triple(target, kind), clang_link_flags)
        }
        CompilerKind::Gcc => (
            kind.link_driver(target, program, true),
            None,
            gcc_link_flags,
        ),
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

/// `name` beside `program`, with its extension.
fn sibling(program: &Path, name: &str) -> PathBuf {
    let mut file = std::ffi::OsString::from(name);
    if let Some(ext) = program.extension() {
        file.push(".");
        file.push(ext);
    }
    program.with_file_name(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each compiler's C++ driver, target and runtime link flags, and the
    /// runtime's name for every compiler of the MSVC ABI.
    ///
    /// Mutation: give clang its C driver for C++, give GCC no static
    /// runtime, leave a target off clang or clang-cl, or swap the runtimes;
    /// this test fails.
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
            (msvc.cxx, msvc.target, msvc.link_flags),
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
        assert_eq!((gcc.target, gcc.link_flags), (None, "-static"));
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
    /// Mutation: give Linux GCC `-static`, leave the static runtime off
    /// either compiler, link it for `dynamic`, drop the position-independent
    /// code on Linux or ask for it on Windows, or name an MSVC runtime on
    /// Linux; this test fails.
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
                        told.link_flags,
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
}
