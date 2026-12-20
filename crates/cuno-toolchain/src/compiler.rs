//! The compilers cuno can build with, and every fact about one that the rest
//! of the crate branches on. Each fact is decided here by a match that
//! names every compiler, so a new compiler does not compile until each fact
//! is decided for it (`docs/en/specs/toolchain.md`, "Compiler abstraction").
//! Elsewhere, code calls these methods rather than comparing kinds.

use std::path::{Path, PathBuf};

use crate::llvm::Tool;
use crate::select::Source;
use crate::{BinaryFormat, HostOs, Target, TargetOs, ToolchainError, Version};

/// A compiler cuno can build with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompilerKind {
    /// cl.exe.
    Msvc,
    /// clang with GCC-style flags.
    Clang,
    /// clang-cl, Clang with MSVC-style flags.
    ClangCl,
    /// MinGW-w64's GCC (`docs/en/specs/toolchain.md`, "MinGW (GCC)").
    Gcc,
    /// Apple Clang, macOS's, a compiler of its own with Apple's versions
    /// (`docs/en/specs/toolchain.md`, "macOS").
    AppleClang,
}

/// How a compiler's command line is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Syntax {
    /// cl's: `/c`, `/Fo<obj>`, `/D`, linker options after `/link`.
    Cl,
    /// GCC's: `-c`, `-o <obj>`, `-D`, `-l`.
    Gnu,
}

/// How a compiler writes a diagnostic's place and severity, which decides
/// what can read it (`docs/en/specs/commands.md`, "`cuno ide vscode`").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiagnosticForm {
    /// cl's: `file(line): error C2065: message`, with a code after the
    /// severity.
    Cl,
    /// clang-cl's: `file(line,col): error: message`, the place as cl
    /// writes it and no code.
    ClangCl,
    /// GCC's and Clang's: `file:line:col: error: message`.
    Gnu,
}

/// How a compiler makes and reads a precompiled header
/// (`docs/en/specs/build.md`, "Build settings").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PchScheme {
    /// cl's: `/Yc` compiles a stub source into an object that is linked,
    /// and writes the `.pch` beside it with `/Fp`.
    Cl,
    /// GCC's: a `.gch` beside a file of the header's name, which
    /// `-include` finds.
    Gch,
    /// Clang's: the header compiled on its own into a `.pch`, which
    /// `-include-pch` reads.
    ClangPch,
}

/// Whose compiler it is, which decides its linker, its link-time
/// optimisation and whether it needs a target and the MSVC standard library
/// check.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    /// Microsoft's cl.exe with link.exe.
    Msvc,
    /// An LLVM driver with lld, targeting the MSVC ABI on Windows.
    Llvm,
    /// GCC with its own linker and runtime, targeting MinGW-w64 on Windows.
    Gnu,
}

/// How a compiler reports which headers a compile read
/// (`docs/en/specs/build.md`, "Incremental and parallel builds").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dependencies {
    /// cl's `/sourceDependencies` JSON file, whose paths do not depend on
    /// the language Visual Studio is installed in.
    SourceDependencies,
    /// A `-MD` dependency file in make's syntax, from clang and, through
    /// `/clang:`, clang-cl, whose `/showIncludes` leaves out files read by
    /// `#embed`.
    DepFile,
}

impl CompilerKind {
    /// Every compiler, in the order cuno lists them. A new variant is added
    /// here as well as to the matches below.
    pub const ALL: [CompilerKind; 5] = [
        CompilerKind::Msvc,
        CompilerKind::Clang,
        CompilerKind::ClangCl,
        CompilerKind::Gcc,
        CompilerKind::AppleClang,
    ];

