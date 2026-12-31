//! What can stop a build before a compiler runs.

use std::fmt;
use std::path::PathBuf;

use cuno_core::{CunoError, ExitClass};

/// What stops a build: a problem with the package's layout, found before
/// anything is compiled (`docs/en/specs/project-layout.md`, "Entry files and
/// package body"), a `--bin` that names no executable, or a step that failed.
#[derive(Debug)]
pub enum BuildError {
    /// Two members of a workspace built together use one dependency and
    /// would build it with different binary-compatibility settings
    /// (`docs/en/specs/manifest.md`, "What is shared").
    MembersDisagree {
        /// The dependency they share.
        shared: String,
        /// The setting that differs: `runtime`, `exceptions` or `rtti`.
        setting: &'static str,
        /// Each member, with its value of the setting as shown; boxed, so
        /// the error stays small.
        members: Box<[(String, String); 2]>,
    },
    /// One member's problem, in a command over a workspace's members, named
    /// so the user knows which `Cuno.toml` to correct.
    InMember {
        /// The member.
        package: String,
        /// Its problem.
        error: Box<BuildError>,
    },
    /// A package two members of a workspace built together use would be
    /// built differently for each: their profiles or build settings differ
    /// (`docs/en/specs/manifest.md`, "What is shared").
    BuiltDifferently {
        /// The package.
        package: String,
    },
    /// Two members of a workspace built together would make one output
    /// differently, an executable of one name for instance
    /// (`docs/en/specs/manifest.md`, "What is shared").
    SameOutput {
        /// The output.
        output: PathBuf,
        /// The packages whose steps make it.
        packages: [String; 2],
    },
    /// No entry file, nothing in `src/bin/`, no `[[bin]]`.
    NoExecutable {
        /// The default entry file looked for, as shown (`src/main.cpp`).
        default: String,
    },
    /// A source of the package body in a `header-only` library
    /// (`project-layout.md`, "Libraries").
    HeaderOnlyBody {
        /// The first such source, as shown.
        source: String,
    },
    /// A static or shared library with no source in its body
    /// (`project-layout.md`, "Libraries").
    EmptyBody {
        /// The kind, as `[lib] kind` writes it.
        kind: &'static str,
    },
    /// A `[[bin]]` path with no file.
    BinPathMissing {
        /// The executable's name.
        name: String,
        /// The path, as shown.
        path: String,
    },
    /// A `[[bin]]` path that is not a C or C++ source.
    NotASource {
        /// The executable's name.
        name: String,
        /// The path, as shown.
        path: String,
    },
    /// An entry file outside the project.
    OutsideProject {
        /// The executable's name.
        name: String,
        /// The path.
        path: PathBuf,
    },
    /// An entry file inside a directory with its own `Cuno.toml`.
    InAnotherPackage {
        /// The executable's name.
        name: String,
        /// The entry file, as shown.
        path: String,
        /// The other package's directory, as shown.
        package: String,
        /// Its manifest's name, as on disk.
        manifest: String,
    },
    /// Members built together for which different compilers are selected:
    /// a workspace uses one (`docs/en/specs/manifest.md`, "What is shared").
    DifferentCompilers {
        /// Two of them, each with its compiler as shown; boxed, as the pair
        /// would make every `BuildError` this large.
        members: Box<[(String, String); 2]>,
    },
    /// A C++20 module interface among the sources, which cuno does not
    /// build yet (`docs/en/specs/project-layout.md`, "Target files").
    ModuleInterface {
        /// The package that holds it.
        package: String,
        /// The file, as shown (`src/greet.ixx`).
        path: String,
    },
    /// `src/` or `tests/` holding its own `Cuno.toml`.
    CodeDirIsPackage {
        /// The directory, as shown (`src`).
        dir: String,
        /// Its manifest's name, as on disk.
        manifest: String,
    },
    /// Two executables with the same name.
    DuplicateName {
        /// The name.
        name: String,
        /// The two entry files, as shown.
        entries: [String; 2],
    },
    /// An executable named as a directory the build makes beside the
    /// executables, in any case.
    ReservedName {
        /// The name.
        name: String,
        /// The directory, as cuno names it.
        dir: &'static str,
        /// Its entry file, as shown.
        entry: String,
    },
    /// Two test executables with the same name.
    DuplicateTestName {
        /// The name.
        name: String,
        /// What each is made from, as shown: `src/` for the in-source
        /// tests, the file otherwise.
        sources: [String; 2],
    },
    /// Two packages whose rules place the same path beside one directory of
    /// executables (`build.md`, "Custom rules", `beside-executables`).
    PlacedTwice {
        /// The path, under the directory, with `/`.
        path: String,
        /// The two packages.
        packages: [String; 2],
    },
    /// A rule's output placed beside the executables over a file the build
    /// makes there, or one cuno keeps for itself.
    PlacedOverCuno {
        /// The path, under the directory, with `/`.
        path: String,
        /// The package whose rule it is.
        package: String,
    },
    /// Two files in `benches/` that make benchmark executables of one name.
    DuplicateBenchName {
        /// The name.
        name: String,
        /// The two files, as shown.
        sources: [String; 2],
    },
    /// A profile's `sanitize` asks for a sanitizer the compiler does not
    /// have (`docs/en/specs/build.md`, "Sanitizers").
    SanitizerNotSupported {
        /// The compiler.
        compiler: &'static str,
        /// The sanitizer.
        sanitizer: cuno_toolchain::flags::Sanitizer,
        /// The profile.
        profile: String,
    },
    /// A profile's `sanitize` holds two sanitizers no compiler puts in one
    /// program (`docs/en/specs/build.md`, "Sanitizers").
    SanitizersIncompatible {
        /// The two, in the order of `Sanitizer::ALL`.
        sanitizers: [cuno_toolchain::flags::Sanitizer; 2],
        /// The profile.
        profile: String,
    },
    /// UndefinedBehaviorSanitizer alone for C++ with the C runtime's DLL,
    /// which clang and clang-cl cannot link on Windows (`build.md`,
    /// "Sanitizers").
    UndefinedNeedsStaticRuntime {
        /// The compiler.
        compiler: &'static str,
        /// The profile.
        profile: String,
    },
    /// A directory of sources that could not be read.
    Unreadable {
        /// The directory, as shown.
        dir: String,
        /// Why.
        reason: String,
    },
    /// `precompiled-header` names no header file.
    NoPrecompiledHeader {
        /// The header, as shown.
        header: String,
    },
    /// A file cuno writes could not be written: a unity build's batch or
    /// the source a precompiled header is made from, before its step, or
    /// compile_commands.json for a lint that analyses it.
    Unwritten {
        /// The file, as shown.
        file: String,
        /// Why.
        reason: String,
    },
    /// A recipe's DLL that could not be put beside the executables
    /// (`docs/en/specs/dependencies.md`, "Building").
    NotPlaced {
        /// Where it was to go, as shown.
        file: String,
        /// Why.
        reason: String,
    },
    /// A recipe's build in the cuno home that cannot be written, or whose
    /// lock the file system cannot take: reported as the same cuno home
    /// error the cache reports (`docs/en/specs/dependencies.md`, "Fetching and the
    /// cache").
    HomeUnwritable(cuno_core::held::HomeUnwritable),
    /// `cuno run` without `--bin`, and more than one executable.
    SeveralBins {
        /// The executables' names, comma separated.
        available: String,
    },
    /// `--bin` names no executable.
    NoSuchBin {
        /// The name given.
        name: String,
        /// The executables' names, comma separated.
        available: String,
    },
    /// A compile or a link failed; the compiler's output says why.
    Failed {
        /// The package.
        package: String,
        /// Whether the first failure was a link.
        link: bool,
        /// The commands of the steps that failed, in the order they failed,
        /// as `-v` shows them (`commands.md`, "`cuno build` / `cuno check`").
        commands: Vec<String>,
    },
    /// A path a compiler's tools would be given that is not ASCII, which
    /// they cannot open (`toolchain.md`, "MinGW (GCC)").
    NotAscii {
        /// Which path.
        what: NotAscii,
        /// The path.
        path: PathBuf,
    },
    /// A path LLVM's lld-link or llvm-lib would write that contains `%`,
    /// which they cannot write (`docs/en/specs/toolchain.md`, "Linker").
    PercentInPath {
        /// The path, as it would be written.
        path: PathBuf,
    },
    /// A path the build would write that Windows cannot hold (`build.md`,
    /// "Output directory").
    PathTooLong {
        /// The longest path over the limit.
        path: PathBuf,
        /// Its length in UTF-16 units.
        length: usize,
    },
    /// `runtime = "static"` on macOS, where the C runtime and libc++ are
    /// the system's shared libraries (`docs/en/specs/build.md`, "Linking").
    StaticRuntimeOnMacos,
    /// `hardening = "standard"` with an MSVC STL older than Visual Studio
    /// 2022 17.14's, which ignores its define and builds without the checks
    /// (`docs/en/specs/build.md`, "Hardening").
    HardeningNeedsNewerStl {
        /// The toolset's cl version.
        cl: cuno_toolchain::Version,
    },
    /// A recipe's build directory too deep for the paths CMake makes under
    /// it (`dependencies.md`, "Building").
    RecipeBuildTooDeep {
        /// The library.
        name: String,
        /// Its build directory.
        dir: PathBuf,
        /// The directory's length in UTF-16 units.
        length: usize,
    },
    /// A custom rule that cannot be planned: a pattern that matches no
    /// file, two inputs making one output, a program not found, a
    /// dependency's rules (`docs/en/specs/build.md`, "Custom rules"). It
    /// carries the rule's place in `Cuno.toml`.
    Rule(Box<cuno_manifest::ConfigError>),
}

