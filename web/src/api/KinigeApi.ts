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
import type { ErrorCode } from "./generated/ErrorCode";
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
import type { RestoreOutcome } from "./generated/RestoreOutcome";
import type { SearchFilters } from "./generated/SearchFilters";
import type { SearchPage } from "./generated/SearchPage";
import type { Settings } from "./generated/Settings";
import type { ShortcutKind } from "./generated/ShortcutKind";
import type { StartupState } from "./generated/StartupState";
import type { SyncView } from "./generated/SyncView";
import type { RecoveryKitStatus } from "./generated/RecoveryKitStatus";
import type { QuarantineCursor } from "./generated/QuarantineCursor";
import type { QuarantineEntry } from "./generated/QuarantineEntry";
import type { ConflictPage } from "./generated/ConflictPage";
import type { JournalGif } from "./generated/JournalGif";
import type { StickerLibrary } from "./generated/StickerLibrary";
import type { StickerPackAdded } from "./generated/StickerPackAdded";
import type { StickerPackProgress } from "./generated/StickerPackProgress";
import type { TelegramTokenState } from "./generated/TelegramTokenState";
import type { TextSize } from "./generated/TextSize";
import type { TrashItem } from "./generated/TrashItem";
import type { WeekdaySource } from "./generated/WeekdaySource";
import type { KinigeDiagnosticsApi } from "./diagnostics";
import type { FeedExtrasApi } from "./feedExtras";
import type { SyncCredentialsApi } from "./syncCredentials";

/** The position and size of a feed page (`KinigeApi.listMessages`). */
export interface ListMessagesOptions {
  before?: FeedCursor;
  after?: FeedCursor;
  /** The id of the entry around which a page is needed. */
  around?: string;
  limit?: number;
  tag?: string;
}

/** The Inbox id: a protocol constant, the same for all accounts (ADR-0001, §3.6). */
export const INBOX_ID = "00000000-0000-4000-8000-000000000001";

/** A command error: Rust returns a code, the text is in the translation files (`error.<code>`). */
export class KinigeApiError extends Error {
  constructor(readonly code: ErrorCode) {
    super(code);
    this.name = "KinigeApiError";
  }
}

/** The error code of any failure; anything that did not come from our commands is `internal`. */
export function errorCode(error: unknown): ErrorCode {
  return error instanceof KinigeApiError ? error.code : "internal";
}

/** The only point through which the frontend talks to the backend (PRD §3.2). */
export interface KinigeApi extends KinigeDiagnosticsApi {
  readonly feedExtras: FeedExtrasApi;
  appInfo(): Promise<AppInfo>;
  /** The interface language from the system's preferred languages (Rust decides). */
  getLanguage(): Promise<Language>;
  /** Chats in display order (pinned, chats, archive) and the trash size. */
  listChats(): Promise<ChatList>;
  /**
   * A feed page: without a position - the newest; entries ascending, the newest last. `before` - an older page after
   * the cursor, `after` - a newer one (slice 4), `around` - a page around an entry (a jump from search); if several
   * positions are given, `around` wins over `after`, and `after` over `before`. `tag` (without `#`, any case) keeps
   * only the entries with this tag.
   */
  listMessages(chatId: string, options?: ListMessagesOptions): Promise<MessagePage>;
  /**
   * Sending: the reply is the saved entry; no optimistic display. With `replyToId` (slice 5) it is a reply to an entry of
   * the same chat; if there is no such entry, it is in the trash or the id is wrong - `reply_target_not_found`, nothing
   * is written.
   */
  sendMessage(chatId: string, body: string, replyToId?: string | null, attachmentIds?: readonly string[]): Promise<MessageView>;
  getSettings(): Promise<Settings>;
  setTextSize(size: TextSize): Promise<void>;
  /** The system dialog for choosing the Markdown copy folder (called from Rust). Cancelling returns the previous settings. */
  chooseMirrorFolder(): Promise<Settings>;
  /** Open a link from an entry in the system browser; Rust lets through only `http`, `https`, `mailto`. */
  openExternalUrl(url: string): Promise<void>;

