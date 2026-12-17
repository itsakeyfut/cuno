//! Editing `[dependencies]` in a `Cuno.toml`'s text for `cuno add` and
//! `cuno remove` (`docs/en/specs/commands.md`, "`cuno add`"): every other key,
//! comment and the order kept as they were, and the line endings and byte
//! order mark the file was written with.

use std::path::Path;

use crate::ConfigError;
use crate::read::Doc;

/// A dependency as `cuno add` writes it: its keys, in order, each a string.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WrittenDependency {
    /// `git`, `tag`, `url`, `path`, `version` and so on, in the order
    /// written.
    pub keys: Vec<(&'static str, String)>,
}

/// The keys that say where a dependency comes from: the ones `cuno add`
/// replaces in an entry already there (`docs/en/specs/commands.md`,
/// "`cuno add`").
const SOURCE_KEYS: &[&str] = &["git", "tag", "rev", "branch", "url", "path"];

/// Returns `text`, a `Cuno.toml` read from `file`, with `name` set to
/// `dependency` at the end of `[dependencies]` (created if missing). When
/// `name` is already there, its source keys are replaced in place, in
/// whatever form the entry is written. Its other keys are kept, and
/// `version` is replaced only when `dependency` has one. Also returns
/// whether `name` was already there.
pub fn set_dependency(
    text: &str,
    file: &Path,
    name: &str,
    dependency: &WrittenDependency,
) -> Result<(String, bool), ConfigError> {
    edit(text, file, "dependencies", |table| {
        let existed = table.contains_key(name);
        // A version alone, over an entry written as a string: in place,
        // with its comments and spacing (`docs/en/specs/commands.md`,
        // "`cuno add`").
        if let [("version", version)] = dependency.keys.as_slice()
            && let Some(old) = table.get_mut(name).and_then(|item| item.as_value_mut())
            && old.is_str()
        {
            let decor = old.decor().clone();
            *old = toml_edit::Value::from(version.as_str());
            *old.decor_mut() = decor;
            return Ok(existed);
        }
        if let Some(entry) = table
            .get_mut(name)
            .and_then(|item| item.as_table_like_mut())
        {
            let stale: Vec<&str> = SOURCE_KEYS
                .iter()
                .copied()
                .filter(|key| !dependency.keys.iter().any(|(k, _)| k == key))
                .collect();
            remove_keeping_comments(entry, &stale);
            for (key, value) in &dependency.keys {
                match entry.get_mut(key).and_then(|item| item.as_value_mut()) {
                    // In place, with the spacing and comment it had.
                    Some(old) => {
                        let decor = old.decor().clone();
                        *old = written(key, value);
                        *old.decor_mut() = decor;
                    }
                    None => {
                        entry.insert(key, toml_edit::Item::Value(written(key, value)));
                    }
                }
            }
            // An inline entry holds no comment inside it, so its spacing
            // is reset to the plain form; removing a key would otherwise
            // leave the spacing broken.
            if let Some(inline) = table.get_mut(name).and_then(|i| i.as_inline_table_mut()) {
                inline.fmt();
            }
            return Ok(existed);
        }
        // A version alone is written as the string it is: `name = "1.2"`
        // (`docs/en/specs/commands.md`, "`cuno add`").
        if let [("version", version)] = dependency.keys.as_slice() {
            table.insert(name, toml_edit::value(version.as_str()));
            return Ok(existed);
        }
        let mut entry = toml_edit::InlineTable::new();
        for (key, value) in &dependency.keys {
            entry.insert(*key, written(key, value));
        }
        table.insert(name, toml_edit::value(entry));
        Ok(existed)
    })
}

/// `value` as `key` is written: `system` as a boolean, every other key as
/// a string.
fn written(key: &str, value: &str) -> toml_edit::Value {
    match key {
        "system" => toml_edit::Value::from(value == "true"),
        _ => toml_edit::Value::from(value),
    }
}

