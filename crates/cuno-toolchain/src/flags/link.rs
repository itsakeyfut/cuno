//! The link step's arguments, row by row from `docs/en/specs/build.md`,
//! "Settings and flags". Linking goes through the compiler driver, so each
//! driver adds its own C runtime libraries.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use super::compile::target_switch;
use super::{BuildSettings, Linker, OptLevel, ProfileSettings, Runtime, Sanitizers, Subsystem};
use crate::compiler::{CompilerKind, Family};
use crate::{BinaryFormat, Target, TargetOs, Version};

/// What one link of the build is made from.
#[derive(Clone, Copy, Debug)]
pub struct LinkInput<'a> {
    /// The driver.
    pub kind: CompilerKind,
    /// What it links for: the triple an LLVM driver is told, and the
    /// runtime GCC links.
    pub target: Target,
    /// Its version: GCC links `libstdc++exp` from 14 (`build.md`, "Settings
    /// and flags").
    pub version: Version,
    /// The resolved build settings (`links`, `lib-dirs`, `link-flags`).
    pub build: &'a BuildSettings,
    /// The resolved profile (`debug-info`, `lto`, and `opt-level` for LTO).
    pub profile: &'a ProfileSettings,
    /// What the link makes.
    pub output: Linked<'a>,
    /// Whether any of its objects is C++, which GCC links with `g++` and
    /// its C++ runtime.
    pub cxx: bool,
    /// Where a macOS link with LTO and debug information keeps its LTO
    /// object, which the debug information points at; other links ignore
    /// it (`docs/en/specs/build.md`, "Linking").
    pub lto_object: &'a Path,
    /// Where the installed libraries it links are loaded from, which a
    /// macOS or Linux link also records as rpaths (RUNPATH on Linux), so
    /// the library loads from where it is installed; Windows links ignore
    /// them (`docs/en/specs/dependencies.md`, "System libraries (Vulkan SDK,
    /// etc.)").
    pub run_dirs: &'a [PathBuf],
    /// Where the sanitizer runtime is ([`super::sanitizer_dir_for_driver_link`]).
    /// Windows clang links AddressSanitizer's libraries from it by name when
    /// the C runtime is the DLL, because its driver would pick the static C
    /// runtime's libraries; Linux clang writes it into RUNPATH.
    pub sanitizer_dir: Option<&'a Path>,
    /// Whether it links a test executable that counts which lines run
    /// (`docs/en/specs/testing.md`, "Coverage").
    pub coverage: bool,
}

/// Whether the link is MSVC's incremental one (`docs/en/specs/build.md`,
/// "Incremental linking"), which the build must also know: a library that
/// changed makes it remove the linker's `.ilk` first.
///
/// Only an unoptimized MSVC executable with debug information qualifies.
/// In an optimized program every call would go through the jump table.
/// `/PROFILE`, AddressSanitizer, `/LTCG` and the `link-flags` in
/// `CANCELS_INCREMENTAL` make link.exe ignore `/INCREMENTAL` with a
/// warning on every link, which `/WX` turns into a failure. A DLL never
/// qualifies: cuno removes its import library before each link, so
/// link.exe sees changed exports and links it in full.
pub fn links_incrementally(input: &LinkInput<'_>) -> bool {
    let profile = input.profile;
    input.kind == CompilerKind::Msvc
        && profile.debug_info
        && matches!(input.output, Linked::Executable { .. })
        && profile.opt_level == OptLevel::O0
        && !input.coverage
        && !profile.sanitize.address
        && !profile.lto
        && !input.build.link_flags.iter().any(|flag| {
            let flag = flag.to_ascii_uppercase();
            CANCELS_INCREMENTAL.iter().any(|c| flag.starts_with(c))
        })
}

/// The link.exe options that make it ignore `/INCREMENTAL`, as written in
/// upper case, matched at the start of a `link-flags` entry.
const CANCELS_INCREMENTAL: [&str; 6] = [
    "/OPT:REF", "/OPT:ICF", "/OPT:LBR", "/ORDER:", "/LTCG", "/PROFILE",
];

/// The `-fuse-ld` a GCC or Clang link for Linux gets for `linker`: none
/// for the driver's own (`docs/en/specs/build.md`, "The linker on Linux").
/// Every link takes it, in every profile, so a program does not change
/// linker, and with it which archive member a symbol comes from, between
/// profiles.
fn fuse_ld(linker: Linker) -> Option<&'static str> {
    match linker {
        Linker::Default => None,
        Linker::Mold => Some("-fuse-ld=mold"),
        Linker::Lld => Some("-fuse-ld=lld"),
    }
}

/// What a link makes (`docs/en/specs/build.md`, "Linking" and "Building a
/// library").
#[derive(Clone, Copy, Debug)]
pub enum Linked<'a> {
    /// An executable, started as its `[[bin]] subsystem` says.
    Executable {
        /// Its `[[bin]] subsystem`.
        subsystem: Subsystem,
        /// Whether it links the body of a shared library's package, which
        /// exports, so that it is told to write no import library of its
        /// own (`docs/en/specs/build.md`, "Linking").
        of_shared: bool,
        /// Where the shared libraries it loads sit, relative to its own
        /// directory: `""` beside it, `"../../.."` for a test executable.
        /// A Linux link records it as `$ORIGIN` followed by it; Windows
        /// has no such record and finds DLLs beside the executable or on
        /// `PATH` (`docs/en/specs/build.md`, "Linking").
        libraries_at: &'a str,
    },
    /// A shared library, with its import library at `import` and, with
    /// debug information, its PDB at `pdb`: both beside the static
    /// libraries rather than the DLL, where an executable of the same name
    /// would write its own. A target without them has neither
    /// (`docs/en/specs/build.md`, "Output").
    Shared {
        /// The import library, where the target has one.
        import: Option<&'a Path>,
        /// The program database, where the target has one.
        pdb: Option<&'a Path>,
    },
}

/// The files the linker may take `lib` from, for a `links` entry built
/// with `kind` for `target`, in the order it tries them in each directory.
/// On Windows: `<lib>.lib` for the compilers that build for the MSVC ABI
/// (the MSVC and clang-cl link commands name it, and lld resolves clang's
/// `-l<lib>` to it), and the seven names MinGW's `ld` tries for
/// `-l<lib>` (as `-Wl,--verbose` lists its attempts). On Linux, the shared
/// library before the static one, as `ld` and lld search for `-l<lib>`.
/// The build looks for them in `lib-dirs` to relink when one changes
/// (`docs/en/specs/build.md`, "Deciding what changed"), so a compiler
/// that names libraries differently must be handled here.
pub fn library_files(target: Target, kind: CompilerKind, lib: &str) -> Vec<String> {
    files_on(target.os(), kind, lib)
}

/// [`library_files`] for a target on `os`.
fn files_on(os: TargetOs, kind: CompilerKind, lib: &str) -> Vec<String> {
    match os {
        TargetOs::Windows => match kind {
            CompilerKind::Msvc
            | CompilerKind::ClangCl
            | CompilerKind::Clang
            | CompilerKind::AppleClang => vec![format!("{lib}.lib")],
            CompilerKind::Gcc => vec![
                format!("lib{lib}.dll.a"),
                format!("{lib}.dll.a"),
                format!("lib{lib}.a"),
                format!("{lib}.lib"),
                format!("lib{lib}.lib"),
                format!("lib{lib}.dll"),
                format!("{lib}.dll"),
            ],
        },
        TargetOs::Linux => vec![format!("lib{lib}.so"), format!("lib{lib}.a")],
        // Apple's `ld` takes the `.dylib` before the `.a` in each directory.
        TargetOs::Macos => vec![format!("lib{lib}.dylib"), format!("lib{lib}.a")],
    }
}

/// The `links` name whose library file is `file`, as some compiler on
/// some system looks it up ([`library_files`], read backwards):
/// `user32` for `user32.lib`, `m` for `libm.so`, `libm.a` or `libm.dylib`,
/// `z` for `libz.dll.a`, `libssl` for `libssl.lib`. `None` for a file name
/// no compiler looks for, or one whose remaining name is not plain
/// (`docs/en/specs/manifest.md`, `links`).
///
/// Where a file reads as more than one name, the longest suffix decides
/// (`libz.dll.a` is `z`, not `z.dll`), then the name more compilers find
/// it by: `libssl.lib` is `libssl`, which the MSVC ABI's compilers and
/// MinGW's GCC all find, not `ssl`, which MinGW's alone does.
pub fn library_name(file: &str) -> Option<&str> {
    // Only an ASCII name is plain, and the cuts below are by byte.
    if !file.is_ascii() {
        return None;
    }
    // A match, so a new compiler has to be added to this list.
    let kinds = [
        CompilerKind::Msvc,
        CompilerKind::Clang,
        CompilerKind::ClangCl,
        CompilerKind::Gcc,
        CompilerKind::AppleClang,
    ];
    let _every_kind = |kind: CompilerKind| match kind {
        CompilerKind::Msvc
        | CompilerKind::Clang
        | CompilerKind::ClangCl
        | CompilerKind::Gcc
        | CompilerKind::AppleClang => (),
    };
    let lower = file.to_ascii_lowercase();
    // Each name the file reads as: its suffix's length, how many compilers
    // find the file by it, and its prefix's length.
    let mut names: Vec<(&str, usize, usize, usize)> = Vec::new();
    for os in [TargetOs::Windows, TargetOs::Linux, TargetOs::Macos] {
        for kind in kinds {
            for pattern in files_on(os, kind, "\0") {
                let (prefix, suffix) = pattern.split_once('\0').expect("the name is in it");
                let Some(stem) = lower
                    .strip_prefix(prefix)
                    .and_then(|rest| rest.strip_suffix(suffix))
                else {
                    continue;
                };
                let name = &file[prefix.len()..prefix.len() + stem.len()];
                // Not a flag (`-lfoo.lib`), nor a hidden file's name.
                let plain = !name.is_empty()
                    && !name.starts_with(['-', '.'])
                    && name
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"_-+.".contains(&b));
                if !plain {
                    continue;
                }
                match names.iter_mut().find(|n| n.0 == name) {
                    Some(known) => known.2 += 1,
                    None => names.push((name, suffix.len(), 1, prefix.len())),
                }
            }
        }
    }
    names
        .into_iter()
        .max_by_key(|&(_, suffix, compilers, prefix)| (suffix, compilers, prefix))
        .map(|(name, ..)| name)
}

