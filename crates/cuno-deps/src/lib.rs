//! Resolving cuno's dependencies: the graph of packages a package depends
//! on, read from each `Cuno.toml` and checked as
//! `docs/en/specs/dependencies.md`, "Resolution", says. The build receives
//! the result as data, through `cuno-cli` (`docs/en/specs/architecture.md`).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use cuno_core::NameCase;
use cuno_core::paths::Place;
use cuno_manifest::{
    BuildTable, ConfigError, ConfigWarning, Dependency, DependencySource, Loaded, Location,
    MANIFEST, Manifest, Os, Project, ResolvedPackage, Runtime, load_manifest, shown_path,
};

/// `root` with its dependencies resolved, each with its own, and the
/// warnings resolving gave: the settings of a dependency's that the root
/// overrides (`docs/en/specs/dependencies.md`, "Building together with
/// dependencies"). `case` is how the host compares file names, which decides
/// whether two paths are one package; `os` is the OS the build targets,
/// whose `[platform.<OS>.build]` is used; `cwd` decides how files are shown.
pub fn resolve(
    root: ResolvedPackage,
    case: NameCase,
    os: Os,
    cwd: &Path,
) -> Result<Loaded<ResolvedPackage>, ConfigError> {
    let mut resolver = Resolver {
        root_name: root.manifest.package.name.clone(),
        root_dir: root.root().to_owned(),
        root_manifest: root.manifest.clone(),
        case,
        os,
        cwd,
        done: BTreeMap::new(),
        warnings: Vec::new(),
    };
    let mut chain = vec![root.manifest.package.name.clone()];
    let dependencies = resolver.dependencies_of(&root, &mut chain)?;
    Ok(Loaded {
        value: ResolvedPackage {
            dependencies,
            ..root
        },
        warnings: resolver.warnings,
    })
}

/// The state of one resolution: the root it is for, and what it has found.
struct Resolver<'a> {
    root_name: String,
    root_dir: PathBuf,
    root_manifest: Manifest,
    case: NameCase,
    os: Os,
    cwd: &'a Path,
    /// Every package resolved so far, by name, with the package that first
    /// depended on it.
    done: BTreeMap<String, (Arc<ResolvedPackage>, String)>,
    warnings: Vec<ConfigWarning>,
}

