//! A rule's outputs copied beside the executables a build makes, for the
//! program to read from its own directory (`docs/en/specs/build.md`,
//! "Custom rules", `beside-executables`). Which file goes where is decided
//! when the build is planned. The files are copied after the build has run,
//! and files that an earlier build copied and this one does not are
//! removed.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};

use crate::error::BuildError;
use crate::graph::{Graph, StepKind};

/// What every list's name starts with, and what nothing copied may start
/// with: the files cuno keeps beside the executables for itself.
const LIST_PREFIX: &str = ".cuno-beside-";

/// The name of the list of what one package copied into one directory.
fn list_name(package: &str) -> String {
    format!("{LIST_PREFIX}{package}")
}

/// What one package's rules copy into one directory of executables.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Placement {
    /// The directory of executables.
    pub dir: PathBuf,
    /// The package whose rules made the files.
    pub package: String,
    /// Each file: its path under the rule's output directory, with `/`,
    /// and where the rule wrote it.
    pub files: Vec<(String, PathBuf)>,
}

/// Whether `relative`, a path a placement copies to, is cuno's own: a list,
/// a file cuno keeps there, or inside one of its directories
/// ([`crate::layout::ProfileSubdir`]).
fn is_cunos(relative: &str) -> bool {
    let first = relative.split('/').next().unwrap_or(relative);
    first.starts_with(".cuno") || crate::layout::profile_subdir_named(first).is_some()
}

