use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// Current on-disk schema version for every file Shelfmark writes. Files
/// without a `version` field predate versioning and load as version `0`.
pub const SCHEMA_VERSION: u32 = 1;

use crate::logging;

pub const SIDEBAR_DEFAULT_WIDTH: f32 = 240.0;
pub const SIDEBAR_MIN_WIDTH: f32 = 220.0;
pub const SIDEBAR_MAX_WIDTH: f32 = 420.0;

/// Deepest allowed folder nesting. A root folder sits at depth 0, so a chain
/// of nine folders (root plus eight children) is the limit.
pub const MAX_FOLDER_DEPTH: usize = 8;

/// How many recently opened documents the File menu remembers.
pub const RECENT_LIMIT: usize = 10;

pub const FONT_SIZE_DEFAULT: f32 = 16.0;
pub const FONT_SIZE_MIN: f32 = 13.0;
pub const FONT_SIZE_MAX: f32 = 20.0;

pub const UI_SCALE_DEFAULT: f32 = 1.0;
pub const UI_SCALE_SMALL: f32 = 0.9;
pub const UI_SCALE_LARGE: f32 = 1.15;
pub const UI_SCALE_MIN: f32 = UI_SCALE_SMALL;
pub const UI_SCALE_MAX: f32 = UI_SCALE_LARGE;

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
    #[serde(default)]
    pub version: u32,
    pub theme: ThemePreference,
    #[serde(default = "default_font_size")]
    pub font_size: f32,
    #[serde(default = "default_ui_scale")]
    pub ui_scale: f32,
    #[serde(default = "default_sidebar_width")]
    pub sidebar_width: f32,
}

fn default_font_size() -> f32 {
    FONT_SIZE_DEFAULT
}

fn default_ui_scale() -> f32 {
    UI_SCALE_DEFAULT
}

fn default_sidebar_width() -> f32 {
    SIDEBAR_DEFAULT_WIDTH
}

/// Clamp a reading size to the supported range and snap it to a whole pixel,
/// which is the step the settings stepper and shortcuts use. A non-finite
/// value (for example `NaN` from a hand-edited `settings.json`) falls back to
/// the default.
pub fn clamp_font_size(font_size: f32) -> f32 {
    if !font_size.is_finite() {
        return FONT_SIZE_DEFAULT;
    }
    font_size.clamp(FONT_SIZE_MIN, FONT_SIZE_MAX).round()
}

/// Clamp an interface scale to the supported range, mapping `NaN` to the
/// default so a bad settings file can never produce an invalid layout.
pub fn clamp_ui_scale(scale: f32) -> f32 {
    if !scale.is_finite() {
        return UI_SCALE_DEFAULT;
    }
    scale.clamp(UI_SCALE_MIN, UI_SCALE_MAX)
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
            version: SCHEMA_VERSION,
            theme: ThemePreference::System,
            font_size: default_font_size(),
            ui_scale: default_ui_scale(),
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

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Library {
    #[serde(default)]
    pub version: u32,
    pub next_id: u64,
    pub folders: Vec<Folder>,
    pub files: Vec<LibraryFile>,
}

impl Default for Library {
    fn default() -> Self {
        Self {
            version: SCHEMA_VERSION,
            next_id: 0,
            folders: Vec::new(),
            files: Vec::new(),
        }
    }
}

/// Repairs applied by [`Library::normalize_paths`] to a library that a hand
/// edit, a partial write, or a bug left inconsistent.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NormalizeReport {
    /// Folders whose parent id did not exist.
    pub orphans: usize,
    /// Folders detached because their ancestor chain repeated.
    pub cycles: usize,
    /// Folders detached because they nested deeper than [`MAX_FOLDER_DEPTH`].
    pub too_deep: usize,
}

