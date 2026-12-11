import type { KinigeApi, ListMessagesOptions } from "./KinigeApi";
import * as diagnostics from "./diagnostics";
import { tauriFeedExtras } from "./feedExtras";
import { attachPaste, setAttachmentDetails, setDraftAttachmentDetails, setDropTarget } from "./tauriAttachments";
import * as startup from "./tauriStartup";
import * as stickers from "./tauriStickers";
import * as sync from "./tauriSync";
import * as voice from "./tauriVoice";
import {
  ATTACHMENTS_DRAG, ATTACHMENTS_DROPPED, ENTRIES_CHANGED, IMPORT_PROGRESS, MAIN_WINDOW_HIDING, OPEN_CHAT, OPEN_MESSAGE, SETTINGS_CHANGED, SETTINGS_NAVIGATE, call, listenWindow,
} from "./tauriCall";
import type { AgentAccess } from "./generated/AgentAccess";
import type { AgentLogEntry } from "./generated/AgentLogEntry";
import type { AgentLogPage } from "./generated/AgentLogPage";
import type { AgentMode } from "./generated/AgentMode";
import type { AppInfo } from "./generated/AppInfo";
import type { AttachOutcome } from "./generated/AttachOutcome";
import type { AttachmentDetailsChanges } from "./generated/AttachmentDetailsChanges";
import type { AttachmentView } from "./generated/AttachmentView";
import type { CaptureOutcome } from "./generated/CaptureOutcome";
import type { CaptureState } from "./generated/CaptureState";
import type { ChatDraft } from "./generated/ChatDraft";
import type { ChatList } from "./generated/ChatList";
import type { ChatColor } from "./generated/ChatColor";
import type { ChatSummary } from "./generated/ChatSummary";
import type { FeedCursor } from "./generated/FeedCursor";
import type { FirstWeekday } from "./generated/FirstWeekday";
import type { ForestMode } from "./generated/ForestMode";
import type { ForestTarget } from "./generated/ForestTarget";
import type { ForestView } from "./generated/ForestView";
import type { ForestYear } from "./generated/ForestYear";
import type { ImportOpened } from "./generated/ImportOpened";
import type { ImportProgress } from "./generated/ImportProgress";
import type { ImportReport } from "./generated/ImportReport";
import type { Language } from "./generated/Language";
import type { MessageFlag } from "./generated/MessageFlag";
import type { MessagePage } from "./generated/MessagePage";
import type { MessageView } from "./generated/MessageView";
import type { OnThisDay } from "./generated/OnThisDay";
import type { SearchFilters } from "./generated/SearchFilters";
import type { SearchPage } from "./generated/SearchPage";
import type { Settings } from "./generated/Settings";
import type { ShortcutKind } from "./generated/ShortcutKind";
import type { TextSize } from "./generated/TextSize";
import type { TrashItem } from "./generated/TrashItem";
import type { WeekdaySource } from "./generated/WeekdaySource";

/** `KinigeApi` over Tauri commands. Argument names are camelCase: Tauri itself converts them to Rust snake_case. */
export class TauriApi implements KinigeApi {
  appInfo(): Promise<AppInfo> {
    return call("app_info");
  }

  getLanguage(): Promise<Language> {
    return call("get_language");
  }

  listChats(): Promise<ChatList> {
    return call("list_chats");
  }

  listMessages(chatId: string, options: ListMessagesOptions = {}): Promise<MessagePage> {
    return call("list_messages", {
      chatId,
      before: options.before ?? null,
      after: options.after ?? null,
      around: options.around ?? null,
      limit: options.limit ?? null,
      tag: options.tag ?? null,
    });
  }

  sendMessage(chatId: string, body: string, replyToId?: string | null, attachmentIds?: readonly string[]): Promise<MessageView> {
    const args: Record<string, unknown> = { chatId, body };
    if (replyToId) args.replyToId = replyToId;
    if (attachmentIds && attachmentIds.length > 0) args.attachmentIds = attachmentIds;
    return call("send_message", args);
  }

  attachPick(chatId: string): Promise<AttachOutcome> {
    return call("attach_pick", { chatId });
  }