/// Returns `text`, a `.cuno/config.toml` read from `file`, with
/// `[vendor] dir` set to `dir` and its other lines and comments kept
/// (`docs/en/specs/commands.md`, "`cuno vendor`").
pub fn set_vendor_dir(text: &str, file: &Path, dir: &str) -> Result<String, ConfigError> {
    let (text, ()) = edit(text, file, "vendor", |table| {
        match table.get_mut("dir").and_then(|item| item.as_value_mut()) {
            Some(old) => {
                let decor = old.decor().clone();
                *old = toml_edit::Value::from(dir);
                *old.decor_mut() = decor;
            }
            None => {
                table.insert("dir", toml_edit::value(dir));
            }
        }
        Ok(())
    })?;
    Ok(text)
}

/// Returns `text`, a `Cuno.toml` read from `file`, without the
/// dependencies `names`. If any of them is not in `[dependencies]`, this
/// is an error and none is removed.
pub fn remove_dependencies(
    text: &str,
    file: &Path,
    names: &[String],
) -> Result<String, ConfigError> {
    edit(text, file, "dependencies", |table| {
        if let Some(missing) = names.iter().find(|n| !table.contains_key(n)) {
            return Err(ConfigError {
                message: format!("`{missing}` is not a dependency in {}", file.display()),
                location: None,
                help: Some("cuno tree shows the dependencies".to_owned()),
                quoted: Vec::new(),
            });
        }
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        remove_keeping_comments(table, &names);
        Ok(())
    })
    .map(|(text, ())| text)
}

/// Removes the keys `names` from `table`. A comment above a removed key is
/// moved to the key after it, because the editor stores such a comment as
/// part of the key below it.
fn remove_keeping_comments(table: &mut dyn toml_edit::TableLike, names: &[&str]) {
    let order: Vec<String> = table.iter().map(|(k, _)| k.to_owned()).collect();
    let mut carried = String::new();
    for key in &order {
        let removed = names.contains(&key.as_str());
        let Some(mut k) = table.key_mut(key) else {
            continue;
        };
        let decor = k.leaf_decor_mut();
        let own = decor
            .prefix()
            .and_then(|p| p.as_str())
            .unwrap_or_default()
            .to_owned();
        if removed {
            carried.push_str(&own);
        } else if !carried.is_empty() {
            decor.set_prefix(format!("{carried}{own}"));
            carried.clear();
        }
    }
    for name in names {
        table.remove(name);
    }
}

