# Shelfmark

[![CI](https://github.com/beingbalveer/shelfmark/actions/workflows/ci.yml/badge.svg)](https://github.com/beingbalveer/shelfmark/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![Latest release](https://img.shields.io/github/v/release/beingbalveer/shelfmark)](https://github.com/beingbalveer/shelfmark/releases)

A native macOS Markdown reader and virtual library, built in **Rust + GPUI** — the same language and GPU-accelerated UI framework that powers [Zed](https://zed.dev).

No WebView. No JavaScript runtime. Markdown is laid out and rendered natively with Metal.

## Screenshots

<p>
  <img src="screenshots/01-empty-light.png" width="49%" alt="Empty state in the light theme">
  <img src="screenshots/02-empty-dark.png" width="49%" alt="Empty state in the dark theme">
</p>
<p>
  <img src="screenshots/03-settings-light.png" width="49%" alt="Settings in the light theme">
  <img src="screenshots/04-settings-dark.png" width="49%" alt="Settings in the dark theme">
</p>

## Stack

| Layer | Technology |
| --- | --- |
| Language | Rust 2024 edition |
| UI framework | [GPUI](https://gpui.rs) (Apache-2.0) |
| Components | [GPUI Kit](https://gpui-kit.com) 0.12 (Apache-2.0) |
| Markdown | GPUI Kit `TextView` — native styled runs, selection, tables, code blocks |
| Editor | GPUI Kit `Editor` — retained text state, soft wrap, line numbers |
| Storage | JSON in `~/Library/Application Support/Shelfmark` |
| Platform | macOS 14+, Metal rendering |

## Features

- **Native Markdown preview** with headings, lists, tables, blockquotes, inline code, syntax-highlighted fenced code, links, task lists, and selectable text
- **Zed-style chrome**: custom titlebar tabs, compact sidebar, status bar, and Light/Dark/System themes with a persisted toggle
- **Settings dialog** (`⌘,`): System/Light/Dark appearance and 14/16/18 px reading sizes, persisted across launches
- **Native macOS menu bar**: Shelfmark (About, Settings), File (New, Open, Open Recent, Save, Save As, Export as PDF, Print, Close Tab), Edit, View, Navigate, Window, and Help menus with working shortcuts
- **Export as PDF…** (`⇧⌘E`) and **Print…** (`⌘P`) from the File menu render the active document — preview or edit buffer — without app chrome
- **Large, readable type**: adjustable 14/16/18 px reading size and a 13 px monospace editor
- **Tabs** with dirty indicators, close buttons, middle-click close, context menus, horizontal overflow scrolling, `⌘[` / `⌘]`, and `⌘1`–`⌘9` navigation
- **Virtual folders**:
  - nested folders
  - multi-folder membership without duplicating files
  - drag files from the sidebar root onto folders
  - move a file back to the sidebar root
  - remove a file from one folder, or from the library entirely
  - rename and delete folders (files are never deleted)
  - right-click **Reveal in Finder** / **Remove from Folder**
- **One simple sidebar tree**: loose files and folders only, with no section headers or duplicate library views
- **Quick Switcher** (`⌘K`) with fuzzy matching, folder badges, duplicate-name disambiguation, and arrow/Ctrl-N/P navigation
- **Native editor** (`⌘E`) with `⌘S` save and atomic temp-file + rename writes
- **Live reload** when an open file changes on disk (500 ms polling), missing-file detection with a **Locate…** recovery flow, and an external-edit conflict banner for dirty buffers
- **Own-window Markdown links**: relative links between Markdown files open in tabs; web links go to the default browser
- **Session restore**: tabs, active document, preview/edit mode, and window frame survive relaunch
- **Finder integration**: Finder “Open With”, double-click, and `open -a` route into the running single window as tabs
- **CLI / drag-and-drop opening**
- **Unsaved-changes guard** on quit and window close with Save All / Discard / Cancel

### Deliberate limitations

Mermaid diagrams and KaTeX math are **not** supported: rendering them would require a browser engine and defeat the point of this rewrite. Complex inline HTML is also outside the native renderer.

## Tests

```bash
cargo test
```

The test suite covers multi-folder membership, unfiled-root transitions, recursive folder deletion without touching disk files, canonical-path deduplication, atomic document and JSON persistence, missing-file relocation, orphan-folder recovery, tab-index adjustment, and fuzzy Quick Switcher ranking. Run `cargo test` for the full list; CI runs the same suite on every pull request.

## Build

```bash
git clone https://github.com/beingbalveer/shelfmark.git
cd shelfmark

# Development (runtime Dock icon, no bundle needed)
cargo run

# Development as a proper .app bundle (debug build)
./scripts/run-debug.sh

# Production app + DMG
./scripts/bundle.sh

# Re-render every icon asset from the canonical vector (resources/AppIcon.svg)
./tools/render-icon.sh
```

See [docs/RELEASING.md](docs/RELEASING.md) for signing, notarizing, and publishing a release.

Requirements: Rust 1.100+, Xcode command line tools, macOS 14+.

The packaged app and DMG are written to `dist/`:

```
dist/Shelfmark.app
dist/Shelfmark-<version>.dmg
```

`./scripts/bundle.sh` composes into two steps: `--app-only` builds and signs just `dist/Shelfmark.app`, and `--dmg-only` packages an existing app without rebuilding or re-signing it. `SHELFMARK_BINARY=<path>` reuses an existing binary, `SHELFMARK_SIGN_ID` selects the codesign identity, and `SHELFMARK_BUILD_NUMBER` sets `CFBundleVersion`.

Local builds are ad-hoc signed with the hardened runtime and are not notarized, so macOS warns on first launch. Official [GitHub Releases](https://github.com/beingbalveer/shelfmark/releases) ship as one universal binary for Apple Silicon and Intel, and are signed with a Developer ID, notarized, and stapled when the release secrets are configured — see [docs/RELEASING.md](docs/RELEASING.md).

## Keyboard shortcuts

| Shortcut | Action |
| --- | --- |
| `⌘O` | Open Markdown files |
| `⌘N` | New untitled document |
| `⇧⌘S` | Save As |
| `⌘P` | Print the active document |
| `⌘⇧E` | Export the active document as PDF |
| `⌘K` | Quick Switcher |
| `⌘,` | Settings |
| `⌘E` | Toggle Preview / Edit |
| `⌘⇧L` | Toggle Light / Dark theme |
| `⌘\` | Toggle sidebar |
| `⌘S` | Save |
| `⌘W` | Close tab |
| `⌘[` / `⌘]` | Previous / next tab |
| `⌘1`–`⌘9` | Go to tab |
| `⌘H` / `⌘⌥H` | Hide app / hide others |
| `⌘M` | Minimize |
| `↑` / `↓`, `⌃N` / `⌃P` | Move Quick Switcher selection |
| `↵` | Open selected result |
| `esc` | Dismiss overlay |
| `⌘Q` | Quit (prompts when there are unsaved edits) |

## Data

```
~/Library/Application Support/Shelfmark/
├── library.json   # folders, tracked files, multi-folder membership
├── session.json   # open tabs, active tab, modes, window frame, recent documents
└── settings.json  # persisted theme preference and reading size
```

Shelfmark never moves, renames, or deletes Markdown files. Virtual organization is metadata only. JSON writes use temp-file + rename so a crash cannot corrupt the library or session.

## Performance

GPUI draws the interface and text through Metal, with no DOM, WebView, or JS bridge. A typical warm launch with a restored session reaches the first window in roughly 350 ms on Apple silicon; the very first launch after installation is slower.

Run your own measurement:

```bash
pkill -x Shelfmark || true
time open -a "$PWD/dist/Shelfmark.app"
```

## Project layout

```
src/
├── main.rs           window, startup theme, keybindings
├── menu.rs           native macOS menu bar
├── app.rs            view state, tabs, sidebar, editor, switcher, persistence
├── app/
│   ├── content.rs    preview/editor pane and Markdown rendering helpers
│   ├── header.rs     titlebar, tabs, and toolbar controls
│   ├── overlays.rs   Quick Switcher, rename, and confirmation overlays
│   ├── settings.rs   Settings dialog, theme and reading-size persistence
│   ├── sidebar.rs    folder tree, file rows, drag and drop, context menus
│   └── status.rs     status bar
├── platform.rs       Finder open queues, unsaved/quit signals
├── export.rs         print-oriented Markdown → HTML renderer
├── print.rs          PDF export and system print entry points
├── print/
│   └── mac.rs        AppKit HTML ➜ paginated PDF / print bridge
├── fuzzy.rs          Quick Switcher scorer
├── logo.rs           embedded in-app logo
├── store.rs          library/session/settings JSON model
└── theme.rs          warm-neutral Stitch palette, light and dark
resources/            canonical AppIcon vector + rendered app icon PNGs (logo: src/logo.rs)
scripts/              release packaging, GitHub setup, and debug bundle runner
tools/                vector icon renderer
```

## Documentation and community

- [Contributing](CONTRIBUTING.md) — setup, checks, and pull request expectations
- [Process](docs/PROCESS.md) — issue flow, definitions of ready/done, labels, and merge rules
- [Code of Conduct](CODE_OF_CONDUCT.md)
- [Security policy](SECURITY.md) — how to report a vulnerability privately
- [Changelog](CHANGELOG.md)
- [Architecture](docs/ARCHITECTURE.md) — modules, data model, persistence, and threading
- [Releasing](docs/RELEASING.md) — signing, notarizing, and publishing a build
- [Roadmap](docs/ROADMAP.md)
- [Privacy](docs/PRIVACY.md) — no network, no telemetry, all data local
- [Third-party notices](THIRD_PARTY_NOTICES.md)
- [License](LICENSE) (MIT)

## License

Shelfmark is released under the [MIT License](LICENSE). That covers the application source together with the bundled assets in this repository, including the app icon and screenshots.

GPUI and GPUI Kit remain Apache-2.0; see [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md). Every dependency that ships with the app is listed with its license text in [THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md), which is generated from `Cargo.lock` with `cargo-about`. CI keeps that file in sync and gates the dependency graph with `cargo-deny` using the policy in [deny.toml](deny.toml).
