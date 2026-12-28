//! The compile step's arguments, row by row from `docs/en/specs/build.md`,
//! "Settings and flags".

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use super::{
    BuildSettings, Hardening, Lang, OptLevel, ProfileSettings, Runtime, Standard, Warnings,
};
use crate::compiler::{CompilerKind, Dependencies, Family, Syntax};
use crate::{Target, TargetOs, ToolchainError, Version, triple};

/// Whether a source is compiled to an object or only checked (`cuno check`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Compile to an object.
    Compile,
    /// Check the syntax and types only.
    Check,
}

/// The switch that names `target`'s triple for `kind` to an LLVM driver or
/// a Clang-based tool, or `None` where cuno names none ([`triple`]).
pub(crate) fn target_switch(target: Target, kind: CompilerKind) -> Option<String> {
    triple(target, kind).map(|triple| format!("--target={triple}"))
}

/// What one compile of the build is made from.
#[derive(Clone, Copy, Debug)]
pub struct CompileInput<'a> {
    /// The driver.
    pub kind: CompilerKind,
    /// What it builds for, which decides the triple an LLVM driver is told
    /// and whether the MSVC standard library's switches apply.
    pub target: Target,
    /// This source's language, from its extension (`docs/en/specs/project-layout.md`,
    /// "Target files").
    pub lang: Lang,
    /// The standard for this source: the package's standard when `lang` is the
    /// package's language, otherwise that language's default.
    pub standard: Standard,
    /// The resolved build settings.
    pub build: &'a BuildSettings,
    /// The resolved profile.
    pub profile: &'a ProfileSettings,
    /// The include directories cuno always adds (`src/`, the bundled
    /// headers), before `build.include_dirs`.
    pub include_dirs: &'a [PathBuf],
    /// The include directories of headers the user cannot edit, a recipe
    /// library's, after all the others: warnings are not shown in them
    /// (`docs/en/specs/build.md`, "Settings and flags").
    pub system_include_dirs: &'a [PathBuf],
    /// A test build, which defines `CUNO_TEST`.
    pub test: bool,
    /// The library the source's package builds from its body, if any. A
    /// Linux target compiles a library's sources position-independent, and
    /// a shared library's sources export only what `<NAME>_API` marks
    /// (`docs/en/specs/build.md`, "Compiling").
    pub library: Option<LibraryKind>,
    /// Compile or check.
    pub mode: Mode,
}

/// A library a package builds from its body, as its compiles see it: a
/// `header-only` one builds none (`docs/en/specs/project-layout.md`,
/// "Libraries").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LibraryKind {
    /// `kind = "static"`.
    Static,
    /// `kind = "shared"`.
    Shared,
}

/// The flags every source of the build gets, without the mode, the source
/// and the output. `[build.<compiler>] flags` come last.
pub fn compile_flags(input: &CompileInput<'_>) -> Vec<OsString> {
    let mut out = Flags::default();
    let msvc_style = match input.kind.syntax() {
        Syntax::Cl => true,
        Syntax::Gnu => false,
    };
    let cxx = input.lang == Lang::Cxx;
    let build = input.build;
    let profile = input.profile;

    // Always on.
    if msvc_style {
        out.push(&["/nologo", "/utf-8"]);
    }
    match input.kind.family() {
        // On Linux, none: the driver's default is the target
        // (toolchain.md, "Linux").
        Family::Llvm => {
            if let Some(switch) = target_switch(input.target, input.kind) {
                out.0.push(switch.into());
            }
        }
        // cl targets what it is; MinGW's GCC targets only MinGW-w64.
        Family::Msvc => {}
        // GCC otherwise hands its assembly to the assembler through a file
        // in the temporary directory, which it cannot open when that path
        // is not ASCII (toolchain.md, "MinGW (GCC)").
        Family::Gnu => out.push(&["-pipe"]),
    }
    if msvc_style && cxx {
        out.push(&["/Zc:__cplusplus"]);
    }

    out.push(&[std_flag(input.kind, input.standard)]);

    out.push(match (build.warnings, input.kind) {
        (Warnings::Default, _) => &[][..],
        (Warnings::All, CompilerKind::Clang | CompilerKind::AppleClang | CompilerKind::Gcc) => {
            &["-Wall", "-Wextra"]
        }
        (Warnings::All, CompilerKind::Msvc | CompilerKind::ClangCl) => &["/W4"],
        (Warnings::Pedantic, CompilerKind::Msvc) => &["/W4", "/permissive-"],
        (Warnings::Pedantic, CompilerKind::ClangCl) => &["/W4", "-Wpedantic"],
        (
            Warnings::Pedantic,
            CompilerKind::Clang | CompilerKind::AppleClang | CompilerKind::Gcc,
        ) => &["-Wall", "-Wextra", "-Wpedantic"],
    });
    if build.warnings_as_errors {
        out.push(&[if msvc_style { "/WX" } else { "-Werror" }]);
    }

    match input.target.os() {
        // GCC's runtime is chosen when linking (`link::runtime_args`).
        TargetOs::Windows => out.push(match (build.runtime, input.kind) {
            (Runtime::Dynamic, CompilerKind::Msvc | CompilerKind::ClangCl) => &["/MD"][..],
            (Runtime::Static, CompilerKind::Msvc | CompilerKind::ClangCl) => &["/MT"],
            (Runtime::Dynamic, CompilerKind::Clang) => &["-fms-runtime-lib=dll"],
            (Runtime::Static, CompilerKind::Clang) => &["-fms-runtime-lib=static"],
            // Apple Clang is not available on Windows.
            (Runtime::Dynamic | Runtime::Static, CompilerKind::Gcc | CompilerKind::AppleClang) => {
                &[]
            }
        }),
        // No runtime switch: the C runtime and the compiler's are part of
        // the system, and Clang warns that `-fms-runtime-lib` is unused,
        // an error under `-Werror`. A library's sources are
        // position-independent; a static library's because a shared library
        // may link it in. A shared library's sources export only what
        // `<NAME>_API` marks (build.md, "Compiling").
        // macOS the same; `runtime = "static"` is refused there before any
        // compile (build.md, "Linking").
        TargetOs::Linux | TargetOs::Macos => out.push(match input.library {
            None => &[][..],
            Some(LibraryKind::Static) => &["-fPIC"],
            Some(LibraryKind::Shared) => &["-fPIC", "-fvisibility=hidden"],
        }),
    }

    if cxx {
        // With exceptions or RTTI off, cl and clang-cl only warn about
        // `try` / `throw` and `typeid` / `dynamic_cast`; these make it an
        // error, as clang does (build.md, "Settings and flags").
        out.push(match (build.exceptions, input.kind) {
            (true, CompilerKind::Clang | CompilerKind::AppleClang | CompilerKind::Gcc) => &[][..],
            (true, CompilerKind::Msvc | CompilerKind::ClangCl) => &["/EHsc"],
            (false, CompilerKind::Msvc) => &["/we4530"],
            (false, CompilerKind::ClangCl) => &[],
            (false, CompilerKind::Clang | CompilerKind::AppleClang | CompilerKind::Gcc) => {
                &["-fno-exceptions"]
            }
        });
        if !build.rtti {
            out.push(match input.kind {
                CompilerKind::Msvc => &["/GR-", "/we4541"][..],
                CompilerKind::ClangCl => &["/GR-", "-Werror=rtti"],
                CompilerKind::Clang | CompilerKind::AppleClang | CompilerKind::Gcc => {
                    &["-fno-rtti"]
                }
            });
        }
    }

    out.push(&[match (profile.opt_level, msvc_style) {
        (OptLevel::O0, true) => "/Od",
        (OptLevel::O1 | OptLevel::O2 | OptLevel::O3, true) => "/O2",
        (OptLevel::Size, true) => "/O1",
        (OptLevel::O0, false) => "-O0",
        (OptLevel::O1, false) => "-O1",
        (OptLevel::O2, false) => "-O2",
        (OptLevel::O3, false) => "-O3",
        (OptLevel::Size, false) => "-Os",
    }]);
    if profile.debug_info {
        out.push(&[if msvc_style { "/Z7" } else { "-g" }]);
    }
    if profile.lto {
        out.push(match input.kind.family() {
            Family::Msvc => &["/GL"][..],
            Family::Llvm => &["-flto"],
            // GCC's LTO objects otherwise hold no code, so the diagnostics
            // its optimiser raises (`-Warray-bounds`) appear nowhere
            // (build.md, "Settings and flags").
            Family::Gnu => &["-flto", "-ffat-lto-objects"],
        });
    }
    // build.md, "Sanitizers": what a compiler cannot do was refused before.
    (out.0).extend(
        super::sanitize::sanitizer_compile_args(input.kind, profile.sanitize)
            .into_iter()
            .map(OsString::from),
    );

    // testing.md, "Coverage": a test build's sources count their lines.
    if input.test && profile.coverage {
        out.push(coverage_flags(input.kind).0);
        // GCC's counters are plain additions from every thread, which
        // ThreadSanitizer reports as races; atomic ones are not (testing.md,
        // "Coverage").
        if input.kind == CompilerKind::Gcc && profile.sanitize.contains(super::Sanitizer::Thread) {
            out.push(&["-fprofile-update=atomic"]);
        }
    }

    // build.md, "Hardening": a distribution's GCC may define
    // `_FORTIFY_SOURCE` itself, and defining it again is a warning.
    if fortifies(input) {
        out.push(&["-U_FORTIFY_SOURCE"]);
    }
    // cl and clang-cl protect the stack by default (`/GS`). A GNU-style
    // driver may or may not (Ubuntu's GCC does, clang on Windows does not),
    // so it is told.
    if hardened(input) && !msvc_style {
        out.push(&["-fstack-protector-strong"]);
    }

    let define = if msvc_style { "/D" } else { "-D" };
    for d in defines(input) {
        out.0.push(format!("{define}{d}").into());
    }

    let include = if msvc_style { "/I" } else { "-I" };
    for dir in include_dirs(input) {
        let mut arg = OsString::from(include);
        arg.push(dir);
        out.0.push(arg);
    }
    let system = if msvc_style {
        "/external:I"
    } else {
        "-isystem"
    };
    for dir in input.system_include_dirs {
        let mut arg = OsString::from(system);
        arg.push(dir);
        out.0.push(arg);
    }
    // No warning shown from them, at whatever level the package asks for.
    if msvc_style && !input.system_include_dirs.is_empty() {
        out.0.push("/external:W0".into());
    }

    out.0.extend(build.flags.iter().map(OsString::from));
    out.0
}

