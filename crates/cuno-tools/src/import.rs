//! A hand-written `.clang-format` or `.clang-tidy` taken into `Cuno.toml`
//! once, when `cuno init` makes a directory a package: its settings as the
//! `[fmt]` or `[lint]` table that gives the same result, and what cannot be
//! taken in, named (`docs/en/specs/commands.md`, "`cuno init [path]`").

use std::fmt;

use yaml_rust2::{Yaml, YamlLoader};

/// A file taken in.
#[derive(Debug, Default, PartialEq)]
pub struct Imported {
    /// The `[fmt]` or `[lint]` table to write.
    pub table: toml::Table,
    /// What was not taken in, each as a warning says it.
    pub refused: Vec<String>,
}

impl Imported {
    /// The table as `Cuno.toml` holds it, under `[<name>]`.
    pub fn rendered(&self, name: &str) -> String {
        let whole =
            toml::Table::from_iter([(name.to_owned(), toml::Value::Table(self.table.clone()))]);
        toml::to_string(&whole).expect("a table of strings, numbers and tables renders")
    }
}

/// A file that is not YAML.
#[derive(Debug, PartialEq, Eq)]
pub struct ImportError {
    /// What the YAML reader said, its line included.
    pub reason: String,
}

impl fmt::Display for ImportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.reason)
    }
}

/// The styles `[fmt] style` names after clang-format's.
const STYLES: [&str; 7] = [
    "llvm",
    "google",
    "microsoft",
    "mozilla",
    "webkit",
    "chromium",
    "gnu",
];

/// `text`, a `.clang-format`, as `[fmt]`: `BasedOnStyle` as `style` (`llvm`
/// when absent, as clang-format), `IndentWidth`, `ColumnLimit` and the two
/// `UseTab` values `[fmt]` has, everything else in `[fmt.clang-format]` as
/// written. Of documents split by `Language`, the C++ one is taken.
pub fn import_clang_format(text: &str) -> Result<Imported, ImportError> {
    let docs = load(text)?;
    let mut imported = Imported::default();
    let language = |doc: &Yaml| doc["Language"].as_str().map(str::to_owned);
    let chosen = (docs.iter().find(|d| language(d).as_deref() == Some("Cpp")))
        .or_else(|| docs.iter().find(|d| language(d).is_none()));
    for doc in &docs {
        if let Some(other) = language(doc).filter(|l| l != "Cpp")
            && chosen.is_none_or(|c| !std::ptr::eq(c, doc))
        {
            imported
                .refused
                .push(format!("the `Language: {other}` document"));
        }
    }
    let Some(Yaml::Hash(keys)) = chosen else {
        imported
            .table
            .insert("style".into(), toml::Value::String("llvm".into()));
        return Ok(imported);
    };
    let mut style = "llvm".to_owned();
    let mut clang_format = toml::Table::new();
    let mut tabs_written = false;
    for (key, value) in keys {
        let Some(key) = key.as_str() else {
            imported.refused.push(format!("the key {key:?}"));
            continue;
        };
        match (key, value) {
            ("Language", _) => {}
            ("BasedOnStyle", Yaml::String(written)) => {
                let lower = written.to_ascii_lowercase();
                if STYLES.contains(&lower.as_str()) {
                    style = lower;
                } else {
                    imported.refused.push(format!("`BasedOnStyle: {written}`"));
                }
            }
            ("IndentWidth" | "ColumnLimit", Yaml::Integer(n)) if *n > 0 => {
                let name = if key == "IndentWidth" {
                    "indent-width"
                } else {
                    "column-limit"
                };
                imported.table.insert(name.into(), toml::Value::Integer(*n));
            }
            ("UseTab", Yaml::String(how)) if how == "Never" || how == "ForIndentation" => {
                imported.table.insert(
                    "use-tabs".into(),
                    toml::Value::Boolean(how == "ForIndentation"),
                );
                tabs_written = how == "ForIndentation";
            }
            (key, value) => match toml_value(value) {
                Some(value) => {
                    clang_format.insert(key.to_owned(), value);
                }
                None => imported
                    .refused
                    .push(format!("`{key}`, whose value is empty")),
            },
        }
    }
    // cuno sets a tab as wide as one level; clang-format's own is 8.
    if tabs_written && !clang_format.contains_key("TabWidth") {
        clang_format.insert("TabWidth".into(), toml::Value::Integer(8));
    }
    // What `[fmt.clang-format]` would refuse is left out, one key at a time.
    let keys: Vec<String> = clang_format.keys().cloned().collect();
    for key in keys {
        let alone = toml::Table::from_iter([(key.clone(), clang_format[&key].clone())]);
        if let Some((_, why)) = cuno_manifest::unreadable_by_clang_format("x", &alone) {
            clang_format.remove(&key);
            imported.refused.push(format!("`{key}`, which {why}"));
        }
    }
    imported
        .table
        .insert("style".into(), toml::Value::String(style));
    if !clang_format.is_empty() {
        imported
            .table
            .insert("clang-format".into(), toml::Value::Table(clang_format));
    }
    Ok(imported)
}

