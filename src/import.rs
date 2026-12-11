//! Recursive Markdown folder scanning for `File > Add Folder…` and folder
//! drops. The scan is pure filesystem work with no UI dependencies so it can
//! run on the background executor and be unit-tested with a tempdir.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

/// Extensions accepted by the importer and the file picker.
pub const MARKDOWN_EXTENSIONS: &[&str] = &["md", "markdown", "mdown", "mkd"];

/// Directory names never traversed during a folder import. Deliberately short;
/// extend it here when another tool leaves a large generated tree behind.
pub const IGNORED_DIRS: &[&str] = &[".git", "node_modules", "target", "dist", "build"];

/// Maximum number of files one import adds to the library.
pub const MAX_IMPORT_FILES: usize = 5_000;

/// Deepest directory nesting the scanner follows.
pub const MAX_SCAN_DEPTH: usize = 64;

/// What a scan found. `unreadable_dirs` counts directories that could not be
/// listed (or a root that could not be read); `ignored_dirs` counts
/// hidden/ignored/depth-capped directories that were skipped on purpose.
#[derive(Clone, Debug, Default)]
pub struct ScanOutcome {
    pub files: Vec<PathBuf>,
    pub unreadable_dirs: usize,
    pub ignored_dirs: usize,
    pub truncated: bool,
    pub cancelled: bool,
}

/// Returns `true` when `path` has one of [`MARKDOWN_EXTENSIONS`],
/// case-insensitively.
pub fn is_markdown(path: &Path) -> bool {
    matches!(
        path.extension()
            .and_then(|extension| extension.to_str())
            .map(|extension| extension.to_ascii_lowercase())
            .as_deref(),
        Some(extension) if MARKDOWN_EXTENSIONS.contains(&extension)
    )
}

/// Scans one root with the production file cap.
#[cfg(test)]
pub fn scan_markdown_tree(root: &Path) -> ScanOutcome {
    scan_markdown_tree_with_limit(root, MAX_IMPORT_FILES)
}

/// Scans one root with a caller-supplied cap. Test-only so the cap can be
/// exercised without creating 5,000 files.
#[cfg(test)]
pub fn scan_markdown_tree_with_limit(root: &Path, limit: usize) -> ScanOutcome {
    let cancel = AtomicBool::new(false);
    let found = AtomicUsize::new(0);
    scan_markdown_trees(&[root.to_path_buf()], limit, &cancel, &found)
}