/// Returns `text` with `change` applied to its table `name`
/// (`[dependencies]`), whether written as a table or inline. The result
/// keeps the file's byte order mark, and uses `\r\n` when most of its lines
/// end that way, since the editor writes `\n`.
fn edit<T>(
    text: &str,
    file: &Path,
    name: &str,
    change: impl FnOnce(&mut dyn toml_edit::TableLike) -> Result<T, ConfigError>,
) -> Result<(String, T), ConfigError> {
    let unreadable = |e: String| ConfigError {
        message: format!("cannot read {}: {e}", file.display()),
        location: None,
        help: None,
        quoted: Vec::new(),
    };
    // The reader's own parse first, so a broken file is reported as every
    // command reports it, with its line and column; the editor's own parse
    // of the same text then cannot fail.
    Doc::parse(text, file)?;
    let (bom, body) = match text.strip_prefix('\u{feff}') {
        Some(body) => ("\u{feff}", body),
        None => ("", text),
    };
    let crlf_lines = body.matches("\r\n").count();
    let crlf = crlf_lines > body.matches('\n').count() - crlf_lines;
    let mut doc: toml_edit::DocumentMut = body
        .parse()
        .map_err(|e: toml_edit::TomlError| unreadable(e.to_string()))?;
    let dependencies = doc
        .entry(name)
        .or_insert_with(|| toml_edit::Item::Table(toml_edit::Table::new()));
    let Some(table) = dependencies.as_table_like_mut() else {
        return Err(unreadable(format!(
            "`{name}` is neither a table nor an inline table"
        )));
    };
    let result = change(table)?;
    // An inline `dependencies` holds no comment, so its spacing can be
    // reset to the plain form; adding an entry at its end would otherwise
    // leave the spacing broken.
    if let Some(inline) = dependencies.as_inline_table_mut() {
        inline.fmt();
    }
    let mut out = doc.to_string().replace("\r\n", "\n");
    if crlf {
        out = out.replace('\n', "\r\n");
    }
    Ok((format!("{bom}{out}"), result))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `[vendor] dir` is written into an empty config, added beside what a
    /// config holds, and replaced in place with its comment and the rest
    /// kept (`docs/en/specs/commands.md`, "`cuno vendor`").
    ///
    /// Mutation: drop the comment of an existing `dir`, or rewrite the other
    /// lines; this test fails.
    #[test]
    fn the_vendor_dir_is_written_keeping_the_rest() {
        let file = Path::new(".cuno/config.toml");
        assert_eq!(
            set_vendor_dir("", file, "vendor").unwrap(),
            "[vendor]\ndir = \"vendor\"\n"
        );
        assert_eq!(
            set_vendor_dir("# mine\n[term]\ncolor = \"never\"\n", file, "vendor").unwrap(),
            "# mine\n[term]\ncolor = \"never\"\n\n[vendor]\ndir = \"vendor\"\n"
        );
        assert_eq!(
            set_vendor_dir("[vendor]\ndir = \"third_party\" # here\n", file, "vendor").unwrap(),
            "[vendor]\ndir = \"vendor\" # here\n"
        );
    }

    fn git(url: &str, tag: &str) -> WrittenDependency {
        WrittenDependency {
            keys: vec![("git", url.to_owned()), ("tag", tag.to_owned())],
        }
    }

    /// A dependency is added at the end of `[dependencies]`, which is made
    /// when missing; one already there is replaced where it stands; the
    /// rest of the file, its comments, order, line endings and mark, stay.
    ///
    /// Mutations:
    /// - drop a comment
    /// - write `\n` into a CRLF file
    /// - lose the mark
    /// - add a second entry for a name already there
    /// - append rather than replace in place
    ///
    /// Each makes this test fail.
    #[test]
    fn a_dependency_is_set_keeping_the_rest() {
        let file = Path::new("Cuno.toml");
        let text = "# the app\n[package]\nname = \"app\" # its name\nversion = \"0.1.0\"\n\n[dependencies]\n# first\nb = { path = \"../b\" }\nc = { path = \"../c\" }\n\n[build]\ndefines = [\"X\"]\n";
        let (added, existed) =
            set_dependency(text, file, "fmt", &git("https://x/f.git", "v1")).unwrap();
        assert!(!existed);
        assert_eq!(
            added,
            "# the app\n[package]\nname = \"app\" # its name\nversion = \"0.1.0\"\n\n[dependencies]\n# first\nb = { path = \"../b\" }\nc = { path = \"../c\" }\nfmt = { git = \"https://x/f.git\", tag = \"v1\" }\n\n[build]\ndefines = [\"X\"]\n"
        );
        let (replaced, existed) =
            set_dependency(&added, file, "b", &git("https://x/b.git", "v2")).unwrap();
        assert!(existed);
        assert!(
            replaced.contains("# first\nb = { git = \"https://x/b.git\", tag = \"v2\" }\nc = "),
            "{replaced}"
        );

        let (made, _) = set_dependency(
            "[package]\r\nname = \"app\"\r\n",
            file,
            "fmt",
            &git("u", "t"),
        )
        .unwrap();
        assert_eq!(
            made,
            "[package]\r\nname = \"app\"\r\n\r\n[dependencies]\r\nfmt = { git = \"u\", tag = \"t\" }\r\n"
        );
        let (marked, _) =
            set_dependency("\u{feff}[package]\n", file, "fmt", &git("u", "t")).unwrap();
        assert!(marked.starts_with("\u{feff}[package]\n"), "{marked:?}");
    }

    /// An entry already there keeps the form it is written in, its
    /// comments and the keys that are not its source, `version` among
    /// them unless a new one is given: as a sub-table, inline, or inside an
    /// inline `dependencies = { … }`.
    ///
    /// Mutations:
    /// - replace the whole entry
    /// - drop a key that is not a source
    /// - keep an old source key
    /// - refuse an inline `dependencies`
    ///
    /// Each makes this test fail.
    #[test]
    fn an_entry_already_there_keeps_its_form() {
        let file = Path::new("Cuno.toml");
        let path = |p: &str| WrittenDependency {
            keys: vec![("path", p.to_owned())],
        };
        let sub = "[dependencies.fmt]\n# why\ngit = \"u\" # the repo\ntag = \"v1\"\nversion = \"1\"\nfeatures = [\"a\"]\n";
        let (out, existed) = set_dependency(sub, file, "fmt", &path("../fmt")).unwrap();
        assert!(existed);
        assert_eq!(
            out,
            "[dependencies.fmt]\n# why\nversion = \"1\"\nfeatures = [\"a\"]\npath = \"../fmt\"\n"
        );
        let inline = "[dependencies]\nfmt = { path = \"a\", version = \"1\" } # kept\n";
        let (out, _) = set_dependency(inline, file, "fmt", &path("b")).unwrap();
        assert_eq!(
            out,
            "[dependencies]\nfmt = { path = \"b\", version = \"1\" } # kept\n"
        );
        let with_version = WrittenDependency {
            keys: vec![("path", "b".to_owned()), ("version", "2".to_owned())],
        };
        let (out, _) = set_dependency(inline, file, "fmt", &with_version).unwrap();
        assert_eq!(
            out,
            "[dependencies]\nfmt = { path = \"b\", version = \"2\" } # kept\n"
        );
        let top = "dependencies = { a = { path = \"a\" } }\n[package]\nname = \"app\"\n";
        let (out, _) = set_dependency(top, file, "b", &path("b")).unwrap();
        assert_eq!(
            out,
            "dependencies = { a = { path = \"a\" }, b = { path = \"b\" } }\n[package]\nname = \"app\"\n"
        );
        assert_eq!(
            remove_dependencies(&out, file, &["a".to_owned()]).unwrap(),
            "dependencies = { b = { path = \"b\" } }\n[package]\nname = \"app\"\n"
        );
    }

    /// A file whose lines mostly end in `\n` is written with `\n`, and one
    /// whose lines mostly end in `\r\n` with `\r\n`.
    ///
    /// Mutation: write `\r\n` when any line has it; this test fails.
    #[test]
    fn line_endings_follow_most_of_the_file() {
        let file = Path::new("Cuno.toml");
        let dependency = WrittenDependency {
            keys: vec![("path", "p".to_owned())],
        };
        let (out, _) = set_dependency(
            "[package]\nname = \"app\"\r\nversion = \"0.1.0\"\n",
            file,
            "p",
            &dependency,
        )
        .unwrap();
        assert!(!out.contains('\r'), "{out:?}");
    }

    /// Removing takes each name out and keeps the rest; a name that is not
    /// a dependency removes nothing and is an error.
    ///
    /// Mutation: remove the names found before the missing one, or another
    /// entry; this test fails.
    #[test]
    fn dependencies_are_removed_all_or_none() {
        let file = Path::new("Cuno.toml");
        let text = "[dependencies]\n# keep\na = { path = \"a\" }\nb = { path = \"b\" }\nc = { path = \"c\" }\n";
        assert_eq!(
            remove_dependencies(text, file, &["a".to_owned(), "c".to_owned()]).unwrap(),
            "[dependencies]\n# keep\nb = { path = \"b\" }\n"
        );
        let error =
            remove_dependencies(text, file, &["a".to_owned(), "zz".to_owned()]).unwrap_err();
        assert_eq!(error.message, "`zz` is not a dependency in Cuno.toml");
    }
}