  attachPaste(chatId: string, bytes: Uint8Array, nameHint?: string): Promise<AttachmentView> {
    return attachPaste(chatId, bytes, nameHint);
  }

  setDraftAttachmentDetails(attachmentId: string, changes: AttachmentDetailsChanges): Promise<AttachmentView> {
    return setDraftAttachmentDetails(attachmentId, changes);
  }

  setAttachmentDetails(attachmentId: string, changes: AttachmentDetailsChanges): Promise<AttachmentView> {
    return setAttachmentDetails(attachmentId, changes);
  }

  // Closed-category frontend diagnostic logging (KINIG-48), Appearance setters (KINIG-187) & slice 14 feed extras.
  readonly logFrontendEvent = diagnostics.logFrontendEvent;
  readonly captureLogFrontendEvent = diagnostics.captureLogFrontendEvent;
  readonly setTheme = diagnostics.setTheme;
  readonly setFont = diagnostics.setFont;
  readonly setLinkPreviews = diagnostics.setLinkPreviews;
  readonly clearLinkPreviewCache = diagnostics.clearLinkPreviewCache;
  readonly semanticSettings = diagnostics.semanticSettings;
  readonly feedExtras = tauriFeedExtras;

  // Stickers, GIFs and the bot token (slice 5c): the commands are in `tauriStickers.ts`.
  readonly getStickerLibrary = stickers.getStickerLibrary;
  readonly addStickerPack = stickers.addStickerPack;
  readonly cancelStickerPack = stickers.cancelStickerPack;
  readonly removeStickerPack = stickers.removeStickerPack;
  readonly sendSticker = stickers.sendSticker;
  readonly listJournalGifs = stickers.listJournalGifs;
  readonly sendGifAgain = stickers.sendGifAgain;
  readonly onStickerPackProgress = stickers.onStickerPackProgress;
  readonly getTelegramTokenState = stickers.getTelegramTokenState;
  readonly setTelegramBotToken = stickers.setTelegramBotToken;
  readonly clearTelegramBotToken = stickers.clearTelegramBotToken;

  // Voice notes (slice 7a) and the capture window's own (KINIG-153): the commands are in `tauriVoice.ts`.
  readonly sendVoice = voice.sendVoice;
  readonly readVoiceForWaveform = voice.readVoiceForWaveform;
  readonly setAttachmentWaveform = voice.setAttachmentWaveform;
  readonly openMicrophoneSettings = voice.openMicrophoneSettings;
  readonly holdMicrophone = voice.holdMicrophone;
  readonly captureSendVoice = voice.captureSendVoice;
  readonly captureHoldMicrophone = voice.captureHoldMicrophone;
  readonly captureOpenMicrophoneSettings = voice.captureOpenMicrophoneSettings;

  attachDropped(token: string, chatId: string): Promise<AttachOutcome> {
    return call("attach_dropped", { token, chatId });
  }

  readonly setDropTarget = setDropTarget;

  async removeDraftAttachment(chatId: string, attachmentId: string): Promise<void> {
    await call("remove_draft_attachment", { chatId, attachmentId });
  }

  async openAttachment(attachmentId: string): Promise<void> {
    await call("open_attachment", { attachmentId });
  }

  onAttachmentsDrag(handler: (over: boolean) => void): Promise<() => void> {
    return listenWindow<boolean>(ATTACHMENTS_DRAG, (event) => handler(event.payload === true));
  }

  onAttachmentsDropped(handler: (token: string) => void): Promise<() => void> {
    return listenWindow<string>(ATTACHMENTS_DROPPED, (event) => handler(event.payload));
  }

  getSettings(): Promise<Settings> { return call("get_settings"); }
  async setTextSize(size: TextSize): Promise<void> { await call("set_text_size", { size }); }
  chooseMirrorFolder(): Promise<Settings> { return call("choose_mirror_folder"); }
  async openExternalUrl(url: string): Promise<void> { await call("open_external_url", { url }); }

  getDraft(chatId: string): Promise<ChatDraft> {
    return call("get_draft", { chatId });
  }

  async saveDraft(chatId: string, body: string, replyToId?: string | null): Promise<void> {
    await call("save_draft", replyToId ? { chatId, body, replyToId } : { chatId, body });
  }

