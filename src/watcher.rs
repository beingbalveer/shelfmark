//! Filesystem watching for open documents and the library data directory.
//!
//! Idle Shelfmark runs no periodic work: each document's parent directory is
//! watched with the platform backend (FSEvents on macOS), and the app reacts
//! to events instead of polling. Parent directories are watched rather than
//! files because a file watch is lost when the file is replaced (most editors
//! save by rename) and cannot be installed while the file is missing; watching
//! the directory keeps delete → recreate observable.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use notify::{RecommendedWatcher, RecursiveMode, Watcher};

/// The directories currently watched by a [`FileWatcher`].
#[derive(Debug, Default)]
pub struct WatchSet {
    dirs: BTreeSet<PathBuf>,
}

/// The difference between the wanted directories and the watched ones.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct WatchPlan {
    /// Directories that need a watch installed.
    pub start: Vec<PathBuf>,
    /// Directories whose watch must be removed.
    pub stop: Vec<PathBuf>,
}

impl WatchSet {
    /// Compares the watched directories with `wanted`. Order is deterministic,
    /// so re-syncing with the same input plans no work.
    pub fn plan(&self, wanted: &[PathBuf]) -> WatchPlan {
        let wanted: BTreeSet<&PathBuf> = wanted.iter().collect();
        WatchPlan {
            start: wanted
                .iter()
                .filter(|dir| !self.dirs.contains(**dir))
                .map(|dir| (*dir).clone())
                .collect(),
            stop: self
                .dirs
                .iter()
                .filter(|dir| !wanted.contains(dir))
                .cloned()
                .collect(),
        }
    }

    pub fn insert(&mut self, dir: &Path) {
        self.dirs.insert(dir.to_path_buf());
    }

    pub fn remove(&mut self, dir: &Path) {
        self.dirs.remove(dir);
    }

    pub fn contains(&self, dir: &Path) -> bool {
        self.dirs.contains(dir)
    }
}

/// A platform file watcher that owns the set of watched directories.
///
/// Only the UI thread installs or removes watches; the backend delivers events
/// on its own thread, so the constructor takes a sender the app drains from its
/// event task.
pub struct FileWatcher {
    watcher: Option<RecommendedWatcher>,
    set: WatchSet,
}

impl FileWatcher {
    pub fn new(sender: async_channel::Sender<PathBuf>) -> Self {
        let watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
            let Ok(event) = event else {
                return;
            };
            for path in event.paths {
                let _ = sender.try_send(path);
            }
        })
        .ok();
        Self {
            watcher,
            set: WatchSet::default(),
        }
    }

    /// Points the backend at exactly `roots`. Returns whether every directory
    /// is now watched; a `false` keeps the app's low-frequency fallback alive
    /// so a failed watch cannot silently stop change detection.
    pub fn sync(&mut self, roots: &[PathBuf]) -> bool {
        let plan = self.set.plan(roots);
        let Some(watcher) = self.watcher.as_mut() else {
            return false;
        };
        for dir in &plan.stop {
            let _ = watcher.unwatch(dir);
            self.set.remove(dir);
        }
        let mut complete = true;
        for dir in &plan.start {
            if watcher.watch(dir, RecursiveMode::NonRecursive).is_ok() {
                self.set.insert(dir);
            } else {
                // Left out of the set so the next sync retries the watch.
                complete = false;
            }
        }
        complete && roots.iter().all(|dir| self.set.contains(dir))
    }

    #[cfg(test)]
    pub fn watched(&self) -> &WatchSet {
        &self.set
    }
}

#[cfg(test)]
mod tests {
    use super::{FileWatcher, WatchSet};
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::time::{Duration, Instant};

    #[test]
    fn watch_plan_adds_and_removes_only_differences() {
        let mut set = WatchSet::default();
        let a = PathBuf::from("/notes/a");
        let b = PathBuf::from("/notes/b");
        let c = PathBuf::from("/notes/c");

        let plan = set.plan(&[a.clone(), b.clone()]);
        assert_eq!(plan.start, vec![a.clone(), b.clone()]);
        assert!(plan.stop.is_empty());
        apply(&mut set, &plan);

        let plan = set.plan(&[b.clone(), c.clone()]);
        assert_eq!(plan.start, vec![c.clone()]);
        assert_eq!(plan.stop, vec![a.clone()]);
        apply(&mut set, &plan);

        let plan = set.plan(std::slice::from_ref(&b));
        assert!(plan.start.is_empty());
        assert_eq!(plan.stop, vec![c.clone()]);
        apply(&mut set, &plan);

        let plan = set.plan(std::slice::from_ref(&b));
        assert!(plan.start.is_empty() && plan.stop.is_empty());

        assert!(set.contains(&b));
        assert!(!set.contains(&a) && !set.contains(&c));
    }

    fn apply(set: &mut WatchSet, plan: &super::WatchPlan) {
        for dir in &plan.stop {
            set.remove(dir);
        }
        for dir in &plan.start {
            set.insert(dir);
        }
    }

    #[test]
    fn watcher_reports_modify_delete_and_recreate() {
        let dir = std::env::temp_dir().join(format!(
            "shelfmark-watch-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|elapsed| elapsed.as_nanos())
                .unwrap_or_default()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let (sender, receiver) = async_channel::unbounded();
        let mut watcher = FileWatcher::new(sender);
        if !watcher.sync(std::slice::from_ref(&dir)) {
            // A sandbox without filesystem notifications cannot exercise this.
            eprintln!("skipping watcher test: this system has no file watcher");
            let _ = fs::remove_dir_all(&dir);
            return;
        }

        let path = dir.join("note.md");
        fs::write(&path, "one").unwrap();
        assert!(wait_for_event(&receiver, &dir), "write event");

        settle(&receiver);
        fs::remove_file(&path).unwrap();
        assert!(wait_for_event(&receiver, &dir), "delete event");

        settle(&receiver);
        fs::write(&path, "two").unwrap();
        assert!(wait_for_event(&receiver, &dir), "recreate event");

        assert!(watcher.sync(&[]));
        assert!(!watcher.watched().contains(&dir));

        let _ = fs::remove_dir_all(&dir);
    }

    fn wait_for_event(receiver: &async_channel::Receiver<PathBuf>, dir: &Path) -> bool {
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            match receiver.try_recv() {
                Ok(path) => {
                    if path.starts_with(dir) {
                        return true;
                    }
                }
                Err(async_channel::TryRecvError::Empty) => {
                    std::thread::sleep(Duration::from_millis(20));
                }
                Err(async_channel::TryRecvError::Closed) => return false,
            }
        }
        false
    }

    /// Lets a burst finish and discards it, so each stage is asserted on its
    /// own events rather than a leftover from the previous one.
    fn settle(receiver: &async_channel::Receiver<PathBuf>) {
        std::thread::sleep(Duration::from_millis(250));
        while receiver.try_recv().is_ok() {}
    }
}
