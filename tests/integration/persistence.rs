//! Persistence safety: corrupt files, backup recovery, schema migration, save
//! failures, and a full round trip against a real data directory in a temp dir.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use shelfmark::store::{
    LibraryLoad, SCHEMA_VERSION, Session, Store, ThemePreference, ViewMode, WindowRect,
    canonical_path,
};
use tempfile::TempDir;

#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;

const LIBRARY: &str = "library.json";

fn data_dir(temp: &TempDir) -> PathBuf {
    temp.path().join("data")
}

fn write_file(path: &Path, bytes: &[u8]) {
    fs::create_dir_all(path.parent().expect("file has a parent")).unwrap();
    fs::write(path, bytes).unwrap();
}

fn read(path: &Path) -> Vec<u8> {
    fs::read(path).expect("read file")
}

/// Every `library.json.bak*` entry in the data directory.
fn backup_entries(dir: &Path) -> Vec<PathBuf> {
    fs::read_dir(dir)
        .expect("read data directory")
        .map(|entry| entry.expect("directory entry").path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("library.json.bak"))
        })
        .collect()
}

fn assert_corrupt(store: &Store, expected_path: &Path) {
    match &store.library_load {
        LibraryLoad::Corrupt { path, error } => {
            assert_eq!(path, expected_path);
            assert!(!error.is_empty(), "corrupt load must record an error");
        }
        other => panic!("expected a corrupt load outcome, got {other:?}"),
    }
}

#[test]
fn corrupt_library_is_reported_and_save_is_refused() {
    let temp = TempDir::new().unwrap();
    let data = data_dir(&temp);
    let path = data.join(LIBRARY);
    let corrupt = b"{\"next_id\": 1, \"folders\": [";
    write_file(&path, corrupt);

    let store = Store::at(data.clone());

    assert_corrupt(&store, &path);
    assert!(store.library.files.is_empty());
    assert!(store.library.folders.is_empty());

    let error = store.save_library().expect_err("save must be refused");
    assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    assert_eq!(
        read(&path),
        corrupt,
        "the unreadable file must be untouched"
    );
    assert!(
        backup_entries(&data).is_empty(),
        "a refused save must not rotate a backup"
    );
}

#[test]
fn backup_rotates_once_and_restores_the_previous_library() {
    let temp = TempDir::new().unwrap();
    let data = data_dir(&temp);

    let mut store = Store::at(data.clone());
    let alpha = store.library.create_folder(None);
    assert_eq!(
        store.library.rename_folder(alpha, "Alpha").as_deref(),
        Some("Alpha")
    );
    store.save_library().unwrap();
    let first = read(&data.join(LIBRARY));
    assert!(
        backup_entries(&data).is_empty(),
        "the first save has no previous file to rotate"
    );

    store.library.create_folder(None);
    store.save_library().unwrap();

    let backups = backup_entries(&data);
    assert_eq!(backups.len(), 1, "two saves leave exactly one backup");
    assert_eq!(read(&backups[0]), first, "the backup holds the first save");

    fs::write(data.join(LIBRARY), b"not a library").unwrap();

    let mut broken = Store::at(data.clone());
    assert_corrupt(&broken, &data.join(LIBRARY));

    broken.restore_from_backup().expect("restore from backup");
    assert_eq!(broken.library_load, LibraryLoad::RecoveredFromBackup);
    assert_eq!(
        broken.library.folders.len(),
        1,
        "only Alpha predates the backup"
    );
    assert_eq!(broken.library.folders[0].name, "Alpha");

    let reloaded = Store::at(data);
    assert_eq!(reloaded.library_load, LibraryLoad::Loaded);
    assert_eq!(reloaded.library.folders.len(), 1);
    assert_eq!(reloaded.library.folders[0].name, "Alpha");
    assert!(reloaded.library.files.is_empty());
}

