#!/usr/bin/env bash
# Regenerate the app icons from assets/app-icon/reportcraft.svg (original artwork, see
# ATTRIBUTION.md). The outputs are committed, so builds and packaging never need these tools.
#
# Needs one SVG renderer: resvg, rsvg-convert (librsvg) or ImageMagick 7 (`magick`, through its
# librsvg delegate). The Windows .ico and the macOS .icns come with their packaging (R7).
#
#   packaging/icons.sh
#
# Adapted from storytold/gridcraft packaging/icons.sh at 03dafaa5efd2a06a7d987f394dcdf5b35adc4fe1
# (Copyright (c) 2026 ArtCraft Team and the GridCraft contributors, MIT OR Apache-2.0).
# Changed: ReportCraft's names and app id, a choice of renderers, Linux sizes only.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
DIR="$ROOT/assets/app-icon"
SVG="$DIR/reportcraft.svg"
ID="io.github.etiennemonnier.reportcraft"

render() {
  local svg="$1" size="$2" out="$3"
  if command -v resvg >/dev/null; then
    resvg -w "$size" -h "$size" "$svg" "$out" </dev/null
  elif command -v rsvg-convert >/dev/null; then
    rsvg-convert -w "$size" -h "$size" -o "$out" "$svg"
  elif command -v magick >/dev/null; then
    # Drawn large, then reduced: small sizes keep their edges smooth. No dates in the file, so an
    # unchanged picture renders to the same bytes.
    magick -background none -density 384 "$svg" -resize "${size}x${size}" -depth 8 -strip \
      -define png:exclude-chunk=date,time "$out"
  else
    echo "error: no SVG renderer found (resvg, rsvg-convert or magick)" >&2
    exit 1
  fi
  return
}

for s in 16 24 32 48 64 128 256 512; do
  mkdir -p "$DIR/hicolor/${s}x${s}/apps"
  render "$SVG" "$s" "$DIR/hicolor/${s}x${s}/apps/$ID.png"
done
mkdir -p "$DIR/hicolor/scalable/apps"
cp "$SVG" "$DIR/hicolor/scalable/apps/$ID.svg"

echo "icons written to $DIR"
