//! What can go wrong while finding and preparing a toolchain. Every case is a
//! setup problem (exit code 3): the user's environment, not their code.

use std::fmt;
use std::path::PathBuf;

use cuno_core::{CunoError, ExitClass};

use crate::{HostOs, TargetOs, Version};

const BUILD_TOOLS_HELP: &str = "install Build Tools for Visual Studio with the \"Desktop development with C++\" workload: https://visualstudio.microsoft.com/visual-cpp-build-tools/";

/// A toolchain problem.
#[derive(Clone, Debug)]
pub enum ToolchainError {
    /// `linker` chose a linker the driver cannot find
    /// (`docs/en/specs/build.md`, "The linker on Linux").
    LinkerNotFound {
        /// The value written, `mold` or `lld`.
        linker: &'static str,
        /// The compiler's name.
        compiler: &'static str,
    },
    /// `linker = "mold"` with a GCC before 12.1, which does not take
    /// `-fuse-ld=mold`.
    MoldNeedsNewerGcc {
        /// The GCC's version.
        version: Version,
    },
    /// `linker = "lld"` on a GCC link with LTO. lld cannot use GCC's LTO
    /// plugin, and links the machine code cuno also puts in the objects
    /// (`-ffat-lto-objects`): a program without LTO, made silently.
    LldCannotLinkGccLto {
        /// The profile that turns LTO on.
        profile: String,
    },
    /// A `linker` other than `default` for a target that is not Linux.
    LinkerNotForTarget {
        /// The value written.
        linker: &'static str,
    },
    /// vswhere.exe is not where every Visual Studio 2017+ installer puts it.
    VswhereMissing {
        /// Where it was looked for.
        path: PathBuf,
    },
    /// vswhere.exe ran but failed, or printed something that is not its JSON.
    VswhereFailed {
        /// What went wrong, with vswhere's own output when it gave any.
        detail: String,
    },
    /// No Visual Studio or Build Tools installation has the C++ x64 tools.
    NoVisualStudio,
    /// cl.exe could not be run, or printed no version.
    ClVersionUnknown {
        /// The cl.exe that was run.
        path: PathBuf,
    },
    /// No Windows SDK with the x64 headers and libraries.
    NoWindowsSdk {
        /// The SDK directories looked in, in order.
        looked_in: Vec<PathBuf>,
    },
    /// A compiler name cuno does not know.
    UnknownCompiler {
        /// The name.
        name: String,
        /// Where it was given (`CUNO_COMPILER`, ...).
        source: String,
    },
    /// No compiler cuno supports on this host: chosen automatically on an
    /// OS cuno has no default compiler for (`select.rs`, `Choices::kind`).
    UnsupportedCompiler {
        /// `gcc`, the default cuno falls back to; the user did not name it.
        name: String,
        /// `automatic selection`, the only way this arises.
        source: String,
    },
    /// No copy of the chosen compiler was found.
    CompilerNotFound {
        /// The compiler (`clang`).
        compiler: &'static str,
        /// Where it was looked for, whose way of installing it the help
        /// names.
        host: HostOs,
        /// Another compiler found here that selecting would use, which the
        /// help offers instead (`clang`, when no GCC is usable on Linux).
        instead: Option<&'static str>,
    },
    /// Copies were found, but none is eligible (a preview, a MinGW build, one
    /// that does not run).
    NoUsableCompiler {
        /// The compiler.
        compiler: &'static str,
        /// Each copy found, with why it was left out.
        excluded: Vec<String>,
        /// Where it was looked for, whose way of installing it the help
        /// names.
        host: HostOs,
        /// Another compiler found here that selecting would use, which the
        /// help offers instead (`clang`, when no GCC is usable on Linux).
        instead: Option<&'static str>,
    },
    /// Copies were found, but none satisfies the requirements.
    NoMatchingVersion {
        /// The compiler.
        compiler: &'static str,
        /// Each requirement, with where it comes from.
        requirements: Vec<String>,
        /// The versions found.
        found: Vec<Version>,
    },
    /// A `[toolchain.version]` value that is not a requirement.
    InvalidVersionRequirement {
        /// The compiler it is for.
        compiler: String,
        /// The value as written.
        text: String,
    },
    /// `[toolchain.paths] msvc` names a directory with no usable Visual Studio.
    VisualStudioNotAt {
        /// The directory.
        path: PathBuf,
    },
    /// The MSVC standard library rejects this Clang (STL1000).
    RejectedByStl {
        /// The compiler (`clang`, `clang-cl`).
        compiler: &'static str,
        /// Its version.
        version: Version,
        /// The Clang version the library asks for, as written, if it names one.
        needed: Option<String>,
        /// The library's message.
        message: String,
    },
    /// The compiler selected did not report where its headers or libraries
    /// are (`toolchain.md`, "MinGW (GCC)"; Clang on Linux, its headers),
    /// which the build needs to know.
    DriverUnreadable {
        /// The compiler (`gcc`, `clang`).
        compiler: &'static str,
        /// Its driver.
        path: PathBuf,
        /// The query it was run with.
        asked: &'static str,
        /// What it printed, or why it could not run.
        output: String,
        /// Where it runs, whose way of reinstalling it the help names.
        host: HostOs,
    },
    /// `xcrun --show-sdk-path` named no macOS SDK
    /// (`docs/en/specs/toolchain.md`, "macOS").
    NoMacosSdk {
        /// What it printed, or why it could not run.
        output: String,
    },
    /// The standard library probe failed for another reason, so no verdict.
    ProbeFailed {
        /// The compiler.
        compiler: &'static str,
        /// What it printed, or why it could not run.
        output: String,
    },
    /// The selected compiler is too old for a standard the package names.
    StandardNotSupported {
        /// The compiler.
        compiler: &'static str,
        /// Its version.
        version: Version,
        /// The key that names it, `c-std` or `cxx-std`.
        key: &'static str,
        /// The standard, as written.
        standard: &'static str,
        /// The oldest version that accepts it.
        needed: Version,
    },
    /// A tool path the user configured has no file.
    ConfiguredToolMissing {
        /// The setting, such as `[toolchain.paths] clang-tidy`.
        setting: String,
        /// The path it gives.
        path: PathBuf,
    },
    /// A tool path the user configured names a tool that cannot be used (it
    /// does not run, prints no version, is a preview, or targets MinGW).
    ConfiguredToolUnusable {
        /// The setting, such as `[toolchain.paths] clang-tidy`.
        setting: String,
        /// The path it gives.
        path: PathBuf,
        /// Why it cannot be used, such as `it did not run`.
        why: String,
    },
    /// The compiler selected cannot build for the target
    /// (`CompilerKind::builds_for`): `msvc` or `clang-cl` on Linux
    /// (`docs/en/specs/toolchain.md`, "Linux").
    NotAvailable {
        /// The compiler (`msvc`).
        compiler: &'static str,
        /// The system it was selected for.
        os: TargetOs,
    },
    /// The host cuno runs on is one it cannot build on yet
    /// (`Target::native`). A target cuno cannot build for will be an error
    /// of its own, once a target can be asked for (#620).
    UnsupportedHost {
        /// The host, by the name Rust gives it (`macos`).
        os: &'static str,
    },
}

