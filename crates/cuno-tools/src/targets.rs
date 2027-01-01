//! Which of the package's code files `cuno fmt` and `cuno lint` work on:
//! the code minus what `exclude` names, with file links set apart, since
//! one can lead outside the project (`docs/en/specs/dev-tools.md`, "Target
//! files").

use std::path::{Path, PathBuf};

use cuno_core::{NameCase, paths};
use cuno_manifest::{Glob, RootedExclude};

/// The files a command works on.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Targets {
    /// The files that are not links, in the order given.
    pub files: Vec<PathBuf>,
    /// The files that are links, in the order given: read through, never
    /// written through.
    pub links: Vec<PathBuf>,
}

/// `code`, the package's code files, minus those an `exclude` pattern
/// matches, with the links set apart. Patterns match the path relative to
/// `root`, as [`relative`] writes it; a workspace's patterns match the path
/// relative to the workspace root (`docs/en/specs/manifest.md`, "Inherited
/// settings").
pub fn select(
    root: &Path,
    code: Vec<PathBuf>,
    exclude: &[Glob],
    workspace: Option<&RootedExclude>,
    case: NameCase,
) -> Targets {
    let mut targets = Targets::default();
    for path in code {
        let shown = relative(root, &path, case);
        if exclude.iter().any(|glob| glob.matches(&shown, case)) {
            continue;
        }
        if let Some(workspace) = workspace {
            let shown = relative(&workspace.root, &path, case);
            if (workspace.patterns.iter()).any(|glob| glob.matches(&shown, case)) {
                continue;
            }
        }
        let link = std::fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_symlink());
        if link {
            targets.links.push(path);
        } else {
            targets.files.push(path);
        }
    }
    targets
}

/// `path` from the project `root`, with `/` between its names, as `exclude`
/// patterns are written and messages show it. A `root` spelled with `.` or
/// `..` is matched as written and then normalized, and one spelled another
/// way (in another case, or through a link to it) is found as the ancestor
/// of `path` that is the same place as `root`, as the host's file systems
/// compare names (`case`; `docs/en/specs/manifest.md`, "File layout"). The
/// rest of the path is kept as written: a link below the root is matched
/// and shown as the path the project uses, not as where it leads. A path
/// not under `root` is the path as written, with `/` between its names.
pub fn relative(root: &Path, path: &Path, case: NameCase) -> String {
    let from_root = path
        .strip_prefix(root)
        .or_else(|_| path.strip_prefix(paths::lexical(root)))
        .map(Path::to_path_buf)
        .ok()
        .or_else(|| {
            let ancestor = path.ancestors().find(|a| paths::same(a, root, case))?;
            path.strip_prefix(ancestor).ok().map(Path::to_path_buf)
        });
    match from_root {
        Some(from_root) => slashed(&from_root),
        None => as_written(path),
    }
}

