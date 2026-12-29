//! The `cuno` command line: parses it, resolves the settings, dispatches to
//! a command and reports what went wrong, from values the binary collected
//! from the process. Each command is a module that combines the other crates
//! and shows the result.
//!
//! See `docs/en/specs/commands.md` for the commands, options, output and exit
//! codes, and `docs/en/specs/architecture.md`, "What goes in `src/` and
//! `cuno-cli`", for what belongs here.

mod build;
mod clean;
mod deps;
mod doctor;
mod fmt;
mod ide;
mod lint;
mod metadata;
mod new;
mod self_cmd;
mod toolchain;
// The build script's reading of git and cargo's records, included here
// only so its tests run; it is not one of the command modules.
#[cfg(test)]
#[path = "../version_source.rs"]
mod version_source;

use cuno_core::priority::Priority;
use std::ffi::OsString;
use std::io::{BufRead, Write};
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};

use clap::{Args, CommandFactory, FromArgMatches, Parser, Subcommand, ValueEnum};
use cuno_core::{ColorChoice, CunoError, Env, ExitClass, Shell, Verbosity};
use cuno_manifest::{CliSettings, ConfigError, Inputs, Settings};

// So the binary, which may depend only on this crate and `cuno-core`, can
// name the host it collects (`architecture.md`, "Dependencies between
// crates").
pub use cuno_toolchain::HostOs;
use cuno_toolchain::{Target, ToolchainError};

/// What only the process has, collected by the binary and passed in as
/// values: no library reads the process itself (`docs/en/specs/
/// architecture.md`, "Dependencies between crates").
pub struct Process {
    /// The command line, the program's name first.
    pub args: Vec<OsString>,
    /// The environment variables.
    pub env: Env,
    /// The current directory, or why it cannot be read. Only a command that
    /// needs it reports the reason, so `--help` works without one.
    pub cwd: Result<PathBuf, String>,
    /// The operating system cuno runs on.
    pub host: HostOs,
    /// The temporary directory.
    pub temp: PathBuf,
    /// Where the running executable is, or why that cannot be found. Only
    /// `cuno self` needs it.
    pub exe: Result<PathBuf, String>,
    /// How many processors this machine has: the default number of jobs.
    pub cores: NonZeroU32,
    /// Standard output: help, the version and the usage. Any writer, so a
    /// test can read what was written.
    pub stdout: Box<dyn Write>,
    /// Whether standard output is a terminal.
    pub stdout_is_terminal: bool,
    /// Standard error: everything else cuno prints.
    pub stderr: Box<dyn Write>,
    /// Whether standard error is a terminal.
    pub stderr_is_terminal: bool,
    /// The width of the terminal standard error writes to, in columns, when
    /// it can be determined.
    pub stderr_width: Option<usize>,
    /// Standard input, from which cuno reads the answer to a question it
    /// asks.
    pub stdin: Box<dyn BufRead>,
    /// Whether standard input is a terminal; cuno asks a question only on a
    /// terminal.
    pub stdin_is_terminal: bool,
}

/// `--priority`'s value: `low` or `normal` (`docs/en/specs/build.md`,
/// "Parallelism and priority").
fn parse_priority(text: &str) -> Result<Priority, String> {
    Priority::parse(text)
        .ok_or_else(|| format!("`{text}` is not a priority; it can be low or normal"))
}

/// What `cuno --version` prints after `cuno `: the version, then the
/// commit, its date and the target `build.rs` found
/// (`docs/en/specs/commands.md`, "Without a command (`--version` / `--help` / no arguments)").
static VERSION: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
    version_line(
        env!("CARGO_PKG_VERSION"),
        option_env!("CUNO_COMMIT"),
        option_env!("CUNO_COMMIT_DATE"),
        option_env!("CUNO_TARGET"),
    )
});

/// `version`, followed in parentheses by the first 9 digits of `commit`,
/// `date` and `target`, each left out when unknown, and the parentheses
/// too when none is known.
fn version_line(
    version: &str,
    commit: Option<&str>,
    date: Option<&str>,
    target: Option<&str>,
) -> String {
    let short = commit.map(|c| c.get(..9).unwrap_or(c));
    let known: Vec<&str> = [short, date, target].into_iter().flatten().collect();
    if known.is_empty() {
        version.to_owned()
    } else {
        format!("{version} ({})", known.join(" "))
    }
}

/// The top-level command line. Subcommands are added with the milestones that
/// implement them (docs/en/roadmap.md).
#[derive(Parser)]
#[command(
    // `name` is what `--version` prints ("cuno <version>"); `bin_name` is what
    // the usage line prints. Without `bin_name`, clap takes the executable's
    // file name, which is `cuno.exe` on Windows.
    name = "cuno",
    bin_name = "cuno",
    version = VERSION.as_str(),
    // Taken from `description` in Cargo.toml, so the two cannot drift apart.
    about
)]
struct Cli {
    // The line below is the help text `cuno --help` prints for this option,
    // pinned by tests/cli.rs. `None` when not given: only then do `[term]
    // color` and then NO_COLOR apply (docs/en/specs/commands.md, "Available
    // for all commands").
    /// Coloring
    #[arg(long, value_name = "WHEN", value_enum, global = true)]
    color: Option<Color>,

    /// Show more, such as each command a build runs
    #[arg(short, long, global = true, conflicts_with = "quiet")]
    verbose: bool,

    /// Show only errors, warnings and the compilers' output
    #[arg(short, long, global = true)]
    quiet: bool,

    #[command(subcommand)]
    command: Option<Command>,
}

/// The commands (docs/en/specs/commands.md).
#[derive(Subcommand)]
enum Command {
    /// Create a new package
    New {
        /// Where to create it
        #[arg(value_name = "PATH")]
        path: PathBuf,
        /// The standards, which also choose the language: c11 / c17 / c23,
        /// written as c-std, and c++17 / c++20 / c++23, written as cxx-std;
        /// one of each, comma-separated, makes a C++ package with C sources
        /// (default c++20)
        #[arg(long, value_name = "STANDARD")]
        std: Option<String>,
        /// The compiler to write into Cuno.toml's [toolchain] (msvc / clang /
        /// clang-cl / gcc / apple-clang); none is written when not given
        #[arg(long, value_name = "NAME")]
        compiler: Option<String>,
        /// The package's name (default: the directory's)
        #[arg(long, value_name = "NAME")]
        name: Option<String>,
        /// Version control (git / none)
        #[arg(long, value_name = "VCS", value_parser = ["git", "none"], default_value = "git")]
        vcs: String,
        /// Make a library package
        #[arg(long)]
        lib: bool,
    },
    /// Make an existing directory into a package
    Init {
        /// The directory (default: the current one)
        #[arg(value_name = "PATH")]
        path: Option<PathBuf>,
        /// The standards, which also choose the language: c11 / c17 / c23,
        /// written as c-std, and c++17 / c++20 / c++23, written as cxx-std;
        /// one of each, comma-separated, makes a C++ package with C sources
        /// (default: the sources' language, else c++20)
        #[arg(long, value_name = "STANDARD")]
        std: Option<String>,
        /// The compiler to write into Cuno.toml's [toolchain] (msvc / clang /
        /// clang-cl / gcc / apple-clang); none is written when not given
        #[arg(long, value_name = "NAME")]
        compiler: Option<String>,
        /// The package's name (default: the directory's)
        #[arg(long, value_name = "NAME")]
        name: Option<String>,
        /// Version control (git / none)
        #[arg(long, value_name = "VCS", value_parser = ["git", "none"], default_value = "git")]
        vcs: String,
        /// Make a library package
        #[arg(long)]
        lib: bool,
    },
    /// Compile the package
    Build(BuildOpts),
    /// Check the package for errors without building it
    Check {
        /// Check the tests instead of the program
        #[arg(long)]
        tests: bool,
        /// Check both the program and the tests
        #[arg(long)]
        all_targets: bool,
        #[command(flatten)]
        opts: BuildOpts,
    },
    /// Build the package and run one of its executables
    Run {
        /// The executable to run, when there are several
        #[arg(long, value_name = "NAME")]
        bin: Option<String>,
        #[command(flatten)]
        opts: BuildOpts,
        /// Arguments for the program
        #[arg(last = true, value_name = "ARGS")]
        args: Vec<OsString>,
    },
    /// Build the package's tests and run them
    Test {
        /// Run only the tests whose names contain this
        #[arg(value_name = "FILTER")]
        filter: Option<String>,
        /// Show every test's output, not only a failed one's
        #[arg(long)]
        nocapture: bool,
        /// Also write the results as JUnit XML to this file (for CI)
        #[arg(long, value_name = "PATH")]
        junit: Option<std::path::PathBuf>,
        /// Stop a test that runs longer than this many seconds; 0 for no
        /// limit (default: [test] timeout, else 60)
        #[arg(long, value_name = "SECONDS")]
        timeout: Option<u64>,
        /// Start no further test once one has failed
        #[arg(long)]
        fail_fast: bool,
        #[command(flatten)]
        opts: BuildOpts,
    },
    /// Build the package's benchmarks and run them
    Bench {
        /// Run only the benchmarks whose names contain this
        #[arg(value_name = "FILTER")]
        filter: Option<String>,
        /// Stop a benchmark that runs longer than this many seconds; 0 for
        /// no limit (default: [test] timeout, else 60)
        #[arg(long, value_name = "SECONDS")]
        timeout: Option<u64>,
        #[command(flatten)]
        opts: BuildOpts,
    },
    /// Format the package's code with clang-format
    Fmt {
        /// Do not format; fail if any file is not formatted (for CI)
        #[arg(long)]
        check: bool,
        /// The workspace members to format (repeatable)
        #[arg(short, long = "package", value_name = "NAME")]
        package: Vec<String>,
    },
    /// Analyse the package's code with clang-tidy
    // The build commands' --target, --target-dir and -j are declared again
    // here rather than through `BuildOpts`, which would also bring
    // --release and --profile, which lint refuses
    // (docs/en/specs/dev-tools.md, "Target files"); the help text describes
    // what each does for lint.
    Lint {
        /// Fix what clang-tidy can, in the sources themselves
        #[arg(long)]
        fix: bool,
        /// The compiler whose commands are analysed (msvc / clang / clang-cl / gcc / apple-clang)
        #[arg(long, value_name = "NAME")]
        compiler: Option<String>,
        /// The target to analyse for (reserved: an error for now)
        #[arg(long, value_name = "TRIPLE")]
        target: Option<String>,
        /// The build's output directory, which the analysed commands name
        #[arg(long, value_name = "PATH")]
        target_dir: Option<PathBuf>,
        /// How many sources to analyse at once (default: the number of cores)
        #[arg(short, long, value_name = "N")]
        jobs: Option<NonZeroU32>,
        /// The priority the analysis runs at: low (default) or normal
        #[arg(long, value_name = "PRIORITY", value_parser = parse_priority)]
        priority: Option<Priority>,
        /// The workspace members to analyse (repeatable)
        #[arg(short, long = "package", value_name = "NAME")]
        package: Vec<String>,
        #[command(flatten)]
        fetch: FetchOpts,
    },
    /// Remove the build's output
    Clean {
        /// Remove only the release profile's output
        #[arg(long, conflicts_with = "profile")]
        release: bool,
        /// Remove only the given profile's output (dev / release, or one Cuno.toml defines)
        #[arg(long, value_name = "NAME")]
        profile: Option<String>,
        /// The output directory to remove from
        #[arg(long, value_name = "PATH")]
        target_dir: Option<PathBuf>,
    },
    /// Diagnose the environment and show a fix for each problem
    Doctor {
        /// The compiler to diagnose (msvc / clang / clang-cl / gcc / apple-clang)
        #[arg(long, value_name = "NAME")]
        compiler: Option<String>,
    },
    /// Add a dependency to Cuno.toml, fetch it and record it in Cuno.lock
    #[command(group(clap::ArgGroup::new("source").args(["git", "url", "path"]).multiple(false)))]
    #[command(group(clap::ArgGroup::new("reference").args(["tag", "rev", "branch"]).multiple(false).requires("git")))]
    Add {
        /// A library from the recipe index, as NAME or NAME@CONDITION
        #[arg(value_name = "NAME", conflicts_with = "source")]
        name: Option<String>,
        /// From a Git repository
        #[arg(long, value_name = "URL")]
        git: Option<String>,
        /// The tag to check out, with --git
        #[arg(long, value_name = "TAG")]
        tag: Option<String>,
        /// The commit to check out, with --git
        #[arg(long, value_name = "COMMIT")]
        rev: Option<String>,
        /// The branch to check out, with --git
        #[arg(long, value_name = "BRANCH")]
        branch: Option<String>,
        /// From an archive (.zip / .tar.gz)
        #[arg(long, value_name = "URL")]
        url: Option<String>,
        /// From a package on this machine
        #[arg(long, value_name = "PATH")]
        path: Option<PathBuf>,
        /// A condition the package's version must satisfy
        #[arg(long, value_name = "CONDITION")]
        version: Option<String>,
        /// Do not use the network; fail if the source is not in the cache
        #[arg(long)]
        offline: bool,
    },
    /// Remove dependencies from Cuno.toml
    Remove {
        /// The dependencies to remove
        #[arg(value_name = "NAME", required = true)]
        names: Vec<String>,
        /// Do not use the network; fail if a dependency is not in the cache
        #[arg(long)]
        offline: bool,
    },
    /// Fetch the dependencies again and record what they are now
    Update {
        /// Only this dependency, and what it depends on
        #[arg(value_name = "NAME")]
        name: Option<String>,
    },
    /// Show the dependency graph
    Tree {
        #[command(flatten)]
        fetch: FetchOpts,
    },
    /// Write the files an IDE builds and debugs the project with
    Ide {
        #[command(subcommand)]
        ide: IdeCommand,
    },
    /// Print the project as JSON, for IDEs and other tools
    Metadata {
        /// The workspace members to describe (repeatable)
        #[arg(short, long = "package", value_name = "NAME")]
        package: Vec<String>,
        #[command(flatten)]
        fetch: FetchOpts,
    },
    /// Fetch the dependencies and write Cuno.lock, without building
    Fetch {
        #[command(flatten)]
        fetch: FetchOpts,
    },
    /// Copy the dependencies' sources into vendor/, to build without fetching
    Vendor {
        #[command(flatten)]
        fetch: FetchOpts,
    },
    /// List the compilers cuno finds, or choose the default one
    Toolchain {
        #[command(subcommand)]
        command: ToolchainCommand,
    },
    /// Update cuno itself
    #[command(name = "self")]
    SelfCmd {
        #[command(subcommand)]
        command: SelfCommand,
    },
}

