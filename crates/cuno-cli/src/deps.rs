//! The dependency commands: `cuno add`, `remove`, `update`, `tree` and
//! `fetch` (`docs/en/specs/commands.md`, "`cuno add`" to "`cuno fetch`").
//! Each resolves the graph as a build does; `add` and `remove` write
//! `Cuno.toml` only once resolving the changed one has succeeded.

use std::io::Write;
use std::path::{Path, PathBuf};

use cuno_core::{CunoError, Env, Shell};
use cuno_deps::{Forget, LockMode, LockedSource, Network, ResolveOptions, Resolved};
use cuno_manifest::{
    ConfigError, DependencySource, GitReference, MANIFEST, ResolvedPackage, Settings,
    WrittenDependency,
};
use cuno_toolchain::HostOs;

use crate::Fetching;
use crate::build::{boxed, in_project};

/// Where a dependency `cuno add` adds comes from, as its options say.
pub(crate) struct AddSource {
    /// `--git`.
    pub(crate) git: Option<String>,
    /// `--tag`, `--rev` or `--branch`.
    pub(crate) reference: GitReference,
    /// `--url`.
    pub(crate) url: Option<String>,
    /// `--path`.
    pub(crate) path: Option<PathBuf>,
    /// `--version`.
    pub(crate) version: Option<String>,
}

/// `--tag`, `--rev` or `--branch` without `--git`: a usage error (exit
/// code 2), which clap's `requires` on the group did not give.
#[derive(Debug)]
pub(crate) struct ReferenceWithoutGit;

impl std::fmt::Display for ReferenceWithoutGit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("--tag, --rev and --branch can be given only with --git")
    }
}

impl std::error::Error for ReferenceWithoutGit {}

impl CunoError for ReferenceWithoutGit {
    fn exit_class(&self) -> cuno_core::ExitClass {
        cuno_core::ExitClass::Usage
    }
}

/// Resolves `package` as `fetching` and `forget` allow, with `known`
/// records used as if the lock held them.
#[allow(clippy::too_many_arguments)]
fn resolve(
    package: ResolvedPackage,
    settings: &Settings,
    fetching: Fetching,
    forget: Forget,
    known: &[(String, LockedSource)],
    env: &Env,
    host: HostOs,
    cwd: &Path,
    shell: &mut Shell,
) -> Result<Resolved, ConfigError> {
    with_options(
        settings,
        fetching,
        forget,
        known,
        env,
        host,
        cwd,
        |options| cuno_deps::resolve(package, options, shell),
    )
}

