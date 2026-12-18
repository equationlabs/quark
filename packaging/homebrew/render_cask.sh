#!/usr/bin/env bash
# Renders Casks/quark.rb from packaging/homebrew/quark.rb.template using the
# workspace version in Cargo.toml and the DMG SHA-256 from SHA256SUMS.txt.
#
# Environment variables:
#   QUARK_VERSION        Override SemVer (default: read from Cargo.toml)
#   QUARK_SHA256         Override 64-hex SHA-256 (default: read from QUARK_CHECKSUMS_FILE)
#   QUARK_CHECKSUMS_FILE Path to SHA256SUMS.txt (default: target/packaging/SHA256SUMS.txt)
#   QUARK_CASK_OUT       Output path (default: target/packaging/Casks/quark.rb)
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/../.." && pwd)"

QUARK_CHECKSUMS_FILE="${QUARK_CHECKSUMS_FILE:-$REPO_ROOT/target/packaging/SHA256SUMS.txt}"
QUARK_CASK_OUT="${QUARK_CASK_OUT:-$REPO_ROOT/target/packaging/Casks/quark.rb}"

VERSION="${QUARK_VERSION:-}"
if [[ -z "$VERSION" ]]; then
  VERSION="$(awk '
    /^\[workspace\.package\]/ { in_ws = 1; next }
    /^\[/ { in_ws = 0 }
    in_ws && /^version[[:space:]]*=/ {
      gsub(/^[^"]*"|".*$/, "", $0)
      print $0
      exit
    }
  ' "$REPO_ROOT/Cargo.toml")"
fi

if [[ ! "$VERSION" =~ ^[0-9]+\.[0-9]+\.[0-9]+([-.][0-9A-Za-z.]+)?$ ]]; then
  echo "Error: invalid SemVer version: '$VERSION'" >&2
  exit 1
fi

SHA256="${QUARK_SHA256:-}"
if [[ -z "$SHA256" ]]; then
  if [[ ! -f "$QUARK_CHECKSUMS_FILE" ]]; then
    echo "Error: checksums file not found: $QUARK_CHECKSUMS_FILE" >&2
    echo "Run 'make dmg-mac' first or set QUARK_SHA256 explicitly." >&2
    exit 1
  fi
  SHA256="$(awk '/-aarch64\.dmg$/ { print $1; exit }' "$QUARK_CHECKSUMS_FILE")"
fi

if [[ ! "$SHA256" =~ ^[0-9a-fA-F]{64}$ ]]; then
  echo "Error: invalid SHA-256 digest: '$SHA256'" >&2
  exit 1
fi

mkdir -p "$(dirname "$QUARK_CASK_OUT")"
sed \
  -e "s/__VERSION__/${VERSION}/g" \
  -e "s/__SHA256__/${SHA256}/g" \
  "$SCRIPT_DIR/quark.rb.template" > "$QUARK_CASK_OUT"

ruby -c "$QUARK_CASK_OUT" >/dev/null
echo "Rendered and syntax-checked Homebrew Cask: $QUARK_CASK_OUT (v${VERSION})"
