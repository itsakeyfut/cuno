//! What every command that compiles does before it compiles: find the
//! compilers and tools, then, for the selected compiler, resolve the
//! environment it runs in. `cuno doctor` and the build commands both call
//! these, so they diagnose and build with the same results.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use cuno_core::Env;
use cuno_core::child::{Child, ChildEnv, child_env};

use crate::compiler::CompilerKind;
use crate::flags::Linker;
use crate::gcc::Gcc;
use crate::llvm::{ExplicitPaths, LlvmTool, Tool, find_llvm_tools};
use crate::msvc::{self, Registry, VsInstallation, WindowsSdk};
use crate::select::{Found, Selected};
use crate::{HostOs, Runner, Target, TargetOs, ToolchainError};

/// What a command looks for: the compilers it may select and the LLVM
/// tools it runs besides them. Nothing else is looked up or run, a path
/// written in `[toolchain.paths]` included (`docs/en/specs/toolchain.md`,
/// "Detection").
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Needed {
    compilers: Vec<CompilerKind>,
    tools: Vec<Tool>,
}

impl Needed {
    /// Every compiler and tool, for the commands that show them all
    /// (`cuno doctor`, `cuno toolchain list`).
    pub fn every() -> Needed {
        Needed {
            compilers: CompilerKind::ALL.to_vec(),
            tools: vec![Tool::ClangFormat, Tool::ClangTidy],
        }
    }

    /// The compilers `kinds`, and no other tool.
    pub fn compilers(kinds: impl IntoIterator<Item = CompilerKind>) -> Needed {
        Needed {
            compilers: kinds.into_iter().collect(),
            tools: Vec::new(),
        }
    }

    /// `tool` alone.
    pub fn only_tool(tool: Tool) -> Needed {
        Needed::compilers([]).with_tool(tool)
    }

    /// These, and `tool` too.
    pub fn with_tool(mut self, tool: Tool) -> Needed {
        self.tools.push(tool);
        self
    }

    /// Whether the compiler `kind` is looked for.
    pub fn includes_compiler(&self, kind: CompilerKind) -> bool {
        self.compilers.contains(&kind)
    }

    /// Whether GCC is looked for. Finding it runs each copy, so it is looked
    /// for only when it is needed (`docs/en/specs/toolchain.md`, "MinGW
    /// (GCC)").
    pub fn looks_for_gcc(&self) -> bool {
        self.includes_compiler(CompilerKind::Gcc)
    }

    /// Whether Visual Studio is looked for: on Windows, for a compiler that
    /// uses one of its toolsets, and for any LLVM tool, since the LLVM each
    /// Visual Studio bundles is one of the places a tool is looked for
    /// (`docs/en/specs/toolchain.md`, "LLVM (clang / clang-cl /
    /// clang-format / clang-tidy)").
    fn looks_for_visual_studio(&self, host: HostOs) -> bool {
        self.compilers
            .iter()
            .any(|kind| kind.uses_msvc_toolset(host))
            || (host == HostOs::Windows
                && Tool::ALL.into_iter().any(|tool| self.looks_for_llvm(tool)))
    }

    /// Whether the LLVM tool `tool` is looked for: as a compiler, or as a
    /// tool the command runs.
    fn looks_for_llvm(&self, tool: Tool) -> bool {
        self.tools.contains(&tool)
            || self
                .compilers
                .iter()
                .any(|&kind| as_llvm_tool(kind) == Some(tool))
    }
}

/// The LLVM tool a compiler is found as, if it is one. A match, so a new
/// compiler states how it is found.
fn as_llvm_tool(kind: CompilerKind) -> Option<Tool> {
    match kind {
        CompilerKind::Clang => Some(Tool::Clang),
        CompilerKind::ClangCl => Some(Tool::ClangCl),
        CompilerKind::AppleClang => Some(Tool::AppleClang),
        CompilerKind::Msvc | CompilerKind::Gcc => None,
    }
}

/// `error`, from selecting with `choices` what `detected` found, with the
/// Clang found offered in its help when GCC was chosen on Linux and none
/// is usable (`docs/en/specs/toolchain.md`, "Linux"). A command looks for
/// GCC alone, so Clang is looked for only once GCC is missing, by
/// `detect_again`; a selection that already looked for Clang is kept.
pub fn offering_clang(
    error: ToolchainError,
    choices: &crate::select::Choices,
    constraints: &crate::select::Constraints,
    host: HostOs,
    detected: &Detected,
    detect_again: &dyn Fn(&Needed) -> Detected,
) -> ToolchainError {
    let gcc_missing = matches!(
        error,
        ToolchainError::CompilerNotFound { instead: None, .. }
            | ToolchainError::NoUsableCompiler { instead: None, .. }
    );
    if !gcc_missing
        || host != HostOs::Linux
        || detected.needed.includes_compiler(CompilerKind::Clang)
        || !matches!(choices.kind(host), Ok((CompilerKind::Gcc, _)))
    {
        return error;
    }
    let both = detect_again(&Needed::compilers([CompilerKind::Gcc, CompilerKind::Clang]));
    match crate::select::select(choices, both.found(None), constraints, host) {
        Err(offered) => offered,
        Ok(_) => error,
    }
}

/// What detection found. Each part is a result of its own, so a caller that
/// reports problems (`cuno doctor`) keeps going after one fails.
#[derive(Debug)]
pub struct Detected {
    /// Every Visual Studio installation; empty on a host that has none.
    pub installs: Result<Vec<VsInstallation>, ToolchainError>,
    /// Every LLVM tool found, in search order.
    pub llvm: Result<Vec<LlvmTool>, ToolchainError>,
    /// Every GCC, or `None` when it was not looked for: GCC is searched
    /// only when it is wanted, or by `cuno doctor` (`toolchain.md`, "MinGW
    /// (GCC)").
    pub gcc: Option<Result<Vec<Gcc>, ToolchainError>>,
    /// What was looked for.
    pub needed: Needed,
}

impl Detected {
    /// Why `kind` was not searched for, when its search failed (a
    /// configured path with no file there). A new compiler does not compile
    /// until this match names where its search's error is kept.
    pub fn search_error(&self, kind: CompilerKind) -> Option<&ToolchainError> {
        match kind {
            CompilerKind::Msvc => self.installs.as_ref().err(),
            CompilerKind::Clang | CompilerKind::ClangCl | CompilerKind::AppleClang => {
                self.llvm.as_ref().err()
            }
            CompilerKind::Gcc => self.gcc.as_ref().and_then(|g| g.as_ref().err()),
        }
    }

    /// The search errors a command reports before it selects, each once,
    /// in [`CompilerKind::ALL`]'s order: Visual Studio's only when `wanted`
    /// is not known or uses an MSVC toolset, since a compiler with none
    /// builds without Visual Studio.
    pub fn search_errors(
        &self,
        wanted: Option<CompilerKind>,
        host: HostOs,
    ) -> Vec<&ToolchainError> {
        let mut errors: Vec<&ToolchainError> = Vec::new();
        for kind in CompilerKind::ALL {
            if kind == CompilerKind::Msvc && !wanted.is_none_or(|w| w.uses_msvc_toolset(host)) {
                continue;
            }
            if let Some(error) = self.search_error(kind)
                && !errors.iter().any(|e| std::ptr::eq(*e, error))
            {
                errors.push(error);
            }
        }
        errors
    }

    /// What selection chooses from: each part found, empty where its
    /// search failed or did not run.
    pub fn found<'a>(&'a self, explicit_msvc: Option<&'a Path>) -> Found<'a> {
        Found {
            installs: self.installs.as_deref().unwrap_or(&[]),
            llvm: self.llvm.as_deref().unwrap_or(&[]),
            gcc: match &self.gcc {
                Some(Ok(gcc)) => gcc,
                Some(Err(_)) | None => &[],
            },
            explicit_msvc,
        }
    }

    /// Whether `kind` was searched for, so an empty result means it was
    /// not found. A kind the command does not use was not looked for, nor
    /// did a search that failed (a configured path with no file, already
    /// reported) look for anything. Visual Studio is searched whenever MSVC
    /// is wanted; whether it was found is for selection to decide.
    pub fn looked_for(&self, kind: CompilerKind) -> bool {
        if !self.needed.includes_compiler(kind) {
            return false;
        }
        match kind {
            CompilerKind::Msvc => true,
            CompilerKind::Clang | CompilerKind::ClangCl | CompilerKind::AppleClang => {
                self.llvm.is_ok()
            }
            CompilerKind::Gcc => matches!(self.gcc, Some(Ok(_))),
        }
    }
}

/// Finds what `needed` names of Visual Studio (on Windows), the LLVM tools
/// and GCC, the copies `explicit` and `gcc` name first. LLVM is searched
/// even when Visual Studio is not found, since its bundled LLVM is only one
/// of the places looked in.
pub fn detect(
    env: &Env,
    host: HostOs,
    explicit: &ExplicitPaths,
    gcc: Option<&Path>,
    needed: &Needed,
    run: &dyn Runner,
) -> Detected {
    let installs = match host {
        HostOs::Windows if needed.looks_for_visual_studio(host) => {
            msvc::find_installations(env, run)
        }
        HostOs::Windows | HostOs::Linux | HostOs::Macos | HostOs::Other(_) => Ok(Vec::new()),
    };
    let tools: Vec<Tool> = Tool::ALL
        .into_iter()
        .filter(|&t| needed.looks_for_llvm(t))
        .collect();
    let found = installs.as_deref().unwrap_or(&[]);
    // Without the variables clang reads options from, which would change
    // what its `--version` and `/?` print (`docs/en/specs/toolchain.md`,
    // "How it is resolved").
    let llvm = find_llvm_tools(
        &child_env(env, Child::Compiler).env,
        host,
        explicit,
        &tools,
        found,
        run,
    );
    let gcc = needed.looks_for_gcc().then(|| match host {
        // GCC is not available on macOS, where `/usr/bin/gcc` is Apple
        // Clang's shim, which opens an install dialog on a machine without
        // Xcode's tools: none is run, and selection reports why
        // (`docs/en/specs/toolchain.md`, "macOS").
        HostOs::Macos => Ok(Vec::new()),
        HostOs::Windows | HostOs::Linux | HostOs::Other(_) => {
            crate::gcc::find_gcc(env, host, gcc, run)
        }
    });
    Detected {
        installs,
        llvm,
        gcc,
        needed: needed.clone(),
    }
}

/// The environment the selected compiler runs in.
#[derive(Clone, Debug)]
pub struct Prepared {
    /// The process environment with the MSVC toolset's and the Windows SDK's
    /// paths applied, or as given when no toolset is used.
    pub env: Env,
    /// The `PATH` it was given, before any toolset's were applied: where a
    /// custom rule's program is looked for first (`docs/en/specs/build.md`,
    /// "Custom rules").
    pub user_path: Option<OsString>,
    /// The Windows SDK, when a toolset is used.
    pub sdk: Option<WindowsSdk>,
    /// The variables a compiler is not given ([`Child::warned`]) that were
    /// set and are left out of `env`, for the build to warn about.
    pub ignored: Vec<&'static str>,
    /// What GCC builds with besides its command line, when GCC is used.
    pub gcc: Option<crate::gcc::Install>,
    /// The directories a Clang building for Linux searches for `#include
    /// <...>`, as it listed them; empty for any other compiler, whose
    /// system headers are its toolset's or GCC's own.
    pub driver_include: Vec<PathBuf>,
    /// The headers a Clang or clang-cl building for Windows ships with
    /// (`lib/clang/<major>/include`), its own though not in `INCLUDE`, for
    /// the build records; none for any other compiler, whose own headers
    /// are all in [`Prepared::include_dirs`] (`docs/en/specs/build.md`,
    /// "Deciding what changed").
    pub bundled_include: Option<PathBuf>,
    /// On macOS, what besides those identifies a command: the compiler's
    /// first `--version` line, the SDK's version and
    /// `MACOSX_DEPLOYMENT_TARGET` (`docs/en/specs/toolchain.md`, "macOS");
    /// empty elsewhere.
    pub macos_identity: Vec<OsString>,
    /// Linux clang's shared sanitizer runtimes that honour a program's own
    /// options (`docs/en/specs/build.md`, "Sanitizers"); none for any other
    /// compiler, or when no runtime is there or none honours them, and the
    /// static runtime is linked.
    pub sanitizer_runtime: Option<crate::flags::SharedSanitizerRuntime>,
}

