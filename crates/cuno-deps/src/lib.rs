//! Resolving cuno's dependencies: the graph of packages a package depends
//! on, read from each `Cuno.toml` and checked as
//! `docs/en/specs/dependencies.md`, "Resolution", says, with Git sources
//! fetched into the cache and pinned in `Cuno.lock`. The build receives the
//! result as data, through `cuno-cli` (`docs/en/specs/architecture.md`).

mod cache;
mod git;
mod id;
mod lock;
mod recipe;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use cuno_core::paths::Place;
use cuno_core::{Env, NameCase, Shell};
use cuno_manifest::{
    ConfigError, ConfigWarning, Dependency, DependencySource, LibKind, Location, MANIFEST,
    Manifest, Os, PackageKind, Project, RecipeBuild, ResolvedPackage, load_manifest,
    parse_manifest, shown_path,
};
use cuno_toolchain::Runner;

pub use cache::Network;

/// What `Cuno.lock` records as the index of a recipe dependency: cuno's
/// recipe index, whichever copy of it was read.
const CUNO_INDEX: &str = "cuno";
pub use git::{GIT_TIMEOUT, Git, GitFailure};
pub use lock::LOCKFILE;

use cache::{Archived, Cache, Expected, Wanted};
pub use cuno_fetch::Sha256Digest;
pub use id::CommitId;
pub use lock::{Lock, LockedPackage, LockedSource};

/// What resolving may do to `Cuno.lock` (`docs/en/specs/dependencies.md`,
/// "When sources are fetched and what is used").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LockMode {
    /// Write it when the graph differs from it.
    Write,
    /// `--locked`: a graph that differs from it is an error.
    Locked,
    /// Decide what it would be, and leave the writing to the command, with
    /// [`write_lockfile`]: `cuno add` and `cuno remove`, which write
    /// `Cuno.toml` first, so that a failure leaves both as they were.
    Deferred,
    /// `cuno doctor`: read it, never write it.
    ReadOnly,
}

/// How to resolve.
pub struct ResolveOptions<'a> {
    /// How the host compares file names, which decides whether two paths
    /// are one package.
    pub case: NameCase,
    /// The host: where the `tar` that extracts an archive comes from, and
    /// which `[system.<OS>]` and `[platform.<OS>]` of a recipe are used
    /// (the latter is the target's, the same OS until cuno builds for
    /// another).
    pub fetch_host: cuno_core::HostOs,
    /// The OS the build targets, whose `[platform.<OS>.build]` is used.
    pub os: Os,
    /// Where files are shown from.
    pub cwd: &'a Path,
    /// The cuno home, whose `sources/` holds what is fetched.
    pub home: &'a Path,
    /// The environment `git` and `tar` run with.
    pub env: &'a Env,
    /// What runs `git` and `tar`.
    pub runner: &'a dyn Runner,
    /// What downloads an archive, or why nothing can (no curl).
    pub downloader: Result<&'a dyn cuno_fetch::Fetch, String>,
    /// Whether the network may be used.
    pub network: Network,
    /// What may happen to `Cuno.lock`.
    pub lock: LockMode,
    /// Which records of `Cuno.lock` are not used, but resolved anew
    /// (`cuno update`).
    pub forget: Forget,
    /// Records to use as if `Cuno.lock` held them: what `cuno add` fetched
    /// to learn a package's name, so that it is not fetched twice.
    pub prefetched: &'a [(String, LockedSource)],
    /// The directory `[index] path` names, read in place of the index
    /// bundled in cuno (`docs/en/specs/dependencies.md`, "The index and
    /// recipes").
    pub index: Option<&'a Path>,
    /// Where a library from a recipe is built and installed, each in a
    /// directory of its name: under the build's output directory.
    pub recipes_dir: &'a Path,
    /// Where the project keeps its vendored dependencies, `[vendor] dir`:
    /// nothing is fetched, and what `Cuno.lock` records is used from there
    /// (`docs/en/specs/dependencies.md`, "vendor (dependencies kept in the
    /// repository)").
    pub vendor: Option<&'a Path>,
}

/// Which records of `Cuno.lock` resolving does not use
/// (`docs/en/specs/commands.md`, "`cuno update [name]`").
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Forget {
    /// None: every record as written is used.
    Nothing,
    /// Every record.
    Everything,
    /// The record of this dependency of the root's, and of every package
    /// reached through it.
    Below(String),
}

/// A graph resolved.
#[derive(Debug)]
pub struct Resolved {
    /// The root, with its dependencies.
    pub root: ResolvedPackage,
    /// What resolving warns about: settings of a dependency's the root
    /// overrides.
    pub warnings: Vec<ConfigWarning>,
    /// The graph as `Cuno.lock` records it.
    pub lock: Lock,
    /// The status lines for what changed in `Cuno.lock`, as a verb and its
    /// text, for the command to print after its own.
    pub changes: Vec<(&'static str, String)>,
}

/// A source fetched to learn the package in it, for `cuno add`.
pub struct Identified {
    /// Its `[package] name`.
    pub name: String,
    /// Its `[package] version`.
    pub version: String,
    /// What `Cuno.lock` would record for it, for a fetched source; `None`
    /// for a path.
    pub record: Option<LockedSource>,
}

/// The package `source` holds, fetched as resolving would fetch it
/// (`docs/en/specs/commands.md`, "`cuno add`"). An archive the `Cuno.lock`
/// of the package at `root` records is taken from the cache by its record,
/// so that it is found offline.
pub fn identify(
    source: &DependencySource,
    root: &Path,
    options: &ResolveOptions<'_>,
    shell: &mut Shell,
) -> Result<Identified, ConfigError> {
    let old = lock::read(root, options.cwd)?;
    let cache = Cache::new(
        options.home,
        options.network,
        options.env,
        options.runner,
        options.fetch_host,
        options.downloader.clone(),
    );
    let (dir, record) = match source {
        DependencySource::Path(path) => (path.clone(), None),
        DependencySource::Git { url, reference } => {
            let wanted = Wanted { name: "", url };
            let commit = cache.resolve(&wanted, reference, shell)?;
            let dir = cache.checkout(&wanted, &commit, shell)?;
            let record = LockedSource::Git {
                url: url.clone(),
                reference: reference.clone(),
                commit,
                path: None,
            };
            (dir, Some(record))
        }
        DependencySource::Url { url } => {
            let wanted = Wanted { name: "", url };
            let recorded = old.as_ref().and_then(|(lock, _)| {
                lock.packages.iter().find_map(|p| match &p.source {
                    LockedSource::Url {
                        url: u,
                        sha256,
                        path: None,
                    } if u == url => Some(sha256),
                    _ => None,
                })
            });
            let archived = cache.fetch_archive(&wanted, recorded.map(Expected::Locked), shell)?;
            let record = LockedSource::Url {
                url: url.clone(),
                sha256: archived.sha256,
                path: None,
            };
            (archived.package, Some(record))
        }
        // `cuno add` gives a source; adding by name comes with the remote
        // index (#491).
        DependencySource::Index => {
            return Err(ConfigError {
                message: "adding a library from the recipe index is not available yet".to_owned(),
                location: None,
                help: Some("give --git, --url or --path".to_owned()),
                quoted: Vec::new(),
            });
        }
    };
    if !dir.join(MANIFEST).is_file() {
        return Err(ConfigError {
            message: format!(
                "{} has no {MANIFEST}",
                record
                    .as_ref()
                    .map_or_else(|| shown_dir(&dir, options.cwd), shown_source)
            ),
            location: None,
            help: Some("a dependency must be a package".to_owned()),
            quoted: Vec::new(),
        });
    }
    let manifest = load_manifest(&Project { root: dir }, options.cwd)?.value;
    Ok(Identified {
        name: manifest.package.name,
        version: manifest.package.version.to_string(),
        record,
    })
}

/// `:<path>` after a fetched source, for a package inside it; nothing for
/// the package at its top.
fn inside(path: Option<&str>) -> String {
    path.map(|p| format!(":{p}")).unwrap_or_default()
}

/// The version `cuno add <name>` writes for `name` from the recipe index
/// `options` reads (the bundled one unless `[index] path` names one): the
/// newest meeting `requirement`, or the newest; an error as resolving would
/// give for a name or requirement the index has nothing for
/// (`docs/en/specs/commands.md`, "`cuno add`").
pub fn index_version(
    name: &str,
    requirement: Option<&semver::VersionReq>,
    options: &ResolveOptions<'_>,
) -> Result<IndexVersion, ConfigError> {
    let plain = |message: String| ConfigError {
        message,
        location: None,
        help: None,
        quoted: Vec::new(),
    };
    // Before the name becomes a path in the index.
    if !cuno_manifest::valid_package_name(name) {
        return Err(plain(format!("`{name}` is not a package name")));
    }
    let recipe = recipe::read(options.index, name, options.fetch_host)
        .map_err(plain)?
        .ok_or_else(|| plain(format!("the recipe index has no recipe for `{name}`")))?;
    // One that cannot be built from source: the installed version, with
    // `system = true` (`dependencies.md`, "System libraries (Vulkan SDK,
    // etc.)").
    if !recipe.builds()
        && let Some(system) = &recipe.system
    {
        let Installed { root, version, .. } =
            installed(name, system, options.env, options.cwd, options.fetch_host).map_err(
                |(message, help)| ConfigError {
                    help: (!help.is_empty()).then_some(help),
                    ..plain(message)
                },
            )?;
        if let Some(wanted) = requirement
            && !wanted.matches(&version)
        {
            return Err(plain(format!(
                "the installed `{name}` at {} is {version}, which does not meet {wanted}",
                root.display()
            )));
        }
        return Ok(IndexVersion {
            version: version.to_string(),
            system: true,
        });
    }
    if requirement.is_none() && !recipe.builds() {
        return Err(plain(format!(
            "the recipe index has no version of `{name}`"
        )));
    }
    let mut recipe = recipe;
    if let Some(upstream) = &recipe.upstream {
        recipe.versions = upstream.versions(&upstream_tags(name, upstream, options)?);
    }
    let upstream = recipe.upstream.as_ref().map(|u| u.git.as_str());
    // Without a condition, an `[upstream]` recipe's newest is taken within
    // its verified release's major version: a new major one is built with
    // settings written for the old (`docs/en/specs/commands.md`, "`cuno
    // add`").
    let any = match recipe.upstream.as_ref().and_then(|u| u.verified.as_ref()) {
        Some(verified) => semver::VersionReq {
            comparators: vec![semver::Comparator {
                op: semver::Op::Caret,
                major: verified.version.major,
                minor: None,
                patch: None,
                pre: semver::Prerelease::EMPTY,
            }],
        },
        None => semver::VersionReq::STAR,
    };
    let chosen = recipe
        .choose(&[requirement.unwrap_or(&any)], None)
        .ok_or_else(|| {
            plain(match (requirement, upstream) {
                (Some(wanted), Some(git)) => {
                    format!("`{name}` has no release matching {wanted} at {git}")
                }
                (None, Some(git)) => format!("`{name}` has no release at {git}"),
                (Some(wanted), None) => {
                    format!("the recipe index has no version of `{name}` matching {wanted}")
                }
                // A pre-release is taken only when a condition names it.
                (None, None) => format!("the recipe index has only pre-releases of `{name}`"),
            })
        })?;
    Ok(IndexVersion {
        version: chosen.version.to_string(),
        system: false,
    })
}

/// What `cuno add <name>` writes for a library from the recipe index.
pub struct IndexVersion {
    /// The version.
    pub version: String,
    /// Whether it is the installed one, written `system = true`.
    pub system: bool,
}

/// Fetches the CMake and Ninja a recipe builds with, at their pinned
/// versions, when `root` uses a recipe, directly or not: a command that
/// builds or `cuno fetch` calls it once the graph is resolved, so a command
/// that only reads the graph fetches no tool (`docs/en/specs/dependencies.md`,
/// "Building").
pub fn fetch_tools(
    root: &ResolvedPackage,
    options: &ResolveOptions<'_>,
    shell: &mut Shell,
) -> Result<(), ConfigError> {
    let uses_recipe = (root.dependencies_in_build_order().iter()).any(|d| d.recipe().is_some());
    if !uses_recipe {
        return Ok(());
    }
    let cache = Cache::new(
        options.home,
        options.network,
        options.env,
        options.runner,
        options.fetch_host,
        options.downloader.clone(),
    );
    let tools = cache.pinned_tools()?;
    cache.tool(tools.cmake, shell)?;
    cache.tool(tools.ninja, shell)?;
    Ok(())
}

mod license;
mod vendor;
pub use license::{LicenseWarning, LicenseWarningKind, license_warnings};
pub use vendor::{unedited as vendored_unedited, vendor};

/// `source` as `cuno tree` shows it: `git <URL>#<first 12 digits of the
/// commit>`, `url <URL>` or `path <path>`, a fetched source followed by
/// `:<path>` for a package inside it (`docs/en/specs/commands.md`,
/// "`cuno tree`").
pub fn shown_source(source: &LockedSource) -> String {
    match source {
        LockedSource::Root => String::new(),
        LockedSource::Path(path) => format!("path {path}"),
        LockedSource::Git {
            url, commit, path, ..
        } => {
            format!("git {url}#{}{}", commit.short(), inside(path.as_deref()))
        }
        LockedSource::Url { url, path, .. } => format!("url {url}{}", inside(path.as_deref())),
        LockedSource::Index { .. } => "index".to_owned(),
        LockedSource::System => "system".to_owned(),
    }
}

/// `root` with its dependencies resolved, each with its own, and the
/// warnings resolving gave: the settings of a dependency's that the root
/// overrides (`docs/en/specs/dependencies.md`, "Building together with
/// dependencies"). A Git dependency recorded in `Cuno.lock` as it is
/// written is used at the recorded commit; any other is fetched, and the
/// lock is written as `options.lock` allows, with a status line for each
/// package that changed in it.
pub fn resolve(
    root: ResolvedPackage,
    options: &ResolveOptions<'_>,
    shell: &mut Shell,
) -> Result<Resolved, ConfigError> {
    let old = lock::read(root.root(), options.cwd)?;
    // A library from the index whose requirements the first version chosen
    // did not all meet is pinned to one that does, and the walk runs again
    // (`dependencies.md`, "The index and recipes"). Each pass pins one more
    // library or stops, so the count of libraries bounds it; the cap only
    // keeps a defect from turning into a hang.
    //
    // Until the versions are settled a pass only decides them, fetching no
    // recipe's archive: one chosen for the first requirement and dropped
    // for a later one is never downloaded, so it cannot fail the run or be
    // missing offline. Then one pass fetches. What a pass fetched from Git
    // or a URL is kept for the next, never fetched twice.
    let mut pins = BTreeMap::new();
    // The features of a library several packages asked for, united: the
    // library is built once with them all (`dependencies.md`, "features (conditional features)").
    let mut feature_pins: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut seen = Seen::default();
    let mut deciding = true;
    for _ in 0..PASSES {
        let mut resolver = resolver(
            &root,
            options,
            old.as_ref().map(|(lock, _)| lock),
            pins.clone(),
        );
        resolver.deciding = deciding;
        resolver.feature_pins = feature_pins.clone();
        resolver.seen = std::mem::take(&mut seen);
        let mut chain = vec![root.manifest.package.name.clone()];
        let root_origin = Origin {
            source: LockedSource::Root,
            fetched: None,
        };
        let dependencies = match resolver.dependencies_of(&root, &root_origin, &mut chain, shell) {
            Ok(dependencies) => dependencies,
            Err(e) => match resolver.restart.take() {
                Some(Restart::Version(name, version)) => {
                    pins.insert(name, version);
                    seen = resolver.seen;
                    continue;
                }
                None => return Err(e),
            },
        };
        // Features asked of a library built without them, all those of
        // the pass at once: built again with them (`dependencies.md`,
        // "features (conditional features)").
        if !resolver.asked.is_empty() {
            for (name, features) in std::mem::take(&mut resolver.asked) {
                feature_pins.entry(name).or_default().extend(features);
            }
            seen = resolver.seen;
            continue;
        }
        if resolver.deciding {
            deciding = false;
            seen = resolver.seen;
            continue;
        }
        let new = resolver.lock(&root);
        let warnings = resolver.warnings;
        let changes = write_lock(&root, old, &new, options)?;
        return Ok(Resolved {
            root: ResolvedPackage {
                dependencies,
                ..root
            },
            warnings,
            lock: new,
            changes,
        });
    }
    Err(ConfigError {
        message: format!("the libraries from the recipe index were not settled in {PASSES} passes"),
        location: None,
        help: None,
        quoted: Vec::new(),
    })
}

/// How many times [`resolve`] walks the graph before giving up.
const PASSES: usize = 32;

fn resolver<'a>(
    root: &ResolvedPackage,
    options: &'a ResolveOptions<'a>,
    old: Option<&'a Lock>,
    pins: BTreeMap<String, semver::Version>,
) -> Resolver<'a> {
    Resolver {
        root_name: root.manifest.package.name.clone(),
        root_dir: root.root().to_owned(),
        root_manifest: root.manifest.clone(),
        options,
        cache: Cache::new(
            options.home,
            options.network,
            options.env,
            options.runner,
            options.fetch_host,
            options.downloader.clone(),
        ),
        old,
        below: match &options.forget {
            Forget::Below(name) => reached(old, name),
            Forget::Nothing | Forget::Everything => BTreeSet::new(),
        },
        done: BTreeMap::new(),
        warnings: Vec::new(),
        pins,
        feature_pins: BTreeMap::new(),
        restart: None,
        asked: BTreeMap::new(),
        deciding: false,
        seen: Seen::default(),
    }
}

