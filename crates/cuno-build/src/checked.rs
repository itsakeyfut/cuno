//! The one step before a package is planned, for every path that plans it:
//! its settings checked ([`crate::preflight`]), its dependencies' rules and
//! its own planned, and its sources accepted with what the rules make
//! (`docs/en/specs/build.md`, "Custom rules"). What differs between the
//! paths is a `match` on [`Planning`], so a new check does not compile until
//! each path decides.

use std::path::PathBuf;

use cuno_core::HostOs;
use cuno_manifest::{Profile, ResolvedPackage};
use cuno_toolchain::Target;
use cuno_toolchain::select::Selected;

use crate::BuildError;
use crate::preflight::{Preflight, preflight};
use crate::rules::{DevRules, Programs};
use crate::sources::{self, Sources};

/// Which path is planning a package.
#[derive(Clone, Copy)]
pub(crate) enum Planning<'a> {
    /// A build of `profile`: a rule's program is found in `rule_env`.
    Build {
        /// The profile built.
        profile: Profile,
        /// The environment a rule's program is looked for in.
        rule_env: &'a crate::toolchain::RuleEnv<'a>,
    },
    /// What editors are told (compile_commands.json, `cuno lint`): the dev
    /// profile, a rule's program taken as written and not looked for
    /// (`docs/en/specs/commands.md`, "`cuno ide vs`").
    Editors,
}

impl<'a> Planning<'a> {
    /// The profile the package is planned with.
    fn profile(self) -> Profile {
        match self {
            Planning::Build { profile, .. } => profile,
            Planning::Editors => Profile::DEV,
        }
    }

    /// How a rule's program is taken.
    fn programs(self) -> Programs<'a> {
        match self {
            Planning::Build { rule_env, .. } => Programs::Found(rule_env),
            Planning::Editors => Programs::Written,
        }
    }
}

/// A package checked and ready to plan: what its settings allow, its rules
/// and its dependencies', and its sources with what the rules make.
pub(crate) struct Checked<'p> {
    pub(crate) preflight: Preflight,
    pub(crate) rules: DevRules<'p>,
    pub(crate) sources: Sources,
}

/// Checks `package` for `planning`, built by `selected` for `target`, in
/// this order: its settings, its dependencies' rules and its own, a module
/// interface its rules make (refused as one in `src/` is,
/// `docs/en/specs/project-layout.md`, "Target files"), and its sources.
/// `members` are the workspace's members, by root.
// The host and the target are separate parameters (`cuno_toolchain::Target`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn checked<'p>(
    package: &'p ResolvedPackage,
    planning: Planning<'_>,
    selected: &Selected,
    target_dir: &cuno_manifest::OutputDir,
    host: HostOs,
    target: Target,
    members: &[PathBuf],
) -> Result<Checked<'p>, BuildError> {
    let (root, manifest) = (package.root(), &package.manifest);
    let profile = planning.profile();
    let preflight = preflight(selected, target, package, profile)?;
    let rules = crate::rules::planned(
        package,
        target_dir,
        profile,
        host,
        target,
        planning.programs(),
        members,
    )?;
    if let Some(path) = crate::rules::generated_module_interface(&rules.steps) {
        return Err(BuildError::ModuleInterface {
            package: manifest.package.name.clone(),
            path: sources::shown(root, path),
        });
    }
    let sources = sources::accepted(
        root,
        manifest,
        target_dir,
        host,
        crate::rules::generated_sources(&rules.steps),
    )?;
    Ok(Checked {
        preflight,
        rules,
        sources,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A build is planned with its own profile and finds a rule's program;
    /// what editors are told is the dev profile, a rule's program taken as
    /// written (`docs/en/specs/commands.md`, "`cuno ide vs`").
    ///
    /// Mutation: give `Editors` the found programs or the build's profile, or
    /// a build the written programs; this test fails.
    #[test]
    fn each_planning_takes_its_profile_and_programs() {
        let env = cuno_core::Env::from_pairs(std::iter::empty(), cuno_core::NameCase::Sensitive);
        let env = crate::toolchain::RuleEnv::new(&env, None);
        let build = Planning::Build {
            profile: Profile::RELEASE,
            rule_env: &env,
        };
        assert_eq!(build.profile(), Profile::RELEASE);
        assert!(matches!(build.programs(), Programs::Found(_)));
        assert_eq!(Planning::Editors.profile(), Profile::DEV);
        assert!(matches!(Planning::Editors.programs(), Programs::Written));
    }
}
