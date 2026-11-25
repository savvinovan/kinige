#!/usr/bin/env bash
# The account panel in the real macOS window, using only a fresh runner profile and synthetic form inputs.
# Run on GitHub with gh workflow run screens.yml --ref <branch> -f slice=11.
set -u
REPO="$(cd "$(dirname "$0")/../.." && pwd)"
K="${K:-${RUNNER_TEMP:-/tmp}/kinige-screens}"
APP="$K/Kinige.app"
OUT="${OUT:-$REPO/docs/screens/11}"
SOURCE_APP="${1:?usage: $0 <path to the built Kinige.app>}"
DRIVER=1
# shellcheck source=lib.sh
. "$REPO/scripts/screens/lib.sh"

rm -f "$OUT"/*.png "$OUT"/*.txt
rm -rf "$K/data" "$K/mirror"
mkdir -p "$K/data" "$K/mirror"
"$REPO/scripts/check-test-hooks.sh" "$REPO/web/dist" --binary "$SOURCE_APP/Contents/MacOS/kinige" --expect screens-driver \
  || { fail 'the screens driver is not in the build'; exit 1; }

prepare_app "$SOURCE_APP"
launch_window
wait_for_window
if wait_name 'Profile:' 3000; then
  PROFILE='Profile:'; ACCOUNT='Account and sync'; SERVER='Kinige server address'
  LOGIN='Login'; PASSWORD='Password'; SIGN_IN='Sign in'
  ADDRESS_ERROR="Enter the Kinige server's HTTPS address."
elif wait_name 'Профиль:' 3000; then
  PROFILE='Профиль:'; ACCOUNT='Аккаунт и синхронизация'; SERVER='Адрес сервера Kinige'
  LOGIN='Логин'; PASSWORD='Пароль'; SIGN_IN='Войти'
  ADDRESS_ERROR='Введите HTTPS-адрес сервера Kinige.'
else
  fail 'the profile button never appeared'
  exit 1
fi

open_account() {
  focus_on "$PROFILE" button
  drive main '{"kind":"key","key":"ArrowDown"}' || return 1
  wait_name "$ACCOUNT" 5000 '' menuitem || { fail 'the profile menu has no account action'; return 1; }
  drive main "{\"kind\":\"press\",$(driver_query "$ACCOUNT" menuitem)}" || return 1
  wait_name "$ACCOUNT" 5000 '' dialog || { fail 'the account dialog did not open'; return 1; }
  for label in "$SERVER" "$LOGIN" "$PASSWORD" "$SIGN_IN"; do
    has "$label" || { fail "the account dialog is missing $label"; return 1; }
  done
}

type_value() {
  drive_raw main "{\"kind\":\"type\",$(driver_query "$1"),\"text\":\"$(json_escape "$2")\"}" \
    || { fail "could not fill $1"; return 1; }
}

open_account || exit 1
shoot 01-account-normal
# The Rust client refuses an HTTP address before making any network request.
type_value "$SERVER" 'http://127.0.0.1:1' || exit 1
type_value "$LOGIN" 'screens-demo' || exit 1
type_value "$PASSWORD" 'screens-fixture-only' || exit 1
drive main "{\"kind\":\"press\",$(driver_query "$SIGN_IN" button)}" || exit 1
wait_name "$ADDRESS_ERROR" 5000 || { fail 'the account dialog did not report the refused HTTP address'; exit 1; }
shoot 02-account-address-error

drive main '{"kind":"key","key":"Escape"}' || exit 1
wait_name "$ACCOUNT" 5000 gone dialog || { fail 'Escape did not close the account dialog'; exit 1; }
set_text_size large || exit 1
open_account || exit 1
focus_on "$SERVER"
shoot 03-account-large-keyboard-focus
finish
