//! A file held by one process at a time, released by the operating system
//! when the process ends, however it ends. This keeps two cuno processes
//! from using one cache directory at once (`docs/en/specs/dependencies.md`,
//! "Fetching and the cache", "Building").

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
/// (`docs/en/specs/architecture.md`, "Rust"). When another process holds
/// it, the result is an error of kind `WouldBlock`.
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

/// A lock the file system refused for a reason other than another holder,
/// such as an NFS mount without lock support. cuno does not continue
/// without the lock (`docs/en/specs/dependencies.md`, "Fetching and the
/// cache").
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

/// Wraps `e`, the reason a lock was refused, as the error reporting that
/// the file system cannot lock.
pub fn unlockable(e: std::io::Error) -> std::io::Error {
    std::io::Error::other(Unlockable(e))
}

/// Whether `e` means the file system cannot lock the file
/// ([`unlockable`]). Retrying later does not help; the location has to
/// change.
pub fn is_unlockable(e: &std::io::Error) -> bool {
    e.get_ref().is_some_and(|inner| inner.is::<Unlockable>())
}

/// Whether `e` means another process holds the file: Windows' sharing
/// violation, or a lock held by another process elsewhere. Error 32 is the
/// sharing violation only on Windows; elsewhere it is EPIPE, which waiting
/// does not fix.
pub fn is_held(e: &std::io::Error) -> bool {
    const ERROR_SHARING_VIOLATION: i32 = 32;
    if cfg!(windows) {
        e.raw_os_error() == Some(ERROR_SHARING_VIOLATION)
    } else {
        e.kind() == std::io::ErrorKind::WouldBlock
    }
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

/// The directory `dir` of the cuno home held for this process until the
/// file is dropped, through `<dir>.lock`, made with its parent if need be;
/// waiting as [`hold`] does. The error names what could not be written
/// (`docs/en/specs/dependencies.md`, "Fetching and the cache").
pub fn hold_home_dir(
    dir: &Path,
    limit: Option<Duration>,
    waiting: &mut dyn FnMut(),
) -> Result<std::fs::File, HomeUnwritable> {
    let mut lock = dir.as_os_str().to_owned();
    lock.push(".lock");
    let lock = std::path::PathBuf::from(lock);
    if let Some(parent) = lock.parent() {
        std::fs::create_dir_all(parent).map_err(|e| HomeUnwritable::new(parent, e))?;
    }
    hold(&lock, limit, waiting).map_err(|e| HomeUnwritable::new(&lock, e))
}

/// A place in the cuno home that cannot be written, or whose lock the file
/// system cannot take: one error, for the cache and the recipe builds
/// alike, worded as the spec writes it (`docs/en/specs/dependencies.md`,
/// "Fetching and the cache").
#[derive(Debug)]
pub struct HomeUnwritable {
    /// The place.
    pub path: std::path::PathBuf,
    /// Why.
    pub error: std::io::Error,
}

impl HomeUnwritable {
    /// `path` could not be written, for `error`.
    pub fn new(path: &Path, error: std::io::Error) -> Self {
        HomeUnwritable {
            path: path.to_owned(),
            error,
        }
    }

    /// What to do: move the cuno home where locks are taken, or make it
    /// writable.
    pub fn help(&self) -> &'static str {
        if is_unlockable(&self.error) {
            "set CUNO_HOME to a directory on a file system that can lock files"
        } else {
            "make the cuno home writable, or set CUNO_HOME to a directory that is"
        }
    }
}

impl std::fmt::Display for HomeUnwritable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "cannot write {} in the cuno home: {}",
            self.path.display(),
            self.error
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A place in the cuno home that cannot be written gets a help to make
    /// it writable; one whose lock the file system cannot take gets a help
    /// to move the cuno home. Both errors name the place (`dependencies.md`,
    /// "Fetching and the cache"). The cache and the recipe builds both show
    /// this error.
    ///
    /// Mutation: give both the same help, or word the message otherwise;
    /// this test fails.
    #[test]
    fn the_cuno_home_s_write_error_reads_as_the_spec_says() {
        let path = Path::new("/n/.cuno/builds/x.lock");
        let denied = HomeUnwritable::new(
            path,
            std::io::Error::from(std::io::ErrorKind::PermissionDenied),
        );
        assert_eq!(
            denied.help(),
            "make the cuno home writable, or set CUNO_HOME to a directory that is"
        );
        assert!(
            denied
                .to_string()
                .starts_with("cannot write /n/.cuno/builds/x.lock in the cuno home: "),
            "{denied}"
        );
        let unlockable = HomeUnwritable::new(
            path,
            unlockable(std::io::Error::from(std::io::ErrorKind::Unsupported)),
        );
        assert!(
            unlockable.to_string().starts_with(
                "cannot write /n/.cuno/builds/x.lock in the cuno home: it cannot be locked here ("
            ),
            "{unlockable}"
        );
        assert_eq!(
            unlockable.help(),
            "set CUNO_HOME to a directory on a file system that can lock files"
        );
    }

    /// Error 32 is another holder only on Windows, its sharing violation;
    /// elsewhere it is EPIPE, which waiting would not cure.
    ///
    /// Mutation: take 32 as held on every OS; this test fails off Windows.
    #[test]
    fn error_32_is_held_on_windows_only() {
        assert_eq!(
            is_held(&std::io::Error::from_raw_os_error(32)),
            cfg!(windows)
        );
    }

    /// The lock is `<dir>.lock` beside the directory, its parent made.
    ///
    /// Mutation: lock another name, or skip making the parent; this test
    /// fails.
    #[test]
    fn a_home_directory_is_held_through_its_lock_beside_it() {
        let home = tempfile::tempdir().unwrap();
        let dir = home.path().join("builds").join("x");
        let held = hold_home_dir(&dir, None, &mut || {}).unwrap();
        assert!(home.path().join("builds").join("x.lock").is_file());
        let refused = hold_home_dir(&dir, Some(Duration::from_millis(100)), &mut || {});
        assert!(refused.is_err_and(|e| is_held(&e.error)));
        drop(held);
    }

    /// A lock whose directory cannot be made names that directory, not the
    /// lock in it.
    ///
    /// Mutation: name the lock when its parent cannot be made; this test
    /// fails.
    #[test]
    fn a_parent_that_cannot_be_made_is_the_place_named() {
        let home = tempfile::tempdir().unwrap();
        let file = home.path().join("builds");
        std::fs::write(&file, "").unwrap();
        let refused = hold_home_dir(&file.join("x"), None, &mut || {}).unwrap_err();
        assert_eq!(refused.path, file);
    }

    /// A file held by another holder is waited for, and the wait is
    /// reported once. The file is acquired once that holder releases it.
    /// With a limit, the wait ends at the limit.
    ///
    /// Mutations:
    /// - do not wait
    /// - report the wait on every try
    /// - ignore the limit
    /// - (off Windows) drop the `try_lock`
    ///
    /// Each makes this test fail.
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

    /// A file system that cannot lock is distinguished from another holder:
    /// it is not waited for, and the error reports why.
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
