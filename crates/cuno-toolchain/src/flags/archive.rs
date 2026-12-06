//! Making a static library from objects: the tool beside each compiler's
//! driver, its arguments and the file it writes, row by row from
//! `docs/en/specs/build.md`, "Building a library".

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::compiler::CompilerKind;
use crate::{Target, TargetOs};

/// The tool that makes a static library for `target` from objects
/// compiled by `program`: on Windows the toolset's `lib.exe` beside cl,
/// LLVM's `llvm-lib` beside either Clang (which builds for the MSVC ABI),
/// and the `ar` beside GCC; on Linux the `ar` beside either compiler
/// (`docs/en/specs/build.md`, "Building a library"). Taken from beside the
/// driver, so it is the copy of the toolchain the compile used, whichever
/// copy was chosen.
pub fn archiver(target: Target, kind: CompilerKind, program: &Path) -> PathBuf {
    let name = match (target.os(), kind) {
        (TargetOs::Windows, CompilerKind::Msvc) => "lib",
        (TargetOs::Windows, CompilerKind::Clang | CompilerKind::ClangCl) => "llvm-lib",
        (TargetOs::Windows, CompilerKind::Gcc) | (TargetOs::Linux, _) => "ar",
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
/// MSVC ABI and `lib<name>.a` for GCC; on Linux `lib<name>.a`
/// (`docs/en/specs/build.md`, "Building a library" and "Output").
pub fn static_library_file(target: Target, kind: CompilerKind, name: &str) -> String {
    match target.os() {
        TargetOs::Windows => match kind {
            CompilerKind::Msvc | CompilerKind::Clang | CompilerKind::ClangCl => {
                format!("{name}.lib")
            }
            CompilerKind::Gcc => format!("lib{name}.a"),
        },
        TargetOs::Linux => format!("lib{name}.a"),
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
                CompilerKind::Msvc | CompilerKind::Clang | CompilerKind::ClangCl => {
                    format!("{name}.lib")
                }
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
        (TargetOs::Windows, CompilerKind::Clang | CompilerKind::ClangCl) => vec![out],
        (TargetOs::Windows, CompilerKind::Gcc) | (TargetOs::Linux, _) => {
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
    /// Mutation: give clang `lib.exe` or GCC `<name>.lib`, give llvm-lib
    /// `/NOLOGO` or lib.exe none, or put the objects before the output; this
    /// test fails.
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
                archiver(windows(), kind, &dir.join(driver)),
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
            archiver(linux, CompilerKind::Gcc, Path::new("/usr/bin/gcc")),
            Path::new("/usr/bin/ar")
        );
    }

    /// On Linux both compilers archive with the `ar` beside them, `rcs`
    /// and the library before the objects: Clang there has no `llvm-lib`,
    /// and its LTO objects are indexed by `ar` through the linker plugin
    /// (`docs/en/specs/build.md`, "Building a library").
    ///
    /// Mutation: give a Linux Clang `llvm-lib` or its `/OUT:`; this test
    /// fails.
    #[test]
    fn a_linux_static_library_is_made_by_ar() {
        let linux = Target::native(HostOs::Linux).unwrap();
        let objects = [PathBuf::from("a.o"), PathBuf::from("b.o")];
        for (kind, driver) in [
            (CompilerKind::Clang, "/usr/bin/clang"),
            (CompilerKind::Gcc, "/usr/bin/gcc"),
        ] {
            assert_eq!(
                archiver(linux, kind, Path::new(driver)),
                Path::new("/usr/bin/ar")
            );
            assert_eq!(
                archive_args(linux, kind, &objects, Path::new("libm.a")),
                ["rcs", "libm.a", "a.o", "b.o"].map(OsString::from)
            );
        }
    }
}
