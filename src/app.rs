use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, SystemTime};

use gpui_kit::base::input::Escape;
use gpui_kit::base::input::{
    Copy as InputCopy, Cut as InputCut, Paste as InputPaste, Redo as InputRedo,
    SelectAll as InputSelectAll, Undo as InputUndo,
};
use gpui_kit::base::text::TextViewState;
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariant, ButtonVariants};
use gpui_kit::component::input::{EditorState, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme, Icon, IconName, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

mod content;
mod find;
mod header;
mod outline;
mod overlays;
mod settings;
mod sidebar;
mod status;
mod tabs;

use crate::import::{self};
use crate::links::{self, LinkError, is_markdown};
use crate::platform;
use crate::store::{
    FolderMoveError, Library, MAX_FOLDER_DEPTH, RECENT_LIMIT, SIDEBAR_DEFAULT_WIDTH,
    SIDEBAR_MIN_WIDTH, Store, ThemePreference, ViewMode, WindowRect, atomic_write, canonical_path,
    note_recent, sidebar_max_width,
};
use crate::theme::ExtraColors;
use crate::watcher::FileWatcher;
use tabs::{ClosedTab, ReopenStack};

#[derive(Action, Clone, PartialEq)]
#[action(namespace = shelfmark, no_json)]
pub struct SwitchToTab {
    pub index: usize,
}

#[derive(Action, Clone, PartialEq)]
#[action(namespace = shelfmark, no_json)]
pub struct CloseOtherTabs {
    /// `None` targets the active tab, which is what the File menu passes.
    /// A tab's context menu passes its own index.
    pub index: Option<usize>,
}

#[derive(Action, Clone, PartialEq)]
#[action(namespace = shelfmark, no_json)]
pub struct CloseTabsToTheRight {
    /// `None` targets the active tab, which is what the File menu passes.
    pub index: Option<usize>,
}

#[derive(Action, Clone, PartialEq)]
#[action(namespace = shelfmark, no_json)]
pub struct TogglePinTab {
    pub index: usize,
}

#[derive(Action, Clone, PartialEq)]
#[action(namespace = shelfmark, no_json)]
pub struct RevealTab {
    pub index: usize,
}

#[derive(Action, Clone, PartialEq)]
#[action(namespace = shelfmark, no_json)]
pub struct RevealPath {
    pub path: PathBuf,
}

#[derive(Action, Clone, PartialEq)]
#[action(namespace = shelfmark, no_json)]
pub struct RemoveLibraryFile {
    pub path: PathBuf,
}

#[derive(Action, Clone, PartialEq)]
#[action(namespace = shelfmark, no_json)]
pub struct RemoveFromFolder {
    pub path: PathBuf,
    pub folder_id: u64,
}

#[derive(Action, Clone, PartialEq)]
#[action(namespace = shelfmark, no_json)]
pub struct OpenRecent {
    pub path: PathBuf,
}

actions!(
    shelfmark,
    [
        OpenFile,
        AddFolder,
        NewFile,
        SaveAs,
        ShowSwitcher,
        ToggleMode,
        SaveFile,
        ExportPdf,
        PrintDocument,
        CloseTab,
        NextTab,
        PreviousTab,
        Dismiss,
        ToggleTheme,
        ShowSettings,
        ToggleSidebar,
        HideApp,
        HideOthers,
        ShowAll,
        MinimizeWindow,
        ZoomWindow,
        ShowAbout,
        ShowDocumentation,
        ShowKeyboardShortcuts,
        ReportIssue,
        OpenRecentClear,
        EditUndo,
        EditRedo,
        EditCut,
        EditCopy,
        EditPaste,
        EditSelectAll,
        NextResult,
        PrevResult,
        CopyPreviewSelection,
        SelectAllPreview,
        OpenLogs,
        IncreaseFontSize,
        DecreaseFontSize,
        ResetFontSize,
        ReopenClosedTab,
        ShowFind,
        FindNext,
        FindPrevious,
        ShowOutline,
        OutlineNext,
        OutlinePrevious,
        OutlineActivate,
        QuitApp
    ]
);

/// Files larger than this skip rich preview rendering and open in Edit mode.
/// The check runs on the loading executor, never on the UI thread.
const MAX_PREVIEW_BYTES: u64 = 10 * 1024 * 1024;

const FNV_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

/// 64-bit FNV-1a over the UTF-8 bytes. Used only as a change detector for the
/// dirty flag, never for anything security-related.
fn content_hash(content: &str) -> u64 {
    let mut hash = FNV_OFFSET_BASIS;
    for byte in content.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash
}

/// A compact replacement for keeping a second full copy of the document text:
/// the hash of the bytes last written to disk and the hash of the live bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DirtyMarker {
    saved_hash: u64,
    current_hash: u64,
}

impl DirtyMarker {
    fn new(content: &str) -> Self {
        Self::from_hash(content_hash(content))
    }

    fn from_hash(hash: u64) -> Self {
        Self {
            saved_hash: hash,
            current_hash: hash,
        }
    }

    fn update(&mut self, content: &str) {
        self.current_hash = content_hash(content);
    }

    fn mark_saved(&mut self) {
        self.saved_hash = self.current_hash;
    }

    fn is_dirty(&self) -> bool {
        self.saved_hash != self.current_hash
    }
}

fn file_needs_plain_text(len: u64) -> bool {
    len > MAX_PREVIEW_BYTES
}

/// Everything the UI needs from a file read off the UI thread.
struct LoadedFile {
    content: String,
    /// FNV-1a of the loaded bytes, computed on the loading thread so the UI
    /// thread never hashes a multi-megabyte document on open.
    hash: u64,
    modified: Option<SystemTime>,
    oversized: bool,
}

fn load_document(path: &Path) -> Result<LoadedFile, String> {
    let metadata = fs::metadata(path)
        .map_err(|error| format!("Could not open {}: {error}", path.display()))?;
    let oversized = file_needs_plain_text(metadata.len());
    let content = fs::read_to_string(path)
        .map_err(|error| format!("Could not open {}: {error}", path.display()))?;
    Ok(LoadedFile {
        modified: metadata.modified().ok(),
        // Re-check the real length: the file may have grown since metadata.
        oversized: oversized || file_needs_plain_text(content.len() as u64),
        hash: content_hash(&content),
        content,
    })
}

struct Document {
    /// Stable for the lifetime of the tab. Paths are not an identity: untitled
    /// drafts have never had one, and Save As re-points a tab in place.
    id: u64,
    path: PathBuf,
    title: SharedString,
    /// A draft that has never been written to disk. Its path is a synthetic
    /// identity, so it is skipped by persistence, disk polling, and the library.
    untitled: bool,
    focus_handle: FocusHandle,
    content: String,
    dirty: DirtyMarker,
    /// Bumped whenever `content` changes; async preview work only applies when
    /// it still matches the revision it was started from.
    revision: u64,
    loading: bool,
    /// Unique id of the in-flight load, so a stale completion cannot apply to a
    /// closed or reloaded tab.
    load_id: u64,
    load_task: Option<Task<()>>,
    /// The file is too large for rich preview rendering and opens in Edit mode.
    preview_capped: bool,
    /// Parsed preview state. Only the active Preview tab keeps one alive.
    preview_state: Option<Entity<TextViewState>>,
    preview_state_revision: u64,
    preview_pending: bool,
    preview_task: Option<Task<()>>,
    preview_scroll: ScrollHandle,
    mode: ViewMode,
    editor: Option<Entity<EditorState>>,
    editor_subscription: Option<Subscription>,
    modified: Option<SystemTime>,
    external_change: bool,
    missing: bool,
    /// Opened from the saved session: a failed load marks the tab missing
    /// instead of removing it.
    restored: bool,
    pinned: bool,
}

impl Document {
    fn is_dirty(&self) -> bool {
        self.dirty.is_dirty()
    }

    fn set_content(&mut self, content: String) {
        self.content = content;
        self.dirty.update(&self.content);
        self.revision = self.revision.wrapping_add(1);
    }
}

/// Drag payload for a tab, identified by path so a reorder survives index
/// changes while the gesture is in flight.
#[derive(Clone)]
struct DragTab {
    path: PathBuf,
}

struct InlineFolderEdit {
    folder_id: u64,
    original_name: String,
    new_folder: bool,
    parent: Option<u64>,
    parent_was_expanded: bool,
}

struct ImportJob {
    cancel: Arc<AtomicBool>,
    found: Arc<AtomicUsize>,
    label: SharedString,
    progress: usize,
    target: Option<u64>,
}

/// What to do after a Save As sheet resolves. The result arrives after the
/// action that opened the panel has returned, so the intent travels with it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum SaveIntent {
    SaveOnly,
    CloseTab,
    Quit,
}

pub struct Shelfmark {
    store: Store,
    docs: Vec<Document>,
    active: usize,
    /// Next document id; ids are never reused so a stale prompt can tell a
    /// closed tab from a new one.
    next_document_id: u64,
    focus_handle: FocusHandle,
    /// Stable focus handles for the status-bar path control.
    status_focus: FocusHandle,
    /// Focus handles for sidebar rows, keyed by the visible-row model. Pruned
    /// to the rows rendered in the current frame.
    sidebar_row_focus: RefCell<HashMap<sidebar::SidebarRowId, FocusHandle>>,
    /// Focus handles for the settings dialog's radio-style choices.
    settings_choice_focus: RefCell<HashMap<&'static str, FocusHandle>>,
    /// Focus handles for the empty-state and recent-file rows.
    empty_state_focus: RefCell<HashMap<String, FocusHandle>>,
    dark_mode: bool,
    font_size: f32,
    ui_scale: f32,
    sidebar_visible: bool,
    sidebar_width: f32,
    sidebar_resizing: bool,
    sidebar_drag_offset: f32,
    sidebar_scroll: ScrollHandle,
    show_settings: bool,
    expanded_folders: HashSet<u64>,
    hovered_folder: Option<u64>,
    hovered_file: Option<PathBuf>,
    dragging_folder: Option<u64>,
    folder_drop_hover: Option<u64>,
    root_drop_hover: bool,

    switcher_visible: bool,
    switcher_selected: usize,
    switcher_scroll: ScrollHandle,
    query: Entity<InputState>,
    _query_subscription: Subscription,
    rename_input: Entity<InputState>,
    _rename_subscription: Subscription,
    renaming_folder: Option<u64>,
    inline_input: Entity<InputState>,
    _inline_subscription: Subscription,
    inline_folder_edit: Option<InlineFolderEdit>,
    pending_delete_folder: Option<u64>,
    pending_start_fresh: bool,

    status: Option<SharedString>,
    status_is_error: bool,
    /// Document id whose unsaved-changes prompt is showing.
    pending_close: Option<u64>,
    pending_quit: bool,
    import: Option<ImportJob>,
    show_about: bool,

    find_visible: bool,
    find_input: Entity<InputState>,
    _find_subscription: Subscription,
    find_index: usize,
    find_matches: Vec<std::ops::Range<usize>>,
    /// Query the current matches were computed for. A change resets the active
    /// match to the first one.
    find_query_applied: String,

    outline_visible: bool,
    outline_selected: usize,
    outline_scroll: ScrollHandle,
    outline_headings: Vec<crate::markdown::Heading>,
    outline_focus: FocusHandle,
    outline_task: Task<()>,

    session_dirty: bool,
    watcher: FileWatcher,
    watches_ok: bool,
    watcher_task: Task<()>,
    platform_task: Task<()>,
    session_task: Task<()>,
    status_task: Task<()>,
    fallback_task: Task<()>,
    fallback_running: bool,
    next_load_id: u64,
    _window_bounds_subscription: Subscription,
    _window_activation_subscription: Subscription,
    _window_appearance_subscription: Subscription,

    /// Menu bar state last installed, so unchanged state does not rebuild it.
    installed_menu: crate::menu::MenuState,
    print_job_active: bool,
    closed_tabs: ReopenStack,
}

/// Delay before a queued session write runs. Keeping it off the tab-switch
/// path means the write lands once the UI has settled.
const SESSION_SAVE_DELAY: Duration = Duration::from_millis(350);

/// A single save can emit several filesystem events; wait this long after the
/// first one so a burst becomes one refresh.
const WATCH_DEBOUNCE: Duration = Duration::from_millis(100);

/// Safety net for dropped watches and files a backend never reports. Only runs
/// while a tab is dirty/missing or a watch could not be installed.
const FALLBACK_INTERVAL: Duration = Duration::from_secs(30);

/// How long a status message stays visible.
const STATUS_LIFETIME: Duration = Duration::from_secs(4);

const DOCUMENTATION_URL: &str = "https://github.com/beingbalveer/shelfmark#readme";
const SHORTCUTS_URL: &str = "https://github.com/beingbalveer/shelfmark#keyboard-shortcuts";
const REPOSITORY_URL: &str = "https://github.com/beingbalveer/shelfmark";
const ISSUES_URL: &str = "https://github.com/beingbalveer/shelfmark/issues/new";

impl Shelfmark {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        crate::logo::init(cx);
        let store = Store::load();
        let font_size = crate::store::clamp_font_size(store.settings.font_size);
        let ui_scale = crate::store::clamp_ui_scale(store.settings.ui_scale);
        let sidebar_width = store.settings.sidebar_width;
        let dark_mode = match store.settings.theme {
            ThemePreference::Light => false,
            ThemePreference::Dark => true,
            ThemePreference::System => matches!(
                window.appearance(),
                WindowAppearance::Dark | WindowAppearance::VibrantDark
            ),
        };

        let query = cx.new(|cx| InputState::new(window, cx).placeholder("Search files and tabs…"));
        let query_subscription =
            cx.subscribe_in(&query, window, |this, _, event, window, cx| match event {
                InputEvent::Change => {
                    this.switcher_selected = 0;
                    this.switcher_scroll.scroll_to_item(0);
                    cx.notify();
                }
                InputEvent::PressEnter { .. } if this.switcher_visible => {
                    this.open_switcher_selected(window, cx);
                }
                _ => {}
            });

