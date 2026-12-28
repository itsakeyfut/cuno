//! What the build does about a profile's sanitizers, for one compiler,
//! target and set: whether it refuses them, and the arguments, directories
//! and CMake settings it uses (`docs/en/specs/build.md`, "Sanitizers").
//! The compile and link argument builders of `flags` ask the functions
//! here; outside `cuno-toolchain`, [`SanitizerSetup`] gives the graph its
//! link directory, a recipe its CMake settings, and `cuno run` its DLL
//! directory, from one value.

use std::path::{Path, PathBuf};

use super::cmake::{CMakeSanitizers, cmake_sanitizers};
use super::{Runtime, Sanitizer, Sanitizers};
use crate::compiler::CompilerKind;
use crate::{Target, TargetOs};

/// Linux clang's shared sanitizer runtimes, in the directory the driver
/// reports (`-print-runtime-dir`), with whether each honours a program's
/// own options (`docs/en/specs/build.md`, "Sanitizers"). A runtime that
/// does not is not linked shared: a program that asks to stop at its first
/// error would run on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SharedSanitizerRuntime {
    /// The directory.
    pub dir: PathBuf,
    /// AddressSanitizer's (`libclang_rt.asan`) honours
    /// `__asan_default_options`; it also stands for UndefinedBehaviorSanitizer
    /// alone, which links `libclang_rt.ubsan_standalone`.
    pub address: bool,
    /// ThreadSanitizer's (`libclang_rt.tsan`) honours `__tsan_default_options`.
    pub thread: bool,
}

/// The shared runtime library a set of sanitizers links on Linux clang, in
/// the order one wins over another.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum SharedRuntime {
    Address,
    Thread,
}

impl SharedSanitizerRuntime {
    /// The directory, when the runtime that `sanitizers` links can be
    /// shared with the C runtime `runtime`: ThreadSanitizer's for a set with
    /// it, which also needs the C runtime's shared libraries (clang links
    /// none of its unwinder into the shared ThreadSanitizer, and a static
    /// C runtime hides it: `_Unwind_Backtrace` is then undefined), and
    /// AddressSanitizer's otherwise. UndefinedBehaviorSanitizer alone links
    /// its own runtime (`libclang_rt.ubsan_standalone`); AddressSanitizer's
    /// answer stands for it, as it has since the shared runtime was added
    /// (`docs/en/specs/build.md`, "Sanitizers").
    pub fn dir_for(&self, sanitizers: Sanitizers, runtime: Runtime) -> Option<&Path> {
        // Which shared runtime each sanitizer needs; ThreadSanitizer's holds
        // UndefinedBehaviorSanitizer too, so it wins over the others.
        let needs = |sanitizer| match sanitizer {
            Sanitizer::Thread => SharedRuntime::Thread,
            Sanitizer::Address | Sanitizer::Undefined => SharedRuntime::Address,
        };
        let linked = sanitizers.iter().map(needs).max()?;
        let usable = match linked {
            SharedRuntime::Thread => self.thread && runtime == Runtime::Dynamic,
            SharedRuntime::Address => self.address,
        };
        usable.then_some(self.dir.as_path())
    }
}

/// What a build does about one compiler's sanitizers for one target and
/// set, once [`sanitizer_refusal`] has not refused them
/// (`docs/en/specs/build.md`, "Sanitizers"). Empty when none is asked for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SanitizerSetup {
    /// The runtime directory a link through cuno's driver names: Windows
    /// clang's for AddressSanitizer, Linux clang's shared runtime for
    /// RUNPATH.
    pub driver_link_dir: Option<PathBuf>,
    /// The runtime directory a recipe's link names when CMake builds it:
    /// clang-cl's for lld-link on Windows, Linux clang's shared runtime.
    cmake_link_dir: Option<PathBuf>,
    /// The directory a Windows program's AddressSanitizer DLL is in, which
    /// `cuno run`, `cuno test` and `cuno bench` put first on `PATH`.
    pub run_dll_dir: Option<PathBuf>,
    /// A program needs that DLL and none was found: it will not start
    /// unless the DLL is on `PATH`, which the caller warns about.
    pub dll_missing: bool,
    /// The compiler and target, kept for [`SanitizerSetup::cmake`]: `None`
    /// only in the empty setup, which asks for no sanitizer. The CMake
    /// settings are a method because only a recipe has a C runtime to give.
    built_for: Option<(CompilerKind, Target)>,
    sanitizers: Sanitizers,
}

impl SanitizerSetup {
    /// The setup for `sanitizers` with `kind`, whose driver is `executable`,
    /// for `target` with the C runtime `runtime`; `shared_runtime` is what the prepared toolchain found
    /// of Linux clang's shared runtimes, used when the one `sanitizers`
    /// link can be shared. Looks on disk only when a sanitizer is asked for.
    pub fn new(
        kind: CompilerKind,
        target: Target,
        sanitizers: Sanitizers,
        runtime: Runtime,
        executable: &Path,
        shared_runtime: Option<&SharedSanitizerRuntime>,
    ) -> SanitizerSetup {
        if !sanitizers.any() {
            return SanitizerSetup::default();
        }
        let shared_runtime = shared_runtime.and_then(|r| r.dir_for(sanitizers, runtime));
        let dll_needed =
            target.os() == TargetOs::Windows && sanitizers.contains(Sanitizer::Address);
        let run_dll_dir = dll_needed
            .then(|| asan_runtime_dir(kind, executable))
            .flatten();
        SanitizerSetup {
            driver_link_dir: sanitizer_dir_for_driver_link(
                target,
                kind,
                executable,
                shared_runtime,
            ),
            cmake_link_dir: sanitizer_dir_for_cmake_link(target, kind, executable, shared_runtime),
            dll_missing: dll_needed && run_dll_dir.is_none(),
            run_dll_dir,
            built_for: Some((kind, target)),
            sanitizers,
        }
    }

