#!/usr/bin/env bash
# Assembles Quark.app (and optionally Quark-<version>-aarch64.dmg + SHA256SUMS.txt).
#
# Environment variables:
#   QUARK_BIN            Path to compiled release binary (default: target/release/quark)
#   QUARK_OUT_DIR        Output directory (default: target/packaging)
#   QUARK_SIGN_IDENTITY  codesign identity (default: "-" for local ad-hoc signing)
#   QUARK_ARCH           Architecture suffix for DMG name (default: aarch64)
set -euo pipefail

BUNDLE_ONLY=0
if [[ "${1:-}" == "--bundle-only" ]]; then
  BUNDLE_ONLY=1
fi

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/../.." && pwd)"

QUARK_BIN="${QUARK_BIN:-$REPO_ROOT/target/release/quark}"
QUARK_OUT_DIR="${QUARK_OUT_DIR:-$REPO_ROOT/target/packaging}"
QUARK_SIGN_IDENTITY="${QUARK_SIGN_IDENTITY:--}"
QUARK_ARCH="${QUARK_ARCH:-aarch64}"

if [[ ! -x "$QUARK_BIN" ]]; then
  echo "Error: release binary not found or not executable: $QUARK_BIN" >&2
  echo "Run 'make build-mac' first." >&2
  exit 1
fi

VERSION="$(awk '
  /^\[workspace\.package\]/ { in_ws = 1; next }
  /^\[/ { in_ws = 0 }
  in_ws && /^version[[:space:]]*=/ {
    gsub(/^[^"]*"|".*$/, "", $0)
    print $0
    exit
  }
' "$REPO_ROOT/Cargo.toml")"

if [[ -z "$VERSION" ]]; then
  echo "Error: could not read workspace version from $REPO_ROOT/Cargo.toml" >&2
  exit 1
fi

APP_BUNDLE="$QUARK_OUT_DIR/Quark.app"
CONTENTS_DIR="$APP_BUNDLE/Contents"
MACOS_DIR="$CONTENTS_DIR/MacOS"
RESOURCES_DIR="$CONTENTS_DIR/Resources"

echo "==> Packaging Quark v${VERSION} (${QUARK_ARCH})"
rm -rf "$APP_BUNDLE"
mkdir -p "$MACOS_DIR" "$RESOURCES_DIR"

# 1. Copy release binary and compliance notices
cp "$QUARK_BIN" "$MACOS_DIR/quark"
chmod 755 "$MACOS_DIR/quark"
cp "$REPO_ROOT/LICENSE" "$RESOURCES_DIR/LICENSE"
cp "$REPO_ROOT/THIRD_PARTY_NOTICES.md" "$RESOURCES_DIR/THIRD_PARTY_NOTICES.md"

# 2. Generate Info.plist from template
sed "s/__VERSION__/${VERSION}/g" "$SCRIPT_DIR/Info.plist.template" > "$CONTENTS_DIR/Info.plist"

# 3. Generate Quark.icns from assets/quark_app_icon.svg
"$SCRIPT_DIR/generate_icns.sh" "$REPO_ROOT/assets/quark_app_icon.svg" "$RESOURCES_DIR/Quark.icns"

# 4. Code-sign Quark.app (ad-hoc by default; Developer ID + Hardened Runtime when configured)
if [[ "$QUARK_SIGN_IDENTITY" == "-" ]]; then
  echo "==> Ad-hoc signing $APP_BUNDLE"
  codesign --force --sign - "$APP_BUNDLE"
else
  echo "==> Signing $APP_BUNDLE with Developer ID ($QUARK_SIGN_IDENTITY)"
  codesign --force --options runtime --timestamp \
    --entitlements "$SCRIPT_DIR/entitlements.plist" \
    --sign "$QUARK_SIGN_IDENTITY" \
    "$APP_BUNDLE"
fi

echo "==> Verifying code signature"
codesign --verify --deep --strict --verbose=2 "$APP_BUNDLE"

if [[ "$BUNDLE_ONLY" -eq 1 ]]; then
  echo "==> Bundle ready: $APP_BUNDLE"
  exit 0
fi

# 5. Build read-only compressed DMG with /Applications symlink
DMG_NAME="Quark-${VERSION}-${QUARK_ARCH}.dmg"
DMG_PATH="$QUARK_OUT_DIR/$DMG_NAME"
STAGING_DIR="$(mktemp -d)"
trap 'rm -rf "$STAGING_DIR"' EXIT

cp -R "$APP_BUNDLE" "$STAGING_DIR/Quark.app"
ln -s /Applications "$STAGING_DIR/Applications"

rm -f "$DMG_PATH"
echo "==> Creating $DMG_PATH"
hdiutil create \
  -volname "Quark" \
  -srcfolder "$STAGING_DIR" \
  -ov \
  -format UDZO \
  "$DMG_PATH" >/dev/null

if [[ "$QUARK_SIGN_IDENTITY" != "-" ]]; then
  echo "==> Signing $DMG_PATH with Developer ID"
  codesign --force --timestamp --sign "$QUARK_SIGN_IDENTITY" "$DMG_PATH"
fi

# 6. Generate SHA256SUMS.txt
(
  cd "$QUARK_OUT_DIR"
  shasum -a 256 "$DMG_NAME" > SHA256SUMS.txt
)

echo "==> Artifacts ready:"
echo "    App:      $APP_BUNDLE"
echo "    DMG:      $DMG_PATH"
echo "    Checksum: $QUARK_OUT_DIR/SHA256SUMS.txt"
cat "$QUARK_OUT_DIR/SHA256SUMS.txt"
