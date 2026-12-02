# Slice 14: Feed Power Features (`v0.14.0`)

## Goal

Upgrade everyday journaling in the main feed with five cohesive workflow improvements grounded in PRD §2.3 (P1) and §6:
1. **Telegram-style multi-select** for bulk delete (with undo), bulk move to another chat, and bulk copy.
2. **Reply to any entry in the feed** (context menu & hover action bar, reusing the existing reply strip, draft persistence, and quote rendering).
3. **Version History UI** to inspect past edits (`message_revision`) and restore any previous version cleanly (creating a new revision so restores remain reversible).
4. **Jump to Date** from day labels in the feed (reusing `CalendarDialog`) to jump straight to that day or nearest earlier entry in the open chat.
5. **Random Entry (`⌘R` / `Ctrl+R`)** weighted toward favorites and photo entries to resurface past memories.

## Scope & Contracts

### 1. Rust Domain & Store (`kinige-domain`, `kinige-store`)
- **`MessageView.has_revisions: Option<bool>`** (optional, omitted when `None`): populated from `EXISTS(SELECT 1 FROM message_revision v WHERE v.message_id = m.id)` so the UI shows "Version history" only on entries that have saved revisions.
- **`MessageRevisionView`** (`id`, `saved_at`, `reason`, `body_md`): parsed safely from `message_revision.snapshot_json` (`groups` -> `body` -> `body_md`) in `kinige-domain::history::snapshot_body_md`. Returned newest-first by `Store::list_message_revisions(id)` (capped at 200 rows; returns `MessageNotFound` if the message does not exist).
- **Atomic batch operations** (`MAX_BATCH_IDS = 500`, deduplicated preserving order, empty list -> `Ok(0)`):
  - `Store::delete_messages(ids, now)` / `Store::restore_messages(ids, now)`: single immediate SQLite transaction; skips missing or already-in-state entries, refuses `ReadOnly` entries, advances HLC per changed entry, writes sync outbox upserts, cancels pending sync purges on restore, and triggers automatic `DIRTY_WRITTEN` Markdown mirror updates.
  - `Store::move_messages(ids, target_chat_id, now)`: single immediate SQLite transaction; verifies target chat exists and is not deleted (`ChatNotFound`), refuses `ReadOnly` or trashed (`MessageInTrash`) entries, updates `placement` group with `base`/`supersedes` per ADR-0001 §3.4, writes sync outbox upserts, and marks both old and new `(chat_id, journal_date)` dirty for Markdown mirror.
- **`Store::date_jump_target(chat_id, journal_date) -> Result<Option<ForestTarget>, StoreError>`**: validates `journal_date` (`InvalidDate`), finds the first live entry on `journal_date` in `chat_id`, or if empty, the first live entry on the nearest earlier day (and if none earlier, nearest later day).
- **`Store::random_entry(chat_id: Option<&str>) -> Result<Option<ForestTarget>, StoreError>`**: selects a random live entry (in `chat_id` if provided, or across all non-deleted chats otherwise), weighting entries that are favorites or have live image attachments 3× over plain entries.

### 2. Tauri IPC & Capabilities (`src-tauri`)
- Six new `async` commands in `MAIN_COMMANDS` only (never exposed to `settings` or `capture`):
  - `delete_messages`, `restore_messages`, `move_messages`, `list_message_revisions`, `get_date_jump_target`, `get_random_entry`.
- Privacy: logs record only error categories — never entry IDs, text, revision bodies, or dates.
- Garbage inputs and cross-window ACL denials covered in `src-tauri/tests/ipc_settings.rs` and `src-tauri/tests/ipc_slice14.rs`.

### 3. Frontend UX (`web/src`)
- **Multi-select (`useSelection`, `SelectionBar`, `FeedRow`):**
  - Enter via "Select" in `MessageMenu` or `Cmd/Ctrl + click` on an entry row/bubble.
  - Click toggles an entry; `Shift + click` selects the contiguous range from the last anchor; `Esc` or switching chats clears selection.
  - Circular checkboxes on each row + subtle highlight on selected rows (strictly design tokens, zero raw CSS values).
  - Bottom `SelectionBar` replaces the composer while `selectedIds.size > 0`: count label, **Move to chat…** menu, **Copy** (joins bodies in chronological order), **Delete** (with undo toast `"Deleted N entries · Undo"`), and **Cancel**.
- **Reply in feed:** "Reply" action added to `MessageActions` hover bar and `MessageMenu` for live entries, wired directly to `startReply`.
- **Version History modal (`RevisionHistoryModal`):** "Version history" in `MessageMenu` when `message.hasRevisions === true`; opens a modal showing current text and past revisions (timestamp + edit/conflict badge + Markdown preview + "Restore" button calling `editMessage`).
- **Jump to Date & Random Entry:** clicking any day divider pill in the feed opens `CalendarDialog` ("Jump to date") and scrolls to the target entry; `⌘R` / `Ctrl+R` (when not typing in an editable field and no modal is open) plus a profile-menu item ("Random entry") jumps to a weighted random entry.

## Verification
- Rust unit & integration tests for batch delete/restore/move atomicity, sync outbox, mirror dirty flags, revision parsing/listing, date jump, random weighting, IPC capabilities, and garbage inputs.
- Frontend Vitest tests for `useSelection`, `SelectionBar`, `RevisionHistoryModal`, feed reply, jump-to-date, and `⌘R`.
- Storybook stories & Playwright visual baselines for Multi-Select and Version History modal, with screenshots embedded in the PR description.
