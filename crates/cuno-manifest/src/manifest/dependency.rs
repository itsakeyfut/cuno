//! Reading one entry of `[dependencies]`, and refusing a value before it
//! reaches git or curl (`docs/en/specs/dependencies.md`, "Writing
//! `[dependencies]`").

use super::Check;
use crate::read::key;
use crate::{ConfigError, Location};
use serde::Deserialize;
use std::path::PathBuf;

/// The keys of a dependency refused as not available yet, as the spec
/// lists them (`docs/en/specs/manifest.md`, "Items not implemented");
/// `tests/spec_not_yet.rs` checks that this list and the spec's match.
pub const NOT_YET_DEPENDENCY_KEYS: [&str; 4] = ["link", "default-features", "optional", "package"];

/// One entry of `[dependencies]`.
#[derive(Clone, Debug, PartialEq)]
pub struct Dependency {
    /// Where it comes from.
    pub source: DependencySource,
    /// `version`: what the package's `[package] version` must satisfy.
    pub version: Option<semver::VersionReq>,
    /// Where it is written, for the errors resolving it gives
    /// (`docs/en/specs/dependencies.md`, "When sources are fetched and what
    /// is used").
    pub location: Location,
    /// The table it is written in, as its errors name it: `dependencies`,
    /// or `workspace.dependencies` for a member's taken from its workspace.
    pub table: &'static str,
    /// Where its `features` are written: a member's entry for those it
    /// adds to its workspace's, else [`Dependency::location`].
    pub features_location: Location,
    /// `allow-build`: whether its custom rules may run. Only the project's
    /// own `Cuno.toml` gives this permission (`docs/en/specs/build.md`,
    /// "Custom rules", "A dependency's rules").
    pub allow_build: bool,
    /// `features`: the recipe's features to turn on, as written; only on a
    /// dependency from the recipe index (`docs/en/specs/dependencies.md`,
    /// "features (conditional features)").
    pub features: Vec<String>,
    /// `system`: whether the installed library is used rather than built
    /// from its recipe; only on a dependency from the recipe index
    /// (`docs/en/specs/dependencies.md`, "System libraries (Vulkan SDK,
    /// etc.)").
    pub system: bool,
}

/// Where a dependency comes from (`docs/en/specs/dependencies.md`,
/// "Writing `[dependencies]`"): of its sources, those read so far.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DependencySource {
    /// `path`: a package on this machine, resolved against the `Cuno.toml`
    /// that names it.
    Path(PathBuf),
    /// `url`: an archive, downloaded and extracted.
    Url {
        /// Where it is, as written: the lock compares it as a string.
        url: String,
    },
    /// `git`: a repository, fetched with the user's `git`.
    Git {
        /// The repository, as written: the lock and the cache compare it as
        /// a string (`docs/en/specs/dependencies.md`, "When sources are
        /// fetched and what is used").
        url: String,
        /// Which commit of it.
        reference: GitReference,
    },
    /// A version alone: a library built from the recipe index's recipe
    /// for it (`docs/en/specs/dependencies.md`, "Using existing
    /// libraries through recipes"); the requirement is the dependency's
    /// `version`.
    Index,
}

/// Which commit of a Git dependency is wanted, as written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GitReference {
    /// Neither `tag`, `rev` nor `branch`: the remote's default branch.
    DefaultBranch,
    /// `tag`.
    Tag(String),
    /// `rev`: a commit, or what `git` resolves to one.
    Rev(String),
    /// `branch`.
    Branch(String),
}

impl GitReference {
    /// The key it is written under and its value, as `Cuno.lock` records
    /// them; none for the default branch.
    pub fn written(&self) -> Option<(&'static str, &str)> {
        match self {
            GitReference::DefaultBranch => None,
            GitReference::Tag(tag) => Some(("tag", tag)),
            GitReference::Rev(rev) => Some(("rev", rev)),
            GitReference::Branch(branch) => Some(("branch", branch)),
        }
    }
}

/// A dependency written as a table. Read from the value by hand, after its
/// keys are checked, so a mistyped key is reported rather than dropped.
#[derive(Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
struct RawDependencyTable {
    git: Option<String>,
    tag: Option<String>,
    rev: Option<String>,
    branch: Option<String>,
    url: Option<String>,
    path: Option<PathBuf>,
    version: Option<String>,
    link: Option<toml::Value>,
    features: Option<toml::Value>,
    system: Option<toml::Value>,
    default_features: Option<toml::Value>,
    optional: Option<toml::Value>,
    package: Option<toml::Value>,
    allow_build: Option<bool>,
}