/// `text`, a `.clang-tidy`, as `[lint]`: `preset = "none"`, `Checks`'
/// patterns in `allow` (those starting `-`) and `warn`, `WarningsAsErrors`'
/// in `deny` instead of `warn`, `CheckOptions` in `check-options`. A
/// pattern a later, broader one of the other sign cancels, and every other
/// key, is not taken.
pub fn import_clang_tidy(text: &str) -> Result<Imported, ImportError> {
    let docs = load(text)?;
    let mut imported = Imported::default();
    let doc = docs.into_iter().next().unwrap_or(Yaml::Null);
    let keys = match doc {
        Yaml::Hash(keys) => keys,
        _ => Default::default(),
    };
    let mut checks: Vec<String> = Vec::new();
    let mut as_errors: Vec<String> = Vec::new();
    let mut options = toml::Table::new();
    for (key, value) in &keys {
        match key.as_str() {
            Some("Checks") => checks = patterns(value),
            Some("WarningsAsErrors") => as_errors = patterns(value),
            Some("CheckOptions") => check_options(value, &mut options, &mut imported.refused),
            Some(other) => imported.refused.push(format!("`{other}`")),
            None => imported.refused.push(format!("the key {key:?}")),
        }
    }
    let mut allow: Vec<String> = Vec::new();
    let mut warn: Vec<String> = Vec::new();
    for (i, pattern) in checks.iter().enumerate() {
        let (negative, name) = match pattern.strip_prefix('-') {
            Some(name) => (true, name),
            None => (false, pattern.as_str()),
        };
        // Everything off first is what `preset = "none"` writes.
        if negative && name == "*" {
            continue;
        }
        if !cuno_manifest::check_name(name) {
            imported.refused.push(format!(
                "`{pattern}` in `Checks`, which is not a check name"
            ));
            continue;
        }
        // A later, broader pattern of the other sign cancels this one in
        // clang-tidy; cuno lets the narrower one win.
        let cancelled = checks[i + 1..].iter().any(|later| {
            let (later_negative, later_name) = match later.strip_prefix('-') {
                Some(n) => (true, n),
                None => (false, later.as_str()),
            };
            later_negative != negative
                && later_name != name
                && later_name.contains('*')
                && glob(later_name, name)
        });
        if cancelled {
            imported.refused.push(format!(
                "`{pattern}` in `Checks`, which a later, broader pattern cancels"
            ));
            continue;
        }
        if negative {
            allow.push(name.to_owned());
        } else {
            warn.push(name.to_owned());
        }
    }
    let mut deny: Vec<String> = Vec::new();
    for pattern in as_errors.iter().filter(|p| !p.starts_with('-')) {
        if let Some(at) = warn.iter().position(|w| glob(pattern, w)) {
            // A warning made an error: one list or the other.
            let moved = warn.remove(at);
            if !deny.contains(&moved) {
                deny.push(moved);
            }
        } else if warn.iter().any(|w| glob(w, pattern)) {
            // Narrower than a check turned on: that one check is an error.
            if !deny.contains(pattern) {
                deny.push(pattern.clone());
            }
        } else {
            imported.refused.push(format!(
                "`{pattern}` in `WarningsAsErrors`, which no check in `Checks` turns on"
            ));
        }
    }
    imported
        .table
        .insert("preset".into(), toml::Value::String("none".into()));
    for (key, list) in [("allow", allow), ("warn", warn), ("deny", deny)] {
        if !list.is_empty() {
            imported.table.insert(
                key.into(),
                toml::Value::Array(list.into_iter().map(toml::Value::String).collect()),
            );
        }
    }
    if !options.is_empty() {
        imported
            .table
            .insert("check-options".into(), toml::Value::Table(options));
    }
    Ok(imported)
}

