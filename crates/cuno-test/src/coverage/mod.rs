//! What a test run's coverage counted, read from each compiler's tool and
//! written as LCOV and a summary (`docs/en/specs/testing.md`, "Coverage");
//! [`run`] runs the tests so that they count and the tools that read them.

use std::collections::BTreeMap;

pub mod run;

/// How often each line of each source ran, by the path a reader was given
/// for the source.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Lines {
    /// Each source's lines that can run, and how often each did.
    pub files: BTreeMap<String, BTreeMap<u32, u64>>,
}

impl Lines {
    /// Adds `other`'s counts to these. A line of one source counted in two
    /// reports (say, a header two objects include) ran as often as both
    /// counts together.
    pub fn add(&mut self, other: Lines) {
        for (file, lines) in other.files {
            let mine = self.files.entry(file).or_default();
            for (line, hits) in lines {
                *mine.entry(line).or_default() += hits;
            }
        }
    }

    /// These counts with each source renamed by `name`, and the sources it
    /// returns no name for dropped: a reader's paths are as the tool wrote
    /// them, and the report keeps only the tested packages' `src/`. Counts
    /// for two paths that get the same name are added together.
    pub fn named(self, name: &dyn Fn(&str) -> Option<String>) -> Lines {
        let mut out = Lines::default();
        for (file, lines) in self.files {
            if let Some(named) = name(&file) {
                out.add(Lines {
                    files: BTreeMap::from([(named, lines)]),
                });
            }
        }
        out
    }

    /// How many lines can run, and how many of them ran, in `file`'s counts.
    fn totals(lines: &BTreeMap<u32, u64>) -> (u64, u64) {
        let hit = lines.values().filter(|hits| **hits > 0).count() as u64;
        (hit, lines.len() as u64)
    }

    /// The lines of the summary: the share of lines that ran, then each
    /// source's unless `quiet` (`testing.md`, "Coverage").
    pub fn summary(&self, quiet: bool) -> Vec<String> {
        let files: Vec<(&String, (u64, u64))> = (self.files.iter())
            .map(|(file, lines)| (file, Self::totals(lines)))
            .filter(|(_, (_, total))| *total > 0)
            .collect();
        let (hit, total) = files
            .iter()
            .fold((0, 0), |(h, t), (_, (fh, ft))| (h + fh, t + ft));
        let mut out = vec![format!(
            "coverage: {}% of lines ({hit}/{total})",
            percent(hit, total)
        )];
        if !quiet {
            out.extend(
                files
                    .iter()
                    .map(|(file, (h, t))| format!("  {file}: {}% ({h}/{t})", percent(*h, *t))),
            );
        }
        out
    }

    /// The counts as an LCOV file: per source its `SF`, a `DA` per line,
    /// `LF` and `LH`.
    pub fn lcov(&self) -> String {
        let mut out = String::new();
        for (file, lines) in &self.files {
            out.push_str("TN:\n");
            out.push_str(&format!("SF:{file}\n"));
            for (line, hits) in lines {
                out.push_str(&format!("DA:{line},{hits}\n"));
            }
            let (hit, total) = Self::totals(lines);
            out.push_str(&format!("LF:{total}\nLH:{hit}\nend_of_record\n"));
        }
        out
    }

    /// Records that `line` of `file` ran `hits` times, according to one
    /// report. When one report gives a line twice (gcov does, for a line in
    /// two functions), the line keeps the larger count.
    fn saw(&mut self, file: &str, line: u32, hits: u64) {
        let count = self
            .files
            .entry(file.to_owned())
            .or_default()
            .entry(line)
            .or_default();
        *count = (*count).max(hits);
    }
}

/// `hit` of `total` as a percentage to one decimal place, rounded down so
/// that lines left unrun never show as `100.0`; `0.0` for no lines.
pub fn percent(hit: u64, total: u64) -> String {
    let tenths = (hit * 1000).checked_div(total).unwrap_or(0);
    format!("{}.{}", tenths / 10, tenths % 10)
}

