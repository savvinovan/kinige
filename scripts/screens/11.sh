#!/usr/bin/env bash
# Account and sync inside the Settings window on the real macOS runner, using only a fresh profile and synthetic form inputs.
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
in_main
if wait_name 'Profile:' 3000; then
  PROFILE='Profile:'; ACCOUNT='Account and sync'; SERVER='Kinige server address'
  LOGIN='Login'; PASSWORD='Password'; SIGN_IN='Sign in'
  REGISTER='Create an account'; RECOVER='Recover an account'; NEW_PASSWORD='New password'
  PREVIOUS_WORDS='Previous 24 recovery words'
  ADDRESS_ERROR="Enter the Kinige server's HTTPS address."
elif wait_name 'Профиль:' 3000; then
  PROFILE='Профиль:'; ACCOUNT='Аккаунт и синхронизация'; SERVER='Адрес сервера Kinige'
  LOGIN='Логин'; PASSWORD='Пароль'; SIGN_IN='Войти'
  REGISTER='Создать аккаунт'; RECOVER='Восстановить аккаунт'; NEW_PASSWORD='Новый пароль'
  PREVIOUS_WORDS='Предыдущие 24 слова восстановления'
  ADDRESS_ERROR='Введите HTTPS-адрес сервера Kinige.'
else
  fail 'the profile button never appeared'
  exit 1
fi

open_account_in_settings() {
  in_main
  drive main '{"kind":"front"}' > /dev/null || return 1
  focus_on "$PROFILE" button
  drive main '{"kind":"key","key":"ArrowDown"}' || return 1
  wait_name "$ACCOUNT" 5000 '' menuitem || { fail 'the profile menu has no account action'; return 1; }
  drive main "{\"kind\":\"press\",$(driver_query "$ACCOUNT" menuitem)}" || return 1
  wait_for_settings || return 1
  in_settings
  local tries ready=0
  for tries in $(seq 1 30); do
    if drive_raw settings "{\"kind\":\"wait\",$(driver_query "$SERVER"),\"timeoutMs\":2000}"; then
      ready=1
      break
    fi
    sleep 1
  done
  [ "$ready" -eq 1 ] || { fail "the Settings window did not open on $ACCOUNT: $DRIVE_ERROR"; return 1; }
  for label in "$SERVER" "$LOGIN" "$PASSWORD" "$SIGN_IN"; do
    has "$label" || { fail "the sync settings page is missing $label"; return 1; }
  done
}

type_value() {
  drive_raw settings "{\"kind\":\"type\",$(driver_query "$1"),\"text\":\"$(json_escape "$2")\"}" \
    || { fail "could not fill $1"; return 1; }
}

open_account_in_settings || exit 1
shoot_settings 01-account-normal

open_credential_form() {
  in_settings
  wait_name "$1" 5000 '' button || { fail "the sync settings page has no $1 action"; return 1; }
  drive settings "{\"kind\":\"press\",$(driver_query "$1" button)}" || return 1
  wait_name "$1" 5000 '' dialog || { fail "the $1 dialog did not open"; return 1; }
  has "$NEW_PASSWORD" || { fail "the $1 dialog has no new password field"; return 1; }
}

open_credential_form "$REGISTER" || exit 1
shoot_settings 02-registration-normal
drive settings '{"kind":"key","key":"Escape"}' || exit 1
wait_name "$REGISTER" 5000 gone dialog || { fail 'Escape did not close the registration dialog'; exit 1; }

# The Rust client refuses an HTTP address before making any network request.
type_value "$SERVER" 'http://127.0.0.1:1' || exit 1
type_value "$LOGIN" 'screens-demo' || exit 1
type_value "$PASSWORD" 'screens-fixture-only' || exit 1
drive settings "{\"kind\":\"press\",$(driver_query "$SIGN_IN" button)}" || exit 1
wait_name "$ADDRESS_ERROR" 5000 || { fail 'the sync settings page did not report the refused HTTP address'; exit 1; }
shoot_settings 03-account-address-error

# Switch to large text, then reopen Account and sync via Profile menu to verify live settings-navigate too.
set_text_size large || exit 1
open_account_in_settings || exit 1
drive settings "{\"kind\":\"focus\",$(driver_query "$SERVER")}" || exit 1
shoot_settings 04-account-large-keyboard-focus
open_credential_form "$RECOVER" || exit 1
has "$PREVIOUS_WORDS" || { fail 'the recovery dialog has no previous words field'; exit 1; }
drive settings "{\"kind\":\"focus\",$(driver_query "$PREVIOUS_WORDS")}" || exit 1
shoot_settings 05-recovery-large-keyboard-focus
finish
