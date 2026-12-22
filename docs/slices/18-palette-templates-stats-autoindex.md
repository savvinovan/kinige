# Slice 18: Command Palette (`⌘K`), Note Templates, Journal Stats & Background Semantic Auto-Indexing (`v0.18.0`)

## Scenario

1. **Command Palette (`⌘K` / `Ctrl+K`):**
   - Pressing `⌘K` (macOS) or `Ctrl+K` (Windows/Linux) from anywhere in the main window opens a centered modal palette with instant fuzzy/substring filtering, keyboard navigation (`↑`/`↓`, `Enter`, `Esc`), and zero mouse friction.
   - Surfaces all live chats (plus archived chats), Smart Views (`Favorites`, `Tasks`, `Tags`, `Stats`, `Trash`), and quick actions (`New chat`, `Random entry`, `Toggle forest`, `Manage templates`, `Export / Import`, `Settings`).
   - Selecting any item closes the palette and executes the action or jumps immediately to the target view/chat.
   - Respects IME composition and never collides with `⌘K` inside a focused composer or inline entry editor textarea (inside those textareas `⌘K` still inserts a Markdown link; `⌘⇧K` opens the palette from anywhere, while `⌘K` opens it everywhere outside text editors).

2. **Note Templates (`/`-commands + Template Manager):**
   - Typing `/` at the start of a line (or after whitespace, outside open code fences) in the main composer opens a keyboard-navigable template popover (`↑`/`↓`, `Enter`/`Tab`, `Esc`, mouse click), mirroring `#tag` autocomplete.
   - Ships with localized default starter templates (`Morning pages`, `Daily review`, `Meeting notes`, `Idea`) when the user has not customized templates yet, plus full Create / Edit / Delete of custom templates in a lightweight **Templates** modal (accessible via the palette, FormatBar button, or `"Manage templates…"` footer in the `/` popover).
   - Templates expand `{{date}}` (`YYYY-MM-DD`), `{{time}}` (`HH:MM`), and `{{weekday}}` (localized weekday name) at insertion time.
   - Persisted locally in `app_setting` (`note_templates_json`, validated & capped at 50 templates, title ≤ 80 chars, slug ≤ 32 chars, body ≤ 8 000 chars); zero SQLite schema migration (`user_version` stays `19`).

3. **Journal Statistics & Streaks Dashboard (`StatsPane`):**
   - Accessible from the sidebar Smart Nav (`Stats` / `Статистика`) and via the Command Palette.
   - Computed in Rust (`get_journal_stats`) over all live entries in live chats (strictly excluding trashed messages and trashed chats):
     - Current streak and longest streak (consecutive `journal_date` days, respecting today/yesterday grace so an unbroken streak stays active until the day ends).
     - KPI cards: total entries, total words, active days, entries in last 7 / 30 days, open & completed tasks.
     - Last 30 days daily bar chart, activity by weekday (Mon–Sun), activity by hour of day (00–23), top chats (clickable to open chat), and top tags (clickable to filter by tag).

4. **Background Automatic Semantic Indexing (Semantic Search v2):**
   - When opt-in `Settings.semanticSearch` is enabled AND a saved OpenRouter API key exists, `send_message` and `edit_message` schedule a debounced (3 s), coalesced background incremental index pass via `SemanticState::schedule_auto_index`.
   - Strictly skips when semantic search is off or no key is saved (zero Keychain reads, zero network traffic), skips `ai_excluded` chats and trashed entries, shares the existing `busy` guard & `epoch` cancellation (immediately cancelled if user disables semantic search, clears the key, or changes the model), and never logs private text or keys.

## Non-Goals

- No SQLite schema migration (`user_version` stays `19`).
- No new Cargo or npm dependencies.
- No syncing of templates or stats (stats are derived from synced entries; templates are device-local like shortcuts/recents).
- No changes to the `capture` or `settings` window capability sets.

## IPC Matrix

- **`main` only (4 new commands):** `get_journal_stats`, `list_note_templates`, `save_note_template`, `delete_note_template`.
- **`capture` and `settings`:** unchanged; negative tests verify all 4 commands are denied to `capture` and `settings`.

## Definition of Done

- Rust unit & integration tests (`kinige-domain`, `kinige-store`, `src-tauri` ACLs & commands).
- Frontend Vitest unit & integration tests (palette keyboard nav, `/` template insertion + expansion + CRUD, StatsPane rendering & interactions).
- Storybook stories & Playwright visual baselines (normal + large text) for Command Palette, Template Manager / `/` popover, and Journal Statistics dashboard.
- Independent Slice & Security Review passed with zero blockers.
- Full CI green (13/13 checks), PR merged with embedded screenshots, `v0.18.0` tagged & published.