/// The counts in LCOV text, as `llvm-cov export -format=lcov` writes it.
pub fn read_lcov(text: &str) -> Lines {
    let mut out = Lines::default();
    let mut file: Option<&str> = None;
    for line in text.lines() {
        if let Some(path) = line.strip_prefix("SF:") {
            file = Some(path);
        } else if line == "end_of_record" {
            file = None;
        } else if let (Some(file), Some(rest)) = (file, line.strip_prefix("DA:")) {
            let mut parts = rest.split(',');
            if let (Some(Ok(number)), Some(Ok(hits))) = (
                parts.next().map(str::parse::<u32>),
                parts.next().map(str::parse::<u64>),
            ) {
                out.saw(file, number, hits);
            }
        }
    }
    out
}

/// The counts in what `gcov --json-format --stdout` writes for one or more
/// objects: one JSON document per object, one after another. A source's
/// path is as it was compiled. A relative path is relative to where the
/// compile ran, so it is joined to the document's
/// `current_working_directory`.
pub fn read_gcov_json(text: &str) -> Result<Lines, String> {
    let mut out = Lines::default();
    for document in serde_json::Deserializer::from_str(text).into_iter::<serde_json::Value>() {
        let mut one = Lines::default();
        let document = document.map_err(|e| e.to_string())?;
        let ran_in = document["current_working_directory"].as_str();
        for file in document["files"].as_array().into_iter().flatten() {
            let Some(path) = file["file"].as_str() else {
                continue;
            };
            let joined;
            let path = match ran_in {
                Some(dir) if std::path::Path::new(path).is_relative() => {
                    joined = std::path::Path::new(dir).join(path);
                    joined.to_str().unwrap_or(path)
                }
                _ => path,
            };
            for line in file["lines"].as_array().into_iter().flatten() {
                if let (Some(number), Some(hits)) =
                    (line["line_number"].as_u64(), line["count"].as_u64())
                {
                    one.saw(path, number as u32, hits);
                }
            }
        }
        out.add(one);
    }
    Ok(out)
}

