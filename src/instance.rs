//! Single-instance guard.
//!
//! Two copies of Shelfmark each hold their own in-memory library and save
//! `library.json` last-wins, so folder assignments made in one window vanish
//! when the other saves. The app takes an exclusive advisory lock on
//! `instance.lock` before touching the store; a second copy finds the lock
//! held and exits without reading or writing anything.
//!
//! `flock` is released by the kernel when the last descriptor for the file
//! closes, so a crash or force-quit can never leave a lock that blocks the next
//! launch. The file stays on disk on purpose: deleting it would race with a
//! process that is about to lock it.

use std::fs::{File, OpenOptions};
use std::io;
use std::path::Path;

/// An exclusive lock over Shelfmark's data directory.
///
/// Holding the value keeps the lock; dropping it (or exiting the process)
/// releases the lock.
pub struct InstanceLock {
    _file: File,
}

impl InstanceLock {
    /// Try to become the one running Shelfmark.
    ///
    /// Returns `Ok(None)` when another process already holds the lock and
    /// `Err` when the lock file itself cannot be created or locked. The caller
    /// must not touch the store in either case.
    pub fn try_acquire(path: &Path) -> io::Result<Option<Self>> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }

        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)?;

        if !lock_exclusive(&file)? {
            return Ok(None);
        }

        Ok(Some(Self { _file: file }))
    }
}

/// Take a non-blocking exclusive `flock`. `Ok(false)` means another holder has
/// it; every other failure is returned so the caller can report it.
#[cfg(target_os = "macos")]
fn lock_exclusive(file: &File) -> io::Result<bool> {
    use std::os::unix::io::AsRawFd;

    // SAFETY: `file` owns a valid descriptor for the duration of the call.
    let result = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
    if result == 0 {
        return Ok(true);
    }

    let error = io::Error::last_os_error();
    match error.raw_os_error() {
        Some(code) if code == libc::EWOULDBLOCK => Ok(false),
        _ => Err(error),
    }
}

/// Other targets have no store-sharing problem to guard against here; the
/// project only ships a macOS app.
#[cfg(not(target_os = "macos"))]
fn lock_exclusive(_file: &File) -> io::Result<bool> {
    Ok(true)
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir() -> PathBuf {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let sequence = COUNTER.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!(
            "shelfmark-instance-{}-{stamp}-{sequence}",
            std::process::id()
        ))
    }

    #[test]
    fn a_second_holder_is_refused_until_the_first_is_dropped() {
        let dir = temp_dir();
        let path = dir.join("instance.lock");

        let first = InstanceLock::try_acquire(&path).unwrap().unwrap();
        assert!(
            InstanceLock::try_acquire(&path).unwrap().is_none(),
            "a live holder must block a second acquisition"
        );

        drop(first);
        assert!(
            InstanceLock::try_acquire(&path).unwrap().is_some(),
            "dropping the holder must release the lock"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_stale_lock_file_does_not_block_launch() {
        let dir = temp_dir();
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("instance.lock");
        std::fs::write(&path, b"").unwrap();

        assert!(InstanceLock::try_acquire(&path).unwrap().is_some());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn creates_the_data_directory_when_missing() {
        let dir = temp_dir();

        assert!(
            InstanceLock::try_acquire(&dir.join("instance.lock"))
                .unwrap()
                .is_some()
        );
        assert!(dir.join("instance.lock").exists());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
