#!/usr/bin/env bash
# Generates Quark.icns from assets/quark_app_icon.svg with true RGBA transparency.
set -euo pipefail

if [[ $# -ne 2 ]]; then
  echo "Usage: $0 <input-svg> <output-icns>" >&2
  exit 1
fi

INPUT_SVG="$1"
OUTPUT_ICNS="$2"

if [[ ! -f "$INPUT_SVG" ]]; then
  echo "Error: input SVG not found: $INPUT_SVG" >&2
  exit 1
fi

WORK_DIR="$(mktemp -d)"
trap 'rm -rf "$WORK_DIR"' EXIT

BASE_PNG="$WORK_DIR/icon_1024.png"
ICONSET_DIR="$WORK_DIR/Quark.iconset"
mkdir -p "$ICONSET_DIR"

if command -v rsvg-convert >/dev/null 2>&1; then
  rsvg-convert -w 1024 -h 1024 "$INPUT_SVG" -o "$BASE_PNG"
else
  # Use native AppKit NSImage/NSBitmapImageRep instead of qlmanage, because
  # qlmanage thumbnails paint an opaque white background behind SVGs.
  swift - "$INPUT_SVG" "$BASE_PNG" <<'SWIFT'
import AppKit
import Foundation

let args = CommandLine.arguments
let inputUrl = URL(fileURLWithPath: args[1])
let outputUrl = URL(fileURLWithPath: args[2])

guard let image = NSImage(contentsOf: inputUrl) else {
    fputs("Error: failed to load SVG via NSImage: \(inputUrl.path)\n", stderr)
    exit(1)
}

let size = NSSize(width: 1024, height: 1024)
guard let rep = NSBitmapImageRep(
    bitmapDataPlanes: nil,
    pixelsWide: 1024,
    pixelsHigh: 1024,
    bitsPerSample: 8,
    samplesPerPixel: 4,
    hasAlpha: true,
    isPlanar: false,
    colorSpaceName: .deviceRGB,
    bytesPerRow: 0,
    bitsPerPixel: 0
) else {
    fputs("Error: failed to allocate RGBA bitmap\n", stderr)
    exit(1)
}

NSGraphicsContext.saveGraphicsState()
NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)
NSColor.clear.set()
NSRect(origin: .zero, size: size).fill()
image.draw(
    in: NSRect(origin: .zero, size: size),
    from: .zero,
    operation: .sourceOver,
    fraction: 1.0
)
NSGraphicsContext.restoreGraphicsState()

guard let pngData = rep.representation(using: .png, properties: [:]) else {
    fputs("Error: failed to encode PNG\n", stderr)
    exit(1)
}
try pngData.write(to: outputUrl)
SWIFT
fi

for size in 16 32 128 256 512; do
  sips -z "$size" "$size" "$BASE_PNG" --out "$ICONSET_DIR/icon_${size}x${size}.png" >/dev/null
  double=$((size * 2))
  sips -z "$double" "$double" "$BASE_PNG" --out "$ICONSET_DIR/icon_${size}x${size}@2x.png" >/dev/null
done

mkdir -p "$(dirname "$OUTPUT_ICNS")"
iconutil -c icns "$ICONSET_DIR" -o "$OUTPUT_ICNS"
echo "Generated $OUTPUT_ICNS"