impl NormalizeReport {
    pub fn is_clean(self) -> bool {
        self.orphans == 0 && self.cycles == 0 && self.too_deep == 0
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ImportStats {
    pub added: usize,
    pub skipped_existing: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct WindowRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Session {
    #[serde(default)]
    pub version: u32,
    pub files: Vec<PathBuf>,
    pub active: usize,
    pub modes: Vec<ViewMode>,
    #[serde(default)]
    pub pinned: Vec<PathBuf>,
    pub window: Option<WindowRect>,
    /// Most recently opened documents, newest first. Canonical paths only.
    #[serde(default)]
    pub recent: Vec<PathBuf>,
}

impl Default for Session {
    fn default() -> Self {
        Self {
            version: SCHEMA_VERSION,
            files: Vec::new(),
            active: 0,
            modes: Vec::new(),
            window: None,
            recent: Vec::new(),
            pinned: Vec::new(),
        }
    }
}

/// A persisted file that records the schema version it was written with.
trait SchemaVersioned {
    fn schema_version(&self) -> u32;
    fn set_schema_version(&mut self, version: u32);
}

impl SchemaVersioned for Library {
    fn schema_version(&self) -> u32 {
        self.version
    }

    fn set_schema_version(&mut self, version: u32) {
        self.version = version;
    }
}

impl SchemaVersioned for Session {
    fn schema_version(&self) -> u32 {
        self.version
    }

    fn set_schema_version(&mut self, version: u32) {
        self.version = version;
    }
}

impl SchemaVersioned for Settings {
    fn schema_version(&self) -> u32 {
        self.version
    }

    fn set_schema_version(&mut self, version: u32) {
        self.version = version;
    }
}

/// Single migration entry point for every versioned file. Version `0` predates
/// the `version` field; the on-disk shape did not change for v1, so it upgrades
/// in place. A newer file is rejected rather than guessed at.
fn migrate<T: SchemaVersioned>(value: &mut T) -> Result<(), String> {
    let version = value.schema_version();
    if version > SCHEMA_VERSION {
        return Err(format!(
            "schema version {version} is newer than supported version {SCHEMA_VERSION}"
        ));
    }
    value.set_schema_version(SCHEMA_VERSION);
    Ok(())
}

/// Outcome of reading one versioned file. `Corrupt` means the file exists but
/// could not be read or parsed, so its bytes must be left untouched.
enum FileLoad<T> {
    Loaded(T),
    Missing,
    Corrupt { path: PathBuf, error: String },
}

fn load_versioned<T: DeserializeOwned + SchemaVersioned>(path: &Path) -> FileLoad<T> {
    let data = match fs::read(path) {
        Ok(data) => data,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return FileLoad::Missing,
        Err(error) => {
            return FileLoad::Corrupt {
                path: path.to_path_buf(),
                error: error.to_string(),
            };
        }
    };
    match serde_json::from_slice::<T>(&data) {
        Ok(mut value) => match migrate(&mut value) {
            Ok(()) => FileLoad::Loaded(value),
            Err(error) => FileLoad::Corrupt {
                path: path.to_path_buf(),
                error,
            },
        },
        Err(error) => FileLoad::Corrupt {
            path: path.to_path_buf(),
            error: error.to_string(),
        },
    }
}

/// What happened when the library was loaded. `Corrupt` blocks library saves
/// and drives the recovery banner; the other variants allow normal saving.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum LibraryLoad {
    #[default]
    Loaded,
    RecoveredFromBackup,
    Corrupt {
        path: PathBuf,
        error: String,
    },
    Missing,
}

pub struct Store {
    pub library: Library,
    pub session: Session,
    pub settings: Settings,
    pub dir: PathBuf,
    pub library_load: LibraryLoad,
    /// `Some` when the file on disk could not be parsed. Saves are refused so
    /// the unreadable file is never replaced by defaults.
    session_error: Option<String>,
    settings_error: Option<String>,
}

impl Store {
    pub fn load() -> Self {
        Self::at(data_dir())
    }

    pub fn at(dir: PathBuf) -> Self {
        if let Err(error) = fs::create_dir_all(&dir) {
            logging::error(format!(
                "store: could not create data directory {}: {error}",
                dir.display()
            ));
        }

        let (library, library_load) = match load_versioned::<Library>(&dir.join("library.json")) {
            FileLoad::Loaded(mut library) => {
                let report = library.normalize_paths();
                if !report.is_clean() {
                    logging::warn(format!(
                        "store: repaired library.json on load ({} orphaned, {} cyclic, {} too deep)",
                        report.orphans, report.cycles, report.too_deep
                    ));
                }
                (library, LibraryLoad::Loaded)
            }
            FileLoad::Missing => {
                let mut library = Library::default();
                library.normalize_paths();
                (library, LibraryLoad::Missing)
            }
            FileLoad::Corrupt { path, error } => {
                logging::error(format!(
                    "store: could not read {}: {error}",
                    path.display()
                ));
                (Library::default(), LibraryLoad::Corrupt { path, error })
            }
        };

        let (session, session_error) = match load_versioned::<Session>(&dir.join("session.json")) {
            FileLoad::Loaded(mut session) => {
                normalize_recent(&mut session.recent);
                (session, None)
            }
            FileLoad::Missing => (Session::default(), None),
            FileLoad::Corrupt { path, error } => {
                logging::error(format!(
                    "store: could not read {}: {error}; using defaults",
                    path.display()
                ));
                (Session::default(), Some(error))
            }
        };

        let (mut settings, settings_error) =
            match load_versioned::<Settings>(&dir.join("settings.json")) {
                FileLoad::Loaded(settings) => (settings, None),
                FileLoad::Missing => (Settings::default(), None),
                FileLoad::Corrupt { path, error } => {
                    logging::error(format!(
                        "store: could not read {}: {error}; using defaults",
                        path.display()
                    ));
                    (Settings::default(), Some(error))
                }
            };
        settings.font_size = clamp_font_size(settings.font_size);
        settings.ui_scale = clamp_ui_scale(settings.ui_scale);
        settings.sidebar_width = clamp_sidebar_width(settings.sidebar_width);

        Self {
            library,
            session,
            settings,
            dir,
            library_load,
            session_error,
            settings_error,
        }
    }

    /// True when `session.json` was readable at load time and may be replaced.
    pub fn session_writable(&self) -> bool {
        self.session_error.is_none()
    }

    /// True when `settings.json` was readable at load time and may be replaced.
    pub fn settings_writable(&self) -> bool {
        self.settings_error.is_none()
    }

    pub fn save_library(&self) -> io::Result<()> {
        if let LibraryLoad::Corrupt { path, error } = &self.library_load {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "refusing to overwrite unreadable library at {}: {error}",
                    path.display()
                ),
            ));
        }
        let data = serialize(&self.library, "library")?;
        let path = self.dir.join("library.json");
        rotate_library_backup(&self.dir, &path)?;
        write_with_retry(&path, &data).inspect_err(|error| {
            logging::error(format!("store: could not save {}: {error}", path.display()));
        })
    }

    pub fn save_session(&self) -> io::Result<()> {
        if let Some(error) = &self.session_error {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("refusing to overwrite unreadable session file: {error}"),
            ));
        }
        let data = serialize(&self.session, "session")?;
        let path = self.dir.join("session.json");
        write_with_retry(&path, &data).inspect_err(|error| {
            logging::error(format!("store: could not save {}: {error}", path.display()));
        })
    }

    pub fn save_settings(&self) -> io::Result<()> {
        if let Some(error) = &self.settings_error {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("refusing to overwrite unreadable settings file: {error}"),
            ));
        }
        let data = serialize(&self.settings, "settings")?;
        let path = self.dir.join("settings.json");
        write_with_retry(&path, &data).inspect_err(|error| {
            logging::error(format!("store: could not save {}: {error}", path.display()));
        })
    }

    /// Replaces the in-memory library with `library.json.bak` and persists it.
    /// The load state only leaves `Corrupt` once the restore has been written.
    pub fn restore_from_backup(&mut self) -> io::Result<()> {
        let backup = self.dir.join("library.json.bak");
        let data = fs::read(&backup).map_err(|error| {
            io::Error::new(
                error.kind(),
                format!("could not read {}: {error}", backup.display()),
            )
        })?;
        let mut library: Library = serde_json::from_slice(&data).map_err(|error| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("{} is not a valid library: {error}", backup.display()),
            )
        })?;
        migrate(&mut library).map_err(|error| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("{}: {error}", backup.display()),
            )
        })?;
        library.normalize_paths();

        self.library = library;
        let previous = std::mem::replace(&mut self.library_load, LibraryLoad::RecoveredFromBackup);
        if let Err(error) = self.save_library() {
            self.library_load = previous;
            return Err(error);
        }
        Ok(())
    }

    /// Starts an empty library after the user confirmed. The unreadable file is
    /// kept beside the new one so its bytes can still be recovered by hand.
    pub fn start_fresh(&mut self) -> io::Result<()> {
        self.preserve_unreadable_library()?;
        self.library = Library::default();
        let previous = std::mem::replace(&mut self.library_load, LibraryLoad::Loaded);
        if let Err(error) = self.save_library() {
            self.library_load = previous;
            return Err(error);
        }
        Ok(())
    }

    fn preserve_unreadable_library(&self) -> io::Result<()> {
        let path = self.dir.join("library.json");
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|elapsed| elapsed.as_secs())
            .unwrap_or(0);
        let target = self.dir.join(format!("library.json.corrupt-{stamp}"));
        match fs::rename(&path, &target) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(io::Error::new(
                error.kind(),
                format!("could not set aside {}: {error}", path.display()),
            )),
        }
    }
}

