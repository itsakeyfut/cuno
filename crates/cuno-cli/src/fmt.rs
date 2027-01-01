//! `cuno fmt`: format the package's code with clang-format.
//! See `docs/en/specs/commands.md`, "`cuno fmt`", and
//! `docs/en/specs/dev-tools.md`.

use cuno_manifest::choose::{chosen_members, in_project_or_workspace};
use std::path::{Path, PathBuf};

use cuno_build::sources;
use cuno_build::toolchain;
use cuno_core::{CunoError, Env, Shell};
use cuno_manifest::{ConfigError, Settings};
use cuno_toolchain::llvm::Tool;
use cuno_toolchain::select;
use cuno_toolchain::{HostOs, SystemRunner};
use cuno_tools::format::{self, ClangFormat};
use cuno_tools::targets::{self, Targets, relative};

use cuno_core::boxed;

/// Formats the code of the packages around `cwd`: the workspace members in
/// `packages` (`-p`), or those selected by the directory cuno runs in, each
/// with its own `[fmt]`. With `check`, only reports which files are not
/// formatted. Returns the exit code: 1 when `check` found an unformatted
/// file, else 0. No compiler is detected or selected, only clang-format
/// (`dev-tools.md`, "Target files").
#[allow(clippy::too_many_arguments)]
pub fn fmt(
    check: bool,
    packages: &[String],
    resolved: Result<Settings, ConfigError>,
    env: &Env,
    cwd: &Path,
    host: HostOs,
    temp: &Path,
    shell: &mut Shell,
) -> Result<i32, Box<dyn CunoError>> {
    let (mut settings, dropped) =
        in_project_or_workspace(resolved, cwd, host)?.without_project_tools(host.name_case());
    if dropped.contains(&cuno_manifest::Tool::ClangFormat) {
        shell.warning(cuno_manifest::PROJECT_CLANG_FORMAT_IGNORED);
    }
    // fmt resolves no dependency: a workspace's members are read as they
    // are written.
    settings.members =
        crate::members_as_written(&settings, env, host, cwd, shell).map_err(cuno_core::boxed)?;
    let chosen = chosen_members(&settings, packages)?;
    // Paths are shown relative to the workspace root in a workspace, and
    // relative to the package root otherwise.
    let base = settings
        .workspace
        .as_ref()
        .map_or_else(|| chosen[0].root().to_owned(), |w| w.root.clone());

    let runner = SystemRunner::new();
    let needed = cuno_toolchain::prepare::Needed::only_tool(Tool::ClangFormat);
    let llvm = toolchain::detect(Some(&settings), env, host, &runner, &needed)
        .llvm
        .map_err(boxed)?;
    let clang_format = select::select_tool(Tool::ClangFormat, &llvm, host).map_err(boxed)?;

    let mut failed = false;
    let mut changed: Vec<PathBuf> = Vec::new();
    for package in &chosen {
        let (root, manifest) = (package.root(), &package.manifest);
        let code =
            sources::code_files(root, manifest, &settings.target_dir, host).map_err(boxed)?;
        for warning in &code.warnings {
            shell.warning(warning);
        }
        // A link can lead outside the project; it is read by the build,
        // never written by fmt (dev-tools.md, "Target files").
        let Targets { files, links } = targets::select(
            root,
            code.files.into_iter().map(|file| file.path).collect(),
            &manifest.fmt.exclude,
            manifest.fmt.workspace_exclude.as_ref(),
            host.name_case(),
        );
        for link in &links {
            shell.warning(format!(
                "`{}` is a link; cuno fmt leaves it",
                relative(&base, link, host.name_case())
            ));
        }
        if !check {
            for warning in cuno_tools::write_editor_files(root, manifest, host) {
                shell.warning(warning);
            }
        }
        // Formatted with Cuno.toml's configuration whatever `.clang-format`
        // the root holds (a hand-written one is kept, not used), from a
        // scratch directory, since `--check` writes nothing in the project.
        let scratch = cuno_core::scratch::in_temp(temp, host, "fmt", "format").map_err(boxed)?;
        let style = scratch.path().join(format::FILE);
        let written = std::fs::write(
            &style,
            format::clang_format_config(&manifest.fmt, manifest.package.lang),
        );
        let result = written
            .map_err(|e| boxed(scratch_error(&style, e)))
            .and_then(|()| {
                let jobs = settings.jobs.get() as usize;
                let tool = ClangFormat {
                    program: &clang_format.path,
                    style: &style,
                    env,
                    jobs,
                };
                // A member's configuration holds its workspace's table.
                let member = settings.workspace.is_some();
                format::check_style(&tool, &runner)
                    .map_err(|refused| boxed(format::StyleRefused { member, ..refused }))?;
                Ok(format::format(&files, &tool, check, &runner))
            });
        drop(scratch);
        let formatted = result?;
        // Every file that could not be formatted, each left as it was.
        for failure in &formatted.failed {
            // clang-format's own output after the first line comes on lines
            // of its own (`commands.md`, "Format").
            shell.quoting(
                false,
                format!(
                    "could not format `{}`",
                    relative(&base, &failure.file, host.name_case())
                ),
                &failure.reason,
            );
        }
        failed |= !formatted.failed.is_empty();
        changed.extend(formatted.changed);
    }
    if check {
        for file in &changed {
            shell.error(format!(
                "`{}` is not formatted",
                relative(&base, file, host.name_case())
            ));
        }
        if !changed.is_empty() {
            shell.help("run cuno fmt to format them");
        }
        return Ok(i32::from(failed || !changed.is_empty()));
    }
    // Reported even when another file failed, since these were rewritten.
    let noun = if changed.len() == 1 { "file" } else { "files" };
    shell.status("Formatted", format!("{} {noun}", changed.len()));
    Ok(i32::from(failed))
}

/// The configuration could not be written in the scratch directory already
/// made: an environment problem (a full disk, a policy on the directory).
fn scratch_error(path: &Path, e: std::io::Error) -> ScratchError {
    ScratchError {
        path: path.to_owned(),
        reason: e.to_string(),
    }
}

/// The scratch copy of the configuration could not be written.
#[derive(Debug)]
struct ScratchError {
    path: PathBuf,
    reason: String,
}

impl std::fmt::Display for ScratchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "cannot write {}: {}", self.path.display(), self.reason)
    }
}

impl std::error::Error for ScratchError {}

impl CunoError for ScratchError {
    fn exit_class(&self) -> cuno_core::ExitClass {
        cuno_core::ExitClass::Setup
    }
}
