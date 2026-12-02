# Slice 16: Full Export/Import, Shared Media, Tag Explorer & Opt-in Link Previews (`v0.16.0`)

## Scope (PRD §2.1, §2.3, §16)

1. **Full Journal Export & Import (PRD §16)**
   - **Export** (`export_journal`): user picks a destination folder via the native Rust dialog (`tauri-plugin-dialog`); Kinige creates `kinige-export-YYYY-MM-DD/` (or `-N` suffix if present) containing:
     - `manifest.json` (`format_version: 1`, `app_version`, `exported_at`, counters, and SHA-256 hex digest of every exported file),
     - `data/chats.jsonl`, `data/messages.jsonl`, `data/attachments.jsonl`, `data/revisions.jsonl` (all non-purged records including trash entries with `deleted_at`; never exports sync credentials, remote blob keys, or MCP settings),
     - `chats/<chat-slug>/YYYY-MM.md` (human-readable monthly Markdown for live non-trashed entries in live chats only),
     - `attachments/<sha256>.<ext>` (deduplicated local attachment files).
   - **Inspect & Import** (`inspect_journal_export`, `import_journal_export`):
     - Validates `manifest.json` version, rejects any path traversal or symlink escape, and verifies every file's SHA-256 digest before writing anything.
     - Supports all three PRD §16 modes:
       - `restore`: requires an empty journal (no entries, no non-Inbox chats); preserves IDs, restores data and attachments, rebuilds derived indexes (`message_tag`, `search_fts`, `message_ext`, `message_reaction`), keeps MCP agent access off.
       - `merge`: merges by ID; conflicting message bodies keep the newer HLC/`edited_at` winner and preserve the loser as a `conflict` revision with a random revision UUID (ADR-0001 §3.4).
       - `copy`: imports as a fresh copy with new UUIDs for non-Inbox chats, messages, attachments, revisions, and new `remote_blob_id` / `blob_key` per attachment, remapping `chat_id`, `reply_to_id`, and `message_id`.
   - Wired directly to the `"Export"` item in `ProfileMenu` (`ExportDialog` with Export / Import tabs and the PRD §16 plain-text warning).

2. **Shared Media / Files / Links / Voice Panel**
   - `list_shared_media(chat_id: Option<String>, kind: SharedMediaKind, limit: u32) -> SharedMediaPage` returns live items for `media` (photos/GIFs, stickers excluded, preserving spoiler flags), `files`, `voice`, or `links` (extracted from message Markdown), together with per-tab counts across either the current chat or all chats.
   - Accessible from a new toolbar button in `ChatTopBar`; opens a side drawer (`SharedMediaDrawer`) with scope toggle ("This chat" / "All chats"), 4 tabs with counts, thumbnail grid (with spoiler blur cover), file/voice/link lists, and click-to-jump / Lightbox actions.

3. **Tag Explorer & Bulk Tag Rename / Merge**
   - `list_tags(chat_id: Option<String>) -> Vec<TagSummary>` lists all `#tags` across live messages ordered by frequency.
   - Pure domain helper `kinige_domain::tags::rename_tag_in_body` uses the exact `parse_tags` tokenizer rules (skipping code blocks, inline code, links, `<angle>` tags, bare URLs, escaped `\#`) to replace `#old` with `#new` case-insensitively.
   - `rename_tag(from_tag, to_tag)` runs in one `Immediate` `write_with_sync` transaction, calling `edit_body` on every writable matching entry (producing `edit` revisions, updating FTS, tags, mirror dirty flags, HLC, and sync outbox atomically), skipping read-only/sticker entries, and naturally merging when `#new` already exists.
   - Surfaced via a "Tags" entry in `Sidebar` / `SidebarRail` opening `TagsPane` (filter input, click to filter/search by tag, inline rename/merge).

4. **Opt-in Client-Side Link Previews (PRD §2.3)**
   - Off by default (`Settings.link_previews = false`, stored in `app_setting.link_previews`); toggled explicitly in Settings (`AppearancePage`) with a clear privacy note.
   - Zero SQLite schema migration: disposable bounded cache (`MAX_ENTRIES = 500`, 7d TTL for hits / 24h TTL for misses) stored locally in `<data_dir>/link-previews.json` with `clear_link_preview_cache`.
   - Rust-only fetcher (`fetch_link_preview`) refuses when disabled, enforces `http(s)` only, resolves DNS upfront and on every redirect hop (max 3), blocks all loopback/private/link-local/CGNAT/multicast/IPv4-mapped-IPv6 addresses (SSRF protection with resolved IP pinning), enforces a 5s timeout, `text/html` content-type, and 256 KiB read cap, and extracts text-only OpenGraph/title/description metadata (zero third-party image/tracker loads in WebView).

## Non-Goals & Invariants

- Zero SQLite schema migration (`user_version` stays 19) and zero sync schema-version (`sv`) bump.
- Never log user message bodies, URLs, paths, or private content.
- No panics in Rust production code; every file stays within the 400-line repository limit.