impl Prepared {
    /// The include directories the compiler searches for the system and
    /// standard headers: the resolved `INCLUDE`, in order, when the
    /// environment was prepared for an MSVC toolset; GCC's own, as it listed
    /// them, for GCC; a Linux Clang's own, as it listed them; else none,
    /// whatever the process's own `INCLUDE` holds.
    /// The one place an MSVC environment's include path is read, so a
    /// compiler with no toolset never takes it as its include path
    /// (compile_commands.json, the build records, clang-tidy).
    pub fn include_dirs(&self) -> Vec<PathBuf> {
        match (&self.sdk, &self.gcc) {
            (Some(_), _) => crate::flags::include_dirs(self.env.get("INCLUDE")),
            (None, Some(gcc)) => gcc.include.clone(),
            (None, None) => self.driver_include.clone(),
        }
    }

    /// What besides each compile's arguments identifies its command: the
    /// compiler's `version`, the variables of the environment that decide
    /// which headers and libraries it reads, for GCC the runtime files it
    /// links into every program, and for a Linux Clang the directories it
    /// searches for system headers. A newer libstdc++ changes those
    /// directories while neither Clang's version nor the arguments change,
    /// just as an updated SDK changes `INCLUDE` (`build.md`, "Deciding what
    /// changed").
    pub fn identity(&self, version: &str) -> Vec<OsString> {
        let var = |name| self.env.get(name).unwrap_or_default().to_owned();
        let mut out = vec![
            OsString::from(version),
            var("INCLUDE"),
            var("LIB"),
            var("LIBPATH"),
            var("SDKROOT"),
        ];
        if let Some(gcc) = &self.gcc {
            out.extend(gcc.runtime.iter().map(OsString::from));
        }
        out.extend(self.driver_include.iter().map(OsString::from));
        out.extend(self.macos_identity.iter().cloned());
        out
    }
}

/// `env` with `SDKROOT` set to the macOS SDK `xcrun --show-sdk-path`
/// names, which honours an `SDKROOT` already set (`docs/en/specs/toolchain.md`,
/// "macOS"). No SDK is [`ToolchainError::NoMacosSdk`].
fn macos_sdk(env: Env, host: HostOs, run: &dyn Runner) -> Result<Env, ToolchainError> {
    let xcrun = host.executable("xcrun");
    let output = run
        .run(Path::new(&xcrun), &[OsStr::new("--show-sdk-path")], &env)
        .map_err(|e| ToolchainError::NoMacosSdk {
            output: e.to_string(),
        })?;
    let text = String::from_utf8_lossy(&output.stdout);
    let sdk = text.trim();
    if !output.success {
        return Err(ToolchainError::NoMacosSdk {
            output: String::from_utf8_lossy(&output.stderr).into_owned(),
        });
    }
    // Quote what xcrun named when it is not an SDK cuno can use. It is a
    // macOS path, so it is absolute when it starts with `/`, whichever
    // system runs this.
    if !sdk.starts_with('/') {
        return Err(ToolchainError::NoMacosSdk {
            output: format!("it printed {sdk:?}, not an absolute path"),
        });
    }
    Ok(env.with("SDKROOT", sdk.into()))
}

/// What identifies a macOS command besides its arguments: `compiler`'s
/// first `--version` line, which carries Apple's build number where the
/// version stays the same (`Apple clang version 16.0.0
/// (clang-1600.0.26.6)`), the version of the SDK `env`'s `SDKROOT` names,
/// and `MACOSX_DEPLOYMENT_TARGET` (`docs/en/specs/toolchain.md`, "macOS").
/// A value that cannot be queried is left empty: the build then fails or
/// succeeds as it would, and the identity is still the same each time.
fn macos_identity(
    compiler: &Path,
    host: HostOs,
    env: &Env,
    run: &dyn Runner,
) -> Result<Vec<OsString>, ToolchainError> {
    let first_line = |program: &Path, args: &[&OsStr]| -> OsString {
        run.run(program, args, env)
            .ok()
            .filter(|o| o.success)
            .map(|o| {
                String::from_utf8_lossy(&o.stdout)
                    .lines()
                    .next()
                    .unwrap_or_default()
                    .trim()
                    .into()
            })
            .unwrap_or_default()
    };
    let xcrun = host.executable("xcrun");
    Ok(vec![
        first_line(compiler, &[OsStr::new("--version")]),
        first_line(Path::new(&xcrun), &[OsStr::new("--show-sdk-version")]),
        env.get("MACOSX_DEPLOYMENT_TARGET")
            .unwrap_or_default()
            .to_owned(),
    ])
}

/// `env` with its temporary directory, as Windows finds it (`TMP`, else
/// `TEMP`, else `USERPROFILE`), set as `TMP` and `TEMP` by its short name
/// when it is not ASCII and has an ASCII one: GCC's linker and the tools
/// it runs open it in the ANSI code page (`docs/en/specs/toolchain.md`,
/// "MinGW (GCC)"). Otherwise `env` is returned unchanged, and the build
/// refuses a path that is still not ASCII.
fn ascii_temp(env: Env) -> Env {
    let Some(temp) = crate::short_path::temp_dir(&env) else {
        return env;
    };
    if temp.to_str().is_some_and(str::is_ascii) {
        return env;
    }
    match crate::short_path::ascii_short_path(&temp) {
        Some(short) => env
            .with("TMP", short.clone().into_os_string())
            .with("TEMP", short.into_os_string()),
        None => env,
    }
}

/// Resolves the environment for `selected` building for `target`: with an
/// MSVC toolset (every compiler on Windows but GCC), the Windows SDK is
/// found and both are applied to `env` (`docs/en/specs/toolchain.md`,
/// "Environment resolution on Windows"); GCC gets its own directory first
/// on `PATH`, which its compiler proper loads DLLs from (`toolchain.md`,
/// "MinGW (GCC)"); a Clang building for Linux is asked where its system
/// headers are, so the build's records see them as it sees GCC's.
pub fn prepare(
    selected: &Selected,
    env: &Env,
    host: HostOs,
    target: Target,
    registry: &dyn Registry,
    run: &dyn Runner,
) -> Result<Prepared, ToolchainError> {
    let ChildEnv {
        env: clean,
        ignored,
    } = child_env(env, Child::Compiler);
    let given_path = env.get("PATH").map(ToOwned::to_owned);
    let Some(toolset) = &selected.msvc else {
        let (env, gcc) = match selected.kind {
            CompilerKind::Gcc => {
                let env = ascii_temp(crate::gcc::env_for(&selected.executable, &clean));
                let install = crate::gcc::install(&selected.executable, host, &env, run)?;
                (env, Some(install))
            }
            CompilerKind::Msvc | CompilerKind::Clang | CompilerKind::ClangCl => (clean, None),
            // The SDK xcrun names, as `SDKROOT`, which the Clangs read when
            // no `-isysroot` is given (`docs/en/specs/toolchain.md`, "macOS").
            CompilerKind::AppleClang => (macos_sdk(clean, host, run)?, None),
        };
        // LLVM's Clang on macOS reads the SDK the same way.
        let env = match (target.os(), selected.kind) {
            (TargetOs::Macos, CompilerKind::Clang) => macos_sdk(env, host, run)?,
            (_, _) => env,
        };
        // On Windows a Clang's system headers are its toolset's `INCLUDE`;
        // on Linux and macOS they are the driver's own (on macOS the SDK's),
        // which only it can list.
        let driver_include = match (target.os(), selected.kind) {
            (TargetOs::Linux, CompilerKind::Clang)
            | (TargetOs::Macos, CompilerKind::Clang | CompilerKind::AppleClang) => {
                driver_include(&selected.executable, selected.kind, host, &env, run)?
            }
            (
                TargetOs::Windows,
                CompilerKind::Msvc
                | CompilerKind::Clang
                | CompilerKind::ClangCl
                | CompilerKind::Gcc
                | CompilerKind::AppleClang,
            )
            | (
                TargetOs::Linux,
                CompilerKind::Msvc
                | CompilerKind::ClangCl
                | CompilerKind::Gcc
                | CompilerKind::AppleClang,
            )
            | (TargetOs::Macos, CompilerKind::Msvc | CompilerKind::ClangCl | CompilerKind::Gcc) => {
                Vec::new()
            }
        };
        let macos_identity = match target.os() {
            TargetOs::Macos => macos_identity(&selected.executable, host, &env, run)?,
            TargetOs::Windows | TargetOs::Linux => Vec::new(),
        };
        let sanitizer_runtime = crate::flags::shared_sanitizer_runtime(target, selected.kind)
            .then(|| sanitizer_runtime(&selected.executable, &env, run))
            .flatten();
        return Ok(Prepared {
            env,
            user_path: given_path,
            sdk: None,
            ignored,
            gcc,
            driver_include,
            bundled_include: None,
            macos_identity,
            sanitizer_runtime,
        });
    };
    let sdk = msvc::find_windows_sdk(env, registry)?;
    let env = msvc::resolve(toolset, &sdk).apply(&clean);
    // A Clang building for Windows; one building for Linux reads the
    // headers its target has, not these.
    let bundled_include = match (target.os(), selected.kind) {
        (TargetOs::Windows, CompilerKind::Clang | CompilerKind::ClangCl) => {
            bundled_include(selected, &env, run)
        }
        (TargetOs::Windows, CompilerKind::Msvc | CompilerKind::Gcc | CompilerKind::AppleClang)
        | (TargetOs::Linux | TargetOs::Macos, _) => None,
    };
    Ok(Prepared {
        env,
        user_path: given_path,
        sdk: Some(sdk),
        ignored,
        gcc: None,
        driver_include: Vec::new(),
        bundled_include,
        macos_identity: Vec::new(),
        sanitizer_runtime: None,
    })
}

