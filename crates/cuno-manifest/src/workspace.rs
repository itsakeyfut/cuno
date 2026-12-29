//! A workspace: several packages under one root `Cuno.toml` that holds
//! `[workspace]` and no package, sharing its output directory, its
//! `Cuno.lock` and its `.cuno/config.toml` (`docs/en/specs/manifest.md`,
//! "Workspaces (`[workspace]`)").

use std::path::{Path, PathBuf};

use cuno_core::{NameCase, paths};
use serde::Deserialize;

use crate::manifest::{
    BaseFiles, Inherited, RawBase, RawBuild, RawFmt, RawLint, RawProfile, RawToolchain,
    RawWorkspacePackage, parse_alone, parse_member, read_inherited,
};
use crate::read::Doc;
use crate::{
    ConfigError, Loaded, MANIFEST, Manifest, ManifestIn, Project, manifest_in, resolve_path,
    shown_path, wrong_case,
};

/// A workspace, as its root's `Cuno.toml` lists it.
#[derive(Clone, Debug, PartialEq)]
pub struct Workspace {
    /// The directory holding its `Cuno.toml`.
    pub root: PathBuf,
    /// Its members, in the order `members` lists them.
    pub members: Vec<Member>,
    /// What its root gives every member (`docs/en/specs/manifest.md`,
    /// "Inherited settings").
    pub inherited: Inherited,
}

/// One member of a workspace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    /// Its `[package] name`.
    pub name: String,
    /// The directory holding its `Cuno.toml`.
    pub root: PathBuf,
}

impl Workspace {
    /// The workspace's `Cuno.toml`.
    pub fn manifest(&self) -> PathBuf {
        self.root.join(MANIFEST)
    }

    /// The workspace's `.cuno/config.toml`, the only one its members read.
    pub fn config(&self) -> PathBuf {
        self.root.join(".cuno").join("config.toml")
    }
}

/// `path` as messages show it from `cwd`: `.` for `cwd` itself, for which
/// `shown_path` returns an empty path.
fn shown(path: &Path, cwd: &Path) -> String {
    let shown = shown_path(path, cwd);
    if shown.as_os_str().is_empty() {
        ".".to_owned()
    } else {
        shown.display().to_string()
    }
}

/// A `Cuno.toml` as far as a workspace is concerned.
#[derive(Deserialize)]
struct RawFile {
    base: Option<RawBase>,
    package: Option<toml::Value>,
    workspace: Option<RawWorkspace>,
    /// Refused at a workspace's root, which builds nothing of its own.
    profile: Option<toml::Value>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
#[serde(expecting = "a table")]
struct RawWorkspace {
    members: Option<Vec<String>>,
    exclude: Option<Vec<String>>,
    package: Option<RawWorkspacePackage>,
    dependencies: Option<std::collections::BTreeMap<String, toml::Value>>,
    build: Option<RawBuild>,
    toolchain: Option<RawToolchain>,
    fmt: Option<RawFmt>,
    lint: Option<RawLint>,
    profile: Option<std::collections::BTreeMap<String, RawProfile>>,
}

/// The keys `[workspace]` takes, for `table_keys`.
pub(crate) fn workspace_keys() -> Vec<&'static str> {
    crate::read::fields_of::<RawWorkspace>()
}

/// What a workspace root lists, before its members are read.
struct Listed {
    root: PathBuf,
    /// Each member's directory, with where `members` names it.
    members: Vec<(PathBuf, String)>,
    exclude: Vec<PathBuf>,
    inherited: Inherited,
}

/// Reads `dir`'s `Cuno.toml` as a workspace root, along with every member;
/// `None` when it holds no `[workspace]`. `cwd` decides how files are shown.
/// The keys of `[workspace]` this release does not read are warned about
/// as unknown, as any unknown key is.
pub fn read_workspace(
    dir: &Path,
    cwd: &Path,
    case: NameCase,
    bases: &dyn BaseFiles,
) -> Result<Option<Loaded<Workspace>>, ConfigError> {
    let file = dir.join(MANIFEST);
    let text = std::fs::read_to_string(&file).map_err(|e| ConfigError {
        message: format!("cannot read {}: {e}", file.display()),
        location: None,
        help: None,
        quoted: Vec::new(),
    })?;
    let shown = shown_path(&file, cwd);
    let Some((listed, warnings)) = listed(&text, &shown, dir, case, Some(bases))? else {
        return Ok(None);
    };
    let mut members: Vec<Member> = Vec::new();
    for (member, at) in &listed.members {
        let error = |why: &str| ConfigError {
            message: format!(
                "`members` in {} names {}, {why}",
                shown.display(),
                self::shown(member, cwd)
            ),
            location: None,
            help: Some(format!("correct `{at}`, or remove it")),
            quoted: Vec::new(),
        };
        let manifest = match manifest_in(member, case) {
            ManifestIn::Found(manifest) => manifest,
            ManifestIn::WrongCase(file) => return Err(wrong_case(&file)),
            ManifestIn::None => return Err(error("which has no Cuno.toml")),
        };
        let text = std::fs::read_to_string(&manifest).map_err(|e| ConfigError {
            message: format!("cannot read {}: {e}", manifest.display()),
            location: None,
            help: None,
            quoted: Vec::new(),
        })?;
        if listed_in(&text, &shown_path(&manifest, cwd), member, case)?.is_some() {
            return Err(error("which is a workspace, not a package"));
        }
        let package = parse_member(
            &text,
            &shown_path(&manifest, cwd),
            member,
            &listed.inherited,
            bases,
        )?
        .value;
        let name = package.package.name;
        if let Some(other) = members.iter().find(|m| m.name == name) {
            return Err(ConfigError {
                message: format!(
                    "two members of the workspace at {} are named `{name}`: {} and {}",
                    self::shown(dir, cwd),
                    self::shown(&other.root, cwd),
                    self::shown(member, cwd)
                ),
                location: None,
                help: Some("give each member its own `[package] name`".to_owned()),
                quoted: Vec::new(),
            });
        }
        members.push(Member {
            name,
            root: member.clone(),
        });
    }
    Ok(Some(Loaded {
        value: Workspace {
            root: listed.root,
            members,
            inherited: listed.inherited,
        },
        warnings,
    }))
}

/// The workspace `project_root`'s package belongs to: the nearest
/// directory above it whose `Cuno.toml` holds `[workspace]` and lists it in
/// `members`. `None` when no workspace is above it, or the nearest one
/// lists it in `exclude`. One that lists it in neither is an error: the
/// package would otherwise build silently without the workspace's settings
/// (`docs/en/specs/manifest.md`, "Locating the workspace and choosing
/// targets").
pub fn find_workspace(
    project_root: &Path,
    cwd: &Path,
    case: NameCase,
    bases: &dyn BaseFiles,
) -> Result<Option<Loaded<Workspace>>, ConfigError> {
    around(project_root, cwd, case, true, bases)
}

/// The workspace `package_root`'s package is a member of, for a package
/// read as a dependency: `None` when it is in none, excluded or not listed,
/// since a dependency is not what a command acts on
/// (`docs/en/specs/manifest.md`, "Inherited settings").
pub fn member_of(
    package_root: &Path,
    cwd: &Path,
    case: NameCase,
    bases: &dyn BaseFiles,
) -> Result<Option<Workspace>, ConfigError> {
    Ok(around(package_root, cwd, case, false, bases)?.map(|w| w.value))
}

/// The nearest workspace above `project_root` listing it as a member; one
/// that lists it in neither `members` nor `exclude` is an error when
/// `unlisted_refused`, else no workspace.
fn around(
    project_root: &Path,
    cwd: &Path,
    case: NameCase,
    unlisted_refused: bool,
    bases: &dyn BaseFiles,
) -> Result<Option<Loaded<Workspace>>, ConfigError> {
    for dir in project_root.ancestors().skip(1) {
        match manifest_in(dir, case) {
            ManifestIn::Found(file) => {
                let text = std::fs::read_to_string(&file).map_err(|e| ConfigError {
                    message: format!("cannot read {}: {e}", file.display()),
                    location: None,
                    help: None,
                    quoted: Vec::new(),
                })?;
                let shown = shown_path(&file, cwd);
                let Some((listed, _)) = listed(&text, &shown, dir, case, None)? else {
                    // A package's `Cuno.toml`, not a workspace's: a package
                    // may sit inside another.
                    continue;
                };
                if listed
                    .exclude
                    .iter()
                    .any(|d| paths::within(project_root, d, case))
                {
                    return Ok(None);
                }
                if listed
                    .members
                    .iter()
                    .any(|(m, _)| paths::same(m, project_root, case))
                {
                    return read_workspace(dir, cwd, case, bases);
                }
                if !unlisted_refused {
                    return Ok(None);
                }
                return Err(ConfigError {
                    message: format!(
                        "{} is inside the workspace at {}, but neither its `members` nor its `exclude` names it",
                        self::shown(project_root, cwd),
                        self::shown(dir, cwd)
                    ),
                    location: None,
                    help: Some(format!(
                        "add it to `members` or `exclude` in {}",
                        shown.display()
                    )),
                    quoted: Vec::new(),
                });
            }
            ManifestIn::WrongCase(file) => return Err(wrong_case(&file)),
            ManifestIn::None => {}
        }
    }
    Ok(None)
}

/// Reads `project`'s `Cuno.toml`, applying what `workspace` gives it when
/// the project is one of its members, recognised by its directory
/// (`docs/en/specs/manifest.md`, "Inherited settings"). Every package cuno
/// reads is read here, so no package can be read without checking which
/// workspace it is in. `cwd` decides how
/// the file is shown in messages.
pub fn load_package(
    project: &Project,
    workspace: Option<&Workspace>,
    case: NameCase,
    cwd: &Path,
    bases: &dyn BaseFiles,
) -> Result<Loaded<Manifest>, ConfigError> {
    let path = project.manifest();
    let text = std::fs::read_to_string(&path).map_err(|e| ConfigError {
        message: format!("cannot read {}: {e}", path.display()),
        location: None,
        help: None,
        quoted: Vec::new(),
    })?;
    parse_package(
        &text,
        &shown_path(&path, cwd),
        project,
        workspace,
        case,
        bases,
    )
}

