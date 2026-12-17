//! Reading a TOML file with positions: deserializing it while collecting the
//! keys nothing read, and finding where a key is written, so that every
//! warning and error can point at its line (`docs/en/specs/manifest.md`,
//! "Unknown keys").

use std::path::Path;

use serde::de::DeserializeOwned;
use toml::de::{DeTable, DeValue};

use crate::{ConfigError, ConfigWarning, Location};

/// A configuration file being read.
pub(crate) struct Doc<'a> {
    pub text: &'a str,
    /// The file as shown in messages.
    pub file: &'a Path,
    table: toml::Spanned<DeTable<'a>>,
}

impl<'a> Doc<'a> {
    /// Parses `text`, or returns the syntax error with its position.
    pub fn parse(text: &'a str, file: &'a Path) -> Result<Doc<'a>, ConfigError> {
        let table = DeTable::parse(text).map_err(|e| toml_error(text, file, &e))?;
        Ok(Doc { text, file, table })
    }

    /// Deserializes the file as `T`, and returns the dotted path of every
    /// key `T` has no field for, in file order. A value of the wrong type is
    /// an error at its position.
    pub fn deserialize<T: DeserializeOwned>(&self) -> Result<(T, Vec<String>), ConfigError> {
        let de = toml::de::Deserializer::parse(self.text)
            .map_err(|e| toml_error(self.text, self.file, &e))?;
        let mut unknown = Vec::new();
        let value = serde_ignored::deserialize(de, |path| {
            let mut parts = Vec::new();
            segments(&path, &mut parts);
            unknown.push(dotted(&parts));
        })
        .map_err(|e| toml_error(self.text, self.file, &e))?;
        // In the order they are written, whatever order serde visited them.
        unknown.sort_by_key(|path| self.key_offset(path).unwrap_or(0));
        Ok((value, unknown))
    }

    /// Where the key at the dotted `path` is written (`bin.0.name` for the
    /// first `[[bin]]`'s `name`; a key that is not bare is quoted, as
    /// [`key`] writes it), or the start of the file when the key is not
    /// written.
    pub fn locate(&self, path: &str) -> Location {
        let offset = self.key_offset(path).unwrap_or(0);
        Location::at(self.file, self.text, offset)
    }

    fn key_offset(&self, path: &str) -> Option<usize> {
        let mut table = self.table.get_ref();
        let mut offset = None;
        let parts = split(path);
        let mut parts = parts.iter().map(String::as_str).peekable();
        while let Some(part) = parts.next() {
            let (key, mut value) = table.get_key_value(part)?;
            offset = Some(key.span().start);
            // Through arrays of tables, by index.
            while let DeValue::Array(items) = value.get_ref() {
                let Some(index) = parts.peek().and_then(|p| p.parse::<usize>().ok()) else {
                    break;
                };
                parts.next();
                value = items.get(index)?;
                offset = Some(value.span().start);
            }
            match value.get_ref() {
                DeValue::Table(inner) => table = inner,
                _ if parts.peek().is_none() => {}
                _ => return None,
            }
        }
        offset
    }

    /// A warning about the key at `path`.
    pub fn warning(&self, path: &str, message: String) -> ConfigWarning {
        ConfigWarning {
            meant: None,
            message,
            location: Some(self.locate(path)),
        }
    }

    /// An error about the key at `path`.
    pub fn error(&self, path: &str, message: String, help: Option<String>) -> ConfigError {
        ConfigError {
            message,
            location: Some(self.locate(path)),
            help,
            quoted: Vec::new(),
        }
    }

    /// The warning for a key cuno does not know.
    pub fn unknown(&self, path: &str) -> ConfigWarning {
        self.warning(
            path,
            format!("unknown key `{path}` in {}, ignored", self.file.display()),
        )
    }

    /// The warnings for `unknown`, the keys nothing read. `keys` gives the
    /// keys a table knows, by the table's path. An unknown key close to a
    /// known one is a misspelling: its warning names the key meant, which
    /// makes it an error when the file is the user's
    /// ([`crate::refuse_misspelt`]). A key close to none may be known to a
    /// newer cuno, so it is only a warning (`docs/en/specs/manifest.md`,
    /// "Unknown keys").
    pub fn unknowns(
        &self,
        unknown: &[String],
        keys: fn(&[&str]) -> Vec<&'static str>,
    ) -> Vec<ConfigWarning> {
        let mut warnings = Vec::new();
        for path in unknown {
            let parts = split(path);
            let Some((last, parent)) = parts.split_last() else {
                continue;
            };
            let parent: Vec<&str> = parent.iter().map(String::as_str).collect();
            warnings.push(match closest(last, &keys(&parent)) {
                Some(meant) => ConfigWarning {
                    message: format!("unknown key `{path}` in {}", self.file.display()),
                    location: Some(self.locate(path)),
                    meant: Some(meant.to_owned()),
                },
                None => self.unknown(path),
            });
        }
        warnings
    }
}

