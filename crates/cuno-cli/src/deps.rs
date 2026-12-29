//! The dependency commands: `cuno add`, `remove`, `update`, `tree` and
//! `fetch` (`docs/en/specs/commands.md`, "`cuno add`" to "`cuno fetch`").
//! Each resolves the graph as a build does; `add` and `remove` write
//! `Cuno.toml` only after resolving the changed manifest has succeeded.

use cuno_manifest::choose::in_project;
use std::io::Write;
use std::path::{Path, PathBuf};

use cuno_core::{CunoError, Env, OutsideText, Shell};
use cuno_deps::{Forget, LockMode, LockedSource, Network, ResolveOptions, Resolved};
use cuno_manifest::{
    ConfigError, DependencyKey, DependencySource, GitReference, MANIFEST, ResolvedPackage,
    Settings, WrittenDependency,
};
use cuno_toolchain::{HostOs, Target};

use crate::Fetching;
use crate::build::boxed;

/// The dependency `cuno add` adds, as given by its options.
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

/// A usage error of `cuno add` that clap does not report (exit code 2):
/// `--tag`, `--rev` or `--branch` without `--git`, which clap's `requires`
/// on the argument group lets through when another source is given; and
/// neither a source nor a name, which clap would report as a missing name.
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
        |options| resolve_package(package, settings, cwd, options, shell),
    )
}

/// Where the project's `Cuno.lock`, `vendor/` and `.cuno/config.toml` are:
/// the workspace root in a workspace (`docs/en/specs/manifest.md`, "What is
/// shared").
pub(crate) fn project_dir<'a>(settings: &'a Settings, package: &'a ResolvedPackage) -> &'a Path {
    settings
        .workspace
        .as_ref()
        .map_or(package.root(), |w| w.root.as_path())
}

/// Resolves every member of the workspace `settings` were read in together,
/// into the one lock at its root. `replaced` takes the place of its member
/// as the command changed it (`cuno add` passes it changed)
/// (`docs/en/specs/manifest.md`, "What is shared").
pub(crate) fn resolve_members(
    workspace: &cuno_manifest::Workspace,
    replaced: Option<&ResolvedPackage>,
    cwd: &Path,
    options: &ResolveOptions<'_>,
    shell: &mut Shell,
) -> Result<cuno_deps::ResolvedWorkspace, ConfigError> {
    let mut members = Vec::new();
    // Each member's own warnings, shown with the resolver's: read from the
    // root, they would otherwise go unseen (`docs/en/specs/manifest.md`,
    // "Unknown keys").
    let mut warnings = Vec::new();
    for member in &workspace.members {
        if let Some(package) =
            replaced.filter(|p| cuno_core::paths::same(&member.root, p.root(), options.case))
        {
            members.push(package.clone());
            continue;
        }
        let loaded = cuno_manifest::load_package(
            &cuno_manifest::Project {
                root: member.root.clone(),
            },
            Some(workspace),
            options.case,
            cwd,
            options.bases,
        )?;
        cuno_manifest::refuse_misspelt(&loaded.warnings)?;
        warnings.extend(loaded.warnings);
        members.push(ResolvedPackage::new(member.root.clone(), loaded.value));
    }
    let mut resolved = cuno_deps::resolve_workspace(members, &workspace.root, options, shell)?;
    // Each member once: a member that another member uses by path is read
    // twice.
    for said in std::mem::take(&mut resolved.warnings) {
        if !warnings.contains(&said) {
            warnings.push(said);
        }
    }
    resolved.warnings = warnings;
    Ok(resolved)
}

/// `package` resolved: in a workspace, together with every other member,
/// into the one lock at the workspace root, with `package` taking the place
/// of its member as the command changed it; otherwise alone.
pub(crate) fn resolve_package(
    package: ResolvedPackage,
    settings: &Settings,
    cwd: &Path,
    options: &ResolveOptions<'_>,
    shell: &mut Shell,
) -> Result<Resolved, ConfigError> {
    let Some(workspace) = &settings.workspace else {
        return cuno_deps::resolve(package, options, shell);
    };
    let all = resolve_members(workspace, Some(&package), cwd, options, shell)?;
    let name = &package.manifest.package.name;
    let root = (all.members.into_iter())
        .find(|m| m.manifest.package.name == *name)
        .expect("a package resolved in a workspace is one of its members");
    Ok(Resolved {
        root,
        warnings: all.warnings,
        lock: all.lock,
        changes: all.changes,
    })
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
    let curl = cuno_fetch::Curl::find(env, host).map(cuno_fetch::Curl::allowing_files);
    // Built once for all profiles, so placed beside the profile directories
    // (`dependencies.md`, "Building").
    let recipes_dir = cuno_build::layout::recipes_dir(&settings.target_dir);
    let bases = crate::quiet_bases(&settings.home, fetching.network, env, host, cwd);
    let options = ResolveOptions {
        case: host.name_case(),
        fetch_host: host,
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
        bases: &bases,
        recipes_dir: &recipes_dir,
        vendor: settings.vendor.as_deref(),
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
        quoted: Vec::new(),
    })
}

