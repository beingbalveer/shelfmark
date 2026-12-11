use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

pub const SIDEBAR_DEFAULT_WIDTH: f32 = 240.0;
pub const SIDEBAR_MIN_WIDTH: f32 = 220.0;
pub const SIDEBAR_MAX_WIDTH: f32 = 420.0;

/// Deepest allowed folder nesting. A root folder sits at depth 0, so a chain
/// of nine folders (root plus eight children) is the limit.
pub const MAX_FOLDER_DEPTH: usize = 8;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ViewMode {
    #[default]
    Preview,
    Edit,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThemePreference {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Settings {
    pub theme: ThemePreference,
    #[serde(default = "default_font_size")]
    pub font_size: f32,
    #[serde(default = "default_sidebar_width")]
    pub sidebar_width: f32,
}

fn default_font_size() -> f32 {
    16.0
}

fn default_sidebar_width() -> f32 {
    SIDEBAR_DEFAULT_WIDTH
}

/// Clamp a persisted sidebar width to the supported range.
pub fn clamp_sidebar_width(width: f32) -> f32 {
    clamp_sidebar_width_to(width, f32::INFINITY)
}

/// Clamp a sidebar width to the supported range, never exceeding half of the
/// window. The minimum wins when the window is too narrow for both bounds.
pub fn clamp_sidebar_width_to(width: f32, window_width: f32) -> f32 {
    if width.is_nan() {
        return SIDEBAR_DEFAULT_WIDTH;
    }
    width.clamp(SIDEBAR_MIN_WIDTH, sidebar_max_width(window_width))
}

pub fn sidebar_max_width(window_width: f32) -> f32 {
    let half = window_width * 0.5;
    if half.is_finite() {
        SIDEBAR_MAX_WIDTH.min(half).max(SIDEBAR_MIN_WIDTH)
    } else {
        SIDEBAR_MAX_WIDTH
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: ThemePreference::System,
            font_size: default_font_size(),
            sidebar_width: default_sidebar_width(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Folder {
    pub id: u64,
    pub name: String,
    pub parent: Option<u64>,
}

/// Why a folder reparent request was refused. The library is left untouched
/// whenever a move is rejected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FolderMoveError {
    /// The folder or the target parent does not exist.
    NotFound,
    /// The folder cannot become its own parent.
    IntoItself,
    /// The target folder lives inside the folder being moved.
    IntoDescendant,
    /// The move would push the subtree past [`MAX_FOLDER_DEPTH`].
    TooDeep,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LibraryFile {
    pub id: u64,
    pub path: PathBuf,
    pub name: String,
    pub in_inbox: bool,
    pub folders: Vec<u64>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Library {
    pub next_id: u64,
    pub folders: Vec<Folder>,
    pub files: Vec<LibraryFile>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct WindowRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Session {
    pub files: Vec<PathBuf>,
    pub active: usize,
    pub modes: Vec<ViewMode>,
    pub window: Option<WindowRect>,
}

pub struct Store {
    pub library: Library,
    pub session: Session,
    pub settings: Settings,
    pub dir: PathBuf,
}

impl Store {
    pub fn load() -> Self {
        Self::at(data_dir())
    }

    pub(crate) fn at(dir: PathBuf) -> Self {
        let _ = fs::create_dir_all(&dir);

        let mut library: Library = fs::read(dir.join("library.json"))
            .ok()
            .and_then(|data| serde_json::from_slice(&data).ok())
            .unwrap_or_default();
        library.normalize_paths();

        let session = fs::read(dir.join("session.json"))
            .ok()
            .and_then(|data| serde_json::from_slice(&data).ok())
            .unwrap_or_default();

        let mut settings: Settings = fs::read(dir.join("settings.json"))
            .ok()
            .and_then(|data| serde_json::from_slice(&data).ok())
            .unwrap_or_default();
        settings.sidebar_width = clamp_sidebar_width(settings.sidebar_width);

        Self {
            library,
            session,
            settings,
            dir,
        }
    }

    pub fn save_library(&self) {
        if let Ok(data) = serde_json::to_vec_pretty(&self.library) {
            atomic_write(&self.dir.join("library.json"), &data);
        }
    }

    pub fn save_session(&self) {
        if let Ok(data) = serde_json::to_vec_pretty(&self.session) {
            atomic_write(&self.dir.join("session.json"), &data);
        }
    }

    pub fn save_settings(&self) {
        if let Ok(data) = serde_json::to_vec_pretty(&self.settings) {
            atomic_write(&self.dir.join("settings.json"), &data);
        }
    }
}

fn atomic_write(path: &Path, data: &[u8]) {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        let _ = fs::create_dir_all(parent);
    }

    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| "data.json".to_string());
    let temp = path.with_file_name(format!("{name}.tmp-{}", std::process::id()));

    if fs::write(&temp, data).is_ok() && fs::rename(&temp, path).is_ok() {
        return;
    }
    let _ = fs::remove_file(&temp);
}

pub fn data_dir() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Library/Application Support/Shelfmark")
}

pub fn canonical_path(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

impl Library {
    pub(crate) fn normalize_paths(&mut self) {
        let mut files: Vec<LibraryFile> = Vec::with_capacity(self.files.len());
        let mut index: HashMap<PathBuf, usize> = HashMap::new();
        for mut file in self.files.drain(..) {
            file.path = canonical_path(&file.path);
            if let Some(&existing_index) = index.get(&file.path) {
                let existing = &mut files[existing_index];
                existing.in_inbox |= file.in_inbox;
                for folder in file.folders {
                    if !existing.folders.contains(&folder) {
                        existing.folders.push(folder);
                    }
                }
            } else {
                index.insert(file.path.clone(), files.len());
                files.push(file);
            }
        }
        self.files = files;

        let folder_ids: Vec<u64> = self.folders.iter().map(|folder| folder.id).collect();
        for folder in &mut self.folders {
            if let Some(parent) = folder.parent
                && !folder_ids.contains(&parent)
            {
                folder.parent = None;
            }
        }

        let max_file = self.files.iter().map(|file| file.id).max().unwrap_or(0);
        let max_folder = self
            .folders
            .iter()
            .map(|folder| folder.id)
            .max()
            .unwrap_or(0);
        self.next_id = self.next_id.max(max_file).max(max_folder);
    }

    pub fn file_by_path(&self, path: &Path) -> Option<&LibraryFile> {
        if let Some(file) = self.files.iter().find(|file| file.path.as_path() == path) {
            return Some(file);
        }

        let canonical = canonical_path(path);
        self.files.iter().find(|file| file.path == canonical)
    }

    pub fn ensure_file(&mut self, path: &Path) -> u64 {
        let canonical = canonical_path(path);
        if let Some(file) = self.files.iter().find(|file| file.path == canonical) {
            return file.id;
        }

        let name = canonical
            .file_stem()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| "Untitled".to_string());
        let id = self.next_id();
        self.files.push(LibraryFile {
            id,
            path: canonical,
            name: name.clone(),
            in_inbox: true,
            folders: Vec::new(),
        });
        id
    }

    pub fn relocate_file(&mut self, old_path: &Path, new_path: &Path) -> u64 {
        let old = canonical_path(old_path);
        let new = canonical_path(new_path);
        let name = new
            .file_stem()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| "Untitled".to_string());
        if let Some(existing) = self.files.iter().find(|file| file.path == new) {
            let id = existing.id;
            self.files.retain(|file| file.id == id || file.path != old);
            return id;
        }
        if let Some(file) = self.files.iter_mut().find(|file| file.path == old) {
            file.path = new;
            file.name = name;
            return file.id;
        }
        self.ensure_file(&new)
    }

    pub fn next_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    pub fn create_folder(&mut self, parent: Option<u64>) -> u64 {
        let id = self.next_id();
        let name = self.next_folder_name();
        self.folders.push(Folder { id, name, parent });
        id
    }

    fn next_folder_name(&self) -> String {
        let mut count = self.folders.len() + 1;
        loop {
            let name = format!("Folder {count}");
            if !self.folder_name_taken(&name, None) {
                return name;
            }
            count += 1;
        }
    }

    fn folder_name_taken(&self, name: &str, exclude: Option<u64>) -> bool {
        self.folders.iter().any(|folder| {
            Some(folder.id) != exclude && folder.name.eq_ignore_ascii_case(name.trim())
        })
    }

    /// Trims the requested name and appends a numeric suffix until it no longer
    /// collides with another folder (case-insensitive). An empty request falls
    /// back to `New Folder`.
    pub fn unique_folder_name(&self, desired: &str, exclude: Option<u64>) -> String {
        let base = desired.trim();
        let base = if base.is_empty() { "New Folder" } else { base };
        if !self.folder_name_taken(base, exclude) {
            return base.to_string();
        }
        let mut suffix = 2;
        loop {
            let candidate = format!("{base} {suffix}");
            if !self.folder_name_taken(&candidate, exclude) {
                return candidate;
            }
            suffix += 1;
        }
    }

    /// Renames a folder, returning the unique name that was applied.
    pub fn rename_folder(&mut self, id: u64, name: &str) -> Option<String> {
        let name = self.unique_folder_name(name, Some(id));
        let folder = self.folders.iter_mut().find(|folder| folder.id == id)?;
        folder.name = name.clone();
        Some(name)
    }

    pub fn delete_folder(&mut self, id: u64) {
        let mut remove = vec![id];
        let mut index = 0;
        while index < remove.len() {
            let parent = remove[index];
            for folder in &self.folders {
                if folder.parent == Some(parent) {
                    remove.push(folder.id);
                }
            }
            index += 1;
        }

        self.folders.retain(|folder| !remove.contains(&folder.id));
        for file in &mut self.files {
            file.folders.retain(|folder_id| !remove.contains(folder_id));
            if file.folders.is_empty() {
                file.in_inbox = true;
            }
        }
    }

    pub fn add_file_to_folder(&mut self, path: &Path, folder_id: u64) {
        let file_id = self.ensure_file(path);
        if let Some(file) = self.files.iter_mut().find(|file| file.id == file_id) {
            if !file.folders.contains(&folder_id) {
                file.folders.push(folder_id);
            }
            file.in_inbox = false;
        }
    }

    pub fn remove_file_from_folder(&mut self, path: &Path, folder_id: u64) {
        if let Some(file) = self.file_by_path(path).map(|file| file.id)
            && let Some(target) = self.files.iter_mut().find(|target| target.id == file)
        {
            target.folders.retain(|id| *id != folder_id);
            if target.folders.is_empty() {
                target.in_inbox = true;
            }
        }
    }

    pub fn root_folders(&self) -> Vec<&Folder> {
        self.folders
            .iter()
            .filter(|folder| folder.parent.is_none())
            .collect()
    }

    pub fn children(&self, parent: u64) -> Vec<&Folder> {
        self.folders
            .iter()
            .filter(|folder| folder.parent == Some(parent))
            .collect()
    }

    fn folder(&self, id: u64) -> Option<&Folder> {
        self.folders.iter().find(|folder| folder.id == id)
    }

    /// Nesting depth of a folder; a root folder is at depth 0. Ancestor walks
    /// stop at the first repeated folder so hand-edited cyclic parent data
    /// cannot hang the caller.
    pub fn folder_depth(&self, folder_id: u64) -> usize {
        let mut depth = 0;
        let mut cursor = folder_id;
        let mut visited = HashSet::new();
        visited.insert(cursor);
        while let Some(parent) = self.folder(cursor).and_then(|folder| folder.parent) {
            if !visited.insert(parent) {
                break;
            }
            depth += 1;
            cursor = parent;
        }
        depth
    }

    /// Whether `folder_id` sits anywhere below `ancestor_id`. The walk is
    /// cycle-safe, so corrupt parent data cannot loop forever.
    pub fn is_folder_descendant(&self, folder_id: u64, ancestor_id: u64) -> bool {
        let mut cursor = folder_id;
        let mut visited = HashSet::new();
        visited.insert(cursor);
        while let Some(parent) = self.folder(cursor).and_then(|folder| folder.parent) {
            if parent == ancestor_id {
                return true;
            }
            if !visited.insert(parent) {
                return false;
            }
            cursor = parent;
        }
        false
    }

    /// Height of a folder subtree; a leaf is 0, its parent 1. The traversal
    /// keeps a visited set so cyclic data terminates.
    pub fn subtree_height(&self, folder_id: u64) -> usize {
        let mut height = 0;
        let mut stack = vec![(folder_id, 0usize)];
        let mut visited = HashSet::new();
        while let Some((id, level)) = stack.pop() {
            if !visited.insert(id) {
                continue;
            }
            height = height.max(level);
            for child in self.children(id) {
                if !visited.contains(&child.id) {
                    stack.push((child.id, level + 1));
                }
            }
        }
        height
    }

    /// Checks a reparent request without mutating anything.
    pub fn can_move_folder(
        &self,
        folder_id: u64,
        new_parent: Option<u64>,
    ) -> Result<(), FolderMoveError> {
        if self.folder(folder_id).is_none() {
            return Err(FolderMoveError::NotFound);
        }
        match new_parent {
            Some(parent) if parent == folder_id => return Err(FolderMoveError::IntoItself),
            Some(parent) => {
                if self.folder(parent).is_none() {
                    return Err(FolderMoveError::NotFound);
                }
                if self.is_folder_descendant(parent, folder_id) {
                    return Err(FolderMoveError::IntoDescendant);
                }
            }
            None => {}
        }

        let target_depth = new_parent
            .map(|parent| self.folder_depth(parent) + 1)
            .unwrap_or(0);
        if target_depth + self.subtree_height(folder_id) > MAX_FOLDER_DEPTH {
            return Err(FolderMoveError::TooDeep);
        }
        Ok(())
    }

    /// Reparents a folder after validating the move. Only `Folder.parent`
    /// changes: sibling order, folder membership, and files stay untouched.
    pub fn move_folder(
        &mut self,
        folder_id: u64,
        new_parent: Option<u64>,
    ) -> Result<(), FolderMoveError> {
        self.can_move_folder(folder_id, new_parent)?;
        let folder = self
            .folders
            .iter_mut()
            .find(|folder| folder.id == folder_id)
            .expect("validated folder exists");
        folder.parent = new_parent;
        Ok(())
    }

    pub fn files_in_folder(&self, folder_id: u64) -> Vec<&LibraryFile> {
        let mut files: Vec<_> = self
            .files
            .iter()
            .filter(|file| file.folders.contains(&folder_id))
            .collect();
        files.sort_by_key(|a| a.name.to_lowercase());
        files
    }

    pub fn inbox_files(&self) -> Vec<&LibraryFile> {
        let mut files: Vec<_> = self.files.iter().filter(|file| file.in_inbox).collect();
        files.sort_by_key(|a| a.name.to_lowercase());
        files
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_paths() -> (PathBuf, PathBuf) {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("shelfmark-store-{stamp}"));
        fs::create_dir_all(&dir).unwrap();
        let first = dir.join("one.md");
        let second = dir.join("two.md");
        fs::write(&first, "# one").unwrap();
        fs::write(&second, "# two").unwrap();
        (first, second)
    }

    #[test]
    fn supports_multiple_folder_membership_without_copies() {
        let (first, _) = temp_paths();
        let mut library = Library::default();
        let folder_a = library.create_folder(None);
        let folder_b = library.create_folder(None);

        library.add_file_to_folder(&first, folder_a);
        library.add_file_to_folder(&first, folder_b);

        assert_eq!(library.files.len(), 1);
        let file = &library.files[0];
        assert_eq!(file.folders.len(), 2);
        assert!(!file.in_inbox);
        assert_eq!(library.files_in_folder(folder_a).len(), 1);
        assert_eq!(library.files_in_folder(folder_b).len(), 1);
        assert_eq!(fs::read_to_string(&first).unwrap(), "# one");
    }

    #[test]
    fn removing_last_folder_returns_file_to_inbox() {
        let (first, _) = temp_paths();
        let mut library = Library::default();
        let folder = library.create_folder(None);
        library.add_file_to_folder(&first, folder);

        library.remove_file_from_folder(&first, folder);

        assert!(library.files[0].in_inbox);
        assert!(library.files[0].folders.is_empty());
        assert!(library.inbox_files().len() == 1);
    }

    #[test]
    fn creating_folders_keeps_generated_names_unique() {
        let mut library = Library::default();
        let first = library.create_folder(None);
        let second = library.create_folder(None);
        library.delete_folder(first);
        let third = library.create_folder(None);

        assert_eq!(library.folders[0].id, second);
        assert_eq!(library.folders[0].name, "Folder 2");
        assert_eq!(library.folders[1].id, third);
        assert_eq!(library.folders[1].name, "Folder 3");
    }

    #[test]
    fn renaming_a_folder_disambiguates_case_insensitively() {
        let mut library = Library::default();
        let first = library.create_folder(None);
        let second = library.create_folder(None);
        library.rename_folder(first, "Research");
        let applied = library.rename_folder(second, "research");

        assert_eq!(applied.as_deref(), Some("research 2"));
        assert_eq!(library.folders[0].name, "Research");
        assert_eq!(library.folders[1].name, "research 2");
        assert_eq!(
            library.unique_folder_name("  research ", None),
            "research 3"
        );
        assert_eq!(
            library.unique_folder_name("  research ", Some(first)),
            "research"
        );
        assert_eq!(
            library.unique_folder_name("   ", Some(second)),
            "New Folder"
        );
    }

    #[test]
    fn deleting_folder_tree_keeps_files_on_disk() {
        let (first, second) = temp_paths();
        let mut library = Library::default();
        let parent = library.create_folder(None);
        let child = library.create_folder(Some(parent));
        library.add_file_to_folder(&first, parent);
        library.add_file_to_folder(&second, child);

        library.delete_folder(parent);

        assert!(library.folders.is_empty());
        assert_eq!(library.files.len(), 2);
        assert!(library.files.iter().all(|file| file.in_inbox));
        assert!(first.exists());
        assert!(second.exists());
    }

    #[test]
    fn orphaned_folders_are_reparented_to_root() {
        let mut library = Library {
            folders: vec![Folder {
                id: 7,
                name: "Orphan".into(),
                parent: Some(404),
            }],
            ..Default::default()
        };

        library.normalize_paths();

        assert_eq!(library.folders[0].parent, None);
    }

    #[test]
    fn relocating_a_missing_file_updates_the_library_entry() {
        let (first, second) = temp_paths();
        let mut library = Library::default();
        let folder = library.create_folder(None);
        library.add_file_to_folder(&first, folder);
        let old_id = library.files[0].id;

        let id = library.relocate_file(&first, &second);

        assert_eq!(id, old_id);
        assert_eq!(library.files.len(), 1);
        assert_eq!(library.files[0].path, canonical_path(&second));
        assert_eq!(library.files[0].name, "two");
        assert_eq!(library.files[0].folders, vec![folder]);
    }

    #[test]
    fn settings_default_font_and_theme_round_trip() {
        let parsed: Settings = serde_json::from_str(r#"{"theme":"System"}"#).unwrap();
        assert_eq!(parsed.theme, ThemePreference::System);
        assert_eq!(parsed.font_size, 16.0);
        assert_eq!(parsed.sidebar_width, SIDEBAR_DEFAULT_WIDTH);

        let settings = Settings {
            theme: ThemePreference::Dark,
            font_size: 18.0,
            sidebar_width: 320.0,
        };
        let encoded = serde_json::to_vec(&settings).unwrap();
        let decoded: Settings = serde_json::from_slice(&encoded).unwrap();
        assert_eq!(decoded.theme, ThemePreference::Dark);
        assert_eq!(decoded.font_size, 18.0);
        assert_eq!(decoded.sidebar_width, 320.0);
    }

    #[test]
    fn sidebar_width_clamps_to_supported_range() {
        assert_eq!(SIDEBAR_MIN_WIDTH, 220.0);
        assert_eq!(clamp_sidebar_width(120.0), 220.0);
        assert_eq!(clamp_sidebar_width(219.0), 220.0);
        assert_eq!(clamp_sidebar_width(220.0), 220.0);
        assert_eq!(clamp_sidebar_width(SIDEBAR_DEFAULT_WIDTH), 240.0);
        assert_eq!(clamp_sidebar_width(900.0), SIDEBAR_MAX_WIDTH);
        assert_eq!(clamp_sidebar_width(f32::NAN), SIDEBAR_DEFAULT_WIDTH);

        assert_eq!(clamp_sidebar_width_to(400.0, 700.0), 350.0);
        assert_eq!(clamp_sidebar_width_to(999.0, 1800.0), SIDEBAR_MAX_WIDTH);
        assert_eq!(clamp_sidebar_width_to(120.0, 1800.0), 220.0);
        assert_eq!(clamp_sidebar_width_to(400.0, 300.0), 220.0);
    }

    #[test]
    fn loading_settings_clamps_sidebar_width() {
        let dir =
            std::env::temp_dir().join(format!("shelfmark-settings-clamp-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("settings.json"),
            r#"{"theme":"Light","font_size":16.0,"sidebar_width":999.0}"#,
        )
        .unwrap();

        let store = Store::at(dir.clone());
        assert_eq!(store.settings.sidebar_width, SIDEBAR_MAX_WIDTH);

        fs::write(
            dir.join("settings.json"),
            r#"{"theme":"Light","font_size":16.0,"sidebar_width":12.0}"#,
        )
        .unwrap();
        let store = Store::at(dir.clone());
        assert_eq!(store.settings.sidebar_width, SIDEBAR_MIN_WIDTH);

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn library_and_session_json_round_trip() {
        let mut library = Library::default();
        let folder = library.create_folder(None);
        library.folders[0].name = "Research".into();
        assert_eq!(folder, library.folders[0].id);

        let encoded = serde_json::to_vec(&library).unwrap();
        let decoded: Library = serde_json::from_slice(&encoded).unwrap();
        assert_eq!(decoded.folders[0].name, "Research");

        let session = Session {
            files: vec![PathBuf::from("/tmp/one.md")],
            active: 0,
            modes: vec![ViewMode::Preview],
            window: Some(WindowRect {
                x: 10.0,
                y: 20.0,
                width: 1200.0,
                height: 800.0,
            }),
        };
        let encoded = serde_json::to_vec(&session).unwrap();
        let decoded: Session = serde_json::from_slice(&encoded).unwrap();
        assert_eq!(decoded.files.len(), 1);
        assert_eq!(decoded.modes[0], ViewMode::Preview);
        assert_eq!(decoded.window.unwrap().width, 1200.0);
    }

    #[test]
    fn duplicate_canonical_paths_merge_on_load() {
        let (first, _) = temp_paths();
        let dir = first.parent().unwrap().join("store");
        fs::create_dir_all(&dir).unwrap();

        let alias = first.parent().unwrap().join(".").join("one.md");
        let library = Library {
            next_id: 2,
            folders: vec![
                Folder {
                    id: 1,
                    name: "A".into(),
                    parent: None,
                },
                Folder {
                    id: 2,
                    name: "B".into(),
                    parent: None,
                },
            ],
            files: vec![
                LibraryFile {
                    id: 1,
                    path: first.clone(),
                    name: "one".into(),
                    in_inbox: false,
                    folders: vec![1],
                },
                LibraryFile {
                    id: 2,
                    path: alias,
                    name: "one".into(),
                    in_inbox: true,
                    folders: vec![2, 1],
                },
            ],
        };
        fs::write(
            dir.join("library.json"),
            serde_json::to_vec(&library).unwrap(),
        )
        .unwrap();

        let store = Store::at(dir);
        assert_eq!(store.library.files.len(), 1);
        let file = &store.library.files[0];
        assert_eq!(file.id, 1);
        assert_eq!(file.folders, vec![1, 2]);
        assert!(file.in_inbox);
        assert_eq!(file.path, canonical_path(&first));
        assert_eq!(store.library.next_id, 2);
    }

    #[test]
    fn file_lookup_resolves_canonical_and_non_canonical_paths() {
        let (first, _) = temp_paths();
        let canonical = canonical_path(&first);
        let mut library = Library::default();

        let id = library.ensure_file(&first);
        assert_eq!(library.files.len(), 1);
        assert_eq!(library.files[0].path, canonical);

        assert_eq!(library.file_by_path(&canonical).unwrap().id, id);
        assert_eq!(library.file_by_path(&first).unwrap().id, id);

        let non_canonical = first.parent().unwrap().join(".").join("one.md");
        assert_eq!(library.file_by_path(&non_canonical).unwrap().id, id);
        assert_eq!(library.ensure_file(&non_canonical), id);
        assert_eq!(library.files.len(), 1);
    }

    #[test]
    fn atomic_saves_round_trip() {
        let (first, _) = temp_paths();
        let dir = first.parent().unwrap().join("store");
        let mut store = Store::at(dir.clone());
        let folder = store.library.create_folder(None);
        store.library.add_file_to_folder(&first, folder);
        store.session.files = vec![first.clone()];
        store.session.modes = vec![ViewMode::Edit];
        store.session.window = Some(WindowRect {
            x: 1.0,
            y: 2.0,
            width: 800.0,
            height: 600.0,
        });
        store.settings.theme = ThemePreference::Dark;
        let next_id = store.library.next_id;

        store.save_library();
        store.save_session();
        store.save_settings();

        for name in ["library.json", "session.json", "settings.json"] {
            assert!(dir.join(name).exists());
        }
        assert!(fs::read_dir(&dir).unwrap().all(|entry| {
            !entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .contains(".tmp-")
        }));

        let loaded = Store::at(dir);
        assert_eq!(loaded.library.files.len(), 1);
        assert_eq!(loaded.library.files[0].path, canonical_path(&first));
        assert_eq!(loaded.library.files[0].folders, vec![folder]);
        assert_eq!(loaded.library.next_id, next_id);
        assert_eq!(loaded.session.files, vec![first]);
        assert_eq!(loaded.session.modes, vec![ViewMode::Edit]);
        assert_eq!(loaded.session.window.unwrap().width, 800.0);
        assert_eq!(loaded.settings.theme, ThemePreference::Dark);
    }

    #[test]
    fn moving_a_folder_reparents_it_without_reordering() {
        let mut library = Library::default();
        let target = library.create_folder(None);
        let moved = library.create_folder(None);
        let order: Vec<u64> = library.folders.iter().map(|folder| folder.id).collect();

        library.move_folder(moved, Some(target)).unwrap();

        assert_eq!(library.folder(moved).unwrap().parent, Some(target));
        assert_eq!(library.folder(target).unwrap().parent, None);
        assert_eq!(
            library
                .folders
                .iter()
                .map(|folder| folder.id)
                .collect::<Vec<_>>(),
            order
        );
    }

    #[test]
    fn dropping_a_folder_on_itself_is_rejected() {
        let mut library = Library::default();
        let parent = library.create_folder(None);
        let folder = library.create_folder(Some(parent));
        let parents: Vec<Option<u64>> = library.folders.iter().map(|f| f.parent).collect();

        assert_eq!(
            library.move_folder(folder, Some(folder)),
            Err(FolderMoveError::IntoItself)
        );

        assert_eq!(
            library.folders.iter().map(|f| f.parent).collect::<Vec<_>>(),
            parents
        );
    }

    #[test]
    fn dropping_a_folder_into_its_descendant_is_rejected() {
        let mut library = Library::default();
        let a = library.create_folder(None);
        let b = library.create_folder(Some(a));
        let c = library.create_folder(Some(b));
        let parents: Vec<Option<u64>> = library.folders.iter().map(|f| f.parent).collect();

        assert!(library.is_folder_descendant(c, a));
        assert!(library.is_folder_descendant(b, a));
        assert!(!library.is_folder_descendant(a, c));

        assert_eq!(
            library.move_folder(a, Some(c)),
            Err(FolderMoveError::IntoDescendant)
        );
        assert_eq!(
            library.move_folder(a, Some(b)),
            Err(FolderMoveError::IntoDescendant)
        );
        assert_eq!(
            library.folders.iter().map(|f| f.parent).collect::<Vec<_>>(),
            parents
        );
    }

    #[test]
    fn depth_cap_allows_the_last_level_and_rejects_one_more() {
        let mut library = Library::default();
        let other = library.create_folder(None);
        let root = library.create_folder(None);
        let mut parent = root;
        let mut chain = Vec::new();
        for _ in 0..8 {
            let child = library.create_folder(Some(parent));
            chain.push(child);
            parent = child;
        }

        assert_eq!(library.folder_depth(root), 0);
        assert_eq!(library.folder_depth(parent), 8);
        assert_eq!(library.subtree_height(root), 8);
        assert_eq!(library.subtree_height(parent), 0);

        // The chain starts in a root folder at depth 0. Moving it under
        // `other` adds one level and pushes the leaf to depth 9.
        assert_eq!(
            library.move_folder(root, Some(other)),
            Err(FolderMoveError::TooDeep)
        );
        // Its first child has height 7, so one level under `other` lands the
        // leaf exactly at the cap.
        library.move_folder(chain[0], Some(other)).unwrap();
        assert_eq!(library.folder_depth(parent), MAX_FOLDER_DEPTH);
    }

    #[test]
    fn moving_a_folder_to_root_clears_its_parent() {
        let mut library = Library::default();
        let parent = library.create_folder(None);
        let folder = library.create_folder(Some(parent));

        library.move_folder(folder, None).unwrap();

        assert_eq!(library.folder(folder).unwrap().parent, None);
        assert!(library.root_folders().iter().any(|f| f.id == folder));
    }

    #[test]
    fn moved_folder_parents_persist_across_reload() {
        let (first, _) = temp_paths();
        let dir = first.parent().unwrap().join("store-reparent");
        fs::create_dir_all(&dir).unwrap();
        let mut store = Store::at(dir.clone());
        let target = store.library.create_folder(None);
        let moved = store.library.create_folder(None);
        store.library.move_folder(moved, Some(target)).unwrap();
        store.library.add_file_to_folder(&first, moved);
        store.save_library();

        let loaded = Store::at(dir.clone());

        assert_eq!(loaded.library.folder(moved).unwrap().parent, Some(target));
        assert_eq!(loaded.library.files_in_folder(moved).len(), 1);
        assert!(loaded.library.files[0].folders.contains(&moved));

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn moving_a_folder_keeps_its_files_attached() {
        let (first, second) = temp_paths();
        let mut library = Library::default();
        let target = library.create_folder(None);
        let moved = library.create_folder(None);
        library.add_file_to_folder(&first, moved);
        library.add_file_to_folder(&second, moved);

        library.move_folder(moved, Some(target)).unwrap();

        assert_eq!(library.files_in_folder(moved).len(), 2);
        assert!(library.files.iter().all(|file| !file.in_inbox));
        assert!(first.exists());
        assert!(second.exists());
    }

    #[test]
    fn cyclic_parent_data_terminates_the_helpers() {
        let mut library = Library {
            next_id: 2,
            folders: vec![
                Folder {
                    id: 1,
                    name: "A".into(),
                    parent: Some(2),
                },
                Folder {
                    id: 2,
                    name: "B".into(),
                    parent: Some(1),
                },
            ],
            ..Default::default()
        };

        assert_eq!(library.folder_depth(1), 1);
        assert!(library.is_folder_descendant(1, 2));
        assert_eq!(library.subtree_height(1), 1);
        assert_eq!(
            library.move_folder(1, Some(2)),
            Err(FolderMoveError::IntoDescendant)
        );
        assert_eq!(library.move_folder(1, None), Ok(()));
        assert_eq!(library.folder(1).unwrap().parent, None);
    }
}
