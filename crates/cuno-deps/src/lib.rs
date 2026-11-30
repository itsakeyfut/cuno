//! Resolving cuno's dependencies: the graph of packages a package depends
//! on, read from each `Cuno.toml` and checked as
//! `docs/en/specs/dependencies.md`, "Resolution", says. The build receives
//! the result as data, through `cuno-cli` (`docs/en/specs/architecture.md`).

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use cuno_core::NameCase;
use cuno_core::paths::Place;
use cuno_manifest::{
    BuildTable, ConfigError, DependencySource, Loaded, Manifest, Project, ResolvedPackage,
    load_manifest, shown_path,
};

/// `root` with its dependencies resolved, each with its own, and the
/// warnings resolving gave: the settings of a dependency's that the root
/// overrides (`docs/en/specs/dependencies.md`, "Building together with
/// dependencies"). `case` is how the host compares file names, which decides
/// whether two paths are one package; `cwd` decides how files are shown.
pub fn resolve(
    root: ResolvedPackage,
    case: NameCase,
    cwd: &Path,
) -> Result<Loaded<ResolvedPackage>, ConfigError> {
    let mut graph = Graph {
        root_name: root.manifest.package.name.clone(),
        root_manifest: root.manifest.clone(),
        case,
        cwd,
        done: BTreeMap::new(),
        warnings: Vec::new(),
    };
    let mut chain = vec![root.manifest.package.name.clone()];
    let dependencies = graph.dependencies_of(&root, &mut chain)?;
    Ok(Loaded {
        value: ResolvedPackage {
            dependencies,
            ..root
        },
        warnings: graph.warnings,
    })
}

/// The walk over the graph.
struct Graph<'a> {
    root_name: String,
    root_manifest: Manifest,
    case: NameCase,
    cwd: &'a Path,
    /// Every package resolved so far, by name, with the package that first
    /// asked for it.
    done: BTreeMap<String, (Arc<ResolvedPackage>, String)>,
    warnings: Vec<cuno_manifest::ConfigWarning>,
}