/// Writes `text` as the `Cuno.toml` at `file`, the way cuno rewrites a file
/// (`cuno_core::rewrite`): a failed write leaves the old file, and a
/// read-only file is refused.
fn write(file: &Path, text: &str) -> Result<(), ConfigError> {
    cuno_core::rewrite::rewrite(file, text.as_bytes())
        .map_err(|e| ConfigError::unrewritten(file, e))
}

/// Writes `Cuno.lock` as `resolved` decided it, after `Cuno.toml` is
/// written, and only when it changed.
fn write_lock(lock_dir: &Path, resolved: &Resolved, cwd: &Path) -> Result<(), Box<dyn CunoError>> {
    if resolved.changes.is_empty() {
        return Ok(());
    }
    cuno_deps::write_lockfile(lock_dir, &resolved.lock, cwd).map_err(boxed)
}

/// An error about the changed `Cuno.toml`, which is not on disk, with its
/// location removed: it would name a line the user's file does not have.
fn unlocated(error: ConfigError) -> Box<dyn CunoError> {
    boxed(ConfigError {
        location: None,
        ..error
    })
}

/// The root package as described by `text`, a changed `Cuno.toml`. A member
/// is read with what its workspace gives it, as it was read the first time.
fn reread(
    package: &ResolvedPackage,
    settings: &Settings,
    env: &Env,
    host: HostOs,
    file: &Path,
    text: &str,
    cwd: &Path,
) -> Result<ResolvedPackage, ConfigError> {
    let shown = cuno_manifest::shown_path(file, cwd);
    let project = cuno_manifest::Project {
        root: package.root().to_owned(),
    };
    let bases = crate::quiet_bases(&settings.home, cuno_deps::Network::Online, env, host, cwd);
    let manifest = cuno_manifest::parse_package(
        text,
        &shown,
        &project,
        settings.workspace.as_ref(),
        host.name_case(),
        &bases,
    )?
    .value;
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
    let mut settings = in_project(settings, cwd, cuno_core::NameCase::host())?;
    // These commands write what a later `cuno vendor` copies, so they fetch
    // whatever `[vendor]` says (`dependencies.md`, "vendor (dependencies
    // kept in the repository)").
    settings.vendor = None;
    let (package, file) = project(&settings);
    // The same checks as `Cuno.toml`'s `[dependencies]` gets, before
    // anything is fetched, each value checked by its key and named by its
    // option (`docs/en/specs/commands.md`, "`cuno add`"). The manifest's
    // parser lists `Cuno.toml`'s values the same way.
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
            // Only text that could be a repository: a name and its
            // condition contain no `:` or `/`, and an `@` alone is how a
            // condition is written, not a user name.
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
        |options| cuno_deps::identify(&source, project_dir(&settings, package), options, shell),
    )
    .map_err(boxed)?;
    let text = read(&file).map_err(boxed)?;
    let shown = cuno_manifest::shown_path(&file, cwd);
    let (changed, existed) =
        cuno_manifest::set_dependency(&text, &shown, &identified.name, &WrittenDependency { keys })
            .map_err(boxed)?;
    let root = reread(package, &settings, env, host, &file, &changed, cwd).map_err(unlocated)?;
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
    write_lock(project_dir(&settings, package), &resolved, cwd)?;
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
// The host and the target are separate parameters
// (`cuno_toolchain::Target`).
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
    // The condition is not shown: it may be anything pasted after `@`,
    // including a URL with credentials.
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
    let root = reread(package, settings, env, host, &file, &changed, cwd).map_err(unlocated)?;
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
    write_lock(project_dir(settings, package), &resolved, cwd)?;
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

