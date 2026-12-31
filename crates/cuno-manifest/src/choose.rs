//! Finding the project a command runs in, and choosing what it acts on:
//! the members of a workspace (`-p`, the member it runs in, or every
//! member) and the profile (`--release`, `--profile`). Every command that
//! needs a project or chooses members asks here, so the rules and their
//! errors are written once (`docs/en/specs/manifest.md`, "Locating the
//! workspace and choosing targets"; `docs/en/specs/build.md`, "Profiles").

use std::fmt;
use std::path::{Path, PathBuf};

use cuno_core::{CunoError, ExitClass, HostOs};

use crate::{ConfigError, Profile, ResolvedPackage, Settings};

/// Why a command could not find its project or choose what to act on.
#[derive(Debug)]
pub enum ChoiceError {
    /// Run outside a project.
    NoProject {
        /// Where it was run.
        cwd: PathBuf,
    },
    /// `--profile` names a profile a package built does not have.
    UnknownProfile {
        /// The name given.
        name: String,
        /// The member without it, in a workspace.
        package: Option<String>,
        /// The profiles that member has, as the help lists them.
        names: String,
    },
    /// `-p` outside a workspace.
    PackageOutsideWorkspace,
    /// A workspace with no members, built from its root.
    NoMembers {
        /// The workspace's root.
        root: PathBuf,
    },
    /// `-p` naming a package that is not a member.
    NotAMember {
        /// The name given.
        name: String,
        /// The workspace's root.
        root: PathBuf,
        /// Its members' names.
        members: Vec<String>,
    },
    /// Run at a workspace's root, which holds no package.
    WorkspaceRoot {
        /// The workspace's root.
        root: PathBuf,
    },
}

impl fmt::Display for ChoiceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ChoiceError::NoProject { cwd } => write!(
                f,
                "could not find Cuno.toml in {} or any parent directory",
                cwd.display()
            ),
            ChoiceError::UnknownProfile {
                name,
                package: None,
                ..
            } => write!(f, "no profile named `{name}`"),
            ChoiceError::UnknownProfile {
                name,
                package: Some(package),
                ..
            } => write!(f, "no profile named `{name}` in `{package}`"),
            ChoiceError::PackageOutsideWorkspace => {
                f.write_str("-p picks members of a workspace, and this project is in none")
            }
            ChoiceError::NoMembers { root } => write!(
                f,
                "the workspace at {} has no members to build",
                root.display()
            ),
            ChoiceError::NotAMember { name, root, .. } => write!(
                f,
                "`{name}` is not a member of the workspace at {}",
                root.display()
            ),
            ChoiceError::WorkspaceRoot { root } => write!(
                f,
                "{} is a workspace's root, which holds no package of its own",
                root.display()
            ),
        }
    }
}

impl std::error::Error for ChoiceError {}

impl CunoError for ChoiceError {
    fn exit_class(&self) -> ExitClass {
        match self {
            ChoiceError::NoProject { .. }
            | ChoiceError::UnknownProfile { .. }
            | ChoiceError::WorkspaceRoot { .. }
            | ChoiceError::NotAMember { .. }
            | ChoiceError::NoMembers { .. } => ExitClass::Setup,
            ChoiceError::PackageOutsideWorkspace => ExitClass::Usage,
        }
    }

    fn help(&self) -> Option<String> {
        match self {
            ChoiceError::NoProject { .. } => {
                Some("run it in a directory that holds a Cuno.toml, or below one".to_owned())
            }
            ChoiceError::UnknownProfile { names, .. } => Some(format!("use {names}")),
            ChoiceError::WorkspaceRoot { .. } => {
                Some("run it in the directory of the member to build".to_owned())
            }
            ChoiceError::PackageOutsideWorkspace => Some("remove -p".to_owned()),
            ChoiceError::NoMembers { .. } => {
                Some("list the packages' directories in `members`".to_owned())
            }
            ChoiceError::NotAMember { members, .. } => {
                Some(format!("its members are {}", members.join(", ")))
            }
        }
    }
}

/// The settings of a command that acts on one package: add, remove,
/// update, fetch, vendor and tree. Outside a project, the missing project
/// is the error, whatever the settings contain, so every such command
/// reports the same error there (`docs/en/specs/commands.md`, "`cuno
/// build` / `cuno check`"). A workspace's root, which holds no package, is
/// refused.
pub fn in_project(
    resolved: Result<Settings, ConfigError>,
    cwd: &Path,
    host: HostOs,
) -> Result<Settings, Box<dyn CunoError>> {
    // Found as `resolve` finds it: by how this host's file systems compare
    // names (`docs/en/specs/manifest.md`, "File layout").
    match crate::find_project(cwd, host.name_case()) {
        Ok(Some(_)) => {
            let settings = resolved.map_err(|e| Box::new(e) as Box<dyn CunoError>)?;
            // A workspace's root holds no package for these commands to
            // act on.
            if settings.project.is_none()
                && let Some(workspace) = &settings.workspace
            {
                return Err(Box::new(ChoiceError::WorkspaceRoot {
                    root: workspace.root.clone(),
                }));
            }
            Ok(settings)
        }
        Ok(None) => Err(Box::new(ChoiceError::NoProject {
            cwd: cwd.to_owned(),
        })),
        Err(error) => Err(Box::new(error)),
    }
}