/// Scans every root recursively for Markdown files.
///
/// Hidden entries, [`IGNORED_DIRS`], and directories nested deeper than
/// [`MAX_SCAN_DEPTH`] are skipped. Directories are de-duplicated by canonical
/// path so a symlink cycle terminates. Found paths are canonicalized, deduped,
/// sorted, and capped at `limit`; `found` is updated as files are discovered so
/// the UI can report progress.
pub fn scan_markdown_trees(
    roots: &[PathBuf],
    limit: usize,
    cancel: &AtomicBool,
    found: &AtomicUsize,
) -> ScanOutcome {
    let mut outcome = ScanOutcome::default();
    let mut seen_dirs: HashSet<PathBuf> = HashSet::new();
    let mut seen_files: HashSet<PathBuf> = HashSet::new();
    let mut stack: Vec<(PathBuf, usize)> = Vec::new();

    for root in roots {
        if cancel.load(Ordering::Relaxed) {
            outcome.cancelled = true;
            return outcome;
        }
        let Ok(metadata) = fs::metadata(root) else {
            outcome.unreadable_dirs += 1;
            continue;
        };
        if !metadata.is_dir() {
            // A caller may hand us a Markdown file directly (e.g. a drop that
            // mixed folders and files); tolerate it instead of failing.
            if metadata.is_file() && is_markdown(root) {
                let canonical = fs::canonicalize(root).unwrap_or_else(|_| root.clone());
                if seen_files.insert(canonical.clone()) {
                    found.fetch_add(1, Ordering::Relaxed);
                    outcome.files.push(canonical);
                }
            }
            continue;
        }
        let canonical = fs::canonicalize(root).unwrap_or_else(|_| root.clone());
        if seen_dirs.insert(canonical.clone()) {
            stack.push((canonical, 0));
        }
    }

    'scan: while let Some((dir, depth)) = stack.pop() {
        if cancel.load(Ordering::Relaxed) {
            outcome.cancelled = true;
            return outcome;
        }
        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(_) => {
                outcome.unreadable_dirs += 1;
                continue;
            }
        };
        for entry in entries {
            if cancel.load(Ordering::Relaxed) {
                outcome.cancelled = true;
                return outcome;
            }
            let Ok(entry) = entry else {
                continue;
            };
            let name = entry.file_name();
            // Hidden files and directories (including `.git`) are skipped
            // wholesale; the ignore list then covers well-known generated trees.
            if name.to_string_lossy().starts_with('.') {
                let path = entry.path();
                if fs::metadata(&path).is_ok_and(|metadata| metadata.is_dir()) {
                    outcome.ignored_dirs += 1;
                }
                continue;
            }
            let path = entry.path();
            // `fs::metadata` follows symlinks; `seen_dirs` makes loops finite.
            let Ok(metadata) = fs::metadata(&path) else {
                continue;
            };
            if metadata.is_dir() {
                if IGNORED_DIRS
                    .iter()
                    .any(|ignored| name == std::ffi::OsStr::new(ignored))
                {
                    outcome.ignored_dirs += 1;
                    continue;
                }
                if depth + 1 > MAX_SCAN_DEPTH {
                    outcome.ignored_dirs += 1;
                    continue;
                }
                let canonical = fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
                if seen_dirs.insert(canonical.clone()) {
                    stack.push((canonical, depth + 1));
                }
            } else if metadata.is_file() && is_markdown(&path) {
                let canonical = fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
                if seen_files.insert(canonical.clone()) {
                    if outcome.files.len() >= limit {
                        outcome.truncated = true;
                        break 'scan;
                    }
                    found.fetch_add(1, Ordering::Relaxed);
                    outcome.files.push(canonical);
                }
            }
        }
    }

    outcome.files.sort();
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    fn tempdir() -> tempfile::TempDir {
        tempfile::tempdir().expect("tempdir")
    }

    fn write(path: &Path, contents: &str) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, contents).unwrap();
    }

    #[test]
    fn collects_nested_markdown_and_ignores_generated_trees() {
        let dir = tempdir();
        let root = dir.path();

        write(&root.join("one.md"), "# one");
        write(&root.join("nested/two.markdown"), "# two");
        write(&root.join("nested/deeper/three.mdown"), "# three");
        write(&root.join("nested/deeper/four.mkd"), "# four");
        write(&root.join("notes.txt"), "not markdown");
        write(&root.join("image.png"), "not markdown");
        write(&root.join(".hidden.md"), "# hidden");
        write(&root.join(".git/config.md"), "# git");
        write(&root.join("node_modules/pkg/readme.md"), "# vendor");
        write(&root.join("target/doc/page.md"), "# build");
        write(&root.join("dist/bundle.md"), "# dist");
        write(&root.join("build/out.md"), "# build");
        write(&root.join("nested/.private/secret.md"), "# hidden dir");

        let outcome = scan_markdown_tree(root);

        let names: Vec<String> = outcome
            .files
            .iter()
            .map(|path| {
                path.strip_prefix(fs::canonicalize(root).unwrap())
                    .unwrap()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        assert_eq!(
            names,
            vec![
                "nested/deeper/four.mkd",
                "nested/deeper/three.mdown",
                "nested/two.markdown",
                "one.md",
            ]
        );
        assert!(!outcome.truncated);
        assert!(!outcome.cancelled);
        assert!(outcome.ignored_dirs >= 6);
    }

    #[test]
    fn deduplicates_a_symlink_cycle() {
        let dir = tempdir();
        let root = dir.path();
        write(&root.join("keep/a.md"), "# a");

        #[cfg(unix)]
        std::os::unix::fs::symlink(root, root.join("keep/loop")).unwrap();

        let outcome = scan_markdown_tree(root);

        assert_eq!(outcome.files.len(), 1);
        assert!(outcome.files[0].ends_with("keep/a.md"));
    }

    #[test]
    fn caps_the_scan_and_reports_truncation() {
        let dir = tempdir();
        let root = dir.path();
        for index in 0..4 {
            write(&root.join(format!("note-{index}.md")), "# note");
        }

        let outcome = scan_markdown_tree_with_limit(root, 2);
        assert_eq!(outcome.files.len(), 2);
        assert!(outcome.truncated);

        let exact = scan_markdown_tree_with_limit(root, 4);
        assert_eq!(exact.files.len(), 4);
        assert!(!exact.truncated);
    }

    #[test]
    fn a_short_circuited_cancel_returns_no_files() {
        let dir = tempdir();
        let root = dir.path();
        write(&root.join("a.md"), "# a");

        let cancel = AtomicBool::new(true);
        let found = AtomicUsize::new(0);
        let outcome = scan_markdown_trees(&[root.to_path_buf()], MAX_IMPORT_FILES, &cancel, &found);

        assert!(outcome.cancelled);
        assert!(outcome.files.is_empty());
    }

    #[test]
    fn counts_missing_roots_as_unreadable() {
        let dir = tempdir();
        let missing = dir.path().join("does-not-exist");

        let outcome = scan_markdown_tree(&missing);

        assert!(outcome.files.is_empty());
        assert_eq!(outcome.unreadable_dirs, 1);
    }

    #[cfg(unix)]
    #[test]
    fn counts_unreadable_directories_without_aborting() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempdir();
        let root = dir.path();
        write(&root.join("good.md"), "# good");
        let locked = root.join("locked");
        fs::create_dir_all(&locked).unwrap();
        write(&locked.join("inner.md"), "# inner");
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();

        let readable = fs::read_dir(&locked).is_ok();
        let outcome = scan_markdown_tree(root);

        fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
        if readable {
            // Running as root (or on a filesystem that ignores permissions);
            // the counter path cannot be exercised here.
            return;
        }
        assert!(outcome.files.iter().any(|path| path.ends_with("good.md")));
        assert_eq!(outcome.unreadable_dirs, 1);
    }

    #[test]
    fn only_markdown_extensions_are_matched() {
        for name in ["a.md", "a.MARKDOWN", "a.mdown", "a.mkd"] {
            assert!(is_markdown(Path::new(name)), "{name}");
        }
        for name in ["a.txt", "a.png", "a.md.bak", "a"] {
            assert!(!is_markdown(Path::new(name)), "{name}");
        }
    }
}