impl fmt::Display for ToolchainError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ToolchainError::LinkerNotFound { linker, compiler } => write!(
                f,
                "linker = \"{linker}\" was chosen, but {compiler} cannot find ld.{linker}"
            ),
            ToolchainError::MoldNeedsNewerGcc { version } => write!(
                f,
                "linker = \"mold\" needs GCC 12.1 or later; gcc is {version}"
            ),
            ToolchainError::LldCannotLinkGccLto { profile } => write!(
                f,
                "linker = \"lld\" cannot link GCC's LTO objects (lto = true in profile `{profile}`)"
            ),
            ToolchainError::LinkerNotForTarget { linker } => write!(
                f,
                "linker = \"{linker}\" is only for GCC and Clang on Linux"
            ),
            ToolchainError::VswhereMissing { path } => {
                write!(f, "vswhere.exe was not found at {}", path.display())
            }
            ToolchainError::VswhereFailed { detail } => {
                f.write_str(&with_output("vswhere.exe failed".to_owned(), detail))
            }
            ToolchainError::NoVisualStudio => {
                f.write_str("no Visual Studio or Build Tools with the C++ x64 tools was found")
            }
            ToolchainError::ClVersionUnknown { path } => {
                write!(f, "could not read the version of {}", path.display())
            }
            ToolchainError::NoWindowsSdk { looked_in } => {
                let places: Vec<String> =
                    looked_in.iter().map(|p| p.display().to_string()).collect();
                write!(
                    f,
                    "no Windows SDK with the x64 headers and libraries was found in {}",
                    places.join(" or ")
                )
            }
            ToolchainError::UnknownCompiler { name, source } => {
                write!(
                    f,
                    "{source} names `{name}`, which is not a compiler cuno knows"
                )
            }
            ToolchainError::UnsupportedCompiler { name, source } => {
                write!(f, "{name} is not supported yet (chosen by {source})")
            }
            ToolchainError::CompilerNotFound { compiler, .. } => {
                write!(f, "no {compiler} was found")
            }
            ToolchainError::NoUsableCompiler {
                compiler, excluded, ..
            } => write!(
                f,
                "no usable {compiler} was found; left out: {}",
                excluded.join("; ")
            ),
            ToolchainError::NoMatchingVersion {
                compiler,
                requirements,
                found,
            } => {
                let found: Vec<String> = found.iter().map(Version::to_string).collect();
                write!(
                    f,
                    "no {compiler} found satisfies {}; found {}",
                    requirements.join(" and "),
                    found.join(", ")
                )
            }
            ToolchainError::InvalidVersionRequirement { compiler, text } => write!(
                f,
                "[toolchain.version] {compiler} = \"{text}\" is not a version requirement"
            ),
            ToolchainError::VisualStudioNotAt { path } => write!(
                f,
                "[toolchain.paths] msvc is {}, but no Visual Studio with the C++ x64 tools is installed there",
                path.display()
            ),
            ToolchainError::RejectedByStl {
                compiler, version, ..
            } => write!(
                f,
                "{compiler} {version} is not accepted by the MSVC standard library in use (STL1000)"
            ),
            ToolchainError::ProbeFailed { compiler, output } => f.write_str(&with_output(
                format!("could not tell whether {compiler} works with the MSVC standard library"),
                output,
            )),
            ToolchainError::NoMacosSdk { output } => f.write_str(&with_output(
                "cannot find the macOS SDK: `xcrun --show-sdk-path` named none".to_owned(),
                output,
            )),
            ToolchainError::DriverUnreadable {
                path,
                asked,
                output,
                ..
            } => f.write_str(&with_output(
                format!("{} did not say {asked}", path.display()),
                output,
            )),
            ToolchainError::StandardNotSupported {
                compiler,
                version,
                key,
                standard,
                ..
            } => write!(
                f,
                "{compiler} {version} does not support {key} = \"{standard}\""
            ),
            ToolchainError::ConfiguredToolUnusable { setting, path, why } => {
                write!(f, "{setting} is {}, but {why}", path.display())
            }
            ToolchainError::ConfiguredToolMissing { setting, path } => {
                write!(
                    f,
                    "{setting} is {}, but there is no file there",
                    path.display()
                )
            }
            ToolchainError::NotAvailable { compiler, os } => {
                let os = match os {
                    TargetOs::Windows => "Windows",
                    TargetOs::Linux => "Linux",
                    TargetOs::Macos => "macOS",
                };
                write!(f, "`{compiler}` is not available on {os}")
            }
            ToolchainError::UnsupportedHost { os } => {
                write!(f, "cuno cannot build on {os} yet")
            }
        }
    }
}

