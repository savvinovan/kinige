import type { PointerEvent, ReactNode } from "react";
import type { ReactionView } from "../../api/generated/ReactionView";
import type { ReactionCounts } from "../reactions/useMessageReactions";
import type { Caption } from "./MessageCaption";
import type { MoveTarget } from "./moveTargets";

export interface MessageProps {
  /** Message text in Markdown. Raw HTML in it is not rendered (§6). */
  markdown: string;
  /** When it was sent; the time is shown in 24-hour format in the entry's time zone (`timeZone`), or in the window's zone without it. */
  sentAt: Date;
  /** IANA time zone the entry was created in (`created_tz`). */
  timeZone?: string;
  /** "failed" - not sent: a "Not sent. Retry" line under the text. */
  status?: "sent" | "failed";
  /** Highlighted message (found by search, jump by link): a different fill of the bubble. */
  highlighted?: boolean;
  onRetry?: () => void;
  /** Click on a link in the text: the address goes to the system browser (the `open_external_url` command). Without a handler the link opens nothing. */
  onOpenLink?: (url: string) => void;
  /** Show the action row without hover (for stories and "hover" state snapshots). */
  showActions?: boolean;

  // Slice 3. All props are optional; without handlers the D1 behavior: buttons are drawn and disabled.
  /** The entry is a task: a checkbox before the text. */
  isTask?: boolean;
  /** The task is done: the checkbox is checked, the text is muted. */
  taskDone?: boolean;
  /** Favorite: a quiet star next to the time. */
  favorite?: boolean;
  /** Pinned inside the chat (slice 15): a quiet pin mark next to the time. */
  pinned?: boolean;
  /** The entry was added by an AI agent (`origin = 'agent'`, slice 4a): a quiet "added by agent" mark in the time line. */
  byAgent?: boolean;
  /** The entry was created by a newer version (group in an unsupported `sv`): actions are disabled, copying is allowed. */
  readOnly?: boolean;
  /** Reply quote (slice 5, `ReplyQuote`): sits at the top of the bubble, above the text. Normal mode only. */
  quote?: ReactNode;
  /** The entry's photos and files (slice 7, `MessageAttachments`): between the quote and the text. Not shown while editing. */
  attachments?: ReactNode;
  /**
   * The entry has no text and its last attachment is a voice note player (slice 7a): the time sits at the bottom right on the player's own meta
   * line ("0:40, 20.7 KB"), as in Telegram, so the bubble reserves no extra line for it.
   */
  timeBeside?: boolean;
  /** Every attachment of the entry is a picture (KINIG-132): the album fills the bubble edge to edge, and without text the time is a pill on it. */
  imagesOnly?: boolean;
  /**
   * Slice 5c: the entry is drawn as a sticker (`stickerOf`: no text, one uncovered sticker). `attachments` is the sticker's picture; the bubble has no frame, the time is a
   * pill on the picture and the chips go under it. The entry has no "Edit" (hidden, not disabled), and the window passes no details for it.
   */
  sticker?: boolean;
  /** KINIG-136: a single photo's description as the one line of the entry (no text): the time sits at its end and there is no pill. */
  caption?: Caption;
  /** KINIG-136: "Attachment details…" in the entry's menu (an entry with attachments that have details). */
  onAttachmentDetails?: () => void;
  /** Opens locally saved alternatives if sync found concurrent edits. */
  onVersions?: () => void;
  /** Slice 5a: the live reactions, as chips under the text with the time at the end of their row; the keys of every emoji the entry has had; the counts the caps use. */
  reactions?: readonly ReactionView[];
  reactionKeysHad?: readonly string[]; reactionCounts?: ReactionCounts;
  /** Put (`on`) or remove a reaction. Without it the chips are plain labels and the bar has no reaction buttons. */
  onReact?: (emoji: string, on: boolean) => void;
  /** Entry tags (lower case, without `#`), determined by Rust: highlighted and clickable in the text. */
  tags?: readonly string[];
  /** Words of the entry found by search, as written in it (Rust returns them): highlighted whole (slice 4). */
  markTerms?: readonly string[];
  /**
   * view - normal; editing - the text is replaced by the edit field; deleted - muted, "Deleted · Restore" instead of the time,
   * no action row and no menu (decision 1 of slice 3).
   */
  mode?: "view" | "editing" | "deleted";
  /** Start editing (row button, menu item). The parent turns `editing` mode on. */
  onEdit?: () => void;
  /** Enter in the edit field: non-empty text. */
  onSaveEdit?: (text: string) => void;
  /** Esc in the edit field. */
  onCancelEdit?: () => void;
  /** Already translated save-edit error: a `role="alert"` line inside the bubble. */
  editError?: string;
  /** Item "Make a task" / "Remove task": `on` is the new state. */
  onToggleTask?: (on: boolean) => void;
  /** Click on the task checkbox: `done` is the new state. */
  onToggleDone?: (done: boolean) => void;
  onToggleFavorite?: (on: boolean) => void;
  onTogglePin?: (on: boolean) => void;
  onChangeDate?: () => void;
  onReply?: () => void;
  onSelect?: () => void;
  onHistory?: () => void;
  /** Feed multi-select mode is active: suppress hover actions, drag, and context menu on individual bubbles. */
  selectionMode?: boolean;
  onDelete?: () => void;
  onRestore?: () => void;
  /** Click on `- [ ]` inside the text: `index` is the box's ordinal number in the bubble (from zero), `checked` is the new state. */
  onToggleTaskItem?: (index: number, checked: boolean) => void;
  /** Click on a tag: the tag in lower case, without `#`. */
  onTagClick?: (tag: string) => void;
  /** Acceptance decision: chats for the "Move to chat" item (the current one is marked) and the move to the chosen one. Without a handler the item is disabled. */
  moveTargets?: readonly MoveTarget[];
  onMoveTo?: (chatId: string) => void;
  /**
   * Mouse button press on the bubble: the parent decides whether to start dragging to a chat (`useRecordDrag`). The bubble hands over
   * the event and the element itself (its copy is the "ghost"). Not called while editing, on a deleted bubble and on a read-only entry.
   */
  onDragStart?: (event: PointerEvent<HTMLElement>, plate: HTMLElement) => void;
}
