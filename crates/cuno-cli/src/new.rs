//! `cuno new` and `cuno init`: a package ready to build, test and run, in
//! a new directory or an existing one (`docs/en/specs/commands.md`, "`cuno
//! new <path>`" and "`cuno init [path]`").

use std::fmt;
use std::path::{Path, PathBuf};

use cuno_core::{CunoError, Env, ExitClass, Shell};
use cuno_manifest::valid_package_name;
use cuno_toolchain::compiler::CompilerKind;
use cuno_toolchain::flags::{Lang, Standard};

/// The options of `cuno new`.
#[derive(Debug)]
pub struct NewArgs {
    /// Where to make the package, as given: relative to the current
    /// directory, or absolute.
    pub path: PathBuf,
    /// `--std`, which also chooses the language; C++20 when not given.
    pub std: Standards,
    /// `--name`; the directory's name when not given.
    pub name: Option<String>,
    /// `--vcs`; Git by default.
    pub vcs: Vcs,
    /// `--lib`: a library package.
    pub lib: bool,
    /// `--compiler`, written to `[toolchain] compiler`; nothing is written
    /// when not given.
    pub compiler: Option<CompilerKind>,
}

/// `--vcs`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Vcs {
    /// A Git repository with a `.gitignore`.
    Git,
    /// No version control.
    None,
}

/// What stops `cuno new`. Every variant is exit code 2 except a name the
/// build would refuse and a file that cannot be written, which are setup
/// errors (`commands.md`, "`cuno new <path>`").
#[derive(Debug)]
pub enum NewError {
    /// A name that the default executable of a non-`--lib` package cannot
    /// have: the name of one of the directories a build creates beside the
    /// executables, in any case. The build refuses it as a project setup
    /// error.
    ProfileDirName {
        /// The name.
        name: String,
        /// The directory, as cuno names it.
        dir: &'static str,
        /// Whether it came from the directory's name rather than `--name`.
        from_directory: bool,
    },
    /// A name Windows reserves for devices (`con`, `nul`, ...).
    ReservedName {
        /// The name.
        name: String,
    },
    /// A name that cannot be used in the code `--lib` writes.
    NotALibraryName {
        /// The name.
        name: String,
        /// Why, as the end of the message.
        why: &'static str,
    },
    /// A package name the rule does not allow.
    InvalidName {
        /// The name.
        name: String,
        /// Whether it came from the directory's name rather than `--name`.
        from_directory: bool,
    },
    /// A path that depends on the current drive on Windows (`/x`, `C:x`),
    /// refused as every path argument is (`commands.md`, "`cuno new
    /// <path>`").
    DriveRelative(crate::DriveRelativePath),
    /// The destination already exists.
    Exists {
        /// The destination as the user gave it, which the message shows.
        path: PathBuf,
    },
    /// `--std` names no standard cuno knows.
    UnknownStandard {
        /// What was given.
        given: String,
    },
    /// `--std` names two different standards of one language, and cuno
    /// cannot tell which was meant.
    TwoStandards {
        /// The first, as `--std` gave them.
        first: Standard,
        /// The second, of the same language.
        second: Standard,
    },
    /// A file or directory that could not be made.
    Write {
        /// The file or directory, in full.
        path: PathBuf,
        /// Why.
        reason: String,
    },
}

impl fmt::Display for NewError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NewError::InvalidName { name, .. } => {
                write!(f, "`{name}` is not a valid package name")
            }
            NewError::ReservedName { name } => {
                write!(f, "`{name}` is a reserved name on Windows")
            }
            NewError::ProfileDirName { name, dir, .. } => write!(
                f,
                "`{name}` cannot name a package: its executable would take the name of cuno's `{dir}` directory"
            ),
            NewError::NotALibraryName { name, why } => {
                write!(f, "`{name}` cannot name a library: {why}")
            }
            NewError::DriveRelative(error) => error.fmt(f),
            NewError::Exists { path } => write!(f, "`{}` already exists", path.display()),
            NewError::UnknownStandard { given } => {
                write!(f, "`{given}` is not a standard cuno knows")
            }
            NewError::TwoStandards { first, second } => write!(
                f,
                "--std gives two {} standards, `{}` and `{}`",
                match first.lang() {
                    Lang::C => "C",
                    Lang::Cxx => "C++",
                },
                first.as_str(),
                second.as_str()
            ),
            NewError::Write { path, reason } => {
                write!(f, "cannot write {}: {reason}", path.display())
            }
        }
    }
}

impl std::error::Error for NewError {}

impl CunoError for NewError {
    fn exit_class(&self) -> ExitClass {
        match self {
            NewError::InvalidName { .. }
            | NewError::ReservedName { .. }
            | NewError::NotALibraryName { .. }
            | NewError::Exists { .. }
            | NewError::UnknownStandard { .. }
            | NewError::TwoStandards { .. }
            // This name is refused the same way as the other names `new`
            // refuses.
            | NewError::ProfileDirName { .. } => ExitClass::Usage,
            NewError::DriveRelative(error) => error.exit_class(),
            NewError::Write { .. } => ExitClass::Setup,
        }
    }

    fn help(&self) -> Option<String> {
        match self {
            NewError::InvalidName { .. } => Some(
                "a package name starts with a letter and has only letters, digits, - and _"
                    .to_owned(),
            ),
            NewError::UnknownStandard { .. } => {
                // C first, as `commands.md` and the `--std` help list them.
                let all: Vec<&str> = [Lang::C, Lang::Cxx]
                    .iter()
                    .flat_map(|lang| Standard::ALL.iter().filter(move |(s, _)| s.lang() == *lang))
                    .map(|(_, text)| *text)
                    .collect();
                Some(format!("use one of {}", all.join(", ")))
            }
            NewError::TwoStandards { .. } => {
                Some("give at most one C standard and one C++ standard".to_owned())
            }
            NewError::ReservedName { .. } => Some("choose another name".to_owned()),
            NewError::ProfileDirName { .. } => Some(format!(
                "choose another name; {} are cuno's",
                cuno_build::layout::profile_subdirs_listed()
            )),
            NewError::NotALibraryName { .. } => Some("name the package with --name".to_owned()),
            NewError::DriveRelative(error) => error.help(),
            NewError::Exists { .. } | NewError::Write { .. } => None,
        }
    }

    fn helps(&self) -> Vec<String> {
        let mut helps: Vec<String> = self.help().into_iter().collect();
        // A name taken from the directory: explain how to give another.
        if let NewError::InvalidName {
            from_directory: true,
            ..
        }
        | NewError::ProfileDirName {
            from_directory: true,
            ..
        } = self
        {
            helps.push("name the package with --name".to_owned());
        }
        helps
    }
}

/// Whether `name` is one Windows reserves for devices, in any case, which
/// cannot name a file or directory there (`commands.md`, "`cuno new
/// <path>`").
pub fn reserved_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let numbered = |prefix: &str| {
        lower
            .strip_prefix(prefix)
            .is_some_and(|n| n.len() == 1 && n.as_bytes()[0].is_ascii_digit() && n != "0")
    };
    ["con", "prn", "aux", "nul"].contains(&lower.as_str()) || numbered("com") || numbered("lpt")
}

