//! `cuno lint`: analyse the package's code with clang-tidy.
//! See `docs/en/specs/commands.md`, "`cuno lint`", and
//! `docs/en/specs/dev-tools.md`.

use cuno_manifest::choose::{chosen_members, in_project_or_workspace};
use std::path::{Path, PathBuf};
use std::time::Duration;

use cuno_build::pipeline::{self, Toolchain};
use cuno_build::{bundled, sources, toolchain};
use cuno_core::paths::Place;
use cuno_core::{CunoError, Env, ExitClass, Shell, boxed};
use cuno_manifest::{ConfigError, Profile, ResolvedPackage, Settings};
use cuno_toolchain::llvm::Tool;
use cuno_toolchain::select;
use cuno_toolchain::{HostOs, SystemRunner, Target};
use cuno_tools::targets::{self, Targets, relative};
use cuno_tools::tidy::{self, ClangTidy};

/// How long clang-tidy may analyse one source (`commands.md`, "`cuno
/// lint`"). This is real work, not a probe, so the 30-second detection
/// limit does not apply.
const SOURCE_LIMIT: Duration = Duration::from_secs(600);

/// Analyses the code of the packages around `cwd`: the workspace members in
/// `packages` (`-p`), or those selected by the directory cuno runs in. With
/// `fix`, applies the fixes clang-tidy can make to the sources themselves.
/// Returns the exit code: 1 for an error finding or a source that could not
/// be analysed, else 0. One summary line counts the findings of every
/// member's analysis (`docs/en/specs/manifest.md`, "Locating the workspace
/// and choosing targets").
#[allow(clippy::too_many_arguments)]
pub fn lint(
    fix: bool,
    packages: &[String],
    resolved: Result<Settings, ConfigError>,
    env: &Env,
    cwd: &Path,
    host: HostOs,
    target: Target,
    temp: &Path,
    shell: &mut Shell,
) -> Result<i32, Box<dyn CunoError>> {
    let settings = in_project_or_workspace(resolved, cwd, cuno_core::NameCase::host())?;
    let chosen = chosen_members(&settings, packages)?;
    let checked: Vec<&ResolvedPackage> = (chosen.iter().copied())
        .filter(|p| tidy::any_check(&tidy::clang_tidy_config(&p.manifest.lint)))
        .collect();
    // The compiler whose commands are analysed, made ready as for a build
    // of the dev profile, the one compile_commands.json describes.
    let runner = SystemRunner::new();
    let toolchain::Ready {
        selected,
        prepared,
        llvm,
    } = toolchain::ready_members(
        &chosen,
        &settings,
        // With no check, clang-tidy is not run, so it is not looked for.
        if checked.is_empty() {
            toolchain::ReadyFor::LintNothing
        } else {
            toolchain::ReadyFor::Lint
        },
        Profile::DEV,
        env,
        host,
        target,
        temp,
        &runner,
        &cuno_toolchain::msvc::SystemRegistry,
        shell,
    )?;
    // The editors' files are written for every chosen package, checked or
    // not, as the build writes them (`docs/en/specs/commands.md`, "`cuno
    // lint`").
    for package in &chosen {
        for warning in cuno_tools::write_editor_files(package.root(), &package.manifest, host) {
            shell.warning(warning);
        }
    }
    let bundled = bundled::expand(&settings.home).map_err(boxed)?;
    let compiler = Toolchain::new(&selected, &prepared);
    // A workspace's members, by directory, and where compile_commands.json
    // goes: the workspace root, with every member described in it
    // (`docs/en/specs/manifest.md`, "What is shared").
    let members: Vec<PathBuf> = (settings.members.iter())
        .map(|m| m.root().to_owned())
        .collect();
    let dir = settings
        .workspace
        .as_ref()
        .map_or_else(|| chosen[0].root().to_owned(), |w| w.root.clone());
    let described_packages = pipeline::described_members(&settings, &chosen);
    // Written before the rules run, so a rule that fails leaves editors the
    // file all the same (`docs/en/specs/build.md`, "Output").
    let described = pipeline::write_compile_commands(
        &described_packages,
        &dir,
        &members,
        &settings.target_dir,
        host,
        target,
        &compiler,
        &bundled,
        shell,
    )
    .map_err(boxed)?;
    // clang-tidy reads the file, so a lint that analyses stops when it
    // cannot be written; with nothing to analyse, nothing reads it, and it
    // is a warning as for the build (`docs/en/specs/build.md`, "Output").
    let described = match described {
        Ok(described) => described,
        Err(e) if checked.is_empty() => {
            shell.warning(CompdbError(e.to_string()).to_string());
            Vec::new()
        }
        Err(e) => return Err(boxed(CompdbError(e.to_string()))),
    };
    // What the packages' rules make, for every chosen package, as the dev
    // build makes it: a source may include it, and editors read it
    // (`docs/en/specs/build.md`, "Custom rules" and "Output").
    for package in &chosen {
        pipeline::run_rules(
            package,
            &settings.target_dir,
            host,
            target,
            &compiler,
            settings.jobs.get() as usize,
            &cuno_build::exec::SystemSpawner {
                priority: settings.priority,
            },
            &settings.dependency_sources,
            &members,
            shell,
        )
        .map_err(boxed)?;
    }
    if checked.is_empty() {
        shell.warning(
            "no checks are enabled ([lint] preset = \"none\" and no warn / deny); nothing was analysed",
        );
        return Ok(0);
    }

    // clang-tidy, and its pairing with the standard library, before any
    // source is analysed (toolchain.md, "Minimum compiler versions").
    let clang_tidy = select::select_tool(Tool::ClangTidy, &llvm, host).map_err(boxed)?;
    // The pairing is checked for each package with its own settings, so a
    // C++ package is checked whatever language the first package uses
    // (`docs/en/specs/toolchain.md`, "Minimum compiler versions").
    for package in &checked {
        if let Some(tidy_compile) =
            toolchain::tidy_compile(&selected, &prepared, Some(package), cwd, target, &bundled)
        {
            toolchain::tidy_ready(&clang_tidy, &tidy_compile, temp, host, "lint", &runner)?;
        }
    }
    let known = tidy::known_checks(&clang_tidy.path, &prepared.env, &runner).ok();
    let mut total = Totals::default();
    for package in &checked {
        let found = analyse(
            package,
            &described,
            &Analysis {
                fix,
                settings: &settings,
                clang_tidy: &clang_tidy.path,
                env: &prepared.env,
                known: known.as_deref(),
                host,
                temp,
                database: &dir,
            },
            shell,
        )?;
        total.files += found.files;
        total.warnings += found.warnings;
        total.errors += found.errors;
        total.failed |= found.failed;
    }
    let plural =
        |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
    shell.status(
        "Linted",
        format!(
            "{}: {}, {}",
            plural(total.files, "file", "files"),
            plural(total.warnings, "warning", "warnings"),
            plural(total.errors, "error", "errors"),
        ),
    );
    Ok(i32::from(total.errors > 0 || total.failed))
}