/// The macros a compile of `input` defines, in the order its command line
/// defines them: the settings' own, then those cuno adds. [`compile_flags`]
/// and [`editor_view`] both read them here, so an editor is told the
/// macros the compile defines.
fn defines<'a>(input: &CompileInput<'a>) -> Vec<&'a str> {
    let (build, profile) = (input.build, input.profile);
    let mut defines: Vec<&str> = build.defines.iter().map(String::as_str).collect();
    if !profile.debug_assertions {
        defines.push("NDEBUG");
    }
    if input.test {
        defines.push("CUNO_TEST");
    }
    // The MSVC standard library's switch; libstdc++ needs only
    // `-fno-exceptions` (build.md, "Settings and flags").
    if input.lang == Lang::Cxx && !build.exceptions && input.kind.uses_msvc_stl(input.target) {
        defines.push("_HAS_EXCEPTIONS=0");
    }
    // build.md, "Hardening": the standard library's bounds checks, named
    // by the library the target uses, unless the package sets that macro
    // itself, whose value stands.
    if hardened(input) && input.lang == Lang::Cxx {
        let (name, define) = match standard_library(input.kind, input.target) {
            StandardLibrary::MsvcStl => ("_MSVC_STL_HARDENING", "_MSVC_STL_HARDENING=1"),
            StandardLibrary::Libstdcxx => ("_GLIBCXX_ASSERTIONS", "_GLIBCXX_ASSERTIONS"),
            StandardLibrary::Libcxx => (
                "_LIBCPP_HARDENING_MODE",
                "_LIBCPP_HARDENING_MODE=_LIBCPP_HARDENING_MODE_FAST",
            ),
        };
        if !sets_macro(input, name) {
            defines.push(define);
        }
    }
    // Level 3, the highest: Ubuntu's GCC already defines 3 for an
    // optimised build, and a lower one would weaken it.
    if fortifies(input) {
        defines.push("_FORTIFY_SOURCE=3");
    }
    defines
}

/// Whether `input` is a compile of a package that asks for hardening.
fn hardened(input: &CompileInput<'_>) -> bool {
    match input.build.hardening {
        Hardening::None => false,
        Hardening::Standard => true,
    }
}

/// Whether `input` takes `_FORTIFY_SOURCE`: hardened and optimised (glibc
/// warns of it at `-O0`, where it does nothing), off the MSVC STL's C
/// runtime, which has none, not under AddressSanitizer, which checks the
/// same functions itself, and not where the package sets it itself, whose
/// level stands (`docs/en/specs/build.md`, "Hardening").
fn fortifies(input: &CompileInput<'_>) -> bool {
    hardened(input)
        && input.profile.opt_level != OptLevel::O0
        && !input.kind.uses_msvc_stl(input.target)
        && !input.profile.sanitize.contains(super::Sanitizer::Address)
        && !sets_macro(input, "_FORTIFY_SOURCE")
}

/// Whether the package defines or undefines `name` itself, in `defines` or
/// in its compiler's `flags`; a macro cuno would set then keeps the
/// package's value, and defining it twice would be a warning.
fn sets_macro(input: &CompileInput<'_>, name: &str) -> bool {
    let named = |text: &str| text.split('=').next() == Some(name);
    (input.build.defines.iter()).any(|d| named(d))
        || (input.build.flags.iter()).any(|f| {
            ["-D", "/D", "-U", "/U"]
                .iter()
                .any(|p| f.strip_prefix(p).is_some_and(named))
        })
}

/// The C++ standard library a compile for `target` uses: the MSVC STL
/// wherever the compiler uses MSVC's toolset, libc++ on macOS, libstdc++
/// elsewhere (MinGW's GCC and Linux).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StandardLibrary {
    MsvcStl,
    Libstdcxx,
    Libcxx,
}

fn standard_library(kind: CompilerKind, target: Target) -> StandardLibrary {
    if kind.uses_msvc_stl(target) {
        return StandardLibrary::MsvcStl;
    }
    match (kind, target.os()) {
        (CompilerKind::AppleClang, _) | (_, TargetOs::Macos) => StandardLibrary::Libcxx,
        (_, TargetOs::Windows | TargetOs::Linux) => StandardLibrary::Libstdcxx,
    }
}

/// The include directories a compile of `input` passes with `/I` or `-I`,
/// in order: cuno's own, then the settings'. The `system_include_dirs`,
/// passed with `/external:I` or `-isystem`, come after them. Shared with
/// [`editor_view`] as [`defines`] is.
fn include_dirs<'a>(input: &CompileInput<'a>) -> impl Iterator<Item = &'a PathBuf> {
    input.include_dirs.iter().chain(&input.build.include_dirs)
}

/// What an editor that is given no command line reads from a compile:
/// Visual Studio's IntelliSense takes the include path, the definitions and
/// the remaining options apart (`docs/en/specs/commands.md`, "`cuno ide
/// vs`").
#[derive(Debug, PartialEq, Eq)]
pub struct EditorView {
    /// Every include directory: those passed with `/I` or `-I`, then the
    /// `system_include_dirs`.
    pub include_dirs: Vec<PathBuf>,
    /// The macros defined, as `NAME` or `NAME=value`.
    pub defines: Vec<String>,
    /// The standard switch, then the settings' `flags` as written. A `/D` or
    /// `/I` in `flags` is left there, not moved into `defines` or
    /// `include_dirs`: the editor reads it where it is
    /// (`docs/en/specs/commands.md`, "`cuno ide vs`").
    pub options: Vec<OsString>,
}

/// The [`EditorView`] of a compile of `input`, from the same lists
/// [`compile_flags`] writes its command line from.
pub fn editor_view(input: &CompileInput<'_>) -> EditorView {
    EditorView {
        include_dirs: (include_dirs(input).chain(input.system_include_dirs))
            .cloned()
            .collect(),
        defines: defines(input).into_iter().map(str::to_owned).collect(),
        options: std::iter::once(OsString::from(std_flag(input.kind, input.standard)))
            .chain(input.build.flags.iter().map(OsString::from))
            .collect(),
    }
}

/// The full arguments for compiling, or checking, one `source`: the mode,
/// [`compile_flags`], the language switch and the source, then `object`
/// when compiling.
pub fn compile_args(
    input: &CompileInput<'_>,
    source: &Path,
    object: Option<&Path>,
) -> Vec<OsString> {
    let msvc_style = match input.kind.syntax() {
        Syntax::Cl => true,
        Syntax::Gnu => false,
    };
    let mut args: Vec<OsString> = vec![
        match (input.mode, msvc_style) {
            (Mode::Compile, true) => "/c",
            (Mode::Check, true) => "/Zs",
            (Mode::Compile, false) => "-c",
            (Mode::Check, false) => "-fsyntax-only",
        }
        .into(),
    ];
    args.extend(compile_flags(input));
    // The language switch: stated, so the source's language is never left to
    // the driver's own guess from the extension.
    match (input.lang, msvc_style) {
        (Lang::C, true) => args.push("/TC".into()),
        (Lang::Cxx, true) => args.push("/TP".into()),
        (Lang::C, false) => args.extend(["-x".into(), "c".into()]),
        (Lang::Cxx, false) => args.extend(["-x".into(), "c++".into()]),
    }
    if let Some(unit) = test_unit(input, source) {
        args.push(format!("/DCUNO_TEST_UNIT={unit}").into());
    }
    args.push(source.into());
    if let (Mode::Compile, Some(object)) = (input.mode, object) {
        if msvc_style {
            let mut arg = OsString::from("/Fo");
            arg.push(object);
            args.push(arg);
        } else {
            args.extend(["-o".into(), object.into()]);
        }
    }
    args
}

/// Whether each source of a build gets its own `CUNO_TEST_UNIT`: a test
/// build (`test`) of C compiled by MSVC, as `test_unit` gives it. The
/// build also asks this, because a precompiled header made with one value
/// cannot serve sources compiled with another.
pub fn test_unit_per_source(kind: CompilerKind, lang: Lang, test: bool) -> bool {
    test && lang == Lang::C
        && match kind {
            CompilerKind::Msvc => true,
            CompilerKind::ClangCl
            | CompilerKind::Clang
            | CompilerKind::Gcc
            | CompilerKind::AppleClang => false,
        }
}