  // ---- main window (slice 2) ----
  /** The chat input draft (§5): empty text without a reply if there is none. It carries the entry being replied to as well. */
  getDraft(chatId: string): Promise<ChatDraft>;
  /**
   * Saves the draft; it is deleted only when both the text and the reply (`replyToId`) are empty. Sending clears the
   * draft in Rust, in the same transaction.
   */
  saveDraft(chatId: string, body: string, replyToId?: string | null): Promise<void>;
  /** Change your own shortcut: Rust validates the record, registers it in the system and saves it. The reply is the whole settings. */
  setShortcut(kind: ShortcutKind, accelerator: string): Promise<Settings>;
  /** "Reset": the default shortcut, the same checks. */
  resetShortcut(kind: ShortcutKind): Promise<Settings>;
  /** Recording of a new shortcut is going on (`true`) or has ended: during it the hotkeys do not open the capture window. */
  shortcutRecording(active: boolean): Promise<void>;
  /** Subscribe to the "entries changed" event (capture, appending, clipboard). Returns the unsubscribe function. */
  onEntriesChanged(handler: () => void): Promise<() => void>;

  // ---- main window (slice 3): chats, entry actions, trash ----
  /** A new chat at the end of the "Чаты" section. The name is 1-128 characters; without an emoji - 💬. */
  createChat(title: string, icon: string | null): Promise<ChatSummary>;
  renameChat(id: string, title: string): Promise<ChatSummary>;
  setChatIcon(id: string, icon: string): Promise<ChatSummary>;
  /** "Colour" in the chat menu (KINIG-59): the tile colour. Inbox is always grey (`inbox_protected`). */
  setChatColor(id: string, color: ChatColor): Promise<ChatSummary>;
  setChatPinned(id: string, pinned: boolean): Promise<ChatSummary>;
  /** The Inbox cannot be archived (`inbox_protected`). */
  setChatArchived(id: string, archived: boolean): Promise<ChatSummary>;
  /** "Delete": the entry goes to the trash. No optimistic display: the reply comes after the commit. */
  deleteMessage(id: string): Promise<void>;
  /** "Restore" from the trash: the entry returns to its place. */
  restoreMessage(id: string): Promise<void>;
  /** Text edit; the old version is kept as a revision. The reply is the entry as it looks now. */
  editMessage(id: string, body: string): Promise<MessageView>;
  /** A click on `- [ ]` in the text: the item `index` (zero-based, in text order) gets the `checked` state. */
  toggleTaskItem(id: string, index: number, checked: boolean): Promise<MessageView>;
  /** Task, done (tasks only), favorite. */
  setMessageFlag(id: string, flag: MessageFlag, on: boolean): Promise<MessageView>;
  /**
   * Puts (`on`) or removes a reaction (slice 5a): one emoji; an entry holds at most 10 live reactions and has at most 32 different ones
   * ever. Putting what is already there and removing what is not write nothing. Not an edit. Errors, nothing written:
   * `reaction_invalid` (not one emoji), `reaction_limit` (a put over the caps), `message_in_trash`, `read_only`, `message_not_found`.
   */
  setMessageReaction(id: string, emoji: string, on: boolean): Promise<MessageView>;
  /** "Change date": `YYYY-MM-DD`, future dates are allowed. */
  setMessageDate(id: string, journalDate: string): Promise<MessageView>;
  /** "Move to chat" (the entry menu, dragging onto a chat): the day and the text do not change, not into the trash. */
  moveMessage(id: string, chatId: string): Promise<MessageView>;
  /** The trash: recently deleted first. */
  listTrash(): Promise<TrashItem[]>;
  /** "Delete forever" from the trash (the interface asks for confirmation). */
  purgeMessage(id: string): Promise<void>;
  setSidebarCollapsed(collapsed: boolean): Promise<void>;
  /** The emoji chosen in the picker goes first in "recent"; the reply is the whole list. */
  addRecentEmoji(emoji: string): Promise<string[]>;
  /** The tray menu: "open this chat". Returns the unsubscribe function. */
  onOpenChat(handler: (chatId: string) => void): Promise<() => void>;
  /** The main window is being hidden by a close (the red button, ⌘W): a recording must stop and be kept first (KINIG-156). Not sent for minimizing or ⌘H. */
  onMainWindowHiding(handler: () => void): Promise<() => void>;