/// What one package's analysis found, counted for the summary.
#[derive(Default)]
struct Totals {
    files: usize,
    warnings: usize,
    errors: usize,
    /// A source could not be analysed.
    failed: bool,
}

/// What every package's analysis shares.
struct Analysis<'a> {
    fix: bool,
    settings: &'a Settings,
    clang_tidy: &'a Path,
    env: &'a Env,
    /// The checks this clang-tidy has, when it could list them.
    known: Option<&'a [String]>,
    host: HostOs,
    temp: &'a Path,
    /// Where compile_commands.json is, which clang-tidy runs in: the
    /// workspace root in a workspace, so a file in a member directory is
    /// not read.
    database: &'a Path,
}

/// Analyses `package`'s sources among those compile_commands.json
/// describes, with its `[lint]`, printing what clang-tidy found; returns
/// what it counted.
fn analyse(
    package: &ResolvedPackage,
    described: &[PathBuf],
    run: &Analysis<'_>,
    shell: &mut Shell,
) -> Result<Totals, Box<dyn CunoError>> {
    let Analysis {
        fix,
        settings,
        host,
        temp,
        ..
    } = *run;
    let (root, manifest) = (package.root(), &package.manifest);
    if let Some(known) = run.known {
        for (list, name) in tidy::unknown_names(&manifest.lint, known) {
            shell.warning(format!(
                "`{name}` in `{list}` names no check this clang-tidy has"
            ));
        }
    }
    // What is analysed: the sources compile_commands.json has commands for,
    // in the package's places and not excluded; findings are kept only in
    // those places' files.
    let case = host.name_case();
    let code = sources::code_files(root, manifest, &settings.target_dir, host).map_err(boxed)?;
    for warning in &code.warnings {
        shell.warning(warning);
    }
    let Targets { files, links } = targets::select(
        root,
        code.files.into_iter().map(|file| file.path).collect(),
        &manifest.lint.exclude,
        manifest.lint.workspace_exclude.as_ref(),
        case,
    );
    // A link is analysed as part of the package, as the build reads it.
    // Whether a described source is a link is checked on its own path
    // below, never on its target: a link and the file it names are the same
    // place.
    let ours: Vec<Place> = files
        .iter()
        .chain(&links)
        .map(|path| Place::of(path, case))
        .collect();
    // In path order, as fmt does (commands.md, "`cuno lint`"), whatever
    // order the build plans its compiles in.
    let mut described = described.to_vec();
    described.sort_by_cached_key(|path| case.fold(path.as_os_str()));
    let mut analysed: Vec<PathBuf> = Vec::new();
    for path in described {
        let place = Place::of(&path, case);
        if !ours.iter().any(|ours| ours.same(&place)) {
            continue;
        }
        let link = std::fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_symlink());
        if fix && link {
            shell.warning(format!(
                "`{}` is a link; cuno lint --fix leaves it",
                relative(root, &path)
            ));
            continue;
        }
        analysed.push(path);
    }

    let scratch = cuno_core::scratch::in_temp(temp, host, "lint", "analyse").map_err(boxed)?;
    let config = scratch.path().join(tidy::FILE);
    let written = std::fs::write(&config, tidy::clang_tidy_file(&manifest.lint, host));
    // A rule that is a compiler warning cannot be seen under a flag that
    // turns warnings off, so clang-tidy reads a copy of compile_commands.json
    // without those flags (`docs/en/specs/dev-tools.md`, "rules").
    let needs_warnings = manifest
        .lint
        .rules
        .contains(&cuno_manifest::LintRule::NoUnsafeBuffers);
    let written = written.and_then(|()| match needs_warnings {
        false => Ok(None),
        true => {
            let text = std::fs::read_to_string(run.database.join("compile_commands.json"))?;
            let copy = scratch.path().join("compile_commands.json");
            std::fs::write(&copy, without_silenced_warnings(&text))?;
            Ok(Some(()))
        }
    });
    let database = match &written {
        Ok(Some(())) => scratch.path().to_owned(),
        _ => run.database.to_owned(),
    };
    let written = written.map(|_| ());
    let linted = written.map_err(|e| boxed(ScratchError(config.clone(), e.to_string())));
    let linted = linted.map(|()| {
        let jobs = settings.jobs.get() as usize;
        let tool = ClangTidy {
            program: run.clang_tidy,
            config: &config,
            root: run.database,
            database: &database,
            env: run.env,
            jobs,
            fix,
            scratch: scratch.path(),
        };
        let is_ours = |path: &Path| {
            let place = Place::of(path, case);
            ours.iter().any(|ours| ours.same(&place))
        };
        tidy::lint(
            &analysed,
            &tool,
            &is_ours,
            &SystemRunner::with_limit(SOURCE_LIMIT).at(settings.priority),
        )
    });
    drop(scratch);
    let linted = linted?;

    // cuno asks clang-tidy for no color, so none passes through.
    shell.tool_output(&linted.shown, false);
    for (source, target, which) in &linted.not_fixed {
        shell.warning(format!(
            "`{}` is not fixed: a fix would change `{}`, {which}",
            relative(root, source),
            cuno_core::paths::lexical(&root.join(target)).display()
        ));
    }
    for (source, why) in &linted.failed {
        // clang-tidy's own output after the first line comes on lines of
        // its own (`commands.md`, "Format").
        shell.quoting(
            false,
            format!("could not lint `{}`", relative(root, source)),
            why,
        );
    }
    Ok(Totals {
        files: analysed.len(),
        warnings: linted.warnings,
        errors: linted.errors,
        failed: !linted.failed.is_empty(),
    })
}

