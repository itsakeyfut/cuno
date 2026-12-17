//! A hand-written `.clang-format` or `.clang-tidy` imported into
//! `Cuno.toml` once, when `cuno init` makes a directory a package: its
//! settings become the `[fmt]` or `[lint]` table that gives the same
//! result, and every setting that cannot be imported is named
//! (`docs/en/specs/commands.md`, "`cuno init [path]`").

use std::fmt;

use yaml_rust2::{Yaml, YamlLoader};

/// An imported file.
#[derive(Debug, Default, PartialEq)]
pub struct Imported {
    /// The `[fmt]` or `[lint]` table to write.
    pub table: toml::Table,
    /// What was not imported, in the order the file has it.
    pub refused: Vec<Refused>,
}

/// A setting that was not imported.
#[derive(Debug, PartialEq, Eq)]
pub struct Refused {
    /// The setting, as the file names it.
    pub what: String,
    /// Why, when its name does not make that clear.
    pub why: Option<String>,
}

impl Imported {
    /// The table as `Cuno.toml` holds it, under `[<name>]`.
    pub fn rendered(&self, name: &str) -> String {
        let whole =
            toml::Table::from_iter([(name.to_owned(), toml::Value::Table(self.table.clone()))]);
        toml::to_string(&whole).expect("a table of strings, numbers and tables renders")
    }

    fn refuse(&mut self, what: String, why: Option<&str>) {
        self.refused.push(Refused {
            what,
            why: why.map(str::to_owned),
        });
    }
}

/// A file that is not YAML.
#[derive(Debug, PartialEq, Eq)]
pub struct ImportError {
    /// The YAML reader's message, its line included.
    pub reason: String,
}

impl fmt::Display for ImportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.reason)
    }
}

/// The styles `[fmt] style` names after clang-format's, each with the
/// width of a tab it sets.
const STYLES: [(&str, i64); 7] = [
    ("llvm", 8),
    ("google", 8),
    ("microsoft", 4),
    ("mozilla", 8),
    ("webkit", 8),
    ("chromium", 8),
    ("gnu", 8),
];

