//! The dependency commands: `cuno add`, `remove`, `update`, `tree` and
//! `fetch` (`docs/en/specs/commands.md`, "`cuno add`" to "`cuno fetch`").
//! Each resolves the graph as a build does; `add` and `remove` write
//! `Cuno.toml` only once resolving the changed one has succeeded.

use std::io::Write;
use std::path::{Path, PathBuf};

use cuno_core::{CunoError, Env, Shell};
use cuno_deps::{Forget, LockMode, LockedSource, Network, ResolveOptions, Resolved};
use cuno_manifest::{
    ConfigError, DependencyKey, DependencySource, GitReference, MANIFEST, ResolvedPackage,
    Settings, WrittenDependency,
};
use cuno_toolchain::{HostOs, Target};

use crate::Fetching;
use crate::build::{boxed, in_project};

/// The dependency `cuno add` adds, as its options say.
pub(crate) struct NewDependency {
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

/// A usage error of `cuno add` that clap does not give (exit code 2):
/// `--tag`, `--rev` or `--branch` without `--git`, which clap's `requires`
/// on the argument group lets through when another source is given; and
/// no source and no name, which clap would report as a missing name.
#[derive(Debug)]
pub(crate) enum AddUsage {
    ReferenceWithoutGit,
    NothingToAdd,
    NameWithVersion,
}

impl std::fmt::Display for AddUsage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            AddUsage::ReferenceWithoutGit => {
                "--tag, --rev and --branch can be given only with --git"
            }
            AddUsage::NothingToAdd => "give one of --git, --url and --path",
            AddUsage::NameWithVersion => {
                "--version cannot be given with a name; write the condition as <name>@<condition>"
            }
        })
    }
}

impl std::error::Error for AddUsage {}

impl CunoError for AddUsage {
    fn exit_class(&self) -> cuno_core::ExitClass {
        cuno_core::ExitClass::Usage
    }
}

/// Resolves `package` as `fetching` and `forget` allow, with `prefetched`
/// records used as if the lock held them.
#[allow(clippy::too_many_arguments)]
fn resolve(
    package: ResolvedPackage,
    settings: &Settings,
    fetching: Fetching,
    forget: Forget,
    prefetched: &[(String, LockedSource)],
    env: &Env,
    host: HostOs,
    target: Target,
    cwd: &Path,
    shell: &mut Shell,
) -> Result<Resolved, ConfigError> {
    with_resolve_options(
        settings,
        fetching,
        forget,
        prefetched,
        env,
        host,
        target,
        cwd,
        |options| cuno_deps::resolve(package, options, shell),
    )
}

/// Runs `body` with the options resolving takes, made from `settings` and
/// the environment as every command makes them.
#[allow(clippy::too_many_arguments)]
pub(crate) fn with_resolve_options<T>(
    settings: &Settings,
    fetching: Fetching,
    forget: Forget,
    prefetched: &[(String, LockedSource)],
    env: &Env,
    host: HostOs,
    target: Target,
    cwd: &Path,
    body: impl FnOnce(&ResolveOptions<'_>) -> T,
) -> T {
    let runner = cuno_toolchain::SystemRunner::with_limit(cuno_deps::GIT_TIMEOUT);
    let curl = cuno_fetch::Curl::find(env, fetch_host(host)).map(cuno_fetch::Curl::allowing_files);
    // Built once for every profile, so beside them (`dependencies.md`,
    // "Building").
    let recipes_dir = settings.target_dir.as_path().join("recipes");
    let options = ResolveOptions {
        case: host.name_case(),
        fetch_host: fetch_host(host),
        os: cuno_manifest::Os::from(target.os()),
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
        prefetched,
        index: settings.index.as_deref(),
        recipes_dir: &recipes_dir,
        vendor: settings.vendor.as_deref(),
    };
    body(&options)
}

/// Where the `curl` and `tar` cuno runs on `host` come from: Windows' own
/// there, the ones on `PATH` on any other system
/// (`docs/en/specs/distribution.md`, "Downloads").
pub(crate) fn fetch_host(host: HostOs) -> cuno_fetch::Host {
    match host {
        HostOs::Windows => cuno_fetch::Host::Windows,
        HostOs::Linux | HostOs::Other(_) => cuno_fetch::Host::Unix,
    }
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
        quoted: Vec::new(),
    })
}

