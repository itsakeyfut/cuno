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

/// `text`, a `Cuno.toml` read from `file`, with `name` set to `dependency`
/// at the end of `[dependencies]` (made if missing), or, when `name` is
/// already there, its entry replaced where it stands. Also returns whether
/// it was there.
pub fn set_dependency(
    text: &str,
    file: &Path,
    name: &str,
    dependency: &WrittenDependency,
) -> Result<(String, bool), ConfigError> {
    edit(text, file, |table| {
        let mut entry = toml_edit::InlineTable::new();
        for (key, value) in &dependency.keys {
            entry.insert(*key, value.as_str().into());
        }
        let existed = table.contains_key(name);
        match table.get_mut(name) {
            Some(item) => *item = toml_edit::value(entry),
            None => {
                table.insert(name, toml_edit::value(entry));
            }
        }
        Ok(existed)
    })
}

/// `text`, a `Cuno.toml` read from `file`, without the dependencies
/// `names`. Any of them not in `[dependencies]` is an error, and then none
/// is removed.
pub fn remove_dependencies(
    text: &str,
    file: &Path,
    names: &[String],
) -> Result<String, ConfigError> {
    edit(text, file, |table| {
        if let Some(missing) = names.iter().find(|n| !table.contains_key(n)) {
            return Err(ConfigError {
                message: format!("`{missing}` is not a dependency in {}", file.display()),
                location: None,
                help: Some("cuno tree shows the dependencies".to_owned()),
            });
        }
        // A comment above a removed entry is kept above the entry after it:
        // the editor keeps it as part of the key it stands above.
        let order: Vec<String> = table.iter().map(|(k, _)| k.to_owned()).collect();
        let mut carried = String::new();
        for key in &order {
            let removed = names.contains(key);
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
        Ok(())
    })
    .map(|(text, ())| text)
}

/// `text` with `change` applied to its `[dependencies]`, written back as
/// the file was written: its byte order mark kept, and `\r\n` if it used
/// that, since the editor writes `\n`.
fn edit<T>(
    text: &str,
    file: &Path,
    change: impl FnOnce(&mut toml_edit::Table) -> Result<T, ConfigError>,
) -> Result<(String, T), ConfigError> {
    let unreadable = |e: String| ConfigError {
        message: format!("cannot read {}: {e}", file.display()),
        location: None,
        help: None,
    };
    // The reader's own parse first, so a broken file is reported as every
    // command reports it, with its line and column.
    Doc::parse(text, file)?;
    let (bom, body) = match text.strip_prefix('\u{feff}') {
        Some(body) => ("\u{feff}", body),
        None => ("", text),
    };
    let crlf = body.contains("\r\n");
    let mut doc: toml_edit::DocumentMut = body
        .parse()
        .map_err(|e: toml_edit::TomlError| unreadable(e.to_string()))?;
    let dependencies = doc
        .entry("dependencies")
        .or_insert_with(|| toml_edit::Item::Table(toml_edit::Table::new()));
    let Some(table) = dependencies.as_table_mut() else {
        return Err(unreadable("`[dependencies]` is not a table".to_owned()));
    };
    let result = change(table)?;
    let mut out = doc.to_string().replace("\r\n", "\n");
    if crlf {
        out = out.replace('\n', "\r\n");
    }
    Ok((format!("{bom}{out}"), result))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn git(url: &str, tag: &str) -> WrittenDependency {
        WrittenDependency {
            keys: vec![("git", url.to_owned()), ("tag", tag.to_owned())],
        }
    }

    /// A dependency is added at the end of `[dependencies]`, which is made
    /// when missing; one already there is replaced where it stands; the
    /// rest of the file, its comments, order, line endings and mark, stay.
    ///
    /// Mutation: drop a comment, write `\n` into a CRLF file, lose the
    /// mark, add a second entry for a name already there, or append rather
    /// than replace in place; this test fails.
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
