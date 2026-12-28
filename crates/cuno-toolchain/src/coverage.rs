//! The tools that read what a test build counted, found from the compiler
//! that built it (`docs/en/specs/testing.md`, "Coverage").

use std::path::{Path, PathBuf};

use crate::compiler::CompilerKind;

/// The tools for one compiler's counts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CoverageTools {
    /// clang, clang-cl and Apple Clang: `llvm-profdata` merges the
    /// processes' files, `llvm-cov` reads them against the executables.
    Llvm {
        /// `llvm-profdata`.
        profdata: PathBuf,
        /// `llvm-cov`.
        cov: PathBuf,
    },
    /// GCC: `gcov` reads the `.gcda` files beside the objects.
    Gcov {
        /// `gcov`.
        gcov: PathBuf,
    },
    /// MSVC: Microsoft.CodeCoverage.Console instruments the executables and
    /// collects their counts.
    Microsoft {
        /// `Microsoft.CodeCoverage.Console.exe`.
        console: PathBuf,
    },
}

/// A tool the compiler's coverage needs that is not where it is looked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MissingCoverageTool {
    /// The compiler whose coverage needs it.
    pub compiler: CompilerKind,
    /// The tool's name, as the message gives it.
    pub tool: String,
    /// The compiler's executable, which it was looked for beside.
    pub beside: PathBuf,
}

/// What the message and its help say depends on where the compiler's tools
/// come from (`docs/en/specs/testing.md`, "Coverage"); the matches are
/// exhaustive, so a new compiler kind does not compile until its words are
/// chosen.
impl MissingCoverageTool {
    /// The error's message: MSVC's tool is part of a Visual Studio, the
    /// others' are beside the compiler.
    pub fn message(&self) -> String {
        match self.compiler {
            CompilerKind::Msvc => format!(
                "coverage with msvc needs {}, which this Visual Studio does not have",
                self.tool
            ),
            CompilerKind::Clang
            | CompilerKind::ClangCl
            | CompilerKind::AppleClang
            | CompilerKind::Gcc => format!(
                "coverage with {} needs {}, which is not beside {}",
                self.compiler.name(),
                self.tool,
                self.beside.display()
            ),
        }
    }

    /// What to do about it, for a profile named `profile`.
    pub fn help(&self, profile: &str) -> String {
        let tools = match self.compiler {
            CompilerKind::Msvc => {
                return "use clang-cl, or a Visual Studio that includes code coverage".to_owned();
            }
            CompilerKind::Gcc => "GCC's gcov",
            CompilerKind::Clang | CompilerKind::ClangCl | CompilerKind::AppleClang => {
                "LLVM's tools"
            }
        };
        format!(
            "install {tools} beside the compiler, or remove `coverage` from profile `{profile}`"
        )
    }
}

/// Why a profile cannot count with a compiler (`docs/en/specs/testing.md`,
/// "Coverage").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CoverageRefusal {
    /// MSVC's tool puts its counting in from the debug information.
    NeedsDebugInfo,
    /// MSVC's whole-program optimisation moves the package's code into the
    /// tests' and drops the rest, so its tool would count none of `src/`.
    Lto,
}

/// Why `profile` cannot count with `kind`, if it cannot.
pub fn coverage_refusal(
    kind: CompilerKind,
    profile: &crate::flags::ProfileSettings,
) -> Option<CoverageRefusal> {
    match kind {
        CompilerKind::Msvc if !profile.debug_info => Some(CoverageRefusal::NeedsDebugInfo),
        CompilerKind::Msvc if profile.lto => Some(CoverageRefusal::Lto),
        CompilerKind::Msvc
        | CompilerKind::Clang
        | CompilerKind::ClangCl
        | CompilerKind::AppleClang
        | CompilerKind::Gcc => None,
    }
}

/// Where Visual Studio keeps its coverage tool, below the installation.
const MICROSOFT_CONSOLE: &str =
    "Common7/IDE/Extensions/Microsoft/CodeCoverage.Console/Microsoft.CodeCoverage.Console.exe";

