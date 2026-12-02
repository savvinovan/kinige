import { useState } from "react";
import { useTranslation } from "react-i18next";
import { IconButton } from "../controls/IconButton";
import { Icon } from "../icons/Icon";
import { ContextMenu, positionBelow, type MenuItem, type MenuPosition } from "../menu/ContextMenu";
import type { MoveTarget } from "../message/moveTargets";
import { ChatTile } from "../sidebar/ChatTile";
import "./selection-bar.css";

interface SelectionBarProps {
  count: number;
  moveTargets?: readonly MoveTarget[];
  canCopy: boolean;
  copied?: boolean;
  busy?: boolean;
  error?: string;
  onMoveTo: (chatId: string) => void;
  onCopy: () => void;
  onDelete: () => void;
  onCancel: () => void;
}

const CHAT_PREFIX = "chat:";

/**
 * Bottom action bar replacing the composer when feed multi-select is active (slice 14):
 * shows the selected count, Move to chat…, Copy, Delete, and Cancel.
 */
export function SelectionBar({
  count,
  moveTargets = [],
  canCopy,
  copied = false,
  busy = false,
  error,
  onMoveTo,
  onCopy,
  onDelete,
  onCancel,
}: SelectionBarProps) {
  const { t } = useTranslation();
  const [menuPos, setMenuPos] = useState<MenuPosition | null>(null);
  const canMove = !busy && moveTargets.some((target) => !target.current);

  const chatItems: MenuItem[] = moveTargets.map((target, index) => ({
    id: `${CHAT_PREFIX}${target.id}`,
    label: target.name,
    tile: <ChatTile chat={target} name={target.name} />,
    disabled: target.current,
    separatorBefore: index > 0 && target.group !== moveTargets[index - 1]?.group,
  }));

  return (
    <div className="selection-bar-wrap">
      {error ? (
        <p className="selection-bar__error" role="alert">
          {error}
        </p>
      ) : null}
      <div className="selection-bar" role="toolbar" aria-label={t("selection.bar")}>
        <div className="selection-bar__left">
          <IconButton icon="close" label={t("selection.cancel")} onClick={onCancel} />
          <span className="selection-bar__count">{t("selection.count", { count })}</span>
        </div>
        <div className="selection-bar__actions">
          <button
            type="button"
            className="selection-bar__btn"
            disabled={!canMove}
            aria-haspopup="menu"
            aria-expanded={menuPos !== null}
            onClick={(event) => setMenuPos(positionBelow(event.currentTarget))}
          >
            <Icon name="moveTo" />
            <span>{t("selection.move")}</span>
          </button>
          <button
            type="button"
            className="selection-bar__btn"
            disabled={!canCopy || busy}
            onClick={onCopy}
          >
            <Icon name={copied ? "done" : "copy"} />
            <span>{copied ? t("selection.copied") : t("selection.copy")}</span>
          </button>
          <button
            type="button"
            className="selection-bar__btn selection-bar__btn--danger"
            disabled={busy || count === 0}
            onClick={onDelete}
          >
            <Icon name="trash" />
            <span>{t("selection.delete")}</span>
          </button>
        </div>
      </div>
      {menuPos ? (
        <ContextMenu
          items={chatItems}
          position={menuPos}
          label={t("message.moveMenu")}
          onClose={() => setMenuPos(null)}
          onSelect={(id) => {
            setMenuPos(null);
            if (id.startsWith(CHAT_PREFIX)) onMoveTo(id.slice(CHAT_PREFIX.length));
          }}
        />
      ) : null}
    </div>
  );
}
