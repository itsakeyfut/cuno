//! The site's news (`docs/<lang>/news/`) and its list stay in step: the list
//! in `news/README.md` names every post once, newest first, with the post's
//! own date, label and thumbnail; both languages hold the same posts; a
//! release's post has its `CHANGELOG.md` date and links its commits; and a
//! post is plain Markdown that another site can serve as it is.
//!
//! A post opens with its title, a line giving its date and label, and its
//! thumbnail:
//!
//! ```text
//! # cuno 0.7.0
//!
//! *2026-12-18* `Release`
//!
//! ![cuno 0.7.0](../../../assets/news/cuno-0-7-0/thumbnail.png)
//! ```
//!
//! and the list has an entry per post, its summary under it:
//!
//! ```text
//! - ![cuno 0.7.0](../../../assets/news/cuno-0-7-0/thumbnail.png) [cuno 0.7.0](cuno-0-7-0.md) 2026-12-18 `Release`\
//!   Tests run GoogleTest, Catch2 and doctest suites, ...
//! ```

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Each language and its two labels, release first.
const LANGUAGES: [(&str, [&str; 2]); 2] =
    [("en", ["Release", "Article"]), ("ja", ["リリース", "記事"])];

/// The largest file `assets/news/` may hold: a larger recording goes to a
/// video host and is linked.
const MEDIA_LIMIT: u64 = 2 * 1024 * 1024;

/// The repository, whose commit history a release post links.
const REPOSITORY: &str = "https://github.com/itsakeyfut/cuno";

/// The repository root.
fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn news(lang: &str) -> PathBuf {
    root().join("docs").join(lang).join("news")
}

/// What a post says of itself, or a list line says of it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Entry {
    title: String,
    date: String,
    label: String,
    thumbnail: String,
}

/// The text between `open` and `close` at the start of `text`, and what
/// follows it.
fn between<'a>(text: &'a str, open: &str, close: &str) -> Option<(&'a str, &'a str)> {
    let rest = text.strip_prefix(open)?;
    let end = rest.find(close)?;
    Some((&rest[..end], &rest[end + close.len()..]))
}

/// `![alt](path)` at the start of `text`: the path, and what follows.
fn image(text: &str) -> Option<(&str, &str)> {
    let (_, rest) = between(text, "![", "](")?;
    let end = rest.find(')')?;
    Some((&rest[..end], &rest[end + 1..]))
}

/// `<date> · <label>`.
/// `<date> `<label>``: the label is a code span, which the site shows
/// as a badge.
fn date_and_label(text: &str) -> Option<(String, String)> {
    let (date, label) = text.split_once(' ')?;
    let label = label.strip_prefix('`')?.strip_suffix('`')?;
    Some((date.to_owned(), label.to_owned()))
}

/// The posts of `lang` by file name, each as its first lines say.
fn posts(lang: &str) -> BTreeMap<String, Entry> {
    let mut out = BTreeMap::new();
    for entry in std::fs::read_dir(news(lang)).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if !name.ends_with(".md") || name == "README.md" {
            continue;
        }
        let text = std::fs::read_to_string(&path)
            .unwrap()
            .replace("\r\n", "\n");
        let mut lines = text.lines().filter(|l| !l.is_empty());
        let shape =
            "a post opens with `# <title>`, `*<date>* `<label>`` and `![<alt>](<thumbnail>)`";
        let title = lines.next().and_then(|l| l.strip_prefix("# "));
        let dated = lines
            .next()
            .and_then(|l| between(l, "*", "*"))
            .map(|(date, rest)| format!("{date}{rest}"));
        let thumbnail = lines.next().and_then(image).map(|(p, _)| p);
        let (Some(title), Some((date, label)), Some(thumbnail)) =
            (title, dated.as_deref().and_then(date_and_label), thumbnail)
        else {
            panic!("docs/{lang}/news/{name}: {shape}");
        };
        out.insert(
            name,
            Entry {
                title: title.to_owned(),
                date,
                label,
                thumbnail: thumbnail.to_owned(),
            },
        );
    }
    out
}