impl Graph<'_> {
    /// The resolved direct dependencies of `package`, whose name ends
    /// `chain`, the packages that led to it.
    fn dependencies_of(
        &mut self,
        package: &ResolvedPackage,
        chain: &mut Vec<String>,
    ) -> Result<Vec<Arc<ResolvedPackage>>, ConfigError> {
        let mut out = Vec::new();
        for (name, dependency) in &package.manifest.dependencies {
            let asker = &package.manifest.package.name;
            let DependencySource::Path(path) = &dependency.source;
            if *name == self.root_name {
                return Err(error(
                    format!("{asker} depends on `{name}`, which is the name of the root package"),
                    "rename one of the packages",
                ));
            }
            if let Some(at) = chain.iter().position(|n| n == name) {
                let mut cycle = chain[at..].to_vec();
                cycle.push(name.clone());
                return Err(error(
                    format!("the dependencies form a cycle: {}", cycle.join(" -> ")),
                    "remove one of these dependencies",
                ));
            }
            if let Some((known, first)) = self.done.get(name) {
                if !Place::of(known.root(), self.case).same(&Place::of(path, self.case)) {
                    return Err(error(
                        format!(
                            "two different `{name}` are needed: {first} needs path {}, {asker} needs path {}",
                            shown_path(known.root(), self.cwd).display(),
                            shown_path(path, self.cwd).display()
                        ),
                        "make them depend on the same one",
                    ));
                }
                check_version(name, asker, dependency.version.as_ref(), known)?;
                out.push(Arc::clone(known));
                continue;
            }
            // Names that become one macro, one namespace or one directory
            // on Windows cannot meet in one build.
            let folded = fold(name);
            if let Some(other) = self
                .done
                .keys()
                .chain(std::iter::once(&self.root_name))
                .find(|other| fold(other) == folded)
            {
                return Err(error(
                    format!(
                        "`{name}` and `{other}` cannot both be in one build: their names differ only in case or in `-` and `_`"
                    ),
                    "rename one of the packages",
                ));
            }
            let loaded = load_manifest(&Project { root: path.clone() }, self.cwd)?;
            let manifest = loaded.value;
            if manifest.package.name != *name {
                return Err(error(
                    format!(
                        "{asker} names a dependency `{name}`, but the package at {} is `{}`",
                        shown_path(path, self.cwd).display(),
                        manifest.package.name
                    ),
                    format!("name it `{}` in [dependencies]", manifest.package.name),
                ));
            }
            if manifest.lib.is_none() {
                return Err(error(
                    format!(
                        "{asker} depends on `{name}`, which has no [lib] ({})",
                        shown_path(path, self.cwd).display()
                    ),
                    "a dependency must be a library package",
                ));
            }
            let manifest = self.as_dependency(manifest);
            let mut resolved = ResolvedPackage::new(path.clone(), manifest);
            chain.push(name.clone());
            resolved.dependencies = self.dependencies_of(&resolved, chain)?;
            chain.pop();
            let resolved = Arc::new(resolved);
            check_version(name, asker, dependency.version.as_ref(), &resolved)?;
            self.done
                .insert(name.clone(), (Arc::clone(&resolved), asker.clone()));
            out.push(resolved);
        }
        Ok(out)
    }

    /// A dependency's `manifest` as its build uses it: the root's profiles
    /// and its `runtime`, `exceptions` and `rtti` in every layer, with a
    /// warning for each the dependency set otherwise (`dependencies.md`,
    /// "Building together with dependencies").
    fn as_dependency(&mut self, mut manifest: Manifest) -> Manifest {
        let name = manifest.package.name.clone();
        let root = &self.root_manifest;
        let mut overridden: Vec<String> = Vec::new();
        let mut take = |own: &mut BuildTable, from: Option<&BuildTable>| {
            let empty = BuildTable::default();
            let from = from.unwrap_or(&empty);
            if own.runtime.is_some() && own.runtime != from.runtime {
                overridden.push(format!(
                    "`runtime = \"{}\"`",
                    own.runtime.map_or("", |r| r.as_str())
                ));
            }
            if own.exceptions.is_some() && own.exceptions != from.exceptions {
                overridden.push(format!(
                    "`exceptions = {}`",
                    own.exceptions.unwrap_or_default()
                ));
            }
            if own.rtti.is_some() && own.rtti != from.rtti {
                overridden.push(format!("`rtti = {}`", own.rtti.unwrap_or_default()));
            }
            own.runtime = from.runtime;
            own.exceptions = from.exceptions;
            own.rtti = from.rtti;
        };
        take(&mut manifest.build, Some(&root.build));
        for (os, table) in &mut manifest.platform {
            take(table, root.platform.get(os));
        }
        for (os, table) in &root.platform {
            manifest.platform.entry(*os).or_insert_with(|| BuildTable {
                runtime: table.runtime,
                exceptions: table.exceptions,
                rtti: table.rtti,
                ..BuildTable::default()
            });
        }
        for setting in overridden {
            self.warnings.push(warning(format!(
                "{name} sets {setting}, which the build of {} overrides",
                self.root_name
            )));
        }
        if !manifest.profiles.is_empty() || !manifest.profile_build.is_empty() {
            self.warnings.push(warning(format!(
                "{name} has [profile], which a dependency's build does not use"
            )));
        }
        // The root's profiles, and of its profile build tables only what
        // decides binary compatibility.
        manifest.profiles = root.profiles.clone();
        manifest.profile_build = root
            .profile_build
            .iter()
            .map(|(profile, table)| {
                (
                    *profile,
                    BuildTable {
                        runtime: table.runtime,
                        exceptions: table.exceptions,
                        rtti: table.rtti,
                        ..BuildTable::default()
                    },
                )
            })
            .collect();
        manifest
    }
}

/// `name` lower-cased with `-` as `_`: what `<NAME>_API`, a C++ namespace
/// and a Windows directory see.
fn fold(name: &str) -> String {
    name.to_ascii_lowercase().replace('-', "_")
}

/// Whether `package` satisfies the `version` its `asker` wrote.
fn check_version(
    name: &str,
    asker: &str,
    version: Option<&semver::VersionReq>,
    package: &ResolvedPackage,
) -> Result<(), ConfigError> {
    let have = &package.manifest.package.version;
    match version {
        Some(want) if !want.matches(have) => Err(error(
            format!("{asker} needs `{name}` {want}, but it is {have}"),
            format!("change the version {asker} asks for, or the package"),
        )),
        _ => Ok(()),
    }
}