/// The coverage tools for `kind`, whose executable is `executable`. An
/// LLVM's and GCC's are beside it (GCC's `gcov` is named the way `gcc` is,
/// so `gcc-13`'s is `gcov-13`); Apple Clang's come from `xcrun` when they
/// are not beside it; MSVC's are in the Visual Studio that `cl.exe` belongs
/// to. `real` is the target of `executable` if it is a link, and the tools
/// are looked for beside it as well: a Linux distribution's
/// `/usr/bin/clang` links into its LLVM's own directory, where its
/// `llvm-cov` is. `exists` reports whether a file is there and `xcrun`
/// finds a tool by name; the caller queries the system for both.
pub fn coverage_tools(
    kind: CompilerKind,
    executable: &Path,
    real: Option<&Path>,
    exists: &dyn Fn(&Path) -> bool,
    xcrun: &dyn Fn(&str) -> Option<PathBuf>,
) -> Result<CoverageTools, MissingCoverageTool> {
    let mut found = Err(None);
    for at in std::iter::once(executable).chain(real.filter(|r| *r != executable)) {
        match tools_beside(kind, at, exists, xcrun) {
            Ok(tools) => return Ok(tools),
            // The error names the missing tool of the first place looked in.
            Err(missing) => {
                if let Err(None) = found {
                    found = Err(Some(missing));
                }
            }
        }
    }
    found.map_err(|missing: Option<MissingCoverageTool>| {
        let mut missing = missing.expect("one place was looked at");
        missing.beside = executable.to_owned();
        missing
    })
}

/// [`coverage_tools`] looked for from `executable` alone.
fn tools_beside(
    kind: CompilerKind,
    executable: &Path,
    exists: &dyn Fn(&Path) -> bool,
    xcrun: &dyn Fn(&str) -> Option<PathBuf>,
) -> Result<CoverageTools, MissingCoverageTool> {
    let missing = |tool: &str| MissingCoverageTool {
        compiler: kind,
        tool: tool.to_owned(),
        beside: executable.to_owned(),
    };
    let dir = executable.parent().unwrap_or(Path::new(""));
    let suffix = executable
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    let beside = |name: &str| Some(dir.join(format!("{name}{suffix}"))).filter(|p| exists(p));
    match kind {
        CompilerKind::Clang | CompilerKind::ClangCl | CompilerKind::AppleClang => {
            let find = |name: &str| {
                beside(name)
                    .or_else(|| {
                        (kind == CompilerKind::AppleClang)
                            .then(|| xcrun(name))
                            .flatten()
                    })
                    .ok_or_else(|| missing(name))
            };
            Ok(CoverageTools::Llvm {
                profdata: find("llvm-profdata")?,
                cov: find("llvm-cov")?,
            })
        }
        CompilerKind::Gcc => {
            let stem = executable
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            let name = match stem.rfind("gcc") {
                Some(at) => format!("{}gcov{}", &stem[..at], &stem[at + 3..]),
                None => "gcov".to_owned(),
            };
            // MSYS2 ships `x86_64-w64-mingw32-gcc` beside a plain `gcov`.
            beside(&name)
                .or_else(|| beside("gcov"))
                .map(|gcov| CoverageTools::Gcov { gcov })
                .ok_or_else(|| missing(&name))
        }
        CompilerKind::Msvc => executable
            .ancestors()
            .find(|d| d.file_name().is_some_and(|n| n.eq_ignore_ascii_case("VC")))
            .and_then(Path::parent)
            .map(|install| install.join(MICROSOFT_CONSOLE))
            .filter(|p| exists(p))
            .map(|console| CoverageTools::Microsoft { console })
            .ok_or_else(|| missing("Microsoft.CodeCoverage.Console")),
    }
}

