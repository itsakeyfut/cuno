//! Choosing the compiler: which one the user asked for, and which installed
//! copy satisfies the version requirements. See `docs/en/specs/toolchain.md`,
//! "Selection" and "Version pinning". Whether the copy chosen can build here
//! is [`crate::probe`]'s.

use std::fmt;
use std::path::{Path, PathBuf};

use crate::gcc::{Gcc, Origin as GccOrigin, Probe as GccProbe};
use crate::llvm::{LlvmTool, Origin, Probe, Tool};
use crate::msvc::{MsvcToolset, VsInstallation};
use crate::prepare::Detected;
use cuno_core::paths;

use crate::{HostOs, Target, TargetOs, ToolchainError, Version};

pub use crate::compiler::CompilerKind;

/// Where the choice of compiler came from, highest precedence first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// `--compiler`.
    CommandLine,
    /// `CUNO_COMPILER`.
    Environment,
    /// The project's `.cuno/config.toml`.
    ProjectConfig,
    /// `[toolchain] compiler` in `Cuno.toml`.
    Manifest,
    /// `[workspace.toolchain] compiler` in the workspace's `Cuno.toml`.
    Workspace,
    /// `[toolchain] compiler` in the base.
    Base,
    /// The user-level `config.toml`.
    UserConfig,
    /// Nothing asked: the platform's default.
    Automatic,
}

impl fmt::Display for Source {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Source::CommandLine => "--compiler",
            Source::Environment => "CUNO_COMPILER",
            Source::ProjectConfig => "compiler in .cuno/config.toml",
            Source::Manifest => "[toolchain] compiler in Cuno.toml",
            Source::Workspace => "[workspace.toolchain] compiler in the workspace's Cuno.toml",
            Source::Base => "[toolchain] compiler in the base",
            Source::UserConfig => "compiler in the user-level config.toml",
            Source::Automatic => "automatic selection",
        })
    }
}

/// The compiler names each layer gives, as read by whoever reads them.
#[derive(Clone, Debug, Default)]
pub struct Choices {
    /// `--compiler`.
    pub cli: Option<String>,
    /// `CUNO_COMPILER`.
    pub env: Option<String>,
    /// The project's layers; `None` outside a project, where they do not
    /// exist (`toolchain.md`, "Selection").
    pub project: Option<ProjectChoices>,
    /// The user-level `config.toml`.
    pub user: Option<String>,
}

/// The compiler names a project's own layers give.
#[derive(Clone, Debug, Default)]
pub struct ProjectChoices {
    /// `.cuno/config.toml`.
    pub config: Option<String>,
    /// `[toolchain] compiler` in `Cuno.toml`.
    pub manifest: Option<String>,
    /// `[workspace.toolchain] compiler` in the workspace's `Cuno.toml`, for
    /// a member or at its root (`docs/en/specs/manifest.md`, "Inherited
    /// settings").
    pub workspace: Option<String>,
    /// `[toolchain] compiler` in the base the project or its workspace
    /// names (`docs/en/specs/manifest.md`, "Shared base (`[base]`)").
    pub base: Option<String>,
    /// The base's file, as messages show it: named when its compiler is
    /// refused.
    pub base_file: Option<PathBuf>,
}

impl Choices {
    /// The compiler asked for and where the request came from: the
    /// highest-precedence name given, else the platform's default: MSVC on
    /// Windows, GCC on Linux (`docs/en/specs/toolchain.md`, "Selection").
    /// An unknown or unsupported name is an error naming where it was
    /// given. A name of a compiler that cannot build here (`msvc` on Linux)
    /// is answered, not refused: it is refused when selected ([`copy_of`]),
    /// so that `cuno new` and `cuno toolchain default` can write it
    /// (`toolchain.md`, "Linux (M8)").
    pub fn kind(&self, host: HostOs) -> Result<(CompilerKind, Source), ToolchainError> {
        match self.requested() {
            Some((name, source)) => {
                let kind =
                    CompilerKind::parse(name, source).map_err(|e| self.in_base(e, source))?;
                Ok((kind, source))
            }
            None => match host {
                HostOs::Windows => Ok((CompilerKind::Msvc, Source::Automatic)),
                HostOs::Linux => Ok((CompilerKind::Gcc, Source::Automatic)),
                HostOs::Macos => Ok((CompilerKind::AppleClang, Source::Automatic)),
                HostOs::Other(_) => Err(ToolchainError::UnsupportedCompiler {
                    name: "gcc".to_owned(),
                    source: Source::Automatic.to_string(),
                }),
            },
        }
    }

    /// `error`, about a name `source` gave, naming the base's file when
    /// the base gave it, so the user can find it.
    fn in_base(&self, error: ToolchainError, source: Source) -> ToolchainError {
        let file = (self.project.as_ref()).and_then(|p| p.base_file.as_ref());
        let (Source::Base, Some(file)) = (source, file) else {
            return error;
        };
        let named = format!("{source} {}", file.display());
        match error {
            ToolchainError::UnknownCompiler { name, .. } => ToolchainError::UnknownCompiler {
                name,
                source: named,
            },
            ToolchainError::UnsupportedCompiler { name, .. } => {
                ToolchainError::UnsupportedCompiler {
                    name,
                    source: named,
                }
            }
            other => other,
        }
    }

    /// The highest-precedence name given, and where it came from.
    fn requested(&self) -> Option<(&str, Source)> {
        let project = self.project.as_ref();
        [
            (self.cli.as_deref(), Source::CommandLine),
            (self.env.as_deref(), Source::Environment),
            (
                project.and_then(|p| p.config.as_deref()),
                Source::ProjectConfig,
            ),
            (
                project.and_then(|p| p.manifest.as_deref()),
                Source::Manifest,
            ),
            (
                project.and_then(|p| p.workspace.as_deref()),
                Source::Workspace,
            ),
            (project.and_then(|p| p.base.as_deref()), Source::Base),
            (self.user.as_deref(), Source::UserConfig),
        ]
        .into_iter()
        .find_map(|(name, source)| Some((name?, source)))
    }
}

