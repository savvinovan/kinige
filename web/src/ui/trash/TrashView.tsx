import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import type { Language } from "../../api/generated/Language";
import type { TrashItem } from "../../api/generated/TrashItem";
import type { TrashedChat } from "../../api/generated/TrashedChat";
import { MessageAttachments } from "../attachments/MessageAttachments";
import { stickerOf } from "../attachments/stickerRule";
import { StickerImage } from "../stickers/StickerImage";
import { renderContextMarkdown } from "../capture/contextMarkdown";
import { Button } from "../controls/Button";
import { formatDayLabel } from "../feed/dates";
import { Modal } from "../settings/Modal";
import { StatusNote } from "../settings/StatusNote";
import { ReactionRow } from "../reactions/ReactionRow";
import { ChatTile } from "../sidebar/ChatTile";
import "../message/markdown.css";
import "./trash.css";

interface TrashViewProps {
  items: readonly TrashItem[];
  language: Language;
  /** Today's `journal_date` (`YYYY-MM-DD`) for the "Today" and "Yesterday" labels: Rust sends it. */
  today: string;
  /** The entry an action is currently running on (restore or delete): its buttons are unavailable meanwhile. */
  busyId?: string | null;
  /** All entries with an in-flight restore/purge action so concurrent actions on different rows never unlock each other. */
  busyIds?: ReadonlySet<string>;
  /** The already translated error of the last action: `role="alert"` above the list. */
  error?: string;
  onRestore: (id: string) => void;
  /** Only after the "Delete forever" confirmation. */
  onPurge: (id: string) => void;
  /** A click on a photo or a file card of a trashed entry (slice 7): it opens in the system app. Without it they are only shown. */
  onOpenAttachment?: (attachmentId: string) => void;
  /** Slice 17: chats moved to Trash (restorable for 30 days, or permanently purged). */
  trashedChats?: readonly TrashedChat[];
  busyChatIds?: ReadonlySet<string>;
  onRestoreChat?: (id: string) => void;
  onPurgeChat?: (id: string) => void;
}

/**
 * The trash: opens in place of the feed. One bubble per entry: the chat emoji and name, the entry day, "N days left", the entry text
 * (as in the feed, without actions, clamped by lines), "Restore" and "Delete forever". "Delete forever" first
 * asks for confirmation (the only confirmation in the app: the action is irreversible; the default focus is on "Cancel").
 * There is no "Empty trash" button. There is no heading above the list, as above the feed; an empty trash is a quiet line.
 */
