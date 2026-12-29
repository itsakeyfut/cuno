//! The steps of a package's custom rules: one per input of each
//! `[[build.rule]]`; which packages' rules a build runs, with whose
//! permission, and where what they make goes on include paths
//! (`docs/en/specs/build.md`, "Custom rules").

use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use cuno_core::{NameCase, paths};
use cuno_manifest::{
    ConfigError, Glob, Placeholder, Profile, ResolvedPackage, Rule, Template, joined,
};
use cuno_toolchain::{HostOs, Target};

use crate::deps::Headers;
use crate::error::BuildError;
use crate::graph::{Step, StepKind};
use crate::layout::Layout;
use crate::sources::{Source, language};

/// What a rule writes beside its first output for the dependency file its
/// command names with `{depfile}`.
const DEPFILE_SUFFIX: &str = ".cuno-deps";

/// How [`plan`] finds each rule's program.
#[derive(Clone, Copy)]
pub(crate) enum Programs<'e> {
    /// Looked for in the rules' environment, for steps that run.
    Found(&'e crate::toolchain::RuleEnv<'e>),
    /// Kept as written and not checked, for steps the editor commands
    /// describe and nothing runs. What a rule makes does not depend on
    /// where its program is, and those commands do not prepare the
    /// environment the build looks in (`docs/en/specs/commands.md`, "`cuno
    /// metadata`" and "`cuno ide vs`").
    Written,
}

