#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

usage() {
  cat <<EOF
Usage: ./scripts/bundle.sh [--app-only | --dmg-only] [--help]

Builds dist/Shelfmark.app and dist/Shelfmark-<version>.dmg.

  (no flags)   Build the release binary, the app bundle, and the DMG.
  --app-only   Build and sign the app bundle only; never creates a DMG.
  --dmg-only   Package the existing dist/Shelfmark.app into a DMG; never
               builds or signs.
  -h, --help   Show this message.

Environment:
  SHELFMARK_BINARY=<path>        Use an existing binary instead of running cargo build.
  SHELFMARK_SIGN_ID=<identity>   codesign identity (default: "-", ad-hoc signing).
  SHELFMARK_BUILD_NUMBER=<n>     CFBundleVersion (default: \$GITHUB_RUN_NUMBER or 1).
EOF
}

APP_ONLY=0
DMG_ONLY=0

while [[ $# -gt 0 ]]; do
  case "$1" in
    --app-only) APP_ONLY=1 ;;
    --dmg-only) DMG_ONLY=1 ;;
    -h|--help) usage; exit 0 ;;
    *)
      echo "Unknown argument: $1" >&2
      usage >&2
      exit 2
      ;;
  esac
  shift
done

if [[ "$APP_ONLY" -eq 1 && "$DMG_ONLY" -eq 1 ]]; then
  echo "--app-only and --dmg-only are mutually exclusive." >&2
  usage >&2
  exit 2
fi

VERSION="$(awk -F'"' '/^version = / { print $2; exit }' Cargo.toml)"
if [[ -z "$VERSION" ]]; then
  echo "Could not read the package version from Cargo.toml" >&2
  exit 1
fi

BUILD_NUMBER="${SHELFMARK_BUILD_NUMBER:-${GITHUB_RUN_NUMBER:-1}}"
if [[ ! "$BUILD_NUMBER" =~ ^[0-9]+$ ]]; then
  echo "Invalid build number '$BUILD_NUMBER': CFBundleVersion must contain digits only." >&2
  exit 1
fi

SIGN_ID="${SHELFMARK_SIGN_ID:--}"

APP="dist/Shelfmark.app"
DMG_PATH="dist/Shelfmark-${VERSION}.dmg"

bundle_app() {
  local binary="${SHELFMARK_BINARY:-}"

  if [[ -n "$binary" ]]; then
    if [[ ! -f "$binary" ]]; then
      echo "SHELFMARK_BINARY does not exist: $binary" >&2
      exit 1
    fi
  else
    cargo build --release
    binary="target/release/shelfmark"
  fi

  if [[ ! -f resources/AppIcon.icns || ! -f resources/AppIcon-1024.png ]]; then
    echo "Missing icon assets. Run: ./tools/render-icon.sh" >&2
    exit 1
  fi

  # Replace only the app bundle. Other dist artifacts (screenshots archive,
  # previous DMGs, ...) must survive a rebuild.
  rm -rf "$APP"
  mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"

  cp "$binary" "$APP/Contents/MacOS/Shelfmark"
  cp resources/AppIcon.icns "$APP/Contents/Resources/AppIcon.icns"

  cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleExecutable</key><string>Shelfmark</string>
  <key>CFBundleIdentifier</key><string>com.balveerdhanoriya.shelfmark</string>
  <key>CFBundleName</key><string>Shelfmark</string>
  <key>CFBundleDisplayName</key><string>Shelfmark</string>
  <key>CFBundleIconFile</key><string>AppIcon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>${VERSION}</string>
  <key>CFBundleVersion</key><string>${BUILD_NUMBER}</string>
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

  if [[ "$SIGN_ID" == "-" ]]; then
    codesign --force --deep --options runtime --sign - "$APP" >/dev/null
    echo "Signed ad-hoc (set SHELFMARK_SIGN_ID for a Developer ID)."
  else
    codesign --force --deep --options runtime --timestamp --sign "$SIGN_ID" "$APP"
  fi

  echo "Built:"
  echo "  $ROOT/$APP"
}

package_dmg() {
  if [[ ! -d "$APP" ]]; then
    echo "$APP not found. Run ./scripts/bundle.sh --app-only first." >&2
    exit 1
  fi

  local staging="dist/dmg-staging"
  rm -rf "$staging"
  mkdir -p "$staging"
  ditto "$APP" "$staging/Shelfmark.app"
  ln -s /Applications "$staging/Applications"
  hdiutil create -volname "Shelfmark" -srcfolder "$staging" -ov -format UDZO \
    "$DMG_PATH" >/dev/null
  rm -rf "$staging"

  echo "Built:"
  echo "  $ROOT/$DMG_PATH"
}

if [[ "$DMG_ONLY" -eq 0 ]]; then
  bundle_app
fi

if [[ "$APP_ONLY" -eq 0 ]]; then
  package_dmg
fi
