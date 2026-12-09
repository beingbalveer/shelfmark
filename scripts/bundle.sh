#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

VERSION="$(awk -F'"' '/^version = / { print $2; exit }' Cargo.toml)"
if [[ -z "$VERSION" ]]; then
  echo "Could not read the package version from Cargo.toml" >&2
  exit 1
fi

cargo build --release

if [[ ! -f resources/AppIcon.icns || ! -f resources/AppIcon-1024.png ]]; then
  echo "Missing icon assets. Run: ./tools/render-icon.sh" >&2
  exit 1
fi

APP="dist/Shelfmark.app"
# Replace only the app bundle. Other dist artifacts (screenshots archive,
# previous DMGs, ...) must survive a rebuild.
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"

cp target/release/shelfmark "$APP/Contents/MacOS/Shelfmark"
cp resources/AppIcon.icns "$APP/Contents/Resources/AppIcon.icns"

cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleExecutable</key><string>Shelfmark</string>
  <key>CFBundleIdentifier</key><string>com.balveerdhanoriya.markshelf</string>
  <key>CFBundleName</key><string>Shelfmark</string>
  <key>CFBundleDisplayName</key><string>Shelfmark</string>
  <key>CFBundleIconFile</key><string>AppIcon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>${VERSION}</string>
  <key>CFBundleVersion</key><string>1</string>
  <key>LSMinimumSystemVersion</key><string>14.0</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>LSApplicationCategoryType</key><string>public.app-category.productivity</string>
  <key>CFBundleDocumentTypes</key>
  <array>
    <dict>
      <key>CFBundleTypeName</key><string>Markdown Document</string>
      <key>CFBundleTypeRole</key><string>Viewer</string>
      <key>LSHandlerRank</key><string>Alternate</string>
      <key>LSItemContentTypes</key>
      <array><string>net.daringfireball.markdown</string></array>
      <key>CFBundleTypeExtensions</key>
      <array>
        <string>md</string><string>markdown</string><string>mdown</string><string>mkd</string>
      </array>
    </dict>
  </array>
  <key>UTImportedTypeDeclarations</key>
  <array>
    <dict>
      <key>UTTypeIdentifier</key><string>net.daringfireball.markdown</string>
      <key>UTTypeDescription</key><string>Markdown Document</string>
      <key>UTTypeConformsTo</key><array><string>public.plain-text</string></array>
      <key>UTTypeTagSpecification</key>
      <dict>
        <key>public.filename-extension</key>
        <array>
          <string>md</string><string>markdown</string><string>mdown</string><string>mkd</string>
        </array>
        <key>public.mime-type</key><array><string>text/markdown</string></array>
      </dict>
    </dict>
  </array>
</dict>
</plist>
PLIST

codesign --force --deep --options runtime --sign - "$APP" >/dev/null 2>&1

STAGING="dist/dmg-staging"
mkdir -p "$STAGING"
ditto "$APP" "$STAGING/Shelfmark.app"
ln -s /Applications "$STAGING/Applications"
hdiutil create -volname "Shelfmark" -srcfolder "$STAGING" -ov -format UDZO \
  "dist/Shelfmark-${VERSION}.dmg" >/dev/null
rm -rf "$STAGING"

echo "Built:"
echo "  $ROOT/$APP"
echo "  $ROOT/dist/Shelfmark-${VERSION}.dmg"