/// The list in `news/README.md`: each entry's file and what it says of
/// it, in order. An entry is a line naming the post, ended by a line break
/// (`\`), and its summary on the next line, indented under it.
fn list(lang: &str) -> Vec<(String, Entry)> {
    let text = std::fs::read_to_string(news(lang).join("README.md"))
        .unwrap()
        .replace("\r\n", "\n");
    let lines: Vec<&str> = text.lines().collect();
    let shape = "`- ![<alt>](<thumbnail>) [<title>](<file>) <date> `<label>`\\` and its summary indented on the next line";
    lines
        .iter()
        .enumerate()
        .filter_map(|(at, line)| line.strip_prefix("- !").map(|rest| (at, rest)))
        .map(|(at, rest)| {
            let line = format!("!{rest}");
            let summary = lines
                .get(at + 1)
                .and_then(|next| next.strip_prefix("  "))
                .map(str::trim);
            let parsed = image(&line).and_then(|(thumbnail, rest)| {
                let (title, rest) = between(rest.trim_start(), "[", "](")?;
                let (file, rest) = rest.split_once(')')?;
                let (date, label) = date_and_label(rest.trim().strip_suffix('\\')?)?;
                summary.filter(|s| !s.is_empty())?;
                Some((
                    file.to_owned(),
                    Entry {
                        title: title.to_owned(),
                        date,
                        label,
                        thumbnail: thumbnail.to_owned(),
                    },
                ))
            });
            parsed.unwrap_or_else(|| panic!("docs/{lang}/news/README.md: `{line}` is not {shape}"))
        })
        .collect()
}

/// Whether `date` is `YYYY-MM-DD`.
fn is_a_date(date: &str) -> bool {
    let b = date.as_bytes();
    b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && b.iter()
            .enumerate()
            .all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit())
}

/// Mutation: leave a post out of the list, list a file that is not a
/// post, or leave an entry without its summary; this test fails.
#[test]
fn the_news_list_names_every_post_once() {
    for (lang, _) in LANGUAGES {
        let mut listed: Vec<String> = list(lang).into_iter().map(|(file, _)| file).collect();
        listed.sort();
        let posts: Vec<String> = posts(lang).into_keys().collect();
        assert_eq!(listed, posts, "docs/{lang}/news/README.md");
    }
}

/// Mutations:
/// - swap two lines of the list
/// - change a line's title, date, label or thumbnail from the post's own
/// - give a post a label other than the two, or a date not `YYYY-MM-DD`
///
/// Each makes this test fail.
#[test]
fn the_news_list_is_newest_first_and_matches_each_post() {
    for (lang, labels) in LANGUAGES {
        let posts = posts(lang);
        let list = list(lang);
        for (file, entry) in &list {
            let where_ = format!("docs/{lang}/news/{file}");
            assert!(
                is_a_date(&entry.date),
                "{where_}: `{}` is not YYYY-MM-DD",
                entry.date
            );
            assert!(
                labels.contains(&entry.label.as_str()),
                "{where_}: `{}` is not one of {labels:?}",
                entry.label
            );
            if let Some(post) = posts.get(file) {
                assert_eq!(entry, post, "{where_}: the list and the post differ");
            }
        }
        let dates: Vec<&str> = list.iter().map(|(_, e)| e.date.as_str()).collect();
        let mut newest_first = dates.clone();
        newest_first.sort_by(|a, b| b.cmp(a));
        assert_eq!(
            dates, newest_first,
            "docs/{lang}/news/README.md is not newest first"
        );
    }
}

/// Mutation: give an English post another date, label or thumbnail than
/// the Japanese one, or list the two languages in another order; this
/// test fails.
#[test]
fn both_languages_list_the_same_news() {
    let [(en, en_labels), (ja, ja_labels)] = LANGUAGES;
    let shape = |lang: &str, labels: [&str; 2]| -> Vec<(String, String, usize, String)> {
        list(lang)
            .into_iter()
            .map(|(file, e)| {
                let label = labels
                    .iter()
                    .position(|l| *l == e.label)
                    .unwrap_or(usize::MAX);
                (file, e.date, label, e.thumbnail)
            })
            .collect()
    };
    assert_eq!(shape(en, en_labels), shape(ja, ja_labels));
}