/// A dependency key whose value is handed to git or curl, and so is
/// checked wherever it was written: in `Cuno.toml`, or as an option of
/// `cuno add` (`docs/en/specs/dependencies.md`, "Writing
/// `[dependencies]`").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DependencyKey {
    /// `git`: the repository.
    Git,
    /// `tag`.
    Tag,
    /// `rev`.
    Rev,
    /// `branch`.
    Branch,
    /// `url`: the archive.
    Url,
}

impl DependencyKey {
    /// The key as `Cuno.toml` writes it.
    pub fn as_str(self) -> &'static str {
        match self {
            DependencyKey::Git => "git",
            DependencyKey::Tag => "tag",
            DependencyKey::Rev => "rev",
            DependencyKey::Branch => "branch",
            DependencyKey::Url => "url",
        }
    }
}

/// Why a value for a [`DependencyKey`] is refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DependencyRefusal {
    /// Empty, or only white space.
    Empty,
    /// The text shown after "which": what the tool that would take the
    /// value cannot take, such as "git cannot take as a reference name", or the
    /// form cuno allows, such as "is not an https:// or file:// URL".
    Because(&'static str),
    /// A URL holding credentials, which is never shown
    /// (`docs/en/specs/dependencies.md`, "Writing `[dependencies]`").
    Credentials,
}

impl DependencyRefusal {
    /// The text reported for `value` after the place it was written:
    /// `is empty`, or `is "<value>", which <reason>`.
    pub fn said_of(self, value: &str) -> String {
        match self {
            DependencyRefusal::Empty => "is empty".to_owned(),
            DependencyRefusal::Because(why) => format!("is \"{value}\", which {why}"),
            DependencyRefusal::Credentials => {
                "holds credentials, which cuno would show in its output and record in Cuno.lock"
                    .to_owned()
            }
        }
    }

    /// The help line for a refusal of a value written for `key`, where
    /// there is one.
    pub fn help(self, key: DependencyKey) -> Option<&'static str> {
        match (self, key) {
            (DependencyRefusal::Credentials, DependencyKey::Url) => {
                Some("download the archive and name it with file://, or use a git dependency")
            }
            (DependencyRefusal::Credentials, _) => {
                Some("let git supply them with a credential helper, or use an ssh:// URL and a key")
            }
            (DependencyRefusal::Empty | DependencyRefusal::Because(_), _) => None,
        }
    }
}

/// Whether `value` names credentials where git or curl would send them:
/// an `@` after an optional scheme (`https:`) and any `/` or `\`, and
/// before the first `/`, `?` or `#`. A user name alone (no `:`, `%3A` or
/// `@`) is not credentials where ssh takes one: after a scheme containing
/// `ssh`, or in the `<user>@<host>:<path>` form, which has no place for a
/// password (`docs/en/specs/dependencies.md`, "Writing `[dependencies]`").
fn holds_credentials(value: &str) -> bool {
    // A scheme: a letter, then letters, digits, `+`, `-` or `.`.
    let (scheme, rest) = match value.split_once(':') {
        Some((scheme, rest))
            if scheme.starts_with(|c: char| c.is_ascii_alphabetic())
                && scheme
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.')) =>
        {
            (Some(scheme), rest)
        }
        _ => (None, value),
    };
    // `https:///u:p@h` sends `u:p` to `h`, as `https://u:p@h` does.
    let rest = rest.trim_start_matches(['/', '\\']);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let Some((user, _)) = authority.rsplit_once('@') else {
        return false;
    };
    let ssh = scheme.is_none_or(|s| s.to_ascii_lowercase().contains("ssh"));
    let bare = !user.is_empty()
        && !user.contains([':', '@'])
        && !user.to_ascii_lowercase().contains("%3a");
    !(ssh && bare)
}