  getOnThisDay(): Promise<OnThisDay | null> {
    return call("get_on_this_day");
  }

  async dismissOnThisDay(date: string): Promise<void> {
    await call("dismiss_on_this_day", { date });
  }

  getForestYear(year: number, firstWeekday: FirstWeekday, weekdaySource?: WeekdaySource): Promise<ForestYear> {
    return call("get_forest_year", weekdaySource === undefined ? { year, firstWeekday } : { year, firstWeekday, weekdaySource });
  }

  getForestDayTarget(date: string, currentChatId: string | null): Promise<ForestTarget | null> {
    return call("get_forest_day_target", { date, currentChatId });
  }

  async setForestView(view: ForestView, mode: ForestMode): Promise<void> {
    await call("set_forest_view", { view, mode });
  }

  setShortcut(kind: ShortcutKind, accelerator: string): Promise<Settings> {
    return call("set_shortcut", { kind, accelerator });
  }

  resetShortcut(kind: ShortcutKind): Promise<Settings> {
    return call("reset_shortcut", { kind });
  }

  async shortcutRecording(active: boolean): Promise<void> {
    await call("shortcut_recording", { active });
  }

  onEntriesChanged(handler: () => void): Promise<() => void> {
    return listenWindow(ENTRIES_CHANGED, () => handler());
  }

  createChat(title: string, icon: string | null): Promise<ChatSummary> {
    return call("create_chat", { title, icon });
  }

  renameChat(id: string, title: string): Promise<ChatSummary> {
    return call("rename_chat", { id, title });
  }

  setChatIcon(id: string, icon: string): Promise<ChatSummary> {
    return call("set_chat_icon", { id, icon });
  }

  setChatColor(id: string, color: ChatColor): Promise<ChatSummary> {
    return call("set_chat_color", { id, color });
  }

  setChatPinned(id: string, pinned: boolean): Promise<ChatSummary> {
    return call("set_chat_pinned", { id, pinned });
  }

  setChatArchived(id: string, archived: boolean): Promise<ChatSummary> {
    return call("set_chat_archived", { id, archived });
  }

  async deleteMessage(id: string): Promise<void> {
    await call("delete_message", { id });
  }

  async restoreMessage(id: string): Promise<void> {
    await call("restore_message", { id });
  }

  editMessage(id: string, body: string): Promise<MessageView> {
    return call("edit_message", { id, body });
  }

  toggleTaskItem(id: string, index: number, checked: boolean): Promise<MessageView> {
    return call("toggle_task_item", { id, index, checked });
  }

  setMessageFlag(id: string, flag: MessageFlag, on: boolean): Promise<MessageView> {
    return call("set_message_flag", { id, flag, on });
  }

  setMessageReaction(id: string, emoji: string, on: boolean): Promise<MessageView> {
    return call("set_message_reaction", { id, emoji, on });
  }

  setMessageDate(id: string, journalDate: string): Promise<MessageView> {
    return call("set_message_date", { id, journalDate });
  }

  moveMessage(id: string, chatId: string): Promise<MessageView> {
    return call("move_message", { id, chatId });
  }

  listTrash(): Promise<TrashItem[]> {
    return call("list_trash");
  }

  async purgeMessage(id: string): Promise<void> {
    await call("purge_message", { id });
  }

  async setSidebarCollapsed(collapsed: boolean): Promise<void> {
    await call("set_sidebar_collapsed", { collapsed });
  }

  addRecentEmoji(emoji: string): Promise<string[]> {
    return call("add_recent_emoji", { emoji });
  }

  onOpenChat(handler: (chatId: string) => void): Promise<() => void> {
    return listenWindow<string>(OPEN_CHAT, (event) => handler(event.payload));
  }

  onMainWindowHiding(handler: () => void): Promise<() => void> {
    return listenWindow(MAIN_WINDOW_HIDING, () => handler());
  }