  // ---- startup and database backups (slice 3) ----
  /** The journal or the "Database is corrupted" window with a list of backups. */
  startupState(): Promise<StartupState>;
  confirmDatabaseUpgrade(): Promise<StartupState>;
  syncStatus(): Promise<SyncView>;
  onSyncStatusChanged(handler: () => void): Promise<() => void>;
  syncLogin(server: string, login: string, password: string): Promise<SyncView>;
  syncNow(): Promise<void>;
  syncListQuarantine(after?: QuarantineCursor): Promise<QuarantineEntry[]>;
  syncListConflicts(id: string, after?: string): Promise<ConflictPage>;
  syncRestoreQuarantine(id: string): Promise<void>;
  syncDiscardQuarantine(id: string): Promise<void>;
  syncSignOut(): Promise<SyncView>;
  syncDeleteAccount(password: string): Promise<SyncView>;
  syncReissueStatus(): Promise<RecoveryKitStatus>;
  syncPrepareReissue(password: string): Promise<string>;
  syncSaveReissue(): Promise<boolean>;
  syncSubmitReissue(): Promise<boolean>;
  syncCancelReissue(): Promise<void>;
  readonly syncCredentials: SyncCredentialsApi;
  /**
   * Restore from the backup `name` (only when the journal is not open; a repeated call during restoring is an error).
   * The reply is where the previous Markdown copy folder was moved.
   */
  restoreBackup(name: string): Promise<RestoreOutcome>;
  /** The integrity check found corruption in the running database. Returns the unsubscribe function. */
  onDatabaseCorrupt(handler: () => void): Promise<() => void>;
  /** Restart the application for the restore (after the `onDatabaseCorrupt` event). */
  restartForRecovery(): Promise<void>;

  // ---- Telegram import and search (slice 4) ----
  /**
   * "Choose result.json...": the system dialog (called from Rust, the path does not reach the frontend), reading and
   * parsing the file. Cancelling the dialog - `null`. The wrong file - `import_not_telegram`, unreadable -
   * `import_file_unreadable`, over 1 GB - `import_file_too_large`; nothing is written.
   */
  importTelegramOpen(): Promise<ImportOpened | null>;
  /**
   * "Import": the chosen chats (Telegram ids) of the parsed file. The reply comes at the end; progress is the
   * `onImportProgress` event. Someone else's or a forgotten session - `import_session_expired`, a second import -
   * `import_in_progress`.
   */
  importTelegramRun(session: number, chatIds: readonly string[]): Promise<ImportReport>;
  /** "Stop": the running import finishes the current batch and stops. */
  importTelegramStop(): Promise<void>;
  /** The import window is closed: the parsed file is forgotten. */
  importTelegramClose(): Promise<void>;
  /** The progress of the running import after each batch. Returns the unsubscribe function. */
  onImportProgress(handler: (progress: ImportProgress) => void): Promise<() => void>;
  /**
   * Entry search: the input as is (Rust decides word forms and prefix). Newer entries on top; `before` - the next page;
   * chats with a matching name come on the first one. An empty query - an empty page.
   */
  searchMessages(query: string, options?: { filters?: SearchFilters; before?: FeedCursor; limit?: number }): Promise<SearchPage>;