/// A `[toolchain.version]` value: comma-separated `>=`, `>`, `<=`, `<` or `=`
/// conditions, each compared only up to the components it writes
/// (`manifest.md`, "`[toolchain.version]`").
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VersionReq {
    text: String,
    conditions: Vec<(Op, Vec<u32>)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Op {
    Ge,
    Gt,
    Le,
    Lt,
    Eq,
}

impl VersionReq {
    /// Parses a requirement for `compiler`, such as `">=17, <19"`.
    pub fn parse(compiler: &str, text: &str) -> Result<VersionReq, ToolchainError> {
        let invalid = || ToolchainError::InvalidVersionRequirement {
            compiler: compiler.to_owned(),
            text: text.to_owned(),
        };
        let conditions = text
            .split(',')
            .map(|condition| {
                let condition = condition.trim();
                let (op, rest) = [
                    (">=", Op::Ge),
                    ("<=", Op::Le),
                    (">", Op::Gt),
                    ("<", Op::Lt),
                    ("=", Op::Eq),
                ]
                .into_iter()
                .find_map(|(s, op)| Some((op, condition.strip_prefix(s)?)))
                .ok_or_else(invalid)?;
                let parts: Vec<u32> = rest
                    .trim()
                    .split('.')
                    .map(|part| part.parse().map_err(|_| invalid()))
                    .collect::<Result<_, _>>()?;
                if parts.len() > 3 {
                    return Err(invalid());
                }
                Ok((op, parts))
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(VersionReq {
            text: text.to_owned(),
            conditions,
        })
    }

    /// Whether `version` satisfies every condition.
    pub fn matches(&self, version: &Version) -> bool {
        let full = [version.major, version.minor, version.patch];
        self.conditions.iter().all(|(op, parts)| {
            let ordering = full[..parts.len()].cmp(parts);
            match op {
                Op::Ge => ordering.is_ge(),
                Op::Gt => ordering.is_gt(),
                Op::Le => ordering.is_le(),
                Op::Lt => ordering.is_lt(),
                Op::Eq => ordering.is_eq(),
            }
        })
    }
}

impl fmt::Display for VersionReq {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

/// `[toolchain.version]`, for the compilers cuno can build with.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Constraints {
    /// `msvc`.
    pub msvc: Option<VersionReq>,
    /// `clang`.
    pub clang: Option<VersionReq>,
    /// `clang-cl`.
    pub clang_cl: Option<VersionReq>,
    /// `gcc`.
    pub gcc: Option<VersionReq>,
    /// `apple-clang`, in Apple's numbers.
    pub apple_clang: Option<VersionReq>,
}

impl Constraints {
    /// The constraint written for `kind`, to set: every kind has one, so a
    /// new kind must say where its constraint lives.
    pub fn slot(&mut self, kind: CompilerKind) -> &mut Option<VersionReq> {
        match kind {
            CompilerKind::Msvc => &mut self.msvc,
            CompilerKind::Clang => &mut self.clang,
            CompilerKind::ClangCl => &mut self.clang_cl,
            CompilerKind::Gcc => &mut self.gcc,
            CompilerKind::AppleClang => &mut self.apple_clang,
        }
    }

    /// The constraint written for `kind`, if any.
    pub fn of(&self, kind: CompilerKind) -> Option<&VersionReq> {
        match kind {
            CompilerKind::Msvc => self.msvc.as_ref(),
            CompilerKind::Clang => self.clang.as_ref(),
            CompilerKind::ClangCl => self.clang_cl.as_ref(),
            CompilerKind::Gcc => self.gcc.as_ref(),
            CompilerKind::AppleClang => self.apple_clang.as_ref(),
        }
    }
}

/// What detection found.
#[derive(Clone, Copy, Debug)]
pub struct Found<'a> {
    /// Every Visual Studio installation.
    pub installs: &'a [VsInstallation],
    /// Every LLVM tool.
    pub llvm: &'a [LlvmTool],
    /// Every GCC, searched only when GCC is wanted (`toolchain.md`, "MinGW
    /// (GCC)"): empty otherwise.
    pub gcc: &'a [Gcc],
    /// `[toolchain.paths] msvc`: the only installation to use, when written.
    pub explicit_msvc: Option<&'a Path>,
}

/// The compiler to build with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Selected {
    /// Which compiler.
    pub kind: CompilerKind,
    /// Its executable.
    pub executable: PathBuf,
    /// Its version.
    pub version: Version,
    /// The MSVC toolset whose headers and libraries it uses (Windows).
    pub msvc: Option<MsvcToolset>,
    /// Where the choice came from.
    pub source: Source,
}

/// Chooses the compiler: the highest-precedence name given, else the
/// platform's default, then its newest installed copy that satisfies cuno's
/// minimum and `[toolchain.version]`, never a preview.
pub fn select(
    choices: &Choices,
    found: Found<'_>,
    constraints: &Constraints,
    host: HostOs,
) -> Result<Selected, ToolchainError> {
    let (kind, source) = choices.kind(host)?;
    // A compiler that builds with an MSVC toolset needs Visual Studio, even
    // a Clang, which borrows its toolset; one that does not, needs none
    // (`CompilerKind::uses_msvc_toolset`).
    let newest_toolset = if kind.uses_msvc_toolset(host) {
        let toolsets = usable_toolsets(found, host)?;
        first_newest(toolsets.iter().map(|t| (t, t.cl_version))).cloned()
    } else {
        None
    };
    let (executable, version, msvc) = copy_of(kind, found, constraints, host)?;
    Ok(Selected {
        kind,
        executable,
        version,
        // A Clang gets the newest toolset; MSVC is its own.
        msvc: msvc.or(newest_toolset),
        source,
    })
}

/// The copy of `kind` that selecting it would use, and its version (with
/// its own toolset for MSVC), or why there is none: the one written in
/// `[toolchain.paths]` when there is one, which must be usable, otherwise
/// the newest eligible copy; cuno's minimum and `constraints` apply either
/// way. The one answer `select` and `cuno doctor`'s `Info` lines share. A
/// Clang is answered without Visual Studio, which `select` requires
/// separately. A compiler that cannot build for the host's target (`msvc`
/// or `clang-cl` on Linux) is an error, never a reason to take another
/// (`docs/en/specs/toolchain.md`, "Linux (M8)").
pub fn copy_of(
    kind: CompilerKind,
    found: Found<'_>,
    constraints: &Constraints,
    host: HostOs,
) -> Result<(PathBuf, Version, Option<MsvcToolset>), ToolchainError> {
    // A host cuno cannot build on has no target to ask; what it can find
    // there is still listed (`cuno toolchain list`).
    if let Ok(target) = Target::native(host)
        && !kind.builds_for(target)
    {
        return Err(ToolchainError::NotAvailable {
            compiler: kind.name(),
            os: target.os(),
        });
    }
    let requirement = constraints.of(kind);
    let acceptable = |version: &Version| {
        *version >= kind.minimum() && requirement.is_none_or(|r| r.matches(version))
    };
    let mut requirements = vec![format!(">={} (cuno's minimum)", kind.minimum())];
    if let Some(r) = requirement {
        requirements.push(format!("{r} ([toolchain.version] {})", kind.name()));
    }

    let mut candidates: Vec<(PathBuf, Version, Option<MsvcToolset>)> = Vec::new();
    // Copies found but not eligible, with why, for the error.
    let mut excluded: Vec<String> = Vec::new();
    match kind {
        CompilerKind::Msvc => {
            if host != HostOs::Windows {
                return Err(ToolchainError::NoVisualStudio);
            }
            candidates.extend(
                usable_toolsets(found, host)?
                    .into_iter()
                    .map(|t| (t.cl(), t.cl_version, Some(t))),
            );
        }
        CompilerKind::Clang | CompilerKind::ClangCl | CompilerKind::AppleClang => {
            let tool = kind
                .llvm_tool()
                .expect("the LLVM family is found as an LLVM tool");
            let configured = found
                .llvm
                .iter()
                .any(|t| t.tool == tool && t.origin == Origin::Configured);
            if configured {
                // The configured copy is the only one used (`toolchain.md`,
                // "LLVM (clang / clang-cl / clang-format / clang-tidy)"): one
                // that cannot be used is an error, never a reason to take
                // another.
                let chosen = select_tool(tool, found.llvm, host)?;
                if !acceptable(&chosen.version) {
                    return Err(ToolchainError::ConfiguredToolUnusable {
                        setting: format!("[toolchain.paths] {}", tool.name()),
                        path: chosen.path,
                        why: format!(
                            "{} does not satisfy {}",
                            chosen.version,
                            requirements.join(" and ")
                        ),
                    });
                }
                return Ok((chosen.path, chosen.version, None));
            }
            for t in found.llvm.iter().filter(|t| t.tool == tool) {
                match release_for(t, host) {
                    Ok(version) => candidates.push((t.path.clone(), version, None)),
                    Err(why) => excluded.push(format!("{} ({why})", t.path.display())),
                }
            }
        }
        CompilerKind::Gcc => {
            // Selection is asked on the host, which today builds for
            // itself; a GCC is judged by whether it builds for that
            // target, until a target can be named apart from the host
            // (`--target`, `[target.<target>]`).
            let target = Target::native(host)?;
            // As for LLVM, a configured copy is the only one used.
            if let Some(g) = found.gcc.iter().find(|g| g.origin == GccOrigin::Configured) {
                let why = match gcc_release(g, target) {
                    Ok(version) if acceptable(&version) => {
                        return Ok((g.path.clone(), version, None));
                    }
                    Ok(version) => {
                        format!("{version} does not satisfy {}", requirements.join(" and "))
                    }
                    Err(why) => why,
                };
                return Err(ToolchainError::ConfiguredToolUnusable {
                    setting: "[toolchain.paths] gcc".to_owned(),
                    path: g.path.clone(),
                    why,
                });
            }
            for g in found.gcc {
                match gcc_release(g, target) {
                    Ok(version) => candidates.push((g.path.clone(), version, None)),
                    Err(why) => excluded.push(format!("{} ({why})", g.path.display())),
                }
            }
        }
    }
    if candidates.is_empty() {
        // GCC is Linux's default, so one missing there is most often met
        // by somebody who has not chosen it; a Clang that selecting it
        // would use is offered as the other way out (`toolchain.md`,
        // "Linux (M8)").
        let linux_gcc = kind == CompilerKind::Gcc
            && Target::native(host).is_ok_and(|t| t.os() == TargetOs::Linux);
        let instead = (linux_gcc && copy_of(CompilerKind::Clang, found, constraints, host).is_ok())
            .then_some(CompilerKind::Clang.name());
        return Err(if excluded.is_empty() {
            ToolchainError::CompilerNotFound {
                compiler: kind.name(),
                host,
                instead,
            }
        } else {
            ToolchainError::NoUsableCompiler {
                compiler: kind.name(),
                excluded,
                host,
                instead,
            }
        });
    }
    let best = first_newest(
        candidates
            .iter()
            .filter(|c| acceptable(&c.1))
            .map(|c| (c, c.1)),
    );
    match best.cloned() {
        Some(best) => Ok(best),
        None => Err(ToolchainError::NoMatchingVersion {
            compiler: kind.name(),
            requirements,
            found: candidates.iter().map(|c| c.1).collect(),
        }),
    }
}

/// The item with the highest version; among equals, the first, so that
/// search order decides and every compiler picks the same toolset.
fn first_newest<T>(items: impl Iterator<Item = (T, Version)>) -> Option<T> {
    let mut best: Option<(T, Version)> = None;
    for (item, version) in items {
        if best.as_ref().is_none_or(|(_, b)| version > *b) {
            best = Some((item, version));
        }
    }
    best.map(|(item, _)| item)
}

/// The toolsets of the complete, non-preview installations (only the one in
/// `[toolchain.paths] msvc`, when written).
fn usable_toolsets(found: Found<'_>, host: HostOs) -> Result<Vec<MsvcToolset>, ToolchainError> {
    let installs: Vec<&VsInstallation> = found
        .installs
        .iter()
        .filter(|i| i.complete && !i.prerelease)
        .filter(|i| {
            found
                .explicit_msvc
                .is_none_or(|dir| paths::same(dir, &i.path, host.name_case()))
        })
        .collect();
    if installs.is_empty() {
        return Err(match found.explicit_msvc {
            Some(dir) => ToolchainError::VisualStudioNotAt {
                path: dir.to_owned(),
            },
            None => ToolchainError::NoVisualStudio,
        });
    }
    Ok(installs
        .into_iter()
        .flat_map(|i| i.toolsets.iter().cloned())
        .collect())
}

/// The version of a tool that ran and is a release, or why it is not one.
fn release(tool: &LlvmTool) -> Result<Version, String> {
    match &tool.probe {
        Probe::Failed => Err("it did not run".to_owned()),
        Probe::NoVersion => Err("it printed no version".to_owned()),
        Probe::Ran {
            version,
            prerelease: true,
            ..
        } => Err(format!("{version} is a preview")),
        Probe::Ran { version, .. } => Ok(*version),
    }
}

/// The version of a tool that ran, is a release, and whose default target
/// is the one it builds for on `host`, or why it is not eligible: on
/// Windows MSVC's (a MinGW Clang cannot be linked with MSVC;
/// `toolchain.md`, "LLVM (clang / clang-cl / clang-format / clang-tidy)"),
/// on Linux x86_64 Linux with glibc as for GCC, since cuno passes no
/// `--target` there and a Clang defaulting to another system would build
/// for it (`toolchain.md`, "Linux (M8)"). A host cuno cannot build on has
/// no target to hold it to; what is found there is still listed.
fn release_for(tool: &LlvmTool, host: HostOs) -> Result<Version, String> {
    let version = release(tool)?;
    // Apple Clang and LLVM's Clang are both `clang` on macOS, and are two
    // compilers (`docs/en/specs/toolchain.md`, "macOS (M8)").
    let apple = matches!(tool.probe, Probe::Ran { apple: true, .. });
    match (tool.tool, apple) {
        (Tool::Clang, true) => {
            return Err("it is Apple Clang, which is apple-clang".to_owned());
        }
        (Tool::AppleClang, false) => return Err("it is not Apple Clang".to_owned()),
        (Tool::Clang | Tool::AppleClang, _)
        | (Tool::ClangCl | Tool::ClangFormat | Tool::ClangTidy, _) => {}
    }
    let Ok(target) = Target::native(host) else {
        return Ok(version);
    };
    let reported = match &tool.probe {
        Probe::Ran { target, .. } => target.as_deref(),
        _ => None,
    };
    let Some(t) = reported else {
        return Err("it reports no target".to_owned());
    };
    match target.os() {
        TargetOs::Windows if !t.ends_with("-windows-msvc") => {
            Err(format!("it targets {t}, not MSVC"))
        }
        TargetOs::Linux if !is_x86_64_linux_gnu(t) => {
            Err(format!("it targets {t}, not x86_64-linux-gnu"))
        }
        TargetOs::Macos if !is_arm64_macos(t) => {
            Err(format!("it targets {t}, not arm64-apple-darwin"))
        }
        TargetOs::Windows | TargetOs::Linux | TargetOs::Macos => Ok(version),
    }
}

/// Whether a compiler's default target is x86_64 Linux with glibc, however
/// the distribution spells it: Debian's `x86_64-linux-gnu`, GCC's and
/// Clang's own `x86_64-pc-linux-gnu` and `x86_64-unknown-linux-gnu`,
/// Fedora's `x86_64-redhat-linux` (`docs/en/specs/toolchain.md`, "Linux
/// (M8)").
fn is_x86_64_linux_gnu(target: &str) -> bool {
    target.starts_with("x86_64-") && (target.ends_with("-linux-gnu") || target.ends_with("-linux"))
}

/// Whether a Clang's default target is arm64 macOS, as Apple's and
/// Homebrew's spell it: `arm64-apple-darwin24.1.0`, `arm64-apple-macosx15.0.0`
/// (`docs/en/specs/toolchain.md`, "macOS (M8)").
fn is_arm64_macos(target: &str) -> bool {
    target.starts_with("arm64-apple-darwin") || target.starts_with("arm64-apple-macosx")
}

/// The version of a GCC that ran, is a release and builds for `target`, or
/// why it is not eligible (`docs/en/specs/toolchain.md`, "MinGW (GCC)",
/// and "Linux (M8)" for which `-dumpmachine` values count): on Windows one
/// targeting `x86_64-w64-mingw32` and linking UCRT; on Linux one whose
/// `-dumpmachine` is x86_64 Linux with glibc (`x86_64-linux-gnu`, or with
/// a vendor, `x86_64-pc-linux-gnu`).
fn gcc_release(gcc: &Gcc, target: Target) -> Result<Version, String> {
    match &gcc.probe {
        GccProbe::Failed => Err("it did not run".to_owned()),
        GccProbe::NoVersion => Err("it printed no version".to_owned()),
        GccProbe::Clang => Err("it is clang, not gcc".to_owned()),
        GccProbe::Ran {
            version,
            prerelease,
            target: machine,
            ucrt,
        } => {
            if *prerelease {
                return Err(format!("{version} is a preview"));
            }
            let Some(machine) = machine.as_deref() else {
                return Err("it reports no target".to_owned());
            };
            match target.os() {
                TargetOs::Windows => {
                    let mingw = crate::triple(target, CompilerKind::Gcc)
                        .expect("GCC is told a triple on Windows");
                    if machine != mingw {
                        return Err(format!("it targets {machine}, not {mingw}"));
                    }
                    if !ucrt {
                        return Err("its C runtime is MSVCRT, not UCRT".to_owned());
                    }
                }
                TargetOs::Linux => {
                    if !is_x86_64_linux_gnu(machine) {
                        return Err(format!("it targets {machine}, not x86_64-linux-gnu"));
                    }
                }
                // GCC is not available on macOS: refused before it is
                // looked at (`CompilerKind::builds_for`).
                TargetOs::Macos => {
                    return Err(format!(
                        "it targets {machine}; gcc is not available on macOS"
                    ));
                }
            }
            Ok(*version)
        }
    }
}

/// A clang-format or clang-tidy to use.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LlvmChoice {
    /// The executable.
    pub path: PathBuf,
    /// Its version.
    pub version: Version,
}

