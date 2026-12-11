use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use gpui_kit::base::input::Escape;
use gpui_kit::base::text::TextViewState;
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariant, ButtonVariants};
use gpui_kit::component::input::{EditorState, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme, Icon, IconName, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

mod content;
mod header;
mod overlays;
mod settings;
mod sidebar;
mod status;

use crate::platform;
use crate::store::{
    Library, SIDEBAR_DEFAULT_WIDTH, SIDEBAR_MIN_WIDTH, Store, ThemePreference, ViewMode,
    WindowRect, canonical_path, sidebar_max_width,
};
use crate::theme::ExtraColors;

#[derive(Action, Clone, PartialEq)]
#[action(namespace = shelfmark, no_json)]
pub struct SwitchToTab {
    pub index: usize,
}

#[derive(Action, Clone, PartialEq)]
#[action(namespace = shelfmark, no_json)]
pub struct CloseOtherTabs {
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

actions!(
    shelfmark,
    [
        OpenFile,
        ShowSwitcher,
        ToggleMode,
        SaveFile,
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
        MenuEdit,
        NextResult,
        PrevResult,
        CopyPreviewSelection,
        SelectAllPreview,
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
    path: PathBuf,
    title: SharedString,
    /// The one canonical copy of the document text.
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

struct InlineFolderEdit {
    folder_id: u64,
    original_name: String,
    new_folder: bool,
    parent: Option<u64>,
    parent_was_expanded: bool,
}

pub struct Shelfmark {
    store: Store,
    docs: Vec<Document>,
    active: usize,
    focus_handle: FocusHandle,
    dark_mode: bool,
    font_size: f32,
    sidebar_visible: bool,
    sidebar_width: f32,
    sidebar_resizing: bool,
    sidebar_drag_offset: f32,
    sidebar_scroll: ScrollHandle,
    show_settings: bool,
    expanded_folders: HashSet<u64>,
    hovered_folder: Option<u64>,
    hovered_file: Option<PathBuf>,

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

    status: Option<SharedString>,
    status_since: Option<Instant>,
    status_is_error: bool,
    pending_close: Option<PathBuf>,
    pending_quit: bool,

    session_dirty: bool,
    session_save_due: Option<Instant>,

    next_load_id: u64,
    live_reload_task: Task<()>,
}

/// Delay before a queued session write runs. Keeping it off the tab-switch
/// path means the write lands once the UI has settled.
const SESSION_SAVE_DELAY: Duration = Duration::from_millis(350);

impl Shelfmark {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        crate::logo::init(cx);
        let store = Store::load();
        let font_size = store.settings.font_size.clamp(13.0, 20.0);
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
        let expanded_folders = store
            .library
            .folders
            .iter()
            .map(|folder| folder.id)
            .collect();

        let mut app = Self {
            store,
            docs: Vec::new(),
            active: 0,
            focus_handle,
            dark_mode,
            font_size,
            sidebar_visible: true,
            sidebar_width,
            sidebar_resizing: false,
            sidebar_drag_offset: 0.0,
            sidebar_scroll: ScrollHandle::new(),
            show_settings: std::env::var_os("SHELFMARK_SCREENSHOT_SETTINGS").is_some(),
            expanded_folders,
            hovered_folder: None,
            hovered_file: None,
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
            status: None,
            status_since: None,
            status_is_error: false,
            pending_close: None,
            pending_quit: false,
            session_dirty: false,
            session_save_due: None,
            next_load_id: 0,
            live_reload_task: Task::ready(()),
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

        cx.defer_in(window, |this, window, cx| {
            this.focus_handle.focus(window, cx);
        });

        app.live_reload_task = cx.spawn_in(window, async move |this, cx| {
            let mut ticks: u64 = 0;
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(50))
                    .await;
                let check_disk = ticks.is_multiple_of(10);
                ticks = ticks.wrapping_add(1);
                if this
                    .update_in(cx, |this, window, cx| {
                        this.flush_session_if_due();
                        this.poll_sources(window, cx);
                        if check_disk {
                            this.poll_disk_changes(window, cx);
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        });

        app
    }

    fn set_status(&mut self, status: impl Into<SharedString>) {
        self.status = Some(status.into());
        self.status_since = Some(Instant::now());
        self.status_is_error = false;
    }

    fn set_status_error(&mut self, status: impl Into<SharedString>) {
        self.status = Some(status.into());
        self.status_since = Some(Instant::now());
        self.status_is_error = true;
    }

    // MARK: - Session & documents

    fn restore_session(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut restored = Vec::new();
        for (index, path) in self.store.session.files.clone().into_iter().enumerate() {
            let path = canonical_path(&path);
            let mode = self
                .store
                .session
                .modes
                .get(index)
                .copied()
                .unwrap_or_default();
            let title = path
                .file_stem()
                .map(|name| name.to_string_lossy().to_string())
                .unwrap_or_else(|| "Untitled".into());
            restored.push(Document {
                path,
                title: title.into(),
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
            });
        }

        self.docs = restored;
        self.active = self
            .store
            .session
            .active
            .min(self.docs.len().saturating_sub(1));
        self.persist_session();

        for index in 0..self.docs.len() {
            self.start_load(index, window, cx);
        }

        cx.notify();
    }

    fn persist_session(&mut self) {
        self.store.session.files = self.docs.iter().map(|doc| doc.path.clone()).collect();
        self.store.session.modes = self.docs.iter().map(|doc| doc.mode).collect();
        self.store.session.active = self.active;
        self.queue_session_save();
    }

    fn queue_session_save(&mut self) {
        self.session_dirty = true;
        self.session_save_due = Some(Instant::now() + SESSION_SAVE_DELAY);
    }

    pub(crate) fn flush_session(&mut self) {
        if !self.session_dirty {
            return;
        }
        self.store.save_session();
        self.session_dirty = false;
        self.session_save_due = None;
    }

    fn flush_session_if_due(&mut self) {
        if self.session_dirty
            && self
                .session_save_due
                .is_some_and(|due| Instant::now() >= due)
        {
            self.flush_session();
        }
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
                self.set_status_error(error);
                let active = active_after_removal(self.active, index, self.docs.len());
                self.active = active;
                self.persist_session();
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
            self.store.save_library();
        }
        self.persist_session();

        if index == self.active {
            if oversized {
                self.set_status(format!(
                    "{title} is larger than 10 MB — opened in Edit mode; preview disabled"
                ));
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
                .spawn(async move { content::preview_markdown_with_citations(&content) })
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
        cx.observe(&state, |_, _, cx| cx.notify()).detach();
        let doc = &mut self.docs[index];
        doc.preview_state = Some(state);
        doc.preview_state_revision = revision;
        doc.preview_pending = false;
        doc.preview_task = None;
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
        self.persist_session();
        cx.notify();
    }

    fn open_path(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let path = canonical_path(&path);
        if let Some(index) = self.docs.iter().position(|doc| doc.path == path) {
            self.activate(index, window, cx);
            return;
        }

        let title = path
            .file_stem()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| "Untitled".into());

        self.docs.push(Document {
            path,
            title: title.into(),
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
        });
        let index = self.docs.len() - 1;
        // Switching to the placeholder releases the previous tab's parsed
        // preview, just like any other tab switch.
        self.activate(index, window, cx);
        self.start_load(index, window, cx);
        self.persist_session();
        self.status = None;
        cx.notify();
    }

    fn close_tab_at(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index >= self.docs.len() {
            return;
        }
        self.docs.remove(index);
        self.active = active_after_removal(self.active, index, self.docs.len());
        self.persist_session();
        platform::set_unsaved(self.docs.iter().any(|doc| doc.is_dirty()));
        // Closing may reveal a tab whose preview/editor was released while it
        // was inactive, so rebuild whatever the new active tab needs.
        self.activate(self.active, window, cx);
        cx.notify();
    }

    fn request_close(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc) = self.docs.get(index) else {
            return;
        };
        if doc.is_dirty() {
            self.pending_close = Some(doc.path.clone());
            cx.notify();
        } else {
            self.close_tab_at(index, window, cx);
        }
    }

    fn close_pending(&mut self, save: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.pending_close.take() else {
            return;
        };
        let Some(index) = self.docs.iter().position(|doc| doc.path == path) else {
            return;
        };
        if save && !self.save_at(index, cx) {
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
            self.persist_session();
        }
        self.release_inactive_previews(index);
        self.show_active_view(index, window, cx);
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
                    platform::set_unsaved(this.docs.iter().any(|doc| doc.is_dirty()));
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
            self.set_status("Preview is disabled for files larger than 10 MB");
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
        self.persist_session();
        cx.notify();
    }

    fn save_active(&mut self, cx: &mut Context<Self>) {
        self.save_at(self.active, cx);
    }

    fn save_at(&mut self, index: usize, cx: &mut Context<Self>) -> bool {
        let Some(doc) = self.docs.get_mut(index) else {
            return false;
        };
        // Never write a placeholder before its file has been read.
        if doc.loading {
            let title = doc.title.clone();
            self.set_status(format!("{title} is still loading — nothing to save yet"));
            cx.notify();
            return true;
        }
        let title = doc.title.clone();
        if let Some(editor) = &doc.editor {
            doc.content = editor.read(cx).value().to_string();
        }
        doc.dirty.update(&doc.content);
        let path = doc.path.clone();
        let (saved, message) = match write_atomic(&path, doc.content.as_bytes()) {
            Ok(()) => {
                doc.dirty.mark_saved();
                doc.modified = fs::metadata(&path).and_then(|m| m.modified()).ok();
                doc.external_change = false;
                doc.missing = false;
                (true, format!("Saved {title}"))
            }
            Err(error) => (false, format!("Could not save {}: {error}", path.display())),
        };
        if saved {
            self.set_status(message);
        } else {
            self.set_status_error(message);
        }
        let unsaved = self.docs.iter().any(|doc| doc.is_dirty());
        platform::set_unsaved(unsaved);
        cx.notify();
        saved
    }

    fn persist_window_rect(&mut self, window: &Window) {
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
            self.queue_session_save();
        }
    }

    fn reload_external(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.docs.iter().position(|doc| doc.path == path) else {
            return;
        };
        let Ok(content) = fs::read_to_string(path) else {
            self.set_status_error(format!("Could not reload {}", path.display()));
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
        if index == self.active && self.docs[index].mode == ViewMode::Preview {
            self.start_preview(index, window, cx);
        }
        platform::set_unsaved(self.docs.iter().any(|doc| doc.is_dirty()));
        cx.notify();
    }

    fn open_markdown_link(&mut self, link: &str, window: &mut Window, cx: &mut Context<Self>) {
        if link.starts_with('#') {
            return;
        }
        let Some(doc) = self.active_doc() else {
            return;
        };
        let Some(base) = doc.path.parent().map(|parent| parent.to_path_buf()) else {
            return;
        };
        let Ok(base_url) = url::Url::from_directory_path(&base) else {
            return;
        };
        let Ok(target) = base_url.join(link) else {
            self.set_status_error(format!("Could not resolve link: {link}"));
            cx.notify();
            return;
        };
        let Ok(path) = target.to_file_path() else {
            return;
        };
        if !is_markdown(&path) {
            self.set_status_error(format!("Not a Markdown link: {link}"));
            cx.notify();
            return;
        }
        if !path.exists() {
            self.set_status_error(format!("Link target not found: {}", path.display()));
            cx.notify();
            return;
        }
        self.open_path(path, window, cx);
    }

    fn poll_sources(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
        if self
            .status_since
            .map(|since| since.elapsed() > Duration::from_secs(4))
            .unwrap_or(false)
        {
            self.status = None;
            self.status_since = None;
            self.status_is_error = false;
            cx.notify();
        }
    }

    fn poll_disk_changes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.persist_window_rect(window);
        if self.store.settings.theme == ThemePreference::System {
            let dark = matches!(
                window.appearance(),
                WindowAppearance::Dark | WindowAppearance::VibrantDark
            );
            if dark != self.dark_mode {
                self.dark_mode = dark;
                crate::theme::apply(cx, dark, self.font_size);
                window.refresh();
                cx.notify();
            }
        }
        let mut changed = false;
        for doc in self.docs.iter_mut() {
            if doc.loading {
                continue;
            }
            let metadata = fs::metadata(&doc.path);
            let modified = metadata.as_ref().ok().and_then(|m| m.modified().ok());
            if metadata.is_err() {
                if !doc.missing {
                    doc.missing = true;
                    changed = true;
                }
                continue;
            }
            if doc.missing {
                doc.missing = false;
                changed = true;
            }
            if modified == doc.modified {
                continue;
            }
            let Ok(content) = fs::read_to_string(&doc.path) else {
                continue;
            };
            doc.modified = modified;
            if content == doc.content {
                continue;
            }
            if doc.dirty.is_dirty() || doc.mode == ViewMode::Edit {
                doc.external_change = true;
                changed = true;
            } else {
                doc.set_content(content);
                doc.dirty.mark_saved();
                doc.external_change = false;
                changed = true;
            }
        }
        if changed {
            // A reappeared or externally replaced file may have left the active
            // tab without the view its mode needs (missing tabs build nothing).
            let active_ready = self
                .docs
                .get(self.active)
                .is_some_and(|doc| !doc.missing && !doc.loading);
            if active_ready {
                self.show_active_view(self.active, window, cx);
            }
            cx.notify();
        }
    }

    // MARK: - Library

    fn add_to_folder(&mut self, path: &Path, folder_id: u64, cx: &mut Context<Self>) {
        self.store.library.add_file_to_folder(path, folder_id);
        self.store.save_library();
        self.expanded_folders.insert(folder_id);
        cx.notify();
    }

    fn remove_from_folder(&mut self, path: &Path, folder_id: u64, cx: &mut Context<Self>) {
        self.store.library.remove_file_from_folder(path, folder_id);
        self.store.save_library();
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
            self.store.save_library();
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
        self.store.save_library();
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
            self.store.save_library();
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
        let title = doc.title.clone();
        let old_path = doc.path.clone();
        let Some(path) = rfd::FileDialog::new()
            .add_filter("Markdown", &["md", "markdown", "mdown", "mkd"])
            .set_title(format!("Locate {title}"))
            .pick_file()
        else {
            return;
        };
        let path = canonical_path(&path);
        let Ok(content) = fs::read_to_string(&path) else {
            self.set_status_error(format!("Could not read {}", path.display()));
            cx.notify();
            return;
        };
        self.store.library.relocate_file(&old_path, &path);
        self.store.save_library();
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
        self.persist_session();
        // Clearing `missing` reveals the tab; rebuild whichever view it needs
        // (an Edit tab may have no editor attached while it was missing).
        self.show_active_view(index, window, cx);
        self.set_status(format!("Located {title}"));
        window.refresh();
        cx.notify();
    }

    fn request_quit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.docs.iter().any(|doc| doc.is_dirty()) {
            self.pending_quit = true;
            cx.notify();
        } else {
            self.flush_session();
            platform::set_unsaved(false);
            window.remove_window();
        }
    }

    fn confirm_quit(&mut self, save: bool, window: &mut Window, cx: &mut Context<Self>) {
        if save {
            for index in 0..self.docs.len() {
                self.save_at(index, cx);
            }
            if self.docs.iter().any(|doc| doc.is_dirty()) {
                cx.notify();
                return;
            }
        }
        self.pending_quit = false;
        self.flush_session();
        platform::set_unsaved(false);
        window.remove_window();
    }

    // MARK: - Actions

    fn action_open(&mut self, _: &OpenFile, window: &mut Window, cx: &mut Context<Self>) {
        let Some(paths) = rfd::FileDialog::new()
            .add_filter("Markdown", &["md", "markdown", "mdown", "mkd"])
            .pick_files()
        else {
            return;
        };
        self.open_paths(paths, window, cx);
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

    fn action_save(&mut self, _: &SaveFile, _: &mut Window, cx: &mut Context<Self>) {
        self.save_active(cx);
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
        if self.inline_folder_edit.is_some()
            && self
                .inline_input
                .read(cx)
                .focus_handle(cx)
                .contains_focused(window, cx)
        {
            self.cancel_inline_folder(window, cx);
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
        if action.index >= self.docs.len() {
            return;
        }
        let keep = self.docs[action.index].path.clone();
        for index in (0..self.docs.len()).rev() {
            if index != action.index && !self.docs[index].is_dirty() {
                self.docs.remove(index);
            }
        }
        let active = self
            .docs
            .iter()
            .position(|doc| doc.path == keep)
            .unwrap_or(0);
        self.active = active;
        self.persist_session();
        // The kept tab may have been inactive, so its view was released.
        self.activate(active, window, cx);
        cx.notify();
    }

    fn action_reveal_tab(&mut self, action: &RevealTab, _: &mut Window, _: &mut Context<Self>) {
        if let Some(doc) = self.docs.get(action.index) {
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
        self.store.save_library();
        let previous_active = self.docs.get(self.active).map(|doc| doc.path.clone());
        for index in (0..self.docs.len()).rev() {
            if self.docs[index].path == action.path && !self.docs[index].is_dirty() {
                self.docs.remove(index);
            }
        }
        // Keep the previously active tab active unless it was the one removed.
        self.active = previous_active
            .and_then(|path| self.docs.iter().position(|doc| doc.path == path))
            .unwrap_or_else(|| self.active.min(self.docs.len().saturating_sub(1)));
        self.persist_session();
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

    fn action_menu_edit(&mut self, _: &MenuEdit, _: &mut Window, _: &mut Context<Self>) {}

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

    fn persist_sidebar_width(&mut self) {
        if (self.store.settings.sidebar_width - self.sidebar_width).abs() > 0.01 {
            self.store.settings.sidebar_width = self.sidebar_width;
            self.store.save_settings();
        }
    }

    fn reset_sidebar_width(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.set_sidebar_width(SIDEBAR_DEFAULT_WIDTH, window, cx);
        self.persist_sidebar_width();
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
        .icon(Icon::new(icon))
}

fn write_atomic(path: &Path, contents: &[u8]) -> std::io::Result<()> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("document");
    let temp = parent.join(format!(".{name}.shelfmark-{}.tmp", std::process::id()));
    let result = (|| {
        fs::write(&temp, contents)?;
        if let Ok(metadata) = fs::metadata(path) {
            fs::set_permissions(&temp, metadata.permissions())?;
        }
        fs::rename(&temp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

fn disambiguated_name(path: &Path, base: &str, duplicate: bool) -> String {
    if duplicate
        && let Some(parent) = path
            .parent()
            .and_then(|parent| parent.file_name())
            .and_then(|name| name.to_str())
        && !parent.is_empty()
    {
        return format!("{parent}/{base}");
    }
    base.to_string()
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

fn is_markdown(path: &Path) -> bool {
    matches!(
        path.extension()
            .and_then(|extension| extension.to_str())
            .map(|extension| extension.to_ascii_lowercase())
            .as_deref(),
        Some("md" | "markdown" | "mdown" | "mkd")
    )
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
            self.persist_sidebar_width();
        }
        let theme = cx.theme().colors;
        let drag_state =
            window.use_state(cx, |_, _| header::HeaderDragState { should_move: false });

        let mut workspace = div().flex().flex_1().min_h_0();
        if self.sidebar_visible {
            workspace = workspace.child(self.render_sidebar(cx));
        }
        let workspace = workspace.child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(self.render_external_banner(cx))
                .child(self.render_content(cx)),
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
            .when(self.show_settings, |this| {
                this.child(self.render_settings_dialog(cx))
            })
            .when(self.pending_quit, |this| {
                this.child(self.render_quit_dialog(cx))
            })
            .when(self.pending_close.is_some(), |this| {
                this.child(self.render_close_dialog(cx))
            })
            .on_action(cx.listener(Self::action_open))
            .on_action(cx.listener(Self::action_switcher))
            .on_action(cx.listener(Self::action_toggle))
            .on_action(cx.listener(Self::action_copy_preview_selection))
            .on_action(cx.listener(Self::action_select_all_preview))
            .on_action(cx.listener(Self::action_save))
            .on_action(cx.listener(Self::action_close))
            .on_action(cx.listener(Self::action_next))
            .on_action(cx.listener(Self::action_prev))
            .on_action(cx.listener(Self::action_dismiss))
            .on_action(cx.listener(Self::action_input_escape))
            .on_action(cx.listener(Self::action_toggle_theme))
            .on_action(cx.listener(Self::action_show_settings))
            .on_action(cx.listener(Self::action_toggle_sidebar))
            .on_action(cx.listener(Self::action_switch_tab))
            .on_action(cx.listener(Self::action_close_others))
            .on_action(cx.listener(Self::action_reveal_tab))
            .on_action(cx.listener(Self::action_reveal_path))
            .on_action(cx.listener(Self::action_remove_library_file))
            .on_action(cx.listener(Self::action_remove_from_folder))
            .on_action(cx.listener(Self::action_hide_app))
            .on_action(cx.listener(Self::action_hide_others))
            .on_action(cx.listener(Self::action_show_all))
            .on_action(cx.listener(Self::action_minimize))
            .on_action(cx.listener(Self::action_zoom))
            .on_action(cx.listener(Self::action_menu_edit))
            .on_action(cx.listener(Self::action_next_result))
            .on_action(cx.listener(Self::action_prev_result))
            .on_action(cx.listener(Self::action_quit))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                this.open_paths(paths.paths().to_vec(), window, cx);
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::{
        DirtyMarker, InlineFolderEdit, MAX_PREVIEW_BYTES, active_after_removal,
        cancel_folder_draft, commit_folder_draft, content::preview_markdown_with_citations,
        content_hash, disambiguated_name, file_needs_plain_text, is_markdown, load_document,
        write_atomic,
    };
    use crate::store::Library;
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
    fn atomic_save_replaces_content_and_cleans_up() {
        let dir = std::env::temp_dir().join(format!("shelfmark-atomic-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("note.md");
        fs::write(&path, "old").unwrap();
        write_atomic(&path, b"new").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "new");
        let leftovers = fs::read_dir(&dir)
            .unwrap()
            .filter_map(|entry| entry.ok())
            .filter(|entry| entry.file_name().to_string_lossy().contains("shelfmark"))
            .count();
        assert_eq!(leftovers, 0);
        fs::remove_dir_all(&dir).unwrap();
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
    fn markdown_extensions_are_recognized() {
        for name in ["a.md", "a.markdown", "a.mdown", "a.mkd", "a.MD"] {
            assert!(is_markdown(Path::new(name)), "{name}");
        }
        assert!(!is_markdown(Path::new("a.txt")));
        assert!(!is_markdown(Path::new("a.png")));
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
    fn citations_render_as_superscripts() {
        assert_eq!(
            preview_markdown_with_citations("Merged 42 PRs)9 and fixed CVE-2025-71176)1."),
            "Merged 42 PRs⁹ and fixed CVE-2025-71176¹."
        );
        assert_eq!(
            preview_markdown_with_citations("See notes)12, then stop."),
            "See notes¹², then stop."
        );
        assert_eq!(
            preview_markdown_with_citations("A citation)3"),
            "A citation³"
        );
        assert_eq!(
            preview_markdown_with_citations("Not a citation)3rd"),
            "Not a citation)3rd"
        );
    }

    #[test]
    fn citations_skip_inline_and_fenced_code() {
        let source = "Actual)1 `code)2` and\n\n```text\nfenced)3\n```\n\nDone)4";
        assert_eq!(
            preview_markdown_with_citations(source),
            "Actual¹ `code)2` and\n\n```text\nfenced)3\n```\n\nDone⁴"
        );
    }
}
