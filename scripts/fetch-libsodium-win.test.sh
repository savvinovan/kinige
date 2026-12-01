#!/usr/bin/env bash
# Control test for `scripts/fetch-libsodium-win.sh` (KINIG-143): proves that a tampered archive or signature is rejected before any file
# reaches `SODIUM_LIB_DIR`, and that missing arguments exit non-zero. Offline: serves local dummy files via `file://`.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
SCRIPT="$ROOT/scripts/fetch-libsodium-win.sh"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

# 1. Missing argument fails with usage error.
if bash "$SCRIPT" >/dev/null 2>&1; then
  echo "expected failure on missing destination argument" >&2
  exit 1
fi

# 2. Tampered archive served from a local URL must fail verification and leave destination empty.
SRC="$WORK/src"
DST="$WORK/dst"
mkdir -p "$SRC" "$DST"
printf 'not-libsodium' > "$SRC/libsodium-1.0.22-msvc.zip"
printf 'trusted comment: timestamp:0\tfile:libsodium-1.0.22-msvc.zip\thashed\n' > "$SRC/libsodium-1.0.22-msvc.zip.minisig"

if KINIGE_LIBSODIUM_BASE_URL="file://$SRC" bash "$SCRIPT" "$DST" >/dev/null 2>&1; then
  echo "expected SHA-256 verification to reject tampered archive" >&2
  exit 1
fi
if [ -e "$DST/libsodium-1.0.22-msvc.zip" ] || [ -e "$DST/libsodium-1.0.22-msvc.zip.minisig" ] || [ -e "$DST/unpacked" ]; then
  echo "tampered archive must not be placed or unpacked in destination" >&2
  exit 1
fi

# 3. Corrupted cached file in destination must be rejected and removed rather than trusted.
printf 'corrupt-cache' > "$DST/libsodium-1.0.22-msvc.zip"
printf 'corrupt-sig' > "$DST/libsodium-1.0.22-msvc.zip.minisig"
mkdir -p "$DST/unpacked"
if KINIGE_LIBSODIUM_BASE_URL="file://$SRC" bash "$SCRIPT" "$DST" >/dev/null 2>&1; then
  echo "expected corrupted cache + tampered upstream to fail" >&2
  exit 1
fi
if [ -e "$DST/libsodium-1.0.22-msvc.zip" ] || [ -e "$DST/libsodium-1.0.22-msvc.zip.minisig" ] || [ -e "$DST/unpacked" ]; then
  echo "corrupted cached files must be removed on failure" >&2
  exit 1
fi

echo "OK: fetch-libsodium-win.sh rejects tampered and corrupted archives"