/// The steps of `package`'s `rules`, run in `root`, writing into `gen_dir`;
/// `programs` says how each rule's program is found. A file in
/// `target_dir` is never an input. The errors the
/// spec lists for planning are reported before anything runs (`build.md`,
/// "Custom rules", "Errors").
pub fn plan(
    package: &str,
    rules: &[&Rule],
    root: &Path,
    gen_dir: &Path,
    target_dir: &Path,
    programs: Programs<'_>,
    host: HostOs,
) -> Result<Vec<Step>, BuildError> {
    let case = host.name_case();
    let mut steps = Vec::new();
    // Each output, case-folded as the host compares names, with the input
    // and rule that make it, so the error for a second producer names the
    // first one too.
    let mut made: HashMap<OsString, (String, &Rule)> = HashMap::new();
    let mut every_output: Vec<(PathBuf, String, &Rule)> = Vec::new();
    for &rule in rules {
        let resolved = (rule.commands.iter())
            .map(|command| program(rule, command, root, programs, host))
            .collect::<Result<Vec<_>, _>>()?;
        for input in inputs(rule, root, target_dir, case)? {
            let input_path = root.join(&input);
            let (dir, name) = match input.rsplit_once('/') {
                Some((dir, name)) => (dir.to_owned(), name),
                None => (String::new(), input.as_str()),
            };
            let stem = match name.rsplit_once('.') {
                Some((stem, _)) if !stem.is_empty() => stem.to_owned(),
                _ => name.to_owned(),
            };
            let mut outputs: Vec<PathBuf> = Vec::new();
            for output in &rule.outputs {
                let written = joined(&output.expand(|p| match p {
                    Placeholder::Stem => stem.clone(),
                    Placeholder::Dir => dir.clone(),
                    // The manifest allows no other placeholder in an output.
                    Placeholder::In
                    | Placeholder::Out
                    | Placeholder::GenDir
                    | Placeholder::DepFile => String::new(),
                }));
                // `{dir}` alone, for an input in the root, is not a file.
                if written.is_empty() {
                    return Err(rule_error(
                        rule,
                        format!(
                            "the output \"{}\" of the rule for {input} is the generated-files directory itself",
                            output.written
                        ),
                        "give the output a file name, with `{stem}`",
                    ));
                }
                // Separators as the file system writes them, so the path compares
                // equal to the same file found by walking the directory.
                outputs.push(paths::lexical(&gen_dir.join(&written)));
            }
            for output in &outputs {
                let key = case.fold(output.as_os_str());
                if let Some((first, other)) = made.get(&key) {
                    let (message, help) = if *first == input && std::ptr::eq(*other, rule) {
                        (
                            format!("the rule makes {} twice for {input}", output.display()),
                            "give each output of an input its own name",
                        )
                    } else {
                        (
                            format!("{first} and {input} would both make {}", output.display()),
                            "give each output a name that differs by input, with `{dir}` or `{stem}`",
                        )
                    };
                    return Err(rule_error(rule, message, help));
                }
                made.insert(key, (input.clone(), rule));
                every_output.push((output.clone(), input.clone(), rule));
            }
            let depfile = {
                let mut name = outputs[0].as_os_str().to_owned();
                name.push(DEPFILE_SUFFIX);
                PathBuf::from(name)
            };
            let value = |p: Placeholder| match p {
                Placeholder::In => input.clone(),
                Placeholder::Stem => stem.clone(),
                Placeholder::Dir => dir.clone(),
                Placeholder::Out => shown(&outputs[0], root, case),
                Placeholder::GenDir => shown(gen_dir, root, case),
                Placeholder::DepFile => shown(&depfile, root, case),
            };
            let args_of = |command: &[Template]| -> Vec<OsString> {
                command[1..]
                    .iter()
                    .map(|arg| OsString::from(arg.expand(value)))
                    .collect()
            };
            let args = args_of(&rule.commands[0]);
            // The rest, run in order after the first (build.md, "Custom
            // rules", "Several commands").
            let then = (resolved.iter().zip(&rule.commands))
                .skip(1)
                .map(|(program, command)| (program.clone(), args_of(command)))
                .collect();
            let mut outputs = outputs.into_iter();
            let output = outputs
                .next()
                .expect("the manifest refuses a rule with no outputs");
            steps.push(Step {
                package: package.to_owned(),
                kind: StepKind::Rule {
                    input: input_path.clone(),
                    also: outputs.collect(),
                    then,
                    beside: rule.beside_executables,
                    dir: root.to_path_buf(),
                },
                program: resolved[0].clone(),
                args,
                output,
                after: Vec::new(),
                echo: None,
                headers: rule
                    .uses_depfile()
                    .then(|| Headers::DepFile(depfile.clone())),
                reads: vec![input_path],
                searched: Vec::new(),
                looked_for: Vec::new(),
                color: Vec::new(),
                takes_color: false,
                dependency: Vec::new(),
                response: None,
                whole_machine: None,
                incremental: None,
            });
        }
    }
    // A file cannot be both an output and a directory another output is
    // made in: whichever ran second would fail, or not, by the order.
    for (output, input, rule) in &every_output {
        let mut parent = output.parent();
        while let Some(dir) = parent.filter(|dir| *dir != gen_dir) {
            if let Some((other, _)) = made.get(&case.fold(dir.as_os_str())) {
                return Err(rule_error(
                    rule,
                    format!(
                        "{} for {input} would be made inside {}, which {other} makes as a file",
                        output.display(),
                        dir.display()
                    ),
                    "give the outputs names that do not nest",
                ));
            }
            parent = dir.parent();
        }
    }
    Ok(steps)
}

/// The first C++20 module interface `steps` make, by extension, which cuno
/// refuses for the package's own rules and warns about for a dependency's
/// (`project-layout.md`, "Target files").
pub fn generated_module_interface(steps: &[Step]) -> Option<&Path> {
    steps
        .iter()
        .filter(|step| matches!(step.kind, StepKind::Rule { .. }))
        .flat_map(|step| std::iter::once(&step.output).chain(step.kind.also_required()))
        .find(|path| crate::sources::module_interface(path))
        .map(PathBuf::as_path)
}

