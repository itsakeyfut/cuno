//! A file held by one process at a time, which the operating system lets
//! go of when the process ends however it ends: how two cunos keep out of
//! one cache directory (`docs/en/specs/dependencies.md`, "Fetching and the
//! cache", "Building").

use std::path::Path;
use std::time::{Duration, Instant};

/// `path` opened for this process alone: no other may open it until it is
/// closed.
#[cfg(windows)]
pub fn open_exclusively(path: &Path) -> std::io::Result<std::fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .share_mode(0)
        .open(path)
}

/// Elsewhere, `path` opened and locked with the standard library's file
/// lock (`flock` on Linux), which the operating system releases when the
/// file is closed or the process ends, however it ends
/// (`docs/en/specs/architecture.md`, "Rust"). Held by another, it
/// is an error of kind `WouldBlock`.
#[cfg(not(windows))]
pub fn open_exclusively(path: &Path) -> std::io::Result<std::fs::File> {
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(std::fs::TryLockError::WouldBlock) => {
            Err(std::io::Error::from(std::io::ErrorKind::WouldBlock))
        }
        Err(std::fs::TryLockError::Error(e)) => Err(unlockable(e)),
    }
}

/// The lock a file system would not take, for a reason other than another
/// holder: one without locks, such as an NFS mount that has none. cuno
/// does not go on unlocked (`docs/en/specs/dependencies.md`, "Fetching and
/// the cache").
#[derive(Debug)]
struct Unlockable(std::io::Error);

impl std::fmt::Display for Unlockable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "it cannot be locked here ({})", self.0)
    }
}

impl std::error::Error for Unlockable {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.0)
    }
}

/// `e`, the reason a lock was refused, as the error that says the file
/// system cannot lock.
pub fn unlockable(e: std::io::Error) -> std::io::Error {
    std::io::Error::other(Unlockable(e))
}

/// Whether `e` says the file system cannot lock the file
/// ([`unlockable`]), so the place, not the moment, has to change.
pub fn is_unlockable(e: &std::io::Error) -> bool {
    e.get_ref().is_some_and(|inner| inner.is::<Unlockable>())
}

/// Whether `e` says another process holds the file: Windows' sharing
/// violation, or the lock another holds elsewhere.
pub fn is_held(e: &std::io::Error) -> bool {
    const ERROR_SHARING_VIOLATION: i32 = 32;
    e.raw_os_error() == Some(ERROR_SHARING_VIOLATION)
        || (!cfg!(windows) && e.kind() == std::io::ErrorKind::WouldBlock)
}

/// `path` held for this process until the file is dropped, waiting while
/// another process holds it: `waiting` is called once, the first time it
/// has to wait, and the wait ends with the error after `limit` when one is
/// given.
pub fn hold(
    path: &Path,
    limit: Option<Duration>,
    waiting: &mut dyn FnMut(),
) -> std::io::Result<std::fs::File> {
    let started = Instant::now();
    let mut told = false;
    loop {
        match open_exclusively(path) {
            Ok(file) => return Ok(file),
            Err(e) if is_held(&e) && limit.is_none_or(|limit| started.elapsed() < limit) => {
                if !std::mem::replace(&mut told, true) {
                    waiting();
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(e) => return Err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file another holder has is waited for, and said so once; it is
    /// had once that holder lets go; with a limit, the wait ends.
    ///
    /// Mutation: do not wait, say it on every try, ignore the limit, or
    /// (off Windows) drop the `try_lock`; this test fails.
    #[test]
    fn a_held_file_is_waited_for_and_said_so_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("x.lock");
        let first = hold(&path, None, &mut || {}).unwrap();
        let mut said = 0;
        let refused = hold(&path, Some(Duration::from_millis(200)), &mut || said += 1);
        assert!(refused.is_err_and(|e| is_held(&e)));
        assert_eq!(said, 1);
        let release = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            drop(first);
        });
        let mut said = 0;
        let second = hold(&path, None, &mut || said += 1);
        release.join().unwrap();
        assert!(second.is_ok());
        assert_eq!(said, 1);
    }

    /// A file system that cannot lock is told apart from another holder:
    /// it is not waited for, and says why.
    ///
    /// Mutation: make `is_unlockable` always false, or `is_held` true for
    /// it; this test fails.
    #[test]
    fn a_file_system_that_cannot_lock_is_not_a_holder() {
        let e = unlockable(std::io::Error::from(std::io::ErrorKind::Unsupported));
        assert!(is_unlockable(&e));
        assert!(!is_held(&e));
        assert!(
            e.to_string().starts_with("it cannot be locked here ("),
            "{e}"
        );
        assert!(!is_unlockable(&std::io::Error::from(
            std::io::ErrorKind::WouldBlock
        )));
    }
}