/// The oldest clang-format and clang-tidy cuno supports
/// (`docs/en/specs/dev-tools.md`, "Tool versions").
pub const TOOL_MINIMUM: Version = Version {
    major: 17,
    minor: 0,
    patch: 0,
};

/// The copy of `tool` to use among those detected (`toolchain.md`, "LLVM (clang
/// / clang-cl / clang-format / clang-tidy)"): the one written in
/// `[toolchain.paths]` when there is one, which must be eligible, or else the
/// newest eligible copy; among equals, the first in search order. Eligible is a
/// release that ran, and for clang and clang-cl one defaulting to the target
/// cuno builds for on the host (`release_for`); clang-format and clang-tidy
/// have no target to check (clang-tidy prints none), and must be at least
/// [`TOOL_MINIMUM`]; the compilers' minimum and `[toolchain.version]` are the
/// compiler selection's.
pub fn select_tool(
    tool: Tool,
    llvm: &[LlvmTool],
    host: HostOs,
) -> Result<LlvmChoice, ToolchainError> {
    let eligible = |t: &LlvmTool| match tool {
        Tool::Clang | Tool::ClangCl | Tool::AppleClang => release_for(t, host),
        // 17 at least, so formatting and analysis do not change from one
        // machine to another (`dev-tools.md`, "Tool versions").
        Tool::ClangFormat | Tool::ClangTidy => release(t).and_then(|version| {
            if version >= TOOL_MINIMUM {
                Ok(version)
            } else {
                Err(format!(
                    "{version} does not satisfy >={TOOL_MINIMUM} (cuno's minimum)"
                ))
            }
        }),
    };
    let copies = || llvm.iter().filter(|t| t.tool == tool);
    if let Some(configured) = copies().find(|t| t.origin == Origin::Configured) {
        return match eligible(configured) {
            Ok(version) => Ok(LlvmChoice {
                path: configured.path.clone(),
                version,
            }),
            Err(why) => Err(ToolchainError::ConfiguredToolUnusable {
                setting: format!("[toolchain.paths] {}", tool.name()),
                path: configured.path.clone(),
                why,
            }),
        };
    }
    let mut excluded = Vec::new();
    let mut candidates = Vec::new();
    for t in copies() {
        match eligible(t) {
            Ok(version) => candidates.push((
                LlvmChoice {
                    path: t.path.clone(),
                    version,
                },
                version,
            )),
            Err(why) => excluded.push(format!("{} ({why})", t.path.display())),
        }
    }
    match first_newest(candidates.into_iter()) {
        Some(best) => Ok(best),
        None if excluded.is_empty() => Err(ToolchainError::CompilerNotFound {
            compiler: tool.name(),
            host,
            instead: None,
        }),
        None => Err(ToolchainError::NoUsableCompiler {
            compiler: tool.name(),
            excluded,
            host,
            instead: None,
        }),
    }
}

/// Whether a compiler can be selected here, and if not, why.
#[derive(Debug)]
pub enum Availability {
    /// Selecting it would use this copy, of this version.
    Selectable {
        /// The copy's executable.
        path: PathBuf,
        /// Its version.
        version: Version,
    },
    /// No copy was found: none installed, or no Visual Studio for cl.
    NotFound,
    /// Copies were found and none can be used, for this reason (too old, a
    /// preview, another target).
    Unusable(ToolchainError),
    /// The copy written in `[toolchain.paths]` (or the Visual Studio in
    /// `[toolchain.paths] msvc`) cannot be used. Unlike [`Self::Unusable`],
    /// this is the user's own setting that is wrong, which is a problem
    /// even for a compiler not in use (`docs/en/specs/commands.md`, "`cuno
    /// doctor`").
    ConfiguredUnusable(ToolchainError),
}

