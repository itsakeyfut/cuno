//! A recipe of the recipe index: one file per library, how to build it once
//! and each version's upstream archive (`docs/en/specs/dependencies.md`,
//! "The index and recipes"). Its reader is the index's maintainer, so a key
//! this cuno does not know is an error rather than a warning.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use cuno_fetch::Sha256Digest;
use cuno_manifest::LibKind;
use cuno_manifest::Os;
use cuno_toolchain::TargetOs;
use serde::Deserialize;

/// A library's recipe.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recipe {
    /// The library's name, as `Cuno.toml` names it.
    pub name: String,
    /// What it builds: `static` or `shared`, or `header-only`, which
    /// builds nothing.
    pub kind: LibKind,
    /// A header-only recipe's header directory, relative to the
    /// archive's top (`.` for the top itself); `None` for one that builds
    /// (`docs/en/specs/dependencies.md`, "The index and recipes").
    pub include: Option<String>,
    /// The libraries in the install's `lib/` a dependent links.
    pub links: Vec<String>,
    /// The CMake cache variables every version is built with.
    pub options: BTreeMap<String, String>,
    /// The library's license, an SPDX expression, when the recipe gives
    /// one (`docs/en/specs/dependencies.md`, "Linking").
    pub license: Option<String>,
    /// How the installed library is found, for `system = true`
    /// (`docs/en/specs/dependencies.md`, "System libraries (Vulkan SDK,
    /// etc.)").
    pub system: Option<System>,
    /// Each feature's settings, laid over the options when it is on
    /// (`docs/en/specs/dependencies.md`, "features (conditional features)");
    /// none for a recipe of listed sources, whose features are in `listed`.
    pub features: BTreeMap<String, BTreeMap<String, String>>,
    /// What cuno compiles, for a recipe of `build-system = "sources"`
    /// (`docs/en/specs/dependencies.md`, "The index and recipes").
    pub listed: Option<Listed>,
    /// Its versions, as written in `[[version]]`; an `[upstream]` recipe
    /// has none written, and is given upstream's while resolving.
    pub versions: Vec<RecipeVersion>,
    /// Where upstream's releases are found, for a recipe written with
    /// `[upstream]` (`docs/en/specs/dependencies.md`, "The index and
    /// recipes").
    pub upstream: Option<Upstream>,
}

/// A recipe's `[upstream]`: its releases are its git repository's tags
/// of the form `tag_pattern`, each one's archive at `url_pattern`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Upstream {
    /// The repository whose tags are listed.
    pub git: String,
    /// A release's tag, `{version}` standing for its version.
    pub tag_pattern: String,
    /// A release's archive, `{tag}` and `{version}` standing for its tag
    /// and its version.
    pub url_pattern: String,
    /// The release built on every OS and compiler, when one was.
    pub verified: Option<Verified>,
}

/// A recipe's sources, which cuno compiles into a static library itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    /// The sources, relative to the archive's top.
    pub sources: Vec<String>,
    /// The definitions given to its own compiles alone.
    pub defines: Vec<String>,
    /// Each feature's sources, include directory and dependencies.
    pub features: BTreeMap<String, ListedFeature>,
}

/// What a feature of a recipe of listed sources adds.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ListedFeature {
    /// Its sources, relative to the archive's top.
    pub sources: Vec<String>,
    /// Its header directory, relative to the archive's top.
    pub include: Option<String>,
    /// The libraries of the index it needs, by name.
    pub dependencies: BTreeMap<String, ListedDependency>,
}

/// A library of the index a feature needs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListedDependency {
    /// Its version requirement, as written.
    pub version: String,
    /// Whether the installed one is used (`system = true`).
    pub system: bool,
}

/// The release of an `[upstream]` recipe built on every OS and compiler,
/// and its archive's SHA-256, which that release is checked against even
/// before `Cuno.lock` records it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Verified {
    /// `verified`.
    pub version: semver::Version,
    /// `verified-sha256`.
    pub sha256: Sha256Digest,
}

impl Upstream {
    /// The version `tag` names, read through the tag's form; two parts
    /// (`3.4`) are read as `3.4.0`. `None` for a tag of another form.
    pub fn version_of(&self, tag: &str) -> Option<semver::Version> {
        let (before, after) = self.tag_pattern.split_once("{version}")?;
        let version = tag.strip_prefix(before)?.strip_suffix(after)?;
        semver::Version::parse(version).ok().or_else(|| {
            let (major, minor) = version.split_once('.')?;
            let number = |n: &str| {
                (!n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
                    .then(|| n.parse::<u64>().ok())
                    .flatten()
            };
            Some(semver::Version::new(number(major)?, number(minor)?, 0))
        })
    }

    /// The archive of the release tagged `tag`, at `version`.
    pub fn url(&self, tag: &str, version: &semver::Version) -> String {
        self.url_pattern
            .replace("{tag}", tag)
            .replace("{version}", &version.to_string())
    }

    /// The releases `tags` name, one per version: where two tags name
    /// one version (`3.4` and `3.4.0`), the first listed. Their SHA-256
    /// is not known until they are fetched, except for the verified
    /// release's.
    pub fn versions(&self, tags: &[String]) -> Vec<RecipeVersion> {
        let mut versions: Vec<RecipeVersion> = Vec::new();
        for tag in tags {
            let Some(version) = self.version_of(tag) else {
                continue;
            };
            if versions.iter().any(|v| v.version == version) {
                continue;
            }
            let sha256 = (self.verified.as_ref())
                .filter(|verified| verified.version == version)
                .map(|verified| verified.sha256.clone());
            versions.push(RecipeVersion {
                url: self.url(tag, &version),
                version,
                sha256,
                options: BTreeMap::new(),
            });
        }
        versions
    }
}

/// Where a recipe's library is installed, and what of it is used, for the
/// root target: its `[system]` with that OS's `[system.<OS>]` laid over it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct System {
    /// The environment variable naming the installation.
    pub env: String,
    /// The header directory, relative to the installation.
    pub include: String,
    /// The library directory, relative to the installation.
    pub lib: String,
    /// How the installed version is read.
    pub version: VersionFrom,
    /// The libraries a dependent links: the OS table's `links`, else the
    /// recipe's.
    pub links: Vec<String>,
}

/// How the version of an installed library is read: `[system] version`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VersionFrom {
    /// `directory`: the first three numbers of the installation's name.
    Directory,
    /// `header`: the value of the macro `name` in `header`, a path in the
    /// installation's header directory.
    Header {
        /// `version-header`.
        header: String,
        /// `version-macro`.
        name: String,
    },
}

/// One version of a recipe.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecipeVersion {
    /// The version.
    pub version: semver::Version,
    /// The upstream archive.
    pub url: String,
    /// The archive's SHA-256: `None` for a release from upstream's tags,
    /// recorded in `Cuno.lock` when first fetched.
    pub sha256: Option<Sha256Digest>,
    /// Cache variables this version sets over the recipe's.
    pub options: BTreeMap<String, String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