  // ---- AI agent access (slice 4a, ADR-0009): main window only ----
  /** The flag, the mode, the chats marked "visible to the agent", the socket state and the connection snippets. */
  getAgentAccess(): Promise<AgentAccess>;
  /** Turn the access on or off. The window shows the warning on enabling before the call. */
  setAgentEnabled(enabled: boolean): Promise<void>;
  setAgentMode(mode: AgentMode): Promise<void>;
  /** The chats visible to the agent (the whole list). A chat with `aiExcluded` and a nonexistent one are not accepted (`chat_not_found`). */
  setAgentChats(chatIds: readonly string[]): Promise<void>;
  /** The call log, newest on top; `before` - the `id` of the last row of the previous page. */
  listAgentLog(before?: number): Promise<AgentLogPage>;
  /** The entries a call touched; one deleted forever comes with `message: null`. */
  listAgentLogEntries(logId: number): Promise<AgentLogEntry[]>;

  // ---- settings window (slice 4b; settings live only in SQLite since slice 5d, ADR-0022) ----
  /** Open the settings window from the main window (optionally navigating directly to a section like `"sync"`). */
  openSettings(section?: string): Promise<void>;
  /**
   * Open an entry from the call log in the main window feed. Rust checks the entry: deleted forever or in the trash -
   * `message_not_found`; the content is not given to the settings window.
   */
  settingsOpenEntry(id: string): Promise<void>;
  /** Settings changed: by the window, another window or an agent's text-size change (other people's edits are seen within seconds). Returns the unsubscribe function. */
  onSettingsChanged(handler: () => void): Promise<() => void>;
  /** The main window asks the already-open settings window to switch to a section (e.g. `"sync"`). */
  onSettingsNavigate?: (handler: (section: string) => void) => Promise<() => void>;
  /** The settings window asks to open an entry: the main window opens the chat at that entry. Returns the unsubscribe function. */
  onOpenMessage(handler: (target: { chatId: string; messageId: string }) => void): Promise<() => void>;

  // ---- "On this day" (slice 5) ----
  /** The Inbox "On this day" card; `null` - there are no entries of this date in past years or the card is hidden for today. */
  getOnThisDay(): Promise<OnThisDay | null>;
  /** "Hide until tomorrow": `date` is the card's `today`; until the end of this journal day the card is not shown (locally). */
  dismissOnThisDay(date: string): Promise<void>;

  // ---- the year's forest (slice 6): main window only ----
  /**
   * The table of one year: every day with its cell, season, notes, stage and the start of its first entry, plus the
   * current journal day and the year of the oldest entry. `weekdaySource` is sent once per session, only for the debug
   * log. A year outside 1000..9999 is `invalid_date`.
   */
  getForestYear(year: number, firstWeekday: FirstWeekday, weekdaySource?: WeekdaySource): Promise<ForestYear>;
  /**
   * The entry a click on a day opens: the open chat if it has entries that day, otherwise the chat with the most entries,
   * the Inbox on a tie; `null` for an empty day. `currentChatId` is `null` when no chat is open.
   */
  getForestDayTarget(date: string, currentChatId: string | null): Promise<ForestTarget | null>;
  /** Remembers how much of the forest is shown and whether it is the board or the calendar (local, not synced). */
  setForestView(view: ForestView, mode: ForestMode): Promise<void>;