/// The releases in `CHANGELOG.md` that have a post, newest first, each
/// with its date. A patch release has none, so its commits are in the next
/// post's history; release candidates and `[Unreleased]` are not releases.
fn releases(changelog: &str) -> Vec<(String, String)> {
    changelog
        .lines()
        .filter_map(|l| l.strip_prefix("## ["))
        .filter_map(|l| l.split_once("] - "))
        .filter(|(version, _)| !version.contains('-') && version.ends_with(".0"))
        .map(|(version, date)| (version.to_owned(), date.trim().to_owned()))
        .collect()
}

/// Mutation: give a release's post a date other than its `CHANGELOG.md`
/// heading's, link another range of commits than the one from the release
/// before it, or label it an article; this test fails.
#[test]
fn a_release_post_has_its_changelog_date_and_commit_history() {
    let changelog = std::fs::read_to_string(root().join("CHANGELOG.md")).unwrap();
    let releases = releases(&changelog);
    for (lang, [release, _]) in LANGUAGES {
        for (file, post) in posts(lang) {
            let Some(version) = file
                .strip_prefix("cuno-")
                .and_then(|f| f.strip_suffix(".md"))
                .map(|v| v.replace('-', "."))
            else {
                continue;
            };
            let where_ = format!("docs/{lang}/news/{file}");
            assert_eq!(post.label, release, "{where_}");
            let at = releases
                .iter()
                .position(|(v, _)| *v == version)
                .unwrap_or_else(|| {
                    panic!("{where_}: no `## [{version}] - <date>` in CHANGELOG.md")
                });
            assert_eq!(post.date, releases[at].1, "{where_}");
            // The commits since the post's release before it, or every
            // commit up to the first release.
            let history = match releases.get(at + 1) {
                Some((before, _)) => format!("{REPOSITORY}/compare/v{before}...v{version}"),
                None => format!("{REPOSITORY}/commits/v{version}"),
            };
            let text = std::fs::read_to_string(news(lang).join(&file)).unwrap();
            assert!(
                text.contains(&format!("]({history})")),
                "{where_}: no link to {history}"
            );
        }
    }
}

/// Mutation: point a post's thumbnail at a file that does not exist; this
/// test fails.
#[test]
fn every_post_s_thumbnail_exists() {
    for (lang, _) in LANGUAGES {
        for (file, post) in posts(lang) {
            let path = news(lang).join(&post.thumbnail);
            assert!(
                path.is_file(),
                "docs/{lang}/news/{file}: no {}",
                path.display()
            );
        }
    }
}

/// Mutation: open a post with frontmatter, or put a `:::` container, a
/// `<script>` or a `{{` in one; this test fails.
#[test]
fn a_post_is_plain_markdown() {
    for (lang, _) in LANGUAGES {
        for entry in std::fs::read_dir(news(lang)).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_none_or(|e| e != "md") {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            let name = path.display();
            assert!(
                !text.starts_with("---"),
                "{name}: frontmatter is the site's, not Markdown"
            );
            for line in text.lines() {
                for only in [":::", "<script", "{{"] {
                    assert!(
                        !line.contains(only),
                        "{name}: `{only}` is VitePress's, not Markdown: {line}"
                    );
                }
            }
        }
    }
}

/// Mutation: add a 3 MB file under `assets/news/`; this test fails.
#[test]
fn news_media_stay_small() {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).into_iter().flatten() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(&path, out);
            } else {
                out.push(path);
            }
        }
    }
    let mut files = Vec::new();
    walk(&root().join("assets/news"), &mut files);
    for file in files {
        let size = file.metadata().unwrap().len();
        assert!(
            size <= MEDIA_LIMIT,
            "{} is {size} bytes; a recording over 2 MB goes to a video host",
            file.display()
        );
    }
}