struct RawRecipe {
    name: String,
    kind: String,
    build_system: Option<String>,
    include: Option<String>,
    #[serde(default)]
    links: Vec<String>,
    #[serde(default)]
    options: BTreeMap<String, String>,
    #[serde(default)]
    features: BTreeMap<String, toml::Table>,
    sources: Option<Vec<String>>,
    defines: Option<Vec<String>>,
    system: Option<RawSystem>,
    #[serde(default)]
    platform: BTreeMap<String, RawPlatform>,
    license: Option<String>,
    upstream: Option<RawUpstream>,
    #[serde(default)]
    version: Vec<RawVersion>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
struct RawUpstream {
    git: String,
    tag_pattern: String,
    url_pattern: String,
    verified: Option<String>,
    verified_sha256: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
struct RawSystem {
    env: String,
    include: String,
    lib: String,
    version: String,
    version_header: Option<String>,
    version_macro: Option<String>,
    windows: Option<RawSystemOs>,
    linux: Option<RawSystemOs>,
    macos: Option<RawSystemOs>,
}

/// A `[system.<OS>]`: what it writes replaces `[system]`'s on that OS.
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
struct RawSystemOs {
    env: Option<String>,
    include: Option<String>,
    lib: Option<String>,
    version: Option<String>,
    version_header: Option<String>,
    version_macro: Option<String>,
    links: Option<Vec<String>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawVersion {
    version: String,
    url: String,
    sha256: String,
    #[serde(default)]
    options: BTreeMap<String, String>,
}

/// The one setting of CMake's own a recipe may give: building a library
/// that asks for a CMake older than 3.5, which CMake 4 otherwise refuses.
/// Every other `CMAKE_*` setting, and cuno's `CUNO_*`, is either set by
/// cuno for the package's compiler and runtime or would change them
/// (`docs/en/specs/dependencies.md`, "The index and recipes").
const OPEN_CMAKE_SETTINGS: &[&str] = &["CMAKE_POLICY_VERSION_MINIMUM"];

/// Why the option `key` is not one a recipe may set, if it is not.
fn refused_option(key: &str) -> Option<String> {
    let upper = key.to_ascii_uppercase();
    let owned = (upper.starts_with("CMAKE_") || upper.starts_with("CUNO_"))
        && !OPEN_CMAKE_SETTINGS.contains(&upper.as_str());
    owned.then(|| {
        format!("sets the option {key}, which cuno sets for the package's compiler and runtime")
    })
}

/// Where `name`'s recipe is in the index at `index`:
/// `<first two characters of the name>/<name>.toml`.
pub fn path_in(index: &Path, name: &str) -> PathBuf {
    let first: String = name.chars().take(2).collect();
    index.join(first).join(format!("{name}.toml"))
}

/// The index bundled in cuno: each library's name and its recipe, from
/// this crate's `index/`, so the published crate carries them
/// (`docs/en/specs/dependencies.md`, "The index and recipes"). A test keeps
/// it the same as the directory.
const BUNDLED: [(&str, &str); 14] = [
    ("box2d", include_str!("../index/bo/box2d.toml")),
    ("catch2", include_str!("../index/ca/catch2.toml")),
    ("doctest", include_str!("../index/do/doctest.toml")),
    ("entt", include_str!("../index/en/entt.toml")),
    ("glfw", include_str!("../index/gl/glfw.toml")),
    ("glm", include_str!("../index/gl/glm.toml")),
    ("googletest", include_str!("../index/go/googletest.toml")),
    ("imgui", include_str!("../index/im/imgui.toml")),
    (
        "nlohmann_json",
        include_str!("../index/nl/nlohmann_json.toml"),
    ),
    ("sdl3", include_str!("../index/sd/sdl3.toml")),
    ("spdlog", include_str!("../index/sp/spdlog.toml")),
    ("stb", include_str!("../index/st/stb.toml")),
    ("tinygltf", include_str!("../index/ti/tinygltf.toml")),
    ("vulkan", include_str!("../index/vu/vulkan.toml")),
];

/// The recipe for `name` in the index at `index`, the bundled one when
/// `None`, with its `[platform]` and `[system]` tables for `os`, the root
/// target's OS; `Ok(None)` when it has none, or why the recipe cannot be
/// read.
pub fn read(index: Option<&Path>, name: &str, os: Os) -> Result<Option<Recipe>, String> {
    let Some(index) = index else {
        let Some((_, text)) = BUNDLED.iter().find(|(n, _)| *n == name) else {
            return Ok(None);
        };
        return parse(text, os)
            .map(Some)
            .map_err(|why| format!("cuno's recipe for `{name}` {why}"));
    };
    let file = path_in(index, name);
    let text = match std::fs::read_to_string(&file) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("cannot read {}: {e}", file.display())),
    };
    parse(&text, os)
        .map(Some)
        .map_err(|why| format!("{} {why}", file.display()))
}

/// The recipe `text` holds, with its `[platform]` and `[system]` tables for
/// `os`, or what is wrong with it, as text that follows the file's name in
/// the error.
fn parse(text: &str, os: Os) -> Result<Recipe, String> {
    let raw: RawRecipe =
        toml::from_str(text).map_err(|e| format!("is not a recipe: {}", e.message()))?;
    let kind = match raw.kind.as_str() {
        "static" => LibKind::Static,
        "shared" => LibKind::Shared,
        "header-only" => LibKind::HeaderOnly,
        other => {
            return Err(format!(
                "has kind \"{other}\", which is not a recipe kind (static, shared, header-only)"
            ));
        }
    };
    // Checked for every kind: a header-only recipe may write it too.
    for (os, table) in &raw.platform {
        if !recipe_os_names().any(|name| name == os) {
            return Err(format!(
                "has [platform.{os}], which is not an OS cuno builds on ({})",
                recipe_os_names().collect::<Vec<_>>().join(", ")
            ));
        }
        if table.links.is_empty() {
            return Err(format!("names no library in [platform.{os}] `links`"));
        }
    }
    let mut listed = None;
    if kind == LibKind::HeaderOnly {
        // Nothing is built, so no build setting may be written; what it
        // links is a system library an OS needs, in `[platform.<OS>]`.
        let written = [
            ("build-system", raw.build_system.is_some()),
            ("sources", raw.sources.is_some()),
            ("defines", raw.defines.is_some()),
            ("links", !raw.links.is_empty()),
            ("options", !raw.options.is_empty()),
            ("features", !raw.features.is_empty()),
            ("[system]", raw.system.is_some()),
        ];
        if let Some((field, _)) = written.iter().find(|(_, w)| *w) {
            return Err(format!(
                "is header-only and has {field}, though a header-only recipe builds nothing"
            ));
        }
        let include = (raw.include.as_deref())
            .ok_or_else(|| "is header-only and names no `include`".to_owned())?;
        if !inside_archive(include) {
            return Err(format!(
                "has include \"{include}\", which is not a directory inside the archive"
            ));
        }
    } else if raw.build_system.as_deref() == Some("sources") {
        listed = Some(listed_of(&raw, kind)?);
    } else {
        match raw.build_system.as_deref() {
            Some("cmake") => {}
            Some(other) => {
                return Err(format!(
                    "has build-system \"{other}\", which is not one cuno builds with (cmake, sources)"
                ));
            }
            None => return Err("names no build-system".to_owned()),
        }
        if raw.links.is_empty() {
            return Err("names no library in `links`".to_owned());
        }
        if raw.include.is_some() {
            return Err(
                "has include, which only a header-only recipe or one of sources has".to_owned(),
            );
        }
        if raw.sources.is_some() {
            return Err("has sources, though CMake builds it".to_owned());
        }
        if raw.defines.is_some() {
            return Err("has defines, though CMake builds it".to_owned());
        }
    }
    let mut versions: Vec<RecipeVersion> = Vec::new();
    for v in raw.version {
        let version = semver::Version::parse(&v.version)
            .map_err(|e| format!("has version \"{}\", which is not a version: {e}", v.version))?;
        let sha256 = Sha256Digest::parse(&v.sha256)
            .ok_or_else(|| format!("has a sha256 for {version} that is not a SHA-256"))?;
        // With two, one build could choose one and the next build the
        // other.
        if versions.iter().any(|known| known.version == version) {
            return Err(format!("has version {version} more than once"));
        }
        if let Some(why) = v.options.keys().find_map(|k| refused_option(k)) {
            return Err(why);
        }
        versions.push(RecipeVersion {
            version,
            url: v.url,
            sha256: Some(sha256),
            options: v.options,
        });
    }
    // Only one way of finding versions, so which one is used is never in
    // doubt.
    if raw.upstream.is_some() && !versions.is_empty() {
        return Err("has both [upstream] and [[version]]".to_owned());
    }
    let upstream = match raw.upstream {
        None => None,
        Some(upstream) => Some(upstream_of(upstream)?),
    };
    if let Some(why) = raw.options.keys().find_map(|k| refused_option(k)) {
        return Err(why);
    }
    // A CMake recipe's features are CMake settings, each text.
    let features: BTreeMap<String, BTreeMap<String, String>> = if listed.is_some() {
        BTreeMap::new()
    } else {
        let mut features = BTreeMap::new();
        for (feature, table) in &raw.features {
            let mut settings = BTreeMap::new();
            for (key, value) in table {
                let Some(value) = value.as_str() else {
                    return Err(format!(
                        "sets {key} to a value that is not text, in feature `{feature}`"
                    ));
                };
                settings.insert(key.clone(), value.to_owned());
            }
            if let Some(why) = settings.keys().find_map(|k| refused_option(k)) {
                return Err(format!("{why}, in feature `{feature}`"));
            }
            features.insert(feature.clone(), settings);
        }
        features
    };
    // With both features on, the value would be ambiguous.
    for (a, settings) in &features {
        for (b, others) in
            features.range::<String, _>((std::ops::Bound::Excluded(a), std::ops::Bound::Unbounded))
        {
            if let Some(key) = settings
                .iter()
                .find_map(|(key, value)| others.get(key).filter(|v| *v != value).map(|_| key))
            {
                return Err(format!(
                    "has features `{a}` and `{b}` that set {key} to different values"
                ));
            }
        }
    }
    let system = match raw.system {
        None => None,
        Some(system) => Some(system_on(system, &raw.links, os)?),
    };
    // Neither built nor found.
    if versions.is_empty() && upstream.is_none() && system.is_none() {
        return Err("has no [upstream], no [[version]] and no [system]".to_owned());
    }
    Ok(Recipe {
        name: raw.name,
        kind,
        include: raw.include,
        links: platform_links(&raw.platform, os).unwrap_or(raw.links),
        options: raw.options,
        license: raw.license,
        system,
        features,
        listed,
        versions,
        upstream,
    })
}

/// What a recipe of `build-system = "sources"` compiles, or what is wrong
/// with it (`docs/en/specs/dependencies.md`, "The index and recipes"): a
/// static library of sources inside the archive, linking only an OS's
/// system libraries, its features adding sources and other recipes.
fn listed_of(raw: &RawRecipe, kind: LibKind) -> Result<Listed, String> {
    if kind != LibKind::Static {
        return Err(format!(
            "has build-system \"sources\" and kind \"{}\", though cuno builds a static library of them",
            kind.as_str()
        ));
    }
    let written = [
        ("links", !raw.links.is_empty()),
        ("options", !raw.options.is_empty()),
        ("[system]", raw.system.is_some()),
    ];
    if let Some((field, _)) = written.iter().find(|(_, w)| *w) {
        return Err(format!(
            "has build-system \"sources\" and {field}, which only a recipe CMake builds has"
        ));
    }
    let include = (raw.include.as_deref())
        .ok_or_else(|| "has build-system \"sources\" and names no `include`".to_owned())?;
    if !inside_archive(include) {
        return Err(format!(
            "has include \"{include}\", which is not a directory inside the archive"
        ));
    }
    let sources = raw.sources.clone().unwrap_or_default();
    if sources.is_empty() {
        return Err("has build-system \"sources\" and lists no sources".to_owned());
    }
    check_sources(&sources, "")?;
    let mut features = BTreeMap::new();
    for (name, table) in &raw.features {
        let at = format!(", in feature `{name}`");
        let mut feature = ListedFeature::default();
        for (key, value) in table {
            match (key.as_str(), value) {
                ("sources", toml::Value::Array(items)) => {
                    for item in items {
                        let Some(source) = item.as_str() else {
                            return Err(format!("lists a source that is not text{at}"));
                        };
                        feature.sources.push(source.to_owned());
                    }
                    check_sources(&feature.sources, &at)?;
                }
                ("include", toml::Value::String(include)) => {
                    if !inside_archive(include) {
                        return Err(format!(
                            "has include \"{include}\", which is not a directory inside the archive{at}"
                        ));
                    }
                    feature.include = Some(include.clone());
                }
                ("dependencies", toml::Value::Table(dependencies)) => {
                    for (dependency, value) in dependencies {
                        let read = dependency_of(value).map_err(|why| {
                            format!("has the dependency `{dependency}`, {why}{at}")
                        })?;
                        feature.dependencies.insert(dependency.clone(), read);
                    }
                }
                ("sources", _) => return Err(format!("has sources that are not a list{at}")),
                ("include", _) => return Err(format!("has an include that is not text{at}")),
                ("dependencies", _) => {
                    return Err(format!("has dependencies that are not a table{at}"));
                }
                _ => {
                    return Err(format!(
                        "has {key}, which is not sources, include or dependencies{at}"
                    ));
                }
            }
        }
        features.insert(name.clone(), feature);
    }
    // A library a feature asks for is written once in the manifest
    // cuno writes, so every feature must ask for it the same way.
    let mut asked: BTreeMap<&String, (&String, &ListedDependency)> = BTreeMap::new();
    for (name, feature) in &features {
        for (dependency, wanted) in &feature.dependencies {
            if let Some((other, before)) = asked.insert(dependency, (name, wanted))
                && before != wanted
            {
                return Err(format!(
                    "has features `{other}` and `{name}` that ask for `{dependency}` differently"
                ));
            }
        }
    }
    // Two sources whose names differ only by case are one file on
    // Windows, compiled twice into the same object.
    let all: Vec<&String> = (sources.iter())
        .chain(features.values().flat_map(|f| &f.sources))
        .collect();
    for (i, a) in all.iter().enumerate() {
        if let Some(b) = all[i + 1..]
            .iter()
            .find(|b| *b != a && b.eq_ignore_ascii_case(a))
        {
            return Err(format!(
                "lists \"{a}\" and \"{b}\", which differ only in case"
            ));
        }
    }
    let defines = raw.defines.clone().unwrap_or_default();
    for (i, define) in defines.iter().enumerate() {
        let name = define
            .split_once('=')
            .map_or(define.as_str(), |(name, _)| name);
        let identifier = name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        if !identifier {
            return Err(format!(
                "defines \"{define}\", whose name is not a C identifier"
            ));
        }
        // A compiler silently cuts a value off at a line's end.
        if define.chars().any(char::is_control) {
            return Err(format!(
                "defines {define:?}, whose value holds a control character"
            ));
        }
        // cuno defines it itself after these, so its definition would take
        // precedence.
        if name == cuno_manifest::api_macro(&raw.name) {
            return Err(format!(
                "defines {name}, which cuno defines for every library"
            ));
        }
        // The compiler uses the last definition, and only some compilers
        // warn about it.
        let named = |d: &String| d.split_once('=').map_or(d.as_str(), |(n, _)| n) == name;
        if let Some(other) = defines[..i].iter().find(|d| named(d) && *d != define) {
            return Err(format!(
                "defines {name} twice, as \"{other}\" and \"{define}\""
            ));
        }
    }
    Ok(Listed {
        sources,
        defines,
        features,
    })
}

/// Why `sources` cannot be compiled from the archive, if they cannot:
/// each a C or C++ source inside it.
fn check_sources(sources: &[String], at: &str) -> Result<(), String> {
    for source in sources {
        let extension = Path::new(source)
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase);
        let compiled = matches!(extension.as_deref(), Some("c" | "cpp" | "cc" | "cxx"));
        // A backslash separates directories on Windows alone.
        if !inside_archive(source) || !compiled || source.contains('\\') {
            return Err(format!(
                "lists the source \"{source}\", which is not a C or C++ source inside the archive{at}"
            ));
        }
    }
    Ok(())
}