/// The C/C++ sources `steps` make, by extension (`project-layout.md`,
/// "Target files"), to be compiled with the package's body (`build.md`,
/// "Custom rules", "What is done with the files made").
pub fn generated_sources(steps: &[Step]) -> Vec<Source> {
    steps
        .iter()
        .filter(|step| matches!(step.kind, StepKind::Rule { .. }))
        .flat_map(|step| std::iter::once(&step.output).chain(step.kind.also_required()))
        .filter_map(|path| {
            language(path).map(|lang| Source {
                path: path.clone(),
                lang,
            })
        })
        .collect()
}

/// `path` as a rule's command receives it: from `root`, with `/` between
/// names, so what a tool makes of it does not depend on where the project
/// is; absolute, still with `/`, when it lies outside (`build.md`,
/// "Custom rules", "Placeholders").
fn shown(path: &Path, root: &Path, case: NameCase) -> String {
    let path = match paths::relative(path, root, case) {
        Some(relative) => relative,
        None => path.to_owned(),
    };
    path.to_string_lossy().replace('\\', "/")
}

/// Removes from `gen_dir` every file no step in `steps` keeps: an output
/// of a rule whose input or rule is gone, which an include would still
/// find (`build.md`, "Custom rules", "Generated-files directory"). Kept are
/// each step's outputs, its dependency file and the records beside its
/// first output. Directories left empty are removed too.
pub fn remove_orphans(gen_dir: &Path, steps: &[Step], case: NameCase) -> Result<(), BuildError> {
    if !gen_dir.is_dir() {
        return Ok(());
    }
    let mut kept = HashSet::new();
    for step in steps {
        let written = std::iter::once(&step.output)
            .chain(step.kind.also_required())
            .cloned()
            .chain(crate::state::kept_beside(&step.output))
            .chain(step.headers.as_ref().map(|h| h.file().to_owned()));
        for path in written {
            kept.insert(case.fold(paths::lexical(&path).as_os_str()));
        }
    }
    let unreadable = |dir: &Path, e: std::io::Error| BuildError::Unreadable {
        dir: dir.display().to_string(),
        reason: e.to_string(),
    };
    // Depth first, so a directory is looked at after what it holds.
    let mut dirs = vec![gen_dir.to_owned()];
    let mut visited = Vec::new();
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(&dir).map_err(|e| unreadable(&dir, e))? {
            let entry = entry.map_err(|e| unreadable(&dir, e))?;
            let path = entry.path();
            let is_dir = entry.file_type().is_ok_and(|kind| kind.is_dir());
            if is_dir {
                dirs.push(path);
            } else if !kept.contains(&case.fold(paths::lexical(&path).as_os_str())) {
                std::fs::remove_file(&path).map_err(|e| unreadable(&dir, e))?;
            }
        }
        visited.push(dir);
    }
    // Deepest first; one that is not empty, or is the root, stays.
    for dir in visited.iter().rev().filter(|dir| *dir != gen_dir) {
        let _ = std::fs::remove_dir(dir);
    }
    Ok(())
}

/// The program of `command`, one of `rule`'s: a name with a `/` or `\` is
/// a path from `root`, lexically normalised; any other name is looked for
/// in the absolute directories of `PATH` ([`cuno_core::Env::search_dirs`]), never in
/// the project, which Windows would search first. With
/// [`Programs::Written`] nothing is checked and a bare name stays as it is.
fn program(
    rule: &Rule,
    command: &[Template],
    root: &Path,
    programs: Programs<'_>,
    host: HostOs,
) -> Result<PathBuf, BuildError> {
    // The manifest refuses a placeholder in a program's name, so none is
    // expanded.
    let written = command[0].expand(|_| String::new());
    if written.contains(['/', '\\']) {
        let path = paths::lexical(&root.join(&written));
        // Not checked for an execute permission: a path the user wrote is
        // used, and fails loudly if it cannot run, rather than skipped.
        if matches!(programs, Programs::Written) || path.is_file() {
            return Ok(path);
        }
        return Err(rule_error(
            rule,
            format!(
                "the rule's program {written} is not there ({})",
                path.display()
            ),
            "write its path from the project root",
        ));
    }
    let Programs::Found(env) = programs else {
        return Ok(PathBuf::from(written));
    };
    // Searched for as every program on PATH is: on Windows with `.exe`
    // added first unless it has it already, so `python3.12` finds
    // `python3.12.exe`; off Windows a file that cannot run is skipped
    // (`toolchain.md`, "Detection"). `PATHEXT` is not
    // read: a `.bat` or `.cmd` cannot be started without a shell, which a
    // rule does not use.
    // The rules' environment is built here, by its first rule, so a build
    // with no rule never builds it.
    let found = env.get().find_program(&host.program_names(&written), host);
    match found {
        Some(path) => Ok(path),
        None => Err(rule_error(
            rule,
            format!("the rule's program {written} is not found on PATH"),
            "install it, or write its path from the project root",
        )),
    }
}