/// Reads `member`'s `Cuno.toml` with what `workspace` gives it. A
/// misspelling is refused, as the member is the user's to fix; the other
/// warnings are returned for the caller to show (`docs/en/specs/manifest.md`,
/// "Unknown keys"). Every command that reads a workspace's members reads
/// them here, so each refuses the same file.
pub fn load_member(
    member: &Member,
    workspace: &Workspace,
    case: NameCase,
    cwd: &Path,
    bases: &dyn BaseFiles,
) -> Result<Loaded<Manifest>, ConfigError> {
    let project = Project {
        root: member.root.clone(),
    };
    let loaded = load_package(&project, Some(workspace), case, cwd, bases)?;
    crate::refuse_misspelt(&loaded.warnings)?;
    Ok(loaded)
}

/// Reads `text` as `project`'s `Cuno.toml`, which messages call `file`, as
/// [`load_package`] reads the file.
pub fn parse_package(
    text: &str,
    file: &Path,
    project: &Project,
    workspace: Option<&Workspace>,
    case: NameCase,
    bases: &dyn BaseFiles,
) -> Result<Loaded<Manifest>, ConfigError> {
    let member =
        workspace.filter(|w| (w.members.iter()).any(|m| paths::same(&m.root, &project.root, case)));
    match member {
        Some(workspace) => parse_member(text, file, &project.root, &workspace.inherited, bases),
        None => parse_alone(text, file, &project.root, bases),
    }
}

/// Reads `text`, the `Cuno.toml` in `root` that messages call `file`, as a
/// workspace root: its members and exclusions, with warnings for its
/// unknown keys. `None` when it holds no `[workspace]`.
fn listed(
    text: &str,
    file: &Path,
    root: &Path,
    case: NameCase,
    bases: Option<&dyn BaseFiles>,
) -> Result<Option<(Listed, Vec<crate::ConfigWarning>)>, ConfigError> {
    let doc = Doc::parse(text, file)?;
    let (raw, unknown): (RawFile, Vec<String>) = doc.deserialize()?;
    let Some(workspace) = raw.workspace else {
        return Ok(None);
    };
    if raw.package.is_some() {
        return Err(doc.error(
            "workspace",
            format!("{} has both `[package]` and `[workspace]`", file.display()),
            Some(
                "a workspace root holds no package: move the package into a directory and list it in `members`"
                    .to_owned(),
            ),
        ));
    }
    let dirs = |key: &str, written: Option<Vec<String>>| {
        let mut dirs = Vec::new();
        for (i, entry) in written.unwrap_or_default().into_iter().enumerate() {
            let at = format!("workspace.{key}.{i}");
            let refused = |why: &str| {
                doc.error(
                    &at,
                    format!("`{key}` in {} names `{entry}`, {why}", file.display()),
                    Some("write a path relative to the workspace's root, inside it".to_owned()),
                )
            };
            let Some(dir) = resolve_path(Path::new(&entry), root)
                .ok()
                .map(|p| paths::lexical(&p))
                .filter(|_| !entry.is_empty())
            else {
                return Err(refused("which is not a path inside the workspace"));
            };
            // Compared as the file system names them: a link to a
            // directory elsewhere is outside (`cuno_core::paths`).
            if paths::same(&dir, root, case) {
                return Err(refused("which is the workspace's root"));
            }
            if !paths::within(&dir, root, case) {
                return Err(refused("which is outside the workspace"));
            }
            if dirs
                .iter()
                .any(|(d, _): &(PathBuf, String)| paths::same(d, &dir, case))
            {
                return Err(refused("which it names before already"));
            }
            dirs.push((dir, at));
        }
        Ok(dirs)
    };
    // A profile shared by every member is written as `[workspace.profile]`;
    // a `[profile]` here would apply to no package
    // (`docs/en/specs/manifest.md`, "Inherited settings").
    if raw.profile.is_some() {
        return Err(doc.error(
            "profile",
            "`profile` cannot be written at a workspace's root".to_owned(),
            Some(
                "write [workspace.profile.<name>] for every member, or [profile.<name>] in a member"
                    .to_owned(),
            ),
        ));
    }
    let members = dirs("members", workspace.members)?;
    let exclude = dirs("exclude", workspace.exclude)?
        .into_iter()
        .map(|(d, _)| d)
        .collect();
    // The rest of `[workspace]`, and anything beside it, is unknown in this
    // release, and warned about as any unknown key is.
    let (inherited, warnings) = read_inherited(
        &doc,
        root,
        bases,
        unknown,
        raw.base,
        workspace.package,
        workspace.dependencies,
        workspace.build,
        workspace.toolchain,
        workspace.fmt,
        workspace.lint,
        workspace.profile,
    )?;
    Ok(Some((
        Listed {
            root: root.to_owned(),
            members,
            exclude,
            inherited,
        },
        warnings,
    )))
}

