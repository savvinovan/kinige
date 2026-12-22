import { useTranslation } from "react-i18next";
import type { NoteTemplate } from "../../api/generated/NoteTemplate";
import { Icon } from "../icons/Icon";
import "./composer-rich.css";

interface TemplateAutocompleteProps {
  listId: string;
  items: readonly NoteTemplate[];
  activeIndex: number;
  onSelect: (template: NoteTemplate) => void;
  onHover: (index: number) => void;
  onManage?: () => void;
}

export const templateOptionId = (listId: string, index: number) => `${listId}-tpl-${index}`;

/** Floating `/template` suggestion popover above the composer while typing `/...` (slice 18). */
export function TemplateAutocomplete({
  listId,
  items,
  activeIndex,
  onSelect,
  onHover,
  onManage,
}: TemplateAutocompleteProps) {
  const { t } = useTranslation();
  if (items.length === 0) return null;
  return (
    <div className="composer-tags">
      <div id={listId} role="listbox" aria-label={t("templates.suggestions")}>
        {items.map((item, idx) => (
          <button
            key={item.id}
            id={templateOptionId(listId, idx)}
            type="button"
            role="option"
            aria-selected={idx === activeIndex}
            className={idx === activeIndex ? "composer-tags__item composer-tags__item--active" : "composer-tags__item"}
            onMouseDown={(event) => event.preventDefault()}
            onMouseEnter={() => onHover(idx)}
            onClick={() => onSelect(item)}
          >
            <span className="composer-tags__name">
              <Icon name="template" />
              <span>{item.title}</span>
            </span>
            <span className="composer-tags__count">/{item.slug}</span>
          </button>
        ))}
      </div>
      {onManage ? (
        <button
          type="button"
          className="composer-tags__footer"
          onMouseDown={(event) => event.preventDefault()}
          onClick={onManage}
        >
          <Icon name="settings" />
          <span>{t("templates.manage")}</span>
        </button>
      ) : null}
    </div>
  );
}