/// `text`, a compile_commands.json, with the flags that turn every warning
/// off taken out of each command (`-w`, `/w`, `/W0`), which no later
/// `-W` turns back on; the build keeps them.
fn without_silenced_warnings(text: &str) -> String {
    let Ok(mut entries) = serde_json::from_str::<serde_json::Value>(text) else {
        return text.to_owned();
    };
    for entry in entries.as_array_mut().into_iter().flatten() {
        if let Some(args) = entry.get_mut("arguments").and_then(|a| a.as_array_mut()) {
            args.retain(|a| !matches!(a.as_str(), Some("-w" | "/w" | "/W0" | "-W0")));
        }
    }
    serde_json::to_string_pretty(&entries).unwrap_or_else(|_| text.to_owned())
}

/// The scratch copy of the configuration could not be written: an
/// environment problem.
#[derive(Debug)]
struct ScratchError(PathBuf, String);

impl std::fmt::Display for ScratchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "cannot write {}: {}", self.0.display(), self.1)
    }
}

impl std::error::Error for ScratchError {}

impl CunoError for ScratchError {
    fn exit_class(&self) -> ExitClass {
        ExitClass::Setup
    }
}

/// compile_commands.json, which clang-tidy reads the commands from, could
/// not be written: lint cannot go on without it.
#[derive(Debug)]
struct CompdbError(String);

