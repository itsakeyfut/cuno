//! The keys of a dependency cuno refuses as not available yet are the
//! ones the spec lists (`docs/en/specs/manifest.md`, "Items not
//! implemented"): the list's `[dependencies]` line, read here, and the code's
//! `cuno_manifest::NOT_YET_DEPENDENCY_KEYS`, which the check iterates.

use std::path::Path;

/// The backticked names on the spec's not-yet line for `[dependencies]`.
fn spec_keys() -> Vec<String> {
    let spec = Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/en/specs/manifest.md");
    let text = std::fs::read_to_string(&spec).expect("the spec is in the repository");
    let section = text
        .split("### Items not implemented")
        .nth(1)
        .and_then(|rest| rest.split("\n### ").next())
        .expect("manifest.md has its section of items not implemented");
    let line = section
        .lines()
        .find(|l| l.starts_with("- ") && l.ends_with("in `[dependencies]`"))
        .expect("the section lists the dependency keys not available yet");
    let listed = line.trim_end_matches("in `[dependencies]`");
    listed
        .split('`')
        .skip(1)
        .step_by(2)
        .map(str::to_owned)
        .collect()
}

/// The code refuses exactly the dependency keys the spec lists as not
/// available yet, no more and no fewer.
///
/// Mutation: add a key to `NOT_YET_DEPENDENCY_KEYS` the spec does not
/// list, drop one it does, or change the spec's line; this test fails.
#[test]
fn the_not_yet_dependency_keys_are_the_spec_s() {
    let mut spec = spec_keys();
    let mut code: Vec<String> = cuno_manifest::NOT_YET_DEPENDENCY_KEYS
        .iter()
        .map(|k| (*k).to_owned())
        .collect();
    spec.sort();
    code.sort();
    assert_eq!(code, spec);
}