/// `text`, a `.clang-format`, as `[fmt]`: `BasedOnStyle` as `style` (`llvm`
/// when absent, as in clang-format), `IndentWidth`, `ColumnLimit` and the
/// two `UseTab` values `[fmt]` has; everything else goes in
/// `[fmt.clang-format]` as written. Of documents split by `Language`, the
/// C++ one is used, on top of the first one without a `Language`, as
/// clang-format reads them.
pub fn import_clang_format(text: &str) -> Result<Imported, ImportError> {
    let docs = load(text)?;
    let mut imported = Imported::default();
    let language = |doc: &Yaml| doc["Language"].as_str().map(str::to_owned);
    for doc in &docs {
        if let Some(other) = language(doc).filter(|l| l != "Cpp") {
            imported.refuse(format!("the `Language: {other}` document"), None);
        }
    }
    // clang-format starts every document from the first when that one has
    // no `Language`, unless the document names a style of its own.
    let cpp = docs.iter().find(|d| language(d).as_deref() == Some("Cpp"));
    let base = docs
        .first()
        .filter(|d| language(d).is_none())
        .filter(|_| cpp.is_none_or(|c| c["BasedOnStyle"].is_badvalue()));
    let mut keys = yaml_rust2::yaml::Hash::new();
    for doc in [base, cpp].into_iter().flatten() {
        if let Yaml::Hash(hash) = doc {
            for (key, value) in hash {
                keys.insert(key.clone(), value.clone());
            }
        }
    }
    let mut style = ("llvm".to_owned(), 8);
    let mut clang_format = toml::Table::new();
    let mut tabs_written = false;
    for (key, value) in &keys {
        let Some(key) = key.as_str() else {
            imported.refuse(format!("the key {key:?}"), Some("it is not text"));
            continue;
        };
        match (key, value) {
            ("Language", _) => {}
            ("BasedOnStyle", Yaml::String(written)) => {
                let lower = written.to_ascii_lowercase();
                match STYLES.iter().find(|(name, _)| *name == lower) {
                    Some((name, tab)) => style = ((*name).to_owned(), *tab),
                    None => imported.refuse(
                        format!("`BasedOnStyle: {written}`"),
                        Some("it is not a style cuno names"),
                    ),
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
                Ok(value) => {
                    clang_format.insert(key.to_owned(), value);
                }
                Err(why) => imported.refuse(format!("`{key}`"), Some(why)),
            },
        }
    }
    // cuno sets a tab as wide as one level, where the style sets its own.
    if tabs_written && !clang_format.contains_key("TabWidth") {
        clang_format.insert("TabWidth".into(), toml::Value::Integer(style.1));
    }
    // What `[fmt.clang-format]` would refuse is left out, one key at a time.
    let keys: Vec<String> = clang_format.keys().cloned().collect();
    for key in keys {
        let alone = toml::Table::from_iter([(key.clone(), clang_format[&key].clone())]);
        if let Some((_, why)) = cuno_manifest::unreadable_by_clang_format("x", &alone) {
            clang_format.remove(&key);
            imported.refuse(format!("`{key}`"), Some(&format!("it {why}")));
        }
    }
    imported
        .table
        .insert("style".into(), toml::Value::String(style.0));
    if !clang_format.is_empty() {
        imported
            .table
            .insert("clang-format".into(), toml::Value::Table(clang_format));
    }
    Ok(imported)
}

/// A `Checks` pattern: turned off (`-`) or on, and its name.
type Pattern = (bool, String);

/// Where cuno's `.clang-tidy` puts `pattern` among the others: wildcards
/// ordered by the length before `*`, plain names last, and at the same
/// position a check turned off first (`tidy::clang_tidy_config`).
fn place((off, name): &Pattern) -> (usize, bool) {
    (name.find('*').unwrap_or(usize::MAX), !off)
}

/// `text`, a `.clang-tidy`, as `[lint]`: `preset = "none"`, `Checks`
/// patterns in `allow` (those starting with `-`) and `warn`,
/// `WarningsAsErrors` patterns in `deny` instead of `warn`, and
/// `CheckOptions` in `check-options`. A setting cuno would read differently
/// from clang-tidy, and every other key, is not imported.
pub fn import_clang_tidy(text: &str) -> Result<Imported, ImportError> {
    let docs = load(text)?;
    let mut imported = Imported::default();
    let doc = docs.into_iter().next().unwrap_or(Yaml::Null);
    let keys = match doc {
        Yaml::Hash(keys) => keys,
        _ => Default::default(),
    };
    let mut checks: Vec<Pattern> = Vec::new();
    let mut as_errors: Vec<Pattern> = Vec::new();
    let mut options = toml::Table::new();
    for (key, value) in &keys {
        match key.as_str() {
            Some(list @ ("Checks" | "WarningsAsErrors")) => {
                let mut taken = Vec::new();
                for pattern in patterns(value) {
                    let off = pattern.strip_prefix('-');
                    let name = off.unwrap_or(&pattern);
                    if cuno_manifest::check_name(name) {
                        taken.push((off.is_some(), name.to_owned()));
                    } else {
                        imported.refuse(
                            format!("`{pattern}` in `{list}`"),
                            Some("it is not a check name"),
                        );
                    }
                }
                if list == "Checks" {
                    checks = taken;
                } else {
                    as_errors = taken;
                }
            }
            Some("CheckOptions") => check_options(value, &mut options, &mut imported),
            Some(other) => imported.refuse(format!("`{other}`"), None),
            None => imported.refuse(format!("the key {key:?}"), Some("it is not text")),
        }
    }
    // clang-tidy lets the last pattern that matches a check decide, but
    // cuno orders the patterns by how wide they are. Take two overlapping
    // patterns of opposite sign that cuno would put in the reverse order.
    // When the later pattern covers the earlier one completely, the earlier
    // one has no effect in clang-tidy and is dropped. Otherwise the later
    // one is dropped.
    let mut dropped = vec![false; checks.len()];
    for i in 0..checks.len() {
        for j in i + 1..checks.len() {
            let (earlier, later) = (&checks[i], &checks[j]);
            if dropped[i] || dropped[j] || earlier.0 == later.0 {
                continue;
            }
            if overlap(&earlier.1, &later.1) && place(later) < place(earlier) {
                dropped[if glob(&later.1, &earlier.1) { i } else { j }] = true;
            }
        }
    }
    let mut allow: Vec<String> = Vec::new();
    let mut warn: Vec<String> = Vec::new();
    for ((off, name), dropped) in checks.iter().zip(dropped) {
        if dropped {
            imported.refuse(
                format!("`{}{name}` in `Checks`", if *off { "-" } else { "" }),
                Some("a pattern of the other sign overlaps it, in an order cuno does not keep"),
            );
        } else if *off && name == "*" {
            // Everything off is what `preset = "none"` writes first.
        } else {
            let list = if *off { &mut allow } else { &mut warn };
            if !list.contains(name) {
                list.push(name.clone());
            }
        }
    }
    let mut deny: Vec<String> = Vec::new();
    for (off, pattern) in &as_errors {
        let shown = format!(
            "`{}{pattern}` in `WarningsAsErrors`",
            if *off { "-" } else { "" }
        );
        if *off {
            // cuno has no way to exempt a check from errors, so an
            // exemption that overlaps a pattern in use is refused.
            if deny.iter().chain(&warn).any(|d| overlap(d, pattern)) {
                imported.refuse(shown, Some("cuno has no way to exempt a check from errors"));
            }
            continue;
        }
        // Every warning the pattern covers completely becomes an error.
        let (moved, kept): (Vec<String>, Vec<String>) =
            warn.drain(..).partition(|w| glob(pattern, w));
        warn = kept;
        let any_moved = !moved.is_empty();
        for m in moved {
            if !deny.contains(&m) {
                deny.push(m);
            }
        }
        // When the pattern is narrower than a pattern already turned on,
        // the checks it covers become errors, unless it also covers a check
        // turned off.
        let narrower = warn
            .iter()
            .chain(&deny)
            .any(|w| w != pattern && glob(w, pattern));
        if narrower && !any_moved {
            if allow.iter().any(|a| overlap(a, pattern)) {
                imported.refuse(shown, Some("it also covers checks turned off in `Checks`"));
            } else if !deny.contains(pattern) {
                deny.push(pattern.clone());
            }
        } else if !any_moved && !narrower {
            let partly = warn.iter().chain(&deny).any(|w| overlap(w, pattern));
            imported.refuse(
                shown,
                Some(if partly {
                    "it covers only part of a pattern in `Checks`"
                } else {
                    "no pattern in `Checks` turns it on"
                }),
            );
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

/// The largest file imported: a style or a check list is a few kilobytes.
const LARGEST: usize = 1024 * 1024;

/// How deep tables and lists may nest: clang-format's deepest is two.
const DEEPEST: usize = 32;

/// The documents of `text`, or why it is not YAML or cannot be imported. A
/// file from a repository `cuno init` runs in is not trusted. An alias,
/// which a few lines can make expand without end, is refused, and so is a
/// file too large or nested too deep to be a style or a check list.
fn load(text: &str) -> Result<Vec<Yaml>, ImportError> {
    let refused = |reason: &str| ImportError {
        reason: reason.to_owned(),
    };
    // Editors on Windows begin a file with a byte order mark.
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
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
fn check_options(value: &Yaml, options: &mut toml::Table, imported: &mut Imported) {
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
            imported.refuse("a `CheckOptions` entry".to_owned(), Some("it has no key"));
            continue;
        };
        let shown = format!("`{key}` in `CheckOptions`");
        let (check, option) = match key.rsplit_once('.') {
            Some((check, option)) if !check.is_empty() && !option.is_empty() => (check, option),
            _ => {
                imported.refuse(shown, Some("it names no check"));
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
                imported.refuse(shown, Some("its value is not a single value"));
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

/// `value` as TOML, or why TOML cannot hold it as written.
fn toml_value(value: &Yaml) -> Result<toml::Value, &'static str> {
    Ok(match value {
        Yaml::String(s) => toml::Value::String(s.clone()),
        Yaml::Integer(n) => toml::Value::Integer(*n),
        Yaml::Boolean(b) => toml::Value::Boolean(*b),
        Yaml::Real(r) => match r.parse::<f64>() {
            // A whole number too large for an integer reads as a real.
            _ if !r.contains(['.', 'e', 'E']) => return Err("its number is too large"),
            Ok(f) if f.is_finite() => toml::Value::Float(f),
            _ => return Err("its number is not finite"),
        },
        Yaml::Array(items) => {
            toml::Value::Array(items.iter().map(toml_value).collect::<Result<_, _>>()?)
        }
        Yaml::Hash(map) => toml::Value::Table(
            map.iter()
                .map(|(k, v)| {
                    Ok((
                        k.as_str()
                            .ok_or("it has a key that is not text")?
                            .to_owned(),
                        toml_value(v)?,
                    ))
                })
                .collect::<Result<_, _>>()?,
        ),
        Yaml::Null | Yaml::BadValue | Yaml::Alias(_) => return Err("it holds an empty value"),
    })
}

/// Whether some check name matches both clang-tidy globs `a` and `b`.
fn overlap(a: &str, b: &str) -> bool {
    match (a.contains('*'), b.contains('*')) {
        (false, false) => a == b,
        (true, false) => glob(a, b),
        (false, true) => glob(b, a),
        // Both are a prefix and a suffix with anything in between: any text
        // can fill the middle of each, so they overlap when the prefixes
        // and the suffixes are compatible.
        (true, true) => {
            let ends = |g: &str| {
                (
                    g.split('*').next().unwrap_or_default().to_owned(),
                    g.rsplit('*').next().unwrap_or_default().to_owned(),
                )
            };
            let ((ap, as_), (bp, bs)) = (ends(a), ends(b));
            (ap.starts_with(&bp) || bp.starts_with(&ap))
                && (as_.ends_with(&bs) || bs.ends_with(&as_))
        }
    }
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

    /// What was refused, each as `what: why`.
    fn refused(imported: &Imported) -> Vec<String> {
        imported
            .refused
            .iter()
            .map(|r| format!("{}: {}", r.what, r.why.as_deref().unwrap_or("-")))
            .collect()
    }

    fn named(imported: &Imported, text: &str) -> bool {
        refused(imported).iter().any(|r| r.contains(text))
    }

    /// `.clang-format`'s keys map as the spec's table says: the style, the
    /// widths, the two `UseTab` values, the rest as written (nested
    /// included), the C++ document of several, and what `[fmt.clang-format]`
    /// would refuse named (`docs/en/specs/commands.md`, "`cuno init
    /// [path]`").
    ///
    /// Mutations:
    /// - drop a key
    /// - keep an absent style as cuno's own
    /// - map `UseTab` wrongly
    /// - pass `Language` through
    /// - use another language's document
    ///
    /// Each makes this test fail.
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
        assert_eq!(
            raw.keys().collect::<Vec<_>>(),
            ["BraceWrapping", "IncludeCategories", "TabWidth"]
        );
        assert_eq!(raw["TabWidth"].as_integer(), Some(8));
        assert_eq!(
            raw["BraceWrapping"].as_table().unwrap()["AfterFunction"].as_bool(),
            Some(true)
        );
        assert_eq!(
            raw["IncludeCategories"].as_array().unwrap()[0]["Priority"].as_integer(),
            Some(2)
        );
        assert_eq!(
            refused(&imported),
            [
                "the `Language: Java` document: -",
                "`Bad-Key`: it has the key \"Bad-Key\", which is not a clang-format option name",
            ]
        );

        let plain =
            import_clang_format("UseTab: Always\nBasedOnStyle: InheritParentConfig\n").unwrap();
        assert_eq!(plain.table["style"].as_str(), Some("llvm"));
        assert_eq!(
            plain.table["clang-format"].as_table().unwrap()["UseTab"].as_str(),
            Some("Always")
        );
        assert!(named(&plain, "InheritParentConfig"));
        assert!(import_clang_format("a: [b").is_err());
    }

    /// Every style cuno names is imported, whatever its case, and a tab
    /// cuno writes for it is as wide as the style's own: 4 for Microsoft, 8
    /// for the rest. A written `TabWidth` is kept, `UseTab: Never` becomes
    /// `use-tabs = false` with no tab width, and a width of 0 stays as
    /// written.
    ///
    /// Mutations:
    /// - change any style's name or tab width
    /// - write `TabWidth` over the user's
    /// - write `use-tabs = true` for `Never`
    /// - treat a width of 0 as cuno's
    ///
    /// Each makes this test fail.
    #[test]
    fn each_style_maps_with_its_own_tab_width() {
        for (written, style, tab) in [
            ("LLVM", "llvm", 8),
            ("Google", "google", 8),
            ("Microsoft", "microsoft", 4),
            ("Mozilla", "mozilla", 8),
            ("WebKit", "webkit", 8),
            ("Chromium", "chromium", 8),
            ("GNU", "gnu", 8),
        ] {
            let imported = import_clang_format(&format!(
                "BasedOnStyle: {written}\nUseTab: ForIndentation\n"
            ))
            .unwrap();
            assert_eq!(imported.table["style"].as_str(), Some(style), "{written}");
            assert_eq!(
                imported.table["clang-format"]["TabWidth"].as_integer(),
                Some(tab),
                "{written}"
            );
        }
        let own = import_clang_format("UseTab: ForIndentation\nTabWidth: 3\n").unwrap();
        assert_eq!(own.table["clang-format"]["TabWidth"].as_integer(), Some(3));
        let never = import_clang_format("UseTab: Never\nIndentWidth: 0\n").unwrap();
        assert_eq!(never.table["use-tabs"].as_bool(), Some(false));
        assert!(!never.table.contains_key("indent-width"));
        assert_eq!(
            never.table["clang-format"]
                .as_table()
                .unwrap()
                .keys()
                .collect::<Vec<_>>(),
            ["IndentWidth"]
        );
    }

    /// Documents are read as clang-format reads them: the C++ one on top of
    /// a first one without `Language`, unless the C++ one names its own
    /// style; the first alone when there is no C++ one; and an empty file
    /// as the default style, with no `[fmt.clang-format]`.
    ///
    /// Mutation: drop the first document, keep it under a C++ one with its
    /// own style, or write an empty `[fmt.clang-format]`; this test fails.
    #[test]
    fn documents_are_read_as_clang_format_reads_them() {
        let merged = import_clang_format(
            "BasedOnStyle: Google\nIndentWidth: 7\n---\nLanguage: Cpp\nColumnLimit: 70\n",
        )
        .unwrap();
        assert_eq!(merged.table["style"].as_str(), Some("google"));
        assert_eq!(merged.table["indent-width"].as_integer(), Some(7));
        assert_eq!(merged.table["column-limit"].as_integer(), Some(70));
        let own = import_clang_format(
            "BasedOnStyle: Google\nIndentWidth: 7\n---\nLanguage: Cpp\nBasedOnStyle: Mozilla\n",
        )
        .unwrap();
        assert_eq!(own.table["style"].as_str(), Some("mozilla"));
        assert!(!own.table.contains_key("indent-width"));
        let alone = import_clang_format("IndentWidth: 5\n---\nLanguage: Java\n").unwrap();
        assert_eq!(alone.table["indent-width"].as_integer(), Some(5));
        for empty in ["", "# only a comment\n"] {
            let imported = import_clang_format(empty).unwrap();
            assert_eq!(
                imported.table,
                toml::Table::from_iter([("style".to_owned(), toml::Value::String("llvm".into()))])
            );
        }
    }

    /// A value TOML cannot hold as written is named, nested or not, and a
    /// byte order mark is not read as part of the first key.
    ///
    /// Mutations:
    /// - drop a null in a table or a list
    /// - write a number too large as a real
    /// - keep a key that is not text
    /// - read the mark as part of a key
    ///
    /// Each makes this test fail.
    #[test]
    fn values_toml_cannot_hold_are_named() {
        let imported = import_clang_format(
            "\u{feff}BasedOnStyle: Google\nA: ~\nB: {c: ~}\nC: [1, ~]\nD: 99999999999999999999\nE: .inf\nF: 1.5\n7: x\n",
        )
        .unwrap();
        assert_eq!(imported.table["style"].as_str(), Some("google"));
        assert_eq!(
            refused(&imported),
            [
                "`A`: it holds an empty value",
                "`B`: it holds an empty value",
                "`C`: it holds an empty value",
                "`D`: its number is too large",
                "`E`: its number is not finite",
                "the key Integer(7): it is not text",
            ]
        );
        assert_eq!(imported.table["clang-format"]["F"].as_float(), Some(1.5));
        let tidy = import_clang_tidy("\u{feff}Checks: 'misc-*'\n").unwrap();
        assert_eq!(strings(&tidy.table, "warn"), ["misc-*"]);
    }

    /// `.clang-tidy`'s checks map onto `preset = "none"`, `allow` and
    /// `warn`. `WarningsAsErrors` moves a warning to `deny` or adds a
    /// narrower pattern there, and `CheckOptions` are mapped per check. A
    /// pattern that a later, broader one cancels, an error for a check that
    /// is never on, and every other key are named
    /// (`docs/en/specs/commands.md`, "`cuno init [path]`").
    ///
    /// Mutations:
    /// - keep `WarningsAsErrors`' checks in `warn`
    /// - split an option's name at its first `.`
    /// - import a cancelled pattern
    /// - drop `CheckOptions`
    /// - use a later document instead of the first
    ///
    /// Each makes this test fail.
    #[test]
    fn a_clang_tidy_maps_as_the_spec_says() {
        let imported = import_clang_tidy(
            "Checks: '-*,bugprone-*,-bugprone-easily-swappable-parameters,readability-function-size,modernize-use-nullptr,-modernize-*'\n\
             WarningsAsErrors: 'bugprone-use-after-move,readability-function-size,cert-*'\n\
             CheckOptions:\n  - key: readability-function-size.LineThreshold\n    value: '20'\n\
             HeaderFilterRegex: '.*'\n---\nChecks: 'other-*'\n",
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
        for named_here in ["modernize-use-nullptr", "cert-*", "HeaderFilterRegex"] {
            assert!(
                named(&imported, named_here),
                "{named_here}: {:?}",
                refused(&imported)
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

    /// Of two patterns of opposite sign that cuno would put in the reverse
    /// order, the earlier is dropped when the later covers it completely,
    /// as clang-tidy reads it, and the later is dropped otherwise. Patterns
    /// whose order cuno keeps are both imported, and `-*` anywhere but
    /// first counts.
    ///
    /// Mutation: take both of a pair, drop the wrong one, or skip a later
    /// `-*`; this test fails.
    #[test]
    fn patterns_cuno_would_reorder_are_named() {
        let both = import_clang_tidy("Checks: 'readability-*,-readability-*'\n").unwrap();
        assert_eq!(strings(&both.table, "allow"), ["readability-*"]);
        assert!(strings(&both.table, "warn").is_empty());
        let partly =
            import_clang_tidy("Checks: '-*,readability-*,-*-naming,-readability-magic-numbers'\n")
                .unwrap();
        assert_eq!(strings(&partly.table, "warn"), ["readability-*"]);
        assert_eq!(
            strings(&partly.table, "allow"),
            ["readability-magic-numbers"]
        );
        assert_eq!(
            refused(&partly),
            [
                "`-*-naming` in `Checks`: a pattern of the other sign overlaps it, in an order cuno does not keep"
            ]
        );
        let kept = import_clang_tidy("Checks: '-modernize-*,modernize-use-nullptr'\n").unwrap();
        assert_eq!(strings(&kept.table, "allow"), ["modernize-*"]);
        assert_eq!(strings(&kept.table, "warn"), ["modernize-use-nullptr"]);
        assert!(kept.refused.is_empty(), "{:?}", refused(&kept));
        let off = import_clang_tidy("Checks: 'bugprone-*,-*'\n").unwrap();
        assert!(strings(&off.table, "warn").is_empty());
        assert!(named(&off, "`bugprone-*` in `Checks`"));
    }

    /// `WarningsAsErrors` makes every warning it covers completely an
    /// error, and a narrower pattern an error of its own unless it covers a
    /// check turned off. It names a pattern that covers only part of a
    /// warning, a check that is never on, and an exemption. A name that is
    /// not a check name, and spaces and empty entries, are handled in both
    /// lists.
    ///
    /// Mutations:
    /// - move only the first warning
    /// - add a narrower pattern over a check turned off
    /// - drop an exemption silently
    /// - accept a bad name
    /// - keep an empty entry
    ///
    /// Each makes this test fail.
    #[test]
    fn warnings_as_errors_take_every_check_they_cover() {
        let all =
            import_clang_tidy("Checks: 'bugprone-*, readability-*,,'\nWarningsAsErrors: '*'\n")
                .unwrap();
        assert_eq!(strings(&all.table, "deny"), ["bugprone-*", "readability-*"]);
        assert!(strings(&all.table, "warn").is_empty());
        assert!(all.refused.is_empty(), "{:?}", refused(&all));

        let imported = import_clang_tidy(
            "Checks: 'bugprone-*,-bugprone-x-y,misc-*,bad name'\n\
             WarningsAsErrors: 'bugprone-*-y,misc-a*,misc-a*,*-move,perf-*,-misc-b'\n",
        )
        .unwrap();
        assert_eq!(strings(&imported.table, "allow"), ["bugprone-x-y"]);
        assert_eq!(strings(&imported.table, "deny"), ["misc-a*"]);
        assert_eq!(strings(&imported.table, "warn"), ["bugprone-*", "misc-*"]);
        assert_eq!(
            refused(&imported),
            [
                "`bad name` in `Checks`: it is not a check name",
                "`bugprone-*-y` in `WarningsAsErrors`: it also covers checks turned off in `Checks`",
                "`*-move` in `WarningsAsErrors`: it covers only part of a pattern in `Checks`",
                "`perf-*` in `WarningsAsErrors`: no pattern in `Checks` turns it on",
                "`-misc-b` in `WarningsAsErrors`: cuno has no way to exempt a check from errors",
            ]
        );
    }

    /// A `CheckOptions` entry with no key, with no check in its name, or
    /// with a value that is not a single value is named; a real number and
    /// a yes or no are imported as written.
    ///
    /// Mutation: drop any of the three refusals, or a kind of value; this
    /// test fails.
    #[test]
    fn check_options_that_cannot_be_taken_are_named() {
        let imported = import_clang_tidy(
            "CheckOptions:\n  - value: 1\n  - key: Option\n    value: 1\n  - key: a.B\n    value: [1]\n\
             \x20 - key: a.C\n    value: 1.5\n  - key: a.D\n    value: true\n",
        )
        .unwrap();
        assert_eq!(
            refused(&imported),
            [
                "a `CheckOptions` entry: it has no key",
                "`Option` in `CheckOptions`: it names no check",
                "`a.B` in `CheckOptions`: its value is not a single value",
            ]
        );
        let a = imported.table["check-options"]["a"].as_table().unwrap();
        assert_eq!(a["C"].as_str(), Some("1.5"));
        assert_eq!(a["D"].as_bool(), Some(true));
    }

    /// A clang-tidy glob matches its middle parts in order and its suffix
    /// at the end, and two globs overlap when their prefixes and suffixes
    /// are compatible.
    ///
    /// Mutation: skip a middle part, let the suffix overlap the prefix, or
    /// compare only prefixes; this test fails.
    #[test]
    fn globs_match_and_meet_as_clang_tidy_reads_them() {
        assert!(glob("a*b*c", "a-b-c"));
        assert!(!glob("a*b*c", "a-c-b"));
        assert!(!glob("ab*ba", "aba"));
        assert!(glob("*", "x"));
        assert!(overlap("readability-*", "*-naming"));
        assert!(!overlap("readability-*", "modernize-*"));
        assert!(!overlap("*-move", "*-naming"));
        assert!(overlap("a-b", "a-*"));
        assert!(!overlap("a-b", "a-c"));
    }

    /// The table is written under its name, as `Cuno.toml` holds it.
    ///
    /// Mutation: write it under another name or empty; this test fails.
    #[test]
    fn the_table_renders_under_its_name() {
        let imported = import_clang_format("IndentWidth: 2\n").unwrap();
        assert_eq!(
            imported.rendered("fmt"),
            "[fmt]\nindent-width = 2\nstyle = \"llvm\"\n"
        );
    }

    /// A file that uses an alias, is too large, or nests too deep is not
    /// imported: a file from a repository could otherwise expand without
    /// end.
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
        let mut block = String::from("A:\n");
        for level in 0..500 {
            block.push_str(&format!("{}k{level}:\n", " ".repeat(level + 1)));
        }
        assert!(
            import_clang_format(&block)
                .unwrap_err()
                .reason
                .contains("too deep")
        );
    }
}
