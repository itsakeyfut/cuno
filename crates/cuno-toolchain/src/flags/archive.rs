//! Making a static library from objects: the tool beside each compiler's
//! driver, its arguments and the file it writes, row by row from
//! `docs/en/specs/build.md`, "Building a library".

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::compiler::CompilerKind;
use crate::{Target, TargetOs};

/// The tool that makes a static library for `target` from objects
/// compiled by `program`. On Windows: the toolset's `lib.exe` beside cl,
/// LLVM's `llvm-lib` beside either Clang (which builds for the MSVC ABI),
/// and the `ar` beside GCC. On Linux: the `ar` beside GCC, and for Clang
/// the `llvm-ar` beside it, named with the driver's version suffix
/// (`clang-22` gives `llvm-ar-22`); when `exists` finds no such file, the
/// `ar` beside Clang, or else `ar` on `PATH` (`docs/en/specs/build.md`,
/// "Building a library"). The tool is taken from beside the driver, so it
/// belongs to the same copy of the toolchain as the compiler that was
/// chosen.
pub fn archiver(
    target: Target,
    kind: CompilerKind,
    program: &Path,
    exists: &dyn Fn(&Path) -> bool,
) -> PathBuf {
    let name = match (target.os(), kind) {
        (TargetOs::Windows, CompilerKind::Msvc) => "lib",
        (TargetOs::Windows, CompilerKind::Clang | CompilerKind::ClangCl) => "llvm-lib",
        // Apple Clang's own `ar`, beside it in Xcode's tools (build.md,
        // "Building a library"); the others are not available on macOS,
        // nor Apple Clang elsewhere.
        (_, CompilerKind::AppleClang)
        | (_, CompilerKind::Gcc)
        | (TargetOs::Linux | TargetOs::Macos, CompilerKind::Msvc | CompilerKind::ClangCl) => "ar",
        (TargetOs::Linux | TargetOs::Macos, CompilerKind::Clang) => {
            // binutils' `ar` indexes LTO objects with whichever LLVM
            // plugin the system installed, which need not read this
            // Clang's (build.md, "Building a library").
            let file = program.file_name().unwrap_or_default().to_string_lossy();
            let suffix = file.strip_prefix("clang").unwrap_or_default();
            let suffix = suffix.strip_prefix("++").unwrap_or(suffix);
            let llvm_ar = program.with_file_name(format!("llvm-ar{suffix}"));
            if exists(&llvm_ar) {
                return llvm_ar;
            }
            let ar = program.with_file_name("ar");
            return if exists(&ar) { ar } else { PathBuf::from("ar") };
        }
    };
    let mut name = OsString::from(name);
    if let Some(ext) = program.extension() {
        name.push(".");
        name.push(ext);
    }
    program.with_file_name(name)
}

/// The file name of the static library `name` built with `kind` for
/// `target`: on Windows `<name>.lib` for the compilers that build for the
/// MSVC ABI and `lib<name>.a` for GCC; on Linux and macOS `lib<name>.a`
/// (`docs/en/specs/build.md`, "Building a library" and "Output").
pub fn static_library_file(target: Target, kind: CompilerKind, name: &str) -> String {
    match target.os() {
        TargetOs::Windows => match kind {
            CompilerKind::Msvc
            | CompilerKind::Clang
            | CompilerKind::ClangCl
            | CompilerKind::AppleClang => format!("{name}.lib"),
            CompilerKind::Gcc => format!("lib{name}.a"),
        },
        TargetOs::Linux | TargetOs::Macos => format!("lib{name}.a"),
    }
}

/// The file names of a shared library (`docs/en/specs/build.md`, "Building
/// a library" and "Output").
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SharedLibraryFiles {
    /// The file a program loads at run time, the DLL or the `.so`, which a
    /// build places beside the executables rather than in `lib/` with the
    /// static libraries.
    pub shared: String,
    /// Its import library, which programs link with in its place; none on
    /// Linux, where they link with the library itself.
    pub import: Option<String>,
    /// Its program database; none on Linux. GCC on Windows writes none, and
    /// is never given it.
    pub pdb: Option<String>,
}

/// The files of the shared library `name` built with `kind` for `target`.
pub fn shared_library_files(target: Target, kind: CompilerKind, name: &str) -> SharedLibraryFiles {
    match target.os() {
        TargetOs::Windows => {
            let import = match kind {
                CompilerKind::Msvc
                | CompilerKind::Clang
                | CompilerKind::ClangCl
                | CompilerKind::AppleClang => format!("{name}.lib"),
                CompilerKind::Gcc => format!("lib{name}.dll.a"),
            };
            SharedLibraryFiles {
                shared: format!("{name}.dll"),
                import: Some(import),
                pdb: Some(format!("{name}.pdb")),
            }
        }
        TargetOs::Linux => SharedLibraryFiles {
            shared: format!("lib{name}.so"),
            import: None,
            pdb: None,
        },
        TargetOs::Macos => SharedLibraryFiles {
            shared: format!("lib{name}.dylib"),
            import: None,
            pdb: None,
        },
    }
}