/// Which path a compiler's tools could not open, for
/// [`BuildError::NotAscii`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotAscii {
    /// The target directory, written from the project root when inside
    /// it.
    Target,
    /// A `lib-dirs` directory.
    LibDir,
    /// An executable named after its entry file, the path given.
    Bin,
    /// The temporary directory, which GCC's linker writes to, when it has
    /// no ASCII short name.
    Temp,
}

impl fmt::Display for BuildError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            // The message and the rule's place in `Cuno.toml`, as any error
            // about the configuration shows them.
            BuildError::Rule(error) => write!(f, "{error}"),
            BuildError::MembersDisagree {
                shared,
                setting,
                members,
            } => {
                let [(a, x), (b, y)] = &**members;
                write!(
                    f,
                    "the members `{a}` and `{b}` of the workspace both use `{shared}`, but would build it with `{setting}` {x} and {y}"
                )
            }
            BuildError::InMember { package, error } => write!(f, "`{package}`: {error}"),
            BuildError::BuiltDifferently { package } => write!(
                f,
                "`{package}` would be built differently for two members of the workspace built together"
            ),
            BuildError::SameOutput {
                output,
                packages: [a, b],
            } => write!(f, "`{a}` and `{b}` would both make {}", output.display()),
            BuildError::NoExecutable { .. } => f.write_str("no executable to build"),
            BuildError::EmptyBody { kind } => write!(
                f,
                "[lib] kind is \"{kind}\", but the package body has no source"
            ),
            BuildError::HeaderOnlyBody { source } => write!(
                f,
                "[lib] kind is \"header-only\", but {source} is a source of the package body"
            ),
            BuildError::NotASource { name, path } => write!(
                f,
                "[[bin]] `{name}` is {path}, which is not a C or C++ source"
            ),
            BuildError::BinPathMissing { name, path } => {
                write!(f, "[[bin]] `{name}` is {path}, but there is no file there")
            }
            BuildError::OutsideProject { name, path } => write!(
                f,
                "the entry file of `{name}` is outside the project: {}",
                path.display()
            ),
            BuildError::InAnotherPackage {
                name,
                path,
                package,
                manifest,
            } => write!(
                f,
                "the entry file of `{name}` is in another package: {path} ({package} has its own {manifest})"
            ),
            BuildError::DifferentCompilers { members } => {
                let [(a, x), (b, y)] = members.as_ref();
                write!(
                    f,
                    "the members `{a}` and `{b}` select different compilers ({x} and {y}), and a workspace uses one"
                )
            }
            BuildError::ModuleInterface { package, path } => write!(
                f,
                "`{path}` in `{package}` is a C++20 module interface, which cuno does not build yet"
            ),
            BuildError::CodeDirIsPackage { dir, manifest } => write!(
                f,
                "{dir}/ has its own {manifest}, which would make it another package"
            ),
            BuildError::DuplicateName { name, entries } => write!(
                f,
                "two executables are named `{name}`: {} and {}",
                entries[0], entries[1]
            ),
            BuildError::ReservedName { name, dir, entry } => write!(
                f,
                "an executable cannot be named `{name}`, as cuno keeps its `{dir}` directory beside the executables ({entry})"
            ),
            BuildError::DuplicateTestName { name, sources } => write!(
                f,
                "two test executables are named `{name}`: {} and {}",
                sources[0], sources[1]
            ),
            BuildError::PlacedTwice {
                path,
                packages: [a, b],
            } => write!(
                f,
                "`{path}` would be placed beside the executables by both `{a}` and `{b}`"
            ),
            BuildError::PlacedOverCuno { path, package } => write!(
                f,
                "`{path}` from the rules of `{package}` would replace a file cuno makes beside the executables"
            ),
            BuildError::DuplicateBenchName { name, sources } => write!(
                f,
                "two benchmark executables are named `{name}`: {} and {}",
                sources[0], sources[1]
            ),
            BuildError::SanitizerNotSupported {
                compiler,
                sanitizer,
                profile,
            } => write!(
                f,
                "{compiler} does not support `sanitize = [\"{}\"]` in profile `{profile}`",
                sanitizer.name()
            ),
            BuildError::SanitizersIncompatible {
                sanitizers: [a, b],
                profile,
            } => write!(
                f,
                "`sanitize` in profile `{profile}` cannot hold both \"{}\" and \"{}\"",
                a.name(),
                b.name()
            ),
            BuildError::UndefinedNeedsStaticRuntime { compiler, profile } => write!(
                f,
                "{compiler} cannot link C++ built with `sanitize = [\"undefined\"]` in profile `{profile}` to the C runtime's DLL"
            ),
            BuildError::Unreadable { dir, reason } => write!(f, "cannot read {dir}: {reason}"),
            BuildError::NoPrecompiledHeader { header } => {
                write!(f, "the precompiled header {header} is not a file")
            }
            BuildError::NotPlaced { file, reason } | BuildError::Unwritten { file, reason } => {
                write!(f, "could not write {file}: {reason}")
            }
            BuildError::HomeUnwritable(e) => e.fmt(f),
            BuildError::SeveralBins { .. } => {
                f.write_str("several executables can be run; choose one with --bin")
            }
            BuildError::NoSuchBin { name, .. } => write!(f, "no executable named `{name}`"),
            BuildError::Failed { package, link, .. } => {
                let what = if *link { "link" } else { "compile" };
                write!(f, "could not {what} `{package}`")
            }
            BuildError::PathTooLong { path, length } => write!(
                f,
                "the build would write {}, which is {length} characters, longer than Windows allows",
                path.display()
            ),
            BuildError::StaticRuntimeOnMacos => {
                f.write_str("`runtime = \"static\"` is not available on macOS")
            }
            BuildError::HardeningNeedsNewerStl { cl } => write!(
                f,
                "`hardening = \"standard\"` needs the MSVC STL of Visual Studio 2022 17.14 or later (cl 19.44); this toolset's cl is {cl}"
            ),
            BuildError::RecipeBuildTooDeep { name, dir, length } => write!(
                f,
                "the build of `{name}` would be in {}, which is {length} characters, longer than a CMake build can use",
                dir.display()
            ),
            BuildError::PercentInPath { path } => write!(
                f,
                "the build would write {}, which holds `%`, which LLVM's linker and archiver cannot write",
                path.display()
            ),
            BuildError::NotAscii { what, path } => {
                let path = path.display();
                match what {
                    NotAscii::Target => write!(
                        f,
                        "the target directory {path} is not ASCII, which MinGW's assembler and linker cannot open"
                    ),
                    NotAscii::LibDir => write!(
                        f,
                        "`lib-dirs` names {path}, which is not ASCII, which MinGW's linker cannot open"
                    ),
                    NotAscii::Bin => write!(
                        f,
                        "{path} names an executable that is not ASCII, which MinGW's linker cannot write"
                    ),
                    NotAscii::Temp => write!(
                        f,
                        "the temporary directory {path} is not ASCII and has no short name, which GCC's linker cannot use"
                    ),
                }
            }
        }
    }
}