/// `cuno self`'s commands (docs/en/specs/commands.md).
#[derive(Subcommand)]
enum SelfCommand {
    /// Update cuno to the latest release
    Update,
    /// Remove cuno's home and, if its installer placed it, cuno itself
    Uninstall {
        /// Remove without asking
        #[arg(short = 'y', long)]
        yes: bool,
    },
}

/// `cuno toolchain`'s commands (docs/en/specs/commands.md).
#[derive(Subcommand)]
enum ToolchainCommand {
    /// List the compilers and tools cuno finds, and which one builds use
    List,
    /// Make a compiler this user's default
    Default {
        /// The compiler (msvc / clang / clang-cl / gcc / apple-clang)
        #[arg(value_name = "COMPILER")]
        compiler: String,
    },
}

/// The options of the build commands (docs/en/specs/commands.md, "Available for
/// build commands (`build` / `run` / `check` / `test` / `bench`)").
#[derive(Args)]
struct BuildOpts {
    /// Build with the release profile
    #[arg(long, conflicts_with = "profile")]
    release: bool,
    /// Build with the given profile (dev / release, or one Cuno.toml defines)
    #[arg(long, value_name = "NAME")]
    profile: Option<String>,
    /// The compiler to use (msvc / clang / clang-cl / gcc / apple-clang)
    #[arg(long, value_name = "NAME")]
    compiler: Option<String>,
    /// Cross-compile for a target (reserved)
    #[arg(long, value_name = "TRIPLE")]
    target: Option<String>,
    /// Where to put the build's output
    #[arg(long, value_name = "PATH")]
    target_dir: Option<PathBuf>,
    /// How many steps to run at once (default: the number of cores)
    #[arg(short, long, value_name = "N")]
    jobs: Option<NonZeroU32>,
    /// The priority the build's steps run at: low (default) or normal
    #[arg(long, value_name = "PRIORITY", value_parser = parse_priority)]
    priority: Option<Priority>,
    /// The workspace members to build (repeatable)
    #[arg(short, long = "package", value_name = "NAME")]
    package: Vec<String>,
    #[command(flatten)]
    fetch: FetchOpts,
}

/// `--locked` and `--offline` (docs/en/specs/commands.md, "Available for
/// build commands and `lint` (`build` / `run` / `check` / `test` /
/// `lint`)").
#[derive(Args, Clone, Copy)]
struct FetchOpts {
    /// Fail if Cuno.lock would need rewriting (for CI)
    #[arg(long)]
    locked: bool,
    /// Do not use the network; fail if a dependency is not in the cache
    #[arg(long)]
    offline: bool,
}

impl From<FetchOpts> for Fetching {
    fn from(o: FetchOpts) -> Fetching {
        Fetching {
            network: if o.offline {
                cuno_deps::Network::Offline
            } else {
                cuno_deps::Network::Online
            },
            lock: if o.locked {
                cuno_deps::LockMode::Locked
            } else {
                cuno_deps::LockMode::Write
            },
        }
    }
}

impl From<BuildOpts> for build::BuildArgs {
    fn from(o: BuildOpts) -> build::BuildArgs {
        build::BuildArgs {
            release: o.release,
            profile: o.profile,
            target: o.target,
            fetching: o.fetch.into(),
            packages: o.package,
        }
    }
}

/// The IDEs `cuno ide` writes files for (`docs/en/specs/commands.md`,
/// "`cuno ide vs`").
#[derive(Subcommand)]
enum IdeCommand {
    /// A Visual Studio solution that builds with cuno
    Vs {
        #[command(flatten)]
        fetch: FetchOpts,
    },
    /// VS Code tasks and launch settings that build with cuno
    Vscode {
        #[command(flatten)]
        fetch: FetchOpts,
    },
}

/// The `--color` given on the command line, read before clap parses it so
/// that clap's own output follows it too: the last one before a bare `--`
/// (what follows belongs to the program `cuno run` runs), written as
/// `--color <when>` or `--color=<when>`. A value that is not valid for
/// `--color` counts as none, so the usage error it causes is colored as if
/// `--color` were not given.
fn color_before_parsing(args: &[OsString]) -> Option<ColorChoice> {
    let mut found = None;
    let mut args = args.iter().skip(1);
    while let Some(arg) = args.next() {
        // `Some(None)` is a `--color` whose value is missing or not
        // Unicode, which counts as none like any other invalid value.
        let value = match arg.to_str() {
            Some("--") => break,
            Some("--color") => Some(args.next().and_then(|v| v.to_str())),
            Some(arg) => arg.strip_prefix("--color=").map(Some),
            None => arg
                .as_encoded_bytes()
                .starts_with(b"--color=")
                .then_some(None),
        };
        if let Some(value) = value {
            found = Some(
                value
                    .and_then(|v| Color::from_str(v, false).ok())
                    .map(ColorChoice::from),
            );
        }
    }
    found.flatten()
}

/// Whether clap's output is written with its colors on a stream, as decided
/// by [`cuno_core::colors`] with no configured choice, since clap prints
/// before the config files are read. Never clap's own `Auto`, which reads
/// `CLICOLOR_FORCE`, a variable cuno does not read.
fn parser_color(given: Option<ColorChoice>, no_color: bool, terminal: bool) -> clap::ColorChoice {
    if cuno_core::colors(given, None, no_color, terminal) {
        clap::ColorChoice::Always
    } else {
        clap::ColorChoice::Never
    }
}

/// The values of `--color`. A separate type because `cuno-core` does not
/// depend on clap.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
enum Color {
    Auto,
    Always,
    Never,
}

impl From<Color> for ColorChoice {
    fn from(color: Color) -> ColorChoice {
        match color {
            Color::Auto => ColorChoice::Auto,
            Color::Always => ColorChoice::Always,
            Color::Never => ColorChoice::Never,
        }
    }
}