/// The [`archiver`]'s arguments to make `library` from `objects` for
/// `target`, in that order. `ar` adds to an archive that is already there:
/// whoever runs this removes `library` first.
pub fn archive_args(
    target: Target,
    kind: CompilerKind,
    objects: &[PathBuf],
    library: &Path,
) -> Vec<OsString> {
    let mut out = OsString::from("/OUT:");
    out.push(library);
    let mut args: Vec<OsString> = match (target.os(), kind) {
        // lib.exe prints its banner unless told not to; llvm-lib prints none.
        (TargetOs::Windows, CompilerKind::Msvc) => vec!["/NOLOGO".into(), out],
        (
            TargetOs::Windows,
            CompilerKind::Clang | CompilerKind::ClangCl | CompilerKind::AppleClang,
        ) => vec![out],
        (TargetOs::Windows, CompilerKind::Gcc) | (TargetOs::Linux | TargetOs::Macos, _) => {
            vec!["rcs".into(), library.into()]
        }
    };
    args.extend(objects.iter().map(OsString::from));
    args
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::HostOs;

    fn windows() -> Target {
        Target::native(HostOs::Windows).unwrap()
    }

    /// Each compiler's tool, file name and arguments, as the table in
    /// build.md, "Building a library", gives them.
    ///
    /// Mutations:
    /// - give clang `lib.exe`
    /// - give GCC `<name>.lib`
    /// - give llvm-lib `/NOLOGO`, or give lib.exe no `/NOLOGO`
    /// - put the objects before the output
    ///
    /// Each makes this test fail.
    #[test]
    fn each_compiler_archives_with_the_tool_beside_it() {
        let objects = [PathBuf::from("a.obj"), PathBuf::from("b.obj")];
        let cases = [
            (
                CompilerKind::Msvc,
                "cl.exe",
                "lib.exe",
                "m.lib",
                &["/NOLOGO", "/OUT:out", "a.obj", "b.obj"][..],
            ),
            (
                CompilerKind::ClangCl,
                "clang-cl.exe",
                "llvm-lib.exe",
                "m.lib",
                &["/OUT:out", "a.obj", "b.obj"][..],
            ),
            (
                CompilerKind::Clang,
                "clang.exe",
                "llvm-lib.exe",
                "m.lib",
                &["/OUT:out", "a.obj", "b.obj"][..],
            ),
            (
                CompilerKind::Gcc,
                "gcc.exe",
                "ar.exe",
                "libm.a",
                &["rcs", "out", "a.obj", "b.obj"][..],
            ),
        ];
        let dir = Path::new("bin");
        for (kind, driver, tool, file, args) in cases {
            assert_eq!(
                archiver(windows(), kind, &dir.join(driver), &|_| false),
                dir.join(tool),
                "{kind:?}"
            );
            assert_eq!(static_library_file(windows(), kind, "m"), file, "{kind:?}");
            let got = archive_args(windows(), kind, &objects, Path::new("out"));
            assert_eq!(
                got,
                args.iter().map(OsString::from).collect::<Vec<_>>(),
                "{kind:?}"
            );
        }
    }

    /// A DLL is `<name>.dll` with every compiler; its import library is
    /// `<name>.lib` for the MSVC ABI and `lib<name>.dll.a` for GCC.
    ///
    /// Mutation: give GCC `<name>.lib` or the MSVC ABI `lib<name>.dll.a`;
    /// this test fails.
    #[test]
    fn a_shared_library_is_a_dll_and_its_import_library() {
        for kind in [
            CompilerKind::Msvc,
            CompilerKind::Clang,
            CompilerKind::ClangCl,
        ] {
            assert_eq!(
                shared_library_files(windows(), kind, "m"),
                SharedLibraryFiles {
                    shared: "m.dll".into(),
                    import: Some("m.lib".into()),
                    pdb: Some("m.pdb".into()),
                }
            );
        }
        assert_eq!(
            shared_library_files(windows(), CompilerKind::Gcc, "m"),
            SharedLibraryFiles {
                shared: "m.dll".into(),
                import: Some("libm.dll.a".into()),
                pdb: Some("m.pdb".into()),
            }
        );
    }

    /// On Linux every compiler names a static library `lib<name>.a` and a
    /// shared one `lib<name>.so`, with no import library and no PDB
    /// (`docs/en/specs/build.md`, "Output").
    ///
    /// Mutation: give Linux `.dll`, `<name>.lib` or an import library; this
    /// test fails.
    #[test]
    fn a_linux_library_is_named_lib_name() {
        let linux = Target::native(HostOs::Linux).unwrap();
        for kind in [
            CompilerKind::Msvc,
            CompilerKind::Clang,
            CompilerKind::ClangCl,
            CompilerKind::Gcc,
        ] {
            assert_eq!(static_library_file(linux, kind, "m"), "libm.a", "{kind:?}");
            assert_eq!(
                shared_library_files(linux, kind, "m"),
                SharedLibraryFiles {
                    shared: "libm.so".into(),
                    import: None,
                    pdb: None,
                },
                "{kind:?}"
            );
        }
    }

    /// A driver with no extension names a tool with none.
    ///
    /// Mutation: always add `.exe`; this test fails.
    #[test]
    fn a_driver_without_an_extension_names_a_tool_without_one() {
        let linux = Target::native(HostOs::Linux).unwrap();
        assert_eq!(
            archiver(linux, CompilerKind::Gcc, Path::new("/usr/bin/gcc"), &|_| {
                true
            }),
            Path::new("/usr/bin/ar")
        );
    }

    /// On Linux both compilers archive with `rcs` and the library before
    /// the objects, GCC with the `ar` beside it (`docs/en/specs/build.md`,
    /// "Building a library").
    ///
    /// Mutation: give a Linux Clang `llvm-lib` or its `/OUT:`, or GCC
    /// `llvm-ar`; this test fails.
    #[test]
    fn a_linux_static_library_is_made_with_rcs() {
        let linux = Target::native(HostOs::Linux).unwrap();
        let objects = [PathBuf::from("a.o"), PathBuf::from("b.o")];
        for kind in [CompilerKind::Clang, CompilerKind::Gcc] {
            assert_eq!(
                archive_args(linux, kind, &objects, Path::new("libm.a")),
                ["rcs", "libm.a", "a.o", "b.o"].map(OsString::from)
            );
        }
        assert_eq!(
            archiver(
                linux,
                CompilerKind::Gcc,
                Path::new("/usr/bin/gcc-13"),
                &|_| true
            ),
            Path::new("/usr/bin/ar")
        );
    }

    /// A Linux Clang archives with the `llvm-ar` beside it, named with its
    /// version suffix; where there is none, with the `ar` beside it, and
    /// where there is none either, with `ar` on `PATH`: binutils' `ar`
    /// indexes LTO objects with whichever LLVM plugin the system has
    /// (`docs/en/specs/build.md`, "Building a library").
    ///
    /// Mutation: drop the version suffix, use `ar` while `llvm-ar` is
    /// there, or skip either fallback; this test fails.
    #[test]
    fn a_linux_clang_archives_with_its_own_llvm_ar() {
        let linux = Target::native(HostOs::Linux).unwrap();
        let with = |driver: &str, there: &[&str]| {
            archiver(linux, CompilerKind::Clang, Path::new(driver), &|p| {
                there.iter().any(|t| p == Path::new(t))
            })
        };
        let every = [
            "/usr/bin/llvm-ar",
            "/usr/bin/llvm-ar-22",
            "/usr/lib/llvm-22/bin/llvm-ar",
            "/usr/bin/ar",
        ];
        for (driver, wanted) in [
            ("/usr/bin/clang", "/usr/bin/llvm-ar"),
            ("/usr/bin/clang-22", "/usr/bin/llvm-ar-22"),
            ("/usr/bin/clang++-22", "/usr/bin/llvm-ar-22"),
            ("/usr/lib/llvm-22/bin/clang", "/usr/lib/llvm-22/bin/llvm-ar"),
        ] {
            assert_eq!(with(driver, &every), Path::new(wanted), "{driver}");
        }
        assert_eq!(
            with("/usr/bin/clang-18", &["/usr/bin/llvm-ar", "/usr/bin/ar"]),
            Path::new("/usr/bin/ar")
        );
        assert_eq!(
            with("/usr/lib/llvm-22/bin/clang", &["/usr/bin/ar"]),
            Path::new("ar")
        );
    }

    /// macOS names a static library `lib<name>.a` and a shared one
    /// `lib<name>.dylib`, with no import library or PDB
    /// (`docs/en/specs/build.md`, "Building a library").
    ///
    /// Mutation: give macOS Linux's `.so` or Windows's names; this test
    /// fails.
    #[test]
    fn macos_libraries_are_a_and_dylib() {
        let macos = Target::native(HostOs::Macos).unwrap();
        for kind in [CompilerKind::AppleClang, CompilerKind::Clang] {
            assert_eq!(static_library_file(macos, kind, "m"), "libm.a");
            assert_eq!(
                shared_library_files(macos, kind, "m"),
                SharedLibraryFiles {
                    shared: "libm.dylib".into(),
                    import: None,
                    pdb: None,
                }
            );
        }
    }
}
