//! A recipe of the recipe index: one file per library, how to build it once
//! and each version's upstream archive (`docs/en/specs/dependencies.md`,
//! "The index and recipes"). Its reader is the index's maintainer, so a key
//! this cuno does not know is an error rather than a warning.

use std::collections::BTreeMap;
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
    /// Its versions, as written.
    pub versions: Vec<RecipeVersion>,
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
    version: Vec<RawVersion>,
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

/// The recipe for `name` in the index at `index`, `Ok(None)` when it has
/// none, or why the file cannot be read as one.
pub fn read(index: &Path, name: &str) -> Result<Option<Recipe>, String> {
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
    Ok(Recipe {
        name: raw.name,
        kind,
        links: raw.links,
        options: raw.options,
        versions,
    })
}

impl Recipe {
    /// The version to use for `requirement`: `locked` when it is one of the
    /// recipe's and meets it, else the newest that does
    /// (`docs/en/specs/dependencies.md`, "The index and recipes").
    pub fn choose(
        &self,
        requirement: &semver::VersionReq,
        locked: Option<&str>,
    ) -> Option<&RecipeVersion> {
        let meets = |v: &&RecipeVersion| requirement.matches(&v.version);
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
    pub fn options_for(&self, version: &RecipeVersion) -> BTreeMap<String, String> {
        let mut options = self.options.clone();
        options.extend(version.options.clone());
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
            r.choose(&req(s), locked).map(|v| v.version.to_string())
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
        let options = r.options_for(&r.versions[0]);
        assert_eq!(options["A"], "1");
        assert_eq!(options["B"], "2");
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
        assert!(parse(base).is_ok());
        // The one CMake setting a recipe may give.
        assert!(
            parse(&format!(
                "{base}[options]\nCMAKE_POLICY_VERSION_MINIMUM = \"3.5\"\n"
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
}
