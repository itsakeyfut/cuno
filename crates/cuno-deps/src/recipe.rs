//! A recipe of the recipe index: one file per library, how to build it once
//! and each version's upstream archive (`docs/en/specs/dependencies.md`,
//! "The index and recipes"). Its reader is the index's maintainer, so a key
//! this cuno does not know is an error rather than a warning.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use cuno_fetch::Sha256Digest;
use cuno_manifest::LibKind;
use serde::Deserialize;

/// A library's recipe.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recipe {
    /// The library's name, as `Cuno.toml` names it.
    pub name: String,
    /// What it builds: `static` or `shared`.
    pub kind: LibKind,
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
    /// (`docs/en/specs/dependencies.md`, "features (conditional features)").
    pub features: BTreeMap<String, BTreeMap<String, String>>,
    /// Its versions, as written.
    pub versions: Vec<RecipeVersion>,
}

/// Where a recipe's library is installed, and what of it is used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct System {
    /// The environment variable naming the installation.
    pub env: String,
    /// The header directory, relative to the installation.
    pub include: String,
    /// The library directory, relative to the installation.
    pub lib: String,
}

/// One version of a recipe.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecipeVersion {
    /// The version.
    pub version: semver::Version,
    /// The upstream archive.
    pub url: String,
    /// The archive's SHA-256.
    pub sha256: Sha256Digest,
    /// Cache variables this version sets over the recipe's.
    pub options: BTreeMap<String, String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
struct RawRecipe {
    name: String,
    kind: String,
    build_system: String,
    #[serde(default)]
    links: Vec<String>,
    #[serde(default)]
    options: BTreeMap<String, String>,
    #[serde(default)]
    features: BTreeMap<String, BTreeMap<String, String>>,
    system: Option<RawSystem>,
    license: Option<String>,
    #[serde(default)]
    version: Vec<RawVersion>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawSystem {
    env: String,
    include: String,
    lib: String,
    version: String,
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
/// Every other `CMAKE_*`, and cuno's `CUNO_*`, is what cuno sets for the
/// package's compiler and runtime, or would change them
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
const BUNDLED: [(&str, &str); 2] = [
    ("sdl3", include_str!("../index/sd/sdl3.toml")),
    ("vulkan", include_str!("../index/vu/vulkan.toml")),
];

/// The recipe for `name` in the index at `index`, the bundled one when
/// `None`; `Ok(None)` when it has none, or why the recipe cannot be read.
pub fn read(index: Option<&Path>, name: &str) -> Result<Option<Recipe>, String> {
    let Some(index) = index else {
        let Some((_, text)) = BUNDLED.iter().find(|(n, _)| *n == name) else {
            return Ok(None);
        };
        return parse(text)
            .map(Some)
            .map_err(|why| format!("cuno's recipe for `{name}` {why}"));
    };
    let file = path_in(index, name);
    let text = match std::fs::read_to_string(&file) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("cannot read {}: {e}", file.display())),
    };
    parse(&text)
        .map(Some)
        .map_err(|why| format!("{} {why}", file.display()))
}