/// Why `name` cannot name a library package, if it cannot. The code `--lib`
/// writes uses the name as a C++ namespace, a C prefix and a file name, so
/// it must not be a keyword of C or C++, the standard library's namespace,
/// a macro cuno or the standard library defines, cuno's own name, or `main`
/// (which would make the source an entry file), and must not produce an
/// identifier C and C++ reserve (`commands.md`, "Files generated with
/// `--lib`").
pub fn not_a_library_name(name: &str) -> Option<&'static str> {
    // C23 and C++23, the alternative operator names included.
    const KEYWORDS: &[&str] = &[
        "alignas",
        "alignof",
        "and",
        "and_eq",
        "asm",
        "auto",
        "bitand",
        "bitor",
        "bool",
        "break",
        "case",
        "catch",
        "char",
        "char8_t",
        "char16_t",
        "char32_t",
        "class",
        "compl",
        "concept",
        "const",
        "consteval",
        "constexpr",
        "constinit",
        "const_cast",
        "continue",
        "co_await",
        "co_return",
        "co_yield",
        "decltype",
        "default",
        "delete",
        "do",
        "double",
        "dynamic_cast",
        "else",
        "enum",
        "explicit",
        "export",
        "extern",
        "false",
        "float",
        "for",
        "friend",
        "goto",
        "if",
        "inline",
        "int",
        "long",
        "mutable",
        "namespace",
        "new",
        "noexcept",
        "not",
        "not_eq",
        "nullptr",
        "operator",
        "or",
        "or_eq",
        "private",
        "protected",
        "public",
        "register",
        "reinterpret_cast",
        "requires",
        "restrict",
        "return",
        "short",
        "signed",
        "sizeof",
        "static",
        "static_assert",
        "static_cast",
        "struct",
        "switch",
        "template",
        "this",
        "thread_local",
        "throw",
        "true",
        "try",
        "typedef",
        "typeid",
        "typename",
        "typeof",
        "typeof_unqual",
        "union",
        "unsigned",
        "using",
        "virtual",
        "void",
        "volatile",
        "wchar_t",
        "while",
        "xor",
        "xor_eq",
    ];
    // The macros a source sees defined: cuno's, and those of the standard
    // headers that the samples and the test runtime include.
    const MACROS: &[&str] = &[
        "NDEBUG", "assert", "errno", "NULL", "EOF", "stdin", "stdout", "stderr", "offsetof",
        "setjmp", "va_arg", "va_copy", "va_end", "va_start",
    ];
    let lower = name.to_ascii_lowercase();
    if KEYWORDS.contains(&name) {
        Some("it is a keyword of C or C++")
    } else if name == "std" {
        Some("it is the C++ standard library's namespace")
    } else if MACROS.contains(&name) {
        Some("it is a macro the standard library or cuno defines")
    } else if lower == "cuno" || lower.starts_with("cuno_") || lower.starts_with("cuno-") {
        Some("names beginning with cuno are cuno's own")
    } else if lower == "main" {
        Some("src/main.* would be the program's entry file, not the library")
    } else if name.replace('-', "_").contains("__") || name.ends_with(['_', '-']) {
        Some("its identifier would be one C and C++ reserve")
    } else {
        None
    }
}

/// The standards `--std` gives: at most one of each language.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Standards {
    /// The C standard, written as `c-std`.
    pub c: Option<Standard>,
    /// The C++ standard, written as `cxx-std`.
    pub cxx: Option<Standard>,
}

impl Standards {
    /// The package's language: C++ when a C++ standard is given, C when
    /// only a C one is, and none when neither is (`docs/en/specs/manifest.md`,
    /// "`[package]`").
    pub fn lang(self) -> Option<Lang> {
        if self.cxx.is_some() {
            Some(Lang::Cxx)
        } else if self.c.is_some() {
            Some(Lang::C)
        } else {
            None
        }
    }

    /// Only `standard`, under its language.
    pub fn of(standard: Standard) -> Standards {
        let mut standards = Standards::default();
        *standards.slot(standard.lang()) = Some(standard);
        standards
    }

    /// The field that holds `lang`'s standard.
    fn slot(&mut self, lang: Lang) -> &mut Option<Standard> {
        match lang {
            Lang::C => &mut self.c,
            Lang::Cxx => &mut self.cxx,
        }
    }
}

/// `--std` as given, a comma-separated list (`commands.md`, "`cuno new
/// <path>`"): the standards, at most one of each language. An item that is
/// not a standard cuno knows is [`NewError::UnknownStandard`], and a second
/// standard of one language is [`NewError::TwoStandards`].
pub fn standard_option(given: Option<&str>) -> Result<Standards, NewError> {
    let mut standards = Standards::default();
    // Items are not trimmed: the comma is the only separator, so `c17,
    // c++20` names the standard ` c++20`. An empty item (`c17,`) is refused
    // too: it is more likely a standard left out than a comma too many.
    for item in given.into_iter().flat_map(|list| list.split(',')) {
        let standard = Standard::parse(item).ok_or_else(|| NewError::UnknownStandard {
            given: item.to_owned(),
        })?;
        let slot = standards.slot(standard.lang());
        match *slot {
            Some(first) if first != standard => {
                return Err(NewError::TwoStandards {
                    first,
                    second: standard,
                });
            }
            // The same standard again leaves nothing to choose between.
            _ => *slot = Some(standard),
        }
    }
    Ok(standards)
}

/// Runs `git init` in `dir`, as every git command cuno runs is run
/// (`commands.md`, "`cuno new <path>`"), and returns whether `dir` is now a
/// repository. When git is missing or fails, a warning says why and the
/// package is left without a repository.
fn git_init(dir: &Path, env: &Env, host: cuno_toolchain::HostOs, shell: &mut Shell) -> bool {
    let runner = cuno_toolchain::SystemRunner::with_limit(cuno_deps::GIT_TIMEOUT);
    let Some(git) = cuno_deps::Git::find(env, host, &runner) else {
        shell.warning("git was not found; the package is not under version control");
        return false;
    };
    match git.init(dir) {
        Ok(()) => true,
        Err(failure) => {
            shell.quoting(true, "git init failed", &failure.output);
            false
        }
    }
}

/// Whether `dir` is inside a Git repository: a `.git` in it or above it.
pub fn inside_repository(dir: &Path) -> bool {
    dir.ancestors().any(|d| d.join(".git").exists())
}