impl std::error::Error for ToolchainError {}

/// GCC's name, as the errors carry it.
const GCC: &str = crate::compiler::CompilerKind::Gcc.name();

/// Apple Clang's name, as the errors carry it.
const APPLE_CLANG: &str = crate::compiler::CompilerKind::AppleClang.name();

/// How to install the GCC cuno uses: MSYS2's UCRT64 environment.
const MSYS2_GCC: &str = "https://www.msys2.org/, then `pacman -S mingw-w64-ucrt-x86_64-gcc`";

/// What an error found of a compiler or tool. This decides what its help
/// tells the user to do.
#[derive(Clone, Copy)]
enum Found {
    /// No copy.
    Nothing,
    /// Copies, none of them usable (on Windows, an LLVM built for MinGW
    /// among them).
    NoneUsable,
    /// The one selected, which did not report what it was queried for.
    Broken,
}

/// How to install `compiler` or a tool of LLVM's on `host`, given what was
/// `found`: on Windows GCC is MSYS2's UCRT64 one (`toolchain.md`, "MinGW
/// (GCC)") and the rest come from LLVM's releases; on Linux each comes
/// from the distribution's packages (`toolchain.md`, "Linux").
/// `HostOs::Other` is reached by commands that need no target and so run
/// on any host: `cuno fmt` looking for clang-format, `cuno toolchain list`
/// and `cuno doctor` looking for everything.
fn how_to_install(found: Found, compiler: &str, host: HostOs) -> String {
    let verb = match found {
        Found::Nothing | Found::NoneUsable => "install",
        Found::Broken => "reinstall",
    };
    match (host, found) {
        (HostOs::Windows, _) if compiler == GCC => {
            format!("{verb} MSYS2's UCRT64 GCC ({MSYS2_GCC})")
        }
        (HostOs::Windows, Found::NoneUsable) => format!(
            "{verb} a release of LLVM for Windows (https://github.com/llvm/llvm-project/releases)"
        ),
        (HostOs::Windows, Found::Nothing | Found::Broken) => {
            format!("{verb} LLVM (https://github.com/llvm/llvm-project/releases)")
        }
        (HostOs::Linux, _) => format!("{verb} {compiler} with your distribution's package manager"),
        // Apple Clang comes with Xcode's tools; LLVM's Clang and its tools
        // from Homebrew (`docs/en/specs/toolchain.md`, "macOS").
        (HostOs::Macos, _) if compiler == APPLE_CLANG => {
            format!("{verb} Xcode's Command Line Tools (xcode-select --install)")
        }
        // Homebrew's LLVM is off PATH (keg-only), where cuno looks.
        (HostOs::Macos, _) => format!(
            "{verb} LLVM with Homebrew (brew install llvm) and put its bin, $(brew --prefix llvm)/bin, on PATH"
        ),
        (HostOs::Other(_), _) => format!("{verb} {compiler}"),
    }
}

/// The end of a not-found help offering `instead`, the compiler found
/// that selecting would use, and the two ways to select it
/// (`toolchain.md`, "Linux"); nothing when there is none.
fn or_instead(instead: Option<&str>) -> String {
    match instead {
        Some(other) => format!(
            ", or build with the {other} found (--compiler {other}, or [toolchain] compiler = \"{other}\")"
        ),
        None => String::new(),
    }
}