/// Where `name` is installed, as `system` says to find it with `env` on
/// `host`, and its version, read as `system` says; or the error and its
/// help (`dependencies.md`, "System libraries (Vulkan SDK, etc.)"). On
/// Linux an unset variable means `/usr`, where a distribution's packages
/// install.
fn installed(
    name: &str,
    system: &recipe::System,
    env: &Env,
    cwd: &Path,
    host: cuno_core::HostOs,
) -> Result<Installed, (String, String)> {
    installed_in(name, system, env, cwd, host, Path::new("/usr"))
}

/// An installation found for `system = true`.
#[derive(Debug, PartialEq, Eq)]
struct Installed {
    /// Where it is.
    root: PathBuf,
    /// Its version.
    version: semver::Version,
    /// The header directory its dependents compile with: none for a
    /// distribution's `include`, which the compiler searches already and
    /// where `-isystem` would put the C library's headers before the C++
    /// library's own, breaking its `#include_next` (`dependencies.md`,
    /// "System libraries (Vulkan SDK, etc.)").
    headers: Option<PathBuf>,
    /// Where its libraries are looked for: the recipe's `lib`, and under a
    /// distribution's root also the directories distributions put them
    /// in, those that exist, so that the build record compares the
    /// library wherever it is (`dependencies.md`, "System libraries
    /// (Vulkan SDK, etc.)").
    lib_dirs: Vec<PathBuf>,
    /// Where its libraries are loaded from at run time: the recipe's `lib`
    /// when a variable named the root; none under a distribution's root,
    /// which the system searches already (`dependencies.md`, "System
    /// libraries (Vulkan SDK, etc.)").
    run_dirs: Vec<PathBuf>,
}

/// The library directories a distribution uses beside `lib`: Debian's and
/// Ubuntu's, then Fedora's and others'.
const DISTRIBUTION_LIB_DIRS: [&str; 2] = ["lib/x86_64-linux-gnu", "lib64"];

/// [`installed`], with `distribution` the root of a distribution's
/// packages, `/usr` but in tests.
fn installed_in(
    name: &str,
    system: &recipe::System,
    env: &Env,
    cwd: &Path,
    host: cuno_core::HostOs,
    distribution: &Path,
) -> Result<Installed, (String, String)> {
    let variable = &system.env;
    let help = || format!("install {name}, or set {variable} to where it is");
    let named = env.get(variable).filter(|v| !v.is_empty());
    let root = match named {
        Some(root) => {
            // Relative, from where cuno was run, as the compiles do not run
            // there; one that depends on the current drive is refused, as
            // every other path is (`dependencies.md`, "System libraries
            // (Vulkan SDK, etc.)").
            let value = Path::new(root);
            let joined = cuno_manifest::resolve_path(value, cwd).map_err(|_| {
                (
                    format!(
                        "{variable} is `{}`, which depends on the current drive",
                        value.display()
                    ),
                    format!(
                        "set {variable} to an absolute path, or a path relative to the current directory"
                    ),
                )
            })?;
            let root = cuno_core::paths::lexical(&joined);
            if !root.is_dir() {
                return Err((
                    format!(
                        "`{name}` is to be the installed one, but {variable} names {}, which does not exist",
                        root.display()
                    ),
                    help(),
                ));
            }
            root
        }
        None => match host {
            cuno_core::HostOs::Linux => distribution.to_path_buf(),
            // macOS has no place of the system's own for them, and Homebrew's
            // is not taken for one (`dependencies.md`, "System libraries
            // (Vulkan SDK, etc.)").
            cuno_core::HostOs::Windows | cuno_core::HostOs::Macos | cuno_core::HostOs::Other(_) => {
                return Err((
                    format!("`{name}` is to be the installed one, but {variable} is not set"),
                    help(),
                ));
            }
        },
    };
    // Before the version: a header is read from the header directory.
    for dir in [&system.include, &system.lib] {
        if !root.join(dir).is_dir() {
            return Err((
                format!("the installed `{name}` at {} has no {dir}", root.display()),
                format!("set {variable} to where {name} is installed"),
            ));
        }
    }
    let (read, from) = match &system.version {
        recipe::VersionFrom::Directory => (
            cuno_core::paths::lexical(&root)
                .file_name()
                .and_then(|n| version_in(&n.to_string_lossy())),
            root.clone(),
        ),
        recipe::VersionFrom::Header {
            header,
            name: macro_name,
        } => {
            let file = root.join(&system.include).join(header);
            match std::fs::read(&file) {
                Ok(text) => (
                    header_version(&String::from_utf8_lossy(&text), macro_name),
                    file,
                ),
                // Not installed, or not where the variable says.
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    return Err((
                        format!(
                            "cannot read the version of the installed `{name}` from {}",
                            file.display()
                        ),
                        help(),
                    ));
                }
                Err(_) => (None, file),
            }
        }
    };
    let version = read.ok_or_else(|| {
        (
            format!(
                "cannot read the version of the installed `{name}` from {}",
                from.display()
            ),
            String::new(),
        )
    })?;
    let headers = root.join(&system.include);
    let headers =
        (cuno_core::paths::lexical(&headers) != distribution.join("include")).then_some(headers);
    let mut lib_dirs = vec![root.join(&system.lib)];
    let run_dirs = if named.is_some() {
        lib_dirs.clone()
    } else {
        Vec::new()
    };
    if named.is_none() {
        for dir in DISTRIBUTION_LIB_DIRS.map(|dir| root.join(dir)) {
            // A recipe's `lib` may already be one of them.
            if dir.is_dir() && !lib_dirs.contains(&dir) {
                lib_dirs.push(dir);
            }
        }
    }
    Ok(Installed {
        root,
        version,
        headers,
        lib_dirs,
        run_dirs,
    })
}

/// The version `text` gives: its first three parts, of three or more
/// separated by `.`, each digits alone, with no sign or letter.
fn version_in(text: &str) -> Option<semver::Version> {
    let parts: Vec<&str> = text.split('.').collect();
    let digits = |p: &&str| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit());
    if parts.len() < 3 || !parts.iter().all(digits) {
        return None;
    }
    let number = |p: &str| p.parse::<u64>().ok();
    Some(semver::Version::new(
        number(parts[0])?,
        number(parts[1])?,
        number(parts[2])?,
    ))
}

/// The version the macro `name` defines in the header `text`: a string
/// like `"1.4.341"`, or a call like `VK_MAKE_API_VERSION(0, 1, 4, X)`
/// whose last three arguments are the version, an argument that is a
/// macro being the number that header defines it as
/// (`dependencies.md`, "System libraries (Vulkan SDK, etc.)"). A
/// `#define` in a comment is not read, and a macro defined more than once
/// (under `#if` and `#else`, or again after `#undef`) is not one value:
/// none of them is taken for it.
fn header_version(text: &str, name: &str) -> Option<semver::Version> {
    let text = without_comments(text);
    // Each object-like `#define`, its value; `None` for a name defined
    // more than once.
    let mut defines: BTreeMap<&str, Option<&str>> = BTreeMap::new();
    for line in text.lines() {
        let Some(rest) = line.trim_start().strip_prefix('#') else {
            continue;
        };
        let Some(rest) = rest.trim_start().strip_prefix("define") else {
            continue;
        };
        if !rest.starts_with([' ', '\t']) {
            continue;
        }
        let rest = rest.trim_start();
        let end = rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .unwrap_or(rest.len());
        let (macro_name, value) = rest.split_at(end);
        // A function-like macro is not a value.
        if macro_name.is_empty() || value.starts_with('(') {
            continue;
        }
        defines
            .entry(macro_name)
            .and_modify(|v| *v = None)
            .or_insert(Some(value.trim()));
    }
    let defined = |name: &str| defines.get(name).copied().flatten();
    let value = defined(name)?;
    if let Some(quoted) = value.strip_prefix('"') {
        return version_in(quoted.strip_suffix('"')?);
    }
    // NAME(variant, major, minor, patch).
    let open = value.find('(')?;
    if !recipe::is_identifier(value[..open].trim_end()) {
        return None;
    }
    let arguments = value[open + 1..].strip_suffix(')')?;
    let numbers: Vec<u64> = arguments
        .split(',')
        .map(|a| {
            let a = a.trim();
            number(if recipe::is_identifier(a) {
                defined(a)?
            } else {
                a
            })
        })
        .collect::<Option<_>>()?;
    let [_, major, minor, patch] = numbers[..] else {
        return None;
    };
    Some(semver::Version::new(major, minor, patch))
}