/// The keys a struct deriving `Deserialize` reads, as serde names them.
/// A misspelt key in its table is compared with these. They are taken from
/// the struct so that the list cannot fall behind a key added to it.
pub(crate) fn fields_of<T: DeserializeOwned>() -> Vec<&'static str> {
    use serde::de::{self, Visitor};

    #[derive(Debug)]
    struct Found(Option<&'static [&'static str]>);
    impl std::fmt::Display for Found {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("not a struct")
        }
    }
    impl std::error::Error for Found {}
    impl de::Error for Found {
        fn custom<M: std::fmt::Display>(_: M) -> Self {
            Found(None)
        }
    }
    /// A deserializer that handles only the first call a derived struct
    /// makes, `deserialize_struct`, and returns its field names.
    struct Probe;
    impl<'de> de::Deserializer<'de> for Probe {
        type Error = Found;
        fn deserialize_any<V: Visitor<'de>>(self, _: V) -> Result<V::Value, Found> {
            Err(Found(None))
        }
        fn deserialize_struct<V: Visitor<'de>>(
            self,
            _: &'static str,
            fields: &'static [&'static str],
            _: V,
        ) -> Result<V::Value, Found> {
            Err(Found(Some(fields)))
        }
        serde::forward_to_deserialize_any! {
            bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
            bytes byte_buf option unit unit_struct newtype_struct seq tuple
            tuple_struct map enum identifier ignored_any
        }
    }
    match T::deserialize(Probe) {
        Err(Found(Some(fields))) => fields.to_vec(),
        _ => Vec::new(),
    }
}

/// The key of `known` that `written` most likely misspells: the nearest
/// within one edit for a key of four or five characters, two for a longer
/// one, compared without case (`docs/en/specs/manifest.md`,
/// "Unknown keys"). `None` when none is that near, or when `known` holds
/// `written` itself.
pub(crate) fn closest<'k>(written: &str, known: &[&'k str]) -> Option<&'k str> {
    // A key its table knows by that very name is one this file may not
    // write (`index.path` outside the user's own config), not a
    // misspelling. Nor is a key of three characters or fewer, since one
    // edit turns it into too many other words (`lb` to `lib`, `rtt` to
    // `rtti`).
    let length = written.chars().count();
    if known.contains(&written) || length < 4 {
        return None;
    }
    let limit = if length <= 5 { 1 } else { 2 };
    let written = written.to_lowercase();
    (known.iter())
        .map(|k| (k, k.to_lowercase()))
        // When one key is a prefix of the other, they are different words
        // that a newer cuno may add (`libs` beside `lib`, `tests` beside
        // `test`), not a misspelling.
        .filter(|(_, k)| {
            *k == written || (!written.starts_with(k.as_str()) && !k.starts_with(written.as_str()))
        })
        .map(|(k, lower)| (distance(&written, &lower), *k))
        .filter(|(d, _)| *d <= limit)
        .min_by_key(|(d, _)| *d)
        .map(|(_, k)| k)
}

/// The edits that turn `a` into `b`: inserting, deleting or replacing a
/// character, or swapping two adjacent ones, each counting one (the
/// restricted Damerau–Levenshtein distance).
fn distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut d = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for (i, row) in d.iter_mut().enumerate() {
        row[0] = i;
    }
    for (j, cell) in d[0].iter_mut().enumerate() {
        *cell = j;
    }
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            let mut best = (d[i - 1][j] + 1)
                .min(d[i][j - 1] + 1)
                .min(d[i - 1][j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                best = best.min(d[i - 2][j - 2] + 1);
            }
            d[i][j] = best;
        }
    }
    d[a.len()][b.len()]
}

