import { useState } from "react";
import { useTranslation } from "react-i18next";
import type { MessageView } from "../../api/generated/MessageView";
import { summaryOf, summaryText } from "../attachments/summaryText";
import { IconButton } from "../controls/IconButton";
import "./pinned-bar.css";

interface PinnedBarProps {
  chatId: string;
  messages: readonly MessageView[];
  onJump: (messageId: string) => void;
  onUnpin?: (messageId: string) => void;
}

/**
 * Telegram-style pinned message bar directly below the chat top bar (slice 15).
 * Clicking the bar jumps to the currently displayed pinned entry and cycles to the next one when multiple are pinned.
 */
export function PinnedBar({ chatId, messages, onJump, onUnpin }: PinnedBarProps) {
  const { t } = useTranslation();
  const [state, setState] = useState<{ chatId: string; index: number }>({ chatId, index: 0 });
  if (messages.length === 0) return null;

  const activeIndex = state.chatId === chatId ? state.index % messages.length : 0;
  const current = messages[activeIndex] ?? messages[0];
  if (!current) return null;

  const plain = current.bodyMd.replace(/\s+/g, " ").trim();
  const excerpt =
    plain.length > 0
      ? plain
      : current.attachments.length > 0
        ? summaryText(summaryOf(current.attachments), t)
        : t("pinned.label");

  const label =
    messages.length > 1
      ? t("pinned.labelIndex", { index: activeIndex + 1, total: messages.length })
      : t("pinned.label");

  const handleJump = () => {
    onJump(current.id);
    if (messages.length > 1) {
      setState({ chatId, index: (activeIndex + 1) % messages.length });
    }
  };

  // Up to 5 indicator ticks on the accent bar (mirrors Telegram's multi-pin rail).
  const ticks = Math.min(messages.length, 5);
  const activeTick = Math.min(activeIndex, ticks - 1);

  return (
    <div className="pinned-bar" role="region" aria-label={t("pinned.label")}>
      <button type="button" className="pinned-bar__main" onClick={handleJump} aria-label={`${t("pinned.jumpTo")}: ${excerpt}`}>
        <span className="pinned-bar__rail" aria-hidden="true">
          {Array.from({ length: ticks }, (_, i) => (
            <span
              key={i}
              className={`pinned-bar__tick${i === activeTick ? " pinned-bar__tick--active" : ""}`}
            />
          ))}
        </span>
        <span className="pinned-bar__body">
          <span className="pinned-bar__title">{label}</span>
          <span className="pinned-bar__excerpt">{excerpt}</span>
        </span>
      </button>
      {onUnpin && !current.readOnly ? (
        <IconButton
          icon="close"
          label={t("pinned.unpin")}
          onClick={() => onUnpin(current.id)}
        />
      ) : null}
    </div>
  );
}
