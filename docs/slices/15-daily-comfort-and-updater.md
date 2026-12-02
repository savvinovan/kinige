# Slice 15 — Daily Comfort & Auto-Updater (`v0.15.0`)

## Goal

Combine everyday writing/navigation quality-of-life improvements (PRD §2.3, §5, §7, §12.3, ADR-0003) with a signed built-in auto-updater backed by GitHub Releases.

## Scope

1. **Markdown Composer Shortcuts & List Auto-Continuation**
   - In both `Composer` and `MessageEditor`, support keyboard formatting shortcuts (`⌘B` / `Ctrl+B` bold, `⌘I` / `Ctrl+I` italic, `⌘E` / `Ctrl+E` inline code, `⌘⇧X` / `Ctrl+Shift+X` strikethrough, `⌘K` / `Ctrl+K` link) mapped by physical key `event.code` so Russian layouts work seamlessly; ignore during IME composition.
   - On `Shift+Enter` outside open code fences, auto-continue bullet lists (`- `, `* `, `+ `), checklists (`- [ ] `, `- [x] ` → `- [ ] `), and numbered lists (`N. ` → `(N+1). `); pressing `Shift+Enter` on an empty list marker removes the marker and exits the list.

2. **Smart Views: Favorites & Tasks (All Chats)**
   - Store method `list_smart_entries(kind, limit)` (`Favorites`, `TasksOpen`, `TasksDone`, `TasksAll`) returns live entries across all non-trashed chats with chat metadata plus `favorites_count` and `open_tasks_count` in one read transaction.
   - Main-window command `list_smart_entries`.
   - Sidebar navigation rows ("Favorites" and "Tasks", plus compact rail icons) open an in-window Smart View pane with task filter pills (Open / Done / All), one-click task completion toggle, unfavorite toggle, and click-to-open in the entry's chat.

3. **Pinned Messages in a Chat**
   - Uses the existing `message.pinned_at` column and `flags.pinned_at` synced group (`sv = 1`, zero schema migration, full E2EE sync compatibility).
   - Add `MessageFlag::Pinned` (`FlagChange::Pinned(bool)`) to `set_message_flag`, expose optional `pinned_at` on `MessageView`, and add `list_pinned_messages(chat_id)` (newest-pinned first, capped at 50) as a main-window command.
   - Add "Pin" / "Unpin" to `MessageMenu`, subtle pin indicator on pinned bubbles, and a Telegram-style `PinnedBar` above the feed when a chat has pinned entries (click cycles through pinned entries and jumps to each in the feed; unpin action on the right).

4. **Forest Undergrowth from Rereading (PRD §2.3)**
   - Optional `undergrowth: u8` (`0..=3`, omitted when `0`) on `ForestDay`.
   - Derived in `Store::get_forest_year` from three non-punishing signals: favorited entries on that day, replies written on a later/different day targeting an entry of that day, and local reread dates recorded in `app_setting.forest_reread_days` (capped at 2000 dates, zero migration, local-only).
   - Main-window command `record_forest_reread(date)` called when opening an entry from Search, "On this day", Random Entry, or Smart Views.
   - Rendered as delicate seasonal undergrowth tufts/blossoms around the tree base on the Canvas 2D board (using only existing `SeasonColors` tokens), subtle highlight on `ForestStrip`, and "revisited" label on `DayCard`.

5. **Built-in Auto-Updater (`tauri-plugin-updater` + GitHub Releases)**
   - Uses `tauri-plugin-updater` 2.x with Ed25519 signature verification (`pubkey` in `tauri.conf.json`, private key in GitHub Actions Secrets per ADR-0003).
   - No JS plugin permissions; two main-window-only async commands (`check_for_update`, `install_update`) plus `update-download-progress` counts-only event.
   - Explicit user-triggered check in `AboutDialog` (no silent outbound network calls at startup).
   - `release.yml` + `scripts/build-app.sh` + `scripts/build-windows.sh` enable `createUpdaterArtifacts` only when `TAURI_SIGNING_PRIVATE_KEY` is present, upload signed updater artifacts (`.app.tar.gz`, `.sig`), and publish `latest.json` on the GitHub Release.

## Non-Goals

- Apple Developer ID signing and notarization (deferred until Developer Program enrollment; ad-hoc builds update via Ed25519-signed updater archives without re-triggering browser quarantine).
- Windows MCP named pipes and Linux packaging.
- Syncing local `forest_reread_days`.

## Security & Invariants

- All new IPC commands (`list_smart_entries`, `list_pinned_messages`, `record_forest_reread`, `check_for_update`, `install_update`) belong exclusively to `MAIN_COMMANDS` (denied to `capture` and `settings`).
- Private signing keys never touch git, logs, or workspace files.
- No private user text, paths, or error payload details reach logs.
- Every modified or created source file stays `<= 400` lines (`pre-pr-check.py`).