  readonly startupState = startup.startupState;
  readonly confirmDatabaseUpgrade = startup.confirmDatabaseUpgrade;
  readonly restoreBackup = startup.restoreBackup;
  readonly onDatabaseCorrupt = startup.onDatabaseCorrupt;
  readonly restartForRecovery = startup.restartForRecovery;
  readonly syncStatus = sync.syncStatus;
  readonly onSyncStatusChanged = sync.onSyncStatusChanged;
  readonly syncLogin = sync.syncLogin;
  readonly syncNow = sync.syncNow;
  readonly syncListQuarantine = sync.syncListQuarantine;
  readonly syncListConflicts = sync.syncListConflicts;
  readonly syncRestoreQuarantine = sync.syncRestoreQuarantine;
  readonly syncDiscardQuarantine = sync.syncDiscardQuarantine;
  readonly syncSignOut = sync.syncSignOut;
  readonly syncDeleteAccount = sync.syncDeleteAccount;
  readonly syncReissueStatus = sync.syncReissueStatus;
  readonly syncPrepareReissue = sync.syncPrepareReissue;
  readonly syncSaveReissue = sync.syncSaveReissue;
  readonly syncSubmitReissue = sync.syncSubmitReissue;
  readonly syncCancelReissue = sync.syncCancelReissue;
  readonly syncCredentials = sync.syncCredentials;
  importTelegramOpen(): Promise<ImportOpened | null> {
    return call("import_telegram_open");
  }

  importTelegramRun(session: number, chatIds: readonly string[]): Promise<ImportReport> {
    return call("import_telegram_run", { session, chatIds });
  }

  async importTelegramStop(): Promise<void> {
    await call("import_telegram_stop");
  }

  async importTelegramClose(): Promise<void> {
    await call("import_telegram_close");
  }

  onImportProgress(handler: (progress: ImportProgress) => void): Promise<() => void> {
    return listenWindow<ImportProgress>(IMPORT_PROGRESS, (event) => handler(event.payload));
  }

  searchMessages(
    query: string,
    options: { filters?: SearchFilters; before?: FeedCursor; limit?: number } = {},
  ): Promise<SearchPage> {
    return call("search_messages", {
      query,
      filters: options.filters ?? null,
      before: options.before ?? null,
      limit: options.limit ?? null,
    });
  }

  getAgentAccess(): Promise<AgentAccess> {
    return call("get_agent_access");
  }

  async setAgentEnabled(enabled: boolean): Promise<void> {
    await call("set_agent_enabled", { enabled });
  }

  async setAgentMode(mode: AgentMode): Promise<void> {
    await call("set_agent_mode", { mode });
  }

  async setAgentChats(chatIds: readonly string[]): Promise<void> {
    await call("set_agent_chats", { chatIds });
  }

  listAgentLog(before?: number): Promise<AgentLogPage> {
    return call("list_agent_log", { before: before ?? null });
  }

  listAgentLogEntries(logId: number): Promise<AgentLogEntry[]> {
    return call("list_agent_log_entries", { logId });
  }

  openSettings(section?: string): Promise<void> { return call("open_settings", section ? { section } : undefined).then(() => undefined); }
  settingsOpenEntry(id: string): Promise<void> { return call("settings_open_entry", { id }).then(() => undefined); }
  onSettingsChanged(handler: () => void): Promise<() => void> { return listenWindow(SETTINGS_CHANGED, () => handler()); }
  onSettingsNavigate(handler: (section: string) => void): Promise<() => void> { return listenWindow<string>(SETTINGS_NAVIGATE, (event) => handler(event.payload)); }

  onOpenMessage(handler: (target: { chatId: string; messageId: string }) => void): Promise<() => void> {
    return listenWindow<{ chatId: string; messageId: string }>(OPEN_MESSAGE, (event) => handler(event.payload));
  }

  captureState(): Promise<CaptureState> {
    return call("capture_state");
  }

  captureSend(body: string): Promise<CaptureOutcome> {
    return call("capture_send", { body });
  }

  captureAppend(body: string): Promise<CaptureOutcome> {
    return call("capture_append", { body });
  }

  async captureSaveDraft(body: string): Promise<void> {
    await call("capture_save_draft", { body });
  }

  async captureHide(): Promise<void> {
    await call("capture_hide");
  }

  async captureResize(height: number): Promise<void> {
    await call("capture_resize", { height });
  }

  captureAddRecentEmoji(emoji: string): Promise<string[]> {
    return call("capture_add_recent_emoji", { emoji });
  }
}
