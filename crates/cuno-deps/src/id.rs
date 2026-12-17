//! The identifier a Git source is recorded by, checked and lower-cased once
//! where it is read, so that the lock, the cache's directory names and its
//! `.id` files see one spelling (`docs/en/specs/dependencies.md`,
//! "`Cuno.lock`"). An archive's identifier is `cuno_fetch::Sha256Digest`.
//! Neither type has a constructor other than its parse function: another
//! constructor would let another spelling in.

use std::fmt;

/// A full Git commit hash: 40 hexadecimal digits, lower case.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CommitId(String);

impl CommitId {
    /// `text` as a commit, or `None` if it is not 40 hexadecimal digits.
    /// Upper case is read as lower case.
    pub fn parse(text: &str) -> Option<CommitId> {
        hex_digits(text, 40).map(CommitId)
    }

    /// The full value, as `Cuno.lock` and the cache's `.id` files hold it.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The first 12 digits, which name a checkout's directory in the cache
    /// and identify the checkout in `cuno tree` and `cuno update`
    /// (`docs/en/specs/dependencies.md`, "Fetching and the cache";
    /// `docs/en/specs/commands.md`, "`cuno tree`").
    pub fn short(&self) -> &str {
        &self.0[..12]
    }
}

impl fmt::Display for CommitId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// `text`, lower-cased, if it is exactly `len` hexadecimal digits.
fn hex_digits(text: &str, len: usize) -> Option<String> {
    (text.len() == len && text.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| text.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Upper case is read as lower case, and anything but 40 hexadecimal
    /// digits is refused.
    ///
    /// Mutation: keep the text as written, or accept another length or a
    /// character that is not hexadecimal; this test fails.
    #[test]
    fn a_commit_is_lower_cased_and_exactly_40_digits() {
        let commit = "4B825DC642CB6EB9A060E54BF8D69288FBEE4904";
        let id = CommitId::parse(commit).unwrap();
        assert_eq!(id.as_str(), commit.to_ascii_lowercase());
        assert_eq!(id, CommitId::parse(&commit.to_ascii_lowercase()).unwrap());
        assert_eq!(id.short(), "4b825dc642cb");
        assert_eq!(CommitId::parse(&commit[..39]), None);
        assert_eq!(CommitId::parse(&format!("{commit}0")), None);
        assert_eq!(CommitId::parse(&format!("{}g", &commit[..39])), None);
    }
}