/// Where the linker `linker` chose is, for a link by `selected` for
/// `target`, or `None` for the driver's own; refused where the spec says
/// it cannot link (`docs/en/specs/build.md`, "The linker on Linux"). `lto`
/// is whether the link uses LTO, in `profile`. The linker is looked for as
/// the driver looks for it: first in the driver's own directories, which
/// it names when asked (`-print-prog-name`), then on `PATH`, which Clang
/// searches when answering and GCC's collect2 searches when linking.
// Each argument is a separate input; bundling them would only rename them.
#[allow(clippy::too_many_arguments)]
pub fn chosen_linker(
    selected: &Selected,
    target: Target,
    linker: Linker,
    lto: bool,
    profile: &str,
    env: &Env,
    host: HostOs,
    run: &dyn Runner,
) -> Result<Option<PathBuf>, ToolchainError> {
    if linker == Linker::Default {
        return Ok(None);
    }
    // `mold` or `lld`, as written, which also names the program `ld.<name>`.
    let name = linker.as_str();
    if target.os() != TargetOs::Linux {
        return Err(ToolchainError::LinkerNotForTarget { linker: name });
    }
    let gcc = selected.kind == CompilerKind::Gcc;
    if gcc && linker == Linker::Mold && (selected.version.major, selected.version.minor) < (12, 1) {
        return Err(ToolchainError::MoldNeedsNewerGcc {
            version: selected.version,
        });
    }
    if gcc && linker == Linker::Lld && lto {
        return Err(ToolchainError::LldCannotLinkGccLto {
            profile: profile.to_owned(),
        });
    }
    let driver = &selected.executable;
    let cwd = driver.parent().unwrap_or(Path::new("."));
    let ask = format!("-print-prog-name=ld.{name}");
    let found = run
        .run_in(driver, &[OsStr::new(&ask)], env, cwd)
        .ok()
        .filter(|output| output.success)
        .map(|output| PathBuf::from(String::from_utf8_lossy(&output.stdout).trim()))
        // A driver that does not have it prints the name back as asked.
        .filter(|path| path.is_absolute() && path.is_file())
        .or_else(|| env.find_program(&[format!("ld.{name}")], host));
    match found {
        Some(path) => Ok(Some(path)),
        None => Err(ToolchainError::LinkerNotFound {
            linker: name,
            compiler: selected.kind.name(),
        }),
    }
}

/// What `cuno doctor` prints for the linker at `path`, named `name`: its
/// name, the first number on its `--version` line, and where it is, the
/// version left out when it cannot be read (`docs/en/specs/commands.md`,
/// "What `cuno doctor` prints").
pub fn linker_description(name: &str, path: &Path, env: &Env, run: &dyn Runner) -> String {
    let cwd = path.parent().unwrap_or(Path::new("."));
    let version = run
        .run_in(path, &[OsStr::new("--version")], env, cwd)
        .ok()
        .filter(|output| output.success)
        .and_then(|output| {
            let text = String::from_utf8_lossy(&output.stdout).into_owned();
            let first = text.lines().next()?.to_owned();
            first
                .split_whitespace()
                .find(|word| word.starts_with(|c: char| c.is_ascii_digit()))
                .map(str::to_owned)
        });
    match version {
        Some(version) => format!("{name} {version} ({})", path.display()),
        None => format!("{name} ({})", path.display()),
    }
}

/// Where `selected`, a Clang or clang-cl, keeps the headers it ships
/// with: `lib/clang/<major>/include` beside its `bin`, the layout of every
/// LLVM release cuno supports, else the directory it names with
/// `-print-resource-dir`, asked only then, as asking costs tens of
/// milliseconds on every build (`docs/en/specs/build.md`, "Deciding what
/// changed"). `None` when neither is a directory. An answer is taken only
/// when it is an absolute path: an empty or relative one would name a
/// directory under wherever cuno runs, such as the project's own
/// `include`, which the records would then skip.
fn bundled_include(selected: &Selected, env: &Env, run: &dyn Runner) -> Option<PathBuf> {
    let driver = &selected.executable;
    let derived = selected.installed().map(|dir| {
        dir.join("lib")
            .join("clang")
            .join(selected.version.major.to_string())
            .join("include")
    });
    if let Some(derived) = derived.filter(|dir| dir.is_dir()) {
        return Some(derived);
    }
    let cwd = driver.parent().unwrap_or(Path::new("."));
    let args = ["-print-resource-dir"].map(std::ffi::OsStr::new);
    let output = run.run_in(driver, &args, env, cwd).ok()?;
    let resource = PathBuf::from(String::from_utf8_lossy(&output.stdout).trim());
    let asked = resource.join("include");
    (output.success && resource.is_absolute() && asked.is_dir()).then_some(asked)
}

/// The shared runtimes in the directory `driver` names with
/// `-print-runtime-dir`: AddressSanitizer's and ThreadSanitizer's, each
/// under either of LLVM's names (`libclang_rt.asan-x86_64.so` in
/// `lib/linux`, `libclang_rt.asan.so` in a per-target directory), each
/// counted when it honours a program's own options. Asked of the driver,
/// so a wrapper or a link reaches the runtime the driver links; none when
/// neither counts, and the static runtime is linked as before.
fn sanitizer_runtime(
    driver: &Path,
    env: &Env,
    run: &dyn Runner,
) -> Option<crate::flags::SharedSanitizerRuntime> {
    let env = env.with("LC_ALL", "C".into()).without(&["LANGUAGE"]);
    let cwd = driver.parent().unwrap_or(Path::new("."));
    let output = run
        .run_in(
            driver,
            &[std::ffi::OsStr::new("-print-runtime-dir")],
            &env,
            cwd,
        )
        .ok()?;
    if !output.success {
        return None;
    }
    let dir = PathBuf::from(String::from_utf8_lossy(&output.stdout).trim());
    let honours = |runtime: &str, options: &str| {
        [
            format!("libclang_rt.{runtime}-x86_64.so"),
            format!("libclang_rt.{runtime}.so"),
        ]
        .iter()
        .map(|name| dir.join(name))
        .find(|file| file.is_file())
        .is_some_and(|file| honours_own_options(&file, options, &env, run))
    };
    let address = honours("asan", "__asan_default_options");
    let thread = honours("tsan", "__tsan_default_options");
    (address || thread).then_some(crate::flags::SharedSanitizerRuntime {
        dir,
        address,
        thread,
    })
}

/// Whether the shared runtime `file` lets a program's own `options`
/// function (`__asan_default_options`, `__tsan_default_options`) take the
/// place of its defaults: its calls to it go through a dynamic relocation, which
/// `readelf -rW` lists. A runtime linked with `-Wl,-Bsymbolic-functions`,
/// as Ubuntu built LLVM before 19.1.6, binds them to its own defaults and
/// has none, so a program that asks to stop at its first error runs on and
/// exits 0 (`docs/en/specs/build.md`, "Sanitizers"). No `readelf` reads as
/// no.
fn honours_own_options(file: &Path, options: &str, env: &Env, run: &dyn Runner) -> bool {
    let args = [std::ffi::OsStr::new("-rW"), file.as_os_str()];
    run.run(Path::new("readelf"), &args, env)
        .is_ok_and(|output| {
            let text = String::from_utf8_lossy(&output.stdout);
            output.success && text.contains(options)
        })
}

