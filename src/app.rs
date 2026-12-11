use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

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
mod header;
mod overlays;
mod settings;
mod sidebar;
mod status;

use crate::platform;
use crate::store::{
    Library, RECENT_LIMIT, SIDEBAR_DEFAULT_WIDTH, SIDEBAR_MIN_WIDTH, Store, ThemePreference,
    ViewMode, WindowRect, canonical_path, note_recent, sidebar_max_width,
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

#[derive(Action, Clone, PartialEq)]
#[action(namespace = shelfmark, no_json)]
pub struct OpenRecent {
    pub path: PathBuf,
}

actions!(
    shelfmark,
    [
        OpenFile,
        NewFile,
        SaveAs,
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
        QuitApp
    ]
);

struct Document {
    /// Stable for the lifetime of the tab. Paths are not an identity: untitled
    /// drafts have never had one, and Save As re-points a tab in place.
    id: u64,
    path: PathBuf,
    title: SharedString,
    /// A draft that has never been written to disk. Its path is a synthetic
    /// identity, so it is skipped by persistence, disk polling, and the library.
    untitled: bool,
    content: String,
    /// Citation-transformed Markdown handed to the preview text view.
    preview: SharedString,
    /// Parsed preview state, kept for the lifetime of the tab so switching
    /// tabs never reparses the document or paints a blank frame.
    preview_state: Option<Entity<TextViewState>>,
    preview_revision: u64,
    preview_state_revision: u64,
    preview_scroll: ScrollHandle,
    saved_content: String,
    mode: ViewMode,
    editor: Option<Entity<EditorState>>,
    editor_subscription: Option<Subscription>,
    modified: Option<SystemTime>,
    external_change: bool,
    missing: bool,
}

impl Document {
    fn is_dirty(&self) -> bool {
        self.content != self.saved_content
    }

    fn refresh_preview(&mut self) {
        self.preview = content::preview_markdown_with_citations(&self.content);
        self.preview_revision = self.preview_revision.wrapping_add(1);
    }
}

struct InlineFolderEdit {
    folder_id: u64,
    original_name: String,
    new_folder: bool,
    parent: Option<u64>,
    parent_was_expanded: bool,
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
    /// Document id whose unsaved-changes prompt is showing.
    pending_close: Option<u64>,
    pending_quit: bool,
    show_about: bool,

    session_dirty: bool,
    session_save_due: Option<Instant>,

    /// Menu bar state last installed, so unchanged state does not rebuild it.
    installed_menu: crate::menu::MenuState,

    live_reload_task: Task<()>,
}

/// Delay before a queued session write runs. Keeping it off the tab-switch
/// path means the write lands once the UI has settled.
const SESSION_SAVE_DELAY: Duration = Duration::from_millis(350);

const DOCUMENTATION_URL: &str = "https://github.com/beingbalveer/shelfmark#readme";
const SHORTCUTS_URL: &str = "https://github.com/beingbalveer/shelfmark#keyboard-shortcuts";
const REPOSITORY_URL: &str = "https://github.com/beingbalveer/shelfmark";
const ISSUES_URL: &str = "https://github.com/beingbalveer/shelfmark/issues/new";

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
            next_document_id: 1,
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
            show_about: false,
            session_dirty: false,
            session_save_due: None,
            installed_menu: crate::menu::MenuState::default(),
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
            let (content, missing) = match fs::read_to_string(&path) {
                Ok(content) => (content, false),
                Err(_) => (String::new(), true),
            };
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
            let modified = fs::metadata(&path).and_then(|m| m.modified()).ok();
            let preview = content::preview_markdown_with_citations(&content);
            restored.push(Document {
                id: index as u64 + 1,
                path: path.clone(),
                title: title.into(),
                untitled: false,
                content: content.clone(),
                preview,
                preview_state: None,
                preview_revision: 0,
                preview_state_revision: 0,
                preview_scroll: ScrollHandle::new(),
                saved_content: content,
                mode,
                editor: None,
                editor_subscription: None,
                modified,
                external_change: false,
                missing,
            });
        }

        self.docs = restored;
        self.next_document_id = self.docs.len() as u64 + 1;
        self.active = self
            .store
            .session
            .active
            .min(self.docs.len().saturating_sub(1));
        self.persist_session(cx);

        for index in 0..self.docs.len() {
            if !self.docs[index].missing {
                self.ensure_preview_state(index, cx);
            }
            if self.docs[index].mode == ViewMode::Edit && !self.docs[index].missing {
                self.attach_editor(index, window, cx);
            }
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
        self.queue_session_save();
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

    /// Creates the tab's parsed preview state ahead of time. The state entity
    /// lives with the tab, so activating it later reuses the parsed document
    /// instead of starting from empty and reparsing in the background.
    fn ensure_preview_state(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(doc) = self.docs.get(index) else {
            return;
        };
        if doc.preview_state.is_some() {
            return;
        }
        let preview = doc.preview.clone();
        let state = cx.new(|cx| TextViewState::markdown(preview.as_ref(), cx));
        cx.observe(&state, |_, _, cx| cx.notify()).detach();
        if let Some(doc) = self.docs.get_mut(index) {
            doc.preview_state = Some(state);
            doc.preview_state_revision = doc.preview_revision;
        }
    }

    /// Updates the tab's preview source and, in Preview mode, hands the new
    /// text to its persistent text view state. Edits made in Edit mode are
    /// transformed when the tab returns to Preview.
    fn refresh_doc_preview(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(doc) = self.docs.get_mut(index) else {
            return;
        };
        if doc.mode != ViewMode::Preview {
            return;
        }
        doc.refresh_preview();
        self.sync_preview_state(index, cx);
    }

    fn sync_preview_state(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(doc) = self.docs.get(index) else {
            return;
        };
        if doc.mode != ViewMode::Preview || doc.preview_state_revision == doc.preview_revision {
            return;
        }
        let Some(state) = doc.preview_state.clone() else {
            return;
        };
        let preview = doc.preview.clone();
        let revision = doc.preview_revision;
        state.update(cx, |state, cx| state.set_text(preview.as_ref(), cx));
        if let Some(doc) = self.docs.get_mut(index) {
            doc.preview_state_revision = revision;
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

    fn open_path(&mut self, path: PathBuf, _window: &mut Window, cx: &mut Context<Self>) {
        let path = canonical_path(&path);
        if let Some(index) = self
            .docs
            .iter()
            .position(|doc| !doc.untitled && doc.path == path)
        {
            note_recent(&mut self.store.session.recent, &path);
            self.active = index;
            self.persist_session(cx);
            cx.notify();
            return;
        }

        let content = match fs::read_to_string(&path) {
            Ok(content) => content,
            Err(error) => {
                self.set_status_error(format!("Could not open {}: {error}", path.display()));
                cx.notify();
                return;
            }
        };

        let title = path
            .file_stem()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| "Untitled".into());
        let modified = fs::metadata(&path).and_then(|m| m.modified()).ok();
        let preview = content::preview_markdown_with_citations(&content);

        self.store.library.ensure_file(&path);
        self.store.save_library();
        note_recent(&mut self.store.session.recent, &path);

        let id = self.alloc_document_id();
        self.docs.push(Document {
            id,
            path,
            title: title.into(),
            untitled: false,
            content: content.clone(),
            preview,
            preview_state: None,
            preview_revision: 0,
            preview_state_revision: 0,
            preview_scroll: ScrollHandle::new(),
            saved_content: content,
            mode: ViewMode::Preview,
            editor: None,
            editor_subscription: None,
            modified,
            external_change: false,
            missing: false,
        });
        let index = self.docs.len() - 1;
        self.ensure_preview_state(index, cx);
        self.active = index;
        self.persist_session(cx);
        self.status = None;
        cx.notify();
    }

    fn close_tab_at(&mut self, index: usize, cx: &mut Context<Self>) {
        if index >= self.docs.len() {
            return;
        }
        self.docs.remove(index);
        self.active = active_after_removal(self.active, index, self.docs.len());
        self.persist_session(cx);
        platform::set_unsaved(self.docs.iter().any(|doc| doc.is_dirty()));
        cx.notify();
    }

    fn request_close(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(doc) = self.docs.get(index) else {
            return;
        };
        if doc.is_dirty() {
            self.pending_close = Some(doc.id);
            cx.notify();
        } else {
            self.close_tab_at(index, cx);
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
        self.close_tab_at(index, cx);
    }

    fn activate(&mut self, index: usize, cx: &mut Context<Self>) {
        if index < self.docs.len() && index != self.active {
            self.active = index;
            self.persist_session(cx);
            cx.notify();
        }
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
                    if let Some(index) = this
                        .docs
                        .iter()
                        .position(|doc| doc.editor.as_ref() == Some(editor))
                    {
                        this.docs[index].content = value;
                        this.refresh_doc_preview(index, cx);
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
                doc.content = editor.read(cx).value().to_string();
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
        if doc.mode == mode {
            return;
        }
        doc.mode = mode;
        let index = self.active;
        match mode {
            ViewMode::Edit => self.attach_editor(index, window, cx),
            ViewMode::Preview => {
                self.detach_editor(index, cx);
                self.refresh_doc_preview(index, cx);
            }
        }
        self.persist_session(cx);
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

    fn close_tab_by_id(&mut self, id: u64, cx: &mut Context<Self>) {
        if let Some(index) = self.index_of(id) {
            self.close_tab_at(index, cx);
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
        let preview = content::preview_markdown_with_citations("");
        self.docs.push(Document {
            id,
            path,
            title: title.clone().into(),
            untitled: true,
            content: String::new(),
            preview,
            preview_state: None,
            preview_revision: 0,
            preview_state_revision: 0,
            preview_scroll: ScrollHandle::new(),
            saved_content: String::new(),
            mode: ViewMode::Edit,
            editor: None,
            editor_subscription: None,
            modified: None,
            external_change: false,
            missing: false,
        });
        let index = self.docs.len() - 1;
        self.attach_editor(index, window, cx);
        self.ensure_preview_state(index, cx);
        self.active = index;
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
        if doc.untitled {
            return false;
        }
        let title = doc.title.clone();
        if let Some(editor) = &doc.editor {
            doc.content = editor.read(cx).value().to_string();
        }
        let path = doc.path.clone();
        let (saved, message) = match write_atomic(&path, doc.content.as_bytes()) {
            Ok(()) => {
                doc.saved_content = doc.content.clone();
                doc.modified = fs::metadata(&path).and_then(|m| m.modified()).ok();
                doc.external_change = false;
                doc.missing = false;
                note_recent(&mut self.store.session.recent, &path);
                (true, format!("Saved {title}"))
            }
            Err(error) => (false, format!("Could not save {}: {error}", path.display())),
        };
        if saved {
            self.set_status(message);
            self.persist_session(cx);
        } else {
            self.set_status_error(message);
        }
        let unsaved = self.docs.iter().any(|doc| doc.is_dirty());
        platform::set_unsaved(unsaved);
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
            SaveIntent::CloseTab => self.close_tab_by_id(id, cx),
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
                if saved {
                    self.close_tab_by_id(id, cx);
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
            self.set_status_error(format!("{} is already open in another tab", other.1.title));
            cx.notify();
            return false;
        }
        if let Err(error) = write_atomic(&target, content.as_bytes()) {
            self.set_status_error(format!("Could not save {}: {error}", target.display()));
            cx.notify();
            return false;
        }

        let target = canonical_path(&target);
        let title = target
            .file_stem()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| "Untitled".to_string());
        self.store.library.ensure_file(&target);
        self.store.save_library();
        note_recent(&mut self.store.session.recent, &target);
        if let Some(doc) = self.docs.get_mut(index) {
            doc.path = target;
            doc.title = title.clone().into();
            doc.untitled = false;
            doc.saved_content = content;
            doc.modified = fs::metadata(&doc.path)
                .and_then(|meta| meta.modified())
                .ok();
            doc.external_change = false;
            doc.missing = false;
        }
        self.refresh_doc_preview(index, cx);
        self.persist_session(cx);
        self.set_status(format!("Saved {title}"));
        platform::set_unsaved(self.docs.iter().any(|doc| doc.is_dirty()));
        cx.notify();
        true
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
        let Some(index) = self
            .docs
            .iter()
            .position(|doc| !doc.untitled && doc.path == path)
        else {
            return;
        };
        let Ok(content) = fs::read_to_string(path) else {
            self.set_status_error(format!("Could not reload {}", path.display()));
            cx.notify();
            return;
        };
        if let Some(doc) = self.docs.get_mut(index) {
            doc.content = content.clone();
            doc.saved_content = content.clone();
            doc.external_change = false;
            doc.modified = fs::metadata(path).and_then(|meta| meta.modified()).ok();
            if let Some(editor) = &doc.editor {
                editor.update(cx, |state, cx| {
                    state.set_value(content, window, cx);
                });
            }
        }
        self.refresh_doc_preview(index, cx);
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
        let mut preview_changed = Vec::new();
        let mut present_again = Vec::new();
        for (index, doc) in self.docs.iter_mut().enumerate() {
            if doc.untitled {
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
                present_again.push(index);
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
            if doc.is_dirty() || doc.mode == ViewMode::Edit {
                doc.external_change = true;
                changed = true;
            } else {
                doc.content = content.clone();
                doc.preview = content::preview_markdown_with_citations(&content);
                doc.preview_revision = doc.preview_revision.wrapping_add(1);
                doc.saved_content = content;
                doc.external_change = false;
                changed = true;
                preview_changed.push(index);
            }
        }
        for index in present_again {
            self.ensure_preview_state(index, cx);
        }
        for index in preview_changed {
            self.sync_preview_state(index, cx);
        }
        if changed {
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
            self.set_status_error(format!("Could not read {}", path.display()));
            cx.notify();
            return;
        };
        self.store.library.relocate_file(&old_path, &path);
        self.store.save_library();
        if let Some(doc) = self.docs.get_mut(index) {
            doc.path = path;
            doc.title = doc
                .path
                .file_stem()
                .map(|name| name.to_string_lossy().to_string())
                .unwrap_or_else(|| "Untitled".into())
                .into();
            doc.content = content.clone();
            doc.saved_content = content;
            doc.modified = fs::metadata(&doc.path)
                .and_then(|meta| meta.modified())
                .ok();
            doc.missing = false;
        }
        self.refresh_doc_preview(index, cx);
        self.ensure_preview_state(index, cx);
        self.persist_session(cx);
        self.set_status(format!("Located {title}"));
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
        self.queue_session_save();
        self.rebuild_menus(cx);
        self.set_status_error(format!("{} no longer exists", action.path.display()));
        cx.notify();
    }

    fn action_clear_recent(&mut self, _: &OpenRecentClear, _: &mut Window, cx: &mut Context<Self>) {
        if self.store.session.recent.is_empty() {
            return;
        }
        self.store.session.recent.clear();
        self.queue_session_save();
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

    fn action_close(&mut self, _: &CloseTab, _: &mut Window, cx: &mut Context<Self>) {
        if !self.docs.is_empty() {
            self.request_close(self.active, cx);
        }
    }

    fn action_next(&mut self, _: &NextTab, _: &mut Window, cx: &mut Context<Self>) {
        if self.docs.len() > 1 {
            self.active = (self.active + 1) % self.docs.len();
            self.persist_session(cx);
            cx.notify();
        }
    }

    fn action_prev(&mut self, _: &PreviousTab, _: &mut Window, cx: &mut Context<Self>) {
        if self.docs.len() > 1 {
            self.active = (self.active + self.docs.len() - 1) % self.docs.len();
            self.persist_session(cx);
            cx.notify();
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
        } else if self.show_about {
            self.show_about = false;
            self.focus_handle.focus(window, cx);
            cx.notify();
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

    fn action_switch_tab(&mut self, action: &SwitchToTab, _: &mut Window, cx: &mut Context<Self>) {
        self.activate(action.index, cx);
    }

    fn action_close_others(
        &mut self,
        action: &CloseOtherTabs,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if action.index >= self.docs.len() {
            return;
        }
        let keep_id = self.docs[action.index].id;
        for index in (0..self.docs.len()).rev() {
            if index != action.index && !self.docs[index].is_dirty() {
                self.docs.remove(index);
            }
        }
        self.active = self.index_of(keep_id).unwrap_or(0);
        self.persist_session(cx);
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
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.store
            .library
            .files
            .retain(|file| file.path != action.path);
        self.store.save_library();
        for index in (0..self.docs.len()).rev() {
            if !self.docs[index].untitled
                && self.docs[index].path == action.path
                && !self.docs[index].is_dirty()
            {
                self.docs.remove(index);
            }
        }
        if self.active >= self.docs.len() {
            self.active = self.docs.len().saturating_sub(1);
        }
        self.persist_session(cx);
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
        let has_document = !self.docs.is_empty();
        let can_switch_tabs = self.docs.len() > 1;
        let has_editor = self.active_doc().is_some_and(|doc| doc.editor.is_some());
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
            .on_action(cx.listener(Self::action_next_result))
            .on_action(cx.listener(Self::action_prev_result))
            .on_action(cx.listener(Self::action_quit))
            // Menu items are enabled by whether their action is registered on
            // the dispatch path, so document and editor actions only exist
            // while they have something to act on.
            .when(has_document, |this| {
                this.on_action(cx.listener(Self::action_save))
                    .on_action(cx.listener(Self::action_save_as))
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
                this.open_paths(paths.paths().to_vec(), window, cx);
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::{
        InlineFolderEdit, active_after_removal, cancel_folder_draft, commit_folder_draft,
        content::preview_markdown_with_citations, disambiguated_name, free_untitled_number,
        is_markdown, write_atomic,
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