    /// What a recipe's CMake build is given, with the C runtime `runtime`.
    pub fn cmake(&self, runtime: Runtime) -> CMakeSanitizers {
        match self.built_for {
            Some((kind, target)) => cmake_sanitizers(
                kind,
                target,
                runtime,
                self.sanitizers,
                self.cmake_link_dir.as_deref(),
            ),
            None => CMakeSanitizers::default(),
        }
    }
}

/// What each compile through `kind`'s driver takes for `sanitizers`: the
/// one argument that turns them on, [`stop_on_undefined`], and cl's
/// `/Oi /wd5072` with AddressSanitizer, as cl checks the copies of `memcpy`
/// only as an intrinsic, which `/Od` leaves off, and warns, an error under
/// `/WX`, that a build without debug information has AddressSanitizer on.
pub(crate) fn sanitizer_compile_args(kind: CompilerKind, sanitizers: Sanitizers) -> Vec<String> {
    let Some(flag) = sanitize_flag(kind, sanitizers) else {
        return Vec::new();
    };
    let mut args = vec![flag];
    args.extend(stop_on_undefined(sanitizers).map(str::to_owned));
    if kind == CompilerKind::Msvc {
        args.extend(["/Oi".to_owned(), "/wd5072".to_owned()]);
    }
    args
}

/// The flag that makes UndefinedBehaviorSanitizer stop the program at its
/// first report, when `sanitizers` has it: by default it reports and goes
/// on, and a test with undefined behaviour passed (`docs/en/specs/build.md`,
/// "Sanitizers"). Every compiler that has the sanitizer takes it; MSVC,
/// which has none, is refused before a build is planned. A link through a
/// driver takes it too: under LTO, GCC emits most of the checks at link
/// time and reads the link's setting, so a link without it lets them go on.
pub(crate) fn stop_on_undefined(sanitizers: Sanitizers) -> Option<&'static str> {
    sanitizers
        .contains(Sanitizer::Undefined)
        .then_some("-fno-sanitize-recover=undefined")
}

/// The one argument that turns on `sanitizers` for `kind`, compiling or
/// linking through its driver; `None` when none is asked for. MSVC has
/// AddressSanitizer alone, and what a compiler cannot do is refused before
/// a build is planned (`docs/en/specs/build.md`, "Sanitizers").
pub(crate) fn sanitize_flag(kind: CompilerKind, sanitizers: Sanitizers) -> Option<String> {
    let names = sanitizers.names();
    if names.is_empty() {
        return None;
    }
    let prefix = match kind {
        CompilerKind::Msvc => "/fsanitize=",
        CompilerKind::ClangCl
        | CompilerKind::Clang
        | CompilerKind::AppleClang
        | CompilerKind::Gcc => "-fsanitize=",
    };
    Some(format!("{prefix}{}", names.join(",")))
}

/// Whether `kind` has `sanitizer` for programs that run on `os`: MSVC has no
/// UndefinedBehaviorSanitizer, MinGW's GCC ships no runtime, and no Windows
/// compiler has ThreadSanitizer (`docs/en/specs/build.md`, "Sanitizers").
/// GCC has none for macOS either (its libsanitizer leaves it out), though
/// cuno does not select GCC on macOS at all (`toolchain.md`).
fn supported(kind: CompilerKind, os: TargetOs, sanitizer: Sanitizer) -> bool {
    match (sanitizer, kind, os) {
        (Sanitizer::Address, CompilerKind::Gcc, TargetOs::Windows) => false,
        (Sanitizer::Address, CompilerKind::Gcc, TargetOs::Linux | TargetOs::Macos) => true,
        (
            Sanitizer::Address,
            CompilerKind::Msvc
            | CompilerKind::ClangCl
            | CompilerKind::Clang
            | CompilerKind::AppleClang,
            _,
        ) => true,
        (Sanitizer::Undefined, CompilerKind::Msvc, _) => false,
        (Sanitizer::Undefined, CompilerKind::Gcc, TargetOs::Windows) => false,
        (Sanitizer::Undefined, CompilerKind::Gcc, TargetOs::Linux | TargetOs::Macos) => true,
        (
            Sanitizer::Undefined,
            CompilerKind::ClangCl | CompilerKind::Clang | CompilerKind::AppleClang,
            _,
        ) => true,
        (Sanitizer::Thread, CompilerKind::Msvc | CompilerKind::ClangCl, _) => false,
        (
            Sanitizer::Thread,
            CompilerKind::Clang | CompilerKind::Gcc | CompilerKind::AppleClang,
            TargetOs::Windows,
        ) => false,
        (Sanitizer::Thread, CompilerKind::Gcc, TargetOs::Macos) => false,
        (Sanitizer::Thread, CompilerKind::Gcc, TargetOs::Linux) => true,
        (
            Sanitizer::Thread,
            CompilerKind::Clang | CompilerKind::AppleClang,
            TargetOs::Linux | TargetOs::Macos,
        ) => true,
    }
}

/// Whether `a` and `b` can be in one program, for any compiler: clang and
/// GCC both refuse AddressSanitizer with ThreadSanitizer
/// (`docs/en/specs/build.md`, "Sanitizers"). Every pair is spelled out, no
/// wildcard, so a new sanitizer must decide each of its pairs here.
fn combine(a: Sanitizer, b: Sanitizer) -> bool {
    match (a, b) {
        (Sanitizer::Address, Sanitizer::Thread) | (Sanitizer::Thread, Sanitizer::Address) => false,
        (Sanitizer::Address, Sanitizer::Address | Sanitizer::Undefined)
        | (Sanitizer::Undefined, Sanitizer::Address | Sanitizer::Undefined | Sanitizer::Thread)
        | (Sanitizer::Thread, Sanitizer::Undefined | Sanitizer::Thread) => true,
    }
}