/// What GCC links besides the objects and `links` for `target`, for either
/// `runtime` (`docs/en/specs/build.md`, "Settings and flags").
///
/// On Windows, its own runtime and `winpthread`, statically: their DLLs are
/// not part of Windows. `-lstdc++` comes before `-lwinpthread`, which
/// resolves what libstdc++ uses; `-Bdynamic` after them leaves the
/// libraries the driver adds (UCRT's) as they are. From GCC 14, C++ also
/// links `libstdc++exp`, which holds the code MinGW's libstdc++ uses for
/// `std::print` to write to a terminal; before 14 there is no `<print>`
/// to need it.
///
/// On Linux, nothing: the driver's defaults, its runtime being part of the
/// system.
fn gcc_runtime_args(target: Target, cxx: bool, version: Version) -> Vec<&'static str> {
    match target.os() {
        TargetOs::Windows => {}
        TargetOs::Linux | TargetOs::Macos => return Vec::new(),
    }
    let mut args = vec!["-static-libgcc"];
    if cxx {
        args.push("-static-libstdc++");
    }
    args.push("-Wl,-Bstatic");
    if cxx {
        if version.major >= 14 {
            args.push("-lstdc++exp");
        }
        args.push("-lstdc++");
    }
    args.extend(["-lwinpthread", "-Wl,-Bdynamic"]);
    args
}

/// What `runtime` asks of a Linux link, GCC's and Clang's alike, of a
/// program or a shared library: with `static`, GCC's runtime and, for C++,
/// the C++ standard library are linked into it, so it runs where the
/// runtime it was built with is not installed; glibc stays shared
/// (`docs/en/specs/build.md`, "Linking").
pub(super) fn linux_runtime_args(runtime: Runtime, cxx: bool) -> Vec<&'static str> {
    match (runtime, cxx) {
        (Runtime::Dynamic, _) => vec![],
        (Runtime::Static, false) => vec!["-static-libgcc"],
        (Runtime::Static, true) => vec!["-static-libgcc", "-static-libstdc++"],
    }
}

/// The argument recording, in a Linux program or shared library, where the
/// shared libraries it loads are: `$ORIGIN`, its own directory, followed
/// by `relative` when that is not empty.
fn rpath(relative: &str) -> String {
    rpath_from("$ORIGIN", relative)
}

/// The argument recording, from `origin` (Linux's `$ORIGIN`, macOS's
/// `@executable_path` or `@loader_path`), where the shared libraries are.
fn rpath_from(origin: &str, relative: &str) -> String {
    if relative.is_empty() {
        format!("-Wl,-rpath,{origin}")
    } else {
        format!("-Wl,-rpath,{origin}/{relative}")
    }
}

/// Asks GNU `ld` to write the rpath as RUNPATH, which some distributions'
/// `ld` does not by default (`docs/en/specs/build.md`, "Linking").
const NEW_DTAGS: &str = "-Wl,--enable-new-dtags";

/// `dirs` as rpaths, each through `-Xlinker` as one argument. Unlike the
/// rpaths cuno derives (`$ORIGIN`, `@executable_path`, `@loader_path`),
/// these are where an installation is, found through an environment
/// variable, and `-Wl,-rpath,<dir>` would split one holding a comma into
/// several linker arguments.
fn push_run_dirs(args: &mut Vec<OsString>, dirs: &[PathBuf]) {
    for dir in dirs {
        args.extend(["-Xlinker", "-rpath", "-Xlinker"].map(OsString::from));
        args.push(dir.into());
    }
}