/// The largest file taken in: a style or a check list is a few kilobytes.
const LARGEST: usize = 1024 * 1024;

/// How deep tables and lists may nest: clang-format's deepest is two.
const DEEPEST: usize = 32;

/// The documents of `text`, or why it is not YAML or not taken in. A file
/// from a repository cuno init is run in is not trusted: an alias, which
/// a few lines can make expand without end, is refused, and so are a file
/// too large or nested too deep to be a style or a check list.
fn load(text: &str) -> Result<Vec<Yaml>, ImportError> {
    let refused = |reason: &str| ImportError {
        reason: reason.to_owned(),
    };
    if text.len() > LARGEST {
        return Err(refused("it is larger than a megabyte"));
    }
    let mut parser = yaml_rust2::parser::Parser::new_from_str(text);
    let mut depth = 0_usize;
    loop {
        let (event, _) = parser.next_token().map_err(|e| ImportError {
            reason: e.to_string(),
        })?;
        match event {
            yaml_rust2::parser::Event::StreamEnd => break,
            yaml_rust2::parser::Event::Alias(_) => {
                return Err(refused(
                    "it uses an alias (`*name`), which cuno does not follow",
                ));
            }
            yaml_rust2::parser::Event::MappingStart(..)
            | yaml_rust2::parser::Event::SequenceStart(..) => {
                depth += 1;
                if depth > DEEPEST {
                    return Err(refused("its tables and lists nest too deep"));
                }
            }
            yaml_rust2::parser::Event::MappingEnd | yaml_rust2::parser::Event::SequenceEnd => {
                depth = depth.saturating_sub(1);
            }
            _ => {}
        }
    }
    YamlLoader::load_from_str(text).map_err(|e| ImportError {
        reason: e.to_string(),
    })
}

/// A `Checks` or `WarningsAsErrors` value: patterns separated by commas, in
/// one string or a list of them.
fn patterns(value: &Yaml) -> Vec<String> {
    let texts: Vec<&str> = match value {
        Yaml::String(s) => vec![s.as_str()],
        Yaml::Array(items) => items.iter().filter_map(Yaml::as_str).collect(),
        _ => Vec::new(),
    };
    texts
        .iter()
        .flat_map(|t| t.split(','))
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(str::to_owned)
        .collect()
}

/// `CheckOptions`, a list of `key` / `value` maps or a map, into
/// `check-options`: each `<check>.<option>` split at its last `.`.
fn check_options(value: &Yaml, options: &mut toml::Table, refused: &mut Vec<String>) {
    let pairs: Vec<(Yaml, Yaml)> = match value {
        Yaml::Array(items) => items
            .iter()
            .map(|item| (item["key"].clone(), item["value"].clone()))
            .collect(),
        Yaml::Hash(map) => map.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
        _ => Vec::new(),
    };
    for (key, value) in pairs {
        let Some(key) = key.as_str() else {
            refused.push("a `CheckOptions` entry with no key".to_owned());
            continue;
        };
        let (check, option) = match key.rsplit_once('.') {
            Some((check, option)) if !check.is_empty() && !option.is_empty() => (check, option),
            _ => {
                refused.push(format!("`{key}` in `CheckOptions`, which names no check"));
                continue;
            }
        };
        let value = match value {
            Yaml::String(s) => toml::Value::String(s),
            Yaml::Integer(n) => toml::Value::Integer(n),
            Yaml::Boolean(b) => toml::Value::Boolean(b),
            // clang-tidy reads every option as text.
            Yaml::Real(r) => toml::Value::String(r),
            _ => {
                refused.push(format!(
                    "`{key}` in `CheckOptions`, whose value is not a scalar"
                ));
                continue;
            }
        };
        let table = options
            .entry(check.to_owned())
            .or_insert_with(|| toml::Value::Table(toml::Table::new()));
        if let toml::Value::Table(table) = table {
            table.insert(option.to_owned(), value);
        }
    }
}