/// Carries out the command line `process` holds and returns the exit code
/// the binary exits with.
pub fn run(process: Process) -> i32 {
    let Process {
        args,
        env,
        cwd,
        host,
        temp,
        exe,
        cores,
        mut stdout,
        stdout_is_terminal,
        mut stderr,
        stderr_is_terminal,
        stderr_width,
        mut stdin,
        stdin_is_terminal,
    } = process;
    // What clap prints itself is colored by cuno's rule, not clap's
    // (docs/en/specs/commands.md, "Available for all commands"): `--color`
    // as written, then NO_COLOR, then whether the output is a terminal.
    let given = color_before_parsing(&args);
    let no_color = env.get("NO_COLOR").is_some();
    let stdout_color = parser_color(given, no_color, stdout_is_terminal);
    let stderr_color = parser_color(given, no_color, stderr_is_terminal);
    // An alias is replaced by what it stands for before anything is parsed
    // (`docs/en/specs/manifest.md`, "`[alias]`").
    // Without a current directory no project is found, and reporting that
    // error is left to the command.
    let expanded = match &cwd {
        Ok(dir) => expand_alias(args, &env, dir, host, cores),
        Err(_) => Ok(args),
    };
    let args = match expanded {
        Ok(args) => args,
        Err(error) => {
            let mut shell = Shell::new(stderr, given, &env, stderr_is_terminal);
            shell.set_width(stderr_width);
            return report(&mut shell, &error);
        }
    };
    // On `--version`, `--help` and usage errors, clap's output is printed
    // and its code returned: 0 for the first two and 2 for a usage error,
    // as the spec's exit codes require. clap's output carries its styles
    // whatever color the command is given; whether they are written is
    // decided per stream, in `print_clap`.
    let cli = match Cli::command().try_get_matches_from(&args) {
        // Formatted against the command, as `Cli::parse` does, so that such
        // an error also carries the usage line.
        Ok(matches) => match Cli::from_arg_matches(&matches) {
            Ok(cli) => cli,
            Err(e) => {
                let e = e.format(&mut Cli::command());
                return print_clap(&e, stdout_color, stderr_color, &mut stdout, &mut stderr);
            }
        },
        Err(error) => {
            return print_clap(&error, stdout_color, stderr_color, &mut stdout, &mut stderr);
        }
    };
    let mut shell = Shell::new(
        stderr,
        cli.color.map(ColorChoice::from),
        &env,
        stderr_is_terminal,
    );
    shell.set_width(stderr_width);
    // Computed once, for every command that builds or lays out a build;
    // only those commands report a host cuno cannot build on.
    let build_target = Target::native(host);
    let given = Values {
        env: &env,
        cwd: &cwd,
        exe: &exe,
        host,
        build_target: &build_target,
        temp: &temp,
        cores,
        stdout_is_terminal,
    };
    let input = Input {
        stdin: stdin.as_mut(),
        is_terminal: stdin_is_terminal,
    };
    match dispatch(cli, given, &mut shell, stdout_color, &mut stdout, input) {
        Ok(code) => code,
        Err(error) => report(&mut shell, &*error),
    }
}

/// The names of cuno's own commands as clap knows them, `help` included.
fn command_names() -> Vec<String> {
    let cli = Cli::command();
    let mut names: Vec<String> = cli
        .get_subcommands()
        .flat_map(|c| std::iter::once(c.get_name()).chain(c.get_all_aliases()))
        .map(str::to_owned)
        .collect();
    names.push("help".to_owned());
    names
}

/// Checks that no alias in `aliases` takes a built-in command's name, and
/// that each expands to a built-in command: an alias cannot change what a
/// command does, nor run another alias (`docs/en/specs/manifest.md`,
/// "`[alias]`"). Checked here, not where the configs are read, because only
/// the CLI knows its commands.
fn check_aliases(
    aliases: &std::collections::BTreeMap<String, cuno_manifest::Alias>,
) -> Result<(), ConfigError> {
    let commands = command_names();
    let refused = aliases.iter().find_map(|(name, alias)| {
        let refused = |message: String, help: &str| ConfigError {
            message,
            location: Some(alias.location.clone()),
            help: Some(help.to_owned()),
            quoted: Vec::new(),
        };
        // Never empty: reading the config refuses an empty expansion.
        let first = &alias.args[0];
        if commands.contains(name) {
            Some(refused(
                format!("alias `{name}` cannot take the name of a built-in command"),
                "rename the alias; a built-in command cannot be replaced",
            ))
        } else if !commands.contains(first) {
            Some(refused(
                format!("alias `{name}` runs `{first}`, which is not a built-in command"),
                "an alias expands to a built-in command, not to another alias",
            ))
        } else {
            None
        }
    });
    refused.map_or(Ok(()), Err)
}

/// The options every command takes, which may come before an alias as
/// before a command (`docs/en/specs/manifest.md`, "`[alias]`"), each with
/// whether it takes the next argument as its value.
const GLOBAL_OPTIONS: [(&str, bool); 5] = [
    ("--color", true),
    ("-v", false),
    ("--verbose", false),
    ("-q", false),
    ("--quiet", false),
];

/// `args` with the word that names an alias replaced by the alias the
/// configs define: that word is the first argument after the options every
/// command takes. `args` are returned unchanged when that word is a command
/// or not an alias, or when an option other than those comes first; clap
/// then reports any error. The configs are read only when the word is not a
/// command.
fn expand_alias(
    args: Vec<OsString>,
    env: &Env,
    cwd: &Path,
    host: HostOs,
    cores: NonZeroU32,
) -> Result<Vec<OsString>, ConfigError> {
    let mut at = 1;
    let first = loop {
        let Some(word) = args.get(at).and_then(|a| a.to_str()) else {
            return Ok(args);
        };
        if !word.starts_with('-') {
            break word;
        }
        let option = word.split_once('=').map_or(word, |(name, _)| name);
        match GLOBAL_OPTIONS.iter().find(|(name, _)| *name == option) {
            Some((_, true)) if !word.contains('=') => at += 2,
            Some(_) => at += 1,
            None => return Ok(args),
        }
    };
    if command_names().iter().any(|c| c == first) {
        return Ok(args);
    }
    // Without a cuno home no config is read, and the command reports the
    // error.
    let Ok(home) = cuno_core::cuno_home(env, host) else {
        return Ok(args);
    };
    // Offline: nothing reaches the network before the command's own
    // options, `--offline` among them, are parsed. A base from Git that has
    // not been fetched yet is an error here, as it is under `--offline`.
    let bases = quiet_bases(&home, cuno_deps::Network::Offline, env, host, cwd);
    let settings = cuno_manifest::resolve(Inputs {
        cwd,
        env,
        host,
        cli: &cuno_manifest::CliSettings::default(),
        cores,
        bases: &bases,
    })?
    .value;
    check_aliases(&settings.aliases)?;
    let Some(alias) = settings.aliases.get(first) else {
        return Ok(args);
    };
    let mut expanded = args[..at].to_vec();
    expanded.extend(alias.args.iter().map(OsString::from));
    expanded.extend(args[at + 1..].iter().cloned());
    Ok(expanded)
}

/// Writes clap's output for `--help`, `--version` or a usage error where
/// clap writes it (stdout for the first two, stderr for an error), in that
/// stream's color, and returns its exit code.
fn print_clap(
    error: &clap::Error,
    stdout_color: clap::ColorChoice,
    stderr_color: clap::ColorChoice,
    stdout: &mut Box<dyn Write>,
    stderr: &mut Box<dyn Write>,
) -> i32 {
    let (out, color) = if error.use_stderr() {
        (stderr, stderr_color)
    } else {
        (stdout, stdout_color)
    };
    // A usage error quotes the argument as given, so its text is escaped as
    // cuno's messages are, keeping its own color (`commands.md`, "Format").
    // Help and version, the "errors" on standard output, contain no value
    // cuno did not write, and are written as clap made them. Without color,
    // clap's own rendering drops any escape sequence, including the
    // argument's. A failed write (a closed stream) is ignored, as clap
    // ignores it: the exit code stays clap's.
    if !error.use_stderr() {
        let _ = write_styled(out.as_mut(), &error.render(), color);
        return error.exit_code();
    }
    let colored = color == clap::ColorChoice::Always;
    let rendered = error.render();
    let text = if colored {
        rendered.ansi().to_string()
    } else {
        rendered.to_string()
    };
    let _ = out
        .write_all(cuno_core::escaped_message(&text, colored).as_bytes())
        .and_then(|()| out.flush());
    error.exit_code()
}

/// Writes `text` plain, or with its colors when `color` is set. clap's own
/// printing writes to the process's streams and exits, which a library may
/// not do, so clap's output is written here to the given streams.
fn write_styled(
    out: &mut dyn Write,
    text: &clap::builder::StyledStr,
    color: clap::ColorChoice,
) -> std::io::Result<()> {
    match color {
        clap::ColorChoice::Always => write!(out, "{}", text.ansi())?,
        _ => write!(out, "{text}")?,
    }
    out.flush()
}

/// The values the commands take from [`Process`], borrowed after the
/// standard streams have been moved into the shell and the usage output.
#[derive(Clone, Copy)]
struct Values<'a> {
    env: &'a Env,
    cwd: &'a Result<PathBuf, String>,
    host: HostOs,
    build_target: &'a Result<Target, ToolchainError>,
    temp: &'a Path,
    exe: &'a Result<PathBuf, String>,
    cores: NonZeroU32,
    /// Whether standard output is a terminal, in which case data output
    /// escapes text cuno did not write (`docs/en/specs/commands.md`,
    /// "Format").
    stdout_is_terminal: bool,
}

impl Values<'_> {
    /// The current directory, or the error a command reports without it.
    fn cwd(&self) -> Result<PathBuf, Box<dyn CunoError>> {
        self.cwd
            .clone()
            .map_err(|e| Box::new(CwdError(e)) as Box<dyn CunoError>)
    }

    /// The target that builds on this host produce programs for, or, on a
    /// host cuno cannot build on, the error a building command reports
    /// (exit code 3).
    fn build_target(&self) -> Result<Target, Box<dyn CunoError>> {
        self.build_target
            .clone()
            .map_err(|e| Box::new(e) as Box<dyn CunoError>)
    }
}

/// A workspace's members read as written, with no dependency resolved, for
/// a command that needs their settings and builds nothing; none outside a
/// workspace.
pub(crate) fn members_as_written(
    settings: &Settings,
    env: &cuno_core::Env,
    host: cuno_toolchain::HostOs,
    cwd: &Path,
) -> Result<Vec<cuno_manifest::ResolvedPackage>, Box<dyn CunoError>> {
    let Some(workspace) = &settings.workspace else {
        return Ok(Vec::new());
    };
    let bases = quiet_bases(&settings.home, cuno_deps::Network::Online, env, host, cwd);
    let mut members = Vec::new();
    for member in &workspace.members {
        let manifest = cuno_manifest::load_package(
            &cuno_manifest::Project {
                root: member.root.clone(),
            },
            Some(workspace),
            host.name_case(),
            cwd,
            &bases,
        )
        .map_err(|e| Box::new(e) as Box<dyn CunoError>)?
        .value;
        members.push(cuno_manifest::ResolvedPackage::new(
            member.root.clone(),
            manifest,
        ));
    }
    Ok(members)
}