/// The files of a new package named `name` in `standards`, which also
/// choose its language, keyed by their path in the package (`commands.md`,
/// "Generated files"); with `lib`, those of a library package ("Files
/// generated with `--lib`"). With neither standard, C++20, the default of
/// `cuno new`; `cuno init` passes the default of the language it found.
/// The sample's tests use the macro API in every
/// standard (`testing.md`, "Writing tests: macro API"). With `compiler`,
/// the manifest sets it in `[toolchain]`. Without it, the manifest names
/// none, since `Cuno.toml` is shared and a compiler found here is specific
/// to this machine (`commands.md`, "`cuno new <path>`").
pub fn files(
    name: &str,
    standards: Standards,
    lib: bool,
    compiler: Option<CompilerKind>,
) -> Vec<(String, String)> {
    let standards = if standards.lang().is_none() {
        Standards::of(Standard::Cxx20)
    } else {
        standards
    };
    // Each standard goes under its language's key, and the keys set the
    // package's language (`docs/en/specs/manifest.md`, "`[package]`").
    let mut manifest = format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\n");
    for standard in [standards.cxx, standards.c].into_iter().flatten() {
        manifest.push_str(&format!(
            "{} = \"{}\"\n",
            cuno_manifest::standard_key(standard.lang()),
            standard.as_str()
        ));
    }
    if lib {
        manifest.push_str("\n[lib]\nkind = \"static\"\n");
    }
    // A new project starts hardened; the default stays "none" so existing
    // projects keep their builds (`docs/en/specs/commands.md`, "`cuno new
    // <path>`").
    manifest.push_str("\n[build]\nhardening = \"standard\"\n");
    if let Some(compiler) = compiler {
        manifest.push_str(&format!(
            "\n[toolchain]\ncompiler = \"{}\"\n",
            compiler.name()
        ));
    }
    let mut files = vec![(cuno_manifest::MANIFEST.to_owned(), manifest)];
    // Never `None`: the default above gives one standard at least.
    let lang = standards.lang().unwrap_or(Lang::Cxx);
    let mixed = standards.c.is_some() && standards.cxx.is_some();
    if lib {
        files.extend(library_files(name, lang, mixed));
        return files;
    }
    // Every standard is listed, so a new one must choose its `main`:
    // `std::println` needs C++23. A C standard never fills the C++ slot
    // (`Standards::slot`), and its arm is there for the list alone. The
    // tests use the macro API in every standard
    // (`docs/en/specs/testing.md`, "Requirements for A").
    let main = match standards.cxx {
        Some(Standard::Cxx17 | Standard::Cxx20) => include_str!("../templates/cxx/main.cpp"),
        Some(Standard::Cxx23) => include_str!("../templates/cxx/main23.cpp"),
        Some(Standard::C11 | Standard::C17 | Standard::C23) | None => {
            include_str!("../templates/c/main.c")
        }
    };
    // With both languages, `add` is C called from C++, and its header
    // declares it `extern "C"` (`commands.md`, "Generated files").
    let (header, calc, calc_ext) = match (lang, mixed) {
        (Lang::Cxx, false) => (
            include_str!("../templates/cxx/calc.h"),
            include_str!("../templates/cxx/calc.cpp"),
            "cpp",
        ),
        (Lang::Cxx, true) => (
            include_str!("../templates/mixed/calc.h"),
            include_str!("../templates/c/calc.c"),
            "c",
        ),
        (Lang::C, _) => (
            include_str!("../templates/c/calc.h"),
            include_str!("../templates/c/calc.c"),
            "c",
        ),
    };
    files.push((lang.default_entry().to_owned(), main.into()));
    files.push(("src/calc.h".to_owned(), header.into()));
    files.push((format!("src/calc.{calc_ext}"), calc.into()));
    files
}

/// The files `--lib` writes besides the manifest, laid out the usual way
/// for a library in the language (`commands.md`, "Files generated with
/// `--lib`"): a public header under `include/<name>/`, its source, and an
/// integration test. Both include it as `<name>/<name>.h`, as a dependent
/// would. C++ puts `add` in a namespace named after the package; C declares
/// it `extern "C"`, so a C++ package can link it. With `mixed`, the C++
/// library's `add` calls a C function in `src/<name>-c.c`, which is not
/// public.
fn library_files(name: &str, lang: Lang, mixed: bool) -> Vec<(String, String)> {
    let api = cuno_manifest::api_macro(name);
    // For `my-lib`: the identifier `my_lib` (C++'s namespace, C's prefix),
    // and the guard `MY_LIB_MY_LIB_H` of `my-lib/my-lib.h`.
    let ident = name.replace('-', "_");
    let upper = ident.to_ascii_uppercase();
    let guard = format!("{upper}_{upper}_H");
    // The guard of the C helper's private header, `src/my-lib-c.h`, which
    // differs from the public header's for every name.
    let c_guard = format!("{upper}_C_{upper}_H");
    let fill = |template: &str| {
        template
            .replace("@name@", name)
            .replace("@ident@", &ident)
            .replace("@API@", &api)
            .replace("@GUARD@", &guard)
            .replace("@C_GUARD@", &c_guard)
    };
    let (header, source, tests, ext) = match (lang, mixed) {
        (Lang::Cxx, false) => (
            include_str!("../templates/cxx/lib/lib.h.in"),
            include_str!("../templates/cxx/lib/lib.cpp.in"),
            include_str!("../templates/cxx/lib/tests.cpp.in"),
            "cpp",
        ),
        (Lang::Cxx, true) => (
            include_str!("../templates/cxx/lib/lib.h.in"),
            include_str!("../templates/mixed/lib/lib.cpp.in"),
            include_str!("../templates/cxx/lib/tests.cpp.in"),
            "cpp",
        ),
        (Lang::C, _) => (
            include_str!("../templates/c/lib/lib.h.in"),
            include_str!("../templates/c/lib/lib.c.in"),
            include_str!("../templates/c/lib/tests.c.in"),
            "c",
        ),
    };
    let mut files = vec![
        (format!("include/{name}/{name}.h"), fill(header)),
        (format!("src/{name}.{ext}"), fill(source)),
        (format!("tests/{name}.{ext}"), fill(tests)),
    ];
    if mixed {
        // Beside the C++ source, not in a directory: `src/` comes before
        // `include/` on the include path, so `src/<name>/<name>.h` would
        // hide the public header (`commands.md`, "Files generated with
        // `--lib`").
        files.push((
            format!("src/{name}-c.h"),
            fill(include_str!("../templates/mixed/lib/helper.h.in")),
        ));
        files.push((
            format!("src/{name}-c.c"),
            fill(include_str!("../templates/mixed/lib/helper.c.in")),
        ));
    }
    files
}

/// The `.gitignore` of a package under Git.
const GITIGNORE: &str = include_str!("../templates/gitignore");

/// Creates the package `args` describes, with `args.path` relative to
/// `cwd`. Every refusal happens before anything is written. A file that
/// cannot be written stops the command there, leaving what was created for
/// the user to inspect.
pub fn new(
    args: NewArgs,
    cwd: &Path,
    host: cuno_toolchain::HostOs,
    env: &Env,
    shell: &mut Shell,
) -> Result<(), NewError> {
    // `..` is resolved, so the directories above it are the ones it will be
    // in.
    let dir = cuno_core::paths::lexical(
        &crate::argument_path(&args.path, cwd).map_err(NewError::DriveRelative)?,
    );
    let (name, from_directory) = match &args.name {
        Some(name) => (name.clone(), false),
        None => (
            dir.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            true,
        ),
    };
    if !valid_package_name(&name) {
        return Err(NewError::InvalidName {
            name,
            from_directory,
        });
    }
    if reserved_name(&name) {
        return Err(NewError::ReservedName { name });
    }
    // A library has no default executable whose name could collide
    // (`commands.md`, "`cuno new <path>`").
    if !args.lib
        && let Some(dir) = cuno_build::layout::profile_subdir_named(&name)
    {
        return Err(NewError::ProfileDirName {
            name,
            dir,
            from_directory,
        });
    }
    if args.lib
        && let Some(why) = not_a_library_name(&name)
    {
        return Err(NewError::NotALibraryName { name, why });
    }
    if dir.exists() {
        return Err(NewError::Exists { path: args.path });
    }
    let write = |relative: &str, content: &str| -> Result<(), NewError> {
        let path = dir.join(relative);
        let made = path
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(&path, content));
        made.map_err(|e| NewError::Write {
            path,
            reason: e.to_string(),
        })
    };
    // Checked before the package's own directory exists, so the package's
    // own repository is never mistaken for the one it is in.
    let in_repository = inside_repository(&dir);
    for (relative, content) in files(&name, args.std, args.lib, args.compiler) {
        write(&relative, &content)?;
    }
    // `commands.md`, "`cuno new <path>`": a `.gitignore` is created only
    // with a repository, the package's own or the one it is in. With no
    // repository (no git, or `git init` failing), neither is created, and a
    // warning says why.
    if args.vcs == Vcs::Git {
        if in_repository {
            // No repository of its own: the package is part of the one it
            // is in.
            write(".gitignore", GITIGNORE)?;
        } else {
            if git_init(&dir, env, host, shell) {
                write(".gitignore", GITIGNORE)?;
            }
        }
    }
    shell.status("Created", format!("`{name}` package"));
    Ok(())
}