/// The `gcov-tool` that merges the count files of the `gcov` at `gcov`:
/// beside it, named as it is with its last `gcov` replaced by `gcov-tool`
/// (`gcov-13` gives `gcov-tool-13`), or else a bare `gcov-tool` beside
/// it, as `gcov` is found; `None` when there is neither
/// (`docs/en/specs/testing.md`, "Coverage").
pub fn gcov_tool(gcov: &Path, exists: &dyn Fn(&Path) -> bool) -> Option<PathBuf> {
    let name = gcov.file_name()?.to_string_lossy();
    let at = name.rfind("gcov")?;
    let named = gcov.with_file_name(format!("{}gcov-tool{}", &name[..at], &name[at + 4..]));
    let mut bare = gcov.with_file_name("gcov-tool");
    if let Some(ext) = gcov.extension() {
        bare.set_extension(ext);
    }
    [named, bare].into_iter().find(|tool| exists(tool))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `gcov-tool` is found beside `gcov` by the same name, prefix and
    /// suffix kept and the last `gcov` replaced, else a bare `gcov-tool`,
    /// and is none when neither is there.
    ///
    /// Mutations:
    /// - look only for a bare `gcov-tool`, or never for one;
    /// - drop the suffix;
    /// - replace the first `gcov` in the name.
    ///
    /// Each makes this test fail.
    #[test]
    fn gcov_tool_is_named_as_its_gcov() {
        for (gcov, tool) in [
            (
                "C:/msys64/ucrt64/bin/gcov.exe",
                "C:/msys64/ucrt64/bin/gcov-tool.exe",
            ),
            ("/usr/bin/gcov-13", "/usr/bin/gcov-tool-13"),
            (
                "/usr/bin/x86_64-linux-gnu-gcov-13",
                "/usr/bin/x86_64-linux-gnu-gcov-tool-13",
            ),
            (
                "/opt/gcov/bin/gcov-gcov-13",
                "/opt/gcov/bin/gcov-gcov-tool-13",
            ),
        ] {
            let found = move |p: &Path| p == Path::new(tool);
            assert_eq!(
                gcov_tool(Path::new(gcov), &found),
                Some(PathBuf::from(tool)),
                "{gcov}"
            );
        }
        // Only a bare `gcov-tool` beside a suffixed `gcov`.
        let found = |p: &Path| p == Path::new("/usr/bin/gcov-tool");
        assert_eq!(
            gcov_tool(Path::new("/usr/bin/gcov-13"), &found),
            Some(PathBuf::from("/usr/bin/gcov-tool"))
        );
        assert_eq!(gcov_tool(Path::new("/usr/bin/gcov"), &|_| false), None);
    }

    /// MSVC refuses a profile without debug information or with `lto`; the
    /// others count with either.
    ///
    /// Mutation: refuse for another compiler; let MSVC count with `lto`;
    /// this test fails.
    #[test]
    fn msvc_refuses_what_its_tool_cannot_count() {
        let profile = |debug_info, lto| crate::flags::ProfileSettings {
            opt_level: crate::flags::OptLevel::O0,
            debug_info,
            debug_assertions: true,
            lto,
            sanitize: Default::default(),
            coverage: true,
        };
        assert_eq!(
            coverage_refusal(CompilerKind::Msvc, &profile(false, false)),
            Some(CoverageRefusal::NeedsDebugInfo)
        );
        assert_eq!(
            coverage_refusal(CompilerKind::Msvc, &profile(true, true)),
            Some(CoverageRefusal::Lto)
        );
        assert_eq!(
            coverage_refusal(CompilerKind::Msvc, &profile(true, false)),
            None
        );
        for kind in [
            CompilerKind::Clang,
            CompilerKind::ClangCl,
            CompilerKind::AppleClang,
            CompilerKind::Gcc,
        ] {
            assert_eq!(
                coverage_refusal(kind, &profile(false, true)),
                None,
                "{kind:?}"
            );
        }
    }

    /// Each compiler's tools are found where it keeps them: an LLVM's beside
    /// the driver, Apple Clang's from `xcrun` when not beside it, GCC's
    /// `gcov` named the way its `gcc` is, MSVC's in the Visual Studio that
    /// `cl.exe` belongs to. A missing tool is reported with its name and the
    /// compiler's.
    ///
    /// Mutations:
    /// - look beside the link alone, not where it leads
    /// - look for `gcov` whatever `gcc` is named
    /// - replace the first `gcc` of a name
    /// - look for no plain `gcov` after the named one
    /// - ask `xcrun` for a clang that is not Apple's
    /// - look for MSVC's tool beside `cl.exe`
    ///
    /// Each makes this test fail.
    #[test]
    fn coverage_tools_are_found_where_each_compiler_keeps_them() {
        let there = |files: &'static [&'static str]| {
            move |p: &Path| files.iter().any(|f| Path::new(f) == p)
        };
        let no_xcrun = |_: &str| None;
        let llvm = there(&["C:/LLVM/bin/llvm-profdata.exe", "C:/LLVM/bin/llvm-cov.exe"]);
        assert_eq!(
            coverage_tools(
                CompilerKind::ClangCl,
                Path::new("C:/LLVM/bin/clang-cl.exe"),
                None,
                &llvm,
                &no_xcrun
            ),
            Ok(CoverageTools::Llvm {
                profdata: PathBuf::from("C:/LLVM/bin/llvm-profdata.exe"),
                cov: PathBuf::from("C:/LLVM/bin/llvm-cov.exe"),
            })
        );
        let only_profdata = there(&["/usr/bin/llvm-profdata"]);
        let missing = coverage_tools(
            CompilerKind::Clang,
            Path::new("/usr/bin/clang"),
            None,
            &only_profdata,
            &|_| Some(PathBuf::from("/xcrun/llvm-cov")),
        )
        .unwrap_err();
        assert_eq!(
            (
                missing.compiler,
                missing.tool.as_str(),
                missing.beside.as_path()
            ),
            (CompilerKind::Clang, "llvm-cov", Path::new("/usr/bin/clang"))
        );
        // A link into its LLVM's directory: the tools are looked for there
        // too, and a missing one is reported against the selected compiler.
        let llvm = there(&[
            "/usr/lib/llvm-18/bin/llvm-profdata",
            "/usr/lib/llvm-18/bin/llvm-cov",
        ]);
        let linked = Path::new("/usr/lib/llvm-18/bin/clang");
        assert_eq!(
            coverage_tools(
                CompilerKind::Clang,
                Path::new("/usr/bin/clang"),
                Some(linked),
                &llvm,
                &no_xcrun
            ),
            Ok(CoverageTools::Llvm {
                profdata: PathBuf::from("/usr/lib/llvm-18/bin/llvm-profdata"),
                cov: PathBuf::from("/usr/lib/llvm-18/bin/llvm-cov"),
            })
        );
        let missing = coverage_tools(
            CompilerKind::Clang,
            Path::new("/usr/bin/clang"),
            Some(linked),
            &there(&[]),
            &no_xcrun,
        )
        .unwrap_err();
        assert_eq!(missing.beside, Path::new("/usr/bin/clang"));
        let xcrun = |name: &str| Some(PathBuf::from(format!("/Xcode/usr/bin/{name}")));
        assert_eq!(
            coverage_tools(
                CompilerKind::AppleClang,
                Path::new("/usr/bin/clang"),
                None,
                &there(&[]),
                &xcrun
            ),
            Ok(CoverageTools::Llvm {
                profdata: PathBuf::from("/Xcode/usr/bin/llvm-profdata"),
                cov: PathBuf::from("/Xcode/usr/bin/llvm-cov"),
            })
        );
        for (gcc, gcov) in [
            ("/usr/bin/gcc", "/usr/bin/gcov"),
            ("/usr/bin/gcc-13", "/usr/bin/gcov-13"),
            (
                "/usr/bin/x86_64-linux-gnu-gcc-13",
                "/usr/bin/x86_64-linux-gnu-gcov-13",
            ),
        ] {
            let found = move |p: &Path| p == Path::new(gcov);
            assert_eq!(
                coverage_tools(CompilerKind::Gcc, Path::new(gcc), None, &found, &no_xcrun),
                Ok(CoverageTools::Gcov {
                    gcov: PathBuf::from(gcov)
                }),
                "{gcc}"
            );
        }
        assert_eq!(
            coverage_tools(
                CompilerKind::Gcc,
                Path::new("C:/msys64/ucrt64/bin/gcc.exe"),
                None,
                &there(&["C:/msys64/ucrt64/bin/gcov.exe"]),
                &no_xcrun
            ),
            Ok(CoverageTools::Gcov {
                gcov: PathBuf::from("C:/msys64/ucrt64/bin/gcov.exe")
            })
        );
        // MSYS2's `x86_64-w64-mingw32-gcc` has a plain `gcov` beside it; a
        // name holding `gcc` twice has the last replaced; a driver without
        // `gcc` in its name looks for `gcov`.
        let msys = |gcc: &str| {
            coverage_tools(
                CompilerKind::Gcc,
                Path::new(gcc),
                None,
                &there(&[
                    "C:/msys64/ucrt64/bin/gcov.exe",
                    "/opt/gcc-gcov/bin/gcc-gcov-13",
                    "/usr/bin/gcov",
                ]),
                &no_xcrun,
            )
        };
        for (gcc, gcov) in [
            (
                "C:/msys64/ucrt64/bin/x86_64-w64-mingw32-gcc.exe",
                "C:/msys64/ucrt64/bin/gcov.exe",
            ),
            (
                "/opt/gcc-gcov/bin/gcc-gcc-13",
                "/opt/gcc-gcov/bin/gcc-gcov-13",
            ),
            ("/usr/bin/cc", "/usr/bin/gcov"),
        ] {
            assert_eq!(
                msys(gcc),
                Ok(CoverageTools::Gcov {
                    gcov: PathBuf::from(gcov)
                }),
                "{gcc}"
            );
        }
        let cl = Path::new("C:/VS/18/Community/VC/Tools/MSVC/14.50/bin/Hostx64/x64/cl.exe");
        let console = Path::new("C:/VS/18/Community").join(MICROSOFT_CONSOLE);
        let found = {
            let console = console.clone();
            move |p: &Path| p == console
        };
        assert_eq!(
            coverage_tools(CompilerKind::Msvc, cl, None, &found, &no_xcrun),
            Ok(CoverageTools::Microsoft { console })
        );
        let missing =
            coverage_tools(CompilerKind::Msvc, cl, None, &there(&[]), &no_xcrun).unwrap_err();
        assert_eq!(
            (missing.compiler, missing.tool.as_str()),
            (CompilerKind::Msvc, "Microsoft.CodeCoverage.Console")
        );
    }

    /// Each compiler kind's message and help for a missing coverage tool,
    /// word for word (`docs/en/specs/testing.md`, "Coverage"): MSVC's tool
    /// is part of a Visual Studio, GCC's `gcov` and the LLVM tools are
    /// beside the compiler, named by its name.
    ///
    /// Mutations, each failing this test:
    /// - give clang-cl or Apple Clang GCC's help, or GCC LLVM's
    /// - give GCC, clang-cl or Apple Clang MSVC's message
    /// - name every compiler `clang` in the message
    #[test]
    fn a_missing_tool_is_worded_for_each_compiler() {
        let worded = |compiler: CompilerKind, tool: &str| {
            let missing = MissingCoverageTool {
                compiler,
                tool: tool.to_owned(),
                beside: PathBuf::from("/x/cc"),
            };
            (missing.message(), missing.help("cov"))
        };
        let llvm =
            "install LLVM's tools beside the compiler, or remove `coverage` from profile `cov`";
        let cases = [
            (
                CompilerKind::Msvc,
                "Microsoft.CodeCoverage.Console",
                "coverage with msvc needs Microsoft.CodeCoverage.Console, which this Visual Studio does not have",
                "use clang-cl, or a Visual Studio that includes code coverage",
            ),
            (
                CompilerKind::Clang,
                "llvm-cov",
                "coverage with clang needs llvm-cov, which is not beside /x/cc",
                llvm,
            ),
            (
                CompilerKind::ClangCl,
                "llvm-cov",
                "coverage with clang-cl needs llvm-cov, which is not beside /x/cc",
                llvm,
            ),
            (
                CompilerKind::AppleClang,
                "llvm-cov",
                "coverage with apple-clang needs llvm-cov, which is not beside /x/cc",
                llvm,
            ),
            (
                CompilerKind::Gcc,
                "gcov",
                "coverage with gcc needs gcov, which is not beside /x/cc",
                "install GCC's gcov beside the compiler, or remove `coverage` from profile `cov`",
            ),
        ];
        for (kind, tool, message, help) in cases {
            assert_eq!(
                worded(kind, tool),
                (message.to_owned(), help.to_owned()),
                "{kind:?}"
            );
        }
    }
}
