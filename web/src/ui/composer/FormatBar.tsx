import { useTranslation } from "react-i18next";
import { Icon, type IconName } from "../icons/Icon";
import type { FormatCommand } from "./markdownEdit";
import "./composer-rich.css";

interface FormatBarProps {
  preview: boolean;
  onCommand: (command: FormatCommand) => void;
  onTogglePreview: () => void;
  onOpenTemplates?: () => void;
}

const COMMANDS: readonly {
  id: FormatCommand;
  icon: IconName;
  labelKey:
    | "composerFormat.bold"
    | "composerFormat.italic"
    | "composerFormat.strike"
    | "composerFormat.code"
    | "composerFormat.codeBlock"
    | "composerFormat.link"
    | "composerFormat.bullet"
    | "composerFormat.checklist"
    | "composerFormat.quote";
}[] = [
  { id: "bold", icon: "bold", labelKey: "composerFormat.bold" },
  { id: "italic", icon: "italic", labelKey: "composerFormat.italic" },
  { id: "strike", icon: "strikethrough", labelKey: "composerFormat.strike" },
  { id: "code", icon: "code", labelKey: "composerFormat.code" },
  { id: "codeBlock", icon: "codeBlock", labelKey: "composerFormat.codeBlock" },
  { id: "link", icon: "link", labelKey: "composerFormat.link" },
  { id: "bullet", icon: "list", labelKey: "composerFormat.bullet" },
  { id: "checklist", icon: "checklist", labelKey: "composerFormat.checklist" },
  { id: "quote", icon: "quote", labelKey: "composerFormat.quote" },
];

/** Compact Markdown formatting toolbar & inline preview switch above the composer field (slice 17). */
export function FormatBar({ preview, onCommand, onTogglePreview, onOpenTemplates }: FormatBarProps) {
  const { t } = useTranslation();
  return (
    <div className="composer-format" role="toolbar" aria-label={t("composerFormat.toolbar")}>
      {COMMANDS.map((item) => (
        <button
          key={item.id}
          type="button"
          className="composer-format__btn"
          title={t(item.labelKey)}
          aria-label={t(item.labelKey)}
          disabled={preview}
          onMouseDown={(event) => event.preventDefault()}
          onClick={() => onCommand(item.id)}
        >
          <Icon name={item.icon} />
        </button>
      ))}
      <span className="composer-format__sep" aria-hidden="true" />
      {onOpenTemplates ? (
        <button
          type="button"
          className="composer-format__btn"
          title={t("templates.toolbarButton")}
          aria-label={t("templates.toolbarButton")}
          onMouseDown={(event) => event.preventDefault()}
          onClick={onOpenTemplates}
        >
          <Icon name="template" />
        </button>
      ) : null}
      <button
        type="button"
        className={preview ? "composer-format__btn composer-format__btn--active" : "composer-format__btn"}
        title={t("composerFormat.preview")}
        aria-label={t("composerFormat.preview")}
        aria-pressed={preview}
        onMouseDown={(event) => event.preventDefault()}
        onClick={onTogglePreview}
      >
        <Icon name="eye" />
      </button>
    </div>
  );
}
