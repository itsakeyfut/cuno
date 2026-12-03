//! The steps of a package's custom rules: one per input of each
//! `[[build.rule]]` (`docs/en/specs/build.md`, "Custom rules").

use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use cuno_core::{Env, NameCase, paths};
use cuno_manifest::{ConfigError, Glob, Placeholder, Rule, joined};

use crate::deps::Headers;
use crate::error::BuildError;
use crate::graph::{Step, StepKind};

/// What a rule writes beside its first output for the dependency file its
/// command names with `{depfile}`.
const DEPFILE_SUFFIX: &str = ".cuno-deps";

/// The extensions of a C/C++ source (`project-layout.md`, "Target files"),
/// whose compiling as a rule's output comes in a later release.
const SOURCE_EXTENSIONS: [&str; 4] = ["c", "cpp", "cc", "cxx"];

/// The steps of `rules`, run in `root` with the build's `env`, writing
/// into `gen_dir`. A file in `target_dir` is never an input. What the spec
/// finds when planning is refused before anything runs (`build.md`,
/// "Custom rules", "Errors"); so, for now, is an output that is a C/C++
/// source.
pub fn plan(
    rules: &[&Rule],
    root: &Path,
    gen_dir: &Path,
    target_dir: &Path,
    env: &Env,
    case: NameCase,
) -> Result<Vec<Step>, BuildError> {
    let mut steps = Vec::new();
    // Each output, folded as the host compares names, with the input and
    // rule that make it, so a second one is named beside the first.
    let mut made: HashMap<OsString, (String, &Rule)> = HashMap::new();
    let mut every_output: Vec<(PathBuf, String, &Rule)> = Vec::new();
    for &rule in rules {
        let program = program(rule, root, env)?;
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
                    // The manifest lets an output hold no other.
                    Placeholder::In
                    | Placeholder::Out
                    | Placeholder::GenDir
                    | Placeholder::DepFile => String::new(),
                }));
                // `{dir}` alone, for an input in the root, is no file.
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
                if let Some(ext) = output.extension().and_then(|e| e.to_str())
                    && SOURCE_EXTENSIONS.iter().any(|s| case.same(s, ext))
                {
                    return Err(rule_error(
                        rule,
                        format!(
                            "the rule for {input} writes {}, a C/C++ source, and compiling a rule's output is not available yet",
                            output.display()
                        ),
                        "write a header instead, or wait for a later release",
                    ));
                }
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
            let args: Vec<OsString> = rule.command[1..]
                .iter()
                .map(|arg| OsString::from(arg.expand(value)))
                .collect();
            let mut outputs = outputs.into_iter();
            let output = outputs
                .next()
                .expect("the manifest refuses a rule with no outputs");
            steps.push(Step {
                kind: StepKind::Rule {
                    input: input_path.clone(),
                    also: outputs.collect(),
                },
                program: program.clone(),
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

/// The program of `rule`'s command: a name with no `/` or `\` looked for
/// in the absolute directories of `PATH` ([`Env::search_dirs`]), never in
/// the project, which Windows would search first; anything else a path
/// from `root`.
fn program(rule: &Rule, root: &Path, env: &Env) -> Result<PathBuf, BuildError> {
    let written = rule.command[0].expand(|_| String::new());
    if written.contains(['/', '\\']) {
        let path = paths::lexical(&root.join(&written));
        if path.is_file() {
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
    // As CreateProcess looks for a name, with `.exe` added first unless it
    // has it already, so `python3.12` finds `python3.12.exe`. `PATHEXT` is
    // not read: a `.bat` or `.cmd` cannot be started without a shell, which a
    // rule does not use.
    let is_exe = written
        .rsplit_once('.')
        .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("exe"));
    let names: Vec<String> = if is_exe {
        vec![written.clone()]
    } else {
        vec![format!("{written}.exe"), written.clone()]
    };
    let found = env
        .search_dirs()
        .into_iter()
        .flat_map(|dir| names.iter().map(move |name| dir.join(name)))
        .find(|candidate| candidate.is_file());
    match found {
        Some(path) => Ok(path),
        None => Err(rule_error(
            rule,
            format!("the rule's program {written} is not found on PATH"),
            "install it, or write its path from the project root",
        )),
    }
}

/// The files `rule` turns, as paths from `root` with `/` between names,
/// sorted and each once: every pattern has to match one at least.
fn inputs(
    rule: &Rule,
    root: &Path,
    target_dir: &Path,
    case: NameCase,
) -> Result<Vec<String>, BuildError> {
    let mut all = Vec::new();
    for glob in &rule.inputs {
        let found = matches(glob, root, target_dir, case)?;
        if found.is_empty() {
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
            // A name that is not Unicode is no pattern's match.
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
    }))
}