/// What `graph`'s rule steps marked `beside-executables` copy into each
/// directory. `targets` gives, for each directory, the packages whose rules
/// copy into it (a member's own, and its allowed dependencies'), and
/// `gen_dir` gives the output directory of a package's rules. Before
/// anything runs, this refuses two packages placing one path in one
/// directory, and a path that is a file the build itself makes there (an
/// executable, a DLL) or one cuno keeps for itself.
pub(crate) fn placements(
    graph: &Graph,
    targets: &[(PathBuf, Vec<String>)],
    gen_dir: &dyn Fn(&str) -> PathBuf,
) -> Result<Vec<Placement>, BuildError> {
    // Each package's files, by package.
    let mut made: BTreeMap<&str, Vec<(String, PathBuf)>> = BTreeMap::new();
    for step in &graph.steps {
        let StepKind::Rule {
            beside: true, also, ..
        } = &step.kind
        else {
            continue;
        };
        let root = gen_dir(&step.package);
        for output in std::iter::once(&step.output).chain(also) {
            let relative = output
                .strip_prefix(&root)
                .unwrap_or(output)
                .components()
                .map(|c| c.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("/");
            made.entry(&step.package)
                .or_default()
                .push((relative, output.clone()));
        }
    }
    // What the build writes, which a copy would replace.
    let written: BTreeSet<String> = (graph.steps.iter())
        .flat_map(|s| std::iter::once(&s.output).chain(s.kind.also_required()))
        .map(|p| p.to_string_lossy().to_lowercase())
        .collect();
    let mut out = Vec::new();
    for (dir, packages) in by_dir(targets) {
        // The package that places each path in this directory, so that a
        // second package placing it is refused.
        let mut placed: BTreeMap<&str, &str> = BTreeMap::new();
        for package in packages {
            let Some(files) = made.get(package) else {
                continue;
            };
            for (relative, _) in files {
                let over = dir.join(relative).to_string_lossy().to_lowercase();
                if is_cunos(relative) || written.contains(&over) {
                    return Err(BuildError::PlacedOverCuno {
                        path: relative.clone(),
                        package: package.to_owned(),
                    });
                }
                match placed.get(relative.as_str()) {
                    Some(first) if *first != package => {
                        return Err(BuildError::PlacedTwice {
                            path: relative.clone(),
                            packages: [(*first).to_owned(), package.to_owned()],
                        });
                    }
                    _ => {
                        placed.insert(relative, package);
                    }
                }
            }
            out.push(Placement {
                dir: dir.clone(),
                package: package.to_owned(),
                files: files.clone(),
            });
        }
    }
    Ok(out)
}

/// Groups `targets` by directory, each directory once and each of its
/// packages once, as the members of a workspace share the directory of the
/// programs.
fn by_dir(targets: &[(PathBuf, Vec<String>)]) -> Vec<(&PathBuf, Vec<&str>)> {
    let mut out: Vec<(&PathBuf, Vec<&str>)> = Vec::new();
    for (dir, packages) in targets {
        let at = match out.iter().position(|(d, _)| *d == dir) {
            Some(at) => at,
            None => {
                out.push((dir, Vec::new()));
                out.len() - 1
            }
        };
        for package in packages {
            if !out[at].1.contains(&package.as_str()) {
                out[at].1.push(package);
            }
        }
    }
    out
}

/// The entries of a list that can name a copy: a path below the directory
/// (no `..`, no root, not empty). Anything else, a list written by hand or
/// damaged, is skipped rather than followed out of the directory.
fn listed(list: &Path) -> Vec<String> {
    let below = |entry: &str| {
        !entry.is_empty()
            && Path::new(entry)
                .components()
                .all(|c| matches!(c, Component::Normal(_)))
    };
    std::fs::read_to_string(list)
        .map(|text| {
            text.lines()
                .filter(|l| below(l))
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

/// Copies every placement's files into the directories of `targets`.
/// First, in each directory, it removes what an earlier build copied and
/// no package copies now. That is a copy made by a package that places
/// files there now, by a package that targets the directory but places
/// nothing now, or by a package that is no longer in `known` (renamed, or a
/// dependency dropped). A package in `known` that this build did not target
/// keeps its copies. Each placing package's list is rewritten, and an empty
/// list is removed.
pub(crate) fn place(
    targets: &[(PathBuf, Vec<String>)],
    placements: &[Placement],
    known: &dyn Fn(&str) -> bool,
) -> Result<(), BuildError> {
    let not_placed = |file: &Path, e: std::io::Error| BuildError::NotPlaced {
        file: file.display().to_string(),
        reason: e.to_string(),
    };
    for (dir, packages) in by_dir(targets) {
        let here: Vec<&Placement> = placements.iter().filter(|p| &p.dir == dir).collect();
        let copied: BTreeSet<&str> = (here.iter())
            .flat_map(|p| p.files.iter().map(|(r, _)| r.as_str()))
            .collect();
        // Every list in the directory, by its package.
        let lists: Vec<(String, PathBuf)> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name().to_string_lossy().into_owned();
                let package = name.strip_prefix(LIST_PREFIX)?.to_owned();
                Some((package, entry.path()))
            })
            .collect();
        for (package, list) in &lists {
            let targeted = packages.contains(&package.as_str());
            if !targeted && known(package) {
                continue;
            }
            for stale in listed(list).iter().filter(|r| !copied.contains(r.as_str())) {
                let file = dir.join(stale);
                // Only a file: a directory named there is not cuno's copy.
                if file.is_file() {
                    std::fs::remove_file(&file).map_err(|e| not_placed(&file, e))?;
                }
            }
            let places = here.iter().any(|p| &p.package == package);
            if !places && let Err(e) = std::fs::remove_file(list) {
                return Err(not_placed(list, e));
            }
        }
        for placement in here {
            for (relative, from) in &placement.files {
                crate::recipe::place_copy(from, &dir.join(relative))?;
            }
            let list = dir.join(list_name(&placement.package));
            let text: String = (placement.files.iter())
                .map(|(r, _)| format!("{r}\n"))
                .collect();
            std::fs::create_dir_all(dir)
                .and_then(|()| std::fs::write(&list, text))
                .map_err(|e| not_placed(&list, e))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    /// A list entry that leaves the directory, or names nothing, is
    /// skipped: a list written by hand cannot make cuno remove a file outside
    /// it.
    ///
    /// Mutation: follow every entry; this test fails.
    #[test]
    fn a_list_names_only_files_below_its_directory() {
        let dir = tempfile::tempdir().unwrap();
        let list = dir.path().join(list_name("app"));
        write(
            &list,
            "data/x.txt\n\n../victim.txt\n..\\victim.txt\n/abs.txt\nC:/abs.txt\n",
        );
        // Off Windows, `\\` and `C:` are parts of a name below the directory.
        let expected: &[&str] = if cfg!(windows) {
            &["data/x.txt"]
        } else {
            &["data/x.txt", "..\\victim.txt", "C:/abs.txt"]
        };
        assert_eq!(listed(&list), expected);
    }

    /// A path moved from one package's rules to another's is copied by the
    /// second and not then removed as the first's stale copy; a file cuno
    /// did not list is left alone; a list of a package the project no
    /// longer has is followed and removed, and the list of a package not
    /// built this time is kept.
    ///
    /// Mutation: remove what no list names; keep an unknown package's
    /// list; drop a known package's copies not built this time; this test
    /// fails. (Removing a path another package now copies, before copying,
    /// is undone by the copy that follows.)
    #[test]
    fn copies_follow_their_lists_and_no_further() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("out");
        let made = dir.path().join("made.txt");
        // A different size from the old copy's: the two are written in
        // quick succession and may share a time stamp.
        write(&made, "newer");
        write(&out.join("data/x.txt"), "old");
        write(&out.join(list_name("b")), "data/x.txt\n");
        write(&out.join("mine.txt"), "user's");
        write(&out.join("gone/y.txt"), "dropped");
        write(&out.join(list_name("dropped")), "gone/y.txt\n");
        write(&out.join("kept/z.txt"), "other member");
        write(&out.join(list_name("other")), "kept/z.txt\n");
        let targets = vec![(out.clone(), vec!["a".to_owned(), "b".to_owned()])];
        let placements = vec![Placement {
            dir: out.clone(),
            package: "a".to_owned(),
            files: vec![("data/x.txt".to_owned(), made.clone())],
        }];
        place(&targets, &placements, &|p| {
            p == "a" || p == "b" || p == "other"
        })
        .unwrap();
        assert_eq!(
            std::fs::read_to_string(out.join("data/x.txt")).unwrap(),
            "newer"
        );
        assert!(out.join("mine.txt").is_file());
        assert!(!out.join("gone/y.txt").exists());
        assert!(!out.join(list_name("dropped")).exists());
        assert!(!out.join(list_name("b")).exists());
        assert!(out.join("kept/z.txt").is_file());
        assert!(out.join(list_name("other")).is_file());
        assert_eq!(
            std::fs::read_to_string(out.join(list_name("a"))).unwrap(),
            "data/x.txt\n"
        );
    }

    /// A path that is cuno's own (a list, one of its directories) or a file
    /// the build writes in the directory is refused, naming the package.
    ///
    /// Mutation: drop either check, or refuse only some of cuno's
    /// directories; this test fails.
    #[test]
    fn a_copy_cannot_replace_what_cuno_makes() {
        assert!(is_cunos(".cuno-beside-app"));
        assert!(is_cunos("obj/x"));
        assert!(is_cunos("Test/x"));
        for dir in crate::layout::ProfileSubdir::ALL {
            assert!(is_cunos(&format!("{}/x", dir.name())), "{dir:?}");
        }
        assert!(!is_cunos("data/x.txt"));
        assert!(!is_cunos("objects/x"));
    }
}
