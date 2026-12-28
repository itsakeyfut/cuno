//! The build graph's types: every step a build runs, with its command line
//! and what it waits for, as values the executor runs without knowing
//! `Cuno.toml` or the kinds of compiler (`docs/en/specs/architecture.md`,
//! "Dependencies between crates"). `cuno-build` plans graphs of them.

use std::ffi::OsString;
use std::path::PathBuf;

use crate::deps::Headers;

/// What a step does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StepKind {
    /// Compiles one source.
    Compile {
        /// The source.
        source: PathBuf,
    },
    /// Checks one source without compiling it (`cuno check`); its output
    /// is an empty stamp, written when the check succeeds.
    Check {
        /// The source.
        source: PathBuf,
    },
    /// Links one executable.
    Link {
        /// The executable's name.
        bin: String,
    },
    /// Makes the package's static library from the body's objects
    /// (`docs/en/specs/build.md`, "Building a library"). Its output is
    /// removed before it runs, as `ar` would otherwise keep the members of
    /// the old one.
    Archive {
        /// The library's name: the package's.
        lib: String,
    },
    /// Links the package's shared library from the body's objects; its
    /// output is the library. Where the target has import libraries it also
    /// writes `import`, and is not done until it has.
    LinkShared {
        /// The library's name: the package's.
        lib: String,
        /// The import library it writes; none on a target without them
        /// (`docs/en/specs/build.md`, "Output").
        import: Option<PathBuf>,
        /// The macro that marks what the library exports, named when the
        /// link writes no import library because nothing was marked
        /// (`docs/en/specs/build.md`, "Building a library"). `cuno-build`'s
        /// planner sets it, as the engine does not know `Cuno.toml`'s rules.
        api_macro: String,
    },
    /// Runs a custom rule's command on one input (`docs/en/specs/build.md`,
    /// "Custom rules"); its output is the rule's first, and it writes the
    /// rest too. They are removed before it runs, so one left from an
    /// earlier run never counts as written by this one.
    Rule {
        /// The input.
        input: PathBuf,
        /// The rule's other outputs.
        also: Vec<PathBuf>,
        /// The commands its `commands` lists after the first, the step's
        /// own program and arguments: each program and its arguments, run
        /// in order once the one before succeeded (`build.md`, "Custom
        /// rules", "Several commands").
        then: Vec<(PathBuf, Vec<OsString>)>,
        /// Whether its outputs are copied beside the executables after the
        /// build (`build.md`, "Custom rules", `beside-executables`).
        beside: bool,
        /// The root of the package whose rule it is, where the executor
        /// runs it in place of the graph's directory: its relative paths
        /// are written from there (`build.md`, "Custom rules", "A
        /// dependency's rules").
        dir: PathBuf,
    },
    /// Runs CMake for a library from a recipe (`docs/en/specs/dependencies.md`,
    /// "Building"): its configure, whose output is the build's cache, or
    /// its build and install, whose output is the first library it
    /// installs. It runs without the variables that would change what CMake
    /// builds, and what it prints is shown only when it fails.
    Recipe {
        /// The other libraries it installs. They are removed before it
        /// runs, with its output, so one left from an earlier build never
        /// counts as this one's.
        also: Vec<PathBuf>,
        /// Directories removed whole before it runs: the configure's build
        /// and install directories, so nothing an earlier configuration
        /// left, a header or a DLL, is used as this one's.
        clean: Vec<PathBuf>,
        /// For each library the step leaves that the install may name
        /// differently, the files standing in for it, in the order GNU `ld`
        /// searches for `-l<name>`: the first the install wrote is copied
        /// to the library's name. Only Windows GCC's shared libraries have
        /// any (`docs/en/specs/dependencies.md`, "Building").
        stand_ins: Vec<(PathBuf, Vec<PathBuf>)>,
        /// How the progress line shows it: its recipe's name and which
        /// stage it is; `None` for a step not shown there, the copy into
        /// the project (`docs/en/specs/dependencies.md`, "Fetching and the
        /// cache").
        progress: Option<RecipeProgress>,
    },
}

/// A recipe step as the progress line shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecipeProgress {
    /// The recipe's name.
    pub name: String,
    /// Which of its stages the step is.
    pub stage: RecipeStage,
}