/// The settings of a command that acts on a project or on a workspace's
/// members (build, check, run, test, bench, clean, fmt, lint, metadata and
/// the ide commands): like [`in_project`], but a workspace root, which holds
/// no package, is accepted too; there the command acts on every member (`docs/en/specs/manifest.md`, "Locating the
/// workspace and choosing targets").
pub fn in_project_or_workspace(
    resolved: Result<Settings, ConfigError>,
    cwd: &Path,
    host: HostOs,
) -> Result<Settings, Box<dyn CunoError>> {
    // Found as `resolve` finds it: by how this host's file systems compare
    // names (`docs/en/specs/manifest.md`, "File layout").
    match crate::find_project(cwd, host.name_case()) {
        Ok(Some(_)) => resolved.map_err(|e| Box::new(e) as Box<dyn CunoError>),
        Ok(None) => Err(Box::new(ChoiceError::NoProject {
            cwd: cwd.to_owned(),
        })),
        Err(error) => Err(Box::new(error)),
    }
}

/// The packages a build command acts on, resolved: outside a workspace, the
/// project. In a workspace, the members `-p` names, or the member the
/// command ran in, or every member at the root
/// (`docs/en/specs/manifest.md`, "Locating the workspace and choosing
/// targets").
pub fn chosen<'s>(
    settings: &'s Settings,
    packages: &[String],
) -> Result<Vec<&'s ResolvedPackage>, Box<dyn CunoError>> {
    let Some(workspace) = &settings.workspace else {
        if !packages.is_empty() {
            return Err(Box::new(ChoiceError::PackageOutsideWorkspace));
        }
        let project = settings
            .project
            .as_ref()
            .expect("in_project found the project the settings were read from");
        return Ok(vec![project]);
    };
    acted_on(
        workspace,
        &settings.members,
        settings.project.as_ref(),
        packages,
    )
    .map_err(|e| Box::new(e) as Box<dyn CunoError>)
}

/// The members of `workspace` a command acts on, out of the resolved
/// `members`: those `packages` (`-p`) names, else `project`'s member when
/// the command ran inside one, else every member
/// (`docs/en/specs/manifest.md`, "Locating the workspace and choosing
/// targets"). The same rule decides what is built and what is fetched for
/// it ("What is shared").
pub fn acted_on<'m>(
    workspace: &crate::Workspace,
    members: &'m [ResolvedPackage],
    project: Option<&'m ResolvedPackage>,
    packages: &[String],
) -> Result<Vec<&'m ResolvedPackage>, ChoiceError> {
    let member = |name: &str| members.iter().find(|m| m.manifest.package.name == name);
    if !packages.is_empty() {
        let mut chosen = Vec::new();
        for name in packages {
            let Some(found) = member(name) else {
                return Err(ChoiceError::NotAMember {
                    name: name.clone(),
                    root: workspace.root.clone(),
                    members: workspace.members.iter().map(|m| m.name.clone()).collect(),
                });
            };
            if !chosen
                .iter()
                .any(|c: &&ResolvedPackage| std::ptr::eq(*c, found))
            {
                chosen.push(found);
            }
        }
        return Ok(chosen);
    }
    Ok(match project {
        Some(project) => vec![member(&project.manifest.package.name).unwrap_or(project)],
        None => members.iter().collect(),
    })
}

/// [`chosen`], refusing a workspace with no members: at its root there is
/// nothing to act on (`docs/en/specs/manifest.md`, "Root and members").
pub fn chosen_members<'s>(
    settings: &'s Settings,
    packages: &[String],
) -> Result<Vec<&'s ResolvedPackage>, Box<dyn CunoError>> {
    let chosen = chosen(settings, packages)?;
    if chosen.is_empty() {
        let root = settings.workspace.as_ref().map(|w| w.root.clone());
        return Err(Box::new(ChoiceError::NoMembers {
            root: root.expect("only a workspace's root has no package to build"),
        }));
    }
    Ok(chosen)
}

/// The profile `--release` or `--profile` names, `dev` by default. Each
/// package built is checked for it ([`require_profile`]) once the settings are
/// read (`build.md`, "Profiles").
pub fn profile_named(release: bool, name: Option<&str>) -> Profile {
    match (release, name) {
        (true, _) => Profile::RELEASE,
        (false, None) => Profile::DEV,
        (false, Some(name)) => Profile::named(name),
    }
}

/// Checks that each of `packages` has `profile`; a workspace member that
/// does not is named, as each member defines its own profiles (`build.md`,
/// "Profiles").
pub fn require_profile(
    profile: Profile,
    packages: &[&ResolvedPackage],
    workspace: bool,
) -> Result<(), Box<dyn CunoError>> {
    match packages.iter().find(|p| !p.manifest.has_profile(profile)) {
        None => Ok(()),
        Some(package) => Err(unknown_profile(
            profile,
            workspace.then(|| package.manifest.package.name.clone()),
            &[package],
        )),
    }
}