/// The directories `driver` searches for `#include <...>`, in its order and
/// with `..` resolved, as `<driver> -E -v -x c++ <empty input>` lists them
/// on stderr: C++'s list holds C's, and its own headers before them. Run
/// in `env` with its messages untranslated, in its own directory, as GCC is
/// asked (`crate::gcc::install`).
fn driver_include(
    driver: &Path,
    kind: CompilerKind,
    host: HostOs,
    env: &Env,
    run: &dyn Runner,
) -> Result<Vec<PathBuf>, ToolchainError> {
    let env = env.with("LC_ALL", "C".into()).without(&["LANGUAGE"]);
    let cwd = driver.parent().unwrap_or(Path::new("."));
    // Asked only for a Linux target, which today is built only on a Linux
    // host (`Target::native`), so the empty input is that host's.
    let args = ["-E", "-v", "-x", "c++", "/dev/null"].map(std::ffi::OsStr::new);
    let unreadable = |output: String| ToolchainError::DriverUnreadable {
        compiler: kind.name(),
        path: driver.to_owned(),
        asked: "where its headers are",
        output,
        host,
    };
    let output = run
        .run_in(driver, &args, &env, cwd)
        .map_err(|e| unreadable(e.to_string()))?;
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    if !output.success {
        return Err(unreadable(stderr));
    }
    crate::gcc::search_list(&stderr).ok_or_else(|| unreadable(stderr))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Version;
    use crate::msvc::MsvcToolset;

    use crate::select::Source;
    use cuno_core::NameCase;
    use std::ffi::{OsStr, OsString};
    use std::path::{Path, PathBuf};

    /// The include directories are the prepared `INCLUDE`, in order, only
    /// when the environment was prepared for a toolset; without one, an
    /// `INCLUDE` the process had is not the compiler's.
    ///
    /// Mutation: read `INCLUDE` whether or not a toolset was used, or lose
    /// the order; this test fails.
    #[test]
    fn include_dirs_are_the_toolset_s_only() {
        let include = std::env::join_paths(["/msvc/include", "", "/sdk/ucrt"]).unwrap();
        let env = Env::from_pairs([("INCLUDE".into(), include)], NameCase::Insensitive);
        let with_toolset = Prepared {
            env: env.clone(),
            user_path: None,
            sdk: Some(WindowsSdk {
                dir: "C:/sdk".into(),
                version: "10.0.28000.0".to_owned(),
            }),
            ignored: Vec::new(),
            gcc: None,
            driver_include: Vec::new(),
            bundled_include: None,
            macos_identity: Vec::new(),
            sanitizer_runtime: None,
        };
        assert_eq!(
            with_toolset.include_dirs(),
            [PathBuf::from("/msvc/include"), PathBuf::from("/sdk/ucrt")]
        );
        let without = Prepared {
            env,
            user_path: None,
            sdk: None,
            ignored: Vec::new(),
            gcc: None,
            driver_include: Vec::new(),
            bundled_include: None,
            macos_identity: Vec::new(),
            sanitizer_runtime: None,
        };
        assert!(without.include_dirs().is_empty());
    }

    /// A step's command is identified by the compiler's version and the
    /// `INCLUDE`, `LIB`, `LIBPATH` and, on macOS, `SDKROOT` it runs with, so
    /// an updated compiler or SDK rebuilds.
    ///
    /// Mutation: leave out the version or any of the variables; this test
    /// fails.
    #[test]
    fn the_compiler_and_its_environment_identify_commands() {
        let prepared = |env| Prepared {
            env,
            user_path: None,
            sdk: None,
            ignored: Vec::new(),
            gcc: None,
            driver_include: Vec::new(),
            bundled_include: None,
            macos_identity: Vec::new(),
            sanitizer_runtime: None,
        };
        let env = Env::from_pairs(
            [
                ("include".into(), "C:/inc".into()),
                ("LIB".into(), "C:/lib".into()),
                ("LIBPATH".into(), "C:/libpath".into()),
                ("SDKROOT".into(), "/sdk".into()),
                ("PATH".into(), "C:/bin".into()),
            ],
            NameCase::Insensitive,
        );
        assert_eq!(
            prepared(env).identity("19.52.1"),
            ["19.52.1", "C:/inc", "C:/lib", "C:/libpath", "/sdk"].map(OsStr::new)
        );
        assert_eq!(
            prepared(Env::default()).identity("1"),
            ["1", "", "", "", ""].map(OsStr::new)
        );
    }

    /// A Linux Clang's own header directories identify its commands: when
    /// a newer libstdc++ moves them (`c++/13` to `c++/14`) with Clang's
    /// version and the arguments unchanged, every object is rebuilt rather
    /// than judged up to date.
    ///
    /// Mutation: leave `driver_include` out of `identity`; this test fails.
    #[test]
    fn a_linux_clang_s_header_directories_identify_commands() {
        let prepared = |dirs: &[&str]| Prepared {
            env: Env::default(),
            user_path: None,
            sdk: None,
            ignored: Vec::new(),
            gcc: None,
            driver_include: dirs.iter().map(PathBuf::from).collect(),
            bundled_include: None,
            macos_identity: Vec::new(),
            sanitizer_runtime: None,
        };
        let gcc13 = prepared(&["/usr/include/c++/13", "/usr/include"]);
        let gcc14 = prepared(&["/usr/include/c++/14", "/usr/include"]);
        assert_ne!(gcc13.identity("18.1.3"), gcc14.identity("18.1.3"));
        assert_eq!(gcc13.identity("18.1.3"), gcc13.identity("18.1.3"));
    }

    fn windows() -> Target {
        Target::native(HostOs::Windows).unwrap()
    }

    /// A registry that names `dir` as the Windows Kits root.
    struct Kits(PathBuf);
    impl Registry for Kits {
        fn local_machine_string(&self, _key: &str, _value: &str) -> Option<OsString> {
            Some(self.0.clone().into())
        }
    }

    /// A runner that runs nothing.
    struct Nothing;
    impl Runner for Nothing {
        fn run(&self, _p: &Path, _a: &[&OsStr], _e: &Env) -> std::io::Result<crate::Output> {
            Err(std::io::Error::other("not run"))
        }
    }

    fn complete_sdk(kits: &Path, version: &str) {
        let include = kits.join("Include").join(version);
        let lib = kits.join("Lib").join(version);
        for (dir, file) in [("um", "windows.h"), ("ucrt", "stdio.h")] {
            std::fs::create_dir_all(include.join(dir)).unwrap();
            std::fs::write(include.join(dir).join(file), "").unwrap();
            std::fs::create_dir_all(lib.join(dir).join("x64")).unwrap();
        }
    }

    fn selected(msvc: Option<MsvcToolset>) -> Selected {
        Selected {
            kind: CompilerKind::ClangCl,
            executable: "clang-cl".into(),
            version: Version {
                major: 22,
                minor: 1,
                patch: 8,
            },
            msvc,
            source: Source::CommandLine,
        }
    }

    fn env() -> Env {
        Env::from_pairs([("KEEP".into(), "1".into())], NameCase::Insensitive)
    }

    /// Answers `-print-resource-dir` with `dir`, exiting as `success`
    /// says, counting how often it is asked.
    struct Resource {
        dir: PathBuf,
        success: bool,
        asked: std::cell::Cell<usize>,
    }

    impl Resource {
        fn answering(dir: PathBuf) -> Resource {
            Resource {
                dir,
                success: true,
                asked: std::cell::Cell::new(0),
            }
        }
    }

    impl Runner for Resource {
        fn run(&self, _: &Path, _: &[&OsStr], _: &Env) -> std::io::Result<crate::Output> {
            panic!("Clang is asked in its own directory")
        }

        fn run_in(
            &self,
            _: &Path,
            args: &[&OsStr],
            _: &Env,
            _: &Path,
        ) -> std::io::Result<crate::Output> {
            assert_eq!(args, [OsStr::new("-print-resource-dir")]);
            self.asked.set(self.asked.get() + 1);
            Ok(crate::Output {
                success: self.success,
                stdout: format!("{}\r\n", self.dir.display()).into_bytes(),
                stderr: Vec::new(),
            })
        }
    }

    /// A Clang or clang-cl building for Windows has the headers it ships
    /// with beside its `bin`, in `lib/clang/<major>/include`, found without
    /// asking it; elsewhere it is asked with `-print-resource-dir`, and an
    /// answer that is no directory, that comes with a failure, or that is
    /// a relative path gives none. MSVC has none, whatever is beside it
    /// (`docs/en/specs/build.md`, "Deciding what changed").
    ///
    /// Mutations:
    /// - always ask
    /// - never ask
    /// - name the directory by the full version instead of the major
    /// - give MSVC one
    /// - take the answer of a driver that failed
    /// - take a relative answer
    ///
    /// Each makes this test fail.
    #[test]
    fn clang_s_bundled_headers_are_found_beside_it_or_asked_for() {
        let root = tempfile::tempdir().unwrap();
        let kits = root.path().join("Kits");
        complete_sdk(&kits, "10.0.28000.0");
        let toolset = MsvcToolset {
            dir: root.path().join("VS/VC/Tools/MSVC/14.52.1"),
            cl_version: Version {
                major: 19,
                minor: 52,
                patch: 1,
            },
        };
        let llvm = root.path().join("llvm");
        std::fs::create_dir_all(llvm.join("bin")).unwrap();
        let beside = llvm.join("lib/clang/22/include");
        std::fs::create_dir_all(&beside).unwrap();
        let asked_dir = root.path().join("resource");
        std::fs::create_dir_all(asked_dir.join("include")).unwrap();
        let runner = Resource::answering(asked_dir.clone());
        let prepared = |kind, executable: PathBuf, runner: &dyn Runner| {
            let selected = Selected {
                kind,
                executable,
                ..selected(Some(toolset.clone()))
            };
            prepare(
                &selected,
                &env(),
                HostOs::Windows,
                windows(),
                &Kits(kits.clone()),
                runner,
            )
            .unwrap()
            .bundled_include
        };
        let clang_cl = llvm.join("bin/clang-cl.exe");
        assert_eq!(
            prepared(CompilerKind::ClangCl, clang_cl, &runner),
            Some(beside)
        );
        assert_eq!(runner.asked.get(), 0, "asked though it was beside");
        let elsewhere = root.path().join("custom/bin/clang.exe");
        assert_eq!(
            prepared(CompilerKind::Clang, elsewhere.clone(), &runner),
            Some(asked_dir.join("include"))
        );
        assert_eq!(runner.asked.get(), 1);
        let nothing = Resource::answering(root.path().join("missing"));
        assert_eq!(
            prepared(CompilerKind::Clang, elsewhere.clone(), &nothing),
            None
        );
        let failed = Resource {
            success: false,
            ..Resource::answering(asked_dir.clone())
        };
        assert_eq!(
            prepared(CompilerKind::Clang, elsewhere.clone(), &failed),
            None
        );
        // A relative answer names a directory under wherever cuno runs.
        let here = tempfile::tempdir_in(".").unwrap();
        std::fs::create_dir(here.path().join("include")).unwrap();
        let relative = Resource::answering(here.path().file_name().unwrap().into());
        assert_eq!(prepared(CompilerKind::Clang, elsewhere, &relative), None);
        let cl = llvm.join("bin/cl.exe");
        assert_eq!(prepared(CompilerKind::Msvc, cl, &Nothing), None);
    }

    /// With a toolset, the SDK is found and both are applied to the
    /// environment; without one, the environment is as given and there is
    /// no SDK; with no SDK, it is an error.
    ///
    /// Mutation: skip the SDK, return the environment unresolved, or require
    /// a toolset; this test fails.
    #[test]
    fn a_toolset_gets_the_sdk_and_its_environment() {
        let root = tempfile::tempdir().unwrap();
        let kits = root.path().join("Kits");
        complete_sdk(&kits, "10.0.28000.0");
        let toolset = MsvcToolset {
            dir: root.path().join("VS/VC/Tools/MSVC/14.52.1"),
            cl_version: Version {
                major: 19,
                minor: 52,
                patch: 1,
            },
        };
        let prepared = prepare(
            &selected(Some(toolset.clone())),
            &env(),
            HostOs::Windows,
            windows(),
            &Kits(kits.clone()),
            &Nothing,
        )
        .unwrap();
        assert_eq!(prepared.sdk.as_ref().unwrap().version, "10.0.28000.0");
        let include = prepared
            .env
            .get("INCLUDE")
            .unwrap()
            .to_string_lossy()
            .into_owned();
        assert!(
            include.contains(&toolset.dir.join("include").display().to_string()),
            "{include}"
        );
        assert!(include.contains("10.0.28000.0"), "{include}");
        assert_eq!(prepared.env.get("KEEP").unwrap(), "1");

        let bare = prepare(
            &selected(None),
            &env(),
            HostOs::Windows,
            windows(),
            &Kits(kits),
            &Nothing,
        )
        .unwrap();
        assert!(bare.sdk.is_none());
        assert_eq!(bare.env.get("INCLUDE"), None);
        assert_eq!(bare.env.get("KEEP").unwrap(), "1");

        let nowhere = root.path().join("none");
        assert!(matches!(
            prepare(
                &selected(Some(toolset)),
                &env(),
                HostOs::Windows,
                windows(),
                &Kits(nowhere),
                &Nothing
            ),
            Err(ToolchainError::NoWindowsSdk { .. })
        ));
    }

    /// What `clang -E -v -x c++ /dev/null` writes to stderr, as Ubuntu
    /// 24.04's Clang 18 does.
    const CLANG_18_VERBOSE: &str = r#"Ubuntu clang version 18.1.3 (1ubuntu1)
Target: x86_64-pc-linux-gnu
Thread model: posix
InstalledDir: /usr/bin
Found candidate GCC installation: /usr/bin/../lib/gcc/x86_64-linux-gnu/13
Selected GCC installation: /usr/bin/../lib/gcc/x86_64-linux-gnu/13
Candidate multilib: .;@m64
Selected multilib: .;@m64
 (in-process)
 "/usr/lib/llvm-18/bin/clang" -cc1 -triple x86_64-pc-linux-gnu -E -disable-free -clear-ast-before-backend -main-file-name null -mrelocation-model pic -pic-level 2 -pic-is-pie -mframe-pointer=all -fmath-errno -ffp-contract=on -fno-rounding-math -mconstructor-aliases -funwind-tables=2 -target-cpu x86-64 -tune-cpu generic -debugger-tuning=gdb -fdebug-compilation-dir=/usr/bin -v -fcoverage-compilation-dir=/usr/bin -resource-dir /usr/lib/llvm-18/lib/clang/18 -internal-isystem /usr/bin/../lib/gcc/x86_64-linux-gnu/13/../../../../include/c++/13 -internal-isystem /usr/lib/llvm-18/lib/clang/18/include -internal-isystem /usr/local/include -internal-externc-isystem /usr/include/x86_64-linux-gnu -internal-externc-isystem /usr/include -fdeprecated-macro -ferror-limit 19 -fgnuc-version=4.2.1 -fcxx-exceptions -fexceptions -o - -x c++ /dev/null
clang -cc1 version 18.1.3 based upon LLVM 18.1.3 default target x86_64-pc-linux-gnu
ignoring nonexistent directory "/usr/bin/../lib/gcc/x86_64-linux-gnu/13/../../../../x86_64-linux-gnu/include"
ignoring nonexistent directory "/include"
#include "..." search starts here:
#include <...> search starts here:
 /usr/bin/../lib/gcc/x86_64-linux-gnu/13/../../../../include/c++/13
 /usr/bin/../lib/gcc/x86_64-linux-gnu/13/../../../../include/x86_64-linux-gnu/c++/13
 /usr/bin/../lib/gcc/x86_64-linux-gnu/13/../../../../include/c++/13/backward
 /usr/lib/llvm-18/lib/clang/18/include
 /usr/local/include
 /usr/include/x86_64-linux-gnu
 /usr/include
End of search list.
"#;

    /// Responds to `-E -v` as a Linux Clang would, and only when run in its own
    /// directory with its messages untranslated; `fails` makes it exit with
    /// an error, and `stderr` replaces what it writes.
    struct LinuxClang {
        fails: bool,
        stderr: Option<&'static str>,
        asked: std::cell::Cell<u32>,
        /// What `-print-runtime-dir` prints.
        runtime: Option<PathBuf>,
        /// How often `-print-runtime-dir` was asked.
        runtime_asked: std::cell::Cell<u32>,
        /// Whether `-print-runtime-dir` fails.
        runtime_fails: bool,
        /// What `readelf -rW` prints for AddressSanitizer's runtime.
        relocations: &'static str,
        /// What it prints for ThreadSanitizer's.
        tsan_relocations: &'static str,
    }

    impl LinuxClang {
        fn answering() -> LinuxClang {
            LinuxClang {
                fails: false,
                stderr: None,
                asked: Default::default(),
                runtime: None,
                runtime_asked: Default::default(),
                runtime_fails: false,
                relocations: "",
                tsan_relocations: "",
            }
        }
    }

    impl Runner for LinuxClang {
        fn run(&self, program: &Path, args: &[&OsStr], _: &Env) -> std::io::Result<crate::Output> {
            assert_eq!(
                program,
                Path::new("readelf"),
                "Clang is asked in its own directory"
            );
            assert_eq!(args[0], OsStr::new("-rW"));
            // Each runtime answers for itself, so a check that reads the
            // wrong file is caught.
            let file = args[1].to_string_lossy();
            let text = if file.contains("tsan") {
                self.tsan_relocations
            } else {
                self.relocations
            };
            Ok(crate::Output {
                success: true,
                stdout: text.as_bytes().to_vec(),
                stderr: Vec::new(),
            })
        }

        fn run_in(
            &self,
            program: &Path,
            args: &[&OsStr],
            env: &Env,
            cwd: &Path,
        ) -> std::io::Result<crate::Output> {
            assert_eq!(Some(cwd), program.parent());
            assert_eq!(env.get("LC_ALL"), Some(OsStr::new("C")));
            assert_eq!(env.get("LANGUAGE"), None);
            if args == [OsStr::new("-print-runtime-dir")] {
                self.runtime_asked.set(self.runtime_asked.get() + 1);
                let dir = self.runtime.clone().unwrap_or_default();
                return Ok(crate::Output {
                    success: !self.runtime_fails,
                    stdout: format!("{}\n", dir.display()).into_bytes(),
                    stderr: Vec::new(),
                });
            }
            self.asked.set(self.asked.get() + 1);
            assert_eq!(args, ["-E", "-v", "-x", "c++", "/dev/null"].map(OsStr::new));
            let stderr = match (self.stderr, self.fails) {
                (Some(stderr), _) => stderr,
                (None, true) => "clang: error: no such file",
                (None, false) => CLANG_18_VERBOSE,
            };
            Ok(crate::Output {
                success: !self.fails,
                stdout: b"# 1 \"/dev/null\"\n".to_vec(),
                stderr: stderr.as_bytes().to_vec(),
            })
        }
    }

    /// Linux clang is asked where its shared sanitizer runtimes are, and
    /// each runtime counts only when its file is there, under either of
    /// LLVM's names, and `readelf` lists a relocation for its own
    /// `__<runtime>_default_options`, so a program's own options take
    /// effect; a runtime without one (Ubuntu's clang 18), a failed answer or
    /// an empty directory leave none, and the static runtime is linked
    /// (`docs/en/specs/build.md`, "Sanitizers").
    ///
    /// Mutations:
    /// - keep a runtime without the relocation
    /// - keep a directory that holds no runtime, or a failed answer
    /// - read AddressSanitizer's file for ThreadSanitizer's answer
    /// - keep the directory only when AddressSanitizer's runtime counts
    /// - look for one of the two names only
    ///
    /// Each makes this test fail.
    #[test]
    fn a_linux_clang_names_its_shared_sanitizer_runtime() {
        let linux = Target::native(HostOs::Linux).unwrap();
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("lib/clang/22/lib/linux");
        std::fs::create_dir_all(&dir).unwrap();
        let empty = root.path().join("empty");
        std::fs::create_dir_all(&empty).unwrap();
        const ASAN: &str = "000000123 000000a07 R_X86_64_JUMP_SLOT 0 __asan_default_options + 0\n";
        const TSAN: &str = "000000124 000000a08 R_X86_64_JUMP_SLOT 0 __tsan_default_options + 0\n";
        let ask = |runtime: &Path, runtime_fails: bool, relocations, tsan_relocations| {
            let run = LinuxClang {
                runtime: Some(runtime.to_owned()),
                runtime_fails,
                relocations,
                tsan_relocations,
                ..LinuxClang::answering()
            };
            let selected = Selected {
                kind: CompilerKind::Clang,
                executable: "/usr/bin/clang".into(),
                ..selected(None)
            };
            let prepared = prepare(
                &selected,
                &env(),
                HostOs::Linux,
                linux,
                &Kits(PathBuf::new()),
                &run,
            );
            (
                prepared
                    .ok()
                    .and_then(|p| p.sanitizer_runtime)
                    .map(|r| (r.dir, r.address, r.thread)),
                run.runtime_asked.get(),
            )
        };
        let found = |address, thread| Some((dir.clone(), address, thread));
        std::fs::write(dir.join("libclang_rt.asan-x86_64.so"), "").unwrap();
        assert_eq!(ask(&dir, false, ASAN, ""), (found(true, false), 1));
        assert_eq!(ask(&dir, false, "", "").0, None);
        assert_eq!(ask(&empty, false, ASAN, TSAN).0, None);
        assert_eq!(ask(&dir, true, ASAN, TSAN).0, None);
        // ThreadSanitizer's runtime, under LLVM's per-target name, answering
        // for itself: alone it keeps the directory.
        std::fs::write(dir.join("libclang_rt.tsan.so"), "").unwrap();
        assert_eq!(ask(&dir, false, ASAN, TSAN).0, found(true, true));
        assert_eq!(ask(&dir, false, "", TSAN).0, found(false, true));
        assert_eq!(ask(&dir, false, ASAN, "").0, found(true, false));
    }

    /// A Clang building for Linux is asked where its system headers are,
    /// and they are its include directories, in its order with `..`
    /// resolved, so the build's records see them; a Clang that cannot list
    /// them is an error naming it. On Windows Clang is not queried.
    ///
    /// Mutation: leave the Linux arm with no include directories, query a
    /// Windows Clang, or take a failed query as an empty list; this test
    /// fails.
    #[test]
    fn a_linux_clang_lists_its_own_system_headers() {
        let linux = Target::native(HostOs::Linux).unwrap();
        let clang = Selected {
            kind: CompilerKind::Clang,
            executable: "/usr/bin/clang".into(),
            ..selected(None)
        };
        let run = LinuxClang::answering();
        let prepared = prepare(
            &clang,
            &env(),
            HostOs::Linux,
            linux,
            &Kits(PathBuf::new()),
            &run,
        )
        .unwrap();
        assert_eq!(
            prepared.include_dirs(),
            [
                "/usr/include/c++/13",
                "/usr/include/x86_64-linux-gnu/c++/13",
                "/usr/include/c++/13/backward",
                "/usr/lib/llvm-18/lib/clang/18/include",
                "/usr/local/include",
                "/usr/include/x86_64-linux-gnu",
                "/usr/include",
            ]
            .map(PathBuf::from)
        );
        assert!(prepared.sdk.is_none() && prepared.gcc.is_none());
        // The PATH it was given is kept, where a rule's program is looked
        // for first (`docs/en/specs/build.md`, "Custom rules").
        let given = prepare(
            &clang,
            &env().with("PATH", "/opt/tools/bin".into()),
            HostOs::Linux,
            linux,
            &Kits(PathBuf::new()),
            &run,
        )
        .unwrap();
        assert_eq!(given.user_path.as_deref(), Some("/opt/tools/bin".as_ref()));

        let broken = LinuxClang {
            fails: true,
            ..LinuxClang::answering()
        };
        let err = prepare(
            &clang,
            &env(),
            HostOs::Linux,
            linux,
            &Kits(PathBuf::new()),
            &broken,
        )
        .unwrap_err();
        assert!(
            matches!(&err, ToolchainError::DriverUnreadable { compiler: "clang", output, .. }
                if output.contains("no such file")),
            "{err:?}"
        );

        let on_windows = LinuxClang::answering();
        let prepared = prepare(
            &clang,
            &env(),
            HostOs::Windows,
            windows(),
            &Kits(PathBuf::new()),
            &on_windows,
        )
        .unwrap();
        assert!(prepared.include_dirs().is_empty());
        assert_eq!(on_windows.asked.get(), 0);
    }

    fn linux_clang() -> Selected {
        Selected {
            kind: CompilerKind::Clang,
            executable: "/usr/bin/clang".into(),
            ..selected(None)
        }
    }

    /// Clang is asked with its messages untranslated whatever the user's
    /// locale: `LC_ALL=C`, and no `LANGUAGE`, which GNU gettext reads
    /// before `LC_ALL` and would translate the list's markers.
    ///
    /// Mutation: drop `.without(&["LANGUAGE"])` from `driver_include`; this
    /// test fails.
    #[test]
    fn clang_is_asked_without_the_user_s_language() {
        let env = Env::from_pairs(
            [
                ("LANGUAGE".into(), "ja".into()),
                ("LC_ALL".into(), "ja_JP.UTF-8".into()),
            ],
            NameCase::Sensitive,
        );
        let run = LinuxClang::answering();
        prepare(
            &linux_clang(),
            &env,
            HostOs::Linux,
            Target::native(HostOs::Linux).unwrap(),
            &Kits(PathBuf::new()),
            &run,
        )
        .unwrap();
        assert_eq!(run.asked.get(), 1);
    }

    /// On Linux only `clang` is asked for its header list: cl and
    /// clang-cl build for Windows only, and GCC is asked by
    /// `crate::gcc::install` instead.
    ///
    /// Mutation: ask `Clang | ClangCl` (or any other kind) on Linux; this
    /// test fails.
    #[test]
    fn only_clang_is_asked_for_its_headers_on_linux() {
        for kind in [CompilerKind::Msvc, CompilerKind::ClangCl] {
            let run = LinuxClang::answering();
            let prepared = prepare(
                &Selected {
                    kind,
                    ..linux_clang()
                },
                &env(),
                HostOs::Linux,
                Target::native(HostOs::Linux).unwrap(),
                &Kits(PathBuf::new()),
                &run,
            )
            .unwrap();
            assert_eq!(run.asked.get(), 0, "{kind:?}");
            assert!(prepared.driver_include.is_empty(), "{kind:?}");
        }
    }

    /// A Clang that exits with success but writes no search list it can
    /// be read from is an error naming it, not a Clang with no system
    /// headers, whose records would then miss every one.
    ///
    /// Mutation: take unreadable output as an empty list; this test
    /// fails.
    #[test]
    fn a_zero_exit_with_no_search_list_is_an_error() {
        let run = LinuxClang {
            stderr: Some("clang version 18.1.3\nTarget: x86_64-pc-linux-gnu\n"),
            ..LinuxClang::answering()
        };
        let err = prepare(
            &linux_clang(),
            &env(),
            HostOs::Linux,
            Target::native(HostOs::Linux).unwrap(),
            &Kits(PathBuf::new()),
            &run,
        )
        .unwrap_err();
        assert!(
            matches!(&err, ToolchainError::DriverUnreadable { compiler: "clang", output, .. }
                if output.contains("Target: x86_64-pc-linux-gnu")),
            "{err:?}"
        );
    }

    /// Responds as a GCC whose libraries are in `libs` would, and only when
    /// run in its own directory with its messages untranslated.
    struct Answers {
        libs: PathBuf,
    }

    impl Runner for Answers {
        fn run(&self, _: &Path, _: &[&OsStr], _: &Env) -> std::io::Result<crate::Output> {
            panic!("GCC is asked in its own directory")
        }

        fn run_in(
            &self,
            program: &Path,
            args: &[&OsStr],
            env: &Env,
            cwd: &Path,
        ) -> std::io::Result<crate::Output> {
            assert_eq!(Some(cwd), program.parent());
            assert_eq!(env.get("LC_ALL"), Some(OsStr::new("C")));
            let ok = |stdout: String, stderr: &str| crate::Output {
                success: true,
                stdout: stdout.into_bytes(),
                stderr: stderr.as_bytes().to_vec(),
            };
            Ok(match args[0].to_str().unwrap() {
                "-E" => ok(
                    String::new(),
                    "ignoring nonexistent directory \"x\"\n\
                     #include \"...\" search starts here:\n\
                     #include <...> search starts here:\n \
                     C:/m/lib/gcc/x86_64-w64-mingw32/16.2.0/../../../../include/c++/16.2.0\n \
                     C:/m/include\n\
                     End of search list.\n",
                ),
                "-print-search-dirs" => ok(
                    format!(
                        "install: C:/m/\nlibraries: ={}\n",
                        std::env::join_paths([Path::new("/nowhere"), &self.libs])
                            .unwrap()
                            .to_string_lossy()
                    ),
                    "",
                ),
                other => panic!("asked {other}"),
            })
        }
    }

    /// GCC runs with its own directory first on `PATH` and the rest kept,
    /// and with no MSVC environment; no other compiler's `PATH` changes.
    /// Its include directories, as it lists them with `..` resolved, are its
    /// system ones, and its runtime files found in its library directories
    /// identify its commands.
    ///
    /// Mutations:
    /// - give GCC the environment unchanged
    /// - put its directory on another compiler's `PATH`
    /// - leave its include directories out
    /// - keep the `..`
    /// - leave a runtime file (`libstdc++exp.a` among them) out of the
    ///   identity
    ///
    /// Each makes this test fail.
    #[test]
    fn gcc_finds_its_own_dlls() {
        let path = |dirs: &[&str]| std::env::join_paths(dirs).unwrap();
        let env = Env::from_pairs(
            [("PATH".into(), path(&["/Windows"]))],
            NameCase::Insensitive,
        );
        let gcc = Selected {
            kind: CompilerKind::Gcc,
            executable: "/msys64/ucrt64/bin/gcc.exe".into(),
            ..selected(None)
        };
        let libs = tempfile::tempdir().unwrap();
        std::fs::write(libs.path().join("libstdc++.a"), "x").unwrap();
        std::fs::write(libs.path().join("libstdc++exp.a"), "x").unwrap();
        let answers = Answers {
            libs: libs.path().to_owned(),
        };
        let prepared = prepare(
            &gcc,
            &env,
            HostOs::Windows,
            windows(),
            &Kits("C:/nowhere".into()),
            &answers,
        )
        .unwrap();
        assert_eq!(
            prepared.include_dirs(),
            [
                PathBuf::from("C:/m/include/c++/16.2.0"),
                PathBuf::from("C:/m/include")
            ]
        );
        let identity = prepared.identity("16.2.0");
        let runtime: Vec<&OsString> = identity[5..].iter().collect();
        assert_eq!(runtime.len(), 2, "{identity:?}");
        for (stamp, file) in runtime.iter().zip(["libstdc++.a", "libstdc++exp.a"]) {
            let stamp = stamp.to_string_lossy();
            assert!(
                stamp.starts_with(&format!("{} 1 ", libs.path().join(file).display())),
                "{stamp}"
            );
        }

        assert_eq!(
            prepared.env.get("PATH"),
            Some(path(&["/msys64/ucrt64/bin", "/Windows"]).as_os_str())
        );
        assert!(prepared.sdk.is_none());
        for kind in [
            CompilerKind::Msvc,
            CompilerKind::Clang,
            CompilerKind::ClangCl,
        ] {
            let other = Selected {
                kind,
                ..gcc.clone()
            };
            let prepared = prepare(
                &other,
                &env,
                HostOs::Windows,
                windows(),
                &Kits("C:/nowhere".into()),
                &Nothing,
            )
            .unwrap();
            assert_eq!(prepared.env.get("PATH"), env.get("PATH"), "{kind:?}");
        }
    }

    /// A temporary directory that is not ASCII is given to GCC by its
    /// ASCII short name, as both `TMP` and `TEMP`, whichever named it; an
    /// ASCII one, or one without a short name, is left as it is.
    ///
    /// Mutation: leave it as it is, or set only `TMP`; this test fails.
    #[cfg(windows)]
    #[test]
    fn gcc_gets_the_temporary_directory_s_short_name() {
        let root = tempfile::tempdir().unwrap();
        let japanese = root.path().join("一時");
        std::fs::create_dir(&japanese).unwrap();
        let ascii = Env::from_pairs([("TMP".into(), "C:/tmp".into())], NameCase::Insensitive);
        assert_eq!(ascii_temp(ascii.clone()).get("TMP"), ascii.get("TMP"));
        let Some(short) = crate::short_path::ascii_short_path(&japanese) else {
            return;
        };
        let env = Env::from_pairs(
            [("TEMP".into(), japanese.clone().into_os_string())],
            NameCase::Insensitive,
        );
        let given = ascii_temp(env);
        assert_eq!(given.get("TMP"), Some(short.as_os_str()));
        assert_eq!(given.get("TEMP"), Some(short.as_os_str()));
    }

    /// Off Windows nothing looks for Visual Studio.
    ///
    /// Mutation: look for Visual Studio on every host; this test fails.
    #[test]
    fn other_hosts_look_for_no_visual_studio() {
        let detected = detect(
            &env(),
            HostOs::Linux,
            &ExplicitPaths::default(),
            None,
            &Needed::every(),
            &Nothing,
        );
        assert!(
            matches!(detected.installs, Ok(ref v) if v.is_empty()),
            "{detected:?}"
        );
        assert!(
            matches!(detected.llvm, Ok(ref v) if v.is_empty()),
            "{detected:?}"
        );
    }

    /// Stands in for vswhere, cl.exe and clang with canned output.
    struct Canned(Vec<(&'static str, Vec<u8>)>);
    impl Runner for Canned {
        fn run(&self, program: &Path, _a: &[&OsStr], _e: &Env) -> std::io::Result<crate::Output> {
            let program = program.to_string_lossy().replace('\\', "/");
            self.0
                .iter()
                .find(|(suffix, _)| program.ends_with(suffix))
                .map(|(_, stdout)| crate::Output {
                    success: true,
                    stdout: stdout.clone(),
                    stderr: Vec::new(),
                })
                .ok_or_else(|| std::io::Error::other("not answered"))
        }
    }

    /// On Windows, the Visual Studio found is searched for its bundled LLVM:
    /// with nothing on `PATH` and no `%ProgramFiles%\LLVM`, the clang
    /// Visual Studio ships is found.
    ///
    /// Mutation: search LLVM without the installations found; this test
    /// fails.
    #[test]
    fn the_llvm_visual_studio_bundles_is_found() {
        let root = tempfile::tempdir().unwrap();
        let installer = root.path().join("x86/Microsoft Visual Studio/Installer");
        std::fs::create_dir_all(&installer).unwrap();
        std::fs::write(installer.join("vswhere.exe"), "").unwrap();
        let vs = root.path().join("VS");
        let cl_dir = vs.join("VC/Tools/MSVC/14.52.1/bin/Hostx64/x64");
        let llvm_dir = vs.join("VC/Tools/Llvm/x64/bin");
        for dir in [&cl_dir, &llvm_dir] {
            std::fs::create_dir_all(dir).unwrap();
        }
        std::fs::write(cl_dir.join("cl.exe"), "").unwrap();
        std::fs::write(llvm_dir.join("clang.exe"), "").unwrap();
        let vswhere = serde_json::to_vec(&serde_json::json!([{
            "installationPath": vs,
            "isPrerelease": false,
            "isComplete": true,
            "isLaunchable": true,
        }]))
        .unwrap();
        let run = Canned(vec![
            ("vswhere.exe", vswhere),
            (
                "cl.exe",
                b"Microsoft (R) C/C++ Optimizing Compiler Version 19.52.1 for x64".to_vec(),
            ),
            (
                "clang.exe",
                b"clang version 22.1.3\nTarget: x86_64-pc-windows-msvc\n".to_vec(),
            ),
        ]);
        let env = Env::from_pairs(
            [(
                "ProgramFiles(x86)".into(),
                root.path().join("x86").into_os_string(),
            )],
            NameCase::Insensitive,
        );
        let detected = detect(
            &env,
            HostOs::Windows,
            &ExplicitPaths::default(),
            None,
            &Needed::every(),
            &run,
        );
        assert_eq!(detected.installs.unwrap().len(), 1);
        let llvm = detected.llvm.unwrap();
        assert_eq!(llvm.len(), 1, "{llvm:?}");
        assert_eq!(llvm[0].path, llvm_dir.join("clang.exe"));
    }

    /// A Visual Studio with cl and its bundled clang, clang-format and
    /// clang-tidy, and a runner that answers for each and notes the file
    /// names it ran.
    fn every_tool() -> (tempfile::TempDir, Env, Canned) {
        let root = tempfile::tempdir().unwrap();
        let installer = root.path().join("x86/Microsoft Visual Studio/Installer");
        std::fs::create_dir_all(&installer).unwrap();
        std::fs::write(installer.join("vswhere.exe"), "").unwrap();
        let vs = root.path().join("VS");
        let cl_dir = vs.join("VC/Tools/MSVC/14.52.1/bin/Hostx64/x64");
        let llvm_dir = vs.join("VC/Tools/Llvm/x64/bin");
        for dir in [&cl_dir, &llvm_dir] {
            std::fs::create_dir_all(dir).unwrap();
        }
        std::fs::write(cl_dir.join("cl.exe"), "").unwrap();
        for tool in ["clang.exe", "clang-format.exe", "clang-tidy.exe"] {
            std::fs::write(llvm_dir.join(tool), "").unwrap();
        }
        let vswhere = serde_json::to_vec(&serde_json::json!([{
            "installationPath": vs,
            "isPrerelease": false,
            "isComplete": true,
            "isLaunchable": true,
        }]))
        .unwrap();
        let run = Canned(vec![
            ("vswhere.exe", vswhere),
            (
                "cl.exe",
                b"Microsoft (R) C/C++ Optimizing Compiler Version 19.52.1 for x64".to_vec(),
            ),
            (
                "clang.exe",
                b"clang version 22.1.3\nTarget: x86_64-pc-windows-msvc\n".to_vec(),
            ),
            (
                "clang-format.exe",
                b"clang-format version 22.1.3\n".to_vec(),
            ),
            (
                "clang-tidy.exe",
                b"LLVM (http://llvm.org/):\n  LLVM version 22.1.3\n".to_vec(),
            ),
        ]);
        let env = Env::from_pairs(
            [(
                "ProgramFiles(x86)".into(),
                root.path().join("x86").into_os_string(),
            )],
            NameCase::Insensitive,
        );
        (root, env, run)
    }

    /// A runner that notes the file name of each program it runs.
    struct Noting<'a>(&'a dyn Runner, std::sync::Mutex<Vec<String>>);
    impl Runner for Noting<'_> {
        fn run(
            &self,
            program: &Path,
            args: &[&OsStr],
            env: &Env,
        ) -> std::io::Result<crate::Output> {
            (self.1.lock().unwrap())
                .push(program.file_name().unwrap().to_string_lossy().into_owned());
            self.0.run(program, args, env)
        }
    }

    /// Detection runs only what is wanted: Visual Studio's vswhere and cl
    /// for a compiler that uses its toolset or for an LLVM tool it may
    /// bundle, the LLVM tool a Clang is found as, and clang-format or
    /// clang-tidy only when the command runs them
    /// (`docs/en/specs/toolchain.md`, "Detection").
    ///
    /// Mutations:
    /// - look for every LLVM tool whatever is wanted
    /// - look for Visual Studio whatever is wanted
    /// - look for Visual Studio only for a compiler that uses its toolset
    /// - search GCC on macOS, never, or when it is not wanted
    ///
    /// Each makes this test fail.
    #[test]
    fn detection_runs_only_what_is_needed() {
        let (_root, env, canned) = every_tool();
        let ran = |needed: Needed| {
            let run = Noting(&canned, std::sync::Mutex::new(Vec::new()));
            detect(
                &env,
                HostOs::Windows,
                &ExplicitPaths::default(),
                None,
                &needed,
                &run,
            );
            let ran: std::collections::BTreeSet<String> =
                run.1.into_inner().unwrap().into_iter().collect();
            ran.into_iter().collect::<Vec<_>>()
        };
        assert_eq!(
            ran(Needed::compilers([CompilerKind::Msvc])),
            ["cl.exe", "vswhere.exe"]
        );
        assert_eq!(
            ran(Needed::compilers([CompilerKind::Clang])),
            ["cl.exe", "clang.exe", "vswhere.exe"]
        );
        // GCC, wanted, is searched: its configured copy is asked for its
        // version. On macOS nothing is run for it, since `/usr/bin/gcc` is
        // Apple Clang's shim and opens a dialog (`toolchain.md`, "macOS").
        let gcc = _root.path().join("gcc-configured.exe");
        std::fs::write(&gcc, "").unwrap();
        let ran_gcc = |host: HostOs, needed: Needed| {
            let run = Noting(&canned, std::sync::Mutex::new(Vec::new()));
            detect(
                &env,
                host,
                &ExplicitPaths::default(),
                Some(&gcc),
                &needed,
                &run,
            );
            run.1.into_inner().unwrap()
        };
        for host in [HostOs::Windows, HostOs::Linux] {
            let ran = ran_gcc(host, Needed::compilers([CompilerKind::Gcc]));
            assert!(
                ran.iter().any(|p| p == "gcc-configured.exe"),
                "{host:?}: {ran:?}"
            );
        }
        assert!(ran_gcc(HostOs::Macos, Needed::compilers([CompilerKind::Gcc])).is_empty());
        assert!(
            !ran_gcc(HostOs::Linux, Needed::compilers([CompilerKind::Clang]))
                .iter()
                .any(|p| p == "gcc-configured.exe")
        );
        // Visual Studio too, for the clang-format it bundles.
        assert_eq!(
            ran(Needed::only_tool(Tool::ClangFormat)),
            ["cl.exe", "clang-format.exe", "vswhere.exe"]
        );
        assert_eq!(
            ran(Needed::compilers([CompilerKind::Msvc]).with_tool(Tool::ClangTidy)),
            ["cl.exe", "clang-tidy.exe", "vswhere.exe"]
        );
        // Whether GCC is found on this test's `PATH` depends on the OS
        // the test runs on; its search is held by the configured copy
        // above.
        let mut every = ran(Needed::every());
        every.retain(|p| p != "gcc.exe");
        assert_eq!(
            every,
            [
                "cl.exe",
                "clang-format.exe",
                "clang-tidy.exe",
                "clang.exe",
                "vswhere.exe"
            ]
        );
    }

    /// Each compiler found as an LLVM tool is found as its own, and a
    /// compiler that is not one asks for no LLVM tool; a kind not needed
    /// was not looked for, so it is never reported as not found.
    ///
    /// Mutations:
    /// - find clang-cl or Apple Clang as another tool, or as none
    /// - take a kind not needed as looked for
    ///
    /// Each makes this test fail.
    #[test]
    fn a_compiler_is_looked_for_as_its_own_tool() {
        for (kind, tool) in [
            (CompilerKind::Clang, Some(Tool::Clang)),
            (CompilerKind::ClangCl, Some(Tool::ClangCl)),
            (CompilerKind::AppleClang, Some(Tool::AppleClang)),
            (CompilerKind::Msvc, None),
            (CompilerKind::Gcc, None),
        ] {
            let needed = Needed::compilers([kind]);
            let looked: Vec<Tool> = (Tool::ALL.into_iter())
                .filter(|&t| needed.looks_for_llvm(t))
                .collect();
            assert_eq!(looked, tool.into_iter().collect::<Vec<_>>(), "{kind:?}");
        }
        let detected = detect(
            &Env::from_pairs([], NameCase::Insensitive),
            HostOs::Linux,
            &ExplicitPaths::default(),
            None,
            &Needed::compilers([CompilerKind::Gcc]),
            &Nothing,
        );
        assert!(!detected.looked_for(CompilerKind::Clang));
    }

    /// A path written in `[toolchain.paths]` for a tool the command does not
    /// look for is not checked: a missing clang-tidy does not stop a
    /// command that does not run it, and still stops one that does
    /// (`docs/en/specs/toolchain.md`, "Detection").
    ///
    /// Mutation: check every configured path whatever is wanted; this test
    /// fails.
    #[test]
    fn a_configured_tool_is_checked_only_by_the_commands_that_want_it() {
        let (root, env, canned) = every_tool();
        let explicit = ExplicitPaths {
            clang_tidy: Some(root.path().join("missing").join("clang-tidy.exe")),
            ..ExplicitPaths::default()
        };
        let llvm =
            |needed: Needed| detect(&env, HostOs::Windows, &explicit, None, &needed, &canned).llvm;
        assert!(llvm(Needed::compilers([CompilerKind::Msvc])).is_ok());
        assert!(matches!(
            llvm(Needed::compilers([CompilerKind::Msvc]).with_tool(Tool::ClangTidy)),
            Err(ToolchainError::ConfiguredToolMissing { .. })
        ));
    }

    /// Variables that add compiler or linker options unseen are left out of
    /// the build's environment, with or without a toolset, and named so the
    /// build can warn; others are kept.
    ///
    /// Mutation: keep any of them (GCC's `LIBRARY_PATH` among them), or
    /// name one that was not set; this test fails.
    #[test]
    fn option_variables_are_left_out_and_named() {
        let env = Env::from_pairs(
            [
                ("cl".into(), "/DX".into()),
                ("_LINK_".into(), "/STACK:1".into()),
                ("CPATH".into(), "C:/x".into()),
                ("LIBRARY_PATH".into(), "C:/lib".into()),
                ("KEEP".into(), "1".into()),
            ],
            NameCase::Insensitive,
        );
        let prepared = prepare(
            &selected(None),
            &env,
            HostOs::Windows,
            windows(),
            &Kits(PathBuf::new()),
            &Nothing,
        )
        .unwrap();
        assert_eq!(prepared.ignored, ["CL", "_LINK_", "CPATH", "LIBRARY_PATH"]);
        for name in Child::Compiler.warned() {
            assert_eq!(prepared.env.get(name), None, "{name}");
        }
        assert_eq!(prepared.env.get("KEEP").unwrap(), "1");
    }

    /// What preparing the compiler's environment sets reaches a recipe's
    /// CMake too: CMake's cleaning ([`Child::Cmake`]) runs on the prepared
    /// environment and leaves out the families CMake reads (`*_ROOT`,
    /// `*_DIR`, `CMAKE_*`), so a toolset's variable named like one would be
    /// silently lost from recipe builds (`docs/en/specs/
    /// dependencies.md`, "Building").
    ///
    /// Mutation: have preparing set a variable CMake's cleaning removes
    /// (`ANDROID_NDK_ROOT`), or clean CMake's environment before the
    /// toolset is applied; this test fails.
    #[test]
    fn what_preparing_sets_reaches_a_recipe_s_cmake() {
        let root = tempfile::tempdir().unwrap();
        let kits = root.path().join("Kits");
        complete_sdk(&kits, "10.0.28000.0");
        let toolset = MsvcToolset {
            dir: root.path().join("VS/VC/Tools/MSVC/14.52.1"),
            cl_version: Version {
                major: 19,
                minor: 52,
                patch: 1,
            },
        };
        let env = env();
        let prepared = prepare(
            &selected(Some(toolset)),
            &env,
            HostOs::Windows,
            windows(),
            &Kits(kits),
            &Nothing,
        )
        .unwrap();
        let cmake = child_env(&prepared.env, Child::Cmake).env;
        let set: Vec<String> = prepared
            .env
            .vars()
            .filter(|(name, value)| env.get(&name.to_string_lossy()) != Some(*value))
            .map(|(name, _)| name.to_string_lossy().into_owned())
            .collect();
        assert!(set.iter().any(|name| name == "INCLUDE"), "{set:?}");
        for name in &set {
            assert_eq!(cmake.get(name), prepared.env.get(name), "{name}");
        }
    }

    /// A search that did not run, or failed, looked for nothing, so doctor
    /// prints no line for it; Visual Studio is always looked for.
    ///
    /// Mutation: return true for GCC when it was not searched, or for LLVM
    /// when its search failed; this test fails.
    #[test]
    fn only_a_search_that_ran_and_succeeded_looked_for_anything() {
        let missing = || ToolchainError::ConfiguredToolMissing {
            setting: "[toolchain.paths] clang".to_owned(),
            path: PathBuf::from("C:/nowhere/clang.exe"),
        };
        let detected = |llvm_ok: bool, gcc: Option<bool>| Detected {
            installs: Ok(Vec::new()),
            llvm: if llvm_ok {
                Ok(Vec::new())
            } else {
                Err(missing())
            },
            gcc: gcc.map(|ok| if ok { Ok(Vec::new()) } else { Err(missing()) }),
            needed: Needed::every(),
        };
        let looked = |d: &Detected| -> Vec<bool> {
            CompilerKind::ALL.iter().map(|&k| d.looked_for(k)).collect()
        };
        assert_eq!(
            looked(&detected(true, Some(true))),
            [true, true, true, true, true]
        );
        assert_eq!(
            looked(&detected(true, None)),
            [true, true, true, false, true]
        );
        assert_eq!(
            looked(&detected(false, Some(false))),
            [true, false, false, false, false]
        );
    }

    /// On macOS a command is also identified by the compiler's first
    /// `--version` line, which carries Apple's build number, the SDK's
    /// version and `MACOSX_DEPLOYMENT_TARGET`, and each reaches the
    /// identity (`toolchain.md`, "macOS").
    ///
    /// Mutation: leave out any of the three, or leave `macos_identity` out
    /// of `identity`; this test fails.
    #[test]
    fn a_macos_command_is_identified_by_its_build_sdk_and_target() {
        struct Says;
        impl Runner for Says {
            fn run(&self, program: &Path, _: &[&OsStr], _: &Env) -> std::io::Result<crate::Output> {
                let stdout = if program.ends_with("xcrun") {
                    "15.2\n"
                } else {
                    "Apple clang version 16.0.0 (clang-1600.0.26.6)\nTarget: arm64-apple-darwin24.1.0\n"
                };
                Ok(crate::Output {
                    success: true,
                    stdout: stdout.into(),
                    stderr: Vec::new(),
                })
            }
        }
        let env = Env::from_pairs(
            [("MACOSX_DEPLOYMENT_TARGET".into(), "13.0".into())],
            NameCase::Sensitive,
        );
        let got = macos_identity(Path::new("/usr/bin/clang"), HostOs::Macos, &env, &Says).unwrap();
        let want = [
            "Apple clang version 16.0.0 (clang-1600.0.26.6)",
            "15.2",
            "13.0",
        ]
        .map(OsString::from);
        assert_eq!(got, want);
        let prepared = Prepared {
            env: Env::default(),
            user_path: None,
            sdk: None,
            ignored: Vec::new(),
            gcc: None,
            driver_include: Vec::new(),
            bundled_include: None,
            macos_identity: got,
            sanitizer_runtime: None,
        };
        assert!(prepared.identity("16.0.0").ends_with(&want));
    }

    /// An SDK path xcrun names that is not absolute is not an SDK, and the
    /// error quotes what it printed; one that is becomes `SDKROOT`
    /// (`toolchain.md`, "macOS").
    ///
    /// Mutation: take a relative path as the SDK, or drop what xcrun
    /// printed from the error; this test fails.
    #[test]
    fn the_sdk_xcrun_names_must_be_absolute() {
        struct Names(&'static str);
        impl Runner for Names {
            fn run(&self, _: &Path, _: &[&OsStr], _: &Env) -> std::io::Result<crate::Output> {
                Ok(crate::Output {
                    success: true,
                    stdout: self.0.into(),
                    stderr: Vec::new(),
                })
            }
        }
        let refused =
            macos_sdk(Env::default(), HostOs::Macos, &Names("relative/sdk\n")).unwrap_err();
        let shown = cuno_core::CunoError::detail(&refused).join("\n");
        assert!(shown.contains("relative/sdk"), "{shown}");
        let env = macos_sdk(Env::default(), HostOs::Macos, &Names("/sdk/MacOSX.sdk\n")).unwrap();
        assert_eq!(env.get("SDKROOT"), Some(OsStr::new("/sdk/MacOSX.sdk")));
    }

    /// A runner that answers every command with `stdout`, and records
    /// what it was asked.
    struct Prints {
        stdout: String,
        asked: std::cell::RefCell<Vec<String>>,
    }
    impl Runner for Prints {
        fn run(&self, _: &Path, args: &[&OsStr], _: &Env) -> std::io::Result<crate::Output> {
            let line: Vec<String> = args
                .iter()
                .map(|a| a.to_string_lossy().into_owned())
                .collect();
            self.asked.borrow_mut().push(line.join(" "));
            Ok(crate::Output {
                success: true,
                stdout: self.stdout.clone().into_bytes(),
                stderr: Vec::new(),
            })
        }
    }

    fn prints(stdout: &str) -> Prints {
        Prints {
            stdout: stdout.to_owned(),
            asked: std::cell::RefCell::new(Vec::new()),
        }
    }

    /// The chosen linker is the driver's answer to `-print-prog-name`, and
    /// is refused where the spec says it cannot link: missing, mold with a
    /// GCC before 12.1, lld with GCC's LTO, any target but Linux
    /// (`docs/en/specs/build.md`, "The linker on Linux").
    ///
    /// Each error's help is the spec's.
    ///
    /// Mutations run, each making this test fail:
    /// - look the linker up on `PATH` instead of asking the driver first
    /// - take a driver's absolute answer that names no file
    /// - name GCC in Clang's error
    /// - change any help
    /// - take the driver's bare-name answer as found, or skip `PATH` after it
    /// - drop the GCC version check, or compare the major version alone
    /// - drop the LTO check, or apply it to Clang
    /// - accept a target that is not Linux
    #[test]
    fn the_chosen_linker_is_the_driver_s_and_is_refused_where_it_cannot_link() {
        let dir = tempfile::tempdir().unwrap();
        let mold = dir.path().join("ld.mold");
        std::fs::write(&mold, "").unwrap();
        let found = prints(&format!("{}\n", mold.display()));
        let missing = prints("ld.mold\n");
        let linux = Target::native(HostOs::Linux).unwrap();
        let gcc = |major, minor| Selected {
            kind: CompilerKind::Gcc,
            executable: "/usr/bin/gcc".into(),
            version: Version {
                major,
                minor,
                patch: 0,
            },
            ..selected(None)
        };
        let env = Env::default();
        let ask = |s: &Selected, target, linker, lto, run: &Prints| {
            chosen_linker(
                s,
                target,
                linker,
                lto,
                "release",
                &env,
                HostOs::Windows,
                run,
            )
        };
        assert_eq!(
            ask(&gcc(13, 3), linux, Linker::Default, false, &found).unwrap(),
            None
        );
        assert!(found.asked.borrow().is_empty(), "the default asks nothing");
        assert_eq!(
            ask(&gcc(13, 3), linux, Linker::Mold, false, &found).unwrap(),
            Some(mold.clone())
        );
        assert_eq!(
            found.asked.borrow().as_slice(),
            ["-print-prog-name=ld.mold"]
        );
        assert_eq!(
            ask(&linux_clang(), linux, Linker::Lld, true, &found).unwrap(),
            Some(mold.clone()),
            "Clang links its LTO with lld"
        );
        let refused = |s: &Selected, target, linker, lto, run: &Prints| {
            ask(s, target, linker, lto, run).unwrap_err().to_string()
        };
        assert_eq!(
            refused(&gcc(13, 3), linux, Linker::Mold, false, &missing),
            "linker = \"mold\" was chosen, but gcc cannot find ld.mold"
        );
        assert_eq!(
            refused(&linux_clang(), linux, Linker::Lld, false, &missing),
            "linker = \"lld\" was chosen, but clang cannot find ld.lld"
        );
        let nowhere = prints(&format!("{}\n", dir.path().join("gone").display()));
        assert!(ask(&gcc(13, 3), linux, Linker::Mold, false, &nowhere).is_err());
        let help = |s: &Selected, target, linker, lto, run: &Prints| {
            cuno_core::CunoError::help(&ask(s, target, linker, lto, run).unwrap_err())
        };
        assert_eq!(
            help(&gcc(13, 3), linux, Linker::Mold, false, &missing).as_deref(),
            Some("install mold, or set linker = \"default\"")
        );
        assert_eq!(
            help(&gcc(11, 4), linux, Linker::Mold, false, &found).as_deref(),
            Some("set linker = \"lld\", or use a newer GCC")
        );
        assert_eq!(
            help(&gcc(13, 3), linux, Linker::Lld, true, &found).as_deref(),
            Some(
                "set linker = \"mold\" or \"default\" for this profile, in [profile.release.build]"
            )
        );
        assert_eq!(
            help(
                &linux_clang(),
                Target::native(HostOs::Windows).unwrap(),
                Linker::Mold,
                false,
                &found
            )
            .as_deref(),
            Some("write it in [platform.linux.build]")
        );
        // GCC names only its own directories; collect2 also searches
        // `PATH`, as the check does. Found as a Windows host finds a
        // program, by name, so the test runs on any machine.
        let on_path = Env::from_pairs(
            [("PATH".into(), dir.path().as_os_str().to_owned())],
            NameCase::Insensitive,
        );
        assert_eq!(
            chosen_linker(
                &gcc(13, 3),
                linux,
                Linker::Mold,
                false,
                "dev",
                &on_path,
                HostOs::Windows,
                &missing
            )
            .unwrap(),
            Some(mold.clone())
        );
        for (major, minor) in [(11, 4), (12, 0)] {
            assert_eq!(
                refused(&gcc(major, minor), linux, Linker::Mold, false, &found),
                format!("linker = \"mold\" needs GCC 12.1 or later; gcc is {major}.{minor}.0")
            );
        }
        assert!(ask(&gcc(12, 1), linux, Linker::Mold, false, &found).is_ok());
        assert_eq!(
            refused(&gcc(13, 3), linux, Linker::Lld, true, &found),
            "linker = \"lld\" cannot link GCC's LTO objects (lto = true in profile `release`)"
        );
        for host in [HostOs::Windows, HostOs::Macos] {
            assert_eq!(
                refused(
                    &linux_clang(),
                    Target::native(host).unwrap(),
                    Linker::Lld,
                    false,
                    &found
                ),
                "linker = \"lld\" is only for GCC and Clang on Linux",
                "{host:?}"
            );
        }
    }

    /// Doctor names the linker with the first number of its `--version`
    /// line and its place, and without a version when it cannot read one
    /// (`docs/en/specs/commands.md`, "What `cuno doctor` prints").
    ///
    /// Mutations run, each making this test fail:
    /// - take the first word instead of the first number
    /// - read past the first line
    /// - take the version of a `--version` that failed
    /// - drop the path
    #[test]
    fn doctor_describes_the_linker_by_its_version_and_place() {
        let path = Path::new("/usr/bin/ld.lld");
        let env = Env::default();
        assert_eq!(
            linker_description(
                "lld",
                path,
                &env,
                &prints("Ubuntu LLD 18.1.3 (compatible with GNU linkers)\n")
            ),
            "lld 18.1.3 (/usr/bin/ld.lld)"
        );
        assert_eq!(
            linker_description(
                "mold",
                path,
                &env,
                &prints("mold 2.30.0 (compatible with GNU ld)\n")
            ),
            "mold 2.30.0 (/usr/bin/ld.lld)"
        );
        assert_eq!(
            linker_description("mold", path, &env, &prints("")),
            "mold (/usr/bin/ld.lld)"
        );
        assert_eq!(
            linker_description("mold", path, &env, &prints("mold\nbuilt 2026 9.9\n")),
            "mold (/usr/bin/ld.lld)"
        );
        struct Fails;
        impl Runner for Fails {
            fn run(&self, _: &Path, _: &[&OsStr], _: &Env) -> std::io::Result<crate::Output> {
                Ok(crate::Output {
                    success: false,
                    stdout: b"mold 2.30.0\n".to_vec(),
                    stderr: Vec::new(),
                })
            }
        }
        assert_eq!(
            linker_description("mold", path, &env, &Fails),
            "mold (/usr/bin/ld.lld)"
        );
    }

    /// The errors a command reports before selecting: each failed search
    /// once, Visual Studio's, then LLVM's, then GCC's, and Visual Studio's
    /// only for a compiler that uses its toolset or none named.
    ///
    /// Mutation: report Visual Studio's whatever is wanted, report LLVM's
    /// once for each LLVM kind, or leave out GCC's; this test fails.
    #[test]
    fn each_failed_search_is_reported_once_in_order() {
        let missing = |setting: &str| ToolchainError::ConfiguredToolMissing {
            setting: setting.to_owned(),
            path: PathBuf::from("nope"),
        };
        let detected = Detected {
            installs: Err(ToolchainError::NoVisualStudio),
            llvm: Err(missing("clang")),
            gcc: Some(Err(missing("gcc"))),
            needed: Needed::every(),
        };
        let shown = |wanted| -> Vec<String> {
            (detected.search_errors(wanted, HostOs::Windows).into_iter())
                .map(ToString::to_string)
                .collect()
        };
        let all = shown(None);
        assert_eq!(all.len(), 3, "{all:?}");
        assert_eq!(all[0], ToolchainError::NoVisualStudio.to_string());
        assert!(
            all[1].contains("clang") && all[2].contains("gcc"),
            "{all:?}"
        );
        assert_eq!(shown(Some(CompilerKind::Msvc)), all);
        assert_eq!(shown(Some(CompilerKind::Gcc)), all[1..]);
    }
}