/// The stages of a recipe's build that the progress line distinguishes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecipeStage {
    /// CMake's configure.
    Configure,
    /// The build and install, whose output Ninja counts.
    BuildAndInstall,
}

impl StepKind {
    /// Whether a step of this kind runs in the rules' environment, the one
    /// its program was found in, rather than the toolchain's
    /// (`docs/en/specs/build.md`, "Custom rules"). A match over every kind,
    /// so a new kind does not compile until it says which.
    pub fn runs_in_rule_env(&self) -> bool {
        match self {
            StepKind::Rule { .. } => true,
            StepKind::Compile { .. }
            | StepKind::Check { .. }
            | StepKind::Link { .. }
            | StepKind::Archive { .. }
            | StepKind::LinkShared { .. }
            | StepKind::Recipe { .. } => false,
        }
    }

    /// What a step of this kind writes besides its output and needs there
    /// to count as done; its directory is made before the step runs, as the
    /// output's is. A file it may write and not need (a PDB) is not one.
    pub fn also_required(&self) -> &[PathBuf] {
        match self {
            StepKind::LinkShared { import, .. } => import.as_slice(),
            StepKind::Rule { also, .. } | StepKind::Recipe { also, .. } => also,
            StepKind::Compile { .. }
            | StepKind::Check { .. }
            | StepKind::Link { .. }
            | StepKind::Archive { .. } => &[],
        }
    }
}

/// One process the build runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    /// What it does.
    pub kind: StepKind,
    /// The `[package] name` of the package that planned it, whose line its
    /// output is shown under and whose failure it is
    /// (`docs/en/specs/commands.md`, "`cuno build` / `cuno check`").
    pub package: String,
    /// The program run (the compiler driver, for links too).
    pub program: PathBuf,
    /// Its arguments.
    pub args: Vec<OsString>,
    /// The file it writes.
    pub output: PathBuf,
    /// The steps that must succeed first, by index.
    pub after: Vec<usize>,
    /// The line cl.exe prints first on every compile, the source's file
    /// name, which is not shown (`commands.md`, "Output").
    pub echo: Option<String>,
    /// Where a compile's headers are found once it has run; `None` for a
    /// link.
    pub headers: Option<Headers>,
    /// The files it reads besides the outputs of the steps it waits for
    /// and its headers: a compile's source, and the libraries of `links`
    /// a link finds in `lib-dirs` (`build.md`, "Deciding what changed").
    pub reads: Vec<PathBuf>,
    /// The directories cuno gives the tool to search, where a user's file
    /// can appear: a compile's include directories (cuno's own, then
    /// `include-dirs`), a link's `lib-dirs` (`build.md`, "Deciding what
    /// changed").
    pub searched: Vec<PathBuf>,
    /// The names a link looks for in `searched`: `<lib>.lib` for every
    /// entry of `links`, found there or not. Empty for a compile, which
    /// looks for the files it read.
    pub looked_for: Vec<PathBuf>,
    /// Arguments put before `args` only when the step runs, to make the
    /// compiler color its diagnostics: part of neither the command a step
    /// is judged by nor the compilation database `cuno-build` writes from
    /// the graph (`commands.md`, "Format").
    pub color: Vec<OsString>,
    /// Whether cuno requests color from this step's program when cuno's own
    /// output is colored. Only then can the step's saved output contain
    /// color that cuno requested, which is removed when it is shown without
    /// color; any other step's output is the project's text, shown escaped
    /// (`commands.md`, "Format").
    pub takes_color: bool,
    /// Arguments put after `args`, telling a compile where to write the
    /// headers it read: part of the command a step runs and is judged by,
    /// and not of the compilation database `cuno-build` writes, since they
    /// are the build's own bookkeeping rather than what a source means.
    /// Empty for a link.
    pub dependency: Vec<OsString>,
    /// How a response file holding the arguments is quoted, for a step
    /// whose arguments go through one: a link or an archive on Windows,
    /// whose arguments grow with the objects (`docs/en/specs/build.md`,
    /// "Response files"); `None` runs the arguments as they are.
    pub response: Option<Quoting>,
    /// For a step that runs a parallel build of its own (a recipe's
    /// `cmake --build`), the option that tells it how many jobs to run. It
    /// takes every job slot: it starts once nothing else runs, nothing
    /// starts while it runs, and it is run with `<option> <jobs>` after its
    /// arguments, which are not part of the command it is judged by
    /// (`docs/en/specs/build.md`, "Parallelism and priority").
    pub whole_machine: Option<OsString>,
    /// For a link that rewrites its previous output (MSVC's incremental
    /// link), the file to remove before it runs and the libraries whose
    /// change calls for that; `None` for every other step.
    pub incremental: Option<Incremental>,
}

