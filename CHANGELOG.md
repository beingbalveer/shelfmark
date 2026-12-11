# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project follows [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- **About Shelfmark** in the app menu: app version, copyright, MIT license, and links to the repository and issue tracker.
- **File > New** (`⌘N`) creates an untitled draft in Edit mode; the first save asks for a destination.
- **File > Save As…** (`⇧⌘S`) writes the buffer to a chosen path and re-points the tab and library entry.
- **File > Open Recent** lists the last ten documents, persists across launches, prunes deleted paths, and has **Clear Menu**.
- **Help** menu with **Shelfmark Documentation**, **Keyboard Shortcuts**, and **Report an Issue**, opened in the default browser.

### Fixed

- The Edit menu now works: Undo, Redo, Cut, Copy, Paste, and Select All route to the focused editor instead of the empty `MenuEdit` handler.
- Menu items that cannot act (Save, Save As, Close Tab, Toggle Mode, Edit actions, tab navigation) are disabled instead of silently doing nothing.

## [0.2.0] - 2026-12-09

### Added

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

- Renamed the project and application bundle to Shelfmark.
- Replaced the app icon with a vector-rendered V2 mark and regenerated every iconset size.
- Moved persistent data to `~/Library/Application Support/Shelfmark`.

### Fixed

- Removed stale absolute build paths and machine-specific details from the public documentation and screenshots.
- Stripped provenance metadata from the icon assets.
