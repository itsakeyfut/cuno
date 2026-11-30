//! The identifiers a fetched source is recorded by: a Git commit and an
//! archive's SHA-256. Each is checked and lower-cased once, where it is
//! read, so the lock, the cache's directory names and its `.id` files can
//! only ever see the one spelling (`docs/en/specs/dependencies.md`,
//! "`Cuno.lock`").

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

    /// The first 12 digits, as `cuno tree`, `cuno update` and the cache's
    /// directory names show it.
    pub fn short(&self) -> &str {
        &self.0[..12]
    }
}

impl fmt::Display for CommitId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// An archive's SHA-256: 64 hexadecimal digits, lower case.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Sha256(String);

impl Sha256 {
    /// `text` as a SHA-256, or `None` if it is not 64 hexadecimal digits.
    /// Upper case is read as lower case.
    pub fn parse(text: &str) -> Option<Sha256> {
        hex_digits(text, 64).map(Sha256)
    }

    /// The full value, as `Cuno.lock` and the cache's `.id` files hold it.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The first 16 digits, as `cuno update` and the cache's directory
    /// names show it.
    pub fn short(&self) -> &str {
        &self.0[..16]
    }
}

impl fmt::Display for Sha256 {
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

    /// Upper case is read as lower case, and anything but the full number
    /// of hexadecimal digits is refused.
    ///
    /// Mutation: keep the text as written, or accept another length or a
    /// character that is not hexadecimal; this test fails.
    #[test]
    fn an_identifier_is_read_in_one_spelling() {
        let commit = "4B825DC642CB6EB9A060E54BF8D69288FBEE4904";
        let id = CommitId::parse(commit).unwrap();
        assert_eq!(id.as_str(), commit.to_ascii_lowercase());
        assert_eq!(id, CommitId::parse(&commit.to_ascii_lowercase()).unwrap());
        assert_eq!(id.short(), "4b825dc642cb");
        assert_eq!(CommitId::parse(&commit[..39]), None);
        assert_eq!(CommitId::parse(&format!("{commit}0")), None);
        assert_eq!(CommitId::parse(&format!("{}g", &commit[..39])), None);

        let sha = "E3B0C44298FC1C149AFBF4C8996FB92427AE41E4649B934CA495991B7852B855";
        let id = Sha256::parse(sha).unwrap();
        assert_eq!(id.as_str(), sha.to_ascii_lowercase());
        assert_eq!(id.short(), "e3b0c44298fc1c14");
        assert_eq!(Sha256::parse(&sha[..63]), None);
        assert_eq!(Sha256::parse(commit), None);
    }
}