/// The linker's `.ilk` of an incremental link, and the libraries that
/// make cuno remove it so the link is a full one.
///
/// link.exe tells a static library member's change by the compile time in
/// the object, to the second, and misses a library rebuilt within the same
/// second. A link whose library changed since its record therefore starts
/// without its `.ilk` (`docs/en/specs/build.md`, "Incremental linking").
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Incremental {
    /// The linker's own record of the previous link, removed to make it
    /// link in full.
    pub ilk: PathBuf,
    /// The `.lib` files the link reads, import libraries included,
    /// whichever step or tool made them.
    pub libraries: Vec<PathBuf>,
}

// Defined in `cuno-core`, which `cuno-toolchain` chooses it from too; here
// so a step's field reads as the graph's.
pub use cuno_core::quoting::Quoting;

impl Step {
    /// Every argument the step runs with, color aside: `args`, then
    /// `dependency`.
    pub fn run_args(&self) -> impl Iterator<Item = &OsString> {
        self.args.iter().chain(&self.dependency)
    }

    /// The step as it runs when the build has `jobs` slots: one that takes
    /// every slot has `<option> <jobs>` after its other arguments. What
    /// runs and what `-v` shows both come from here.
    pub fn as_run(&self, jobs: usize) -> std::borrow::Cow<'_, Step> {
        match &self.whole_machine {
            None => std::borrow::Cow::Borrowed(self),
            Some(option) => std::borrow::Cow::Owned(Step {
                dependency: (self.dependency.iter().cloned())
                    .chain([option.clone(), jobs.to_string().into()])
                    .collect(),
                ..self.clone()
            }),
        }
    }
}

/// Every step of a build, in an order where each comes after those it
/// waits for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Graph {
    /// The steps.
    pub steps: Vec<Step>,
}

impl Graph {
    /// `other`'s steps after these, each step's `after` shifted so it still
    /// names the steps it waited for. This is how one build joins the plans
    /// of its product sets.
    pub fn append(&mut self, other: Graph) {
        let offset = self.steps.len();
        self.steps.extend(other.steps.into_iter().map(|mut step| {
            for after in &mut step.after {
                *after += offset;
            }
            step
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only a rule's step runs in the rules' environment; every other
    /// kind, a recipe's included, runs in the toolchain's or its own
    /// (`docs/en/specs/build.md`, "Custom rules"). The pipeline builds the
    /// rules' environment for a graph with such a step, so a kind wrongly
    /// answering yes would build it for nothing.
    ///
    /// Mutation: answer `true` for any kind but `Rule`, or `false` for
    /// `Rule`; this test fails.
    #[test]
    fn only_a_rule_runs_in_the_rule_environment() {
        let p = PathBuf::from;
        let kinds = [
            StepKind::Compile { source: p("a.c") },
            StepKind::Check { source: p("a.c") },
            StepKind::Link { bin: "app".into() },
            StepKind::Archive { lib: "app".into() },
            StepKind::LinkShared {
                lib: "app".into(),
                import: None,
                api_macro: "APP_API".into(),
            },
            StepKind::Recipe {
                also: Vec::new(),
                clean: Vec::new(),
                stand_ins: Vec::new(),
                progress: None,
            },
        ];
        for kind in &kinds {
            assert!(!kind.runs_in_rule_env(), "{kind:?}");
        }
        let rule = StepKind::Rule {
            input: p("a.png"),
            also: Vec::new(),
            then: Vec::new(),
            beside: false,
            dir: p("."),
        };
        assert!(rule.runs_in_rule_env());
    }
}
