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
            let gpl = applies(license, |id| {
                id.starts_with("GPL-") || id.starts_with("AGPL-")
            });
            let lgpl = statically && applies(license, |id| id.starts_with("LGPL-"));
            (gpl || lgpl).then(|| LicenseWarning {
                name: dependency.manifest.package.name.clone(),
                license: license.clone(),
                // The GPL's reach is the wider one to say.
                statically: lgpl && !gpl,
            })
        })
        .collect()
}

/// Whether every license the SPDX `expression` lets one choose has an
/// identifier `hits` holds: `OR` offers a choice, `AND` asks for both, and
/// an identifier `WITH` an exception is held to be granted it. An
/// expression that cannot be read gives no warning.
fn applies(expression: &str, hits: impl Fn(&str) -> bool) -> bool {
    let spaced = expression.replace('(', " ( ").replace(')', " ) ");
    let tokens: Vec<&str> = spaced.split_whitespace().collect();
    let mut at = 0;
    let value = or(&tokens, &mut at, &hits);
    match value {
        Some(value) if at == tokens.len() => value,
        _ => false,
    }
}

fn or(tokens: &[&str], at: &mut usize, hits: &impl Fn(&str) -> bool) -> Option<bool> {
    let mut value = and(tokens, at, hits)?;
    while tokens
        .get(*at)
        .is_some_and(|t| t.eq_ignore_ascii_case("OR"))
    {
        *at += 1;
        // A choice: it applies only if every choice does.
        value = and(tokens, at, hits)? && value;
    }
    Some(value)
}

fn and(tokens: &[&str], at: &mut usize, hits: &impl Fn(&str) -> bool) -> Option<bool> {
    let mut value = term(tokens, at, hits)?;
    while tokens
        .get(*at)
        .is_some_and(|t| t.eq_ignore_ascii_case("AND"))
    {
        *at += 1;
        value = term(tokens, at, hits)? || value;
    }
    Some(value)
}

fn term(tokens: &[&str], at: &mut usize, hits: &impl Fn(&str) -> bool) -> Option<bool> {
    let token = *tokens.get(*at)?;
    *at += 1;
    if token == "(" {
        let value = or(tokens, at, hits)?;
        (tokens.get(*at) == Some(&")")).then_some(())?;
        *at += 1;
        return Some(value);
    }
    if ["(", ")"].contains(&token)
        || ["OR", "AND", "WITH"]
            .iter()
            .any(|k| token.eq_ignore_ascii_case(k))
    {
        return None;
    }
    if tokens
        .get(*at)
        .is_some_and(|t| t.eq_ignore_ascii_case("WITH"))
    {
        // The exception is what lets a program link it.
        tokens.get(*at + 1)?;
        *at += 2;
        return Some(false);
    }
    // Identifiers are matched without regard to case, as SPDX says.
    Some(hits(&token.to_ascii_uppercase()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Which SPDX expressions hold an identifier, choice by choice
    /// (`docs/en/specs/dependencies.md`, "Linking").
    ///
    /// Mutation: let one `OR` choice decide, treat `AND` as a choice,
    /// ignore `WITH`, or warn on an expression that cannot be read; this
    /// test fails.
    #[test]
    fn a_license_applies_unless_another_can_be_chosen() {
        let gpl = |e: &str| applies(e, |id| id.starts_with("GPL-"));
        for (expression, wanted) in [
            ("GPL-3.0-only", true),
            ("gpl-3.0-only", true),
            ("MIT", false),
            ("GPL-3.0-only OR MIT", false),
            ("MIT OR GPL-3.0-only", false),
            ("GPL-2.0-only OR GPL-3.0-only", true),
            ("MIT AND GPL-3.0-only", true),
            ("(MIT OR Apache-2.0) AND GPL-2.0-or-later", true),
            ("(MIT OR GPL-2.0-only) AND Zlib", false),
            ("GPL-3.0-or-later WITH GCC-exception-3.1", false),
            (
                "GPL-3.0-or-later WITH GCC-exception-3.1 AND GPL-2.0-only",
                true,
            ),
            ("GPL-3.0-only OR", false),
            ("(GPL-3.0-only", false),
            ("", false),
        ] {
            assert_eq!(gpl(expression), wanted, "{expression}");
        }
    }
}