/// Every pair of different sanitizers in `sanitizers`, in the order of
/// `Sanitizer::ALL`.
fn pairs(sanitizers: Sanitizers) -> impl Iterator<Item = (Sanitizer, Sanitizer)> {
    (sanitizers.iter().enumerate())
        .flat_map(move |(i, a)| sanitizers.iter().skip(i + 1).map(move |b| (a, b)))
}

/// Why a program cannot be built with a set of sanitizers
/// (`docs/en/specs/build.md`, "Sanitizers").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SanitizerRefusal {
    /// Two sanitizers no compiler puts in one program: AddressSanitizer and
    /// ThreadSanitizer.
    Incompatible(Sanitizer, Sanitizer),
    /// The compiler has no such sanitizer for the target.
    Unsupported(Sanitizer),
    /// LLVM's UndefinedBehaviorSanitizer for C++ on Windows is built for
    /// the static C runtime alone.
    UndefinedNeedsStaticRuntime,
}

/// Why `kind` cannot build a program for `target` with `sanitizers` and
/// the C runtime `runtime`, if it cannot; `cxx` is whether the package or
/// one of its dependencies is C++ (`docs/en/specs/build.md`,
/// "Sanitizers"). Every command that compiles asks this, so they refuse
/// alike.
pub fn sanitizer_refusal(
    kind: CompilerKind,
    target: Target,
    sanitizers: Sanitizers,
    runtime: Runtime,
    cxx: bool,
) -> Option<SanitizerRefusal> {
    // Whatever the compiler, and before what it lacks, so the message names
    // the setting rather than the compiler.
    for (a, b) in pairs(sanitizers) {
        if !combine(a, b) {
            return Some(SanitizerRefusal::Incompatible(a, b));
        }
    }
    if let Some(sanitizer) = sanitizers
        .iter()
        .find(|s| !supported(kind, target.os(), *s))
    {
        return Some(SanitizerRefusal::Unsupported(sanitizer));
    }
    // LLVM's UndefinedBehaviorSanitizer for C++ on Windows is built for the
    // static C runtime alone: C++ code checked by it does not link to the C
    // runtime's DLL, unless AddressSanitizer's DLL brings it along.
    let undefined_alone =
        sanitizers.contains(Sanitizer::Undefined) && !sanitizers.contains(Sanitizer::Address);
    (ubsan_cxx_needs_static_runtime(target, kind)
        && undefined_alone
        && runtime == Runtime::Dynamic
        && cxx)
        .then_some(SanitizerRefusal::UndefinedNeedsStaticRuntime)
}

/// The AddressSanitizer runtime that a Windows program built by `kind`
/// (whose driver is `executable`) loads: the directory holding
/// `clang_rt.asan_dynamic-x86_64.dll`, beside `cl.exe` for MSVC and in the
/// LLVM installation's `lib/clang/<version>/lib/windows` for clang-cl and
/// clang, the newest first. `None` when there is none to find
/// (`docs/en/specs/build.md`, "Sanitizers").
fn asan_runtime_dir(kind: CompilerKind, executable: &Path) -> Option<PathBuf> {
    const DLL: &str = "clang_rt.asan_dynamic-x86_64.dll";
    let bin = executable.parent()?;
    match kind {
        CompilerKind::Msvc => bin.join(DLL).is_file().then(|| bin.to_owned()),
        CompilerKind::ClangCl | CompilerKind::Clang => newest_runtime_dir(
            &bin.parent()?.join("lib").join("clang"),
            &[("windows", DLL)],
        ),
        CompilerKind::AppleClang | CompilerKind::Gcc => None,
    }
}

/// The newest `<version>/lib/<dir>` under `clang_lib` (LLVM's
/// `lib/clang`) that holds its `file`, for any of `layouts`, comparing
/// versions by their numbers: `22` is newer than `9`, which sorts after
/// it as text.
fn newest_runtime_dir(clang_lib: &Path, layouts: &[(&str, &str)]) -> Option<PathBuf> {
    let mut found: Vec<(Vec<u32>, PathBuf)> = std::fs::read_dir(clang_lib)
        .ok()?
        .filter_map(Result::ok)
        .flat_map(|e| {
            let version: Vec<u32> = (e.file_name().to_string_lossy().split('.'))
                .map(|n| n.parse().unwrap_or(0))
                .collect();
            layouts.iter().map(move |(dir, file)| {
                let dir = e.path().join("lib").join(dir);
                (version.clone(), dir.join(file).is_file().then_some(dir))
            })
        })
        .filter_map(|(version, dir)| Some((version, dir?)))
        .collect();
    found.sort();
    found.pop().map(|(_, dir)| dir)
}

/// Whether `kind` on `target` can link every program and library to the
/// shared sanitizer runtime, with its directory in RUNPATH
/// (`docs/en/specs/build.md`, "Sanitizers"): Linux clang, when its driver
/// names a runtime that honours a program's own options
/// (`crate::prepare::Prepared::sanitizer_runtime`). Apple Clang's is shared
/// already, Windows loads a DLL, and GCC links its own.
pub(crate) fn shared_sanitizer_runtime(target: Target, kind: CompilerKind) -> bool {
    match (target.os(), kind) {
        (TargetOs::Linux, CompilerKind::Clang) => true,
        (TargetOs::Linux, CompilerKind::Msvc | CompilerKind::ClangCl | CompilerKind::Gcc)
        | (TargetOs::Linux, CompilerKind::AppleClang)
        | (TargetOs::Windows | TargetOs::Macos, _) => false,
    }
}

