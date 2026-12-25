//! The site's sidebar (`site/toc.json`) and the documents stay in step: every
//! published page is in it, everything in it exists, both languages list the
//! same pages, and the two indexes a reader on GitHub sees (the guides index
//! and the specs index) follow the same order.
//!
//! The sidebar lists pages by their path under `docs/<lang>/`. Everything
//! under `docs/{en,ja}/` is published except `index.md`, the home page. The
//! news posts under `news/` are published with no sidebar: their list is
//! `news/README.md`, which `tests/site_news.rs` holds.

use std::path::{Path, PathBuf};

const LANGUAGES: [&str; 2] = ["en", "ja"];

/// The repository root.
fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

/// The pages the sidebar lists for `lang`, in order.
fn sidebar(lang: &str) -> Vec<String> {
    let text = std::fs::read_to_string(root().join("site/toc.json")).unwrap();
    let toc: serde_json::Value = serde_json::from_str(&text).unwrap();
    let sections = toc[lang]
        .as_array()
        .unwrap_or_else(|| panic!("no `{lang}` in toc.json"));
    sections
        .iter()
        .flat_map(|section| section["items"].as_array().unwrap())
        .map(|item| item["link"].as_str().unwrap().to_owned())
        .collect()
}

/// Every `.md` file under `dir`, as a path relative to `base` with `/`.
fn markdown_files(base: &Path, dir: &Path, out: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path: PathBuf = entry.unwrap().path();
        if path.is_dir() {
            markdown_files(base, &path, out);
        } else if path.extension().is_some_and(|e| e == "md") {
            let relative = path.strip_prefix(base).unwrap();
            out.push(relative.to_string_lossy().replace('\\', "/"));
        }
    }
}

/// The pages of one language the sidebar lists: everything but the home
/// page and the news.
fn pages(lang: &str) -> Vec<String> {
    let base = root().join("docs").join(lang);
    let mut out = Vec::new();
    markdown_files(&base, &base, &mut out);
    out.retain(|page| page != "index.md" && !page.starts_with("news/"));
    out.sort();
    out
}

/// The targets of the Markdown links in `text`, in order.
fn links(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("](") {
        rest = &rest[start + 2..];
        let end = rest.find(')').unwrap();
        out.push(&rest[..end]);
        rest = &rest[end..];
    }
    out
}

/// Mutation: delete the entry for `guides/compilers.md` from either
/// language in `site/toc.json`; this test fails.
#[test]
fn every_published_page_is_in_the_sidebar() {
    for lang in LANGUAGES {
        let listed = sidebar(lang);
        let missing: Vec<_> = pages(lang)
            .into_iter()
            .filter(|page| !listed.contains(page))
            .collect();
        assert!(
            missing.is_empty(),
            "docs/{lang}/ pages missing from site/toc.json: {missing:?}"
        );
    }
}

/// Mutation: change one link in `site/toc.json` to `specs/nowhere.md`;
/// this test fails.
#[test]
fn every_page_in_the_sidebar_exists() {
    for lang in LANGUAGES {
        let published = pages(lang);
        for page in sidebar(lang) {
            assert!(
                published.contains(&page),
                "site/toc.json lists `{page}` for `{lang}`, which is not a page in docs/{lang}/"
            );
        }
    }
}

/// Mutation: swap two entries in the `ja` list of `site/toc.json`; this
/// test fails.
#[test]
fn both_languages_list_the_same_pages_in_the_same_order() {
    assert_eq!(sidebar("en"), sidebar("ja"));
}

/// The specs index lists every spec page, in the sidebar's order, so a
/// reader on GitHub, who has no sidebar, finds each of them from it.
///
/// Mutation: delete the `testing.md` line from `docs/ja/specs/README.md`;
/// this test fails.
#[test]
fn the_specs_index_follows_the_sidebar() {
    for lang in LANGUAGES {
        let text = std::fs::read_to_string(root().join("docs").join(lang).join("specs/README.md"))
            .unwrap();
        let written: Vec<String> = links(&text)
            .into_iter()
            .filter(|link| !link.contains('/') && !link.contains('#') && link.ends_with(".md"))
            .map(|link| format!("specs/{link}"))
            .collect();
        let listed: Vec<String> = sidebar(lang)
            .into_iter()
            .filter(|page| {
                page.starts_with("specs/")
                    && page != "specs/README.md"
                    && page != "specs/commands.md"
            })
            .collect();
        // The list is the first mention of each page; the README links some
        // of them again further on. `commands.md` leads the sidebar's
        // reference section on its own, ahead of the specs index.
        let mut seen = Vec::new();
        for page in written {
            if page != "specs/commands.md" && !seen.contains(&page) {
                seen.push(page);
            }
        }
        let written = seen;
        assert_eq!(written, listed, "docs/{lang}/specs/README.md");
    }
}

/// The guides index is the reading order the sidebar's guides follow
/// (docs/en/guides/README.md).
///
/// Mutation: swap `migration.md` and `game-development.md` in the `en`
/// list of `site/toc.json` and in the `ja` list; this test fails.
#[test]
fn the_guides_in_the_sidebar_follow_the_guides_index() {
    for lang in LANGUAGES {
        let text = std::fs::read_to_string(root().join("docs").join(lang).join("guides/README.md"))
            .unwrap();
        let written: Vec<String> = links(&text)
            .into_iter()
            .filter(|link| !link.contains('/') && !link.contains('#'))
            .map(|link| format!("guides/{link}"))
            .collect();
        let listed: Vec<String> = sidebar(lang)
            .into_iter()
            .filter(|page| page.starts_with("guides/") && page != "guides/README.md")
            .collect();
        assert_eq!(listed, written, "docs/{lang}/guides/README.md");
    }
}