#[test]
fn legacy_library_without_version_is_migrated_on_load_and_save() {
    let temp = TempDir::new().unwrap();
    let data = data_dir(&temp);
    let path = data.join(LIBRARY);
    write_file(&path, br#"{"next_id":0,"folders":[],"files":[]}"#);

    let store = Store::at(data);

    assert_eq!(store.library_load, LibraryLoad::Loaded);
    assert_eq!(store.library.version, SCHEMA_VERSION);

    store.save_library().unwrap();
    let saved: serde_json::Value =
        serde_json::from_slice(&read(&path)).expect("saved library is valid JSON");
    assert_eq!(saved["version"], SCHEMA_VERSION);
}

#[test]
fn library_newer_than_the_schema_is_unreadable_and_untouched() {
    let temp = TempDir::new().unwrap();
    let data = data_dir(&temp);
    let path = data.join(LIBRARY);
    let newer = format!(
        r#"{{"version":{},"next_id":0,"folders":[],"files":[]}}"#,
        SCHEMA_VERSION + 1
    );
    write_file(&path, newer.as_bytes());

    let store = Store::at(data);

    match &store.library_load {
        LibraryLoad::Corrupt { error, .. } => {
            assert!(error.contains("newer"), "unexpected error: {error}");
        }
        other => panic!("expected a corrupt load outcome, got {other:?}"),
    }
    assert!(store.save_library().is_err());
    assert_eq!(read(&path), newer.as_bytes());
}

#[cfg(unix)]
struct RestoreMode {
    path: PathBuf,
    mode: u32,
}

#[cfg(unix)]
impl Drop for RestoreMode {
    fn drop(&mut self) {
        let _ = fs::set_permissions(&self.path, fs::Permissions::from_mode(self.mode));
    }
}

#[cfg(unix)]
#[test]
fn save_library_fails_in_a_read_only_data_directory() {
    let temp = TempDir::new().unwrap();
    let data = data_dir(&temp);

    let mut store = Store::at(data.clone());
    store.library.create_folder(None);
    store.save_library().unwrap();
    let path = data.join(LIBRARY);
    let before = read(&path);

    let mode = fs::metadata(&data).unwrap().permissions().mode();
    fs::set_permissions(&data, fs::Permissions::from_mode(0o555)).unwrap();
    let _restore = RestoreMode {
        path: data.clone(),
        mode,
    };

    // Root and ACLs can make chmod ineffective; only assert when the write is
    // actually denied, and restore the mode on every path out of the test.
    let probe = data.join(".write-probe");
    if fs::write(&probe, b"probe").is_ok() {
        let _ = fs::remove_file(&probe);
        return;
    }

    let error = store
        .save_library()
        .expect_err("saving into a read-only directory must fail");
    assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
    assert_eq!(
        read(&path),
        before,
        "a failed save must leave the file intact"
    );
}

#[test]
fn full_round_trip_preserves_library_session_and_settings() {
    let temp = TempDir::new().unwrap();
    let data = data_dir(&temp);
    let docs = temp.path().join("docs");
    let one = docs.join("one.md");
    let two = docs.join("two.md");
    write_file(&one, b"# one");
    write_file(&two, b"# two");
    let one = canonical_path(&one);
    let two = canonical_path(&two);

    let mut store = Store::at(data.clone());
    let alpha = store.library.create_folder(None);
    store.library.rename_folder(alpha, "Alpha").unwrap();
    let beta = store.library.create_folder(Some(alpha));
    store.library.rename_folder(beta, "Beta").unwrap();
    store.library.add_file_to_folder(&one, alpha);
    store.library.add_file_to_folder(&two, beta);

    store.session = Session {
        version: SCHEMA_VERSION,
        files: vec![one.clone(), two.clone()],
        active: 1,
        modes: vec![ViewMode::Preview, ViewMode::Edit],
        pinned: vec![one.clone()],
        window: Some(WindowRect {
            x: 120.0,
            y: 80.0,
            width: 1024.0,
            height: 768.0,
        }),
        recent: vec![two.clone(), one.clone()],
    };
    store.settings.theme = ThemePreference::Dark;
    store.settings.font_size = 18.0;
    store.settings.ui_scale = 1.15;
    store.settings.sidebar_width = 300.0;

    store.save_library().unwrap();
    store.save_session().unwrap();
    store.save_settings().unwrap();

    let reloaded = Store::at(data);

    assert_eq!(reloaded.library_load, LibraryLoad::Loaded);
    assert_eq!(reloaded.library.folders.len(), 2);
    let alpha = reloaded
        .library
        .folders
        .iter()
        .find(|folder| folder.name == "Alpha")
        .expect("Alpha survives");
    let beta = reloaded
        .library
        .folders
        .iter()
        .find(|folder| folder.name == "Beta")
        .expect("Beta survives");
    assert_eq!(beta.parent, Some(alpha.id));

    assert_eq!(reloaded.library.files.len(), 2);
    let first = reloaded
        .library
        .file_by_path(&one)
        .expect("one.md survives");
    assert_eq!(first.folders, vec![alpha.id]);
    assert!(!first.in_inbox);
    let second = reloaded
        .library
        .file_by_path(&two)
        .expect("two.md survives");
    assert_eq!(second.folders, vec![beta.id]);
    assert!(!second.in_inbox);

    assert_eq!(reloaded.session.files, vec![one.clone(), two]);
    assert_eq!(reloaded.session.active, 1);
    assert_eq!(
        reloaded.session.modes,
        vec![ViewMode::Preview, ViewMode::Edit]
    );
    assert_eq!(reloaded.session.pinned, vec![one.clone()]);
    assert_eq!(reloaded.session.window, store.session.window);
    assert_eq!(reloaded.session.recent, store.session.recent);

    assert_eq!(reloaded.settings.theme, ThemePreference::Dark);
    assert_eq!(reloaded.settings.font_size, 18.0);
    assert_eq!(reloaded.settings.ui_scale, 1.15);
    assert_eq!(reloaded.settings.sidebar_width, 300.0);
}