/// `path`'s names, each as spelled, joined with `/`: for a relative path.
fn slashed(path: &Path) -> String {
    path.components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

/// `path` as written with `/` for `\`, its prefix and root kept as they are
/// (`C:/Users/...`), rather than joined with `/` as names.
fn as_written(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn glob(pattern: &str) -> Glob {
        Glob::parse(pattern).unwrap()
    }

    /// A path that spells the root in another case is relative to the root
    /// where the file system ignores case, and `exclude` matches it, so fmt
    /// leaves out a file the user excluded (#1231). Skipped where the other
    /// spelling does not open.
    ///
    /// Mutation: drop the fallback that finds the root among the path's
    /// ancestors; this test fails.
    #[test]
    fn a_path_spelling_the_root_in_another_case_is_relative_and_excluded() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("app");
        std::fs::create_dir_all(root.join("tools")).unwrap();
        std::fs::write(root.join("tools").join("m.c"), "").unwrap();
        let other = PathBuf::from(root.to_string_lossy().to_uppercase());
        if other == root || !other.join("tools").join("m.c").is_file() {
            return;
        }
        let path = other.join("tools").join("m.c");
        assert_eq!(relative(&root, &path, NameCase::Insensitive), "tools/m.c");
        let targets = select(
            &root,
            vec![path],
            &[glob("tools/*")],
            None,
            NameCase::Insensitive,
        );
        assert_eq!(targets, Targets::default());
    }

    /// A junction below the root is matched by `exclude` as the path the
    /// project uses, whichever way the root is spelled: the rest of the path
    /// is kept as written, not resolved (the review of #1231).
    ///
    /// Mutation: resolve the whole path with `paths::relative` in the
    /// fallback; this test fails.
    #[cfg(windows)]
    #[test]
    fn a_link_below_the_root_is_excluded_as_written() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("app");
        std::fs::create_dir_all(root.join("shared")).unwrap();
        std::fs::write(root.join("shared").join("m.c"), "").unwrap();
        let made = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(root.join("jd"))
            .arg(root.join("shared"))
            .output()
            .unwrap();
        assert!(made.status.success(), "{made:?}");
        let other = PathBuf::from(root.to_string_lossy().to_uppercase());
        for spelled in [&root, &other] {
            let path = spelled.join("jd").join("m.c");
            assert_eq!(relative(&root, &path, NameCase::Insensitive), "jd/m.c");
            let targets = select(
                &root,
                vec![path],
                &[glob("jd/*")],
                None,
                NameCase::Insensitive,
            );
            assert_eq!(targets, Targets::default(), "{}", spelled.display());
        }
    }

    /// A path not under the root is shown as written, its prefix and root
    /// kept, never joined with `/` as names (#1231).
    ///
    /// Mutation: join every component with `/` again; this test fails.
    #[test]
    fn a_path_outside_the_root_is_shown_as_written() {
        let (root, path, shown) = if cfg!(windows) {
            (r"D:\p", r"C:\elsewhere\x.c", "C:/elsewhere/x.c")
        } else {
            ("/p", "/elsewhere/x.c", "/elsewhere/x.c")
        };
        assert_eq!(
            relative(Path::new(root), Path::new(path), NameCase::host()),
            shown
        );
    }

    /// A pattern matches the path from the root, whatever the case on
    /// Windows, and the root may be spelled with `..`; what it does not
    /// match is kept in order.
    ///
    /// Mutation: match the absolute path, drop the lexical fallback for
    /// the root, or keep an excluded file; this test fails.
    #[test]
    fn exclude_matches_the_path_from_the_root() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("p");
        for file in ["src/main.cpp", "src/vendor/v.cpp", "tests/t.cpp"] {
            let path = root.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, "").unwrap();
        }
        let code: Vec<PathBuf> = ["src/main.cpp", "src/vendor/v.cpp", "tests/t.cpp"]
            .iter()
            .map(|f| root.join(f))
            .collect();
        let spelled = root.join("src").join("..");
        let targets = select(
            &spelled,
            code.clone(),
            &[glob("SRC/vendor/**")],
            None,
            NameCase::Insensitive,
        );
        assert_eq!(targets.files, [code[0].clone(), code[2].clone()]);
        assert!(targets.links.is_empty());
        assert_eq!(
            relative(&spelled, &code[2], NameCase::Insensitive),
            "tests/t.cpp"
        );
    }

    /// A file link is set apart from the files, not dropped.
    ///
    /// Mutation: keep links among the files, or drop them; this test
    /// fails.
    #[cfg(windows)]
    #[test]
    fn a_file_link_is_set_apart() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("src")).unwrap();
        let real = root.join("src/main.cpp");
        std::fs::write(&real, "").unwrap();
        let outside = tempfile::tempdir().unwrap();
        let target = outside.path().join("shared.cpp");
        std::fs::write(&target, "").unwrap();
        let link = root.join("src/shared.cpp");
        if std::os::windows::fs::symlink_file(&target, &link).is_err() {
            eprintln!("skipped: this account cannot make file links");
            return;
        }
        let targets = select(
            root,
            vec![real.clone(), link.clone()],
            &[],
            None,
            NameCase::Insensitive,
        );
        assert_eq!(targets.files, [real]);
        assert_eq!(targets.links, [link]);
    }

    /// A workspace's pattern matches the path from the workspace's root,
    /// not from the member's (`docs/en/specs/manifest.md`, "Inherited
    /// settings").
    ///
    /// Mutation: match the workspace's patterns from the member's root, or
    /// ignore them; this test fails.
    #[test]
    fn a_workspace_s_exclude_matches_from_its_root() {
        let dir = tempfile::tempdir().unwrap();
        let member = dir.path().join("engine");
        let code: Vec<PathBuf> = ["src/a.cpp", "gen/b.cpp"]
            .iter()
            .map(|f| member.join(f))
            .collect();
        let workspace = RootedExclude {
            root: dir.path().to_owned(),
            patterns: vec![glob("engine/gen/**"), glob("src/**")],
        };
        let targets = select(
            &member,
            code.clone(),
            &[],
            Some(&workspace),
            NameCase::Insensitive,
        );
        assert_eq!(targets.files, [code[0].clone()]);
    }
}