/// A feature's dependency `value`, or why the feature may not write it:
/// a requirement, or a table of one and `system = true`.
fn dependency_of(value: &toml::Value) -> Result<ListedDependency, String> {
    let (requirement, system) = match value {
        toml::Value::String(requirement) => (requirement.as_str(), false),
        toml::Value::Table(table) => {
            if let Some(key) = table
                .keys()
                .find(|k| !matches!(k.as_str(), "version" | "system"))
            {
                return Err(format!("whose `{key}` a recipe cannot write"));
            }
            if !matches!(table.get("system"), None | Some(toml::Value::Boolean(true))) {
                return Err("whose `system` is not true".to_owned());
            }
            match table.get("version").and_then(toml::Value::as_str) {
                Some(requirement) => (requirement, table.contains_key("system")),
                None => return Err("which has no version".to_owned()),
            }
        }
        _ => return Err("which is neither a version nor a table".to_owned()),
    };
    semver::VersionReq::parse(requirement)
        .map_err(|e| format!("whose version \"{requirement}\" is not a requirement: {e}"))?;
    Ok(ListedDependency {
        version: requirement.to_owned(),
        system,
    })
}

/// The `[upstream]` table `raw` holds, or what is wrong with it.
fn upstream_of(raw: RawUpstream) -> Result<Upstream, String> {
    // Passed to git as a repository, never read as one of its options.
    if raw.git.is_empty() || raw.git.starts_with('-') {
        return Err(format!(
            "has [upstream] git \"{}\", which is not a repository",
            raw.git
        ));
    }
    if raw.tag_pattern.matches("{version}").count() != 1 {
        return Err(format!(
            "has [upstream] tag-pattern \"{}\", which does not hold {{version}} once",
            raw.tag_pattern
        ));
    }
    if !raw.url_pattern.contains("{tag}") && !raw.url_pattern.contains("{version}") {
        return Err(format!(
            "has [upstream] url-pattern \"{}\", which holds neither {{tag}} nor {{version}}",
            raw.url_pattern
        ));
    }
    let verified = match (raw.verified, raw.verified_sha256) {
        (None, None) => None,
        (Some(verified), Some(sha256)) => {
            let version = semver::Version::parse(&verified).map_err(|e| {
                format!("has [upstream] verified \"{verified}\", which is not a version: {e}")
            })?;
            let sha256 = Sha256Digest::parse(&sha256).ok_or_else(|| {
                "has an [upstream] verified-sha256 that is not a SHA-256".to_owned()
            })?;
            Some(Verified { version, sha256 })
        }
        // The verified release is fetched against its digest, so neither
        // goes without the other.
        _ => {
            return Err("has only one of [upstream] verified and verified-sha256".to_owned());
        }
    };
    Ok(Upstream {
        git: raw.git,
        tag_pattern: raw.tag_pattern,
        url_pattern: raw.url_pattern,
        verified,
    })
}

/// A recipe's `[platform.<OS>]`: what it links on that system, in place
/// of `links`; for a header-only recipe, which has no `links`, the system
/// libraries that OS needs (`docs/en/specs/dependencies.md`, "The index
/// and recipes").
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawPlatform {
    links: Vec<String>,
}

/// The target a recipe's tables for `os` serve: one of the OSes cuno can
/// build for, whose `Cuno.toml` name is the table's; `None` for an OS
/// `Cuno.toml` names that cuno cannot build for yet, which a recipe may
/// not name (`docs/en/specs/dependencies.md`, "The index and recipes"). A match, so a
/// new `Os` decides here whether recipes take it.
fn recipe_target(os: Os) -> Option<TargetOs> {
    match os {
        Os::Windows => Some(TargetOs::Windows),
        Os::Linux => Some(TargetOs::Linux),
        Os::Macos => Some(TargetOs::Macos),
        Os::Android | Os::Wasm => None,
    }
}

/// The names a recipe's `[platform.<OS>]` may take.
fn recipe_os_names() -> impl Iterator<Item = &'static str> {
    (Os::ALL.iter()).filter_map(|&(os, name)| recipe_target(os).map(|_| name))
}

/// The libraries `platform` names for `os`, the root target's, which
/// replace the recipe's `links` there (a header-only recipe has none, so
/// they are all it links); `None` where it names none, and the recipe's
/// `links` apply.
fn platform_links(platform: &BTreeMap<String, RawPlatform>, os: Os) -> Option<Vec<String>> {
    platform.get(os.as_str()).map(|table| table.links.clone())
}

/// Whether `dir` is a directory inside an archive: relative, never leaving
/// it, `.` naming its top.
fn inside_archive(dir: &str) -> bool {
    let path = Path::new(dir);
    !dir.is_empty()
        && path.is_relative()
        && !path.has_root()
        && path.components().all(|c| {
            matches!(
                c,
                std::path::Component::Normal(_) | std::path::Component::CurDir
            )
        })
}

/// `system` as it is for `os`, the root target's: its `[system.<OS>]` for
/// that OS laid over it, `links` being the recipe's unless that table gives
/// its own (`docs/en/specs/dependencies.md`, "System libraries (Vulkan SDK,
/// etc.)"). Every table is checked, not only that OS's, so that the
/// index's maintainer sees a mistake whatever the target.
fn system_on(system: RawSystem, links: &[String], os: Os) -> Result<System, String> {
    let base = RawSystemOs {
        env: Some(system.env),
        include: Some(system.include),
        lib: Some(system.lib),
        version: Some(system.version),
        version_header: system.version_header,
        version_macro: system.version_macro,
        links: None,
    };
    let laid = |table: &Option<RawSystemOs>, name: &str| -> Result<Option<System>, String> {
        let Some(table) = table else {
            return Ok(None);
        };
        let over = |own: &Option<String>, under: &Option<String>| own.clone().or(under.clone());
        let laid = RawSystemOs {
            env: over(&table.env, &base.env),
            include: over(&table.include, &base.include),
            lib: over(&table.lib, &base.lib),
            version: over(&table.version, &base.version),
            version_header: over(&table.version_header, &base.version_header),
            version_macro: over(&table.version_macro, &base.version_macro),
            links: table.links.clone(),
        };
        checked(laid, name, links).map(Some)
    };
    let common = checked(base.clone(), "[system]", links)?;
    let windows = laid(&system.windows, "[system.windows]")?;
    let linux = laid(&system.linux, "[system.linux]")?;
    let macos = laid(&system.macos, "[system.macos]")?;
    let own = match recipe_target(os) {
        Some(TargetOs::Windows) => windows,
        Some(TargetOs::Linux) => linux,
        Some(TargetOs::Macos) => macos,
        None => None,
    };
    Ok(own.unwrap_or(common))
}

/// `table`, with every key given, as a [`System`], or what is wrong with
/// it; errors name the table `name`.
fn checked(table: RawSystemOs, name: &str, links: &[String]) -> Result<System, String> {
    let given = |v: Option<String>| v.unwrap_or_default();
    let (env, include, lib) = (given(table.env), given(table.include), given(table.lib));
    if env.is_empty() {
        return Err(format!("has an empty {name} env"));
    }
    // Relative, and never leaving the directory it is under.
    let inside = |dir: &str| {
        let path = Path::new(dir);
        !dir.is_empty()
            && path.is_relative()
            && !path.has_root()
            && path
                .components()
                .all(|c| matches!(c, std::path::Component::Normal(_)))
    };
    for (key, dir) in [("include", &include), ("lib", &lib)] {
        if !inside(dir) {
            return Err(format!(
                "has {name} {key} \"{dir}\", which is not a directory inside the installation"
            ));
        }
    }
    let version = match given(table.version).as_str() {
        "directory" => VersionFrom::Directory,
        "header" => {
            let header = table
                .version_header
                .ok_or_else(|| format!("has {name} version \"header\" and no version-header"))?;
            let macro_name = table
                .version_macro
                .ok_or_else(|| format!("has {name} version \"header\" and no version-macro"))?;
            if !inside(&header) {
                return Err(format!(
                    "has {name} version-header \"{header}\", which is not a file inside the header directory"
                ));
            }
            if !is_identifier(&macro_name) {
                return Err(format!(
                    "has {name} version-macro \"{macro_name}\", which is not a C identifier"
                ));
            }
            VersionFrom::Header {
                header,
                name: macro_name,
            }
        }
        other => {
            return Err(format!(
                "has {name} version \"{other}\", which is not one cuno reads (directory, header)"
            ));
        }
    };
    let links = match table.links {
        Some(own) if own.is_empty() => {
            return Err(format!("names no library in {name} links"));
        }
        Some(own) => own,
        None => links.to_vec(),
    };
    Ok(System {
        env,
        include,
        lib,
        version,
        links,
    })
}