/// Whether `text`, a `Cuno.toml` in `root` that messages call `file`, holds
/// `[workspace]`.
fn listed_in(
    text: &str,
    file: &Path,
    root: &Path,
    case: NameCase,
) -> Result<Option<()>, ConfigError> {
    Ok(listed(text, file, root, case, None)?.map(|_| ()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Profile, ProfileTable};

    /// A directory tree of `files`, each a path and its text.
    fn tree(files: &[(&str, &str)]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for (path, text) in files {
            let path = dir.path().join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        dir
    }

    fn package(name: &str) -> String {
        format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\n")
    }

    const ROOT: &str = "[workspace]\nmembers = [\"engine\", \"game\"]\nexclude = [\"tools\"]\n";

    fn find(root: &Path, from: &str) -> Result<Option<Workspace>, ConfigError> {
        find_workspace(&root.join(from), root, NameCase::host(), &crate::NoBases)
            .map(|w| w.map(|w| w.value))
    }

    /// A member finds its workspace, which lists every member by its
    /// package name in `members`' order; an excluded package and one with
    /// no workspace above find none (`manifest.md`, "Locating the
    /// workspace and choosing targets").
    ///
    /// Mutation: find no workspace for a member, treat an excluded package
    /// as a member, or list the members out of order; this test fails.
    #[test]
    fn a_member_finds_its_workspace() {
        let dir = tree(&[
            ("Cuno.toml", ROOT),
            ("engine/Cuno.toml", &package("engine")),
            ("game/Cuno.toml", &package("game")),
            ("tools/Cuno.toml", &package("tools")),
        ]);
        let root = dir.path();
        let workspace = find(root, "game").unwrap().unwrap();
        assert_eq!(workspace.root, root);
        let names: Vec<&str> = workspace.members.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(names, ["engine", "game"]);
        assert_eq!(find(root, "tools").unwrap(), None);
        let alone = tree(&[("lib/Cuno.toml", &package("lib"))]);
        assert_eq!(find(alone.path(), "lib").unwrap(), None);
    }

    /// Each refusal the spec lists is an error naming what to correct: a
    /// root that is also a package, a member with no `Cuno.toml`, a member
    /// outside the root, two members of one name, and a package inside the
    /// workspace that is neither a member nor excluded (`manifest.md`,
    /// "Root and members").
    ///
    /// Mutation: accept any of these; this test fails.
    #[test]
    fn what_a_workspace_refuses() {
        let message = |files: &[(&str, &str)], from: &str| {
            let dir = tree(files);
            let error = match from {
                "" => read_workspace(dir.path(), dir.path(), NameCase::host(), &crate::NoBases)
                    .map(|_| ()),
                from => find(dir.path(), from).map(|_| ()),
            };
            error.unwrap_err().message
        };
        let both = format!("{ROOT}{}", package("root"));
        assert!(
            message(&[("Cuno.toml", &both)], "").contains("has both `[package]` and `[workspace]`")
        );
        assert!(
            message(
                &[("Cuno.toml", ROOT), ("game/Cuno.toml", &package("game"))],
                ""
            )
            .contains("which has no Cuno.toml")
        );
        for (members, why) in [
            ("\"../out\"", "which is outside the workspace"),
            ("\".\"", "which is the workspace's root"),
            ("\"\"", "which is not a path inside the workspace"),
            ("\"game\", \"./game\"", "which it names before already"),
        ] {
            let root = format!("[workspace]\nmembers = [{members}]\n");
            let game = package("game");
            let files = [("Cuno.toml", &root[..]), ("game/Cuno.toml", &game[..])];
            assert!(message(&files, "").contains(why), "{members}");
        }
        // `exclude` is held to the same rule.
        let excluded = [("Cuno.toml", "[workspace]\nexclude = [\"../out\"]\n")];
        assert!(message(&excluded, "").contains("`exclude`"));
        // A member that is itself a workspace.
        let nested = [
            ("Cuno.toml", "[workspace]\nmembers = [\"inner\"]\n"),
            ("inner/Cuno.toml", "[workspace]\nmembers = []\n"),
        ];
        assert!(message(&nested, "").contains("which is a workspace, not a package"));
        let twice = [
            ("Cuno.toml", ROOT),
            ("engine/Cuno.toml", &package("game")[..]),
            ("game/Cuno.toml", &package("game")[..]),
        ];
        assert!(message(&twice, "").contains("are named `game`"));
        let stray = [
            ("Cuno.toml", ROOT),
            ("engine/Cuno.toml", &package("engine")[..]),
            ("game/Cuno.toml", &package("game")[..]),
            ("stray/Cuno.toml", &package("stray")[..]),
        ];
        assert!(
            message(&stray, "stray").contains("neither its `members` nor its `exclude` names it")
        );
    }

    /// A path in a message is never empty: the directory a command runs in
    /// is shown as `.` (`commands.md`, "Format").
    ///
    /// Mutation: show the package's own directory as `shown_path` gives it;
    /// this test fails.
    #[test]
    fn a_message_names_the_directory_it_runs_in_as_dot() {
        let dir = tree(&[
            ("Cuno.toml", ROOT),
            ("engine/Cuno.toml", &package("engine")),
            ("game/Cuno.toml", &package("game")),
            ("stray/Cuno.toml", &package("stray")),
        ]);
        let stray = dir.path().join("stray");
        let error = find_workspace(&stray, &stray, NameCase::host(), &crate::NoBases).unwrap_err();
        assert!(
            error.message.starts_with(". is inside the workspace at "),
            "{}",
            error.message
        );
    }

    /// The walk up from a package passes a package it sits in, and an
    /// excluded directory covers what is below it (`manifest.md`,
    /// "Locating the workspace and choosing targets").
    ///
    /// Mutation: stop at the first package above, or exclude only the
    /// directory named itself; this test fails.
    #[test]
    fn the_walk_passes_packages_and_exclusion_covers_below() {
        let dir = tree(&[
            (
                "Cuno.toml",
                "[workspace]\nmembers = [\"game\"]\nexclude = [\"tools\"]\n",
            ),
            ("game/Cuno.toml", &package("game")),
            ("tools/gen/Cuno.toml", &package("gen")),
            ("outer/Cuno.toml", &package("outer")),
            ("outer/inner/Cuno.toml", &package("inner")),
        ]);
        let root = dir.path();
        assert_eq!(find(root, "tools/gen").unwrap(), None);
        // `inner` sits in the package `outer`, both inside the workspace and
        // named by neither list: the walk reaches the workspace.
        assert!(find(root, "outer/inner").is_err());
    }

    /// What the root's tables give a member, read from its directory:
    /// build layers in the documented order, `[workspace.build]` first and
    /// `[workspace.build.<compiler>]` before the member's flags; a path
    /// from the root; the compiler and its version a member does not set;
    /// fmt and lint values a member does not write, lists followed by its
    /// own, `exclude` kept apart with the root. An excluded package gets
    /// none of it (`manifest.md`, "Inherited settings").
    ///
    /// Mutations:
    /// - leave the workspace's layer out
    /// - put it above the member's
    /// - resolve its paths from the member
    /// - override a member's value with the workspace's
    /// - replace a list
    ///
    /// Each makes this test fail.
    #[test]
    fn a_member_inherits_the_workspace_s_tables() {
        use crate::{CompilerName, Os, Profile};
        let dir = tree(&[
            (
                "Cuno.toml",
                "[workspace]\nmembers = [\"engine\", \"game\"]\nexclude = [\"tools\"]\n\
                 [workspace.build]\ndefines = [\"W\"]\ninclude-dirs = [\"inc\"]\nwarnings = \"pedantic\"\nwarnings-as-errors = true\n\
                 [workspace.build.clang]\nflags = [\"-fw\"]\n\
                 [workspace.toolchain]\ncompiler = \"clang\"\n[workspace.toolchain.version]\nclang = \">=17\"\n\
                 [workspace.fmt]\nindent-width = 2\ncolumn-limit = 80\nexclude = [\"engine/gen/**\"]\n\
                 [workspace.lint]\npreset = \"none\"\ndeny = [\"bugprone-*\"]\n",
            ),
            (
                "engine/Cuno.toml",
                "[package]\nname = \"engine\"\nversion = \"0.1.0\"\n\
                 [build]\ndefines = [\"B\"]\nwarnings = \"default\"\n[build.clang]\nflags = [\"-fm\"]\n\
                 [platform.windows.build]\ndefines = [\"P\"]\n[profile.release.build]\ndefines = [\"R\"]\n\
                 [toolchain]\ncompiler = \"msvc\"\n\
                 [fmt]\nindent-width = 3\n[lint]\ndeny = [\"cert-*\"]\n",
            ),
            ("game/Cuno.toml", &package("game")),
            ("tools/Cuno.toml", &package("tools")),
        ]);
        let root = dir.path();
        let workspace = read_workspace(root, root, NameCase::host(), &crate::NoBases)
            .unwrap()
            .unwrap()
            .value;
        let load = |member: &str| {
            let project = Project {
                root: root.join(member),
            };
            load_package(
                &project,
                Some(&workspace),
                NameCase::host(),
                root,
                &crate::NoBases,
            )
            .unwrap()
            .value
        };
        let engine = load("engine");
        let built = engine.build_settings(Os::Windows, CompilerName::Clang, Profile::RELEASE);
        assert_eq!(built.defines, ["W", "B", "P", "R"]);
        assert_eq!(built.flags, ["-fw", "-fm"]);
        assert_eq!(built.warnings, cuno_toolchain::flags::Warnings::Default);
        assert!(built.warnings_as_errors);
        assert_eq!(built.include_dirs, [root.join("inc")]);
        assert_eq!(engine.compiler.as_deref(), Some("msvc"));
        assert!(engine.constraints.clang.is_some());
        assert_eq!(engine.fmt.indent_width, Some(3));
        assert_eq!(engine.fmt.column_limit, Some(80));
        let excluded = engine.fmt.workspace_exclude.as_ref().unwrap();
        assert_eq!(excluded.root, root);
        assert!(engine.lint.exclude.is_empty());
        assert_eq!(engine.lint.deny, ["bugprone-*", "cert-*"]);
        assert_eq!(engine.lint.preset, crate::LintPreset::None);

        let game = load("game");
        assert_eq!(game.compiler, None);
        assert_eq!(game.workspace_compiler.as_deref(), Some("clang"));
        assert_eq!(
            game.build_settings(Os::Linux, CompilerName::Gcc, Profile::DEV)
                .defines,
            ["W"]
        );
        let tools = load("tools");
        assert_eq!(tools.compiler, None);
        assert_eq!(tools.workspace_build, None);
        assert_eq!(tools.fmt.indent_width, None);
    }

    /// A custom rule in `[workspace.build]` is refused at its place, and a
    /// `target-dir` there is warned of and ignored (`manifest.md`,
    /// "Inherited settings").
    ///
    /// Mutation: accept the rule; this test fails.
    #[test]
    fn the_workspace_s_build_holds_no_rule() {
        let rule = tree(&[
            (
                "Cuno.toml",
                "[workspace]\nmembers = [\"engine\"]\n\
                 [[workspace.build.rule]]\ninputs = [\"*.txt\"]\ncommand = [\"x\"]\noutputs = [\"{stem}.h\"]\n",
            ),
            ("engine/Cuno.toml", &package("engine")),
        ]);
        let error = read_workspace(rule.path(), rule.path(), NameCase::host(), &crate::NoBases)
            .unwrap_err();
        assert!(
            error
                .message
                .starts_with("custom rules cannot be written in [workspace.build]"),
            "{}",
            error.message
        );
        assert!(error.location.is_some());
        assert_eq!(
            error.help.as_deref(),
            Some("write it in the member's [[build.rule]]")
        );
        let dir = tree(&[
            (
                "Cuno.toml",
                "[workspace]\nmembers = [\"engine\"]\n[workspace.build]\ntarget-dir = \"out\"\n",
            ),
            ("engine/Cuno.toml", &package("engine")),
        ]);
        let read = read_workspace(dir.path(), dir.path(), NameCase::host(), &crate::NoBases)
            .unwrap()
            .unwrap();
        assert!(
            read.warnings
                .iter()
                .any(|w| w.message.contains("workspace.build.target-dir")),
            "{:?}",
            read.warnings
        );
    }

    /// The workspace's root and one member, `engine`, written as given.
    fn with_root(root: &str, engine: &str) -> (tempfile::TempDir, Workspace) {
        let dir = tree(&[
            (
                "Cuno.toml",
                &format!("[workspace]\nmembers = [\"engine\"]\n{root}"),
            ),
            (
                "engine/Cuno.toml",
                &format!("{}{engine}", package("engine")),
            ),
        ]);
        let workspace = read_workspace(dir.path(), dir.path(), NameCase::host(), &crate::NoBases)
            .unwrap()
            .unwrap()
            .value;
        (dir, workspace)
    }

    fn engine(
        dir: &tempfile::TempDir,
        workspace: &Workspace,
        case: NameCase,
        as_: &str,
    ) -> Manifest {
        let project = Project {
            root: dir.path().join(as_),
        };
        load_package(&project, Some(workspace), case, dir.path(), &crate::NoBases)
            .unwrap()
            .value
    }

    /// A workspace of `engine` and `game`, `root` written after
    /// `[workspace]` and each member's text after its `[package]`, read as
    /// the build reads them; and `outside`, a package beyond it.
    fn profiled(root: &str, engine: &str, game: &str) -> (tempfile::TempDir, [Manifest; 3]) {
        let dir = tree(&[
            (
                "ws/Cuno.toml",
                &format!("[workspace]\nmembers = [\"engine\", \"game\"]\n{root}"),
            ),
            (
                "ws/engine/Cuno.toml",
                &format!("{}{engine}", package("engine")),
            ),
            ("ws/game/Cuno.toml", &format!("{}{game}", package("game"))),
            ("outside/Cuno.toml", &package("outside")),
        ]);
        let ws = dir.path().join("ws");
        let workspace = read_workspace(&ws, &ws, NameCase::host(), &crate::NoBases)
            .unwrap()
            .unwrap()
            .value;
        let load = |at: &Path, workspace: Option<&Workspace>| {
            let project = Project {
                root: at.to_owned(),
            };
            load_package(&project, workspace, NameCase::host(), at, &crate::NoBases)
                .unwrap()
                .value
        };
        let engine = load(&ws.join("engine"), Some(&workspace));
        let game = load(&ws.join("game"), Some(&workspace));
        let outside = load(&dir.path().join("outside"), None);
        (dir, [engine, game, outside])
    }

    /// The error reading `root`'s workspace, or its member `engine` with
    /// `engine` written in it.
    fn profile_error(root: &str, engine: &str) -> String {
        let dir = tree(&[
            (
                "Cuno.toml",
                &format!("[workspace]\nmembers = [\"engine\"]\n{root}"),
            ),
            (
                "engine/Cuno.toml",
                &format!("{}{engine}", package("engine")),
            ),
        ]);
        let workspace =
            match read_workspace(dir.path(), dir.path(), NameCase::host(), &crate::NoBases) {
                Err(e) => return e.to_string(),
                Ok(w) => w.unwrap().value,
            };
        let project = Project {
            root: dir.path().join("engine"),
        };
        match load_package(
            &project,
            Some(&workspace),
            NameCase::host(),
            dir.path(),
            &crate::NoBases,
        ) {
            Err(e) => e.to_string(),
            Ok(_) => panic!("read without an error"),
        }
    }

    /// A member's profile with the same name as a workspace profile is laid
    /// over it value by value, and takes its `inherits` from the
    /// workspace's. A member's own profile may inherit the workspace's, and
    /// the member's `.build` layer lies above the workspace profile's
    /// (`manifest.md`, "Inherited settings").
    ///
    /// Mutation: take any one of `opt-level`, `debug-info`,
    /// `debug-assertions` or `lto` from the member alone, leave the
    /// workspace's names out of what a member may inherit, or lay the
    /// workspace profile's layer above the member's; this test fails.
    #[test]
    fn a_member_s_profile_is_laid_over_the_workspace_s_value_by_value() {
        let (_dir, [engine, ..]) = profiled(
            "[workspace.profile.x]\ninherits = \"release\"\nopt-level = 1\ndebug-info = false\ndebug-assertions = true\nlto = true\n\
             [workspace.profile.x.build]\nruntime = \"dynamic\"\n\
             [workspace.profile.z]\ninherits = \"release\"\nlto = true\n[workspace.profile.w]\ninherits = \"release\"\n",
            "[profile.x]\nlto = false\n[profile.x.build]\nruntime = \"static\"\n\
             [profile.z]\nopt-level = 3\n[profile.y]\ninherits = \"w\"\n",
            "",
        );
        let x = Profile::named("x");
        assert_eq!(
            engine.profiles[&x],
            ProfileTable {
                opt_level: Some(cuno_toolchain::flags::OptLevel::O1),
                debug_info: Some(false),
                debug_assertions: Some(true),
                lto: Some(false),
                sanitize: None,
                coverage: None,
                inherits: Some(Profile::RELEASE),
            }
        );
        let z = &engine.profiles[&Profile::named("z")];
        assert_eq!(
            (z.opt_level, z.lto),
            (Some(cuno_toolchain::flags::OptLevel::O3), Some(true))
        );
        assert_eq!(
            engine.profiles[&Profile::named("y")].inherits,
            Some(Profile::named("w"))
        );
        let built = engine.build_settings(crate::Os::Windows, crate::CompilerName::Msvc, x);
        assert_eq!(built.runtime, cuno_toolchain::flags::Runtime::Static);
    }

    /// A member used as another member's dependency takes the workspace
    /// profile's layer whole, and is not warned about profiles only the
    /// workspace writes; a dependency outside the workspace takes only
    /// what decides binary compatibility from it; a member's own profile is
    /// still warned about as unused (`dependencies.md`, "Building together
    /// with dependencies").
    ///
    /// Mutations:
    /// - warn of the workspace's profiles
    /// - stop warning of the member's own
    /// - give an outside dependency the layer whole
    /// - give an outside dependency nothing of the layer
    ///
    /// Each makes this test fail.
    #[test]
    fn a_workspace_profile_reaches_a_member_dependency_and_only_compatibility_outside() {
        let (_dir, [engine, game, outside]) = profiled(
            "[workspace.profile.x]\ninherits = \"release\"\n\
             [workspace.profile.x.build]\ndefines = [\"SHIP\"]\nruntime = \"static\"\n",
            "",
            "[profile.own]\ninherits = \"dev\"\n",
        );
        let x = Profile::named("x");
        let settings =
            |m: &Manifest| m.build_settings(crate::Os::Windows, crate::CompilerName::Msvc, x);

        let (member, warnings) = game.as_dependency_of(&engine, crate::Os::Windows);
        assert_eq!(settings(&member).defines, ["SHIP"]);
        assert_eq!(
            warnings,
            ["game has [profile.own], which a dependency's build does not use"]
        );

        let (outside, warnings) = outside.as_dependency_of(&engine, crate::Os::Windows);
        assert!(warnings.is_empty(), "{warnings:?}");
        let outside = settings(&outside);
        assert!(outside.defines.is_empty(), "{:?}", outside.defines);
        assert_eq!(outside.runtime, cuno_toolchain::flags::Runtime::Static);
    }

    /// `inherits` on `dev` or `release` is refused in a member even where the
    /// workspace writes that profile; a member's profile name that differs
    /// only in case from a workspace profile's is an error naming both
    /// files; and an error in
    /// `[workspace.profile]` names `workspace.profile.<name>`
    /// (`build.md`, "Profiles").
    ///
    /// Mutation: take the workspace's `inherits` for a built-in profile,
    /// check case only over the merged names, or name a workspace
    /// profile's error as a member's `profile.<name>`; this test fails.
    #[test]
    fn workspace_profile_errors_name_where_they_are_written() {
        let built_in = profile_error(
            "[workspace.profile.dev]\nopt-level = 1\n",
            "[profile.dev]\ninherits = \"release\"\n",
        );
        assert!(
            built_in.contains("`profile.dev` cannot have `inherits`"),
            "{built_in}"
        );

        let case = profile_error(
            "[workspace.profile.x]\ninherits = \"release\"\n",
            "[profile.X]\ninherits = \"release\"\n",
        );
        assert!(
            case.contains("`profile.X` in ")
                && case.contains("differs from `workspace.profile.x` in "),
            "{case}"
        );

        let cycle = profile_error(
            "[workspace.profile.x]\ninherits = \"y\"\n[workspace.profile.y]\ninherits = \"x\"\n",
            "",
        );
        assert!(
            cycle.contains("`workspace.profile.x.inherits`") && cycle.contains("forms a cycle"),
            "{cycle}"
        );
        let twins = profile_error(
            "[workspace.profile.Fast]\ninherits = \"release\"\n[workspace.profile.fast]\ninherits = \"release\"\n",
            "",
        );
        assert!(
            twins.contains("`workspace.profile.")
                && twins.contains("differs from `workspace.profile."),
            "{twins}"
        );
    }

    /// Every value a member does not write is the workspace's: each
    /// compiler's version, the fmt style and tabs, clang-format and
    /// check-options option by option, `allow` and `warn` followed by the
    /// member's; lint's `exclude` kept apart from fmt's
    /// (`manifest.md`, "Inherited settings").
    ///
    /// Mutation: drop any one of these, replace a table instead of merging
    /// it, or give lint fmt's `exclude`; this test fails.
    #[test]
    fn every_value_a_member_leaves_out_is_the_workspace_s() {
        let (dir, workspace) = with_root(
            "[workspace.toolchain.version]\nmsvc = \">=19.40\"\nclang = \">=17\"\nclang-cl = \">=18\"\ngcc = \">=12\"\napple-clang = \">=15\"\n\
             [workspace.fmt]\nstyle = \"google\"\nuse-tabs = true\nexclude = [\"x/**\"]\n\
             [workspace.fmt.clang-format]\nA = 1\nB = 2\n\
             [workspace.lint]\nallow = [\"a-*\"]\nwarn = [\"w-*\"]\nexclude = [\"engine/gen/**\"]\n\
             [workspace.lint.check-options.c]\nX = 1\nY = 2\n",
            "[toolchain.version]\ngcc = \">=13\"\n\
             [fmt.clang-format]\nB = 3\n\
             [lint]\nallow = [\"b-*\"]\nwarn = [\"v-*\"]\n[lint.check-options.c]\nY = 3\n",
        );
        let m = engine(&dir, &workspace, NameCase::host(), "engine");
        let req =
            |c: &str, text: &str| Some(cuno_toolchain::select::VersionReq::parse(c, text).unwrap());
        assert_eq!(m.constraints.msvc, req("msvc", ">=19.40"));
        assert_eq!(m.constraints.clang, req("clang", ">=17"));
        assert_eq!(m.constraints.clang_cl, req("clang-cl", ">=18"));
        assert_eq!(m.constraints.gcc, req("gcc", ">=13"));
        assert_eq!(m.constraints.apple_clang, req("apple-clang", ">=15"));
        assert_eq!(m.fmt.style, crate::FmtStyle::Google);
        assert_eq!(m.fmt.use_tabs, Some(true));
        let mut format = toml::Table::new();
        format.insert("A".into(), 1.into());
        format.insert("B".into(), 3.into());
        assert_eq!(m.fmt.clang_format, format);
        assert_eq!(m.lint.allow, ["a-*", "b-*"]);
        assert_eq!(m.lint.warn, ["w-*", "v-*"]);
        let options = &m.lint.check_options["c"];
        assert_eq!((options["X"].as_str(), options["Y"].as_str()), ("1", "3"));
        let lint = m.lint.workspace_exclude.unwrap();
        assert_eq!(
            lint.patterns,
            [crate::Glob::parse("engine/gen/**").unwrap()]
        );
        let fmt = m.fmt.workspace_exclude.unwrap();
        assert_eq!(fmt.patterns, [crate::Glob::parse("x/**").unwrap()]);
    }

    /// A workspace table's problem is reported at its own place in the
    /// root's file, by its own name, and an unknown key there is warned of
    /// (`manifest.md`, "Inherited settings").
    ///
    /// Mutation: name a problem as the member's table, or drop the unknown
    /// keys' warnings; this test fails.
    #[test]
    fn a_workspace_table_s_problem_names_it() {
        for (table, at) in [
            (
                "[workspace.fmt]\nindent-width = 0\n",
                "workspace.fmt.indent-width",
            ),
            ("[workspace.fmt]\nstyle = \"nope\"\n", "workspace.fmt.style"),
            (
                "[workspace.fmt]\nexclude = [\"a\\\\b\"]\n",
                "workspace.fmt.exclude",
            ),
            (
                "[workspace.fmt.clang-format]\n\"a-b\" = 1\n",
                "workspace.fmt.clang-format",
            ),
            (
                "[workspace.lint]\npreset = \"nope\"\n",
                "workspace.lint.preset",
            ),
            (
                "[workspace.lint]\nallow = [\"a,b\"]\n",
                "workspace.lint.allow",
            ),
            (
                "[workspace.lint.check-options.\"-c\"]\nX = 1\n",
                "workspace.lint.check-options",
            ),
        ] {
            let dir = tree(&[
                (
                    "Cuno.toml",
                    &format!("[workspace]\nmembers = [\"engine\"]\n{table}"),
                ),
                ("engine/Cuno.toml", &package("engine")),
            ]);
            let error = read_workspace(dir.path(), dir.path(), NameCase::host(), &crate::NoBases)
                .unwrap_err();
            assert!(error.message.contains(at), "{at}: {}", error.message);
            assert!(error.location.is_some(), "{at}");
        }
        let dir = tree(&[
            (
                "Cuno.toml",
                "[workspace]\nmembers = [\"engine\"]\n[workspace.toolchain.version]\nmsvc = \"garbage\"\n",
            ),
            ("engine/Cuno.toml", &package("engine")),
        ]);
        let error =
            read_workspace(dir.path(), dir.path(), NameCase::host(), &crate::NoBases).unwrap_err();
        assert_eq!(error.location.map(|l| l.line), Some(4), "{}", error.message);
        let dir = tree(&[
            (
                "Cuno.toml",
                "[workspace]\nmembers = [\"engine\"]\n[workspace.fmt]\ncolour = 1\n",
            ),
            ("engine/Cuno.toml", &package("engine")),
        ]);
        let read = read_workspace(dir.path(), dir.path(), NameCase::host(), &crate::NoBases)
            .unwrap()
            .unwrap();
        assert!(
            read.warnings
                .iter()
                .any(|w| w.message.contains("workspace.fmt.colour")),
            "{:?}",
            read.warnings
        );
    }

    /// `[workspace.lint] rules` comes before a member's own, and a rule of
    /// C++ alone that the workspace gives a C member is left out of that
    /// member, which cannot remove it, while a rule of C and C++ stays
    /// (`dev-tools.md`, "rules").
    ///
    /// Mutations, each failing this test:
    /// - drop the workspace's rules, or put them after the member's
    /// - keep an inherited rule of C++ alone in a C member, or refuse it
    /// - drop an inherited rule of C and C++ too
    #[test]
    fn a_member_takes_the_workspace_s_rules() {
        let (dir, workspace) = with_root(
            "[workspace.lint]\nrules = [\"no-c-casts\"]\n",
            "[lint]\nrules = [\"no-malloc\"]\n",
        );
        let member = engine(&dir, &workspace, NameCase::host(), "engine");
        assert_eq!(
            member.lint.rules,
            [crate::LintRule::NoCCasts, crate::LintRule::NoMalloc]
        );
        let dir = tree(&[
            (
                "Cuno.toml",
                "[workspace]\nmembers = [\"tool\"]\n\n[workspace.lint]\nrules = [\"no-c-casts\", \"no-unsafe-functions\"]\n",
            ),
            (
                "tool/Cuno.toml",
                "[package]\nname = \"tool\"\nversion = \"0.1.0\"\nc-std = \"c17\"\n",
            ),
        ]);
        let workspace = read_workspace(dir.path(), dir.path(), NameCase::host(), &crate::NoBases)
            .unwrap()
            .unwrap()
            .value;
        let tool = engine(&dir, &workspace, NameCase::host(), "tool");
        assert_eq!(tool.lint.rules, [crate::LintRule::NoUnsafeFunctions]);
    }

    /// `[workspace.build] hardening` reaches a member, and a member's own
    /// `[build]` value is laid over it (`manifest.md`, "Settings layering").
    ///
    /// Mutation: read `hardening` from no layer in `build_settings`, or let
    /// the workspace's win over the member's; this test fails.
    #[test]
    fn a_member_takes_the_workspace_s_hardening() {
        use crate::{CompilerName, Os, Profile};
        use cuno_toolchain::flags::Hardening;
        let hardening = |member: &str| {
            let (dir, workspace) =
                with_root("[workspace.build]\nhardening = \"standard\"\n", member);
            engine(&dir, &workspace, NameCase::host(), "engine")
                .build_settings(Os::Linux, CompilerName::Gcc, Profile::DEV)
                .hardening
        };
        assert_eq!(hardening("[lib]\n"), Hardening::Standard);
        assert_eq!(
            hardening("[lib]\n\n[build]\nhardening = \"none\"\n"),
            Hardening::None
        );
    }

    /// A dependency's build takes the root's `runtime` from the root's
    /// workspace layer whether or not the dependency is a member, and a
    /// member dependency's own workspace layer gives way to the root's
    /// (`dependencies.md`, "Building together with dependencies").
    ///
    /// Mutation: apply only the dependency's layer, only the root's, or
    /// keep the dependency's own values; this test fails.
    #[test]
    fn a_dependency_s_build_takes_the_root_s_workspace_layer() {
        use crate::{CompilerName, Os, Profile, Runtime};
        let (dir, workspace) = with_root("[workspace.build]\nruntime = \"static\"\n", "[lib]\n");
        let member = engine(&dir, &workspace, NameCase::host(), "engine");
        let alone = |text: &str| {
            crate::parse_manifest(
                &format!("{}{text}", package("dep")),
                Path::new("Cuno.toml"),
                dir.path(),
            )
            .unwrap()
            .value
        };
        let runtime = |m: &Manifest| {
            m.build_settings(Os::Windows, CompilerName::Msvc, Profile::DEV)
                .runtime
        };
        // A dependency in no workspace, built for a member.
        let (dep, _) = alone("[lib]\n").as_dependency_of(&member, Os::Windows);
        assert_eq!(runtime(&dep), Runtime::Static);
        // A member, built for a package in no workspace.
        let (dep, _) = member.clone().as_dependency_of(&alone(""), Os::Windows);
        assert_eq!(runtime(&dep), Runtime::Dynamic);
    }

    /// A member takes from `[workspace.package]` the keys it writes as
    /// `<key>.workspace = true`, and only those (`manifest.md`, "Inherited
    /// settings").
    ///
    /// Mutation: take every key of `[workspace.package]` without asking, or
    /// none; this test fails.
    #[test]
    fn a_member_takes_the_package_values_it_asks_for() {
        let root = "[workspace.package]\nversion = \"0.3.0\"\ncxx-std = \"c++20\"\nc-std = \"c11\"\nlicense = \"MIT\"\n";
        let dir = tree(&[
            (
                "Cuno.toml",
                &format!("[workspace]\nmembers = [\"engine\", \"game\", \"tool\"]\n{root}"),
            ),
            (
                "engine/Cuno.toml",
                "[package]\nname = \"engine\"\nversion.workspace = true\ncxx-std = { workspace = true }\nlicense = \"Apache-2.0\"\n",
            ),
            ("game/Cuno.toml", &package("game")),
            (
                "tool/Cuno.toml",
                "[package]\nname = \"tool\"\nversion = \"0.1.0\"\nc-std.workspace = true\nlicense.workspace = true\n",
            ),
        ]);
        let workspace = read_workspace(dir.path(), dir.path(), NameCase::host(), &crate::NoBases)
            .unwrap()
            .unwrap()
            .value;
        let load = |member: &str| {
            let project = Project {
                root: dir.path().join(member),
            };
            load_package(
                &project,
                Some(&workspace),
                NameCase::host(),
                dir.path(),
                &crate::NoBases,
            )
            .unwrap()
            .value
            .package
        };
        let engine = load("engine");
        assert_eq!(engine.version.to_string(), "0.3.0");
        assert_eq!(engine.cxx_std.map(|s| s.as_str()), Some("c++20"));
        assert_eq!(engine.c_std, None);
        assert_eq!(engine.license.as_deref(), Some("Apache-2.0"));
        let game = load("game");
        assert_eq!(game.version.to_string(), "0.1.0");
        assert_eq!((game.cxx_std, game.license), (None, None));
        // A standard taken from the workspace decides the language, as a
        // written one does.
        let tool = load("tool");
        assert_eq!(tool.c_std.map(|s| s.as_str()), Some("c11"));
        assert_eq!(tool.lang, crate::Lang::C);
        assert_eq!(tool.license.as_deref(), Some("MIT"));
    }

    /// Each wrong `<key>.workspace` is an error at the member's key, naming
    /// the key and the file: a key that cannot be taken, one the workspace
    /// does not set, a package in no workspace, `workspace = false`, another
    /// key beside `workspace`. A `[workspace.package]` value that is not
    /// valid is rejected at its place in the root's file
    /// (`manifest.md`, "Inherited settings").
    ///
    /// Mutation: accept any of these; this test fails.
    #[test]
    fn what_taking_a_package_value_refuses() {
        let read = |root: &str, engine: &str| {
            let dir = tree(&[
                (
                    "Cuno.toml",
                    &format!("[workspace]\nmembers = [\"engine\"]\n{root}"),
                ),
                (
                    "engine/Cuno.toml",
                    &format!("[package]\nname = \"engine\"\n{engine}"),
                ),
            ]);
            read_workspace(dir.path(), dir.path(), NameCase::host(), &crate::NoBases).unwrap_err()
        };
        // `line` is the line of the key that asks for the workspace's value;
        // `[package]` and `name` come first.
        for (root, engine, says, help, line) in [
            (
                "[workspace.package]\nversion = \"1.0.0\"\n",
                "version = \"0.1.0\"\ndescription.workspace = true\n",
                "`package.description` in",
                "`version`, `c-std`, `cxx-std` and `license` can be",
                4,
            ),
            (
                "",
                "version.workspace = true\n",
                "whose [workspace.package] does not set it",
                "set `version` in [workspace.package] in",
                3,
            ),
            (
                "[workspace.package]\nversion = \"1.0.0\"\n",
                "version.workspace = false\n",
                "`package.version.workspace` is false",
                "write the value of `version` instead",
                3,
            ),
        ] {
            let error = read(root, engine);
            assert!(error.message.contains(says), "{}", error.message);
            assert!(error.message.contains("Cuno.toml"), "{}", error.message);
            assert!(
                error.help.as_deref().unwrap().starts_with(help),
                "{:?}",
                error.help
            );
            assert_eq!(
                error.location.map(|l| l.line),
                Some(line),
                "{}",
                error.message
            );
        }
        let dir = tree(&[
            ("Cuno.toml", "[workspace]\nmembers = [\"engine\"]\n"),
            (
                "engine/Cuno.toml",
                "[package]\nname.workspace = true\nversion = \"0.1.0\"\n",
            ),
        ]);
        let error =
            read_workspace(dir.path(), dir.path(), NameCase::host(), &crate::NoBases).unwrap_err();
        assert!(
            error
                .message
                .ends_with("cannot be taken from the workspace"),
            "{}",
            error.message
        );
        let error = read(
            "[workspace.package]\nversion = \"1.0.0\"\n",
            "version = {}\n",
        );
        assert!(
            error.message.contains("expected `{ workspace = true }`"),
            "{}",
            error.message
        );
        let error = read(
            "[workspace.package]\nversion = \"1.0.0\"\n",
            "version = { workspace = \"yes\" }\n",
        );
        assert!(
            error.message.contains("expected a boolean"),
            "{}",
            error.message
        );
        for (root, at) in [
            (
                "[workspace.package]\nc-std = \"c++20\"\n",
                "`c-std` is the standard of C",
            ),
            (
                "[workspace.package]\ncxx-std = \"c11\"\n",
                "`cxx-std` is the standard of C++",
            ),
        ] {
            let error = read(root, "version = \"0.1.0\"\n");
            assert!(error.message.contains(at), "{}", error.message);
            assert_eq!(error.location.map(|l| l.line), Some(4), "{}", error.message);
        }
        let dir = tree(&[
            ("Cuno.toml", "[workspace]\nmembers = [\"engine\"]\n"),
            (
                "engine/Cuno.toml",
                "[package]\nname = \"engine\"\nversion.workspace = true\n",
            ),
        ]);
        let error =
            read_workspace(dir.path(), dir.path(), NameCase::host(), &crate::NoBases).unwrap_err();
        assert_eq!(
            error.help,
            Some(format!(
                "set `version` in [workspace.package] in {}",
                dir.path().join(crate::MANIFEST).display()
            ))
        );
        let error = read(
            "[workspace.package]\nversion = \"1.0.0\"\n",
            "version = { workspace = true, x = 1 }\n",
        );
        assert!(
            error.message.contains("`x` cannot be written here"),
            "{}",
            error.message
        );
        let error = read(
            "[workspace.package]\nversion = \"one\"\n",
            "version.workspace = true\n",
        );
        assert!(
            error.message.contains("`workspace.package.version`"),
            "{}",
            error.message
        );
        assert_eq!(error.location.map(|l| l.line), Some(4));
        let alone = crate::parse_manifest(
            "[package]\nname = \"alone\"\nversion.workspace = true\n",
            Path::new("Cuno.toml"),
            Path::new("."),
        )
        .unwrap_err();
        assert!(
            alone
                .message
                .ends_with("is taken from a workspace, and the package is in none"),
            "{}",
            alone.message
        );
        assert_eq!(alone.location.map(|l| l.line), Some(3));
        assert_eq!(
            alone.help.as_deref(),
            Some("write the value of `version`, or list the package in a workspace's `members`")
        );
    }

    /// A member's `<name> = { workspace = true }` is the workspace's entry,
    /// its `path` read from the root; `features` a member adds follow the
    /// workspace's, once each, and `allow-build` is added
    /// (`manifest.md`, "`[workspace.dependencies]`").
    ///
    /// Mutation: resolve the workspace's `path` from the member, drop the
    /// member's features, or its `allow-build`; this test fails.
    #[test]
    fn a_member_uses_a_workspace_dependency_by_name() {
        let (dir, workspace) = with_root(
            "[workspace.dependencies]\nutil = { path = \"libs/util\" }\nsdl3 = { version = \"3\", features = [\"a\"] }\n",
            "[dependencies]\nutil = { workspace = true, allow-build = true }\nsdl3 = { workspace = true, features = [\"b\", \"a\"] }\n",
        );
        let m = engine(&dir, &workspace, NameCase::host(), "engine");
        let util = &m.dependencies["util"];
        assert_eq!(
            util.source,
            crate::DependencySource::Path(paths::lexical(&dir.path().join("libs/util")))
        );
        assert!(util.allow_build);
        assert_eq!(m.dependencies["sdl3"].features, ["a", "b"]);
    }

    /// Each way of taking a dependency wrongly is an error at the member's
    /// entry: a name the workspace does not have, a key beside `workspace`
    /// other than `features` and `allow-build`, `workspace = false`,
    /// features for a dependency not built from a recipe, a package in no
    /// workspace (`manifest.md`, "`[workspace.dependencies]`").
    ///
    /// Mutation: accept any of these; this test fails.
    #[test]
    fn what_taking_a_dependency_refuses() {
        let root = "[workspace.dependencies]\nutil = { path = \"libs/util\" }\ngit = { git = \"https://example.com/g.git\" }\nvk = { version = \"1\", system = true }\n";
        for (engine, says, help) in [
            (
                "nope = { workspace = true }\n",
                "whose [workspace.dependencies] does not have it",
                "add `nope` to [workspace.dependencies] in",
            ),
            (
                "util = { workspace = true, version = \"1\" }\n",
                "`version` cannot be added to `dependencies.util`",
                "only `features` and `allow-build` can",
            ),
            (
                "util = { workspace = false }\n",
                "`dependencies.util.workspace` in",
                "write `workspace = true`, or the dependency itself",
            ),
            (
                "util = { workspace = true, features = [\"x\"] }\n",
                "adds features to a dependency that takes none",
                "remove `features`",
            ),
            (
                "git = { workspace = true, features = [\"x\"] }\n",
                "adds features to a dependency that takes none",
                "remove `features`",
            ),
            (
                "vk = { workspace = true, features = [\"x\"] }\n",
                "cannot be turned on in an installed library",
                "remove `features`",
            ),
            (
                "util = { workspace = \"yes\" }\n",
                "`dependencies.util.workspace` in",
                "write `workspace = true`, or the dependency itself",
            ),
            (
                "util = { workspace = true, path = \"x\" }\n",
                "`path` cannot be added to `dependencies.util`",
                "only `features` and `allow-build` can",
            ),
            (
                "util = { workspace = true, system = true }\n",
                "`system` cannot be added to `dependencies.util`",
                "only `features` and `allow-build` can",
            ),
        ] {
            let dir = tree(&[
                (
                    "Cuno.toml",
                    &format!("[workspace]\nmembers = [\"engine\"]\n{root}"),
                ),
                (
                    "engine/Cuno.toml",
                    &format!("{}[dependencies]\n{engine}", package("engine")),
                ),
            ]);
            let error = read_workspace(dir.path(), dir.path(), NameCase::host(), &crate::NoBases)
                .unwrap_err();
            assert!(error.message.contains(says), "{}", error.message);
            assert!(
                error.help.as_deref().unwrap().starts_with(help),
                "{:?}",
                error.help
            );
            assert_eq!(error.location.map(|l| l.line), Some(5), "{}", error.message);
        }
        let alone = crate::parse_manifest(
            &format!(
                "{}[dependencies]\nutil = {{ workspace = true }}\n",
                package("alone")
            ),
            Path::new("Cuno.toml"),
            Path::new("."),
        )
        .unwrap_err();
        assert!(
            alone
                .message
                .ends_with("is taken from a workspace, and the package is in none"),
            "{}",
            alone.message
        );
    }

    /// A member's `allow-build`, `true` or `false`, overrides the
    /// workspace's. Features the member adds are located at its own entry,
    /// and the entry itself at the workspace's, named as the workspace's
    /// table
    /// (`manifest.md`, "`[workspace.dependencies]`").
    ///
    /// Mutation: let the workspace's `allow-build = true` win, locate the
    /// member's features at the workspace's entry, or name the table as
    /// the member's; this test fails.
    #[test]
    fn a_member_s_own_words_on_a_taken_dependency() {
        let (dir, workspace) = with_root(
            "[workspace.dependencies]\nutil = { path = \"libs/util\", allow-build = true }\nsdl3 = { version = \"3\" }\n",
            "[dependencies]\nutil = { workspace = true, allow-build = false }\nsdl3 = { workspace = true, features = [\"b\"] }\n",
        );
        let m = engine(&dir, &workspace, NameCase::host(), "engine");
        assert!(!m.dependencies["util"].allow_build);
        let sdl3 = &m.dependencies["sdl3"];
        assert_eq!(sdl3.table, "workspace.dependencies");
        assert_eq!((sdl3.location.line, sdl3.features_location.line), (5, 6));
        assert!(sdl3.features_location.file.ends_with("engine/Cuno.toml"));
        let (dir, workspace) = with_root(
            "[workspace.dependencies]\nutil = { path = \"libs/util\", allow-build = true }\n",
            "[dependencies]\nutil = { workspace = true }\n",
        );
        let m = engine(&dir, &workspace, NameCase::host(), "engine");
        assert!(m.dependencies["util"].allow_build);
        assert_eq!(m.dependencies["util"].table, "workspace.dependencies");
    }

    /// The values a member adds are checked: `features` a list of names,
    /// `allow-build` a boolean; an entry of `[workspace.dependencies]`
    /// itself is checked at its place in the root's file; the help for a
    /// name the workspace lacks names the root's `Cuno.toml`
    /// (`manifest.md`, "`[workspace.dependencies]`").
    ///
    /// Mutations:
    /// - accept a feature that is not a name
    /// - accept an `allow-build` that is not a boolean
    /// - report a workspace entry as a member's
    /// - name the root's directory
    ///
    /// Each makes this test fail.
    #[test]
    fn what_a_taken_dependency_s_values_must_be() {
        let refused = |root: &str, engine: &str| {
            let dir = tree(&[
                (
                    "Cuno.toml",
                    &format!(
                        "[workspace]\nmembers = [\"engine\"]\n[workspace.dependencies]\n{root}"
                    ),
                ),
                (
                    "engine/Cuno.toml",
                    &format!("{}[dependencies]\n{engine}", package("engine")),
                ),
            ]);
            let error = read_workspace(dir.path(), dir.path(), NameCase::host(), &crate::NoBases)
                .unwrap_err();
            (dir, error)
        };
        let (_, error) = refused(
            "sdl3 = { version = \"3\" }\n",
            "sdl3 = { workspace = true, features = \"x\" }\n",
        );
        assert!(
            error.message.contains("is not a list of feature names"),
            "{}",
            error.message
        );
        let (_, error) = refused(
            "util = { path = \"u\" }\n",
            "util = { workspace = true, allow-build = 1 }\n",
        );
        assert!(
            error.message.contains("is neither true nor false"),
            "{}",
            error.message
        );
        let (_, error) = refused("util = { path = \"u\", git = \"g\" }\n", "");
        assert!(
            error
                .message
                .starts_with("`workspace.dependencies.util` in"),
            "{}",
            error.message
        );
        assert_eq!(error.location.map(|l| l.line), Some(4));
        let (dir, error) = refused("", "nope = { workspace = true }\n");
        assert_eq!(
            error.help,
            Some(format!(
                "add `nope` to [workspace.dependencies] in {}",
                dir.path().join(crate::MANIFEST).display()
            ))
        );
    }

    /// A package's base is its lowest layer, and a workspace's base lies
    /// below the workspace's own tables. Each follows the 8-layer order:
    /// values written above win, and lists follow the base's. The base's
    /// compiler is a choice of its own (`manifest.md`, "Shared base
    /// (`[base]`)", "Inherited settings").
    ///
    /// Mutation: ignore the base, put it above the workspace's or the
    /// package's tables, or read its compiler as the workspace's; this test
    /// fails.
    #[test]
    fn a_base_is_the_lowest_layer() {
        use crate::{CompilerName, Os, Profile};
        let base = "[build]\ndefines = [\"B\"]\nwarnings = \"pedantic\"\nwarnings-as-errors = true\n\
                    [build.clang]\nflags = [\"-fb\"]\n[toolchain]\ncompiler = \"clang\"\n\
                    [fmt]\nindent-width = 2\ncolumn-limit = 90\n[lint]\ndeny = [\"bugprone-*\"]\n";
        let dir = tree(&[
            ("shared/cuno-base.toml", base),
            (
                "alone/Cuno.toml",
                "[package]\nname = \"alone\"\nversion = \"0.1.0\"\n[base]\npath = \"../shared/cuno-base.toml\"\n\
                 [build]\ndefines = [\"P\"]\nwarnings = \"default\"\n[build.clang]\nflags = [\"-fp\"]\n\
                 [fmt]\nindent-width = 4\n[lint]\ndeny = [\"cert-*\"]\n",
            ),
            (
                "ws/Cuno.toml",
                "[workspace]\nmembers = [\"engine\"]\n[base]\npath = \"../shared/cuno-base.toml\"\n\
                 [workspace.build]\ndefines = [\"W\"]\n[workspace.build.clang]\nflags = [\"-fw\"]\n",
            ),
            (
                "ws/engine/Cuno.toml",
                "[package]\nname = \"engine\"\nversion = \"0.1.0\"\n[build]\ndefines = [\"M\"]\n",
            ),
        ]);
        let root = dir.path();
        let alone = load_package(
            &Project {
                root: root.join("alone"),
            },
            None,
            NameCase::host(),
            root,
            &crate::NoBases,
        )
        .unwrap()
        .value;
        let built = alone.build_settings(Os::Windows, CompilerName::Clang, Profile::DEV);
        assert_eq!(built.defines, ["B", "P"]);
        assert_eq!(built.flags, ["-fb", "-fp"]);
        assert_eq!(built.warnings, cuno_toolchain::flags::Warnings::Default);
        assert!(built.warnings_as_errors);
        assert_eq!(alone.compiler, None);
        assert_eq!(alone.workspace_compiler, None);
        assert_eq!(alone.base_compiler.as_deref(), Some("clang"));
        assert_eq!(
            (alone.fmt.indent_width, alone.fmt.column_limit),
            (Some(4), Some(90))
        );
        assert_eq!(alone.lint.deny, ["bugprone-*", "cert-*"]);

        let workspace = read_workspace(&root.join("ws"), root, NameCase::host(), &crate::NoBases)
            .unwrap()
            .unwrap()
            .value;
        let engine = load_package(
            &Project {
                root: root.join("ws/engine"),
            },
            Some(&workspace),
            NameCase::host(),
            root,
            &crate::NoBases,
        )
        .unwrap()
        .value;
        let built = engine.build_settings(Os::Windows, CompilerName::Clang, Profile::DEV);
        assert_eq!(built.defines, ["B", "W", "M"]);
        assert_eq!(built.flags, ["-fb", "-fw"]);
        assert_eq!(engine.base_compiler.as_deref(), Some("clang"));
        assert_eq!(engine.workspace_compiler, None);
    }

    /// What a base and the `[base]` naming it reject, each reported at its
    /// place:
    /// another table, a key holding a path, a rule, `git` (not yet), `git`
    /// with `path`, `tag` without `git`, no source, a member's own `[base]`
    /// (`manifest.md`, "Shared base (`[base]`)").
    ///
    /// Mutation: accept any of these; this test fails.
    #[test]
    fn what_a_base_refuses() {
        let with_base = |base: &str| {
            let dir = tree(&[
                ("b.toml", base),
                (
                    "app/Cuno.toml",
                    "[package]\nname = \"app\"\nversion = \"0.1.0\"\n[base]\npath = \"../b.toml\"\n",
                ),
            ]);
            let error = load_package(
                &Project {
                    root: dir.path().join("app"),
                },
                None,
                NameCase::host(),
                dir.path(),
                &crate::NoBases,
            )
            .unwrap_err();
            (dir, error)
        };
        for (base, at, line) in [
            (
                "[package]\nname = \"x\"\n",
                "`package` cannot be written in a base",
                1,
            ),
            (
                "[build]\ninclude-dirs = [\"inc\"]\n",
                "`build.include-dirs` cannot",
                2,
            ),
            (
                "[build]\nlib-dirs = [\"lib\"]\n",
                "`build.lib-dirs` cannot",
                2,
            ),
            (
                "[build]\ntarget-dir = \"out\"\n",
                "`build.target-dir` cannot",
                2,
            ),
            (
                "[[build.rule]]\ninputs = [\"*.txt\"]\ncommand = [\"x\"]\noutputs = [\"{stem}.h\"]\n",
                "`build.rule` cannot",
                1,
            ),
            ("[fmt]\nexclude = [\"x/**\"]\n", "`fmt.exclude` cannot", 2),
            ("[lint]\nexclude = [\"x/**\"]\n", "`lint.exclude` cannot", 2),
        ] {
            let (_, error) = with_base(base);
            assert!(error.message.starts_with(at), "{at}: {}", error.message);
            assert!(error.message.contains("b.toml"), "{}", error.message);
            assert_eq!(error.location.map(|l| l.line), Some(line), "{at}");
        }
        let named = |base: &str| {
            let dir = tree(&[(
                "app/Cuno.toml",
                &format!("[package]\nname = \"app\"\nversion = \"0.1.0\"\n[base]\n{base}"),
            )]);
            load_package(
                &Project {
                    root: dir.path().join("app"),
                },
                None,
                NameCase::host(),
                dir.path(),
                &crate::NoBases,
            )
            .unwrap_err()
        };
        for (base, says) in [
            (
                "git = \"https://example.com/b.git\"\n",
                "cannot be read here",
            ),
            (
                "git = \"g\"\npath = \"b.toml\"\n",
                "names both `git` and `path`",
            ),
            ("path = \"b.toml\"\ntag = \"v1\"\n", "`base.tag` in"),
            ("", "names no base"),
        ] {
            let error = named(base);
            assert!(error.message.contains(says), "{says}: {}", error.message);
        }
        let dir = tree(&[
            ("b.toml", ""),
            ("Cuno.toml", "[workspace]\nmembers = [\"engine\"]\n"),
            (
                "engine/Cuno.toml",
                "[package]\nname = \"engine\"\nversion = \"0.1.0\"\n[base]\npath = \"../b.toml\"\n",
            ),
        ]);
        let error =
            read_workspace(dir.path(), dir.path(), NameCase::host(), &crate::NoBases).unwrap_err();
        assert!(error.message.contains("is a member's"), "{}", error.message);
        assert_eq!(error.location.map(|l| l.line), Some(4));
    }

    /// Under a workspace, every table of its base reaches a member beneath
    /// the workspace's: single values, lists after the base's, the
    /// compiler versions, fmt and lint (`manifest.md`, "Inherited
    /// settings").
    ///
    /// Mutation: drop any of the base's values when the workspace's are
    /// laid over it; this test fails.
    #[test]
    fn a_workspace_s_base_reaches_its_members() {
        use crate::{CompilerName, Os, Profile, Runtime};
        let dir = tree(&[
            (
                "b.toml",
                "[build]\nruntime = \"static\"\nexceptions = false\nrtti = false\nlinks = [\"a\"]\nlink-flags = [\"/A\"]\n\
                 warnings = \"pedantic\"\nwarnings-as-errors = true\n\
                 [toolchain.version]\nclang = \">=17\"\n[fmt]\nindent-width = 3\n[lint]\nwarn = [\"bugprone-*\"]\n",
            ),
            (
                "Cuno.toml",
                "[workspace]\nmembers = [\"engine\"]\n[base]\npath = \"b.toml\"\n\
                 [workspace.build]\nlinks = [\"w\"]\n[workspace.lint]\nwarn = [\"cert-*\"]\n",
            ),
            ("engine/Cuno.toml", &package("engine")),
        ]);
        let root = dir.path();
        let workspace = read_workspace(root, root, NameCase::host(), &crate::NoBases)
            .unwrap()
            .unwrap()
            .value;
        let m = load_package(
            &Project {
                root: root.join("engine"),
            },
            Some(&workspace),
            NameCase::host(),
            root,
            &crate::NoBases,
        )
        .unwrap()
        .value;
        let built = m.build_settings(Os::Windows, CompilerName::Msvc, Profile::DEV);
        assert_eq!(built.runtime, Runtime::Static);
        assert!(!built.exceptions && !built.rtti);
        assert_eq!(built.links, ["a", "w"]);
        assert_eq!(built.link_flags, ["/A"]);
        assert_eq!(built.warnings, cuno_toolchain::flags::Warnings::Pedantic);
        assert!(built.warnings_as_errors);
        assert!(m.constraints.clang.is_some());
        assert_eq!(m.fmt.indent_width, Some(3));
        assert_eq!(m.lint.warn, ["bugprone-*", "cert-*"]);
    }

    /// A base's path is shown relative to where cuno runs, keeping a `..`
    /// that leaves the package's directory, and a warning about a key inside
    /// the base names the base. An empty `path`, a directory, a file that is
    /// not there, and `rev`, `branch` or `file` without `git` are each
    /// reported
    /// (`manifest.md`, "Shared base (`[base]`)").
    ///
    /// Mutation: drop a leading `..` from the shown path, drop the base's
    /// warnings, or accept any of these; this test fails.
    #[test]
    fn a_base_is_named_where_it_is() {
        let dir = tree(&[
            ("b.toml", "[build]\nbogus = 1\n"),
            (
                "app/Cuno.toml",
                "[package]\nname = \"app\"\nversion = \"0.1.0\"\n[base]\npath = \"../b.toml\"\n",
            ),
        ]);
        let app = dir.path().join("app");
        let loaded = load_package(
            &Project { root: app.clone() },
            None,
            NameCase::host(),
            &app,
            &crate::NoBases,
        )
        .unwrap();
        let warning = loaded
            .warnings
            .iter()
            .find(|w| w.message.contains("build.bogus"))
            .expect("the base's unknown key is warned of");
        let at = warning.location.as_ref().unwrap();
        assert_eq!(
            at.file,
            Path::new("..").join("b.toml"),
            "{}",
            warning.message
        );
        assert_eq!(at.line, 2);

        let named = |base: &str| {
            let dir = tree(&[
                ("sub/x.txt", ""),
                (
                    "app/Cuno.toml",
                    &format!("[package]\nname = \"app\"\nversion = \"0.1.0\"\n[base]\n{base}"),
                ),
            ]);
            let error = load_package(
                &Project {
                    root: dir.path().join("app"),
                },
                None,
                NameCase::host(),
                dir.path(),
                &crate::NoBases,
            )
            .unwrap_err();
            (error.message, error.help)
        };
        for (base, says, help) in [
            ("path = \"\"\n", "names no base", Some("write `path`")),
            (
                "path = \"../sub\"\n",
                "a directory",
                Some("name the base file itself"),
            ),
            ("path = \"../none.toml\"\n", "cannot read the base", None),
            (
                "path = \"b.toml\"\nrev = \"abc\"\n",
                "`base.rev` in",
                Some("remove `rev`"),
            ),
            (
                "path = \"b.toml\"\nbranch = \"main\"\n",
                "`base.branch` in",
                Some("remove `branch`"),
            ),
            (
                "path = \"b.toml\"\nfile = \"x.toml\"\n",
                "`base.file` in",
                Some("remove `file`"),
            ),
        ] {
            let (message, given) = named(base);
            assert!(message.contains(says), "{says}: {message}");
            match help {
                Some(help) => assert!(given.as_deref().unwrap().starts_with(help), "{given:?}"),
                None => assert!(message.contains("none.toml"), "{message}"),
            }
        }
    }

    /// A test's source of a base from Git: always returns one file, and
    /// records the reference it was asked for.
    struct Given(PathBuf, std::cell::RefCell<Option<crate::GitReference>>);

    impl BaseFiles for Given {
        fn file(&self, base: &crate::GitBase, _: &Path) -> Result<PathBuf, ConfigError> {
            *self.1.borrow_mut() = Some(base.reference.clone());
            Ok(self.0.clone())
        }
    }

    /// A base from Git is read from the file its source returns, asked for
    /// with the reference written. Its `file` must stay in the repository,
    /// at most one of `tag`, `rev` and `branch` may be written, and a value
    /// git would read as an option is rejected (`manifest.md`, "Where it can
    /// point").
    ///
    /// Mutation: read a Git base without asking, or accept any of these;
    /// this test fails.
    #[test]
    fn a_base_from_git_is_read_through_what_gives_it() {
        let dir = tree(&[("fetched/cuno-base.toml", "[build]\ndefines = [\"G\"]\n")]);
        let given = Given(
            dir.path().join("fetched/cuno-base.toml"),
            std::cell::RefCell::new(None),
        );
        let read = |base: &str| {
            let text = format!("[package]\nname = \"app\"\nversion = \"0.1.0\"\n[base]\n{base}");
            crate::parse_package(
                &text,
                Path::new("Cuno.toml"),
                &Project {
                    root: dir.path().to_owned(),
                },
                None,
                NameCase::host(),
                &given,
            )
        };
        let m = read("git = \"https://example.com/b.git\"\nbranch = \"main\"\n")
            .unwrap()
            .value;
        assert_eq!(m.workspace_build.unwrap().defines.unwrap(), ["G"]);
        assert_eq!(
            *given.1.borrow(),
            Some(crate::GitReference::Branch("main".into()))
        );
        for (base, says) in [
            (
                "git = \"g\"\nfile = \"../x.toml\"\n",
                "not a file inside the repository",
            ),
            (
                "git = \"g\"\nfile = \"/x.toml\"\n",
                "not a file inside the repository",
            ),
            (
                "git = \"g\"\ntag = \"v1\"\nrev = \"abc\"\n",
                "more than one of `tag`, `rev` and `branch`",
            ),
            ("git = \"-x\"\n", "`base.git` in"),
        ] {
            let error = read(base).unwrap_err();
            assert!(error.message.contains(says), "{says}: {}", error.message);
        }
    }

    /// A test's source of bases that panics when asked: a membership check
    /// reads no base.
    struct Unasked;

    impl BaseFiles for Unasked {
        fn file(&self, base: &crate::GitBase, _: &Path) -> Result<PathBuf, ConfigError> {
            panic!("asked for {}", base.url)
        }
    }

    /// A base from Git is requested by its file, `cuno-base.toml` unless
    /// another is written. The returned file is read with its warnings and
    /// named as the base's file. An error from fetching it is located at
    /// `[base] git`. A tag or branch git would read as an option is
    /// rejected. Checking whether a package is in a workspace requests no
    /// base (`manifest.md`, "Shared base (`[base]`)").
    ///
    /// Mutations:
    /// - ask for another file
    /// - drop the base's warnings or file
    /// - leave an error unlocated
    /// - accept such a tag or branch
    /// - read a base to check membership
    ///
    /// Each makes this test fail.
    #[test]
    fn a_git_base_is_asked_for_and_named() {
        struct Asked(PathBuf, std::cell::RefCell<Option<PathBuf>>);
        impl BaseFiles for Asked {
            fn file(&self, base: &crate::GitBase, _: &Path) -> Result<PathBuf, ConfigError> {
                *self.1.borrow_mut() = Some(base.file.clone());
                Ok(self.0.clone())
            }
        }
        struct Fails;
        impl BaseFiles for Fails {
            fn file(&self, _: &crate::GitBase, _: &Path) -> Result<PathBuf, ConfigError> {
                Err(ConfigError {
                    message: "could not fetch".into(),
                    location: None,
                    help: None,
                    quoted: Vec::new(),
                })
            }
        }
        let dir = tree(&[("fetched/cuno-base.toml", "[build]\nbogus = 1\n")]);
        let fetched = dir.path().join("fetched/cuno-base.toml");
        let asked = Asked(fetched.clone(), std::cell::RefCell::new(None));
        let read = |base: &str, bases: &dyn BaseFiles| {
            let text = format!("[package]\nname = \"app\"\nversion = \"0.1.0\"\n[base]\n{base}");
            crate::parse_package(
                &text,
                Path::new("Cuno.toml"),
                &Project {
                    root: dir.path().to_owned(),
                },
                None,
                NameCase::host(),
                bases,
            )
        };
        let loaded = read("git = \"https://example.com/b.git\"\n", &asked).unwrap();
        assert_eq!(*asked.1.borrow(), Some(PathBuf::from("cuno-base.toml")));
        assert!(
            loaded
                .warnings
                .iter()
                .any(|w| w.message.contains("build.bogus")),
            "{:?}",
            loaded.warnings
        );
        assert_eq!(loaded.value.base_file.as_deref(), Some(fetched.as_path()));
        let error = read("git = \"g\"\n", &Fails).unwrap_err();
        assert_eq!(error.location.map(|l| l.line), Some(5));
        for base in [
            "git = \"g\"\ntag = \"-x\"\n",
            "git = \"g\"\nbranch = \"-x\"\n",
        ] {
            assert!(read(base, &asked).is_err(), "{base}");
        }
        let excluded = tree(&[
            (
                "Cuno.toml",
                "[workspace]\nmembers = [\"engine\"]\nexclude = [\"tools\"]\n[base]\ngit = \"https://example.com/b.git\"\n",
            ),
            ("engine/Cuno.toml", &package("engine")),
            ("tools/Cuno.toml", &package("tools")),
        ]);
        let found = member_of(
            &excluded.path().join("tools"),
            excluded.path(),
            NameCase::host(),
            &Unasked,
        )
        .unwrap();
        assert_eq!(found, None);
    }

    /// A member's misspelt key is refused, and a key close to none is
    /// returned as a warning (`docs/en/specs/manifest.md`, "Unknown keys").
    ///
    /// Mutation: leave out the refusal in `load_member`, or refuse every
    /// warning; this test fails.
    #[test]
    fn a_member_is_read_with_its_misspellings_refused() {
        let read = |member: &str| {
            let dir = tree(&[
                ("Cuno.toml", "[workspace]\nmembers = [\"a\"]\n"),
                (
                    "a/Cuno.toml",
                    &format!("[package]\nname = \"a\"\nversion = \"0.1.0\"\n{member}"),
                ),
            ]);
            let workspace =
                read_workspace(dir.path(), dir.path(), NameCase::host(), &crate::NoBases)
                    .unwrap()
                    .unwrap()
                    .value;
            load_member(
                &workspace.members[0],
                &workspace,
                NameCase::host(),
                dir.path(),
                &crate::NoBases,
            )
        };
        let error = read("[fmt]\nindent-widht = 8\n").unwrap_err();
        assert!(
            error.message.contains("fmt.indent-widht"),
            "{}",
            error.message
        );
        assert_eq!(error.help.as_deref(), Some("did you mean `indent-width`?"));
        let loaded = read("[fmt]\nzzzzzzzzzz = 8\n").unwrap();
        assert!(
            loaded
                .warnings
                .iter()
                .any(|w| w.message.contains("fmt.zzzzzzzzzz")),
            "{:?}",
            loaded
                .warnings
                .iter()
                .map(|w| &w.message)
                .collect::<Vec<_>>()
        );
    }
}