/// The input files of `rule`, as paths from `root` with `/` between names,
/// sorted and without duplicates. Every pattern has to match at least one.
fn inputs(
    rule: &Rule,
    root: &Path,
    target_dir: &Path,
    case: NameCase,
) -> Result<Vec<String>, BuildError> {
    let mut all = Vec::new();
    for glob in &rule.inputs {
        let found = matches(glob, root, target_dir, case)?;
        // A pattern matching nothing is a mistyped one, unless the rule says
        // its sources may not exist yet (build.md, "Custom rules").
        if found.is_empty() && !rule.allow_empty {
            return Err(rule_error(
                rule,
                format!("`{glob}` in `inputs` of the rule matches no file"),
                "correct the pattern, or remove it",
            ));
        }
        all.extend(found);
    }
    all.sort();
    all.dedup();
    Ok(all)
}

/// The files under `root` that `glob` matches, never inside `target_dir`
/// and never through a link to a directory, which could lead back into
/// itself.
fn matches(
    glob: &Glob,
    root: &Path,
    target_dir: &Path,
    case: NameCase,
) -> Result<Vec<String>, BuildError> {
    let base = glob.base();
    let mut found = Vec::new();
    let mut pending = vec![(root.join(&base), base)];
    while let Some((dir, relative)) = pending.pop() {
        if !dir.is_dir() || paths::relative(&dir, target_dir, case).is_some() {
            continue;
        }
        let entries = std::fs::read_dir(&dir).map_err(|e| BuildError::Unreadable {
            dir: dir.display().to_string(),
            reason: e.to_string(),
        })?;
        for entry in entries {
            let entry = entry.map_err(|e| BuildError::Unreadable {
                dir: dir.display().to_string(),
                reason: e.to_string(),
            })?;
            // A name that is not Unicode matches no pattern.
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            let path = if relative.is_empty() {
                name
            } else {
                format!("{relative}/{name}")
            };
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            // A link to a directory is not followed, as it could lead back
            // into itself; a link to a file is a file, whose content is the
            // input either way.
            if kind.is_dir() {
                pending.push((entry.path(), path));
            } else if (kind.is_file() || entry.path().is_file()) && glob.matches(&path, case) {
                found.push(path);
            }
        }
    }
    Ok(found)
}

/// An error about `rule`, at the place it is written in `Cuno.toml`.
fn rule_error(rule: &Rule, message: String, help: &str) -> BuildError {
    BuildError::Rule(Box::new(ConfigError {
        message,
        location: Some(rule.location.clone()),
        help: Some(help.to_owned()),
        quoted: Vec::new(),
    }))
}

/// A package's rules for one profile: its own steps and where they write,
/// and those of the dependencies allowed to run theirs.
pub(crate) struct PackageRules<'p> {
    pub(crate) steps: Vec<Step>,
    pub(crate) gen_dir: PathBuf,
    pub(crate) dependencies: Vec<DependencyRules<'p>>,
}