impl std::fmt::Display for CompdbError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "could not write compile_commands.json: {}", self.0)
    }
}

impl std::error::Error for CompdbError {}

impl CunoError for CompdbError {
    fn exit_class(&self) -> ExitClass {
        ExitClass::Setup
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The copy clang-tidy reads for `no-unsafe-buffers` loses the flags that
    /// turn every warning off, from every command, and keeps every other
    /// argument and field; text that is not a compile database is kept as
    /// it is (`docs/en/specs/dev-tools.md`, "rules").
    ///
    /// Mutations, each failing this test:
    /// - keep one of `-w`, `/w`, `/W0`
    /// - drop another argument, or another field
    #[test]
    fn the_lint_copy_has_no_flag_that_silences_warnings() {
        let text = r#"[
  {"directory": "/p", "file": "a.cpp", "arguments": ["cl", "/w", "/W4", "a.cpp"], "output": "a.obj"},
  {"directory": "/p", "file": "b.cpp", "arguments": ["clang", "-w", "-Wall", "-W0", "b.cpp"]},
  {"directory": "/p", "file": "c.cpp", "arguments": ["cl", "/W0", "/D_W0", "c.cpp"]}
]"#;
        let copy: serde_json::Value =
            serde_json::from_str(&without_silenced_warnings(text)).unwrap();
        let args: Vec<Vec<&str>> = copy
            .as_array()
            .unwrap()
            .iter()
            .map(|e| {
                (e["arguments"].as_array().unwrap().iter())
                    .map(|a| a.as_str().unwrap())
                    .collect()
            })
            .collect();
        assert_eq!(
            args,
            [
                vec!["cl", "/W4", "a.cpp"],
                vec!["clang", "-Wall", "b.cpp"],
                vec!["cl", "/D_W0", "c.cpp"],
            ]
        );
        assert_eq!(copy[0]["output"], "a.obj");
        assert_eq!(copy[1]["directory"], "/p");
        assert_eq!(without_silenced_warnings("not json"), "not json");
    }
}
