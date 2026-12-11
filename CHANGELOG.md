# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project follows [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- Tabs can be dragged to reorder; tab order and pinning survive restart.
- `⌘⇧T` (File > Reopen Closed Tab) restores recently closed tabs with their mode and preview position.
- Pin a tab from its context menu to keep it at the left; pinned tabs survive Close Other Tabs.
- File > Close Other Tabs and Close Tabs to the Right skip dirty tabs and leave pinned tabs open.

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
