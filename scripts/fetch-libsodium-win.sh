#!/usr/bin/env bash
# Download and verify the pinned Windows prebuilt libsodium archive for `SODIUM_DIST_DIR` (KINIG-143, ADR-0018).
#
# Why: `libsodium-sys-stable` 1.24.4 on Windows downloads `libsodium-1.0.22-stable-msvc.zip` over plain HTTP at build time and verifies
# only the minisign signature, not the file name, timestamp or content hash. Setting `SODIUM_DIST_DIR` makes its build script read
# strictly from disk without touching the network while still running its own minisign verification against Frank Denis's key.
#
# We fetch the immutable tagged `1.0.22-RELEASE` MSVC archive from GitHub Releases (signed by the same minisign key, same `v143` static
# layout) rather than the rolling `-stable` snapshot, verify the exact SHA-256 of both the archive and its `.minisig`, verify the
# trusted comment names `libsodium-1.0.22-msvc.zip`, and store them under the filenames `libsodium-sys-stable` expects.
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

# Filenames `libsodium-sys-stable` 1.24.4 opens inside `SODIUM_DIST_DIR`.
TARGET_ZIP="$DEST/libsodium-1.0.22-stable-msvc.zip"
TARGET_SIG="$DEST/libsodium-1.0.22-stable-msvc.zip.minisig"

sha256_file() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | awk '{print tolower($1)}'
  else
    shasum -a 256 "$1" | awk '{print tolower($1)}'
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

mkdir -p "$DEST"

# Reuse already-verified files when cached on disk.
if [ -f "$TARGET_ZIP" ] && [ -f "$TARGET_SIG" ]; then
  if verify_pair "$TARGET_ZIP" "$TARGET_SIG" 2>/dev/null; then
    exit 0
  fi
  rm -f "$TARGET_ZIP" "$TARGET_SIG"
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

mv "$TMP_ZIP" "$TARGET_ZIP"
mv "$TMP_SIG" "$TARGET_SIG"
trap - EXIT
