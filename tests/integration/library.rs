//! Library persistence against a real data directory in a temp dir.

use std::fs;
use std::path::Path;

use shelfmark::store::{
    Folder, Library, LibraryFile, SIDEBAR_DEFAULT_WIDTH, Store, ThemePreference, canonical_path,
};
use tempfile::TempDir;

fn write_library(dir: &Path, library: &Library) {
    fs::create_dir_all(dir).unwrap();
    let encoded = serde_json::to_vec_pretty(library).expect("serialize library");
    fs::write(dir.join("library.json"), encoded).unwrap();
}

#[test]
fn missing_data_directory_loads_defaults_and_is_created() {
    let temp = TempDir::new().unwrap();
    let data = temp.path().join("app-data/Shelfmark");
    assert!(!data.exists());

    let store = Store::at(data.clone());

    assert!(data.is_dir());
    assert!(store.library.files.is_empty());
    assert!(store.library.folders.is_empty());
    assert!(store.session.files.is_empty());
    assert_eq!(store.settings.theme, ThemePreference::System);
    assert_eq!(store.settings.sidebar_width, SIDEBAR_DEFAULT_WIDTH);
    assert_eq!(store.dir, data);
}

#[test]
fn duplicate_canonical_paths_merge_across_folders() {
    let temp = TempDir::new().unwrap();
    let data = temp.path().join("data");
    let docs = temp.path().join("docs");
    fs::create_dir_all(&docs).unwrap();
    let note = docs.join("one.md");
    fs::write(&note, "# one").unwrap();

    let library = Library {
        version: shelfmark::store::SCHEMA_VERSION,
        next_id: 0,
        folders: vec![
            Folder {
                id: 1,
                name: "Alpha".into(),
                parent: None,
            },
            Folder {
                id: 2,
                name: "Beta".into(),
                parent: None,
            },
        ],
        files: vec![
            LibraryFile {
                id: 1,
                path: note.clone(),
                name: "one".into(),
                in_inbox: false,
                folders: vec![1],
            },
            LibraryFile {
                id: 2,
                path: docs.join(".").join("one.md"),
                name: "one".into(),
                in_inbox: true,
                folders: vec![2, 1],
            },
        ],
    };
    write_library(&data, &library);

    let store = Store::at(data);

    assert_eq!(store.library.files.len(), 1);
    let file = &store.library.files[0];
    assert_eq!(file.id, 1);
    assert_eq!(file.path, canonical_path(&note));
    assert_eq!(file.folders, vec![1, 2]);
    assert!(file.in_inbox);
    assert_eq!(store.library.next_id, 2);
}

#[test]
fn relocating_a_missing_file_keeps_id_and_folders_across_reload() {
    let temp = TempDir::new().unwrap();
    let data = temp.path().join("data");
    let docs = temp.path().join("docs");
    fs::create_dir_all(&docs).unwrap();
    let old = docs.join("old.md");
    fs::write(&old, "# old").unwrap();

    let mut store = Store::at(data.clone());
    let folder = store.library.create_folder(None);
    store.library.add_file_to_folder(&old, folder);
    store.save_library().unwrap();
    let id = store.library.files[0].id;
    // Callers pass the library path (already canonical); the original file is
    // gone by the time relocation runs, so it can no longer be canonicalized.
    let old_path = store.library.files[0].path.clone();

    let new = docs.join("new.md");
    fs::rename(&old, &new).unwrap();
    assert_eq!(store.library.relocate_file(&old_path, &new), id);
    store.save_library().unwrap();

    let reloaded = Store::at(data);
    assert_eq!(reloaded.library.files.len(), 1);
    let file = &reloaded.library.files[0];
    assert_eq!(file.id, id);
    assert_eq!(file.path, canonical_path(&new));
    assert_eq!(file.name, "new");
    assert_eq!(file.folders, vec![folder]);
    assert!(!file.in_inbox);
}

#[test]
fn orphaned_folders_are_reparented_to_root_on_load() {
    let temp = TempDir::new().unwrap();
    let data = temp.path().join("data");
    let library = Library {
        version: shelfmark::store::SCHEMA_VERSION,
        next_id: 7,
        folders: vec![
            Folder {
                id: 7,
                name: "Orphan".into(),
                parent: Some(404),
            },
            Folder {
                id: 8,
                name: "Child".into(),
                parent: Some(7),
            },
        ],
        files: Vec::new(),
    };
    write_library(&data, &library);

    let store = Store::at(data);

    let orphan = store.library.folders.iter().find(|f| f.id == 7).unwrap();
    assert_eq!(orphan.parent, None);
    let child = store.library.folders.iter().find(|f| f.id == 8).unwrap();
    assert_eq!(child.parent, Some(7));
    assert_eq!(store.library.root_folders().len(), 1);
}
