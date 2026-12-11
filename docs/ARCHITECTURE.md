# Architecture

Shelfmark is a single-window native macOS Markdown reader and virtual library.
It is written in Rust with [GPUI](https://gpui.rs) and GPUI Kit; Markdown is
laid out and rendered natively through Metal, with no WebView or JavaScript
runtime.

This document describes the 0.2.0 code. Update it when a change alters the
module map, the data model, persistence behavior, or ownership rules.

## Process and windows

`src/main.rs` starts the GPUI application with the embedded assets, registers
the native open-URL handler, loads the store to resolve the startup theme and
window frame, applies the theme, binds keyboard shortcuts, installs the native
menu, and opens one window containing the root `Shelfmark` view entity.

Closing the window persists the session and window frame. If any open document
has unsaved edits, the close is turned into the quit prompt instead. When the
last window closes, the process exits.

## Module map

| Module | Responsibility |
| --- | --- |
| `src/main.rs` | Process entry, GPUI application and window, keybindings, startup theme, menu installation, window-close handling. |
| `src/menu.rs` | Native macOS menu bar; menu items dispatch the same actions the keybindings use. |
| `src/app.rs` | Root `Shelfmark` view: owns the store, open tabs, active index, actions, session restore, file open/save, status messages, and the maintenance task. |
| `src/app/content.rs` | Preview/editor pane and Markdown rendering helpers, including the citation-superscript transform. |
| `src/app/header.rs` | Titlebar, tabs, and toolbar controls. |
| `src/app/overlays.rs` | Quick Switcher, rename, and confirmation overlays. |
| `src/app/settings.rs` | Settings dialog and theme/reading-size persistence. |
| `src/app/sidebar.rs` | Folder tree, file rows, drag and drop, and context menus. |
| `src/app/status.rs` | Status bar. |
| `src/store.rs` | Persistent model (`Store`, `Library`, `Session`, `Settings`), normalization, and JSON I/O. |
| `src/platform.rs` | AppKit callbacks (open URLs, link clicks, unsaved/quit signals) and the runtime Dock icon. |
| `src/fuzzy.rs` | Quick Switcher scoring. |
| `src/theme.rs` | Warm-neutral light/dark palette; `theme::apply` is the single theme and reading-size entry point. |
| `src/logo.rs` | Embedded in-app logo. |

## Data model

`Store` is a plain struct owned by `Shelfmark`; it is not a GPUI entity.

```text
Store { library: Library, session: Session, settings: Settings, dir: PathBuf }

Library {
    next_id: u64,
    folders: Vec<Folder { id, name, parent: Option<u64> }>,
    files: Vec<LibraryFile { id, path: PathBuf, name: String, in_inbox: bool, folders: Vec<u64> }>,
}

Session {
    files: Vec<PathBuf>,
    active: usize,
    modes: Vec<ViewMode>,          // Preview | Edit, parallel to files
    window: Option<WindowRect { x, y, width, height }>,
}

Settings {
    theme: ThemePreference,        // System | Light | Dark
    font_size: f32,
    sidebar_width: f32,
}
```

Folders form a tree through `parent`; files belong to zero or more folders and
are additionally shown in the inbox while they have no folder membership.
Folders and files share one monotonic `next_id` counter.

## Persistence invariants

Three pretty-printed JSON files live in
`~/Library/Application Support/Shelfmark`:

- `library.json` — folders, tracked files, multi-folder membership
- `session.json` — open tabs, active tab, per-tab mode, window frame
- `settings.json` — theme preference, reading size, sidebar width

Rules the code relies on:

- **Atomic replacement.** Every save writes a temporary file named
  `<file>.tmp-<pid>` in the same directory and renames it over the target, so a
  reader never sees a partially written file. There is no `fsync`.
- **Load never blocks startup.** A missing, unreadable, or unparseable file is
  replaced by its default value in memory. In 0.2.0 there is no schema version,
  backup rotation, or recovery prompt; a corrupt `library.json` therefore loads
  as an empty library. Add a version field and a migration path before changing
  any persisted shape.
- **Write errors are not surfaced.** `save_library`, `save_session`, and
  `save_settings` return nothing and discard serialization and I/O errors. The
  UI can show a successful state after a failed write.
- **Normalization on load.** `Library::normalize_paths` canonicalizes every
  stored path (falling back to the stored path when canonicalization fails),
  merges entries whose canonical paths match by taking the union of folder
  membership and OR-ing `in_inbox`, reparents folders whose parent id is
  missing to the root, and raises `next_id` to at least the highest existing id.
- **Settings are clamped on load.** Sidebar width is kept within 220–420 px and
  additionally capped at half the window width when applied; the reading size
  is clamped to 13–20 px when applied.
- **Documents are never touched.** Shelfmark never moves, renames, or deletes
  Markdown files on disk. Deleting a folder removes membership ids and returns
  now-unfiled documents to the inbox; the files themselves are untouched.
- **Session writes are debounced.** A queued session save lands 350 ms after the
  last change and is also flushed when the window closes.

## GPUI entity ownership

One root `Shelfmark` entity per window owns all application state: the store,
`docs: Vec<Document>`, the active index, and ephemeral UI state (sidebar,
overlays, pending prompts, status message, debounce timers, and the maintenance
task).

- Each `Document` holds plain data (`content`, `saved_content`, `preview`,
  `mode`, file metadata) plus GPUI handles.
- A parsed `Entity<TextViewState>` is created for every loaded tab and kept for
  the lifetime of the tab, so switching tabs does not reparse the document.
- An `Entity<EditorState>` exists only while a tab is in Edit mode; leaving Edit
  mode copies the editor value back into `content` and drops the entity.
- `Entity<InputState>` backs the Quick Switcher query, the rename dialog, and
  inline folder naming. Their subscriptions are stored on `Shelfmark` so they
  stay alive with the view.
- `theme::apply(cx, dark, font_size)` is the single entry point for theme and
  reading size. It is called at startup and on theme, settings, and system
  appearance changes.

## Threading model

All application and view state lives on the main thread and is updated only
inside GPUI contexts and window callbacks.

A single task created with `cx.spawn_in(window, …)` sleeps on
`cx.background_executor().timer(50 ms)` and wakes on the foreground roughly 20
times per second:

- every tick: flush a due debounced session save, drain AppKit open/link/quit
  queues, and expire the status message after four seconds;
- every tenth tick (about 2 Hz): sync the system theme and stat every open
  document to detect external edits, deletions, and reappearances.

AppKit callbacks enter through `src/platform.rs`, which records paths, links,
and quit/unsaved flags in `Mutex`/`AtomicBool` statics; the tick drains them on
the UI thread.

File reads and Markdown preview parsing currently happen synchronously on the
UI thread when a document is opened, restored, or refreshed. There are no
background file operations in 0.2.0.