/// Whether `kind`'s UndefinedBehaviorSanitizer for C++ on `target` is
/// built for the static C runtime alone, so C++ checked by it cannot link
/// to the C runtime's DLL (`docs/en/specs/build.md`, "Sanitizers"): LLVM's
/// on Windows.
fn ubsan_cxx_needs_static_runtime(target: Target, kind: CompilerKind) -> bool {
    match (target.os(), kind) {
        (TargetOs::Windows, CompilerKind::Clang | CompilerKind::ClangCl) => true,
        (TargetOs::Windows, CompilerKind::Msvc | CompilerKind::Gcc | CompilerKind::AppleClang)
        | (TargetOs::Linux | TargetOs::Macos, _) => false,
    }
}

/// What a link by `kind` for `target` adds when `sanitizers` are on, to
/// use the shared sanitizer runtime in `dir` (`docs/en/specs/build.md`,
/// "Sanitizers"): `-shared-libsan`, and `dir` in RUNPATH, given through
/// `-Xlinker` so that a comma in it is not split. Nothing without `dir`,
/// which then links the static runtime, nor where the runtime is not
/// shared this way.
pub(crate) fn shared_runtime_args(
    target: Target,
    kind: CompilerKind,
    sanitizers: Sanitizers,
    dir: Option<&Path>,
) -> Vec<String> {
    match dir {
        Some(dir) if sanitizers.any() && shared_sanitizer_runtime(target, kind) => vec![
            "-shared-libsan".to_owned(),
            "-Xlinker".to_owned(),
            "-rpath".to_owned(),
            "-Xlinker".to_owned(),
            dir.display().to_string(),
        ],
        _ => Vec::new(),
    }
}

/// The sanitizer runtime's directory that a link through `kind`'s driver
/// for `target` has to name, for cuno's own links (`docs/en/specs/build.md`,
/// "Sanitizers"): Windows clang links AddressSanitizer's libraries for the
/// C runtime's DLL by name. Elsewhere it is `shared`, the shared runtime's
/// directory the prepared toolchain found, which Linux clang writes into
/// RUNPATH. cl and clang-cl find their own.
fn sanitizer_dir_for_driver_link(
    target: Target,
    kind: CompilerKind,
    executable: &Path,
    shared: Option<&Path>,
) -> Option<PathBuf> {
    match (target.os(), kind) {
        (TargetOs::Windows, CompilerKind::Clang) => asan_runtime_dir(kind, executable),
        (TargetOs::Windows, CompilerKind::Msvc | CompilerKind::ClangCl | CompilerKind::Gcc)
        | (TargetOs::Windows, CompilerKind::AppleClang) => None,
        (TargetOs::Linux | TargetOs::Macos, _) => shared.map(Path::to_owned),
    }
}