/// `cuno remove`: removes `names` from `[dependencies]` and resolves; if
/// any name is not there, nothing is removed.
// The host and the target are separate parameters
// (`cuno_toolchain::Target`).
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
    let mut settings = in_project(settings, cwd, cuno_core::NameCase::host())?;
    // These commands write what a later `cuno vendor` copies, so they fetch
    // whatever `[vendor]` says (`dependencies.md`, "vendor (dependencies
    // kept in the repository)").
    settings.vendor = None;
    let (package, file) = project(&settings);
    // Each name once, in the order given.
    let mut names = names.to_vec();
    let mut seen = std::collections::BTreeSet::new();
    names.retain(|n| seen.insert(n.clone()));
    let text = read(&file).map_err(boxed)?;
    let shown = cuno_manifest::shown_path(&file, cwd);
    let changed = cuno_manifest::remove_dependencies(&text, &shown, &names).map_err(boxed)?;
    let root = reread(package, &settings, env, host, &file, &changed, cwd).map_err(unlocated)?;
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
    write_lock(project_dir(&settings, package), &resolved, cwd)?;
    for name in &names {
        shell.status("Removing", format!("{name} from Cuno.toml"));
    }
    print_resolved(&resolved, true, shell);
    Ok(0)
}

/// `cuno update [name]`: resolves while ignoring the lock records of every
/// dependency, or of `name` and everything reached through it, and rewrites
/// `Cuno.lock`.
pub(crate) fn update(
    name: Option<String>,
    settings: Result<Settings, ConfigError>,
    env: &Env,
    host: HostOs,
    target: Target,
    cwd: &Path,
    shell: &mut Shell,
) -> Result<i32, Box<dyn CunoError>> {
    let mut settings = in_project(settings, cwd, cuno_core::NameCase::host())?;
    // These commands write what a later `cuno vendor` copies, so they fetch
    // whatever `[vendor]` says (`dependencies.md`, "vendor (dependencies
    // kept in the repository)").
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
    let settings = in_project(settings, cwd, cuno_core::NameCase::host())?;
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
/// copies the sources into `vendor/` and records that in
/// `.cuno/config.toml` (`docs/en/specs/commands.md`, "`cuno vendor`").
pub(crate) fn vendor(
    fetching: Fetching,
    settings: Result<Settings, ConfigError>,
    env: &Env,
    host: HostOs,
    target: Target,
    cwd: &Path,
    shell: &mut Shell,
) -> Result<i32, Box<dyn CunoError>> {
    let mut settings = in_project(settings, cwd, cuno_core::NameCase::host())?;
    // This is what fills vendor/, so it fetches.
    settings.vendor = None;
    let (package, _) = project(&settings);
    let root = project_dir(&settings, package).to_owned();
    let dir = root.join("vendor");
    // An edit is reported before anything is fetched.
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
    let ignored_config = ignored_by_git(&root, &root.join(".cuno").join("config.toml"), env, host);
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

/// Whether Git, run in `root`, ignores `file`; false when Git is not
/// installed or `root` is not in a repository. Git runs as it does for
/// fetching (`dependencies.md`, "vendor (dependencies kept in the
/// repository)").
fn ignored_by_git(root: &Path, file: &Path, env: &Env, host: HostOs) -> bool {
    let runner = cuno_toolchain::SystemRunner::with_limit(cuno_deps::GIT_TIMEOUT);
    cuno_deps::Git::find(env, host, &runner).is_some_and(|git| git.ignores(root, file))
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
    terminal: bool,
    shell: &mut Shell,
) -> Result<i32, Box<dyn CunoError>> {
    let settings = in_project(settings, cwd, cuno_core::NameCase::host())?;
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
    // A tree nobody reads (a closed pipe) is not a failure of cuno's.
    let _ = out.write_all(render_tree(&resolved, terminal).as_bytes());
    let _ = out.flush();
    Ok(0)
}

/// The graph of `resolved` as `cuno tree` prints it: the root, then each
/// package under the one that depends on it, children in name order. A
/// package already shown is marked `(*)`, and its subtree is left out. Text
/// cuno did not write is escaped when the output is a `terminal`
/// (`commands.md`, "Format").
fn render_tree(resolved: &Resolved, terminal: bool) -> String {
    fn line(package: &ResolvedPackage, resolved: &Resolved, terminal: bool) -> String {
        let name = &package.manifest.package.name;
        // Its source, including a path the project chose, its features and
        // its license were not written by cuno: each is printed through
        // `OutsideText`, escaped on a terminal (`commands.md`, "Format").
        let source: OutsideText = resolved
            .lock
            .get(name)
            .map(|p| cuno_deps::shown_source(&p.source))
            .unwrap_or_default()
            .into();
        // A recipe's features turned on (`dependencies.md`, "features (conditional features)").
        let features = match package.kind.features() {
            features if !features.is_empty() => {
                format!(
                    " [{}]",
                    OutsideText::from(features.join(", ")).shown(terminal)
                )
            }
            _ => String::new(),
        };
        // Its license, as written (`dependencies.md`, "Linking").
        let license = (package.manifest.package.license.as_ref())
            .map(|l| format!(" {}", OutsideText::from(l.as_str()).shown(terminal)))
            .unwrap_or_default();
        let source = source.shown(terminal);
        format!(
            "{name} v{} ({source}){features}{license}",
            package.manifest.package.version
        )
    }
    fn below(
        package: &ResolvedPackage,
        resolved: &Resolved,
        terminal: bool,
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
                let line = line(child, resolved, terminal);
                out.push_str(&format!("{indent}{branch}{line}\n"));
                below(
                    child,
                    resolved,
                    terminal,
                    &format!("{indent}{next}"),
                    seen,
                    out,
                );
            } else {
                let line = line(child, resolved, terminal);
                out.push_str(&format!("{indent}{branch}{line} (*)\n"));
            }
        }
    }
    let root = &resolved.root;
    let license = (root.manifest.package.license.as_ref())
        .map(|l| format!(" {}", OutsideText::from(l.as_str()).shown(terminal)))
        .unwrap_or_default();
    let mut out = format!(
        "{} v{}{license}\n",
        root.manifest.package.name, root.manifest.package.version
    );
    below(
        root,
        resolved,
        terminal,
        "",
        &mut std::collections::BTreeSet::new(),
        &mut out,
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// On a terminal, `cuno tree` escapes text cuno did not write: a
    /// dependency's source path, its features, and the licenses of the root
    /// and a dependency. Into a pipe or a file it writes them unchanged
    /// (`docs/en/specs/commands.md`, "Format").
    ///
    /// Mutation: write the source, the features or a license as it is on a
    /// terminal, or escaped elsewhere; this test fails.
    #[test]
    fn the_tree_escapes_what_cuno_did_not_write_on_a_terminal() {
        let manifest = |toml: &str| {
            cuno_manifest::parse_manifest(toml, Path::new("Cuno.toml"), Path::new("."))
                .unwrap()
                .value
        };
        let odd = "\u{1b}[2J\u{202e}";
        // Set after reading, since TOML cannot hold a raw control
        // character.
        let licensed = |toml: &str, license: String| {
            let mut manifest = manifest(toml);
            manifest.package.license = Some(license);
            manifest
        };
        let mut lib = ResolvedPackage::new(
            "lib",
            licensed(
                "[package]\nname = \"lib\"\nversion = \"0.1.0\"\n[lib]\n",
                format!("MIT{odd}"),
            ),
        );
        lib.kind = cuno_manifest::PackageKind::Recipe(Box::new(cuno_manifest::RecipeBuild {
            source: PathBuf::from("lib/source"),
            editable: false,
            dir: PathBuf::from("app/target/recipes/lib"),
            builds: PathBuf::from("home/builds"),
            options: Default::default(),
            links: vec!["lib".to_owned()],
            features: vec![format!("f{odd}")],
            cmake: PathBuf::from("cmake"),
            ninja: PathBuf::from("ninja"),
        }));
        let mut root = ResolvedPackage::new(
            "app",
            licensed(
                "[package]\nname = \"app\"\nversion = \"0.1.0\"\n",
                format!("Apache-2.0{odd}"),
            ),
        );
        root.dependencies.push(std::sync::Arc::new(lib));
        let resolved = Resolved {
            root,
            warnings: Vec::new(),
            lock: cuno_deps::Lock {
                packages: vec![cuno_deps::LockedPackage {
                    name: "lib".to_owned(),
                    version: "0.1.0".to_owned(),
                    dependencies: Vec::new(),
                    source: cuno_deps::LockedSource::Path(format!("../li{odd}b")),
                }],
                base: None,
            },
            changes: Vec::new(),
        };
        let escaped = "\\x1b[2J\\u{202e}";
        assert_eq!(
            render_tree(&resolved, true),
            format!(
                "app v0.1.0 Apache-2.0{escaped}\n\
                 └── lib v0.1.0 (path ../li{escaped}b) [f{escaped}] MIT{escaped}\n"
            )
        );
        assert_eq!(
            render_tree(&resolved, false),
            format!(
                "app v0.1.0 Apache-2.0{odd}\n\
                 └── lib v0.1.0 (path ../li{odd}b) [f{odd}] MIT{odd}\n"
            )
        );
    }
}