/// The decimal number `text` writes, as C does: digits, with a `U`, `L`,
/// `UL` or `ULL` suffix in either case, in at most one pair of
/// parentheses.
fn number(text: &str) -> Option<u64> {
    let text = text.trim();
    let text = match text.strip_prefix('(') {
        Some(inner) => inner.strip_suffix(')')?.trim(),
        None => text,
    };
    let upper = text.to_ascii_uppercase();
    let suffix = ["ULL", "UL", "U", "L"]
        .into_iter()
        .find(|s| upper.ends_with(s))
        .map_or(0, str::len);
    let digits = &text[..text.len() - suffix];
    (!digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
        .then(|| digits.parse().ok())
        .flatten()
}

/// `text` with its continued lines joined and its comments gone, each
/// replaced by one space as the preprocessor does, so that a `#define` in
/// a comment is not read and one split over lines is; a `//` or `/*` in
/// a string or a character is kept.
fn without_comments(text: &str) -> String {
    let joined = text.replace("\\\r\n", "").replace("\\\n", "");
    let mut out = String::with_capacity(joined.len());
    let mut chars = joined.chars().peekable();
    // The quote of the string or character being read.
    let mut quoted: Option<char> = None;
    while let Some(c) = chars.next() {
        if let Some(quote) = quoted {
            out.push(c);
            if c == '\\' {
                out.extend(chars.next());
            } else if c == quote || c == '\n' {
                quoted = None;
            }
            continue;
        }
        match (c, chars.peek()) {
            ('/', Some('*')) => {
                chars.next();
                let mut last = ' ';
                for c in chars.by_ref() {
                    if last == '*' && c == '/' {
                        break;
                    }
                    last = c;
                }
                out.push(' ');
            }
            ('/', Some('/')) => while chars.next_if(|&c| c != '\n').is_some() {},
            ('"' | '\'', _) => {
                quoted = Some(c);
                out.push(c);
            }
            _ => out.push(c),
        }
    }
    out
}

/// The error for the first of `features`, as `at` writes them, that
/// `name`'s recipe lacks (`dependencies.md`, "features (conditional features)").
fn unknown_feature(
    name: &str,
    recipe: &recipe::Recipe,
    features: &[String],
    at: &Location,
) -> Option<ConfigError> {
    let unknown = features
        .iter()
        .find(|f| !recipe.features.contains_key(*f))?;
    let known: Vec<&str> = recipe.features.keys().map(String::as_str).collect();
    Some(error(
        Some(at),
        format!("the recipe of `{name}` has no feature `{unknown}`"),
        if known.is_empty() {
            "it has none".to_owned()
        } else {
            format!("its features: {}", known.join(", "))
        },
    ))
}

/// Why a pass of [`resolve`] stops for another: a library from the index
/// is to be pinned to what meets every package that reached it.
enum Restart {
    /// A version meeting every requirement on it.
    Version(String, semver::Version),
}

/// What one resolution has fetched from Git or a URL, by what was asked
/// for, so that a later pass of it asks no remote again.
#[derive(Default)]
struct Seen {
    /// The commit a Git reference names, by URL and reference.
    commits: BTreeMap<String, CommitId>,
    /// An archive by its URL, fetched with no SHA-256 recorded.
    archives: BTreeMap<String, Archived>,
    /// An `[upstream]` repository's tags, by its URL.
    tags: BTreeMap<String, Vec<String>>,
}

/// The tags of `name`'s `[upstream]` repository, its releases
/// (`dependencies.md`, "The index and recipes"): an error offline, where
/// they cannot be listed.
fn upstream_tags(
    name: &str,
    upstream: &recipe::Upstream,
    options: &ResolveOptions<'_>,
) -> Result<Vec<String>, ConfigError> {
    let fail = |message: String, help: Option<&str>| ConfigError {
        message,
        location: None,
        help: help.map(str::to_owned),
        quoted: Vec::new(),
    };
    if options.network == Network::Offline {
        return Err(fail(
            format!(
                "`{name}` needs a version chosen from upstream, which --offline does not allow"
            ),
            Some("build once without --offline, or run cuno fetch"),
        ));
    }
    let git = git::Git::find(options.env, options.runner).ok_or_else(|| {
        fail(
            format!("git is needed to list the releases of `{name}`, but it was not found"),
            Some("install Git (https://git-scm.com/downloads) and make sure it is on PATH"),
        )
    })?;
    git.tags(options.cwd, &upstream.git).map_err(|failure| {
        fail(
            format!(
                "cannot list the releases of `{name}` at {}: {}",
                upstream.git, failure.output
            ),
            None,
        )
    })
}

/// A placeholder for the SHA-256 of an archive not yet fetched, in a pass
/// that only decides versions (`Resolver::deciding`): that pass writes no
/// `Cuno.lock` and fetches nothing, so the placeholder never reaches the
/// lock or the cache.
fn unfetched() -> Sha256Digest {
    Sha256Digest::parse(&"0".repeat(64)).expect("64 hexadecimal digits are a SHA-256")
}

/// `name` and every package `lock` says is reached through it.
fn reached(lock: Option<&Lock>, name: &str) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let mut next = vec![name.to_owned()];
    while let Some(name) = next.pop() {
        if !found.insert(name.clone()) {
            continue;
        }
        if let Some(package) = lock.and_then(|l| l.get(&name)) {
            next.extend(package.dependencies.iter().cloned());
        }
    }
    found
}

/// Writes `new` as `root`'s `Cuno.lock` where it differs from `old`, as
/// `options.lock` allows: no file for a package without dependencies that
/// has none. Returns a status line for each package that changed: when
/// records were forgotten (`cuno update`), `Updating` with the previous
/// and new record, otherwise `Locking`; `Removing` for one gone.
fn write_lock(
    root: &ResolvedPackage,
    old: Option<(Lock, String)>,
    new: &Lock,
    options: &ResolveOptions<'_>,
) -> Result<Vec<(&'static str, String)>, ConfigError> {
    // Compared as packages, not as text: a lock git checked out with other
    // line endings is the same lock.
    let unchanged = match &old {
        Some((lock, _)) => lock == new,
        None => root.manifest.dependencies.is_empty(),
    };
    if unchanged {
        return Ok(Vec::new());
    }
    let old = old.map(|(lock, _)| lock).unwrap_or_default();
    match options.lock {
        LockMode::ReadOnly => return Ok(Vec::new()),
        LockMode::Locked => return Err(needs_update(&changes(&old, new))),
        LockMode::Write => write_lockfile(root.root(), new, options.cwd)?,
        LockMode::Deferred => {}
    }
    let mut lines = Vec::new();
    for package in &new.packages {
        match old.get(&package.name) {
            Some(was) if was == package => {}
            // `Updating` when what it shows moved, so that it never reads
            // `x -> x`; a change elsewhere in the entry is `Locking`.
            Some(was)
                if options.forget != Forget::Nothing
                    && shown_revision(was) != shown_revision(package) =>
            {
                lines.push((
                    "Updating",
                    format!(
                        "{} {} -> {}",
                        package.name,
                        shown_revision(was),
                        shown_revision(package)
                    ),
                ));
            }
            _ => lines.push(("Locking", format!("{} v{}", package.name, package.version))),
        }
    }
    for package in &old.packages {
        if new.get(&package.name).is_none() {
            lines.push(("Removing", format!("{} v{}", package.name, package.version)));
        }
    }
    Ok(lines)
}

/// Writes `lock` as the `Cuno.lock` beside the `Cuno.toml` in `root`.
pub fn write_lockfile(root: &Path, lock: &Lock, cwd: &Path) -> Result<(), ConfigError> {
    let file = root.join(LOCKFILE);
    std::fs::write(&file, lock.render()).map_err(|e| ConfigError {
        message: format!("cannot write {}: {e}", shown_path(&file, cwd).display()),
        location: None,
        help: None,
        quoted: Vec::new(),
    })
}

/// A package's record as `cuno update` shows it: the first 12 digits of a
/// commit, the first 16 of an archive's SHA-256, a path's version
/// (`docs/en/specs/commands.md`, "`cuno update [name]`").
fn shown_revision(package: &LockedPackage) -> String {
    match &package.source {
        LockedSource::Git { commit, .. } => commit.short().to_owned(),
        LockedSource::Url { sha256, .. } => sha256.short().to_owned(),
        // A recipe's version is what names the build, not its archive;
        // an installed one's is what was found.
        LockedSource::Root
        | LockedSource::Path(_)
        | LockedSource::Index { .. }
        | LockedSource::System => format!("v{}", package.version),
    }
}

/// What differs between `old` and `new`, as `--locked`'s error says it:
/// each package added, changed or removed.
fn changes(old: &Lock, new: &Lock) -> String {
    let mut said: Vec<String> = Vec::new();
    for package in &new.packages {
        match old.get(&package.name) {
            None => said.push(format!("`{}` is new", package.name)),
            Some(was) if was != package => said.push(format!("`{}` changed", package.name)),
            Some(_) => {}
        }
    }
    for package in &old.packages {
        if new.get(&package.name).is_none() {
            said.push(format!("`{}` was removed", package.name));
        }
    }
    said.join(", ")
}

/// The error for a `Cuno.lock` that would change under `--locked`, saying
/// `why`: what would change in it.
fn needs_update(why: &str) -> ConfigError {
    ConfigError {
        message: format!("{LOCKFILE} needs to be updated ({why}), but --locked was given"),
        location: None,
        help: Some("run the command without --locked to update it".to_owned()),
        quoted: Vec::new(),
    }
}

/// Where a resolved package comes from: as `Cuno.lock` records it, and the
/// directory of the fetched source it is in. `fetched` is set exactly when
/// `source` is a fetched one.
#[derive(Clone)]
struct Origin {
    source: LockedSource,
    fetched: Option<PathBuf>,
}

/// A package resolved so far.
struct Done {
    package: Arc<ResolvedPackage>,
    /// The package that first depended on it.
    first_dependent: String,
    /// Its source as that package wrote it: another package must write the
    /// same (`dependencies.md`, "Resolution").
    written: DependencySource,
    origin: Origin,
    /// The requirement each package that reached it wrote, with that
    /// package's name.
    requirements: Vec<(String, semver::VersionReq)>,
}

/// The state of one resolution: the root it is for, and what it has found.
struct Resolver<'a> {
    root_name: String,
    root_dir: PathBuf,
    root_manifest: Manifest,
    options: &'a ResolveOptions<'a>,
    cache: Cache<'a>,
    /// The lock read before resolving.
    old: Option<&'a Lock>,
    /// For `Forget::Below`, the packages whose records are not used: the
    /// one named and every one the old lock says is reached through it,
    /// shared ones too, decided before the walk so that the order it takes
    /// changes nothing.
    below: BTreeSet<String>,
    /// Every package resolved so far, by name.
    done: BTreeMap<String, Done>,
    warnings: Vec<ConfigWarning>,
    /// The version a library from the index takes whatever requirement
    /// reaches it first: one meeting every requirement on it seen in an
    /// earlier pass (`dependencies.md`, "The index and recipes").
    pins: BTreeMap<String, semver::Version>,
    /// The features each library from the index is built with, whichever
    /// package reaches it first: all those asked for in an earlier pass.
    feature_pins: BTreeMap<String, BTreeSet<String>>,
    /// What an earlier choice for a library from the index did not meet,
    /// and what does: the resolution is run again with it pinned.
    restart: Option<Restart>,
    /// Features this pass found asked of a library built without them,
    /// with those it was built with: the next pass builds it with all.
    asked: BTreeMap<String, BTreeSet<String>>,
    /// A pass that only decides versions: a recipe's archive is not
    /// fetched.
    deciding: bool,
    seen: Seen,
}