/// `segment` as one part of a dotted path: bare when TOML would write it
/// bare, else quoted, so a key such as `"a.b"` stays one part.
pub(crate) fn key(segment: &str) -> String {
    let bare = !segment.is_empty()
        && segment
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if bare {
        segment.to_owned()
    } else {
        format!("{segment:?}")
    }
}

fn dotted(parts: &[String]) -> String {
    parts.iter().map(|p| key(p)).collect::<Vec<_>>().join(".")
}

/// The parts of a dotted path written by [`dotted`].
fn split(path: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut chars = path.chars().peekable();
    while chars.peek().is_some() {
        let mut part = String::new();
        if chars.peek() == Some(&'"') {
            chars.next();
            while let Some(c) = chars.next() {
                match c {
                    '"' => break,
                    '\\' => part.extend(chars.next()),
                    c => part.push(c),
                }
            }
            chars.next(); // the `.` after it
        } else {
            for c in chars.by_ref() {
                if c == '.' {
                    break;
                }
                part.push(c);
            }
        }
        parts.push(part);
    }
    parts
}

/// The keys and indices of a path serde_ignored reports, without its marks
/// for an `Option` or newtype layer, which are not keys.
fn segments(path: &serde_ignored::Path<'_>, out: &mut Vec<String>) {
    use serde_ignored::Path;
    match path {
        Path::Root => {}
        Path::Seq { parent, index } => {
            segments(parent, out);
            out.push(index.to_string());
        }
        Path::Map { parent, key } => {
            segments(parent, out);
            out.push(key.clone());
        }
        Path::Some { parent }
        | Path::NewtypeStruct { parent }
        | Path::NewtypeVariant { parent } => segments(parent, out),
    }
}

