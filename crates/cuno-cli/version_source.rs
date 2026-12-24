//! Reading the commit and its date for `cuno --version` from what git and
//! cargo leave, as cuno-cli's build script does
//! (`docs/en/specs/commands.md`, "Without a command (`--version` / `--help`
//! / no arguments)"). It lives beside `build.rs`, not in `src/`, which
//! holds only the command modules; `lib.rs` includes it for its tests.

/// The commit in a package's `.cargo_vcs_info.json`, which cargo writes as
/// `"sha1": "<commit>"`; `None` unless it is a full hexadecimal commit.
pub(crate) fn commit_from_vcs_info(text: &str) -> Option<String> {
    let after = text.split_once("\"sha1\"")?.1;
    let value = after.split('"').nth(1)?;
    is_commit(value).then(|| value.to_owned())
}

/// The commit and date in the output of `git log -1 --format="%H %cs"`;
/// `None` unless it is exactly a full hexadecimal commit and a
/// `YYYY-MM-DD` date, so text a git setting adds, or a placeholder an old
/// git leaves unexpanded, is never shown as either.
pub(crate) fn commit_and_date_from_log(text: &str) -> Option<(String, String)> {
    let (commit, date) = text.trim().split_once(' ')?;
    (is_commit(commit) && is_date(date)).then(|| (commit.to_owned(), date.to_owned()))
}

/// A SHA-1 or SHA-256 object name.
fn is_commit(text: &str) -> bool {
    (text.len() == 40 || text.len() == 64) && text.bytes().all(|b| b.is_ascii_hexdigit())
}

/// `YYYY-MM-DD`.
fn is_date(text: &str) -> bool {
    let b = text.as_bytes();
    b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && b.iter()
            .enumerate()
            .all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;

    const COMMIT: &str = "1a2b3c4d5e6f7a8b9c0d1e2f3a4b5c6d7e8f9a0b";

    /// The commit cargo recorded is read; an empty or short value, or one
    /// that is not hexadecimal, is not a commit.
    ///
    /// Mutations: accept any value; accept an empty one; each makes this
    /// test fail.
    #[test]
    fn a_package_s_recorded_commit_is_read() {
        let info = format!(
            "{{\n  \"git\": {{\n    \"sha1\": \"{COMMIT}\",\n    \"dirty\": true\n  }},\n  \"path_in_vcs\": \"crates/cuno-cli\"\n}}"
        );
        assert_eq!(commit_from_vcs_info(&info).as_deref(), Some(COMMIT));
        assert_eq!(commit_from_vcs_info("{\"git\": {\"sha1\": \"\"}}"), None);
        assert_eq!(commit_from_vcs_info("{\"git\": {\"sha1\": \"abc\"}}"), None);
        assert_eq!(commit_from_vcs_info("{\"path_in_vcs\": \"\"}"), None);
    }

    /// git's commit and date are read only in their exact shape: a
    /// signature line, or `%cs` left as it is by a git too old for it, is
    /// refused rather than shown.
    ///
    /// Mutations:
    /// - accept any two words
    /// - skip the date's check
    /// - skip the commit's check
    ///
    /// Each makes this test fail.
    #[test]
    fn git_s_commit_and_date_are_read_only_in_their_shape() {
        assert_eq!(
            commit_and_date_from_log(&format!("{COMMIT} 2026-12-24\n")),
            Some((COMMIT.to_owned(), "2026-12-24".to_owned()))
        );
        assert_eq!(commit_and_date_from_log(&format!("{COMMIT} %cs\n")), None);
        assert_eq!(
            commit_and_date_from_log("Good \"git\" signature for a@b\n"),
            None
        );
        assert_eq!(commit_and_date_from_log("No signature\n"), None);
        assert_eq!(commit_and_date_from_log("gpg: 2026-12-24\n"), None);
        assert_eq!(commit_and_date_from_log(""), None);
    }
}
