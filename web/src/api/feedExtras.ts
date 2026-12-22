import type { ChatSummary } from "./generated/ChatSummary";
import type { ExportImportMode } from "./generated/ExportImportMode";
import type { ExportImportReport } from "./generated/ExportImportReport";
import type { ExportInspectReport } from "./generated/ExportInspectReport";
import type { ExportReport } from "./generated/ExportReport";
import type { ForestTarget } from "./generated/ForestTarget";
import type { JournalStats } from "./generated/JournalStats";
import type { LinkPreview } from "./generated/LinkPreview";
import type { MessageRevisionView } from "./generated/MessageRevisionView";
import type { MessageView } from "./generated/MessageView";
import type { NoteTemplate } from "./generated/NoteTemplate";
import type { SearchFilters } from "./generated/SearchFilters";
import type { SemanticSearchPage } from "./generated/SemanticSearchPage";
import type { SharedMediaKind } from "./generated/SharedMediaKind";
import type { SharedMediaPage } from "./generated/SharedMediaPage";
import type { SmartViewKind } from "./generated/SmartViewKind";
import type { SmartViewPage } from "./generated/SmartViewPage";
import type { TagRenameReport } from "./generated/TagRenameReport";
import type { TagSummary } from "./generated/TagSummary";
import type { TrashedChat } from "./generated/TrashedChat";
import type { UpdateInfo } from "./generated/UpdateInfo";
import { call, listenWindow } from "./tauriCall";

export interface UpdateDownloadProgress {
  downloaded: number;
  total: number | null;
}

/**
 * Slice 14–16 main-window commands: batch ops, version history, date jump, random entry,
 * smart views, pinned entries, forest reread, signed auto-updates, full export/import,
 * shared media drawer, tag explorer & bulk rename, and opt-in link previews.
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
  exportJournal(): Promise<ExportReport | null>;
  inspectJournalExport(): Promise<ExportInspectReport | null>;
  importJournalExport(mode: ExportImportMode): Promise<ExportImportReport>;
  listSharedMedia(chatId: string | null, kind: SharedMediaKind, limit?: number): Promise<SharedMediaPage>;
  listTags(chatId?: string | null): Promise<TagSummary[]>;
  renameTag(fromTag: string, toTag: string): Promise<TagRenameReport>;
  fetchLinkPreview(url: string): Promise<LinkPreview | null>;
  deleteChat(id: string): Promise<void>;
  restoreChat(id: string): Promise<ChatSummary>;
  listTrashedChats(): Promise<TrashedChat[]>;
  purgeChat(id: string): Promise<void>;
  searchSemantic(query: string, filters: SearchFilters, limit?: number): Promise<SemanticSearchPage>;
  getJournalStats(): Promise<JournalStats>;
  listNoteTemplates(): Promise<NoteTemplate[]>;
  saveNoteTemplate(template: NoteTemplate): Promise<NoteTemplate>;
  deleteNoteTemplate(id: string): Promise<void>;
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
    listenWindow<UpdateDownloadProgress>("update-download-progress", (event) => handler(event.payload)),
  exportJournal: () => call("export_journal"),
  inspectJournalExport: () => call("inspect_journal_export"),
  importJournalExport: (mode) => call("import_journal_export", { mode }),
  listSharedMedia: (chatId, kind, limit = 100) => call("list_shared_media", { chatId, kind, limit }),
  listTags: (chatId = null) => call("list_tags", { chatId }),
  renameTag: (fromTag, toTag) => call("rename_tag", { fromTag, toTag }),
  fetchLinkPreview: (url) => call("fetch_link_preview", { url }),
  deleteChat: (id) => call<void>("delete_chat", { id }).then(() => undefined),
  restoreChat: (id) => call("restore_chat", { id }),
  listTrashedChats: () => call("list_trashed_chats"),
  purgeChat: (id) => call<void>("purge_chat", { id }).then(() => undefined),
  searchSemantic: (query, filters, limit = 30) => call("search_semantic", { query, filters, limit }),
  getJournalStats: () => call("get_journal_stats"),
  listNoteTemplates: () => call("list_note_templates"),
  saveNoteTemplate: (template) => call("save_note_template", { template }),
  deleteNoteTemplate: (id) => call<void>("delete_note_template", { id }).then(() => undefined),
};
