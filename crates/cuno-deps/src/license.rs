//! What a build warns about a dependency's license
//! (`docs/en/specs/dependencies.md`, "Linking").

use cuno_manifest::{LibKind, ResolvedPackage};

/// A dependency whose license asks something of a program distributed with
/// it: its name, its license, and whether it is linked statically.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LicenseWarning {
    /// The dependency.
    pub name: String,
    /// Its license, as written.
    pub license: String,
    /// The LGPL case: linked statically; otherwise the GPL one.
    pub statically: bool,
}

impl LicenseWarning {
    /// The warning's line.
    pub fn message(&self) -> String {
        let (name, license) = (&self.name, &self.license);
        if self.statically {
            format!(
                "`{name}` is under {license} and is linked statically; distributing the program carries obligations under that license"
            )
        } else {
            format!("`{name}` is under {license}, which extends to a program distributed with it")
        }
    }

    /// Its `help:` line.
    pub fn help(&self) -> String {
        let license = &self.license;
        if self.statically {
            format!("check what {license} asks of a program that links it statically")
        } else {
            format!("check what {license} asks of a program that links it")
        }
    }
}

/// The warnings `root`'s dependencies, direct or not, give, in build order.
pub fn license_warnings(root: &ResolvedPackage) -> Vec<LicenseWarning> {
    root.dependencies_in_build_order()
        .into_iter()
        .filter_map(|dependency| {
            let license = dependency.manifest.package.license.as_ref()?;
            let statically =
                (dependency.manifest.lib.as_ref()).is_some_and(|lib| lib.kind == LibKind::Static);
            let statically = match verdict(license, statically)? {
                Verdict::Free => return None,
                Verdict::Lgpl => true,
                Verdict::Gpl => false,
            };
            Some(LicenseWarning {
                name: dependency.manifest.package.name.clone(),
                license: license.clone(),
                statically,
            })
        })
        .collect()
}

/// What a license asks of a program linking it, the least first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Verdict {
    /// Nothing cuno warns of.
    Free,
    /// LGPL, linked statically.
    Lgpl,
    /// GPL or AGPL, however linked.
    Gpl,
}

/// How deep parentheses may nest before an expression is not read.
const DEPTH: usize = 64;

/// What the SPDX `expression` asks of a program linking the library
/// (`statically` or not): with `OR` the least of the choices, as one may
/// choose it, with `AND` the most; an identifier `WITH` an exception, or a
/// deprecated one naming its exception, asks nothing. `None` when it
/// cannot be read (`docs/en/specs/dependencies.md`, "Linking").
fn verdict(expression: &str, statically: bool) -> Option<Verdict> {
    let spaced = expression.replace('(', " ( ").replace(')', " ) ");
    let tokens: Vec<&str> = spaced.split_whitespace().collect();
    let mut at = 0;
    let value = or(&tokens, &mut at, statically, 0)?;
    (at == tokens.len()).then_some(value)
}

fn keyword(token: &str, word: &str) -> bool {
    token.eq_ignore_ascii_case(word)
}

fn or(tokens: &[&str], at: &mut usize, statically: bool, depth: usize) -> Option<Verdict> {
    let mut value = and(tokens, at, statically, depth)?;
    while tokens.get(*at).is_some_and(|t| keyword(t, "OR")) {
        *at += 1;
        value = value.min(and(tokens, at, statically, depth)?);
    }
    Some(value)
}

fn and(tokens: &[&str], at: &mut usize, statically: bool, depth: usize) -> Option<Verdict> {
    let mut value = term(tokens, at, statically, depth)?;
    while tokens.get(*at).is_some_and(|t| keyword(t, "AND")) {
        *at += 1;
        value = value.max(term(tokens, at, statically, depth)?);
    }
    Some(value)
}