/// The error for `--profile` naming `profile`. With `package`, it is the
/// workspace member being built that lacks it; without, no package of the
/// project has it. The help lists the profiles of `having`: that member for
/// a build, every package for `cuno clean`.
pub fn unknown_profile(
    profile: Profile,
    package: Option<String>,
    having: &[&ResolvedPackage],
) -> Box<dyn CunoError> {
    let mut names: Vec<&str> = Profile::BUILT_IN.iter().map(|p| p.as_str()).collect();
    for package in having {
        for custom in package.manifest.profiles.keys() {
            if !names.contains(&custom.as_str()) {
                names.push(custom.as_str());
            }
        }
    }
    let names = match names.split_last() {
        Some((last, [])) => (*last).to_owned(),
        Some((last, rest)) => format!("{} or {last}", rest.join(", ")),
        None => String::new(),
    };
    Box::new(ChoiceError::UnknownProfile {
        name: profile.as_str().to_owned(),
        package,
        names,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A command acts on the members `-p` names, else on the member it ran
    /// in, else on every member; what it fetches follows the same rule
    /// (`docs/en/specs/manifest.md`, "Locating the workspace and choosing
    /// targets", "What is shared").
    ///
    /// Mutation: act on every member whatever `-p` or the directory says;
    /// this test fails.
    #[test]
    fn a_command_acts_on_the_members_chosen() {
        let package = |name: &str| {
            let text = format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\n");
            let root = Path::new("w").join(name);
            let manifest = crate::parse_manifest(&text, Path::new("Cuno.toml"), &root)
                .unwrap()
                .value;
            ResolvedPackage::new(root, manifest)
        };
        let members = vec![package("game"), package("editor")];
        let workspace = crate::Workspace {
            root: "w".into(),
            members: (members.iter())
                .map(|m| crate::Member {
                    name: m.manifest.package.name.clone(),
                    root: m.root().to_owned(),
                })
                .collect(),
            inherited: crate::Inherited::default(),
        };
        let names = |chosen: Vec<&ResolvedPackage>| -> Vec<String> {
            chosen
                .iter()
                .map(|m| m.manifest.package.name.clone())
                .collect()
        };
        let at_root = acted_on(&workspace, &members, None, &[]).unwrap();
        assert_eq!(names(at_root), ["game", "editor"]);
        let named = acted_on(&workspace, &members, None, &["editor".to_owned()]).unwrap();
        assert_eq!(names(named), ["editor"]);
        let inside = package("game");
        let within = acted_on(&workspace, &members, Some(&inside), &[]).unwrap();
        assert_eq!(names(within), ["game"]);
        assert!(acted_on(&workspace, &members, None, &["nope".to_owned()]).is_err());
    }

    /// `--release` selects `release`, no option selects `dev`, and
    /// `--profile` selects the profile it names. Each package built must
    /// have it; a workspace member that does not is named, and the help
    /// lists the profiles that package has (`build.md`, "Profiles").
    ///
    /// Mutations:
    /// - let `--release` lose to `--profile`
    /// - accept a profile a package does not define
    /// - name the member outside a workspace
    /// - leave a custom profile out of the help, or list a built-in one
    ///   twice
    ///
    /// Each makes this test fail.
    #[test]
    fn a_profile_is_one_each_package_built_has() {
        let package = |name: &str, profiles: &str| {
            let text = format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\n{profiles}");
            let root = Path::new("w").join(name);
            let manifest = crate::parse_manifest(&text, Path::new("Cuno.toml"), &root)
                .unwrap()
                .value;
            ResolvedPackage::new(root, manifest)
        };
        assert_eq!(profile_named(false, None), Profile::DEV);
        assert_eq!(profile_named(true, None), Profile::RELEASE);
        assert_eq!(profile_named(true, Some("dev")), Profile::RELEASE);
        assert_eq!(profile_named(false, Some("release")), Profile::RELEASE);
        assert_eq!(
            profile_named(false, Some("profiling")).as_str(),
            "profiling"
        );

        let game = package(
            "game",
            "[profile.release]\nlto = true\n[profile.profiling]\ninherits = \"release\"\n",
        );
        let editor = package("editor", "");
        let profiling = Profile::named("profiling");
        assert!(require_profile(profiling, &[&game], false).is_ok());
        for profile in Profile::BUILT_IN {
            assert!(require_profile(profile, &[&game, &editor], true).is_ok());
        }
        let refused = require_profile(profiling, &[&game, &editor], true).unwrap_err();
        assert_eq!(
            refused.to_string(),
            "no profile named `profiling` in `editor`"
        );
        assert_eq!(refused.help().as_deref(), Some("use dev or release"));
        let refused = require_profile(Profile::named("bench"), &[&game], false).unwrap_err();
        assert_eq!(refused.to_string(), "no profile named `bench`");
        assert_eq!(
            refused.help().as_deref(),
            Some("use dev, release or profiling")
        );
        assert_eq!(refused.exit_class(), ExitClass::Setup);
    }
}