/// The counts in a Cobertura XML file, as Microsoft.CodeCoverage.Console
/// writes it: each class's own lines, not its methods' again.
pub fn read_cobertura(text: &str) -> Result<Lines, String> {
    let document = roxmltree::Document::parse(text).map_err(|e| e.to_string())?;
    let mut out = Lines::default();
    for class in document.descendants().filter(|n| n.has_tag_name("class")) {
        let Some(file) = class.attribute("filename") else {
            continue;
        };
        let lines = class
            .children()
            .filter(|n| n.has_tag_name("lines"))
            .flat_map(|n| n.children())
            .filter(|n| n.has_tag_name("line"));
        for line in lines {
            if let (Some(Ok(number)), Some(Ok(hits))) = (
                line.attribute("number").map(str::parse::<u32>),
                line.attribute("hits").map(str::parse::<u64>),
            ) {
                out.saw(file, number, hits);
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(file: &str, counts: &[(u32, u64)]) -> Lines {
        Lines {
            files: BTreeMap::from([(file.to_owned(), counts.iter().copied().collect())]),
        }
    }

    /// The share is rounded down to one decimal place, so lines left unrun
    /// never read `100.0`, and no lines read `0.0`.
    ///
    /// Mutation: round to the nearest; divide by zero for no lines; this
    /// test fails.
    #[test]
    fn the_share_of_lines_is_rounded_down() {
        assert_eq!(percent(1999, 2000), "99.9");
        assert_eq!(percent(2, 3), "66.6");
        assert_eq!(percent(3, 3), "100.0");
        assert_eq!(percent(0, 0), "0.0");
    }

    /// Each tool's report is read as the lines it counted: LCOV's `DA`
    /// within its `SF`; gcov's documents one after another, a line given
    /// twice in one counted once and the documents added; Cobertura's
    /// classes' own lines, not their methods' again.
    ///
    /// A gcov path relative to where the compile ran is joined to it.
    ///
    /// Mutations:
    /// - add the counts of a line gcov or LCOV gives twice in one record,
    ///   or keep the last of them
    /// - ignore `current_working_directory`
    /// - read a Cobertura method's lines too
    /// - keep a `DA` after `end_of_record`
    ///
    /// Each makes this test fail.
    #[test]
    fn each_tool_s_report_reads_as_its_lines() {
        let lcov = "TN:\nSF:/p/src/a.c\nDA:1,2\nDA:2,0\nend_of_record\nDA:9,9\n\
                    SF:/p/src/b.c\nDA:3,1\nend_of_record\n";
        // A line given twice in one record counts once, the larger.
        let twice = "SF:/p/src/c.c\nDA:5,1\nDA:5,7\nDA:5,2\nend_of_record\n";
        assert_eq!(read_lcov(twice), lines("/p/src/c.c", &[(5, 7)]));
        let mut both = lines("/p/src/a.c", &[(1, 2), (2, 0)]);
        both.add(lines("/p/src/b.c", &[(3, 1)]));
        assert_eq!(read_lcov(lcov), both);

        let gcov = r#"{"files":[{"file":"src/a.c","lines":[{"line_number":1,"count":4},{"line_number":1,"count":3},{"line_number":2,"count":0}]}]}
{"files":[{"file":"src/a.c","lines":[{"line_number":1,"count":1}]}]}
{"current_working_directory":"/p","files":[{"file":"src/b.c","lines":[{"line_number":7,"count":2}]},{"file":"/abs/c.c","lines":[{"line_number":1,"count":1}]}]}"#;
        let mut expected = lines("src/a.c", &[(1, 5), (2, 0)]);
        expected.add(lines(
            &std::path::Path::new("/p").join("src/b.c").to_string_lossy(),
            &[(7, 2)],
        ));
        expected.add(lines("/abs/c.c", &[(1, 1)]));
        assert_eq!(read_gcov_json(gcov).unwrap(), expected);
        assert!(read_gcov_json("{").is_err());

        let cobertura = r#"<?xml version="1.0"?><coverage><packages><package><classes>
            <class filename="C:\p\src\a.c"><methods><method><lines><line number="1" hits="1"/></lines></method></methods>
            <lines><line number="1" hits="1"/><line number="2" hits="0"/></lines></class>
            </classes></package></packages></coverage>"#;
        assert_eq!(
            read_cobertura(cobertura).unwrap(),
            lines(r"C:\p\src\a.c", &[(1, 1), (2, 0)])
        );
    }

    /// Sources are renamed as the report names them, and those it does not
    /// keep are dropped; the counts of two paths of one source are added;
    /// the summary gives the total share and each source's, and under
    /// `quiet` only the total; and the LCOV file has each source's lines
    /// and totals.
    ///
    /// Mutations:
    /// - keep a source the name drops
    /// - replace one path's counts with the other's
    /// - list sources under `quiet`
    /// - list a source with no line that can run
    /// - leave `LH` out
    ///
    /// Each makes this test fail.
    #[test]
    fn the_report_keeps_the_named_sources_and_adds_them_up() {
        let mut read = lines("/p/src/a.c", &[(1, 1), (2, 0)]);
        read.add(lines("/P/SRC/A.C", &[(2, 3)]));
        read.add(lines("/p/tests/t.c", &[(1, 1)]));
        read.add(lines("/p/src/b.c", &[(1, 0), (2, 0)]));
        // A source with no line that can run is not listed in the summary.
        read.add(lines("/p/src/empty.c", &[]));
        let named = read.named(&|path: &str| {
            let lower = path.to_ascii_lowercase();
            lower
                .strip_prefix("/p/")
                .filter(|rest| rest.starts_with("src/"))
                .map(str::to_owned)
        });
        let mut expected = lines("src/a.c", &[(1, 1), (2, 3)]);
        expected.add(lines("src/b.c", &[(1, 0), (2, 0)]));
        expected.add(lines("src/empty.c", &[]));
        assert_eq!(named, expected);
        assert_eq!(
            named.summary(false),
            [
                "coverage: 50.0% of lines (2/4)",
                "  src/a.c: 100.0% (2/2)",
                "  src/b.c: 0.0% (0/2)",
            ]
        );
        assert_eq!(named.summary(true), ["coverage: 50.0% of lines (2/4)"]);
        assert_eq!(
            named.lcov(),
            "TN:\nSF:src/a.c\nDA:1,1\nDA:2,3\nLF:2\nLH:2\nend_of_record\n\
             TN:\nSF:src/b.c\nDA:1,0\nDA:2,0\nLF:2\nLH:0\nend_of_record\n\
             TN:\nSF:src/empty.c\nLF:0\nLH:0\nend_of_record\n"
        );
    }
}