fn toml_error(text: &str, file: &Path, error: &toml::de::Error) -> ConfigError {
    ConfigError {
        message: format!("{} in {}", error.message(), file.display()),
        location: Some(Location::at(
            file,
            text,
            error.span().map_or(0, |span| span.start),
        )),
        help: None,
        quoted: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ignoring case, a key of four or five characters one edit from a
    /// known key is a misspelling of it, and so is a longer key two edits
    /// from one. These are not misspellings: a key of three characters or
    /// fewer, a key that is a prefix of a known key or has one as a prefix
    /// (a newer cuno's `tests` beside `test`), and a key its table knows
    /// itself (`docs/en/specs/manifest.md`, "Unknown keys").
    ///
    /// Mutations:
    /// - count a swap as two edits
    /// - compare with case
    /// - use one threshold for every length
    /// - match a short key
    /// - match a key a known one begins
    /// - suggest a key for itself
    ///
    /// Each makes this test fail.
    #[test]
    fn a_key_is_a_misspelling_of_the_nearest_close_one() {
        let known = [
            "dependencies",
            "build",
            "lib",
            "test",
            "path",
            "rtti",
            "warnings",
        ];
        assert_eq!(closest("depedencies", &known), Some("dependencies"));
        assert_eq!(closest("biuld", &known), Some("build"));
        assert_eq!(closest("Build", &known), Some("build"));
        assert_eq!(closest("tset", &known), Some("test"));
        assert_eq!(closest("wanrings", &known), Some("warnings"));
        assert_eq!(closest("bulid", &known), Some("build"));
        assert_eq!(closest("bxild", &known), Some("build"));
        assert_eq!(closest("bxilx", &known), None);
        assert_eq!(closest("lb", &known), None);
        assert_eq!(closest("rtt", &known), None);
        assert_eq!(closest("libs", &known), None);
        assert_eq!(closest("tests", &known), None);
        assert_eq!(closest("future-table", &known), None);
        assert_eq!(closest("path", &known), None);
    }

    /// A derived struct's keys are its fields as serde names them, renamed
    /// ones included.
    ///
    /// Mutation: give no fields, or the Rust names; this test fails.
    #[test]
    fn a_struct_s_keys_are_its_serde_fields() {
        #[derive(serde::Deserialize)]
        #[serde(rename_all = "kebab-case")]
        #[allow(dead_code)]
        struct Shape {
            warnings_as_errors: Option<bool>,
            name: Option<String>,
        }
        assert_eq!(fields_of::<Shape>(), ["warnings-as-errors", "name"]);
    }
    use serde::Deserialize;

    #[derive(Deserialize)]
    #[allow(dead_code)]
    struct Shape {
        build: Option<Build>,
        bin: Option<Vec<Bin>>,
    }
    #[derive(Deserialize)]
    #[allow(dead_code)]
    struct Build {
        rtti: Option<bool>,
    }
    #[derive(Deserialize)]
    #[allow(dead_code)]
    struct Bin {
        name: Option<String>,
    }

    const TEXT: &str =
        "[build]\nwanings = 1\n\n[[bin]]\nname = \"a\"\n\n[[bin]]\nname = \"b\"\nnmae = 2\n";

    /// Mutation: keep the `?` of an `Option` in the path, stop collecting the
    /// keys nothing read, or list them in another order than the file's; this
    /// test fails.
    #[test]
    fn keys_nothing_reads_are_listed_by_dotted_path() {
        let doc = Doc::parse(TEXT, Path::new("Cuno.toml")).unwrap();
        let (_, unknown): (Shape, _) = doc.deserialize().unwrap();
        assert_eq!(unknown, ["build.wanings", "bin.1.nmae"]);
    }

    /// Mutation: point at the table instead of the key, ignore the index
    /// into an array of tables, or count from another place; this test
    /// fails.
    #[test]
    fn a_key_is_located_where_it_is_written() {
        let doc = Doc::parse(TEXT, Path::new("Cuno.toml")).unwrap();
        let line = |path| doc.locate(path).line;
        assert_eq!(line("build.wanings"), 2);
        assert_eq!(line("bin.0.name"), 5);
        assert_eq!(line("bin.1.name"), 8);
        assert_eq!(line("bin.1.nmae"), 9);
        assert_eq!(line("bin"), 4);
        assert_eq!(line("nothing.here"), 1);
        assert_eq!(
            doc.unknown("build.wanings").lines(),
            "unknown key `build.wanings` in Cuno.toml, ignored\n --> Cuno.toml:2:1"
        );
    }

    /// Mutation: split a quoted key at its dot, drop a key named `?`, or
    /// write a bare key quoted; this test fails.
    #[test]
    fn keys_that_are_not_bare_stay_one_part() {
        let text = "[build]
\"a.b\" = 1
\"?\" = 2
plain-key = 3
";
        let doc = Doc::parse(text, Path::new("Cuno.toml")).unwrap();
        let (_, unknown): (Shape, _) = doc.deserialize().unwrap();
        assert_eq!(unknown, ["build.\"a.b\"", "build.\"?\"", "build.plain-key"]);
        let lines: Vec<usize> = unknown.iter().map(|p| doc.locate(p).line).collect();
        assert_eq!(lines, [2, 3, 4]);
        assert_eq!(
            split("platform.\"a.b\".build"),
            ["platform", "a.b", "build"]
        );
        assert_eq!(key("say \"hi\""), "\"say \\\"hi\\\"\"");
        assert_eq!(split(&key("say \"hi\"")), ["say \"hi\""]);
    }

    /// Mutation: lose the position of a syntax or type error; this test
    /// fails.
    #[test]
    fn syntax_and_type_errors_point_at_their_place() {
        let err = Doc::parse("[build]\nrtti = \n", Path::new("Cuno.toml"))
            .err()
            .unwrap();
        assert_eq!(err.location.unwrap().line, 2, "{}", err.message);
        let doc = Doc::parse("\n[build]\nrtti = \"yes\"\n", Path::new("Cuno.toml")).unwrap();
        let err = doc.deserialize::<Shape>().err().unwrap();
        assert_eq!(err.location.as_ref().unwrap().line, 3);
        assert!(err.message.contains("Cuno.toml"), "{}", err.message);
    }
}