/// The dev build's rule steps and where they write, whatever profile is
/// built: what `cuno ide vs` and `cuno metadata` describe and `cuno lint`
/// runs.
pub(crate) fn dev_rules<'p>(
    package: &'p ResolvedPackage,
    target_dir: &cuno_manifest::OutputDir,
    host: HostOs,
    target: Target,
    programs: Programs<'_>,
    members: &[PathBuf],
) -> Result<PackageRules<'p>, BuildError> {
    planned(
        package,
        target_dir,
        Profile::DEV,
        host,
        target,
        programs,
        members,
    )
}

/// `package`'s rule steps for `profile`, and where they write, with its
/// dependencies' rules, refused when not allowed: the one place a package's
/// rules are planned, for a build of any profile and for what editors are
/// told (`build.md`, "Custom rules"). `members` are the workspace's
/// members, by root.
// The host and the target are separate parameters (`cuno_toolchain::Target`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn planned<'p>(
    package: &'p ResolvedPackage,
    target_dir: &cuno_manifest::OutputDir,
    profile: Profile,
    host: HostOs,
    target: Target,
    programs: Programs<'_>,
    members: &[PathBuf],
) -> Result<PackageRules<'p>, BuildError> {
    let (root, manifest) = (package.root(), &package.manifest);
    let dependencies = dependency_rules(
        package, target_dir, profile, host, target, programs, members,
    )?;
    let rules = manifest.rules(cuno_manifest::Os::from(target.os()), profile);
    let gen_dir =
        Layout::new(target_dir, profile, root, host, target).gen_dir(&manifest.package.name);
    let steps = crate::rules::plan(
        &manifest.package.name,
        &rules,
        root,
        &gen_dir,
        target_dir.as_path(),
        programs,
        host,
    )?;
    Ok(PackageRules {
        steps,
        gen_dir,
        dependencies,
    })
}

/// A dependency whose custom rules run, and what they are in this build.
pub(crate) struct DependencyRules<'p> {
    /// The dependency.
    package: &'p ResolvedPackage,
    /// Its rule steps, run in its own root.
    pub(crate) steps: Vec<Step>,
    /// Where they write: its generated-files directory in the project's
    /// output directory.
    pub(crate) gen_dir: PathBuf,
}

impl DependencyRules<'_> {
    pub(crate) fn name(&self) -> &str {
        &self.package.manifest.package.name
    }
}

/// The rules of `package`'s dependencies for `profile`, planned, for every
/// dependency that has some: each must be allowed by `allow-build` in
/// `package`'s own `[dependencies]`, and one that is not stops any command
/// before anything runs, a check's or a lint's included, which build no
/// dependency (`build.md`, "Custom rules", "A dependency's rules").
fn dependency_rules<'p>(
    package: &'p ResolvedPackage,
    target_dir: &cuno_manifest::OutputDir,
    profile: Profile,
    host: HostOs,
    target: Target,
    programs: Programs<'_>,
    members: &[PathBuf],
) -> Result<Vec<DependencyRules<'p>>, BuildError> {
    let layout = Layout::new(target_dir, profile, package.root(), host, target);
    let mut planned = Vec::new();
    for dependency in package.dependencies_in_build_order() {
        let rules = dependency
            .manifest
            .rules(cuno_manifest::Os::from(target.os()), profile);
        let Some(rule) = rules.first() else { continue };
        let name = &dependency.manifest.package.name;
        let (message, help) = match package.manifest.dependencies.get(name) {
            // A member of the workspace is the user's own package, whose
            // rules run as the project's do (`manifest.md`, "What is
            // shared"): the member itself, by where it is, never another
            // package of its name fetched from elsewhere.
            _ if members
                .iter()
                .any(|m| cuno_core::paths::same(m, dependency.root(), host.name_case())) =>
            {
                (None, String::new())
            }
            Some(entry) if entry.allow_build => (None, String::new()),
            Some(_) => (
                Some(format!(
                    "the dependency `{name}` has custom rules, which run only with `allow-build = true`"
                )),
                format!(
                    "add `allow-build = true` to `{name}` in [dependencies] if you trust what its rules run"
                ),
            ),
            // Only the project's own permission counts (`build.md`,
            // "Custom rules", "A dependency's rules").
            None => (
                Some(format!(
                    "the dependency `{name}` (used by `{}`) has custom rules, which run only when this project allows them",
                    used_by(package, name)
                )),
                format!(
                    "add `{name}` to [dependencies] from the same source, with `allow-build = true`"
                ),
            ),
        };
        if let Some(message) = message {
            return Err(BuildError::Rule(Box::new(cuno_manifest::ConfigError {
                message,
                location: Some(rule.location.clone()),
                help: Some(help),
                quoted: Vec::new(),
            })));
        }
        let gen_dir = layout.gen_dir(name);
        let steps = crate::rules::plan(
            name,
            &rules,
            dependency.root(),
            &gen_dir,
            target_dir.as_path(),
            programs,
            host,
        )?;
        planned.push(DependencyRules {
            package: dependency,
            steps,
            gen_dir,
        });
    }
    Ok(planned)
}