/// Why `value`, written for `key`, is refused, or `None`. The checks run in
/// this order, and the first that applies gives the reason:
/// - empty;
/// - for `git` and `url`, credentials, before anything whose message
///   would show the value;
/// - a leading `-`, which git would read as an option; and for a reference
///   name (`tag`, `rev`, `branch`), `..`, white space or a character git
///   reads as a pattern or a mapping (`:` `*` `?` `[` `\` `^` `~`). A
///   repository may hold a `:` (`git@host:repo.git`);
/// - for `url`, anything but `https://` or `file://`, since `http://` could
///   be changed on the way.
///
/// A fetched package's own dependencies are written by somebody else, so
/// none of these reaches git or curl.
pub fn dependency_value_refusal(key: DependencyKey, value: &str) -> Option<DependencyRefusal> {
    if value.trim().is_empty() {
        return Some(DependencyRefusal::Empty);
    }
    if matches!(key, DependencyKey::Git | DependencyKey::Url) && holds_credentials(value) {
        return Some(DependencyRefusal::Credentials);
    }
    let (reference, tool) = match key {
        DependencyKey::Git => (false, "git cannot take as a repository"),
        DependencyKey::Url => (false, "curl cannot take as a URL"),
        DependencyKey::Tag | DependencyKey::Rev | DependencyKey::Branch => {
            (true, "git cannot take as a reference name")
        }
    };
    let unusable = value.starts_with('-')
        || (reference
            && (value.contains("..")
                || value.chars().any(|c| {
                    c.is_whitespace() || matches!(c, ':' | '*' | '?' | '[' | '\\' | '^' | '~')
                })));
    if unusable {
        return Some(DependencyRefusal::Because(tool));
    }
    if key == DependencyKey::Url && !(value.starts_with("https://") || value.starts_with("file://"))
    {
        return Some(DependencyRefusal::Because(
            "is not an https:// or file:// URL",
        ));
    }
    None
}

/// Parses `text`, a dependency's `version`, as a requirement, or returns
/// why it is not one. The text is written in `Cuno.toml` or given to
/// `cuno add --version`
/// (`docs/en/specs/dependencies.md`, "Versions").
pub fn version_requirement(text: &str) -> Result<semver::VersionReq, String> {
    semver::VersionReq::parse(text).map_err(|e| e.to_string())
}

/// The keys a dependency's table takes: a key cuno does not know is
/// reported as everywhere else, since a mistyped `tag` would otherwise
/// silently pick the default branch.
pub(crate) const KNOWN: &[&str] = &[
    "git",
    "tag",
    "rev",
    "branch",
    "url",
    "path",
    "version",
    "link",
    "features",
    "system",
    "default-features",
    "optional",
    "package",
    "allow-build",
];