impl std::error::Error for BuildError {}

impl CunoError for BuildError {
    fn exit_class(&self) -> ExitClass {
        match self {
            BuildError::Rule(_) => ExitClass::Setup,
            BuildError::InMember { error, .. } => error.exit_class(),
            BuildError::Failed { .. } => ExitClass::Failure,
            BuildError::SeveralBins { .. } | BuildError::NoSuchBin { .. } => ExitClass::Usage,
            BuildError::NoExecutable { .. }
            | BuildError::MembersDisagree { .. }
            | BuildError::SameOutput { .. }
            | BuildError::BuiltDifferently { .. }
            | BuildError::HeaderOnlyBody { .. }
            | BuildError::EmptyBody { .. }
            | BuildError::BinPathMissing { .. }
            | BuildError::NotASource { .. }
            | BuildError::OutsideProject { .. }
            | BuildError::InAnotherPackage { .. }
            | BuildError::CodeDirIsPackage { .. }
            | BuildError::ModuleInterface { .. }
            | BuildError::DifferentCompilers { .. }
            | BuildError::DuplicateName { .. }
            | BuildError::ReservedName { .. }
            | BuildError::DuplicateTestName { .. }
            | BuildError::DuplicateBenchName { .. }
            | BuildError::PlacedTwice { .. }
            | BuildError::PlacedOverCuno { .. }
            | BuildError::SanitizerNotSupported { .. }
            | BuildError::SanitizersIncompatible { .. }
            | BuildError::UndefinedNeedsStaticRuntime { .. }
            | BuildError::Unreadable { .. }
            | BuildError::NotPlaced { .. }
            | BuildError::Unwritten { .. }
            | BuildError::NoPrecompiledHeader { .. }
            | BuildError::HomeUnwritable(_)
            | BuildError::NotAscii { .. }
            | BuildError::PercentInPath { .. }
            | BuildError::PathTooLong { .. }
            | BuildError::RecipeBuildTooDeep { .. }
            | BuildError::StaticRuntimeOnMacos
            | BuildError::HardeningNeedsNewerStl { .. } => ExitClass::Setup,
        }
    }