/// The recipe `text` holds, or what is wrong with it, said after its file.
fn parse(text: &str) -> Result<Recipe, String> {
    let raw: RawRecipe =
        toml::from_str(text).map_err(|e| format!("is not a recipe: {}", e.message()))?;
    // Only what a recipe has needed so far: a library CMake builds.
    if raw.build_system != "cmake" {
        return Err(format!(
            "has build-system \"{}\", which is not one cuno builds with (cmake)",
            raw.build_system
        ));
    }
    let kind = match raw.kind.as_str() {
        "static" => LibKind::Static,
        "shared" => LibKind::Shared,
        other => {
            return Err(format!(
                "has kind \"{other}\", which is not one a recipe builds (static, shared)"
            ));
        }
    };
    if raw.links.is_empty() {
        return Err("names no library in `links`".to_owned());
    }
    let mut versions: Vec<RecipeVersion> = Vec::new();
    for v in raw.version {
        let version = semver::Version::parse(&v.version)
            .map_err(|e| format!("has version \"{}\", which is not a version: {e}", v.version))?;
        let sha256 = Sha256Digest::parse(&v.sha256)
            .ok_or_else(|| format!("has a sha256 for {version} that is not a SHA-256"))?;
        // Two would let one build choose one and the next the other.
        if versions.iter().any(|known| known.version == version) {
            return Err(format!("has version {version} more than once"));
        }
        if let Some(why) = v.options.keys().find_map(|k| refused_option(k)) {
            return Err(why);
        }
        versions.push(RecipeVersion {
            version,
            url: v.url,
            sha256,
            options: v.options,
        });
    }
    if let Some(why) = raw.options.keys().find_map(|k| refused_option(k)) {
        return Err(why);
    }
    for (feature, settings) in &raw.features {
        if let Some(why) = settings.keys().find_map(|k| refused_option(k)) {
            return Err(format!("{why}, in feature `{feature}`"));
        }
    }
    // With both on, the value would not be decided.
    for (a, settings) in &raw.features {
        for (b, others) in raw
            .features
            .range::<String, _>((std::ops::Bound::Excluded(a), std::ops::Bound::Unbounded))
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
        Some(system) => {
            // The one way of reading a version there is so far.
            if system.version != "directory" {
                return Err(format!(
                    "has [system] version \"{}\", which is not one cuno reads (directory)",
                    system.version
                ));
            }
            if system.env.is_empty() {
                return Err("has an empty [system] env".to_owned());
            }
            for (key, dir) in [("include", &system.include), ("lib", &system.lib)] {
                let path = Path::new(dir);
                let inside = !dir.is_empty()
                    && path.is_relative()
                    && !path.has_root()
                    && path
                        .components()
                        .all(|c| matches!(c, std::path::Component::Normal(_)));
                if !inside {
                    return Err(format!(
                        "has [system] {key} \"{dir}\", which is not a directory inside the installation"
                    ));
                }
            }
            Some(System {
                env: system.env,
                include: system.include,
                lib: system.lib,
            })
        }
    };
    // Neither built nor found.
    if versions.is_empty() && system.is_none() {
        return Err("has no [[version]] and no [system]".to_owned());
    }
    Ok(Recipe {
        name: raw.name,
        kind,
        links: raw.links,
        options: raw.options,
        license: raw.license,
        system,
        features: raw.features,
        versions,
    })
}

impl Recipe {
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
            let recipe = read(None, name).unwrap().expect("found by its name");
            assert_eq!(recipe.name, name);
            assert!(
                !recipe.versions.is_empty() || recipe.system.is_some(),
                "{name} has no version and no [system]"
            );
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
    /// locked one meets it; one that meets none gives none.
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
    /// when it is on, and only then; one may not set what cuno sets, and two
    /// may not set one option to different values, though to the same one
    /// they may (`docs/en/specs/dependencies.md`, "features (conditional features)").
    ///
    /// Mutation: lay the features under the version's options, apply one
    /// that is off, accept `CMAKE_*` in a feature, or let two features
    /// disagree; this test fails.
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

    /// A key the recipe format lacks, another build system or kind, and a
    /// bad digest are refused, each saying what.
    ///
    /// Mutation: accept unknown keys (in a version too), another build
    /// system, a header-only kind, no `links`, a version twice, or an option
    /// cuno sets, in any case or under a version; this test fails.
    #[test]
    fn what_a_recipe_cannot_hold_is_refused() {
        const V: &str = "\n[[version]]\nversion = \"1.0.0\"\nurl = \"u\"\nsha256 = \"e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855\"\n";
        let base = "name = \"m\"\nkind = \"static\"\nbuild-system = \"cmake\"\nlinks = [\"m\"]\n";
        assert!(parse(&format!("{base}{V}")).is_ok());
        // Neither built nor found.
        assert_eq!(
            parse(base).unwrap_err(),
            "has no [[version]] and no [system]"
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
            (base.replace("static", "header-only"), "kind"),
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
    // Written for Windows (its paths, names or programs); runs on
    // Linux once #614 rewrites it.
    #[cfg(windows)]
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
            })
        );
        assert!(ok.versions.is_empty());
        assert_eq!(
            recipe("", "Include", "Lib", "directory").unwrap_err(),
            "has an empty [system] env"
        );
        for (include, lib) in [
            ("", "Lib"),
            ("Include", "C:/Lib"),
            ("../Include", "Lib"),
            ("Include", "/Lib"),
        ] {
            let why = recipe("SDK", include, lib, "directory").unwrap_err();
            assert!(
                why.contains("which is not a directory inside the installation"),
                "{include} {lib}: {why}"
            );
        }
        assert!(
            recipe("SDK", "Include", "Lib", "header")
                .unwrap_err()
                .contains("not one cuno reads (directory)")
        );
    }
}