/// A reader of bases from Git for a package read after the settings were.
/// Its own base was recorded at that point, and a base another project
/// names is recorded by that project, so only an already recorded commit is
/// used; nothing is written and nothing is shown
/// (`docs/en/specs/manifest.md`, "Fetching and recording").
pub(crate) fn quiet_bases<'a>(
    home: &Path,
    network: cuno_deps::Network,
    env: &'a cuno_core::Env,
    host: cuno_toolchain::HostOs,
    cwd: &'a Path,
) -> cuno_deps::GitBases<'a> {
    cuno_deps::GitBases::new(
        Ok(home.to_owned()),
        network,
        cuno_deps::LockMode::ReadOnly,
        false,
        true,
        env,
        Box::new(cuno_toolchain::SystemRunner::with_limit(
            cuno_deps::GIT_TIMEOUT,
        )),
        host,
        cwd,
        Shell::new(Box::new(std::io::sink()), None, env, false),
    )
}

/// The inputs to resolving settings, apart from the reader of a base from
/// Git.
struct Inputs0<'a> {
    cwd: &'a Path,
    env: &'a cuno_core::Env,
    host: cuno_toolchain::HostOs,
    cores: std::num::NonZeroU32,
    cli: &'a CliSettings,
}

/// What a writer buffered, to be shown later through the command's shell.
#[derive(Clone, Default)]
struct Captured(std::rc::Rc<std::cell::RefCell<Vec<u8>>>);

impl std::io::Write for Captured {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.borrow_mut().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// The settings `inputs` resolve to, with a base from Git fetched and
/// recorded as `fetching` allows (`forget`: resolved again, as `cuno
/// update` does), and what was fetched shown before the settings' warnings
/// (`docs/en/specs/manifest.md`, "Fetching and recording").
///
/// The settings are returned with `[term] color` applied to `shell` before
/// their warnings are printed, so every command colors as configured
/// (`docs/en/specs/commands.md`, "Available for all commands"). An error is
/// returned before any configuration file is applied, so it is shown as
/// `--color` and `NO_COLOR` alone decide.
fn resolve_settings(
    inputs: Inputs0<'_>,
    fetching: Fetching,
    forget: bool,
    shell: &mut Shell,
) -> Result<Settings, ConfigError> {
    let Inputs0 {
        cwd,
        env,
        host,
        cores,
        cli,
    } = inputs;
    let printed = Captured::default();
    let color = if shell.uses_color() {
        ColorChoice::Always
    } else {
        ColorChoice::Never
    };
    // Reported the way the command reports: `-q` leaves its status lines
    // out.
    let mut told = Shell::new(Box::new(printed.clone()), Some(color), env, false);
    told.set_verbosity(shell.verbosity());
    let bases = cuno_deps::GitBases::new(
        cuno_core::cuno_home(env, host).map_err(|e| e.to_string()),
        fetching.network,
        fetching.lock,
        forget,
        false,
        env,
        Box::new(cuno_toolchain::SystemRunner::with_limit(
            cuno_deps::GIT_TIMEOUT,
        )),
        host,
        cwd,
        told,
    );
    let loaded = cuno_manifest::resolve(Inputs {
        cwd,
        env,
        host,
        cli,
        cores,
        bases: &bases,
    });
    let asked = bases.asked();
    drop(bases);
    shell.raw(&printed.0.borrow());
    let loaded = loaded?;
    check_aliases(&loaded.value.aliases)?;
    // A base the lock records that the Cuno.toml beside it no longer names.
    let lock_dir = (loaded.value.workspace.as_ref().map(|w| w.root.clone()))
        .or_else(|| loaded.value.project.as_ref().map(|p| p.root().to_owned()));
    if let Some(dir) = lock_dir
        && !asked
            .iter()
            .any(|a| cuno_core::paths::same(a, &dir, host.name_case()))
    {
        cuno_deps::forget_base(&dir, fetching.lock, cwd)?;
    }
    shell.configure(loaded.value.color, loaded.value.verbose);
    for warning in &loaded.warnings {
        shell.warning_lines(&warning.message, warning.detail());
    }
    Ok(loaded.value)
}

/// Fills `settings.members` with the members of the workspace they were
/// read in, each read from its `Cuno.toml` alone, with no Git access shown
/// or written; settings read outside a workspace are returned as they are.
/// The compiler a member selects depends on its own settings and not on
/// its dependencies, so `cuno toolchain` reads no dependency and works
/// where none is fetched yet (`docs/en/specs/commands.md`, "`cuno
/// toolchain list`"). doctor reads the members through dependency
/// resolution instead, as it diagnoses the dependencies too.
fn with_members_read(
    mut settings: Settings,
    env: &cuno_core::Env,
    host: cuno_toolchain::HostOs,
    cwd: &Path,
    shell: &mut Shell,
) -> Result<Settings, ConfigError> {
    let Some(workspace) = settings.workspace.clone() else {
        return Ok(settings);
    };
    let bases = quiet_bases(&settings.home, cuno_deps::Network::Online, env, host, cwd);
    for member in &workspace.members {
        let loaded = cuno_manifest::load_package(
            &cuno_manifest::Project {
                root: member.root.clone(),
            },
            Some(&workspace),
            host.name_case(),
            cwd,
            &bases,
        )?;
        cuno_manifest::refuse_misspelt(&loaded.warnings)?;
        for warning in &loaded.warnings {
            shell.warning_lines(&warning.message, warning.detail());
        }
        settings.members.push(cuno_manifest::ResolvedPackage::new(
            member.root.clone(),
            loaded.value,
        ));
    }
    Ok(settings)
}

/// What resolving dependencies may do: use the network, and write
/// `Cuno.lock`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Fetching {
    pub(crate) network: cuno_deps::Network,
    pub(crate) lock: cuno_deps::LockMode,
}

/// What `BuildArgs`, which derives `Default`, holds when no option is
/// given.
impl Default for Fetching {
    /// Fetch what is missing, and write `Cuno.lock`.
    fn default() -> Fetching {
        Fetching {
            network: cuno_deps::Network::Online,
            lock: cuno_deps::LockMode::Write,
        }
    }
}

/// `path` as given in a command's argument, resolved against `cwd` the way
/// every path the user writes is (`cuno_manifest`'s `resolve_path`): a
/// path that depends on the current drive is refused, with the same error
/// wherever it was given.
pub(crate) fn argument_path(path: &Path, cwd: &Path) -> Result<PathBuf, DriveRelativePath> {
    cuno_manifest::resolve_path(path, cwd).map_err(|_| DriveRelativePath(path.to_owned()))
}

/// A path argument that depends on the current drive on Windows (`/x`,
/// `C:x`): exit code 3 (`docs/en/specs/commands.md`, "`cuno new <path>`").
#[derive(Debug)]
pub(crate) struct DriveRelativePath(pub(crate) PathBuf);

impl std::fmt::Display for DriveRelativePath {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "the path is `{}`, which depends on the current drive",
            self.0.display()
        )
    }
}

impl std::error::Error for DriveRelativePath {}

impl CunoError for DriveRelativePath {
    fn exit_class(&self) -> ExitClass {
        ExitClass::Setup
    }

    fn help(&self) -> Option<String> {
        Some("write an absolute path, or a path relative to the current directory".to_owned())
    }
}

/// Whether a command fetches the tools a recipe builds with: a command that
/// builds does, and one that only reads the graph does not
/// (`docs/en/specs/dependencies.md`, "Building").
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tools {
    /// Fetch them when the graph uses a recipe.
    Fetch,
    /// Leave them.
    Leave,
}

/// `settings` with the project's dependencies resolved, fetched as
/// `fetching` allows (`docs/en/specs/dependencies.md`, "Resolution" and
/// "When sources are fetched and what is used"), and their warnings
/// printed. Used by the commands that build or analyse the package, which
/// all see the same dependencies. `cuno fmt` resolves none, as it formats
/// only the package's own files. A command calls this once its own
/// arguments are checked, so that an error in them is reported before
/// anything is fetched.
// The host and the target are separate parameters
// (`cuno_toolchain::Target`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn with_dependencies(
    mut settings: Settings,
    fetching: Fetching,
    tools: Tools,
    packages: &[String],
    env: &cuno_core::Env,
    host: cuno_toolchain::HostOs,
    target: Target,
    cwd: &Path,
    shell: &mut Shell,
) -> Result<Settings, ConfigError> {
    // A workspace resolves every member together, whichever members are
    // built (`docs/en/specs/manifest.md`, "What is shared").
    if let Some(workspace) = settings.workspace.clone() {
        let all = deps::with_resolve_options(
            &settings,
            fetching,
            cuno_deps::Forget::Nothing,
            &[],
            env,
            host,
            target,
            cwd,
            |options| {
                let all = deps::resolve_members(
                    &workspace,
                    settings.project.as_ref(),
                    cwd,
                    options,
                    shell,
                )?;
                // Fetched for the members the command acts on, not for a
                // member it does not build (`docs/en/specs/manifest.md`,
                // "What is shared"). A `-p` naming no member is refused
                // once the settings are resolved, so it fetches nothing.
                if tools == Tools::Fetch {
                    let acted = cuno_manifest::choose::acted_on(
                        &workspace,
                        &all.members,
                        settings.project.as_ref(),
                        packages,
                    )
                    .unwrap_or_default();
                    for member in acted {
                        cuno_deps::fetch_tools(member, options, shell)?;
                    }
                }
                Ok::<_, ConfigError>(all)
            },
        )?;
        for (verb, text) in &all.changes {
            shell.status(verb, text);
        }
        for warning in &all.warnings {
            shell.warning_lines(&warning.message, warning.detail());
        }
        if tools == Tools::Fetch {
            // A library two members use is warned about once.
            let mut said = std::collections::BTreeSet::new();
            let acted = cuno_manifest::choose::acted_on(
                &workspace,
                &all.members,
                settings.project.as_ref(),
                packages,
            )
            .unwrap_or_default();
            for member in acted {
                for warning in cuno_deps::license_warnings(member) {
                    if said.insert(warning.message()) {
                        shell.warning(warning.message());
                        shell.help(warning.help());
                    }
                }
            }
        }
        settings.dependency_sources = (all.lock.packages.iter())
            .map(|p| (p.name.clone(), cuno_deps::shown_source(&p.source)))
            .filter(|(_, shown)| !shown.is_empty())
            .collect();
        let case = host.name_case();
        settings.project = settings.project.take().map(|own| {
            (all.members.iter())
                .find(|m| cuno_core::paths::same(m.root(), own.root(), case))
                .cloned()
                .unwrap_or(own)
        });
        settings.members = all.members;
        return Ok(settings);
    }
    if let Some(package) = settings.project.take() {
        let resolved = deps::with_resolve_options(
            &settings,
            fetching,
            cuno_deps::Forget::Nothing,
            &[],
            env,
            host,
            target,
            cwd,
            |options| {
                let resolved = deps::resolve_package(package, &settings, cwd, options, shell)?;
                if tools == Tools::Fetch {
                    cuno_deps::fetch_tools(&resolved.root, options, shell)?;
                }
                Ok::<_, ConfigError>(resolved)
            },
        )?;
        for (verb, text) in &resolved.changes {
            shell.status(verb, text);
        }
        for warning in &resolved.warnings {
            shell.warning_lines(&warning.message, warning.detail());
        }
        // What the dependencies' licenses ask of a program built with them,
        // for the commands that build (`dependencies.md`, "Linking").
        if tools == Tools::Fetch {
            for warning in cuno_deps::license_warnings(&resolved.root) {
                shell.warning(warning.message());
                shell.help(warning.help());
            }
        }
        // For each dependency's `Compiling` line, as `cuno tree` shows it
        // (commands.md, "`cuno build` / `cuno check`"). The lock's root
        // entry would show as empty and is left out: the project's line
        // names its compiler instead.
        settings.dependency_sources = resolved
            .lock
            .packages
            .iter()
            .map(|p| (p.name.clone(), cuno_deps::shown_source(&p.source)))
            .filter(|(_, shown)| !shown.is_empty())
            .collect();
        settings.project = Some(resolved.root);
    }
    Ok(settings)
}