/// The options of `cuno init`: those of `cuno new`, except that the path is
/// an existing directory, the current one by default.
#[derive(Debug)]
pub struct InitArgs {
    /// The directory, as given: relative to the current directory, or
    /// absolute.
    pub path: PathBuf,
    /// `--std`, which also chooses the language; from the sources in
    /// `src/` when not given.
    pub std: Standards,
    /// `--name`; the directory's name when not given.
    pub name: Option<String>,
    /// `--vcs`; Git by default.
    pub vcs: Vcs,
    /// `--lib`: a library package.
    pub lib: bool,
    /// `--compiler`, written to `[toolchain] compiler`; nothing is written
    /// when not given.
    pub compiler: Option<CompilerKind>,
}

/// What stops `cuno init`, besides what stops `cuno new`. Every variant is
/// exit code 2, and is detected before anything is written (`commands.md`,
/// "`cuno init [path]`").
#[derive(Debug)]
pub enum InitError {
    /// Nothing is at the path.
    NoDirectory {
        /// As the user gave it.
        path: PathBuf,
    },
    /// Something other than a directory is at the path.
    NotADirectory {
        /// As the user gave it.
        path: PathBuf,
    },
    /// The directory is already a package.
    AlreadyPackage {
        /// As the user gave it.
        path: PathBuf,
    },
    /// There are sources, but none of them in `src/`.
    SourcesElsewhere {
        /// The first few, from the directory, with `/`.
        found: Vec<String>,
        /// How many more there are.
        more: usize,
    },
    /// There are sources in `src/`, but none that becomes an executable.
    NoExecutable,
    /// Something is already where a file it would write, or a directory
    /// above one, would go.
    Exists {
        /// From the directory, with `/`.
        path: String,
    },
    /// The `.gitignore` there cannot be added to.
    Gitignore {
        /// Why.
        reason: String,
    },
    /// A hand-written `.clang-format` or `.clang-tidy` is not YAML.
    Unimportable {
        /// The file.
        file: &'static str,
        /// The YAML reader's message.
        reason: String,
    },
}

impl fmt::Display for InitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            InitError::NoDirectory { path } => write!(f, "`{}` does not exist", path.display()),
            InitError::NotADirectory { path } => {
                write!(f, "`{}` is not a directory", path.display())
            }
            InitError::AlreadyPackage { path } => {
                write!(f, "`{}` already has a Cuno.toml", path.display())
            }
            InitError::SourcesElsewhere { found, more } => {
                write!(f, "sources found outside src/: {}", found.join(", "))?;
                if *more > 0 {
                    write!(f, " and {more} more")?;
                }
                Ok(())
            }
            InitError::NoExecutable => f.write_str("src/ has no executable to build"),
            InitError::Exists { path } => write!(f, "{path} already exists"),
            InitError::Gitignore { reason } => write!(f, "cannot add to .gitignore: {reason}"),
            InitError::Unimportable { file, reason } => {
                write!(f, "cannot take {file} in: {reason}")
            }
        }
    }
}

impl std::error::Error for InitError {}

impl CunoError for InitError {
    fn exit_class(&self) -> ExitClass {
        match self {
            InitError::Unimportable { .. } => ExitClass::Setup,
            _ => ExitClass::Usage,
        }
    }

    fn help(&self) -> Option<String> {
        let help = match self {
            InitError::Unimportable { file, .. } => {
                return Some(format!("correct {file}, or move it aside"));
            }
            InitError::NoDirectory { .. } => "use cuno new to create a package in a new directory",
            InitError::NotADirectory { .. } | InitError::AlreadyPackage { .. } => return None,
            InitError::SourcesElsewhere { .. } => {
                "move them under src/, with the program's main in src/main.cpp (or src/main.c)"
            }
            InitError::NoExecutable => {
                "put the program's main in src/main.cpp (or src/main.c), or each program in src/bin/"
            }
            InitError::Exists { .. } => {
                "cuno init writes no file that is there; move it aside, or add Cuno.toml by hand"
            }
            InitError::Gitignore { .. } => "make it a text file in UTF-8, or use --vcs none",
        };
        Some(help.to_owned())
    }
}

/// How many sources a message names before it counts the rest.
const SHOWN_SOURCES: usize = 5;

/// The sources in `dir` outside `src/`, by their path from `dir` with `/`.
/// The package body comes only from `src/`, so these matter only as sources
/// a template must not be written beside. cuno's own output (the top-level
/// `target/`), hidden directories (`.git/`, `.cuno/`), links and other
/// packages (a directory with its own `Cuno.toml`) are not searched. The
/// top-level `src/` is walked by the build, so it is skipped here; it and
/// `target/` are matched by name using the file system's case rule (`case`)
/// (`docs/en/specs/commands.md`, "`cuno init [path]`").
fn sources_outside_src(dir: &Path, case: cuno_core::NameCase) -> Vec<String> {
    fn walk(dir: &Path, from: &str, case: cuno_core::NameCase, out: &mut Vec<String>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        let mut entries: Vec<_> = entries.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let name = entry.file_name().to_string_lossy().into_owned();
            let relative = if from.is_empty() {
                name.clone()
            } else {
                format!("{from}/{name}")
            };
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                let skipped = name.starts_with('.')
                    || (from.is_empty() && (case.same(&name, "target") || case.same(&name, "src")))
                    || !matches!(
                        cuno_manifest::manifest_in(&entry.path(), case),
                        cuno_manifest::ManifestIn::None
                    );
                if !skipped {
                    walk(&entry.path(), &relative, case, out);
                }
            } else if kind.is_file() && cuno_build::sources::language(&entry.path()).is_some() {
                out.push(relative);
            }
        }
    }
    let mut all = Vec::new();
    walk(dir, "", case, &mut all);
    all
}

/// What becomes of the `.gitignore` at `path`, decided before anything is
/// written.
enum Gitignore {
    /// None exists: cuno's is created.
    Make,
    /// These lines go at its end.
    Add(String),
    /// It already has every line.
    Keep,
}

/// What the `.gitignore` at `path` needs: created when there is none, or
/// else given the lines of cuno's it lacks, in its own line ending, after
/// its last line; its existing lines and a byte order mark stay as they
/// are. Otherwise, why it cannot be added to.
fn plan_gitignore(path: &Path) -> Result<Gitignore, String> {
    if cuno_tools::write::absent(path).is_ok() {
        return Ok(Gitignore::Make);
    }
    cuno_tools::write::appendable(path).map_err(|refusal| refusal.to_string())?;
    let held = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let text = held.strip_prefix('\u{feff}').unwrap_or(&held);
    let have: Vec<&str> = text.lines().map(str::trim).collect();
    let missing: Vec<&str> = GITIGNORE
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#') && !have.contains(l))
        .collect();
    if missing.is_empty() {
        return Ok(Gitignore::Keep);
    }
    let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut added = String::new();
    if !text.is_empty() && !text.ends_with('\n') {
        added += newline;
    }
    for line in missing {
        added += line;
        added += newline;
    }
    Ok(Gitignore::Add(added))
}

