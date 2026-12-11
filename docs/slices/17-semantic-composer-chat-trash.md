# Slice 17 — Semantic Search, Rich Markdown Composer & Chat Trash (v0.17.0)

## Scope (PRD §2.1, §4.2, §9.1, §12+, §14 S1/S6, §15)

1. **Opt-in Semantic Search by Meaning (PRD §12+, Spike S6)**
   - **Off by default** (`Settings.semanticSearch = false`, `Settings.semanticModel = "openai/text-embedding-3-small"`, `Settings.hasOpenrouterKey = false`).
   - OpenRouter API key is stored exclusively in `kinige-sync::vault::NativeVault` under a dedicated slot `SecretSlot::OpenRouterKey` (`openrouter-api-key`) — macOS Keychain, Windows Credential Manager, Linux Secret Service with `0600` private file fallback (PRD §12.3). Never written to SQLite, never logged, never read at startup.
   - **Privacy boundary:** Entries in chats with `ai_excluded = true`, trashed chats/messages, sticker-only entries, and empty bodies are **never** sent to OpenRouter and **never** indexed. Explicit privacy disclosure shown in Settings before enabling.
   - **Zero SQLite schema migration (`user_version` stays 19):** Disposable local int8-quantized vector index stored at `<data_dir>/semantic-index.bin` (mode `0600` on Unix, atomic temp-file rename), keyed by `(message_id, body_sha256, model)` so edits/deletions/model switches automatically invalidate stale entries.
   - Strict fixed-host Rust client (`https://openrouter.ai/api/v1/embeddings`, `.no_proxy()`, no redirects, 15s timeout, bounded response cap, `without_url()` error mapping).
   - Hybrid search (`search_semantic`) combines local int8 cosine similarity with FTS5 keyword search via Reciprocal Rank Fusion (RRF), honoring all existing filters (`chatId`, `favorite`, `tasks`, `from`, `to`) and marking semantic-only hits in `SearchResults`.

2. **Rich Markdown Composer (`Composer`, PRD §14 Spike S1)**
   - Toggleable Markdown formatting toolbar (`Aa` button) built on top of `markdownEdit.ts` (Bold, Italic, Strikethrough, Inline Code, Code Block, Link, Bullet List, Checklist `- [ ]`, Blockquote `>`), preserving native undo/redo, IME, and Russian keyboard layouts.
   - Inline **Live Markdown Preview** toggle (`⌘⇧P` / Preview button) to inspect rendered Markdown inside the composer before sending.
   - Live **`#tag` Autocomplete Popover** triggered when typing `#...` outside code fences: filters existing journal tags (`listTags`), navigates with `↑`/`↓`/`Enter`/`Tab`/`Esc` or click, and inserts `#tag ` at the caret.

3. **Delete Chat to Trash & Restore / Purge (`delete_chat`, `restore_chat`, `list_trashed_chats`, `purge_chat`)**
   - Uses the existing synced `chat.deleted` group (`deleted_at` column + `Entity::Chat` sync upsert + `tombstone` cascade on purge; zero schema migration).
   - Inbox is strictly protected (`InboxProtected`).
   - Deleting a chat hides it and its entries from sidebar, search, tags, shared media, semantic index, and Markdown mirror while keeping 30-day recovery in Trash.
   - `TrashView` displays a **"Deleted chats"** section with **Restore** and **Delete forever** actions; `ChatMenu` adds **"Delete chat"** for non-Inbox chats with entry-count confirmation.

## Window IPC ACLs (PRD §12.3)

- **`main` (+5 commands):** `delete_chat`, `restore_chat`, `list_trashed_chats`, `purge_chat`, `search_semantic`.
- **`settings` (+7 commands):** `get_semantic_status`, `set_semantic_search`, `set_semantic_model`, `set_openrouter_key`, `clear_openrouter_key`, `rebuild_semantic_index`, `clear_semantic_index`.
- **`capture` (+0 commands):** unchanged.

## Non-Goals & Invariants

- Zero SQLite schema migrations (`user_version` stays 19).
- Zero new npm or Cargo runtime dependencies.
- Never log user entry text, search queries, or API keys.
- All modified/new code files stay `<= 400` lines (`scripts/pre-pr-check.py`).