/// Writes `text` as the `Cuno.toml` at `file`, beside it first and renamed
/// into place, so that a failed write leaves the old one.
fn write(file: &Path, text: &str) -> Result<(), ConfigError> {
    let failed = |e: std::io::Error| ConfigError {
        message: format!("cannot write {}: {e}", file.display()),
        location: None,
        help: None,
        quoted: Vec::new(),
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

/// `Cuno.lock` as `resolved` decided it, once `Cuno.toml` is written: only
/// when it changed.
fn write_lock(
    package: &ResolvedPackage,
    resolved: &Resolved,
    cwd: &Path,
) -> Result<(), Box<dyn CunoError>> {
    if resolved.changes.is_empty() {
        return Ok(());
    }
    cuno_deps::write_lockfile(package.root(), &resolved.lock, cwd).map_err(boxed)
}

/// An error about the changed `Cuno.toml`, which is not on disk: without a
/// place in it, which would name a line the user's file does not have.
fn unlocated(error: ConfigError) -> Box<dyn CunoError> {
    boxed(ConfigError {
        location: None,
        ..error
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
fn print_resolved(resolved: &Resolved, warnings: bool, shell: &mut Shell) {
    for (verb, text) in &resolved.changes {
        shell.status(verb, text);
    }
    if warnings {
        for warning in &resolved.warnings {
            shell.warning_lines(&warning.message, warning.detail());
        }
    }
}

/// `cuno add`: fetches the source `added` names to learn its package,
/// writes it into `[dependencies]` under that name, and resolves; nothing
/// is written unless all of it succeeds.
#[allow(clippy::too_many_arguments)]
pub(crate) fn add(
    name: Option<String>,
    added: NewDependency,
    offline: bool,
    settings: Result<Settings, ConfigError>,
    env: &Env,
    host: HostOs,
    target: Target,
    cwd: &Path,
    shell: &mut Shell,
) -> Result<i32, Box<dyn CunoError>> {
    if added.git.is_none() && added.reference != GitReference::DefaultBranch {
        return Err(Box::new(AddUsage::ReferenceWithoutGit));
    }
    if name.is_none() && added.git.is_none() && added.url.is_none() && added.path.is_none() {
        return Err(Box::new(AddUsage::NothingToAdd));
    }
    let mut settings = in_project(settings, cwd)?;
    // They write what a later `cuno vendor` copies: they fetch, whatever
    // `[vendor]` says (`dependencies.md`, "vendor (dependencies kept in the
    // repository)").
    settings.vendor = None;
    let (package, file) = project(&settings);
    // The checks `Cuno.toml`'s `[dependencies]` gets, before anything is
    // fetched, each value by its key and named by its option
    // (`docs/en/specs/commands.md`, "`cuno add`"). The manifest's parser
    // lists `Cuno.toml`'s values the same way.
    let reference = match &added.reference {
        GitReference::Tag(tag) => Some((DependencyKey::Tag, "--tag", tag.as_str())),
        GitReference::Rev(rev) => Some((DependencyKey::Rev, "--rev", rev.as_str())),
        GitReference::Branch(branch) => Some((DependencyKey::Branch, "--branch", branch.as_str())),
        GitReference::DefaultBranch => None,
    };
    let given = [
        added
            .git
            .as_deref()
            .map(|v| (DependencyKey::Git, "--git", v)),
        reference,
        added
            .url
            .as_deref()
            .map(|v| (DependencyKey::Url, "--url", v)),
    ];
    for (key, option, value) in given.into_iter().flatten() {
        if let Some(refusal) = cuno_manifest::dependency_value_refusal(key, value) {
            return Err(boxed(ConfigError {
                message: format!("{option} {}", refusal.said_of(value)),
                location: None,
                help: refusal.help(key).map(str::to_owned),
                quoted: Vec::new(),
            }));
        }
    }
    if let Some(text) = &added.version
        && let Err(e) = cuno_manifest::version_requirement(text)
    {
        return Err(boxed(ConfigError {
            message: format!("--version \"{text}\" is not a version requirement: {e}"),
            location: None,
            help: None,
            quoted: Vec::new(),
        }));
    }
    let path = match &added.path {
        Some(path) => {
            Some(crate::argument_path(path, cwd).map_err(|e| Box::new(e) as Box<dyn CunoError>)?)
        }
        None => None,
    };
    let (source, mut keys) = match (added.git, added.url, path) {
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
            let path = cuno_core::paths::lexical(&path);
            let written = cuno_deps::relative_path(&path, package.root(), host.name_case());
            (DependencySource::Path(path), vec![("path", written)])
        }
        // A name alone: a library from the recipe index
        // (`docs/en/specs/commands.md`, "`cuno add`").
        _ => {
            let name = name.unwrap_or_default();
            // A repository written where the name goes is not shown if it
            // holds credentials (`docs/en/specs/dependencies.md`, "Writing
            // `[dependencies]`").
            // Only what could be a repository: a name and its condition
            // hold no `:` or `/`, and `@` alone is how a condition is
            // written, not a user.
            let repository = name.contains([':', '/', '\\']);
            let refusal = repository
                .then(|| cuno_manifest::dependency_value_refusal(DependencyKey::Git, &name))
                .flatten();
            if let Some(refusal @ cuno_manifest::DependencyRefusal::Credentials) = refusal {
                return Err(boxed(ConfigError {
                    message: format!("the name given {}", refusal.said_of(&name)),
                    location: None,
                    help: refusal.help(DependencyKey::Git).map(str::to_owned),
                    quoted: Vec::new(),
                }));
            }
            if added.version.is_some() {
                return Err(Box::new(AddUsage::NameWithVersion));
            }
            return add_from_index(&name, offline, &settings, env, host, target, cwd, shell);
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
    let identified = with_resolve_options(
        &settings,
        fetching,
        Forget::Nothing,
        &[],
        env,
        host,
        target,
        cwd,
        |options| cuno_deps::identify(&source, package.root(), options, shell),
    )
    .map_err(boxed)?;
    let text = read(&file).map_err(boxed)?;
    let shown = cuno_manifest::shown_path(&file, cwd);
    let (changed, existed) =
        cuno_manifest::set_dependency(&text, &shown, &identified.name, &WrittenDependency { keys })
            .map_err(boxed)?;
    let root = reread(package, &file, &changed, cwd).map_err(unlocated)?;
    let prefetched: Vec<(String, LockedSource)> = identified
        .record
        .iter()
        .map(|r| (identified.name.clone(), r.clone()))
        .collect();
    let deferred = Fetching {
        lock: LockMode::Deferred,
        ..fetching
    };
    let resolved = resolve(
        root,
        &settings,
        deferred,
        Forget::Nothing,
        &prefetched,
        env,
        host,
        target,
        cwd,
        shell,
    )
    .map_err(unlocated)?;
    write(&file, &changed).map_err(boxed)?;
    write_lock(package, &resolved, cwd)?;
    if existed {
        shell.status("Replacing", format!("{} in Cuno.toml", identified.name));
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
    print_resolved(&resolved, true, shell);
    Ok(0)
}

/// `cuno add <name>[@<condition>]`: the library from the recipe index,
/// written as `name = "<condition>"`, or the newest version when none is
/// given, then resolved and locked as any added dependency is; nothing is
/// written unless all of it succeeds (`docs/en/specs/commands.md`,
/// "`cuno add`").
// The host and the target travel apart (`cuno_toolchain::Target`).
#[allow(clippy::too_many_arguments)]
fn add_from_index(
    given: &str,
    offline: bool,
    settings: &Settings,
    env: &Env,
    host: HostOs,
    target: Target,
    cwd: &Path,
    shell: &mut Shell,
) -> Result<i32, Box<dyn CunoError>> {
    let (package, file) = project(settings);
    let (name, condition) = match given.split_once('@') {
        Some((name, condition)) => (name, Some(condition)),
        None => (given, None),
    };
    let refused = |message: String| {
        boxed(ConfigError {
            message,
            location: None,
            help: None,
            quoted: Vec::new(),
        })
    };
    // The name is checked by `index_version`, before it becomes a path.
    // The condition is not shown: it may be anything pasted after `@`, a
    // URL with credentials included.
    let requirement = match condition {
        Some(text) => Some(cuno_manifest::version_requirement(text).map_err(|e| {
            refused(format!(
                "the condition after `{name}@` is not a version requirement: {e}"
            ))
        })?),
        None => None,
    };
    let fetching = Fetching {
        network: if offline {
            Network::Offline
        } else {
            Network::Online
        },
        lock: LockMode::Deferred,
    };
    let found = with_resolve_options(
        settings,
        fetching,
        Forget::Nothing,
        &[],
        env,
        host,
        target,
        cwd,
        |options| cuno_deps::index_version(name, requirement.as_ref(), options),
    )
    .map_err(boxed)?;
    let written = condition.map_or_else(|| found.version.clone(), str::to_owned);
    let text = read(&file).map_err(boxed)?;
    let shown = cuno_manifest::shown_path(&file, cwd);
    let mut keys = vec![("version", written)];
    if found.system {
        keys.push(("system", "true".to_owned()));
    }
    let (changed, existed) =
        cuno_manifest::set_dependency(&text, &shown, name, &WrittenDependency { keys })
            .map_err(boxed)?;
    let root = reread(package, &file, &changed, cwd).map_err(unlocated)?;
    let resolved = resolve(
        root,
        settings,
        fetching,
        Forget::Nothing,
        &[],
        env,
        host,
        target,
        cwd,
        shell,
    )
    .map_err(unlocated)?;
    write(&file, &changed).map_err(boxed)?;
    write_lock(package, &resolved, cwd)?;
    if existed {
        shell.status("Replacing", format!("{name} in Cuno.toml"));
    } else {
        let locked = resolved.lock.get(name);
        let version = locked.map_or(found.version, |p| p.version.clone());
        let source = locked
            .map(|p| cuno_deps::shown_source(&p.source))
            .unwrap_or_default();
        shell.status("Adding", format!("{name} v{version} ({source})"));
    }
    print_resolved(&resolved, true, shell);
    Ok(0)
}

/// `cuno remove`: removes `names` from `[dependencies]` and resolves; any
/// name not there removes none.
// The host and the target travel apart (`cuno_toolchain::Target`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn remove(
    names: &[String],
    offline: bool,
    settings: Result<Settings, ConfigError>,
    env: &Env,
    host: HostOs,
    target: Target,
    cwd: &Path,
    shell: &mut Shell,
) -> Result<i32, Box<dyn CunoError>> {
    let mut settings = in_project(settings, cwd)?;
    // They write what a later `cuno vendor` copies: they fetch, whatever
    // `[vendor]` says (`dependencies.md`, "vendor (dependencies kept in the
    // repository)").
    settings.vendor = None;
    let (package, file) = project(&settings);
    // Each name once, in the order given.
    let mut names = names.to_vec();
    let mut seen = std::collections::BTreeSet::new();
    names.retain(|n| seen.insert(n.clone()));
    let text = read(&file).map_err(boxed)?;
    let shown = cuno_manifest::shown_path(&file, cwd);
    let changed = cuno_manifest::remove_dependencies(&text, &shown, &names).map_err(boxed)?;
    let root = reread(package, &file, &changed, cwd).map_err(unlocated)?;
    let fetching = Fetching {
        network: if offline {
            Network::Offline
        } else {
            Network::Online
        },
        lock: LockMode::Deferred,
    };
    let resolved = resolve(
        root,
        &settings,
        fetching,
        Forget::Nothing,
        &[],
        env,
        host,
        target,
        cwd,
        shell,
    )
    .map_err(unlocated)?;
    write(&file, &changed).map_err(boxed)?;
    write_lock(package, &resolved, cwd)?;
    for name in &names {
        shell.status("Removing", format!("{name} from Cuno.toml"));
    }
    print_resolved(&resolved, true, shell);
    Ok(0)
}

/// `cuno update [name]`: resolves without the records of every dependency,
/// or of `name` and what is reached through it, and rewrites `Cuno.lock`.
pub(crate) fn update(
    name: Option<String>,
    settings: Result<Settings, ConfigError>,
    env: &Env,
    host: HostOs,
    target: Target,
    cwd: &Path,
    shell: &mut Shell,
) -> Result<i32, Box<dyn CunoError>> {
    let mut settings = in_project(settings, cwd)?;
    // They write what a later `cuno vendor` copies: they fetch, whatever
    // `[vendor]` says (`dependencies.md`, "vendor (dependencies kept in the
    // repository)").
    settings.vendor = None;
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
                quoted: Vec::new(),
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
        target,
        cwd,
        shell,
    )
    .map_err(boxed)?;
    print_resolved(&resolved, true, shell);
    Ok(0)
}

/// `cuno fetch`: resolves, fetching what is missing, and writes
/// `Cuno.lock`; prints only the fetching and `Cuno.lock` lines.
pub(crate) fn fetch(
    fetching: Fetching,
    settings: Result<Settings, ConfigError>,
    env: &Env,
    host: HostOs,
    target: Target,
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
        target,
        cwd,
        shell,
    )
    .map_err(boxed)?;
    // Everything a build would fetch, so it then needs no network
    // (`commands.md`, "`cuno fetch`").
    with_resolve_options(
        &settings,
        fetching,
        Forget::Nothing,
        &[],
        env,
        host,
        target,
        cwd,
        |options| cuno_deps::fetch_tools(&resolved.root, options, shell),
    )
    .map_err(boxed)?;
    print_resolved(&resolved, false, shell);
    Ok(0)
}

/// `cuno vendor`: fetches as `cuno fetch` does, whatever `[vendor]` says,
/// copies the sources into `vendor/` and says so in `.cuno/config.toml`
/// (`docs/en/specs/commands.md`, "`cuno vendor`").
pub(crate) fn vendor(
    fetching: Fetching,
    settings: Result<Settings, ConfigError>,
    env: &Env,
    host: HostOs,
    target: Target,
    cwd: &Path,
    shell: &mut Shell,
) -> Result<i32, Box<dyn CunoError>> {
    let mut settings = in_project(settings, cwd)?;
    // This is what fills vendor/, so it fetches.
    settings.vendor = None;
    let (package, _) = project(&settings);
    let root = package.root().to_owned();
    let dir = root.join("vendor");
    // An edit is told of before anything is fetched.
    cuno_deps::vendored_unedited(&dir).map_err(boxed)?;
    let resolved = resolve(
        package.clone(),
        &settings,
        fetching,
        Forget::Nothing,
        &[],
        env,
        host,
        target,
        cwd,
        shell,
    )
    .map_err(boxed)?;
    print_resolved(&resolved, false, shell);
    let ignored_config = ignored_by_git(&root, &root.join(".cuno").join("config.toml"));
    with_resolve_options(
        &settings,
        fetching,
        Forget::Nothing,
        &[],
        env,
        host,
        target,
        cwd,
        |options| cuno_deps::vendor(&resolved.lock, options, &dir, shell),
    )
    .map_err(boxed)?;
    let config = root.join(".cuno").join("config.toml");
    let text = match std::fs::read_to_string(&config) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => {
            return Err(boxed(ConfigError {
                message: format!("cannot read {}: {e}", config.display()),
                location: None,
                help: None,
                quoted: Vec::new(),
            }));
        }
    };
    let shown = cuno_manifest::shown_path(&config, cwd);
    let changed = cuno_manifest::set_vendor_dir(&text, &shown, "vendor").map_err(boxed)?;
    if changed != text {
        if let Some(parent) = config.parent() {
            std::fs::create_dir_all(parent).map_err(|e| {
                boxed(ConfigError {
                    message: format!("cannot write {}: {e}", config.display()),
                    location: None,
                    help: None,
                    quoted: Vec::new(),
                })
            })?;
        }
        write(&config, &changed).map_err(boxed)?;
    }
    // A clone would not use vendor/ without it (`dependencies.md`, "vendor
    // (dependencies kept in the repository)").
    if ignored_config {
        shell.warning(
            ".cuno/config.toml is ignored by Git, so a clone will fetch its dependencies rather than use vendor/",
        );
        shell.help("commit it with git add -f .cuno/config.toml");
    }
    Ok(0)
}

/// Whether Git, run in `root`, ignores `file`; not when Git is not there or
/// `root` is not in a repository.
fn ignored_by_git(root: &Path, file: &Path) -> bool {
    std::process::Command::new("git")
        .arg("check-ignore")
        .arg("-q")
        .arg(file)
        .current_dir(root)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

/// `cuno tree`: resolves as a build does, then writes the graph to `out`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn tree(
    fetching: Fetching,
    settings: Result<Settings, ConfigError>,
    env: &Env,
    host: HostOs,
    target: Target,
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
        target,
        cwd,
        shell,
    )
    .map_err(boxed)?;
    print_resolved(&resolved, true, shell);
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
        // A recipe's features turned on (`dependencies.md`, "features (conditional features)").
        let features = match package.recipe.as_ref().map(|r| r.features.as_slice()) {
            Some(features) if !features.is_empty() => format!(" [{}]", features.join(", ")),
            _ => String::new(),
        };
        // Its license, as written (`dependencies.md`, "Linking").
        // Written by whoever wrote the dependency, so escaped as one line.
        let license = (package.manifest.package.license.as_ref())
            .map(|l| format!(" {}", cuno_core::escaped_text(l)))
            .unwrap_or_default();
        format!(
            "{name} v{} ({source}){features}{license}",
            package.manifest.package.version
        )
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
    let root = &resolved.root;
    let license = (root.manifest.package.license.as_ref())
        .map(|l| format!(" {}", cuno_core::escaped_text(l)))
        .unwrap_or_default();
    let mut out = format!(
        "{} v{}{license}\n",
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Windows runs its own curl and tar; Linux, and any other system, the
    /// ones on `PATH`.
    ///
    /// Mutation: map Linux or another system to Windows, or Windows to
    /// `Unix`; this test fails.
    #[test]
    fn curl_and_tar_come_from_the_hosts_place() {
        assert_eq!(fetch_host(HostOs::Windows), cuno_fetch::Host::Windows);
        assert_eq!(fetch_host(HostOs::Linux), cuno_fetch::Host::Unix);
        assert_eq!(fetch_host(HostOs::Other("macos")), cuno_fetch::Host::Unix);
    }
}