/// Where `relative`, a file `cuno init` writes in `dir`, is blocked: the
/// first directory above it that is something other than a directory, or
/// the file itself when anything exists there.
fn blocked(dir: &Path, relative: &str) -> Option<String> {
    let parts: Vec<&str> = relative.split('/').collect();
    for end in 1..=parts.len() {
        let prefix = parts[..end].join("/");
        let path = dir.join(&prefix);
        let last = end == parts.len();
        let in_the_way = if last {
            cuno_tools::write::absent(&path).is_err()
        } else {
            // A directory above it may already exist as a directory; a link
            // or a file in its place may not.
            std::fs::symlink_metadata(&path).is_ok_and(|m| !m.file_type().is_dir())
        };
        if in_the_way {
            return Some(prefix);
        }
    }
    None
}

/// Turns the existing directory `args` describes into a package, with
/// `args.path` relative to `cwd`: writes `Cuno.toml`, the sample when there
/// are no sources, and the `.gitignore` lines cuno needs. Every refusal
/// happens before anything is written (`docs/en/specs/commands.md`, "`cuno
/// init [path]`").
pub fn init(
    args: InitArgs,
    cwd: &Path,
    host: cuno_toolchain::HostOs,
    env: &Env,
    shell: &mut Shell,
) -> Result<(), Box<dyn CunoError>> {
    let boxed = |e: InitError| Box::new(e) as Box<dyn CunoError>;
    let dir =
        crate::argument_path(&args.path, cwd).map_err(|e| Box::new(e) as Box<dyn CunoError>)?;
    let dir = cuno_core::paths::lexical(&dir);
    match std::fs::metadata(&dir) {
        Err(_) => return Err(boxed(InitError::NoDirectory { path: args.path })),
        Ok(meta) if !meta.is_dir() => {
            return Err(boxed(InitError::NotADirectory { path: args.path }));
        }
        Ok(_) => {}
    }
    match cuno_manifest::manifest_in(&dir, host.name_case()) {
        cuno_manifest::ManifestIn::Found(_) => {
            return Err(boxed(InitError::AlreadyPackage { path: args.path }));
        }
        cuno_manifest::ManifestIn::WrongCase(file) => {
            return Err(Box::new(cuno_manifest::wrong_case(&file)));
        }
        cuno_manifest::ManifestIn::None => {}
    }
    let (name, from_directory) = match &args.name {
        Some(name) => (name.clone(), false),
        None => (
            dir.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            true,
        ),
    };
    if !valid_package_name(&name) {
        return Err(Box::new(NewError::InvalidName {
            name,
            from_directory,
        }));
    }
    if reserved_name(&name) {
        return Err(Box::new(NewError::ReservedName { name }));
    }
    if !args.lib
        && let Some(dir) = cuno_build::layout::profile_subdir_named(&name)
    {
        return Err(Box::new(NewError::ProfileDirName {
            name,
            dir,
            from_directory,
        }));
    }
    if args.lib
        && let Some(why) = not_a_library_name(&name)
    {
        return Err(Box::new(NewError::NotALibraryName { name, why }));
    }

    // `src/` is walked by the build's own walk, so that init and the build
    // never disagree on what is there, and with its errors: a `src/` that
    // is another package, or a directory in it that cannot be read, stops
    // init here, before anything else is checked. The walk reads the
    // manifest only for the package's `path` dependencies, and a manifest
    // not yet written has none, so `[package]` alone is enough; reporting
    // its warnings is left to the build. The rest of the directory is
    // walked by init's own walk.
    let probe = cuno_manifest::parse_manifest(
        &format!(
            "[package]
name = \"{name}\"
version = \"0.1.0\"
"
        ),
        &dir.join(cuno_manifest::MANIFEST),
        &dir,
    )
    .map_err(|e| Box::new(e) as Box<dyn CunoError>)?
    .value;
    let in_src = cuno_build::sources::sources_in_src(
        &dir,
        &probe,
        &cuno_manifest::OutputDir::default_in(&dir),
        host,
    )
    .map_err(|e| Box::new(e) as Box<dyn CunoError>)?;
    let elsewhere = sources_outside_src(&dir, host.name_case());
    if in_src.is_empty() && !elsewhere.is_empty() {
        return Err(boxed(InitError::SourcesElsewhere {
            more: elsewhere.len().saturating_sub(SHOWN_SOURCES),
            found: elsewhere.into_iter().take(SHOWN_SOURCES).collect(),
        }));
    }
    // When the language is not given, it comes from the sources there: C++
    // if any is C++, C if all are C, and C++ when there are none, as for
    // `cuno new`.
    let lang = args.std.lang().or_else(|| {
        (!in_src.is_empty()).then(|| {
            let cxx = in_src
                .iter()
                .any(|s| cuno_build::sources::language(Path::new(s)) == Some(Lang::Cxx));
            if cxx { Lang::Cxx } else { Lang::C }
        })
    });
    let lang = lang.unwrap_or(Lang::Cxx);
    let standards = if args.std.lang().is_some() {
        args.std
    } else {
        Standards::of(lang.default_standard())
    };
    let mut written = files(&name, standards, args.lib, args.compiler);
    if !in_src.is_empty() {
        // Only the manifest is written: the sources belong to the user.
        // Whether they make an executable is decided by the build's own
        // rule, applied to the manifest about to be written.
        written.truncate(1);
        let manifest =
            cuno_manifest::parse_manifest(&written[0].1, &dir.join(cuno_manifest::MANIFEST), &dir)
                .map_err(|e| Box::new(e) as Box<dyn CunoError>)?
                .value;
        // The manifest written has no rules, so the body is what is already
        // there.
        let classified = cuno_build::sources::classify(
            &dir,
            &manifest,
            &cuno_manifest::OutputDir::default_in(&dir),
            host,
        )
        .and_then(|s| cuno_build::sources::check_body(&dir, &manifest, &s.body));
        match classified {
            Ok(_) => {}
            Err(cuno_build::BuildError::NoExecutable { .. }) => {
                return Err(boxed(InitError::NoExecutable));
            }
            Err(error) => return Err(Box::new(error)),
        }
    }
    // A hand-written `.clang-format` / `.clang-tidy` is imported into
    // Cuno.toml once and replaced with cuno's (`docs/en/specs/commands.md`,
    // "`cuno init [path]`").
    type Import = fn(&str) -> Result<cuno_tools::import::Imported, cuno_tools::import::ImportError>;
    let mut imported = Vec::new();
    for (file, table, import) in [
        (
            ".clang-format",
            "fmt",
            cuno_tools::import::import_clang_format as Import,
        ),
        (
            ".clang-tidy",
            "lint",
            cuno_tools::import::import_clang_tidy as Import,
        ),
    ] {
        if let Some(text) = cuno_tools::hand_written(&dir, file) {
            let unimportable = |reason| boxed(InitError::Unimportable { file, reason });
            let taken = import(&text.map_err(unimportable)?).map_err(|e| unimportable(e.reason))?;
            written[0].1.push('\n');
            written[0].1.push_str(&taken.rendered(table));
            imported.push((file, table, taken.refused));
        }
    }
    // Read back as any Cuno.toml is, so the build can read what init
    // writes.
    let manifest =
        cuno_manifest::parse_manifest(&written[0].1, &dir.join(cuno_manifest::MANIFEST), &dir)
            .map_err(|e| Box::new(e) as Box<dyn CunoError>)?
            .value;
    for (relative, _) in &written {
        if let Some(path) = blocked(&dir, relative) {
            return Err(boxed(InitError::Exists { path }));
        }
    }
    let gitignore_path = dir.join(".gitignore");
    let gitignore = match args.vcs {
        Vcs::Git => Some(
            plan_gitignore(&gitignore_path)
                .map_err(|reason| boxed(InitError::Gitignore { reason }))?,
        ),
        Vcs::None => None,
    };

    let failed = |path: PathBuf, e: std::io::Error| {
        Box::new(NewError::Write {
            path,
            reason: e.to_string(),
        }) as Box<dyn CunoError>
    };
    let create = |path: &Path, content: &str| -> std::io::Result<()> {
        use std::io::Write;
        path.parent().map_or(Ok(()), std::fs::create_dir_all)?;
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)?
            .write_all(content.as_bytes())
    };
    let in_repository = inside_repository(&dir);
    for (relative, content) in &written {
        let path = dir.join(relative);
        create(&path, content).map_err(|e| failed(path, e))?;
    }
    if let Some(gitignore) = gitignore {
        let repository = in_repository || git_init(&dir, env, host, shell);
        if repository {
            let path = gitignore_path;
            let done = match gitignore {
                Gitignore::Make => create(&path, GITIGNORE),
                Gitignore::Add(added) => {
                    use std::io::Write;
                    std::fs::OpenOptions::new()
                        .append(true)
                        .open(&path)
                        .and_then(|mut f| f.write_all(added.as_bytes()))
                }
                Gitignore::Keep => Ok(()),
            };
            done.map_err(|e| failed(path, e))?;
        }
    }
    for (file, table, refused) in &imported {
        for refused in refused {
            let what = &refused.what;
            match &refused.why {
                Some(why) => shell.warning(format!("{what} in {file} is not taken in: {why}")),
                None => shell.warning(format!("{what} in {file} is not taken in")),
            }
        }
        // Its content is now in Cuno.toml, and cuno's own file replaces it.
        let path = dir.join(file);
        std::fs::remove_file(&path).map_err(|e| failed(path, e))?;
        shell.status("Imported", format!("{file} into [{table}]"));
    }
    if !imported.is_empty() {
        for warning in cuno_tools::write_editor_files(&dir, &manifest, host) {
            shell.warning(warning);
        }
    }
    shell.status("Created", format!("`{name}` package"));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `--std` is read as a standard cuno knows, or refused as a usage
    /// error naming the list, C first.
    ///
    /// Mutation: accept an unknown standard, or list C++ first; this test
    /// fails.
    #[test]
    fn std_is_a_standard_cuno_knows() {
        assert_eq!(standard_option(None).unwrap(), Standards::default());
        assert_eq!(
            standard_option(Some("c23")).unwrap(),
            Standards::of(Standard::C23)
        );
        let err = standard_option(Some("c99")).unwrap_err();
        assert_eq!(err.to_string(), "`c99` is not a standard cuno knows");
        assert_eq!(
            err.help().as_deref(),
            Some("use one of c11, c17, c23, c++17, c++20, c++23")
        );
        assert_eq!(err.exit_class(), ExitClass::Usage);
    }

    /// `--std` takes one C and one C++ standard, comma-separated, and the
    /// same standard twice as one. Two standards of one language, an item
    /// with spaces, or an empty item, are refused as usage errors
    /// (`commands.md`, "`cuno new <path>`").
    ///
    /// Mutations:
    /// - do not split on `,`
    /// - trim the items
    /// - let a later standard of one language replace the earlier
    /// - refuse the same standard given twice
    /// - skip an empty item
    ///
    /// Each makes this test fail.
    #[test]
    fn std_reads_one_standard_per_language() {
        let both = Standards {
            c: Some(Standard::C17),
            cxx: Some(Standard::Cxx20),
        };
        for given in ["c17,c++20", "c++20,c17", "c17,c++20,c17"] {
            assert_eq!(standard_option(Some(given)).unwrap(), both, "{given}");
        }
        assert_eq!(both.lang(), Some(Lang::Cxx));
        assert_eq!(Standards::of(Standard::C11).lang(), Some(Lang::C));
        assert_eq!(Standards::default().lang(), None);
        for (given, message) in [
            ("c17,c23", "--std gives two C standards, `c17` and `c23`"),
            (
                "c++23,c17,c++17",
                "--std gives two C++ standards, `c++23` and `c++17`",
            ),
            ("c17, c++20", "` c++20` is not a standard cuno knows"),
            ("c17,", "`` is not a standard cuno knows"),
        ] {
            let err = standard_option(Some(given)).unwrap_err();
            assert_eq!(err.to_string(), message, "{given}");
            assert_eq!(err.exit_class(), ExitClass::Usage, "{given}");
        }
        assert_eq!(
            standard_option(Some("c11,c17"))
                .unwrap_err()
                .help()
                .as_deref(),
            Some("give at most one C standard and one C++ standard")
        );
    }

    /// With a C and a C++ standard, the manifest has both keys, `cxx-std`
    /// first, and the sample is C++ calling C: `src/main.cpp` for the C++
    /// standard, `add` in `src/calc.c`, declared `extern "C"` in
    /// `src/calc.h`. A library keeps the C++ public header and test, and
    /// its `add` calls the prefixed C function in `src/<name>-c.c`; a
    /// package named `c` gets no `src/c/c.h` to hide `<c/c.h>`.
    ///
    /// Mutations:
    /// - write one key only, or `c-std` first
    /// - give the mixed sample `calc.cpp`, or the C++ main of another
    ///   standard
    /// - drop `extern "C"` from either header
    /// - leave out the C helper, put it in `src/c/`, or name its function
    ///   without the prefix
    /// - leave `c-std` out of a library's manifest
    ///
    /// Each makes this test fail.
    #[test]
    fn both_languages_give_cxx_calling_c() {
        let both = |cxx| Standards {
            c: Some(Standard::C11),
            cxx: Some(cxx),
        };
        let app = files("app", both(Standard::Cxx23), false, None);
        assert_eq!(
            app[0].1,
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\ncxx-std = \"c++23\"\nc-std = \"c11\"\n\n[build]\nhardening = \"standard\"\n"
        );
        let names: Vec<&str> = app.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(
            names,
            ["Cuno.toml", "src/main.cpp", "src/calc.h", "src/calc.c"]
        );
        assert!(app[1].1.contains("std::println("), "{}", app[1].1);
        assert!(app[2].1.contains("extern \"C\" {"), "{}", app[2].1);
        assert_eq!(app[3].1, include_str!("../templates/c/calc.c"));
        let main = &files("app", both(Standard::Cxx17), false, None)[1].1;
        assert_eq!(main, include_str!("../templates/cxx/main.cpp"));

        let lib = files("my-lib", both(Standard::Cxx20), true, None);
        let names: Vec<&str> = lib.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(
            names,
            [
                "Cuno.toml",
                "include/my-lib/my-lib.h",
                "src/my-lib.cpp",
                "tests/my-lib.cpp",
                "src/my-lib-c.h",
                "src/my-lib-c.c",
            ]
        );
        assert_eq!(
            lib[0].1,
            "[package]\nname = \"my-lib\"\nversion = \"0.1.0\"\ncxx-std = \"c++20\"\nc-std = \"c11\"\n\n[lib]\nkind = \"static\"\n\n[build]\nhardening = \"standard\"\n"
        );
        let cxx = files("my-lib", Standards::of(Standard::Cxx20), true, None);
        assert_eq!(lib[1], cxx[1]);
        assert_eq!(lib[3], cxx[3]);
        assert!(
            lib[2].1.contains("#include \"my-lib-c.h\"\n")
                && lib[2].1.contains("return my_lib_add(a, b);"),
            "{}",
            lib[2].1
        );
        assert!(
            lib[4]
                .1
                .starts_with("#ifndef MY_LIB_C_MY_LIB_H\n#define MY_LIB_C_MY_LIB_H\n")
                && lib[4].1.contains("extern \"C\" {")
                && lib[4].1.contains("int my_lib_add(int a, int b);"),
            "{}",
            lib[4].1
        );
        assert!(
            lib[5].1.contains("#include \"my-lib-c.h\"\n")
                && lib[5].1.contains("int my_lib_add(int a, int b) {")
                && lib[5].1.contains("<cuno/test.h>"),
            "{}",
            lib[5].1
        );
        let c = files("c", both(Standard::Cxx20), true, None);
        assert!(
            c.iter().all(|(file, _)| !file.starts_with("src/c/")),
            "{c:?}"
        );
    }

    /// Every compiler `--compiler` names is written under its own name, in
    /// `[toolchain]` after `[lib]` for a library, and none without it.
    ///
    /// Mutation: write one compiler's name for another, drop it for a
    /// library, or write one when none was given; this test fails.
    #[test]
    fn each_compiler_is_written_under_its_own_name() {
        for kind in CompilerKind::ALL {
            for lib in [false, true] {
                let manifest = &files("app", Standards::of(Standard::Cxx20), lib, Some(kind))[0].1;
                let toolchain = format!("\n[toolchain]\ncompiler = \"{}\"\n", kind.name());
                assert!(manifest.ends_with(&toolchain), "{kind:?} {lib}: {manifest}");
                assert_eq!(manifest.contains("[lib]"), lib, "{manifest}");
            }
        }
        let none = &files("app", Standards::of(Standard::Cxx20), true, None)[0].1;
        assert!(!none.contains("[toolchain]"), "{none}");
    }

    /// The manifest names the package, version 0.1.0 and its standard under
    /// its language's key, and nothing else; every C++ standard gets the
    /// macro API sample.
    ///
    /// Mutation: write anything else into `Cuno.toml`, give a C++ standard
    /// another test API's sample, or drop either branch of the C++23
    /// sample; this test fails.
    #[test]
    fn the_files_fit_the_standard() {
        let cxx = files("app", Standards::of(Standard::Cxx20), false, None);
        assert_eq!(
            cxx[0],
            (
                "Cuno.toml".to_owned(),
                "[package]\nname = \"app\"\nversion = \"0.1.0\"\ncxx-std = \"c++20\"\n\n[build]\nhardening = \"standard\"\n".to_owned()
            )
        );
        let names: Vec<&str> = cxx.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(
            names,
            ["Cuno.toml", "src/main.cpp", "src/calc.h", "src/calc.cpp"]
        );
        // The macro API is used in every standard.
        for standard in [Standard::Cxx17, Standard::Cxx20, Standard::Cxx23] {
            let calc = &files("app", Standards::of(standard), false, None)[3].1;
            assert!(calc.contains("<cuno/test.h>"), "{calc}");
        }
        // The sample prints in its standard's style: `std::cout` with '\n'
        // (never `std::endl`, which flushes each line) before C++23, and
        // `std::println` from C++23 on.
        for standard in [Standard::Cxx17, Standard::Cxx20] {
            let main = &files("app", Standards::of(standard), false, None)[1].1;
            assert!(
                main.contains("std::cout << ") && main.contains("<< '\\n';"),
                "{main}"
            );
            assert!(
                !main.contains("std::endl") && !main.contains("println"),
                "{main}"
            );
        }
        // C++23 uses `std::println`, and falls back to `std::format` with
        // `std::cout` where the standard library lacks it (`commands.md`,
        // "`cuno new <path>`").
        let main = &files("app", Standards::of(Standard::Cxx23), false, None)[1].1;
        assert!(
            main.contains("#include <version>")
                && main.contains("#ifdef __cpp_lib_print")
                && main.contains("#include <print>")
                && main.contains("std::println(")
                && main.contains("#include <format>")
                && main.contains("std::cout << std::format("),
            "{main}"
        );
        let c = files("app", Standards::of(Standard::C17), false, None);
        let names: Vec<&str> = c.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(
            names,
            ["Cuno.toml", "src/main.c", "src/calc.h", "src/calc.c"]
        );
    }

    /// A library package is `[lib] kind = "static"`, a public header under
    /// `include/<name>/` declaring with `<NAME>_API`, the sample's source
    /// including it as `<name>/<name>.h`, and an integration test that
    /// includes only that header and uses the macro test API; there is no
    /// `main` (the file list holds it). C++ puts `add` in the namespace
    /// `my_lib`; C names it `my_lib_add` and declares it `extern "C"` for a
    /// C++ package that uses it.
    ///
    /// Mutations:
    /// - leave out `[lib]` in either language
    /// - write a `main`
    /// - put the header in `src/`
    /// - leave `<NAME>_API` off the declaration
    /// - include the header by another name or not at all
    /// - give any C++ standard a test API other than the macro one
    /// - drop the namespace, the C prefix or `extern "C"`
    ///
    /// Each makes this test fail.
    #[test]
    fn a_library_package_has_a_public_header_and_no_main() {
        let cxx = files("my-lib", Standards::of(Standard::Cxx20), true, None);
        let names: Vec<&str> = cxx.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(
            names,
            [
                "Cuno.toml",
                "include/my-lib/my-lib.h",
                "src/my-lib.cpp",
                "tests/my-lib.cpp"
            ]
        );
        assert!(
            cxx[0]
                .1
                .ends_with("\n[lib]\nkind = \"static\"\n\n[build]\nhardening = \"standard\"\n"),
            "{}",
            cxx[0].1
        );
        assert_eq!(
            cxx[1].1,
            "#pragma once\n\nnamespace my_lib {\n\nMY_LIB_API int add(int a, int b);\n\n} // namespace my_lib\n"
        );
        assert!(cxx[3].1.contains("my_lib::add("), "{}", cxx[3].1);
        for (file, text) in &cxx[2..] {
            assert!(
                text.contains("#include <my-lib/my-lib.h>\n"),
                "{file}: {text}"
            );
            assert!(!text.contains("calc"), "{file}: {text}");
        }
        for standard in [Standard::Cxx17, Standard::Cxx20, Standard::Cxx23] {
            let lib = files("my-lib", Standards::of(standard), true, None);
            assert!(lib[2].1.contains("<cuno/test.h>"), "{}", lib[2].1);
            assert!(lib[3].1.contains("<cuno/test.h>"), "{}", lib[3].1);
        }

        let c = files("my-lib", Standards::of(Standard::C17), true, None);
        let names: Vec<&str> = c.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(
            names,
            [
                "Cuno.toml",
                "include/my-lib/my-lib.h",
                "src/my-lib.c",
                "tests/my-lib.c"
            ]
        );
        assert_eq!(
            c[1].1,
            "#ifndef MY_LIB_MY_LIB_H\n#define MY_LIB_MY_LIB_H\n\n#ifdef __cplusplus\nextern \"C\" {\n#endif\n\nMY_LIB_API int my_lib_add(int a, int b);\n\n#ifdef __cplusplus\n}\n#endif\n\n#endif\n"
        );
        assert!(
            c[0].1
                .ends_with("\n[lib]\nkind = \"static\"\n\n[build]\nhardening = \"standard\"\n"),
            "{}",
            c[0].1
        );
        for (file, text) in &c[2..] {
            assert!(
                text.contains("#include <my-lib/my-lib.h>\n"),
                "{file}: {text}"
            );
            assert!(text.contains("my_lib_add("), "{file}: {text}");
        }
    }

    /// A name that cannot be used in the code `--lib` writes is refused,
    /// with the reason; any other valid name is accepted, and without
    /// `--lib` none of these is refused.
    ///
    /// Mutations:
    /// - drop any of the six rules
    /// - compare `main` or the `cuno` prefix case-sensitively
    /// - compare `std` case-insensitively
    /// - refuse without `--lib`
    ///
    /// Each makes this test fail.
    #[test]
    fn a_library_name_must_survive_the_code_it_names() {
        for (name, why) in [
            ("int", "it is a keyword of C or C++"),
            ("class", "it is a keyword of C or C++"),
            ("and_eq", "it is a keyword of C or C++"),
            ("std", "it is the C++ standard library's namespace"),
            (
                "NDEBUG",
                "it is a macro the standard library or cuno defines",
            ),
            (
                "errno",
                "it is a macro the standard library or cuno defines",
            ),
            ("cuno", "names beginning with cuno are cuno's own"),
            ("CUNO_TEST", "names beginning with cuno are cuno's own"),
            ("Cuno-x", "names beginning with cuno are cuno's own"),
            (
                "main",
                "src/main.* would be the program's entry file, not the library",
            ),
            (
                "MAIN",
                "src/main.* would be the program's entry file, not the library",
            ),
            ("a__b", "its identifier would be one C and C++ reserve"),
            ("a-_b", "its identifier would be one C and C++ reserve"),
            ("a_", "its identifier would be one C and C++ reserve"),
            ("a-", "its identifier would be one C and C++ reserve"),
        ] {
            assert_eq!(not_a_library_name(name), Some(why), "{name}");
        }
        for name in [
            "my-lib", "my_lib", "a-b-c", "test", "eq", "mainly", "cunology", "Int", "Std",
        ] {
            assert_eq!(not_a_library_name(name), None, "{name}");
        }

        let dir = tempfile::tempdir().unwrap();
        let env = cuno_core::Env::from_pairs([], cuno_core::NameCase::host());
        let mut shell = Shell::new(Box::new(std::io::sink()), None, &env, false);
        let args = |lib| NewArgs {
            path: PathBuf::from("int"),
            std: Standards::default(),
            compiler: None,
            name: None,
            vcs: Vcs::None,
            lib,
        };
        let refused = new(
            args(true),
            dir.path(),
            cuno_toolchain::HostOs::current(),
            &Env::from_process(),
            &mut shell,
        )
        .unwrap_err();
        assert_eq!(
            refused.to_string(),
            "`int` cannot name a library: it is a keyword of C or C++"
        );
        assert_eq!(refused.exit_class(), ExitClass::Usage);
        assert_eq!(
            refused.help().as_deref(),
            Some("name the package with --name")
        );
        assert!(!dir.path().join("int").exists(), "written before refusing");
        assert!(
            new(
                args(false),
                dir.path(),
                cuno_toolchain::HostOs::current(),
                &Env::from_process(),
                &mut shell
            )
            .is_ok()
        );
    }

    /// Mutation: look only in the directory itself, or not at all; this
    /// test fails.
    #[test]
    fn a_repository_above_counts() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join(".git")).unwrap();
        assert!(inside_repository(&dir.path().join("a").join("app")));
    }

    /// Windows' device names are refused in any case; names that only start
    /// like one are accepted.
    ///
    /// Mutation: compare case-sensitively, drop a family, or refuse `com0`
    /// or `console`; this test fails.
    #[test]
    fn device_names_are_reserved() {
        for name in ["con", "PRN", "Aux", "nul", "com1", "COM9", "lpt5"] {
            assert!(reserved_name(name), "{name}");
        }
        for name in ["console", "com0", "com10", "lpt", "nulls", "auxiliary"] {
            assert!(!reserved_name(name), "{name}");
        }
    }

    /// Mutation: change any message, help or exit class; this test fails.
    #[test]
    fn the_errors_read_as_the_spec_says() {
        let named = NewError::InvalidName {
            name: "1app".into(),
            from_directory: false,
        };
        assert_eq!(named.to_string(), "`1app` is not a valid package name");
        assert_eq!(
            named.help().as_deref(),
            Some("a package name starts with a letter and has only letters, digits, - and _")
        );
        let from_dir = NewError::InvalidName {
            name: "my game".into(),
            from_directory: true,
        };
        assert_eq!(
            from_dir.helps(),
            [
                "a package name starts with a letter and has only letters, digits, - and _",
                "name the package with --name"
            ]
        );
        assert_eq!(named.helps().len(), 1);
        let exists = NewError::Exists {
            path: PathBuf::from("app"),
        };
        assert_eq!(exists.to_string(), "`app` already exists");
        for e in [named, from_dir, exists] {
            assert_eq!(e.exit_class(), ExitClass::Usage);
        }
        let reserved = NewError::ReservedName { name: "con".into() };
        assert_eq!(reserved.to_string(), "`con` is a reserved name on Windows");
        assert_eq!(reserved.help().as_deref(), Some("choose another name"));
        assert_eq!(reserved.exit_class(), ExitClass::Usage);
        let write = NewError::Write {
            path: PathBuf::from("x"),
            reason: "denied".into(),
        };
        assert_eq!(write.to_string(), "cannot write x: denied");
        assert_eq!(write.exit_class(), ExitClass::Setup);
    }

    /// On a file system where names that differ in case are different
    /// files, `cuno init` in a directory holding the manifest in another
    /// case reports the same error the project reports, and writes nothing.
    ///
    /// Mutation: treat it as no manifest, or as `Cuno.toml`; this test
    /// fails.
    #[test]
    fn init_refuses_a_manifest_in_another_case() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("cuno.toml"), "").unwrap();
        let env = cuno_core::Env::from_pairs([], cuno_core::NameCase::host());
        let mut shell = Shell::new(Box::new(std::io::sink()), None, &env, false);
        let args = InitArgs {
            path: PathBuf::from("."),
            std: Standards::default(),
            compiler: None,
            name: Some("app".to_owned()),
            vcs: Vcs::None,
            lib: false,
        };
        let err = init(
            args,
            dir.path(),
            cuno_toolchain::HostOs::Linux,
            &Env::from_process(),
            &mut shell,
        )
        .unwrap_err();
        assert!(err.to_string().starts_with("found cuno.toml in "), "{err}");
        let names: Vec<String> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["cuno.toml"]);
    }
}