export function TrashView({
  items,
  language,
  today,
  busyId = null,
  busyIds,
  error,
  onRestore,
  onPurge,
  onOpenAttachment,
  trashedChats = [],
  busyChatIds,
  onRestoreChat,
  onPurgeChat,
}: TrashViewProps) {
  const { t } = useTranslation();
  const [confirming, setConfirming] = useState<TrashItem | null>(null);
  const [confirmingChat, setConfirmingChat] = useState<TrashedChat | null>(null);
  const labels = { today: t("feed.today"), yesterday: t("feed.yesterday") };
  const taskLabels = { done: t("message.taskDone"), todo: t("message.taskTodo") };
  const isEmpty = items.length === 0 && trashedChats.length === 0;

  return (
    // The scrollable area takes keyboard focus, like the feed.
    <section className="trash" aria-label={t("trash.label")} tabIndex={0}>
      <div className="trash__column">
        {error ? (
          <StatusNote tone="error" icon="alert" role="alert">
            {error}
          </StatusNote>
        ) : null}
        {trashedChats.length > 0 ? (
          <div className="trash__section">
            <h2 className="trash__section-title">{t("chatTrash.sectionTitle")}</h2>
            <ol className="trash__list">
              {trashedChats.map((chat) => {
                const busy = busyChatIds?.has(chat.id) ?? false;
                const left = chat.daysLeft <= 0 ? t("trash.deletesToday") : t("trash.daysLeft", { count: chat.daysLeft });
                return (
                  <li key={chat.id}>
                    <article className="trash-entry" aria-busy={busy || undefined}>
                      <header className="trash-entry__head">
                        <span className="trash-entry__chat" title={chat.title}>
                          <ChatTile chat={{ emoji: chat.icon ?? "", tint: chat.color }} name={chat.title} size="small" />
                          <span className="trash-entry__name">{chat.title}</span>
                        </span>
                        <span className="trash-entry__when">
                          {t("chatTrash.entriesCount", { count: chat.messageCount })} · {left}
                        </span>
                      </header>
                      <footer className="trash-entry__actions">
                        <Button
                          variant="secondary"
                          aria-label={t("chatTrash.restoreLabel", { name: chat.title })}
                          aria-disabled={busy || undefined}
                          onClick={() => {
                            if (!busy) onRestoreChat?.(chat.id);
                          }}
                        >
                          {t("trash.restore")}
                        </Button>
                        <Button
                          className="trash__danger"
                          aria-label={t("chatTrash.purgeLabel", { name: chat.title })}
                          aria-disabled={busy || undefined}
                          onClick={() => {
                            if (!busy) setConfirmingChat(chat);
                          }}
                        >
                          {t("trash.purge")}
                        </Button>
                      </footer>
                    </article>
                  </li>
                );
              })}
            </ol>
          </div>
        ) : null}
        {isEmpty ? (
          <p className="trash__empty">{t("trash.empty")}</p>
        ) : items.length > 0 ? (
          <ol className="trash__list">
            {items.map((item) => {
              const { message } = item;
              const chat = item.chatIsInbox && item.chatTitle === "" ? t("chat.inbox") : item.chatTitle;
              const busy = busyId === message.id || (busyIds?.has(message.id) ?? false);
              const sticker = stickerOf(message.bodyMd, message.attachments);
              const left = item.daysLeft <= 0 ? t("trash.deletesToday") : t("trash.daysLeft", { count: item.daysLeft });
              return (
                <li key={message.id}>
                  <article className="trash-entry" aria-busy={busy || undefined}>
                    <header className="trash-entry__head">
                      <span className="trash-entry__chat" title={chat}>
                        <ChatTile chat={{ emoji: item.chatIcon ?? "", tint: item.chatColor }} name={chat} size="small" />
                        <span className="trash-entry__name">{chat}</span>
                      </span>
                      <span className="trash-entry__when">
                        {formatDayLabel(message.journalDate, today, language, labels)} · {left}
                      </span>
                    </header>
                    {sticker ? (
                      // A sticker in the trash is drawn as a sticker too (slice 5c), with no viewer behind it.
                      <StickerImage attachment={sticker} />
                    ) : message.attachments.length > 0 ? (
                      // The photos and files go to the trash with the entry and show there until it is restored or deleted for good.
                      <MessageAttachments
                        attachments={message.attachments}
                        onOpenImage={(id) => onOpenAttachment?.(id)}
                        onOpenFile={(id) => onOpenAttachment?.(id)}
                      />
                    ) : null}
                    <div
                      className="markdown trash-entry__text"
                      // The same safe rendering as in the feed (markdown.ts), only without links and Tab stops.
                      dangerouslySetInnerHTML={{ __html: renderContextMarkdown(message.bodyMd, taskLabels) }}
                    />
                    {/* The chips show but cannot be changed: an entry in the trash is not edited (slice 5a). */}
                    <ReactionRow reactions={message.reactions} outside />
                    <footer className="trash-entry__actions">
                      <Button
                        variant="secondary"
                        aria-label={t("trash.restoreLabel", { chat })}
                        aria-disabled={busy || undefined}
                        onClick={() => {
                          if (!busy) onRestore(message.id);
                        }}
                      >
                        {t("trash.restore")}
                      </Button>
                      <Button
                        className="trash__danger"
                        aria-label={t("trash.purgeLabel", { chat })}
                        aria-disabled={busy || undefined}
                        onClick={() => {
                          if (!busy) setConfirming(item);
                        }}
                      >
                        {t("trash.purge")}
                      </Button>
                    </footer>
                  </article>
                </li>
              );
            })}
          </ol>
        ) : null}
      </div>
      {confirming ? (
        <PurgeConfirm
          title={t("trash.confirm.title")}
          text={t("trash.confirm.text")}
          onCancel={() => setConfirming(null)}
          onConfirm={() => {
            const { id } = confirming.message;
            setConfirming(null);
            onPurge(id);
          }}
        />
      ) : null}
      {confirmingChat ? (
        <PurgeConfirm
          title={t("chatTrash.purgeConfirmTitle", { name: confirmingChat.title })}
          text={t("chatTrash.purgeConfirmText")}
          onCancel={() => setConfirmingChat(null)}
          onConfirm={() => {
            const { id } = confirmingChat;
            setConfirmingChat(null);
            onPurgeChat?.(id);
          }}
        />
      ) : null}
    </section>
  );
}

/** The "Delete forever?" confirmation: the default focus is on "Cancel", Esc and the backdrop cancel. */
function PurgeConfirm({ title, text, onCancel, onConfirm }: { title: string; text: string; onCancel: () => void; onConfirm: () => void }) {
  const { t } = useTranslation();
  const actions = useRef<HTMLDivElement>(null);
  // Modal puts focus on the close button in its own effect, which runs after the effects of its descendants: the move to "Cancel" (the first
  // action button) happens later, in a microtask.
  useEffect(() => {
    queueMicrotask(() => actions.current?.querySelector("button")?.focus());
  }, []);
  return (
    <Modal title={title} closeLabel={t("common.close")} onClose={onCancel}>
      <div className="trash-confirm">
        <p className="trash-confirm__text">{text}</p>
        <div className="trash-confirm__actions" ref={actions}>
          <Button variant="secondary" onClick={onCancel}>
            {t("trash.confirm.cancel")}
          </Button>
          <Button className="trash__danger" onClick={onConfirm}>
            {t("trash.confirm.purge")}
          </Button>
        </div>
      </div>
    </Modal>
  );
}

/** Confirmation modal when deleting a chat to Trash from the sidebar menu (slice 17). */
export function DeleteChatConfirm({
  name,
  count,
  onCancel,
  onConfirm,
}: {
  name: string;
  count: number;
  onCancel: () => void;
  onConfirm: () => void;
}) {
  const { t } = useTranslation();
  const actions = useRef<HTMLDivElement>(null);
  useEffect(() => {
    queueMicrotask(() => actions.current?.querySelector("button")?.focus());
  }, []);
  return (
    <Modal title={t("chatTrash.deleteConfirmTitle", { name })} closeLabel={t("common.close")} onClose={onCancel}>
      <div className="trash-confirm">
        <p className="trash-confirm__text">{t("chatTrash.deleteConfirmText", { count })}</p>
        <div className="trash-confirm__actions" ref={actions}>
          <Button variant="secondary" onClick={onCancel}>
            {t("trash.confirm.cancel")}
          </Button>
          <Button className="trash__danger" onClick={onConfirm}>
            {t("chatTrash.deleteConfirmAction")}
          </Button>
        </div>
      </div>
    </Modal>
  );
}