  // ---- attachments (slice 7): main window only ----
  /**
   * The paperclip: the system file dialog (called from Rust, paths do not reach the frontend); every chosen file becomes a tile
   * of the chat's draft. Cancelling attaches nothing. The first error stops the rest and comes back in `error` together with the
   * tiles that made it.
   */
  attachPick(chatId: string): Promise<AttachOutcome>;
  /**
   * A paste: the bytes of an image or a file from the clipboard. `nameHint` is only a hint and is cleaned in Rust (a nameless
   * paste is named `pasted-HHMMSS.<ext>`). More than 64 MiB - `attachment_too_large`.
   */
  attachPaste(chatId: string, bytes: Uint8Array, nameHint?: string): Promise<AttachmentView>;
  /** Claims a drop: `token` comes from `onAttachmentsDropped`, is single-use and expires. Folders are skipped and counted. */
  attachDropped(token: string, chatId: string): Promise<AttachOutcome>;
  /**
   * Whether a chat is open to receive an attachment (`false`: the trash, or no chat). Only then does Rust read the image of a drag that
   * has no file (a picture from Telegram or a browser) when it enters the window; otherwise nothing is read or held.
   */
  setDropTarget(active: boolean): Promise<void>;
  /** The x on a tile: the draft attachment and its file go. */
  removeDraftAttachment(chatId: string, attachmentId: string): Promise<void>;
  /**
   * "Details" on a tile (slice 7b): a name (the stem; Rust keeps the original extension), a description, a spoiler flag (images only).
   * `changes` has only the fields that were edited: an absent key leaves the field, `null` clears a name or a description, `spoiler` is
   * `true` or `false`. Counting and normalizing are Rust's (the UI counter is advisory). Returns the tile as it is now. A rule broken is
   * `attachment_details_invalid`, an unknown tile `attachment_not_found`; nothing is written on an error.
   */
  setDraftAttachmentDetails(attachmentId: string, changes: AttachmentDetailsChanges): Promise<AttachmentView>;
  /**
   * The same for a sent attachment (the dialog from the entry, and "Hide as spoiler" from the context menu, which sends only `spoiler`).
   * The entry does not become "edited". An entry in the trash is `message_in_trash`, a read-only attachment `read_only`.
   */
  setAttachmentDetails(attachmentId: string, changes: AttachmentDetailsChanges): Promise<AttachmentView>;
  /** Open an attachment in its system app (a clone; documents are opened, everything else is shown in the file manager). */
  openAttachment(attachmentId: string): Promise<void>;
  /** Files are dragged over the window (`true`) or left it / were dropped (`false`): the "Drop to attach" overlay. */
  onAttachmentsDrag(handler: (over: boolean) => void): Promise<() => void>;
  /** Files were dropped on the window: the one-time token for `attachDropped`, never a path. */
  onAttachmentsDropped(handler: (token: string) => void): Promise<() => void>;

  // ---- voice notes (slice 7a): main window only ----
  /**
   * Saves a recording as a new entry of the chat: no text, one `audio` attachment. `bytes` are the recorder's file, `durationMs` is the
   * recorder's own clock (1 s to 30 min). Rust decides the container from the first bytes. With `replyToId` the note is a reply, like a
   * text one. Under a second - `voice_too_short`, over the limit - `voice_too_long`, no such chat - `chat_not_found`, a file that is not
   * a recording - `attachment_unreadable`, no space - `disk_full`; nothing is written on an error. `waveform` is the recorder's peaks
   * (64 bytes, 0 to 255): cosmetic and local, so peaks that do not fit are dropped and the note is saved all the same.
   */
  sendVoice(
    chatId: string,
    bytes: Uint8Array,
    durationMs: number,
    replyToId?: string | null,
    waveform?: Uint8Array | null,
  ): Promise<MessageView>;
  /**
   * The stored bytes of a voice note, for the player's waveform decoder (a note without peaks, from an import or an older version).
   * Up to 16 MiB; a larger file, a missing one or an unknown id is an error (`attachment_too_large`, `attachment_not_found`).
   */
  readVoiceForWaveform(attachmentId: string): Promise<ArrayBuffer>;
  /**
   * Saves the peaks the decoder computed: 64 bytes, or an empty array for "this file cannot be decoded, do not try again". Local to
   * this device; the first value wins. A wrong length is `attachment_unreadable`, an id that is not a voice note `attachment_not_found`.
   */
  setAttachmentWaveform(attachmentId: string, peaks: Uint8Array): Promise<void>;
  /** "Open settings" on the "Microphone access is off" line: the system's microphone privacy page. A fixed page, no argument. */
  openMicrophoneSettings(): Promise<void>;
  /**
   * The microphone is shared by the two windows that record, and each has its own recorder (KINIG-153). `true` asks for it before the device is
   * opened: the answer is `false` when the other window holds it, so a second recording never starts. `false` lets it go; the answer is `true`.
   * Windows that reload or hide let go by themselves.
   */
  holdMicrophone(held: boolean): Promise<boolean>;