/// The sanitizer runtime's directory that a recipe's link for `target`
/// has to name when CMake builds it with `kind` (`docs/en/specs/build.md`,
/// "Sanitizers"): Windows clang-cl's, as CMake links its objects with
/// lld-link, which does not know where clang keeps the libraries.
/// Elsewhere it is `shared`, the shared runtime's directory, for RUNPATH.
fn sanitizer_dir_for_cmake_link(
    target: Target,
    kind: CompilerKind,
    executable: &Path,
    shared: Option<&Path>,
) -> Option<PathBuf> {
    match (target.os(), kind) {
        (TargetOs::Windows, CompilerKind::ClangCl) => asan_runtime_dir(kind, executable),
        (TargetOs::Windows, CompilerKind::Msvc | CompilerKind::Clang | CompilerKind::Gcc)
        | (TargetOs::Windows, CompilerKind::AppleClang) => None,
        (TargetOs::Linux | TargetOs::Macos, _) => shared.map(Path::to_owned),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only Linux clang can link the shared sanitizer runtime with its
    /// directory in RUNPATH; every other compiler on every target keeps its
    /// own runtime (`docs/en/specs/build.md`, "Sanitizers").
    ///
    /// Mutation: give the shared runtime to macOS clang, Linux GCC or any
    /// other row; this test fails.
    #[test]
    fn only_linux_clang_links_the_shared_sanitizer_runtime() {
        use crate::HostOs;
        for host in [HostOs::Windows, HostOs::Linux, HostOs::Macos] {
            let target = Target::native(host).unwrap();
            for kind in [
                CompilerKind::Msvc,
                CompilerKind::ClangCl,
                CompilerKind::Clang,
                CompilerKind::Gcc,
                CompilerKind::AppleClang,
            ] {
                assert_eq!(
                    shared_sanitizer_runtime(target, kind),
                    host == HostOs::Linux && kind == CompilerKind::Clang,
                    "{host:?} {kind:?}"
                );
            }
        }
    }

    /// Each sanitizer is given or refused for each compiler on each
    /// system: MSVC has no UndefinedBehaviorSanitizer, MinGW's GCC has none,
    /// no Windows compiler has ThreadSanitizer, and the others have all
    /// (`docs/en/specs/build.md`, "Sanitizers"). LLVM's UndefinedBehaviorSanitizer for C++ on Windows
    /// is refused with the C runtime's DLL unless AddressSanitizer comes
    /// with it.
    ///
    /// Mutations, each failing this test:
    /// - allow `Undefined` for MSVC, or `Address` for Windows GCC
    /// - allow `Thread` on Windows or for macOS GCC, or refuse it for Linux
    ///   GCC or Apple Clang
    /// - refuse `Address` for Apple Clang or Linux GCC
    /// - drop the C runtime rule, or apply it to C or outside Windows
    #[test]
    fn each_sanitizer_is_given_or_refused_per_compiler_and_system() {
        use crate::HostOs;
        for host in [HostOs::Windows, HostOs::Linux, HostOs::Macos] {
            let target = Target::native(host).unwrap();
            for kind in CompilerKind::ALL {
                for &sanitizer in Sanitizer::ALL {
                    let given = !matches!(
                        (kind, host, sanitizer),
                        (CompilerKind::Gcc, HostOs::Windows, _)
                            | (CompilerKind::Msvc, _, Sanitizer::Undefined)
                            | (
                                CompilerKind::Msvc | CompilerKind::ClangCl,
                                _,
                                Sanitizer::Thread
                            )
                            | (_, HostOs::Windows, Sanitizer::Thread)
                            | (CompilerKind::Gcc, HostOs::Macos, Sanitizer::Thread)
                    );
                    let one = [sanitizer].into_iter().collect::<Sanitizers>();
                    let refusal = sanitizer_refusal(kind, target, one, Runtime::Static, true);
                    assert_eq!(
                        refusal,
                        (!given).then_some(SanitizerRefusal::Unsupported(sanitizer)),
                        "{host:?} {kind:?} {sanitizer:?}"
                    );
                }
            }
        }
        let windows = Target::native(HostOs::Windows).unwrap();
        let undefined = [Sanitizer::Undefined].into_iter().collect::<Sanitizers>();
        let both = Sanitizers::parse(["address", "undefined"]).unwrap();
        for kind in [CompilerKind::Clang, CompilerKind::ClangCl] {
            let refused = |set, runtime, cxx| sanitizer_refusal(kind, windows, set, runtime, cxx);
            assert_eq!(
                refused(undefined, Runtime::Dynamic, true),
                Some(SanitizerRefusal::UndefinedNeedsStaticRuntime),
                "{kind:?}"
            );
            assert_eq!(refused(undefined, Runtime::Static, true), None, "{kind:?}");
            assert_eq!(
                refused(undefined, Runtime::Dynamic, false),
                None,
                "{kind:?}"
            );
            assert_eq!(refused(both, Runtime::Dynamic, true), None, "{kind:?}");
        }
        // The C runtime rule is Windows' alone: elsewhere C++ checked by
        // UndefinedBehaviorSanitizer links to the shared C library.
        for (host, kind) in [
            (HostOs::Linux, CompilerKind::Clang),
            (HostOs::Linux, CompilerKind::Gcc),
            (HostOs::Macos, CompilerKind::AppleClang),
        ] {
            let target = Target::native(host).unwrap();
            assert_eq!(
                sanitizer_refusal(kind, target, undefined, Runtime::Dynamic, true),
                None,
                "{host:?} {kind:?}"
            );
        }
    }

    /// UndefinedBehaviorSanitizer stops at its first report: every compile
    /// whose set has it gets `-fno-sanitize-recover=undefined` after the
    /// sanitizer flag, as its own argument, and a set without it does not
    /// (`docs/en/specs/build.md`, "Sanitizers"). Links are held by
    /// `sanitizers_reach_each_link_as_it_needs` in `link.rs`.
    ///
    /// Mutation: leave the flag out, give it to a set without
    /// `"undefined"`, or name more than `undefined` in it; this test fails.
    #[test]
    fn undefined_behaviour_stops_the_program() {
        let set = |names: &[&str]| Sanitizers::parse(names.iter().copied()).unwrap();
        for kind in [
            CompilerKind::Clang,
            CompilerKind::ClangCl,
            CompilerKind::Gcc,
            CompilerKind::AppleClang,
        ] {
            for names in [
                &["undefined"][..],
                &["address", "undefined"],
                &["undefined", "thread"],
            ] {
                let args = sanitizer_compile_args(kind, set(names));
                assert_eq!(
                    args.get(1).map(String::as_str),
                    Some("-fno-sanitize-recover=undefined"),
                    "{kind:?} {names:?}"
                );
                assert!(
                    !sanitize_flag(kind, set(names)).unwrap().contains("recover"),
                    "{kind:?} {names:?}"
                );
            }
            for names in [&["address"][..], &["thread"]] {
                assert!(
                    !sanitizer_compile_args(kind, set(names))
                        .iter()
                        .any(|a| a.contains("recover")),
                    "{kind:?} {names:?}"
                );
            }
        }
    }

    /// AddressSanitizer with ThreadSanitizer is refused as incompatible for
    /// every compiler and system, before what a compiler lacks; the flag
    /// joins ThreadSanitizer with UndefinedBehaviorSanitizer
    /// (`docs/en/specs/build.md`, "Sanitizers").
    ///
    /// Mutations, each failing this test:
    /// - allow AddressSanitizer with ThreadSanitizer
    /// - refuse UndefinedBehaviorSanitizer with ThreadSanitizer
    /// - check what a compiler lacks first (MSVC then says Unsupported)
    /// - pair only neighbouring sanitizers
    #[test]
    fn address_with_thread_is_refused_for_every_compiler() {
        use crate::HostOs;
        // Also when another sanitizer stands between them.
        let all = Sanitizers::parse(["address", "undefined", "thread"]).unwrap();
        for host in [HostOs::Windows, HostOs::Linux, HostOs::Macos] {
            let target = Target::native(host).unwrap();
            for (kind, set) in CompilerKind::ALL.into_iter().flat_map(|kind| {
                [Sanitizers::parse(["address", "thread"]).unwrap(), all].map(|set| (kind, set))
            }) {
                assert_eq!(
                    sanitizer_refusal(kind, target, set, Runtime::Static, false),
                    Some(SanitizerRefusal::Incompatible(
                        Sanitizer::Address,
                        Sanitizer::Thread
                    )),
                    "{host:?} {kind:?}"
                );
            }
        }
        let linux = Target::native(HostOs::Linux).unwrap();
        let racy = Sanitizers::parse(["thread", "undefined"]).unwrap();
        assert_eq!(
            sanitizer_refusal(CompilerKind::Clang, linux, racy, Runtime::Dynamic, true),
            None
        );
        assert_eq!(
            sanitize_flag(CompilerKind::Clang, racy).as_deref(),
            Some("-fsanitize=undefined,thread")
        );
    }

    /// A profile's sanitizers become one argument, MSVC's spelling for cl;
    /// what a compiler cannot give is named: MSVC has no `undefined`, and
    /// MinGW's GCC neither, while Linux's GCC and the Clangs have both
    /// (`docs/en/specs/build.md`, "Sanitizers").
    ///
    /// Mutations:
    /// - write two arguments
    /// - give MSVC the GNU spelling
    /// - let MSVC take `undefined`, or MinGW's GCC take `address`
    /// - refuse Linux's GCC
    ///
    /// Each makes this test fail.
    #[test]
    fn sanitizers_are_one_flag_or_refused() {
        let both = [
            crate::flags::Sanitizer::Address,
            crate::flags::Sanitizer::Undefined,
        ]
        .into_iter()
        .collect::<crate::flags::Sanitizers>();
        let address = [crate::flags::Sanitizer::Address]
            .into_iter()
            .collect::<crate::flags::Sanitizers>();
        assert_eq!(
            sanitize_flag(CompilerKind::Clang, Sanitizers::default()),
            None
        );
        assert_eq!(
            sanitize_flag(CompilerKind::Clang, both).as_deref(),
            Some("-fsanitize=address,undefined")
        );
        assert_eq!(
            sanitize_flag(CompilerKind::Msvc, address).as_deref(),
            Some("/fsanitize=address")
        );
        let windows = Target::native(crate::HostOs::Windows).unwrap();
        let linux = Target::native(crate::HostOs::Linux).unwrap();
        let refused = |kind, target, sanitizers| {
            sanitizer_refusal(kind, target, sanitizers, Runtime::Static, false)
        };
        assert_eq!(refused(CompilerKind::Msvc, windows, address), None);
        assert_eq!(
            refused(CompilerKind::Msvc, windows, both),
            Some(SanitizerRefusal::Unsupported(Sanitizer::Undefined))
        );
        assert_eq!(
            refused(CompilerKind::Gcc, windows, both),
            Some(SanitizerRefusal::Unsupported(Sanitizer::Address))
        );
        for kind in [CompilerKind::ClangCl, CompilerKind::Clang] {
            assert_eq!(refused(kind, windows, both), None, "{kind:?}");
        }
        assert_eq!(refused(CompilerKind::Gcc, linux, both), None);
    }

    /// The AddressSanitizer runtime is the one in the newest of several
    /// LLVM versions side by side, compared by number, and none is found
    /// where no version holds the DLL (`docs/en/specs/build.md`,
    /// "Sanitizers").
    ///
    /// Mutation: compare the versions as text, or take any; this test
    /// fails.
    #[test]
    fn the_newest_llvm_holds_the_asan_runtime() {
        let root = tempfile::tempdir().unwrap();
        let bin = root.path().join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let clang = bin.join("clang.exe");
        assert_eq!(asan_runtime_dir(CompilerKind::Clang, &clang), None);
        for version in ["9", "22", "18"] {
            let dir = root
                .path()
                .join("lib/clang")
                .join(version)
                .join("lib/windows");
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("clang_rt.asan_dynamic-x86_64.dll"), "").unwrap();
        }
        assert_eq!(
            asan_runtime_dir(CompilerKind::ClangCl, &bin.join("clang-cl.exe")),
            Some(root.path().join("lib/clang/22/lib/windows"))
        );
        // MSVC's beside cl.exe, or none.
        let cl = bin.join("cl.exe");
        assert_eq!(asan_runtime_dir(CompilerKind::Msvc, &cl), None);
        std::fs::write(bin.join("clang_rt.asan_dynamic-x86_64.dll"), "").unwrap();
        assert_eq!(asan_runtime_dir(CompilerKind::Msvc, &cl), Some(bin.clone()));
        assert_eq!(
            asan_runtime_dir(CompilerKind::Gcc, &bin.join("gcc.exe")),
            None
        );
    }

    /// Each sanitizer decision names the compilers that need it, on
    /// Windows alone: the AddressSanitizer directory for cuno's own link
    /// is Windows clang's, the one for a CMake link is clang-cl's, and
    /// UndefinedBehaviorSanitizer for C++ needs the static runtime under
    /// both Clangs (`docs/en/specs/build.md`, "Sanitizers").
    ///
    /// Mutations:
    /// - return no directory for clang's driver link;
    /// - return no directory for clang-cl's CMake link;
    /// - let the Clangs' UndefinedBehaviorSanitizer take the DLL runtime;
    /// - return a directory, or `true`, on Linux or macOS.
    ///
    /// Each makes this test fail.
    #[test]
    fn sanitizer_decisions_name_the_compilers_that_need_them() {
        let root = tempfile::tempdir().unwrap();
        let bin = root.path().join("bin");
        let dir = root.path().join("lib/clang/22/lib/windows");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(dir.join("clang_rt.asan_dynamic-x86_64.dll"), "").unwrap();
        let exe = bin.join("clang.exe");
        let windows = Target::native(crate::HostOs::Windows).unwrap();
        let elsewhere = [
            Target::native(crate::HostOs::Linux).unwrap(),
            Target::native(crate::HostOs::Macos).unwrap(),
        ];
        let some = Some(dir.clone());
        for (kind, driver, cmake, ubsan) in [
            (CompilerKind::Clang, some.clone(), None, true),
            (CompilerKind::ClangCl, None, some.clone(), true),
            (CompilerKind::Msvc, None, None, false),
            (CompilerKind::Gcc, None, None, false),
            (CompilerKind::AppleClang, None, None, false),
        ] {
            assert_eq!(
                sanitizer_dir_for_driver_link(
                    windows,
                    kind,
                    &exe,
                    Some(Path::new("/llvm/lib/clang/22/lib/linux"))
                ),
                driver,
                "{kind:?}"
            );
            assert_eq!(
                sanitizer_dir_for_cmake_link(
                    windows,
                    kind,
                    &exe,
                    Some(Path::new("/llvm/lib/clang/22/lib/linux"))
                ),
                cmake,
                "{kind:?}"
            );
            assert_eq!(
                ubsan_cxx_needs_static_runtime(windows, kind),
                ubsan,
                "{kind:?}"
            );
            for target in elsewhere {
                assert_eq!(
                    sanitizer_dir_for_driver_link(target, kind, &exe, None),
                    None,
                    "{kind:?}"
                );
                assert_eq!(
                    sanitizer_dir_for_cmake_link(target, kind, &exe, None),
                    None,
                    "{kind:?}"
                );
                assert!(!ubsan_cxx_needs_static_runtime(target, kind), "{kind:?}");
            }
        }
    }

    /// What a setup holds with AddressSanitizer on Windows and Linux: the
    /// runtime directory cuno's driver link names (Windows clang's, Linux
    /// clang's shared one); the one a recipe's link names (Windows
    /// clang-cl's, Linux clang's shared one); and, on Windows only, the DLL
    /// directory a program needs, reported missing when no DLL is found,
    /// which MinGW's GCC never has (`docs/en/specs/build.md`,
    /// "Sanitizers"). With no sanitizer, the setup is empty. cl's compile
    /// arguments, `/Oi` included, are checked beside it.
    ///
    /// Mutations, each failing this test:
    /// - give Windows clang no driver link directory
    /// - give clang-cl's recipes no link directory
    /// - give MSVC `-fsanitize=`, or drop cl's `/Oi`
    /// - ask for a run DLL on Linux
    /// - report a found DLL as missing, or a missing one as found
    /// - ask for a DLL on macOS, or for UndefinedBehaviorSanitizer alone
    /// - give a recipe the other C runtime's thunk
    /// - give cl's `/Oi` to another compiler
    /// - share a runtime that does not honour a program's options, or take
    ///   AddressSanitizer's answer for ThreadSanitizer's
    /// - require AddressSanitizer's answer for ThreadSanitizer too
    /// - share ThreadSanitizer's runtime with a static C runtime
    /// - give a recipe's CMake link the shared runtime regardless
    #[test]
    fn a_setup_holds_each_compiler_s_part_on_each_system() {
        use crate::HostOs;
        let root = tempfile::tempdir().unwrap();
        let bin = root.path().join("bin");
        let llvm_windows = root.path().join("lib/clang/22/lib/windows");
        std::fs::create_dir_all(&llvm_windows).unwrap();
        std::fs::write(llvm_windows.join("clang_rt.asan_dynamic-x86_64.dll"), "").unwrap();
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(bin.join("clang_rt.asan_dynamic-x86_64.dll"), "").unwrap();
        let shared = Path::new("/usr/lib/llvm-18/lib/clang/18/lib/linux");
        let runtimes = SharedSanitizerRuntime {
            dir: shared.to_owned(),
            address: true,
            thread: true,
        };
        let address = [Sanitizer::Address].into_iter().collect::<Sanitizers>();
        let windows = Target::native(HostOs::Windows).unwrap();
        let linux = Target::native(HostOs::Linux).unwrap();
        let setup = |kind, target, exe: &str| {
            SanitizerSetup::new(
                kind,
                target,
                address,
                Runtime::Dynamic,
                &bin.join(exe),
                Some(&runtimes),
            )
        };

        let msvc = setup(CompilerKind::Msvc, windows, "cl.exe");
        assert_eq!(msvc.driver_link_dir, None);
        assert_eq!(
            (msvc.run_dll_dir, msvc.dll_missing),
            (Some(bin.clone()), false)
        );

        let clang = setup(CompilerKind::Clang, windows, "clang.exe");
        assert_eq!(
            clang.driver_link_dir.as_deref(),
            Some(llvm_windows.as_path())
        );
        assert_eq!(clang.cmake_link_dir, None);
        assert_eq!(clang.run_dll_dir.as_deref(), Some(llvm_windows.as_path()));

        let clang_cl = setup(CompilerKind::ClangCl, windows, "clang-cl.exe");
        assert_eq!(clang_cl.driver_link_dir, None);
        assert_eq!(
            clang_cl.cmake_link_dir.as_deref(),
            Some(llvm_windows.as_path())
        );
        assert_eq!(
            (clang_cl.run_dll_dir.as_deref(), clang_cl.dll_missing),
            (Some(llvm_windows.as_path()), false)
        );
        // A recipe's link takes the runtime thunk of the C runtime it is
        // given.
        for (runtime, thunk) in [
            (
                Runtime::Dynamic,
                "clang_rt.asan_dynamic_runtime_thunk-x86_64.lib",
            ),
            (
                Runtime::Static,
                "clang_rt.asan_static_runtime_thunk-x86_64.lib",
            ),
        ] {
            let link = clang_cl.cmake(runtime).link;
            assert!(
                link.iter().any(|a| a.ends_with(thunk)),
                "{runtime:?}: {link:?}"
            );
        }

        // UndefinedBehaviorSanitizer alone needs no DLL on PATH.
        let undefined = [Sanitizer::Undefined].into_iter().collect::<Sanitizers>();
        let ubsan = SanitizerSetup::new(
            CompilerKind::Clang,
            windows,
            undefined,
            Runtime::Dynamic,
            &bin.join("clang.exe"),
            None,
        );
        assert_eq!((ubsan.run_dll_dir, ubsan.dll_missing), (None, false));

        // macOS loads no Windows DLL.
        let macos = Target::native(HostOs::Macos).unwrap();
        let apple = setup(CompilerKind::AppleClang, macos, "clang");
        assert_eq!((apple.run_dll_dir, apple.dll_missing), (None, false));

        let mingw = setup(CompilerKind::Gcc, windows, "gcc.exe");
        assert_eq!((mingw.run_dll_dir, mingw.dll_missing), (None, true));

        // A compiler with no DLL: the program will not start, which is said.
        let bare = tempfile::tempdir().unwrap();
        for (kind, exe) in [
            (CompilerKind::Msvc, "cl.exe"),
            (CompilerKind::Clang, "clang.exe"),
            (CompilerKind::ClangCl, "clang-cl.exe"),
        ] {
            let exe = bare.path().join("bin").join(exe);
            let without = SanitizerSetup::new(kind, windows, address, Runtime::Dynamic, &exe, None);
            assert_eq!(
                (without.run_dll_dir, without.dll_missing),
                (None, true),
                "{kind:?}"
            );
        }

        assert_eq!(
            sanitizer_compile_args(CompilerKind::Msvc, address),
            ["/fsanitize=address", "/Oi", "/wd5072"]
        );
        for kind in [
            CompilerKind::Clang,
            CompilerKind::AppleClang,
            CompilerKind::Gcc,
        ] {
            assert_eq!(
                sanitizer_compile_args(kind, address),
                ["-fsanitize=address"],
                "{kind:?}"
            );
        }

        for kind in [CompilerKind::Clang, CompilerKind::Gcc] {
            let on_linux = setup(kind, linux, "cc");
            assert_eq!(
                on_linux.driver_link_dir.as_deref(),
                Some(shared),
                "{kind:?}"
            );
            assert_eq!(on_linux.cmake_link_dir.as_deref(), Some(shared), "{kind:?}");
            assert_eq!(
                (on_linux.run_dll_dir, on_linux.dll_missing),
                (None, false),
                "{kind:?}"
            );
        }

        let none = SanitizerSetup::new(
            CompilerKind::Clang,
            windows,
            Sanitizers::default(),
            Runtime::Dynamic,
            &bin.join("clang.exe"),
            Some(&runtimes),
        );
        assert_eq!(none, SanitizerSetup::default());

        // The shared runtime is used only where the one a set links honours
        // a program's own options: ThreadSanitizer's for a set with it.
        let thread = [Sanitizer::Undefined, Sanitizer::Thread]
            .into_iter()
            .collect::<Sanitizers>();
        let asan_only = SharedSanitizerRuntime {
            thread: false,
            ..runtimes.clone()
        };
        let on = |set, runtimes: &SharedSanitizerRuntime| {
            SanitizerSetup::new(
                CompilerKind::Clang,
                linux,
                set,
                Runtime::Dynamic,
                &bin.join("clang"),
                Some(runtimes),
            )
            .driver_link_dir
        };
        assert_eq!(on(thread, &asan_only), None);
        assert_eq!(on(address, &asan_only).as_deref(), Some(shared));
        assert_eq!(on(thread, &runtimes).as_deref(), Some(shared));
        let tsan_only = SharedSanitizerRuntime {
            address: false,
            ..runtimes.clone()
        };
        let undefined = [Sanitizer::Undefined].into_iter().collect::<Sanitizers>();
        assert_eq!(on(undefined, &tsan_only), None);
        assert_eq!(on(thread, &tsan_only).as_deref(), Some(shared));
        // A recipe's CMake link follows the same choice.
        let cmake_shares = |set, runtimes: &SharedSanitizerRuntime| {
            SanitizerSetup::new(
                CompilerKind::Clang,
                linux,
                set,
                Runtime::Dynamic,
                &bin.join("clang"),
                Some(runtimes),
            )
            .cmake(Runtime::Dynamic)
            .link
            .iter()
            .any(|arg| arg == "-shared-libsan")
        };
        assert!(!cmake_shares(thread, &asan_only));
        assert!(cmake_shares(thread, &runtimes));
        // ThreadSanitizer with a static C runtime links the static runtime:
        // the shared one needs the C runtime's shared unwinder.
        let static_crt = SanitizerSetup::new(
            CompilerKind::Clang,
            linux,
            thread,
            Runtime::Static,
            &bin.join("clang"),
            Some(&runtimes),
        );
        assert_eq!(static_crt.driver_link_dir, None);
        assert_eq!(
            SanitizerSetup::new(
                CompilerKind::Clang,
                linux,
                address,
                Runtime::Static,
                &bin.join("clang"),
                Some(&runtimes),
            )
            .driver_link_dir
            .as_deref(),
            Some(shared)
        );
        assert_eq!(none.cmake(Runtime::Dynamic), CMakeSanitizers::default());
    }
}