/// The value of `CUNO_TEST_UNIT` for `source`, given only where the macro
/// test API needs it: a test build of C compiled by MSVC, whose
/// registrations each need a program-wide name that differs between files
/// (`docs/en/specs/testing.md`, "Common rules"). It is a hash of the
/// source's path as passed, and the build passes it absolute. The hash is
/// the same on every run, so a rebuild finds no change in the command,
/// and it differs for every source of one link, including files of one
/// name in two directories. It is a hash rather than the path itself
/// because a path may hold characters an identifier cannot. Two sources
/// whose hashes happened to collide would fail to link (`LNK2005`)
/// rather than silently lose a test.
fn test_unit(input: &CompileInput<'_>, source: &Path) -> Option<String> {
    if !test_unit_per_source(input.kind, input.lang, input.test) {
        return None;
    }
    // FNV-1a, 64 bits.
    let hash = source
        .as_os_str()
        .as_encoded_bytes()
        .iter()
        .fold(0xcbf2_9ce4_8422_2325_u64, |h, &b| {
            (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
        });
    Some(format!("u{hash:016x}"))
}

/// The arguments that make `kind` color its diagnostics when cuno colors
/// (`color`), placed first so a user's `-fno-color-diagnostics` in `flags`
/// comes later and wins: through a pipe Clang colors only when asked, and
/// on Windows writes color as escape codes only with the second flag. GCC
/// also colors a pipe only when asked, and writes escape codes. cl has no
/// such switch, and nothing is given when cuno does not color
/// (`docs/en/specs/commands.md`, "Format").
pub fn color_args(kind: CompilerKind, color: bool) -> Vec<OsString> {
    match (color, kind.family()) {
        (true, Family::Llvm) => ["-fcolor-diagnostics", "-fansi-escape-codes"]
            .map(OsString::from)
            .to_vec(),
        (true, Family::Gnu) => vec!["-fdiagnostics-color=always".into()],
        (false, _) | (true, Family::Msvc) => Vec::new(),
    }
}

/// What an editor or a tool reading compile_commands.json needs beyond
/// the build's own flags, because the build is given it in its
/// environment: on macOS the SDK (`-isysroot <sdk>`) from `SDKROOT`
/// (`docs/en/specs/toolchain.md`, "macOS"). `sdk` is the build
/// environment's `SDKROOT`.
pub fn editor_only_flags(kind: CompilerKind, target: Target, sdk: Option<&OsStr>) -> Vec<String> {
    match target.os() {
        TargetOs::Macos => match kind {
            CompilerKind::AppleClang | CompilerKind::Clang => sdk
                .map(|sdk| vec!["-isysroot".to_owned(), sdk.to_string_lossy().into_owned()])
                .unwrap_or_default(),
            // None builds for macOS (`CompilerKind::builds_for`).
            CompilerKind::Msvc | CompilerKind::ClangCl | CompilerKind::Gcc => Vec::new(),
        },
        TargetOs::Windows | TargetOs::Linux => Vec::new(),
    }
}

/// The arguments that make `kind` write the headers a compile read into
/// `file` (`build.md`, "Settings and flags"). They come after
/// [`compile_args`], so they follow the user's `flags` and win over a
/// user's `-MF`.
pub fn dependency_args(kind: CompilerKind, file: &Path) -> Vec<OsString> {
    match (kind.dependencies(), kind.syntax()) {
        (Dependencies::SourceDependencies, _) => vec!["/sourceDependencies".into(), file.into()],
        (Dependencies::DepFile, Syntax::Cl) => {
            let mut to = OsString::from("/clang:-MF");
            to.push(file);
            vec!["/clang:-MD".into(), to]
        }
        (Dependencies::DepFile, Syntax::Gnu) => vec!["-MD".into(), "-MF".into(), file.into()],
    }
}

/// The language standard switch, naming the standard on every driver:
/// `/std:c++latest` is already C++26 on current cl and clang-cl, and
/// clang-cl ignores `/std:c++23` and `/std:c23`, so it gets clang's own
/// through `/clang:`. C23 is `c2x`, which Clang 17 also accepts. Apple
/// Clang is given C++23 as `c++2b`, which every Apple Clang cuno supports
/// accepts; `c++23` came only with Apple's equivalent of LLVM 17.
pub(super) fn std_flag(kind: CompilerKind, standard: Standard) -> &'static str {
    match (kind, standard) {
        (CompilerKind::AppleClang, Standard::Cxx23) => "-std=c++2b",
        (CompilerKind::AppleClang, Standard::Cxx17) => "-std=c++17",
        (CompilerKind::AppleClang, Standard::Cxx20) => "-std=c++20",
        (CompilerKind::AppleClang, Standard::C11) => "-std=c11",
        (CompilerKind::AppleClang, Standard::C17) => "-std=c17",
        (CompilerKind::AppleClang, Standard::C23) => "-std=c2x",
        (CompilerKind::Clang | CompilerKind::Gcc, Standard::Cxx17) => "-std=c++17",
        (CompilerKind::Clang | CompilerKind::Gcc, Standard::Cxx20) => "-std=c++20",
        (CompilerKind::Clang | CompilerKind::Gcc, Standard::Cxx23) => "-std=c++23",
        (CompilerKind::Clang | CompilerKind::Gcc, Standard::C11) => "-std=c11",
        (CompilerKind::Clang | CompilerKind::Gcc, Standard::C17) => "-std=c17",
        (CompilerKind::Clang | CompilerKind::Gcc, Standard::C23) => "-std=c2x",
        (CompilerKind::ClangCl, Standard::Cxx23) => "/clang:-std=c++23",
        (CompilerKind::ClangCl, Standard::C23) => "/clang:-std=c2x",
        (CompilerKind::Msvc, Standard::Cxx23) => "/std:c++23",
        (CompilerKind::Msvc, Standard::C23) => "/std:clatest",
        (CompilerKind::Msvc | CompilerKind::ClangCl, Standard::Cxx17) => "/std:c++17",
        (CompilerKind::Msvc | CompilerKind::ClangCl, Standard::Cxx20) => "/std:c++20",
        (CompilerKind::Msvc | CompilerKind::ClangCl, Standard::C11) => "/std:c11",
        (CompilerKind::Msvc | CompilerKind::ClangCl, Standard::C17) => "/std:c17",
    }
}

/// Whether `kind` at `version` accepts `standard`. cl only warns about a
/// `/std` it does not know and compiles with the old standard, so this is
/// decided from its version (`docs/en/specs/toolchain.md`, "Language
/// standards"): `/std:c++23` from cl 19.52, the oldest checked, and
/// `/std:clatest` from 19.37 (Visual Studio 2022 17.7). Every Clang cuno
/// supports accepts every standard. GCC accepts `-std=c++23` from 11 and
/// refuses it before; this reports that refusal in cuno's words.
pub fn check_standard(
    kind: CompilerKind,
    version: Version,
    standard: Standard,
) -> Result<(), ToolchainError> {
    let needed = match kind {
        // cl ignores a `/std` it does not know, so its version decides.
        CompilerKind::Msvc => match standard {
            Standard::Cxx23 => Version {
                major: 19,
                minor: 52,
                patch: 0,
            },
            Standard::C23 => Version {
                major: 19,
                minor: 37,
                patch: 0,
            },
            _ => return Ok(()),
        },
        CompilerKind::Gcc => match standard {
            Standard::Cxx23 => Version {
                major: 11,
                minor: 0,
                patch: 0,
            },
            _ => return Ok(()),
        },
        // Every supported Clang accepts every standard (as `c2x` for C23,
        // and on Apple Clang `c++2b` for C++23).
        CompilerKind::Clang | CompilerKind::ClangCl | CompilerKind::AppleClang => return Ok(()),
    };

    if version >= needed {
        return Ok(());
    }
    Err(ToolchainError::StandardNotSupported {
        compiler: kind.name(),
        version,
        key: standard.lang().standard_key(),
        standard: standard.as_str(),
        needed,
    })
}

/// The arguments that count which lines run: what each compile of a test
/// build takes, then what each link of a test executable takes
/// (`docs/en/specs/testing.md`, "Coverage"). MSVC compiles nothing more:
/// its counting is put into the linked executable afterwards, from its
/// debug information and `/PROFILE`.
pub fn coverage_flags(kind: CompilerKind) -> (&'static [&'static str], &'static [&'static str]) {
    match kind {
        // `/PROFILE` drops what nothing calls (`/OPT:REF`), so that code
        // would not be counted as unrun; `/OPT:NOREF` keeps it (testing.md,
        // "Coverage").
        CompilerKind::Msvc => (&[], &["/PROFILE", "/OPT:NOREF"]),
        // `CUNO_COVERAGE` lets cuno's test runtime reset a forked child's
        // counters (testing.md, "Coverage").
        CompilerKind::ClangCl | CompilerKind::Clang | CompilerKind::AppleClang => (
            &[
                "-fprofile-instr-generate",
                "-fcoverage-mapping",
                "-DCUNO_COVERAGE",
            ],
            &["-fprofile-instr-generate"],
        ),
        CompilerKind::Gcc => (&["--coverage", "-DCUNO_COVERAGE"], &["--coverage"]),
    }
}

#[derive(Default)]
struct Flags(Vec<OsString>);

impl Flags {
    fn push(&mut self, flags: &[&str]) {
        self.0.extend(flags.iter().map(OsString::from));
    }
}

/// How one compile takes the package's precompiled header
/// (`docs/en/specs/build.md`, "Build settings"): the header is always
/// force-included, so every compiler reads a source with the same meaning,
/// and a build makes or uses the PCH beside it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pch<'a> {
    /// Make the PCH of `header` at `pch`: MSVC and clang-cl from a source
    /// of one declaration, clang from the header itself, GCC from a file
    /// that includes it; each compiled with `header_language` applied
    /// where GCC-style.
    Create {
        /// The header.
        header: &'a Path,
        /// The PCH made: MSVC's `.pch`, clang's `.pch`, GCC's `.gch`.
        pch: &'a Path,
    },
    /// Compile a source with the PCH of `header` at `pch`.
    Use {
        /// The header.
        header: &'a Path,
        /// The PCH used.
        pch: &'a Path,
    },
    /// Only force-include `header`: a check, and `compile_commands.json`,
    /// whose readers cannot use a compiler's PCH.
    Include {
        /// The header.
        header: &'a Path,
    },
}

/// `kind`'s arguments for `pch`, which the caller puts before the others.
/// GCC is given `-include <dir>/<name>`, the file its PCH is made from,
/// and reads `<dir>/<name>.gch` in its place. When it cannot use the
/// `.gch`, it warns (`-Winvalid-pch`) and reads the file, which includes
/// the header, so the meaning holds and only the time is lost. clang and
/// clang-cl make theirs without the inputs' times
/// (`-fno-pch-timestamp`): they would refuse a PCH whose header is only
/// touched, which cuno, comparing contents, does not make again.
pub fn pch_args(kind: CompilerKind, pch: Pch<'_>) -> Vec<OsString> {
    let joined = |flag: &str, path: &Path| {
        let mut arg = OsString::from(flag);
        arg.push(path);
        arg
    };
    match (kind.syntax(), pch) {
        (Syntax::Cl, Pch::Create { header, pch }) => {
            let mut args = vec![
                joined("/Yc", header),
                joined("/FI", header),
                joined("/Fp", pch),
            ];
            if kind == CompilerKind::ClangCl {
                args.extend(["-Xclang".into(), "-fno-pch-timestamp".into()]);
            }
            args
        }
        (Syntax::Cl, Pch::Use { header, pch }) => vec![
            joined("/Yu", header),
            joined("/FI", header),
            joined("/Fp", pch),
        ],
        (Syntax::Cl, Pch::Include { header }) => vec![joined("/FI", header)],
        // GCC's is made from its file as any source is.
        (Syntax::Gnu, Pch::Create { .. }) if kind == CompilerKind::Gcc => Vec::new(),
        (Syntax::Gnu, Pch::Create { .. }) => vec!["-Xclang".into(), "-fno-pch-timestamp".into()],
        // `<dir>/<name>.gch` is used through `-include <dir>/<name>`.
        (Syntax::Gnu, Pch::Use { header: _, pch }) if kind == CompilerKind::Gcc => {
            vec![
                "-Winvalid-pch".into(),
                "-include".into(),
                pch.with_extension("").into(),
            ]
        }
        (Syntax::Gnu, Pch::Use { header: _, pch }) => vec!["-include-pch".into(), pch.into()],
        (Syntax::Gnu, Pch::Include { header }) => vec!["-include".into(), header.into()],
    }
}

