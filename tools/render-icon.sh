#!/usr/bin/env bash
# Render every icon asset from the canonical V2 vector source.
#
# Source of truth: resources/AppIcon.svg (1024x1024, transparent canvas).
# Outputs:
#   resources/AppIcon-1024.png           app icon (also used for the runtime Dock icon)
#   resources/AppIcon.iconset/           standard macOS icon sizes, rendered from the vector
#   resources/AppIcon.icns               compiled iconset for .app bundles
#   resources/AppIcon-512.png            in-app logo (the tiny slots crop it at runtime)
#
# Rendering uses a small native WebKit helper (tools/render-icon.swift) so the
# SVG's filters, soft shadows, and alpha survive. qlmanage was evaluated but
# flattens the transparent canvas onto white, which puts a white box behind the
# logo on dark surfaces.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

SOURCE="resources/AppIcon.svg"
ICONSET="resources/AppIcon.iconset"
TMP="$(mktemp -d "${TMPDIR:-/tmp}/shelfmark-icon.XXXXXX")"
trap 'rm -rf "$TMP"' EXIT

for tool in swiftc iconutil sips; do
  if ! command -v "$tool" >/dev/null 2>&1; then
    echo "Missing required tool: $tool" >&2
    exit 1
  fi
done

if [[ ! -f "$SOURCE" ]]; then
  echo "Missing vector source: $SOURCE" >&2
  exit 1
fi

# Guard against accidentally rendering the retired cream/charcoal book icon.
if ! grep -q '#F2A272' "$SOURCE" || ! grep -q '#C95E33' "$SOURCE" \
  || ! grep -q '#FFF6EA' "$SOURCE" || ! grep -q '#B9501F' "$SOURCE"; then
  echo "$SOURCE is not the canonical V2 artwork (missing V2 palette)." >&2
  exit 1
fi

HELPER="$TMP/render-icon"
swiftc -O tools/render-icon.swift -o "$HELPER"

# One high-resolution vector snapshot feeds every size, so all rasters share
# identical filters, colors, and alpha. 1024 is the largest required size.
MASTER_2X="$TMP/master@2x.png"
MASTER="$TMP/master-1024.png"
"$HELPER" "$SOURCE" 1024 "$MASTER_2X"
sips -z 1024 1024 "$MASTER_2X" --out "$MASTER" >/dev/null

assert_png() {
  local file="$1" size="$2"
  local width height alpha
  width="$(sips -g pixelWidth "$file" | awk '/pixelWidth/ {print $2}')"
  height="$(sips -g pixelHeight "$file" | awk '/pixelHeight/ {print $2}')"
  alpha="$(sips -g hasAlpha "$file" | awk '/hasAlpha/ {print $2}')"
  if [[ "$width" != "$size" || "$height" != "$size" || "$alpha" != "yes" ]]; then
    echo "Bad render: $file (${width}x${height}, alpha=${alpha})" >&2
    exit 1
  fi
}

# render <pixel-size> <output.png>
render_size() {
  local size="$1" output="$2"
  sips -z "$size" "$size" "$MASTER" --out "$output" >/dev/null
  assert_png "$output" "$size"
}

echo "Rendering app icon..."
render_size 1024 "resources/AppIcon-1024.png"

echo "Rendering iconset..."
rm -rf "$ICONSET"
mkdir -p "$ICONSET"
render_size 16   "$ICONSET/icon_16x16.png"
render_size 32   "$ICONSET/icon_16x16@2x.png"
render_size 32   "$ICONSET/icon_32x32.png"
render_size 64   "$ICONSET/icon_32x32@2x.png"
render_size 128  "$ICONSET/icon_128x128.png"
render_size 256  "$ICONSET/icon_128x128@2x.png"
render_size 256  "$ICONSET/icon_256x256.png"
render_size 512  "$ICONSET/icon_256x256@2x.png"
render_size 512  "$ICONSET/icon_512x512.png"
render_size 1024 "$ICONSET/icon_512x512@2x.png"

echo "Compiling AppIcon.icns..."
iconutil -c icns "$ICONSET" -o "resources/AppIcon.icns"

echo "Rendering in-app logo..."
render_size 512 "resources/AppIcon-512.png"

echo "Wrote:"
echo "  resources/AppIcon-1024.png"
echo "  resources/AppIcon.iconset/"
echo "  resources/AppIcon.icns"
echo "  resources/AppIcon-512.png"