fn term(tokens: &[&str], at: &mut usize, statically: bool, depth: usize) -> Option<Verdict> {
    let token = *tokens.get(*at)?;
    *at += 1;
    if token == "(" {
        // A bound, rather than recursion as deep as the text asks.
        if depth >= DEPTH {
            return None;
        }
        let value = or(tokens, at, statically, depth + 1)?;
        (tokens.get(*at) == Some(&")")).then_some(())?;
        *at += 1;
        return Some(value);
    }
    let identifier = |t: &str| {
        !t.is_empty()
            && t.chars()
                .all(|c| c.is_ascii_alphanumeric() || ".-+:".contains(c))
            && !["OR", "AND", "WITH"].iter().any(|k| keyword(t, k))
    };
    if !identifier(token) {
        return None;
    }
    if tokens.get(*at).is_some_and(|t| keyword(t, "WITH")) {
        // The exception is what lets a program link it.
        identifier(tokens.get(*at + 1)?).then_some(())?;
        *at += 2;
        return Some(Verdict::Free);
    }
    // Identifiers are matched without regard to case, as SPDX says.
    let id = token.to_ascii_uppercase();
    Some(if id.contains("-WITH-") {
        // A deprecated identifier naming its exception.
        Verdict::Free
    } else if id.starts_with("GPL-") || id.starts_with("AGPL-") {
        Verdict::Gpl
    } else if statically && id.starts_with("LGPL-") {
        Verdict::Lgpl
    } else {
        Verdict::Free
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What each SPDX expression asks of a program, choice by choice
    /// (`docs/en/specs/dependencies.md`, "Linking").
    ///
    /// Mutation: let one `OR` choice decide, treat `AND` as a choice,
    /// judge LGPL and GPL apart, ignore `WITH` or a deprecated exception
    /// identifier, compare in case, accept a character no identifier holds,
    /// or recurse without a bound; this test fails or crashes.
    #[test]
    fn a_license_is_judged_choice_by_choice() {
        use Verdict::{Free, Gpl, Lgpl};
        for (expression, statically, wanted) in [
            ("GPL-3.0-only", false, Some(Gpl)),
            ("gpl-3.0-only", false, Some(Gpl)),
            ("AGPL-3.0-or-later", false, Some(Gpl)),
            ("MIT", true, Some(Free)),
            ("LGPL-2.1-only", true, Some(Lgpl)),
            ("LGPL-2.1-only", false, Some(Free)),
            ("GPL-3.0-only OR MIT", false, Some(Free)),
            ("MIT or GPL-3.0-only", false, Some(Free)),
            ("GPL-2.0-only OR GPL-3.0-only", false, Some(Gpl)),
            ("LGPL-2.1-only OR GPL-3.0-only", true, Some(Lgpl)),
            ("LGPL-2.1-only OR GPL-3.0-only", false, Some(Free)),
            ("MIT AND GPL-3.0-only", false, Some(Gpl)),
            ("LGPL-2.1-only AND GPL-3.0-only", true, Some(Gpl)),
            ("(MIT OR Apache-2.0) AND GPL-2.0-or-later", false, Some(Gpl)),
            ("(MIT OR GPL-2.0-only) AND Zlib", false, Some(Free)),
            ("GPL-3.0-or-later WITH GCC-exception-3.1", false, Some(Free)),
            ("GPL-3.0-or-later with GCC-exception-3.1", false, Some(Free)),
            (
                "(GPL-3.0-only WITH Classpath-exception-2.0)",
                false,
                Some(Free),
            ),
            ("GPL-2.0-with-classpath-exception", false, Some(Free)),
            (
                "GPL-3.0-or-later WITH GCC-exception-3.1 AND GPL-2.0-only",
                false,
                Some(Gpl),
            ),
            ("LicenseRef-mine", false, Some(Free)),
            ("GPL-3.0-only,MIT", false, None),
            ("GPL-3.0-only OR", false, None),
            ("GPL-3.0-only WITH", false, None),
            ("(GPL-3.0-only", false, None),
            ("GPL-3.0-only (see COPYING)", false, None),
            ("", false, None),
        ] {
            assert_eq!(
                verdict(expression, statically),
                wanted,
                "{expression} {statically}"
            );
        }
        let deep = |n: usize| format!("{}GPL-3.0-only{}", "(".repeat(n), ")".repeat(n));
        assert_eq!(verdict(&deep(DEPTH), false), Some(Gpl));
        assert_eq!(verdict(&deep(DEPTH + 1), false), None);
        assert_eq!(verdict(&deep(100_000), false), None);
    }
}
