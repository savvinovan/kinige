#!/usr/bin/env bash
# Download, verify, and unpack the pinned Windows prebuilt libsodium archive for `SODIUM_LIB_DIR` (KINIG-143, ADR-0018).
#
# Why: `libsodium-sys-stable` 1.24.4 on Windows downloads `libsodium-1.0.22-stable-msvc.zip` over plain HTTP at build time and verifies
# only the minisign signature, not the file name, timestamp or content hash. Furthermore, its `SODIUM_DIST_DIR` mode requires a source
# `LATEST.tar.gz` before falling back to MSVC prebuilts. Setting `SODIUM_LIB_DIR` makes its build script link directly against our
# SHA-256-verified static `libsodium.lib` without touching the network or running `./configure`.
#
# We fetch the immutable tagged `1.0.22-RELEASE` MSVC archive and its `.minisig` from GitHub Releases, verify the exact SHA-256 of both
# files and the trusted comment naming `libsodium-1.0.22-msvc.zip`, unpack into `<dest-dir>/unpacked`, and print the static library path
# (`<dest-dir>/unpacked/libsodium/x64/Release/v143/static`) to stdout.
#
# Usage: scripts/fetch-libsodium-win.sh <dest-dir>
# Environment overrides (tests only):
#   KINIGE_LIBSODIUM_BASE_URL  base URL holding the archive and `.minisig`
set -euo pipefail

DEST="${1:-}"
if [ -z "$DEST" ]; then
  echo "usage: $0 <dest-dir>" >&2
  exit 2
fi

BASE_URL="${KINIGE_LIBSODIUM_BASE_URL:-https://github.com/jedisct1/libsodium/releases/download/1.0.22-RELEASE}"
UPSTREAM_ZIP="libsodium-1.0.22-msvc.zip"
UPSTREAM_SIG="${UPSTREAM_ZIP}.minisig"
EXPECTED_ZIP_SHA256="3e03a726fac4bc09cb61d8f29d658ef7a5eca0811de59082130414f7ca2e4279"
EXPECTED_SIG_SHA256="3210cf4d985f7b192bb8d5eb2ec7f481e0f47420f144cf1069921f714bfad1d1"

TARGET_ZIP="$DEST/$UPSTREAM_ZIP"
TARGET_SIG="$DEST/$UPSTREAM_SIG"
UNPACKED="$DEST/unpacked"
LIB_SUBDIR="libsodium/x64/Release/v143/static"
LIB_DIR="$UNPACKED/$LIB_SUBDIR"

sha256_file() {
  # Read via stdin so GNU `sha256sum` never prefixes `\` when the Windows path contains backslashes.
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum < "$1" | awk '{print tolower($1)}'
  else
    shasum -a 256 < "$1" | awk '{print tolower($1)}'
  fi
}

verify_pair() {
  local zip="$1" sig="$2"
  local got_zip got_sig
  got_zip="$(sha256_file "$zip")"
  if [ "$got_zip" != "$EXPECTED_ZIP_SHA256" ]; then
    echo "libsodium archive SHA-256 mismatch: got $got_zip, expected $EXPECTED_ZIP_SHA256" >&2
    return 1
  fi
  got_sig="$(sha256_file "$sig")"
  if [ "$got_sig" != "$EXPECTED_SIG_SHA256" ]; then
    echo "libsodium minisig SHA-256 mismatch: got $got_sig, expected $EXPECTED_SIG_SHA256" >&2
    return 1
  fi
  if ! grep -qF "file:${UPSTREAM_ZIP}" "$sig"; then
    echo "libsodium minisig trusted comment does not name ${UPSTREAM_ZIP}" >&2
    return 1
  fi
}

extract_zip() {
  local zip="$1" out="$2"
  if command -v unzip >/dev/null 2>&1; then
    unzip -oq "$zip" -d "$out"
  elif command -v python3 >/dev/null 2>&1; then
    python3 -m zipfile -e "$zip" "$out"
  else
    echo "neither unzip nor python3 is available to unpack ${zip}" >&2
    return 1
  fi
}

unpack_verified() {
  local zip="$1"
  local tmp_dir
  tmp_dir="$(mktemp -d "$DEST/.unpacked.XXXXXX")"
  if ! extract_zip "$zip" "$tmp_dir" || [ ! -f "$tmp_dir/$LIB_SUBDIR/libsodium.lib" ]; then
    rm -rf "$tmp_dir"
    echo "unpacked archive is missing $LIB_SUBDIR/libsodium.lib" >&2
    return 1
  fi
  rm -rf "$UNPACKED"
  mv "$tmp_dir" "$UNPACKED"
}

mkdir -p "$DEST"

# Reuse already-verified files when cached on disk.
if [ -f "$TARGET_ZIP" ] && [ -f "$TARGET_SIG" ]; then
  if verify_pair "$TARGET_ZIP" "$TARGET_SIG" 2>/dev/null; then
    if [ ! -f "$LIB_DIR/libsodium.lib" ]; then
      unpack_verified "$TARGET_ZIP"
    fi
    printf '%s\n' "$LIB_DIR"
    exit 0
  fi
  rm -rf "$TARGET_ZIP" "$TARGET_SIG" "$UNPACKED"
fi

TMP_ZIP="$(mktemp "$DEST/.libsodium.zip.XXXXXX")"
TMP_SIG="$(mktemp "$DEST/.libsodium.sig.XXXXXX")"
cleanup() {
  rm -f "$TMP_ZIP" "$TMP_SIG"
}
trap cleanup EXIT

curl -fsSL -A kinige-dev --retry 3 --retry-delay 2 "${BASE_URL}/${UPSTREAM_ZIP}" -o "$TMP_ZIP"
curl -fsSL -A kinige-dev --retry 3 --retry-delay 2 "${BASE_URL}/${UPSTREAM_SIG}" -o "$TMP_SIG"

verify_pair "$TMP_ZIP" "$TMP_SIG"
unpack_verified "$TMP_ZIP"

mv "$TMP_ZIP" "$TARGET_ZIP"
mv "$TMP_SIG" "$TARGET_SIG"
trap - EXIT

printf '%s\n' "$LIB_DIR"