impl Resolver<'_> {
    /// The resolved direct dependencies of `package`, whose name ends
    /// `chain`, the packages that led to it from the root.
    fn dependencies_of(
        &mut self,
        package: &ResolvedPackage,
        chain: &mut Vec<String>,
    ) -> Result<Vec<Arc<ResolvedPackage>>, ConfigError> {
        let mut out = Vec::new();
        let dependent = &package.manifest.package.name;
        for (name, dependency) in &package.manifest.dependencies {
            // Irrefutable while a path is the only source: a new source has
            // to say here how its directory is found.
            let DependencySource::Path(path) = &dependency.source;
            let entry = Entry {
                name,
                dependency,
                path,
                cwd: self.cwd,
            };
            if *name == self.root_name {
                return Err(entry.error(
                    "names the package being built",
                    "rename one of the packages",
                ));
            }
            if self.same_place(path, &self.root_dir) {
                return Err(entry.error(
                    format!("points at {}, the package being built", entry.shown()),
                    "a package cannot depend on itself",
                ));
            }
            if let Some(at) = chain.iter().position(|n| n == name) {
                let mut cycle = chain[at..].to_vec();
                cycle.push(name.clone());
                return Err(error(
                    Some(&dependency.location),
                    format!("the dependencies form a cycle: {}", cycle.join(" -> ")),
                    "remove one of these dependencies",
                ));
            }
            if let Some((known, first)) = self.done.get(name) {
                if !self.same_place(known.root(), path) {
                    return Err(error(
                        Some(&dependency.location),
                        format!(
                            "two different `{name}` are needed: {first} needs path {}, {dependent} needs path {}",
                            shown_path(known.root(), self.cwd).display(),
                            entry.shown()
                        ),
                        format!("make {first} and {dependent} depend on the same `{name}`"),
                    ));
                }
                entry.check_version(known)?;
                out.push(Arc::clone(known));
                continue;
            }
            // Names that become one macro or one directory on Windows
            // cannot meet in one build (`dependencies.md`, "Resolution"):
            // against every package found so far, and those on the way here,
            // the root included.
            let folded = fold_name(name);
            if let Some(other) = chain
                .iter()
                .chain(self.done.keys())
                .find(|other| fold_name(other) == folded)
            {
                return Err(entry.error(
                    format!(
                        "cannot be in one build with `{other}`: their names differ only in case or in `-` and `_`"
                    ),
                    "rename one of the packages",
                ));
            }
            if !path.join(MANIFEST).is_file() {
                return Err(entry.error(
                    format!("points at {}, which has no {MANIFEST}", entry.shown()),
                    "point `path` at the directory of a package",
                ));
            }
            let manifest = load_manifest(&Project { root: path.clone() }, self.cwd)?.value;
            if manifest.package.name != *name {
                return Err(entry.error(
                    format!(
                        "points at {}, whose package is `{}`",
                        entry.shown(),
                        manifest.package.name
                    ),
                    format!("name it `{}` in [dependencies]", manifest.package.name),
                ));
            }
            if manifest.lib.is_none() {
                return Err(entry.error(
                    format!("points at {}, which has no [lib]", entry.shown()),
                    "a dependency must be a library package",
                ));
            }
            let manifest = self.as_dependency(manifest);
            let mut resolved = ResolvedPackage::new(path.clone(), manifest);
            chain.push(name.clone());
            resolved.dependencies = self.dependencies_of(&resolved, chain)?;
            chain.pop();
            let resolved = Arc::new(resolved);
            entry.check_version(&resolved)?;
            self.done
                .insert(name.clone(), (Arc::clone(&resolved), dependent.clone()));
            out.push(resolved);
        }
        Ok(out)
    }

    /// Whether `a` and `b` are one directory, as the host compares names.
    fn same_place(&self, a: &Path, b: &Path) -> bool {
        Place::of(a, self.case).same(&Place::of(b, self.case))
    }

    /// A dependency's `manifest` as its build uses it: the root's profiles
    /// and its `runtime`, `exceptions` and `rtti` in every layer, with a
    /// warning for each value of the dependency's that differs from the
    /// root's in a layer the build uses, and for each profile it has
    /// (`dependencies.md`, "Building together with dependencies").
    fn as_dependency(&mut self, mut manifest: Manifest) -> Manifest {
        let name = manifest.package.name.clone();
        let root = &self.root_manifest;
        let (own, roots) = (
            Compatibility::of(&manifest, self.os),
            Compatibility::of(root, self.os),
        );
        let mut overridden = Vec::new();
        // The root's value where it sets none is the default.
        let runtime = roots.runtime.unwrap_or(Runtime::Dynamic);
        if let Some(v) = own.runtime
            && v != runtime
        {
            overridden.push(format!(
                "`runtime = \"{}\"`, which the build of {} overrides with \"{}\"",
                v.as_str(),
                self.root_name,
                runtime.as_str()
            ));
        }
        for (key, own, root) in [
            ("exceptions", own.exceptions, roots.exceptions),
            ("rtti", own.rtti, roots.rtti),
        ] {
            let root = root.unwrap_or(true);
            if let Some(v) = own
                && v != root
            {
                overridden.push(format!(
                    "`{key} = {v}`, which the build of {} overrides with {root}",
                    self.root_name
                ));
            }
        }
        for setting in overridden {
            self.warnings
                .push(warning(format!("{name} sets {setting}")));
        }
        // A `[profile.<name>.build]` is recorded with its `[profile.<name>]`.
        for profile in manifest.profiles.keys() {
            self.warnings.push(warning(format!(
                "{name} has [profile.{}], which a dependency's build does not use",
                profile.as_str()
            )));
        }

        manifest.build = with_root(std::mem::take(&mut manifest.build), Some(&root.build));
        let oses: BTreeSet<Os> = manifest
            .platform
            .keys()
            .chain(root.platform.keys())
            .copied()
            .collect();
        for os in oses {
            let own = manifest.platform.remove(&os).unwrap_or_default();
            manifest
                .platform
                .insert(os, with_root(own, root.platform.get(&os)));
        }
        // The root's profiles, and of its profile build tables only what
        // decides binary compatibility.
        manifest.profiles = root.profiles.clone();
        manifest.profile_build = root
            .profile_build
            .iter()
            .map(|(profile, table)| (*profile, with_root(BuildTable::default(), Some(table))))
            .collect();
        manifest
    }
}