impl ToolchainError {
    /// The error on one line, for a place that has one line to give it (a
    /// row of `cuno toolchain list`, `cuno doctor`'s `Info` line): the
    /// message and the first line it quotes, with a count of the rest.
    pub fn summary(&self) -> String {
        let detail = self.detail();
        match detail.split_first() {
            None => self.to_string(),
            Some((first, [])) => format!("{self} {first}"),
            Some((first, rest)) => {
                let more = match rest.len() {
                    1 => "1 more line".to_owned(),
                    n => format!("{n} more lines"),
                };
                format!("{self} {first} (and {more})")
            }
        }
    }
}

impl CunoError for ToolchainError {
    fn exit_class(&self) -> ExitClass {
        ExitClass::Setup
    }

    fn detail(&self) -> Vec<String> {
        match self {
            ToolchainError::VswhereFailed { detail } => quoted(detail),
            ToolchainError::ProbeFailed { output, .. }
            | ToolchainError::DriverUnreadable { output, .. }
            | ToolchainError::NoMacosSdk { output } => quoted(output),
            _ => Vec::new(),
        }
    }

    fn help(&self) -> Option<String> {
        match self {
            ToolchainError::LinkerNotFound { linker, .. } => Some(format!(
                "install {linker}, or set linker = \"default\""
            )),
            ToolchainError::MoldNeedsNewerGcc { .. } => {
                Some("set linker = \"lld\", or use a newer GCC".to_owned())
            }
            ToolchainError::LldCannotLinkGccLto { profile } => Some(format!(
                "set linker = \"mold\" or \"default\" for this profile, in [profile.{profile}.build]"
            )),
            ToolchainError::LinkerNotForTarget { .. } => {
                Some("write it in [platform.linux.build]".to_owned())
            }
            ToolchainError::UnknownCompiler { .. } | ToolchainError::UnsupportedCompiler { .. } => {
                Some(format!("choose {}", crate::compiler::CompilerKind::names()))
            }
            ToolchainError::NoMacosSdk { .. } => {
                Some("install Xcode's Command Line Tools: xcode-select --install".to_owned())
            }
            ToolchainError::CompilerNotFound {
                compiler,
                host,
                instead,
            } => Some(format!(
                "{}, or write where {compiler} is in [toolchain.paths] {compiler}{}",
                how_to_install(Found::Nothing, compiler, *host),
                or_instead(*instead)
            )),
            ToolchainError::NoUsableCompiler {
                compiler,
                host,
                instead,
                ..
            } => Some(format!(
                "{}, or write where a usable {compiler} is in [toolchain.paths] {compiler}{}",
                how_to_install(Found::NoneUsable, compiler, *host),
                or_instead(*instead)
            )),
            ToolchainError::NoMatchingVersion { compiler, .. } => Some(format!(
                "install a {compiler} that satisfies it, or change [toolchain.version] {compiler}"
            )),
            ToolchainError::InvalidVersionRequirement { .. } => Some(
                "write conditions such as \">=17\" or \">=19.29, <19.50\"".to_owned(),
            ),
            ToolchainError::VisualStudioNotAt { .. } => Some(
                "correct [toolchain.paths] msvc, or remove it to let cuno find Visual Studio"
                    .to_owned(),
            ),
            ToolchainError::RejectedByStl {
                compiler: "clang-tidy",
                needed: Some(needed),
                ..
            } => Some(format!("install clang-tidy {needed} or newer")),
            ToolchainError::RejectedByStl {
                needed, message, ..
            } => Some(match needed {
                Some(needed) => {
                    format!("install Clang {needed} or newer, or select another compiler")
                }
                None => format!("the standard library says: {message}"),
            }),
            ToolchainError::ProbeFailed { .. } => Some(
                "check `[build.<compiler>] flags` in Cuno.toml, and the Visual Studio and LLVM installations".to_owned(),
            ),
            ToolchainError::DriverUnreadable { compiler, host, .. } => Some(format!(
                "{}, or write where a working {compiler} is in [toolchain.paths] {compiler}",
                how_to_install(Found::Broken, compiler, *host)
            )),

            ToolchainError::StandardNotSupported {
                compiler, needed, ..
            } => Some(format!(
                "use {compiler} {needed} or newer, or choose another standard or compiler"
            )),
            ToolchainError::ConfiguredToolMissing { setting, .. }
            | ToolchainError::ConfiguredToolUnusable { setting, .. } => Some(format!(
                "correct {setting}, or remove it to let cuno find the tool"
            )),
            ToolchainError::VswhereMissing { .. } | ToolchainError::NoVisualStudio => {
                Some(BUILD_TOOLS_HELP.to_owned())
            }
            ToolchainError::NoWindowsSdk { .. } => Some(
                "add a Windows SDK in the Visual Studio Installer (a \"Windows 11 SDK\" component of the \"Desktop development with C++\" workload)".to_owned(),
            ),
            ToolchainError::VswhereFailed { .. } | ToolchainError::ClVersionUnknown { .. } => Some(
                "repair the Visual Studio installation with the Visual Studio Installer".to_owned(),
            ),
            ToolchainError::NotAvailable { os, .. } => Some(match os {
                TargetOs::Linux => "use gcc or clang".to_owned(),
                TargetOs::Macos => "use apple-clang or clang".to_owned(),
                // Apple Clang is the one compiler not available on Windows
                // (`docs/en/specs/toolchain.md`, "macOS").
                TargetOs::Windows => "use msvc, clang, clang-cl or gcc".to_owned(),
            }),
            ToolchainError::UnsupportedHost { .. } => {
                Some("cuno builds on Windows, Linux and macOS".to_owned())
            }
        }
    }
}