/// `value` as TOML: `None` for a null, which TOML cannot hold.
fn toml_value(value: &Yaml) -> Option<toml::Value> {
    Some(match value {
        Yaml::String(s) => toml::Value::String(s.clone()),
        Yaml::Integer(n) => toml::Value::Integer(*n),
        Yaml::Boolean(b) => toml::Value::Boolean(*b),
        Yaml::Real(r) => r
            .parse::<f64>()
            .map_or_else(|_| toml::Value::String(r.clone()), toml::Value::Float),
        Yaml::Array(items) => toml::Value::Array(items.iter().filter_map(toml_value).collect()),
        Yaml::Hash(map) => toml::Value::Table(
            map.iter()
                .filter_map(|(k, v)| Some((k.as_str()?.to_owned(), toml_value(v)?)))
                .collect(),
        ),
        Yaml::Null | Yaml::BadValue | Yaml::Alias(_) => return None,
    })
}

/// Whether the clang-tidy glob `pattern` (`*` any text) matches `name`.
fn glob(pattern: &str, name: &str) -> bool {
    let parts: Vec<&str> = pattern.split('*').collect();
    let [first, middle @ .., last] = parts.as_slice() else {
        return pattern == name;
    };
    let Some(mut rest) = name.strip_prefix(first) else {
        return false;
    };
    for part in middle {
        match rest.find(part) {
            Some(at) => rest = &rest[at + part.len()..],
            None => return false,
        }
    }
    rest.len() >= last.len() && rest.ends_with(last)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(table: &toml::Table, key: &str) -> Vec<String> {
        table
            .get(key)
            .and_then(toml::Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// `.clang-format`'s keys map as the spec's table says: the style, the
    /// widths, the two `UseTab` values, the rest as written (nested
    /// included), the C++ document of several, and what `[fmt.clang-format]`
    /// would refuse named (`docs/en/specs/commands.md`, "`cuno init
    /// [path]`").
    ///
    /// Mutation: drop a key, keep a style absent as cuno's own, map
    /// `UseTab` wrongly, or take another language's document; this test
    /// fails.
    #[test]
    fn a_clang_format_maps_as_the_spec_says() {
        let imported = import_clang_format(
            "---\nLanguage: Cpp\nBasedOnStyle: Google\nIndentWidth: 3\nColumnLimit: 90\nUseTab: ForIndentation\n\
             BraceWrapping:\n  AfterFunction: true\nIncludeCategories:\n  - Regex: '^<'\n    Priority: 2\n\
             \"Bad-Key\": 1\n---\nLanguage: Java\nIndentWidth: 8\n",
        )
        .unwrap();
        let table = &imported.table;
        assert_eq!(table["style"].as_str(), Some("google"));
        assert_eq!(table["indent-width"].as_integer(), Some(3));
        assert_eq!(table["column-limit"].as_integer(), Some(90));
        assert_eq!(table["use-tabs"].as_bool(), Some(true));
        let raw = table["clang-format"].as_table().unwrap();
        assert_eq!(raw["TabWidth"].as_integer(), Some(8));
        assert_eq!(
            raw["BraceWrapping"].as_table().unwrap()["AfterFunction"].as_bool(),
            Some(true)
        );
        assert_eq!(
            raw["IncludeCategories"].as_array().unwrap()[0]["Priority"].as_integer(),
            Some(2)
        );
        assert!(!raw.contains_key("Bad-Key"));
        assert!(
            imported.refused.iter().any(|r| r.contains("Bad-Key")),
            "{:?}",
            imported.refused
        );
        assert!(
            imported
                .refused
                .iter()
                .any(|r| r.contains("Language: Java")),
            "{:?}",
            imported.refused
        );

        let plain =
            import_clang_format("UseTab: Always\nBasedOnStyle: InheritParentConfig\n").unwrap();
        assert_eq!(plain.table["style"].as_str(), Some("llvm"));
        assert_eq!(
            plain.table["clang-format"].as_table().unwrap()["UseTab"].as_str(),
            Some("Always")
        );
        assert!(
            plain
                .refused
                .iter()
                .any(|r| r.contains("InheritParentConfig"))
        );
        assert!(import_clang_format("a: [b").is_err());
    }

    /// `.clang-tidy`'s checks map onto `preset = "none"`, `allow` and
    /// `warn`, `WarningsAsErrors` moving a warning to `deny` or adding a
    /// narrower one there, `CheckOptions` by check; a pattern a later
    /// broader one cancels, an error for a check never on, and every other
    /// key are named (`docs/en/specs/commands.md`, "`cuno init [path]`").
    ///
    /// Mutation: keep `WarningsAsErrors`' checks in `warn`, split an
    /// option's name at its first `.`, take a cancelled pattern, or drop
    /// `CheckOptions`; this test fails.
    #[test]
    fn a_clang_tidy_maps_as_the_spec_says() {
        let imported = import_clang_tidy(
            "Checks: '-*,bugprone-*,-bugprone-easily-swappable-parameters,readability-function-size,modernize-use-nullptr,-modernize-*'\n\
             WarningsAsErrors: 'bugprone-use-after-move,readability-function-size,cert-*'\n\
             CheckOptions:\n  - key: readability-function-size.LineThreshold\n    value: '20'\n\
             HeaderFilterRegex: '.*'\n",
        )
        .unwrap();
        let table = &imported.table;
        assert_eq!(table["preset"].as_str(), Some("none"));
        assert_eq!(
            strings(table, "allow"),
            ["bugprone-easily-swappable-parameters", "modernize-*"]
        );
        assert_eq!(strings(table, "warn"), ["bugprone-*"]);
        assert_eq!(
            strings(table, "deny"),
            ["bugprone-use-after-move", "readability-function-size"]
        );
        let options = table["check-options"].as_table().unwrap();
        assert_eq!(
            options["readability-function-size"].as_table().unwrap()["LineThreshold"].as_str(),
            Some("20")
        );
        for named in ["modernize-use-nullptr", "cert-*", "HeaderFilterRegex"] {
            assert!(
                imported.refused.iter().any(|r| r.contains(named)),
                "{named}: {:?}",
                imported.refused
            );
        }
        let map =
            import_clang_tidy("Checks: [ 'misc-*' ]\nCheckOptions:\n  a.b.Option: 3\n").unwrap();
        assert_eq!(strings(&map.table, "warn"), ["misc-*"]);
        let options = map.table["check-options"].as_table().unwrap();
        assert_eq!(
            options["a.b"].as_table().unwrap()["Option"].as_integer(),
            Some(3)
        );
    }

    /// A file that uses an alias, is too large, or nests too deep is not
    /// taken in: one from a repository could otherwise expand without end.
    ///
    /// Mutation: follow aliases, or drop either bound; this test fails.
    #[test]
    fn an_alias_or_a_file_too_large_or_deep_is_refused() {
        let laughs = "a: &a [x, x]\nb: &b [*a, *a]\nc: [*b, *b]\n";
        let error = import_clang_format(laughs).unwrap_err();
        assert!(error.reason.contains("alias"), "{error}");
        let large = format!("A: '{}'\n", "x".repeat(LARGEST));
        assert!(
            import_clang_format(&large)
                .unwrap_err()
                .reason
                .contains("larger")
        );
        let deep = format!(
            "A: {}{}\n",
            "[".repeat(DEEPEST + 1),
            "]".repeat(DEEPEST + 1)
        );
        assert!(
            import_clang_tidy(&deep)
                .unwrap_err()
                .reason
                .contains("too deep")
        );
    }
}
