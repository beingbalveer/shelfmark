#!/usr/bin/env bash
# Build the debug binary and run it as a real .app bundle so LaunchServices,
# the Dock, and the app switcher show the Shelfmark icon.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

VERSION="$(awk -F'"' '/^version = / { print $2; exit }' Cargo.toml)"
if [[ -z "$VERSION" ]]; then
  echo "Could not read the package version from Cargo.toml" >&2
  exit 1
fi

APP="target/debug/Shelfmark.app"

cargo build

if [[ ! -f resources/AppIcon.icns ]]; then
  echo "Missing resources/AppIcon.icns. Run: ./tools/render-icon.sh" >&2
  exit 1
fi

# Rebuild only the bundle, never the whole target directory.
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"

cp target/debug/shelfmark "$APP/Contents/MacOS/Shelfmark"
cp resources/AppIcon.icns "$APP/Contents/Resources/AppIcon.icns"

cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleExecutable</key><string>Shelfmark</string>
  <key>CFBundleIdentifier</key><string>com.balveerdhanoriya.markshelf.debug</string>
  <key>CFBundleName</key><string>Shelfmark</string>
  <key>CFBundleDisplayName</key><string>Shelfmark</string>
  <key>CFBundleIconFile</key><string>AppIcon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>${VERSION}</string>
  <key>CFBundleVersion</key><string>1</string>
  <key>LSMinimumSystemVersion</key><string>14.0</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>LSApplicationCategoryType</key><string>public.app-category.productivity</string>
</dict>
</plist>
PLIST

codesign --force --deep --sign - "$APP" >/dev/null 2>&1

echo "Launching $ROOT/$APP"
if [[ $# -gt 0 ]]; then
  open "$APP" --args "$@"
else
  open "$APP"
fi
