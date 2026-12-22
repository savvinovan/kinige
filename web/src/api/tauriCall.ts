import { invoke } from "@tauri-apps/api/core";
import { type Event, listen } from "@tauri-apps/api/event";
import { KinigeApiError } from "./KinigeApi";
import type { ApiError } from "./generated/ApiError";
import type { ErrorCode } from "./generated/ErrorCode";

/** Subscribes strictly to events targeted at the current Tauri webview window (never `Any`, preventing cross-window leaks and duplicate delivery). */
export function listenWindow<T>(event: string, handler: (event: Event<T>) => void): Promise<() => void> {
  const label = (
    globalThis as unknown as {
      __TAURI_INTERNALS__?: { metadata?: { currentWindow?: { label?: string } } };
    }
  ).__TAURI_INTERNALS__?.metadata?.currentWindow?.label;
  return label ? listen<T>(event, handler, { target: { kind: "WebviewWindow", label } }) : listen<T>(event, handler);
}

/** Rust -> main window events (the names match `capture::ENTRIES_CHANGED`, `capture::OPEN_CHAT`, `recovery::DATABASE_CORRUPT`). */
export const ENTRIES_CHANGED = "entries-changed";
export const OPEN_CHAT = "open-chat";
export const DATABASE_CORRUPT = "database-corrupt";
export const SYNC_STATUS_CHANGED = "sync-status-changed";
/** The main window is being hidden by a close (`main_window::MAIN_WINDOW_HIDING`): a recording is stopped and kept first (KINIG-156). */
export const MAIN_WINDOW_HIDING = "main-window-hiding";
/** Settings changed and an entry is asked to be opened (`settings_window::SETTINGS_CHANGED`, `OPEN_MESSAGE`). */
export const SETTINGS_CHANGED = "settings-changed";
export const SETTINGS_NAVIGATE = "settings-navigate";
export const OPEN_MESSAGE = "open-message";
/** Import progress (`import::IMPORT_PROGRESS`); it reaches the main window only. */
export const IMPORT_PROGRESS = "import-progress";
/** Sticker pack download progress (`stickers::STICKER_PACK_PROGRESS`, slice 5c); it reaches the main window only. */
export const STICKER_PACK_PROGRESS = "sticker-pack-progress";
/** Files dragged over the window and dropped on it (`attachments::ATTACH_DRAG`, `ATTACH_DROPPED`); the main window only. */
export const ATTACHMENTS_DRAG = "attachments-drag";
export const ATTACHMENTS_DROPPED = "attachments-dropped";

const CODES = [
  "empty_message",
  "message_too_large",
  "chat_not_found",
  "store_write_failed",
  "store_read_failed",
  "link_not_allowed",
  "folder_pick_failed",
  "shortcut_invalid",
  "shortcut_taken",
  "shortcut_duplicate",
  "message_not_found",
  "message_in_trash",
  "reply_target_not_found",
  "read_only",
  "inbox_protected",
  "not_in_trash",
  "invalid_date",
  "chat_title_empty",
  "chat_title_too_long",
  "chat_icon_invalid",
  "task_item_stale",
  "database_corrupt",
  "database_too_new",
  "migration_backup_failed",
  "sync_server_address",
  "sync_offline",
  "sync_login_refused",
  "sync_new_password_length",
  "sync_recovery_words_invalid",
  "sync_recovery_words_required",
  "sync_registration_login_taken",
  "sync_registration_id_taken",
  "sync_rate_limited",
  "sync_wrong_account",
  "sync_kdf_profile",
  "sync_credential_pending",
  "sync_recovery_save_required",
  "sync_recovery_save_failed",
  "sync_credentials_changed",
  "backup_not_found",
  "mirror_folder_busy",
  "import_not_telegram",
  "import_file_unreadable",
  "import_file_too_large",
  "import_in_progress",
  "import_session_expired",
  "import_backup_failed",
  "unsupported",
  "attachment_too_large",
  "attachment_limit",
  "attachment_unreadable",
  "disk_full",
  "attachment_not_found",
  "voice_too_short",
  "voice_too_long",
  "folders_not_attached",
  "drop_not_supported",
  "attachment_details_invalid",
  "reaction_invalid",
  "reaction_limit",
  "sticker_not_found",
  "sticker_unreadable",
  "sticker_entry_read_only",
  "sticker_pack_link_invalid",
  "sticker_pack_no_token",
  "sticker_pack_not_found",
  "sticker_pack_token_refused",
  "sticker_pack_unreachable",
  "sticker_pack_wait",
  "sticker_pack_only_animated",
  "sticker_pack_too_large",
  "sticker_pack_busy",
  "sticker_pack_bad_response",
  "telegram_token_invalid",
  "secret_store_unavailable",
  "secret_store_unsupported",
  "secret_store_denied",
  "sticker_pack_cancelled",
  "update_check_failed",
  "update_install_failed",
  "export_write_failed",
  "export_format_unsupported",
  "export_corrupted",
  "export_restore_not_empty",
  "tag_invalid",
  "link_preview_disabled",
  "open_router_key_invalid",
  "open_router_key_missing",
  "semantic_disabled",
  "semantic_request_failed",
  "semantic_rate_limited",
  "semantic_busy",
  "template_invalid",
  "template_limit",
  "internal",
] as const satisfies readonly ErrorCode[];

// Every `ErrorCode` of the generated type must be listed above: a missing one makes this line fail to compile.
const allCodesListed: [Exclude<ErrorCode, (typeof CODES)[number]>] extends [never] ? true : never = true;
void allCodesListed;

/** A command failure -> `KinigeApiError`. Not our format (for example, an ACL denial is a string) -> `internal`. */
export function toApiError(reason: unknown): KinigeApiError {
  const code = (reason as Partial<ApiError> | null)?.code;
  return new KinigeApiError(CODES.find((known) => known === code) ?? "internal");
}

export async function call<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await invoke<T>(command, args);
  } catch (reason) {
    throw toApiError(reason);
  }
}