/// `cuno new`'s settings: only the user's `[term]`, applied to `shell`,
/// since the project around the new package is not the new package's own
/// (`docs/en/specs/commands.md`, "Available for all commands").
fn resolve_user_settings(
    env: &Env,
    host: HostOs,
    cwd: &Path,
    shell: &mut Shell,
) -> Result<(), ConfigError> {
    let loaded = cuno_manifest::resolve_user(env, host, cwd)?;
    shell.configure(loaded.value.color, loaded.value.verbose);
    for warning in &loaded.warnings {
        shell.warning_lines(&warning.message, warning.detail());
    }
    Ok(())
}

/// Carries out the parsed command line and returns the exit code. Every
/// error a command can hit is returned here rather than printed where it
/// happens; `doctor` prints its problems itself and only reports how many.
/// `help_color` is how the usage printed with no command is colored.
fn dispatch(
    cli: Cli,
    given: Values<'_>,
    shell: &mut Shell,
    help_color: clap::ColorChoice,
    stdout: &mut Box<dyn Write>,
    input: Input<'_>,
) -> Result<i32, Box<dyn CunoError>> {
    let env = given.env;
    // Destructured rather than ignored, so that adding a field to `Cli`
    // fails to compile here until it is handled.
    let Cli {
        color: _,
        verbose,
        quiet,
        command,
    } = cli;

    // Before anything is written, so no status line bypasses `-q`.
    shell.set_verbosity(if quiet {
        Verbosity::Quiet
    } else if verbose {
        Verbosity::Verbose
    } else {
        Verbosity::Normal
    });

    #[cfg(debug_assertions)]
    test_trigger::fire(env)?;

    let (goal, opts) = match command {
        Some(Command::Build(opts)) => (build::Goal::Build, opts),
        Some(Command::Check {
            tests,
            all_targets,
            opts,
        }) => (
            // `--all-targets` wins over `--tests` (commands.md, "`cuno
            // build` / `cuno check`").
            build::Goal::Check {
                programs: !tests || all_targets,
                tests: tests || all_targets,
            },
            opts,
        ),
        Some(Command::Run { bin, opts, args }) => (build::Goal::Run { bin, args }, opts),
        Some(Command::Test {
            filter,
            nocapture,
            junit,
            timeout,
            fail_fast,
            opts,
        }) => (
            build::Goal::Test {
                filter,
                nocapture,
                junit,
                timeout,
                fail_fast,
            },
            opts,
        ),
        Some(Command::Bench {
            filter,
            timeout,
            mut opts,
        }) => {
            // `release` unless a profile is named (commands.md, "`cuno
            // bench [filter]`").
            if opts.profile.is_none() {
                opts.release = true;
            }
            (build::Goal::Bench { filter, timeout }, opts)
        }
        Some(Command::Clean {
            release,
            profile,
            target_dir,
        }) => {
            let cwd = given.cwd()?;
            let cli = CliSettings {
                target_dir,
                ..CliSettings::default()
            };
            let resolved = resolve_settings(
                Inputs0 {
                    cwd: &cwd,
                    env,
                    host: given.host,
                    cores: given.cores,
                    cli: &cli,
                },
                Fetching::default(),
                false,
                shell,
            );
            clean::clean(
                clean::CleanArgs { release, profile },
                resolved,
                given.env,
                &cwd,
                given.host,
                given.build_target()?,
                shell,
            )?;
            return Ok(0);
        }
        Some(Command::New {
            path,
            std,
            compiler,
            name,
            vcs,
            lib,
        }) => {
            let cwd = given.cwd()?;
            resolve_user_settings(env, given.host, &cwd, shell).map_err(cuno_core::boxed)?;
            // `--std` is read here, not by clap, so a refusal carries cuno's
            // message and help (`commands.md`, "`cuno new <path>`").
            let args = new::NewArgs {
                path,
                std: new::standard_option(std.as_deref())
                    .map_err(|e| Box::new(e) as Box<dyn CunoError>)?,
                name,
                vcs: if vcs == "none" {
                    new::Vcs::None
                } else {
                    new::Vcs::Git
                },
                lib,
                compiler: written_compiler(compiler.as_deref(), given.host)?,
            };
            new::new(args, &cwd, given.host, env, shell)
                .map_err(|e| Box::new(e) as Box<dyn CunoError>)?;
            return Ok(0);
        }
        Some(Command::Init {
            path,
            std,
            compiler,
            name,
            vcs,
            lib,
        }) => {
            let cwd = given.cwd()?;
            resolve_user_settings(env, given.host, &cwd, shell).map_err(cuno_core::boxed)?;
            // `--std` is read here, not by clap, so a refusal carries cuno's
            // message and help (`commands.md`, "`cuno new <path>`").
            let args = new::InitArgs {
                path: path.unwrap_or_else(|| PathBuf::from(".")),
                std: new::standard_option(std.as_deref())
                    .map_err(|e| Box::new(e) as Box<dyn CunoError>)?,
                name,
                vcs: if vcs == "none" {
                    new::Vcs::None
                } else {
                    new::Vcs::Git
                },
                lib,
                compiler: written_compiler(compiler.as_deref(), given.host)?,
            };
            new::init(args, &cwd, given.host, env, shell)?;
            return Ok(0);
        }
        Some(Command::Fmt { check, package }) => {
            let cwd = given.cwd()?;
            let resolved = resolve_settings(
                Inputs0 {
                    cwd: &cwd,
                    env,
                    host: given.host,
                    cores: given.cores,
                    cli: &CliSettings::default(),
                },
                Fetching::default(),
                false,
                shell,
            );
            return fmt::fmt(
                check, &package, resolved, env, &cwd, given.host, given.temp, shell,
            );
        }
        // --target-dir and -j reach lint through the settings, layered as
        // the build commands' are; --target is refused as theirs is, after
        // the settings are resolved and before anything is written
        // (docs/en/specs/dev-tools.md, "Target files").
        Some(Command::Lint {
            fix,
            compiler,
            target,
            target_dir,
            jobs,
            priority,
            package,
            fetch,
        }) => {
            let cwd = given.cwd()?;
            let cli = CliSettings {
                compiler,
                target_dir,
                jobs,
                priority,
            };
            let resolved = resolve_settings(
                Inputs0 {
                    cwd: &cwd,
                    env,
                    host: given.host,
                    cores: given.cores,
                    cli: &cli,
                },
                fetch.into(),
                false,
                shell,
            );
            build::refuse_target(target.as_deref())?;
            let build_target = given.build_target()?;
            let resolved = resolved.and_then(|s| {
                with_dependencies(
                    s,
                    fetch.into(),
                    Tools::Fetch,
                    &package,
                    env,
                    given.host,
                    build_target,
                    &cwd,
                    shell,
                )
            });
            return lint::lint(
                fix,
                &package,
                resolved,
                env,
                &cwd,
                given.host,
                build_target,
                given.temp,
                shell,
            );
        }
        Some(Command::Doctor { compiler }) => {
            let cwd = given.cwd()?;
            let cli = CliSettings {
                compiler: compiler.clone(),
                ..CliSettings::default()
            };
            let resolved = resolve_settings(
                Inputs0 {
                    cwd: &cwd,
                    env,
                    host: given.host,
                    cores: given.cores,
                    cli: &cli,
                },
                Fetching {
                    network: cuno_deps::Network::Offline,
                    lock: cuno_deps::LockMode::ReadOnly,
                },
                false,
                shell,
            );
            // The doctor fetches nothing and writes no Cuno.lock
            // (docs/en/specs/dependencies.md, "When sources are fetched and
            // what is used").
            let doctor_fetching = Fetching {
                network: cuno_deps::Network::Offline,
                lock: cuno_deps::LockMode::ReadOnly,
            };
            let build_target = given.build_target()?;
            let resolved = resolved.and_then(|s| {
                with_dependencies(
                    s,
                    doctor_fetching,
                    Tools::Leave,
                    &[],
                    env,
                    given.host,
                    build_target,
                    &cwd,
                    shell,
                )
            });
            let problems = doctor::doctor(
                compiler,
                resolved,
                env,
                &cwd,
                given.host,
                build_target,
                given.temp,
                shell,
            );
            return Ok(if problems == 0 { 0 } else { 1 });
        }
        Some(
            command @ (Command::Add { .. }
            | Command::Remove { .. }
            | Command::Update { .. }
            | Command::Tree { .. }
            | Command::Ide { .. }
            | Command::Metadata { .. }
            | Command::Fetch { .. }
            | Command::Vendor { .. }),
        ) => {
            let cwd = given.cwd()?;
            // A base from Git is fetched as the command fetches the graph,
            // and `cuno update` resolves it again
            // (`docs/en/specs/manifest.md`, "Fetching and recording").
            let (base_fetching, forget_base) = match &command {
                Command::Tree { fetch }
                | Command::Ide {
                    ide: IdeCommand::Vs { fetch } | IdeCommand::Vscode { fetch },
                }
                | Command::Metadata { fetch, .. }
                | Command::Fetch { fetch }
                | Command::Vendor { fetch } => (Fetching::from(*fetch), false),
                Command::Update { name } => (Fetching::default(), name.is_none()),
                // Written as the command writes Cuno.lock, after Cuno.toml.
                Command::Add { offline, .. } | Command::Remove { offline, .. } => (
                    Fetching {
                        network: if *offline {
                            cuno_deps::Network::Offline
                        } else {
                            cuno_deps::Network::Online
                        },
                        lock: cuno_deps::LockMode::Write,
                    },
                    false,
                ),
                _ => (Fetching::default(), false),
            };
            let resolved = resolve_settings(
                Inputs0 {
                    cwd: &cwd,
                    env,
                    host: given.host,
                    cores: given.cores,
                    cli: &CliSettings::default(),
                },
                base_fetching,
                forget_base,
                shell,
            );
            let host = given.host;
            let build_target = given.build_target()?;
            return match command {
                Command::Add {
                    name,
                    git,
                    tag,
                    rev,
                    branch,
                    url,
                    path,
                    version,
                    offline,
                } => {
                    let reference = match (tag, rev, branch) {
                        (Some(tag), _, _) => cuno_manifest::GitReference::Tag(tag),
                        (_, Some(rev), _) => cuno_manifest::GitReference::Rev(rev),
                        (_, _, Some(branch)) => cuno_manifest::GitReference::Branch(branch),
                        (None, None, None) => cuno_manifest::GitReference::DefaultBranch,
                    };
                    let added = deps::NewDependency {
                        git,
                        reference,
                        url,
                        path,
                        version,
                    };
                    deps::add(
                        name,
                        added,
                        offline,
                        resolved,
                        env,
                        host,
                        build_target,
                        &cwd,
                        shell,
                    )
                }
                Command::Remove { names, offline } => deps::remove(
                    &names,
                    offline,
                    resolved,
                    env,
                    host,
                    build_target,
                    &cwd,
                    shell,
                ),
                Command::Update { name } => {
                    deps::update(name, resolved, env, host, build_target, &cwd, shell)
                }
                Command::Tree { fetch } => deps::tree(
                    fetch.into(),
                    resolved,
                    env,
                    host,
                    build_target,
                    &cwd,
                    stdout.as_mut(),
                    given.stdout_is_terminal,
                    shell,
                ),
                Command::Ide {
                    ide: IdeCommand::Vs { fetch },
                } => ide::vs::vs(
                    fetch.into(),
                    resolved,
                    env,
                    host,
                    build_target,
                    &cwd,
                    given.exe,
                    given.temp,
                    shell,
                ),
                Command::Ide {
                    ide: IdeCommand::Vscode { fetch },
                } => ide::vscode::vscode(
                    fetch.into(),
                    resolved,
                    env,
                    host,
                    build_target,
                    &cwd,
                    given.temp,
                    shell,
                ),
                Command::Metadata { package, fetch } => metadata::metadata(
                    fetch.into(),
                    &package,
                    resolved,
                    env,
                    host,
                    build_target,
                    &cwd,
                    stdout.as_mut(),
                    shell,
                ),
                Command::Fetch { fetch } => {
                    deps::fetch(fetch.into(), resolved, env, host, build_target, &cwd, shell)
                }
                Command::Vendor { fetch } => {
                    deps::vendor(fetch.into(), resolved, env, host, build_target, &cwd, shell)
                }
                _ => unreachable!("only the dependency commands come here"),
            };
        }
        Some(Command::Toolchain { command }) => {
            let cwd = given.cwd()?;
            let settings = resolve_settings(
                Inputs0 {
                    cwd: &cwd,
                    env,
                    host: given.host,
                    cores: given.cores,
                    cli: &CliSettings::default(),
                },
                Fetching::default(),
                false,
                shell,
            )
            .map_err(cuno_core::boxed)?;
            let settings = with_members_read(settings, env, given.host, &cwd, shell)
                .map_err(cuno_core::boxed)?;
            return match command {
                ToolchainCommand::List => toolchain::list(
                    &settings,
                    env,
                    given.host,
                    stdout.as_mut(),
                    given.stdout_is_terminal,
                    shell,
                ),
                ToolchainCommand::Default { compiler } => {
                    toolchain::default(&compiler, &settings, env, given.host, shell)
                }
            };
        }
        Some(Command::SelfCmd { command }) => {
            // Every layer, as for any command except `cuno new`
            // (docs/en/specs/commands.md, "Available for all commands"): a
            // broken configuration file stops it like any other command.
            let cwd = given.cwd()?;
            resolve_settings(
                Inputs0 {
                    cwd: &cwd,
                    env,
                    host: given.host,
                    cores: given.cores,
                    cli: &CliSettings::default(),
                },
                Fetching::default(),
                false,
                shell,
            )
            .map_err(cuno_core::boxed)?;
            return match command {
                SelfCommand::Update => {
                    self_cmd::update(given.exe, env, given.host, given.temp, shell)
                }
                SelfCommand::Uninstall { yes } => {
                    self_cmd::uninstall(given.exe, env, given.host, yes, input, shell)
                }
            };
        }
        None => {
            // No command was given. Like Cargo, print the usage to stdout and
            // succeed; see docs/en/specs/commands.md, "Without a command
            // (`--version` / `--help` / no arguments)". A failed write (a
            // closed stdout) is ignored, matching what clap does for `--help`
            // and what Cargo does in both cases: the exit code stays 0.
            let usage = Cli::command().render_help();
            let _ = write_styled(stdout.as_mut(), &usage, help_color);
            return Ok(0);
        }
    };
    let cwd = given.cwd()?;
    let cli = CliSettings {
        compiler: opts.compiler.clone(),
        target_dir: opts.target_dir.clone(),
        jobs: opts.jobs,
        priority: opts.priority,
    };
    let resolved = resolve_settings(
        Inputs0 {
            cwd: &cwd,
            env,
            host: given.host,
            cores: given.cores,
            cli: &cli,
        },
        Fetching::from(opts.fetch),
        false,
        shell,
    );
    build::build(
        goal,
        opts.into(),
        resolved,
        env,
        &cwd,
        given.host,
        given.build_target()?,
        given.temp,
        shell,
    )
}

