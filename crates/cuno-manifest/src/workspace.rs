//! A workspace: several packages under one root `Cuno.toml` that holds
//! `[workspace]` and no package, sharing its output directory, its
//! `Cuno.lock` and its `.cuno/config.toml` (`docs/en/specs/manifest.md`,
//! "Workspaces (`[workspace]`)").

use std::path::{Path, PathBuf};

use cuno_core::{NameCase, paths};
use serde::Deserialize;

use crate::read::Doc;
use crate::{
    ConfigError, Loaded, MANIFEST, ManifestIn, manifest_in, parse_manifest, resolve_path,
    shown_path, wrong_case,
};

/// A workspace, as its root's `Cuno.toml` lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Workspace {
    /// The directory holding its `Cuno.toml`.
    pub root: PathBuf,
    /// Its members, in the order `members` lists them.
    pub members: Vec<Member>,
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

/// A `Cuno.toml` as far as a workspace is concerned.
#[derive(Deserialize)]
struct RawFile {
    package: Option<toml::Value>,
    workspace: Option<RawWorkspace>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
#[serde(expecting = "a table")]
struct RawWorkspace {
    members: Option<Vec<String>>,
    exclude: Option<Vec<String>>,
}

/// What a workspace root lists, before its members are read.
struct Listed {
    root: PathBuf,
    /// Each member's directory, with where `members` names it.
    members: Vec<(PathBuf, String)>,
    exclude: Vec<PathBuf>,
}

/// `dir`'s `Cuno.toml` read as a workspace root, with every member read:
/// `None` when it holds no `[workspace]`. `cwd` decides how files are shown.
/// The keys of `[workspace]` this release does not read are warned about
/// as unknown, as any unknown key is.
pub fn read_workspace(
    dir: &Path,
    cwd: &Path,
    case: NameCase,
) -> Result<Option<Loaded<Workspace>>, ConfigError> {
    let file = dir.join(MANIFEST);
    let text = std::fs::read_to_string(&file).map_err(|e| ConfigError {
        message: format!("cannot read {}: {e}", file.display()),
        location: None,
        help: None,
        quoted: Vec::new(),
    })?;
    let shown = shown_path(&file, cwd);
    let Some((listed, warnings)) = listed(&text, &shown, dir, case)? else {
        return Ok(None);
    };
    let mut members: Vec<Member> = Vec::new();
    for (member, at) in &listed.members {
        let error = |why: &str| ConfigError {
            message: format!(
                "`members` in {} names {}, {why}",
                shown.display(),
                shown_path(member, cwd).display()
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
        let package = parse_manifest(&text, &shown_path(&manifest, cwd), member)?.value;
        let name = package.package.name;
        if let Some(other) = members.iter().find(|m| m.name == name) {
            return Err(ConfigError {
                message: format!(
                    "two members of the workspace at {} are named `{name}`: {} and {}",
                    shown_path(dir, cwd).display(),
                    shown_path(&other.root, cwd).display(),
                    shown_path(member, cwd).display()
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
                let Some((listed, _)) = listed(&text, &shown, dir, case)? else {
                    // A package's: a package may sit inside another.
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
                    return read_workspace(dir, cwd, case);
                }
                return Err(ConfigError {
                    message: format!(
                        "{} is inside the workspace at {}, but neither its `members` nor its `exclude` names it",
                        shown_path(project_root, cwd).display(),
                        shown_path(dir, cwd).display()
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

/// `text`, the `Cuno.toml` in `root` that messages call `file`, as a
/// workspace root lists its members and exclusions, with the warnings of
/// its unknown keys: `None` when it holds no `[workspace]`.
fn listed(
    text: &str,
    file: &Path,
    root: &Path,
    case: NameCase,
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
            let resolved = resolve_path(Path::new(&entry), root)
                .map(|p| paths::lexical(&p))
                .ok()
                .filter(|p| {
                    !entry.is_empty() && paths::within(p, root, case) && !paths::same(p, root, case)
                });
            let Some(dir) = resolved else {
                return Err(doc.error(
                    &at,
                    format!(
                        "`{key}` in {} names `{entry}`, which is not a directory inside the workspace",
                        file.display()
                    ),
                    Some("write a path relative to the workspace's root, inside it".to_owned()),
                ));
            };
            dirs.push((dir, at));
        }
        Ok(dirs)
    };
    let members = dirs("members", workspace.members)?;
    let exclude = dirs("exclude", workspace.exclude)?
        .into_iter()
        .map(|(d, _)| d)
        .collect();
    // The rest of `[workspace]`, and anything beside it, is unknown in this
    // release, and warned about as any unknown key is.
    let warnings = unknown.iter().map(|p| doc.unknown(p)).collect();
    Ok(Some((
        Listed {
            root: root.to_owned(),
            members,
            exclude,
        },
        warnings,
    )))
}

/// `text`, a `Cuno.toml` that messages call `file` in `root`, when it holds
/// `[workspace]`.
fn listed_in(
    text: &str,
    file: &Path,
    root: &Path,
    case: NameCase,
) -> Result<Option<()>, ConfigError> {
    Ok(listed(text, file, root, case)?.map(|_| ()))
}

#[cfg(test)]
mod tests {
    use super::*;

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
        find_workspace(&root.join(from), root, NameCase::host()).map(|w| w.map(|w| w.value))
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
                "" => read_workspace(dir.path(), dir.path(), NameCase::host()).map(|_| ()),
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
        assert!(
            message(
                &[("Cuno.toml", "[workspace]\nmembers = [\"../out\"]\n")],
                ""
            )
            .contains("not a directory inside the workspace")
        );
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
}