    fn detail(&self) -> Vec<String> {
        match self {
            BuildError::Rule(error) => error.detail(),
            // Each failed step's command, so a failure is read without a
            // second run under `-v` (`commands.md`, "`cuno build` / `cuno
            // check`").
            BuildError::Failed { commands, .. } => {
                commands.iter().map(|c| format!(" --> `{c}`")).collect()
            }
            _ => Vec::new(),
        }
    }

    fn helps(&self) -> Vec<String> {
        match self {
            BuildError::Rule(error) => error.helps(),
            BuildError::InMember { error, .. } => error.helps(),
            _ => self.help().into_iter().collect(),
        }
    }

    fn help(&self) -> Option<String> {
        match self {
            BuildError::Rule(error) => error.help.clone(),
            BuildError::InMember { error, .. } => error.help(),
            BuildError::BuiltDifferently { .. } => Some(
                "make the members' [profile] and [build] settings agree, or build them apart with -p"
                    .to_owned(),
            ),
            BuildError::SameOutput { .. } => {
                Some("give one of them another name, or build them apart with -p".to_owned())
            }
            BuildError::MembersDisagree { setting, .. } => Some(format!(
                "set `{setting}` once in [workspace.build], or alike in both members"
            )),
            BuildError::NoExecutable { default } => {
                Some(format!("add {default}, or list one in [[bin]]"))
            }
            BuildError::EmptyBody { .. } => {
                Some("add a source to src/, or make the library \"header-only\"".to_owned())
            }
            BuildError::HeaderOnlyBody { .. } => {
                Some("make the library \"static\", or move the file out of src/".to_owned())
            }
            BuildError::DifferentCompilers { .. } => {
                Some("select one compiler in every member's [toolchain]".to_owned())
            }
            BuildError::ModuleInterface { .. } => Some(
                "move it out of the package's sources; cuno builds .c, .cpp, .cc and .cxx files"
                    .to_owned(),
            ),
            BuildError::BinPathMissing { name, .. } | BuildError::NotASource { name, .. } => {
                Some(format!("correct the path of [[bin]] `{name}`"))
            }
            BuildError::OutsideProject { .. } => Some(
                "move it into the project, or point [[bin]] path at a file inside it".to_owned(),
            ),
            BuildError::InAnotherPackage { package, .. } => Some(format!(
                "move it out of {package}, or point [[bin]] path at a file of this package"
            )),
            BuildError::CodeDirIsPackage { dir, manifest } => Some(format!(
                "remove {dir}/{manifest}, or move that package out of {dir}/"
            )),
            BuildError::DuplicateName { .. } => {
                Some("give one of them another name with [[bin]] name".to_owned())
            }
            BuildError::ReservedName { .. } => Some(format!(
                "name the executable otherwise with [[bin]] name; {} are cuno's",
                crate::layout::profile_subdirs_listed()
            )),
            // The in-source tests are named after the package, which is
            // the other thing that can be renamed.
            BuildError::DuplicateTestName { sources, .. } => Some(if sources[0] == "src/" {
                format!("rename {}, or the package", sources[1])
            } else {
                "rename one of the files in tests/".to_owned()
            }),
            BuildError::PlacedTwice { .. } => {
                Some("give the outputs of one of their rules another path".to_owned())
            }
            BuildError::PlacedOverCuno { .. } => {
                Some("give the rule's output another path".to_owned())
            }
            BuildError::DuplicateBenchName { .. } => {
                Some("rename one of the files in benches/".to_owned())
            }
            BuildError::SanitizersIncompatible { .. } => Some(
                "use one of them in this profile, and the other in a profile of its own"
                    .to_owned(),
            ),
            BuildError::UndefinedNeedsStaticRuntime { .. } => Some(
                "set `runtime = \"static\"` in [build], or add \"address\" to `sanitize`".to_owned(),
            ),
            // The compilers that have the sanitizer cuno refused here
            // (`docs/en/specs/build.md`, "Sanitizers"): a match, so a new
            // sanitizer names its own.
            BuildError::SanitizerNotSupported { sanitizer, .. } => Some(format!(
                "use {} for \"{}\", or remove it from the profile",
                match sanitizer {
                    cuno_toolchain::flags::Sanitizer::Address => "msvc, clang-cl or clang",
                    cuno_toolchain::flags::Sanitizer::Undefined => "clang or clang-cl",
                    cuno_toolchain::flags::Sanitizer::Thread => {
                        "clang or gcc on Linux, or Apple Clang on macOS,"
                    }
                },
                sanitizer.name()
            )),
            BuildError::SeveralBins { available } | BuildError::NoSuchBin { available, .. } => {
                Some(format!("available: {available}"))
            }
            BuildError::PathTooLong { .. } => Some(
                "build into a directory with a shorter path (--target-dir, CUNO_TARGET_DIR or [build] target-dir)"
                    .to_owned(),
            ),
            BuildError::RecipeBuildTooDeep { .. } => {
                Some("set CUNO_HOME to a shorter directory".to_owned())
            }
            BuildError::StaticRuntimeOnMacos => Some(
                "set runtime = \"dynamic\" for macOS, in [platform.macos.build] to keep \"static\" elsewhere"
                    .to_owned(),
            ),
            BuildError::HardeningNeedsNewerStl { .. } => Some(
                "use Visual Studio 2022 17.14 or later, or set hardening = \"none\"".to_owned(),
            ),
            BuildError::HomeUnwritable(e) => Some(e.help().to_owned()),
            BuildError::PercentInPath { .. } => Some(
                "build into a directory whose path has no `%` (--target-dir, CUNO_TARGET_DIR or [build] target-dir), or build with msvc"
                    .to_owned(),
            ),
            BuildError::NotAscii { what, .. } => Some(
                match what {
                    NotAscii::Target => "build into a directory whose path is ASCII (--target-dir, CUNO_TARGET_DIR or [build] target-dir)",
                    NotAscii::LibDir => "move the libraries to a directory whose path is ASCII",
                    NotAscii::Bin => "rename the file to an ASCII name, or list it in [[bin]] with an ASCII name",
                    NotAscii::Temp => "set TMP and TEMP to a directory whose path is ASCII",
                }
                .to_owned(),
            ),
            BuildError::Unreadable { .. }
            | BuildError::Failed { .. }
            | BuildError::NotPlaced { .. }
            | BuildError::Unwritten { .. } => None,
            BuildError::NoPrecompiledHeader { .. } => Some(
                "write `precompiled-header` as the path of a header file, from the package's root (from the workspace's in `[workspace.build]`), or remove it"
                    .to_owned(),
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A refused sanitizer names the compiler, the sanitizer and the
    /// profile, points at the compilers that have it, and exits 3; two
    /// sanitizers that cannot be combined name the profile and both
    /// (`build.md`, "Sanitizers").
    ///
    /// Mutation: drop a part of either sentence or help, point at the wrong
    /// compilers, or give either another exit class; this test fails.
    #[test]
    fn a_refused_sanitizer_says_where_it_is_had() {
        let undefined = BuildError::SanitizerNotSupported {
            compiler: "msvc",
            sanitizer: cuno_toolchain::flags::Sanitizer::Undefined,
            profile: "asan".into(),
        };
        assert_eq!(
            undefined.to_string(),
            "msvc does not support `sanitize = [\"undefined\"]` in profile `asan`"
        );
        assert_eq!(
            undefined.help().as_deref(),
            Some("use clang or clang-cl for \"undefined\", or remove it from the profile")
        );
        assert_eq!(undefined.exit_class(), ExitClass::Setup);
        let address = BuildError::SanitizerNotSupported {
            compiler: "gcc",
            sanitizer: cuno_toolchain::flags::Sanitizer::Address,
            profile: "asan".into(),
        };
        assert_eq!(
            address.help().as_deref(),
            Some("use msvc, clang-cl or clang for \"address\", or remove it from the profile")
        );
        let thread = BuildError::SanitizerNotSupported {
            compiler: "clang-cl",
            sanitizer: cuno_toolchain::flags::Sanitizer::Thread,
            profile: "tsan".into(),
        };
        assert_eq!(
            thread.help().as_deref(),
            Some(
                "use clang or gcc on Linux, or Apple Clang on macOS, for \"thread\", or remove it from the profile"
            )
        );
        let both = BuildError::SanitizersIncompatible {
            sanitizers: [
                cuno_toolchain::flags::Sanitizer::Address,
                cuno_toolchain::flags::Sanitizer::Thread,
            ],
            profile: "tsan".into(),
        };
        assert_eq!(
            both.to_string(),
            "`sanitize` in profile `tsan` cannot hold both \"address\" and \"thread\""
        );
        assert_eq!(
            both.help().as_deref(),
            Some("use one of them in this profile, and the other in a profile of its own")
        );
        assert_eq!(both.exit_class(), ExitClass::Setup);
    }

    /// What a user reads, and the exit code, for the errors a build
    /// command meets once the package is laid out (`commands.md`, "`cuno
    /// run`" and "Exit codes").
    ///
    /// Mutation: change a message, a help line or an exit class of
    /// `SeveralBins`, `NoSuchBin` or `Failed`; this test fails.
    #[test]
    fn the_run_and_failure_errors_read_as_the_spec_says() {
        let cases = [
            (
                BuildError::SeveralBins {
                    available: "app, tool".into(),
                },
                "several executables can be run; choose one with --bin",
                Some("available: app, tool"),
                ExitClass::Usage,
            ),
            (
                BuildError::NoSuchBin {
                    name: "x".into(),
                    available: "app, tool".into(),
                },
                "no executable named `x`",
                Some("available: app, tool"),
                ExitClass::Usage,
            ),
            (
                BuildError::Failed {
                    package: "app".into(),
                    link: false,
                    commands: Vec::new(),
                },
                "could not compile `app`",
                None,
                ExitClass::Failure,
            ),
            (
                BuildError::Failed {
                    package: "app".into(),
                    link: true,
                    commands: Vec::new(),
                },
                "could not link `app`",
                None,
                ExitClass::Failure,
            ),
        ];
        for (error, message, help, class) in cases {
            assert_eq!(error.to_string(), message);
            assert_eq!(error.help().as_deref(), help, "{message}");
            assert_eq!(error.exit_class(), class, "{message}");
        }
        let layout = BuildError::NoExecutable {
            default: "src/main.cpp".into(),
        };
        assert_eq!(layout.exit_class(), ExitClass::Setup);
    }

    /// A recipe build's place in the cuno home that cannot be written, or
    /// whose lock cannot be taken, is reported as the cache's error is,
    /// with its help, exit code 3 (`dependencies.md`, "Fetching and the cache").
    ///
    /// Mutation: give `HomeUnwritable` a message or help of its own, or
    /// another exit class; this test fails.
    #[test]
    fn the_cuno_home_s_write_error_reads_as_the_spec_says() {
        let path = std::path::Path::new("/n/.cuno/builds/x");
        let denied = BuildError::HomeUnwritable(cuno_core::held::HomeUnwritable::new(
            path,
            std::io::Error::other("access is denied"),
        ));
        assert_eq!(
            denied.to_string(),
            "cannot write /n/.cuno/builds/x in the cuno home: access is denied"
        );
        assert_eq!(
            denied.help().as_deref(),
            Some("make the cuno home writable, or set CUNO_HOME to a directory that is")
        );
        assert_eq!(denied.exit_class(), ExitClass::Setup);
        let unlockable = BuildError::HomeUnwritable(cuno_core::held::HomeUnwritable::new(
            path,
            cuno_core::held::unlockable(std::io::Error::other("no locks")),
        ));
        assert_eq!(
            unlockable.to_string(),
            "cannot write /n/.cuno/builds/x in the cuno home: it cannot be locked here (no locks)"
        );
        assert_eq!(
            unlockable.help().as_deref(),
            Some("set CUNO_HOME to a directory on a file system that can lock files")
        );
    }

    /// An executable named as one of cuno's directories is the project's
    /// setup to fix, exit code 3, as every other layout refusal is
    /// (`project-layout.md`, "Entry files and package body").
    ///
    /// Mutation: map `ReservedName` to `Usage`; this test fails.
    #[test]
    fn a_reserved_executable_name_is_a_setup_error() {
        let error = BuildError::ReservedName {
            name: "Test".into(),
            dir: "test",
            entry: "src/bin/Test.cpp".into(),
        };
        assert_eq!(error.exit_class(), ExitClass::Setup);
    }

    /// Two test executables of one name: what a user reads, the help and
    /// the exit code (`build.md`, "Output directory").
    ///
    /// Mutation: change the message, either help or the exit class of
    /// `DuplicateTestName`; this test fails.
    #[test]
    fn two_test_executables_of_one_name_read_as_the_spec_says() {
        let error = BuildError::DuplicateTestName {
            name: "tests-foo".into(),
            sources: ["src/".into(), "tests/foo.cpp".into()],
        };
        assert_eq!(
            error.to_string(),
            "two test executables are named `tests-foo`: src/ and tests/foo.cpp"
        );
        assert_eq!(
            error.help().as_deref(),
            Some("rename tests/foo.cpp, or the package")
        );
        assert_eq!(error.exit_class(), ExitClass::Setup);
        let two_files = BuildError::DuplicateTestName {
            name: "tests-foo".into(),
            sources: ["tests/foo.c".into(), "tests/foo.cpp".into()],
        };
        assert_eq!(
            two_files.help().as_deref(),
            Some("rename one of the files in tests/")
        );
    }

    /// A failure is followed by each failed step's command, in the order
    /// given, after ` --> ` (`commands.md`, "`cuno build` / `cuno check`").
    ///
    /// Mutation: show the first command only, or none; this test fails.
    #[test]
    fn a_failure_names_each_failed_command() {
        use cuno_core::CunoError;
        let failed = BuildError::Failed {
            package: "app".into(),
            link: false,
            commands: vec!["cl /c a.cpp".into(), "cl /c b.cpp".into()],
        };
        assert_eq!(
            failed.detail(),
            [" --> `cl /c a.cpp`", " --> `cl /c b.cpp`"]
        );
    }
}
