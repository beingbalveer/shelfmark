# Privacy

Shelfmark is a local-first macOS application. It does not have a server, an
account, or a cloud sync feature.

## Network

Shelfmark makes no network requests. It contains no HTTP client, no update
checker, and no remote logging.

Web links in a document open in your default browser. Clicking one asks macOS
to hand the URL to another application; the request is made by the browser, not
by Shelfmark.

## Telemetry

There is no telemetry, analytics, crash reporting, or usage tracking. Nothing
is sent anywhere, and there is no opt-in.

## What is stored

Shelfmark stores three JSON files in
`~/Library/Application Support/Shelfmark`:

- `library.json` — folder names and tree, and the paths of documents you have
  added to the library
- `session.json` — the paths of open tabs, the active tab, the preview/edit
  mode, and the window frame
- `settings.json` — theme preference, reading size, and sidebar width

Document **contents** are read into memory to render and edit them, but they are
not copied into these files. The library stores paths and folder membership
only.

Shelfmark never moves, renames, or deletes your Markdown files.

## Logs

Shelfmark does not write a log file today. If on-device logging is added, it
will stay local under `~/Library/Logs/Shelfmark`, rotate, and never record
document contents.

## Deleting your data

1. Quit Shelfmark.
2. Remove `~/Library/Application Support/Shelfmark`.
3. Delete `Shelfmark.app`.

Removing the application support folder resets the library, session, and
settings; your Markdown files are untouched.
