//! What CMake is told about a compiler, so that a library it builds from a
//! recipe is built as cuno builds a package with that compiler
//! (`docs/en/specs/dependencies.md`, "Building"). Each compiler's answer is
//! here, beside the flags cuno gives it itself, so a new compiler answers
//! once.

use std::path::{Path, PathBuf};

use crate::compiler::CompilerKind;
use crate::flags::Runtime;
use crate::{Target, TargetOs, triple};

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
    /// it builds needs no `libstdc++-6.dll` beside the program; none on
    /// Linux, where cuno links no runtime statically, glibc included
    /// (`docs/en/specs/build.md`, "Settings and flags"). Driver switches,
    /// which CMake puts before the objects, so none names a library.
    pub link_flags: &'static str,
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
    let windows = match target.os() {
        TargetOs::Windows => true,
        TargetOs::Linux => false,
    };
    let msvc_runtime = windows.then_some(match runtime {
        Runtime::Dynamic => "MultiThreadedDLL",
        Runtime::Static => "MultiThreaded",
    });
    let gcc_link_flags = if windows { "-static" } else { "" };
    let (cxx, target, link_flags) = match kind {
        CompilerKind::Msvc => (program.to_owned(), None, ""),
        CompilerKind::ClangCl => (program.to_owned(), triple(target, kind), ""),
        CompilerKind::Clang => (sibling(program, "clang++"), triple(target, kind), ""),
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

    /// On Linux no compiler links anything statically, GCC included, as
    /// cuno's own Linux link does not (glibc is never linked statically),
    /// and no MSVC runtime is named, whatever the runtime
    /// (`docs/en/specs/dependencies.md`, "Building").
    ///
    /// Mutation: give Linux GCC `-static`, or name an MSVC runtime on
    /// Linux; this test fails.
    #[test]
    fn nothing_is_linked_statically_on_linux() {
        let linux = Target::native(crate::HostOs::Linux).unwrap();
        for kind in CompilerKind::ALL {
            for runtime in [Runtime::Dynamic, Runtime::Static] {
                let told = cmake_compiler(kind, Path::new("/usr/bin/gcc"), linux, runtime);
                assert_eq!(
                    (told.link_flags, told.msvc_runtime),
                    ("", None),
                    "{kind:?} {runtime:?}"
                );
            }
        }
    }
}