        let rename_input = cx.new(|cx| InputState::new(window, cx).placeholder("Folder name"));
        let rename_subscription =
            cx.subscribe_in(&rename_input, window, |this, _, event, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) && this.renaming_folder.is_some()
                {
                    this.commit_rename(window, cx);
                }
            });

        let inline_input = cx.new(|cx| InputState::new(window, cx).placeholder("Folder name"));
        let inline_subscription =
            cx.subscribe_in(&inline_input, window, |this, _, event, window, cx| {
                if this.inline_folder_edit.is_none() {
                    return;
                }
                match event {
                    InputEvent::PressEnter { .. } => this.commit_inline_folder(window, cx),
                    InputEvent::Blur => this.commit_inline_folder(window, cx),
                    _ => {}
                }
            });

        let focus_handle = cx.focus_handle();
        let find_input = cx.new(|cx| InputState::new(window, cx).placeholder("Find in document"));
        let find_subscription =
            cx.subscribe_in(&find_input, window, |this, _, event, _window, cx| {
                if !this.find_visible {
                    return;
                }
                match event {
                    InputEvent::Change => this.refresh_find(cx),
                    InputEvent::PressEnter { shift, .. } => this.step_find(!*shift, cx),
                    _ => {}
                }
            });
        let outline_focus = cx.focus_handle();
        let status_focus = cx.focus_handle();
        let expanded_folders = store
            .library
            .folders
            .iter()
            .map(|folder| folder.id)
            .collect();

        let (watch_sender, watch_receiver) = async_channel::unbounded();
        let platform_events = platform::wake_receiver();

        let bounds_subscription = cx.observe_window_bounds(window, |this, window, cx| {
            this.persist_window_rect(window, cx);
        });
        let activation_subscription = cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                this.sync_watchers();
                this.refresh_from_disk(Some(window), cx);
            }
        });
        let appearance_subscription = cx.observe_window_appearance(window, |this, window, cx| {
            if this.store.settings.theme != ThemePreference::System {
                return;
            }
            let dark = matches!(
                window.appearance(),
                WindowAppearance::Dark | WindowAppearance::VibrantDark
            );
            if dark != this.dark_mode {
                this.dark_mode = dark;
                crate::theme::apply(cx, dark, this.font_size, this.ui_scale);
                window.refresh();
                cx.notify();
            }
        });

        let mut app = Self {
            store,
            docs: Vec::new(),
            active: 0,
            next_document_id: 1,
            focus_handle,
            status_focus,
            sidebar_row_focus: RefCell::new(HashMap::new()),
            settings_choice_focus: RefCell::new(HashMap::new()),
            empty_state_focus: RefCell::new(HashMap::new()),
            dark_mode,
            font_size,
            ui_scale,
            sidebar_visible: true,
            sidebar_width,
            sidebar_resizing: false,
            sidebar_drag_offset: 0.0,
            sidebar_scroll: ScrollHandle::new(),
            // Debug-only hook for screenshot tooling: release builds compile
            // the environment lookup out and always start on the document view.
            show_settings: cfg!(debug_assertions)
                && std::env::var_os("SHELFMARK_SCREENSHOT_SETTINGS").is_some(),
            expanded_folders,
            hovered_folder: None,
            hovered_file: None,
            dragging_folder: None,
            folder_drop_hover: None,
            root_drop_hover: false,
            switcher_visible: false,
            switcher_selected: 0,
            switcher_scroll: ScrollHandle::new(),
            query,
            _query_subscription: query_subscription,
            rename_input,
            _rename_subscription: rename_subscription,
            renaming_folder: None,
            inline_input,
            _inline_subscription: inline_subscription,
            inline_folder_edit: None,
            pending_delete_folder: None,
            pending_start_fresh: false,
            status: None,
            status_is_error: false,
            pending_close: None,
            pending_quit: false,
            import: None,
            show_about: false,
            find_visible: false,
            find_input,
            _find_subscription: find_subscription,
            find_index: 0,
            find_matches: Vec::new(),
            find_query_applied: String::new(),
            outline_visible: false,
            outline_selected: 0,
            outline_scroll: ScrollHandle::new(),
            outline_headings: Vec::new(),
            outline_focus,
            outline_task: Task::ready(()),
            session_dirty: false,
            watcher: FileWatcher::new(watch_sender),
            watches_ok: false,
            watcher_task: Task::ready(()),
            platform_task: Task::ready(()),
            session_task: Task::ready(()),
            status_task: Task::ready(()),
            fallback_task: Task::ready(()),
            fallback_running: false,
            next_load_id: 0,
            _window_bounds_subscription: bounds_subscription,
            _window_activation_subscription: activation_subscription,
            _window_appearance_subscription: appearance_subscription,
            installed_menu: crate::menu::MenuState::default(),
            print_job_active: false,
            closed_tabs: ReopenStack::default(),
        };

        app.restore_session(window, cx);

        let cli_paths: Vec<PathBuf> = std::env::args()
            .skip(1)
            .map(PathBuf::from)
            .filter(|path| path.exists())
            .collect();
        if !cli_paths.is_empty() {
            app.open_paths(cli_paths, window, cx);
        }

        app.sync_watchers();
        app.drain_platform_events(window, cx);
        app.ensure_fallback(cx);

        app.watcher_task = cx.spawn_in(window, async move |this, cx| {
            while watch_receiver.recv().await.is_ok() {
                // A save can emit several events; one refresh per burst.
                cx.background_executor().timer(WATCH_DEBOUNCE).await;
                while watch_receiver.try_recv().is_ok() {}
                if this
                    .update_in(cx, |this, window, cx| {
                        this.refresh_from_disk(Some(window), cx)
                    })
                    .is_err()
                {
                    break;
                }
            }
        });

        app.platform_task = cx.spawn_in(window, async move |this, cx| {
            while platform_events.recv().await.is_ok() {
                if this
                    .update_in(cx, |this, window, cx| {
                        this.drain_platform_events(window, cx)
                    })
                    .is_err()
                {
                    break;
                }
            }
        });

        cx.defer_in(window, |this, window, cx| {
            this.focus_handle.focus(window, cx);
        });

        app
    }

    fn set_status(&mut self, status: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.status = Some(status.into());
        self.status_is_error = false;
        self.schedule_status_clear(cx);
    }

    fn set_status_error(&mut self, status: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.status = Some(status.into());
        self.status_is_error = true;
        self.schedule_status_clear(cx);
    }

    /// Replaces any pending expiry so a new message gets its full lifetime.
    fn schedule_status_clear(&mut self, cx: &mut Context<Self>) {
        self.status_task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(STATUS_LIFETIME).await;
            let _ = this.update(cx, |this, cx| {
                this.status = None;
                this.status_is_error = false;
                cx.notify();
            });
        });
    }

    /// Routes a store save to the status bar. Autosaves stay quiet on success;
    /// every failure is visible instead of being swallowed.
    fn report_save(&mut self, result: std::io::Result<()>, label: &str, cx: &mut Context<Self>) {
        if let Err(error) = result {
            self.set_status_error(format!("Could not save {label}: {error}"), cx);
        }
    }

    /// Persists settings unless the file on disk was unreadable at load time;
    /// replacing it with this run's defaults would discard the only copy.
    fn persist_settings(&mut self, cx: &mut Context<Self>) {
        if !self.store.settings_writable() {
            self.set_status_error(
                "Could not save settings: settings.json could not be read and was left untouched",
                cx,
            );
            return;
        }
        let result = self.store.save_settings();
        self.report_save(result, "settings", cx);
    }

    // MARK: - Recovery

    fn restore_library_from_backup(&mut self, cx: &mut Context<Self>) {
        match self.store.restore_from_backup() {
            Ok(()) => {
                self.expanded_folders = self
                    .store
                    .library
                    .folders
                    .iter()
                    .map(|folder| folder.id)
                    .collect();
                self.set_status("Restored library from backup", cx);
            }
            Err(error) => self.set_status_error(format!("Could not restore backup: {error}"), cx),
        }
        cx.notify();
    }

    fn confirm_start_fresh(&mut self, cx: &mut Context<Self>) {
        self.pending_start_fresh = false;
        match self.store.start_fresh() {
            Ok(()) => {
                self.expanded_folders.clear();
                self.set_status("Started a new library", cx);
            }
            Err(error) => {
                self.set_status_error(format!("Could not start a new library: {error}"), cx)
            }
        }
        cx.notify();
    }

    fn open_data_folder(&mut self, cx: &mut Context<Self>) {
        if let Err(error) = std::process::Command::new("open")
            .arg(&self.store.dir)
            .spawn()
        {
            self.set_status_error(format!("Could not open data folder: {error}"), cx);
        }
        cx.notify();
    }

    // MARK: - Session & documents

    fn restore_session(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let session = self.store.session.clone();
        let active_path = session
            .files
            .get(session.active)
            .map(|path| canonical_path(path));
        let pinned_paths: HashSet<PathBuf> = session
            .pinned
            .iter()
            .map(|path| canonical_path(path))
            .collect();

        let mut restored = Vec::new();
        for (index, path) in session.files.into_iter().enumerate() {
            let path = canonical_path(&path);
            let mode = session.modes.get(index).copied().unwrap_or_default();
            let title = path
                .file_stem()
                .map(|name| name.to_string_lossy().to_string())
                .unwrap_or_else(|| "Untitled".into());
            let pinned = pinned_paths.contains(&path);
            restored.push(Document {
                id: index as u64 + 1,
                path,
                title: title.into(),
                untitled: false,
                focus_handle: cx.focus_handle(),
                content: String::new(),
                dirty: DirtyMarker::new(""),
                revision: 0,
                loading: true,
                load_id: 0,
                load_task: None,
                preview_capped: false,
                preview_state: None,
                preview_state_revision: 0,
                preview_pending: false,
                preview_task: None,
                preview_scroll: ScrollHandle::new(),
                mode,
                editor: None,
                editor_subscription: None,
                modified: None,
                external_change: false,
                missing: false,
                restored: true,
                pinned,
            });
        }

        // Pinned tabs always live at the left of the strip, in the relative
        // order the session stored them.
        restored.sort_by_key(|doc| !doc.pinned);

        self.docs = restored;
        self.next_document_id = self.docs.len() as u64 + 1;
        self.active = active_path
            .and_then(|active_path| self.docs.iter().position(|doc| doc.path == active_path))
            .unwrap_or(0)
            .min(self.docs.len().saturating_sub(1));
        // An unreadable session file is left untouched; the in-memory state for
        // this run is the default one.
        if self.store.session_writable() {
            self.persist_session(cx);
        }

        for index in 0..self.docs.len() {
            self.start_load(index, window, cx);
        }

        // Editors attached above decide whether the Edit menu is usable.
        self.rebuild_menus(cx);
        cx.notify();
    }

    /// Writes the tab list to the session, skipping untitled drafts. `active`
    /// is remapped onto the persisted (non-draft) tabs.
    fn persist_session(&mut self, cx: &mut Context<Self>) {
        let saved: Vec<usize> = self
            .docs
            .iter()
            .enumerate()
            .filter(|(_, doc)| !doc.untitled)
            .map(|(index, _)| index)
            .collect();
        self.store.session.files = saved
            .iter()
            .map(|&index| self.docs[index].path.clone())
            .collect();
        self.store.session.modes = saved.iter().map(|&index| self.docs[index].mode).collect();
        self.store.session.active = saved
            .iter()
            .position(|&index| index == self.active)
            .or_else(|| saved.iter().rposition(|&index| index < self.active))
            .unwrap_or(0);
        self.store.session.pinned = self
            .docs
            .iter()
            .filter(|doc| !doc.untitled && doc.pinned)
            .map(|doc| doc.path.clone())
            .collect();
        self.queue_session_save(cx);
        self.rebuild_menus(cx);
    }

    /// The menu bar's current view of the app. Missing recent files are
    /// filtered here so a deleted document disappears on the next rebuild.
    fn current_menu_state(&self) -> crate::menu::MenuState {
        let mut recent: Vec<PathBuf> = self
            .store
            .session
            .recent
            .iter()
            .filter(|path| path.exists())
            .cloned()
            .collect();
        recent.truncate(RECENT_LIMIT);
        crate::menu::MenuState {
            recent,
            has_document: self.active_doc().is_some(),
            editing: self.active_doc().is_some_and(|doc| doc.editor.is_some()),
            tab_count: self.docs.len(),
        }
    }

    /// Reinstalls the native menu bar when the state it renders has changed.
    fn rebuild_menus(&mut self, cx: &mut Context<Self>) {
        let state = self.current_menu_state();
        if state == self.installed_menu {
            return;
        }
        self.installed_menu = state.clone();
        crate::menu::install(cx, &state);
    }

    fn queue_session_save(&mut self, cx: &mut Context<Self>) {
        self.session_dirty = true;
        self.session_task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SESSION_SAVE_DELAY).await;
            let _ = this.update(cx, |this, _| this.flush_session());
        });
    }

    pub(crate) fn flush_session(&mut self) -> bool {
        if !self.session_dirty {
            return false;
        }
        self.session_dirty = false;
        if !self.store.session_writable() {
            // The file could not be parsed at load time; keep it as-is rather
            // than replacing it with the defaults used for this run.
            return false;
        }
        let result = self.store.save_session();
        if let Err(error) = &result {
            self.status = Some(format!("Could not save session: {error}").into());
            self.status_is_error = true;
        }
        result.is_err()
    }

    // MARK: - Async loading & preview

    /// Starts reading the tab's file on the background executor. The tab shows
    /// a loading skeleton until the result arrives on the UI thread.
    fn start_load(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = self.docs.get_mut(index) else {
            return;
        };
        let path = doc.path.clone();
        self.next_load_id = self.next_load_id.wrapping_add(1);
        let load_id = self.next_load_id;
        doc.loading = true;
        doc.load_id = load_id;
        doc.missing = false;
        doc.load_task = Some(cx.spawn_in(window, async move |this, cx| {
            let request = path.clone();
            let loaded = cx
                .background_executor()
                .spawn(async move { load_document(&request) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.finish_load(path, load_id, loaded, window, cx);
            });
        }));
    }

    fn finish_load(
        &mut self,
        path: PathBuf,
        load_id: u64,
        loaded: Result<LoadedFile, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A closed tab or a newer reload bumped the id; never apply stale text.
        let Some(index) = self
            .docs
            .iter()
            .position(|doc| doc.path == path && doc.load_id == load_id)
        else {
            return;
        };
        let loaded = match loaded {
            Ok(loaded) => loaded,
            Err(error) => {
                if self.docs[index].restored {
                    // Restored tabs stay around so the user can locate the file.
                    // The tab renders its own "File not found" state, so a toast
                    // at launch for every missing session file would be noise.
                    let doc = &mut self.docs[index];
                    doc.loading = false;
                    doc.load_task = None;
                    doc.missing = true;
                    cx.notify();
                    return;
                }
                self.docs.remove(index);
                self.set_status_error(error, cx);
                let active = active_after_removal(self.active, index, self.docs.len());
                self.active = active;
                self.persist_session(cx);
                // The revealed tab may have released its view while inactive.
                self.activate(active, window, cx);
                cx.notify();
                return;
            }
        };

        let LoadedFile {
            content,
            hash,
            modified,
            oversized,
        } = loaded;
        let title = self.docs[index].title.clone();
        {
            let doc = &mut self.docs[index];
            doc.dirty = DirtyMarker::from_hash(hash);
            doc.content = content;
            doc.revision = doc.revision.wrapping_add(1);
            doc.loading = false;
            doc.load_task = None;
            doc.modified = modified;
            doc.missing = false;
            doc.external_change = false;
            doc.preview_capped = oversized;
            doc.preview_state = None;
            doc.preview_state_revision = 0;
            doc.preview_pending = false;
            doc.preview_task = None;
            if oversized {
                doc.mode = ViewMode::Edit;
            }
        }

        // Restored tabs are listed in the session, not necessarily the library;
        // only an interactive open adds the file to the library.
        if !self.docs[index].restored {
            self.store.library.ensure_file(&path);
            let result = self.store.save_library();
            self.report_save(result, "library", cx);
        }
        self.persist_session(cx);
        self.sync_watchers();
        self.ensure_fallback(cx);

        if index == self.active {
            if oversized {
                self.set_status(
                    format!("{title} is larger than 10 MB — opened in Edit mode; preview disabled"),
                    cx,
                );
            }
            self.show_active_view(index, window, cx);
        }
        cx.notify();
    }

    /// Builds what the active tab's mode needs: an editor in Edit mode or the
    /// parsed preview in Preview mode. Only the active tab holds either.
    fn show_active_view(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = self.docs.get(index) else {
            return;
        };
        if doc.loading || doc.missing {
            return;
        }
        match doc.mode {
            ViewMode::Edit => self.attach_editor(index, window, cx),
            ViewMode::Preview => self.start_preview(index, window, cx),
        }
    }

    /// Transforms the canonical text on the background executor, then creates
    /// the parsed state on the UI thread. Only the active Preview tab holds one.
    fn start_preview(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index != self.active {
            return;
        }
        let Some(doc) = self.docs.get_mut(index) else {
            return;
        };
        if doc.mode != ViewMode::Preview || doc.loading || doc.missing || doc.preview_capped {
            return;
        }
        let revision = doc.revision;
        if doc.preview_state_revision == revision
            && (doc.preview_state.is_some() || doc.preview_pending)
        {
            return;
        }
        let path = doc.path.clone();
        let content = doc.content.clone();
        doc.preview_pending = true;
        doc.preview_state = None;
        doc.preview_state_revision = revision;
        doc.preview_task = Some(cx.spawn_in(window, async move |this, cx| {
            let preview = cx
                .background_executor()
                .spawn(async move { content::preview_markdown(&content) })
                .await;
            let _ = this.update_in(cx, |this, _window, cx| {
                this.finish_preview(&path, revision, preview, cx);
            });
        }));
    }

    fn finish_preview(
        &mut self,
        path: &Path,
        revision: u64,
        preview: SharedString,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self
            .docs
            .iter()
            .position(|doc| doc.path == path && doc.revision == revision)
        else {
            return;
        };
        if index != self.active || self.docs[index].mode != ViewMode::Preview {
            return;
        }
        let state = cx.new(|cx| TextViewState::markdown(preview.as_ref(), cx));
        cx.observe(&state, |this, _, cx| {
            this.refresh_find(cx);
            cx.notify();
        })
        .detach();
        let doc = &mut self.docs[index];
        doc.preview_state = Some(state);
        doc.preview_state_revision = revision;
        doc.preview_pending = false;
        doc.preview_task = None;
        self.refresh_document_panels(cx);
        cx.notify();
    }

    /// Drops the parsed preview of every tab except `keep`. Inactive tabs carry
    /// no preview state, which is where most of the per-tab memory went.
    fn release_inactive_previews(&mut self, keep: usize) {
        for (index, doc) in self.docs.iter_mut().enumerate() {
            if index != keep {
                doc.preview_state = None;
                doc.preview_pending = false;
                doc.preview_task = None;
            }
        }
    }

    fn active_doc(&self) -> Option<&Document> {
        self.docs.get(self.active)
    }

    fn open_paths(&mut self, paths: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        for path in paths.into_iter().filter(|path| is_markdown(path)) {
            self.open_path(path, window, cx);
        }
        self.persist_session(cx);
        cx.notify();
    }

    fn open_path(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let path = canonical_path(&path);
        if let Some(index) = self
            .docs
            .iter()
            .position(|doc| !doc.untitled && doc.path == path)
        {
            note_recent(&mut self.store.session.recent, &path);
            self.activate(index, window, cx);
            return;
        }
        let title = path
            .file_stem()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| "Untitled".into());
        self.closed_tabs.forget(&path);
        self.store.library.ensure_file(&path);
        let result = self.store.save_library();
        self.report_save(result, "library", cx);
        note_recent(&mut self.store.session.recent, &path);

        let id = self.alloc_document_id();
        self.docs.push(Document {
            id,
            path,
            title: title.into(),
            untitled: false,
            focus_handle: cx.focus_handle(),
            content: String::new(),
            dirty: DirtyMarker::new(""),
            revision: 0,
            loading: true,
            load_id: 0,
            load_task: None,
            preview_capped: false,
            preview_state: None,
            preview_state_revision: 0,
            preview_pending: false,
            preview_task: None,
            preview_scroll: ScrollHandle::new(),
            mode: ViewMode::Preview,
            editor: None,
            editor_subscription: None,
            modified: None,
            external_change: false,
            missing: false,
            restored: false,
            pinned: false,
        });
        let index = self.docs.len() - 1;
        // Switching to the placeholder releases the previous tab's parsed
        // preview, just like any other tab switch.
        self.activate(index, window, cx);
        self.start_load(index, window, cx);
        self.persist_session(cx);
        self.sync_watchers();
        self.ensure_fallback(cx);
        self.status = None;
        // Save last so a failure is not cleared by the successful-open status.
        let result = self.store.save_library();
        self.report_save(result, "library", cx);
        cx.notify();
    }

    /// Captures a tab's path, mode, and scroll offset before it is removed so
    /// `⌘⇧T` can restore it.
    fn record_closed_tab(&mut self, index: usize) {
        let Some(doc) = self.docs.get(index) else {
            return;
        };
        if doc.untitled {
            return;
        }
        let scroll_y = doc.preview_scroll.offset().y;
        self.closed_tabs.push(ClosedTab {
            path: doc.path.clone(),
            mode: doc.mode,
            scroll_y: Some(scroll_y.into()),
        });
    }

    fn close_tab_at(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index >= self.docs.len() {
            return;
        }
        self.record_closed_tab(index);
        self.docs.remove(index);
        self.active = active_after_removal(self.active, index, self.docs.len());
        self.persist_session(cx);
        self.sync_watchers();
        self.ensure_fallback(cx);
        platform::set_unsaved(self.docs.iter().any(|doc| doc.is_dirty()));
        // Closing may reveal a tab whose preview/editor was released while it
        // was inactive, so rebuild whatever the new active tab needs.
        self.activate(self.active, window, cx);
        cx.notify();
    }

    fn pinned_count(&self) -> usize {
        self.docs.iter().filter(|doc| doc.pinned).count()
    }

    fn active_path(&self) -> Option<PathBuf> {
        self.docs.get(self.active).map(|doc| doc.path.clone())
    }

    /// Moves a dragged tab onto `to`, keeping pinned tabs inside the leading
    /// pinned block and the active document active.
    fn reorder_tab(&mut self, from_path: &Path, to: usize, cx: &mut Context<Self>) {
        let Some(from) = self.docs.iter().position(|doc| doc.path == from_path) else {
            return;
        };
        let Some(target) = tabs::move_index(from, to, self.pinned_count()) else {
            return;
        };
        if target >= self.docs.len() {
            return;
        }
        let active = self.active_path();
        let doc = self.docs.remove(from);
        self.docs.insert(target, doc);
        if let Some(path) = active
            && let Some(index) = self.docs.iter().position(|doc| doc.path == path)
        {
            self.active = index;
        }
        self.persist_session(cx);
        cx.notify();
    }

    /// Drops a tab on the empty strip after the last tab.
    fn reorder_tab_to_end(&mut self, from_path: &Path, cx: &mut Context<Self>) {
        let Some(last) = self.docs.len().checked_sub(1) else {
            return;
        };
        self.reorder_tab(from_path, last, cx);
    }

    /// Pins or unpins a tab, sending it to the matching edge of its block.
    fn toggle_pin(&mut self, index: usize, cx: &mut Context<Self>) {
        if index >= self.docs.len() {
            return;
        }
        let pin = !self.docs[index].pinned;
        let target = tabs::repin_index(index, self.pinned_count(), pin);
        if target >= self.docs.len() {
            return;
        }
        let active = self.active_path();
        self.docs[index].pinned = pin;
        let doc = self.docs.remove(index);
        self.docs.insert(target, doc);
        if let Some(path) = active
            && let Some(index) = self.docs.iter().position(|doc| doc.path == path)
        {
            self.active = index;
        }
        self.persist_session(cx);
        cx.notify();
    }

    fn request_close(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = self.docs.get(index) else {
            return;
        };
        if doc.is_dirty() {
            self.pending_close = Some(doc.id);
            cx.notify();
        } else {
            self.close_tab_at(index, window, cx);
        }
    }

    fn close_pending(&mut self, save: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.pending_close.take() else {
            return;
        };
        let Some(index) = self.index_of(id) else {
            return;
        };
        if save {
            self.save_with_intent(id, SaveIntent::CloseTab, window, cx);
            return;
        }
        self.close_tab_at(index, window, cx);
    }

    fn activate(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index >= self.docs.len() {
            return;
        }
        if index != self.active {
            self.active = index;
            self.persist_session(cx);
        }
        self.release_inactive_previews(index);
        self.show_active_view(index, window, cx);
        self.refresh_document_panels(cx);
        cx.notify();
    }

    // MARK: - Editing

    fn attach_editor(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index >= self.docs.len() || self.docs[index].editor.is_some() {
            return;
        }
        let content = self.docs[index].content.clone();

        let editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .default_value(content)
                .soft_wrap(true)
                .line_number(true)
                .folding(false)
        });

        // Find the tab by editor identity, not path: Save As and Locate both
        // re-point a tab's path without rebuilding its editor.
        let subscription =
            cx.subscribe_in(&editor, window, move |this, editor, event, _window, cx| {
                if matches!(event, InputEvent::Change) {
                    let value = editor.read(cx).value().to_string();
                    // Match on the editor entity: a located file changes its
                    // path, so the path captured here would go stale.
                    if let Some(index) = this
                        .docs
                        .iter()
                        .position(|doc| doc.editor.as_ref() == Some(editor))
                    {
                        this.docs[index].set_content(value);
                    }
                    this.refresh_find(cx);
                    this.schedule_outline_refresh(cx);
                    platform::set_unsaved(this.docs.iter().any(|doc| doc.is_dirty()));
                    this.ensure_fallback(cx);
                    cx.notify();
                }
            });

        if let Some(doc) = self.docs.get_mut(index) {
            doc.editor = Some(editor);
            doc.editor_subscription = Some(subscription);
        }
    }

    fn detach_editor(&mut self, index: usize, cx: &App) {
        if let Some(doc) = self.docs.get_mut(index) {
            if let Some(editor) = &doc.editor {
                let value = editor.read(cx).value().to_string();
                doc.set_content(value);
            }
            doc.editor = None;
            doc.editor_subscription = None;
        }
    }

    fn toggle_mode(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mode = self
            .active_doc()
            .map(|doc| match doc.mode {
                ViewMode::Preview => ViewMode::Edit,
                ViewMode::Edit => ViewMode::Preview,
            })
            .unwrap_or(ViewMode::Preview);
        self.set_mode(mode, window, cx);
    }

    fn set_mode(&mut self, mode: ViewMode, window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = self.docs.get_mut(self.active) else {
            return;
        };
        if doc.mode == mode || doc.loading {
            return;
        }
        if mode == ViewMode::Preview && doc.preview_capped {
            self.set_status("Preview is disabled for files larger than 10 MB", cx);
            cx.notify();
            return;
        }
        doc.mode = mode;
        doc.preview_state = None;
        doc.preview_pending = false;
        doc.preview_task = None;
        let index = self.active;
        match mode {
            ViewMode::Edit => self.attach_editor(index, window, cx),
            ViewMode::Preview => {
                self.detach_editor(index, cx);
                self.start_preview(index, window, cx);
            }
        }
        self.persist_session(cx);
        self.ensure_fallback(cx);
        self.refresh_document_panels(cx);
        cx.notify();
    }

    fn alloc_document_id(&mut self) -> u64 {
        let id = self.next_document_id;
        self.next_document_id += 1;
        id
    }

    fn index_of(&self, id: u64) -> Option<usize> {
        self.docs.iter().position(|doc| doc.id == id)
    }

    fn close_tab_by_id(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(index) = self.index_of(id) {
            self.close_tab_at(index, window, cx);
        }
    }

    /// Creates an empty draft tab in Edit mode. The draft lives only in memory
    /// until `Save` asks for a destination through Save As.
    fn new_document(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let number = next_untitled_number(&self.docs);
        let title = format!("Untitled {number}");
        let id = self.alloc_document_id();
        // Synthetic identity only: the draft is never read or written. The id
        // keeps it distinct from a real file the user may save to a temp path.
        let path = std::env::temp_dir().join(format!("shelfmark-untitled-{id}.md"));
        self.docs.push(Document {
            id,
            path,
            title: title.clone().into(),
            untitled: true,
            focus_handle: cx.focus_handle(),
            content: String::new(),
            dirty: DirtyMarker::new(""),
            revision: 0,
            loading: false,
            load_id: 0,
            load_task: None,
            preview_capped: false,
            preview_state: None,
            preview_state_revision: 0,
            preview_pending: false,
            preview_task: None,
            preview_scroll: ScrollHandle::new(),
            mode: ViewMode::Edit,
            editor: None,
            editor_subscription: None,
            modified: None,
            external_change: false,
            missing: false,
            restored: false,
            pinned: false,
        });
        let index = self.docs.len() - 1;
        self.attach_editor(index, window, cx);
        self.activate(index, window, cx);
        self.persist_session(cx);
        if let Some(editor) = self.docs[index].editor.clone() {
            editor.read(cx).focus_handle(cx).focus(window, cx);
        }
        cx.notify();
    }

    /// Writes a tab's buffer back to the path it already has. Untitled drafts
    /// and Save As are handled by `save_with_intent`, which opens a panel.
    fn save_at(&mut self, index: usize, cx: &mut Context<Self>) -> bool {
        let Some(doc) = self.docs.get_mut(index) else {
            return false;
        };
        // Never write a placeholder before its file has been read.
        if doc.loading {
            let title = doc.title.clone();
            self.set_status(
                format!("{title} is still loading — nothing to save yet"),
                cx,
            );
            cx.notify();
            return true;
        }
        if doc.untitled {
            return false;
        }
        let title = doc.title.clone();
        if let Some(editor) = &doc.editor {
            doc.content = editor.read(cx).value().to_string();
        }
        doc.dirty.update(&doc.content);
        let path = doc.path.clone();
        let (saved, message) = match atomic_write(&path, doc.content.as_bytes()) {
            Ok(()) => {
                doc.dirty.mark_saved();
                doc.modified = fs::metadata(&path).and_then(|m| m.modified()).ok();
                doc.external_change = false;
                doc.missing = false;
                note_recent(&mut self.store.session.recent, &path);
                (true, format!("Saved {title}"))
            }
            Err(error) => (false, format!("Could not save {}: {error}", path.display())),
        };
        if saved {
            self.set_status(message, cx);
            self.persist_session(cx);
        } else {
            self.set_status_error(message, cx);
        }
        let unsaved = self.docs.iter().any(|doc| doc.is_dirty());
        platform::set_unsaved(unsaved);
        self.ensure_fallback(cx);
        cx.notify();
        saved
    }

    /// Opens the Save As sheet for a tab. The panel is asynchronous on purpose:
    /// a blocking panel opened from a menu action runs a nested event loop while
    /// GPUI holds a mutable `App` borrow, and the editor's blink task then
    /// re-borrows `App` and aborts the process. A sheet resolves after the
    /// action returns, so the app borrow is free while it is up.
    fn spawn_save_panel(
        &mut self,
        index: usize,
        intent: SaveIntent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(doc) = self.docs.get(index) else {
            return;
        };
        let id = doc.id;
        let suggested = if doc.untitled {
            format!("{}.md", doc.title)
        } else {
            doc.path
                .file_name()
                .map(|name| name.to_string_lossy().to_string())
                .unwrap_or_else(|| format!("{}.md", doc.title))
        };
        let title = doc.title.to_string();
        let dialog = rfd::AsyncFileDialog::new()
            .add_filter("Markdown", &["md", "markdown", "mdown", "mkd"])
            .set_file_name(suggested)
            .set_title(format!("Save {title} As"))
            .set_parent(window);
        cx.spawn_in(window, async move |this, cx| {
            let Some(chosen) = dialog.save_file().await else {
                // Cancelling a quit prompt leaves the prompt and unsaved work up.
                if intent == SaveIntent::Quit {
                    this.update_in(cx, |this, _, cx| {
                        this.pending_quit = true;
                        cx.notify();
                    })
                    .ok();
                }
                return;
            };
            let path = chosen.path().to_path_buf();
            this.update_in(cx, |this, window, cx| {
                this.finish_save_as(id, path, intent, window, cx);
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn finish_save_as(
        &mut self,
        id: u64,
        chosen: PathBuf,
        intent: SaveIntent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self.index_of(id) else {
            return;
        };
        if !self.save_as_to(index, chosen, cx) {
            if intent == SaveIntent::Quit {
                self.pending_quit = true;
                cx.notify();
            }
            return;
        }
        match intent {
            SaveIntent::SaveOnly => {}
            SaveIntent::CloseTab => self.close_tab_by_id(id, window, cx),
            SaveIntent::Quit => self.resume_quit(window, cx),
        }
    }

    /// Saves a tab, asking for a destination when it is an untitled draft, and
    /// then carries out the pending close or quit.
    fn save_with_intent(
        &mut self,
        id: u64,
        intent: SaveIntent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self.index_of(id) else {
            return;
        };
        if self.docs[index].untitled {
            self.spawn_save_panel(index, intent, window, cx);
            return;
        }
        let saved = self.save_at(index, cx);
        match intent {
            SaveIntent::SaveOnly => {}
            SaveIntent::CloseTab => {
                if saved && let Some(index) = self.index_of(id) {
                    self.close_tab_at(index, window, cx);
                }
            }
            SaveIntent::Quit => self.resume_quit(window, cx),
        }
    }

    /// Writes a tab's buffer to a user-chosen path and re-points the tab.
    /// Used for both Save As and the first Save of an untitled draft.
    fn save_as_to(&mut self, index: usize, chosen: PathBuf, cx: &mut Context<Self>) -> bool {
        let content = {
            let Some(doc) = self.docs.get_mut(index) else {
                return false;
            };
            if let Some(editor) = &doc.editor {
                doc.content = editor.read(cx).value().to_string();
            }
            doc.content.clone()
        };

        let target = save_target(&chosen);
        if let Some(other) =
            self.docs.iter().enumerate().find(|(other_index, doc)| {
                *other_index != index && !doc.untitled && doc.path == target
            })
        {
            self.set_status_error(
                format!("{} is already open in another tab", other.1.title),
                cx,
            );
            cx.notify();
            return false;
        }
        if let Err(error) = atomic_write(&target, content.as_bytes()) {
            self.set_status_error(format!("Could not save {}: {error}", target.display()), cx);
            cx.notify();
            return false;
        }

        let target = canonical_path(&target);
        let title = target
            .file_stem()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| "Untitled".to_string());
        self.store.library.ensure_file(&target);
        let result = self.store.save_library();
        self.report_save(result, "library", cx);
        note_recent(&mut self.store.session.recent, &target);
        if let Some(doc) = self.docs.get_mut(index) {
            doc.path = target;
            doc.title = title.clone().into();
            doc.untitled = false;
            doc.dirty.update(&content);
            doc.dirty.mark_saved();
            doc.modified = fs::metadata(&doc.path)
                .and_then(|meta| meta.modified())
                .ok();
            doc.external_change = false;
            doc.missing = false;
            doc.preview_state = None;
            doc.preview_pending = false;
        }
        self.persist_session(cx);
        self.sync_watchers();
        self.ensure_fallback(cx);
        self.set_status(format!("Saved {title}"), cx);
        platform::set_unsaved(self.docs.iter().any(|doc| doc.is_dirty()));
        cx.notify();
        true
    }

    fn persist_window_rect(&mut self, window: &Window, cx: &mut Context<Self>) {
        let bounds = window.bounds();
        let rect = WindowRect {
            x: bounds.origin.x.into(),
            y: bounds.origin.y.into(),
            width: bounds.size.width.into(),
            height: bounds.size.height.into(),
        };
        let changed = self.store.session.window.is_none_or(|old| {
            (old.x - rect.x).abs() > 0.5
                || (old.y - rect.y).abs() > 0.5
                || (old.width - rect.width).abs() > 0.5
                || (old.height - rect.height).abs() > 0.5
        });
        if changed {
            self.store.session.window = Some(rect);
            self.queue_session_save(cx);
        }
    }

    fn reload_external(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self
            .docs
            .iter()
            .position(|doc| !doc.untitled && doc.path == path)
        else {
            return;
        };
        let Ok(content) = fs::read_to_string(path) else {
            self.set_status_error(format!("Could not reload {}", path.display()), cx);
            cx.notify();
            return;
        };
        if let Some(doc) = self.docs.get_mut(index) {
            doc.set_content(content.clone());
            doc.dirty.mark_saved();
            doc.external_change = false;
            doc.modified = fs::metadata(path).and_then(|meta| meta.modified()).ok();
            if let Some(editor) = &doc.editor {
                editor.update(cx, |state, cx| {
                    state.set_value(content, window, cx);
                });
            }
        }
        if index == self.active {
            if self.docs[index].mode == ViewMode::Preview {
                self.start_preview(index, window, cx);
            }
            self.refresh_document_panels(cx);
        }
        platform::set_unsaved(self.docs.iter().any(|doc| doc.is_dirty()));
        self.ensure_fallback(cx);
        cx.notify();
    }

    fn open_markdown_link(&mut self, link: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = self.active_doc() else {
            return;
        };
        let Some(base) = doc.path.parent() else {
            return;
        };
        match links::resolve_markdown_link(base, link) {
            Ok(path) => self.open_path(path, window, cx),
            Err(LinkError::Anchor | LinkError::NotAFile) => {}
            Err(LinkError::Malformed) => {
                self.set_status_error(format!("Could not resolve link: {link}"), cx);
                cx.notify();
            }
            Err(LinkError::NotMarkdown) => {
                self.set_status_error(format!("Not a Markdown link: {link}"), cx);
                cx.notify();
            }
            Err(LinkError::Missing(path)) => {
                self.set_status_error(format!("Link target not found: {}", path.display()), cx);
                cx.notify();
            }
        }
    }

    /// Handles queued Finder opens, links, and quit requests. Woken by the
    /// platform callbacks rather than a timer.
    fn drain_platform_events(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let incoming = platform::drain_open_paths();
        if !incoming.is_empty() {
            self.open_paths(incoming, window, cx);
        }
        for link in platform::drain_links() {
            self.open_markdown_link(&link, window, cx);
        }
        if platform::take_quit_request() {
            self.request_quit(window, cx);
        }
    }

    // MARK: - Watching

    /// Points the watcher at exactly the directories the open tabs and the
    /// library need, dropping watchers for directories no tab uses.
    fn sync_watchers(&mut self) {
        let mut roots = BTreeSet::new();
        roots.insert(self.store.dir.clone());
        for doc in &self.docs {
            if let Some(parent) = doc.path.parent() {
                roots.insert(parent.to_path_buf());
            }
        }
        let roots: Vec<PathBuf> = roots.into_iter().collect();
        self.watches_ok = self.watcher.sync(&roots);
    }

    /// Refreshes open documents and the library when the filesystem reports a
    /// change, then keeps the fallback timer up to date.
    fn refresh_from_disk(&mut self, window: Option<&mut Window>, cx: &mut Context<Self>) {
        self.refresh_documents_from_disk(window, cx);
        self.reload_library_if_changed(cx);
        self.ensure_fallback(cx);
    }

    fn refresh_documents_from_disk(&mut self, window: Option<&mut Window>, cx: &mut Context<Self>) {
        let mut changed = false;
        for index in 0..self.docs.len() {
            if self.docs[index].loading {
                continue;
            }
            let path = self.docs[index].path.clone();
            let metadata = fs::metadata(&path);
            let exists = metadata.is_ok();
            let modified = metadata.as_ref().ok().and_then(|m| m.modified().ok());
            let was_missing = self.docs[index].missing;
            // A recreated file may keep its old modification time, so always
            // read it once after a path comes back.
            let modified_changed = was_missing || modified != self.docs[index].modified;
            let content = if exists && modified_changed {
                fs::read_to_string(&path).ok()
            } else {
                None
            };
            let change = classify_disk_change(
                was_missing,
                self.docs[index].is_dirty(),
                self.docs[index].mode == ViewMode::Edit,
                &self.docs[index].content,
                DiskObservation {
                    exists,
                    content: content.as_deref(),
                    modified_changed,
                },
            );
            let doc = &mut self.docs[index];
            if was_missing && exists && change != DiskChange::Missing {
                doc.missing = false;
                changed = true;
            }
            match change {
                DiskChange::Missing => {
                    doc.missing = true;
                    changed = true;
                }
                DiskChange::Unchanged => {
                    if content.is_some() {
                        // Same bytes: remember the new timestamp so the next
                        // event does not read the file again.
                        doc.modified = modified;
                    }
                }
                DiskChange::External => {
                    // Never replace unsaved local edits.
                    doc.external_change = true;
                    doc.modified = modified;
                    changed = true;
                }
                DiskChange::Reload => {
                    let Some(content) = content else {
                        continue;
                    };
                    doc.set_content(content);
                    doc.dirty.mark_saved();
                    doc.external_change = false;
                    doc.modified = modified;
                    changed = true;
                }
            }
        }
        if changed {
            // A reappeared or externally replaced file may have left the active
            // tab without the view its mode needs (missing tabs build nothing).
            let active_ready = self
                .docs
                .get(self.active)
                .is_some_and(|doc| !doc.missing && !doc.loading);
            if active_ready && let Some(window) = window {
                self.show_active_view(self.active, window, cx);
            }
            cx.notify();
        }
    }

    /// Reloads `library.json` when another process rewrote it. The app's own
    /// writes are compared byte for byte and ignored, so saving a folder name
    /// never triggers a reload.
    fn reload_library_if_changed(&mut self, cx: &mut Context<Self>) {
        if self.inline_folder_edit.is_some()
            || self.renaming_folder.is_some()
            || self.pending_delete_folder.is_some()
        {
            return;
        }
        let path = self.store.dir.join("library.json");
        let Ok(bytes) = fs::read(&path) else {
            return;
        };
        if !library_changed(&self.store.library, &bytes) {
            return;
        }
        let Ok(library) = serde_json::from_slice::<Library>(&bytes) else {
            // Leave a malformed file to the persistence layer instead of
            // clobbering the in-memory library.
            return;
        };
        self.store.library = library;
        self.store.library.normalize_paths();
        let folder_ids: HashSet<u64> = self
            .store
            .library
            .folders
            .iter()
            .map(|folder| folder.id)
            .collect();
        self.expanded_folders.retain(|id| folder_ids.contains(id));
        cx.notify();
    }

    /// Keeps a 30 s fallback running only while a tab is dirty or missing, or
    /// a watch could not be installed. The task exits on its own once nothing
    /// needs it.
    fn ensure_fallback(&mut self, cx: &mut Context<Self>) {
        if self.fallback_running || !self.needs_fallback() {
            return;
        }
        self.fallback_running = true;
        self.fallback_task = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(FALLBACK_INTERVAL).await;
                let needed = this
                    .update(cx, |this, cx| {
                        this.refresh_from_disk(None, cx);
                        this.needs_fallback()
                    })
                    .unwrap_or(false);
                if !needed {
                    break;
                }
            }
            let _ = this.update(cx, |this, _| this.fallback_running = false);
        });
    }

    fn needs_fallback(&self) -> bool {
        !self.watches_ok || self.docs.iter().any(|doc| doc.is_dirty() || doc.missing)
    }

    // MARK: - Import

    fn action_add_folder(&mut self, _: &AddFolder, window: &mut Window, cx: &mut Context<Self>) {
        let Some(root) = rfd::FileDialog::new()
            .set_title("Add Folder to Library")
            .pick_folder()
        else {
            return;
        };
        self.start_import(vec![root], None, window, cx);
    }

    /// Routes an external drop of files and folders. Directories start the
    /// recursive import, Markdown files keep the existing tab-opening behavior,
    /// and unsupported files get an explicit skipped message.
    fn handle_drop(
        &mut self,
        paths: Vec<PathBuf>,
        target: Option<u64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut roots = Vec::new();
        let mut files = Vec::new();
        let mut unsupported = 0usize;
        for path in paths {
            match fs::metadata(&path) {
                Ok(metadata) if metadata.is_dir() => roots.push(path),
                Ok(_) if is_markdown(&path) => files.push(path),
                _ => unsupported += 1,
            }
        }

        if !files.is_empty() {
            self.open_paths(files, window, cx);
        }
        if !roots.is_empty() {
            self.start_import(roots, target, window, cx);
        } else if unsupported > 0 {
            self.set_status(skipped_drop_message(unsupported), cx);
            cx.notify();
        }
    }

    /// Starts one cancellable background scan and applies it when it finishes.
    fn start_import(
        &mut self,
        roots: Vec<PathBuf>,
        target: Option<u64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if roots.is_empty() {
            return;
        }
        if self.import.is_some() {
            self.set_status("An import is already running · Cancel it first", cx);
            cx.notify();
            return;
        }
        let label: SharedString = if roots.len() == 1 {
            roots[0]
                .file_name()
                .map(|name| name.to_string_lossy().to_string())
                .unwrap_or_else(|| roots[0].display().to_string())
                .into()
        } else {
            format!("{} folders", roots.len()).into()
        };
        let cancel = Arc::new(AtomicBool::new(false));
        let found = Arc::new(AtomicUsize::new(0));
        self.import = Some(ImportJob {
            cancel: cancel.clone(),
            found: found.clone(),
            label,
            progress: 0,
            target,
        });
        self.status = None;
        self.status_is_error = false;

        let scan =
            cx.background_executor().spawn({
                let roots = roots.clone();
                let found = found.clone();
                let cancel = cancel.clone();
                async move {
                    import::scan_markdown_trees(&roots, import::MAX_IMPORT_FILES, &cancel, &found)
                }
            });

        cx.spawn_in(window, async move |this, cx| {
            let outcome = scan.await;
            let _ = this.update_in(cx, |this, _window, cx| this.finish_import(outcome, cx));
        })
        .detach();

        self.start_import_ticker(window, cx);
        cx.notify();
    }

    /// Copies the background scan's found-file count into the visible job so
    /// the status bar can show live progress without polling the filesystem.
    fn start_import_ticker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(job) = &self.import else {
            return;
        };
        let found = job.found.clone();
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(120))
                    .await;
                let alive = this.update_in(cx, |this, _window, cx| {
                    let Some(job) = this.import.as_mut() else {
                        return false;
                    };
                    let found = found.load(Ordering::Relaxed);
                    if found != job.progress {
                        job.progress = found;
                        cx.notify();
                    }
                    true
                });
                if !alive.unwrap_or(false) {
                    break;
                }
            }
        })
        .detach();
    }

    fn finish_import(&mut self, outcome: import::ScanOutcome, cx: &mut Context<Self>) {
        let Some(job) = self.import.take() else {
            return;
        };
        if outcome.cancelled {
            self.set_status("Import cancelled", cx);
            cx.notify();
            return;
        }
        if outcome.files.is_empty() {
            let mut message = String::from("No Markdown files found");
            if outcome.unreadable_dirs > 0 {
                message.push_str(&format!(
                    " · {} unreadable {}",
                    outcome.unreadable_dirs,
                    plural(outcome.unreadable_dirs, "directory", "directories"),
                ));
            }
            self.set_status(message, cx);
            cx.notify();
            return;
        }

        // The target folder can disappear while the scan runs; fall back to the
        // inbox rather than dropping the imported files.
        let target = job.target.filter(|id| {
            self.store
                .library
                .folders
                .iter()
                .any(|folder| folder.id == *id)
        });
        let stats = self.store.library.import_files(&outcome.files, target);
        let save_result = self.store.save_library();
        self.report_save(save_result, "library", cx);
        if let Some(folder) = target {
            self.expanded_folders.insert(folder);
        }

        let mut message = format!(
            "Imported {} {} · {} skipped (already in library) · {} failed (unreadable)",
            stats.added,
            plural(stats.added, "file", "files"),
            stats.skipped_existing,
            outcome.unreadable_dirs,
        );
        if outcome.truncated {
            message.push_str(&format!(
                " · stopped at the {}-file cap",
                import::MAX_IMPORT_FILES
            ));
        }
        self.set_status(message, cx);
        cx.notify();
    }

    /// Requests cancellation of the running import. The scan notices the flag
    /// at its next entry and reports `Import cancelled`.
    fn cancel_import(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(job) = &self.import else {
            return false;
        };
        job.cancel.store(true, Ordering::Relaxed);
        cx.notify();
        true
    }

    // MARK: - Library

    fn add_to_folder(&mut self, path: &Path, folder_id: u64, cx: &mut Context<Self>) {
        self.store.library.add_file_to_folder(path, folder_id);
        let result = self.store.save_library();
        self.report_save(result, "library", cx);
        self.expanded_folders.insert(folder_id);
        cx.notify();
    }

    /// Reparents a folder after a drag-and-drop. Validation happens in the
    /// library, so a rejected drop leaves the tree exactly as it was.
    fn move_folder_to(&mut self, folder_id: u64, new_parent: Option<u64>, cx: &mut Context<Self>) {
        let folder_name = self
            .store
            .library
            .folders
            .iter()
            .find(|folder| folder.id == folder_id)
            .map(|folder| folder.name.clone());
        let parent_name = new_parent.and_then(|id| {
            self.store
                .library
                .folders
                .iter()
                .find(|folder| folder.id == id)
                .map(|folder| folder.name.clone())
        });

        match self.store.library.move_folder(folder_id, new_parent) {
            Ok(()) => {
                let result = self.store.save_library();
                self.report_save(result, "library", cx);
                if let Some(parent) = new_parent {
                    self.expanded_folders.insert(parent);
                }
                self.reveal_folder(folder_id);
                let name = folder_name.unwrap_or_else(|| "Folder".to_string());
                match parent_name {
                    Some(parent) => self.set_status(format!("Moved {name} into {parent}"), cx),
                    None => self.set_status(format!("Moved {name} to top level"), cx),
                }
            }
            Err(FolderMoveError::NotFound) => {
                self.set_status_error("That folder no longer exists", cx);
            }
            Err(FolderMoveError::IntoItself) => {
                let name = folder_name.unwrap_or_else(|| "A folder".to_string());
                self.set_status_error(format!("Cannot move {name} into itself"), cx);
            }
            Err(FolderMoveError::IntoDescendant) => {
                let name = folder_name.unwrap_or_else(|| "A folder".to_string());
                self.set_status_error(format!("Cannot move {name} into its own subfolder"), cx);
            }
            Err(FolderMoveError::TooDeep) => {
                self.set_status_error(
                    format!("Folder nesting cannot exceed {MAX_FOLDER_DEPTH} levels"),
                    cx,
                );
            }
        }
        cx.notify();
    }

    fn remove_from_folder(&mut self, path: &Path, folder_id: u64, cx: &mut Context<Self>) {
        self.store.library.remove_file_from_folder(path, folder_id);
        let result = self.store.save_library();
        self.report_save(result, "library", cx);
        cx.notify();
    }

    fn create_folder(&mut self, parent: Option<u64>, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_inline_folder(window, cx);
        self.sidebar_visible = true;
        let id = self.store.library.create_folder(parent);
        let name = self
            .store
            .library
            .folders
            .iter()
            .find(|folder| folder.id == id)
            .map(|folder| folder.name.clone())
            .unwrap_or_else(|| "New Folder".to_string());
        let parent_was_expanded = parent.is_some_and(|id| self.expanded_folders.contains(&id));
        self.expanded_folders.insert(id);
        if let Some(parent) = parent {
            self.expanded_folders.insert(parent);
        }
        self.inline_folder_edit = Some(InlineFolderEdit {
            folder_id: id,
            original_name: name.clone(),
            new_folder: true,
            parent,
            parent_was_expanded,
        });
        self.inline_input.update(cx, |state, cx| {
            state.set_value(name, window, cx);
            state.select_all(window, cx);
        });
        self.inline_input
            .read(cx)
            .focus_handle(cx)
            .focus(window, cx);
        self.reveal_folder(id);
        cx.notify();
    }

    /// Makes the sidebar scroll to the new folder's root ancestor. The tree is
    /// rendered recursively, so only root rows are direct scroll children.
    fn reveal_folder(&self, folder_id: u64) {
        let mut root_id = folder_id;
        let mut cursor = folder_id;
        for _ in 0..self.store.library.folders.len() {
            let Some(parent) = self
                .store
                .library
                .folders
                .iter()
                .find(|folder| folder.id == cursor)
                .and_then(|folder| folder.parent)
            else {
                break;
            };
            root_id = parent;
            cursor = parent;
        }
        let Some(root_index) = self
            .store
            .library
            .root_folders()
            .iter()
            .position(|folder| folder.id == root_id)
        else {
            return;
        };
        let inbox_count = self
            .store
            .library
            .files
            .iter()
            .filter(|file| file.in_inbox)
            .count();
        self.sidebar_scroll.scroll_to_item(inbox_count + root_index);
    }

    fn commit_inline_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(edit) = self.inline_folder_edit.take() else {
            return;
        };
        let name = self.inline_input.read(cx).value().to_string();
        if commit_folder_draft(
            &mut self.store.library,
            &edit,
            &name,
            &mut self.expanded_folders,
        ) {
            let result = self.store.save_library();
            self.report_save(result, "library", cx);
        }
        self.focus_handle.focus(window, cx);
        cx.notify();
    }

    fn cancel_inline_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(edit) = self.inline_folder_edit.take() else {
            return;
        };
        cancel_folder_draft(&mut self.store.library, &edit, &mut self.expanded_folders);
        self.focus_handle.focus(window, cx);
        cx.notify();
    }

    fn delete_folder(&mut self, id: u64, cx: &mut Context<Self>) {
        self.store.library.delete_folder(id);
        self.expanded_folders.remove(&id);
        if self.inline_folder_edit.as_ref().is_some_and(|edit| {
            !self
                .store
                .library
                .folders
                .iter()
                .any(|folder| folder.id == edit.folder_id)
        }) {
            self.inline_folder_edit = None;
        }
        let result = self.store.save_library();
        self.report_save(result, "library", cx);
        cx.notify();
    }

    fn start_rename(&mut self, folder_id: u64, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_inline_folder(window, cx);
        let Some(folder) = self
            .store
            .library
            .folders
            .iter()
            .find(|folder| folder.id == folder_id)
        else {
            return;
        };
        let name = folder.name.clone();
        self.renaming_folder = Some(folder_id);
        self.rename_input.update(cx, |state, cx| {
            state.set_value(name, window, cx);
        });
        self.rename_input
            .read(cx)
            .focus_handle(cx)
            .focus(window, cx);
        cx.notify();
    }

    fn cancel_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.renaming_folder = None;
        self.focus_handle.focus(window, cx);
        cx.notify();
    }

    fn commit_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(folder_id) = self.renaming_folder.take() else {
            return;
        };
        let name = self.rename_input.read(cx).value().trim().to_string();
        if !name.is_empty() {
            if let Some(folder) = self
                .store
                .library
                .folders
                .iter_mut()
                .find(|folder| folder.id == folder_id)
            {
                folder.name = name;
            }
            let result = self.store.save_library();
            self.report_save(result, "library", cx);
        }
        self.focus_handle.focus(window, cx);
        cx.notify();
    }

    fn toggle_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let preference = if self.dark_mode {
            ThemePreference::Light
        } else {
            ThemePreference::Dark
        };
        self.set_theme_preference(preference, window, cx);
    }

    fn locate_missing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = self.docs.get(self.active) else {
            return;
        };
        let id = doc.id;
        let title = doc.title.clone();
        let dialog = rfd::AsyncFileDialog::new()
            .add_filter("Markdown", &["md", "markdown", "mdown", "mkd"])
            .set_title(format!("Locate {title}"))
            .set_parent(window);
        cx.spawn_in(window, async move |this, cx| {
            let Some(chosen) = dialog.pick_file().await else {
                return;
            };
            let path = chosen.path().to_path_buf();
            this.update_in(cx, |this, window, cx| {
                this.relocate_missing(id, path, window, cx);
            })
            .ok();
        })
        .detach();
    }

    /// Re-points a missing tab at the file the user located. Split from the
    /// panel so the panel can run as an asynchronous sheet.
    fn relocate_missing(
        &mut self,
        id: u64,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self.index_of(id) else {
            return;
        };
        let old_path = self.docs[index].path.clone();
        let title = self.docs[index].title.to_string();
        let path = canonical_path(&path);
        let Ok(content) = fs::read_to_string(&path) else {
            self.set_status_error(format!("Could not read {}", path.display()), cx);
            cx.notify();
            return;
        };
        self.store.library.relocate_file(&old_path, &path);
        let result = self.store.save_library();
        self.report_save(result, "library", cx);
        let index = self.active;
        if let Some(doc) = self.docs.get_mut(index) {
            doc.path = path;
            doc.title = doc
                .path
                .file_stem()
                .map(|name| name.to_string_lossy().to_string())
                .unwrap_or_else(|| "Untitled".into())
                .into();
            doc.set_content(content.clone());
            doc.dirty.mark_saved();
            doc.modified = fs::metadata(&doc.path)
                .and_then(|meta| meta.modified())
                .ok();
            doc.missing = false;
            if let Some(editor) = &doc.editor {
                editor.update(cx, |state, cx| {
                    state.set_value(content, window, cx);
                });
            }
        }
        self.persist_session(cx);
        self.sync_watchers();
        self.ensure_fallback(cx);
        // Clearing `missing` reveals the tab; rebuild whichever view it needs
        // (an Edit tab may have no editor attached while it was missing).
        self.show_active_view(index, window, cx);
        self.refresh_document_panels(cx);
        self.set_status(format!("Located {title}"), cx);
        window.refresh();
        cx.notify();
    }

    fn request_quit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.docs.iter().any(|doc| doc.is_dirty()) {
            self.pending_quit = true;
            cx.notify();
        } else {
            self.finish_quit(window);
        }
    }

    fn confirm_quit(&mut self, save: bool, window: &mut Window, cx: &mut Context<Self>) {
        if save {
            self.resume_quit(window, cx);
        } else {
            self.finish_quit(window);
        }
    }

    /// Saves everything that needs no dialog, then asks for a destination for
    /// each remaining untitled draft, one sheet at a time. Quits when clean.
    fn resume_quit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for index in 0..self.docs.len() {
            if !self.docs[index].untitled && self.docs[index].is_dirty() {
                self.save_at(index, cx);
            }
        }
        if let Some(index) = self
            .docs
            .iter()
            .position(|doc| doc.untitled && doc.is_dirty())
        {
            self.pending_quit = true;
            self.spawn_save_panel(index, SaveIntent::Quit, window, cx);
            cx.notify();
            return;
        }
        if self.docs.iter().any(|doc| doc.is_dirty()) {
            // A write failed or a Save As was cancelled: keep the prompt up.
            self.pending_quit = true;
            cx.notify();
            return;
        }
        self.finish_quit(window);
    }

    fn finish_quit(&mut self, window: &mut Window) {
        self.pending_quit = false;
        self.pending_close = None;
        self.flush_session();
        platform::set_unsaved(false);
        window.remove_window();
    }

    // MARK: - Actions

    fn action_open(&mut self, _: &OpenFile, window: &mut Window, cx: &mut Context<Self>) {
        let dialog = rfd::AsyncFileDialog::new()
            .add_filter("Markdown", &["md", "markdown", "mdown", "mkd"])
            .set_parent(window);
        cx.spawn_in(window, async move |this, cx| {
            let Some(files) = dialog.pick_files().await else {
                return;
            };
            let paths = files
                .into_iter()
                .map(|file| file.path().to_path_buf())
                .collect::<Vec<_>>();
            this.update_in(cx, |this, window, cx| this.open_paths(paths, window, cx))
                .ok();
        })
        .detach();
    }

    fn action_new(&mut self, _: &NewFile, window: &mut Window, cx: &mut Context<Self>) {
        self.new_document(window, cx);
    }

    fn action_open_recent(
        &mut self,
        action: &OpenRecent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if action.path.exists() {
            self.open_path(action.path.clone(), window, cx);
            return;
        }
        self.store
            .session
            .recent
            .retain(|entry| entry != &action.path);
        self.queue_session_save(cx);
        self.rebuild_menus(cx);
        self.set_status_error(format!("{} no longer exists", action.path.display()), cx);
        cx.notify();
    }

    fn action_clear_recent(&mut self, _: &OpenRecentClear, _: &mut Window, cx: &mut Context<Self>) {
        if self.store.session.recent.is_empty() {
            return;
        }
        self.store.session.recent.clear();
        self.queue_session_save(cx);
        self.rebuild_menus(cx);
        cx.notify();
    }

    fn action_show_about(&mut self, _: &ShowAbout, _: &mut Window, cx: &mut Context<Self>) {
        self.show_about = true;
        cx.notify();
    }

    fn action_show_documentation(
        &mut self,
        _: &ShowDocumentation,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.open_url(DOCUMENTATION_URL);
    }

    fn action_show_shortcuts(
        &mut self,
        _: &ShowKeyboardShortcuts,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.open_url(SHORTCUTS_URL);
    }

    fn action_report_issue(&mut self, _: &ReportIssue, _: &mut Window, cx: &mut Context<Self>) {
        cx.open_url(ISSUES_URL);
    }

    fn action_switcher(&mut self, _: &ShowSwitcher, window: &mut Window, cx: &mut Context<Self>) {
        if self.switcher_visible {
            self.close_switcher(window, cx);
        } else {
            self.open_switcher(window, cx);
        }
    }

    fn action_toggle(&mut self, _: &ToggleMode, window: &mut Window, cx: &mut Context<Self>) {
        self.toggle_mode(window, cx);
    }

    fn action_copy_preview_selection(
        &mut self,
        _: &CopyPreviewSelection,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(state) = self.active_doc().and_then(|doc| doc.preview_state.clone()) else {
            return;
        };
        let text = state.read(cx).selected_text().trim().to_string();
        if !text.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    fn action_select_all_preview(
        &mut self,
        _: &SelectAllPreview,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(state) = self.active_doc().and_then(|doc| doc.preview_state.clone()) else {
            return;
        };
        state.update(cx, |state, cx| state.select_all(cx));
    }

    fn action_save(&mut self, _: &SaveFile, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.active_doc().map(|doc| doc.id) else {
            return;
        };
        self.save_with_intent(id, SaveIntent::SaveOnly, window, cx);
    }

    fn action_save_as(&mut self, _: &SaveAs, window: &mut Window, cx: &mut Context<Self>) {
        if self.docs.is_empty() {
            return;
        }
        let index = self.active;
        self.spawn_save_panel(index, SaveIntent::SaveOnly, window, cx);
    }

    fn action_export_pdf(&mut self, _: &ExportPdf, window: &mut Window, cx: &mut Context<Self>) {
        if self.print_job_active {
            return;
        }
        let Some(doc) = self.active_doc() else {
            return;
        };
        let content = doc.content.clone();
        let title = doc.title.to_string();
        let Some(path) = rfd::FileDialog::new()
            .set_title("Export as PDF")
            .set_file_name(format!("{title}.pdf"))
            .add_filter("PDF", &["pdf"])
            .save_file()
        else {
            return;
        };
        let path = pdf_path(path);

        self.print_job_active = true;
        self.set_status("Preparing PDF…", cx);
        cx.notify();

        cx.spawn_in(window, async move |this, cx| {
            let html = cx
                .background_executor()
                .spawn(async move { crate::export::render_html(&content) })
                .await;
            let _ = this.update_in(cx, |this, _window, cx| {
                this.print_job_active = false;
                match crate::print::export_pdf(&html, &path) {
                    Ok(()) => {
                        let name = path
                            .file_name()
                            .map(|name| name.to_string_lossy().into_owned())
                            .unwrap_or_else(|| "PDF".to_string());
                        this.set_status(format!("Exported {name}"), cx);
                    }
                    Err(error) => this.set_status_error(format!("Export failed: {error}"), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn action_print(&mut self, _: &PrintDocument, window: &mut Window, cx: &mut Context<Self>) {
        if self.print_job_active {
            return;
        }
        let Some(doc) = self.active_doc() else {
            return;
        };
        let content = doc.content.clone();

        self.print_job_active = true;
        self.set_status("Preparing to print…", cx);
        cx.notify();

        cx.spawn_in(window, async move |this, cx| {
            let html = cx
                .background_executor()
                .spawn(async move { crate::export::render_html(&content) })
                .await;
            let _ = this.update_in(cx, |this, _window, cx| {
                this.print_job_active = false;
                match crate::print::print_document(&html) {
                    // The print panel is its own feedback, including when
                    // the user cancels it.
                    Ok(()) => this.status = None,
                    Err(error) => this.set_status_error(format!("Print failed: {error}"), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn action_close(&mut self, _: &CloseTab, window: &mut Window, cx: &mut Context<Self>) {
        if !self.docs.is_empty() {
            self.request_close(self.active, window, cx);
        }
    }

    fn action_next(&mut self, _: &NextTab, window: &mut Window, cx: &mut Context<Self>) {
        if self.docs.len() > 1 {
            self.activate((self.active + 1) % self.docs.len(), window, cx);
        }
    }

    fn action_prev(&mut self, _: &PreviousTab, window: &mut Window, cx: &mut Context<Self>) {
        if self.docs.len() > 1 {
            self.activate(
                (self.active + self.docs.len() - 1) % self.docs.len(),
                window,
                cx,
            );
        }
    }

    fn action_dismiss(&mut self, _: &Dismiss, window: &mut Window, cx: &mut Context<Self>) {
        if self.cancel_import(cx) {
            return;
        }
        if self.inline_folder_edit.is_some()
            && self
                .inline_input
                .read(cx)
                .focus_handle(cx)
                .contains_focused(window, cx)
        {
            self.cancel_inline_folder(window, cx);
        } else if self.show_about {
            self.show_about = false;
            self.focus_handle.focus(window, cx);
            cx.notify();
        } else if self.find_visible {
            self.close_find(window, cx);
        } else if self.outline_visible {
            self.close_outline(window, cx);
        } else if self.show_settings {
            self.show_settings = false;
            self.focus_handle.focus(window, cx);
            cx.notify();
        } else if self.switcher_visible {
            self.switcher_visible = false;
            self.focus_handle.focus(window, cx);
            cx.notify();
        } else if self.pending_close.is_some() {
            self.pending_close = None;
            cx.notify();
        } else if self.pending_start_fresh {
            self.pending_start_fresh = false;
            cx.notify();
        } else if self.pending_quit {
            self.pending_quit = false;
            cx.notify();
        }
    }

    fn action_input_escape(&mut self, _: &Escape, window: &mut Window, cx: &mut Context<Self>) {
        if self.inline_folder_edit.is_some()
            && self
                .inline_input
                .read(cx)
                .focus_handle(cx)
                .contains_focused(window, cx)
        {
            self.cancel_inline_folder(window, cx);
            cx.stop_propagation();
        } else {
            cx.propagate();
        }
    }

    fn action_toggle_theme(
        &mut self,
        _: &ToggleTheme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_theme(window, cx);
    }

    fn action_increase_font_size(
        &mut self,
        _: &IncreaseFontSize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.step_font_size(1.0, window, cx);
    }

    fn action_decrease_font_size(
        &mut self,
        _: &DecreaseFontSize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.step_font_size(-1.0, window, cx);
    }

    fn action_reset_font_size(
        &mut self,
        _: &ResetFontSize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_font_size(crate::store::FONT_SIZE_DEFAULT, window, cx);
        self.set_status("Reading size reset to 16 px", cx);
        cx.notify();
    }

    fn action_show_settings(&mut self, _: &ShowSettings, _: &mut Window, cx: &mut Context<Self>) {
        self.show_settings = true;
        cx.notify();
    }

    fn action_toggle_sidebar(&mut self, _: &ToggleSidebar, _: &mut Window, cx: &mut Context<Self>) {
        self.sidebar_visible = !self.sidebar_visible;
        cx.notify();
    }

    fn action_switch_tab(
        &mut self,
        action: &SwitchToTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.activate(action.index, window, cx);
    }

    fn action_close_others(
        &mut self,
        action: &CloseOtherTabs,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.docs.is_empty() {
            return;
        }
        let index = action.index.unwrap_or(self.active);
        let Some(keep_id) = self.docs.get(index).map(|doc| doc.id) else {
            return;
        };
        let keep = self.docs[index].path.clone();
        for index in (0..self.docs.len()).rev() {
            if self.docs[index].path != keep
                && !self.docs[index].pinned
                && !self.docs[index].is_dirty()
            {
                self.record_closed_tab(index);
                self.docs.remove(index);
            }
        }
        let active = self.index_of(keep_id).unwrap_or(0);
        self.active = active;
        self.persist_session(cx);
        self.sync_watchers();
        self.ensure_fallback(cx);
        platform::set_unsaved(self.docs.iter().any(|doc| doc.is_dirty()));
        // The kept tab may have been inactive, so its view was released.
        self.activate(active, window, cx);
        cx.notify();
    }

    fn action_close_tabs_right(
        &mut self,
        action: &CloseTabsToTheRight,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.docs.is_empty() {
            return;
        }
        let target = action.index.unwrap_or(self.active);
        if target >= self.docs.len() {
            return;
        }
        let active = self.active_path();
        for index in (target + 1..self.docs.len()).rev() {
            if !self.docs[index].pinned && !self.docs[index].is_dirty() {
                self.record_closed_tab(index);
                self.docs.remove(index);
            }
        }
        let next_active = active
            .and_then(|path| self.docs.iter().position(|doc| doc.path == path))
            .unwrap_or_else(|| target.min(self.docs.len().saturating_sub(1)));
        self.active = next_active;
        self.persist_session(cx);
        self.sync_watchers();
        self.ensure_fallback(cx);
        platform::set_unsaved(self.docs.iter().any(|doc| doc.is_dirty()));
        self.activate(next_active, window, cx);
        cx.notify();
    }

    fn action_toggle_pin(&mut self, action: &TogglePinTab, _: &mut Window, cx: &mut Context<Self>) {
        self.toggle_pin(action.index, cx);
    }

    fn action_reopen_closed_tab(
        &mut self,
        _: &ReopenClosedTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut skipped = false;
        while let Some(entry) = self.closed_tabs.pop() {
            let path = canonical_path(&entry.path);
            if !path.exists() {
                skipped = true;
                self.set_status_error(
                    format!("Could not reopen {}: file no longer exists", path.display()),
                    cx,
                );
                continue;
            }
            self.open_path(path.clone(), window, cx);
            let Some(index) = self.docs.iter().position(|doc| doc.path == path) else {
                return;
            };
            if self.docs[index].mode != entry.mode {
                self.set_mode(entry.mode, window, cx);
            }
            if let Some(scroll_y) = entry.scroll_y {
                self.docs[index]
                    .preview_scroll
                    .set_offset(point(px(0.), px(scroll_y)));
            }
            cx.notify();
            return;
        }
        if !skipped {
            self.set_status_error("No closed tabs to reopen", cx);
        }
        cx.notify();
    }

    fn action_reveal_tab(&mut self, action: &RevealTab, _: &mut Window, _: &mut Context<Self>) {
        if let Some(doc) = self.docs.get(action.index)
            && !doc.untitled
        {
            let _ = std::process::Command::new("open")
                .arg("-R")
                .arg(&doc.path)
                .spawn();
        }
    }

    fn action_reveal_path(&mut self, action: &RevealPath, _: &mut Window, _: &mut Context<Self>) {
        let _ = std::process::Command::new("open")
            .arg("-R")
            .arg(&action.path)
            .spawn();
    }

    fn action_remove_library_file(
        &mut self,
        action: &RemoveLibraryFile,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.store
            .library
            .files
            .retain(|file| file.path != action.path);
        let result = self.store.save_library();
        self.report_save(result, "library", cx);
        let previous_active = self.docs.get(self.active).map(|doc| doc.path.clone());
        for index in (0..self.docs.len()).rev() {
            if !self.docs[index].untitled
                && self.docs[index].path == action.path
                && !self.docs[index].is_dirty()
            {
                self.docs.remove(index);
            }
        }
        // Keep the previously active tab active unless it was the one removed.
        self.active = previous_active
            .and_then(|path| self.docs.iter().position(|doc| doc.path == path))
            .unwrap_or_else(|| self.active.min(self.docs.len().saturating_sub(1)));
        self.persist_session(cx);
        self.sync_watchers();
        self.ensure_fallback(cx);
        // Closing the active tab reveals one whose view may need rebuilding.
        self.activate(self.active, window, cx);
        cx.notify();
    }

    fn action_remove_from_folder(
        &mut self,
        action: &RemoveFromFolder,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.remove_from_folder(&action.path, action.folder_id, cx);
    }

    fn action_hide_app(&mut self, _: &HideApp, _: &mut Window, cx: &mut Context<Self>) {
        cx.hide();
    }

    fn action_hide_others(&mut self, _: &HideOthers, _: &mut Window, cx: &mut Context<Self>) {
        cx.hide_other_apps();
    }

    fn action_show_all(&mut self, _: &ShowAll, _: &mut Window, cx: &mut Context<Self>) {
        cx.unhide_other_apps();
    }

    fn action_minimize(&mut self, _: &MinimizeWindow, window: &mut Window, _: &mut Context<Self>) {
        window.minimize_window();
    }

    fn action_zoom(&mut self, _: &ZoomWindow, window: &mut Window, _: &mut Context<Self>) {
        window.zoom_window();
    }

    fn action_open_logs(&mut self, _: &OpenLogs, _: &mut Window, cx: &mut Context<Self>) {
        let dir = crate::logging::log_dir();
        if !dir.is_dir() {
            self.set_status_error(
                format!("Logs are not available yet ({})", dir.display()),
                cx,
            );
            cx.notify();
            return;
        }
        if let Err(error) = std::process::Command::new("open").arg(&dir).spawn() {
            self.set_status_error(format!("Could not open logs: {error}"), cx);
            cx.notify();
        }
    }

    /// Routes a standard editing action to the focused editor. The native menu
    /// selectors all dispatch to the action stored on the item, so without this
    /// bridge the Edit menu is a no-op.
    fn dispatch_editor_action(
        &mut self,
        action: Box<dyn Action>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.active_doc().and_then(|doc| doc.editor.clone()) else {
            return;
        };
        editor.read(cx).focus_handle(cx).focus(window, cx);
        window.dispatch_action(action, cx);
    }

    fn action_edit_undo(&mut self, _: &EditUndo, window: &mut Window, cx: &mut Context<Self>) {
        self.dispatch_editor_action(Box::new(InputUndo), window, cx);
    }

    fn action_edit_redo(&mut self, _: &EditRedo, window: &mut Window, cx: &mut Context<Self>) {
        self.dispatch_editor_action(Box::new(InputRedo), window, cx);
    }

    fn action_edit_cut(&mut self, _: &EditCut, window: &mut Window, cx: &mut Context<Self>) {
        self.dispatch_editor_action(Box::new(InputCut), window, cx);
    }

    fn action_edit_copy(&mut self, _: &EditCopy, window: &mut Window, cx: &mut Context<Self>) {
        self.dispatch_editor_action(Box::new(InputCopy), window, cx);
    }

    fn action_edit_paste(&mut self, _: &EditPaste, window: &mut Window, cx: &mut Context<Self>) {
        self.dispatch_editor_action(Box::new(InputPaste), window, cx);
    }

    fn action_edit_select_all(
        &mut self,
        _: &EditSelectAll,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dispatch_editor_action(Box::new(InputSelectAll), window, cx);
    }

    fn action_show_find(&mut self, _: &ShowFind, window: &mut Window, cx: &mut Context<Self>) {
        self.open_find(window, cx);
    }

    fn action_find_next(&mut self, _: &FindNext, _: &mut Window, cx: &mut Context<Self>) {
        self.step_find(true, cx);
    }

    fn action_find_previous(&mut self, _: &FindPrevious, _: &mut Window, cx: &mut Context<Self>) {
        self.step_find(false, cx);
    }

    fn action_show_outline(
        &mut self,
        _: &ShowOutline,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_outline(window, cx);
    }

    fn action_outline_next(&mut self, _: &OutlineNext, _: &mut Window, cx: &mut Context<Self>) {
        self.outline_next(cx);
    }

    fn action_outline_previous(
        &mut self,
        _: &OutlinePrevious,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.outline_previous(cx);
    }

    fn action_outline_activate(
        &mut self,
        _: &OutlineActivate,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.outline_activate(window, cx);
    }
    fn action_next_result(&mut self, _: &NextResult, _: &mut Window, cx: &mut Context<Self>) {
        if self.switcher_visible {
            let count = self.switcher_items(cx).len();
            if count > 0 {
                self.switcher_selected = (self.switcher_selected + 1).min(count - 1);
                self.switcher_scroll.scroll_to_item(self.switcher_selected);
                cx.notify();
            }
        }
    }

    fn action_prev_result(&mut self, _: &PrevResult, _: &mut Window, cx: &mut Context<Self>) {
        if self.switcher_visible {
            self.switcher_selected = self.switcher_selected.saturating_sub(1);
            self.switcher_scroll.scroll_to_item(self.switcher_selected);
            cx.notify();
        }
    }

    fn action_quit(&mut self, _: &QuitApp, window: &mut Window, cx: &mut Context<Self>) {
        self.request_quit(window, cx);
    }

    fn set_sidebar_width(&mut self, width: f32, window: &Window, cx: &mut Context<Self>) {
        let window_width: f32 = window.bounds().size.width.into();
        let width = width.clamp(SIDEBAR_MIN_WIDTH, sidebar_max_width(window_width));
        if (self.sidebar_width - width).abs() > f32::EPSILON {
            self.sidebar_width = width;
            cx.notify();
        }
    }

    fn persist_sidebar_width(&mut self, cx: &mut Context<Self>) {
        if (self.store.settings.sidebar_width - self.sidebar_width).abs() > 0.01 {
            self.store.settings.sidebar_width = self.sidebar_width;
            self.persist_settings(cx);
        }
    }

    fn reset_sidebar_width(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.set_sidebar_width(SIDEBAR_DEFAULT_WIDTH, window, cx);
        self.persist_sidebar_width(cx);
    }
}

fn icon_button(
    app: &App,
    id: impl Into<ElementId>,
    icon: IconName,
    tooltip: &'static str,
    glyph_size: f32,
    box_size: f32,
    colors: (Hsla, Hsla),
) -> Button {
    let (rest, hover) = colors;
    let colors = ButtonCustomVariant::new(app)
        .color(hsla(0., 0., 0., 0.))
        .foreground(rest)
        .hover_foreground(hover)
        .hover(app.theme().colors.list_hover)
        .active(app.theme().colors.list_active);
    Button::new(id)
        .with_variant(ButtonVariant::Custom(colors))
        // Button sizes its icon at 75% of the button size; undo that scaling
        // so a 26px button carries a 15px glyph instead of a 20px one.
        .with_size(px(glyph_size / 0.75))
        .size(px(box_size))
        .rounded(px(if box_size >= 26. { 6. } else { 4. }))
        .tooltip(tooltip)
        .accessibility_label(tooltip)
        .icon(Icon::new(icon))
}

/// Resolves a Save As destination. The parent directory is canonicalized (it
/// exists) so a symlinked folder cannot bypass the duplicate-tab check, while
/// the file name is left alone because the file may not exist yet.
fn save_target(path: &Path) -> PathBuf {
    match (path.parent(), path.file_name()) {
        (Some(parent), Some(name)) if !parent.as_os_str().is_empty() => {
            canonical_path(parent).join(name)
        }
        _ => path.to_path_buf(),
    }
}

/// Enter and Space activate a focused custom control, matching a native button.
fn is_activation_key(event: &KeyDownEvent) -> bool {
    matches!(event.keystroke.key.as_str(), "enter" | "space")
}

/// Inset focus ring for elements whose border is already used by the design
/// (tabs), so focus does not shift layout or repaint the right-hand divider.
fn focus_ring_shadow(color: Hsla) -> Vec<BoxShadow> {
    vec![
        BoxShadow::new(px(0.), px(0.), color)
            .spread_radius(px(1.))
            .inset(),
    ]
}

/// Accessible tab name: the visible disambiguated title plus its dirty state.
fn tab_accessibility_label(label: &str, dirty: bool) -> String {
    if dirty {
        format!("{label}, unsaved")
    } else {
        label.to_string()
    }
}
fn active_after_removal(active: usize, removed: usize, remaining: usize) -> usize {
    if remaining == 0 {
        0
    } else if removed < active {
        active - 1
    } else {
        active.min(remaining - 1)
    }
}

fn plural<'a>(count: usize, singular: &'a str, plural: &'a str) -> &'a str {
    if count == 1 { singular } else { plural }
}

fn skipped_drop_message(count: usize) -> String {
    format!(
        "Skipped {} non-Markdown {}",
        count,
        plural(count, "file", "files")
    )
}

/// Picks the smallest free `Untitled N` name among open draft tabs.
fn next_untitled_number(docs: &[Document]) -> usize {
    free_untitled_number(
        docs.iter()
            .filter(|doc| doc.untitled)
            .map(|doc| doc.title.as_ref()),
    )
}

fn free_untitled_number<'a>(titles: impl Iterator<Item = &'a str>) -> usize {
    let used: HashSet<&str> = titles.collect();
    let mut number = 1;
    loop {
        let title = format!("Untitled {number}");
        if !used.contains(title.as_str()) {
            return number;
        }
        number += 1;
    }
}
fn remove_folder_draft(
    library: &mut Library,
    edit: &InlineFolderEdit,
    expanded: &mut HashSet<u64>,
) {
    library.delete_folder(edit.folder_id);
    expanded.remove(&edit.folder_id);
    if let Some(parent) = edit.parent {
        if edit.parent_was_expanded {
            expanded.insert(parent);
        } else {
            expanded.remove(&parent);
        }
    }
}

fn cancel_folder_draft(
    library: &mut Library,
    edit: &InlineFolderEdit,
    expanded: &mut HashSet<u64>,
) {
    if edit.new_folder {
        remove_folder_draft(library, edit, expanded);
    } else if let Some(folder) = library
        .folders
        .iter_mut()
        .find(|folder| folder.id == edit.folder_id)
    {
        folder.name = edit.original_name.clone();
    }
}

/// Applies a committed inline name. Returns `true` when the library changed and
/// should be written to disk. Empty names cancel a new draft or restore the
/// original name of an existing folder.
fn commit_folder_draft(
    library: &mut Library,
    edit: &InlineFolderEdit,
    name: &str,
    expanded: &mut HashSet<u64>,
) -> bool {
    let name = name.trim();
    if name.is_empty() {
        cancel_folder_draft(library, edit, expanded);
        return false;
    }
    library.rename_folder(edit.folder_id, name);
    if edit.new_folder {
        expanded.insert(edit.folder_id);
    }
    true
}

/// What the disk says about an open document right now.
#[derive(Clone, Copy, Debug)]
struct DiskObservation<'a> {
    exists: bool,
    /// `None` when the caller skipped the read (nothing looked changed) or the
    /// read failed.
    content: Option<&'a str>,
    /// Whether the modification time differs from the one the tab last saw.
    modified_changed: bool,
}

/// What the app should do about an open document after inspecting its file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DiskChange {
    /// Nothing to do.
    Unchanged,
    /// The file is gone.
    Missing,
    /// The tab is clean, so it can adopt the new contents.
    Reload,
    /// The tab has unsaved edits or is in Edit mode: flag it, never overwrite.
    External,
}

/// Decides what an open tab does about an on-disk change.
///
/// Unsaved local edits and Edit mode are always preserved: an external change
/// only raises the banner. A dirty tab is never reloaded, even when its saved
/// copy would otherwise be replaced.
fn classify_disk_change(
    missing: bool,
    dirty: bool,
    edit_mode: bool,
    current: &str,
    observed: DiskObservation<'_>,
) -> DiskChange {
    if !observed.exists {
        return if missing {
            DiskChange::Unchanged
        } else {
            DiskChange::Missing
        };
    }
    if !missing && !observed.modified_changed {
        return DiskChange::Unchanged;
    }
    let Some(content) = observed.content else {
        // Present but unreadable; keep the old state and retry later.
        return DiskChange::Unchanged;
    };
    if content == current {
        return DiskChange::Unchanged;
    }
    if dirty || edit_mode {
        DiskChange::External
    } else {
        DiskChange::Reload
    }
}

/// Whether the library on disk differs from the one in memory. The app's own
/// saves serialize identically, so their watcher events are ignored.
fn library_changed(library: &Library, on_disk: &[u8]) -> bool {
    match serde_json::to_vec_pretty(library) {
        Ok(current) => current != on_disk,
        Err(_) => false,
    }
}

/// Make sure a user-typed destination ends in `.pdf` without clobbering a
/// multi-part name such as `notes.v2`.
fn pdf_path(mut path: PathBuf) -> PathBuf {
    if path
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("pdf"))
    {
        return path;
    }
    let file_name = path
        .file_name()
        .map(|name| format!("{}.pdf", name.to_string_lossy()))
        .unwrap_or_else(|| "document.pdf".to_string());
    path.set_file_name(file_name);
    path
}
fn tint_index(key: &str) -> usize {
    key.bytes().fold(0usize, |acc, byte| {
        acc.wrapping_mul(31).wrapping_add(byte as usize)
    }) % 4
}

fn file_tint(path: &Path, extra: &ExtraColors) -> Hsla {
    extra.file_tints[tint_index(&path.to_string_lossy())]
}

fn display_path(path: &Path) -> String {
    let value = path.to_string_lossy();
    if let Some(home) = std::env::var_os("HOME") {
        let home = PathBuf::from(home);
        if let Ok(rest) = path.strip_prefix(&home) {
            return format!("~/{}", rest.display());
        }
    }
    value.into_owned()
}

impl Render for Shelfmark {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        platform::set_unsaved(self.docs.iter().any(|doc| doc.is_dirty()));
        if self.sidebar_resizing && !cx.has_active_drag() {
            self.sidebar_resizing = false;
            self.persist_sidebar_width(cx);
        }
        if !cx.has_active_drag()
            && (self.dragging_folder.is_some()
                || self.folder_drop_hover.is_some()
                || self.root_drop_hover)
        {
            self.dragging_folder = None;
            self.folder_drop_hover = None;
            self.root_drop_hover = false;
        }
        let theme = cx.theme().colors;
        let has_document = !self.docs.is_empty();
        let can_switch_tabs = self.docs.len() > 1;
        let has_editor = self.active_doc().is_some_and(|doc| doc.editor.is_some());
        let drag_state =
            window.use_state(cx, |_, _| header::HeaderDragState { should_move: false });

        let mut workspace = div().flex().flex_1().min_h_0();
        if self.sidebar_visible {
            workspace = workspace.child(self.render_sidebar(window, cx));
        }
        let workspace = workspace.child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(self.render_external_banner(cx))
                .child(
                    div()
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .child(self.render_content(cx))
                        .when(self.find_visible && self.active_doc().is_some(), |this| {
                            this.child(self.render_find_bar(cx))
                        })
                        .when(self.outline_visible, |this| {
                            this.child(self.render_outline_panel(cx))
                        }),
                ),
        );

        div()
            .id("shelfmark")
            .flex()
            .flex_col()
            .size_full()
            .bg(theme.background)
            .text_color(theme.foreground)
            .track_focus(&self.focus_handle)
            .child(self.render_header(&drag_state, window, cx))
            .child(self.render_recovery_banner(cx))
            .child(workspace)
            .child(self.render_status(cx))
            .when(self.switcher_visible, |this| {
                this.child(self.render_switcher(cx))
            })
            .when(self.renaming_folder.is_some(), |this| {
                this.child(self.render_rename_dialog(cx))
            })
            .when(self.pending_delete_folder.is_some(), |this| {
                this.child(self.render_delete_folder_dialog(cx))
            })
            .when(self.pending_start_fresh, |this| {
                this.child(self.render_start_fresh_dialog(cx))
            })
            .when(self.show_settings, |this| {
                this.child(self.render_settings_dialog(cx))
            })
            .when(self.show_about, |this| {
                this.child(self.render_about_dialog(cx))
            })
            .when(self.pending_quit, |this| {
                this.child(self.render_quit_dialog(cx))
            })
            .when(self.pending_close.is_some(), |this| {
                this.child(self.render_close_dialog(cx))
            })
            .on_action(cx.listener(Self::action_open))
            .on_action(cx.listener(Self::action_add_folder))
            .on_action(cx.listener(Self::action_new))
            .on_action(cx.listener(Self::action_open_recent))
            .on_action(cx.listener(Self::action_clear_recent))
            .on_action(cx.listener(Self::action_show_about))
            .on_action(cx.listener(Self::action_show_documentation))
            .on_action(cx.listener(Self::action_show_shortcuts))
            .on_action(cx.listener(Self::action_report_issue))
            .on_action(cx.listener(Self::action_switcher))
            .on_action(cx.listener(Self::action_copy_preview_selection))
            .on_action(cx.listener(Self::action_select_all_preview))
            .on_action(cx.listener(Self::action_dismiss))
            .on_action(cx.listener(Self::action_input_escape))
            .on_action(cx.listener(Self::action_toggle_theme))
            .on_action(cx.listener(Self::action_increase_font_size))
            .on_action(cx.listener(Self::action_decrease_font_size))
            .on_action(cx.listener(Self::action_reset_font_size))
            .on_action(cx.listener(Self::action_show_settings))
            .on_action(cx.listener(Self::action_toggle_sidebar))
            .on_action(cx.listener(Self::action_switch_tab))
            .on_action(cx.listener(Self::action_close_others))
            .on_action(cx.listener(Self::action_close_tabs_right))
            .on_action(cx.listener(Self::action_toggle_pin))
            .on_action(cx.listener(Self::action_reopen_closed_tab))
            .on_action(cx.listener(Self::action_reveal_tab))
            .on_action(cx.listener(Self::action_reveal_path))
            .on_action(cx.listener(Self::action_remove_library_file))
            .on_action(cx.listener(Self::action_remove_from_folder))
            .on_action(cx.listener(Self::action_hide_app))
            .on_action(cx.listener(Self::action_hide_others))
            .on_action(cx.listener(Self::action_show_all))
            .on_action(cx.listener(Self::action_minimize))
            .on_action(cx.listener(Self::action_zoom))
            .on_action(cx.listener(Self::action_open_logs))
            .on_action(cx.listener(Self::action_show_find))
            .on_action(cx.listener(Self::action_find_next))
            .on_action(cx.listener(Self::action_find_previous))
            .on_action(cx.listener(Self::action_show_outline))
            .on_action(cx.listener(Self::action_outline_next))
            .on_action(cx.listener(Self::action_outline_previous))
            .on_action(cx.listener(Self::action_outline_activate))
            .on_action(cx.listener(Self::action_next_result))
            .on_action(cx.listener(Self::action_prev_result))
            .on_action(cx.listener(Self::action_quit))
            // Menu items are enabled by whether their action is registered on
            // the dispatch path, so document and editor actions only exist
            // while they have something to act on.
            .when(has_document, |this| {
                this.on_action(cx.listener(Self::action_save))
                    .on_action(cx.listener(Self::action_save_as))
                    .on_action(cx.listener(Self::action_export_pdf))
                    .on_action(cx.listener(Self::action_print))
                    .on_action(cx.listener(Self::action_close))
                    .on_action(cx.listener(Self::action_toggle))
            })
            .when(can_switch_tabs, |this| {
                this.on_action(cx.listener(Self::action_next))
                    .on_action(cx.listener(Self::action_prev))
            })
            .when(has_editor, |this| {
                this.on_action(cx.listener(Self::action_edit_undo))
                    .on_action(cx.listener(Self::action_edit_redo))
                    .on_action(cx.listener(Self::action_edit_cut))
                    .on_action(cx.listener(Self::action_edit_copy))
                    .on_action(cx.listener(Self::action_edit_paste))
                    .on_action(cx.listener(Self::action_edit_select_all))
            })
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                this.handle_drop(paths.paths().to_vec(), None, window, cx);
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::{
        DirtyMarker, DiskChange, DiskObservation, InlineFolderEdit, MAX_PREVIEW_BYTES,
        active_after_removal, cancel_folder_draft, classify_disk_change, commit_folder_draft,
        content::preview_markdown, content_hash, file_needs_plain_text, free_untitled_number,
        library_changed, load_document, skipped_drop_message, tab_accessibility_label,
    };
    use crate::links::is_markdown;
    use crate::store::Library;
    use crate::switcher::disambiguated_name;
    use std::collections::HashSet;
    use std::fs;
    use std::path::Path;

    fn new_folder_draft(library: &mut Library, parent: Option<u64>) -> InlineFolderEdit {
        let folder_id = library.create_folder(parent);
        let original_name = library
            .folders
            .iter()
            .find(|folder| folder.id == folder_id)
            .map(|folder| folder.name.clone())
            .unwrap();
        InlineFolderEdit {
            folder_id,
            original_name,
            new_folder: true,
            parent,
            parent_was_expanded: false,
        }
    }

    #[test]
    fn untitled_numbers_reuse_the_smallest_free_slot() {
        assert_eq!(free_untitled_number(std::iter::empty()), 1);
        assert_eq!(
            free_untitled_number(["Untitled 1", "Untitled 3"].into_iter()),
            2
        );
        assert_eq!(
            free_untitled_number(["Untitled 2", "Untitled 1"].into_iter()),
            3
        );
    }

    #[test]
    fn committing_inline_folder_trims_and_disambiguates_the_name() {
        let mut library = Library::default();
        let parent = library.create_folder(None);
        library.rename_folder(parent, "Notes");
        let edit = new_folder_draft(&mut library, Some(parent));
        let mut expanded = HashSet::from([parent, edit.folder_id]);

        assert!(commit_folder_draft(
            &mut library,
            &edit,
            "  Notes  ",
            &mut expanded
        ));

        let folder = library
            .folders
            .iter()
            .find(|folder| folder.id == edit.folder_id)
            .unwrap();
        assert_eq!(folder.name, "Notes 2");
        assert!(expanded.contains(&edit.folder_id));
    }

    #[test]
    fn cancelling_inline_folder_removes_a_new_draft() {
        let mut library = Library::default();
        let parent = library.create_folder(None);
        let edit = new_folder_draft(&mut library, Some(parent));
        let mut expanded = HashSet::from([parent, edit.folder_id]);

        cancel_folder_draft(&mut library, &edit, &mut expanded);

        assert!(
            library
                .folders
                .iter()
                .all(|folder| folder.id != edit.folder_id)
        );
        assert!(!expanded.contains(&parent));
        assert!(!expanded.contains(&edit.folder_id));
    }

    #[test]
    fn empty_commit_removes_a_new_draft_instead_of_persisting_it() {
        let mut library = Library::default();
        let edit = new_folder_draft(&mut library, None);
        let mut expanded = HashSet::from([edit.folder_id]);

        assert!(!commit_folder_draft(
            &mut library,
            &edit,
            "   ",
            &mut expanded
        ));

        assert!(library.folders.is_empty());
        assert!(expanded.is_empty());
    }

    #[test]
    fn cancelling_inline_rename_restores_an_existing_folder_name() {
        let mut library = Library::default();
        let folder_id = library.create_folder(None);
        let edit = InlineFolderEdit {
            folder_id,
            original_name: "Folder 1".to_string(),
            new_folder: false,
            parent: None,
            parent_was_expanded: false,
        };
        library.rename_folder(folder_id, "Temporary");

        cancel_folder_draft(&mut library, &edit, &mut HashSet::new());

        assert_eq!(library.folders[0].name, "Folder 1");
    }

    #[test]
    fn active_index_adjusts_after_tab_removal() {
        assert_eq!(active_after_removal(2, 0, 2), 1);
        assert_eq!(active_after_removal(2, 2, 2), 1);
        assert_eq!(active_after_removal(0, 0, 2), 0);
        assert_eq!(active_after_removal(1, 0, 1), 0);
        assert_eq!(active_after_removal(0, 0, 0), 0);
    }

    #[test]
    fn duplicate_stems_show_parent_context() {
        let path = Path::new("/repos/api/README.md");
        assert_eq!(disambiguated_name(path, "README", false), "README");
        assert_eq!(disambiguated_name(path, "README", true), "api/README");
        assert_eq!(
            disambiguated_name(Path::new("/README.md"), "README", true),
            "README"
        );
    }

    #[test]
    fn tab_labels_report_dirty_state_and_duplicate_context() {
        assert_eq!(tab_accessibility_label("Notes", false), "Notes");
        assert_eq!(tab_accessibility_label("Notes", true), "Notes, unsaved");
        assert_eq!(
            tab_accessibility_label(
                &disambiguated_name(Path::new("/repos/api/README.md"), "README", true),
                false
            ),
            "api/README"
        );
    }

    #[test]
    fn markdown_extensions_are_recognized() {
        for name in ["a.md", "a.markdown", "a.mdown", "a.mkd", "a.MD"] {
            assert!(is_markdown(Path::new(name)), "{name}");
        }
        assert!(!is_markdown(Path::new("a.txt")));
        assert!(!is_markdown(Path::new("a.png")));
    }

    fn observed<'a>(content: Option<&'a str>) -> DiskObservation<'a> {
        DiskObservation {
            exists: true,
            content,
            modified_changed: true,
        }
    }

    #[test]
    fn skipped_drop_message_is_pluralized() {
        assert_eq!(skipped_drop_message(1), "Skipped 1 non-Markdown file");
        assert_eq!(skipped_drop_message(3), "Skipped 3 non-Markdown files");
    }

    #[test]
    fn content_hash_is_deterministic_and_byte_sensitive() {
        assert_eq!(content_hash(""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(content_hash("note"), content_hash("note"));
        assert_ne!(content_hash("note"), content_hash("Note"));
        assert_ne!(content_hash("note"), content_hash("note "));
        assert_ne!(content_hash("a"), content_hash("b"));
    }

    #[test]
    fn dirty_marker_tracks_edit_revert_save_and_reload() {
        let mut marker = DirtyMarker::new("alpha");
        assert!(!marker.is_dirty());

        marker.update("alpha beta");
        assert!(marker.is_dirty());

        // Undo back to the text on disk clears the flag without a save.
        marker.update("alpha");
        assert!(!marker.is_dirty());

        marker.update("alpha beta");
        marker.mark_saved();
        assert!(!marker.is_dirty());

        // An external reload replaces the canonical text and the saved hash.
        marker.update("gamma");
        assert!(marker.is_dirty());
        marker.mark_saved();
        assert!(!marker.is_dirty());
    }

    #[test]
    fn oversized_files_need_plain_text() {
        assert!(!file_needs_plain_text(0));
        assert!(!file_needs_plain_text(MAX_PREVIEW_BYTES));
        assert!(file_needs_plain_text(MAX_PREVIEW_BYTES + 1));
    }

    #[test]
    fn load_document_reads_text_and_reports_errors() {
        let dir = std::env::temp_dir().join(format!("shelfmark-load-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("note.md");
        fs::write(&path, "# hello").unwrap();

        let loaded = load_document(&path).unwrap();
        assert_eq!(loaded.content, "# hello");
        assert_eq!(loaded.hash, content_hash("# hello"));
        assert!(!loaded.oversized);
        assert!(loaded.modified.is_some());

        assert!(load_document(&dir.join("missing.md")).is_err());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_untouched_file_is_unchanged() {
        let observation = DiskObservation {
            exists: true,
            content: None,
            modified_changed: false,
        };
        assert_eq!(
            classify_disk_change(false, false, false, "same", observation),
            DiskChange::Unchanged
        );
    }

    #[test]
    fn a_missing_file_is_reported_once() {
        let gone = DiskObservation {
            exists: false,
            content: None,
            modified_changed: true,
        };
        assert_eq!(
            classify_disk_change(false, false, false, "", gone),
            DiskChange::Missing
        );
        assert_eq!(
            classify_disk_change(true, false, false, "", gone),
            DiskChange::Unchanged
        );
    }

    #[test]
    fn a_clean_tab_reloads_external_edits() {
        assert_eq!(
            classify_disk_change(false, false, false, "old", observed(Some("new"))),
            DiskChange::Reload
        );
    }

    #[test]
    fn a_dirty_tab_never_reloads_external_edits() {
        assert_eq!(
            classify_disk_change(false, true, false, "local", observed(Some("new"))),
            DiskChange::External
        );
    }

    #[test]
    fn an_edit_mode_tab_never_reloads_external_edits() {
        assert_eq!(
            classify_disk_change(false, false, true, "local", observed(Some("new"))),
            DiskChange::External
        );
    }

    #[test]
    fn identical_bytes_are_unchanged_even_after_a_save() {
        assert_eq!(
            classify_disk_change(false, true, false, "same", observed(Some("same"))),
            DiskChange::Unchanged
        );
    }

    #[test]
    fn a_recreated_file_reloads_or_keeps_identical_bytes() {
        assert_eq!(
            classify_disk_change(true, false, false, "gone", observed(Some("back"))),
            DiskChange::Reload
        );
        assert_eq!(
            classify_disk_change(true, false, false, "same", observed(Some("same"))),
            DiskChange::Unchanged
        );
    }

    #[test]
    fn an_unreadable_file_keeps_the_current_state() {
        assert_eq!(
            classify_disk_change(false, false, false, "old", observed(None)),
            DiskChange::Unchanged
        );
    }

    #[test]
    fn own_library_writes_are_not_treated_as_external_changes() {
        let mut library = Library::default();
        library.create_folder(None);
        let written = serde_json::to_vec_pretty(&library).unwrap();
        assert!(!library_changed(&library, &written));
        assert!(library_changed(&library, br#"{"next_id":9}"#));
    }

    #[test]
    fn preview_is_verbatim() {
        for source in [
            "see note)3\n",
            "x)12\n",
            ")3\n",
            "```text\n)3\n```\n",
            "`code)2`\n",
            "Literal )3 marker",
        ] {
            assert_eq!(preview_markdown(source), source);
        }
    }
}