/// Runs `body` with the options resolving takes, made from `settings` and
/// the environment as every command makes them.
#[allow(clippy::too_many_arguments)]
pub(crate) fn with_options<T>(
    settings: &Settings,
    fetching: Fetching,
    forget: Forget,
    known: &[(String, LockedSource)],
    env: &Env,
    host: HostOs,
    cwd: &Path,
    body: impl FnOnce(&ResolveOptions<'_>) -> T,
) -> T {
    let runner = cuno_toolchain::SystemRunner::with_limit(cuno_deps::GIT_TIMEOUT);
    let curl = cuno_fetch::Curl::find(env).map(cuno_fetch::Curl::allowing_files);
    let options = ResolveOptions {
        case: host.name_case(),
        os: cuno_build::target_os(host),
        cwd,
        home: &settings.home,
        env,
        runner: &runner,
        downloader: curl
            .as_ref()
            .map(|c| c as &dyn cuno_fetch::Fetch)
            .map_err(ToString::to_string),
        network: fetching.network,
        lock: fetching.lock,
        forget,
        known,
    };
    body(&options)
}

/// The project `settings` were read in, with its `Cuno.toml`'s path.
fn project(settings: &Settings) -> (&ResolvedPackage, PathBuf) {
    let package = settings
        .project
        .as_ref()
        .expect("in_project found the project the settings were read from");
    let file = package.root().join(MANIFEST);
    (package, file)
}

/// Reads the `Cuno.toml` at `file`.
fn read(file: &Path) -> Result<String, ConfigError> {
    std::fs::read_to_string(file).map_err(|e| ConfigError {
        message: format!("cannot read {}: {e}", file.display()),
        location: None,
        help: None,
    })
}

/// Writes `text` as the `Cuno.toml` at `file`, beside it first and renamed
/// into place, so that a failed write leaves the old one.
fn write(file: &Path, text: &str) -> Result<(), ConfigError> {
    let failed = |e: std::io::Error| ConfigError {
        message: format!("cannot write {}: {e}", file.display()),
        location: None,
        help: None,
    };
    let mut beside = file.as_os_str().to_owned();
    beside.push(".tmp");
    let beside = PathBuf::from(beside);
    std::fs::write(&beside, text).map_err(failed)?;
    std::fs::rename(&beside, file).map_err(|e| {
        let _ = std::fs::remove_file(&beside);
        failed(e)
    })
}

/// The root package as `text`, a changed `Cuno.toml`, says it is.
fn reread(
    package: &ResolvedPackage,
    file: &Path,
    text: &str,
    cwd: &Path,
) -> Result<ResolvedPackage, ConfigError> {
    let shown = cuno_manifest::shown_path(file, cwd);
    let manifest = cuno_manifest::parse_manifest(text, &shown, package.root())?.value;
    Ok(ResolvedPackage::new(package.root(), manifest))
}

/// Prints what changed in `Cuno.lock`, then what resolving warns about.
fn report(resolved: &Resolved, warnings: bool, shell: &mut Shell) {
    for (verb, text) in &resolved.changes {
        shell.status(verb, text);
    }
    if warnings {
        for warning in &resolved.warnings {
            shell.warning(warning);
        }
    }
}

/// `cuno add`: fetches the source `added` names to learn its package,
/// writes it into `[dependencies]` under that name, and resolves; nothing
/// is written unless all of it succeeds.
#[allow(clippy::too_many_arguments)]
pub(crate) fn add(
    name: Option<String>,
    added: AddSource,
    offline: bool,
    settings: Result<Settings, ConfigError>,
    env: &Env,
    host: HostOs,
    cwd: &Path,
    shell: &mut Shell,
) -> Result<i32, Box<dyn CunoError>> {
    if added.git.is_none() && added.reference != GitReference::DefaultBranch {
        return Err(Box::new(ReferenceWithoutGit));
    }
    let settings = in_project(settings, cwd)?;
    let (package, file) = project(&settings);
    let (source, mut keys) = match (added.git, added.url, added.path) {
        (Some(url), None, None) => {
            let mut keys = vec![("git", url.clone())];
            keys.extend(
                added
                    .reference
                    .written()
                    .map(|(key, value)| (key, value.to_owned())),
            );
            let source = DependencySource::Git {
                url,
                reference: added.reference,
            };
            (source, keys)
        }
        (None, Some(url), None) => (
            DependencySource::Url { url: url.clone() },
            vec![("url", url)],
        ),
        (None, None, Some(path)) => {
            let path = cuno_core::paths::lexical(&cwd.join(path));
            let written = cuno_deps::relative_path(&path, package.root(), host.name_case());
            (DependencySource::Path(path), vec![("path", written)])
        }
        // A name alone, which clap lets through: what stage 2's index will
        // take.
        _ => {
            return Err(boxed(ConfigError {
                message: format!(
                    "adding `{}` by its name alone is not available yet",
                    name.unwrap_or_default()
                ),
                location: None,
                help: Some("give --git, --url or --path".to_owned()),
            }));
        }
    };
    if let Some(version) = added.version {
        keys.push(("version", version));
    }
    let fetching = Fetching {
        network: if offline {
            Network::Offline
        } else {
            Network::Online
        },
        lock: LockMode::Write,
    };
    let identified = with_options(
        &settings,
        fetching,
        Forget::Nothing,
        &[],
        env,
        host,
        cwd,
        |options| cuno_deps::identify(&source, options, shell),
    )
    .map_err(boxed)?;
    let text = read(&file).map_err(boxed)?;
    let shown = cuno_manifest::shown_path(&file, cwd);
    let (changed, existed) =
        cuno_manifest::set_dependency(&text, &shown, &identified.name, &WrittenDependency { keys })
            .map_err(boxed)?;
    let root = reread(package, &file, &changed, cwd).map_err(boxed)?;
    let known: Vec<(String, LockedSource)> = identified
        .record
        .iter()
        .map(|r| (identified.name.clone(), r.clone()))
        .collect();
    let resolved = resolve(
        root,
        &settings,
        fetching,
        Forget::Nothing,
        &known,
        env,
        host,
        cwd,
        shell,
    )
    .map_err(boxed)?;
    write(&file, &changed).map_err(boxed)?;
    if existed {
        shell.status("Updating", format!("{} in Cuno.toml", identified.name));
    } else {
        let source = resolved
            .lock
            .get(&identified.name)
            .map(|p| cuno_deps::shown_source(&p.source))
            .unwrap_or_default();
        shell.status(
            "Adding",
            format!("{} v{} ({source})", identified.name, identified.version),
        );
    }
    report(&resolved, true, shell);
    Ok(0)
}

/// `cuno remove`: removes `names` from `[dependencies]` and resolves; any
/// name not there removes none.
pub(crate) fn remove(
    names: &[String],
    offline: bool,
    settings: Result<Settings, ConfigError>,
    env: &Env,
    host: HostOs,
    cwd: &Path,
    shell: &mut Shell,
) -> Result<i32, Box<dyn CunoError>> {
    let settings = in_project(settings, cwd)?;
    let (package, file) = project(&settings);
    let text = read(&file).map_err(boxed)?;
    let shown = cuno_manifest::shown_path(&file, cwd);
    let changed = cuno_manifest::remove_dependencies(&text, &shown, names).map_err(boxed)?;
    let root = reread(package, &file, &changed, cwd).map_err(boxed)?;
    let fetching = Fetching {
        network: if offline {
            Network::Offline
        } else {
            Network::Online
        },
        lock: LockMode::Write,
    };
    let resolved = resolve(
        root,
        &settings,
        fetching,
        Forget::Nothing,
        &[],
        env,
        host,
        cwd,
        shell,
    )
    .map_err(boxed)?;
    write(&file, &changed).map_err(boxed)?;
    for name in names {
        shell.status("Removing", format!("{name} from Cuno.toml"));
    }
    report(&resolved, true, shell);
    Ok(0)
}

/// `cuno update [name]`: resolves without the records of every dependency,
/// or of `name` and what is reached through it, and rewrites `Cuno.lock`.
pub(crate) fn update(
    name: Option<String>,
    settings: Result<Settings, ConfigError>,
    env: &Env,
    host: HostOs,
    cwd: &Path,
    shell: &mut Shell,
) -> Result<i32, Box<dyn CunoError>> {
    let settings = in_project(settings, cwd)?;
    let (package, file) = project(&settings);
    let forget = match name {
        None => Forget::Everything,
        Some(name) if package.manifest.dependencies.contains_key(&name) => Forget::Below(name),
        Some(name) => {
            return Err(boxed(ConfigError {
                message: format!(
                    "`{name}` is not a dependency in {}",
                    cuno_manifest::shown_path(&file, cwd).display()
                ),
                location: None,
                help: Some("cuno tree shows the dependencies".to_owned()),
            }));
        }
    };
    let resolved = resolve(
        package.clone(),
        &settings,
        Fetching::default(),
        forget,
        &[],
        env,
        host,
        cwd,
        shell,
    )
    .map_err(boxed)?;
    report(&resolved, true, shell);
    Ok(0)
}

/// `cuno fetch`: resolves, fetching what is missing, and writes
/// `Cuno.lock`; prints only the fetching and `Cuno.lock` lines.
pub(crate) fn fetch(
    fetching: Fetching,
    settings: Result<Settings, ConfigError>,
    env: &Env,
    host: HostOs,
    cwd: &Path,
    shell: &mut Shell,
) -> Result<i32, Box<dyn CunoError>> {
    let settings = in_project(settings, cwd)?;
    let (package, _) = project(&settings);
    let resolved = resolve(
        package.clone(),
        &settings,
        fetching,
        Forget::Nothing,
        &[],
        env,
        host,
        cwd,
        shell,
    )
    .map_err(boxed)?;
    report(&resolved, false, shell);
    Ok(0)
}

/// `cuno tree`: resolves as a build does, then writes the graph to `out`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn tree(
    fetching: Fetching,
    settings: Result<Settings, ConfigError>,
    env: &Env,
    host: HostOs,
    cwd: &Path,
    out: &mut dyn Write,
    shell: &mut Shell,
) -> Result<i32, Box<dyn CunoError>> {
    let settings = in_project(settings, cwd)?;
    let (package, _) = project(&settings);
    let resolved = resolve(
        package.clone(),
        &settings,
        fetching,
        Forget::Nothing,
        &[],
        env,
        host,
        cwd,
        shell,
    )
    .map_err(boxed)?;
    report(&resolved, true, shell);
    // A tree nobody reads (a closed pipe) is no failure of cuno's.
    let _ = out.write_all(render_tree(&resolved).as_bytes());
    let _ = out.flush();
    Ok(0)
}

