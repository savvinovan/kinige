import { useTranslation } from "react-i18next";
import type { Language } from "../../api/generated/Language";
import type { SmartEntry } from "../../api/generated/SmartEntry";
import type { SmartViewKind } from "../../api/generated/SmartViewKind";
import { summaryOf, summaryText } from "../attachments/summaryText";
import { IconButton } from "../controls/IconButton";
import { Icon } from "../icons/Icon";
import { ChatTile } from "../sidebar/ChatTile";
import { longDay } from "../forest/forestText";
import "./smart-view.css";

export type SmartViewTab = "favorites" | "tasks";

interface SmartViewPaneProps {
  tab: SmartViewTab;
  kind: SmartViewKind;
  items: readonly SmartEntry[];
  hasMore: boolean;
  loading: boolean;
  error?: string;
  language: Language;
  onChangeKind: (kind: SmartViewKind) => void;
  onOpenEntry: (chatId: string, messageId: string, journalDate: string) => void;
  onToggleTaskDone: (messageId: string, done: boolean) => void;
  onRemoveFavorite: (messageId: string) => void;
  onClose: () => void;
}

const TASK_FILTERS: readonly { kind: SmartViewKind; key: "smart.tasksOpen" | "smart.tasksDone" | "smart.tasksAll" }[] = [
  { kind: "tasks_open", key: "smart.tasksOpen" },
  { kind: "tasks_done", key: "smart.tasksDone" },
  { kind: "tasks_all", key: "smart.tasksAll" },
];

/**
 * Cross-chat Smart View pane for Favorites and Tasks (slice 15): lists matching live entries
 * across all chats with one-click task completion / unfavorite and click-to-jump into context.
 */
export function SmartViewPane({
  tab,
  kind,
  items,
  hasMore,
  loading,
  error,
  language,
  onChangeKind,
  onOpenEntry,
  onToggleTaskDone,
  onRemoveFavorite,
  onClose,
}: SmartViewPaneProps) {
  const { t } = useTranslation();
  const title = tab === "favorites" ? t("smart.favorites") : t("smart.tasks");
  const emptyKey =
    kind === "favorites"
      ? "smart.emptyFavorites"
      : kind === "tasks_open"
        ? "smart.emptyTasksOpen"
        : kind === "tasks_done"
          ? "smart.emptyTasksDone"
          : "smart.emptyTasksAll";

  return (
    <section className="smart-view" aria-label={title}>
      <header className="smart-view__header">
        <div className="smart-view__heading">
          <h1 className="smart-view__title">{title}</h1>
          {tab === "tasks" ? (
            <div className="smart-view__filters" role="group" aria-label={t("smart.tasks")}>
              {TASK_FILTERS.map((f) => (
                <button
                  key={f.kind}
                  type="button"
                  className={`smart-view__pill${kind === f.kind ? " smart-view__pill--active" : ""}`}
                  aria-pressed={kind === f.kind}
                  onClick={() => onChangeKind(f.kind)}
                >
                  {t(f.key)}
                </button>
              ))}
            </div>
          ) : null}
        </div>
        <IconButton icon="close" label={t("common.close")} onClick={onClose} />
      </header>

      {error ? (
        <p className="smart-view__error" role="alert">
          {error}
        </p>
      ) : null}

      <div className="smart-view__scroll">
        <div className="smart-view__column">
          {loading && items.length === 0 ? null : items.length === 0 ? (
            <p className="smart-view__empty">{t(emptyKey)}</p>
          ) : (
            <ul className="smart-view__list">
              {items.map((entry) => {
                const { message } = entry;
                const done = message.taskDoneAt != null;
                const chatName = entry.chatIsInbox ? t("chat.inbox") : entry.chatTitle;
                const plain = message.bodyMd.replace(/\s+/g, " ").trim();
                const preview =
                  plain.length > 0
                    ? plain
                    : message.attachments.length > 0
                      ? summaryText(summaryOf(message.attachments), t)
                      : "";
                return (
                  <li key={message.id} className={`smart-view__card${done && tab === "tasks" ? " smart-view__card--done" : ""}`}>
                    {tab === "tasks" ? (
                      <button
                        type="button"
                        role="checkbox"
                        className={`smart-view__check${done ? " smart-view__check--done" : ""}`}
                        aria-checked={done}
                        aria-label={done ? t("smart.markOpen") : t("smart.markDone")}
                        disabled={message.readOnly}
                        onClick={() => onToggleTaskDone(message.id, !done)}
                      >
                        {done ? <Icon name="done" /> : null}
                      </button>
                    ) : null}

                    <button
                      type="button"
                      className="smart-view__open"
                      aria-label={`${t("smart.openInChat")}: ${chatName}`}
                      onClick={() => onOpenEntry(message.chatId, message.id, message.journalDate)}
                    >
                      <span className="smart-view__meta">
                        <span className="smart-view__chat">
                          <ChatTile
                            chat={{
                              emoji: entry.chatIcon ?? "",
                              tint: entry.chatColor,
                            }}
                            name={chatName}
                          />
                          <span className="smart-view__chat-name">{chatName}</span>
                        </span>
                        <span className="smart-view__date">{longDay(message.journalDate, language)}</span>
                      </span>
                      <span className="smart-view__text">{preview}</span>
                    </button>

                    {tab === "favorites" && !message.readOnly ? (
                      <IconButton
                        icon="favorite"
                        label={t("smart.removeFavorite")}
                        onClick={() => onRemoveFavorite(message.id)}
                      />
                    ) : null}
                  </li>
                );
              })}
            </ul>
          )}
          {hasMore ? <p className="smart-view__more">{t("smart.moreNotice", { count: items.length })}</p> : null}
        </div>
      </div>
    </section>
  );
}