/// One entry of a package's `[dependencies]`, for the errors about it,
/// which name it and the `Cuno.toml` it is written in
/// (`dependencies.md`, "When sources are fetched and what is used").
struct Entry<'a> {
    name: &'a str,
    dependency: &'a Dependency,
    path: &'a Path,
    cwd: &'a Path,
}

impl Entry<'_> {
    /// The directory it points at, as shown: `.` for the current one,
    /// which [`shown_path`] writes empty.
    fn shown(&self) -> String {
        match shown_path(self.path, self.cwd).display().to_string() {
            shown if shown.is_empty() => ".".to_owned(),
            shown => shown,
        }
    }

    /// The error `` `dependencies.<name>` in <file> <what> ``, at the entry.
    fn error(&self, what: impl std::fmt::Display, help: impl Into<String>) -> ConfigError {
        error(
            Some(&self.dependency.location),
            format!(
                "`dependencies.{}` in {} {what}",
                self.name,
                self.dependency.location.file.display()
            ),
            help,
        )
    }

    /// Whether `package` satisfies the entry's `version`.
    fn check_version(&self, package: &ResolvedPackage) -> Result<(), ConfigError> {
        let have = &package.manifest.package.version;
        match &self.dependency.version {
            Some(want) if !want.matches(have) => Err(self.error(
                format!("needs {want}, but `{}` is {have}", self.name),
                "change `version` there, or the package",
            )),
            _ => Ok(()),
        }
    }
}

/// The `runtime`, `exceptions` and `rtti` a manifest sets in the layers a
/// build for one OS uses outside a profile: `[build]`, then
/// `[platform.<OS>.build]`.
struct Compatibility {
    runtime: Option<Runtime>,
    exceptions: Option<bool>,
    rtti: Option<bool>,
}

impl Compatibility {
    fn of(manifest: &Manifest, os: Os) -> Compatibility {
        let platform = manifest.platform.get(&os);
        let build = &manifest.build;
        Compatibility {
            runtime: platform.and_then(|t| t.runtime).or(build.runtime),
            exceptions: platform.and_then(|t| t.exceptions).or(build.exceptions),
            rtti: platform.and_then(|t| t.rtti).or(build.rtti),
        }
    }
}

/// `own`, a layer of a dependency's, with the keys that decide binary
/// compatibility taken from `root`, the root's same layer. Every field is
/// named, so a key added to `[build]` does not compile until it is placed
/// on one side or the other.
fn with_root(own: BuildTable, root: Option<&BuildTable>) -> BuildTable {
    let BuildTable {
        warnings,
        warnings_as_errors,
        defines,
        include_dirs,
        links,
        lib_dirs,
        link_flags,
        runtime: _,
        exceptions: _,
        rtti: _,
    } = own;
    let empty = BuildTable::default();
    let root = root.unwrap_or(&empty);
    BuildTable {
        warnings,
        warnings_as_errors,
        defines,
        include_dirs,
        links,
        lib_dirs,
        link_flags,
        runtime: root.runtime,
        exceptions: root.exceptions,
        rtti: root.rtti,
    }
}