/// How many lines of a tool's output an error quotes before counting the
/// rest (`docs/en/specs/commands.md`, "Format").
const MAX_QUOTED_LINES: usize = 20;

/// `line`, the message, ending in `:` when `output` has something to quote
/// below it ([`quoted`]; `docs/en/specs/commands.md`, "Format").
fn with_output(line: String, output: &str) -> String {
    if output.trim_end().is_empty() {
        line
    } else {
        format!("{line}:")
    }
}

/// The lines that follow a message quoting `output`: its trailing
/// whitespace dropped; none when nothing is left; its first
/// [`MAX_QUOTED_LINES`] lines and a count of the rest when it is longer.
/// They are lines of their own, as a message's text is one line
/// (`docs/en/specs/commands.md`, "Format").
fn quoted(output: &str) -> Vec<String> {
    let output = output.trim_end();
    if output.is_empty() {
        return Vec::new();
    }
    let lines: Vec<&str> = output.lines().collect();
    let shown = lines.len().min(MAX_QUOTED_LINES);
    let mut out: Vec<String> = lines[..shown].iter().map(|l| (*l).to_owned()).collect();
    match lines.len() - shown {
        0 => {}
        1 => out.push("(and 1 more line)".to_owned()),
        rest => out.push(format!("(and {rest} more lines)")),
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Mutation: give any variant another exit class; this test fails.
    #[test]
    fn every_toolchain_error_is_a_setup_problem() {
        for e in [
            ToolchainError::VswhereMissing { path: "x".into() },
            ToolchainError::VswhereFailed { detail: "x".into() },
            ToolchainError::NoVisualStudio,
            ToolchainError::ClVersionUnknown { path: "x".into() },
            ToolchainError::ConfiguredToolMissing {
                setting: "x".into(),
                path: "x".into(),
            },
            ToolchainError::NoWindowsSdk {
                looked_in: vec!["x".into()],
            },
            ToolchainError::UnknownCompiler {
                name: "x".into(),
                source: "x".into(),
            },
            ToolchainError::UnsupportedCompiler {
                name: "x".into(),
                source: "x".into(),
            },
            ToolchainError::CompilerNotFound {
                compiler: "x",
                host: HostOs::Windows,
                instead: None,
            },
            ToolchainError::NoUsableCompiler {
                compiler: "x",
                excluded: vec![],
                host: HostOs::Windows,
                instead: None,
            },
            ToolchainError::NoMatchingVersion {
                compiler: "x",
                requirements: vec![],
                found: vec![],
            },
            ToolchainError::InvalidVersionRequirement {
                compiler: "x".into(),
                text: "x".into(),
            },
            ToolchainError::VisualStudioNotAt { path: "x".into() },
            ToolchainError::UnsupportedHost { os: "x" },
            ToolchainError::NotAvailable {
                compiler: "x",
                os: TargetOs::Linux,
            },
            ToolchainError::RejectedByStl {
                compiler: "x",
                version: Version {
                    major: 0,
                    minor: 0,
                    patch: 0,
                },
                needed: None,
                message: "x".into(),
            },
            ToolchainError::ProbeFailed {
                compiler: "x",
                output: "x".into(),
            },
            ToolchainError::StandardNotSupported {
                compiler: "x",
                version: Version {
                    major: 0,
                    minor: 0,
                    patch: 0,
                },
                key: "x",
                standard: "x",
                needed: Version {
                    major: 0,
                    minor: 0,
                    patch: 0,
                },
            },
        ] {
            assert_eq!(e.exit_class(), ExitClass::Setup, "{e}");
            assert!(e.help().is_some(), "{e}");
        }
    }

    /// Mutation: drop what was looked for from any message, or give a
    /// missing Visual Studio the repair advice instead of the Build Tools
    /// workload; this test fails.
    #[test]
    fn messages_name_what_was_looked_for_and_how_to_fix_it() {
        let cases = [
            (
                ToolchainError::VswhereMissing {
                    path: "Z:/x/vswhere.exe".into(),
                },
                "Z:/x/vswhere.exe",
                "Desktop development with C++",
            ),
            (
                ToolchainError::VswhereFailed {
                    detail: "access denied".into(),
                },
                "access denied",
                "Visual Studio Installer",
            ),
            (
                ToolchainError::NoVisualStudio,
                "C++ x64 tools",
                "Desktop development with C++",
            ),
            (
                ToolchainError::ClVersionUnknown {
                    path: "Z:/t/cl.exe".into(),
                },
                "Z:/t/cl.exe",
                "Visual Studio Installer",
            ),
            (
                ToolchainError::ConfiguredToolMissing {
                    setting: "[toolchain.paths] clang".into(),
                    path: "Z:/c/clang.exe".into(),
                },
                "Z:/c/clang.exe",
                "[toolchain.paths] clang",
            ),
            (
                ToolchainError::NoWindowsSdk {
                    looked_in: vec!["Y:/Kits".into(), "Z:/Windows Kits/10".into()],
                },
                "Y:/Kits or Z:/Windows Kits/10",
                "Windows 11 SDK",
            ),
            (
                ToolchainError::UnsupportedCompiler {
                    name: "gcc".into(),
                    source: "automatic selection".into(),
                },
                "gcc is not supported yet (chosen by automatic selection)",
                "msvc, clang, clang-cl, gcc or apple-clang",
            ),
            (
                ToolchainError::NotAvailable {
                    compiler: "clang-cl",
                    os: TargetOs::Linux,
                },
                "`clang-cl` is not available on Linux",
                "use gcc or clang",
            ),
            (
                ToolchainError::NotAvailable {
                    compiler: "apple-clang",
                    os: TargetOs::Windows,
                },
                "`apple-clang` is not available on Windows",
                "use msvc, clang, clang-cl or gcc",
            ),
            (
                ToolchainError::NotAvailable {
                    compiler: "gcc",
                    os: TargetOs::Macos,
                },
                "`gcc` is not available on macOS",
                "use apple-clang or clang",
            ),
            (
                ToolchainError::NoMacosSdk {
                    output: "xcrun: error: invalid active developer path".into(),
                },
                "cannot find the macOS SDK: `xcrun --show-sdk-path` named none",
                "xcode-select --install",
            ),
            (
                ToolchainError::NoMatchingVersion {
                    compiler: "msvc",
                    requirements: vec![">=19.29 (cuno's minimum)".into()],
                    found: vec![Version {
                        major: 19,
                        minor: 28,
                        patch: 1,
                    }],
                },
                "satisfies >=19.29 (cuno's minimum); found 19.28.1",
                "[toolchain.version] msvc",
            ),
            (
                ToolchainError::RejectedByStl {
                    compiler: "clang",
                    version: Version {
                        major: 20,
                        minor: 1,
                        patch: 8,
                    },
                    needed: Some("22".into()),
                    message: "STL1000: ...".into(),
                },
                "clang 20.1.8 is not accepted by the MSVC standard library in use (STL1000)",
                "install Clang 22 or newer, or select another compiler",
            ),
            (
                ToolchainError::RejectedByStl {
                    compiler: "clang",
                    version: Version {
                        major: 20,
                        minor: 1,
                        patch: 8,
                    },
                    needed: None,
                    message: "STL1000: odd wording".into(),
                },
                "(STL1000)",
                "STL1000: odd wording",
            ),
            (
                ToolchainError::UnknownCompiler {
                    name: "nope".into(),
                    source: "--compiler".into(),
                },
                "--compiler names `nope`, which is not a compiler cuno knows",
                "msvc, clang, clang-cl, gcc or apple-clang",
            ),
            (
                ToolchainError::CompilerNotFound {
                    compiler: "clang",
                    host: HostOs::Windows,
                    instead: None,
                },
                "no clang was found",
                "[toolchain.paths] clang",
            ),
            (
                ToolchainError::NoUsableCompiler {
                    compiler: "clang",
                    excluded: vec!["a (x)".into(), "b (y)".into()],
                    host: HostOs::Windows,
                    instead: None,
                },
                "no usable clang was found; left out: a (x); b (y)",
                "release of LLVM",
            ),
            (
                ToolchainError::CompilerNotFound {
                    compiler: "gcc",
                    host: HostOs::Windows,
                    instead: None,
                },
                "no gcc was found",
                "pacman -S mingw-w64-ucrt-x86_64-gcc`), or write where gcc is in [toolchain.paths] gcc",
            ),
            (
                ToolchainError::NoUsableCompiler {
                    compiler: "gcc",
                    excluded: vec![
                        "C:/mingw64/bin/gcc.exe (its C runtime is MSVCRT, not UCRT)".into(),
                    ],
                    host: HostOs::Windows,
                    instead: None,
                },
                "left out: C:/mingw64/bin/gcc.exe (its C runtime is MSVCRT, not UCRT)",
                "install MSYS2's UCRT64 GCC",
            ),
            (
                ToolchainError::InvalidVersionRequirement {
                    compiler: "clang".into(),
                    text: "~17".into(),
                },
                "[toolchain.version] clang = \"~17\" is not a version requirement",
                "\">=19.29, <19.50\"",
            ),
            (
                ToolchainError::VisualStudioNotAt {
                    path: "Z:/VS".into(),
                },
                "[toolchain.paths] msvc is Z:/VS, but no Visual Studio",
                "correct [toolchain.paths] msvc",
            ),
            (
                ToolchainError::ProbeFailed {
                    compiler: "clang-cl",
                    output: "fatal error: x".into(),
                },
                "whether clang-cl works with the MSVC standard library:\nfatal error: x",
                "[build.<compiler>] flags",
            ),
        ];
        for (error, in_message, in_help) in cases {
            let message = shown(&error);
            let help = error.help().unwrap();
            assert!(message.contains(in_message), "{message}");
            assert!(help.contains(in_help), "{help}");
        }
    }

    /// On Linux a compiler or tool not found, or none usable, is to be
    /// installed from the distribution's packages, and a GCC that cannot
    /// report where its files are reinstalled the same way; MSYS2 and LLVM's
    /// Windows releases are named only on Windows.
    ///
    /// Mutation: name MSYS2 or LLVM's releases on Linux, or the
    /// distribution on Windows; this test fails.
    #[test]
    fn the_help_names_the_host_s_way_to_install() {
        let linux = [
            ToolchainError::CompilerNotFound {
                compiler: "gcc",
                host: HostOs::Linux,
                instead: None,
            },
            ToolchainError::NoUsableCompiler {
                compiler: "gcc",
                excluded: vec!["/opt/gcc (it did not run)".into()],
                host: HostOs::Linux,
                instead: None,
            },
            ToolchainError::CompilerNotFound {
                compiler: "clang",
                host: HostOs::Linux,
                instead: None,
            },
            ToolchainError::NoUsableCompiler {
                compiler: "clang-tidy",
                excluded: vec![],
                host: HostOs::Linux,
                instead: None,
            },
            ToolchainError::DriverUnreadable {
                compiler: "gcc",
                path: PathBuf::from("/usr/bin/gcc"),
                asked: "where its headers are",
                output: String::new(),
                host: HostOs::Linux,
            },
        ];
        for error in linux {
            let help = error.help().unwrap();
            assert!(
                help.contains("with your distribution's package manager"),
                "{help}"
            );
            assert!(
                !help.contains("MSYS2") && !help.contains("llvm-project"),
                "{help}"
            );
        }
        assert_eq!(
            ToolchainError::CompilerNotFound {
                compiler: "gcc",
                host: HostOs::Linux,
                instead: None,
            }
            .help()
            .unwrap(),
            "install gcc with your distribution's package manager, or write where gcc is in [toolchain.paths] gcc"
        );
        let windows = ToolchainError::CompilerNotFound {
            compiler: "gcc",
            host: HostOs::Windows,
            instead: None,
        }
        .help()
        .unwrap();
        assert!(!windows.contains("distribution"), "{windows}");
    }

    /// Each way to install a compiler is spelled out in full: MSYS2's GCC on
    /// Windows, an LLVM release on Windows (one built for Windows when
    /// only unusable copies were found), the distribution's packages on
    /// Linux, and the bare name elsewhere. A compiler that did not report
    /// what it was queried for is to be reinstalled.
    ///
    /// Mutation: change the wording of any arm of `how_to_install` (the
    /// `Other` arm's among them), or the verb `Found::Broken` gives; this
    /// test fails.
    #[test]
    fn each_way_to_install_is_said_in_full() {
        let not_found = |compiler, host| ToolchainError::CompilerNotFound {
            compiler,
            host,
            instead: None,
        };
        let none_usable = |compiler, host| ToolchainError::NoUsableCompiler {
            compiler,
            excluded: vec![],
            host,
            instead: None,
        };
        let broken = |compiler, host| ToolchainError::DriverUnreadable {
            compiler,
            path: PathBuf::from("cc"),
            asked: "where its headers are",
            output: String::new(),
            host,
        };
        let cases = [
            (
                not_found("gcc", HostOs::Windows),
                format!(
                    "install MSYS2's UCRT64 GCC ({MSYS2_GCC}), or write where gcc is in [toolchain.paths] gcc"
                ),
            ),
            (
                not_found("clang", HostOs::Windows),
                "install LLVM (https://github.com/llvm/llvm-project/releases), or write where clang is in [toolchain.paths] clang".to_owned(),
            ),
            (
                none_usable("clang", HostOs::Windows),
                "install a release of LLVM for Windows (https://github.com/llvm/llvm-project/releases), or write where a usable clang is in [toolchain.paths] clang".to_owned(),
            ),
            (
                none_usable("clang", HostOs::Linux),
                "install clang with your distribution's package manager, or write where a usable clang is in [toolchain.paths] clang".to_owned(),
            ),
            (
                not_found("clang-format", HostOs::Other("macos")),
                "install clang-format, or write where clang-format is in [toolchain.paths] clang-format".to_owned(),
            ),
            (
                broken("clang", HostOs::Linux),
                "reinstall clang with your distribution's package manager, or write where a working clang is in [toolchain.paths] clang".to_owned(),
            ),
            (
                broken("gcc", HostOs::Windows),
                format!(
                    "reinstall MSYS2's UCRT64 GCC ({MSYS2_GCC}), or write where a working gcc is in [toolchain.paths] gcc"
                ),
            ),
        ];
        for (error, want) in cases {
            assert_eq!(error.help().unwrap(), want, "{error:?}");
        }
    }

    /// A compiler not found, or none usable, with another found that
    /// selecting would use, offers it after the ways to install, with both
    /// ways to select it; without one, the help ends at the setting.
    ///
    /// Mutation: drop `instead` from either help, or reword it; this test
    /// fails.
    #[test]
    fn the_help_offers_the_compiler_found_instead() {
        let offer = ", or build with the clang found (--compiler clang, or [toolchain] compiler = \"clang\")";
        let install = "install gcc with your distribution's package manager";
        for instead in [Some("clang"), None] {
            let end = if instead.is_some() { offer } else { "" };
            let not_found = ToolchainError::CompilerNotFound {
                compiler: "gcc",
                host: HostOs::Linux,
                instead,
            };
            assert_eq!(
                not_found.help().unwrap(),
                format!("{install}, or write where gcc is in [toolchain.paths] gcc{end}")
            );
            let none_usable = ToolchainError::NoUsableCompiler {
                compiler: "gcc",
                excluded: vec!["/usr/bin/gcc (it is clang, not gcc)".into()],
                host: HostOs::Linux,
                instead,
            };
            assert_eq!(
                none_usable.help().unwrap(),
                format!("{install}, or write where a usable gcc is in [toolchain.paths] gcc{end}")
            );
        }
    }

    fn unreadable(output: &str) -> String {
        shown(&ToolchainError::DriverUnreadable {
            compiler: "gcc",
            path: PathBuf::from("gcc.exe"),
            asked: "where its headers are",
            output: output.to_owned(),
            host: HostOs::Windows,
        })
    }

    /// `error` as it is shown: its message, then each line after it.
    fn shown(error: &ToolchainError) -> String {
        std::iter::once(error.to_string())
            .chain(error.detail())
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn numbered(n: usize) -> String {
        (1..=n).map(|i| format!("line {i}\n")).collect()
    }

    /// With nothing printed, or only whitespace, the error is one line with
    /// no `:` and nothing quoted (commands.md, "Format").
    ///
    /// Mutation: keep the `:` and the newline when the output is empty, or
    /// take trailing whitespace for output; this test fails.
    #[test]
    fn an_empty_output_quotes_nothing() {
        for output in ["", "\n  \n", "\r\n"] {
            assert_eq!(
                unreadable(output),
                "gcc.exe did not say where its headers are"
            );
        }
    }

    /// Up to 20 lines are quoted whole after a `:`, trailing whitespace
    /// dropped; past 20, the first 20 and a count of the rest, singular for
    /// one.
    ///
    /// Mutations:
    /// - truncate below the limit
    /// - count the kept lines in the rest
    /// - keep the last lines instead of the first
    /// - always write "lines"
    ///
    /// Each makes this test fail.
    #[test]
    fn a_long_output_is_quoted_as_its_first_20_lines() {
        assert_eq!(
            unreadable("cc1: fatal\nsecond\n\n"),
            "gcc.exe did not say where its headers are:\ncc1: fatal\nsecond"
        );
        let twenty = numbered(20);
        assert_eq!(
            unreadable(&twenty),
            format!(
                "gcc.exe did not say where its headers are:\n{}",
                twenty.trim_end()
            )
        );
        assert_eq!(
            unreadable(&numbered(21)),
            format!(
                "gcc.exe did not say where its headers are:\n{}\n(and 1 more line)",
                twenty.trim_end()
            )
        );
        assert_eq!(
            unreadable(&numbered(3000)),
            format!(
                "gcc.exe did not say where its headers are:\n{}\n(and 2980 more lines)",
                twenty.trim_end()
            )
        );
    }

    /// The standard library probe's error quotes by the same rule.
    ///
    /// Mutation: write `ProbeFailed`'s output whole, or with its old `:`
    /// when empty; this test fails.
    #[test]
    fn the_probe_failure_quotes_by_the_same_rule() {
        let failed = |output: &str| {
            shown(&ToolchainError::ProbeFailed {
                compiler: "clang",
                output: output.to_owned(),
            })
        };
        let line = "could not tell whether clang works with the MSVC standard library";
        assert_eq!(failed(""), line);
        assert_eq!(
            failed(&numbered(25)),
            format!("{line}:\n{}\n(and 5 more lines)", numbered(20).trim_end())
        );
    }

    /// Where an error has one line (a row of `cuno toolchain list`), its
    /// summary keeps the reason it quotes: the first line, and a count of
    /// the rest.
    ///
    /// Mutation: give the bare message; this test fails.
    #[test]
    fn a_summary_keeps_the_reason() {
        let failed = |output: &str| {
            ToolchainError::ProbeFailed {
                compiler: "clang",
                output: output.to_owned(),
            }
            .summary()
        };
        let line = "could not tell whether clang works with the MSVC standard library";
        assert_eq!(failed(""), line);
        assert_eq!(failed("fatal error: x"), format!("{line}: fatal error: x"));
        assert_eq!(
            failed("fatal error: x\nnote: y\nnote: z"),
            format!("{line}: fatal error: x (and 2 more lines)")
        );
    }

    /// vswhere's failure quotes what it printed by the same rule: a
    /// silent failure is one line, and a long one is cut.
    ///
    /// Mutation: write vswhere's detail inline after `: ` again; this test
    /// fails.
    #[test]
    fn the_vswhere_failure_quotes_by_the_same_rule() {
        let failed = |detail: &str| {
            shown(&ToolchainError::VswhereFailed {
                detail: detail.to_owned(),
            })
        };
        assert_eq!(failed(""), "vswhere.exe failed");
        assert_eq!(
            failed(&numbered(22)),
            format!(
                "vswhere.exe failed:\n{}\n(and 2 more lines)",
                numbered(20).trim_end()
            )
        );
    }
}
