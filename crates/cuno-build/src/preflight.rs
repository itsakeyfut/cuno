//! The checks a package's settings decide, made once for every command
//! that plans the package with them: the build, and compile_commands.json
//! (`docs/en/specs/build.md`, "Sanitizers", "Linking" and "Build
//! settings").

use std::path::{Path, PathBuf};

use cuno_toolchain::Target;
use cuno_toolchain::select::CompilerKind;

use cuno_manifest::{Profile, ResolvedPackage};

use crate::BuildError;
use crate::pipeline::{precompiled_header, refuse_sanitizers};
use crate::recipe::static_runtime_available;

/// What a package's settings allow for a profile. It is made only by
/// [`preflight`], in this module, so the plan of a package (`plan`,
/// `editor_graph`), which needs the precompiled header it holds, cannot be
/// made without the checks.
///
/// The checks the planned build decides (`ascii::check`, `too_long`,
/// `check_percent`) are not here: they need the graph and what the goal
/// links, and compile_commands.json writes no build output. `cuno ide`
/// writes no compile_commands.json and makes none of these checks; the
/// build it runs makes them.
pub(crate) struct Preflight {
    pch_header: Option<PathBuf>,
}

impl Preflight {
    /// The header the package precompiles, which is there.
    pub(crate) fn pch_header(&self) -> Option<&Path> {
        self.pch_header.as_deref()
    }
}

/// Checks `package`'s settings for `profile`, built by `kind` for
/// `target`: its sanitizers first, then its runtime, then its precompiled
/// header.
pub(crate) fn preflight(
    kind: CompilerKind,
    target: Target,
    package: &ResolvedPackage,
    profile: Profile,
) -> Result<Preflight, BuildError> {
    let manifest = &package.manifest;
    // A sanitizer the compiler cannot provide is refused before anything is
    // built, rather than left out of a build that then claims to have it.
    refuse_sanitizers(kind, target, package, profile)?;
    let runtime = (manifest.build_settings(
        cuno_manifest::Os::from(target.os()),
        cuno_manifest::CompilerName::from(kind),
        profile,
    ))
    .runtime;
    static_runtime_available(target, runtime)?;
    Ok(Preflight {
        pch_header: precompiled_header(manifest, target, profile)?,
    })
}