/// The graph of `resolved` as `cuno tree` prints it: the root, then each
/// package under the one that depends on it, children in name order; a
/// package shown before is marked `(*)`, and what lies below it left out.
fn render_tree(resolved: &Resolved) -> String {
    fn line(package: &ResolvedPackage, resolved: &Resolved) -> String {
        let name = &package.manifest.package.name;
        let source = resolved
            .lock
            .get(name)
            .map(|p| cuno_deps::shown_source(&p.source))
            .unwrap_or_default();
        format!("{name} v{} ({source})", package.manifest.package.version)
    }
    fn below(
        package: &ResolvedPackage,
        resolved: &Resolved,
        indent: &str,
        seen: &mut std::collections::BTreeSet<String>,
        out: &mut String,
    ) {
        let count = package.dependencies.len();
        for (i, child) in package.dependencies.iter().enumerate() {
            let last = i + 1 == count;
            let (branch, next) = if last {
                ("└── ", "    ")
            } else {
                ("├── ", "│   ")
            };
            let name = child.manifest.package.name.clone();
            if seen.insert(name) {
                out.push_str(&format!("{indent}{branch}{}\n", line(child, resolved)));
                below(child, resolved, &format!("{indent}{next}"), seen, out);
            } else {
                out.push_str(&format!("{indent}{branch}{} (*)\n", line(child, resolved)));
            }
        }
    }
    let root = &resolved.package;
    let mut out = format!(
        "{} v{}\n",
        root.manifest.package.name, root.manifest.package.version
    );
    below(
        root,
        resolved,
        "",
        &mut std::collections::BTreeSet::new(),
        &mut out,
    );
    out
}
