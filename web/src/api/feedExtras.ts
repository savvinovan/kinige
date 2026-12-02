import { listen } from "@tauri-apps/api/event";
import type { ForestTarget } from "./generated/ForestTarget";
import type { MessageRevisionView } from "./generated/MessageRevisionView";
import type { MessageView } from "./generated/MessageView";
import type { SmartViewKind } from "./generated/SmartViewKind";
import type { SmartViewPage } from "./generated/SmartViewPage";
import type { UpdateInfo } from "./generated/UpdateInfo";
import { call } from "./tauriCall";

export interface UpdateDownloadProgress {
  downloaded: number;
  total: number | null;
}

/**
 * Slice 14 & 15 main-window commands: batch ops, version history, date jump, random entry,
 * smart views (favorites/tasks), pinned entries, forest reread recording, and signed auto-updates.
 */
export interface FeedExtrasApi {
  deleteMessages(ids: readonly string[]): Promise<number>;
  restoreMessages(ids: readonly string[]): Promise<number>;
  moveMessages(ids: readonly string[], chatId: string): Promise<number>;
  listMessageRevisions(id: string): Promise<MessageRevisionView[]>;
  getDateJumpTarget(chatId: string, date: string): Promise<ForestTarget | null>;
  getRandomEntry(chatId?: string | null): Promise<ForestTarget | null>;
  listSmartEntries(kind: SmartViewKind, limit?: number): Promise<SmartViewPage>;
  listPinnedMessages(chatId: string): Promise<MessageView[]>;
  recordForestReread(date: string): Promise<void>;
  checkForUpdate(): Promise<UpdateInfo | null>;
  installUpdate(): Promise<void>;
  onUpdateDownloadProgress(handler: (progress: UpdateDownloadProgress) => void): Promise<() => void>;
}

export const tauriFeedExtras: FeedExtrasApi = {
  deleteMessages: (ids) => call("delete_messages", { ids: [...ids] }),
  restoreMessages: (ids) => call("restore_messages", { ids: [...ids] }),
  moveMessages: (ids, chatId) => call("move_messages", { ids: [...ids], chatId }),
  listMessageRevisions: (id) => call("list_message_revisions", { id }),
  getDateJumpTarget: (chatId, date) => call("get_date_jump_target", { chatId, date }),
  getRandomEntry: (chatId = null) => call("get_random_entry", { chatId }),
  listSmartEntries: (kind, limit = 100) => call("list_smart_entries", { kind, limit }),
  listPinnedMessages: (chatId) => call("list_pinned_messages", { chatId }),
  recordForestReread: (date) => call<void>("record_forest_reread", { date }).then(() => undefined),
  checkForUpdate: () => call("check_for_update"),
  installUpdate: () => call<void>("install_update").then(() => undefined),
  onUpdateDownloadProgress: (handler) =>
    listen<UpdateDownloadProgress>("update-download-progress", (event) => handler(event.payload)),
};