/// `args`, a GCC-style compile of a header, made to emit its PCH: the
/// language switch `-x c` / `-x c++` becomes `-x c-header` /
/// `-x c++-header`. Cl's are left as they are.
pub fn header_language(mut args: Vec<OsString>) -> Vec<OsString> {
    if let Some(i) = args.iter().position(|a| a == "-x")
        && let Some(lang) = args.get_mut(i + 1)
    {
        let mut header = lang.clone();
        header.push("-header");
        *lang = header;
    }
    args
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flags::{Sanitizer, Sanitizers};

    /// A coverage build defines `CUNO_COVERAGE` for every compiler whose
    /// test runtime resets a forked child's counters (clang, clang-cl,
    /// Apple Clang, GCC), and not for MSVC, whose collector needs no help
    /// (`docs/en/specs/testing.md`, "Coverage").
    ///
    /// Mutation: drop the define from clang's or GCC's flags, or give it to
    /// MSVC; this test fails.
    #[test]
    fn coverage_defines_cuno_coverage_where_the_runtime_resets_forks() {
        for kind in [
            CompilerKind::Clang,
            CompilerKind::ClangCl,
            CompilerKind::AppleClang,
            CompilerKind::Gcc,
        ] {
            assert!(
                coverage_flags(kind).0.contains(&"-DCUNO_COVERAGE"),
                "{kind:?}"
            );
        }
        assert!(
            !coverage_flags(CompilerKind::Msvc)
                .0
                .iter()
                .any(|f| f.contains("CUNO_COVERAGE"))
        );
    }

    /// `hardening = "standard"` gives each compile the checks of the
    /// standard library its target uses, C++ alone the library's define;
    /// `_FORTIFY_SOURCE=3` (after `-U`) to an optimised compile off the MSVC
    /// STL's C runtime, not under AddressSanitizer; stack protection to the
    /// GNU-style drivers, Windows clang included; a macro the package sets
    /// itself, in `defines` or `flags`, keeps its value; `"none"` gives none
    /// of them (`docs/en/specs/build.md`, "Hardening").
    ///
    /// Mutations, each failing this test:
    /// - give a target another library's define, or C the C++ define
    /// - give the MSVC STL `_FORTIFY_SOURCE` or `-U`, give cl or clang-cl
    ///   stack protection, or leave it off Windows clang
    /// - give `_FORTIFY_SOURCE` at `-O0`, under AddressSanitizer, without
    ///   `-U`, at a level below 3, or drop it under another sanitizer
    /// - drop stack protection under AddressSanitizer
    /// - override a package's own `_FORTIFY_SOURCE` or library macro, bare,
    ///   with a value, or written in `flags`
    /// - harden a `"none"` build
    #[test]
    fn hardening_gives_each_library_its_checks() {
        use crate::flags::Sanitizer;
        let linux = Target::native(crate::HostOs::Linux).unwrap();
        let macos = Target::native(crate::HostOs::Macos).unwrap();
        let case = |target, lang| {
            let mut c = Case::new();
            c.target = target;
            c.lang = lang;
            c.standard = match lang {
                Lang::C => Standard::C17,
                Lang::Cxx => Standard::Cxx20,
            };
            c.build.hardening = Hardening::Standard;
            c.profile.opt_level = OptLevel::O2;
            c
        };
        let has = |flags: &[String], flag: &str| flags.iter().any(|f| f.ends_with(flag));
        let stl = "_MSVC_STL_HARDENING=1";
        let glibcxx = "_GLIBCXX_ASSERTIONS";
        let libcxx = "_LIBCPP_HARDENING_MODE=_LIBCPP_HARDENING_MODE_FAST";
        let fortify = "_FORTIFY_SOURCE=3";
        let protector = "-fstack-protector-strong";
        for kind in [
            CompilerKind::Msvc,
            CompilerKind::ClangCl,
            CompilerKind::Clang,
        ] {
            let f = case(windows(), Lang::Cxx).flags(kind);
            assert!(
                has(&f, stl) && !has(&f, glibcxx) && !has(&f, libcxx),
                "{kind:?} {f:?}"
            );
            assert!(
                !f.iter().any(|a| a.contains("_FORTIFY_SOURCE")),
                "{kind:?} {f:?}"
            );
            // cl and clang-cl protect the stack by default; Windows clang's
            // GNU-style driver does not.
            assert_eq!(
                has(&f, protector),
                kind == CompilerKind::Clang,
                "{kind:?} {f:?}"
            );
            assert!(!has(&case(windows(), Lang::C).flags(kind), stl), "{kind:?}");
            let mut none = case(windows(), Lang::Cxx);
            none.build.hardening = Hardening::None;
            let none = none.flags(kind);
            assert!(
                !has(&none, stl) && !has(&none, protector),
                "{kind:?} {none:?}"
            );
        }
        for (kind, target, library) in [
            (CompilerKind::Gcc, windows(), glibcxx),
            (CompilerKind::Gcc, linux, glibcxx),
            (CompilerKind::Clang, linux, glibcxx),
            (CompilerKind::AppleClang, macos, libcxx),
            (CompilerKind::Clang, macos, libcxx),
        ] {
            let f = case(target, Lang::Cxx).flags(kind);
            let others = [stl, glibcxx, libcxx].into_iter().filter(|l| *l != library);
            assert!(has(&f, library), "{kind:?} {f:?}");
            assert!(others.into_iter().all(|o| !has(&f, o)), "{kind:?} {f:?}");
            let undefine = f.iter().position(|a| a == "-U_FORTIFY_SOURCE");
            let define = f.iter().position(|a| a == "-D_FORTIFY_SOURCE=3");
            assert!(undefine.is_some() && undefine < define, "{kind:?} {f:?}");
            assert!(has(&f, protector), "{kind:?} {f:?}");
            let c = case(target, Lang::C).flags(kind);
            assert!(
                !has(&c, library) && has(&c, fortify) && has(&c, protector),
                "{kind:?} {c:?}"
            );
            // Not at `-O0`, where glibc warns of it.
            let mut dev = case(target, Lang::C);
            dev.profile.opt_level = OptLevel::O0;
            let dev = dev.flags(kind);
            assert!(
                !dev.iter().any(|a| a.contains("_FORTIFY_SOURCE")) && has(&dev, protector),
                "{kind:?} {dev:?}"
            );
            // Not under AddressSanitizer, which checks the same functions;
            // under the others it stays.
            let under = |sanitizer| {
                let mut c = case(target, Lang::C);
                c.profile.sanitize.insert(sanitizer);
                c.flags(kind)
            };
            let asan = under(Sanitizer::Address);
            assert!(
                !asan.iter().any(|a| a.contains("_FORTIFY_SOURCE")) && has(&asan, protector),
                "{kind:?} {asan:?}"
            );
            assert!(has(&under(Sanitizer::Undefined), fortify), "{kind:?}");
            let mut none = case(target, Lang::Cxx);
            none.build.hardening = Hardening::None;
            let none = none.flags(kind);
            assert!(
                [stl, glibcxx, libcxx, fortify, protector]
                    .iter()
                    .all(|x| !has(&none, x)),
                "{kind:?} {none:?}"
            );
        }
        // A package's own macros stand, from `defines` or from `flags`.
        let own = |defines: &[&str], flags: &[&str]| {
            let mut c = case(linux, Lang::Cxx);
            c.build.defines = defines.iter().map(|d| (*d).to_owned()).collect();
            c.build.flags = flags.iter().map(|f| (*f).to_owned()).collect();
            c.flags(CompilerKind::Gcc)
        };
        for f in [
            own(&["_FORTIFY_SOURCE=1"], &[]),
            own(&["_FORTIFY_SOURCE"], &[]),
            own(&[], &["-D_FORTIFY_SOURCE=2"]),
            own(&[], &["-U_FORTIFY_SOURCE"]),
        ] {
            assert!(
                !has(&f, "-D_FORTIFY_SOURCE=3")
                    && f.iter().filter(|a| *a == "-U_FORTIFY_SOURCE").count() <= 1,
                "{f:?}"
            );
        }
        let assertions = own(&["_GLIBCXX_ASSERTIONS=0"], &[]);
        assert!(!has(&assertions, "-D_GLIBCXX_ASSERTIONS"), "{assertions:?}");
        let mut msvc = case(windows(), Lang::Cxx);
        msvc.build.defines = vec!["_MSVC_STL_HARDENING=0".to_owned()];
        let msvc = msvc.flags(CompilerKind::Msvc);
        assert!(!has(&msvc, stl), "{msvc:?}");
    }

    /// GCC's coverage counts atomically under ThreadSanitizer, whose
    /// reports would otherwise fail a correct test on the counters' own
    /// updates, and only there: a coverage build without it, a build with
    /// it and no coverage, and clang keep their flags (`docs/en/specs/
    /// testing.md`, "Coverage").
    ///
    /// Mutations, each failing this test:
    /// - leave `-fprofile-update=atomic` off GCC's coverage with thread
    /// - give it to every GCC coverage build, to builds without coverage, or
    ///   to clang
    #[test]
    fn gcc_counts_atomically_under_thread_sanitizer() {
        let atomic = |c: &Case, kind| c.flags(kind).iter().any(|f| f == "-fprofile-update=atomic");
        let mut c = Case::new();
        c.test = true;
        c.profile.coverage = true;
        assert!(!atomic(&c, CompilerKind::Gcc));
        c.profile.sanitize.insert(Sanitizer::Thread);
        assert!(atomic(&c, CompilerKind::Gcc));
        assert!(!atomic(&c, CompilerKind::Clang));
        c.profile.coverage = false;
        assert!(!atomic(&c, CompilerKind::Gcc));
    }

    /// Each compiler makes and uses a precompiled header its own way, the
    /// header force-included every time: cl's `/Yc` or `/Yu` with `/FI` and
    /// `/Fp`, clang's `-include-pch`, GCC's `-include` of the file beside
    /// its `.gch` with `-Winvalid-pch`; only the header for a check and for
    /// `compile_commands.json`; and a GCC-style header compile emits the
    /// header's language (`docs/en/specs/build.md`, "Build settings").
    ///
    /// Mutations:
    /// - swap `/Yc` and `/Yu`
    /// - drop `/FI`, `/Fp` or `-include-pch`
    /// - let clang or clang-cl record the inputs' times
    /// - give GCC clang's flag
    /// - include the `.gch` itself
    /// - leave the language as a source's
    ///
    /// Each makes this test fail.
    #[test]
    fn pch_flags_per_compiler() {
        let header = Path::new("C:/p/src/pch.h");
        let pch = Path::new("C:/p/t/pch/pch.h.cl.pch");
        let strings = |args: Vec<OsString>| -> Vec<String> {
            args.into_iter()
                .map(|a| a.to_string_lossy().into_owned())
                .collect()
        };
        let made = [
            "/YcC:/p/src/pch.h",
            "/FIC:/p/src/pch.h",
            "/FpC:/p/t/pch/pch.h.cl.pch",
        ];
        assert_eq!(
            strings(pch_args(CompilerKind::Msvc, Pch::Create { header, pch })),
            made
        );
        assert_eq!(
            strings(pch_args(CompilerKind::ClangCl, Pch::Create { header, pch })),
            [&made[..], &["-Xclang", "-fno-pch-timestamp"]].concat()
        );
        for kind in [CompilerKind::Msvc, CompilerKind::ClangCl] {
            assert_eq!(
                strings(pch_args(kind, Pch::Use { header, pch })),
                [
                    "/YuC:/p/src/pch.h",
                    "/FIC:/p/src/pch.h",
                    "/FpC:/p/t/pch/pch.h.cl.pch"
                ]
            );
            assert_eq!(
                strings(pch_args(kind, Pch::Include { header })),
                ["/FIC:/p/src/pch.h"]
            );
        }
        let clang = Path::new("/p/t/pch/pch.h.pch");
        assert_eq!(
            strings(pch_args(
                CompilerKind::Clang,
                Pch::Use { header, pch: clang }
            )),
            ["-include-pch", "/p/t/pch/pch.h.pch"]
        );
        assert_eq!(
            strings(pch_args(
                CompilerKind::Clang,
                Pch::Create { header, pch: clang }
            )),
            ["-Xclang", "-fno-pch-timestamp"]
        );
        assert!(pch_args(CompilerKind::Gcc, Pch::Create { header, pch: clang }).is_empty());
        let gch = Path::new("/p/t/pch/0123/pch.h.gch");
        assert_eq!(
            strings(pch_args(CompilerKind::Gcc, Pch::Use { header, pch: gch })),
            ["-Winvalid-pch", "-include", "/p/t/pch/0123/pch.h"]
        );
        for kind in [
            CompilerKind::Clang,
            CompilerKind::Gcc,
            CompilerKind::AppleClang,
        ] {
            assert_eq!(
                strings(pch_args(kind, Pch::Include { header })),
                ["-include", "C:/p/src/pch.h"]
            );
        }
        let args = |lang: &str| vec![OsString::from("-c"), "-x".into(), lang.into(), "h".into()];
        assert_eq!(
            strings(header_language(args("c++"))),
            ["-c", "-x", "c++-header", "h"]
        );
        assert_eq!(
            strings(header_language(args("c"))),
            ["-c", "-x", "c-header", "h"]
        );
        let cl = vec![OsString::from("/c"), "/TP".into()];
        assert_eq!(header_language(cl.clone()), cl);
    }

    /// Clang is asked to color, and to write color as escape codes, only
    /// when cuno colors, and GCC to color; cl is given nothing either way.
    ///
    /// Mutations:
    /// - give MSVC the flags
    /// - give clang, clang-cl or GCC none when coloring
    /// - give them some when not coloring
    /// - drop or reorder one
    ///
    /// Each makes this test fail.
    #[test]
    fn color_args_follow_the_family() {
        let flags = ["-fcolor-diagnostics", "-fansi-escape-codes"];
        for kind in [CompilerKind::Clang, CompilerKind::ClangCl] {
            assert_eq!(strings(color_args(kind, true)), flags, "{kind:?}");
            assert!(color_args(kind, false).is_empty(), "{kind:?}");
        }
        assert_eq!(
            strings(color_args(CompilerKind::Gcc, true)),
            ["-fdiagnostics-color=always"]
        );
        assert!(color_args(CompilerKind::Gcc, false).is_empty());
        assert!(color_args(CompilerKind::Msvc, true).is_empty());
        assert!(color_args(CompilerKind::Msvc, false).is_empty());
    }

    const DRIVERS: [CompilerKind; 4] = [
        CompilerKind::Msvc,
        CompilerKind::ClangCl,
        CompilerKind::Clang,
        CompilerKind::Gcc,
    ];

    fn build() -> BuildSettings {
        BuildSettings {
            warnings: Warnings::Default,
            warnings_as_errors: false,
            hardening: crate::flags::Hardening::None,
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

    /// The settings of one case, which a row changes from the defaults.
    struct Case {
        target: Target,
        lang: Lang,
        standard: Standard,
        build: BuildSettings,
        profile: ProfileSettings,
        include_dirs: Vec<PathBuf>,
        system_include_dirs: Vec<PathBuf>,
        test: bool,
        library: Option<LibraryKind>,
    }

    impl Case {
        fn new() -> Case {
            Case {
                target: windows(),
                lang: Lang::Cxx,
                standard: Standard::Cxx20,
                build: build(),
                profile: profile(),
                include_dirs: vec![],
                system_include_dirs: vec![],
                test: false,
                library: None,
            }
        }

        fn flags(&self, kind: CompilerKind) -> Vec<String> {
            let input = CompileInput {
                kind,
                target: self.target,
                lang: self.lang,
                standard: self.standard,
                build: &self.build,
                profile: &self.profile,
                include_dirs: &self.include_dirs,
                system_include_dirs: &self.system_include_dirs,
                test: self.test,
                library: self.library,
                mode: Mode::Compile,
            };
            strings(compile_flags(&input))
        }
    }

    /// An editor's view of a compile lists every include directory,
    /// definition and the standard the command line passes, in its order,
    /// with the settings' `flags` after the standard, for each compiler.
    ///
    /// Mutations:
    /// - leave the hidden-warning include directories out of the view
    /// - leave a macro cuno adds out of the view, or out of the command line
    /// - leave the settings' `flags` out of the view
    ///
    /// Each makes this test fail.
    #[test]
    fn the_editor_view_holds_what_the_command_line_passes() {
        let mut case = Case::new();
        case.build.defines = vec!["A=1".to_owned()];
        case.build.include_dirs = vec![PathBuf::from("user")];
        case.build.flags = vec!["/Zc:preprocessor".to_owned()];
        case.build.exceptions = false;
        case.profile.debug_assertions = false;
        case.include_dirs = vec![PathBuf::from("src")];
        case.system_include_dirs = vec![PathBuf::from("vendor")];
        case.test = true;
        for kind in [CompilerKind::Msvc, CompilerKind::Clang] {
            let input = CompileInput {
                kind,
                target: case.target,
                lang: case.lang,
                standard: case.standard,
                build: &case.build,
                profile: &case.profile,
                include_dirs: &case.include_dirs,
                system_include_dirs: &case.system_include_dirs,
                test: case.test,
                library: case.library,
                mode: Mode::Compile,
            };
            let view = editor_view(&input);
            let flags = case.flags(kind);
            let (define, include, system) = match kind.syntax() {
                Syntax::Cl => ("/D", "/I", "/external:I"),
                Syntax::Gnu => ("-D", "-I", "-isystem"),
            };
            let passed_defines: Vec<&str> = flags
                .iter()
                .filter_map(|f| f.strip_prefix(define))
                .collect();
            assert_eq!(view.defines, passed_defines, "{kind:?}");
            assert!(view.defines.iter().any(|d| d == "NDEBUG"), "{kind:?}");
            let passed_dirs: Vec<&str> = (flags.iter())
                .filter_map(|f| f.strip_prefix(system).or_else(|| f.strip_prefix(include)))
                .collect();
            let dirs: Vec<String> = (view.include_dirs.iter())
                .map(|d| d.display().to_string())
                .collect();
            assert_eq!(dirs, passed_dirs, "{kind:?}");
            assert_eq!(dirs, ["src", "user", "vendor"], "{kind:?}");
            assert_eq!(
                view.options,
                [
                    OsString::from(std_flag(kind, case.standard)),
                    "/Zc:preprocessor".into()
                ],
                "{kind:?}"
            );
        }
    }

    fn strings(args: Vec<OsString>) -> Vec<String> {
        args.into_iter().map(|a| a.into_string().unwrap()).collect()
    }

    fn windows() -> Target {
        Target::native(crate::HostOs::Windows).unwrap()
    }

    /// On macOS the Clangs' editor commands name the build's SDK, when it
    /// has one; no other target or compiler gets anything. Every kind and
    /// target is tested, so a new one will be too.
    ///
    /// Mutation: drop `-isysroot` on macOS, or give it on Windows or Linux;
    /// this test fails.
    #[test]
    fn only_macos_editors_are_told_the_sdk() {
        let macos = Target::native(crate::HostOs::Macos).unwrap();
        let sdk = Some(OsStr::new("/sdk"));
        for kind in CompilerKind::ALL {
            let named = match kind {
                CompilerKind::AppleClang | CompilerKind::Clang => {
                    vec!["-isysroot".to_owned(), "/sdk".to_owned()]
                }
                CompilerKind::Msvc | CompilerKind::ClangCl | CompilerKind::Gcc => Vec::new(),
            };
            assert_eq!(editor_only_flags(kind, macos, sdk), named, "{kind:?}");
            assert_eq!(editor_only_flags(kind, macos, None), Vec::<String>::new());
            for target in [windows(), linux()] {
                assert_eq!(editor_only_flags(kind, target, sdk), Vec::<String>::new());
            }
        }
    }

    fn linux() -> Target {
        Target::native(crate::HostOs::Linux).unwrap()
    }

    /// On Linux an LLVM driver is told no target, the compiler's default
    /// being the one cuno builds for (`toolchain.md`, "Linux"), and
    /// Clang gets no MSVC standard library switch with exceptions off;
    /// GCC's flags are as on Windows.
    ///
    /// Mutation: emit `--target=x86_64-pc-windows-msvc` for Linux Clang, or
    /// define `_HAS_EXCEPTIONS=0` for it; this test fails.
    #[test]
    fn a_linux_clang_is_told_no_target_and_no_msvc_switch() {
        let mut case = Case::new();
        case.target = linux();
        case.build.exceptions = false;
        let clang = case.flags(CompilerKind::Clang);
        assert!(
            !clang.iter().any(|f| f.starts_with("--target")),
            "{clang:?}"
        );
        assert!(
            !clang.iter().any(|f| f.contains("_HAS_EXCEPTIONS")),
            "{clang:?}"
        );
        assert!(clang.contains(&"-fno-exceptions".to_owned()), "{clang:?}");
        // The same case on Windows names both, so the absence above is caused
        // by the target.
        case.target = windows();
        let on_windows = case.flags(CompilerKind::Clang);
        assert!(on_windows.contains(&"--target=x86_64-pc-windows-msvc".to_owned()));
        assert!(on_windows.contains(&"-D_HAS_EXCEPTIONS=0".to_owned()));
        case.target = linux();
        assert_eq!(
            case.flags(CompilerKind::Gcc),
            ["-pipe", "-std=c++20", "-fno-exceptions", "-O0"]
        );
    }

    /// On Linux no compiler is given a C runtime switch, whichever
    /// `runtime`: Clang would warn that `-fms-runtime-lib` is unused, an
    /// error under `warnings-as-errors` (`docs/en/specs/build.md`,
    /// "Compiling"). Windows Clang gets it, so its absence is caused by the
    /// target.
    ///
    /// Mutation: give a Linux Clang `-fms-runtime-lib=dll` (or `=static`)
    /// again; this test fails.
    #[test]
    fn a_linux_compile_names_no_runtime() {
        let mut case = Case::new();
        for runtime in [Runtime::Dynamic, Runtime::Static] {
            case.build.runtime = runtime;
            case.target = linux();
            assert_eq!(case.flags(CompilerKind::Clang), ["-std=c++20", "-O0"]);
            assert_eq!(
                case.flags(CompilerKind::Gcc),
                ["-pipe", "-std=c++20", "-O0"]
            );
            case.target = windows();
            let clang = case.flags(CompilerKind::Clang);
            assert!(
                clang.iter().any(|f| f.starts_with("-fms-runtime-lib=")),
                "{clang:?}"
            );
        }
    }

    /// A shared library's sources compile on Linux position-independent
    /// and hiding what `<NAME>_API` does not mark, right after where the
    /// runtime switch would be; on Windows, and for another package on
    /// Linux, neither (`docs/en/specs/build.md`, "Compiling").
    ///
    /// Mutation: drop `-fvisibility=hidden` or `-fPIC`, give them to a
    /// package that is not shared, or to a Windows target; this test fails.
    #[test]
    fn a_linux_shared_library_compiles_pic_and_hidden() {
        let mut case = Case::new();
        case.target = linux();
        case.library = Some(LibraryKind::Shared);
        for kind in [CompilerKind::Clang, CompilerKind::Gcc] {
            let flags = case.flags(kind);
            let at = flags.iter().position(|f| f == "-fPIC").expect("-fPIC");
            assert_eq!(flags[at..at + 2], ["-fPIC", "-fvisibility=hidden"]);
            assert_eq!(flags[at + 2], "-O0", "{kind:?}");
        }
        case.library = None;
        let plain = case.flags(CompilerKind::Gcc);
        assert!(!plain.iter().any(|f| f.starts_with("-f")), "{plain:?}");
        case.library = Some(LibraryKind::Shared);
        case.target = windows();
        for kind in CompilerKind::ALL {
            let flags = case.flags(kind);
            assert!(
                !flags
                    .iter()
                    .any(|f| f == "-fPIC" || f.contains("visibility")),
                "{kind:?}: {flags:?}"
            );
        }
    }

    /// A static library's sources compile on Linux position-independent,
    /// as a shared library that links it in needs, at the same place, but
    /// hide nothing: what a static library does not mark is still
    /// reached by its dependents. On Windows, neither
    /// (`docs/en/specs/build.md`, "Compiling").
    ///
    /// Mutation: drop `-fPIC` for a static library, or give it
    /// `-fvisibility=hidden` too; this test fails.
    #[test]
    fn a_linux_static_library_compiles_pic_but_not_hidden() {
        let mut case = Case::new();
        case.library = Some(LibraryKind::Static);
        case.target = linux();
        for kind in [CompilerKind::Clang, CompilerKind::Gcc] {
            let flags = case.flags(kind);
            let at = flags.iter().position(|f| f == "-fPIC").expect("-fPIC");
            assert_eq!(flags[at + 1], "-O0", "{kind:?}");
            assert!(
                !flags.iter().any(|f| f.contains("visibility")),
                "{kind:?}: {flags:?}"
            );
        }
        case.target = windows();
        for kind in CompilerKind::ALL {
            let flags = case.flags(kind);
            assert!(
                !flags
                    .iter()
                    .any(|f| f == "-fPIC" || f.contains("visibility")),
                "{kind:?}: {flags:?}"
            );
        }
    }

    /// Mutation: drop, reorder or change any always-on flag of any driver;
    /// this test fails.
    #[test]
    fn the_defaults_give_the_always_on_flags() {
        let case = Case::new();
        let expected: [&[&str]; 4] = [
            &[
                "/nologo",
                "/utf-8",
                "/Zc:__cplusplus",
                "/std:c++20",
                "/MD",
                "/EHsc",
                "/Od",
            ],
            &[
                "/nologo",
                "/utf-8",
                "--target=x86_64-pc-windows-msvc",
                "/Zc:__cplusplus",
                "/std:c++20",
                "/MD",
                "/EHsc",
                "/Od",
            ],
            &[
                "--target=x86_64-pc-windows-msvc",
                "-std=c++20",
                "-fms-runtime-lib=dll",
                "-O0",
            ],
            &["-pipe", "-std=c++20", "-O0"],
        ];
        for (kind, expected) in DRIVERS.into_iter().zip(expected) {
            assert_eq!(case.flags(kind), expected, "{kind:?}");
        }
    }

    /// `flags` with `removed` gone and `added` present, compared with the
    /// defaults: what one row of the table changes.
    fn assert_row(name: &str, change: impl Fn(&mut Case), rows: [(&[&str], &[&str]); 4]) {
        assert_row_for(Case::new, name, change, rows);
    }

    /// [`assert_row`] for a C package (C17).
    fn c_case() -> Case {
        let mut case = Case::new();
        case.lang = Lang::C;
        case.standard = Standard::C17;
        case
    }

    fn assert_row_for(
        start: fn() -> Case,
        name: &str,
        change: impl Fn(&mut Case),
        rows: [(&[&str], &[&str]); 4],
    ) {
        let base = start();
        let mut case = start();
        change(&mut case);
        for (kind, (removed, added)) in DRIVERS.into_iter().zip(rows) {
            let before = base.flags(kind);
            let after = case.flags(kind);
            let mut expected: Vec<String> = before
                .iter()
                .filter(|f| !removed.contains(&f.as_str()))
                .cloned()
                .collect();
            for flag in added {
                assert!(
                    after.iter().any(|f| f == flag),
                    "{name} {kind:?}: `{flag}` missing from {after:?}"
                );
                if !expected.iter().any(|f| f == flag) {
                    expected.push((*flag).to_owned());
                }
            }
            let mut sorted_after = after.clone();
            sorted_after.sort();
            expected.sort();
            assert_eq!(sorted_after, expected, "{name} {kind:?}");
        }
    }

    /// Mutation: change, drop or misplace any setting's flags for any driver
    /// (`docs/en/specs/build.md`, "Settings and flags"); this test fails.
    #[test]
    fn every_setting_gives_the_tables_flags_on_every_driver() {
        type Row = (
            &'static str,
            fn(&mut Case),
            [(&'static [&'static str], &'static [&'static str]); 4],
        );
        let rows: Vec<Row> = vec![
            (
                "c++17",
                |c| c.standard = Standard::Cxx17,
                [
                    (&["/std:c++20"], &["/std:c++17"]),
                    (&["/std:c++20"], &["/std:c++17"]),
                    (&["-std=c++20"], &["-std=c++17"]),
                    (&["-std=c++20"], &["-std=c++17"]),
                ],
            ),
            (
                "c++23",
                |c| c.standard = Standard::Cxx23,
                [
                    (&["/std:c++20"], &["/std:c++23"]),
                    (&["/std:c++20"], &["/clang:-std=c++23"]),
                    (&["-std=c++20"], &["-std=c++23"]),
                    (&["-std=c++20"], &["-std=c++23"]),
                ],
            ),
            (
                "warnings all",
                |c| c.build.warnings = Warnings::All,
                [
                    (&[], &["/W4"]),
                    (&[], &["/W4"]),
                    (&[], &["-Wall", "-Wextra"]),
                    (&[], &["-Wall", "-Wextra"]),
                ],
            ),
            (
                "warnings pedantic",
                |c| c.build.warnings = Warnings::Pedantic,
                [
                    (&[], &["/W4", "/permissive-"]),
                    (&[], &["/W4", "-Wpedantic"]),
                    (&[], &["-Wall", "-Wextra", "-Wpedantic"]),
                    (&[], &["-Wall", "-Wextra", "-Wpedantic"]),
                ],
            ),
            (
                "warnings-as-errors",
                |c| c.build.warnings_as_errors = true,
                [
                    (&[], &["/WX"]),
                    (&[], &["/WX"]),
                    (&[], &["-Werror"]),
                    (&[], &["-Werror"]),
                ],
            ),
            (
                "defines",
                |c| c.build.defines = vec!["A=1".into()],
                [
                    (&[], &["/DA=1"]),
                    (&[], &["/DA=1"]),
                    (&[], &["-DA=1"]),
                    (&[], &["-DA=1"]),
                ],
            ),
            (
                "test",
                |c| c.test = true,
                [
                    (&[], &["/DCUNO_TEST"]),
                    (&[], &["/DCUNO_TEST"]),
                    (&[], &["-DCUNO_TEST"]),
                    (&[], &["-DCUNO_TEST"]),
                ],
            ),
            (
                "include dirs",
                |c| {
                    c.include_dirs = vec!["src".into()];
                    c.build.include_dirs = vec!["inc".into()];
                },
                [
                    (&[], &["/Isrc", "/Iinc"]),
                    (&[], &["/Isrc", "/Iinc"]),
                    (&[], &["-Isrc", "-Iinc"]),
                    (&[], &["-Isrc", "-Iinc"]),
                ],
            ),
            (
                "runtime static",
                |c| c.build.runtime = Runtime::Static,
                [
                    (&["/MD"], &["/MT"]),
                    (&["/MD"], &["/MT"]),
                    (&["-fms-runtime-lib=dll"], &["-fms-runtime-lib=static"]),
                    // GCC's runtime is chosen when linking.
                    (&[], &[]),
                ],
            ),
            (
                "exceptions false",
                |c| c.build.exceptions = false,
                [
                    (&["/EHsc"], &["/we4530", "/D_HAS_EXCEPTIONS=0"]),
                    (&["/EHsc"], &["/D_HAS_EXCEPTIONS=0"]),
                    (&[], &["-fno-exceptions", "-D_HAS_EXCEPTIONS=0"]),
                    // libstdc++ needs no `_HAS_EXCEPTIONS`.
                    (&[], &["-fno-exceptions"]),
                ],
            ),
            (
                "rtti false",
                |c| c.build.rtti = false,
                [
                    (&[], &["/GR-", "/we4541"]),
                    (&[], &["/GR-", "-Werror=rtti"]),
                    (&[], &["-fno-rtti"]),
                    (&[], &["-fno-rtti"]),
                ],
            ),
            (
                "opt-level 1",
                |c| c.profile.opt_level = OptLevel::O1,
                [
                    (&["/Od"], &["/O2"]),
                    (&["/Od"], &["/O2"]),
                    (&["-O0"], &["-O1"]),
                    (&["-O0"], &["-O1"]),
                ],
            ),
            (
                "opt-level 2",
                |c| c.profile.opt_level = OptLevel::O2,
                [
                    (&["/Od"], &["/O2"]),
                    (&["/Od"], &["/O2"]),
                    (&["-O0"], &["-O2"]),
                    (&["-O0"], &["-O2"]),
                ],
            ),
            (
                "opt-level 3",
                |c| c.profile.opt_level = OptLevel::O3,
                [
                    (&["/Od"], &["/O2"]),
                    (&["/Od"], &["/O2"]),
                    (&["-O0"], &["-O3"]),
                    (&["-O0"], &["-O3"]),
                ],
            ),
            (
                "opt-level s",
                |c| c.profile.opt_level = OptLevel::Size,
                [
                    (&["/Od"], &["/O1"]),
                    (&["/Od"], &["/O1"]),
                    (&["-O0"], &["-Os"]),
                    (&["-O0"], &["-Os"]),
                ],
            ),
            (
                "debug-info",
                |c| c.profile.debug_info = true,
                [
                    (&[], &["/Z7"]),
                    (&[], &["/Z7"]),
                    (&[], &["-g"]),
                    (&[], &["-g"]),
                ],
            ),
            (
                "debug-assertions false",
                |c| c.profile.debug_assertions = false,
                [
                    (&[], &["/DNDEBUG"]),
                    (&[], &["/DNDEBUG"]),
                    (&[], &["-DNDEBUG"]),
                    (&[], &["-DNDEBUG"]),
                ],
            ),
            (
                "lto",
                |c| c.profile.lto = true,
                [
                    (&[], &["/GL"]),
                    (&[], &["-flto"]),
                    (&[], &["-flto"]),
                    (&[], &["-flto", "-ffat-lto-objects"]),
                ],
            ),
            (
                // cl adds `/Oi`, for its `memcpy` checks, and `/wd5072`, its
                // warning on a build without debug information (build.md,
                // "Sanitizers").
                "sanitize address",
                |c| c.profile.sanitize.insert(Sanitizer::Address),
                [
                    (&[], &["/fsanitize=address", "/Oi", "/wd5072"]),
                    (&[], &["-fsanitize=address"]),
                    (&[], &["-fsanitize=address"]),
                    (&[], &["-fsanitize=address"]),
                ],
            ),
            (
                "raw flags",
                |c| c.build.flags = vec!["/raw".into()],
                [
                    (&[], &["/raw"]),
                    (&[], &["/raw"]),
                    (&[], &["/raw"]),
                    (&[], &["/raw"]),
                ],
            ),
        ];
        for (name, change, row) in rows {
            assert_row(name, change, row);
        }
    }

    /// Mutation: give a C source a C++-only flag, or map a C standard wrongly;
    /// this test fails.
    #[test]
    fn c_sources_get_the_c_standard_and_no_cxx_only_flag() {
        for (standard, msvc, clang) in [
            (Standard::C11, "/std:c11", "-std=c11"),
            (Standard::C17, "/std:c17", "-std=c17"),
            (Standard::C23, "/std:clatest", "-std=c2x"),
        ] {
            let mut case = Case::new();
            case.lang = Lang::C;
            case.standard = standard;
            case.build.exceptions = false;
            case.build.rtti = false;
            for kind in DRIVERS {
                let flags = case.flags(kind);
                let expected = match (kind, standard) {
                    (CompilerKind::Clang | CompilerKind::Gcc, _) => clang,
                    (CompilerKind::ClangCl, Standard::C23) => "/clang:-std=c2x",
                    _ => msvc,
                };
                assert!(flags.iter().any(|f| f == expected), "{kind:?} {flags:?}");
                for cxx_only in [
                    "/Zc:__cplusplus",
                    "/EHsc",
                    "/GR-",
                    "-fno-rtti",
                    "-fno-exceptions",
                    "/D_HAS_EXCEPTIONS=0",
                    "-D_HAS_EXCEPTIONS=0",
                    "/we4530",
                    "/we4541",
                    "-Werror=rtti",
                ] {
                    assert!(
                        !flags.iter().any(|f| f == cxx_only),
                        "{kind:?} {standard:?} {flags:?}"
                    );
                }
            }
        }
    }

    /// A recipe library's headers are system headers, after every other
    /// include directory: `/external:I` with `/external:W0` once in the cl
    /// style, `-isystem` in the GNU style; with none, neither appears
    /// (`docs/en/specs/build.md`, "Settings and flags").
    ///
    /// Mutation: pass them as `/I` or `-I`, before the others, or leave out
    /// `/external:W0` or add it with none; this test fails.
    #[test]
    fn a_recipe_library_s_headers_are_system_headers() {
        let mut case = Case::new();
        case.build.include_dirs = vec!["user".into()];
        for kind in DRIVERS {
            let none = case.flags(kind);
            assert!(
                !none
                    .iter()
                    .any(|f| f.starts_with("/external") || f.starts_with("-isystem")),
                "{kind:?} {none:?}"
            );
        }
        case.system_include_dirs = vec!["sdk".into(), "sdk2".into()];
        for kind in DRIVERS {
            let flags = case.flags(kind);
            let wanted: &[&str] = if matches!(kind.syntax(), Syntax::Cl) {
                &[
                    "/Iuser",
                    "/external:Isdk",
                    "/external:Isdk2",
                    "/external:W0",
                ]
            } else {
                &["-Iuser", "-isystemsdk", "-isystemsdk2"]
            };
            let at: Vec<usize> = wanted
                .iter()
                .map(|w| {
                    flags
                        .iter()
                        .position(|f| f == w)
                        .unwrap_or_else(|| panic!("{kind:?} {w} {flags:?}"))
                })
                .collect();
            assert!(at.windows(2).all(|w| w[0] < w[1]), "{kind:?} {flags:?}");
            assert_eq!(
                flags.iter().filter(|f| *f == "/external:W0").count(),
                usize::from(matches!(kind.syntax(), Syntax::Cl)),
                "{kind:?}"
            );
        }
    }

    /// Mutation: put the raw flags anywhere but last, or put the user's
    /// defines after cuno's own or the directories cuno adds after the user's;
    /// this test fails.
    #[test]
    fn the_order_is_the_documented_one() {
        let mut case = Case::new();
        case.build.flags = vec!["/raw".into()];
        case.build.defines = vec!["USER".into()];
        case.build.include_dirs = vec!["user".into()];
        case.include_dirs = vec!["src".into()];
        case.test = true;
        case.profile.debug_assertions = false;
        for kind in DRIVERS {
            let flags = case.flags(kind);
            assert_eq!(flags.last().map(String::as_str), Some("/raw"), "{kind:?}");
            let at = |suffix: &str| flags.iter().position(|f| f.ends_with(suffix)).unwrap();
            assert!(
                at("USER") < at("NDEBUG") && at("NDEBUG") < at("CUNO_TEST"),
                "{flags:?}"
            );
            assert!(at("src") < at("user"), "{flags:?}");
            assert!(at("CUNO_TEST") < at("src"), "{flags:?}");
        }
    }

    /// Mutation: use the wrong mode switch or language switch, drop the
    /// object, or name an object when only checking; this test fails.
    #[test]
    fn a_source_is_compiled_or_checked_in_the_packages_language() {
        let case = Case::new();
        let source = Path::new("a.h");
        let object = Path::new("a.obj");
        for (kind, mode, lang, first, language, output) in [
            (
                CompilerKind::Msvc,
                Mode::Compile,
                Lang::Cxx,
                "/c",
                vec!["/TP"],
                vec!["/Foa.obj"],
            ),
            (
                CompilerKind::ClangCl,
                Mode::Compile,
                Lang::C,
                "/c",
                vec!["/TC"],
                vec!["/Foa.obj"],
            ),
            (
                CompilerKind::Clang,
                Mode::Compile,
                Lang::Cxx,
                "-c",
                vec!["-x", "c++"],
                vec!["-o", "a.obj"],
            ),
            (
                CompilerKind::Clang,
                Mode::Check,
                Lang::C,
                "-fsyntax-only",
                vec!["-x", "c"],
                vec![],
            ),
            (
                CompilerKind::Msvc,
                Mode::Check,
                Lang::C,
                "/Zs",
                vec!["/TC"],
                vec![],
            ),
        ] {
            let input = CompileInput {
                kind,
                target: windows(),
                lang,
                standard: if lang == Lang::C {
                    Standard::C17
                } else {
                    Standard::Cxx20
                },
                build: &case.build,
                profile: &case.profile,
                include_dirs: &[],
                system_include_dirs: &[],
                test: false,
                library: None,
                mode,
            };
            let args = strings(compile_args(&input, source, Some(object)));
            let flags = strings(compile_flags(&input));
            let mut expected = vec![first.to_owned()];
            expected.extend(flags);
            expected.extend(language.into_iter().map(str::to_owned));
            expected.push("a.h".to_owned());
            expected.extend(output.into_iter().map(str::to_owned));
            assert_eq!(args, expected, "{kind:?} {mode:?}");
        }
    }

    /// Mutation: drop any setting the two languages share for a C package
    /// (defines, include directories, warnings, runtime, optimisation, debug
    /// information, `NDEBUG`, LTO, `CUNO_TEST`, raw flags); this test fails.
    #[test]
    fn a_c_package_gets_every_shared_setting() {
        type Row = (
            &'static str,
            fn(&mut Case),
            [(&'static [&'static str], &'static [&'static str]); 4],
        );
        let same = |a: &'static [&'static str], c: &'static [&'static str]| {
            [(&[][..], a), (&[][..], a), (&[][..], c), (&[][..], c)]
        };
        let rows: Vec<Row> = vec![
            (
                "warnings all",
                |c| c.build.warnings = Warnings::All,
                same(&["/W4"], &["-Wall", "-Wextra"]),
            ),
            (
                "warnings-as-errors",
                |c| c.build.warnings_as_errors = true,
                same(&["/WX"], &["-Werror"]),
            ),
            (
                "defines",
                |c| c.build.defines = vec!["A".into()],
                same(&["/DA"], &["-DA"]),
            ),
            (
                "test",
                |c| c.test = true,
                same(&["/DCUNO_TEST"], &["-DCUNO_TEST"]),
            ),
            (
                "include dirs",
                |c| c.build.include_dirs = vec!["inc".into()],
                same(&["/Iinc"], &["-Iinc"]),
            ),
            (
                "debug-info",
                |c| c.profile.debug_info = true,
                same(&["/Z7"], &["-g"]),
            ),
            (
                "debug-assertions false",
                |c| c.profile.debug_assertions = false,
                same(&["/DNDEBUG"], &["-DNDEBUG"]),
            ),
            (
                "raw flags",
                |c| c.build.flags = vec!["/raw".into()],
                same(&["/raw"], &["/raw"]),
            ),
            (
                "runtime static",
                |c| c.build.runtime = Runtime::Static,
                [
                    (&["/MD"], &["/MT"]),
                    (&["/MD"], &["/MT"]),
                    (&["-fms-runtime-lib=dll"], &["-fms-runtime-lib=static"]),
                    (&[], &[]),
                ],
            ),
            (
                "opt-level s",
                |c| c.profile.opt_level = OptLevel::Size,
                [
                    (&["/Od"], &["/O1"]),
                    (&["/Od"], &["/O1"]),
                    (&["-O0"], &["-Os"]),
                    (&["-O0"], &["-Os"]),
                ],
            ),
            (
                "lto",
                |c| c.profile.lto = true,
                [
                    (&[], &["/GL"]),
                    (&[], &["-flto"]),
                    (&[], &["-flto"]),
                    (&[], &["-flto", "-ffat-lto-objects"]),
                ],
            ),
            (
                "exceptions false",
                |c| c.build.exceptions = false,
                [(&[], &[]), (&[], &[]), (&[], &[]), (&[], &[])],
            ),
            (
                "rtti false",
                |c| c.build.rtti = false,
                [(&[], &[]), (&[], &[]), (&[], &[]), (&[], &[])],
            ),
        ];
        for (name, change, row) in rows {
            assert_row_for(c_case, name, change, row);
        }
    }

    /// Mutation: name an object when none is given; this test fails.
    #[test]
    fn compiling_without_an_object_names_none() {
        let case = Case::new();
        for kind in DRIVERS {
            let input = CompileInput {
                kind,
                target: windows(),
                lang: Lang::Cxx,
                standard: Standard::Cxx20,
                build: &case.build,
                profile: &case.profile,
                include_dirs: &[],
                system_include_dirs: &[],
                test: false,
                library: None,
                mode: Mode::Compile,
            };
            let args = strings(compile_args(&input, Path::new("a.cpp"), None));
            assert_eq!(args.last().map(String::as_str), Some("a.cpp"), "{kind:?}");
        }
    }

    /// `CUNO_TEST_UNIT` is given to a test build of C by MSVC alone, and
    /// differs between two sources while staying the same for one.
    ///
    /// Mutations:
    /// - give it to C++, to clang-cl, to GCC or Clang, or to a normal build
    /// - give every source one value
    /// - make it from the file name alone
    /// - leave it out of a check
    ///
    /// Each makes this test fail.
    #[test]
    fn only_msvc_c_test_builds_get_a_unit() {
        let case = Case::new();
        let unit_in = |mode, kind, lang, test, source: &str| {
            let input = CompileInput {
                kind,
                target: windows(),
                lang,
                standard: if lang == Lang::C {
                    Standard::C17
                } else {
                    Standard::Cxx17
                },
                build: &case.build,
                profile: &case.profile,
                include_dirs: &[],
                system_include_dirs: &[],
                test,
                library: None,
                mode,
            };
            strings(compile_args(&input, Path::new(source), None))
                .into_iter()
                .find(|a| a.starts_with("/DCUNO_TEST_UNIT="))
        };
        let unit =
            |kind, lang, test, source: &str| unit_in(Mode::Compile, kind, lang, test, source);
        let a = unit(CompilerKind::Msvc, Lang::C, true, "C:/p/src/a/m.c");
        let b = unit(CompilerKind::Msvc, Lang::C, true, "C:/p/src/b/m.c");
        assert!(a.is_some(), "{a:?}");
        // Files of one name in two directories differ too.
        assert_ne!(a, b);
        assert_eq!(a, unit(CompilerKind::Msvc, Lang::C, true, "C:/p/src/a/m.c"));
        // A check compiles as the build does, with the same value.
        assert_eq!(
            a,
            unit_in(
                Mode::Check,
                CompilerKind::Msvc,
                Lang::C,
                true,
                "C:/p/src/a/m.c"
            )
        );
        for (kind, lang, test) in [
            (CompilerKind::Msvc, Lang::Cxx, true),
            (CompilerKind::Msvc, Lang::C, false),
            (CompilerKind::ClangCl, Lang::C, true),
            (CompilerKind::Clang, Lang::C, true),
            (CompilerKind::Gcc, Lang::C, true),
        ] {
            assert_eq!(
                unit(kind, lang, test, "src/a.c"),
                None,
                "{kind:?} {lang:?} {test}"
            );
        }
    }

    /// Mutations:
    /// - let a cl too old for `c++23` or `c23` through
    /// - reject a cl that is new enough
    /// - hold Clang to a version
    /// - let a GCC before 11 take `c++23`
    /// - hold GCC 10 to C23
    ///
    /// Each makes this test fail.
    #[test]
    fn an_standard_cl_does_not_know_is_an_error() {
        let v = |minor| Version {
            major: 19,
            minor,
            patch: 0,
        };
        let old = Version {
            major: 17,
            minor: 0,
            patch: 0,
        };
        assert!(check_standard(CompilerKind::Msvc, v(52), Standard::Cxx23).is_ok());
        assert!(check_standard(CompilerKind::Msvc, v(37), Standard::C23).is_ok());
        let err = check_standard(CompilerKind::Msvc, v(51), Standard::Cxx23).unwrap_err();
        assert_eq!(
            err.to_string(),
            "msvc 19.51.0 does not support cxx-std = \"c++23\""
        );
        assert_eq!(
            cuno_core::CunoError::help(&err).as_deref(),
            Some("use msvc 19.52.0 or newer, or choose another standard or compiler")
        );
        assert!(check_standard(CompilerKind::Msvc, v(36), Standard::C23).is_err());
        assert!(check_standard(CompilerKind::Msvc, v(29), Standard::Cxx20).is_ok());
        for kind in [CompilerKind::Clang, CompilerKind::ClangCl] {
            for standard in [Standard::Cxx23, Standard::C23] {
                assert!(
                    check_standard(kind, old, standard).is_ok(),
                    "{kind:?} {standard:?}"
                );
            }
        }
        let gcc = |major| Version {
            major,
            minor: 0,
            patch: 0,
        };
        assert!(check_standard(CompilerKind::Gcc, gcc(11), Standard::Cxx23).is_ok());
        let err = check_standard(CompilerKind::Gcc, gcc(10), Standard::Cxx23).unwrap_err();
        assert_eq!(
            err.to_string(),
            "gcc 10.0.0 does not support cxx-std = \"c++23\""
        );
        assert!(check_standard(CompilerKind::Gcc, gcc(10), Standard::C23).is_ok());
    }

    /// Each driver is asked for its header dependencies in its own way, the
    /// file named where it writes one (`build.md`, "Settings and flags").
    ///
    /// Mutations:
    /// - ask clang-cl for `/showIncludes` (which leaves out `#embed` files)
    /// - ask clang-cl for its runtime `-MD`
    /// - ask cl for a `-MD` file
    /// - leave out `-MF`
    ///
    /// Each makes this test fail.
    #[test]
    fn each_driver_reports_its_headers_its_own_way() {
        let file = Path::new("C:/p/a.cpp.d");
        let args = |kind| strings(dependency_args(kind, file));
        assert_eq!(
            args(CompilerKind::Msvc),
            ["/sourceDependencies", "C:/p/a.cpp.d"]
        );
        assert_eq!(
            args(CompilerKind::ClangCl),
            ["/clang:-MD", "/clang:-MFC:/p/a.cpp.d"]
        );
        assert_eq!(args(CompilerKind::Clang), ["-MD", "-MF", "C:/p/a.cpp.d"]);
        assert_eq!(args(CompilerKind::Gcc), ["-MD", "-MF", "C:/p/a.cpp.d"]);
    }
}