  // ---- stickers and GIFs (slice 5c): main window only ----
  /** The Stickers tab: the recent stickers, the packs ("From Telegram" first, then in the order added) and whether a bot token is saved (a flag). */
  getStickerLibrary(): Promise<StickerLibrary>;
  /**
   * Downloads the pack named by `link` (`https://t.me/addstickers/<name>`, `t.me/addstickers/<name>` or a bare name) and writes it all or nothing;
   * the answer comes when it is written. One job at a time (`sticker_pack_busy`). Without a saved token `sticker_pack_no_token` and no request.
   * Cancelling (`cancelStickerPack`) rejects it with `sticker_pack_cancelled`, which is not an error for the window. The progress is `onStickerPackProgress`.
   */
  addStickerPack(link: string): Promise<StickerPackAdded>;
  /** Stops the running pack job; nothing is added. Idempotent: with no job it does nothing. */
  cancelStickerPack(): Promise<void>;
  /** "Remove pack": the pack and its library files go; the stickers already sent stay in the entries. */
  removeStickerPack(packId: string): Promise<void>;
  /**
   * Click on a sticker: a new entry of `chatId` with an empty body and the sticker as its one picture; `replyToId` is a pending reply, as for `sendVoice`.
   * The text draft and the tiles are not touched. `sticker_not_found` (no such library sticker), `sticker_unreadable` (its file failed the probe again).
   */
  sendSticker(chatId: string, stickerId: string, replyToId?: string | null): Promise<MessageView>;
  /** The GIFs tab: the journal's own live, uncovered GIFs, one per content, newest first. */
  listJournalGifs(): Promise<JournalGif[]>;
  /** A click on a GIF of the tab: a copy of that GIF as a new entry (a reply like `sendSticker`). A covered or missing one is `attachment_not_found`. */
  sendGifAgain(chatId: string, attachmentId: string, replyToId?: string | null): Promise<MessageView>;
  /** The pack job's progress (counts only). Returns the unsubscribe function. */
  onStickerPackProgress(handler: (progress: StickerPackProgress) => void): Promise<() => void>;

  // ---- Telegram bot token (slice 5c): settings window only; the token never comes back ----
  getTelegramTokenState(): Promise<TelegramTokenState>;
  /** Saves the token in the OS secret store. `telegram_token_invalid`, `secret_store_unavailable`, `secret_store_denied`. */
  setTelegramBotToken(token: string): Promise<TelegramTokenState>;
  /** Deletes the saved token (always asks the secret store, whatever the flag says). */
  clearTelegramBotToken(): Promise<TelegramTokenState>;

  // ---- capture window (slice 2): a separate set of commands, Inbox only ----
  /** Everything the window needs on showing: language, text size, today's context, the append target, the draft, an error. */
  captureState(): Promise<CaptureState>;
  /** Enter: a new entry in the Inbox. */
  captureSend(body: string): Promise<CaptureOutcome>;
  /** Cmd+Enter: append to the last entry (if Rust decided it is allowed) or a new entry; the reply says what was done. */
  captureAppend(body: string): Promise<CaptureOutcome>;
  captureSaveDraft(body: string): Promise<void>;
  /** Hide the window (after sending, Esc, loss of focus). */
  captureHide(): Promise<void>;
  /**
   * Fit the window height to the content (logical px, together with the transparent margin for the shadow). Rust clamps
   * the value to the range `layout.capture.window-min-height … window-max-height`; the width and the top of the window do not change.
   */
  captureResize(height: number): Promise<void>;
  /** The emoji chosen in the capture window picker goes first in the shared "recent" list; the reply is the whole list. */
  captureAddRecentEmoji(emoji: string): Promise<string[]>;
  /** A recording of the capture window (KINIG-153): like `sendVoice`, but always a new entry in the Inbox, with no chat and no reply to name. */
  captureSendVoice(bytes: Uint8Array, durationMs: number, waveform?: Uint8Array | null): Promise<MessageView>;
  /** The capture window's `holdMicrophone`. */
  captureHoldMicrophone(held: boolean): Promise<boolean>;
  /** The capture window's `openMicrophoneSettings`. */
  captureOpenMicrophoneSettings(): Promise<void>;
}