/// A warning that names no place in a file.
fn warning(message: String) -> cuno_manifest::ConfigWarning {
    cuno_manifest::ConfigWarning {
        message,
        location: None,
    }
}

/// A resolution error: exit code 3, as every error in a package's
/// dependencies.
fn error(message: String, help: impl Into<String>) -> ConfigError {
    ConfigError {
        message,
        location: None,
        help: Some(help.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A directory of packages, each written as `(dir, Cuno.toml)`.
    fn packages(list: &[(&str, &str)]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for (name, toml) in list {
            std::fs::create_dir_all(dir.path().join(name)).unwrap();
            std::fs::write(dir.path().join(name).join("Cuno.toml"), toml).unwrap();
        }
        dir
    }

    /// A library package `name`, with `extra` after `[lib]`.
    fn lib(name: &str, extra: &str) -> String {
        format!("[package]\nname = \"{name}\"\nversion = \"1.2.0\"\n\n[lib]\n{extra}")
    }

    /// Resolves the package in `dir/app`.
    fn resolve_app(dir: &Path) -> Result<Loaded<ResolvedPackage>, ConfigError> {
        let root = dir.join("app");
        let manifest = load_manifest(&Project { root: root.clone() }, dir)
            .unwrap()
            .value;
        resolve(
            ResolvedPackage::new(root, manifest),
            NameCase::Insensitive,
            dir,
        )
    }

    const APP: &str = "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n";

    /// A graph of path dependencies resolves each package once, in build
    /// order: a package after everything it depends on.
    ///
    /// Mutation: visit a shared dependency twice, or list a package before
    /// its own dependency; this test fails.
    #[test]
    fn the_graph_comes_in_build_order() {
        let dir = packages(&[
            (
                "app",
                &format!(
                    "{APP}[dependencies]\ngeo = {{ path = \"../geo\" }}\nbase = {{ path = \"../base\" }}\n"
                ),
            ),
            (
                "geo",
                &lib("geo", "\n[dependencies]\nbase = { path = \"../base\" }\n"),
            ),
            ("base", &lib("base", "")),
        ]);
        let app = resolve_app(dir.path()).unwrap().value;
        let order: Vec<&str> = app
            .all_dependencies()
            .iter()
            .map(|p| p.manifest.package.name.as_str())
            .collect();
        assert_eq!(order, ["base", "geo"]);
    }

    /// Each refusal of "Resolution", as an error naming what clashes.
    ///
    /// Mutation: drop any one check; the row for it fails.
    #[test]
    fn a_graph_that_cannot_build_is_refused() {
        let cases: [(&[(&str, &str)], &str); 6] = [
            (
                &[
                    (
                        "app",
                        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n[dependencies]\nfmt = { path = \"../f\" }\n",
                    ),
                    (
                        "f",
                        "[package]\nname = \"other\"\nversion = \"1.0.0\"\n[lib]\n",
                    ),
                ],
                "app names a dependency `fmt`, but the package at",
            ),
            (
                &[
                    (
                        "app",
                        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n[dependencies]\nfmt = { path = \"../fmt\" }\n",
                    ),
                    ("fmt", "[package]\nname = \"fmt\"\nversion = \"1.0.0\"\n"),
                ],
                "app depends on `fmt`, which has no [lib]",
            ),
            (
                &[
                    (
                        "app",
                        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n[dependencies]\nfmt = { path = \"../fmt\", version = \"2\" }\n",
                    ),
                    (
                        "fmt",
                        "[package]\nname = \"fmt\"\nversion = \"1.0.0\"\n[lib]\n",
                    ),
                ],
                "app needs `fmt` ^2, but it is 1.0.0",
            ),
            (
                &[
                    (
                        "app",
                        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n[dependencies]\na = { path = \"../a\" }\n",
                    ),
                    (
                        "a",
                        "[package]\nname = \"a\"\nversion = \"1.0.0\"\n[lib]\n[dependencies]\nb = { path = \"../b\" }\n",
                    ),
                    (
                        "b",
                        "[package]\nname = \"b\"\nversion = \"1.0.0\"\n[lib]\n[dependencies]\na = { path = \"../a\" }\n",
                    ),
                ],
                "the dependencies form a cycle: a -> b -> a",
            ),
            (
                &[
                    (
                        "app",
                        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n[dependencies]\nmy-lib = { path = \"../x\" }\nmy_lib = { path = \"../y\" }\n",
                    ),
                    (
                        "x",
                        "[package]\nname = \"my-lib\"\nversion = \"1.0.0\"\n[lib]\n",
                    ),
                    (
                        "y",
                        "[package]\nname = \"my_lib\"\nversion = \"1.0.0\"\n[lib]\n",
                    ),
                ],
                "their names differ only in case or in `-` and `_`",
            ),
            (
                &[
                    (
                        "app",
                        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n[dependencies]\na = { path = \"../a\" }\nfmt = { path = \"../f1\" }\n",
                    ),
                    (
                        "a",
                        "[package]\nname = \"a\"\nversion = \"1.0.0\"\n[lib]\n[dependencies]\nfmt = { path = \"../f2\" }\n",
                    ),
                    (
                        "f1",
                        "[package]\nname = \"fmt\"\nversion = \"1.0.0\"\n[lib]\n",
                    ),
                    (
                        "f2",
                        "[package]\nname = \"fmt\"\nversion = \"1.0.0\"\n[lib]\n",
                    ),
                ],
                "two different `fmt` are needed",
            ),
        ];
        for (list, want) in cases {
            let dir = packages(list);
            let error = resolve_app(dir.path()).unwrap_err();
            assert!(error.message.contains(want), "{want}: {}", error.message);
            assert!(error.help.is_some(), "{want}");
        }
        let dir = packages(&[
            (
                "app",
                "[package]\nname = \"app\"\nversion = \"0.1.0\"\n[dependencies]\napp = { path = \"../x\" }\n",
            ),
            (
                "x",
                "[package]\nname = \"app\"\nversion = \"1.0.0\"\n[lib]\n",
            ),
        ]);
        let error = resolve_app(dir.path()).unwrap_err();
        assert!(
            error
                .message
                .contains("which is the name of the root package"),
            "{}",
            error.message
        );
    }

    /// A dependency builds with the root's profiles and its `runtime`,
    /// `exceptions` and `rtti`, in every layer; what it set otherwise, and
    /// its own `[profile]`, are warned about.
    ///
    /// Mutation: keep the dependency's runtime, skip a platform layer, keep
    /// its profiles, or warn about nothing; this test fails.
    #[test]
    fn the_root_decides_binary_compatibility() {
        let dir = packages(&[
            (
                "app",
                &format!(
                    "{APP}[build]\nruntime = \"static\"\n[platform.windows.build]\nrtti = false\n[profile.release]\nlto = true\n[dependencies]\nfmt = {{ path = \"../fmt\" }}\n"
                ),
            ),
            (
                "fmt",
                &lib(
                    "fmt",
                    "[build]\nruntime = \"dynamic\"\nexceptions = false\ndefines = [\"FMT_OWN\"]\n[profile.release]\nlto = false\n",
                ),
            ),
        ]);
        let loaded = resolve_app(dir.path()).unwrap();
        let fmt = &loaded.value.dependencies[0].manifest;
        assert_eq!(fmt.build.runtime, Some(cuno_manifest::Runtime::Static));
        assert_eq!(fmt.build.exceptions, None);
        assert_eq!(fmt.build.defines, Some(vec!["FMT_OWN".to_owned()]));
        assert_eq!(fmt.platform[&cuno_manifest::Os::Windows].rtti, Some(false));
        assert_eq!(fmt.profiles, loaded.value.manifest.profiles);
        let said: Vec<&str> = loaded.warnings.iter().map(|w| w.message.as_str()).collect();
        assert!(
            said.iter()
                .any(|w| w.contains("fmt sets `runtime = \"dynamic\"`")),
            "{said:?}"
        );
        assert!(
            said.iter()
                .any(|w| w.contains("fmt sets `exceptions = false`")),
            "{said:?}"
        );
        assert!(
            said.iter().any(|w| w.contains("fmt has [profile]")),
            "{said:?}"
        );
    }
}