fn serialize<T: Serialize>(value: &T, label: &str) -> io::Result<Vec<u8>> {
    serde_json::to_vec_pretty(value).map_err(|error| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("could not serialize {label}: {error}"),
        )
    })
}

/// Copies the current `library.json` to `library.json.bak` before it is
/// replaced, but only when the current file parses and migrates. An unreadable
/// current file must never overwrite the last good backup.
fn rotate_library_backup(dir: &Path, current: &Path) -> io::Result<()> {
    let Ok(data) = fs::read(current) else {
        return Ok(());
    };
    let Ok(mut library) = serde_json::from_slice::<Library>(&data) else {
        return Ok(());
    };
    if migrate(&mut library).is_err() {
        return Ok(());
    }
    write_with_retry(&dir.join("library.json.bak"), &data)
}

fn write_with_retry(path: &Path, data: &[u8]) -> io::Result<()> {
    match atomic_write(path, data) {
        Err(error) if is_transient(&error) => atomic_write(path, data),
        result => result,
    }
}

fn is_transient(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::Interrupted | io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
    )
}

const MAX_TEMP_ATTEMPTS: u64 = 8;
static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Replaces `path` with `data` atomically: the bytes land in a fresh temp file
/// that is synced and then renamed over the target, so a reader never observes
/// a partial write. The temp file is opened with `create_new`, which refuses to
/// follow a file or symlink already planted at that path.
pub fn atomic_write(path: &Path, data: &[u8]) -> io::Result<()> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;

    let mut last_collision = None;
    for attempt in 0..MAX_TEMP_ATTEMPTS {
        let temp = temp_sibling(path, attempt);
        match write_via_temp(path, data, &temp) {
            Ok(()) => return Ok(()),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                last_collision = Some(error);
            }
            Err(error) => return Err(error),
        }
    }
    Err(last_collision.unwrap_or_else(|| {
        io::Error::new(
            io::ErrorKind::AlreadyExists,
            "could not create a unique temporary file",
        )
    }))
}

fn temp_sibling(path: &Path, attempt: u64) -> PathBuf {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "data".to_string());
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.subsec_nanos())
        .unwrap_or(0);
    let counter = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    parent.join(format!(
        ".{name}.shelfmark-{}-{counter}-{nanos}-{attempt}.tmp",
        std::process::id()
    ))
}

fn write_via_temp(path: &Path, data: &[u8], temp: &Path) -> io::Result<()> {
    let mut file = OpenOptions::new().write(true).create_new(true).open(temp)?;
    let written = file.write_all(data).and_then(|()| file.sync_all());
    drop(file);
    if let Err(error) = written {
        let _ = fs::remove_file(temp);
        return Err(error);
    }
    if let Ok(metadata) = fs::metadata(path)
        && let Err(error) = fs::set_permissions(temp, metadata.permissions())
    {
        let _ = fs::remove_file(temp);
        return Err(error);
    }
    if let Err(error) = fs::rename(temp, path) {
        let _ = fs::remove_file(temp);
        return Err(error);
    }
    Ok(())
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

/// Records a document as the most recent entry, pruning paths that have since
/// been deleted and keeping the list bounded and duplicate-free.
pub fn note_recent(recent: &mut Vec<PathBuf>, path: &Path) {
    let canonical = canonical_path(path);
    recent.retain(|entry| entry != &canonical && entry.exists());
    recent.insert(0, canonical);
    recent.truncate(RECENT_LIMIT);
}

/// Canonicalizes, de-duplicates, prunes missing files, and caps a recent list
/// loaded from disk.
fn normalize_recent(recent: &mut Vec<PathBuf>) {
    let mut normalized: Vec<PathBuf> = Vec::with_capacity(recent.len().min(RECENT_LIMIT));
    for entry in recent.drain(..) {
        let canonical = canonical_path(&entry);
        if !canonical.exists() || normalized.contains(&canonical) {
            continue;
        }
        normalized.push(canonical);
        if normalized.len() == RECENT_LIMIT {
            break;
        }
    }
    *recent = normalized;
}

/// Menu label for a recent document: the file name, or `parent/file` when
/// another recent entry shares the same name.
pub fn recent_label(path: &Path, duplicate: bool) -> String {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| "Untitled".to_string());
    if duplicate
        && let Some(parent) = path
            .parent()
            .and_then(|parent| parent.file_name())
            .and_then(|name| name.to_str())
        && !parent.is_empty()
    {
        return format!("{parent}/{name}");
    }
    name
}

