//! A rule's outputs copied beside the executables a build makes, for the
//! program to read from its own directory (`docs/en/specs/build.md`,
//! "Custom rules", `beside-executables`): which go where, settled when the
//! build is planned, and copied once it has run, with what an earlier build
//! copied and this one does not removed.

use std::collections::BTreeMap;
use std::path::PathBuf;

use crate::error::BuildError;
use crate::graph::{Graph, StepKind};

/// The name of the list of what one package copied into one directory.
fn list_name(package: &str) -> String {
    format!(".cuno-beside-{package}")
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

/// What `graph`'s rule steps marked `beside-executables` copy into each
/// directory: `targets` gives, for each directory, the packages whose rules
/// it takes (a member's own, and its allowed dependencies'), and
/// `gen_dir` the output directory of a package's rules. Two packages placing
/// one path in one directory are refused, before anything runs.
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
    // The members of a workspace share the directory of the programs:
    // each directory's packages together, each once, so two members placing
    // one path there are seen.
    let mut by_dir: Vec<(&PathBuf, Vec<&String>)> = Vec::new();
    for (dir, packages) in targets {
        let at = match by_dir.iter().position(|(d, _)| *d == dir) {
            Some(at) => at,
            None => {
                by_dir.push((dir, Vec::new()));
                by_dir.len() - 1
            }
        };
        for package in packages {
            if !by_dir[at].1.contains(&package) {
                by_dir[at].1.push(package);
            }
        }
    }
    let mut out = Vec::new();
    for (dir, packages) in by_dir {
        // Who places each path in this directory, so a second is refused.
        let mut placed: BTreeMap<String, &str> = BTreeMap::new();
        for package in packages {
            let Some(files) = made.get(package.as_str()) else {
                continue;
            };
            for (relative, _) in files {
                match placed.get(relative) {
                    Some(first) if *first != package => {
                        return Err(BuildError::PlacedTwice {
                            path: relative.clone(),
                            packages: [(*first).to_owned(), package.clone()],
                        });
                    }
                    _ => {
                        placed.insert(relative.clone(), package);
                    }
                }
            }
            out.push(Placement {
                dir: dir.clone(),
                package: package.clone(),
                files: files.clone(),
            });
        }
    }
    Ok(out)
}

/// The files `placement`'s package copied into its directory before, as
/// its list says: none when there is no list.
fn listed(placement: &Placement) -> Vec<String> {
    std::fs::read_to_string(placement.dir.join(list_name(&placement.package)))
        .map(|text| text.lines().map(str::to_owned).collect())
        .unwrap_or_default()
}

/// Copies every placement's files, removes what its package copied before
/// and does not now, and writes its list of what it copied; a directory
/// whose package copies nothing and copied nothing is left alone.
pub(crate) fn place(placements: &[Placement]) -> Result<(), BuildError> {
    for placement in placements {
        let before = listed(placement);
        let now: Vec<&str> = placement.files.iter().map(|(r, _)| r.as_str()).collect();
        for stale in before.iter().filter(|r| !now.contains(&r.as_str())) {
            let file = placement.dir.join(stale);
            if let Err(e) = std::fs::remove_file(&file)
                && e.kind() != std::io::ErrorKind::NotFound
            {
                return Err(BuildError::NotPlaced {
                    file: file.display().to_string(),
                    reason: e.to_string(),
                });
            }
        }
        for (relative, from) in &placement.files {
            crate::recipe::place_copy(from, &placement.dir.join(relative))?;
        }
        let list = placement.dir.join(list_name(&placement.package));
        let text: String = now.iter().map(|r| format!("{r}\n")).collect();
        if !(text.is_empty() && before.is_empty()) {
            std::fs::create_dir_all(&placement.dir)
                .and_then(|()| std::fs::write(&list, text))
                .map_err(|e| BuildError::NotPlaced {
                    file: list.display().to_string(),
                    reason: e.to_string(),
                })?;
        }
    }
    Ok(())
}

/// The packages of `targets` whose placements are planned for a directory
/// but who copy nothing there now: their earlier copies are still removed.
pub(crate) fn emptied(
    targets: &[(PathBuf, Vec<String>)],
    placements: &[Placement],
) -> Vec<Placement> {
    let mut out = Vec::new();
    for (dir, packages) in targets {
        for package in packages {
            let planned = placements
                .iter()
                .any(|p| &p.dir == dir && &p.package == package);
            if !planned && dir.join(list_name(package)).is_file() {
                out.push(Placement {
                    dir: dir.clone(),
                    package: package.clone(),
                    files: Vec::new(),
                });
            }
        }
    }
    out
}