/// Standard input, for the one command that asks.
pub(crate) struct Input<'a> {
    pub(crate) stdin: &'a mut dyn BufRead,
    pub(crate) is_terminal: bool,
}

/// The current directory cannot be read (deleted, or no permission).
#[derive(Debug)]
struct CwdError(String);

impl std::fmt::Display for CwdError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "cannot read the current directory: {}", self.0)
    }
}

impl std::error::Error for CwdError {}

impl CunoError for CwdError {
    fn exit_class(&self) -> cuno_core::ExitClass {
        cuno_core::ExitClass::Setup
    }
}

/// `cuno new` / `cuno init`'s `--compiler`, checked as the build commands'
/// `--compiler` is (an unknown name gives their error), and not searched
/// for on this machine (`commands.md`, "`cuno new <path>`"). It goes
/// through the same `Choices` the build reads, with only the command line
/// set, so the error is exactly theirs; `host` only decides a default,
/// which is never reached when a name is given.
fn written_compiler(
    name: Option<&str>,
    host: HostOs,
) -> Result<Option<cuno_toolchain::compiler::CompilerKind>, Box<dyn CunoError>> {
    name.map(|name| {
        let asked = cuno_toolchain::select::Choices {
            cli: Some(name.to_owned()),
            ..Default::default()
        };
        asked
            .kind(host)
            .map(|(kind, _)| kind)
            .map_err(|e| Box::new(e) as Box<dyn CunoError>)
    })
    .transpose()
}

/// The one place an error is shown and turned into an exit code
/// (docs/en/specs/architecture.md, "What goes in `cuno-core`").
fn report(shell: &mut Shell, error: &dyn CunoError) -> i32 {
    shell.report(error);
    error.exit_class().code()
}

/// A way for tests/cli.rs to make the binary fail before any command can, so
/// that the error path, colors and exit codes are tested through the real
/// process. Compiled into debug builds only (which is what `cargo test`
/// runs); release builds have no trace of it.
#[cfg(debug_assertions)]
mod test_trigger {
    use cuno_core::{CunoError, Env, ExitClass};

    /// `CUNO_TEST_TRIGGER=setup-error` fails with an exit-class-3 error that
    /// has a help line; `CUNO_TEST_TRIGGER=panic` panics.
    pub fn fire(env: &Env) -> Result<(), Box<dyn CunoError>> {
        match env.get("CUNO_TEST_TRIGGER").and_then(|v| v.to_str()) {
            Some("setup-error") => Err(Box::new(Triggered)),
            Some("panic") => panic!("triggered by CUNO_TEST_TRIGGER"),
            _ => Ok(()),
        }
    }