impl Library {
    pub fn normalize_paths(&mut self) -> NormalizeReport {
        let mut report = NormalizeReport::default();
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

        let folder_ids: HashSet<u64> = self.folders.iter().map(|folder| folder.id).collect();
        for folder in &mut self.folders {
            if let Some(parent) = folder.parent
                && !folder_ids.contains(&parent)
            {
                folder.parent = None;
                report.orphans += 1;
            }
        }

        // A hand-edited library can contain a parent cycle (A -> B -> A) or a
        // chain deep enough to overflow a recursive walk. Walk every ancestor
        // chain once; detach the repeated node (a cycle member) or the folder
        // past the depth cap. Detaching updates the parent map immediately so
        // later folders see the repaired tree.
        let mut parents: HashMap<u64, Option<u64>> = self
            .folders
            .iter()
            .map(|folder| (folder.id, folder.parent))
            .collect();
        let ids: Vec<u64> = self.folders.iter().map(|folder| folder.id).collect();
        for folder_id in ids {
            let mut seen = HashSet::new();
            let mut cursor = Some(folder_id);
            let mut depth = 0usize;
            let mut repair: Option<(u64, bool)> = None;
            while let Some(id) = cursor {
                if !seen.insert(id) {
                    repair = Some((id, true));
                    break;
                }
                depth += 1;
                cursor = parents.get(&id).copied().flatten();
            }
            if repair.is_none() && depth > MAX_FOLDER_DEPTH {
                repair = Some((folder_id, false));
            }
            let Some((detach, cycle)) = repair else {
                continue;
            };
            parents.insert(detach, None);
            if let Some(folder) = self.folders.iter_mut().find(|folder| folder.id == detach) {
                folder.parent = None;
            }
            if cycle {
                report.cycles += 1;
            } else {
                report.too_deep += 1;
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
        report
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

    /// Adds every scanned Markdown file in one pass.
    ///
    /// Paths already in the library are counted as skipped and left untouched,
    /// so a re-import never moves a document out of its folder. A target folder
    /// that no longer exists falls back to the inbox.
    pub fn import_files(&mut self, paths: &[PathBuf], folder: Option<u64>) -> ImportStats {
        let folder = folder.filter(|id| self.folders.iter().any(|folder| folder.id == *id));
        let mut seen: HashSet<PathBuf> = self.files.iter().map(|file| file.path.clone()).collect();
        let mut stats = ImportStats::default();
        for path in paths {
            let canonical = canonical_path(path);
            if !seen.insert(canonical.clone()) {
                stats.skipped_existing += 1;
                continue;
            }
            let name = canonical
                .file_stem()
                .map(|name| name.to_string_lossy().to_string())
                .unwrap_or_else(|| "Untitled".to_string());
            let id = self.next_id();
            self.files.push(LibraryFile {
                id,
                path: canonical,
                name,
                in_inbox: folder.is_none(),
                folders: folder.into_iter().collect(),
            });
            stats.added += 1;
        }
        stats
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
        // The visited set makes a parent cycle terminate even if a caller
        // mutated the library after normalization.
        let mut remove: Vec<u64> = vec![id];
        let mut visited: HashSet<u64> = HashSet::new();
        let mut index = 0;
        while index < remove.len() {
            let parent = remove[index];
            index += 1;
            if !visited.insert(parent) {
                continue;
            }
            for folder in &self.folders {
                if folder.parent == Some(parent) && !visited.contains(&folder.id) {
                    remove.push(folder.id);
                }
            }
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

        let report = library.normalize_paths();

        assert_eq!(library.folders[0].parent, None);
        assert_eq!(report.orphans, 1);
        assert_eq!(report.cycles, 0);
    }

    /// Walks every ancestor chain and panics if any repeats or exceeds the cap.
    fn assert_acyclic(library: &Library) {
        for folder in &library.folders {
            let mut seen = HashSet::new();
            let mut cursor = Some(folder.id);
            let mut depth = 0;
            while let Some(id) = cursor {
                assert!(seen.insert(id), "folder {id} is part of a cycle");
                depth += 1;
                assert!(
                    depth <= MAX_FOLDER_DEPTH,
                    "folder {id} sits deeper than the cap"
                );
                cursor = library
                    .folders
                    .iter()
                    .find(|candidate| candidate.id == id)
                    .and_then(|candidate| candidate.parent);
            }
        }
    }

    #[test]
    fn folder_parent_cycles_are_repaired_to_the_root() {
        let mut library = Library {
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

        let report = library.normalize_paths();

        assert_eq!(report.cycles, 1);
        assert_eq!(report.too_deep, 0);
        assert_eq!(library.folders.len(), 2);
        assert_eq!(library.root_folders().len(), 1);
        assert_acyclic(&library);
    }

    #[test]
    fn a_folder_that_is_its_own_parent_is_repaired() {
        let mut library = Library {
            folders: vec![Folder {
                id: 3,
                name: "Loop".into(),
                parent: Some(3),
            }],
            ..Default::default()
        };

        let report = library.normalize_paths();

        assert_eq!(report.cycles, 1);
        assert_eq!(library.folders[0].parent, None);
        assert_acyclic(&library);
    }

    #[test]
    fn folders_attached_to_a_cycle_are_not_mistaken_for_members() {
        let mut library = Library {
            folders: vec![
                Folder {
                    id: 1,
                    name: "Child".into(),
                    parent: Some(2),
                },
                Folder {
                    id: 2,
                    name: "A".into(),
                    parent: Some(3),
                },
                Folder {
                    id: 3,
                    name: "B".into(),
                    parent: Some(2),
                },
            ],
            ..Default::default()
        };

        let report = library.normalize_paths();

        assert_eq!(report.cycles, 1);
        assert_eq!(library.root_folders().len(), 1);
        assert_acyclic(&library);
    }

    #[test]
    fn overly_deep_folder_chains_are_flattened() {
        let mut library = Library::default();
        let mut parent = None;
        for _ in 0..40 {
            parent = Some(library.create_folder(parent));
        }

        let report = library.normalize_paths();

        assert_eq!(library.folders.len(), 40);
        assert_eq!(report.too_deep, 4);
        assert_eq!(report.cycles, 0);
        assert_acyclic(&library);
    }

    #[test]
    fn deleting_a_cyclic_folder_terminates() {
        let mut library = Library {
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

        library.delete_folder(1);

        assert!(library.folders.is_empty());
    }

    #[test]
    fn a_cyclic_library_repairs_when_loaded() {
        let dir = std::env::temp_dir().join(format!("shelfmark-cycle-load-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let library = Library {
            version: SCHEMA_VERSION,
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
            files: Vec::new(),
        };
        fs::write(
            dir.join("library.json"),
            serde_json::to_vec(&library).unwrap(),
        )
        .unwrap();

        let store = Store::at(dir.clone());

        assert_eq!(store.library.folders.len(), 2);
        assert_eq!(store.library.root_folders().len(), 1);
        assert_acyclic(&store.library);

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn save_failures_are_propagated() {
        let (first, _) = temp_paths();
        let blocker = first.parent().unwrap().join("blocked-by-a-file");
        fs::write(&blocker, b"not a directory").unwrap();
        let store = Store::at(blocker.join("store"));

        assert!(store.save_library().is_err());
        assert!(store.save_session().is_err());
        assert!(store.save_settings().is_err());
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
        assert_eq!(parsed.font_size, FONT_SIZE_DEFAULT);
        assert_eq!(parsed.ui_scale, UI_SCALE_DEFAULT);
        assert_eq!(parsed.sidebar_width, SIDEBAR_DEFAULT_WIDTH);

        let settings = Settings {
            version: SCHEMA_VERSION,
            theme: ThemePreference::Dark,
            font_size: 18.0,
            ui_scale: UI_SCALE_LARGE,
            sidebar_width: 320.0,
        };
        let encoded = serde_json::to_vec(&settings).unwrap();
        let decoded: Settings = serde_json::from_slice(&encoded).unwrap();
        assert_eq!(decoded.theme, ThemePreference::Dark);
        assert_eq!(decoded.font_size, 18.0);
        assert_eq!(decoded.ui_scale, UI_SCALE_LARGE);
        assert_eq!(decoded.sidebar_width, 320.0);
    }

    #[test]
    fn font_size_clamps_to_supported_range() {
        assert_eq!(clamp_font_size(f32::NAN), FONT_SIZE_DEFAULT);
        assert_eq!(clamp_font_size(f32::INFINITY), FONT_SIZE_DEFAULT);
        assert_eq!(clamp_font_size(12.0), FONT_SIZE_MIN);
        assert_eq!(clamp_font_size(13.0), 13.0);
        assert_eq!(clamp_font_size(13.4), 13.0);
        assert_eq!(clamp_font_size(13.6), 14.0);
        assert_eq!(clamp_font_size(17.0), 17.0);
        assert_eq!(clamp_font_size(19.7), FONT_SIZE_MAX);
        assert_eq!(clamp_font_size(20.0), 20.0);
        assert_eq!(clamp_font_size(25.0), FONT_SIZE_MAX);
    }

    #[test]
    fn ui_scale_clamps_to_supported_range() {
        assert_eq!(clamp_ui_scale(f32::NAN), UI_SCALE_DEFAULT);
        assert_eq!(clamp_ui_scale(f32::NEG_INFINITY), UI_SCALE_DEFAULT);
        assert_eq!(clamp_ui_scale(0.1), UI_SCALE_MIN);
        assert_eq!(clamp_ui_scale(UI_SCALE_DEFAULT), UI_SCALE_DEFAULT);
        assert_eq!(clamp_ui_scale(9.0), UI_SCALE_MAX);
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
    fn loading_settings_clamps_font_size_and_ui_scale() {
        let dir = std::env::temp_dir().join(format!(
            "shelfmark-settings-scale-clamp-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("settings.json"),
            r#"{"theme":"Light","font_size":99.0,"ui_scale":9.0,"sidebar_width":240.0}"#,
        )
        .unwrap();

        let store = Store::at(dir.clone());
        assert_eq!(store.settings.font_size, FONT_SIZE_MAX);
        assert_eq!(store.settings.ui_scale, UI_SCALE_MAX);

        fs::write(
            dir.join("settings.json"),
            r#"{"theme":"Light","font_size":5.0,"ui_scale":0.01,"sidebar_width":240.0}"#,
        )
        .unwrap();
        let store = Store::at(dir.clone());
        assert_eq!(store.settings.font_size, FONT_SIZE_MIN);
        assert_eq!(store.settings.ui_scale, UI_SCALE_MIN);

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
            version: SCHEMA_VERSION,
            files: vec![PathBuf::from("/tmp/one.md"), PathBuf::from("/tmp/two.md")],
            active: 1,
            modes: vec![ViewMode::Preview, ViewMode::Edit],
            pinned: vec![PathBuf::from("/tmp/two.md")],
            window: Some(WindowRect {
                x: 10.0,
                y: 20.0,
                width: 1200.0,
                height: 800.0,
            }),
            recent: vec![PathBuf::from("/tmp/two.md")],
        };
        let encoded = serde_json::to_vec(&session).unwrap();
        let decoded: Session = serde_json::from_slice(&encoded).unwrap();
        assert_eq!(decoded.files[0], PathBuf::from("/tmp/one.md"));
        assert_eq!(decoded.files[1], PathBuf::from("/tmp/two.md"));
        assert_eq!(decoded.modes[1], ViewMode::Edit);
        assert_eq!(decoded.active, 1);
        assert_eq!(decoded.pinned, vec![PathBuf::from("/tmp/two.md")]);
        assert_eq!(decoded.window.unwrap().width, 1200.0);
        assert_eq!(decoded.recent, vec![PathBuf::from("/tmp/two.md")]);
    }

    #[test]
    fn legacy_session_without_pinned_state_loads_unpinned() {
        let decoded: Session = serde_json::from_str(
            r#"{"files":["/tmp/one.md"],"active":0,"modes":["Preview"],"window":null}"#,
        )
        .unwrap();

        assert_eq!(decoded.files.len(), 1);
        assert!(decoded.pinned.is_empty());
    }

    #[test]
    fn duplicate_canonical_paths_merge_on_load() {
        let (first, _) = temp_paths();
        let dir = first.parent().unwrap().join("store");
        fs::create_dir_all(&dir).unwrap();

        let alias = first.parent().unwrap().join(".").join("one.md");
        let library = Library {
            version: SCHEMA_VERSION,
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
    fn note_recent_orders_dedupes_and_prunes_missing() {
        let (first, second) = temp_paths();
        let mut recent = Vec::new();
        note_recent(&mut recent, &first);
        note_recent(&mut recent, &second);
        assert_eq!(
            recent,
            vec![canonical_path(&second), canonical_path(&first)]
        );

        note_recent(&mut recent, &first);
        assert_eq!(
            recent,
            vec![canonical_path(&first), canonical_path(&second)]
        );

        fs::remove_file(&second).unwrap();
        note_recent(&mut recent, &first);
        assert_eq!(recent, vec![canonical_path(&first)]);
    }

    #[test]
    fn note_recent_caps_the_list() {
        let (first, _) = temp_paths();
        let dir = first.parent().unwrap().join("recent-cap");
        fs::create_dir_all(&dir).unwrap();
        let mut recent = Vec::new();
        for index in 0..12 {
            let path = dir.join(format!("note-{index}.md"));
            fs::write(&path, "x").unwrap();
            note_recent(&mut recent, &path);
        }

        assert_eq!(recent.len(), RECENT_LIMIT);
        assert_eq!(recent[0], canonical_path(&dir.join("note-11.md")));
        assert_eq!(
            recent[RECENT_LIMIT - 1],
            canonical_path(&dir.join("note-2.md"))
        );
    }

    #[test]
    fn recent_labels_disambiguate_duplicate_names() {
        assert_eq!(
            recent_label(Path::new("/repo/docs/README.md"), false),
            "README.md"
        );
        assert_eq!(
            recent_label(Path::new("/repo/docs/README.md"), true),
            "docs/README.md"
        );
        assert_eq!(recent_label(Path::new("/README.md"), true), "README.md");
    }

    #[test]
    fn loading_prunes_missing_and_duplicate_recent_entries() {
        let (first, _) = temp_paths();
        let dir = first.parent().unwrap().join("recent-load");
        fs::create_dir_all(&dir).unwrap();
        let missing = dir.join("gone.md");
        let session = serde_json::json!({
            "files": [first],
            "active": 0,
            "modes": ["Preview"],
            "recent": [missing, first, first],
        });
        fs::write(
            dir.join("session.json"),
            serde_json::to_vec(&session).unwrap(),
        )
        .unwrap();

        let store = Store::at(dir);

        assert_eq!(store.session.recent, vec![canonical_path(&first)]);
    }

    #[test]
    fn session_without_recent_loads_empty() {
        let parsed: Session =
            serde_json::from_str(r#"{"files":[],"active":0,"modes":[]}"#).unwrap();
        assert!(parsed.recent.is_empty());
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

        store.save_library().unwrap();
        store.save_session().unwrap();
        store.save_settings().unwrap();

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

    fn library_dir() -> tempfile::TempDir {
        tempfile::tempdir().unwrap()
    }

    fn stored_library(path: &Path) -> Library {
        serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
    }

    #[test]
    fn corrupt_library_is_reported_and_never_overwritten() {
        let dir = library_dir();
        let path = dir.path().join("library.json");
        let original = b"{\n  \"folders\": [ this is not json\n".to_vec();
        fs::write(&path, &original).unwrap();

        let mut store = Store::at(dir.path().to_path_buf());
        match &store.library_load {
            LibraryLoad::Corrupt { path: reported, .. } => assert_eq!(reported, &path),
            other => panic!("expected Corrupt, got {other:?}"),
        }
        assert!(store.library.folders.is_empty());

        store.library.create_folder(None);
        assert!(store.save_library().is_err());
        assert_eq!(fs::read(&path).unwrap(), original);
        assert!(!dir.path().join("library.json.bak").exists());
    }

    #[test]
    fn saving_rotates_one_generation_of_backup() {
        let dir = library_dir();
        let mut store = Store::at(dir.path().to_path_buf());
        store.library.create_folder(None);
        store.save_library().unwrap();
        assert!(!dir.path().join("library.json.bak").exists());

        let first_save = fs::read(dir.path().join("library.json")).unwrap();
        store.library.create_folder(None);
        store.save_library().unwrap();
        assert_eq!(
            fs::read(dir.path().join("library.json.bak")).unwrap(),
            first_save
        );

        let second_save = fs::read(dir.path().join("library.json")).unwrap();
        store.library.create_folder(None);
        store.save_library().unwrap();
        let backup = stored_library(&dir.path().join("library.json.bak"));
        assert_eq!(
            fs::read(dir.path().join("library.json.bak")).unwrap(),
            second_save
        );
        assert_eq!(backup.version, SCHEMA_VERSION);
        assert_eq!(backup.folders.len(), 2);
        assert_eq!(
            stored_library(&dir.path().join("library.json"))
                .folders
                .len(),
            3
        );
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
    fn rotation_never_copies_an_unreadable_file_over_a_good_backup() {
        let dir = library_dir();
        let mut store = Store::at(dir.path().to_path_buf());
        store.library.create_folder(None);
        store.save_library().unwrap();
        store.library.create_folder(None);
        store.save_library().unwrap();

        let backup_path = dir.path().join("library.json.bak");
        let good_backup = fs::read(&backup_path).unwrap();

        // Simulate another process (or a bad sync) corrupting the file after
        // this store loaded it.
        fs::write(dir.path().join("library.json"), b"{ broken").unwrap();
        store.library.create_folder(None);
        store.save_library().unwrap();

        assert_eq!(fs::read(&backup_path).unwrap(), good_backup);
        assert_eq!(
            stored_library(&dir.path().join("library.json"))
                .folders
                .len(),
            3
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
    fn legacy_files_migrate_and_newer_versions_are_rejected() {
        let dir = library_dir();
        let path = dir.path().join("library.json");
        fs::write(&path, br#"{"next_id":0,"folders":[],"files":[]}"#).unwrap();

        let store = Store::at(dir.path().to_path_buf());
        assert_eq!(store.library_load, LibraryLoad::Loaded);
        assert_eq!(store.library.version, SCHEMA_VERSION);
        store.save_library().unwrap();
        assert_eq!(stored_library(&path).version, SCHEMA_VERSION);

        let newer = br#"{"version":99,"next_id":0,"folders":[],"files":[]}"#.to_vec();
        fs::write(&path, &newer).unwrap();
        let store = Store::at(dir.path().to_path_buf());
        match &store.library_load {
            LibraryLoad::Corrupt { error, .. } => assert!(error.contains("newer"), "{error}"),
            other => panic!("expected Corrupt, got {other:?}"),
        }
        assert!(store.save_library().is_err());
        assert_eq!(fs::read(&path).unwrap(), newer);
    }

    #[test]
    fn unreadable_session_and_settings_are_left_alone() {
        let dir = library_dir();
        let session = br#"{"version":99,"files":["/tmp/a.md"],"active":0,"modes":[]}"#.to_vec();
        let settings = b"{ not settings".to_vec();
        fs::write(dir.path().join("session.json"), &session).unwrap();
        fs::write(dir.path().join("settings.json"), &settings).unwrap();

        let store = Store::at(dir.path().to_path_buf());
        assert!(!store.session_writable());
        assert!(!store.settings_writable());
        assert!(store.session.files.is_empty());
        assert!(store.save_session().is_err());
        assert!(store.save_settings().is_err());
        assert_eq!(fs::read(dir.path().join("session.json")).unwrap(), session);
        assert_eq!(
            fs::read(dir.path().join("settings.json")).unwrap(),
            settings
        );
    }

    #[test]
    fn restoring_a_backup_replaces_the_library_and_persists_it() {
        let dir = library_dir();
        let mut store = Store::at(dir.path().to_path_buf());
        store.library.create_folder(None);
        store.save_library().unwrap();
        store.library.create_folder(None);
        store.save_library().unwrap();

        fs::write(dir.path().join("library.json"), b"{ broken").unwrap();
        let mut store = Store::at(dir.path().to_path_buf());
        assert!(matches!(store.library_load, LibraryLoad::Corrupt { .. }));

        store.restore_from_backup().unwrap();
        assert_eq!(store.library_load, LibraryLoad::RecoveredFromBackup);
        assert_eq!(store.library.folders.len(), 1);

        let loaded = Store::at(dir.path().to_path_buf());
        assert_eq!(loaded.library_load, LibraryLoad::Loaded);
        assert_eq!(loaded.library.folders.len(), 1);
    }

    #[test]
    fn restoring_without_a_backup_keeps_the_corrupt_file() {
        let dir = library_dir();
        let path = dir.path().join("library.json");
        let original = b"{ broken".to_vec();
        fs::write(&path, &original).unwrap();

        let mut store = Store::at(dir.path().to_path_buf());
        assert!(store.restore_from_backup().is_err());
        assert!(matches!(store.library_load, LibraryLoad::Corrupt { .. }));
        assert_eq!(fs::read(&path).unwrap(), original);
    }

    #[test]
    fn starting_fresh_preserves_the_unreadable_file() {
        let dir = library_dir();
        let path = dir.path().join("library.json");
        let original = b"{ broken".to_vec();
        fs::write(&path, &original).unwrap();

        let mut store = Store::at(dir.path().to_path_buf());
        store.start_fresh().unwrap();

        assert_eq!(store.library_load, LibraryLoad::Loaded);
        assert!(store.library.folders.is_empty());
        assert_eq!(stored_library(&path).version, SCHEMA_VERSION);

        let preserved: Vec<PathBuf> = fs::read_dir(dir.path())
            .unwrap()
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.path())
            .filter(|path| {
                path.file_name()
                    .is_some_and(|name| name.to_string_lossy().starts_with("library.json.corrupt-"))
            })
            .collect();
        assert_eq!(preserved.len(), 1);
        assert_eq!(fs::read(&preserved[0]).unwrap(), original);
    }

    #[test]
    fn atomic_write_replaces_content_and_leaves_no_temp_files() {
        let dir = library_dir();
        let path = dir.path().join("note.md");
        fs::write(&path, "old").unwrap();

        atomic_write(&path, b"new").unwrap();

        assert_eq!(fs::read_to_string(&path).unwrap(), "new");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn atomic_write_reports_a_failed_write() {
        let dir = library_dir();
        let target = dir.path().join("library.json");
        fs::create_dir(&target).unwrap();

        assert!(atomic_write(&target, b"data").is_err());
        assert!(target.is_dir());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn a_planted_temp_file_is_not_clobbered() {
        let dir = library_dir();
        let target = dir.path().join("note.md");
        fs::write(&target, "original").unwrap();
        let temp = dir.path().join("note.md.tmp-test");
        fs::write(&temp, "planted").unwrap();

        let error = write_via_temp(&target, b"new", &temp).unwrap_err();

        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read_to_string(&temp).unwrap(), "planted");
        assert_eq!(fs::read_to_string(&target).unwrap(), "original");
    }

    #[cfg(unix)]
    #[test]
    fn a_symlink_at_the_temp_path_is_not_followed() {
        use std::os::unix::fs::symlink;

        let dir = library_dir();
        let target = dir.path().join("note.md");
        fs::write(&target, "original").unwrap();
        let victim = dir.path().join("victim.txt");
        fs::write(&victim, "safe").unwrap();
        let temp = dir.path().join("note.md.tmp-test");
        symlink(&victim, &temp).unwrap();

        let error = write_via_temp(&target, b"new", &temp).unwrap_err();

        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read_to_string(&victim).unwrap(), "safe");
        assert_eq!(fs::read_to_string(&target).unwrap(), "original");
    }

    #[cfg(unix)]
    #[test]
    fn atomic_write_preserves_the_targets_permissions() {
        use std::os::unix::fs::PermissionsExt;

        let dir = library_dir();
        let target = dir.path().join("note.md");
        fs::write(&target, "old").unwrap();
        fs::set_permissions(&target, fs::Permissions::from_mode(0o600)).unwrap();

        atomic_write(&target, b"new").unwrap();

        assert_eq!(fs::read_to_string(&target).unwrap(), "new");
        assert_eq!(
            fs::metadata(&target).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }

    #[cfg(unix)]
    #[test]
    fn save_reports_a_read_only_data_directory() {
        use std::os::unix::fs::PermissionsExt;

        let dir = library_dir();
        let store = Store::at(dir.path().to_path_buf());
        store.save_library().unwrap();

        let original_mode = fs::metadata(dir.path()).unwrap().permissions().mode();
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o555)).unwrap();
        let probe = dir.path().join("probe.tmp");
        let enforced = fs::write(&probe, b"probe").is_err();

        let result = store.save_library();

        fs::set_permissions(dir.path(), fs::Permissions::from_mode(original_mode)).unwrap();
        let _ = fs::remove_file(&probe);

        // Running as root bypasses directory permissions; there is nothing to
        // assert in that case.
        if enforced {
            assert!(result.is_err());
        }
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
        let _ = store.save_library();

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
            version: SCHEMA_VERSION,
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

    #[test]
    fn importing_files_places_new_documents_in_the_target_folder() {
        let (first, second) = temp_paths();
        let mut library = Library::default();
        let folder = library.create_folder(None);

        let stats = library.import_files(&[first.clone(), second.clone()], Some(folder));

        assert_eq!(
            stats,
            ImportStats {
                added: 2,
                skipped_existing: 0,
            }
        );
        assert_eq!(library.files.len(), 2);
        assert_eq!(library.files_in_folder(folder).len(), 2);
        assert!(library.files.iter().all(|file| !file.in_inbox));
        assert_eq!(library.files[0].path, canonical_path(&first));
        assert_eq!(library.files[0].name, "one");
    }

    #[test]
    fn importing_duplicates_keeps_existing_assignments() {
        let (first, second) = temp_paths();
        let mut library = Library::default();
        let existing_folder = library.create_folder(None);
        let target = library.create_folder(None);
        library.add_file_to_folder(&first, existing_folder);
        let existing_id = library.files[0].id;
        let alias = first.parent().unwrap().join(".").join("one.md");

        let stats = library.import_files(&[first, alias, second], Some(target));

        assert_eq!(
            stats,
            ImportStats {
                added: 1,
                skipped_existing: 2,
            }
        );
        assert_eq!(library.files.len(), 2);
        let existing = library
            .files
            .iter()
            .find(|file| file.id == existing_id)
            .unwrap();
        assert_eq!(existing.folders, vec![existing_folder]);
        assert!(!existing.in_inbox);
        assert_eq!(library.files_in_folder(target).len(), 1);
    }

    #[test]
    fn importing_without_a_folder_lands_in_the_inbox() {
        let (first, _) = temp_paths();
        let mut library = Library::default();

        let stats = library.import_files(&[first], None);

        assert_eq!(stats.added, 1);
        assert!(library.files[0].in_inbox);
        assert!(library.files[0].folders.is_empty());
    }

    #[test]
    fn importing_into_a_deleted_folder_falls_back_to_the_inbox() {
        let (first, _) = temp_paths();
        let mut library = Library::default();
        let folder = library.create_folder(None);
        library.delete_folder(folder);

        let stats = library.import_files(&[first], Some(folder));

        assert_eq!(stats.added, 1);
        assert!(library.files[0].in_inbox);
        assert!(library.files[0].folders.is_empty());
    }

    #[test]
    fn scanning_a_tree_then_importing_counts_files_and_never_duplicates() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let nested = root.join("nested/deeper");
        fs::create_dir_all(&nested).unwrap();
        fs::create_dir_all(root.join(".git")).unwrap();
        fs::create_dir_all(root.join("node_modules/pkg")).unwrap();
        fs::write(root.join("root.md"), "# root").unwrap();
        fs::write(root.join("nested/a.md"), "# a").unwrap();
        fs::write(nested.join("b.markdown"), "# b").unwrap();
        fs::write(root.join(".git/ignored.md"), "# git").unwrap();
        fs::write(root.join("node_modules/pkg/vendor.md"), "# vendor").unwrap();
        fs::write(root.join(".hidden.md"), "# hidden").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(root, root.join("nested/loop")).unwrap();

        let outcome = crate::import::scan_markdown_tree(root);
        assert_eq!(outcome.files.len(), 3);

        let mut library = Library::default();
        let folder = library.create_folder(None);
        let first = library.import_files(&outcome.files, Some(folder));
        assert_eq!(first.added, 3);
        assert_eq!(library.files.len(), 3);
        assert_eq!(library.files_in_folder(folder).len(), 3);

        let again = library.import_files(&outcome.files, None);
        assert_eq!(again.added, 0);
        assert_eq!(again.skipped_existing, 3);
        assert_eq!(library.files.len(), 3);
        assert_eq!(library.files_in_folder(folder).len(), 3);
    }
}
