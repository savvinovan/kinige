import { useTranslation } from "react-i18next";
import { Icon } from "../icons/Icon";
import "./selection-bar.css";

interface ActionToastProps {
  message: string;
  onUndo?: () => void;
}

/** Quiet bottom toast for batch delete (with Undo) and batch move / navigation feedback. */
export function ActionToast({ message, onUndo }: ActionToastProps) {
  const { t } = useTranslation();
  return (
    <div className="action-toast" role="status" aria-live="polite">
      <span>{message}</span>
      {onUndo ? (
        <button type="button" className="action-toast__undo" onClick={onUndo}>
          <Icon name="undo" />
          <span>{t("toast.undo")}</span>
        </button>
      ) : null}
    </div>
  );
}