    /// The name used in settings (`msvc`, `clang`, `clang-cl`).
    pub const fn name(self) -> &'static str {
        match self {
            CompilerKind::Msvc => "msvc",
            CompilerKind::Clang => "clang",
            CompilerKind::ClangCl => "clang-cl",
            CompilerKind::Gcc => "gcc",
            CompilerKind::AppleClang => "apple-clang",
        }
    }

    /// How its command line is written.
    pub fn syntax(self) -> Syntax {
        match self {
            CompilerKind::Msvc | CompilerKind::ClangCl => Syntax::Cl,
            CompilerKind::Clang | CompilerKind::Gcc | CompilerKind::AppleClang => Syntax::Gnu,
        }
    }

    /// How it writes a diagnostic.
    pub fn diagnostic_form(self) -> DiagnosticForm {
        match self {
            CompilerKind::Msvc => DiagnosticForm::Cl,
            CompilerKind::ClangCl => DiagnosticForm::ClangCl,
            CompilerKind::Clang | CompilerKind::Gcc | CompilerKind::AppleClang => {
                DiagnosticForm::Gnu
            }
        }
    }

    /// How it makes and reads a precompiled header.
    pub fn pch_scheme(self) -> PchScheme {
        match self {
            CompilerKind::Msvc | CompilerKind::ClangCl => PchScheme::Cl,
            CompilerKind::Gcc => PchScheme::Gch,
            CompilerKind::Clang | CompilerKind::AppleClang => PchScheme::ClangPch,
        }
    }

    /// Whose compiler it is.
    pub fn family(self) -> Family {
        match self {
            CompilerKind::Msvc => Family::Msvc,
            CompilerKind::Clang | CompilerKind::ClangCl | CompilerKind::AppleClang => Family::Llvm,
            CompilerKind::Gcc => Family::Gnu,
        }
    }

    /// Whether finding it means running it, so that it is looked for only
    /// when it is wanted (`docs/en/specs/toolchain.md`, "MinGW (GCC)"):
    /// each GCC copy on `PATH` is run to learn what it is. The others are
    /// found by their files. A new compiler must be handled here before
    /// detection can look for it.
    pub fn found_by_running(self) -> bool {
        match self {
            CompilerKind::Gcc => true,
            CompilerKind::Msvc
            | CompilerKind::Clang
            | CompilerKind::ClangCl
            | CompilerKind::AppleClang => false,
        }
    }

    /// Whether it can build for `target`: on Windows every compiler but
    /// Apple Clang; on Linux only GCC and Clang; on macOS only Apple Clang
    /// and Clang. The others are refused when selected
    /// (`docs/en/specs/toolchain.md`, "Linux", "macOS"). A new
    /// compiler must be handled here before it can be selected.
    pub fn builds_for(self, target: Target) -> bool {
        match target.os() {
            TargetOs::Windows => match self {
                CompilerKind::Msvc
                | CompilerKind::Clang
                | CompilerKind::ClangCl
                | CompilerKind::Gcc => true,
                CompilerKind::AppleClang => false,
            },
            TargetOs::Linux => match self {
                CompilerKind::Gcc | CompilerKind::Clang => true,
                CompilerKind::Msvc | CompilerKind::ClangCl | CompilerKind::AppleClang => false,
            },
            TargetOs::Macos => match self {
                CompilerKind::AppleClang | CompilerKind::Clang => true,
                CompilerKind::Msvc | CompilerKind::ClangCl | CompilerKind::Gcc => false,
            },
        }
    }

    /// Whether it builds with an MSVC toolset (its standard library, the
    /// Windows SDK and its environment) on `host`, so selecting it needs
    /// Visual Studio (`docs/en/specs/toolchain.md`, "Environment resolution
    /// on Windows"). On Windows cl does, and Clang and clang-cl target the
    /// MSVC ABI and borrow its toolset; elsewhere none does (cl and clang-cl
    /// are not available there, [`CompilerKind::builds_for`]). MinGW's GCC
    /// brings its own headers, libraries and runtime. A new compiler must
    /// be handled here before it can be selected.
    pub fn uses_msvc_toolset(self, host: HostOs) -> bool {
        match self {
            CompilerKind::Msvc | CompilerKind::Clang | CompilerKind::ClangCl => {
                host == HostOs::Windows
            }
            CompilerKind::Gcc | CompilerKind::AppleClang => false,
        }
    }

    /// Whether it borrows an MSVC toolset it is not part of: the Clangs do,
    /// so `cuno doctor` names the toolset they use; cl's own is its
    /// `Selected` line, and GCC uses none (`docs/en/specs/commands.md`,
    /// "What `cuno doctor` prints").
    pub fn borrows_msvc_toolset(self) -> bool {
        match self {
            CompilerKind::Clang | CompilerKind::ClangCl => true,
            CompilerKind::Msvc | CompilerKind::Gcc | CompilerKind::AppleClang => false,
        }
    }

    /// Whether it builds for `target` against the MSVC standard library,
    /// whose switches (`_HAS_EXCEPTIONS`) cuno sets and whose verdict on a
    /// Clang it checks (`<yvals_core.h>`). On Windows cl and the Clangs do,
    /// and MinGW's GCC uses libstdc++. On Linux none does; every compiler
    /// takes its own default library (`docs/en/specs/build.md`, "Settings
    /// and flags"; `docs/en/specs/toolchain.md`, "Linux").
    pub fn uses_msvc_stl(self, target: Target) -> bool {
        match target.os() {
            TargetOs::Windows => match self {
                CompilerKind::Msvc | CompilerKind::Clang | CompilerKind::ClangCl => true,
                CompilerKind::Gcc | CompilerKind::AppleClang => false,
            },
            TargetOs::Linux | TargetOs::Macos => false,
        }
    }

    /// Whether the outputs of `target`'s builds are named from the project
    /// root, where the steps run, when inside it: for GCC on Windows, whose
    /// assembler and linker need ASCII ([`Self::needs_ascii_paths`]), and
    /// for clang and clang-cl on Windows, whose lld-link and llvm-lib cannot
    /// write into a directory holding `%`; naming from the root keeps a
    /// directory above the project out of the path
    /// (`docs/en/specs/toolchain.md`, "Linker").
    pub fn names_outputs_from_root(self, target: Target) -> bool {
        self.needs_ascii_paths(target) || self.writes_with_llvm(target)
    }

    /// Whether its debug information on `target` is written to a PDB, which
    /// Visual Studio's debugger and VS Code's `cppvsdbg` read: MSVC's and
    /// both Clangs', which build for the MSVC target on Windows
    /// (`docs/en/specs/commands.md`, "`cuno ide vs`", "`cuno ide vscode`").
    pub fn writes_pdb(self, target: Target) -> bool {
        match target.os() {
            TargetOs::Windows => match self {
                CompilerKind::Msvc | CompilerKind::ClangCl | CompilerKind::Clang => true,
                CompilerKind::Gcc | CompilerKind::AppleClang => false,
            },
            TargetOs::Linux | TargetOs::Macos => false,
        }
    }

    /// Whether its links and libraries on `target` are written by LLVM's
    /// lld-link and llvm-lib, which cannot write into a directory holding
    /// `%`.
    pub fn writes_with_llvm(self, target: Target) -> bool {
        match target.os() {
            TargetOs::Windows => match self {
                CompilerKind::Clang | CompilerKind::ClangCl => true,
                CompilerKind::Msvc | CompilerKind::Gcc | CompilerKind::AppleClang => false,
            },
            TargetOs::Linux | TargetOs::Macos => false,
        }
    }

    /// Whether the tools it runs for `target` open paths in the ANSI code
    /// page, so that what they create or read must be named in ASCII:
    /// MinGW's assembler and linker do (`docs/en/specs/toolchain.md`,
    /// "MinGW (GCC)"); cl, the Clangs and lld open them as Unicode, and on
    /// Linux a path is bytes to every tool.
    pub fn needs_ascii_paths(self, target: Target) -> bool {
        match target.os() {
            TargetOs::Windows => match self {
                CompilerKind::Gcc => true,
                CompilerKind::Msvc
                | CompilerKind::Clang
                | CompilerKind::ClangCl
                | CompilerKind::AppleClang => false,
            },
            TargetOs::Linux | TargetOs::Macos => false,
        }
    }

    /// Whether its linker finds a shared library's import library for
    /// `target` by several names, so that a recipe's install may name it
    /// differently than cuno links it, and the build puts the one the linker
    /// would take for `-l<name>` in its place (the recipe's stand-ins):
    /// MinGW's `ld` accepts seven names ([`crate::flags::library_files`]);
    /// the MSVC ABI's linkers take `<name>.lib` only, and Linux and macOS
    /// have no import library (`docs/en/specs/dependencies.md`, "Building").
    pub fn finds_import_library_by_several_names(self, target: Target) -> bool {
        match target.os() {
            TargetOs::Windows => match self {
                CompilerKind::Gcc => true,
                CompilerKind::Msvc
                | CompilerKind::Clang
                | CompilerKind::ClangCl
                | CompilerKind::AppleClang => false,
            },
            TargetOs::Linux | TargetOs::Macos => false,
        }
    }

    /// The C++ driver beside `program`, named the way `program` is: for GCC,
    /// `gcc` replaced by `g++` (`gcc-13` gives `g++-13`, `gcc.exe` gives
    /// `g++.exe`); for Clang, `clang` replaced by `clang++` (`clang-18` gives
    /// `clang++-18`); for every other driver, the driver itself. The C++
    /// link uses it where `program` adds no C++
    /// standard library ([`CompilerKind::link_driver`]), and a recipe's
    /// CMake is told it as its C++ compiler on every target, so both name
    /// the C++ driver of the version cuno chose (`docs/en/specs/build.md`,
    /// "Linking"). On Windows, where Clang's link keeps `clang`, a
    /// `clang-18.exe` with no `clang++-18.exe` beside it fails CMake's
    /// configure rather than building with another version's `clang++`.
    pub fn cxx_driver(self, program: &Path) -> PathBuf {
        let name = program
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        match self {
            CompilerKind::Gcc => match name.strip_prefix("gcc") {
                // The version suffix kept: `g++` alone may be another
                // GCC's, whose C++ library the objects were not built for.
                Some(rest) => program.with_file_name(format!("g++{rest}")),
                // A name that does not start with `gcc` (a cross
                // compiler's `x86_64-w64-mingw32-gcc`) has no suffix to
                // keep: the plain `g++` beside it, with its extension.
                None => {
                    let mut name = std::ffi::OsString::from("g++");
                    if let Some(ext) = program.extension() {
                        name.push(".");
                        name.push(ext);
                    }
                    program.with_file_name(name)
                }
            },
            CompilerKind::Clang | CompilerKind::AppleClang => match name.strip_prefix("clang") {
                Some(rest) if !rest.starts_with("++") => {
                    program.with_file_name(format!("clang++{rest}"))
                }
                // `clang++` already, or a name that does not start with
                // `clang` (`cc` pointing at it), is kept as given: no
                // `clang++` can be named from it, and one guessed beside
                // it may be another Clang's. A C++ link through it then
                // fails loudly for want of the C++ library, rather than
                // linking with another compiler.
                _ => program.to_owned(),
            },
            CompilerKind::Msvc | CompilerKind::ClangCl => program.to_owned(),
        }
    }

    /// The driver that links objects compiled by `program` for `target`,
    /// when any is C++ (`cxx`). GCC's `gcc` adds no C++ standard library,
    /// so C++ links with its [`CompilerKind::cxx_driver`], `g++`. On Linux
    /// and macOS Clang's `clang` (Apple's too) adds none either, so C++
    /// links with its `clang++` (`docs/en/specs/build.md`, "Linking"). Every
    /// other driver links both languages: on Windows the objects name the
    /// MSVC standard library themselves.
    pub fn link_driver(self, target: Target, program: &Path, cxx: bool) -> PathBuf {
        // Clang's `clang` adds no C++ standard library outside the MSVC ABI,
        // the only ABI cuno's Clang builds COFF for.
        let adds_no_cxx_library = match target.format() {
            BinaryFormat::Coff => false,
            BinaryFormat::Elf | BinaryFormat::MachO => true,
        };
        match self {
            CompilerKind::Gcc if cxx => self.cxx_driver(program),
            CompilerKind::Clang | CompilerKind::AppleClang if cxx && adds_no_cxx_library => {
                self.cxx_driver(program)
            }
            CompilerKind::Gcc
            | CompilerKind::Msvc
            | CompilerKind::Clang
            | CompilerKind::ClangCl
            | CompilerKind::AppleClang => program.to_owned(),
        }
    }

    /// Whether it prints the source's name on stdout for each compile, which
    /// the build leaves out of what it shows: cl does, the LLVM drivers and
    /// GCC do not.
    pub fn echoes_source_name(self) -> bool {
        match self {
            CompilerKind::Msvc => true,
            CompilerKind::Clang
            | CompilerKind::ClangCl
            | CompilerKind::Gcc
            | CompilerKind::AppleClang => false,
        }
    }

    /// Whether `cuno check` compiles as the build does, without linking,
    /// rather than checking syntax alone: cl's `/Zs` misses diagnostics
    /// raised during code generation (C4716, and C4700, C4701 and C4715
    /// under `warnings-as-errors`), which clang and clang-cl report when
    /// checking; GCC's `-fsyntax-only` misses those its optimiser raises
    /// (`-Warray-bounds`, `-Wstringop-overflow`) (`docs/en/specs/build.md`,
    /// "Always-on flags").
    pub fn checks_by_compiling(self) -> bool {
        match self {
            CompilerKind::Msvc | CompilerKind::Gcc => true,
            CompilerKind::Clang | CompilerKind::ClangCl | CompilerKind::AppleClang => false,
        }
    }

    /// How it reports which headers a compile read.
    pub fn dependencies(self) -> Dependencies {
        match self {
            CompilerKind::Msvc => Dependencies::SourceDependencies,
            CompilerKind::Clang
            | CompilerKind::ClangCl
            | CompilerKind::Gcc
            | CompilerKind::AppleClang => Dependencies::DepFile,
        }
    }

    /// The LLVM tool it is found as, for the LLVM family. Apple Clang is
    /// found as `clang` is and told apart by what it reports
    /// (`docs/en/specs/toolchain.md`, "macOS").
    pub fn llvm_tool(self) -> Option<Tool> {
        match self {
            CompilerKind::Msvc | CompilerKind::Gcc => None,
            CompilerKind::Clang => Some(Tool::Clang),
            CompilerKind::AppleClang => Some(Tool::AppleClang),
            CompilerKind::ClangCl => Some(Tool::ClangCl),
        }
    }

    /// The oldest version cuno supports (`toolchain.md`, "Minimum compiler
    /// versions").
    pub(crate) fn minimum(self) -> Version {
        match self {
            CompilerKind::Msvc => Version {
                major: 19,
                minor: 29,
                patch: 0,
            },
            CompilerKind::Clang | CompilerKind::ClangCl => Version {
                major: 17,
                minor: 0,
                patch: 0,
            },
            CompilerKind::Gcc => Version {
                major: 10,
                minor: 0,
                patch: 0,
            },
            // Apple's numbering: Xcode 16, equivalent to LLVM 17 (`toolchain.md`,
            // "Minimum compiler versions").
            CompilerKind::AppleClang => Version {
                major: 16,
                minor: 0,
                patch: 0,
            },
        }
    }

    /// The compiler `name` names, or an error naming where it was given.
    pub(crate) fn parse(name: &str, source: Source) -> Result<CompilerKind, ToolchainError> {
        CompilerKind::ALL
            .into_iter()
            .find(|k| k.name() == name)
            .ok_or_else(|| ToolchainError::UnknownCompiler {
                name: name.to_owned(),
                source: source.to_string(),
            })
    }

    /// The names of every compiler, as a sentence: `msvc, clang, clang-cl or
    /// gcc`.
    pub(crate) fn names() -> String {
        let names: Vec<&str> = CompilerKind::ALL.iter().map(|k| k.name()).collect();
        match names.split_last() {
            Some((last, [])) => (*last).to_owned(),
            Some((last, rest)) => format!("{} or {last}", rest.join(", ")),
            None => String::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// cl writes a code after the severity, clang-cl the place as cl does
    /// with no code, and clang, GCC and Apple Clang the place after colons.
    ///
    /// Mutation: give any kind another form; this test fails.
    #[test]
    fn each_kind_writes_its_diagnostic_form() {
        for (kind, form) in [
            (CompilerKind::Msvc, DiagnosticForm::Cl),
            (CompilerKind::ClangCl, DiagnosticForm::ClangCl),
            (CompilerKind::Clang, DiagnosticForm::Gnu),
            (CompilerKind::Gcc, DiagnosticForm::Gnu),
            (CompilerKind::AppleClang, DiagnosticForm::Gnu),
        ] {
            assert_eq!(kind.diagnostic_form(), form, "{kind:?}");
        }
    }

    /// Each compiler's PCH scheme: cl's for cl and clang-cl, GCC's `.gch`,
    /// and Clang's `.pch` for both Clang and Apple Clang.
    ///
    /// Mutation: give clang-cl Clang's scheme, or Apple Clang GCC's; this
    /// test fails.
    #[test]
    fn each_compiler_has_its_pch_scheme() {
        for (kind, scheme) in [
            (CompilerKind::Msvc, PchScheme::Cl),
            (CompilerKind::ClangCl, PchScheme::Cl),
            (CompilerKind::Gcc, PchScheme::Gch),
            (CompilerKind::Clang, PchScheme::ClangPch),
            (CompilerKind::AppleClang, PchScheme::ClangPch),
        ] {
            assert_eq!(kind.pch_scheme(), scheme, "{kind:?}");
        }
    }

    /// On Windows every kind but GCC uses an MSVC toolset, and none does
    /// elsewhere. Every kind is tested, so a new one will be too.
    ///
    /// Mutation: return false for clang on Windows, true elsewhere, or true
    /// for GCC; this test fails.
    #[test]
    fn which_kinds_use_an_msvc_toolset() {
        for kind in CompilerKind::ALL {
            let windows = kind.uses_msvc_toolset(HostOs::Windows);
            let other = kind.uses_msvc_toolset(HostOs::Linux);
            let want = match kind {
                CompilerKind::Msvc | CompilerKind::Clang | CompilerKind::ClangCl => (true, false),
                CompilerKind::Gcc | CompilerKind::AppleClang => (false, false),
            };
            assert_eq!((windows, other), want, "{}", kind.name());
        }
    }

    /// Every compiler but Apple Clang builds for Windows; GCC and Clang for
    /// Linux; Apple Clang and Clang for macOS.
    ///
    /// Mutations:
    /// - let cl or clang-cl build for Linux or macOS
    /// - let GCC build for macOS
    /// - let Apple Clang build anywhere but macOS
    /// - refuse one of the others
    ///
    /// Each makes this test fail.
    #[test]
    fn only_gcc_and_clang_build_for_linux() {
        let builds = |target| -> Vec<bool> {
            CompilerKind::ALL
                .iter()
                .map(|k| k.builds_for(target))
                .collect()
        };
        let macos = Target::native(HostOs::Macos).unwrap();
        assert_eq!(builds(windows()), [true, true, true, true, false]);
        assert_eq!(builds(linux()), [false, true, false, true, false]);
        assert_eq!(builds(macos), [false, true, false, false, true]);
    }

    /// Mutation: return true for clang, clang-cl or GCC, or false for MSVC;
    /// this test fails.
    #[test]
    fn only_cl_echoes_the_source_name() {
        assert!(CompilerKind::Msvc.echoes_source_name());
        assert!(!CompilerKind::Clang.echoes_source_name());
        assert!(!CompilerKind::ClangCl.echoes_source_name());
        assert!(!CompilerKind::Gcc.echoes_source_name());
    }

    /// cl and GCC check by compiling, as their checks alone miss what code
    /// generation raises; the LLVM drivers check syntax.
    ///
    /// Mutation: change the result for any compiler; this test fails.
    #[test]
    fn cl_and_gcc_check_by_compiling() {
        let by_compiling: Vec<bool> = CompilerKind::ALL
            .iter()
            .map(|k| k.checks_by_compiling())
            .collect();
        assert_eq!(by_compiling, [true, false, false, true, false]);
    }

    /// Mutation: leave a compiler out of `ALL`, list it twice, or reorder it;
    /// this test fails. (A new variant does not compile here until this
    /// match names it, which is the reminder to add it to `ALL`.)
    #[test]
    fn all_lists_every_compiler_once_in_order() {
        let position = |kind: CompilerKind| match kind {
            CompilerKind::Msvc => 0,
            CompilerKind::Clang => 1,
            CompilerKind::ClangCl => 2,
            CompilerKind::Gcc => 3,
            CompilerKind::AppleClang => 4,
        };
        let positions: Vec<usize> = CompilerKind::ALL.iter().map(|k| position(*k)).collect();
        assert_eq!(positions, (0..positions.len()).collect::<Vec<_>>());
        assert_eq!(
            CompilerKind::ALL.len(),
            position(CompilerKind::AppleClang) + 1
        );
    }

    /// GCC keeps its version suffix in the `g++` it links C++ with, on
    /// either system, and a name that does not start with `gcc` still
    /// links with the `g++` beside it (`docs/en/specs/build.md`,
    /// "Linking").
    ///
    /// Mutation: drop the suffix (always `g++`); this test fails.
    #[test]
    fn gcc_links_cxx_with_the_g_plus_plus_of_its_version() {
        for (target, gcc, gxx) in [
            (linux(), "/usr/bin/gcc-12", "/usr/bin/g++-12"),
            (linux(), "/x/gcc-13", "/x/g++-13"),
            (linux(), "/usr/bin/gcc", "/usr/bin/g++"),
            (windows(), "C:/m/bin/gcc.exe", "C:/m/bin/g++.exe"),
            (windows(), "C:/m/bin/gcc-14.exe", "C:/m/bin/g++-14.exe"),
            (
                windows(),
                "C:/m/bin/x86_64-w64-mingw32-gcc.exe",
                "C:/m/bin/g++.exe",
            ),
        ] {
            assert_eq!(
                CompilerKind::Gcc.link_driver(target, Path::new(gcc), true),
                Path::new(gxx),
                "{gcc}"
            );
        }
    }

    /// GCC links C++ with the `g++` beside it, keeping the extension; every
    /// other driver, and GCC for C, links with itself.
    ///
    /// Mutation: link GCC's C++ with `gcc`, its C with `g++`, or another
    /// driver with `g++`; this test fails.
    #[test]
    fn gcc_links_cxx_with_g_plus_plus() {
        let gcc = Path::new("C:/msys64/ucrt64/bin/gcc.exe");
        assert_eq!(
            CompilerKind::Gcc.link_driver(windows(), gcc, true),
            Path::new("C:/msys64/ucrt64/bin/g++.exe")
        );
        assert_eq!(CompilerKind::Gcc.link_driver(windows(), gcc, false), gcc);
        assert_eq!(
            CompilerKind::Gcc.link_driver(linux(), Path::new("/usr/bin/gcc"), true),
            Path::new("/usr/bin/g++")
        );
        for kind in [
            CompilerKind::Msvc,
            CompilerKind::Clang,
            CompilerKind::ClangCl,
        ] {
            assert_eq!(
                kind.link_driver(windows(), Path::new("x/clang.exe"), true),
                Path::new("x/clang.exe")
            );
        }
    }

    /// On Linux Clang links C++ with the `clang++` beside it, its version
    /// suffix kept, and C with itself; a driver already `clang++` is kept.
    ///
    /// Mutation: link a Linux Clang's C++ with `clang` (its C++ standard
    /// library then unlinked), its C with `clang++`, or drop the suffix;
    /// this test fails.
    #[test]
    fn a_linux_clang_links_cxx_with_clang_plus_plus() {
        let link =
            |program: &str, cxx| CompilerKind::Clang.link_driver(linux(), Path::new(program), cxx);
        assert_eq!(link("/usr/bin/clang", true), Path::new("/usr/bin/clang++"));
        assert_eq!(
            link("/usr/bin/clang-18", true),
            Path::new("/usr/bin/clang++-18")
        );
        assert_eq!(
            link("/usr/bin/clang++", true),
            Path::new("/usr/bin/clang++")
        );
        assert_eq!(link("/usr/bin/clang", false), Path::new("/usr/bin/clang"));
        assert_eq!(link("/usr/bin/cc", true), Path::new("/usr/bin/cc"));
    }

    fn windows() -> Target {
        Target::native(HostOs::Windows).unwrap()
    }

    /// Only MinGW's GCC may find a shared library's import library under
    /// another name, and only on Windows. Every kind and target is tested,
    /// so a new one will be too.
    ///
    /// Mutation: return true for Clang on Windows, or for GCC on Linux or
    /// macOS; this test fails.
    #[test]
    fn only_mingw_finds_an_import_library_by_several_names() {
        let macos = Target::native(HostOs::Macos).unwrap();
        for kind in CompilerKind::ALL {
            let answers = [windows(), linux(), macos]
                .map(|target| kind.finds_import_library_by_several_names(target));
            let want = [kind == CompilerKind::Gcc, false, false];
            assert_eq!(answers, want, "{}", kind.name());
        }
    }

    fn linux() -> Target {
        Target::native(HostOs::Linux).unwrap()
    }

    /// MSVC and both Clangs write a PDB on Windows, GCC does not, and
    /// nothing does off Windows. Every kind and target is tested.
    ///
    /// Mutation: make Clang on Windows false, or any kind on Linux or macOS
    /// true; this test fails.
    #[test]
    fn writes_pdb_on_windows_for_msvc_and_the_clangs() {
        let macos = Target::native(HostOs::Macos).unwrap();
        for kind in CompilerKind::ALL {
            let answers = [windows(), linux(), macos].map(|target| kind.writes_pdb(target));
            let windows_pdb = matches!(
                kind,
                CompilerKind::Msvc | CompilerKind::ClangCl | CompilerKind::Clang
            );
            assert_eq!(answers, [windows_pdb, false, false], "{}", kind.name());
        }
    }

    /// Only MinGW's GCC opens paths in the ANSI code page.
    ///
    /// Mutation: change the result for any compiler on Windows; this test
    /// fails.
    #[test]
    fn only_gcc_needs_ascii_paths() {
        let ascii: Vec<bool> = CompilerKind::ALL
            .iter()
            .map(|k| k.needs_ascii_paths(windows()))
            .collect();
        assert_eq!(ascii, [false, false, false, true, false]);
    }

    /// On Windows the Clangs' links and libraries are written by LLVM's
    /// tools, which cannot write into a directory holding `%`, so they are
    /// named from the root, as GCC's are. MSVC's are not, and nothing is
    /// off Windows.
    ///
    /// Mutation: make another compiler LLVM's writer, leave a Clang out, or
    /// stop naming GCC's or the Clangs' outputs from the root; this test
    /// fails.
    #[test]
    fn the_clangs_on_windows_write_with_llvm_and_name_outputs_from_the_root() {
        let kinds = [
            CompilerKind::Msvc,
            CompilerKind::Clang,
            CompilerKind::ClangCl,
            CompilerKind::Gcc,
            CompilerKind::AppleClang,
        ];
        let llvm: Vec<bool> = kinds
            .iter()
            .map(|k| k.writes_with_llvm(windows()))
            .collect();
        assert_eq!(llvm, [false, true, true, false, false]);
        let relative: Vec<bool> = kinds
            .iter()
            .map(|k| k.names_outputs_from_root(windows()))
            .collect();
        assert_eq!(relative, [false, true, true, true, false]);
        for kind in kinds {
            assert!(!kind.writes_with_llvm(linux()) && !kind.names_outputs_from_root(linux()));
        }
    }

    /// On Linux no compiler needs ASCII paths, GCC included.
    ///
    /// Mutation: make `needs_ascii_paths` true for Linux GCC (or any Linux
    /// compiler); this test fails.
    #[test]
    fn no_linux_compiler_needs_ascii_paths() {
        let ascii: Vec<bool> = CompilerKind::ALL
            .iter()
            .map(|k| k.needs_ascii_paths(linux()))
            .collect();
        assert_eq!(ascii, [false, false, false, false, false]);
    }

    /// Mutation: claim any compiler but GCC does not use the MSVC standard
    /// library on Windows, or that GCC does; this test fails.
    #[test]
    fn only_gcc_brings_its_own_standard_library() {
        let msvc_stl: Vec<bool> = CompilerKind::ALL
            .iter()
            .map(|k| k.uses_msvc_stl(windows()))
            .collect();
        assert_eq!(msvc_stl, [true, true, true, false, false]);
    }

    /// On Linux no compiler builds against the MSVC standard library, so
    /// Clang there gets no `_HAS_EXCEPTIONS` and no `<yvals_core.h>` probe.
    ///
    /// Mutation: claim Linux Clang (or any Linux compiler) uses the MSVC
    /// standard library; this test fails.
    #[test]
    fn no_linux_compiler_uses_the_msvc_standard_library() {
        let msvc_stl: Vec<bool> = CompilerKind::ALL
            .iter()
            .map(|k| k.uses_msvc_stl(linux()))
            .collect();
        assert_eq!(msvc_stl, [false, false, false, false, false]);
    }

    /// Mutation: claim cl or GCC borrows a toolset, or a Clang does not; this
    /// test fails.
    #[test]
    fn only_the_clangs_borrow_an_msvc_toolset() {
        let borrows: Vec<(CompilerKind, bool)> = CompilerKind::ALL
            .iter()
            .map(|k| (*k, k.borrows_msvc_toolset()))
            .collect();
        assert_eq!(
            borrows,
            [
                (CompilerKind::Msvc, false),
                (CompilerKind::Clang, true),
                (CompilerKind::ClangCl, true),
                (CompilerKind::Gcc, false),
                (CompilerKind::AppleClang, false),
            ]
        );
    }

    /// Mutation: change any result for any compiler; this test fails.
    #[test]
    fn each_compiler_answers_its_properties() {
        let answers: Vec<_> = CompilerKind::ALL
            .iter()
            .map(|k| {
                (
                    k.name(),
                    k.syntax(),
                    k.family(),
                    k.llvm_tool(),
                    k.dependencies(),
                    k.minimum().to_string(),
                )
            })
            .collect();
        let dep = Dependencies::DepFile;
        let deps = Dependencies::SourceDependencies;
        assert_eq!(
            answers,
            [
                (
                    "msvc",
                    Syntax::Cl,
                    Family::Msvc,
                    None,
                    deps,
                    "19.29.0".to_owned()
                ),
                (
                    "clang",
                    Syntax::Gnu,
                    Family::Llvm,
                    Some(Tool::Clang),
                    dep,
                    "17.0.0".to_owned()
                ),
                (
                    "clang-cl",
                    Syntax::Cl,
                    Family::Llvm,
                    Some(Tool::ClangCl),
                    dep,
                    "17.0.0".to_owned()
                ),
                (
                    "gcc",
                    Syntax::Gnu,
                    Family::Gnu,
                    None,
                    dep,
                    "10.0.0".to_owned()
                ),
                (
                    "apple-clang",
                    Syntax::Gnu,
                    Family::Llvm,
                    Some(Tool::AppleClang),
                    dep,
                    "16.0.0".to_owned()
                ),
            ]
        );
        assert_eq!(
            CompilerKind::names(),
            "msvc, clang, clang-cl, gcc or apple-clang"
        );
    }
}