/// The arguments for the driver to link `objects` into `exe` (or the DLL,
/// as `input.output` says): the driver's own switches, the objects and the
/// output, then the linker's arguments (after `/link` for MSVC and
/// clang-cl), with `link-flags` last. Arguments that carry a path go to the
/// linker with `-Xlinker` rather than `-Wl,`, which splits at commas.
pub fn link_args(input: &LinkInput<'_>, objects: &[PathBuf], exe: &Path) -> Vec<OsString> {
    let build = input.build;
    let profile = input.profile;
    // lld optimises at level 2 when it runs LTO unless told the level.
    let lto_level = match profile.opt_level {
        OptLevel::O0 => "0",
        OptLevel::O1 => "1",
        OptLevel::O2 | OptLevel::Size => "2",
        OptLevel::O3 => "3",
    };
    let format = input.target.format();
    let mut args: Vec<OsString> = Vec::new();
    let push = |args: &mut Vec<OsString>, flags: &[&str]| {
        args.extend(flags.iter().map(OsString::from));
    };

    let shared = match input.output {
        Linked::Executable { .. } => None,
        Linked::Shared { import, pdb } => Some((import, pdb)),
    };
    match input.kind {
        CompilerKind::Msvc | CompilerKind::ClangCl if shared.is_some() => {
            push(&mut args, &["/LD"]);
        }
        CompilerKind::Clang | CompilerKind::AppleClang | CompilerKind::Gcc if shared.is_some() => {
            push(&mut args, &["-shared"]);
        }
        CompilerKind::Msvc
        | CompilerKind::ClangCl
        | CompilerKind::Clang
        | CompilerKind::AppleClang
        | CompilerKind::Gcc => {}
    }
    match input.kind {
        CompilerKind::Msvc => push(&mut args, &["/nologo"]),
        CompilerKind::ClangCl => {
            push(&mut args, &["/nologo", "-fuse-ld=lld"]);
            if profile.lto {
                push(&mut args, &["-flto"]);
            }
            // The driver picks the sanitizers' libraries for the C runtime
            // it is told, the static one otherwise (build.md, "Sanitizers").
            if profile.sanitize.any() {
                push(
                    &mut args,
                    &[match build.runtime {
                        Runtime::Dynamic => "/MD",
                        Runtime::Static => "/MT",
                    }],
                );
            }
        }
        CompilerKind::Clang | CompilerKind::AppleClang | CompilerKind::Gcc => {}
    }
    // Every driver but MSVC's links the sanitizers' runtime when told to;
    // link.exe finds it from the objects. Windows clang's driver links the
    // static C runtime's AddressSanitizer libraries whatever it is told, so
    // for the DLL runtime they are named explicitly (build.md, "Sanitizers").
    match input.kind {
        CompilerKind::Msvc => {}
        CompilerKind::ClangCl
        | CompilerKind::Clang
        | CompilerKind::AppleClang
        | CompilerKind::Gcc => {
            let by_name = match (input.kind, format, build.runtime, input.sanitizer_dir) {
                (CompilerKind::Clang, BinaryFormat::Coff, Runtime::Dynamic, Some(dir))
                    if profile.sanitize.address =>
                {
                    Some(dir)
                }
                _ => None,
            };
            let driver = Sanitizers {
                address: profile.sanitize.address && by_name.is_none(),
                ..profile.sanitize
            };
            if let Some(flag) = super::compile::sanitize_flag(input.kind, driver) {
                args.push(flag.into());
            }
            // Linux clang's runtime is shared by every link, found through
            // RUNPATH (build.md, "Sanitizers").
            for arg in super::compile::shared_runtime_args(
                input.target,
                input.kind,
                profile.sanitize,
                input.sanitizer_dir,
            ) {
                args.push(arg.into());
            }
            // testing.md, "Coverage": the driver links the counting runtime.
            if input.coverage {
                push(&mut args, super::compile::coverage_flags(input.kind).1);
            }
            if let Some(dir) = by_name {
                args.push(dir.join("clang_rt.asan_dynamic-x86_64.lib").into());
                let mut thunk = OsString::from("-Wl,-wholearchive:");
                thunk.push(dir.join("clang_rt.asan_dynamic_runtime_thunk-x86_64.lib"));
                args.push(thunk);
            }
        }
    }
    match input.kind {
        CompilerKind::Msvc | CompilerKind::ClangCl => {}
        CompilerKind::Clang | CompilerKind::AppleClang => {
            // `-fms-runtime-lib` is left out: the objects already record which C
            // runtime they use, and the linker follows them.
            // On Linux, no target: the driver's default is the one cuno
            // builds for (toolchain.md, "Linux"); and no lld, which the
            // system may not have, since its own `ld` links as well.
            args.extend(target_switch(input.target, input.kind).map(OsString::from));
            // On macOS the driver's own, Apple's `ld` (build.md, "Linking").
            match format {
                BinaryFormat::Coff => push(&mut args, &["-fuse-ld=lld"]),
                BinaryFormat::Elf => args.extend(fuse_ld(build.linker).map(OsString::from)),
                BinaryFormat::MachO => {}
            }
            if profile.debug_info {
                push(&mut args, &["-g"]);
            }
            if profile.lto {
                push(&mut args, &["-flto"]);
                // The driver hands the level to its LTO plugin
                // (`-plugin-opt=O<n>`), which otherwise optimises at 2;
                // lld for COFF is told it after the objects.
                // Apple's `ld` takes `-O<n>` but does not pass it on to
                // libLTO, which does take `-mllvm` arguments (build.md,
                // "Linking").
                match format {
                    BinaryFormat::Elf => args.push(format!("-O{lto_level}").into()),
                    BinaryFormat::MachO => {
                        args.push(format!("-Wl,-mllvm,-O{lto_level}").into());
                        // Apple's `ld` otherwise writes the LTO object to a
                        // temporary file it removes, which the debug
                        // information then points at (build.md, "Linking").
                        // A path, so through `-Xlinker`.
                        if profile.debug_info {
                            push(&mut args, &["-Xlinker", "-object_path_lto", "-Xlinker"]);
                            args.push(input.lto_object.into());
                        }
                    }
                    BinaryFormat::Coff => {}
                }
            }
        }
        CompilerKind::Gcc => {
            if format == BinaryFormat::Elf {
                args.extend(fuse_ld(build.linker).map(OsString::from));
            }
            if profile.debug_info {
                push(&mut args, &["-g"]);
            }
            // At link time GCC optimises at the level the objects were
            // compiled at, so no level is given; `auto` runs it in
            // parallel, where plain `-flto` warns that it runs serially.
            if profile.lto {
                push(&mut args, &["-flto=auto"]);
            }
        }
    }

    args.extend(objects.iter().map(OsString::from));

    match input.kind {
        // The GNU-style drivers: clang linking with lld for the MSVC ABI,
        // and MinGW's GCC with its own ld.
        CompilerKind::Clang | CompilerKind::AppleClang | CompilerKind::Gcc => {
            args.extend(["-o".into(), exe.into()]);
            for lib in &build.links {
                args.push(format!("-l{lib}").into());
            }
            for dir in &build.lib_dirs {
                let mut arg = OsString::from("-L");
                arg.push(dir);
                args.push(arg);
            }
            let gcc = input.kind == CompilerKind::Gcc;
            match (input.output, gcc, format) {
                // Every Linux and macOS link ends with where the installed
                // libraries it links are, after cuno's own rpath, so a
                // library beside the program still comes first
                // (dependencies.md, "System libraries (Vulkan SDK, etc.)").
                //
                // Linux has no subsystem and no import library: an
                // executable records where its shared libraries are, and a
                // shared library its own name and where those it loads
                // are, as RUNPATH whatever the distribution's `ld` defaults
                // to. The reasons for each, and for passing `$ORIGIN` to `ld` as
                // written, are in build.md, "Linking" and "Building a library".
                (Linked::Executable { libraries_at, .. }, _, BinaryFormat::Elf) => {
                    args.push(rpath(libraries_at).into());
                    push_run_dirs(&mut args, input.run_dirs);
                    args.push(NEW_DTAGS.into());
                }
                (Linked::Shared { .. }, _, BinaryFormat::Elf) => {
                    let name = exe.file_name().unwrap_or_default().to_string_lossy();
                    args.push(format!("-Wl,-soname,{name}").into());
                    args.push(rpath("").into());
                    push_run_dirs(&mut args, input.run_dirs);
                    args.push(NEW_DTAGS.into());
                }
                // macOS: a library is found through the user's rpath, and
                // finds what it loads beside itself (build.md, "Building a
                // library" and "Linking").
                (Linked::Executable { libraries_at, .. }, _, BinaryFormat::MachO) => {
                    args.push(rpath_from("@executable_path", libraries_at).into());
                    push_run_dirs(&mut args, input.run_dirs);
                }
                (Linked::Shared { .. }, _, BinaryFormat::MachO) => {
                    let name = exe.file_name().unwrap_or_default().to_string_lossy();
                    args.push(format!("-Wl,-install_name,@rpath/{name}").into());
                    args.push(rpath_from("@loader_path", "").into());
                    push_run_dirs(&mut args, input.run_dirs);
                }
                (
                    Linked::Executable {
                        subsystem,
                        of_shared,
                        ..
                    },
                    gcc,
                    BinaryFormat::Coff,
                ) => {
                    push(
                        &mut args,
                        match (subsystem, gcc) {
                            (Subsystem::Console, false) => &["-Wl,/subsystem:console"][..],
                            (Subsystem::Windows, false) => {
                                &["-Wl,/subsystem:windows", "-Wl,/entry:mainCRTStartup"]
                            }
                            // MinGW's start-up code calls `main` for either.
                            (Subsystem::Console, true) => &["-mconsole"],
                            (Subsystem::Windows, true) => &["-mwindows"],
                        },
                    );
                    // lld would write an import library of the executable's
                    // name; `ld` writes none unless asked.
                    if of_shared && !gcc {
                        push(&mut args, &["-Wl,/noimplib"]);
                    }
                }
                (Linked::Shared { import, .. }, true, BinaryFormat::Coff) => {
                    if let Some(import) = import {
                        args.extend(["-Xlinker".into(), "--out-implib".into()]);
                        args.extend(["-Xlinker".into(), import.into()]);
                    }
                }
                (Linked::Shared { import, pdb }, false, BinaryFormat::Coff) => {
                    if let Some(import) = import {
                        let mut arg = OsString::from("/implib:");
                        arg.push(import);
                        args.extend(["-Xlinker".into(), arg]);
                    }
                    if let Some(pdb) = pdb.filter(|_| profile.debug_info) {
                        let mut arg = OsString::from("/pdb:");
                        arg.push(pdb);
                        args.extend(["-Xlinker".into(), arg]);
                    }
                }
            }
            // On macOS `runtime = "static"` is refused before linking, and
            // `dynamic` is the driver's default.
            match format {
                BinaryFormat::Elf => {
                    push(&mut args, &linux_runtime_args(build.runtime, input.cxx));
                }
                BinaryFormat::Coff | BinaryFormat::MachO => {}
            }
            if gcc {
                push(
                    &mut args,
                    &gcc_runtime_args(input.target, input.cxx, input.version),
                );
            } else if profile.lto {
                match format {
                    BinaryFormat::Coff => {
                        args.push(format!("-Wl,/opt:lldlto={lto_level}").into());
                    }
                    BinaryFormat::Elf | BinaryFormat::MachO => {}
                }
            }
            // `-Xlinker`, not `-Wl,`, which would split a flag at its commas.
            for flag in &build.link_flags {
                args.extend(["-Xlinker".into(), flag.into()]);
            }
            return args;
        }
        CompilerKind::Msvc | CompilerKind::ClangCl => {}
    }

    let mut out = OsString::from("/Fe:");
    out.push(exe);
    args.push(out);
    // Everything after `/link` goes to the linker itself.
    args.push("/link".into());
    // testing.md, "Coverage": link.exe keeps what the counting is later put
    // in from.
    if input.coverage && input.kind == CompilerKind::Msvc {
        push(&mut args, super::compile::coverage_flags(input.kind).1);
    }
    for lib in &build.links {
        // The first name is the one cl and clang-cl are given.
        args.push(
            library_files(input.target, input.kind, lib)
                .remove(0)
                .into(),
        );
    }
    for dir in &build.lib_dirs {
        let mut arg = OsString::from("/LIBPATH:");
        arg.push(dir);
        args.push(arg);
    }
    match input.output {
        Linked::Executable {
            subsystem,
            of_shared,
            ..
        } => {
            // Stated for console too: otherwise a program with `WinMain` and
            // no `main` is silently linked as a GUI program.
            push(
                &mut args,
                match subsystem {
                    Subsystem::Console => &["/SUBSYSTEM:CONSOLE"][..],
                    Subsystem::Windows => &["/SUBSYSTEM:WINDOWS", "/ENTRY:mainCRTStartup"],
                },
            );
            // An executable of a shared library's package links the body,
            // which exports. The linker would then write an import library of
            // the executable's name (and link.exe would also write an `.exp`
            // and print a message about it). This applies only there:
            // elsewhere a user's `/IMPLIB` must still work, and lld lets
            // `/NOIMPLIB` override it (build.md, "Linking").
            if of_shared {
                push(
                    &mut args,
                    match input.kind.family() {
                        Family::Msvc => &["/NOIMPLIB", "/NOEXP"][..],
                        Family::Llvm | Family::Gnu => &["/NOIMPLIB"],
                    },
                );
            }
        }
        Linked::Shared { import, pdb } => {
            if let Some(import) = import {
                let mut arg = OsString::from("/IMPLIB:");
                arg.push(import);
                args.push(arg);
            }
            if let Some(pdb) = pdb.filter(|_| profile.debug_info) {
                let mut arg = OsString::from("/PDB:");
                arg.push(pdb);
                args.push(arg);
                // A DLL links in full, and link.exe then deletes the `.ilk`
                // of its output's name: the package's executable's, which
                // links incrementally beside it. Naming the DLL's own beside
                // its PDB leaves the executable's alone (build.md,
                // "Incremental linking").
                if input.kind.family() == Family::Msvc {
                    let mut arg = OsString::from("/ILK:");
                    arg.push(pdb.with_extension("ilk"));
                    args.push(arg);
                }
            }
        }
    }
    if profile.debug_info {
        push(&mut args, &["/DEBUG"]);
        match input.kind.family() {
            // link.exe links incrementally under /DEBUG unless told not to;
            // lld cannot.
            Family::Msvc if links_incrementally(input) => {
                push(&mut args, &["/INCREMENTAL"]);
            }
            Family::Msvc => push(&mut args, &["/INCREMENTAL:NO"]),
            Family::Llvm | Family::Gnu => {}
        }
    }
    if profile.lto {
        match input.kind.family() {
            Family::Msvc => push(&mut args, &["/LTCG"]),
            Family::Llvm | Family::Gnu => args.push(format!("/opt:lldlto={lto_level}").into()),
        }
    }

    args.extend(build.link_flags.iter().map(OsString::from));
    args
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A library's file is read back to the name its links look for, from
    /// the same table: the longest pattern wins, and a file whose remaining
    /// name is not plain, or that matches no file pattern, maps to none
    /// (`docs/en/specs/manifest.md`, `links`).
    ///
    /// Mutations:
    /// - drop a system's patterns
    /// - keep the prefix
    /// - take the shortest suffix
    /// - prefer the name fewer compilers find (`ssl` for `libssl.lib`)
    /// - accept an empty name or a flag
    /// - refuse a `+`
    ///
    /// Each makes this test fail.
    #[test]
    fn a_library_file_reads_back_to_its_name() {
        for (file, name) in [
            ("user32.lib", Some("user32")),
            ("User32.LIB", Some("User32")),
            ("libm.a", Some("m")),
            ("libm.so", Some("m")),
            ("libm.dylib", Some("m")),
            ("libz.dll.a", Some("z")),
            ("z.dll.a", Some("z")),
            ("z.dll", Some("z")),
            ("libssl.lib", Some("libssl")),
            ("libstdc++.a", Some("stdc++")),
            ("LIBM.SO", Some("M")),
            ("-lfoo.lib", None),
            ("m", None),
            ("libm", None),
            (".lib", None),
            ("lib.so", None),
            ("ab\u{e9}.a", None),
        ] {
            assert_eq!(library_name(file), name, "{file}");
        }
    }

    /// The compilers for the MSVC ABI name a library `<lib>.lib`; GCC's
    /// `ld` tries seven names in each directory, in the order
    /// `-Wl,--verbose` lists its attempts.
    ///
    /// Mutation: name it differently for one compiler, or reorder GCC's
    /// names; this test fails.
    #[test]
    fn a_library_is_the_files_its_linker_tries() {
        for kind in CompilerKind::ALL {
            let want: Vec<&str> = match kind {
                CompilerKind::Msvc
                | CompilerKind::ClangCl
                | CompilerKind::Clang
                | CompilerKind::AppleClang => vec!["foo.lib"],
                CompilerKind::Gcc => vec![
                    "libfoo.dll.a",
                    "foo.dll.a",
                    "libfoo.a",
                    "foo.lib",
                    "libfoo.lib",
                    "libfoo.dll",
                    "foo.dll",
                ],
            };
            assert_eq!(library_files(windows(), kind, "foo"), want, "{kind:?}");
        }
    }

    /// On Linux every compiler's linker tries the shared library before the
    /// static one in each directory, as `ld` and lld search for `-l<lib>`.
    ///
    /// Mutation: make Linux `library_files` return `<lib>.lib` (or the
    /// Windows names), or put `.a` before `.so`; this test fails.
    #[test]
    fn a_linux_library_is_its_so_then_its_a() {
        for kind in CompilerKind::ALL {
            assert_eq!(
                library_files(linux(), kind, "foo"),
                ["libfoo.so", "libfoo.a"],
                "{kind:?}"
            );
        }
    }

    /// The sanitizers' link arguments: MSVC's link takes none, clang-cl is
    /// given the C runtime beside `-fsanitize`, Windows clang names
    /// AddressSanitizer's libraries for the C runtime's DLL (and keeps the
    /// driver's choice for the static one, and for `undefined`), Linux's
    /// GCC takes `-fsanitize` alone, and Linux clang adds the shared
    /// runtime with its directory in RUNPATH (`docs/en/specs/build.md`,
    /// "Sanitizers").
    ///
    /// Mutations:
    /// - give MSVC's link a flag
    /// - leave `/MD` or `-fsanitize` off clang-cl's
    /// - let Windows clang pick the libraries for the DLL
    /// - leave GCC's link without `-fsanitize`, or give it the shared runtime
    /// - leave `-shared-libsan` or the RUNPATH off Linux clang's
    ///
    /// Each makes this test fail.
    #[test]
    fn sanitizers_reach_each_link_as_it_needs() {
        let both = ProfileSettings {
            sanitize: Sanitizers {
                address: true,
                undefined: true,
            },
            ..profile()
        };
        let exe = Linked::Executable {
            subsystem: Subsystem::Console,
            of_shared: false,
            libraries_at: "",
        };
        let link =
            |target: Target, kind, build: &BuildSettings, dir: Option<&Path>| -> Vec<String> {
                let input = LinkInput {
                    kind,
                    target,
                    version: crate::Version::find_in("13.0.0").unwrap(),
                    build,
                    profile: &both,
                    output: exe,
                    cxx: false,
                    lto_object: Path::new("obj/app.lto.o"),
                    run_dirs: &[],
                    sanitizer_dir: dir,
                    coverage: false,
                };
                link_args(&input, &[PathBuf::from("a.obj")], Path::new("app.exe"))
                    .iter()
                    .map(|a| a.to_string_lossy().replace('\\', "/"))
                    .collect()
            };
        let msvc = link(windows(), CompilerKind::Msvc, &build(), None);
        assert!(!msvc.iter().any(|a| a.contains("sanitize")), "{msvc:?}");
        let clang_cl = link(windows(), CompilerKind::ClangCl, &build(), None);
        assert!(
            clang_cl.contains(&"/MD".to_owned())
                && clang_cl.contains(&"-fsanitize=address,undefined".to_owned()),
            "{clang_cl:?}"
        );
        let dir = Path::new("C:/llvm/lib/clang/22/lib/windows");
        let clang = link(windows(), CompilerKind::Clang, &build(), Some(dir));
        assert!(
            clang.contains(&"-fsanitize=undefined".to_owned()),
            "{clang:?}"
        );
        assert!(
            clang.contains(&"C:/llvm/lib/clang/22/lib/windows/clang_rt.asan_dynamic-x86_64.lib".to_owned())
                && clang.contains(
                    &"-Wl,-wholearchive:C:/llvm/lib/clang/22/lib/windows/clang_rt.asan_dynamic_runtime_thunk-x86_64.lib"
                        .to_owned()
                ),
            "{clang:?}"
        );
        let static_build = BuildSettings {
            runtime: Runtime::Static,
            linker: crate::flags::Linker::Default,
            ..build()
        };
        let clang_static = link(windows(), CompilerKind::Clang, &static_build, Some(dir));
        assert!(
            clang_static.contains(&"-fsanitize=address,undefined".to_owned())
                && !clang_static.iter().any(|a| a.contains("clang_rt")),
            "{clang_static:?}"
        );
        let gcc = link(linux(), CompilerKind::Gcc, &build(), Some(dir));
        assert!(
            gcc.contains(&"-fsanitize=address,undefined".to_owned())
                && !gcc
                    .iter()
                    .any(|a| a == "-shared-libsan" || a.contains("-rpath,C:/llvm")),
            "{gcc:?}"
        );
        let clang_cl_static = link(windows(), CompilerKind::ClangCl, &static_build, None);
        assert!(
            clang_cl_static.contains(&"/MT".to_owned()),
            "{clang_cl_static:?}"
        );
        // Linux clang links the shared runtime, its directory in RUNPATH
        // through `-Xlinker`, which a comma does not split.
        let linux_clang = link(linux(), CompilerKind::Clang, &build(), Some(dir));
        let shared = [
            "-shared-libsan".to_owned(),
            "-Xlinker".to_owned(),
            "-rpath".to_owned(),
            "-Xlinker".to_owned(),
            dir.display().to_string(),
        ];
        assert!(
            linux_clang.contains(&"-fsanitize=address,undefined".to_owned())
                && linux_clang.windows(5).any(|w| w == shared)
                && !linux_clang.iter().any(|a| a.contains("clang_rt")),
            "{linux_clang:?}"
        );
        // AddressSanitizer or UndefinedBehaviorSanitizer alone takes it too.
        for (address, undefined) in [(true, false), (false, true)] {
            let profile = ProfileSettings {
                sanitize: Sanitizers { address, undefined },
                ..profile()
            };
            let build = build();
            let one = |dir: Option<&Path>| -> Vec<String> {
                let input = LinkInput {
                    kind: CompilerKind::Clang,
                    target: linux(),
                    version: crate::Version::find_in("18.1.3").unwrap(),
                    build: &build,
                    profile: &profile,
                    output: exe,
                    cxx: false,
                    lto_object: Path::new("obj/app.lto.o"),
                    run_dirs: &[],
                    sanitizer_dir: dir,
                    coverage: false,
                };
                link_args(&input, &[PathBuf::from("a.o")], Path::new("app"))
                    .iter()
                    .map(|a| a.to_string_lossy().replace('\\', "/"))
                    .collect()
            };
            let alone = one(Some(dir));
            assert!(alone.windows(5).any(|w| w == shared), "{alone:?}");
            // Without a runtime directory, the static runtime as before.
            let none = one(None);
            assert!(!none.iter().any(|a| a == "-shared-libsan"), "{none:?}");
        }
    }

    /// Windows' clang names AddressSanitizer's libraries only when it is
    /// asked for: `undefined` alone keeps the driver's flag and no library.
    ///
    /// Mutation: name the libraries whatever the profile asks for; this
    /// test fails.
    #[test]
    fn undefined_alone_names_no_asan_library() {
        let undefined = ProfileSettings {
            sanitize: Sanitizers {
                address: false,
                undefined: true,
            },
            ..profile()
        };
        let build = build();
        let input = LinkInput {
            kind: CompilerKind::Clang,
            target: windows(),
            version: crate::Version::find_in("22.0.0").unwrap(),
            build: &build,
            profile: &undefined,
            output: Linked::Executable {
                subsystem: Subsystem::Console,
                of_shared: false,
                libraries_at: "",
            },
            cxx: false,
            lto_object: Path::new("obj/app.lto.o"),
            run_dirs: &[],
            sanitizer_dir: Some(Path::new("C:/llvm/lib/clang/22/lib/windows")),
            coverage: false,
        };
        let args: Vec<String> = link_args(&input, &[PathBuf::from("a.obj")], Path::new("app.exe"))
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert!(
            args.contains(&"-fsanitize=undefined".to_owned()),
            "{args:?}"
        );
        assert!(!args.iter().any(|a| a.contains("clang_rt")), "{args:?}");
    }

    fn windows() -> Target {
        Target::native(crate::HostOs::Windows).unwrap()
    }

    fn linux() -> Target {
        Target::native(crate::HostOs::Linux).unwrap()
    }
    use crate::flags::Runtime;

    fn build() -> BuildSettings {
        BuildSettings {
            warnings: crate::flags::Warnings::Default,
            warnings_as_errors: false,
            defines: vec![],
            include_dirs: vec![],
            links: vec![],
            lib_dirs: vec![],
            link_flags: vec![],
            flags: vec![],
            runtime: Runtime::Dynamic,
            linker: crate::flags::Linker::Default,
            exceptions: true,
            rtti: true,
        }
    }

    fn profile() -> ProfileSettings {
        ProfileSettings {
            opt_level: OptLevel::O0,
            debug_info: false,
            debug_assertions: true,
            lto: false,
            sanitize: Sanitizers::default(),
            coverage: false,
        }
    }

    fn args(
        kind: CompilerKind,
        build: &BuildSettings,
        profile: &ProfileSettings,
        subsystem: Subsystem,
    ) -> Vec<String> {
        args_for(kind, build, profile, subsystem, true)
    }

    fn args_for(
        kind: CompilerKind,
        build: &BuildSettings,
        profile: &ProfileSettings,
        subsystem: Subsystem,
        cxx: bool,
    ) -> Vec<String> {
        args_linking(
            kind,
            build,
            profile,
            Linked::Executable {
                subsystem,
                of_shared: false,
                libraries_at: "",
            },
            cxx,
        )
    }

    fn args_linking(
        kind: CompilerKind,
        build: &BuildSettings,
        profile: &ProfileSettings,
        output: Linked<'_>,
        cxx: bool,
    ) -> Vec<String> {
        args_targeting(windows(), kind, build, profile, output, cxx)
    }

    fn args_targeting(
        target: Target,
        kind: CompilerKind,
        build: &BuildSettings,
        profile: &ProfileSettings,
        output: Linked<'_>,
        cxx: bool,
    ) -> Vec<String> {
        // A GCC from before libstdc++exp, so each case's expected arguments
        // need not say which GCC; the version's own test is below.
        let input = LinkInput {
            kind,
            target,
            version: Version {
                major: 13,
                minor: 2,
                patch: 0,
            },
            build,
            profile,
            output,
            cxx,
            lto_object: Path::new("obj/app.lto.o"),
            run_dirs: &[],
            sanitizer_dir: None,
            coverage: false,
        };
        link_args(
            &input,
            &[PathBuf::from("a.obj"), PathBuf::from("b.obj")],
            Path::new("app.exe"),
        )
        .into_iter()
        .map(|a| a.into_string().unwrap())
        .collect()
    }

    /// Mutations:
    /// - drop or reorder any default link argument of any driver
    /// - leave the console subsystem unstated
    /// - pass the C runtime at link time
    /// - put the output after `/link`
    ///
    /// Each makes this test fail.
    #[test]
    fn the_defaults_give_each_drivers_link_line() {
        let (b, p) = (build(), profile());
        assert_eq!(
            args(CompilerKind::Msvc, &b, &p, Subsystem::Console),
            [
                "/nologo",
                "a.obj",
                "b.obj",
                "/Fe:app.exe",
                "/link",
                "/SUBSYSTEM:CONSOLE",
            ]
        );
        assert_eq!(
            args(CompilerKind::ClangCl, &b, &p, Subsystem::Console),
            [
                "/nologo",
                "-fuse-ld=lld",
                "a.obj",
                "b.obj",
                "/Fe:app.exe",
                "/link",
                "/SUBSYSTEM:CONSOLE",
            ]
        );
        let static_runtime = BuildSettings {
            runtime: Runtime::Static,
            linker: crate::flags::Linker::Default,
            ..build()
        };
        for b in [&b, &static_runtime] {
            assert_eq!(
                args(CompilerKind::Clang, b, &p, Subsystem::Console),
                [
                    "--target=x86_64-pc-windows-msvc",
                    "-fuse-ld=lld",
                    "a.obj",
                    "b.obj",
                    "-o",
                    "app.exe",
                    "-Wl,/subsystem:console",
                ]
            );
        }
        // GCC links its runtime and winpthread statically under either
        // runtime; only C++ takes libstdc++.
        for b in [&b, &static_runtime] {
            assert_eq!(
                args_for(CompilerKind::Gcc, b, &p, Subsystem::Console, true),
                [
                    "a.obj",
                    "b.obj",
                    "-o",
                    "app.exe",
                    "-mconsole",
                    "-static-libgcc",
                    "-static-libstdc++",
                    "-Wl,-Bstatic",
                    "-lstdc++",
                    "-lwinpthread",
                    "-Wl,-Bdynamic"
                ]
            );
            assert_eq!(
                args_for(CompilerKind::Gcc, b, &p, Subsystem::Console, false),
                [
                    "a.obj",
                    "b.obj",
                    "-o",
                    "app.exe",
                    "-mconsole",
                    "-static-libgcc",
                    "-Wl,-Bstatic",
                    "-lwinpthread",
                    "-Wl,-Bdynamic"
                ]
            );
        }
    }

    /// A GCC or Clang link for Linux gets the `-fuse-ld` of the chosen
    /// linker on every link kind and in every profile, LTO and sanitizers
    /// included, and none for the default; macOS and Windows are unchanged
    /// (`docs/en/specs/build.md`, "The linker on Linux").
    ///
    /// Mutations run, each making this test fail:
    /// - swap mold's and lld's flags, or give the default one
    /// - leave GCC out, or give macOS the flag
    /// - leave the flag off Clang's LTO links
    #[test]
    fn a_linux_link_uses_the_chosen_linker_on_every_link() {
        let args_for = |host: crate::HostOs,
                        kind: CompilerKind,
                        linker: Linker,
                        profile: &ProfileSettings,
                        output: Linked<'_>| {
            let mut b = build();
            b.linker = linker;
            let input = LinkInput {
                kind,
                target: Target::native(host).unwrap(),
                version: Version {
                    major: 13,
                    minor: 3,
                    patch: 0,
                },
                build: &b,
                profile,
                output,
                cxx: true,
                lto_object: Path::new("obj/app.lto.o"),
                run_dirs: &[],
                sanitizer_dir: None,
                coverage: false,
            };
            link_args(&input, &[PathBuf::from("a.o")], Path::new("app"))
                .into_iter()
                .map(|a| a.into_string().unwrap())
                .filter(|a| a.starts_with("-fuse-ld"))
                .collect::<Vec<_>>()
        };
        let exe = Linked::Executable {
            subsystem: Subsystem::Console,
            of_shared: false,
            libraries_at: ".",
        };
        let so = Linked::Shared {
            import: None,
            pdb: None,
        };
        let plain = profile();
        let lto = ProfileSettings {
            lto: true,
            ..profile()
        };
        let asan = ProfileSettings {
            sanitize: Sanitizers {
                address: true,
                undefined: false,
            },
            ..profile()
        };
        for kind in [CompilerKind::Gcc, CompilerKind::Clang] {
            for (name, profile) in [("plain", &plain), ("lto", &lto), ("asan", &asan)] {
                for output in [exe, so] {
                    let on = |linker| args_for(crate::HostOs::Linux, kind, linker, profile, output);
                    assert_eq!(on(Linker::Mold), ["-fuse-ld=mold"], "{kind:?} {name}");
                    assert_eq!(on(Linker::Lld), ["-fuse-ld=lld"], "{kind:?} {name}");
                    assert!(on(Linker::Default).is_empty(), "{kind:?} {name}");
                }
            }
        }
        for kind in [CompilerKind::Clang, CompilerKind::AppleClang] {
            assert!(
                args_for(crate::HostOs::Macos, kind, Linker::Mold, &plain, exe).is_empty(),
                "{kind:?}"
            );
        }
        // Windows clang links with lld whatever is chosen; the setting is
        // refused there before the link.
        assert_eq!(
            args_for(
                crate::HostOs::Windows,
                CompilerKind::Clang,
                Linker::Mold,
                &plain,
                exe
            ),
            ["-fuse-ld=lld"]
        );
    }

    /// link.exe links incrementally only in an unoptimized executable's link
    /// without `/PROFILE`, AddressSanitizer or `/LTCG`, before the user's
    /// `link-flags`; lld never does (`docs/en/specs/build.md`, "Incremental
    /// linking").
    ///
    /// Mutations run, each making this test fail:
    /// - drop the `opt-level` check, or let `opt-level = 1`, `3` or `"s"` in
    /// - drop the coverage, AddressSanitizer or LTO check, or widen the
    ///   AddressSanitizer check to any sanitizer
    /// - read the profile's `coverage` instead of the link's `/PROFILE`
    /// - let a DLL link incrementally
    /// - add `/INCREMENTAL` after `link-flags`
    /// - give clang-cl or Windows clang `/INCREMENTAL`
    /// - leave any of the cancelling `link-flags` out, or match them in
    ///   upper case only
    /// - leave a GUI or a C program out
    #[test]
    fn only_an_unoptimized_msvc_executable_without_profile_asan_or_ltcg_is_incremental() {
        let b = build();
        let dev = ProfileSettings {
            debug_info: true,
            ..profile()
        };
        let executable = Linked::Executable {
            subsystem: Subsystem::Console,
            of_shared: false,
            libraries_at: ".",
        };
        let all = |kind: CompilerKind,
                   build: &BuildSettings,
                   profile: &ProfileSettings,
                   output: Linked<'_>,
                   coverage: bool| {
            let input = LinkInput {
                kind,
                target: windows(),
                version: Version {
                    major: 19,
                    minor: 52,
                    patch: 0,
                },
                build,
                profile,
                output,
                cxx: true,
                lto_object: Path::new("obj/app.lto.o"),
                run_dirs: &[],
                sanitizer_dir: None,
                coverage,
            };
            link_args(&input, &[PathBuf::from("a.obj")], Path::new("app.exe"))
                .into_iter()
                .map(|a| a.into_string().unwrap())
                .collect::<Vec<_>>()
        };
        let linked = |profile: &ProfileSettings, output: Linked<'_>, coverage: bool| {
            all(CompilerKind::Msvc, &b, profile, output, coverage)
                .into_iter()
                .filter(|a| a.starts_with("/INCREMENTAL"))
                .collect::<Vec<_>>()
        };
        for (level, want) in [
            (OptLevel::O0, "/INCREMENTAL"),
            (OptLevel::O1, "/INCREMENTAL:NO"),
            (OptLevel::O2, "/INCREMENTAL:NO"),
            (OptLevel::O3, "/INCREMENTAL:NO"),
            (OptLevel::Size, "/INCREMENTAL:NO"),
        ] {
            let p = ProfileSettings {
                opt_level: level,
                ..dev
            };
            assert_eq!(linked(&p, executable, false), [want], "{level:?}");
        }
        let asan = ProfileSettings {
            sanitize: Sanitizers {
                address: true,
                undefined: false,
            },
            ..dev
        };
        let ubsan = ProfileSettings {
            sanitize: Sanitizers {
                address: false,
                undefined: true,
            },
            ..dev
        };
        let lto = ProfileSettings { lto: true, ..dev };
        // A coverage profile's program gets no `/PROFILE`; only its test
        // executables do.
        let coverage_profile = ProfileSettings {
            coverage: true,
            ..dev
        };
        let dll = Linked::Shared {
            import: Some(Path::new("lib/m.lib")),
            pdb: Some(Path::new("lib/m.pdb")),
        };
        let cases: [(&str, &ProfileSettings, Linked<'_>, bool, &str); 6] = [
            ("/PROFILE", &dev, executable, true, "/INCREMENTAL:NO"),
            (
                "coverage profile, no /PROFILE",
                &coverage_profile,
                executable,
                false,
                "/INCREMENTAL",
            ),
            ("address", &asan, executable, false, "/INCREMENTAL:NO"),
            ("undefined only", &ubsan, executable, false, "/INCREMENTAL"),
            ("lto", &lto, executable, false, "/INCREMENTAL:NO"),
            ("dll", &dev, dll, false, "/INCREMENTAL:NO"),
        ];
        for (name, profile, output, coverage, want) in cases {
            assert_eq!(linked(profile, output, coverage), [want], "{name}");
        }
        // A `link-flags` option that makes link.exe ignore it, in any case,
        // turns it off; others do not.
        for (flag, want) in [
            ("/OPT:REF", "/INCREMENTAL:NO"),
            ("/opt:icf", "/INCREMENTAL:NO"),
            ("/OPT:LBR", "/INCREMENTAL:NO"),
            ("/ORDER:@order.txt", "/INCREMENTAL:NO"),
            ("/LTCG", "/INCREMENTAL:NO"),
            ("/PROFILE", "/INCREMENTAL:NO"),
            ("/WX", "/INCREMENTAL"),
        ] {
            let mut with = build();
            with.link_flags = vec![flag.to_owned()];
            let args = all(CompilerKind::Msvc, &with, &dev, executable, false);
            assert_eq!(
                args.iter()
                    .filter(|a| a.starts_with("/INCREMENTAL"))
                    .collect::<Vec<_>>(),
                [want],
                "{flag}"
            );
        }
        // A GUI program and a C program link incrementally as well.
        let gui = Linked::Executable {
            subsystem: Subsystem::Windows,
            of_shared: false,
            libraries_at: ".",
        };
        assert_eq!(linked(&dev, gui, false), ["/INCREMENTAL"], "gui");
        let c_program = LinkInput {
            kind: CompilerKind::Msvc,
            target: windows(),
            version: Version {
                major: 19,
                minor: 52,
                patch: 0,
            },
            build: &b,
            profile: &dev,
            output: executable,
            cxx: false,
            lto_object: Path::new("obj/app.lto.o"),
            run_dirs: &[],
            sanitizer_dir: None,
            coverage: false,
        };
        assert!(links_incrementally(&c_program), "c");
        // The user's `link-flags` come after it, so theirs wins.
        let mut theirs = build();
        theirs.link_flags = vec!["/INCREMENTAL:NO".to_owned()];
        let args = all(CompilerKind::Msvc, &theirs, &dev, executable, false);
        assert_eq!(
            args.iter()
                .filter(|a| a.contains("INCREMENTAL"))
                .collect::<Vec<_>>(),
            ["/INCREMENTAL", "/INCREMENTAL:NO"]
        );
        assert_eq!(args.last().map(String::as_str), Some("/INCREMENTAL:NO"));
        // Without debug information link.exe does not link incrementally,
        // and lld never does.
        assert!(linked(&profile(), executable, false).is_empty());
        for kind in [CompilerKind::ClangCl, CompilerKind::Clang] {
            let args = all(kind, &b, &dev, executable, false);
            assert!(
                !args.iter().any(|a| a.contains("INCREMENTAL")),
                "{kind:?}: {args:?}"
            );
        }
    }

    /// A DLL links with each driver's switch for one, its import library
    /// named to the linker and, with debug information, its PDB beside it;
    /// no subsystem, and no `/NOIMPLIB`. Paths go to the GNU-style drivers
    /// with `-Xlinker`.
    ///
    /// Mutations:
    /// - drop `/LD` or `-shared`
    /// - drop the import library or the PDB
    /// - pass a path with `-Wl,`
    /// - keep the subsystem
    ///
    /// Each makes this test fail.
    #[test]
    fn a_dll_links_with_its_import_library() {
        let b = build();
        let debug = ProfileSettings {
            debug_info: true,
            ..profile()
        };
        let shared = Linked::Shared {
            import: Some(Path::new("lib/m.lib")),
            pdb: Some(Path::new("lib/m.pdb")),
        };
        let cases: [(CompilerKind, &[&str]); 4] = [
            (
                CompilerKind::Msvc,
                &[
                    "/LD",
                    "/nologo",
                    "a.obj",
                    "b.obj",
                    "/Fe:app.exe",
                    "/link",
                    "/IMPLIB:lib/m.lib",
                    "/PDB:lib/m.pdb",
                    "/ILK:lib/m.ilk",
                    "/DEBUG",
                    "/INCREMENTAL:NO",
                ],
            ),
            (
                CompilerKind::ClangCl,
                &[
                    "/LD",
                    "/nologo",
                    "-fuse-ld=lld",
                    "a.obj",
                    "b.obj",
                    "/Fe:app.exe",
                    "/link",
                    "/IMPLIB:lib/m.lib",
                    "/PDB:lib/m.pdb",
                    "/DEBUG",
                ],
            ),
            (
                CompilerKind::Clang,
                &[
                    "-shared",
                    "--target=x86_64-pc-windows-msvc",
                    "-fuse-ld=lld",
                    "-g",
                    "a.obj",
                    "b.obj",
                    "-o",
                    "app.exe",
                    "-Xlinker",
                    "/implib:lib/m.lib",
                    "-Xlinker",
                    "/pdb:lib/m.pdb",
                ],
            ),
            (
                CompilerKind::Gcc,
                &[
                    "-shared",
                    "-g",
                    "a.obj",
                    "b.obj",
                    "-o",
                    "app.exe",
                    "-Xlinker",
                    "--out-implib",
                    "-Xlinker",
                    "lib/m.lib",
                    "-static-libgcc",
                    "-Wl,-Bstatic",
                    "-lwinpthread",
                    "-Wl,-Bdynamic",
                ],
            ),
        ];
        for (kind, want) in cases {
            assert_eq!(
                args_linking(kind, &b, &debug, shared, false),
                want,
                "{kind:?}"
            );
        }
        // Without debug information, no PDB is named.
        for kind in CompilerKind::ALL {
            let plain = args_linking(kind, &b, &profile(), shared, false);
            assert!(
                !plain
                    .iter()
                    .any(|a| a.to_ascii_lowercase().contains("/pdb")),
                "{kind:?}: {plain:?}"
            );
        }
    }

    /// A shared library for a target without import libraries or PDBs
    /// (Linux) names neither to any driver, even with debug information.
    ///
    /// Mutation: emit `/IMPLIB:`, `/implib:`, `--out-implib` or the PDB
    /// argument with an empty path when there is none; this test fails.
    #[test]
    fn a_shared_library_without_an_import_library_names_none() {
        let debug = ProfileSettings {
            debug_info: true,
            ..profile()
        };
        let shared = Linked::Shared {
            import: None,
            pdb: None,
        };
        for kind in CompilerKind::ALL {
            let got = args_linking(kind, &build(), &debug, shared, false);
            assert!(
                !got.iter().any(|a| {
                    let a = a.to_ascii_lowercase();
                    a.contains("implib") || a.starts_with("/pdb")
                }),
                "{kind:?}: {got:?}"
            );
        }
    }

    /// An executable of a shared library's package is told to write no
    /// import library (link.exe no `.exp` either), right after its
    /// subsystem; any other executable is not, so a `/IMPLIB` in
    /// `link-flags` still makes one.
    ///
    /// Mutation: tell every executable, or none; this test fails.
    #[test]
    fn only_a_shared_packages_executable_writes_no_import_library() {
        let (b, p) = (build(), profile());
        let of_shared = Linked::Executable {
            subsystem: Subsystem::Console,
            of_shared: true,
            libraries_at: "",
        };
        let tail = |kind| {
            let args = args_linking(kind, &b, &p, of_shared, false);
            args[args.len() - 2..].to_vec()
        };
        assert_eq!(tail(CompilerKind::Msvc), ["/NOIMPLIB", "/NOEXP"]);
        assert_eq!(
            tail(CompilerKind::ClangCl),
            ["/SUBSYSTEM:CONSOLE", "/NOIMPLIB"]
        );
        assert_eq!(
            tail(CompilerKind::Clang),
            ["-Wl,/subsystem:console", "-Wl,/noimplib"]
        );
        let gcc = args_linking(CompilerKind::Gcc, &b, &p, of_shared, false);
        assert!(!gcc.iter().any(|a| a.contains("implib")), "{gcc:?}");
        for kind in CompilerKind::ALL {
            let plain = args(kind, &b, &p, Subsystem::Console);
            assert!(
                !plain
                    .iter()
                    .any(|a| a.to_ascii_lowercase().contains("noimplib")),
                "{kind:?}: {plain:?}"
            );
        }
    }

    /// Mutations:
    /// - change or drop any row's link arguments for one driver
    ///   (`docs/en/specs/build.md`, "Settings and flags")
    /// - reorder several libraries, paths or flags
    /// - split a flag at its comma
    /// - put a linker argument before `/link`
    ///
    /// Each makes this test fail.
    #[test]
    fn every_setting_gives_the_tables_link_arguments() {
        let full_build = BuildSettings {
            links: vec!["user32".into(), "gdi32".into()],
            lib_dirs: vec!["libs".into(), "more".into()],
            link_flags: vec!["/OPT:REF,ICF".into(), "/STACK:2097152".into()],
            ..build()
        };
        let full_profile = ProfileSettings {
            opt_level: OptLevel::O3,
            debug_info: true,
            lto: true,
            ..profile()
        };
        let w = Subsystem::Windows;
        assert_eq!(
            args(CompilerKind::Msvc, &full_build, &full_profile, w),
            [
                "/nologo",
                "a.obj",
                "b.obj",
                "/Fe:app.exe",
                "/link",
                "user32.lib",
                "gdi32.lib",
                "/LIBPATH:libs",
                "/LIBPATH:more",
                "/SUBSYSTEM:WINDOWS",
                "/ENTRY:mainCRTStartup",
                "/DEBUG",
                "/INCREMENTAL:NO",
                "/LTCG",
                "/OPT:REF,ICF",
                "/STACK:2097152"
            ]
        );
        assert_eq!(
            args(CompilerKind::ClangCl, &full_build, &full_profile, w),
            [
                "/nologo",
                "-fuse-ld=lld",
                "-flto",
                "a.obj",
                "b.obj",
                "/Fe:app.exe",
                "/link",
                "user32.lib",
                "gdi32.lib",
                "/LIBPATH:libs",
                "/LIBPATH:more",
                "/SUBSYSTEM:WINDOWS",
                "/ENTRY:mainCRTStartup",
                "/DEBUG",
                "/opt:lldlto=3",
                "/OPT:REF,ICF",
                "/STACK:2097152"
            ]
        );
        assert_eq!(
            args(CompilerKind::Clang, &full_build, &full_profile, w),
            [
                "--target=x86_64-pc-windows-msvc",
                "-fuse-ld=lld",
                "-g",
                "-flto",
                "a.obj",
                "b.obj",
                "-o",
                "app.exe",
                "-luser32",
                "-lgdi32",
                "-Llibs",
                "-Lmore",
                "-Wl,/subsystem:windows",
                "-Wl,/entry:mainCRTStartup",
                "-Wl,/opt:lldlto=3",
                "-Xlinker",
                "/OPT:REF,ICF",
                "-Xlinker",
                "/STACK:2097152"
            ]
        );
        assert_eq!(
            args(CompilerKind::Gcc, &full_build, &full_profile, w),
            [
                "-g",
                "-flto=auto",
                "a.obj",
                "b.obj",
                "-o",
                "app.exe",
                "-luser32",
                "-lgdi32",
                "-Llibs",
                "-Lmore",
                "-mwindows",
                "-static-libgcc",
                "-static-libstdc++",
                "-Wl,-Bstatic",
                "-lstdc++",
                "-lwinpthread",
                "-Wl,-Bdynamic",
                "-Xlinker",
                "/OPT:REF,ICF",
                "-Xlinker",
                "/STACK:2097152"
            ]
        );
    }

    /// Mutation: map any `opt-level` to another LTO level; this test fails.
    #[test]
    fn lto_optimises_at_the_profiles_level() {
        for (level, n) in [
            (OptLevel::O0, "0"),
            (OptLevel::O1, "1"),
            (OptLevel::O2, "2"),
            (OptLevel::O3, "3"),
            (OptLevel::Size, "2"),
        ] {
            let p = ProfileSettings {
                opt_level: level,
                lto: true,
                ..profile()
            };
            let clang_cl = args(CompilerKind::ClangCl, &build(), &p, Subsystem::Console);
            assert!(
                clang_cl.contains(&format!("/opt:lldlto={n}")),
                "{level:?} {clang_cl:?}"
            );
            let clang = args(CompilerKind::Clang, &build(), &p, Subsystem::Console);
            assert!(
                clang.contains(&format!("-Wl,/opt:lldlto={n}")),
                "{level:?} {clang:?}"
            );
            let msvc = args(CompilerKind::Msvc, &build(), &p, Subsystem::Console);
            assert!(!msvc.iter().any(|a| a.contains("lldlto")), "{msvc:?}");
            let gcc = args(CompilerKind::Gcc, &build(), &p, Subsystem::Console);
            assert!(!gcc.iter().any(|a| a.contains("lldlto")), "{gcc:?}");
        }
    }

    /// GCC 14 and later link `libstdc++exp` for C++, right before
    /// `libstdc++` and statically; GCC 13, which has none, and C do not.
    ///
    /// Mutation: give it whatever the version, after `-lstdc++`, or to C;
    /// this test fails.
    #[test]
    fn gcc_14_links_libstdcxx_exp_for_cxx() {
        let v = |major| Version {
            major,
            minor: 1,
            patch: 0,
        };
        assert_eq!(
            gcc_runtime_args(windows(), true, v(14)),
            [
                "-static-libgcc",
                "-static-libstdc++",
                "-Wl,-Bstatic",
                "-lstdc++exp",
                "-lstdc++",
                "-lwinpthread",
                "-Wl,-Bdynamic",
            ]
        );
        assert!(!gcc_runtime_args(windows(), true, v(13)).contains(&"-lstdc++exp"));
        assert!(!gcc_runtime_args(windows(), false, v(16)).contains(&"-lstdc++exp"));
    }

    /// On Linux, Clang's link names no target and GCC's links no MinGW
    /// runtime (`winpthread`, the static libgcc and libstdc++): the drivers'
    /// defaults are the target and the runtime (`docs/en/specs/build.md`,
    /// "Settings and flags"). Windows names both, so their absence here is
    /// caused by the target.
    ///
    /// Mutation: emit `--target=x86_64-pc-windows-msvc` for a Linux Clang
    /// link, or any runtime argument (`-lwinpthread`, or
    /// `vec!["-static-libstdc++"]` from `gcc_runtime_args`) for a Linux GCC
    /// link; this test fails.
    #[test]
    fn a_linux_link_names_no_target_and_no_mingw_runtime() {
        let exe = Linked::Executable {
            subsystem: Subsystem::Console,
            of_shared: false,
            libraries_at: "",
        };
        let link = |target, kind, cxx| args_targeting(target, kind, &build(), &profile(), exe, cxx);
        let clang = link(linux(), CompilerKind::Clang, true);
        assert!(
            !clang.iter().any(|a| a.starts_with("--target")),
            "{clang:?}"
        );
        assert!(
            link(windows(), CompilerKind::Clang, true)
                .contains(&"--target=x86_64-pc-windows-msvc".to_owned())
        );
        for cxx in [false, true] {
            let gcc = link(linux(), CompilerKind::Gcc, cxx);
            assert_eq!(
                gcc,
                [
                    "a.obj",
                    "b.obj",
                    "-o",
                    "app.exe",
                    "-Wl,-rpath,$ORIGIN",
                    "-Wl,--enable-new-dtags",
                ],
                "cxx={cxx}"
            );
            assert!(link(windows(), CompilerKind::Gcc, cxx).contains(&"-lwinpthread".to_owned()));
        }
    }

    /// `runtime = "static"` on Linux links GCC's runtime, and for C++ the
    /// C++ standard library, into the program, for GCC and Clang alike;
    /// `dynamic` adds nothing (`docs/en/specs/build.md`, "Linking").
    ///
    /// Mutation: give a Linux link nothing for `static`, or drop
    /// `-static-libstdc++` for C++, or add it for `dynamic`; this test
    /// fails.
    #[test]
    fn a_static_runtime_on_linux_links_the_cxx_library_in() {
        let exe = Linked::Executable {
            subsystem: Subsystem::Console,
            of_shared: false,
            libraries_at: "",
        };
        let mut statik = build();
        statik.runtime = Runtime::Static;
        for kind in [CompilerKind::Gcc, CompilerKind::Clang] {
            for cxx in [false, true] {
                let with =
                    |b: &BuildSettings| args_targeting(linux(), kind, b, &profile(), exe, cxx);
                let wanted: &[&str] = if cxx {
                    &["-static-libgcc", "-static-libstdc++"]
                } else {
                    &["-static-libgcc"]
                };
                let got = with(&statik);
                for arg in wanted {
                    assert!(
                        got.contains(&(*arg).to_owned()),
                        "{kind:?} cxx={cxx}: {got:?}"
                    );
                }
                if !cxx {
                    assert!(!got.contains(&"-static-libstdc++".to_owned()), "{got:?}");
                }
                let dynamic = with(&build());
                assert!(
                    !dynamic.iter().any(|a| a.starts_with("-static")),
                    "{kind:?} cxx={cxx}: {dynamic:?}"
                );
            }
        }
    }

    /// `runtime = "static"` links the runtime into a Linux shared library
    /// as into a program, for GCC and Clang alike: the `.so` runs where its
    /// runtime is not installed too (`docs/en/specs/build.md`, "Linking").
    ///
    /// Mutation: add the runtime's arguments only for executables; this
    /// test fails.
    #[test]
    fn a_static_runtime_on_linux_links_into_a_shared_library_too() {
        let shared = Linked::Shared {
            import: None,
            pdb: None,
        };
        let mut statik = build();
        statik.runtime = Runtime::Static;
        for kind in [CompilerKind::Gcc, CompilerKind::Clang] {
            let got = args_targeting(linux(), kind, &statik, &profile(), shared, true);
            assert!(got.contains(&"-shared".to_owned()), "{kind:?}: {got:?}");
            for arg in ["-static-libgcc", "-static-libstdc++"] {
                assert!(got.contains(&arg.to_owned()), "{kind:?}: {got:?}");
            }
        }
    }

    /// The whole Linux link line of GCC and Clang, for an executable, a
    /// test executable and a shared library, every setting on: no
    /// subsystem, import library, PDB, lld or lld-link syntax
    /// (`-mconsole`, `-Wl,/subsystem:*`, `/entry`, `/noimplib`,
    /// `-fuse-ld=lld`, `-Wl,/opt:lldlto=*`); the executable records
    /// `$ORIGIN`, the test executable the profile directory from its own,
    /// and the shared library its bare name and `$ORIGIN`; Clang's LTO
    /// gets the level as `-O<n>` (`docs/en/specs/build.md`, "Linking").
    ///
    /// Mutations:
    /// - add `-mconsole` back for a Linux GCC executable (or `-fuse-ld=lld`,
    ///   `-Wl,/opt:lldlto=3` or `-Wl,/subsystem:windows` for Clang)
    /// - drop the rpath
    /// - drop `-soname`
    /// - drop the `-O<n>`
    ///
    /// Each makes this test fail.
    #[test]
    fn a_linux_link_line_is_the_gnu_one_with_rpath_and_soname() {
        let full_build = BuildSettings {
            links: vec!["m".into()],
            lib_dirs: vec!["libs".into()],
            link_flags: vec!["--as-needed".into()],
            ..build()
        };
        let full_profile = ProfileSettings {
            opt_level: OptLevel::O3,
            debug_info: true,
            lto: true,
            ..profile()
        };
        let exe = |libraries_at| Linked::Executable {
            subsystem: Subsystem::Windows,
            of_shared: true,
            libraries_at,
        };
        let shared = Linked::Shared {
            import: None,
            pdb: None,
        };
        let line = |kind, output| {
            let input = LinkInput {
                kind,
                target: linux(),
                version: Version {
                    major: 14,
                    minor: 1,
                    patch: 0,
                },
                build: &full_build,
                profile: &full_profile,
                output,
                cxx: true,
                lto_object: Path::new("obj/app.lto.o"),
                run_dirs: &[],
                sanitizer_dir: None,
                coverage: false,
            };
            link_args(
                &input,
                &[PathBuf::from("a.o"), PathBuf::from("b.o")],
                Path::new("target/debug/libm.so"),
            )
            .into_iter()
            .map(|a| a.into_string().unwrap())
            .collect::<Vec<_>>()
        };
        let tail = |last: &[&str]| -> Vec<String> {
            ["a.o", "b.o", "-o", "target/debug/libm.so", "-lm", "-Llibs"]
                .iter()
                .chain(last)
                .chain(&["-Xlinker", "--as-needed"])
                .map(|a| a.to_string())
                .collect()
        };
        let with = |head: &[&str], last: &[&str]| -> Vec<String> {
            head.iter()
                .map(|a| a.to_string())
                .chain(tail(last))
                .collect()
        };
        let clang = ["-g", "-flto", "-O3"];
        let gcc = ["-g", "-flto=auto"];
        let origin = ["-Wl,-rpath,$ORIGIN", "-Wl,--enable-new-dtags"];
        let from_test = ["-Wl,-rpath,$ORIGIN/../../..", "-Wl,--enable-new-dtags"];
        let so = [
            "-Wl,-soname,libm.so",
            "-Wl,-rpath,$ORIGIN",
            "-Wl,--enable-new-dtags",
        ];
        assert_eq!(line(CompilerKind::Clang, exe("")), with(&clang, &origin));
        assert_eq!(
            line(CompilerKind::Clang, exe("../../..")),
            with(&clang, &from_test)
        );
        assert_eq!(
            line(CompilerKind::Clang, shared),
            with(&[&["-shared"][..], &clang].concat(), &so)
        );
        assert_eq!(line(CompilerKind::Gcc, exe("")), with(&gcc, &origin));
        assert_eq!(
            line(CompilerKind::Gcc, exe("../../..")),
            with(&gcc, &from_test)
        );
        assert_eq!(
            line(CompilerKind::Gcc, shared),
            with(&[&["-shared"][..], &gcc].concat(), &so)
        );
    }

    /// A Mach-O link with LTO and debug information keeps its LTO object at
    /// the path it is given, which the debug information points at; without
    /// either setting, or for ELF or COFF, nothing is passed
    /// (`docs/en/specs/build.md`, "Linking").
    ///
    /// The path goes through `-Xlinker`, whole, as every path does: `-Wl,`
    /// would split one holding a comma.
    ///
    /// Mutations:
    /// - drop `-object_path_lto`
    /// - pass it without `debug-info`
    /// - pass it for ELF
    /// - pass it with `-Wl,`
    ///
    /// Each makes this test fail.
    #[test]
    fn a_macos_lto_link_keeps_its_object_for_the_debug_information() {
        // A comma, which `-Wl,` would split the path at.
        let lto_object = Path::new("/Users/a,b/obj/app/app.lto.o");
        let kept = [
            "-Xlinker",
            "-object_path_lto",
            "-Xlinker",
            "/Users/a,b/obj/app/app.lto.o",
        ];
        let told = |host, kind, debug_info, lto| -> bool {
            let profile = ProfileSettings {
                debug_info,
                lto,
                ..profile()
            };
            let input = LinkInput {
                kind,
                target: Target::native(host).unwrap(),
                version: Version {
                    major: 18,
                    minor: 0,
                    patch: 0,
                },
                build: &build(),
                profile: &profile,
                output: Linked::Executable {
                    subsystem: Subsystem::Console,
                    of_shared: false,
                    libraries_at: "",
                },
                cxx: false,
                lto_object,
                run_dirs: &[],
                sanitizer_dir: None,
                coverage: false,
            };
            let args: Vec<String> = link_args(&input, &[PathBuf::from("a.o")], Path::new("app"))
                .into_iter()
                .map(|a| a.into_string().unwrap())
                .collect();
            assert!(
                !args
                    .iter()
                    .any(|a| a.starts_with("-Wl,") && a.contains("object_path_lto")),
                "{args:?}"
            );
            args.windows(kept.len()).any(|w| w == kept)
        };
        use crate::HostOs::{Linux, Macos, Windows};
        for kind in [CompilerKind::AppleClang, CompilerKind::Clang] {
            assert!(told(Macos, kind, true, true), "{kind:?}");
            assert!(
                !told(Macos, kind, false, true),
                "{kind:?} without debug-info"
            );
            assert!(!told(Macos, kind, true, false), "{kind:?} without lto");
        }
        for host in [Linux, Windows] {
            assert!(!told(host, CompilerKind::Clang, true, true), "{host:?}");
        }
    }

    /// A macOS or Linux link records where its installed libraries are as
    /// rpaths, executable and shared library alike, through `-Xlinker` so
    /// a path with a comma stays whole; Windows links record none
    /// (`docs/en/specs/dependencies.md`, "System libraries (Vulkan SDK,
    /// etc.)").
    ///
    /// They come after cuno's own rpath, so a library beside the program is
    /// still found first, and GCC records them as Clang does.
    ///
    /// Mutations:
    /// - drop the run directories from any Mach-O or ELF link, or from GCC's
    /// - put them before cuno's rpath
    /// - give them with `-Wl,`
    /// - record them for COFF
    ///
    /// Each makes this test fail.
    #[test]
    fn a_link_records_where_installed_libraries_are() {
        let run_dirs = [PathBuf::from("/Users/a,b/VulkanSDK/macOS/lib")];
        let recorded = [
            "-Xlinker",
            "-rpath",
            "-Xlinker",
            "/Users/a,b/VulkanSDK/macOS/lib",
        ];
        let told_by = |kind, host, output| -> bool {
            let input = LinkInput {
                kind,
                target: Target::native(host).unwrap(),
                version: Version {
                    major: 18,
                    minor: 0,
                    patch: 0,
                },
                build: &build(),
                profile: &profile(),
                output,
                cxx: false,
                lto_object: Path::new("app.lto.o"),
                run_dirs: &run_dirs,
                sanitizer_dir: None,
                coverage: false,
            };
            let args: Vec<String> = link_args(&input, &[PathBuf::from("a.o")], Path::new("app"))
                .into_iter()
                .map(|a| a.into_string().unwrap())
                .collect();
            assert!(
                !args
                    .iter()
                    .any(|a| a.starts_with("-Wl,") && a.contains("a,b")),
                "{args:?}"
            );
            let Some(at) = args.windows(recorded.len()).position(|w| w == recorded) else {
                return false;
            };
            let own = args.iter().position(|a| a.contains("-rpath,"));
            assert!(own.is_some_and(|own| own < at), "{args:?}");
            true
        };
        let told = |host, output| told_by(CompilerKind::Clang, host, output);
        let exe = Linked::Executable {
            subsystem: Subsystem::Console,
            of_shared: false,
            libraries_at: "",
        };
        let shared = Linked::Shared {
            import: None,
            pdb: None,
        };
        use crate::HostOs::{Linux, Macos, Windows};
        for host in [Macos, Linux] {
            assert!(told(host, exe), "{host:?}");
            assert!(told(host, shared), "{host:?}");
        }
        assert!(!told(Windows, exe));
        assert!(!told(Windows, shared));
        assert!(told_by(CompilerKind::Gcc, Linux, exe));
        assert!(told_by(CompilerKind::Gcc, Linux, shared));
    }

    /// The whole macOS link line of Apple Clang and Clang, for an
    /// executable, a test executable and a shared library, every setting
    /// on: the system's linker (no `-fuse-ld`), no subsystem, import
    /// library or `-soname`; the executable records `@executable_path`,
    /// the test executable the profile directory from it, and the library
    /// an `@rpath` install name and `@loader_path`; LTO's level goes to
    /// libLTO through `-mllvm` (`docs/en/specs/build.md`, "Building a
    /// library" and "Linking").
    ///
    /// Mutation: give Mach-O ELF's arguments (`$ORIGIN`, `-soname`, a bare
    /// `-O<n>` for LTO), drop the install name or an rpath, or link with
    /// lld; this test fails.
    #[test]
    fn a_macos_link_line_records_rpaths_and_an_install_name() {
        let macos = Target::native(crate::HostOs::Macos).unwrap();
        let full_build = BuildSettings {
            links: vec!["m".into()],
            lib_dirs: vec!["libs".into()],
            link_flags: vec!["-dead_strip".into()],
            ..build()
        };
        let full_profile = ProfileSettings {
            opt_level: OptLevel::O3,
            debug_info: true,
            lto: true,
            ..profile()
        };
        let exe = |libraries_at| Linked::Executable {
            subsystem: Subsystem::Windows,
            of_shared: true,
            libraries_at,
        };
        let shared = Linked::Shared {
            import: None,
            pdb: None,
        };
        for kind in [CompilerKind::AppleClang, CompilerKind::Clang] {
            let line = |output, out: &str| {
                let input = LinkInput {
                    kind,
                    target: macos,
                    version: Version {
                        major: 16,
                        minor: 0,
                        patch: 0,
                    },
                    build: &full_build,
                    profile: &full_profile,
                    output,
                    cxx: true,
                    lto_object: Path::new("obj/app.lto.o"),
                    run_dirs: &[],
                    sanitizer_dir: None,
                    coverage: false,
                };
                link_args(&input, &[PathBuf::from("a.o")], Path::new(out))
                    .into_iter()
                    .map(|a| a.into_string().unwrap())
                    .collect::<Vec<_>>()
            };
            let with = |head: &[&str], out: &str, last: &[&str]| -> Vec<String> {
                head.iter()
                    .chain(&["a.o", "-o", out, "-lm", "-Llibs"])
                    .chain(last)
                    .chain(&["-Xlinker", "-dead_strip"])
                    .map(|a| a.to_string())
                    .collect()
            };
            let driver = [
                "-g",
                "-flto",
                "-Wl,-mllvm,-O3",
                "-Xlinker",
                "-object_path_lto",
                "-Xlinker",
                "obj/app.lto.o",
            ];
            assert_eq!(
                line(exe(""), "app"),
                with(&driver, "app", &["-Wl,-rpath,@executable_path"]),
                "{kind:?}"
            );
            assert_eq!(
                line(exe("../../.."), "t"),
                with(&driver, "t", &["-Wl,-rpath,@executable_path/../../.."]),
                "{kind:?}"
            );
            assert_eq!(
                line(shared, "libm.dylib"),
                with(
                    &[&["-shared"][..], &driver].concat(),
                    "libm.dylib",
                    &[
                        "-Wl,-install_name,@rpath/libm.dylib",
                        "-Wl,-rpath,@loader_path"
                    ]
                ),
                "{kind:?}"
            );
        }
    }

    /// A Linux Clang LTO link passes `opt-level` as the driver's `-O<n>`,
    /// `"s"` as `2`, as Windows passes `/opt:lldlto=<n>`.
    ///
    /// Mutation: map any `opt-level` to another `-O<n>` on Linux; this
    /// test fails.
    #[test]
    fn a_linux_clang_lto_link_optimises_at_the_profiles_level() {
        for (level, n) in [
            (OptLevel::O0, "-O0"),
            (OptLevel::O1, "-O1"),
            (OptLevel::O2, "-O2"),
            (OptLevel::O3, "-O3"),
            (OptLevel::Size, "-O2"),
        ] {
            let p = ProfileSettings {
                opt_level: level,
                lto: true,
                ..profile()
            };
            let exe = Linked::Executable {
                subsystem: Subsystem::Console,
                of_shared: false,
                libraries_at: "",
            };
            let clang = args_targeting(linux(), CompilerKind::Clang, &build(), &p, exe, true);
            assert_eq!(clang[..2], ["-flto", n], "{level:?}");
        }
    }

    /// No path ever goes to the linker inside `-Wl,`, which splits at
    /// commas, and the paths every link is given (its objects, its output
    /// and its `lib-dirs`) reach it whole: checked over every system, the
    /// compilers it has, both outputs, both subsystems, LTO and debug
    /// information, with every path holding a comma and a space
    /// (`docs/en/specs/build.md`, "Linking"). Paths only some links are
    /// given (the import library, the PDB, the LTO object, the rpaths)
    /// are held by their own tests above.
    ///
    /// The rule is stated once at the top of the link flags; the cases
    /// that broke it were each found on one host, so this holds it over
    /// all of them at once.
    ///
    /// Mutation: pass the macOS LTO object as
    /// `-Wl,-object_path_lto,<path>` (7659e4e), or any path with `-Wl,`;
    /// or drop the output path or a `lib-dirs` entry from any driver's
    /// line; this test fails, naming the combination.
    #[test]
    fn no_path_goes_inside_wl_and_every_path_arrives_whole() {
        use crate::HostOs;
        // A comma and a space in every path: `-Wl,` splits at the first,
        // and a shell would at the second.
        const MARK: &str = "a, b";
        let dir = |name: &str| PathBuf::from(format!("/p/{MARK}/{name}"));
        let objects = [dir("x.o"), dir("y.o")];
        let exe = dir("app");
        let lto_object = dir("app.lto.o");
        let import = dir("lib/app.lib");
        let pdb = dir("lib/app.pdb");
        let run_dirs = [dir("sdk/lib")];
        let mut build = build();
        build.lib_dirs = vec![dir("third/lib")];
        build.links = vec!["m".into()];
        let paths: Vec<String> = objects
            .iter()
            .chain([&exe, &lto_object, &import, &pdb, &pdb.with_extension("ilk")])
            .chain(&run_dirs)
            .chain(&build.lib_dirs)
            .map(|p| p.to_str().unwrap().to_owned())
            .collect();
        let systems = [
            (
                HostOs::Windows,
                &[
                    CompilerKind::Msvc,
                    CompilerKind::ClangCl,
                    CompilerKind::Clang,
                    CompilerKind::Gcc,
                ][..],
            ),
            (HostOs::Linux, &[CompilerKind::Clang, CompilerKind::Gcc][..]),
            (
                HostOs::Macos,
                &[CompilerKind::AppleClang, CompilerKind::Clang][..],
            ),
        ];
        let outputs = [
            Linked::Executable {
                subsystem: Subsystem::Console,
                of_shared: false,
                libraries_at: "",
            },
            Linked::Executable {
                subsystem: Subsystem::Windows,
                of_shared: true,
                libraries_at: "../../..",
            },
            Linked::Shared {
                import: Some(&import),
                pdb: Some(&pdb),
            },
            Linked::Shared {
                import: None,
                pdb: None,
            },
        ];
        let mut checked = 0;
        for (host, kinds) in systems {
            let target = Target::native(host).unwrap();
            for &kind in kinds {
                for output in outputs {
                    for lto in [false, true] {
                        for debug_info in [false, true] {
                            let profile = ProfileSettings {
                                debug_info,
                                lto,
                                ..profile()
                            };
                            let input = LinkInput {
                                kind,
                                target,
                                version: Version {
                                    major: 14,
                                    minor: 1,
                                    patch: 0,
                                },
                                build: &build,
                                profile: &profile,
                                output,
                                cxx: true,
                                lto_object: &lto_object,
                                run_dirs: &run_dirs,
                                sanitizer_dir: None,
                                coverage: false,
                            };
                            let case = format!(
                                "{host:?} {kind:?} {output:?} lto={lto} debug-info={debug_info}"
                            );
                            let args: Vec<String> = link_args(&input, &objects, &exe)
                                .into_iter()
                                .map(|a| a.into_string().unwrap())
                                .collect();
                            for arg in &args {
                                if !arg.contains(MARK) {
                                    continue;
                                }
                                assert!(
                                    !arg.starts_with("-Wl,"),
                                    "{case}: a path inside -Wl,: {arg}"
                                );
                                assert!(
                                    paths.iter().any(|p| arg.ends_with(p.as_str())),
                                    "{case}: a path cut short: {arg}"
                                );
                            }
                            for object in &objects {
                                let object = object.to_str().unwrap();
                                assert!(
                                    args.iter().any(|a| a == object),
                                    "{case}: {object} is not given"
                                );
                            }
                            // The output and the library directories may
                            // carry a switch in front (`/Fe:`, `-L`,
                            // `/LIBPATH:`), but each ends one argument.
                            for path in std::iter::once(&exe).chain(&build.lib_dirs) {
                                let path = path.to_str().unwrap();
                                assert!(
                                    args.iter().any(|a| a.ends_with(path)),
                                    "{case}: {path} is not given"
                                );
                            }
                            checked += 1;
                        }
                    }
                }
            }
        }
        // 4 + 2 + 2 compilers, 4 outputs, 2 LTO, 2 debug-info.
        assert_eq!(checked, 8 * 4 * 2 * 2);
    }
}