/// Whether `text` is a C identifier: a letter or `_`, then letters,
/// digits and `_`.
pub(crate) fn is_identifier(text: &str) -> bool {
    let mut bytes = text.bytes();
    bytes
        .next()
        .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
        && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

impl Recipe {
    /// The names of its features, in name order.
    pub fn feature_names(&self) -> Vec<&str> {
        match &self.listed {
            Some(listed) => listed.features.keys().map(String::as_str).collect(),
            None => self.features.keys().map(String::as_str).collect(),
        }
    }

    /// Whether it builds from source: it has versions written, or finds
    /// them upstream; one with neither is only ever the installed one.
    pub fn builds(&self) -> bool {
        !self.versions.is_empty() || self.upstream.is_some()
    }

    /// The version to use for `requirement`: `locked` when it is one of the
    /// recipe's and meets it, else the newest that does
    /// (`docs/en/specs/dependencies.md`, "The index and recipes").
    pub fn choose(
        &self,
        requirements: &[&semver::VersionReq],
        locked: Option<&str>,
    ) -> Option<&RecipeVersion> {
        let meets = |v: &&RecipeVersion| requirements.iter().all(|r| r.matches(&v.version));
        let locked = locked.and_then(|l| semver::Version::parse(l).ok());
        (self.versions.iter())
            .filter(meets)
            .find(|v| Some(&v.version) == locked.as_ref())
            .or_else(|| {
                self.versions
                    .iter()
                    .filter(meets)
                    .max_by_key(|v| &v.version)
            })
    }

    /// The cache variables `version` is built with: the recipe's, then the
    /// version's over them.
    pub fn options_for(
        &self,
        version: &RecipeVersion,
        features: &BTreeSet<String>,
    ) -> BTreeMap<String, String> {
        let mut options = self.options.clone();
        options.extend(version.options.clone());
        for feature in features {
            if let Some(settings) = self.features.get(feature) {
                options.extend(settings.clone());
            }
        }
        options
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHA: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

    /// The recipe `text` holds, read on Windows, for the tests whose result
    /// does not depend on the OS.
    fn parse(text: &str) -> Result<Recipe, String> {
        super::parse(text, Os::Windows)
    }

    fn recipe(versions: &[&str]) -> Recipe {
        let mut text = String::from(
            "name = \"mini\"\nkind = \"shared\"\nbuild-system = \"cmake\"\nlinks = [\"mini\"]\n\n[options]\nA = \"1\"\nB = \"1\"\n",
        );
        for v in versions {
            text.push_str(&format!(
                "\n[[version]]\nversion = \"{v}\"\nurl = \"https://h/mini-{v}.tar.gz\"\nsha256 = \"{SHA}\"\n"
            ));
        }
        text.push_str("[version.options]\nB = \"2\"\n");
        parse(&text).unwrap()
    }

    /// The bundled index is exactly this crate's `index/`: each file listed,
    /// each read as cuno reads it, named as its file, at the place its name
    /// gives, and found by that name.
    ///
    /// Mutation: leave a file out of `BUNDLED`, or bundle one with a wrong
    /// name, place or digest; this test fails.
    #[test]
    fn the_bundled_index_is_the_index_directory() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("index");
        let mut files = Vec::new();
        for first in std::fs::read_dir(&dir).unwrap() {
            for file in std::fs::read_dir(first.unwrap().path()).unwrap() {
                files.push(file.unwrap().path());
            }
        }
        files.sort();
        let mut bundled: Vec<PathBuf> = BUNDLED
            .iter()
            .map(|(name, _)| path_in(&dir, name))
            .collect();
        bundled.sort();
        assert_eq!(files, bundled, "index/ and BUNDLED differ");
        for (name, text) in BUNDLED {
            let on_disk = std::fs::read_to_string(path_in(&dir, name)).unwrap();
            assert_eq!(text, on_disk, "{name}");
            for host in [Os::Windows, Os::Linux] {
                let recipe = read(None, name, host).unwrap().expect("found by its name");
                assert_eq!(recipe.name, name);
                assert!(
                    recipe.builds() || recipe.system.is_some(),
                    "{name} has no version, no [upstream] and no [system]"
                );
            }
        }
    }

    /// Each bundled recipe that builds finds its releases upstream and
    /// names the one verified on every OS and compiler, which its tag
    /// pattern gives, with the digest checked by hand
    /// (`docs/en/specs/dependencies.md`, "The index and recipes").
    ///
    /// Mutations:
    /// - drop `verified` from any of them
    /// - write a `verified` their tag pattern cannot spell
    /// - change its digest from the one checked by hand
    /// - read four-part tags
    ///
    /// Each makes this test fail.
    #[test]
    fn a_bundled_recipe_names_its_verified_release() {
        for (name, verified, tag, sha256) in [
            (
                "box2d",
                "3.2.0",
                "v3.2.0",
                "ffec747b27a2267016f8d0240d658c82d187fb2271fa0f69fcbe53fbc067180d",
            ),
            (
                "entt",
                "4.0.0",
                "v4.0.0",
                "32a2ff2c72cb047dfd57306006ef238820b70da7c6ce4e7e8a507ac63365212e",
            ),
            (
                "glfw",
                "3.5.1",
                "3.5.1",
                "ea79bc5feffc254c87291980c2d0bce9acebb68c4983b79f961dcd2cb8a611a0",
            ),
            (
                "glm",
                "1.0.3",
                "1.0.3",
                "6775e47231a446fd086d660ecc18bcd076531cfedd912fbd66e576b118607001",
            ),
            (
                "imgui",
                "1.93.1",
                "v1.93.1",
                "ab054563b427b32d3096a1bd975813d355aaabecfeb537f13cfda9d1dedfe2af",
            ),
            (
                "nlohmann_json",
                "3.12.0",
                "v3.12.0",
                "b8cb0ef2dd7f57f18933997c9934bb1fa962594f701cd5a8d3c2c80541559372",
            ),
            (
                "sdl3",
                "3.4.22",
                "release-3.4.22",
                "60311d7eb782ba4db8dcf29c01c25e04071973a464a31dd96016dcdbe3ec9427",
            ),
            (
                "tinygltf",
                "3.1.0",
                "v3.1.0",
                "6e3043d1353d31daa4a06b17606bc9f4c46bf8f047bddffe1a63a6a79446182e",
            ),
            (
                "spdlog",
                "1.17.0",
                "v1.17.0",
                "d8862955c6d74e5846b3f580b1605d2428b11d97a410d86e2fb13e857cd3a744",
            ),
        ] {
            let recipe = read(None, name, Os::Windows).unwrap().unwrap();
            let upstream = recipe.upstream.expect(name);
            let version = semver::Version::parse(verified).unwrap();
            let sha256 = Sha256Digest::parse(sha256).unwrap();
            assert_eq!(
                upstream.verified,
                Some(Verified {
                    version: version.clone(),
                    sha256
                }),
                "{name}"
            );
            assert_eq!(upstream.version_of(tag), Some(version), "{name}");
        }
        // glm's old four-part tags are not versions.
        let glm = read(None, "glm", Os::Windows).unwrap().unwrap();
        assert_eq!(glm.upstream.unwrap().version_of("0.9.9.8"), None);
    }

    /// The bundled stb is header-only from its archive's top, and lists one
    /// commit, versioned by its date as `0.0.<yyyymmdd>`, which as a
    /// requirement means that commit alone (`docs/en/specs/dependencies.md`,
    /// "The index and recipes").
    ///
    /// It links libm on Linux, where a C program does not get it otherwise.
    ///
    /// Mutations:
    /// - version it `2026.11.19`
    /// - change its commit, digest or license
    /// - include another directory
    /// - drop its `[platform.linux]`
    /// - give macOS a `[platform.macos]`
    ///
    /// Each makes this test fail.
    #[test]
    fn the_bundled_stb_is_one_commit_by_its_date() {
        let recipe = read(None, "stb", Os::Windows).unwrap().unwrap();
        assert_eq!(recipe.kind, LibKind::HeaderOnly);
        assert_eq!(recipe.include.as_deref(), Some("."));
        assert_eq!(recipe.license.as_deref(), Some("MIT OR Unlicense"));
        assert!(recipe.links.is_empty());
        let linux = read(None, "stb", Os::Linux).unwrap().unwrap();
        assert_eq!(linux.links, ["m"]);
        let macos = read(None, "stb", Os::Macos).unwrap().unwrap();
        assert!(macos.links.is_empty());
        let [version] = recipe.versions.as_slice() else {
            panic!("{:?}", recipe.versions);
        };
        assert_eq!(version.version, semver::Version::new(0, 0, 20261119));
        assert_eq!(
            version.url,
            "https://github.com/nothings/stb/archive/6b5799bae8a1fe3792691ef4b72ae26434c3e799.tar.gz"
        );
        assert_eq!(
            version.sha256,
            Sha256Digest::parse("87e9ecd2d2e0cb8fa35bf5a93ea6ca3999595ea4f0a4738ed1aac0a34cbd4da9")
        );
        // `cuno add stb` writes the version, which a later commit does not
        // meet.
        let written = semver::VersionReq::parse(&version.version.to_string()).unwrap();
        assert!(written.matches(&version.version));
        assert!(!written.matches(&semver::Version::new(0, 0, 20270101)));
    }

    /// The bundled GLFW links its DLL's import library `glfw3dll` on
    /// Windows and `glfw` on Linux and macOS, as GLFW's CMake names them
    /// (`index/gl/glfw.toml`).
    ///
    /// Mutation: drop its `[platform.windows]`, or name another library;
    /// this test fails.
    #[test]
    fn the_bundled_glfw_links_each_os_s_name() {
        let on = |host| read(None, "glfw", host).unwrap().unwrap().links;
        assert_eq!(on(Os::Windows), ["glfw3dll"]);
        assert_eq!(on(Os::Linux), ["glfw"]);
        assert_eq!(on(Os::Macos), ["glfw"]);
    }

    /// The bundled GoogleTest links `gtest_main` before `gtest`, which it
    /// uses, on every OS: `ld` reads libraries in order
    /// (`index/go/googletest.toml`).
    ///
    /// Mutation: leave the recipe out, drop `gtest_main`, or put it after
    /// `gtest`; this test fails.
    #[test]
    fn the_bundled_googletest_links_its_main_before_itself() {
        for host in [Os::Windows, Os::Linux, Os::Macos] {
            let recipe = read(None, "googletest", host).unwrap().unwrap();
            assert_eq!(recipe.links, ["gtest_main", "gtest"]);
        }
    }

    /// The bundled Catch2 links `Catch2Main` before `Catch2`, which it
    /// uses, on every OS: `ld` reads libraries in order
    /// (`index/ca/catch2.toml`).
    ///
    /// Mutation: leave the recipe out, drop `Catch2Main`, or put it after
    /// `Catch2`; this test fails.
    #[test]
    fn the_bundled_catch2_links_its_main_before_itself() {
        for host in [Os::Windows, Os::Linux, Os::Macos] {
            let recipe = read(None, "catch2", host).unwrap().unwrap();
            assert_eq!(recipe.links, ["Catch2Main", "Catch2"]);
        }
    }

    /// A recipe lives at the first two characters of its name, then the
    /// name (`dependencies.md`, "The index and recipes").
    ///
    /// Mutation: take one character, or drop the `.toml`; this test fails.
    #[test]
    fn a_recipe_is_found_by_the_start_of_its_name() {
        assert_eq!(
            path_in(Path::new("I"), "sdl3"),
            Path::new("I").join("sd").join("sdl3.toml")
        );
    }

    /// The newest version meeting the requirement is chosen, unless the
    /// locked one meets it; a requirement no version meets gives none.
    ///
    /// Mutation: take the first or the oldest, or ignore the locked one;
    /// this test fails.
    #[test]
    fn the_newest_meeting_version_is_chosen_unless_one_is_locked() {
        let r = recipe(&["1.0.0", "1.2.0", "1.1.0", "2.0.0"]);
        let req = |s: &str| semver::VersionReq::parse(s).unwrap();
        let chosen = |s: &str, locked: Option<&str>| {
            r.choose(&[&req(s)], locked).map(|v| v.version.to_string())
        };
        assert_eq!(chosen("1", None).as_deref(), Some("1.2.0"));
        assert_eq!(chosen("1", Some("1.1.0")).as_deref(), Some("1.1.0"));
        assert_eq!(chosen("1", Some("2.0.0")).as_deref(), Some("1.2.0"));
        assert_eq!(chosen("3", None), None);
    }

    /// A version's options override the recipe's.
    ///
    /// Mutation: take the recipe's alone, or let the recipe's win; this
    /// test fails.
    #[test]
    fn a_version_s_options_override_the_recipe_s() {
        let r = recipe(&["1.0.0"]);
        let options = r.options_for(&r.versions[0], &BTreeSet::new());
        assert_eq!(options["A"], "1");
        assert_eq!(options["B"], "2");
    }

    /// A feature's settings are laid over the recipe's and the version's
    /// when it is on, and only then. A feature may not set what cuno sets,
    /// and two features may not set one option to different values, though
    /// they may set it to the same value (`docs/en/specs/dependencies.md`,
    /// "features (conditional features)").
    ///
    /// Mutations:
    /// - lay the features under the version's options
    /// - apply a feature that is off
    /// - accept `CMAKE_*` in a feature
    /// - let two features disagree
    ///
    /// Each makes this test fail.
    #[test]
    fn a_feature_s_settings_are_laid_over_when_it_is_on() {
        let base = "name = \"mini\"\nkind = \"shared\"\nbuild-system = \"cmake\"\nlinks = [\"mini\"]\n\n[options]\nA = \"1\"\n";
        let version = format!(
            "\n[[version]]\nversion = \"1.0.0\"\nurl = \"https://h/m.tar.gz\"\nsha256 = \"{SHA}\"\n[version.options]\nB = \"2\"\n"
        );
        let r = parse(&format!(
            "{base}\n[features.big]\nB = \"3\"\nC = \"on\"\n\n[features.small]\nC = \"on\"\n{version}"
        ))
        .unwrap();
        let on = |names: &[&str]| -> BTreeSet<String> {
            names.iter().map(|n| (*n).to_owned()).collect()
        };
        let off = r.options_for(&r.versions[0], &on(&[]));
        assert_eq!((off["A"].as_str(), off["B"].as_str()), ("1", "2"));
        assert!(!off.contains_key("C"));
        let big = r.options_for(&r.versions[0], &on(&["big"]));
        assert_eq!((big["B"].as_str(), big["C"].as_str()), ("3", "on"));
        let small = r.options_for(&r.versions[0], &on(&["small"]));
        assert_eq!((small["B"].as_str(), small["C"].as_str()), ("2", "on"));

        let owned = parse(&format!(
            "{base}\n[features.x]\ncmake_cxx_flags = \"-O0\"\n{version}"
        ))
        .unwrap_err();
        assert!(
            owned.contains("cmake_cxx_flags") && owned.contains("feature `x`"),
            "{owned}"
        );
        let odds = parse(&format!(
            "{base}\n[features.a]\nC = \"1\"\n\n[features.b]\nC = \"2\"\n{version}"
        ))
        .unwrap_err();
        assert_eq!(
            odds,
            "has features `a` and `b` that set C to different values"
        );
    }

    /// A header-only recipe names the directory of its headers inside the
    /// archive, `.` for its top, and nothing a build would use. Each key a
    /// build would use that it writes, and an `include` leaving the archive,
    /// is refused by name (`docs/en/specs/dependencies.md`, "The index and
    /// recipes").
    ///
    /// Mutations:
    /// - accept a header-only recipe with `build-system`, `links`,
    ///   `options`, `features`, `[system]` or no `include`
    /// - accept an empty, absolute or `..` include
    /// - refuse `.`
    /// - read `include` as `None`
    ///
    /// Each makes this test fail.
    #[test]
    fn a_header_only_recipe_names_its_headers_and_nothing_to_build() {
        const V: &str = "\n[[version]]\nversion = \"1.0.0\"\nurl = \"u\"\nsha256 = \"e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855\"\n";
        let base = "name = \"h\"\nkind = \"header-only\"\ninclude = \"src\"\nlicense = \"MIT\"\n";
        let recipe = parse(&format!("{base}{V}")).unwrap();
        assert_eq!(recipe.kind, LibKind::HeaderOnly);
        assert_eq!(recipe.include.as_deref(), Some("src"));
        assert!(recipe.links.is_empty());
        assert!(parse(&format!("{}{V}", base.replace("\"src\"", "\".\""))).is_ok());
        for (text, says) in [
            (
                format!("{base}build-system = \"cmake\"\n{V}"),
                "is header-only and has build-system",
            ),
            (
                format!("{base}links = [\"h\"]\n{V}"),
                "is header-only and has links",
            ),
            (
                format!("{base}{V}[options]\nX = \"1\"\n"),
                "is header-only and has options",
            ),
            (
                format!("{base}{V}[features.f]\nX = \"1\"\n"),
                "is header-only and has features",
            ),
            (
                format!(
                    "{base}{V}[system]\nenv = \"E\"\ninclude = \"i\"\nlib = \"l\"\nversion = \"directory\"\n"
                ),
                "is header-only and has [system]",
            ),
            (
                format!("{}{V}", base.replace("include = \"src\"\n", "")),
                "names no `include`",
            ),
            (
                format!("{}{V}", base.replace("\"src\"", "\"\"")),
                "not a directory inside the archive",
            ),
            (
                format!("{}{V}", base.replace("\"src\"", "\"../src\"")),
                "not a directory inside the archive",
            ),
            (
                format!("{}{V}", base.replace("\"src\"", "\"/src\"")),
                "not a directory inside the archive",
            ),
        ] {
            let why = parse(&text).unwrap_err();
            assert!(why.contains(says), "{text:?}: {why}");
        }
    }

    /// A recipe of listed sources reads its sources, its include and each
    /// feature's sources, include and dependencies on other recipes, a
    /// requirement or an installed one; its CMake features stay empty
    /// (`docs/en/specs/dependencies.md`, "The index and recipes").
    ///
    /// Mutation: read a feature's sources, include or dependency wrongly,
    /// or read its table as CMake settings; this test fails.
    #[test]
    fn a_listed_recipe_is_read() {
        const V: &str = "\n[[version]]\nversion = \"1.0.0\"\nurl = \"u\"\nsha256 = \"e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855\"\n";
        let recipe = parse(&format!(
            "name = \"l\"\nkind = \"static\"\nbuild-system = \"sources\"\nsources = [\"a.cpp\", \"b/c.c\"]\ninclude = \".\"\n\
             [features.g]\nsources = [\"g.cc\"]\ninclude = \"backends\"\ndependencies = {{ glfw = \"3\", vulkan = {{ version = \"1\", system = true }} }}\n{V}"
        ))
        .unwrap();
        assert!(recipe.features.is_empty());
        assert_eq!(recipe.feature_names(), ["g"]);
        let listed = recipe.listed.expect("listed");
        assert_eq!(listed.sources, ["a.cpp", "b/c.c"]);
        let g = &listed.features["g"];
        assert_eq!(g.sources, ["g.cc"]);
        assert_eq!(g.include.as_deref(), Some("backends"));
        assert_eq!(
            g.dependencies["glfw"],
            ListedDependency {
                version: "3".to_owned(),
                system: false
            }
        );
        assert_eq!(
            g.dependencies["vulkan"],
            ListedDependency {
                version: "1".to_owned(),
                system: true
            }
        );
    }

    /// A recipe of listed sources is a static library of C and C++ sources
    /// inside the archive with an include, linking only an OS's system
    /// libraries; each other thing it writes is refused, and so is a
    /// feature key or dependency it cannot have, sources on a recipe of
    /// another kind, and a CMake feature setting that is not text
    /// (`docs/en/specs/dependencies.md`, "The index and recipes").
    ///
    /// Mutation: drop any of the checks; this test fails.
    #[test]
    fn a_listed_recipe_writes_nothing_it_cannot_have() {
        const V: &str = "\n[[version]]\nversion = \"1.0.0\"\nurl = \"u\"\nsha256 = \"e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855\"\n";
        let base = "name = \"l\"\nkind = \"static\"\nbuild-system = \"sources\"\nsources = [\"a.cpp\"]\ninclude = \".\"\n";
        assert!(parse(&format!("{base}{V}")).is_ok());
        // One library asked for alike by two features, and a source listed
        // by the recipe and a feature alike, are taken once each.
        assert!(
            parse(&format!(
                "{base}{V}[features.f]\nsources = [\"a.cpp\"]\ndependencies = {{ g = \"1\" }}\n[features.h]\ndependencies = {{ g = \"1\" }}\n"
            ))
            .is_ok()
        );
        for (text, says) in [
            (
                format!("{}{V}", base.replace("\"static\"", "\"shared\"")),
                "kind \"shared\"",
            ),
            (format!("{base}links = [\"l\"]\n{V}"), "and links"),
            (format!("{base}{V}[options]\nX = \"1\"\n"), "and options"),
            (
                format!(
                    "{base}{V}[system]\nenv = \"E\"\ninclude = \"i\"\nlib = \"l\"\nversion = \"directory\"\n"
                ),
                "and [system]",
            ),
            (
                format!("{}{V}", base.replace("include = \".\"\n", "")),
                "names no `include`",
            ),
            (
                format!("{}{V}", base.replace("[\"a.cpp\"]", "[]")),
                "lists no sources",
            ),
            (
                format!("{}{V}", base.replace("\"a.cpp\"", "\"../a.cpp\"")),
                "\"../a.cpp\", which is not a C or C++ source inside the archive",
            ),
            (
                format!("{}{V}", base.replace("\"a.cpp\"", "\"a.h\"")),
                "\"a.h\", which is not a C or C++ source",
            ),
            (
                format!("{base}{V}[features.f]\nX = \"1\"\n"),
                "has X, which is not sources, include or dependencies, in feature `f`",
            ),
            (
                format!("{base}{V}[features.f]\nsources = [\"/f.c\"]\n"),
                "\"/f.c\", which is not a C or C++ source inside the archive, in feature `f`",
            ),
            (
                format!("{base}{V}[features.f]\ninclude = \"..\"\n"),
                "not a directory inside the archive, in feature `f`",
            ),
            (
                format!("{base}{V}[features.f]\ndependencies = {{ g = \"not a version\" }}\n"),
                "has the dependency `g`, whose version \"not a version\" is not a requirement",
            ),
            (
                format!(
                    "{base}{V}[features.f]\ndependencies = {{ g = {{ version = \"1\", path = \"x\" }} }}\n"
                ),
                "has the dependency `g`, whose `path` a recipe cannot write",
            ),
            (
                format!(
                    "{base}{V}[features.f]\ndependencies = {{ g = {{ version = \"1\", system = false }} }}\n"
                ),
                "whose `system` is not true",
            ),
            (
                format!("{base}{V}[features.f]\ndependencies = {{ g = {{ system = true }} }}\n"),
                "has the dependency `g`, which has no version",
            ),
            (
                format!("{base}{V}[features.f]\ndependencies = {{ g = 1 }}\n"),
                "which is neither a version nor a table",
            ),
            (
                format!(
                    "{}{V}",
                    base.replace("\"sources\"\n", "\"cmake\"\nlinks = [\"l\"]\n")
                        .replace("include = \".\"\n", "")
                ),
                "has sources, though CMake builds it",
            ),
            (
                format!("{base}{V}[features.f]\nsources = \"x.c\"\n"),
                "has sources that are not a list, in feature `f`",
            ),
            (
                format!("{base}{V}[features.f]\ninclude = [\"a\"]\n"),
                "has an include that is not text, in feature `f`",
            ),
            (
                format!("{base}{V}[features.f]\ndependencies = \"x\"\n"),
                "has dependencies that are not a table, in feature `f`",
            ),
            (
                format!(
                    "{base}{V}[features.f]\ndependencies = {{ g = \"1\" }}\n[features.h]\ndependencies = {{ g = \"2\" }}\n"
                ),
                "has features `f` and `h` that ask for `g` differently",
            ),
            (
                format!("{base}{V}[features.f]\nsources = [\"A.CPP\"]\n"),
                "lists \"a.cpp\" and \"A.CPP\", which differ only in case",
            ),
            (
                format!("{}{V}", base.replace("\"a.cpp\"", r#""b\\c.c""#)),
                "which is not a C or C++ source inside the archive",
            ),
            (
                format!("{}{V}", base.replace("\"sources\"\n", "\"meson\"\n")),
                "has build-system \"meson\", which is not one cuno builds with (cmake, sources)",
            ),
            (
                format!(
                    "name = \"h\"\nkind = \"header-only\"\ninclude = \".\"\nsources = [\"a.c\"]\n{V}"
                ),
                "is header-only and has sources",
            ),
            (
                format!(
                    "name = \"c\"\nkind = \"static\"\nbuild-system = \"cmake\"\nlinks = [\"c\"]\n{V}[features.f]\nX = 1\n"
                ),
                "sets X to a value that is not text, in feature `f`",
            ),
        ] {
            let why = parse(&text).unwrap_err();
            assert!(why.contains(says), "{text:?}: {why}");
        }
    }

    /// `defines`, each a C identifier with or without a value, are read only
    /// on a recipe of listed sources. A recipe CMake builds, or a header-only
    /// one, is refused for writing them. Also refused are a name that is not
    /// an identifier, a value with a control character, the library's
    /// `<NAME>_API`, and one name given two values; a name written twice with
    /// the same value is accepted (`docs/en/specs/dependencies.md`, "The
    /// index and recipes").
    ///
    /// Mutation: accept `defines` on another recipe, drop them while
    /// reading, or skip any of the checks; this test fails.
    #[test]
    fn defines_are_read_only_on_a_listed_recipe() {
        const V: &str = "\n[[version]]\nversion = \"1.0.0\"\nurl = \"u\"\nsha256 = \"e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855\"\n";
        let base = "name = \"l\"\nkind = \"static\"\nbuild-system = \"sources\"\nsources = [\"a.c\"]\ninclude = \".\"\n";
        let recipe = parse(&format!("{base}defines = [\"A\", \"_B=1\", \"A\"]\n{V}")).unwrap();
        assert_eq!(recipe.listed.unwrap().defines, ["A", "_B=1", "A"]);
        for (text, says) in [
            (
                format!("{base}defines = [\"1A\"]\n{V}"),
                "defines \"1A\", whose name is not a C identifier",
            ),
            (
                format!("{base}defines = [\"=1\"]\n{V}"),
                "whose name is not a C identifier",
            ),
            (
                format!("{base}defines = [\"A=x\\nb\"]\n{V}"),
                "whose value holds a control character",
            ),
            (
                format!("{base}defines = [\"L_API=1\"]\n{V}"),
                "defines L_API, which cuno defines for every library",
            ),
            (
                format!("{base}defines = [\"A=1\", \"A=2\"]\n{V}"),
                "defines A twice, as \"A=1\" and \"A=2\"",
            ),
            (
                format!(
                    "name = \"c\"\nkind = \"static\"\nbuild-system = \"cmake\"\nlinks = [\"c\"]\ndefines = [\"A\"]\n{V}"
                ),
                "has defines, though CMake builds it",
            ),
            (
                format!(
                    "name = \"h\"\nkind = \"header-only\"\ninclude = \".\"\ndefines = [\"A\"]\n{V}"
                ),
                "is header-only and has defines",
            ),
        ] {
            let why = parse(&text).unwrap_err();
            assert!(why.contains(says), "{text:?}: {why}");
        }
    }

    /// A recipe's `[platform.<OS>]` links in place of `links` on that OS
    /// and nowhere else, each OS reading its own; an OS no table names
    /// takes `links`. It does not reach `[system]`, whose OS tables are its
    /// own. An OS cuno does not build on, a table with an empty, missing or
    /// mistyped `links` or another key, or one on a header-only recipe is
    /// refused (`docs/en/specs/dependencies.md`, "The index and recipes").
    ///
    /// Mutations:
    /// - ignore the table
    /// - take one OS's table for another's, or on every OS
    /// - give it to `[system]`
    /// - accept another OS's name, an empty `links` or another key
    /// - ignore it on a header-only recipe
    /// - skip the OS-name or empty-`links` check for a header-only recipe
    ///
    /// Each makes this test fail.
    #[test]
    fn a_platform_table_links_on_its_os_and_is_checked() {
        const V: &str = "\n[[version]]\nversion = \"1.0.0\"\nurl = \"u\"\nsha256 = \"e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855\"\n";
        let text = format!(
            "name = \"g\"\nkind = \"shared\"\nbuild-system = \"cmake\"\nlinks = [\"g\"]\n{V}\n[platform.windows]\nlinks = [\"g3dll\"]\n\n[platform.linux]\nlinks = [\"g-linux\"]\n\n[platform.macos]\nlinks = [\"g-macos\"]\n"
        );
        let on = |host| super::parse(&text, host).unwrap().links;
        assert_eq!(on(Os::Windows), ["g3dll"]);
        assert_eq!(on(Os::Linux), ["g-linux"]);
        assert_eq!(on(Os::Macos), ["g-macos"]);
        assert_eq!(on(Os::Android), ["g"]);
        // `[system]` keeps the recipe's own `links`.
        let installed = format!(
            "{text}\n[system]\nenv = \"E\"\ninclude = \"i\"\nlib = \"l\"\nversion = \"directory\"\n"
        );
        let system = super::parse(&installed, Os::Windows)
            .unwrap()
            .system
            .unwrap();
        assert_eq!(system.links, ["g"]);
        let windows_only = |table: &str| {
            format!(
                "name = \"g\"\nkind = \"shared\"\nbuild-system = \"cmake\"\nlinks = [\"g\"]\n{V}\n[platform.windows]\n{table}"
            )
        };
        for (bad, says) in [
            (
                windows_only("links = [\"g3dll\"]\n")
                    .replace("platform.windows", "platform.freebsd"),
                "[platform.freebsd], which is not an OS cuno builds on",
            ),
            // An OS `Cuno.toml` names that cuno cannot build for yet.
            (
                windows_only("links = [\"g3dll\"]\n")
                    .replace("platform.windows", "platform.android"),
                "[platform.android], which is not an OS cuno builds on",
            ),
            (
                windows_only("links = []\n"),
                "names no library in [platform.windows]",
            ),
            (windows_only(""), "is not a recipe"),
            (windows_only("links = \"g3dll\"\n"), "is not a recipe"),
            (
                windows_only("links = [\"g\"]\noptions = 1\n"),
                "is not a recipe",
            ),
            (
                format!(
                    "name = \"g\"\nkind = \"header-only\"\ninclude = \".\"\n{V}\n[platform.freebsd]\nlinks = [\"m\"]\n"
                ),
                "[platform.freebsd], which is not an OS cuno builds on",
            ),
            (
                format!(
                    "name = \"g\"\nkind = \"header-only\"\ninclude = \".\"\n{V}\n[platform.linux]\nlinks = []\n"
                ),
                "names no library in [platform.linux]",
            ),
        ] {
            let why = super::parse(&bad, Os::Windows).unwrap_err();
            assert!(why.contains(says), "{bad:?}: {why}");
        }
        // A header-only recipe links the system libraries an OS needs,
        // there only.
        let header_only = format!(
            "name = \"g\"\nkind = \"header-only\"\ninclude = \".\"\n{V}\n[platform.linux]\nlinks = [\"m\"]\n"
        );
        let on = |host| super::parse(&header_only, host).unwrap().links;
        assert_eq!(on(Os::Linux), ["m"]);
        assert!(on(Os::Windows).is_empty());
        assert!(on(Os::Macos).is_empty());
    }

    /// An `[upstream]` recipe has no versions written; its tag pattern
    /// reads upstream's tags, two parts as `x.y.0`, only digits as numbers
    /// and only with the pattern's text on both sides, and fills the URL
    /// with the tag as upstream wrote it (`docs/en/specs/dependencies.md`,
    /// "The index and recipes").
    ///
    /// Mutations:
    /// - read `3.4` as nothing
    /// - accept a sign in a two-part version
    /// - ignore the text after `{version}`
    /// - fill `{tag}` with the version
    /// - keep the second tag naming one version
    /// - give the verified release no digest
    ///
    /// Each makes this test fail.
    #[test]
    fn an_upstream_reads_its_tags() {
        let recipe = format!(
            "name = \"g\"\nkind = \"shared\"\nbuild-system = \"cmake\"\nlinks = [\"g\"]\n\n\
             [upstream]\ngit = \"https://h/g\"\ntag-pattern = \"v{{version}}\"\n\
             url-pattern = \"https://h/g/{{tag}}/g-{{version}}.zip\"\nverified = \"3.5.1\"\n\
             verified-sha256 = \"{SHA}\"\n",
        );
        let recipe = parse(&recipe).unwrap();
        assert!(recipe.versions.is_empty() && recipe.builds());
        let upstream = recipe.upstream.unwrap();
        let digest = Sha256Digest::parse(SHA).unwrap();
        assert_eq!(
            upstream.verified,
            Some(Verified {
                version: semver::Version::new(3, 5, 1),
                sha256: digest.clone()
            })
        );
        let tags: Vec<String> = [
            "v3.4",
            "v3.4.0",
            "v3.5.1",
            "v3.6.0-rc.1",
            "v3.+7",
            "3.7.0",
            "vX",
            "latest",
        ]
        .map(str::to_owned)
        .to_vec();
        let versions: Vec<(String, String)> = (upstream.versions(&tags).into_iter())
            .map(|v| {
                // Only the verified release's digest is known before a fetch.
                let known = (v.version == semver::Version::new(3, 5, 1)).then(|| digest.clone());
                assert_eq!(v.sha256, known, "{}", v.version);
                (v.version.to_string(), v.url)
            })
            .collect();
        assert_eq!(
            versions,
            [
                ("3.4.0", "https://h/g/v3.4/g-3.4.0.zip"),
                ("3.5.1", "https://h/g/v3.5.1/g-3.5.1.zip"),
                ("3.6.0-rc.1", "https://h/g/v3.6.0-rc.1/g-3.6.0-rc.1.zip"),
            ]
            .map(|(v, u)| (v.to_owned(), u.to_owned()))
        );
        // Text after `{version}` must be there too.
        let stable = Upstream {
            tag_pattern: "v{version}-stable".to_owned(),
            ..upstream.clone()
        };
        assert_eq!(
            stable.version_of("v3.5.1-stable"),
            Some(semver::Version::new(3, 5, 1))
        );
        assert_eq!(stable.version_of("v3.5.1"), None);
        // A prerelease is chosen only when named.
        let mut recipe = recipe_with(&upstream, &tags);
        let star = semver::VersionReq::STAR;
        assert_eq!(
            recipe.choose(&[&star], None).unwrap().version.to_string(),
            "3.5.1"
        );
        recipe.versions.retain(|v| v.version.minor == 4);
        assert_eq!(
            recipe.choose(&[&star], None).unwrap().version.to_string(),
            "3.4.0"
        );
    }

    /// A recipe whose versions are those `tags` name through `upstream`.
    fn recipe_with(upstream: &Upstream, tags: &[String]) -> Recipe {
        Recipe {
            versions: upstream.versions(tags),
            ..recipe(&["0.0.1"])
        }
    }

    /// An `[upstream]` beside `[[version]]`, a `git` git would read as an
    /// option or that is empty, a tag pattern without one `{version}`, a
    /// URL pattern with neither placeholder, a `verified` that is not a
    /// version, and `verified` or `verified-sha256` alone are refused.
    ///
    /// Mutation: drop any one of the checks in `upstream_of` or `parse`;
    /// this test fails.
    #[test]
    fn an_upstream_that_cannot_be_read_is_refused() {
        const V: &str = "\n[[version]]\nversion = \"1.0.0\"\nurl = \"u\"\nsha256 = \"e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855\"\n";
        let base = "name = \"m\"\nkind = \"static\"\nbuild-system = \"cmake\"\nlinks = [\"m\"]\n";
        let upstream = |git: &str, tag: &str, url: &str, verified: &str| {
            format!(
                "{base}\n[upstream]\ngit = \"{git}\"\ntag-pattern = \"{tag}\"\nurl-pattern = \"{url}\"\n{verified}"
            )
        };
        let plain = |tag: &str, url: &str, verified: &str| upstream("g", tag, url, verified);
        assert!(parse(&plain("v{version}", "u/{tag}", "")).is_ok());
        for (text, says) in [
            (
                format!("{}{V}", plain("v{version}", "u/{tag}", "")),
                "has both [upstream] and [[version]]",
            ),
            (
                upstream("--upload-pack=x", "v{version}", "u/{tag}", ""),
                "has [upstream] git \"--upload-pack=x\", which is not a repository",
            ),
            (
                upstream("", "v{version}", "u/{tag}", ""),
                "has [upstream] git \"\", which is not a repository",
            ),
            (plain("v", "u/{tag}", ""), "does not hold {version} once"),
            (
                plain("{version}-{version}", "u/{tag}", ""),
                "does not hold {version} once",
            ),
            (
                plain("v{version}", "u", ""),
                "holds neither {tag} nor {version}",
            ),
            (
                plain(
                    "v{version}",
                    "u/{version}",
                    &format!("verified = \"3\"\nverified-sha256 = \"{SHA}\"\n"),
                ),
                "has [upstream] verified \"3\"",
            ),
            (
                plain("v{version}", "u/{version}", "verified = \"3.0.0\"\n"),
                "has only one of [upstream] verified and verified-sha256",
            ),
            (
                plain(
                    "v{version}",
                    "u/{version}",
                    &format!("verified-sha256 = \"{SHA}\"\n"),
                ),
                "has only one of [upstream] verified and verified-sha256",
            ),
        ] {
            let why = parse(&text).unwrap_err();
            assert!(why.contains(says), "{text:?}: {why}");
        }
    }

    /// A key the recipe format lacks, another build system or kind, and a
    /// bad digest are refused, each with an error saying what is wrong.
    ///
    /// Mutations:
    /// - accept unknown keys (in a version too)
    /// - accept another build system, or none
    /// - accept an unknown kind
    /// - accept `include` on a recipe that builds
    /// - accept no `links`
    /// - accept a version twice
    /// - accept an option cuno sets, in any case or under a version
    ///
    /// Each makes this test fail.
    #[test]
    fn what_a_recipe_cannot_hold_is_refused() {
        const V: &str = "\n[[version]]\nversion = \"1.0.0\"\nurl = \"u\"\nsha256 = \"e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855\"\n";
        let base = "name = \"m\"\nkind = \"static\"\nbuild-system = \"cmake\"\nlinks = [\"m\"]\n";
        assert!(parse(&format!("{base}{V}")).is_ok());
        // Neither built nor found.
        assert_eq!(
            parse(base).unwrap_err(),
            "has no [upstream], no [[version]] and no [system]"
        );
        // The one CMake setting a recipe may give.
        assert!(
            parse(&format!(
                "{base}[options]\nCMAKE_POLICY_VERSION_MINIMUM = \"3.5\"\n{V}"
            ))
            .is_ok()
        );
        for (text, says) in [
            (format!("{base}flavor = 1\n"), "is not a recipe"),
            (base.replace("cmake", "meson"), "build-system"),
            (base.replace("static", "plugin"), "kind"),
            (
                base.replace("build-system = \"cmake\"\n", ""),
                "names no build-system",
            ),
            (
                format!("{base}include = \"src\"\n{V}"),
                "only a header-only recipe",
            ),
            (
                format!("{base}[[version]]\nversion = \"1.0.0\"\nurl = \"u\"\nsha256 = \"x\"\n"),
                "SHA-256",
            ),
            (base.replace("links = [\"m\"]\n", ""), "names no library"),
            (
                base.replace("links = [\"m\"]", "links = []"),
                "names no library",
            ),
            (format!("{base}{V}{V}"), "more than once"),
            (format!("{base}{V}flavor = 1\n"), "is not a recipe"),
            (
                format!("{base}[options]\nCMAKE_BUILD_TYPE = \"Debug\"\n"),
                "CMAKE_BUILD_TYPE",
            ),
            (
                format!("{base}[options]\ncmake_toolchain_file = \"t\"\n"),
                "cmake_toolchain_file",
            ),
            (
                format!("{base}[options]\nCUNO_COMPILER_VERSION = \"1\"\n"),
                "CUNO_COMPILER_VERSION",
            ),
            (
                format!("{base}{V}[version.options]\nCMAKE_C_COMPILER = \"cc\"\n"),
                "CMAKE_C_COMPILER",
            ),
        ] {
            let why = parse(&text).unwrap_err();
            assert!(why.contains(says), "{text:?}: {why}");
        }
    }

    /// A recipe's `[system]` names a variable and directories inside the
    /// installation, and reads its version from the directory; one with
    /// `[system]` needs no version, one with neither is refused
    /// (`docs/en/specs/dependencies.md`, "System libraries (Vulkan SDK,
    /// etc.)").
    ///
    /// Mutation: accept an empty `env`, an empty, absolute or `..`
    /// directory, or another way of reading the version; this test fails.
    #[test]
    fn a_recipe_s_system_names_directories_inside_the_installation() {
        let recipe = |env: &str, include: &str, lib: &str, version: &str| {
            parse(&format!(
                "name = \"v\"\nkind = \"shared\"\nbuild-system = \"cmake\"\nlinks = [\"v\"]\n\n\
                 [system]\nenv = \"{env}\"\ninclude = \"{include}\"\nlib = \"{lib}\"\nversion = \"{version}\"\n"
            ))
        };
        let ok = recipe("SDK", "Include", "Lib/x64", "directory").unwrap();
        assert_eq!(
            ok.system,
            Some(System {
                env: "SDK".to_owned(),
                include: "Include".to_owned(),
                lib: "Lib/x64".to_owned(),
                version: VersionFrom::Directory,
                links: vec!["v".to_owned()],
            })
        );
        assert!(ok.versions.is_empty());
        assert_eq!(
            recipe("", "Include", "Lib", "directory").unwrap_err(),
            "has an empty [system] env"
        );
        let mut outside = vec![("", "Lib"), ("../Include", "Lib"), ("Include", "/Lib")];
        // A drive is a root on Windows alone.
        if cfg!(windows) {
            outside.push(("Include", "C:/Lib"));
        }
        for (include, lib) in outside {
            let why = recipe("SDK", include, lib, "directory").unwrap_err();
            assert!(
                why.contains("which is not a directory inside the installation"),
                "{include} {lib}: {why}"
            );
        }
        assert!(
            recipe("SDK", "Include", "Lib", "registry")
                .unwrap_err()
                .contains("not one cuno reads (directory, header)")
        );
    }

    const SYSTEM_BASE: &str = "name = \"v\"\nkind = \"shared\"\nbuild-system = \"cmake\"\nlinks = [\"v-1\"]\n\n\
         [system]\nenv = \"SDK\"\ninclude = \"Include\"\nlib = \"Lib\"\nversion = \"directory\"\n";

    /// On Linux a recipe's `[system.linux]` replaces what it writes of
    /// `[system]`, `links` included, and keeps the rest. On Windows it is
    /// not read and `[system.windows]` is; on macOS `[system.macos]` is
    /// read. An OS no table names takes `[system]`
    /// (`docs/en/specs/dependencies.md`, "System libraries
    /// (Vulkan SDK, etc.)").
    ///
    /// Mutation: ignore the OS table (take `[system]` for every OS), take
    /// `[system.linux]` on Windows, or leave `[system.macos]` unread; this
    /// test fails.
    #[test]
    fn a_system_os_table_is_read_over_system_on_its_os() {
        let text = format!(
            "{SYSTEM_BASE}\n[system.linux]\ninclude = \"include\"\nlib = \"lib\"\nlinks = [\"v\"]\n\
             version = \"header\"\nversion-header = \"v/v.h\"\nversion-macro = \"V_VERSION\"\n\n\
             [system.windows]\nlib = \"Lib/x64\"\n\n[system.macos]\nlib = \"lib/mac\"\n"
        );
        let on = |host| super::parse(&text, host).unwrap().system.unwrap();
        assert_eq!(
            on(Os::Linux),
            System {
                env: "SDK".to_owned(),
                include: "include".to_owned(),
                lib: "lib".to_owned(),
                version: VersionFrom::Header {
                    header: "v/v.h".to_owned(),
                    name: "V_VERSION".to_owned(),
                },
                links: vec!["v".to_owned()],
            }
        );
        assert_eq!(
            on(Os::Windows),
            System {
                env: "SDK".to_owned(),
                include: "Include".to_owned(),
                lib: "Lib/x64".to_owned(),
                version: VersionFrom::Directory,
                links: vec!["v-1".to_owned()],
            }
        );
        assert_eq!(on(Os::Macos).lib, "lib/mac");
        assert_eq!(on(Os::Android).lib, "Lib");
        // Without its own table, an OS takes [system].
        let plain = super::parse(SYSTEM_BASE, Os::Linux)
            .unwrap()
            .system
            .unwrap();
        assert_eq!(
            (plain.include.as_str(), plain.links),
            ("Include", vec!["v-1".to_owned()])
        );
    }

    /// `version = "header"` needs `version-header`, a path inside the
    /// header directory, and `version-macro`, a C identifier; an OS table
    /// is checked for every OS, and may not empty `links`.
    ///
    /// Mutations:
    /// - accept a `header` without `version-macro`
    /// - accept a `header` without `version-header`
    /// - accept an absolute or `..` header
    /// - accept a macro that is not an identifier
    /// - check only that OS's table
    ///
    /// Each makes this test fail.
    #[test]
    fn a_header_version_names_its_header_and_macro() {
        let with = |table: &str| super::parse(&format!("{SYSTEM_BASE}{table}"), Os::Windows);
        let header = "[system.linux]\nversion = \"header\"\n";
        assert!(
            with(&format!(
                "{header}version-header = \"v/v.h\"\nversion-macro = \"_V2\"\n"
            ))
            .is_ok()
        );
        for (table, says) in [
            (
                format!("{header}version-header = \"v/v.h\"\n"),
                "has [system.linux] version \"header\" and no version-macro",
            ),
            (
                format!("{header}version-macro = \"V\"\n"),
                "has [system.linux] version \"header\" and no version-header",
            ),
            (
                format!("{header}version-header = \"../v.h\"\nversion-macro = \"V\"\n"),
                "has [system.linux] version-header \"../v.h\", which is not a file inside the header directory",
            ),
            (
                format!("{header}version-header = \"/v.h\"\nversion-macro = \"V\"\n"),
                "has [system.linux] version-header \"/v.h\", which is not a file inside the header directory",
            ),
            (
                format!("{header}version-header = \"v.h\"\nversion-macro = \"1V\"\n"),
                "has [system.linux] version-macro \"1V\", which is not a C identifier",
            ),
            (
                format!("{header}version-header = \"v.h\"\nversion-macro = \"V-X\"\n"),
                "has [system.linux] version-macro \"V-X\", which is not a C identifier",
            ),
            (
                "[system.linux]\nlinks = []\n".to_owned(),
                "names no library in [system.linux] links",
            ),
            ("[system.linux]\nflavor = 1\n".to_owned(), "is not a recipe"),
        ] {
            let why = with(&table).unwrap_err();
            assert!(why.contains(says), "{table:?}: {why}");
        }
        // In [system] itself, the same.
        let base = SYSTEM_BASE.replace("\"directory\"", "\"header\"\nversion-header = \"v.h\"");
        assert_eq!(
            super::parse(&base, Os::Linux).unwrap_err(),
            "has [system] version \"header\" and no version-macro"
        );
    }

    /// An OS table that overrides only `include` keeps `[system]`'s way of
    /// reading the version, `version-header` and `version-macro` included.
    ///
    /// Mutation: lay `version-header` or `version-macro` over from the OS
    /// table alone; this test fails.
    #[test]
    fn an_os_table_keeps_system_s_version_header_and_macro() {
        let text = SYSTEM_BASE.replace(
            "\"directory\"",
            "\"header\"
version-header = \"v/v.h\"
version-macro = \"V_VERSION\"",
        ) + "
[system.linux]
include = \"include\"
";
        let system = super::parse(&text, Os::Linux).unwrap().system.unwrap();
        assert_eq!(
            (system.include.as_str(), system.version),
            (
                "include",
                VersionFrom::Header {
                    header: "v/v.h".to_owned(),
                    name: "V_VERSION".to_owned(),
                }
            )
        );
    }

    /// A wrong `[system.windows]` is refused whichever OS it is read for, so
    /// the index's maintainer sees it on Linux too.
    ///
    /// Mutation: check only that OS's table; this test fails.
    #[test]
    fn a_wrong_windows_table_is_refused_on_every_host() {
        let text = format!(
            "{SYSTEM_BASE}
[system.windows]
lib = \"../Lib\"
"
        );
        for host in [Os::Windows, Os::Linux, Os::Macos] {
            assert_eq!(
                super::parse(&text, host).unwrap_err(),
                "has [system.windows] lib \"../Lib\", which is not a directory inside the installation",
                "{host:?}"
            );
        }
    }

    /// The bundled Vulkan recipe is the SDK's on Windows and macOS and the
    /// distribution's on Linux: its loader's name on each, and on Linux and
    /// macOS the version from `vulkan_core.h`'s `VK_HEADER_VERSION_COMPLETE`
    /// (`docs/en/specs/dependencies.md`, "System libraries (Vulkan SDK,
    /// etc.)").
    ///
    /// Mutation: drop or change a key of `index/vu/vulkan.toml`'s
    /// `[system.linux]`, `[system.macos]` or `[system]`; this test fails.
    #[test]
    fn the_bundled_vulkan_is_found_on_each_host() {
        let on = |host| read(None, "vulkan", host).unwrap().unwrap().system.unwrap();
        assert_eq!(
            on(Os::Linux),
            System {
                env: "VULKAN_SDK".to_owned(),
                include: "include".to_owned(),
                lib: "lib".to_owned(),
                version: VersionFrom::Header {
                    header: "vulkan/vulkan_core.h".to_owned(),
                    name: "VK_HEADER_VERSION_COMPLETE".to_owned(),
                },
                links: vec!["vulkan".to_owned()],
            }
        );
        assert_eq!(on(Os::Macos), on(Os::Linux));
        assert_eq!(
            on(Os::Windows),
            System {
                env: "VULKAN_SDK".to_owned(),
                include: "Include".to_owned(),
                lib: "Lib".to_owned(),
                version: VersionFrom::Directory,
                links: vec!["vulkan-1".to_owned()],
            }
        );
    }
}
