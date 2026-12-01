//! The steps of a package's custom rules: one per input of each
//! `[[build.rule]]` (`docs/en/specs/build.md`, "Custom rules").

use std::collections::HashMap;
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
/// into `gen_dir`. A file in `target_dir` is never an input. Refused, with
/// nothing run, as the spec says at planning: a pattern that matches no
/// file, two inputs that make one output, a program that is not found,
/// and for now an output that is a C/C++ source.
pub fn plan(
    rules: &[&Rule],
    root: &Path,
    gen_dir: &Path,
    target_dir: &Path,
    env: &Env,
    case: NameCase,
) -> Result<Vec<Step>, BuildError> {
    let mut steps = Vec::new();
    // Each output, folded as the host compares names, with the input that
    // makes it, so a second one is named beside the first.
    let mut made: HashMap<OsString, (String, &Rule)> = HashMap::new();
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
            let outputs: Vec<PathBuf> = rule
                .outputs
                .iter()
                .map(|output| {
                    let written = output.expand(|p| match p {
                        Placeholder::Stem => stem.clone(),
                        Placeholder::Dir => dir.clone(),
                        // The manifest lets an output hold no other.
                        Placeholder::In
                        | Placeholder::Out
                        | Placeholder::OutDir
                        | Placeholder::DepFile => String::new(),
                    });
                    gen_dir.join(joined(&written))
                })
                .collect();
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
                if let Some((first, _)) = made.get(&key) {
                    return Err(rule_error(
                        rule,
                        format!("{first} and {input} would both make {}", output.display()),
                        "give each output a name that differs by input, with `{dir}` or `{stem}`",
                    ));
                }
                made.insert(key, (input.clone(), rule));
            }
            let depfile = {
                let mut name = outputs[0].as_os_str().to_owned();
                name.push(DEPFILE_SUFFIX);
                PathBuf::from(name)
            };
            let value = |p: Placeholder| match p {
                Placeholder::In => input_path.display().to_string(),
                Placeholder::Stem => stem.clone(),
                Placeholder::Dir => dir.clone(),
                Placeholder::Out => outputs[0].display().to_string(),
                Placeholder::OutDir => gen_dir.display().to_string(),
                Placeholder::DepFile => depfile.display().to_string(),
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
    Ok(steps)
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
    let has_extension = Path::new(&written).extension().is_some();
    let names: Vec<String> = if has_extension {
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
