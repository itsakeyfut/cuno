//! The one step before a package is planned, shared by the build and by
//! compile_commands.json (which `cuno lint` writes), and, without the
//! settings' checks, by `cuno metadata` and the ide commands: its settings checked
//! (`preflight`), its dependencies' rules and its own planned, and
//! its sources accepted with what the rules make. A check added here
//! applies to both. Where they differ (the profile, how a rule's program is
//! taken) is a `match` on `Planning`, so a new path does not compile
//! until it answers each.

use std::path::PathBuf;

use cuno_core::HostOs;
use cuno_manifest::{Profile, ResolvedPackage};
use cuno_toolchain::Target;
use cuno_toolchain::select::Selected;

use crate::BuildError;
use crate::preflight::{Preflight, preflight};
use crate::rules::{PackageRules, Programs};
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
    /// What compile_commands.json describes: the dev profile
    /// (`docs/en/specs/build.md`, "Output"), a rule's program taken as
    /// written and not looked for ([`Programs::Written`]).
    Editors,
    /// What `cuno metadata` and the ide commands describe: as `Editors`,
    /// except that rules that cannot be planned (a dependency's rules not
    /// allowed, an input not found) are left out rather than refused, so
    /// the package's shape is still described (`docs/en/specs/commands.md`,
    /// "`cuno metadata`").
    Describe,
}

impl<'a> Planning<'a> {
    /// The profile the package is planned with.
    fn profile(self) -> Profile {
        match self {
            Planning::Build { profile, .. } => profile,
            Planning::Editors | Planning::Describe => Profile::DEV,
        }
    }

    /// How a rule's program is taken.
    fn programs(self) -> Programs<'a> {
        match self {
            Planning::Build { rule_env, .. } => Programs::Found(rule_env),
            Planning::Editors | Planning::Describe => Programs::Written,
        }
    }
}

/// A package checked and ready to plan: what its settings allow, its rules
/// and its dependencies', and its sources with what the rules make.
pub(crate) struct Checked<'p> {
    pub(crate) preflight: Preflight,
    pub(crate) rules: PackageRules<'p>,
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
    let preflight = preflight(selected, target, package, planning.profile())?;
    let (rules, sources) = rules_and_sources(package, planning, target_dir, host, target, members)?;
    Ok(Checked {
        preflight,
        rules: rules.expect("only `Describe` leaves rules out"),
        sources,
    })
}

/// The sources `cuno metadata` and the ide commands describe of `package`:
/// those `checked` accepts, with rules that cannot be planned left out
/// (`docs/en/specs/commands.md`, "`cuno metadata`"). The settings' checks
/// are not made: they need the compiler that is selected, and the build
/// and compile_commands.json refuse them, while metadata describes the
/// package's shape. `members` are the workspace's members, by root.
pub fn described(
    package: &ResolvedPackage,
    target_dir: &cuno_manifest::OutputDir,
    host: HostOs,
    target: Target,
    members: &[PathBuf],
) -> Result<Sources, BuildError> {
    rules_and_sources(
        package,
        Planning::Describe,
        target_dir,
        host,
        target,
        members,
    )
    .map(|(_, sources)| sources)
}

/// `package`'s rules and its dependencies', a module interface its own
/// rules make refused, and its sources accepted with what they make: the
/// part every path shares. `None` for the rules where `Describe` left out
/// rules that cannot be planned.
fn rules_and_sources<'p>(
    package: &'p ResolvedPackage,
    planning: Planning<'_>,
    target_dir: &cuno_manifest::OutputDir,
    host: HostOs,
    target: Target,
    members: &[PathBuf],
) -> Result<(Option<PackageRules<'p>>, Sources), BuildError> {
    let (root, manifest) = (package.root(), &package.manifest);
    let planned = crate::rules::planned(
        package,
        target_dir,
        planning.profile(),
        host,
        target,
        planning.programs(),
        members,
    );
    let rules = match planning {
        Planning::Build { .. } | Planning::Editors => Some(planned?),
        Planning::Describe => planned.ok(),
    };
    let steps = rules.as_ref().map_or(&[][..], |rules| &rules.steps[..]);
    if let Some(path) = crate::rules::generated_module_interface(steps) {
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
        crate::rules::generated_sources(steps),
    )?;
    Ok((rules, sources))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A build is planned with its own profile and finds a rule's program;
    /// compile_commands.json is described with the dev profile, a rule's
    /// program taken as written (`docs/en/specs/build.md`, "Output").
    ///
    /// Mutations, each failing this test:
    /// - give `Editors` or `Describe` `Profile::RELEASE`
    /// - give `Build` `Profile::DEV`, or `Programs::Written`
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
        assert_eq!(Planning::Describe.profile(), Profile::DEV);
        assert!(matches!(Planning::Describe.programs(), Programs::Written));
    }
}