/// `name` lower-cased with `-` as `_`: two names alike in this make one
/// `<NAME>_API` and, on Windows, one directory (`dependencies.md`,
/// "Resolution").
fn fold_name(name: &str) -> String {
    name.to_ascii_lowercase().replace('-', "_")
}

/// A warning that names no place in a file.
fn warning(message: String) -> ConfigWarning {
    ConfigWarning {
        message,
        location: None,
    }
}

/// A resolution error: exit code 3, as every error in a package's
/// dependencies, at the entry that `location` names.
fn error(location: Option<&Location>, message: String, help: impl Into<String>) -> ConfigError {
    ConfigError {
        message,
        location: location.cloned(),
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

    /// A library package `name` at 1.0.0, with `extra` after `[lib]`.
    fn lib(name: &str, extra: &str) -> String {
        format!("[package]\nname = \"{name}\"\nversion = \"1.0.0\"\n\n[lib]\n{extra}")
    }

    /// The package `app`, with `extra` after `[package]`.
    fn app(extra: &str) -> String {
        format!("[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n{extra}")
    }

    /// Resolves the package in `dir/<root>` for Windows, on a host whose
    /// file names compare as `case`.
    fn resolve_in(
        dir: &Path,
        root: &str,
        case: NameCase,
    ) -> Result<Loaded<ResolvedPackage>, ConfigError> {
        let root = dir.join(root);
        let manifest = load_manifest(&Project { root: root.clone() }, dir)
            .unwrap()
            .value;
        resolve(ResolvedPackage::new(root, manifest), case, Os::Windows, dir)
    }

    /// Resolves the package in `dir/app`.
    fn resolve_app(dir: &Path) -> Result<Loaded<ResolvedPackage>, ConfigError> {
        resolve_in(dir, "app", NameCase::Insensitive)
    }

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
                &app(
                    "[dependencies]\ngeo = { path = \"../geo\" }\nbase = { path = \"../base\" }\n",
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
            .dependencies_in_build_order()
            .iter()
            .map(|p| p.manifest.package.name.as_str())
            .collect();
        assert_eq!(order, ["base", "geo"]);
    }

    /// One package reached by two spellings of its directory, through
    /// `..` and in another case, is one package.
    ///
    /// Mutation: compare the paths as written; this test fails.
    #[test]
    fn one_directory_spelled_twice_is_one_package() {
        let dir = packages(&[
            (
                "app",
                &app("[dependencies]\na = { path = \"../a\" }\nfmt = { path = \"../fmt\" }\n"),
            ),
            (
                "a",
                &lib("a", "\n[dependencies]\nfmt = { path = \"../x/../FMT\" }\n"),
            ),
            ("fmt", &lib("fmt", "")),
        ]);
        let app = resolve_app(dir.path()).unwrap().value;
        assert_eq!(app.dependencies_in_build_order().len(), 2);
    }

    /// Each refusal of "Resolution" and of how a dependency is written: an
    /// error naming the entry and the `Cuno.toml` it is written in, at its
    /// line, with a help.
    ///
    /// Mutation: drop any one check, check a `version` only on the first
    /// visit, fold names without lower-casing them, or compare a name with
    /// the packages found so far but not those on the way to it; the row
    /// for it fails.
    #[test]
    fn a_graph_that_cannot_build_is_refused() {
        let cases: &[(&[(&str, &str)], &str)] = &[
            (
                &[
                    ("app", &app("[dependencies]\nfmt = { path = \"../f\" }\n")),
                    ("f", &lib("other", "")),
                ],
                "`dependencies.fmt` in app\\Cuno.toml points at f, whose package is `other`",
            ),
            (
                &[
                    ("app", &app("[dependencies]\nfmt = { path = \"../fmt\" }\n")),
                    ("fmt", "[package]\nname = \"fmt\"\nversion = \"1.0.0\"\n"),
                ],
                "`dependencies.fmt` in app\\Cuno.toml points at fmt, which has no [lib]",
            ),
            (
                &[
                    (
                        "app",
                        &app("[dependencies]\nfmt = { path = \"../none\" }\n"),
                    ),
                    ("fmt", &lib("fmt", "")),
                ],
                "`dependencies.fmt` in app\\Cuno.toml points at none, which has no Cuno.toml",
            ),
            (
                &[
                    (
                        "app",
                        &app("[dependencies]\nfmt = { path = \"../fmt\", version = \"2\" }\n"),
                    ),
                    ("fmt", &lib("fmt", "")),
                ],
                "`dependencies.fmt` in app\\Cuno.toml needs ^2, but `fmt` is 1.0.0",
            ),
            // The second package to ask for `c` asks for a version it is
            // not: `b` resolves it first.
            (
                &[
                    (
                        "app",
                        &app(
                            "[dependencies]\nb = { path = \"../b\" }\nc = { path = \"../c\", version = \"2\" }\n",
                        ),
                    ),
                    (
                        "b",
                        &lib("b", "\n[dependencies]\nc = { path = \"../c\" }\n"),
                    ),
                    ("c", &lib("c", "")),
                ],
                "`dependencies.c` in app\\Cuno.toml needs ^2, but `c` is 1.0.0",
            ),
            (
                &[
                    ("app", &app("[dependencies]\na = { path = \"../a\" }\n")),
                    (
                        "a",
                        &lib("a", "\n[dependencies]\nb = { path = \"../b\" }\n"),
                    ),
                    (
                        "b",
                        &lib("b", "\n[dependencies]\na = { path = \"../a\" }\n"),
                    ),
                ],
                "the dependencies form a cycle: a -> b -> a",
            ),
            (
                &[
                    (
                        "app",
                        &app(
                            "[dependencies]\nmy-lib = { path = \"../x\" }\nmy_lib = { path = \"../y\" }\n",
                        ),
                    ),
                    ("x", &lib("my-lib", "")),
                    ("y", &lib("my_lib", "")),
                ],
                "`dependencies.my_lib` in app\\Cuno.toml cannot be in one build with `my-lib`",
            ),
            (
                &[
                    (
                        "app",
                        &app(
                            "[dependencies]\nFmt = { path = \"../x\" }\nfmt = { path = \"../y\" }\n",
                        ),
                    ),
                    ("x", &lib("Fmt", "")),
                    ("y", &lib("fmt", "")),
                ],
                "`dependencies.fmt` in app\\Cuno.toml cannot be in one build with `Fmt`",
            ),
            // One a dependency of the other: the first is still on the way.
            (
                &[
                    ("app", &app("[dependencies]\na-b = { path = \"../x\" }\n")),
                    (
                        "x",
                        &lib("a-b", "\n[dependencies]\na_b = { path = \"../y\" }\n"),
                    ),
                    ("y", &lib("a_b", "")),
                ],
                "`dependencies.a_b` in x\\Cuno.toml cannot be in one build with `a-b`",
            ),
            (
                &[
                    ("app", &app("[dependencies]\nApp = { path = \"../x\" }\n")),
                    ("x", &lib("App", "")),
                ],
                "`dependencies.App` in app\\Cuno.toml cannot be in one build with `app`",
            ),
            (
                &[
                    (
                        "app",
                        &app(
                            "[dependencies]\na = { path = \"../a\" }\nfmt = { path = \"../f1\" }\n",
                        ),
                    ),
                    (
                        "a",
                        &lib("a", "\n[dependencies]\nfmt = { path = \"../f2\" }\n"),
                    ),
                    ("f1", &lib("fmt", "")),
                    ("f2", &lib("fmt", "")),
                ],
                "two different `fmt` are needed: a needs path f2, app needs path f1",
            ),
            (
                &[
                    ("app", &app("[dependencies]\napp = { path = \"../x\" }\n")),
                    ("x", &lib("app", "")),
                ],
                "`dependencies.app` in app\\Cuno.toml names the package being built",
            ),
            (
                &[("app", &app("[dependencies]\nself = { path = \".\" }\n"))],
                "`dependencies.self` in app\\Cuno.toml points at app, the package being built",
            ),
        ];
        for (list, want) in cases {
            let dir = packages(list);
            let error = resolve_app(dir.path()).unwrap_err();
            assert!(
                error.message.contains(want),
                "{want}\n  got: {}",
                error.message
            );
            assert!(error.help.is_some(), "{want}");
            let location = error.location.as_ref().expect(want);
            assert!(
                location.file.ends_with("Cuno.toml") && location.line > 1,
                "{want}: {location:?}"
            );
        }
    }

    /// A dependency builds with the root's profiles and its `runtime`,
    /// `exceptions` and `rtti`, in every layer; a value of its own that
    /// differs from the root's, in a layer the build uses, and each profile
    /// it has, are warned about, and nothing else.
    ///
    /// Mutation: keep the dependency's value in `[build]` or a platform
    /// layer, leave a root's platform layer out, keep its profiles, warn
    /// about an unused layer or a value the same as the root's, leave a
    /// warning out, or word one otherwise; this test fails.
    #[test]
    fn the_root_decides_binary_compatibility() {
        let dir = packages(&[
            (
                "app",
                &app(
                    "[build]\nruntime = \"static\"\n\n[platform.windows.build]\nrtti = false\n\n[profile.release]\nlto = true\n\n[profile.release.build]\ndefines = [\"ROOT\"]\nexceptions = false\n\n[dependencies]\nfmt = { path = \"../fmt\" }\n",
                ),
            ),
            (
                "fmt",
                &lib(
                    "fmt",
                    "\n[build]\nruntime = \"dynamic\"\nexceptions = false\ndefines = [\"FMT_OWN\"]\n\n[platform.windows.build]\nruntime = \"static\"\nrtti = true\n\n[platform.linux.build]\nruntime = \"dynamic\"\n\n[profile.release]\nlto = false\n\n[profile.dev.build]\ndefines = [\"X\"]\n",
                ),
            ),
        ]);
        let loaded = resolve_app(dir.path()).unwrap();
        let fmt = &loaded.value.dependencies[0].manifest;
        assert_eq!(fmt.build.runtime, Some(Runtime::Static));
        assert_eq!(fmt.build.exceptions, None);
        assert_eq!(fmt.build.defines, Some(vec!["FMT_OWN".to_owned()]));
        let windows = &fmt.platform[&Os::Windows];
        assert_eq!((windows.runtime, windows.rtti), (None, Some(false)));
        assert_eq!(fmt.platform[&Os::Linux].runtime, None);
        assert_eq!(fmt.profiles, loaded.value.manifest.profiles);
        let release = &fmt.profile_build[&cuno_manifest::Profile::Release];
        assert_eq!((&release.defines, release.exceptions), (&None, Some(false)));
        let said: Vec<&str> = loaded.warnings.iter().map(|w| w.message.as_str()).collect();
        // Windows' runtime is the root's, and Linux's layer is not built.
        assert_eq!(
            said,
            [
                "fmt sets `exceptions = false`, which the build of app overrides with true",
                "fmt sets `rtti = true`, which the build of app overrides with false",
                "fmt has [profile.dev], which a dependency's build does not use",
                "fmt has [profile.release], which a dependency's build does not use",
            ]
        );
        let dir = packages(&[
            ("app", &app("[dependencies]\nfmt = { path = \"../fmt\" }\n")),
            ("fmt", &lib("fmt", "\n[build]\nruntime = \"static\"\n")),
        ]);
        let said: Vec<String> = resolve_app(dir.path())
            .unwrap()
            .warnings
            .into_iter()
            .map(|w| w.message)
            .collect();
        assert_eq!(
            said,
            ["fmt sets `runtime = \"static\"`, which the build of app overrides with \"dynamic\""]
        );
    }
}
