# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project follows [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Changed

- Documents now load and build their preview off the UI thread, so opening a large file no longer freezes the window; a loading placeholder shows until the text is ready.
- Only the active preview tab keeps a parsed document, and unsaved-change detection uses a hash instead of a second full copy of the text, roughly halving memory for many open tabs.
- Files larger than 10 MB open in Edit mode with a status notice instead of parsing a rich preview.

### Added

- A persistent recovery banner when `library.json` cannot be read, with **Restore Backup**, **Start Fresh…** (confirmed), and **Open Data Folder**. The unreadable file is never overwritten until the user chooses.
- `library.json.bak` keeps the previous good library before every save; **Restore Backup** loads it.
- `docs/PROCESS.md` documenting the development pipeline, definitions of ready and done, label taxonomy, and merge rules.
- `scripts/setup-github.sh` to apply squash-only merges, automatic head-branch deletion, labels, and `main` branch protection idempotently.
- Durable log at `~/Library/Logs/Shelfmark/shelfmark.log` with size-based rotation, a panic hook, and **Help > Open Logs**.
- Unit tests for the content hash, dirty marker, oversized-file threshold, and off-thread loader.
- **File > Add Folder…** and folder drops now import nested Markdown trees into the library in one background, cancellable scan, with added/skipped/failed counts and a visible message for unsupported drops.
- **About Shelfmark** in the app menu: app version, copyright, MIT license, and links to the repository and issue tracker.
- **File > New** (`⌘N`) creates an untitled draft in Edit mode; the first save asks for a destination.
- **File > Save As…** (`⇧⌘S`) writes the buffer to a chosen path and re-points the tab and library entry.
- **File > Open Recent** lists the last ten documents, persists across launches, prunes deleted paths, and has **Clear Menu**.
- **Help** menu with **Shelfmark Documentation**, **Keyboard Shortcuts**, and **Report an Issue**, opened in the default browser.
- **File > Export as PDF…** (`⇧⌘E`) renders the active document (including unsaved edits) to a paginated, print-styled PDF.
- **File > Print…** (`⌘P`) opens the system print panel for the same rendered content.
- Quick Switcher moved to `⌘K` to free `⌘P` for printing.
- Tabs can be dragged to reorder; tab order and pinning survive restart.
- `⌘⇧T` (File > Reopen Closed Tab) restores recently closed tabs with their mode and preview position.
- Pin a tab from its context menu to keep it at the left; pinned tabs survive Close Other Tabs.
- File > Close Other Tabs and Close Tabs to the Right skip dirty tabs and leave pinned tabs open.
- In-document find (`⌘F`) with match counts, wrap-around next/previous (`⌘G` / `⇧⌘G`), and `esc` to return focus, in Preview and Edit.
- Heading outline (`⌘⇧O`) built from ATX and Setext headings, ignoring fenced and indented code, with click and keyboard jumps in both modes.

### Fixed

- Save failures for documents, the library, sessions, and settings are logged and appear in the status bar instead of being silently discarded.
- Writes now create a fresh temp file with `create_new`, sync it, preserve the target's permissions, and rename, so a planted file or symlink at the temp path is not followed.
- `Library`, `Session`, and `Settings` carry a schema version; a file from a newer Shelfmark is treated as unreadable instead of being reset.
- Launching a second copy of Shelfmark no longer opens a second writer for the library: it shows a short message and exits, so folder assignments made in one window cannot be overwritten by another.
- A window restored from a display that has since been unplugged is moved back onto the primary screen instead of opening off-screen.
- A folder parent cycle or an over-deep folder chain in `library.json` is repaired on load instead of hanging the sidebar; recursive folder rendering and deletion are guarded too.
- The Edit menu now works: Undo, Redo, Cut, Copy, Paste, and Select All route to the focused editor instead of the empty `MenuEdit` handler.
- Menu items that cannot act (Save, Save As, Close Tab, Toggle Mode, Edit actions, tab navigation) are disabled instead of silently doing nothing.
=======
### Added

- In-document find (`⌘F`) with match counts, wrap-around next/previous (`⌘G` / `⇧⌘G`), and `esc` to return focus, in Preview and Edit.
- Heading outline (`⌘⇧O`) built from ATX and Setext headings, ignoring fenced and indented code, with click and keyboard jumps in both modes.
>>>>>>> agent/coder/bd-23

## [0.2.0] - 2026-12-09

### Added

- Universal (Apple Silicon + Intel) release DMG published from a tag-triggered GitHub workflow, with Developer ID signing, notarization, stapling, and `SHA256SUMS` when Apple credentials are configured.
- Native Markdown preview with headings, lists, tables, blockquotes, inline code, syntax-highlighted fenced code, links, task lists, and selectable text.
- Native editor with soft wrap, line numbers, `⌘S` saves, and atomic temp-file + rename writes.
- Virtual folder library with nested folders, multi-folder membership, drag and drop, rename, and safe deletion that never touches files on disk.
- Quick Switcher with fuzzy matching, folder badges, and duplicate-name disambiguation.
- Light and dark warm-neutral Stitch themes, selectable from the menu bar or the Settings dialog.
- Native macOS menu bar, titlebar tabs, status bar, and persisted window/session restore.
- Live reload, external-edit conflict warnings, and missing-file recovery with **Locate…**.
- Finder integration, drag-and-drop opening, and an unsaved-changes guard on quit.
- CI workflow for formatting, clippy, and tests.

### Changed

- `scripts/bundle.sh` is now composable: `--app-only`, `--dmg-only`, `SHELFMARK_BINARY`, `SHELFMARK_SIGN_ID`, and `SHELFMARK_BUILD_NUMBER`.
- The app bundle identifier is `com.balveerdhanoriya.shelfmark`, `CFBundleShortVersionString` follows `Cargo.toml`, and `CFBundleVersion` follows the build number instead of a hardcoded `1`.
- Renamed the project and application bundle to Shelfmark.
- Replaced the app icon with a vector-rendered V2 mark and regenerated every iconset size.
- Moved persistent data to `~/Library/Application Support/Shelfmark`.

### Fixed

- Removed stale absolute build paths and machine-specific details from the public documentation and screenshots.
- Stripped provenance metadata from the icon assets.
