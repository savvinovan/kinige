import { useTranslation } from "react-i18next";
import type { TagSummary } from "../../api/generated/TagSummary";
import { Icon } from "../icons/Icon";
import "./composer-rich.css";

interface TagAutocompleteProps {
  listId: string;
  items: readonly TagSummary[];
  activeIndex: number;
  onSelect: (tag: string) => void;
  onHover: (index: number) => void;
}

export const tagOptionId = (listId: string, index: number) => `${listId}-opt-${index}`;

/** Floating `#tag` suggestion popover above the composer while typing `#...` (slice 17). */
export function TagAutocomplete({ listId, items, activeIndex, onSelect, onHover }: TagAutocompleteProps) {
  const { t } = useTranslation();
  if (items.length === 0) return null;
  return (
    <div id={listId} className="composer-tags" role="listbox" aria-label={t("composerFormat.tagSuggestions")}>
      {items.map((item, idx) => (
        <button
          key={item.tag}
          id={tagOptionId(listId, idx)}
          type="button"
          role="option"
          aria-selected={idx === activeIndex}
          className={idx === activeIndex ? "composer-tags__item composer-tags__item--active" : "composer-tags__item"}
          onMouseDown={(event) => event.preventDefault()}
          onMouseEnter={() => onHover(idx)}
          onClick={() => onSelect(item.tag)}
        >
          <span className="composer-tags__name">
            <Icon name="hash" />
            <span>{item.tag}</span>
          </span>
          <span className="composer-tags__count">{item.count}</span>
        </button>
      ))}
    </div>
  );
}