impl Resolver<'_> {
    /// The resolved direct dependencies of `package`, which comes from
    /// `origin` and whose name ends `chain`, the packages that led to it
    /// from the root.
    fn dependencies_of(
        &mut self,
        package: &ResolvedPackage,
        origin: &Origin,
        chain: &mut Vec<String>,
        shell: &mut Shell,
    ) -> Result<Vec<Arc<ResolvedPackage>>, ConfigError> {
        let mut out = Vec::new();
        let dependent = &package.manifest.package.name;
        for (name, dependency) in &package.manifest.dependencies {
            let entry = Entry {
                name,
                dependency,
                shown: match &dependency.source {
                    DependencySource::Path(path) => shown_dir(path, self.options.cwd),
                    DependencySource::Git { url, .. } | DependencySource::Url { url } => {
                        url.clone()
                    }
                    DependencySource::Index => "the recipe index".to_owned(),
                },
            };
            if *name == self.root_name {
                return Err(entry.error(
                    "names the package being built",
                    "rename one of the packages",
                ));
            }
            // A fetched package's own Cuno.toml is somebody else's: it
            // reaches no file of this machine, nor a share, which Windows
            // would sign in to (`dependencies.md`, "Writing
            // `[dependencies]`").
            if origin.fetched.is_some() && names_local_source(&dependency.source) {
                return Err(entry.error(
                    format!(
                        "is {}, which a fetched package may not name",
                        entry.shown
                    ),
                    "only the package being built, and its own path dependencies, may name a file:// source or a local repository",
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
            // A package found before is the same one only if it is written
            // the same: a Git source by the same URL and reference, a path
            // by the same directory. Decided before anything is fetched, so
            // that it is fetched once.
            if let Some(known) = self.done.get(name) {
                let same = match (&known.written, &dependency.source) {
                    (DependencySource::Path(a), DependencySource::Path(b)) => self.same_place(a, b),
                    (
                        DependencySource::Git { url, reference },
                        DependencySource::Git {
                            url: other_url,
                            reference: other_reference,
                        },
                    ) => url == other_url && reference == other_reference,
                    (DependencySource::Url { url }, DependencySource::Url { url: other_url }) => {
                        url == other_url
                    }
                    // One index, so one recipe; the versions are checked
                    // below.
                    (DependencySource::Index, DependencySource::Index) => true,
                    // Listed, so a new kind of source has to say what it is
                    // the same as.
                    (
                        DependencySource::Path(_),
                        DependencySource::Git { .. }
                        | DependencySource::Url { .. }
                        | DependencySource::Index,
                    )
                    | (
                        DependencySource::Git { .. },
                        DependencySource::Path(_)
                        | DependencySource::Url { .. }
                        | DependencySource::Index,
                    )
                    | (
                        DependencySource::Url { .. },
                        DependencySource::Path(_)
                        | DependencySource::Git { .. }
                        | DependencySource::Index,
                    )
                    | (
                        DependencySource::Index,
                        DependencySource::Path(_)
                        | DependencySource::Git { .. }
                        | DependencySource::Url { .. },
                    ) => false,
                };
                if !same {
                    return Err(error(
                        Some(&dependency.location),
                        format!(
                            "two different `{name}` are needed: {} needs {}, {dependent} needs {}",
                            known.first_dependent,
                            written(&known.written, self.options.cwd),
                            written(&dependency.source, self.options.cwd)
                        ),
                        format!(
                            "make {} and {dependent} depend on the same `{name}`, written the same way",
                            known.first_dependent
                        ),
                    ));
                }
                // One library, installed or built, whoever reaches it first
                // (`dependencies.md`, "System libraries (Vulkan SDK, etc.)").
                let installed = matches!(known.origin.source, LockedSource::System);
                if dependency.source == DependencySource::Index && dependency.system != installed {
                    let how = |system: bool| {
                        if system {
                            "the installed one"
                        } else {
                            "it built from its recipe"
                        }
                    };
                    return Err(error(
                        Some(&dependency.location),
                        format!(
                            "two different `{name}` are needed: {} needs {}, {dependent} needs {}",
                            known.first_dependent,
                            how(installed),
                            how(dependency.system)
                        ),
                        "write system = true in both, or in neither",
                    ));
                }
                if installed
                    && let Some(wanted) = &dependency.version
                    && !wanted.matches(&known.package.manifest.package.version)
                {
                    return Err(error(
                        Some(&dependency.location),
                        format!(
                            "the installed `{name}` at {} is {}, which does not meet {wanted}",
                            known.package.root().display(),
                            known.package.manifest.package.version
                        ),
                        "",
                    ));
                }
                if let (DependencySource::Index, Some(wanted)) =
                    (&dependency.source, &dependency.version)
                {
                    let met = wanted.matches(&known.package.manifest.package.version);
                    let mut all = known.requirements.clone();
                    all.push((dependent.clone(), wanted.clone()));
                    if !met {
                        let forgotten = self.forgotten(name, chain);
                        return Err(self.meet_all(&entry, forgotten, all));
                    }
                    if let Some(known) = self.done.get_mut(name) {
                        known.requirements = all;
                    }
                    // Features it was not built with, checked here, where
                    // they are written: built again with those it has and
                    // these, once the pass ends.
                    let built: BTreeSet<String> = (self.done[name].package.recipe().into_iter())
                        .flat_map(|r| r.features.iter().cloned())
                        .collect();
                    if !dependency.features.iter().all(|f| built.contains(f)) {
                        let recipe =
                            recipe::read(self.options.index, name, self.options.fetch_host)
                                .map_err(|message| {
                                    error(Some(&dependency.location), message, "")
                                })?;
                        if let Some(recipe) = &recipe
                            && let Some(e) = unknown_feature(
                                name,
                                recipe,
                                &dependency.features,
                                &dependency.location,
                            )
                        {
                            return Err(e);
                        }
                        let asked = self.asked.entry(name.clone()).or_default();
                        asked.extend(built);
                        asked.extend(dependency.features.iter().cloned());
                    }
                    out.push(Arc::clone(&self.done[name].package));
                    continue;
                }
                entry.check_version(&known.package)?;
                out.push(Arc::clone(&known.package));
                continue;
            }
            let forgotten = self.forgotten(name, chain);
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
            let (mut resolved, own_origin) = if let DependencySource::Index = dependency.source {
                self.recipe_package(&entry, forgotten, shell)?
            } else {
                let (dir, own_origin) = self.locate(&entry, origin, forgotten, shell)?;
                if self.same_place(&dir, &self.root_dir) {
                    return Err(entry.error(
                        format!("points at {}, the package being built", entry.shown),
                        "a package cannot depend on itself",
                    ));
                }
                if !dir.join(MANIFEST).is_file() {
                    return Err(entry.error(
                        format!("points at {}, which has no {MANIFEST}", entry.shown),
                        "point it at the directory of a package",
                    ));
                }
                let manifest =
                    load_manifest(&Project { root: dir.clone() }, self.options.cwd)?.value;
                if manifest.package.name != *name {
                    return Err(entry.error(
                        format!(
                            "points at {}, whose package is `{}`",
                            entry.shown, manifest.package.name
                        ),
                        format!("name it `{}` in [dependencies]", manifest.package.name),
                    ));
                }
                if manifest.lib.is_none() {
                    return Err(entry.error(
                        format!("points at {}, which has no [lib]", entry.shown),
                        "a dependency must be a library package",
                    ));
                }
                let manifest = self.as_dependency(manifest);
                (ResolvedPackage::new(dir, manifest), own_origin)
            };
            chain.push(name.clone());
            resolved.dependencies = self.dependencies_of(&resolved, &own_origin, chain, shell)?;
            chain.pop();
            let resolved = Arc::new(resolved);
            entry.check_version(&resolved)?;
            self.done.insert(
                name.clone(),
                Done {
                    package: Arc::clone(&resolved),
                    first_dependent: dependent.clone(),
                    written: dependency.source.clone(),
                    origin: own_origin,
                    requirements: (dependency.version.iter())
                        .map(|v| (dependent.clone(), v.clone()))
                        .collect(),
                },
            );
            out.push(resolved);
        }
        Ok(out)
    }

    /// The record resolving uses for the package `name`: one the command
    /// already fetched, else `Cuno.lock`'s, unless it is `forgotten`.
    fn record(&self, name: &str, forgotten: bool) -> Option<&LockedSource> {
        if let Some((_, known)) = self.options.prefetched.iter().find(|(n, _)| n == name) {
            return Some(known);
        }
        if forgotten {
            return None;
        }
        self.old.and_then(|lock| lock.get(name)).map(|p| &p.source)
    }

    /// The directory of `entry`, a dependency of a package from `origin`,
    /// and where it comes from, as `Cuno.lock` records it. A Git source written as `Cuno.lock` records it is
    /// used at the recorded commit, and fetched only when the cache lacks
    /// it; any other is resolved anew.
    fn locate(
        &mut self,
        entry: &Entry<'_>,
        origin: &Origin,
        forgotten: bool,
        shell: &mut Shell,
    ) -> Result<(PathBuf, Origin), ConfigError> {
        match &entry.dependency.source {
            DependencySource::Path(path) => {
                // A path inside a fetched source stays inside it
                // (`dependencies.md`, "Writing `[dependencies]`").
                let Some(fetched) = &origin.fetched else {
                    let relative = relative_path(path, &self.root_dir, self.options.case);
                    let origin = Origin {
                        source: LockedSource::Path(relative),
                        fetched: None,
                    };
                    return Ok((path.clone(), origin));
                };
                let url = match &origin.source {
                    LockedSource::Git { url, .. } | LockedSource::Url { url, .. } => url,
                    // A recipe's library, built or installed, has no
                    // dependencies, so nothing is a path inside its source.
                    LockedSource::Root
                    | LockedSource::Path(_)
                    | LockedSource::Index { .. }
                    | LockedSource::System => {
                        unreachable!("only a fetched source has a fetched directory")
                    }
                };
                let Some(inside) = cuno_core::paths::relative(path, fetched, self.options.case)
                else {
                    return Err(entry.error(
                        format!(
                            "points at {}, outside what was fetched from {url}",
                            entry.shown
                        ),
                        "a fetched package can depend by path only on what was fetched with it",
                    ));
                };
                let inside = slashed(&inside);
                let path_in = (!inside.is_empty()).then(|| inside.clone());
                // A match, so a new fetched source has to say how a path
                // inside it is recorded.
                let source = match &origin.source {
                    LockedSource::Git {
                        url,
                        reference,
                        commit,
                        ..
                    } => LockedSource::Git {
                        url: url.clone(),
                        reference: reference.clone(),
                        commit: commit.clone(),
                        path: path_in,
                    },
                    LockedSource::Url { url, sha256, .. } => LockedSource::Url {
                        url: url.clone(),
                        sha256: sha256.clone(),
                        path: path_in,
                    },
                    // A recipe's library, built or installed, has no
                    // dependencies, so nothing is a path inside its source.
                    LockedSource::Root
                    | LockedSource::Path(_)
                    | LockedSource::Index { .. }
                    | LockedSource::System => {
                        unreachable!("only a fetched source has a fetched directory")
                    }
                };
                let origin = Origin {
                    source,
                    fetched: Some(fetched.clone()),
                };
                Ok((path.clone(), origin))
            }
            // Resolved by `recipe_package`, not located.
            DependencySource::Index => unreachable!("a recipe is not located"),
            DependencySource::Url { url } => {
                if let Some((dir, source)) = self.vendored(
                    entry,
                    forgotten,
                    |s| matches!(s, LockedSource::Url { url: u, path: None, .. } if u == url),
                )? {
                    let origin = Origin {
                        source,
                        fetched: Some(dir.clone()),
                    };
                    return Ok((cache::package_in(&dir), origin));
                }
                let wanted = Wanted {
                    name: entry.name,
                    url,
                };
                let recorded = self
                    .record(entry.name, forgotten)
                    .and_then(|source| match source {
                        LockedSource::Url {
                            url: u,
                            sha256,
                            path: None,
                        } if u == url => Some(sha256),
                        _ => None,
                    });
                if recorded.is_none() && self.options.lock == LockMode::Locked {
                    return Err(needs_update(&format!(
                        "`{}` is not recorded as written",
                        entry.name
                    )));
                }
                let archived = match (recorded, self.seen.archives.get(url.as_str())) {
                    (None, Some(archived)) => archived.clone(),
                    (recorded, _) => {
                        let archived = self.cache.fetch_archive(
                            &wanted,
                            recorded.map(Expected::Locked),
                            shell,
                        )?;
                        if recorded.is_none() {
                            self.seen.archives.insert(url.clone(), archived.clone());
                        }
                        archived
                    }
                };
                let origin = Origin {
                    source: LockedSource::Url {
                        url: url.clone(),
                        sha256: archived.sha256,
                        path: None,
                    },
                    fetched: Some(archived.root),
                };
                Ok((archived.package, origin))
            }
            DependencySource::Git { url, reference } => {
                if let Some((dir, source)) = self.vendored(entry, forgotten, |s| {
                    matches!(s, LockedSource::Git { url: u, reference: r, path: None, .. }
                        if u == url && r == reference)
                })? {
                    let origin = Origin {
                        source,
                        fetched: Some(dir.clone()),
                    };
                    return Ok((dir, origin));
                }
                let wanted = Wanted {
                    name: entry.name,
                    url,
                };
                let recorded = self
                    .record(entry.name, forgotten)
                    .and_then(|source| match source {
                        LockedSource::Git {
                            url: u,
                            reference: r,
                            commit,
                            path: None,
                        } if u == url && r == reference => Some(commit.clone()),
                        _ => None,
                    });
                let commit = match recorded {
                    Some(commit) => commit,
                    None if self.options.lock == LockMode::Locked => {
                        return Err(needs_update(&format!(
                            "`{}` is not recorded as written",
                            entry.name
                        )));
                    }
                    None => {
                        let key = format!("{url}\n{reference:?}");
                        match self.seen.commits.get(&key) {
                            Some(commit) => commit.clone(),
                            None => {
                                let commit = self.cache.resolve(&wanted, reference, shell)?;
                                self.seen.commits.insert(key, commit.clone());
                                commit
                            }
                        }
                    }
                };
                let dir = self.cache.checkout(&wanted, &commit, shell)?;
                let origin = Origin {
                    source: LockedSource::Git {
                        url: url.clone(),
                        reference: reference.clone(),
                        commit,
                        path: None,
                    },
                    fetched: Some(dir.clone()),
                };
                Ok((dir, origin))
            }
        }
    }

    /// The lock of the graph resolved: the root and every package found,
    /// in name order.
    fn lock(&self, root: &ResolvedPackage) -> Lock {
        let locked = |package: &ResolvedPackage, source: LockedSource| LockedPackage {
            name: package.manifest.package.name.clone(),
            version: package.manifest.package.version.to_string(),
            dependencies: package.manifest.dependencies.keys().cloned().collect(),
            source,
        };
        let mut packages = vec![locked(root, LockedSource::Root)];
        packages.extend(
            self.done
                .values()
                .map(|done| locked(&done.package, done.origin.source.clone())),
        );
        packages.sort_by(|a, b| a.name.cmp(&b.name));
        Lock { packages }
    }

    /// Whether `a` and `b` are one directory, as the host compares names.
    fn same_place(&self, a: &Path, b: &Path) -> bool {
        Place::of(a, self.options.case).same(&Place::of(b, self.options.case))
    }

    /// A dependency's `manifest` as its build uses it, with its warnings
    /// kept (`Manifest::as_dependency_of`).
    /// The library `entry` names by version alone, from its recipe in the
    /// index: the version chosen, its source fetched and checked against the
    /// recipe, and CMake and Ninja at their pinned versions
    /// (`docs/en/specs/dependencies.md`, "Stage 2: using existing libraries
    /// through recipes"). Its package holds only its name, version and
    /// `[lib]`, its public headers being what CMake installs.
    fn recipe_package(
        &mut self,
        entry: &Entry<'_>,
        forgotten: bool,
        shell: &mut Shell,
    ) -> Result<(ResolvedPackage, Origin), ConfigError> {
        let name = entry.name;
        let at = Some(&entry.dependency.location);
        let plain = |message: String| ConfigError {
            message,
            location: at.cloned(),
            help: None,
            quoted: Vec::new(),
        };
        // Before the name becomes a path in the index.
        if !cuno_manifest::valid_package_name(name) {
            return Err(plain(format!(
                "the recipe index has no recipe for `{name}`, which is not a package name"
            )));
        }
        let mut recipe = recipe::read(self.options.index, name, self.options.fetch_host)
            .map_err(plain)?
            .ok_or_else(|| plain(format!("the recipe index has no recipe for `{name}`")))?;
        if recipe.name != name {
            return Err(plain(format!(
                "the recipe index's recipe for `{name}` names `{}`",
                recipe.name
            )));
        }
        if entry.dependency.system {
            return self.system_package(entry, &recipe, forgotten);
        }
        // Only the installed one can be used (`dependencies.md`, "System
        // libraries (Vulkan SDK, etc.)").
        if !recipe.builds() {
            let requirement = (entry.dependency.version.as_ref())
                .map(ToString::to_string)
                .unwrap_or_default();
            return Err(error(
                at,
                format!("`{name}` cannot be built from source"),
                format!("write {name} = {{ version = \"{requirement}\", system = true }}"),
            ));
        }
        let requirement = (entry.dependency.version.clone())
            .expect("a dependency on the index is written with its version");
        let record = self.record(name, forgotten).cloned();
        let locked_version = self.locked_version(name, forgotten);
        if let Some(upstream) = recipe.upstream.clone() {
            recipe.versions = self.upstream_versions(
                name,
                &upstream,
                Some(&requirement),
                record.as_ref(),
                locked_version.as_deref(),
                at,
            )?;
        }
        // A version every requirement seen meets, found by an earlier pass.
        let pinned = match self.pins.get(name) {
            Some(pin) => Some(
                (recipe.versions.iter())
                    .find(|v| &v.version == pin)
                    .ok_or_else(|| {
                        plain(format!(
                            "the recipe index no longer has `{name}` v{pin}, chosen while resolving"
                        ))
                    })?,
            ),
            None => None,
        };
        let chosen = match pinned {
            Some(chosen) => chosen,
            None => recipe
                .choose(&[&requirement], locked_version.as_deref())
                .ok_or_else(|| {
                    plain(format!(
                        "the recipe index has no version of `{name}` matching {requirement}"
                    ))
                })?,
        };
        let version = chosen.version.to_string();
        let recorded_here = matches!(
            &record,
            Some(LockedSource::Index { sha256, .. }) if Some(sha256) == chosen.sha256.as_ref()
        ) && locked_version.as_deref() == Some(version.as_str());
        if !recorded_here && self.options.lock == LockMode::Locked {
            return Err(needs_update(&format!(
                "`{name}` is not recorded as written"
            )));
        }
        // From `vendor/`, at the version and digest `Cuno.lock` records.
        let vendored = self.vendored(
            entry,
            forgotten,
            |s| matches!(s, LockedSource::Index { sha256, .. } if Some(sha256) == chosen.sha256.as_ref()),
        )?;
        let editable = vendored.is_some();
        let archived = if let Some((dir, _)) = vendored {
            Archived {
                package: cache::package_in(&dir),
                root: dir,
                // `vendored` matched it to the digest `Cuno.lock` records.
                sha256: chosen
                    .sha256
                    .clone()
                    .expect("a vendored copy is the one recorded"),
            }
        } else if self.deciding {
            // Not used: the pass that fetches follows.
            Archived {
                package: self.options.recipes_dir.join(name),
                root: self.options.recipes_dir.join(name),
                sha256: chosen.sha256.clone().unwrap_or_else(unfetched),
            }
        } else if let Some(upstream) = &recipe.upstream {
            self.fetch_release(name, upstream, chosen, at, shell)?
        } else {
            // Only `upstream_versions` gives a version without one.
            let sha256 = chosen
                .sha256
                .as_ref()
                .expect("a [[version]] has its SHA-256");
            self.cache.fetch_archive(
                &Wanted {
                    name,
                    url: &chosen.url,
                },
                Some(Expected::Recipe {
                    sha256,
                    version: &version,
                }),
                shell,
            )?
        };
        // Those this package asks for, checked where they are written, and
        // those others did in an earlier pass; a header-only recipe has
        // none, so any it is asked for is an error too.
        if let Some(e) = unknown_feature(
            name,
            &recipe,
            &entry.dependency.features,
            &entry.dependency.location,
        ) {
            return Err(e);
        }
        if recipe.kind == LibKind::HeaderOnly {
            return self.header_only_package(name, &recipe, &version, archived);
        }
        // Fetched by a command that builds, not here.
        let tools = self.cache.pinned_tools()?;
        let cmake = self.cache.tool_exe(tools.cmake);
        let ninja = self.cache.tool_exe(tools.ninja);
        let kind = match recipe.kind {
            LibKind::Static => "static",
            LibKind::Shared => "shared",
            LibKind::HeaderOnly => unreachable!("a header-only recipe builds nothing"),
        };
        let text = format!(
            "[package]\nname = \"{name}\"\nversion = \"{version}\"\n\n[lib]\nkind = \"{kind}\"\n"
        );
        let root = archived.package.clone();
        let mut manifest = parse_manifest(&text, &root.join(MANIFEST), &root)?.value;
        let mut features: BTreeSet<String> = entry.dependency.features.iter().cloned().collect();
        features.extend(self.feature_pins.get(name).into_iter().flatten().cloned());
        let build = RecipeBuild {
            source: root.clone(),
            editable,
            dir: self.options.recipes_dir.join(name),
            builds: self.options.home.join("builds"),
            options: recipe.options_for(chosen, &features),
            links: recipe.links.clone(),
            features: features.into_iter().collect(),
            cmake,
            ninja,
        };
        if let Some(lib) = &mut manifest.lib {
            lib.public_headers = vec![build.install_dir().join("include")];
        }
        manifest.package.license = recipe.license.clone();
        let manifest = self.as_dependency(manifest);
        let mut resolved = ResolvedPackage::new(root, manifest);
        resolved.kind = PackageKind::Recipe(Box::new(build));
        let origin = Origin {
            source: LockedSource::Index {
                // Not where the index is, which is the machine's
                // (`dependencies.md`, "`Cuno.lock`").
                index: CUNO_INDEX.to_owned(),
                sha256: archived.sha256,
            },
            fetched: Some(archived.root),
        };
        Ok((resolved, origin))
    }

    /// An `[upstream]` recipe's versions: the one `Cuno.lock` records
    /// alone, when it meets `requirement` and no earlier pass pinned
    /// another, so that upstream is not asked; else every release
    /// upstream's tags name, the recorded one with its SHA-256. With no
    /// `requirement` (a conflict being reported) they are always listed,
    /// so that the error weighs every release. A recorded digest that is
    /// not the verified release's is an error (`dependencies.md`, "The
    /// index and recipes").
    fn upstream_versions(
        &mut self,
        name: &str,
        upstream: &recipe::Upstream,
        requirement: Option<&semver::VersionReq>,
        record: Option<&LockedSource>,
        locked: Option<&str>,
        at: Option<&Location>,
    ) -> Result<Vec<recipe::RecipeVersion>, ConfigError> {
        let recorded = match record {
            Some(LockedSource::Index { sha256, .. }) => locked
                .and_then(|v| semver::Version::parse(v).ok())
                .map(|v| (v, sha256.clone())),
            _ => None,
        };
        if let Some((version, sha256)) = &recorded
            && let Some(verified) = &upstream.verified
            && verified.version == *version
            && verified.sha256 != *sha256
        {
            return Err(error(
                at,
                format!(
                    "`{name}` v{version} is recorded in Cuno.lock with sha256 {sha256}, but cuno verified it as {}",
                    verified.sha256
                ),
                format!("run cuno update {name} to fetch it again"),
            ));
        }
        if let Some((version, sha256)) = &recorded
            && requirement.is_some_and(|r| r.matches(version))
            && self.pins.get(name).is_none_or(|pin| pin == version)
        {
            // The tag is its pattern's spelling of the version, which only
            // a fetch needs to be upstream's own (`fetch_release`).
            let tag = upstream
                .tag_pattern
                .replace("{version}", &version.to_string());
            return Ok(vec![recipe::RecipeVersion {
                url: upstream.url(&tag, version),
                version: version.clone(),
                sha256: Some(sha256.clone()),
                options: BTreeMap::new(),
            }]);
        }
        let mut versions = upstream.versions(&self.tags_of(name, upstream, at)?);
        if let Some((version, sha256)) = recorded {
            for v in versions.iter_mut().filter(|v| v.version == version) {
                v.sha256 = Some(sha256.clone());
            }
        }
        Ok(versions)
    }

    /// The tags of `name`'s `[upstream]` repository, listed once per
    /// resolution however many passes and packages ask.
    fn tags_of(
        &mut self,
        name: &str,
        upstream: &recipe::Upstream,
        at: Option<&Location>,
    ) -> Result<Vec<String>, ConfigError> {
        if let Some(tags) = self.seen.tags.get(&upstream.git) {
            return Ok(tags.clone());
        }
        let tags = upstream_tags(name, upstream, self.options).map_err(|e| ConfigError {
            location: at.cloned(),
            ..e
        })?;
        self.seen.tags.insert(upstream.git.clone(), tags.clone());
        Ok(tags)
    }

    /// The archive of the release `chosen` of an `[upstream]` recipe:
    /// checked against the SHA-256 the recipe verified or `Cuno.lock`
    /// records, or fetched once per resolution and recorded when there is
    /// none.
    fn fetch_release(
        &mut self,
        name: &str,
        upstream: &recipe::Upstream,
        chosen: &recipe::RecipeVersion,
        at: Option<&Location>,
        shell: &mut Shell,
    ) -> Result<Archived, ConfigError> {
        let Some(sha256) = &chosen.sha256 else {
            if let Some(archived) = self.seen.archives.get(&chosen.url) {
                return Ok(archived.clone());
            }
            let wanted = Wanted {
                name,
                url: &chosen.url,
            };
            let archived = self.cache.fetch_archive(&wanted, None, shell)?;
            self.seen
                .archives
                .insert(chosen.url.clone(), archived.clone());
            return Ok(archived);
        };
        // A cached archive is found by its digest, and its URL is never
        // used. To download one, the recorded version's URL, spelled from
        // the tag pattern, may not be upstream's (`3.4` for 3.4.0), so the
        // tag is looked up. Offline, `fetch_archive` says it is not cached.
        let download =
            self.options.network != Network::Offline && !self.cache.holds_archive(sha256)?;
        let url = if download {
            upstream
                .versions(&self.tags_of(name, upstream, at)?)
                .into_iter()
                .find(|v| v.version == chosen.version)
                .map(|v| v.url)
                .ok_or_else(|| {
                    error(
                        at,
                        format!(
                            "`{name}` v{} is recorded in Cuno.lock, but {} has no release of it",
                            chosen.version, upstream.git
                        ),
                        format!("run cuno update {name}"),
                    )
                })?
        } else {
            chosen.url.clone()
        };
        // The verified release's digest is the recipe's: a recorded one that
        // differs was refused in `upstream_versions`.
        let verified = upstream
            .verified
            .as_ref()
            .is_some_and(|v| v.version == chosen.version && v.sha256 == *sha256);
        let version = chosen.version.to_string();
        let expected = if verified {
            Expected::Recipe {
                sha256,
                version: &version,
            }
        } else {
            Expected::Locked(sha256)
        };
        self.cache
            .fetch_archive(&Wanted { name, url: &url }, Some(expected), shell)
    }

    /// The package a header-only recipe gives: its headers where its
    /// `include` is in the archive, nothing built or linked, and so no
    /// CMake fetched (`dependencies.md`, "The index and recipes").
    fn header_only_package(
        &mut self,
        name: &str,
        recipe: &recipe::Recipe,
        version: &str,
        archived: Archived,
    ) -> Result<(ResolvedPackage, Origin), ConfigError> {
        let plain = |message: String| ConfigError {
            message,
            location: None,
            help: None,
            quoted: Vec::new(),
        };
        // `recipe::read` refuses a header-only recipe without one.
        let include = recipe
            .include
            .as_deref()
            .expect("a header-only recipe names its include");
        // Lexical, so `.` names the archive's top itself.
        let headers = cuno_core::paths::lexical(&archived.package.join(include));
        // The first pass only decides versions, fetching no archive (its
        // `archived` names a directory that need not exist); the pass that
        // fetches checks the directory.
        if !self.deciding && !headers.is_dir() {
            return Err(plain(format!(
                "the source of `{name}` v{version} has no directory {include}, which its recipe names as include"
            )));
        }
        let root = archived.package.clone();
        let text = format!(
            "[package]
name = \"{name}\"
version = \"{version}\"

[lib]
kind = \"header-only\"
"
        );
        let mut manifest = parse_manifest(&text, &root.join(MANIFEST), &root)?.value;
        if let Some(lib) = &mut manifest.lib {
            lib.public_headers = vec![headers];
        }
        manifest.package.license = recipe.license.clone();
        // The system libraries its `[platform.<OS>]` names for this OS,
        // which the linker finds where it always looks
        // (`dependencies.md`, "The index and recipes").
        if !recipe.links.is_empty() {
            manifest.build.links = Some(recipe.links.clone());
        }
        let manifest = self.as_dependency(manifest);
        let mut resolved = ResolvedPackage::new(root, manifest);
        resolved.kind = PackageKind::HeaderOnly;
        let origin = Origin {
            source: LockedSource::Index {
                index: CUNO_INDEX.to_owned(),
                sha256: archived.sha256,
            },
            fetched: Some(archived.root),
        };
        Ok((resolved, origin))
    }

    /// What to do when the version of `entry`'s library, chosen for an
    /// earlier requirement, does not meet `all`, every requirement on it
    /// seen: with a version of the index meeting them all, a restart with
    /// it pinned (returned as an error the caller does not show); without,
    /// the error naming each requirement and who wrote it.
    fn meet_all(
        &mut self,
        entry: &Entry<'_>,
        forgotten: bool,
        all: Vec<(String, semver::VersionReq)>,
    ) -> ConfigError {
        let name = entry.name;
        let wanted: Vec<&semver::VersionReq> = all.iter().map(|(_, r)| r).collect();
        let mut recipe = match recipe::read(self.options.index, name, self.options.fetch_host) {
            Ok(recipe) => recipe,
            Err(message) => return error(Some(&entry.dependency.location), message, ""),
        };
        let locked = self.locked_version(name, forgotten);
        if let Some(recipe) = &mut recipe
            && let Some(upstream) = recipe.upstream.clone()
        {
            let record = self.record(name, forgotten).cloned();
            match self.upstream_versions(
                name,
                &upstream,
                None,
                record.as_ref(),
                locked.as_deref(),
                Some(&entry.dependency.location),
            ) {
                Ok(versions) => recipe.versions = versions,
                Err(e) => return e,
            }
        }
        let meeting = recipe
            .as_ref()
            .and_then(|r| r.choose(&wanted, locked.as_deref()))
            .map(|v| v.version.clone());
        if let Some(version) = meeting {
            self.restart = Some(Restart::Version(name.to_owned(), version));
            return ConfigError {
                message: format!("`{name}` is resolved again"),
                location: None,
                help: None,
                quoted: Vec::new(),
            };
        }
        let needs: Vec<String> = all
            .iter()
            .map(|(dependent, requirement)| format!("as {requirement} by {dependent}"))
            .collect();
        error(
            Some(&entry.dependency.location),
            format!(
                "`{name}` is needed {}, and no version in the recipe index meets them all",
                needs.join(", ")
            ),
            "change one of these requirements",
        )
    }

    /// Where `entry`'s package is in `vendor/`, with the record `Cuno.lock`
    /// keeps of it, when the project vendors its dependencies: the record
    /// has to be one `written` holds, as `Cuno.toml` writes it
    /// (`dependencies.md`, "vendor (dependencies kept in the repository)").
    fn vendored(
        &self,
        entry: &Entry<'_>,
        forgotten: bool,
        written: impl Fn(&LockedSource) -> bool,
    ) -> Result<Option<(PathBuf, LockedSource)>, ConfigError> {
        let Some(vendor) = self.options.vendor else {
            return Ok(None);
        };
        let name = entry.name;
        let at = Some(&entry.dependency.location);
        let help = "run cuno vendor to copy it";
        let record = (self.record(name, forgotten))
            .filter(|s| written(s))
            .cloned()
            .zip(self.old.and_then(|lock| lock.get(name)));
        let Some((source, locked)) = record else {
            return Err(error(
                at,
                format!("`{name}` is not in vendor/ as Cuno.toml writes it"),
                help,
            ));
        };
        // The name and version make a path: only as a package's name and a
        // version may, not reaching out of vendor/ by a lock written so.
        if !cuno_manifest::valid_package_name(name)
            || semver::Version::parse(&locked.version).is_err()
        {
            return Err(error(
                at,
                format!("`{name}` is not in vendor/ as Cuno.toml writes it"),
                help,
            ));
        }
        let dir = vendor.join(format!("{name}-{}", locked.version));
        if !dir.is_dir() {
            return Err(error(
                at,
                format!("`{name}` v{} is not in vendor/", locked.version),
                help,
            ));
        }
        Ok(Some((dir, source)))
    }

    /// Whether `Cuno.lock`'s record of `name`, reached through `chain`, is
    /// not used.
    fn forgotten(&self, name: &str, chain: &[String]) -> bool {
        match &self.options.forget {
            Forget::Nothing => false,
            Forget::Everything => true,
            // A package the old lock does not know is new, and has no
            // record to forget.
            Forget::Below(below) => self.below.contains(name) || chain.contains(below),
        }
    }

    /// `entry`'s library as installed, as `recipe`'s `[system]` says to
    /// find it: a header-only package whose headers, libraries and the
    /// directory they are in its dependents use (`dependencies.md`,
    /// "System libraries (Vulkan SDK, etc.)").
    fn system_package(
        &mut self,
        entry: &Entry<'_>,
        recipe: &recipe::Recipe,
        forgotten: bool,
    ) -> Result<(ResolvedPackage, Origin), ConfigError> {
        let name = entry.name;
        let at = Some(&entry.dependency.location);
        let Some(system) = &recipe.system else {
            return Err(error(
                at,
                format!("the recipe of `{name}` does not say how to find an installed one"),
                "remove system = true to build it from source",
            ));
        };
        let Installed {
            root,
            version,
            headers,
            lib_dirs,
            run_dirs,
        } = installed(
            name,
            system,
            self.options.env,
            self.options.cwd,
            self.options.fetch_host,
        )
        .map_err(|(m, h)| error(at, m, h))?;
        let requirement = (entry.dependency.version.as_ref())
            .expect("a dependency on the index is written with its version");
        if !requirement.matches(&version) {
            return Err(error(
                at,
                format!(
                    "the installed `{name}` at {} is {version}, which does not meet {requirement}",
                    root.display()
                ),
                "",
            ));
        }
        let recorded = matches!(self.record(name, forgotten), Some(LockedSource::System))
            && (self.old.and_then(|lock| lock.get(name)))
                .is_some_and(|p| p.version == version.to_string());
        if !recorded && self.options.lock == LockMode::Locked {
            let what = if self.old.and_then(|lock| lock.get(name)).is_some() {
                "changed"
            } else {
                "is new"
            };
            return Err(needs_update(&format!("`{name}` {what}")));
        }
        let text = format!(
            "[package]\nname = \"{name}\"\nversion = \"{version}\"\n\n[lib]\nkind = \"header-only\"\n"
        );
        let mut manifest = parse_manifest(&text, &root.join(MANIFEST), &root)?.value;
        if let Some(lib) = &mut manifest.lib {
            lib.public_headers = headers.into_iter().collect();
        }
        manifest.package.license = recipe.license.clone();
        // Linked from where it is installed; no DLL is copied, the one the
        // driver or the system placed is loaded.
        manifest.build.links = Some(system.links.clone());
        manifest.build.lib_dirs = Some(lib_dirs);
        let manifest = self.as_dependency(manifest);
        let origin = Origin {
            source: LockedSource::System,
            fetched: None,
        };
        let mut resolved = ResolvedPackage::new(root, manifest);
        resolved.kind = PackageKind::Installed;
        resolved.run_dirs = run_dirs;
        Ok((resolved, origin))
    }

    /// The version `Cuno.lock` records for `name` from the index, unless it
    /// is forgotten (`cuno update`).
    fn locked_version(&self, name: &str, forgotten: bool) -> Option<String> {
        (self.record(name, forgotten))
            .filter(|r| matches!(r, LockedSource::Index { .. }))
            .and_then(|_| self.old.and_then(|lock| lock.get(name)))
            .map(|p| p.version.clone())
    }

    fn as_dependency(&mut self, manifest: Manifest) -> Manifest {
        let (manifest, warnings) = manifest.as_dependency_of(&self.root_manifest, self.options.os);
        self.warnings.extend(warnings.into_iter().map(warning));
        manifest
    }
}

/// One entry of a package's `[dependencies]`, for the errors about it,
/// which name it and the `Cuno.toml` it is written in
/// (`dependencies.md`, "When sources are fetched and what is used").
struct Entry<'a> {
    name: &'a str,
    dependency: &'a Dependency,
    /// What it points at, as an error shows it: its directory, or its
    /// repository.
    shown: String,
}

impl Entry<'_> {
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

/// Whether `source` may be on this machine or a share rather than on a
/// server, which a fetched package may not name: a `file://` URL, or a Git
/// repository not written in one of the remote forms `https://`,
/// `ssh://` or `user@host:path`. Remote forms are listed rather than local
/// ones refused, since git reads any other value, `repo`, `x/../..` or
/// `C:repo`, as a path. They are the forms that also authenticate the
/// server; loosening them later is compatible, tightening is not.
fn names_local_source(source: &DependencySource) -> bool {
    match source {
        // The index is the user's own, set in their config.
        DependencySource::Path(_) | DependencySource::Index => false,
        DependencySource::Url { url } => url.to_ascii_lowercase().starts_with("file:"),
        DependencySource::Git { url, .. } => {
            let lower = url.to_ascii_lowercase();
            let scheme = ["https://", "ssh://"].iter().any(|s| lower.starts_with(s));
            // `user@host:path`: a user and a host of more than one
            // character before the `:`, so that `C:` is never one.
            let scp = url.split_once(':').is_some_and(|(before, _)| {
                before
                    .split_once('@')
                    .is_some_and(|(user, host)| !user.is_empty() && host.len() > 1)
                    && !before.contains(['/', '\\'])
            });
            !(scheme || scp)
        }
    }
}

/// `source` as an error shows it: `path <directory>`, or `git <URL>` with
/// the `tag`, `rev` or `branch` written.
fn written(source: &DependencySource, cwd: &Path) -> String {
    match source {
        DependencySource::Path(path) => format!("path {}", shown_dir(path, cwd)),
        DependencySource::Url { url } => format!("url {url}"),
        DependencySource::Index => "the recipe index".to_owned(),
        DependencySource::Git { url, reference } => match reference.written() {
            Some((key, value)) => format!("git {url} ({key} `{value}`)"),
            None => format!("git {url}"),
        },
    }
}

/// `path` as shown from `cwd`: `.` for `cwd` itself, which [`shown_path`]
/// writes empty.
fn shown_dir(path: &Path, cwd: &Path) -> String {
    match shown_path(path, cwd).display().to_string() {
        shown if shown.is_empty() => ".".to_owned(),
        shown => shown,
    }
}

/// `path` as `Cuno.lock` records it: from `base`, through `..` where it
/// lies outside, `/`-separated; absolute when the two share no root (another
/// drive).
pub fn relative_path(path: &Path, base: &Path, case: NameCase) -> String {
    let (path, base) = (
        cuno_core::paths::lexical(path),
        cuno_core::paths::lexical(base),
    );
    let same = |a: &std::path::Component<'_>, b: &std::path::Component<'_>| match case {
        NameCase::Insensitive => a
            .as_os_str()
            .to_string_lossy()
            .eq_ignore_ascii_case(&b.as_os_str().to_string_lossy()),
        NameCase::Sensitive => a == b,
    };
    let (ours, theirs): (Vec<_>, Vec<_>) =
        (path.components().collect(), base.components().collect());
    let shared = ours
        .iter()
        .zip(&theirs)
        .take_while(|(a, b)| same(a, b))
        .count();
    if shared == 0 {
        return slashed(&path);
    }
    let mut parts: Vec<String> = vec!["..".to_owned(); theirs.len() - shared];
    parts.extend(
        ours[shared..]
            .iter()
            .map(|c| c.as_os_str().to_string_lossy().into_owned()),
    );
    if parts.is_empty() {
        ".".to_owned()
    } else {
        parts.join("/")
    }
}

/// `path` with `/` between its parts.
fn slashed(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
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
    let help = help.into();
    ConfigError {
        message,
        location: location.cloned(),
        // An empty one is none: no bare `help:` line.
        help: (!help.is_empty()).then_some(help),
        quoted: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::sync::Mutex;

    /// What a shell wrote, kept for the test to read.
    #[derive(Clone, Default)]
    struct Captured(Arc<Mutex<Vec<u8>>>);

    impl Write for Captured {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl Captured {
        fn text(&self) -> String {
            String::from_utf8_lossy(&self.0.lock().unwrap()).into_owned()
        }
    }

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
    fn resolve_in(dir: &Path, root: &str, case: NameCase) -> Result<Resolved, ConfigError> {
        let root = dir.join(root);
        let manifest = load_manifest(&Project { root: root.clone() }, dir)
            .unwrap()
            .value;
        resolve_with(
            ResolvedPackage::new(root, manifest),
            dir,
            case,
            Network::Online,
            LockMode::Write,
        )
        .0
    }

    /// Resolves `root` with the cuno home `dir/home`, and what it printed.
    fn resolve_with(
        root: ResolvedPackage,
        dir: &Path,
        case: NameCase,
        network: Network,
        lock: LockMode,
    ) -> (Result<Resolved, ConfigError>, String) {
        let env = Env::from_process();
        let runner = cuno_toolchain::SystemRunner::with_limit(GIT_TIMEOUT);
        let home = dir.join("home");
        let options = ResolveOptions {
            case,
            fetch_host: cuno_core::HostOs::Windows,
            os: Os::Windows,
            cwd: dir,
            home: &home,
            env: &env,
            runner: &runner,
            downloader: Err("no download in these tests".to_owned()),
            network,
            lock,
            forget: Forget::Nothing,
            prefetched: &[],
            index: None,
            recipes_dir: &dir.join("recipes"),
            vendor: None,
        };
        let out = Captured::default();
        let mut shell = Shell::new(Box::new(out.clone()), None, &env, false);
        let result = resolve(root, &options, &mut shell);
        (result, out.text())
    }

    /// Resolves the package in `dir/app`.
    fn resolve_app(dir: &Path) -> Result<Resolved, ConfigError> {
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
        let app = resolve_app(dir.path()).unwrap().root;
        let order: Vec<&str> = app
            .dependencies_in_build_order()
            .iter()
            .map(|p| p.manifest.package.name.as_str())
            .collect();
        assert_eq!(order, ["base", "geo"]);
    }

    /// A source on this machine or a share is told from one on a server: a
    /// `file://` URL in any case, and a repository git reads as a path.
    ///
    /// Mutation: refuse a remote form, accept a value outside them (an
    /// unauthenticated `git://` or `http://` among them), or take `C:` for a
    /// host; this test fails.
    #[test]
    fn a_local_source_is_told_apart() {
        let git = |url: &str| DependencySource::Git {
            url: url.into(),
            reference: cuno_manifest::GitReference::DefaultBranch,
        };
        let url = |url: &str| DependencySource::Url { url: url.into() };
        for (source, local) in [
            (url("file:///C:/m/f.zip"), true),
            (url("FILE:////server/share/f.zip"), true),
            (url("https://x/f.zip"), false),
            (git("file:///C:/repo"), true),
            (git("C:/repo"), true),
            (git("C:\\repo"), true),
            (git("\\\\server\\share\\repo"), true),
            (git("/srv/repo"), true),
            (git("./repo"), true),
            (git("git@github.com:x/y.git"), false),
            (git("https://github.com/x/y.git"), false),
            (git("ssh://git@host/x.git"), false),
            (git("repo"), true),
            (git("sub/repo"), true),
            (git("@C:/repo"), true),
            (git("a@b/c:d"), true),
            (git("git://host/x.git"), true),
            (git("http://host/x.git"), true),
            (git("x/../../repo"), true),
            (git("C:repo"), true),
        ] {
            assert_eq!(names_local_source(&source), local, "{source:?}");
        }
    }

    /// A path is recorded from the root, through `..` where it lies outside
    /// it, `/`-separated, with case folded as the host folds it.
    ///
    /// Mutation: keep `\`, drop the `..`, or compare case on Windows; this
    /// test fails.
    #[test]
    fn a_path_is_recorded_from_the_root() {
        let root = Path::new("C:/w/App");
        for (path, want) in [
            ("C:/w/geo", "../geo"),
            ("C:/w/app/libs/x", "libs/x"),
            ("C:/w/App", "."),
            ("D:/other", "D:/other"),
        ] {
            assert_eq!(
                relative_path(Path::new(path), root, NameCase::Insensitive),
                want,
                "{path}"
            );
        }
    }

    /// One package reached by two spellings of its directory, through
    /// `..` and in another case, is one package.
    ///
    /// Mutation: compare the paths as written; this test fails.
    // Written for Windows (its paths, names or programs); runs on
    // Linux once #614 rewrites it.
    #[cfg(windows)]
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
        let app = resolve_app(dir.path()).unwrap().root;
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
    // Written for Windows (its paths, names or programs); runs on
    // Linux once #614 rewrites it.
    #[cfg(windows)]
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
        let fmt = &loaded.root.dependencies[0].manifest;
        assert_eq!(fmt.build.runtime, Some(cuno_manifest::Runtime::Static));
        assert_eq!(fmt.build.exceptions, None);
        assert_eq!(fmt.build.defines, Some(vec!["FMT_OWN".to_owned()]));
        let windows = &fmt.platform[&Os::Windows];
        assert_eq!((windows.runtime, windows.rtti), (None, Some(false)));
        assert_eq!(fmt.platform[&Os::Linux].runtime, None);
        assert_eq!(fmt.profiles, loaded.root.manifest.profiles);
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

    /// An installed library's version is the first three parts of its
    /// directory's name, each digits alone; a relative variable is read
    /// from where cuno runs; the installation needs its header and library
    /// directories (`dependencies.md`, "System libraries (Vulkan SDK,
    /// etc.)").
    ///
    /// Mutation: take fewer than three parts, accept a sign or a letter,
    /// read a relative variable as it is, skip the directories' check, or
    /// join a drive-relative variable to the current directory; this test
    /// fails.
    #[test]
    fn an_installation_s_version_is_its_directory_s_name() {
        let dir = tempfile::tempdir().unwrap();
        let system = recipe::System {
            env: "SDK".to_owned(),
            include: "Include".to_owned(),
            lib: "Lib".to_owned(),
            version: recipe::VersionFrom::Directory,
            links: vec!["sdk".to_owned()],
        };
        let install = |name: &str| {
            let root = dir.path().join(name);
            std::fs::create_dir_all(root.join("Include")).unwrap();
            std::fs::create_dir_all(root.join("Lib")).unwrap();
            root
        };
        let at = |value: &str, cwd: &Path| {
            let env = Env::from_pairs(
                [(
                    std::ffi::OsString::from("SDK"),
                    std::ffi::OsString::from(value),
                )],
                cuno_core::NameCase::Insensitive,
            );
            installed("sdk", &system, &env, cwd, cuno_core::HostOs::Windows)
        };
        for (name, version) in [
            ("1.4.341.1", "1.4.341"),
            ("1.2.3", "1.2.3"),
            ("01.2.3", "1.2.3"),
        ] {
            let root = install(name);
            let Installed {
                root: found,
                version: read,
                ..
            } = at(&root.display().to_string(), dir.path()).unwrap();
            assert_eq!(
                (found, read.to_string()),
                (root, version.to_owned()),
                "{name}"
            );
        }
        for name in [
            "1.4",
            "v1.4.341",
            "1.2.3-rc1",
            "+1.+2.+3",
            "1..2.3",
            "latest",
        ] {
            let root = install(name);
            let (message, _) = at(&root.display().to_string(), dir.path()).unwrap_err();
            assert!(
                message.starts_with("cannot read the version"),
                "{name}: {message}"
            );
        }
        // Relative, from where cuno runs.
        install("2.0.0");
        let found = at("2.0.0", dir.path()).unwrap().root;
        assert_eq!(found, dir.path().join("2.0.0"));
        // Depending on the current drive: refused, not read from it.
        if cfg!(windows) {
            for value in ["C:1.4.300", r"\VulkanSDK", "/VulkanSDK", "C:"] {
                assert_eq!(
                    at(value, dir.path()).unwrap_err(),
                    (
                        format!("SDK is `{value}`, which depends on the current drive"),
                        "set SDK to an absolute path, or a path relative to the current directory"
                            .to_owned()
                    ),
                    "{value}"
                );
            }
        }
        // Without its library directory.
        let bare = dir.path().join("3.0.0");
        std::fs::create_dir_all(bare.join("Include")).unwrap();
        let (message, help) = at(&bare.display().to_string(), dir.path()).unwrap_err();
        assert_eq!(
            (message, help),
            (
                format!("the installed `sdk` at {} has no Lib", bare.display()),
                "set SDK to where sdk is installed".to_owned()
            )
        );
    }

    /// A recipe's [`recipe::System`] reading its version from `v/v.h`'s
    /// `V_VERSION`, with variable `SDK`.
    fn header_system() -> recipe::System {
        recipe::System {
            env: "SDK".to_owned(),
            include: "include".to_owned(),
            lib: "lib".to_owned(),
            version: recipe::VersionFrom::Header {
                header: "v/v.h".to_owned(),
                name: "V_VERSION".to_owned(),
            },
            links: vec!["v".to_owned()],
        }
    }

    /// `SDK` set to `root`.
    fn sdk_at(root: &Path) -> Env {
        Env::from_pairs(
            [(std::ffi::OsString::from("SDK"), root.as_os_str().to_owned())],
            cuno_core::NameCase::Insensitive,
        )
    }

    /// An installation at `root` whose `include/v/v.h` holds `header`.
    fn install_header(root: &Path, header: &str) {
        std::fs::create_dir_all(root.join("include/v")).unwrap();
        std::fs::create_dir_all(root.join("lib")).unwrap();
        std::fs::write(root.join("include/v/v.h"), header).unwrap();
    }

    /// `version = "header"` reads the macro's string, or the last three
    /// arguments of a `VK_MAKE_API_VERSION`-like call, an argument that is
    /// a macro being read from the header's own `#define`, as Vulkan's
    /// `vulkan_core.h` writes them (`dependencies.md`, "System libraries
    /// (Vulkan SDK, etc.)").
    ///
    /// Mutation: read the wrong argument (the first three), skip the macro
    /// lookup (take the name as it is), take a commented-out or
    /// function-like define, keep a trailing `//` comment, read a `/*` in
    /// a string as a comment, refuse a `U`/`L`/`UL`/`ULL` suffix or the
    /// parentheses, or leave a continued line unjoined; this test fails.
    #[test]
    fn a_header_version_is_the_macro_s_value() {
        let dir = tempfile::tempdir().unwrap();
        // The lines of vulkan_core.h (Vulkan-Headers, main), the version
        // made distinct in each part.
        let vulkan = "\
#define VK_MAKE_API_VERSION(variant, major, minor, patch) \\\n    ((((uint32_t)(variant)) << 29U) | ((uint32_t)(patch)))\n\
\n\
//#define V_VERSION VK_MAKE_API_VERSION(0, 9, 9, 9) // Patch version should always be set to 0\n\
// Version of this file\n\
#define VK_HEADER_VERSION 370\n\
// Complete version of this file\n\
#define V_VERSION VK_MAKE_API_VERSION(0, 1, 4, VK_HEADER_VERSION)\n";
        for (header, version) in [
            (vulkan, "1.4.370"),
            ("#define V_VERSION \"1.4.341\"\n", "1.4.341"),
            ("  #  define V_VERSION \"2.0.1.7\" /* full */\n", "2.0.1"),
            ("#define V_VERSION V_MAKE(5, 6, 7, 8)\n", "6.7.8"),
            // A trailing `//` comment.
            ("#define V_VERSION \"1.2.3\" // the release\n", "1.2.3"),
            // A define in a comment over lines is not a second definition.
            (
                "/*\n#define V_VERSION \"9.9.9\"\n*/\n#define V_VERSION \"1.2.4\"\n",
                "1.2.4",
            ),
            // A comment's opening in a string is not one.
            (
                "#define V_GLOB \"x/*.h\"\n#define V_VERSION \"1.2.5\"\n",
                "1.2.5",
            ),
            // Suffixes, and one pair of parentheses.
            (
                "#define V_PATCH (370ULL)\n#define V_VERSION V_MAKE(0U, 1L, 4UL, V_PATCH)\n",
                "1.4.370",
            ),
            ("#define V_VERSION V_MAKE(0, (2), 3u, 4ul)\n", "2.3.4"),
            // A definition continued on the next line.
            ("#define V_VERSION \\\n    V_MAKE(0, 1, 5, 6)\n", "1.5.6"),
            ("#define V_VERSION \\\r\n    \"1.5.7\"\r\n", "1.5.7"),
        ] {
            let root = dir.path().join(version);
            install_header(&root, header);
            let Installed {
                root: found,
                version: read,
                ..
            } = installed(
                "v",
                &header_system(),
                &sdk_at(&root),
                dir.path(),
                cuno_core::HostOs::Linux,
            )
            .unwrap();
            assert_eq!((found, read.to_string()), (root, version.to_owned()));
        }
    }

    /// A header that is missing, lacks the macro, gives a value that is
    /// not a version, or defines the macro (or a macro it reads) more than
    /// once, is the error that names the header; a missing one says to
    /// install the library or set its variable (`dependencies.md`, "System
    /// libraries (Vulkan SDK, etc.)").
    ///
    /// Mutation: read a version from any of them, take the first (or the
    /// last) of two definitions, read a `#define` in a comment over lines,
    /// accept two pairs of parentheses, name the installation rather than
    /// the header, or give a missing header an empty help; this test
    /// fails.
    #[test]
    fn an_unreadable_header_is_the_version_error() {
        let dir = tempfile::tempdir().unwrap();
        for (i, header) in [
            None,
            Some("#define OTHER \"1.2.3\"\n"),
            Some("#define V_VERSION 370\n"),
            Some("#define V_VERSION \"1.2\"\n"),
            Some("#define V_VERSION V_MAKE(0, 1, 4)\n"),
            Some("#define V_VERSION V_MAKE(0, 1, 4, UNDEFINED)\n"),
            Some("#define V_VERSION V_MAKE(0, 1, 4, -2)\n"),
            Some("#define V_VERSION(x) \"1.2.3\"\n"),
            Some("#if V_NEW\n#define V_VERSION \"1.2.3\"\n#else\n#define V_VERSION \"1.2.4\"\n#endif\n"),
            Some("#define V_VERSION \"1.2.3\"\n#undef V_VERSION\n#define V_VERSION \"1.2.4\"\n"),
            Some("#define P 1\n#define P 2\n#define V_VERSION V_MAKE(0, 1, 4, P)\n"),
            Some("/*\n#define V_VERSION \"1.2.3\"\n*/\n"),
            Some("#define V_VERSION V_MAKE(0, 1, 4, ((5)))\n"),
            Some("#define V_VERSION V_MAKE(0, 1, 4, 5UU)\n"),
        ]
        .into_iter()
        .enumerate()
        {
            let root = dir.path().join(i.to_string());
            install_header(&root, header.unwrap_or_default());
            if header.is_none() {
                std::fs::remove_file(root.join("include/v/v.h")).unwrap();
            }
            let help = if header.is_none() {
                "install v, or set SDK to where it is"
            } else {
                ""
            };
            let (message, help_given) = installed(
                "v",
                &header_system(),
                &sdk_at(&root),
                dir.path(),
                cuno_core::HostOs::Linux,
            )
            .unwrap_err();
            assert_eq!(
                (message, help_given),
                (
                    format!(
                        "cannot read the version of the installed `v` from {}",
                        root.join("include").join("v/v.h").display()
                    ),
                    help.to_owned()
                ),
                "{header:?}"
            );
        }
    }

    /// Under a distribution's root (the variable unset, on Linux) the
    /// libraries are looked for in `lib` and in the distributions'
    /// directories that exist, so that a `libv.so` in
    /// `lib/x86_64-linux-gnu` is in the package's `lib-dirs`, where the
    /// build record's `libraries()` finds and compares it (guarded in
    /// cuno-build by `a_link_reads_the_libraries_found_in_lib_dirs`); an
    /// installation the variable names searches `lib` alone, and is loaded
    /// from it at run time, where a distribution's root is left to the
    /// system's own search (`dependencies.md`, "System libraries (Vulkan
    /// SDK, etc.)").
    ///
    /// Mutation: search `lib` alone under the distribution's root, leave
    /// out `lib64`, add a directory that does not exist, list a recipe's
    /// `lib` twice when it is one of them, or add them for a named
    /// installation; give the distribution's root run directories, or the
    /// named installation none; this test fails.
    #[test]
    fn a_distribution_s_library_directories_are_searched() {
        let dir = tempfile::tempdir().unwrap();
        let usr = dir.path().join("usr");
        install_header(&usr, "#define V_VERSION \"1.4.341\"\n");
        let multiarch = usr.join("lib/x86_64-linux-gnu");
        std::fs::create_dir_all(&multiarch).unwrap();
        std::fs::write(multiarch.join("libv.so"), "").unwrap();
        let empty = Env::from_pairs([], cuno_core::NameCase::Sensitive);
        let found = installed_in(
            "v",
            &header_system(),
            &empty,
            dir.path(),
            cuno_core::HostOs::Linux,
            &usr,
        )
        .unwrap();
        assert_eq!(
            (found.root.as_path(), found.version.to_string()),
            (usr.as_path(), "1.4.341".to_owned())
        );
        assert_eq!(found.lib_dirs, [usr.join("lib"), multiarch.clone()]);
        assert_eq!(found.run_dirs, Vec::<PathBuf>::new());
        assert!(
            found.lib_dirs.iter().any(|d| d.join("libv.so").is_file()),
            "{:?}",
            found.lib_dirs
        );
        // Named by the variable: its `lib` alone.
        let named = installed_in(
            "v",
            &header_system(),
            &sdk_at(&usr),
            dir.path(),
            cuno_core::HostOs::Linux,
            Path::new("/nowhere"),
        )
        .unwrap();
        assert_eq!(named.lib_dirs, [usr.join("lib")]);
        assert_eq!(named.run_dirs, [usr.join("lib")]);
        // Fedora's `lib64`, after Debian's; and a recipe whose `lib` is one
        // of them has it once.
        let lib64 = usr.join("lib64");
        std::fs::create_dir_all(&lib64).unwrap();
        let on = |lib: &str| {
            let system = recipe::System {
                lib: lib.to_owned(),
                ..header_system()
            };
            let found = installed_in(
                "v",
                &system,
                &empty,
                dir.path(),
                cuno_core::HostOs::Linux,
                &usr,
            );
            found.unwrap().lib_dirs
        };
        assert_eq!(
            on("lib"),
            [usr.join("lib"), multiarch.clone(), lib64.clone()]
        );
        assert_eq!(on("lib64"), [lib64.clone(), multiarch.clone()]);
        assert_eq!(on("lib/x86_64-linux-gnu"), [multiarch, lib64]);
    }

    /// A distribution's `include` (`/usr/include`, the variable unset or
    /// naming it) is no header directory of the package: the compiler
    /// searches it already, and `-isystem /usr/include` breaks the C++
    /// library's `#include_next <stdlib.h>`; a directory under it, or
    /// another installation's, is (`dependencies.md`, "System libraries
    /// (Vulkan SDK, etc.)"). The build of a C++ program against the real
    /// `/usr` is guarded by `tests/recipes.rs`'
    /// `a_library_under_usr_leaves_the_cxx_headers_working`.
    ///
    /// Mutation: give the package `<distribution>/include` as its headers;
    /// this test fails.
    #[test]
    fn the_distribution_s_include_is_not_a_header_directory() {
        let dir = tempfile::tempdir().unwrap();
        let usr = dir.path().join("usr");
        install_header(&usr, "#define V_VERSION \"1.4.341\"\n");
        let empty = Env::from_pairs([], cuno_core::NameCase::Sensitive);
        let headers = |system: &recipe::System, env: &Env| {
            installed_in("v", system, env, dir.path(), cuno_core::HostOs::Linux, &usr)
                .unwrap()
                .headers
        };
        assert_eq!(headers(&header_system(), &empty), None);
        assert_eq!(headers(&header_system(), &sdk_at(&usr)), None);
        let below = recipe::System {
            include: "include/v".to_owned(),
            version: recipe::VersionFrom::Header {
                header: "v.h".to_owned(),
                name: "V_VERSION".to_owned(),
            },
            ..header_system()
        };
        assert_eq!(headers(&below, &empty), Some(usr.join("include/v")));
        let other = dir.path().join("sdk");
        install_header(&other, "#define V_VERSION \"1.4.341\"\n");
        assert_eq!(
            headers(&header_system(), &sdk_at(&other)),
            Some(other.join("include"))
        );
    }

    /// An installed library's package carries what its recipe's
    /// `[system.<OS>]` says for the host: its `links`, its headers, and
    /// the library directories found (`dependencies.md`, "System
    /// libraries (Vulkan SDK, etc.)").
    ///
    /// The variable named the installation, so the package is loaded from
    /// its `lib` at run time.
    ///
    /// Mutation: in `system_package`, link the recipe's `links` in place
    /// of the OS table's, leave the found `lib_dirs` off its manifest,
    /// leave its headers out, or leave its run directories off the
    /// package; this test fails.
    #[test]
    fn an_installed_library_s_package_links_what_its_os_table_says() {
        let dir = packages(&[(
            "app",
            &app("[dependencies]\nfake = { version = \"1\", system = true }\n"),
        )]);
        let idx = dir.path().join("idx");
        std::fs::create_dir_all(idx.join("fa")).unwrap();
        std::fs::write(
            idx.join("fa/fake.toml"),
            "name = \"fake\"\nkind = \"shared\"\nbuild-system = \"cmake\"\nlinks = [\"fake-1\"]\n\n\
             [system]\nenv = \"FAKE_SDK\"\ninclude = \"Include\"\nlib = \"Lib\"\nversion = \"directory\"\n\n\
             [system.linux]\nlinks = [\"fake\"]\ninclude = \"include\"\nlib = \"lib\"\nversion = \"header\"\n\
             version-header = \"fake.h\"\nversion-macro = \"FAKE_VERSION\"\n",
        )
        .unwrap();
        let sdk = dir.path().join("sdk");
        std::fs::create_dir_all(sdk.join("include")).unwrap();
        std::fs::create_dir_all(sdk.join("lib")).unwrap();
        std::fs::write(
            sdk.join("include/fake.h"),
            "#define FAKE_VERSION \"1.2.3\"\n",
        )
        .unwrap();
        let root = dir.path().join("app");
        let manifest = load_manifest(&Project { root: root.clone() }, dir.path())
            .unwrap()
            .value;
        let env = Env::from_pairs(
            [("FAKE_SDK".into(), sdk.as_os_str().to_owned())],
            NameCase::Sensitive,
        );
        let runner = cuno_toolchain::SystemRunner::with_limit(GIT_TIMEOUT);
        let home = dir.path().join("home");
        let options = ResolveOptions {
            case: NameCase::Sensitive,
            fetch_host: cuno_core::HostOs::Linux,
            os: Os::Linux,
            cwd: dir.path(),
            home: &home,
            env: &env,
            runner: &runner,
            downloader: Err("no download in these tests".to_owned()),
            network: Network::Offline,
            lock: LockMode::Write,
            forget: Forget::Nothing,
            prefetched: &[],
            index: Some(&idx),
            recipes_dir: &dir.path().join("recipes"),
            vendor: None,
        };
        let mut shell = Shell::new(Box::new(Captured::default()), None, &env, false);
        let resolved = resolve(ResolvedPackage::new(root, manifest), &options, &mut shell).unwrap();
        let order = resolved.root.dependencies_in_build_order();
        let [fake] = order[..] else {
            panic!("{} packages", order.len());
        };
        assert_eq!(fake.manifest.build.links, Some(vec!["fake".to_owned()]));
        assert_eq!(fake.manifest.build.lib_dirs, Some(vec![sdk.join("lib")]));
        assert_eq!(fake.run_dirs, [sdk.join("lib")]);
        assert_eq!(
            fake.manifest.lib.as_ref().map(|l| l.public_headers.clone()),
            Some(vec![sdk.join("include")])
        );
    }

    /// With the variable unset, Linux looks in `/usr`, where a
    /// distribution's packages install; Windows and macOS say it is not set
    /// (`dependencies.md`, "System libraries (Vulkan SDK, etc.)"). The
    /// header directory is one no system has, so that `/usr` is named on
    /// either host.
    ///
    /// Mutation: say the variable is not set on Linux too, or look in `/usr`
    /// on Windows or macOS; this test fails.
    #[test]
    fn linux_looks_in_usr_when_the_variable_is_unset() {
        let system = recipe::System {
            include: "cuno-test-absent".to_owned(),
            ..header_system()
        };
        let empty = Env::from_pairs([], cuno_core::NameCase::Sensitive);
        let cwd = tempfile::tempdir().unwrap();
        let on = |host| installed("v", &system, &empty, cwd.path(), host).unwrap_err();
        assert_eq!(
            on(cuno_core::HostOs::Linux),
            (
                "the installed `v` at /usr has no cuno-test-absent".to_owned(),
                "set SDK to where v is installed".to_owned()
            )
        );
        for host in [cuno_core::HostOs::Windows, cuno_core::HostOs::Macos] {
            assert_eq!(
                on(host),
                (
                    "`v` is to be the installed one, but SDK is not set".to_owned(),
                    "install v, or set SDK to where it is".to_owned()
                ),
                "{host:?}"
            );
        }
    }
}