/// The first package of `root`'s graph, in build order, that depends on
/// `name` directly, for a dependency `root` does not name itself. The
/// fallback to the root's own name is never reached; it only keeps this
/// function total.
fn used_by<'p>(root: &'p ResolvedPackage, name: &str) -> &'p str {
    root.dependencies_in_build_order()
        .into_iter()
        .find(|p| {
            p.dependencies
                .iter()
                .any(|d| d.manifest.package.name == name)
        })
        .map_or(root.manifest.package.name.as_str(), |p| {
            p.manifest.package.name.as_str()
        })
}

/// Whether `package` depends on `rules`' package, directly or not, and so
/// has its generated-files directory on its include path. Names identify
/// packages: the resolution keeps one package per name.
fn depends_on(package: &ResolvedPackage, rules: &DependencyRules<'_>) -> bool {
    package
        .dependencies_in_build_order()
        .iter()
        .any(|d| d.manifest.package.name == rules.name())
}

/// Puts the generated-files directory of each of `package`'s dependencies
/// whose rules run on its include path, right before that dependency's
/// public headers, as the dependency compiles itself (`src/`, then its
/// generated files, then its public headers), so a name in both is found
/// in the same place by the library and by the packages that use it
/// (`build.md`, "Default include paths"). A dependency with no public
/// headers in the path gets it before the bundled headers, which `input`
/// puts last; `include-dirs` are not in this list.
fn include_dependency_generated(
    include_dirs: &mut Vec<PathBuf>,
    package: &ResolvedPackage,
    rules: &[DependencyRules<'_>],
) {
    for theirs in rules.iter().filter(|r| depends_on(package, r)) {
        let public = (theirs.package.manifest.lib.as_ref())
            .map(|lib| &lib.public_headers[..])
            .unwrap_or_default();
        let at = (include_dirs.iter().position(|dir| public.contains(dir)))
            .unwrap_or(include_dirs.len().saturating_sub(1));
        include_dirs.insert(at, theirs.gen_dir.clone());
    }
}

/// Puts the generated-files directory on a package's include path second,
/// after `src/`, which `input` puts first for a package (`build.md`,
/// "Compiling"). A source in `src/` that includes a name found in both
/// gets `src/`'s.
fn include_generated(include_dirs: &mut Vec<PathBuf>, gen_dir: &Path) {
    let at = include_dirs.len().min(1);
    include_dirs.insert(at, gen_dir.to_path_buf());
}

/// Puts the generated-files directories on `package`'s include path: that
/// of each dependency whose rules it may use, before that dependency's public
/// headers ([`include_dependency_generated`]), and its own second, after
/// `src/`, when its rules planned steps ([`include_generated`]): `own` is
/// its generated-files directory and those steps, if it has rules
/// (`build.md`, "Default include paths"). The build and
/// compile_commands.json both call this one function, so a header an
/// editor finds is the one compiled.
pub(crate) fn include_generated_dirs(
    include_dirs: &mut Vec<PathBuf>,
    package: &ResolvedPackage,
    dependencies: &[DependencyRules<'_>],
    own: Option<(&Path, &[Step])>,
) {
    include_dependency_generated(include_dirs, package, dependencies);
    if let Some((gen_dir, steps)) = own
        && !steps.is_empty()
    {
        include_generated(include_dirs, gen_dir);
    }
}

/// The dependencies' rule steps once in the graph: each dependency's
/// rules, and the range of indices into `graph.steps` its steps take.
pub(crate) struct RanRules<'a, 'p> {
    pub(crate) rules: &'a [DependencyRules<'p>],
    pub(crate) ranges: Vec<std::ops::Range<usize>>,
}

impl RanRules<'_, '_> {
    /// The rule steps whose outputs `package` may include: those of every
    /// package it depends on, directly or not.
    pub(crate) fn waits_for(&self, package: &ResolvedPackage) -> Vec<usize> {
        self.rules
            .iter()
            .zip(&self.ranges)
            .filter(|(rules, _)| depends_on(package, rules))
            .flat_map(|(_, range)| range.clone())
            .collect()
    }

    /// `package`'s own rules and the indices of their steps in the graph,
    /// when it has some.
    pub(crate) fn own(
        &self,
        package: &ResolvedPackage,
    ) -> Option<(&DependencyRules<'_>, Vec<usize>)> {
        self.rules
            .iter()
            .zip(&self.ranges)
            .find(|(rules, _)| rules.name() == package.manifest.package.name)
            .map(|(rules, range)| (rules, range.clone().collect()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A rule step that makes `output`.
    fn rule_step(output: &str) -> Step {
        Step {
            package: "app".to_owned(),
            kind: StepKind::Rule {
                input: PathBuf::from("data/x.txt"),
                also: Vec::new(),
                then: Vec::new(),
                beside: false,
                dir: PathBuf::from("root"),
            },
            program: PathBuf::from("tool"),
            args: Vec::new(),
            output: PathBuf::from(output),
            after: Vec::new(),
            echo: None,
            headers: None,
            reads: Vec::new(),
            searched: Vec::new(),
            looked_for: Vec::new(),
            color: Vec::new(),
            takes_color: false,
            dependency: Vec::new(),
            response: None,
            whole_machine: None,
            incremental: None,
        }
    }

    /// A dependency's rules run only with `allow-build`, unless it is a
    /// member of the workspace, the user's own package, recognised by where
    /// it is rather than by its name (`docs/en/specs/manifest.md`, "What is
    /// shared").
    ///
    /// Mutation: refuse a member's rules too, let any dependency's run, or
    /// recognise a member by its name; this test fails.
    #[test]
    fn a_member_s_rules_need_no_allow_build() {
        let dir = tempfile::tempdir().unwrap();
        let write = |path: &str, text: &str| {
            let path = dir.path().join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        write(
            "engine/Cuno.toml",
            "[package]\nname = \"engine\"\nversion = \"0.1.0\"\n[lib]\n\
             [[build.rule]]\ninputs = [\"data/*.txt\"]\ncommand = [\"tools/x\", \"{in}\"]\noutputs = [\"{stem}.h\"]\n",
        );
        write("engine/data/a.txt", "");
        write("engine/tools/x", "");
        let manifest = |root: &Path| {
            cuno_manifest::load_package(
                &cuno_manifest::Project {
                    root: root.to_owned(),
                },
                None,
                cuno_core::NameCase::host(),
                dir.path(),
                &cuno_manifest::NoBases,
            )
            .unwrap()
            .value
        };
        let engine_root = dir.path().join("engine");
        let engine = ResolvedPackage::new(&engine_root, manifest(&engine_root));
        write(
            "game/Cuno.toml",
            "[package]\nname = \"game\"\nversion = \"0.1.0\"\n[dependencies]\nengine = { path = \"../engine\" }\n",
        );
        let game_root = dir.path().join("game");
        let mut game = ResolvedPackage::new(&game_root, manifest(&game_root));
        game.dependencies.push(std::sync::Arc::new(engine));
        let target_dir = cuno_manifest::OutputDir::for_tests(dir.path().join("target"));
        let host = HostOs::current();
        let target = Target::native(host).unwrap();
        let env = cuno_core::Env::from_pairs([], NameCase::host());
        let rules = |members: &[PathBuf]| {
            dependency_rules(
                &game,
                &target_dir,
                Profile::DEV,
                host,
                target,
                Programs::Found(&crate::toolchain::RuleEnv::new(&env, None)),
                members,
            )
            .map(|planned| planned.len())
        };
        assert!(rules(&[]).is_err());
        assert_eq!(rules(&[engine_root.clone(), game_root.clone()]).unwrap(), 1);
        // A package of a member's name from elsewhere is not the member: its
        // rules still need `allow-build`.
        // Even in a directory of the same name.
        let elsewhere = dir.path().join("elsewhere").join("engine");
        assert!(rules(&[elsewhere, game_root.clone()]).is_err());
    }

    /// A package's own generated-files directory goes second, after
    /// `src/`, when its rules planned steps, and nowhere when they did not
    /// or it has none; what the other directories are keeps its order
    /// (`build.md`, "Default include paths").
    ///
    /// Mutations:
    /// - add the directory without steps
    /// - never add it
    /// - put it first
    /// - put a dependency's after its public headers
    ///
    /// Each makes this test fail.
    #[test]
    fn a_package_s_own_generated_files_come_after_src() {
        let manifest = cuno_manifest::parse_manifest(
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\n",
            Path::new("root/Cuno.toml"),
            Path::new("root"),
        )
        .unwrap()
        .value;
        let package = ResolvedPackage::new("root", manifest);
        let base = || vec![PathBuf::from("src"), PathBuf::from("bundled")];
        let gen_dir = Path::new("target/debug/gen/app");
        let steps = [rule_step("target/debug/gen/app/x.h")];
        let with = |own: Option<(&Path, &[Step])>| {
            let mut dirs = base();
            include_generated_dirs(&mut dirs, &package, &[], own);
            dirs
        };
        assert_eq!(
            with(Some((gen_dir, &steps))),
            [
                PathBuf::from("src"),
                gen_dir.to_path_buf(),
                PathBuf::from("bundled")
            ]
        );
        assert_eq!(with(Some((gen_dir, &[]))), base());
        assert_eq!(with(None), base());

        // A dependency's goes before its public headers, and the package's
        // own still second, whichever is added first.
        let lib_manifest = cuno_manifest::parse_manifest(
            "[package]\nname = \"lib\"\nversion = \"0.1.0\"\n[lib]\n",
            Path::new("lib/Cuno.toml"),
            Path::new("lib"),
        )
        .unwrap()
        .value;
        let lib = ResolvedPackage::new("lib", lib_manifest);
        let public = lib.manifest.lib.as_ref().unwrap().public_headers.clone();
        let mut app = ResolvedPackage::new("root", package.manifest.clone());
        app.dependencies.push(std::sync::Arc::new(lib));
        let lib = &app.dependencies[0];
        let theirs = DependencyRules {
            package: lib,
            steps: vec![rule_step("target/debug/gen/lib/y.h")],
            gen_dir: PathBuf::from("target/debug/gen/lib"),
        };
        let mut dirs: Vec<PathBuf> = vec![PathBuf::from("src")];
        dirs.extend(public.iter().cloned());
        dirs.push(PathBuf::from("bundled"));
        include_generated_dirs(&mut dirs, &app, &[theirs], Some((gen_dir, &steps)));
        let mut want = vec![PathBuf::from("src"), gen_dir.to_path_buf()];
        want.push(PathBuf::from("target/debug/gen/lib"));
        want.extend(public.iter().cloned());
        want.push(PathBuf::from("bundled"));
        assert_eq!(dirs, want);
    }
}