    #[derive(Debug)]
    struct Triggered;
    impl std::fmt::Display for Triggered {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("triggered by CUNO_TEST_TRIGGER")
        }
    }
    impl std::error::Error for Triggered {}
    impl CunoError for Triggered {
        fn exit_class(&self) -> ExitClass {
            ExitClass::Setup
        }
        fn help(&self) -> Option<String> {
            Some("unset CUNO_TEST_TRIGGER".into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cuno_core::NameCase;
    use std::cell::RefCell;
    use std::rc::Rc;

    /// The version, then the commit's first 9 digits, its date and the
    /// target, each left out when unknown and the parentheses too when
    /// none is (`docs/en/specs/commands.md`, "Without a command (`--version` / `--help` / no arguments)").
    ///
    /// Mutations:
    /// - keep the parentheses when nothing is known
    /// - put the date before the commit
    /// - take 7 digits of the commit
    /// - drop a commit shorter than 9 digits, or the line without a target
    ///
    /// Each makes this test fail.
    #[test]
    fn the_version_line_names_what_is_known() {
        let commit = Some("1a2b3c4d5e6f7a8b9c0d1e2f3a4b5c6d7e8f9a0b");
        let date = Some("2026-12-24");
        let target = Some("x86_64-pc-windows-msvc");
        assert_eq!(
            version_line("0.8.0", commit, date, target),
            "0.8.0 (1a2b3c4d5 2026-12-24 x86_64-pc-windows-msvc)"
        );
        assert_eq!(
            version_line("0.8.0", commit, None, target),
            "0.8.0 (1a2b3c4d5 x86_64-pc-windows-msvc)"
        );
        assert_eq!(
            version_line("0.8.0", None, None, target),
            "0.8.0 (x86_64-pc-windows-msvc)"
        );
        assert_eq!(version_line("0.8.0", None, None, None), "0.8.0");
        assert_eq!(
            version_line("0.8.0", Some("abc"), date, None),
            "0.8.0 (abc 2026-12-24)"
        );
    }

    /// Every option clap accepts before a command is one that the alias
    /// search skips over, with or without a value as clap defines it.
    ///
    /// Mutation: add a global option without listing it, or list one with
    /// the wrong arity; this test fails.
    #[test]
    fn the_options_before_an_alias_are_clap_s_global_ones() {
        let cli = Cli::command();
        let mut found = Vec::new();
        for arg in cli.get_arguments().filter(|a| a.is_global_set()) {
            let takes_value = arg.get_action().takes_values();
            if let Some(long) = arg.get_long() {
                found.push((format!("--{long}"), takes_value));
            }
            if let Some(short) = arg.get_short() {
                found.push((format!("-{short}"), takes_value));
            }
        }
        found.sort();
        let mut listed: Vec<(String, bool)> = GLOBAL_OPTIONS
            .iter()
            .map(|(name, value)| ((*name).to_owned(), *value))
            .collect();
        listed.sort();
        assert_eq!(found, listed);
    }

    /// `--profile`'s help, which clap takes from a doc comment and so
    /// cannot take from `Profile`, names every profile `Profile` has, for
    /// every command that accepts it.
    ///
    /// Mutation: add a profile to `Profile` without naming it in the help,
    /// or drop `release` from one command's help; this test fails.
    #[test]
    fn the_profile_help_names_every_profile() {
        let mut cli = Cli::command();
        for command in ["build", "check", "run", "test", "clean"] {
            let sub = cli.find_subcommand_mut(command).expect(command);
            let help = sub
                .get_arguments()
                .find(|a| a.get_id() == "profile")
                .and_then(|a| a.get_help())
                .map(|h| h.to_string())
                .expect(command);
            for name in cuno_manifest::Profile::BUILT_IN.map(|p| p.as_str()) {
                assert!(help.contains(name), "{command}: {help}");
            }
        }
    }

    /// A stream the test reads back after `run` has written to it. With
    /// `buffered`, what is written reaches it only when flushed, as through
    /// a buffered writer.
    #[derive(Clone, Default)]
    struct Captured {
        text: Rc<RefCell<Vec<u8>>>,
        pending: Rc<RefCell<Vec<u8>>>,
        buffered: bool,
    }

    impl Write for Captured {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            let to = if self.buffered {
                &self.pending
            } else {
                &self.text
            };
            to.borrow_mut().extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            let pending = std::mem::take(&mut *self.pending.borrow_mut());
            self.text.borrow_mut().extend(pending);
            Ok(())
        }
    }

    impl Captured {
        fn text(&self) -> String {
            String::from_utf8(self.text.borrow().clone()).unwrap()
        }
    }

    /// How a run is set up: whether each stream is a terminal, the current
    /// directory, and whether stdout buffers.
    struct Setup {
        stdout_is_terminal: bool,
        stderr_is_terminal: bool,
        cwd: Result<PathBuf, String>,
        buffered: bool,
    }

    /// Runs `cuno <args>` with `setup`, in a directory holding no project
    /// and with its own cuno home. Returns the exit code, stdout and
    /// stderr.
    fn run_with(args: &[&str], setup: Setup) -> (i32, String, String) {
        run_on(HostOs::Windows, args, setup)
    }

    /// [`run_with`] on `host`.
    fn run_on(host: HostOs, args: &[&str], setup: Setup) -> (i32, String, String) {
        let dir = tempfile::tempdir().unwrap();
        let env = Env::from_pairs(
            [("CUNO_HOME".into(), dir.path().join("home").into_os_string())],
            NameCase::Insensitive,
        );
        let stdout = Captured {
            buffered: setup.buffered,
            ..Captured::default()
        };
        let stderr = Captured::default();
        let code = run(Process {
            args: std::iter::once("cuno")
                .chain(args.iter().copied())
                .map(OsString::from)
                .collect(),
            env,
            cwd: setup.cwd.map(|_| dir.path().to_owned()),
            host,
            temp: dir.path().to_owned(),
            exe: Err("not needed".to_owned()),
            cores: NonZeroU32::new(2).unwrap(),
            stdout: Box::new(stdout.clone()),
            stdout_is_terminal: setup.stdout_is_terminal,
            stderr: Box::new(stderr.clone()),
            stderr_is_terminal: setup.stderr_is_terminal,
            stderr_width: None,
            stdin: Box::new(std::io::empty()),
            stdin_is_terminal: false,
        });
        (code, stdout.text(), stderr.text())
    }

    fn terminals(stdout_is_terminal: bool, stderr_is_terminal: bool) -> Setup {
        Setup {
            stdout_is_terminal,
            stderr_is_terminal,
            cwd: Ok(PathBuf::new()),
            buffered: false,
        }
    }

    const ESC: char = '\u{1b}';

    /// On a host cuno cannot build on yet, every command that builds or
    /// depends on the build stops with exit code 3, naming the host and the
    /// hosts cuno builds on. A command that does not depend on the OS never
    /// reports it (it may fail here for reasons of its own)
    /// (`docs/en/specs/toolchain.md`, "Linux").
    ///
    /// Mutations:
    /// - give `clean`, `lint`, `doctor`, the dependency commands or the
    ///   build commands `Target::native(HostOs::Windows).unwrap()` in place
    ///   of `given.build_target()?`
    /// - call `given.build_target()?` at the top of the `fmt` arm
    /// - change the help in `ToolchainError`'s `UnsupportedHost`
    ///
    /// Each makes this test fail.
    #[test]
    fn an_unsupported_host_stops_exactly_the_commands_that_build() {
        let macos = HostOs::Other("freebsd");
        let stops: [&[&str]; 13] = [
            &["build"],
            &["check"],
            &["run"],
            &["test"],
            &["clean"],
            &["lint"],
            &["doctor"],
            &["add", "geo"],
            &["remove", "geo"],
            &["update"],
            &["tree"],
            &["fetch"],
            &["vendor"],
        ];
        for args in stops {
            let (code, _, err) = run_on(macos, args, terminals(false, false));
            assert_eq!(code, 3, "{args:?}: {err}");
            let lines: Vec<&str> = err.lines().collect();
            assert!(
                lines.contains(&"error: cuno cannot build on freebsd yet")
                    && lines.contains(&"help: cuno builds on Windows, Linux and macOS"),
                "{args:?}: {err}"
            );
        }
        let works: [&[&str]; 5] = [
            &["new", "x"],
            &["init"],
            &["fmt"],
            &["toolchain", "list"],
            &["self", "update"],
        ];
        for args in works {
            let (_, out, err) = run_on(macos, args, terminals(false, false));
            assert!(!err.contains("cannot build on"), "{args:?}: {out}{err}");
        }
    }

    /// Each stream is colored according to whether it is a terminal, not
    /// according to the other stream: help and the usage on stdout, a usage
    /// error and cuno's own `error:` on stderr
    /// (`docs/en/specs/commands.md`, "Available for all commands").
    ///
    /// Mutations:
    /// - decide a stream's color from the other stream's terminal
    /// - give the shell stdout's color
    /// - write clap's message in the other stream's color
    /// - color the usage with stderr's color
    ///
    /// Each makes this test fail.
    #[test]
    fn each_stream_is_colored_by_its_own_terminal() {
        for (stdout_tty, stderr_tty) in [(true, false), (false, true)] {
            let at = format!("stdout terminal {stdout_tty}, stderr terminal {stderr_tty}");
            let (code, out, _) = run_with(&["--help"], terminals(stdout_tty, stderr_tty));
            assert_eq!((code, out.contains(ESC)), (0, stdout_tty), "{at}: {out}");
            let (code, out, _) = run_with(&[], terminals(stdout_tty, stderr_tty));
            assert_eq!((code, out.contains(ESC)), (0, stdout_tty), "{at}: {out}");
            let (code, out, err) = run_with(&["bogus"], terminals(stdout_tty, stderr_tty));
            assert_eq!((code, out.as_str()), (2, ""), "{at}");
            assert_eq!(err.contains(ESC), stderr_tty, "{at}: {err}");
            let (code, _, err) = run_with(&["clean"], terminals(stdout_tty, stderr_tty));
            assert_eq!(code, 3, "{at}: {err}");
            assert_eq!(err.contains(ESC), stderr_tty, "{at}: {err}");
        }
    }

    /// A current directory that cannot be read is reported, exit code 3, by
    /// every command that needs one, and help still works without one.
    ///
    /// Mutation: run a command somewhere else instead, change the message
    /// or its exit class, or read the directory before `--help`; this test
    /// fails.
    #[test]
    fn an_unreadable_current_directory_is_reported_by_each_command() {
        let unreadable = || Setup {
            cwd: Err("gone".to_owned()),
            ..terminals(false, false)
        };
        for args in [
            &["build"][..],
            &["check"],
            &["run"],
            &["test"],
            &["clean"],
            &["doctor"],
            &["new", "app"],
        ] {
            let (code, _, err) = run_with(args, unreadable());
            assert_eq!(code, 3, "{args:?}: {err}");
            assert_eq!(
                err, "error: cannot read the current directory: gone\n",
                "{args:?}"
            );
        }
        let (code, out, _) = run_with(&["--help"], unreadable());
        assert_eq!(code, 0);
        assert!(out.starts_with("Everything C/C++"), "{out}");
    }

    /// clap's output is flushed, so it is not lost in a buffered stream
    /// when the process ends.
    ///
    /// Mutation: leave out the flush in `write_styled`; this test fails.
    #[test]
    fn help_is_flushed() {
        let (code, out, _) = run_with(
            &["--help"],
            Setup {
                buffered: true,
                ..terminals(false, false)
            },
        );
        assert_eq!(code, 0);
        assert!(out.starts_with("Everything C/C++"), "{out:?}");
    }

    /// Mutation: swap any two arms of `From<Color> for ColorChoice`; this
    /// test fails.
    #[test]
    fn color_values_map_to_the_same_choice() {
        assert_eq!(ColorChoice::from(Color::Auto), ColorChoice::Auto);
        assert_eq!(ColorChoice::from(Color::Always), ColorChoice::Always);
        assert_eq!(ColorChoice::from(Color::Never), ColorChoice::Never);
    }

    fn given(args: &[&str]) -> Option<ColorChoice> {
        let args: Vec<OsString> = std::iter::once("cuno")
            .chain(args.iter().copied())
            .map(OsString::from)
            .collect();
        color_before_parsing(&args)
    }

    /// Mutations:
    /// - read only one of the two spellings
    /// - take the first `--color` instead of the last
    /// - read past `--`
    /// - keep an earlier value past an invalid one, a missing one, or one
    ///   that is not Unicode
    ///
    /// Each makes this test fail.
    #[test]
    fn the_color_is_read_before_parsing() {
        assert_eq!(
            given(&["--color", "never", "build"]),
            Some(ColorChoice::Never)
        );
        assert_eq!(
            given(&["build", "--color=always"]),
            Some(ColorChoice::Always)
        );
        assert_eq!(
            given(&["--color", "never", "build", "--color", "always"]),
            Some(ColorChoice::Always)
        );
        assert_eq!(given(&["run", "--", "--color", "never"]), None);
        assert_eq!(given(&["--color", "bogus"]), None);
        assert_eq!(given(&["--color=never", "--color=bogus"]), None);
        assert_eq!(given(&["build"]), None);
        assert_eq!(given(&["--color=always", "--color"]), None);
        #[cfg(windows)]
        {
            use std::os::windows::ffi::OsStringExt;
            let lone = OsString::from_wide(&[0xD800]);
            let mut equals = OsString::from("--color=");
            equals.push(&lone);
            for bad in [vec![OsString::from("--color"), lone], vec![equals]] {
                let args: Vec<OsString> = ["cuno", "--color", "always"]
                    .into_iter()
                    .map(OsString::from)
                    .chain(bad)
                    .collect();
                assert_eq!(color_before_parsing(&args), None, "{args:?}");
            }
        }
    }

    /// Mutation: pass clap its own `Auto`, let NO_COLOR override a choice
    /// that was given, or ignore NO_COLOR when none was given; this test
    /// fails.
    #[test]
    fn what_clap_prints_follows_cunos_order() {
        use clap::ColorChoice as Clap;
        assert_eq!(
            parser_color(Some(ColorChoice::Always), true, false),
            Clap::Always
        );
        assert_eq!(
            parser_color(Some(ColorChoice::Never), false, true),
            Clap::Never
        );
        assert_eq!(
            parser_color(Some(ColorChoice::Auto), true, true),
            Clap::Always
        );
        assert_eq!(
            parser_color(Some(ColorChoice::Auto), false, false),
            Clap::Never
        );
        assert_eq!(parser_color(None, true, true), Clap::Never);
        assert_eq!(parser_color(None, false, true), Clap::Always);
        assert_eq!(parser_color(None, false, false), Clap::Never);
    }

    /// `cuno self uninstall` through the whole command line: without `-y`
    /// and with no terminal it refuses; with `-y` (or `--yes`) it removes.
    /// The cuno it runs as is placed outside its home, so no `PATH` is
    /// edited and nothing is left running.
    ///
    /// Mutation: pass `!yes`, drop `-y`'s short name, or pass the terminal
    /// flag as true; this test fails.
    #[test]
    fn self_uninstall_takes_yes_and_the_terminal_from_the_command_line() {
        for (args, code, gone) in [
            (vec!["self", "uninstall"], 2, false),
            (vec!["self", "uninstall", "-y"], 0, true),
            (vec!["self", "uninstall", "--yes"], 0, true),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let home = dir.path().join("home");
            std::fs::create_dir_all(&home).unwrap();
            std::fs::write(home.join("config.toml"), "").unwrap();
            let env = Env::from_pairs(
                [
                    ("CUNO_HOME".into(), home.clone().into_os_string()),
                    (
                        "USERPROFILE".into(),
                        dir.path().join("user").into_os_string(),
                    ),
                ],
                NameCase::Insensitive,
            );
            let stderr = Captured::default();
            let got = run(Process {
                args: std::iter::once("cuno")
                    .chain(args.iter().copied())
                    .map(OsString::from)
                    .collect(),
                env,
                cwd: Ok(dir.path().to_owned()),
                host: HostOs::Windows,
                temp: dir.path().to_owned(),
                exe: Ok(dir.path().join("tools").join("cuno.exe")),
                cores: NonZeroU32::new(2).unwrap(),
                stdout: Box::new(Captured::default()),
                stdout_is_terminal: false,
                stderr: Box::new(stderr.clone()),
                stderr_is_terminal: false,
                stderr_width: None,
                stdin: Box::new(std::io::empty()),
                stdin_is_terminal: false,
            });
            assert_eq!(got, code, "{args:?}: {}", stderr.text());
            assert_eq!(!home.exists(), gone, "{args:?}");
        }
    }

    /// Writes `path` with `content` and makes it executable, through `cp`,
    /// so that no descriptor of this process writes it. A descriptor
    /// inherited by a program another test thread starts would make running
    /// it fail with `ETXTBSY` (`put_executable` in `tests/support`, #671).
    #[cfg(unix)]
    fn script(path: &Path, content: &str) {
        use std::os::unix::fs::PermissionsExt;
        let mut staged = path.as_os_str().to_owned();
        staged.push(".staged");
        let staged = std::path::PathBuf::from(staged);
        std::fs::write(&staged, content).unwrap();
        let copied = std::process::Command::new("cp")
            .arg(&staged)
            .arg(path)
            .status()
            .unwrap();
        assert!(copied.success());
        std::fs::remove_file(&staged).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// `cuno self update` on Linux, through the whole command line: the
    /// host reaches the update, which downloads the Linux tar.gz (never the
    /// zip) with the `curl` on `PATH` and unpacks it with the `tar` on
    /// `PATH`. Both are scripts that record each run; the curl serves a
    /// release newer than any cuno, and only the Linux archive's names.
    ///
    /// Mutation: pass any other host than the one given to the update at
    /// dispatch (here or in `self_cmd::update`), or take Windows' `tar`;
    /// this test fails.
    // The stand-ins for curl and tar are shell scripts.
    #[cfg(unix)]
    #[test]
    fn self_update_on_linux_takes_the_tarball_and_the_tar_on_path() {
        let dir = tempfile::tempdir().unwrap();
        let tools = dir.path().join("tools");
        let home = dir.path().join("user").join(".cuno");
        std::fs::create_dir_all(&tools).unwrap();
        std::fs::create_dir_all(home.join("bin")).unwrap();
        let exe = home.join("bin").join("cuno");
        std::fs::write(&exe, b"old").unwrap();
        let real_tar = ["/usr/bin/tar", "/bin/tar"]
            .into_iter()
            .map(PathBuf::from)
            .find(|tar| tar.is_file())
            .expect("a tar in /usr/bin or /bin");
        // The release: a tar.gz holding `cuno`, and its SHA-256.
        let stage = dir.path().join("stage");
        std::fs::create_dir_all(&stage).unwrap();
        std::fs::write(stage.join("cuno"), b"new").unwrap();
        let archive = dir.path().join("release.tar.gz");
        let packed = std::process::Command::new(&real_tar)
            .arg("-czf")
            .arg(&archive)
            .arg("-C")
            .arg(&stage)
            .arg("cuno")
            .status()
            .unwrap();
        assert!(packed.success());
        let digest = cuno_fetch::sha256(&archive).unwrap();
        let sum = dir.path().join("release.sha256");
        std::fs::write(&sum, format!("{digest}  x\n")).unwrap();
        let log = dir.path().join("log");
        let tarball = "cuno-99.0.0-x86_64-unknown-linux-musl.tar.gz";
        script(
            &tools.join("curl"),
            &format!(
                r#"#!/bin/sh
for a; do url=$a; done
out=; prev=
for a; do [ "$prev" = -o ] && out=$a; prev=$a; done
echo "curl $url" >> '{log}'
case "$url" in
  */releases/latest) printf 'HTTP/1.1 302 Found\r\nLocation: https://github.com/itsakeyfut/cuno/releases/tag/v99.0.0\r\n\r\n' ;;
  */v99.0.0/{tarball}) cp '{archive}' "$out" ;;
  */v99.0.0/{tarball}.sha256) cp '{sum}' "$out" ;;
  *) echo "curl: (22) The requested URL returned error: 404" >&2; exit 22 ;;
esac
"#,
                log = log.display(),
                archive = archive.display(),
                sum = sum.display(),
            ),
        );
        script(
            &tools.join("tar"),
            &format!(
                "#!/bin/sh\necho tar >> '{}'\nexec '{}' \"$@\"\n",
                log.display(),
                real_tar.display()
            ),
        );
        let path =
            std::env::join_paths([tools.as_path(), Path::new("/usr/bin"), Path::new("/bin")])
                .unwrap();
        let env = Env::from_pairs(
            [
                ("CUNO_HOME".into(), home.clone().into_os_string()),
                ("HOME".into(), dir.path().join("user").into_os_string()),
                ("PATH".into(), path),
            ],
            NameCase::Sensitive,
        );
        let stderr = Captured::default();
        let got = run(Process {
            args: ["cuno", "self", "update"].map(OsString::from).to_vec(),
            env,
            cwd: Ok(dir.path().to_owned()),
            host: HostOs::Linux,
            temp: dir.path().to_owned(),
            exe: Ok(exe.clone()),
            cores: NonZeroU32::new(2).unwrap(),
            stdout: Box::new(Captured::default()),
            stdout_is_terminal: false,
            stderr: Box::new(stderr.clone()),
            stderr_is_terminal: false,
            stderr_width: None,
            stdin: Box::new(std::io::empty()),
            stdin_is_terminal: false,
        });
        assert_eq!(got, 0, "{}", stderr.text());
        assert_eq!(std::fs::read(&exe).unwrap(), b"new");
        let base = "https://github.com/itsakeyfut/cuno/releases";
        assert_eq!(
            std::fs::read_to_string(&log).unwrap(),
            format!(
                "curl {base}/latest\ncurl {base}/download/v99.0.0/{tarball}\ncurl {base}/download/v99.0.0/{tarball}.sha256\ntar\n"
            )
        );
    }
}
