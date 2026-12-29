//! `cuno metadata`: the project, or the workspace, as versioned JSON, for
//! IDEs, editors and other tools (`docs/en/specs/commands.md`, "`cuno
//! metadata`"), described by [`cuno_build::metadata`].

use cuno_manifest::choose::in_project_or_workspace;
use std::fmt;
use std::io::Write;
use std::path::Path;

use cuno_build::metadata::describe;
use cuno_core::{Env, ExitClass, Shell, boxed};
use cuno_manifest::{ConfigError, Settings};
use cuno_toolchain::{HostOs, Target};

use crate::CunoError;

/// The compiler a build with `settings` would select, the one every member
/// selects. `cuno metadata` passes settings without the tools the project
/// names (`manifest.md`, "A project's settings and trust"). `None` when none can be selected,
/// or when members select different ones; the build refuses that, and
/// `warnings` reports it the same way.
pub(crate) fn selected(
    settings: &Settings,
    env: &Env,
    host: HostOs,
    warnings: &mut Vec<String>,
) -> Option<cuno_toolchain::select::Selected> {
    // Every member is checked, as a workspace uses one compiler whichever
    // member is built (`manifest.md`, "What is shared").
    let members = cuno_build::toolchain::place_members(settings);
    let runner = cuno_toolchain::SystemRunner::new();
    if members.is_empty() {
        // A workspace with no members is checked against its own settings.
        // Only the compiler it selects is looked for (`toolchain.md`,
        // "Detection").
        let needed = cuno_build::toolchain::needed_by([&settings.compiler], host);
        let detected = cuno_build::toolchain::detect(Some(settings), env, host, &runner, &needed);
        return cuno_build::toolchain::select_one(
            &settings.compiler,
            &settings.constraints,
            Some(settings),
            &detected,
            env,
            host,
            &runner,
        )
        .ok();
    }
    let agreed =
        cuno_build::toolchain::agreement(Vec::new(), &members, settings, env, host, &runner);
    if let Some(error) = agreed.differing {
        warnings.push(error.to_string());
        return None;
    }
    if agreed.failed.is_some() {
        return None;
    }
    agreed.selected.into_iter().next().map(|(_, s)| s)
}

/// What `cuno metadata` reports when it leaves out the tools the project's
/// own layer names (`manifest.md`, "A project's settings and trust").
pub(crate) const PROJECT_TOOLS_IGNORED: &str = "cuno metadata does not run the tools .cuno/config.toml names; the compiler is chosen as if those lines were not there";

/// The metadata could not be written to the output.
#[derive(Debug)]
pub struct Unwritable {
    /// Why.
    reason: String,
}

impl fmt::Display for Unwritable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "cannot write the metadata: {}", self.reason)
    }
}

impl std::error::Error for Unwritable {}

impl CunoError for Unwritable {
    fn exit_class(&self) -> ExitClass {
        ExitClass::Setup
    }
}

/// Writes `text` to `out`. A reader that stops early (`| head`) is not a
/// failure of cuno's. Any other failed write leaves a tool waiting for JSON
/// that never comes, so it is an error (`commands.md`, "`cuno metadata`").
fn written(out: &mut dyn Write, text: &str) -> Result<(), Unwritable> {
    match writeln!(out, "{text}").and_then(|()| out.flush()) {
        Err(e) if e.kind() != std::io::ErrorKind::BrokenPipe => Err(Unwritable {
            reason: e.to_string(),
        }),
        _ => Ok(()),
    }
}

/// `cuno metadata`: the JSON on `out`.
// Each argument is a separate input; bundling them in a struct would only
// rename them.
#[allow(clippy::too_many_arguments)]
pub(crate) fn metadata(
    fetching: crate::Fetching,
    packages: &[String],
    settings: Result<Settings, ConfigError>,
    env: &Env,
    host: HostOs,
    target: Target,
    cwd: &Path,
    out: &mut dyn Write,
    shell: &mut Shell,
) -> Result<i32, Box<dyn CunoError>> {
    let settings = in_project_or_workspace(settings, cwd, cuno_core::NameCase::host())?;
    let settings = crate::with_dependencies(
        settings,
        fetching,
        crate::Tools::Leave,
        packages,
        env,
        host,
        target,
        cwd,
        shell,
    )
    .map_err(boxed)?;
    // An editor may run this on opening a folder, before anyone has read
    // its settings: no tool the project names is run.
    let (settings, dropped) = settings.without_project_tools(host.name_case());
    if !dropped.is_empty() {
        shell.warning(PROJECT_TOOLS_IGNORED);
    }
    let mut warnings = Vec::new();
    let compiler =
        selected(&settings, env, host, &mut warnings).map(|s| (s.kind, s.version.to_string()));
    let metadata = describe(&settings, packages, compiler, (host, target), &mut warnings);
    for warning in warnings {
        shell.warning(warning);
    }
    let text = serde_json::to_string_pretty(&metadata?).expect("the metadata is JSON");
    written(out, &text).map_err(boxed)?;
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A writer that fails every write with `kind`.
    struct Failing(std::io::ErrorKind);

    impl Write for Failing {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(self.0.into())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// A reader that closed early is not a failure; any other failed write
    /// is one, and the error says why (`docs/en/specs/commands.md`, "`cuno
    /// metadata`").
    ///
    /// Mutation: ignore every write error, or none; this test fails.
    #[test]
    fn only_a_closed_reader_is_no_failure() {
        assert!(written(&mut Failing(std::io::ErrorKind::BrokenPipe), "{}").is_ok());
        let error = written(&mut Failing(std::io::ErrorKind::StorageFull), "{}").unwrap_err();
        assert!(
            error.to_string().starts_with("cannot write the metadata: "),
            "{error}"
        );
        assert_eq!(error.exit_class(), cuno_core::ExitClass::Setup);
        let mut out = Vec::new();
        written(&mut out, "{}").unwrap();
        assert_eq!(out, b"{}\n");
    }
}