impl Check<'_> {
    /// One entry of `[dependencies]` (`docs/en/specs/dependencies.md`,
    /// "Writing `[dependencies]`"): exactly one source, at most one of
    /// `tag`/`rev`/`branch` and only with `git`; stage-2 keys, a version
    /// alone, and the sources of later steps refused as not yet available.
    /// The stage-2 keys are read as any value, so each is refused by name
    /// whatever is written; they and `KNOWN` list the same keys.
    pub(super) fn dependency(
        &mut self,
        written_in: &'static str,
        name: &str,
        raw: toml::Value,
    ) -> Result<Dependency, ConfigError> {
        let prefix = format!("{written_in}.{}", key(name));
        let table = match raw {
            // `name = "1.0"` is `name = { version = "1.0" }`.
            toml::Value::String(text) => RawDependencyTable {
                version: Some(text),
                ..RawDependencyTable::default()
            },
            toml::Value::Table(table) => {
                for field in table.keys().filter(|k| !KNOWN.contains(&k.as_str())) {
                    self.unknown.push(format!("{prefix}.{}", key(field)));
                }
                // Read from a `toml::Value`, a date deserializes as the text
                // it prints, so a key that takes text is checked first.
                const TEXT: &[&str] = &["git", "tag", "rev", "branch", "url", "path", "version"];
                if let Some((k, date)) = table.iter().find_map(|(k, v)| match v {
                    toml::Value::Datetime(date) if TEXT.contains(&k.as_str()) => Some((k, date)),
                    _ => None,
                }) {
                    let path = format!("{prefix}.{}", key(k));
                    return Err(self.error(
                        &path,
                        format!(
                            "`{path}` in {}: invalid type: date `{date}`, expected a string",
                            self.doc.file.display()
                        ),
                    ));
                }
                RawDependencyTable::deserialize(toml::Value::Table(table.clone())).map_err(|e| {
                    // The key whose value is of the wrong type, found by
                    // reading each alone: the error itself names it only on
                    // lines of its own, which a message cannot hold
                    // (`docs/en/specs/commands.md`, "Output").
                    let wrong = table.iter().find(|&(k, v)| {
                        let alone = toml::Table::from_iter([(k.clone(), v.clone())]);
                        RawDependencyTable::deserialize(toml::Value::Table(alone)).is_err()
                    });
                    let path = match wrong {
                        Some((k, _)) => format!("{prefix}.{}", key(k)),
                        None => prefix.clone(),
                    };
                    self.error(
                        &path,
                        format!("`{path}` in {}: {}", self.doc.file.display(), e.message()),
                    )
                })?
            }
            _ => {
                return Err(self.error(
                    &prefix,
                    format!(
                        "`{prefix}` in {} is neither a table nor a version",
                        self.doc.file.display()
                    ),
                ));
            }
        };
        for field in NOT_YET_DEPENDENCY_KEYS {
            // A key listed with no field here panics on the first dependency
            // read, which every manifest test with one does.
            let value = match field {
                "link" => &table.link,
                "default-features" => &table.default_features,
                "optional" => &table.optional,
                "package" => &table.package,
                _ => unreachable!("every key in NOT_YET_DEPENDENCY_KEYS is read here"),
            };
            if value.is_some() {
                let path = format!("{prefix}.{field}");
                return Err(self.not_yet(&path, &format!("`{field}` in a dependency")));
            }
        }
        let sources = [
            table.git.is_some(),
            table.url.is_some(),
            table.path.is_some(),
        ];
        match sources.iter().filter(|&&s| s).count() {
            // A version alone names a recipe of the index.
            0 if table.version.is_some() => {}
            0 => {
                return Err(self.doc.error(
                    &prefix,
                    format!("`{prefix}` in {} names no source", self.doc.file.display()),
                    Some("write one of `git`, `url` and `path`".to_owned()),
                ));
            }
            1 => {}
            _ => {
                return Err(self.doc.error(
                    &prefix,
                    format!(
                        "`{prefix}` in {} names more than one source",
                        self.doc.file.display()
                    ),
                    Some("write only one of `git`, `url` and `path`".to_owned()),
                ));
            }
        }
        let picks = [&table.tag, &table.rev, &table.branch]
            .iter()
            .filter(|p| p.is_some())
            .count();
        if picks > 1 || (picks == 1 && table.git.is_none()) {
            return Err(self.doc.error(
                &prefix,
                format!(
                    "`{prefix}` in {} gives `tag`, `rev` or `branch` {}",
                    self.doc.file.display(),
                    if picks > 1 {
                        "more than once"
                    } else {
                        "without `git`"
                    }
                ),
                Some("write at most one of `tag`, `rev` and `branch`, with `git`".to_owned()),
            ));
        }
        let version = table
            .version
            .map(|text| {
                version_requirement(&text).map_err(|e| {
                    self.error(
                        &format!("{prefix}.version"),
                        format!(
                            "`{prefix}.version` \"{text}\" in {} is not a version requirement: {e}",
                            self.doc.file.display()
                        ),
                    )
                })
            })
            .transpose()?;
        for (key, value) in [
            (DependencyKey::Git, &table.git),
            (DependencyKey::Tag, &table.tag),
            (DependencyKey::Rev, &table.rev),
            (DependencyKey::Branch, &table.branch),
            (DependencyKey::Url, &table.url),
        ] {
            let Some(value) = value else { continue };
            if let Some(refusal) = dependency_value_refusal(key, value) {
                let path = format!("{prefix}.{}", key.as_str());
                return Err(self.doc.error(
                    &path,
                    format!(
                        "`{path}` in {} {}",
                        self.doc.file.display(),
                        refusal.said_of(value)
                    ),
                    refusal.help(key).map(str::to_owned),
                ));
            }
        }
        // Exactly one source is written, as counted above.
        let source = if let Some(path) = &table.path {
            // Normalized, so `../dep` is shown and used for compiling as
            // the directory it names.
            let path = self.path(&format!("{prefix}.path"), path)?;
            DependencySource::Path(cuno_core::paths::lexical(&path))
        } else if let Some(url) = table.git {
            // At most one of these, as checked above.
            let reference = match (table.tag, table.rev, table.branch) {
                (Some(tag), _, _) => GitReference::Tag(tag),
                (_, Some(rev), _) => GitReference::Rev(rev),
                (_, _, Some(branch)) => GitReference::Branch(branch),
                (None, None, None) => GitReference::DefaultBranch,
            };
            DependencySource::Git { url, reference }
        } else if let Some(url) = table.url {
            // Its form was checked with the other values, by
            // `dependency_value_refusal` above.
            DependencySource::Url { url }
        } else {
            // No source, so a version, as checked above.
            DependencySource::Index
        };
        let features = match table.features {
            None => Vec::new(),
            Some(value) => {
                let path = format!("{prefix}.features");
                let names = value.as_array().and_then(|items| {
                    items
                        .iter()
                        .map(|item| item.as_str().map(str::to_owned))
                        .collect::<Option<Vec<_>>>()
                });
                let Some(names) = names else {
                    return Err(self.error(
                        &path,
                        format!(
                            "`{path}` in {} is not a list of feature names",
                            self.doc.file.display()
                        ),
                    ));
                };
                if source != DependencySource::Index {
                    return Err(self.doc.error(
                        &path,
                        format!(
                            "`{path}` in {} is for a library from the recipe index",
                            self.doc.file.display()
                        ),
                        Some("remove `features`".to_owned()),
                    ));
                }
                names
            }
        };
        let system = match table.system {
            None => false,
            Some(value) => {
                let path = format!("{prefix}.system");
                let Some(system) = value.as_bool() else {
                    return Err(self.error(
                        &path,
                        format!(
                            "`{path}` in {} is neither true nor false",
                            self.doc.file.display()
                        ),
                    ));
                };
                if system && !features.is_empty() {
                    return Err(self.doc.error(
                        &format!("{prefix}.features"),
                        format!(
                            "`{prefix}.features` in {} cannot be turned on in an installed library",
                            self.doc.file.display()
                        ),
                        Some(
                            "remove `features`, or `system = true` to build it from its recipe"
                                .to_owned(),
                        ),
                    ));
                }
                if system && source != DependencySource::Index {
                    return Err(self.doc.error(
                        &path,
                        format!(
                            "`{path}` in {} is for a library from the recipe index",
                            self.doc.file.display()
                        ),
                        Some("remove `system`".to_owned()),
                    ));
                }
                system
            }
        };
        Ok(Dependency {
            source,
            version,
            location: self.doc.locate(&prefix),
            table: written_in,
            features_location: self.doc.locate(&prefix),
            allow_build: table.allow_build.unwrap_or(false),
            features,
            system,
        })
    }

    /// A member's `<name> = { workspace = true }`: the workspace's entry of
    /// that name, with the `features` the member adds after its own and
    /// `allow-build` if the member gives it; nothing else may be written
    /// beside `workspace` (`docs/en/specs/manifest.md`,
    /// "`[workspace.dependencies]`").
    pub(super) fn taken_dependency(
        &mut self,
        name: &str,
        table: &toml::Table,
        inherited: Option<&super::Inherited>,
    ) -> Result<Dependency, ConfigError> {
        let prefix = format!("dependencies.{}", key(name));
        let file = self.doc.file.display().to_string();
        if table.get("workspace") != Some(&toml::Value::Boolean(true)) {
            let path = format!("{prefix}.workspace");
            return Err(self.doc.error(
                &path,
                format!("`{path}` in {file} is not true"),
                Some("write `workspace = true`, or the dependency itself".to_owned()),
            ));
        }
        if let Some(other) = table
            .keys()
            .find(|k| !["workspace", "features", "allow-build"].contains(&k.as_str()))
        {
            let path = format!("{prefix}.{}", key(other));
            return Err(self.doc.error(
                &path,
                format!(
                    "`{other}` cannot be added to `{prefix}` in {file}, which is taken from the workspace"
                ),
                Some("only `features` and `allow-build` can".to_owned()),
            ));
        }
        let Some(inherited) = inherited else {
            return Err(self.doc.error(
                &prefix,
                format!(
                    "`{prefix}` in {file} is taken from a workspace, and the package is in none"
                ),
                Some(
                    "write the dependency itself, or list the package in a workspace's `members`"
                        .to_owned(),
                ),
            ));
        };
        let Some(dependency) = inherited.dependencies.get(name) else {
            return Err(self.doc.error(
                &prefix,
                format!(
                    "`{prefix}` in {file} is taken from the workspace, whose [workspace.dependencies] does not have it"
                ),
                Some(format!(
                    "add `{name}` to [workspace.dependencies] in {}",
                    inherited.root.join(crate::MANIFEST).display()
                )),
            ));
        };
        let mut dependency = dependency.clone();
        if let Some(value) = table.get("features") {
            let path = format!("{prefix}.features");
            let names = value.as_array().and_then(|items| {
                items
                    .iter()
                    .map(|item| item.as_str().map(str::to_owned))
                    .collect::<Option<Vec<_>>>()
            });
            let Some(names) = names else {
                return Err(self.error(
                    &path,
                    format!("`{path}` in {file} is not a list of feature names"),
                ));
            };
            if dependency.source != DependencySource::Index {
                return Err(self.doc.error(
                    &path,
                    format!(
                        "`{path}` in {file} adds features to a dependency that takes none: the workspace's is not built from a recipe"
                    ),
                    Some("remove `features`".to_owned()),
                ));
            }
            if dependency.system {
                return Err(self.doc.error(
                    &path,
                    format!(
                        "`{path}` in {file} cannot be turned on in an installed library: the workspace's is `system = true`"
                    ),
                    Some("remove `features`".to_owned()),
                ));
            }
            // Errors about them point here, where they are written.
            dependency.features_location = self.doc.locate(&prefix);
            for feature in names {
                if !dependency.features.contains(&feature) {
                    dependency.features.push(feature);
                }
            }
        }
        if let Some(value) = table.get("allow-build") {
            let path = format!("{prefix}.allow-build");
            let Some(allow) = value.as_bool() else {
                return Err(self.error(
                    &path,
                    format!("`{path}` in {file} is neither true nor false"),
                ));
            };
            // The member's own value wins over the workspace's
            // (`docs/en/specs/manifest.md`, "`[workspace.dependencies]`").
            dependency.allow_build = allow;
        }
        Ok(dependency)
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{MINIMAL, read, root, with};
    use super::*;

    /// The values a dependency's keys may not hold, with the text reported
    /// for each, wherever it was written.
    ///
    /// Mutations:
    /// - accept a leading `-`
    /// - accept `..` in a reference
    /// - accept an empty value
    /// - accept an `http://` URL
    /// - change the text reported for one
    ///
    /// Each makes this test fail.
    #[test]
    fn a_dependency_value_is_refused_with_its_reason() {
        use DependencyKey::{Branch, Git, Tag, Url};
        let said = |key: DependencyKey, value: &str| {
            dependency_value_refusal(key, value).map(|r| r.said_of(value))
        };
        assert_eq!(said(Tag, "v1"), None);
        assert_eq!(said(Url, "https://h/x.zip"), None);
        assert_eq!(said(Url, "file:///D:/x.zip"), None);
        assert_eq!(said(Git, "https://h/r.git"), None);
        assert_eq!(said(Tag, " ").as_deref(), Some("is empty"));
        assert_eq!(
            said(Tag, "a..b").as_deref(),
            Some("is \"a..b\", which git cannot take as a reference name")
        );
        assert_eq!(
            said(Git, "-x").as_deref(),
            Some("is \"-x\", which git cannot take as a repository")
        );
        assert_eq!(
            said(Url, "-x").as_deref(),
            Some("is \"-x\", which curl cannot take as a URL")
        );
        assert_eq!(
            said(Url, "http://h/x.zip").as_deref(),
            Some("is \"http://h/x.zip\", which is not an https:// or file:// URL")
        );
        // A `:` is refused in a reference name, and allowed in a
        // repository written as `<user>@<host>:<path>`.
        assert!(said(Branch, "a:b").is_some());
        assert_eq!(said(Git, "git@host:r.git"), None);
    }

    /// A dependency's value of the wrong type is named by its key, at its
    /// line, in a message of one line (`docs/en/specs/commands.md`,
    /// "Output").
    ///
    /// Mutation: format the error's `Display`, which holds line breaks, or
    /// place it at the dependency rather than the key; this test fails.
    #[test]
    fn a_dependency_value_of_the_wrong_type_names_its_key() {
        let err = read(&with(
            "[dependencies.x]\ngit = \"https://h/x.git\"\ntag = 3\n",
        ))
        .unwrap_err();
        assert!(
            err.message.starts_with("`dependencies.x.tag` in ")
                && err
                    .message
                    .ends_with(": invalid type: integer `3`, expected a string"),
            "{}",
            err.message
        );
        assert!(!err.message.contains('\n'), "{:?}", err.message);
        assert_eq!(err.location.as_ref().map(|l| l.line), Some(6));
        // A name holding a `.` stays one part of the path, and is found.
        let err = read(&with(
            "[dependencies]\nok = { path = \"o\" }\n\"a.b\" = { path = 1 }\n",
        ))
        .unwrap_err();
        assert!(
            err.message.starts_with("`dependencies.\"a.b\".path` in "),
            "{}",
            err.message
        );
        assert_eq!(err.location.as_ref().map(|l| l.line), Some(6));
    }

    /// A version alone, as a string or as a table, names a recipe of the
    /// index, with that requirement (`docs/en/specs/dependencies.md`,
    /// "Using existing libraries through recipes").
    ///
    /// Mutation: refuse either form, or read it as another source; this
    /// test fails.
    #[test]
    fn a_version_alone_names_a_recipe() {
        for rest in [
            "[dependencies]\nfmt = \"10\"\n",
            "[dependencies]\nfmt = { version = \"10\" }\n",
        ] {
            let m = read(&with(rest)).unwrap().value;
            let fmt = &m.dependencies["fmt"];
            assert_eq!(fmt.source, DependencySource::Index, "{rest:?}");
            assert_eq!(
                fmt.version.as_ref().map(ToString::to_string).as_deref(),
                Some("^10"),
                "{rest:?}"
            );
        }
    }

    /// A date written where a dependency takes text is an error at its
    /// key, rather than read as the text it prints, in a table and in an
    /// inline table.
    ///
    /// Mutation: drop the check, or leave any key that takes text out of
    /// it; this test fails.
    #[test]
    fn a_date_is_not_a_dependency_s_text() {
        let mut cases: Vec<(String, String, usize)> =
            ["git", "tag", "rev", "branch", "url", "path", "version"]
                .iter()
                .map(|k| {
                    (
                        format!("[dependencies.x]\n{k} = 2024-01-01\n"),
                        format!("dependencies.x.{k}"),
                        5,
                    )
                })
                .collect();
        cases.push((
            "[dependencies]\nx = { git = \"https://h/x.git\", tag = 1979-05-27T07:32:00Z }\n"
                .to_owned(),
            "dependencies.x.tag".to_owned(),
            5,
        ));
        for (rest, path, line) in cases {
            let (rest, path) = (rest.as_str(), path.as_str());
            let err = read(&with(rest)).unwrap_err();
            assert!(
                err.message.starts_with(&format!("`{path}` in "))
                    && err.message.contains("invalid type: date")
                    && err.message.ends_with("expected a string"),
                "{rest:?}: {}",
                err.message
            );
            assert_eq!(
                err.location.as_ref().map(|l| l.line),
                Some(line),
                "{rest:?}"
            );
        }
    }

    /// A `git` or `url` value holding credentials is refused without being
    /// shown, before the check whose message would show it; a bare `ssh://`
    /// user, the `<user>@<host>:<path>` form and an `@` past the host are
    /// not credentials (`docs/en/specs/dependencies.md`, "Writing
    /// `[dependencies]`").
    ///
    /// Mutations:
    /// - drop the check
    /// - allow `ssh://` a password
    /// - look past the first `/`, `?` or `#`
    /// - stop at the extra `/` of `https:///`
    /// - take the first `@` rather than the last
    /// - compare the scheme's case
    /// - check only values with `://`
    /// - check it after the `https://` check
    /// - give it no help
    ///
    /// Each makes this test fail.
    #[test]
    fn a_url_holding_credentials_is_refused_unshown() {
        use DependencyKey::{Git, Url};
        for (key, value) in [
            (Git, "https://u:SECRET@h/r.git"),
            (Git, "https://SECRET@h/r.git"),
            (Git, "ssh://u:SECRET@h/r.git"),
            (Url, "https://u:SECRET@h/x.zip"),
            (Url, "http://u:SECRET@h/x.zip"),
            (Url, "file://SECRET@h/x.zip"),
            // Forms that git and curl still read as sending the secret.
            (Git, "https:///u:SECRET@h/r.git"),
            (Url, "http:u:SECRET@h/x.zip"),
            (Url, "//u:SECRET@h/x.zip"),
            (Url, "u:SECRET@h/x.zip"),
            (Git, "u:SECRET@h:r.git"),
            (Git, "ssh://u%3ASECRET@h/r.git"),
            (Git, "ssh://u@x:SECRET@h/r.git"),
            (Git, "https://h\\u:SECRET@x/r.git"),
        ] {
            let refusal = dependency_value_refusal(key, value);
            assert_eq!(refusal, Some(DependencyRefusal::Credentials), "{value}");
            let said = refusal.unwrap().said_of(value);
            assert!(!said.contains("SECRET"), "{value}: {said}");
        }
        for (key, value) in [
            (Git, "ssh://git@h/r.git"),
            (Git, "git@h:r.git"),
            (Git, "https://h/r.git?x=@y"),
            (Url, "https://h/a@b/x.zip"),
            (Url, "https://h/x.zip#@"),
            (Url, "https://h?x=@y"),
            (Url, "https://h#@x"),
            (Git, "SSH://git@h/r.git"),
            (Git, "git+ssh://git@h/r.git"),
            (Git, "https://[::1]/r.git"),
            (Url, "file:///D:/x.zip"),
        ] {
            assert_eq!(dependency_value_refusal(key, value), None, "{value}");
        }
        assert!(
            DependencyRefusal::Credentials
                .help(Git)
                .unwrap()
                .contains("credential helper")
        );
        assert!(
            DependencyRefusal::Credentials
                .help(Url)
                .unwrap()
                .contains("file://")
        );
    }

    /// A `path` dependency is read relative to the `Cuno.toml` that names
    /// it, normalized, with its `version` condition and the place it is
    /// written; a key cuno does not know in a dependency is warned about,
    /// not dropped.
    ///
    /// Mutation: leave the path as written or unnormalized, drop the
    /// version or the place, or ignore an unknown key; this test fails.
    #[test]
    fn a_path_dependency_is_read() {
        let loaded = read(&with(
            "[dependencies]\nfmt = { path = \"../fmt\", version = \"1.2\", colour = \"x\" }\n",
        ))
        .unwrap();
        let fmt = &loaded.value.dependencies["fmt"];
        assert_eq!(
            fmt.source,
            DependencySource::Path(cuno_core::paths::lexical(&root().join("../fmt")))
        );
        assert_eq!(fmt.version, Some(semver::VersionReq::parse("1.2").unwrap()));
        assert_eq!((fmt.location.line, fmt.location.column), (5, 1));
        assert!(
            loaded
                .warnings
                .iter()
                .any(|w| w.message.contains("unknown key `dependencies.fmt.colour`")),
            "{:?}",
            loaded.warnings
        );
        assert!(read(MINIMAL).unwrap().value.dependencies.is_empty());
    }

    /// A `url` dependency keeps its URL as written, `https://` or `file://`.
    ///
    /// Mutation: refuse `file://`, or keep another URL; this test fails.
    #[test]
    fn a_url_dependency_is_read() {
        for url in ["https://x/f-1.0.zip", "file:///C:/mirror/f.tar.gz"] {
            let loaded = read(&with(&format!(
                "[dependencies]\nfmt = {{ url = \"{url}\" }}\n"
            )))
            .unwrap();
            assert_eq!(
                loaded.value.dependencies["fmt"].source,
                DependencySource::Url { url: url.into() }
            );
        }
    }

    /// A `git` dependency keeps its URL as written and the one of `tag`,
    /// `rev` and `branch` given, or the default branch.
    ///
    /// Mutation: read one reference as another, or drop the URL; this test
    /// fails.
    #[test]
    fn a_git_dependency_is_read() {
        for (written, reference) in [
            ("", GitReference::DefaultBranch),
            (", tag = \"v1\"", GitReference::Tag("v1".into())),
            (", rev = \"abc\"", GitReference::Rev("abc".into())),
            (", branch = \"main\"", GitReference::Branch("main".into())),
        ] {
            let loaded = read(&with(&format!(
                "[dependencies]\nfmt = {{ git = \"https://x/f.git\"{written} }}\n"
            )))
            .unwrap();
            assert_eq!(
                loaded.value.dependencies["fmt"].source,
                DependencySource::Git {
                    url: "https://x/f.git".into(),
                    reference,
                },
                "{written}"
            );
        }
    }

    /// `allow-build` is read as written, `false` when it is not, and a
    /// value that is not a boolean is an error naming it.
    ///
    /// Mutation: read it as `true` when it is not written, drop it, or
    /// accept a string; this test fails.
    #[test]
    fn allow_build_is_read() {
        let allowed = |entry: &str| {
            read(&with(&format!(
                "[dependencies]\nlib = {{ path = \"lib\"{entry} }}\n"
            )))
            .map(|m| m.value.dependencies["lib"].allow_build)
            .map_err(|e| e.message)
        };
        assert_eq!(allowed(""), Ok(false));
        assert_eq!(allowed(", allow-build = true"), Ok(true));
        assert_eq!(allowed(", allow-build = false"), Ok(false));
        let err = allowed(", allow-build = \"yes\"").unwrap_err();
        assert!(err.contains("dependencies.lib"), "{err}");
    }
}