/// Each compiler `detected` looked for, except `except`, with whether
/// selecting it would succeed. Each is judged as [`copy_of`] judges it.
/// Only cuno's minimum applies, since `[toolchain.version]` constrains the
/// compiler in use and not the others. When `vs_reported`, selection has
/// already reported the Visual Studio in `[toolchain.paths] msvc` as
/// unusable, and cl is left out rather than reported again.
pub fn survey(
    detected: &Detected,
    found: Found<'_>,
    except: Option<CompilerKind>,
    vs_reported: bool,
    host: HostOs,
) -> Vec<(CompilerKind, Availability)> {
    CompilerKind::ALL
        .into_iter()
        .filter(|&kind| Some(kind) != except && detected.looked_for(kind))
        .filter_map(|kind| {
            let availability = match copy_of(kind, found, &Constraints::default(), host) {
                Ok((path, version, _)) => Availability::Selectable { path, version },
                Err(ToolchainError::VisualStudioNotAt { .. }) if vs_reported => return None,
                // Both name a setting the user wrote.
                Err(
                    error @ (ToolchainError::ConfiguredToolUnusable { .. }
                    | ToolchainError::VisualStudioNotAt { .. }),
                ) => Availability::ConfiguredUnusable(error),
                // cl is found through Visual Studio: none installed is cl
                // not found.
                Err(ToolchainError::CompilerNotFound { .. } | ToolchainError::NoVisualStudio) => {
                    Availability::NotFound
                }
                Err(error) => Availability::Unusable(error),
            };
            Some((kind, availability))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llvm::Origin;

    fn v(major: u32, minor: u32, patch: u32) -> Version {
        Version {
            major,
            minor,
            patch,
        }
    }

    fn install(path: &str, toolsets: &[Version]) -> VsInstallation {
        VsInstallation {
            path: path.into(),
            prerelease: false,
            complete: true,
            toolsets: toolsets
                .iter()
                .map(|v| MsvcToolset {
                    dir: Path::new(path).join(format!("VC/Tools/MSVC/{v}")),
                    cl_version: *v,
                })
                .collect(),
            unusable_toolsets: Vec::new(),
            default_toolset: None,
        }
    }

    fn tool(tool: Tool, path: &str, probe: Probe) -> LlvmTool {
        LlvmTool {
            tool,
            path: path.into(),
            probe,
            origin: Origin::Path,
        }
    }

    fn ran(version: Version, prerelease: bool, target: Option<&str>) -> Probe {
        Probe::Ran {
            version,
            prerelease,
            target: target.map(Into::into),
            apple: false,
        }
    }

    fn clang(kind: Tool, path: &str, version: Version) -> LlvmTool {
        tool(kind, path, ran(version, false, Some(MSVC_TARGET)))
    }

    const MSVC_TARGET: &str = "x86_64-pc-windows-msvc";

    fn found<'a>(installs: &'a [VsInstallation], llvm: &'a [LlvmTool]) -> Found<'a> {
        Found {
            installs,
            llvm,
            gcc: &[],
            explicit_msvc: None,
        }
    }

    fn asking(name: &str) -> Choices {
        Choices {
            cli: Some(name.to_owned()),
            ..Default::default()
        }
    }

    fn pick(
        choices: &Choices,
        found: Found<'_>,
        constraints: &Constraints,
    ) -> Result<Selected, ToolchainError> {
        select(choices, found, constraints, HostOs::Windows)
    }

    /// Mutation: swap any two levels of the precedence; this test fails.
    #[test]
    fn each_level_beats_every_level_below_it() {
        let installs = [install("VS", &[v(19, 52, 1)])];
        let llvm = [
            clang(Tool::Clang, "clang", v(22, 1, 8)),
            clang(Tool::ClangCl, "clang-cl", v(22, 1, 8)),
        ];
        // Each level names a different compiler than the level below it;
        // whichever wins tells which level won.
        let levels = [
            "clang", "clang-cl", "msvc", "clang", "msvc", "clang", "clang-cl",
        ];
        let sources = [
            Source::CommandLine,
            Source::Environment,
            Source::ProjectConfig,
            Source::Manifest,
            Source::Workspace,
            Source::Base,
            Source::UserConfig,
        ];
        for top in 0..=levels.len() {
            let given = |i: usize| (i >= top).then(|| levels[i].to_owned());
            let choices = Choices {
                cli: given(0),
                env: given(1),
                project: Some(ProjectChoices {
                    config: given(2),
                    manifest: given(3),
                    workspace: given(4),
                    base: given(5),
                    base_file: None,
                }),
                user: given(6),
            };
            let selected =
                pick(&choices, found(&installs, &llvm), &Constraints::default()).unwrap();
            if top < levels.len() {
                assert_eq!(selected.source, sources[top]);
                assert_eq!(selected.kind.name(), levels[top]);
                assert_eq!(
                    selected.executable.file_name().unwrap(),
                    if levels[top] == "msvc" {
                        "cl.exe"
                    } else {
                        levels[top]
                    }
                );
            } else {
                assert_eq!(selected.source, Source::Automatic);
                assert_eq!(selected.kind, CompilerKind::Msvc);
            }
        }
    }

    /// Outside a project the project's layers cannot be given (`Choices`
    /// has no place for them), so the user-level choice comes right after
    /// `CUNO_COMPILER`.
    ///
    /// Mutation: drop the user-level layer; this test fails.
    #[test]
    fn outside_a_project_the_user_config_is_next_after_the_environment() {
        let installs = [install("VS", &[v(19, 52, 1)])];
        let llvm = [clang(Tool::Clang, "clang", v(22, 1, 8))];
        let choices = Choices {
            user: Some("clang".to_owned()),
            ..Default::default()
        };
        let selected = pick(&choices, found(&installs, &llvm), &Constraints::default()).unwrap();
        assert_eq!(
            (selected.kind, selected.source),
            (CompilerKind::Clang, Source::UserConfig)
        );
    }

    /// Mutation: change what any source is called, or fall back to
    /// automatic selection for `gcc`, `safec` or an unknown name, or report
    /// another source than the one that named it; this test fails.
    #[test]
    fn unsupported_and_unknown_names_are_errors_naming_their_source() {
        let installs = [install("VS", &[v(19, 52, 1)])];
        let names = [
            (Source::CommandLine, "--compiler"),
            (Source::Environment, "CUNO_COMPILER"),
            (Source::ProjectConfig, "compiler in .cuno/config.toml"),
            (Source::Manifest, "[toolchain] compiler in Cuno.toml"),
            (
                Source::Workspace,
                "[workspace.toolchain] compiler in the workspace's Cuno.toml",
            ),
            (Source::Base, "[toolchain] compiler in the base"),
            (Source::UserConfig, "compiler in the user-level config.toml"),
            (Source::Automatic, "automatic selection"),
        ];
        for (source, text) in names {
            assert_eq!(source.to_string(), text);
        }
        for (choices, text) in [
            (asking("safec"), "--compiler"),
            (
                Choices {
                    env: Some("safec".into()),
                    ..Default::default()
                },
                "CUNO_COMPILER",
            ),
            (
                Choices {
                    project: Some(ProjectChoices {
                        config: None,
                        manifest: Some("nope".into()),
                        workspace: None,
                        base: None,
                        base_file: None,
                    }),
                    ..Default::default()
                },
                "[toolchain] compiler in Cuno.toml",
            ),
            (
                Choices {
                    project: Some(ProjectChoices {
                        config: None,
                        manifest: None,
                        workspace: Some("nope".into()),
                        base: None,
                        base_file: None,
                    }),
                    ..Default::default()
                },
                "[workspace.toolchain] compiler in the workspace's Cuno.toml",
            ),
            (
                Choices {
                    project: Some(ProjectChoices {
                        config: None,
                        manifest: None,
                        workspace: None,
                        base: Some("nope".into()),
                        base_file: None,
                    }),
                    ..Default::default()
                },
                "[toolchain] compiler in the base",
            ),
        ] {
            let err = pick(&choices, found(&installs, &[]), &Constraints::default()).unwrap_err();
            match &err {
                ToolchainError::UnsupportedCompiler { source, .. }
                | ToolchainError::UnknownCompiler { source, .. } => assert_eq!(source, text),
                _ => panic!("{err:?}"),
            }
            // The names given here are `safec` for the levels above the
            // project's files, `nope` in them.
            assert_eq!(
                matches!(err, ToolchainError::UnknownCompiler { .. }),
                text.contains("Cuno.toml") || text.ends_with("the base")
            );
        }
    }

    /// A compiler a base names that cuno does not know is refused naming
    /// the base's file, so it can be found (`docs/en/specs/manifest.md`,
    /// "Shared base (`[base]`)").
    ///
    /// Mutation: name the base without its file; this test fails.
    #[test]
    fn a_base_s_unknown_compiler_names_its_file() {
        let installs = [install("VS", &[v(19, 52, 1)])];
        let choices = Choices {
            project: Some(ProjectChoices {
                config: None,
                manifest: None,
                workspace: None,
                base: Some("nope".into()),
                base_file: Some(PathBuf::from("company/cuno-base.toml")),
            }),
            ..Default::default()
        };
        let err = pick(&choices, found(&installs, &[]), &Constraints::default()).unwrap_err();
        let ToolchainError::UnknownCompiler { source, .. } = err else {
            panic!("{err:?}")
        };
        assert_eq!(
            source,
            format!(
                "[toolchain] compiler in the base {}",
                Path::new("company/cuno-base.toml").display()
            )
        );
        // One cuno cannot build with yet is named the same way.
        let mut unsupported = choices.clone();
        if let Some(p) = unsupported.project.as_mut() {
            p.base = Some("safec".into());
        }
        let err = pick(&unsupported, found(&installs, &[]), &Constraints::default()).unwrap_err();
        let ToolchainError::UnsupportedCompiler { source, .. } = err else {
            panic!("{err:?}")
        };
        assert!(source.ends_with("cuno-base.toml"), "{source}");
    }

    /// Mutation: include previews or incomplete installations, take the
    /// oldest, or ignore the upper bound; this test fails.
    #[test]
    fn the_newest_satisfying_release_is_chosen() {
        let mut preview = install("Preview", &[v(19, 44, 1)]);
        preview.prerelease = true;
        let mut incomplete = install("Incomplete", &[v(19, 45, 1)]);
        incomplete.complete = false;
        let installs = [
            install("VS", &[v(19, 40, 1), v(19, 52, 1)]),
            preview,
            incomplete,
        ];
        let constraints = Constraints {
            msvc: Some(VersionReq::parse("msvc", ">=19.29, <19.50").unwrap()),
            ..Default::default()
        };
        let selected = pick(&Choices::default(), found(&installs, &[]), &constraints).unwrap();
        assert_eq!(selected.version, v(19, 40, 1));
        let selected = pick(
            &Choices::default(),
            found(&installs[1..], &[]),
            &Constraints::default(),
        );
        assert!(
            matches!(selected, Err(ToolchainError::NoVisualStudio)),
            "{selected:?}"
        );
    }

    /// Mutation: accept a preview, a MinGW Clang or one that reports no
    /// target, take the last of equal versions, or give Clang another
    /// toolset than MSVC would use; this test fails.
    #[test]
    fn only_msvc_targeting_clang_releases_are_eligible() {
        let installs = [install("A", &[v(19, 52, 1)]), install("B", &[v(19, 52, 1)])];
        let llvm = [
            clang(Tool::Clang, "old", v(18, 1, 0)),
            tool(Tool::Clang, "rc", ran(v(23, 0, 0), true, Some(MSVC_TARGET))),
            tool(
                Tool::Clang,
                "mingw",
                ran(v(22, 5, 0), false, Some("x86_64-w64-windows-gnu")),
            ),
            tool(Tool::Clang, "untargeted", ran(v(22, 4, 0), false, None)),
            clang(Tool::Clang, "new", v(22, 1, 8)),
            clang(Tool::Clang, "same", v(22, 1, 8)),
        ];
        let selected = pick(
            &asking("clang"),
            found(&installs, &llvm),
            &Constraints::default(),
        )
        .unwrap();
        assert_eq!(selected.executable, PathBuf::from("new"));
        let msvc = pick(
            &asking("msvc"),
            found(&installs, &llvm),
            &Constraints::default(),
        )
        .unwrap();
        assert_eq!(selected.msvc, msvc.msvc);
        assert!(msvc.msvc.unwrap().dir.starts_with("A"));
    }

    /// Mutation: report "not found" when copies were found but none is
    /// eligible, or drop why each was left out; this test fails.
    #[test]
    fn ineligible_copies_are_named_with_why() {
        let installs = [install("VS", &[v(19, 52, 1)])];
        let llvm = [
            tool(Tool::Clang, "rc", ran(v(23, 0, 0), true, Some(MSVC_TARGET))),
            tool(
                Tool::Clang,
                "mingw",
                ran(v(22, 5, 0), false, Some("x86_64-w64-windows-gnu")),
            ),
            tool(Tool::Clang, "untargeted", ran(v(22, 4, 0), false, None)),
            tool(Tool::Clang, "broken", Probe::Failed),
            tool(Tool::Clang, "silent", Probe::NoVersion),
        ];
        let err = pick(
            &asking("clang"),
            found(&installs, &llvm),
            &Constraints::default(),
        )
        .unwrap_err();
        let ToolchainError::NoUsableCompiler { excluded, .. } = &err else {
            panic!("{err:?}");
        };
        assert_eq!(
            *excluded,
            [
                "rc (23.0.0 is a preview)",
                "mingw (it targets x86_64-w64-windows-gnu, not MSVC)",
                "untargeted (it reports no target)",
                "broken (it did not run)",
                "silent (it printed no version)",
            ]
        );
        let err = pick(
            &asking("clang"),
            found(&installs, &[]),
            &Constraints::default(),
        )
        .unwrap_err();
        assert!(
            matches!(
                err,
                ToolchainError::CompilerNotFound {
                    compiler: "clang",
                    ..
                }
            ),
            "{err:?}"
        );
    }

    /// Mutation: change or drop any compiler's minimum, accept below it, or
    /// reject the minimum itself; this test fails.
    #[test]
    fn each_compiler_starts_at_its_minimum() {
        for (kind, below, at) in [
            ("msvc", v(19, 28, 99), v(19, 29, 0)),
            ("clang", v(16, 9, 9), v(17, 0, 0)),
            ("clang-cl", v(16, 9, 9), v(17, 0, 0)),
        ] {
            for (version, ok) in [(below, false), (at, true)] {
                let installs = [install(
                    "VS",
                    &[if kind == "msvc" {
                        version
                    } else {
                        v(19, 52, 1)
                    }],
                )];
                let llvm = [
                    clang(Tool::Clang, "clang", version),
                    clang(Tool::ClangCl, "clang-cl", version),
                ];
                let result = pick(
                    &asking(kind),
                    found(&installs, &llvm),
                    &Constraints::default(),
                );
                match result {
                    Ok(_) => assert!(ok, "{kind} {version} accepted"),
                    Err(ToolchainError::NoMatchingVersion { found, .. }) => {
                        assert!(!ok, "{kind} {version} rejected");
                        assert_eq!(found, [version]);
                    }
                    Err(e) => panic!("{kind} {version}: {e:?}"),
                }
            }
        }
    }

    /// Mutation: apply one compiler's `[toolchain.version]` to another, or
    /// leave the user's requirement out of the error; this test fails.
    #[test]
    fn each_requirement_is_its_own_compilers() {
        let installs = [install("VS", &[v(19, 52, 1)])];
        let llvm = [
            clang(Tool::Clang, "clang-old", v(18, 1, 0)),
            clang(Tool::Clang, "clang-new", v(22, 1, 8)),
            clang(Tool::ClangCl, "cl-old", v(18, 1, 0)),
            clang(Tool::ClangCl, "cl-new", v(22, 1, 8)),
        ];
        let below_22 = || Some(VersionReq::parse("x", "<22").unwrap());
        for (kind, constraints) in [
            (
                "clang",
                Constraints {
                    clang: below_22(),
                    ..Default::default()
                },
            ),
            (
                "clang-cl",
                Constraints {
                    clang_cl: below_22(),
                    ..Default::default()
                },
            ),
            (
                "msvc",
                Constraints {
                    msvc: Some(VersionReq::parse("msvc", "<19.50").unwrap()),
                    ..Default::default()
                },
            ),
        ] {
            let constrained = pick(&asking(kind), found(&installs, &llvm), &constraints);
            let others: Vec<_> = ["clang", "clang-cl"]
                .into_iter()
                .filter(|other| *other != kind)
                .map(|other| pick(&asking(other), found(&installs, &llvm), &constraints).unwrap())
                .collect();
            for other in others {
                assert_eq!(other.version, v(22, 1, 8), "{kind} constrained {other:?}");
            }
            if kind == "msvc" {
                let err = constrained.unwrap_err();
                assert_eq!(
                    err.to_string(),
                    "no msvc found satisfies >=19.29.0 (cuno's minimum) and <19.50 ([toolchain.version] msvc); found 19.52.1"
                );
            } else {
                assert_eq!(constrained.unwrap().version, v(18, 1, 0), "{kind}");
            }
        }
    }

    /// Mutation: choose Clang without a Visual Studio, ignore
    /// `[toolchain.paths] msvc`, or compare it as written rather than as the
    /// same directory; this test fails.
    #[test]
    fn visual_studio_is_required_and_paths_msvc_limits_it() {
        let llvm = [clang(Tool::Clang, "clang", v(22, 1, 8))];
        let err = pick(&asking("clang"), found(&[], &llvm), &Constraints::default()).unwrap_err();
        assert!(matches!(err, ToolchainError::NoVisualStudio), "{err:?}");

        let root = tempfile::tempdir().unwrap();
        for dir in ["A", "B"] {
            std::fs::create_dir(root.path().join(dir)).unwrap();
        }
        let installs = [
            install(root.path().join("A").to_str().unwrap(), &[v(19, 52, 1)]),
            install(root.path().join("B").to_str().unwrap(), &[v(19, 40, 1)]),
        ];
        let with = |dir: &Path| {
            pick(
                &Choices::default(),
                Found {
                    installs: &installs,
                    llvm: &[],
                    gcc: &[],
                    explicit_msvc: Some(dir),
                },
                &Constraints::default(),
            )
        };
        let spelled_otherwise = root.path().join("A").join("..").join("B");
        assert_eq!(with(&spelled_otherwise).unwrap().version, v(19, 40, 1));
        let err = with(&root.path().join("C")).unwrap_err();
        assert!(
            matches!(err, ToolchainError::VisualStudioNotAt { .. }),
            "{err:?}"
        );
    }

    /// On Linux nothing asked is GCC, by automatic selection; on a host
    /// cuno cannot build on yet nothing asked is still an error.
    ///
    /// Mutation: give Linux another default, or give the other hosts GCC;
    /// this test fails.
    #[test]
    fn linux_selects_gcc_when_nothing_is_asked() {
        assert_eq!(
            Choices::default().kind(HostOs::Linux).unwrap(),
            (CompilerKind::Gcc, Source::Automatic)
        );
        let err = Choices::default().kind(HostOs::Other("macos")).unwrap_err();
        assert!(
            matches!(&err, ToolchainError::UnsupportedCompiler { source, .. } if source == "automatic selection"),
            "{err:?}"
        );
        // A name asked for is answered as given: `cuno new` writes it.
        assert_eq!(
            asking("msvc").kind(HostOs::Linux).unwrap(),
            (CompilerKind::Msvc, Source::CommandLine)
        );
    }

    /// On Linux GCC is selected without Visual Studio, Clang needs neither
    /// Visual Studio nor an MSVC target, and `msvc` or `clang-cl` asked
    /// for is an error naming it, though a copy of clang-cl is found and
    /// GCC is there to fall back to.
    ///
    /// Mutation: fall back to GCC (or any copy) for `msvc` or `clang-cl`,
    /// accept them on Linux, or require Visual Studio or an MSVC target for
    /// Clang; this test fails.
    #[test]
    fn linux_has_no_msvc_and_needs_no_visual_studio() {
        let gcc = [gcc(
            "/usr/bin/gcc",
            gcc_ran(v(13, 3, 0), "x86_64-linux-gnu", false),
            GccOrigin::Path,
        )];
        let llvm = [
            tool(
                Tool::Clang,
                "/usr/bin/clang",
                ran(v(18, 1, 3), false, Some("x86_64-pc-linux-gnu")),
            ),
            tool(
                Tool::ClangCl,
                "/usr/bin/clang-cl",
                ran(v(18, 1, 3), false, Some("x86_64-pc-windows-msvc")),
            ),
        ];
        let on_linux = |choices: &Choices| {
            select(
                choices,
                Found {
                    installs: &[],
                    llvm: &llvm,
                    gcc: &gcc,
                    explicit_msvc: None,
                },
                &Constraints::default(),
                HostOs::Linux,
            )
        };
        let selected = on_linux(&Choices::default()).unwrap();
        assert_eq!(
            (
                selected.kind,
                selected.executable,
                selected.msvc,
                selected.source
            ),
            (
                CompilerKind::Gcc,
                PathBuf::from("/usr/bin/gcc"),
                None,
                Source::Automatic
            )
        );
        let selected = on_linux(&asking("clang")).unwrap();
        assert_eq!(
            (selected.executable, selected.version, selected.msvc),
            (PathBuf::from("/usr/bin/clang"), v(18, 1, 3), None)
        );
        for name in ["msvc", "clang-cl"] {
            let err = on_linux(&asking(name)).unwrap_err();
            assert_eq!(
                err.to_string(),
                format!("`{name}` is not available on Linux")
            );
            assert_eq!(
                cuno_core::CunoError::help(&err).unwrap(),
                "use gcc or clang"
            );
        }
    }

    /// Mutation: compare every component instead of only those written, or
    /// treat `>` as `>=` or `=` as `>=`; this test fails.
    #[test]
    fn requirements_compare_only_the_components_written() {
        let req = |text| VersionReq::parse("msvc", text).unwrap();
        assert!(req("=19.40").matches(&v(19, 40, 33811)));
        assert!(!req("=19.40").matches(&v(19, 41, 0)));
        assert!(!req("=19.40").matches(&v(19, 39, 9)));
        assert!(req(">=17").matches(&v(17, 0, 6)));
        assert!(!req("<19").matches(&v(19, 1, 0)));
        assert!(!req(">19.40").matches(&v(19, 40, 9)));
        assert!(req(">19.40").matches(&v(19, 41, 0)));
        assert!(req("<= 19.40, >=19.29").matches(&v(19, 40, 99)));
        assert_eq!(req(">=17, <19").to_string(), ">=17, <19");
        for bad in ["19", "~19", ">=", ">=a.b", ">=1.2.3.4", ">=17,", ""] {
            assert!(
                matches!(
                    VersionReq::parse("msvc", bad),
                    Err(ToolchainError::InvalidVersionRequirement { .. })
                ),
                "{bad}"
            );
        }
    }

    /// MSVC keeps the toolset of the cl selected, even when
    /// `[toolchain.version]` leaves out a newer one; a Clang gets the newest.
    ///
    /// Mutation: give MSVC the newest toolset instead of its own, or a Clang
    /// none; this test fails.
    #[test]
    fn msvc_keeps_its_own_toolset_and_clang_gets_the_newest() {
        let installs = [install("VS", &[v(19, 44, 1), v(19, 52, 1)])];
        let llvm = [clang(Tool::Clang, "clang", v(22, 1, 8))];
        let older = Constraints {
            msvc: Some(VersionReq::parse("msvc", "<19.50").unwrap()),
            ..Default::default()
        };
        let msvc = pick(&asking("msvc"), found(&installs, &llvm), &older).unwrap();
        assert_eq!(msvc.version, v(19, 44, 1));
        let toolset = msvc.msvc.unwrap();
        assert_eq!(
            (toolset.cl_version, toolset.cl()),
            (v(19, 44, 1), msvc.executable)
        );

        let clang = pick(&asking("clang"), found(&installs, &llvm), &older).unwrap();
        assert_eq!(clang.msvc.unwrap().cl_version, v(19, 52, 1));
    }

    /// `copy_of` answers a Clang without Visual Studio (doctor's `Info`
    /// lines need it when Visual Studio is missing), holds every copy to
    /// cuno's minimum and to the constraints passed, and gives MSVC its own
    /// toolset; `Choices::kind` names the kind asked for even when its
    /// selection would fail.
    ///
    /// Mutation: require Visual Studio for a Clang in `copy_of`, drop cuno's
    /// minimum or the constraints, or make `kind` fail when selection would;
    /// this test fails.
    #[test]
    fn copy_of_is_the_answer_selection_and_doctor_share() {
        let none = Constraints::default();
        let llvm = [clang(Tool::Clang, "found", v(22, 1, 8))];
        let without_vs = found(&[], &llvm);
        assert_eq!(
            copy_of(CompilerKind::Clang, without_vs, &none, HostOs::Windows).unwrap(),
            (PathBuf::from("found"), v(22, 1, 8), None)
        );
        assert!(matches!(
            copy_of(CompilerKind::Msvc, without_vs, &none, HostOs::Windows),
            Err(ToolchainError::NoVisualStudio)
        ));

        let old = [clang(Tool::Clang, "old", v(16, 0, 6))];
        assert!(matches!(
            copy_of(
                CompilerKind::Clang,
                found(&[], &old),
                &none,
                HostOs::Windows
            ),
            Err(ToolchainError::NoMatchingVersion { .. })
        ));
        let required = Constraints {
            clang: Some(VersionReq::parse("clang", ">=30").unwrap()),
            ..Default::default()
        };
        assert!(matches!(
            copy_of(CompilerKind::Clang, without_vs, &required, HostOs::Windows),
            Err(ToolchainError::NoMatchingVersion { .. })
        ));

        let installs = [install("VS", &[v(19, 44, 1), v(19, 52, 1)])];
        let (cl, version, toolset) = copy_of(
            CompilerKind::Msvc,
            found(&installs, &[]),
            &none,
            HostOs::Windows,
        )
        .unwrap();
        assert_eq!(version, v(19, 52, 1));
        assert_eq!(toolset.unwrap().cl(), cl);

        // Asked for clang with no Visual Studio: selection fails, the kind
        // asked for is still clang.
        assert!(pick(&asking("clang"), without_vs, &none).is_err());
        assert_eq!(
            asking("clang").kind(HostOs::Windows).unwrap(),
            (CompilerKind::Clang, Source::CommandLine)
        );
        assert_eq!(
            Choices::default().kind(HostOs::Windows).unwrap(),
            (CompilerKind::Msvc, Source::Automatic)
        );
    }

    /// A configured clang or clang-cl is the only copy selection takes, with
    /// the MSVC toolset every Clang gets: an older one wins over a newer copy
    /// found, and one that cannot be used, or does not satisfy the version
    /// requirements, is an error naming its own setting rather than a reason
    /// to take another. A copy configured for the other driver plays no part.
    ///
    /// Mutation: let a newer copy found win over the configured one, fall
    /// back to another copy when the configured one is unusable, select it
    /// without a toolset, name another setting, or let a configured copy of
    /// the other driver count; this test fails.
    #[test]
    fn a_configured_compiler_is_the_only_one_selected() {
        let installs = [install("VS", &[v(19, 52, 1)])];
        let toolset = installs[0].toolsets[0].clone();
        let none = Constraints::default();
        for (kind, driver, other) in [
            (CompilerKind::Clang, Tool::Clang, Tool::ClangCl),
            (CompilerKind::ClangCl, Tool::ClangCl, Tool::Clang),
        ] {
            let name = kind.name();
            let mine = |probe| LlvmTool {
                origin: Origin::Configured,
                ..tool(driver, "mine", probe)
            };
            let newer = clang(driver, "found", v(22, 1, 8));
            let pick_with = |llvm: &[LlvmTool], constraints: &Constraints| {
                pick(&asking(name), found(&installs, llvm), constraints)
            };

            let older = [
                mine(ran(v(19, 1, 0), false, Some(MSVC_TARGET))),
                newer.clone(),
            ];
            let selected = pick_with(&older, &none).unwrap();
            assert_eq!(
                selected,
                Selected {
                    kind,
                    executable: "mine".into(),
                    version: v(19, 1, 0),
                    msvc: Some(toolset.clone()),
                    source: Source::CommandLine,
                }
            );

            // A broken copy configured for the other driver is not this
            // one's: the newest found is selected.
            let elsewhere = [
                LlvmTool {
                    origin: Origin::Configured,
                    ..tool(other, "theirs", Probe::Failed)
                },
                newer.clone(),
            ];
            assert_eq!(
                pick_with(&elsewhere, &none).unwrap().executable,
                PathBuf::from("found")
            );
            // ... and when the copy found fails the requirements, the error
            // is about it, not about the other driver's setting.
            let mut unmet = Constraints::default();
            let req = Some(VersionReq::parse(name, ">=30").unwrap());
            match kind {
                CompilerKind::Clang => unmet.clang = req,
                _ => unmet.clang_cl = req,
            }
            assert!(
                matches!(
                    pick_with(&elsewhere, &unmet),
                    Err(ToolchainError::NoMatchingVersion { .. })
                ),
                "{kind:?}"
            );

            let mut required = Constraints::default();
            let req = Some(VersionReq::parse(name, ">=20").unwrap());
            match kind {
                CompilerKind::Clang => required.clang = req,
                _ => required.clang_cl = req,
            }
            let cases: [(LlvmTool, &Constraints, String); 4] = [
                (mine(Probe::Failed), &none, "it did not run".into()),
                (
                    mine(ran(v(22, 1, 0), false, Some("x86_64-w64-windows-gnu"))),
                    &none,
                    "it targets x86_64-w64-windows-gnu, not MSVC".into(),
                ),
                (
                    mine(ran(v(16, 0, 0), false, Some(MSVC_TARGET))),
                    &none,
                    "16.0.0 does not satisfy >=17.0.0 (cuno's minimum)".into(),
                ),
                (
                    mine(ran(v(19, 1, 0), false, Some(MSVC_TARGET))),
                    &required,
                    format!(
                        "19.1.0 does not satisfy >=17.0.0 (cuno's minimum) and >=20 ([toolchain.version] {name})"
                    ),
                ),
            ];
            for (configured, constraints, why) in cases {
                let err = pick_with(&[configured, newer.clone()], constraints).unwrap_err();
                assert_eq!(
                    err.to_string(),
                    format!("[toolchain.paths] {name} is mine, but {why}")
                );
            }
        }
    }

    /// clang-format and clang-tidy below 17 are not used: a found one is
    /// passed over for a newer, and a configured one is an error saying so
    /// (`dev-tools.md`, "Tool versions").
    ///
    /// Mutation: drop the minimum, or apply it to one tool only; this test
    /// fails.
    #[test]
    fn llvm_tools_below_17_are_not_used() {
        for kind in [Tool::ClangFormat, Tool::ClangTidy] {
            let old = tool(kind, "old", ran(v(16, 0, 6), false, None));
            let new = tool(kind, "new", ran(v(17, 0, 1), false, None));
            assert_eq!(
                select_tool(kind, &[old.clone(), new], HostOs::Windows)
                    .unwrap()
                    .path,
                PathBuf::from("new")
            );
            assert!(select_tool(kind, std::slice::from_ref(&old), HostOs::Windows).is_err());
            let configured = LlvmTool {
                origin: Origin::Configured,
                ..old
            };
            let err = select_tool(kind, &[configured], HostOs::Windows).unwrap_err();
            assert!(
                err.to_string()
                    .ends_with("16.0.6 does not satisfy >=17.0.0 (cuno's minimum)"),
                "{err}"
            );
        }
    }

    /// A configured copy is the only one used, even when older, and is an
    /// error naming the setting when it cannot be used; a Clang must target
    /// MSVC.
    ///
    /// Mutation: let a newer found copy win over the configured one, fall
    /// back to another copy when the configured one did not run, or drop the
    /// MSVC-target rule for clang; this test fails.
    #[test]
    fn a_configured_tool_is_used_or_is_an_error() {
        let configured = |probe| LlvmTool {
            origin: Origin::Configured,
            ..tool(Tool::ClangTidy, "mine", probe)
        };
        let newer = tool(Tool::ClangTidy, "found", ran(v(22, 1, 8), false, None));
        let llvm = [configured(ran(v(19, 1, 0), false, None)), newer.clone()];
        assert_eq!(
            select_tool(Tool::ClangTidy, &llvm, HostOs::Windows).unwrap(),
            LlvmChoice {
                path: "mine".into(),
                version: v(19, 1, 0)
            }
        );
        let llvm = [configured(Probe::Failed), newer];
        let err = select_tool(Tool::ClangTidy, &llvm, HostOs::Windows).unwrap_err();
        assert_eq!(
            err.to_string(),
            "[toolchain.paths] clang-tidy is mine, but it did not run"
        );
        assert_eq!(
            cuno_core::CunoError::help(&err).unwrap(),
            "correct [toolchain.paths] clang-tidy, or remove it to let cuno find the tool"
        );

        let clangs = [
            tool(
                Tool::Clang,
                "mingw",
                ran(v(23, 1, 0), false, Some("x86_64-w64-windows-gnu")),
            ),
            clang(Tool::Clang, "msvc", v(22, 1, 8)),
        ];
        assert_eq!(
            select_tool(Tool::Clang, &clangs, HostOs::Windows)
                .unwrap()
                .path,
            PathBuf::from("msvc")
        );
    }

    /// Mutation: pick the first copy rather than the newest, accept a preview
    /// or a copy that did not run, demand an MSVC target of clang-tidy (it
    /// prints none), or say "not found" when copies were left out; this test
    /// fails.
    #[test]
    fn the_newest_release_of_a_tool_is_used() {
        let llvm = [
            tool(Tool::ClangTidy, "old", ran(v(19, 1, 0), false, None)),
            tool(Tool::ClangTidy, "new", ran(v(22, 1, 8), false, None)),
            tool(Tool::ClangTidy, "preview", ran(v(23, 0, 0), true, None)),
            tool(Tool::ClangTidy, "broken", Probe::Failed),
            tool(Tool::ClangFormat, "format", ran(v(18, 1, 0), false, None)),
        ];
        assert_eq!(
            select_tool(Tool::ClangTidy, &llvm, HostOs::Windows).unwrap(),
            LlvmChoice {
                path: "new".into(),
                version: v(22, 1, 8)
            }
        );
        assert!(matches!(
            select_tool(Tool::Clang, &llvm, HostOs::Windows),
            Err(ToolchainError::CompilerNotFound {
                compiler: "clang",
                ..
            })
        ));
        let unusable = [
            tool(Tool::ClangFormat, "preview", ran(v(23, 0, 0), true, None)),
            tool(Tool::ClangFormat, "silent", Probe::NoVersion),
            tool(Tool::ClangFormat, "broken", Probe::Failed),
        ];
        let err = select_tool(Tool::ClangFormat, &unusable, HostOs::Windows).unwrap_err();
        assert_eq!(
            err.to_string(),
            "no usable clang-format was found; left out: preview (23.0.0 is a preview); \
             silent (it printed no version); broken (it did not run)"
        );
    }

    fn gcc(path: &str, probe: GccProbe, origin: GccOrigin) -> Gcc {
        Gcc {
            path: path.into(),
            probe,
            origin,
        }
    }

    fn gcc_ran(version: Version, target: &str, ucrt: bool) -> GccProbe {
        GccProbe::Ran {
            version,
            prerelease: false,
            target: Some(target.to_owned()),
            ucrt,
        }
    }

    fn with_gcc(gcc: &[Gcc]) -> Found<'_> {
        Found {
            installs: &[],
            llvm: &[],
            gcc,
            explicit_msvc: None,
        }
    }

    const MINGW: &str = "x86_64-w64-mingw32";

    /// GCC needs no Visual Studio. Of the copies found, the newest that
    /// ran, is a release, targets `x86_64-w64-mingw32`, links UCRT and
    /// meets cuno's minimum and `[toolchain.version] gcc` is chosen; each
    /// other copy is left out with why, the reasons in the error when none
    /// is left.
    ///
    /// Mutation: take a preview, an MSVCRT, i686 or Linux GCC, one older
    /// than 10, the oldest, ignore `[toolchain.version] gcc`, or require
    /// Visual Studio; this test fails.
    #[test]
    fn the_newest_usable_ucrt_gcc_is_chosen() {
        let mut preview = gcc_ran(v(17, 0, 0), MINGW, true);
        if let GccProbe::Ran { prerelease, .. } = &mut preview {
            *prerelease = true;
        }
        let copies = [
            gcc("old", gcc_ran(v(9, 5, 0), MINGW, true), GccOrigin::Path),
            gcc("ucrt13", gcc_ran(v(13, 2, 0), MINGW, true), GccOrigin::Path),
            gcc(
                "ucrt14",
                gcc_ran(v(14, 2, 0), MINGW, true),
                GccOrigin::Msys2,
            ),
            gcc(
                "msvcrt",
                gcc_ran(v(16, 0, 0), MINGW, false),
                GccOrigin::Msys2,
            ),
            gcc(
                "i686",
                gcc_ran(v(16, 0, 0), "i686-w64-mingw32", true),
                GccOrigin::Path,
            ),
            gcc(
                "linux",
                gcc_ran(v(16, 0, 0), "x86_64-linux-gnu", true),
                GccOrigin::Path,
            ),
            gcc("preview", preview, GccOrigin::Path),
            gcc("broken", GccProbe::Failed, GccOrigin::Path),
        ];
        let selected = pick(&asking("gcc"), with_gcc(&copies), &Constraints::default()).unwrap();
        assert_eq!(
            (
                selected.kind,
                selected.executable,
                selected.version,
                selected.msvc
            ),
            (
                CompilerKind::Gcc,
                PathBuf::from("ucrt14"),
                v(14, 2, 0),
                None
            )
        );
        let pinned = Constraints {
            gcc: Some(VersionReq::parse("gcc", "<14").unwrap()),
            ..Constraints::default()
        };
        let selected = pick(&asking("gcc"), with_gcc(&copies), &pinned).unwrap();
        assert_eq!(selected.executable, PathBuf::from("ucrt13"));

        let err = pick(
            &asking("gcc"),
            with_gcc(&copies[3..]),
            &Constraints::default(),
        )
        .unwrap_err();
        assert_eq!(
            err.to_string(),
            "no usable gcc was found; left out: msvcrt (its C runtime is MSVCRT, not UCRT); \
             i686 (it targets i686-w64-mingw32, not x86_64-w64-mingw32); \
             linux (it targets x86_64-linux-gnu, not x86_64-w64-mingw32); \
             preview (17.0.0 is a preview); broken (it did not run)"
        );
        assert!(matches!(
            pick(&asking("gcc"), with_gcc(&[]), &Constraints::default()),
            Err(ToolchainError::CompilerNotFound {
                compiler: "gcc",
                ..
            })
        ));
        // A GCC older than 10 alone is not enough.
        let err = pick(
            &asking("gcc"),
            with_gcc(&copies[..1]),
            &Constraints::default(),
        )
        .unwrap_err();
        assert!(
            matches!(
                err,
                ToolchainError::NoMatchingVersion {
                    compiler: "gcc",
                    ..
                }
            ),
            "{err:?}"
        );
    }

    /// The GCC written in `[toolchain.paths] gcc` is the only one used: a
    /// newer one found elsewhere is not taken, and one that cannot be used
    /// is an error naming the setting, never a reason to take another.
    ///
    /// Mutation: pick the newest copy over the configured one, or fall back
    /// to another when it is unusable; this test fails.
    #[test]
    fn a_configured_gcc_is_the_only_one_used() {
        let newer = gcc("newer", gcc_ran(v(15, 1, 0), MINGW, true), GccOrigin::Msys2);
        let configured = gcc(
            "mine",
            gcc_ran(v(13, 2, 0), MINGW, true),
            GccOrigin::Configured,
        );
        let copies = [configured, newer.clone()];
        let selected = pick(&asking("gcc"), with_gcc(&copies), &Constraints::default()).unwrap();
        assert_eq!(selected.executable, PathBuf::from("mine"));

        let msvcrt = gcc(
            "mine",
            gcc_ran(v(13, 2, 0), MINGW, false),
            GccOrigin::Configured,
        );
        let err = pick(
            &asking("gcc"),
            with_gcc(&[msvcrt, newer.clone()]),
            &Constraints::default(),
        )
        .unwrap_err();
        assert!(
            matches!(&err, ToolchainError::ConfiguredToolUnusable { setting, why, .. }
                if setting == "[toolchain.paths] gcc" && why == "its C runtime is MSVCRT, not UCRT"),
            "{err:?}"
        );
        let pinned = Constraints {
            gcc: Some(VersionReq::parse("gcc", ">=14").unwrap()),
            ..Constraints::default()
        };
        let copies = [
            gcc(
                "mine",
                gcc_ran(v(13, 2, 0), MINGW, true),
                GccOrigin::Configured,
            ),
            newer,
        ];
        let err = pick(&asking("gcc"), with_gcc(&copies), &pinned).unwrap_err();
        assert!(
            matches!(&err, ToolchainError::ConfiguredToolUnusable { why, .. } if why.contains("13.2.0 does not satisfy")),
            "{err:?}"
        );
    }

    /// On Linux a GCC must build for x86_64 Linux with glibc, with or
    /// without a vendor in its triple; MinGW's is refused there, and its C
    /// runtime is not asked. Selection on a Linux host judges by it.
    ///
    /// Mutation: let Linux `gcc_release` accept a mingw triple (or any
    /// triple), refuse Fedora's `x86_64-redhat-linux`, or ask a Linux GCC
    /// for UCRT; this test fails.
    #[test]
    fn a_linux_gcc_must_build_for_linux() {
        let linux = Target::native(HostOs::Linux).unwrap();
        let judged = |machine| {
            gcc_release(
                &gcc("g", gcc_ran(v(13, 3, 0), machine, false), GccOrigin::Path),
                linux,
            )
        };
        assert_eq!(judged("x86_64-linux-gnu"), Ok(v(13, 3, 0)));
        assert_eq!(judged("x86_64-pc-linux-gnu"), Ok(v(13, 3, 0)));
        assert_eq!(judged("x86_64-redhat-linux"), Ok(v(13, 3, 0)));
        for other in [
            MINGW,
            "i686-linux-gnu",
            "x86_64-linux-musl",
            "aarch64-linux-gnu",
        ] {
            assert_eq!(
                judged(other),
                Err(format!("it targets {other}, not x86_64-linux-gnu")),
                "{other}"
            );
        }
        let copies = [
            gcc(
                "/opt/mingw/bin/gcc",
                gcc_ran(v(15, 1, 0), MINGW, true),
                GccOrigin::Path,
            ),
            gcc(
                "/usr/bin/gcc",
                gcc_ran(v(13, 3, 0), "x86_64-linux-gnu", false),
                GccOrigin::Path,
            ),
        ];
        let (path, version, _) = copy_of(
            CompilerKind::Gcc,
            with_gcc(&copies),
            &Constraints::default(),
            HostOs::Linux,
        )
        .unwrap();
        assert_eq!(
            (path, version),
            (PathBuf::from("/usr/bin/gcc"), v(13, 3, 0))
        );
    }

    /// On Linux a Clang must default to x86_64 Linux with glibc, as a GCC
    /// must, since cuno passes it no `--target` there: one defaulting to
    /// MinGW (a wrapper adding `--target=x86_64-w64-windows-gnu`, or a
    /// Clang configuration file) is left out with why, and a newer one is
    /// no reason to take it, nor is one alone.
    ///
    /// Mutation: skip the target check on Linux; this test fails.
    #[test]
    fn a_linux_clang_must_build_for_linux() {
        let copy = |path: &str, version, target: &str| {
            tool(Tool::Clang, path, ran(version, false, Some(target)))
        };
        let pick = |llvm: &[LlvmTool]| {
            copy_of(
                CompilerKind::Clang,
                found(&[], llvm),
                &Constraints::default(),
                HostOs::Linux,
            )
            .map(|(path, version, _)| (path, version))
        };
        for target in ["x86_64-unknown-linux-gnu", "x86_64-pc-linux-gnu"] {
            let llvm = [
                copy("/opt/mingw/clang", v(22, 1, 8), "x86_64-w64-windows-gnu"),
                copy("/usr/bin/clang", v(18, 1, 3), target),
            ];
            assert_eq!(
                pick(&llvm).unwrap(),
                (PathBuf::from("/usr/bin/clang"), v(18, 1, 3)),
                "{target}"
            );
        }
        let err = pick(&[copy(
            "/opt/mingw/clang",
            v(22, 1, 8),
            "x86_64-w64-windows-gnu",
        )])
        .unwrap_err();
        assert_eq!(
            err.to_string(),
            "no usable clang was found; left out: /opt/mingw/clang \
             (it targets x86_64-w64-windows-gnu, not x86_64-linux-gnu)"
        );
    }

    /// On Linux, with no usable GCC, the error says why each copy was left
    /// out (one that is Clang as such) and offers Clang when selecting it
    /// would succeed: not when none was found, nor when the one found
    /// cannot be used.
    ///
    /// Mutation: offer Clang whatever was found, never offer it, or call a
    /// `gcc` that is Clang anything but Clang; this test fails.
    #[test]
    fn no_linux_gcc_offers_the_clang_found() {
        let clang_as_gcc = [gcc("/usr/bin/gcc", GccProbe::Clang, GccOrigin::Path)];
        let linux_clang = [tool(
            Tool::Clang,
            "/usr/bin/clang",
            ran(v(18, 1, 3), false, Some("x86_64-pc-linux-gnu")),
        )];
        let mingw_clang = [tool(
            Tool::Clang,
            "/opt/mingw/clang",
            ran(v(18, 1, 3), false, Some("x86_64-w64-windows-gnu")),
        )];
        let gcc_error = |gcc: &[Gcc], llvm: &[LlvmTool]| {
            copy_of(
                CompilerKind::Gcc,
                Found {
                    installs: &[],
                    llvm,
                    gcc,
                    explicit_msvc: None,
                },
                &Constraints::default(),
                HostOs::Linux,
            )
            .unwrap_err()
        };
        for llvm in [&linux_clang[..], &[], &mingw_clang] {
            let offered = (llvm == &linux_clang[..]).then_some("clang");
            match gcc_error(&[], llvm) {
                ToolchainError::CompilerNotFound { instead, .. } => {
                    assert_eq!(instead, offered, "{llvm:?}");
                }
                err => panic!("{err:?}"),
            }
            match gcc_error(&clang_as_gcc, llvm) {
                ToolchainError::NoUsableCompiler {
                    instead, excluded, ..
                } => {
                    assert_eq!(instead, offered, "{llvm:?}");
                    assert_eq!(excluded, ["/usr/bin/gcc (it is clang, not gcc)"]);
                }
                err => panic!("{err:?}"),
            }
        }
        // Windows has MSVC by default; nothing is offered there.
        let err = copy_of(
            CompilerKind::Gcc,
            found(&[], &[clang(Tool::Clang, "clang", v(22, 1, 8))]),
            &Constraints::default(),
            HostOs::Windows,
        )
        .unwrap_err();
        assert!(
            matches!(err, ToolchainError::CompilerNotFound { instead: None, .. }),
            "{err:?}"
        );
    }

    fn detected(llvm: Vec<LlvmTool>, gcc: Option<Vec<Gcc>>) -> Detected {
        Detected {
            installs: Ok(Vec::new()),
            llvm: Ok(llvm),
            gcc: gcc.map(Ok),
        }
    }

    /// A configured GCC that cannot be used is the user's setting being
    /// wrong, apart from copies that are merely unusable, even when GCC is
    /// not the compiler in use.
    ///
    /// Mutation: map `ConfiguredToolUnusable` to `Unusable`; this test
    /// fails.
    #[test]
    fn a_configured_copy_that_cannot_be_used_is_a_problem() {
        let old = gcc(
            "C:/old/gcc.exe",
            gcc_ran(v(9, 2, 0), MINGW, true),
            GccOrigin::Configured,
        );
        let detected = detected(Vec::new(), Some(vec![old]));
        let others = survey(
            &detected,
            detected.found(None),
            Some(CompilerKind::Msvc),
            false,
            HostOs::Windows,
        );
        let gcc = others.iter().find(|(k, _)| *k == CompilerKind::Gcc);
        assert!(
            matches!(
                gcc,
                Some((
                    _,
                    Availability::ConfiguredUnusable(ToolchainError::ConfiguredToolUnusable { .. })
                ))
            ),
            "{others:?}"
        );
    }

    /// The Visual Studio in `[toolchain.paths] msvc` that selection already
    /// reported is not reported again; when selection did not report it
    /// (another compiler was asked for), it is a problem here.
    ///
    /// Mutation: drop the `vs_reported` arm; this test fails.
    #[test]
    fn a_visual_studio_selection_reported_is_left_out() {
        let detected = detected(Vec::new(), None);
        let nowhere = Path::new("C:/nowhere");
        let msvc = |vs_reported| {
            survey(
                &detected,
                detected.found(Some(nowhere)),
                Some(CompilerKind::Clang),
                vs_reported,
                HostOs::Windows,
            )
            .into_iter()
            .find(|(k, _)| *k == CompilerKind::Msvc)
        };
        assert!(msvc(true).is_none());
        assert!(matches!(
            msvc(false),
            Some((
                _,
                Availability::ConfiguredUnusable(ToolchainError::VisualStudioNotAt { .. })
            ))
        ));
    }

    /// Only what was looked for is surveyed, the compiler excepted is
    /// not, and one looked for and not found is `NotFound`.
    ///
    /// Mutation: keep `except`, or skip the `looked_for` filter; this
    /// test fails.
    #[test]
    fn the_compiler_excepted_and_those_not_searched_have_no_line() {
        let llvm = [clang(Tool::Clang, "C:/llvm/clang.exe", v(20, 1, 0))];
        let detected = detected(llvm.to_vec(), None);
        let others = survey(
            &detected,
            detected.found(None),
            Some(CompilerKind::ClangCl),
            false,
            HostOs::Windows,
        );
        let lines: Vec<String> = others
            .iter()
            .map(|(k, o)| match o {
                Availability::Selectable { version, .. } => format!("{} {version}", k.name()),
                Availability::NotFound => format!("{} not found", k.name()),
                other => format!("{} {other:?}", k.name()),
            })
            .collect();
        assert_eq!(
            lines,
            [
                "msvc not found",
                "clang 20.1.0",
                "apple-clang Unusable(NotAvailable { compiler: \"apple-clang\", os: Windows })"
            ]
        );
    }

    /// On a host cuno cannot build on, which `cuno toolchain list` still
    /// surveys, cl and clang-cl are not found, not "not available on
    /// Linux": that host has no target to judge them by, and is not Linux.
    ///
    /// Mutation: take Linux's target for a host cuno cannot build on
    /// (`Target::native(host).or_else(|_| Target::native(HostOs::Linux))`
    /// in `copy_of`); this test fails.
    #[test]
    fn a_host_cuno_cannot_build_on_is_not_taken_for_linux() {
        let detected = detected(Vec::new(), None);
        let lines: Vec<String> = survey(
            &detected,
            detected.found(None),
            None,
            false,
            HostOs::Other("freebsd"),
        )
        .iter()
        .map(|(k, o)| match o {
            Availability::NotFound => format!("{} not found", k.name()),
            other => format!("{} {other:?}", k.name()),
        })
        .collect();
        assert_eq!(
            lines,
            [
                "msvc not found",
                "clang not found",
                "clang-cl not found",
                "apple-clang not found"
            ]
        );
    }

    /// On macOS one `clang` is Apple Clang and another LLVM's: `apple-clang`
    /// takes only Apple's, `clang` only LLVM's, and a copy defaulting to
    /// another target is neither; with nothing named, macOS selects
    /// `apple-clang` (`docs/en/specs/toolchain.md`, "macOS (M8)").
    ///
    /// Mutation: let `clang` take Apple's copy or `apple-clang` LLVM's,
    /// accept an x86_64 macOS default target, or give macOS another default;
    /// this test fails.
    #[test]
    fn apple_clang_and_llvm_clang_are_two_compilers_on_macos() {
        let copy = |path: &str, apple: bool, target: &str| {
            let which = if apple { Tool::AppleClang } else { Tool::Clang };
            tool(
                which,
                path,
                Probe::Ran {
                    version: v(17, 0, 0),
                    prerelease: false,
                    target: Some(target.into()),
                    apple,
                },
            )
        };
        let arm = "arm64-apple-darwin24.1.0";
        let llvm = [
            // Detection lists each `clang` as both tools on macOS.
            copy("/usr/bin/clang", true, arm),
            tool(
                Tool::Clang,
                "/usr/bin/clang",
                Probe::Ran {
                    version: v(17, 0, 0),
                    prerelease: false,
                    target: Some(arm.into()),
                    apple: true,
                },
            ),
            copy(
                "/opt/homebrew/opt/llvm/bin/clang",
                false,
                "arm64-apple-macosx15.0.0",
            ),
            copy("/usr/local/bin/clang", false, "x86_64-apple-darwin24.1.0"),
        ];
        let pick = |kind| {
            copy_of(
                kind,
                found(&[], &llvm),
                &Constraints::default(),
                HostOs::Macos,
            )
        };
        assert_eq!(
            pick(CompilerKind::AppleClang).unwrap().0,
            PathBuf::from("/usr/bin/clang")
        );
        assert_eq!(
            pick(CompilerKind::Clang).unwrap().0,
            PathBuf::from("/opt/homebrew/opt/llvm/bin/clang")
        );
        let only_wrong = [llvm[1].clone(), llvm[3].clone()];
        let err = copy_of(
            CompilerKind::Clang,
            found(&[], &only_wrong),
            &Constraints::default(),
            HostOs::Macos,
        )
        .unwrap_err()
        .to_string();
        assert!(
            err.contains("it is Apple Clang, which is apple-clang"),
            "{err}"
        );
        assert!(err.contains("not arm64-apple-darwin"), "{err}");
        let choices = Choices::default();
        assert_eq!(
            choices.kind(HostOs::Macos).unwrap().0,
            CompilerKind::AppleClang
        );
    }
}
