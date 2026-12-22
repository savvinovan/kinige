import { useEffect, useId, useMemo, useRef, useState, type KeyboardEvent } from "react";
import { useTranslation } from "react-i18next";
import { Icon, type IconName } from "../icons/Icon";
import "./command-palette.css";

export type PaletteSection = "views" | "chats" | "actions";

export interface PaletteItem {
  id: string;
  section: PaletteSection;
  label: string;
  hint?: string;
  keywords?: string;
  icon?: IconName;
  emoji?: string | null;
  onSelect: () => void;
}

export interface CommandPaletteProps {
  items: readonly PaletteItem[];
  onClose: () => void;
  /** Optional initial query (for Storybook stories / tests). */
  initialQuery?: string;
}

const SECTION_ORDER: readonly PaletteSection[] = ["views", "chats", "actions"];

function matchesQuery(item: PaletteItem, needle: string): number {
  if (needle === "") return 1;
  const label = item.label.toLowerCase();
  if (label.startsWith(needle)) return 3;
  if (label.includes(needle)) return 2;
  const hay = `${item.hint ?? ""} ${item.keywords ?? ""}`.toLowerCase();
  return hay.includes(needle) ? 1 : 0;
}

/** Keyboard-first Command Palette (`⌘K` / `Ctrl+K`) for instant navigation and quick actions (slice 18). */
export function CommandPalette({ items, onClose, initialQuery = "" }: CommandPaletteProps) {
  const { t } = useTranslation();
  const listId = useId();
  const panelRef = useRef<HTMLDivElement>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  const onCloseRef = useRef(onClose);
  const selectedActionRef = useRef(false);
  const [query, setQuery] = useState(initialQuery);
  const [activeIndex, setActiveIndex] = useState(0);
  const [opener] = useState(() => (document.activeElement instanceof HTMLElement ? document.activeElement : null));

  useEffect(() => {
    onCloseRef.current = onClose;
  });

  const grouped = useMemo(() => {
    const needle = query.trim().toLowerCase();
    const flat: PaletteItem[] = [];
    const sections: { section: PaletteSection; items: { item: PaletteItem; flatIndex: number }[] }[] = [];
    for (const section of SECTION_ORDER) {
      const matched = items
        .filter((item) => item.section === section)
        .map((item) => ({ item, score: matchesQuery(item, needle) }))
        .filter((entry) => entry.score > 0)
        .sort((a, b) => b.score - a.score);
      if (matched.length === 0) continue;
      const rows = matched.map(({ item }) => {
        const flatIndex = flat.length;
        flat.push(item);
        return { item, flatIndex };
      });
      sections.push({ section, items: rows });
    }
    return { flat, sections };
  }, [items, query]);

  const safeIndex = grouped.flat.length === 0 ? 0 : Math.min(activeIndex, grouped.flat.length - 1);
  const activeOptionId = grouped.flat.length > 0 ? `${listId}-item-${safeIndex}` : undefined;

  // Focus trap & document-level Escape / Tab guard so focus never escapes behind the modal scrim.
  useEffect(() => {
    inputRef.current?.focus();
    const onDocKeyDown = (event: globalThis.KeyboardEvent) => {
      if (event.isComposing) return;
      if (event.key === "Escape") {
        if (event.defaultPrevented) return;
        event.preventDefault();
        event.stopPropagation();
        onCloseRef.current();
        return;
      }
      if (event.key === "Tab") {
        event.preventDefault();
        inputRef.current?.focus();
      }
    };
    const onFocusIn = (event: FocusEvent) => {
      const panel = panelRef.current;
      if (panel && event.target instanceof Node && !panel.contains(event.target)) {
        inputRef.current?.focus();
      }
    };
    document.addEventListener("keydown", onDocKeyDown, true);
    document.addEventListener("focusin", onFocusIn);
    return () => {
      document.removeEventListener("keydown", onDocKeyDown, true);
      document.removeEventListener("focusin", onFocusIn);
      if (!selectedActionRef.current && opener?.isConnected) {
        opener.focus();
      }
    };
  }, [opener]);

  // Keep the keyboard-selected row scrolled into view for long chat lists.
  useEffect(() => {
    if (!activeOptionId) return;
    const node = document.getElementById(activeOptionId);
    if (node && typeof node.scrollIntoView === "function") {
      node.scrollIntoView({ block: "nearest" });
    }
  }, [activeOptionId]);

  const runItem = (item: PaletteItem) => {
    selectedActionRef.current = true;
    // Return focus to opener synchronously before action runs so any Modal opened by `item.onSelect()`
    // captures the real background opener rather than the unmounting palette input.
    if (opener?.isConnected) opener.focus();
    onClose();
    item.onSelect();
  };

  const onKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.nativeEvent.isComposing) return;
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      onClose();
      return;
    }
    if (grouped.flat.length === 0) return;
    if (event.key === "ArrowDown") {
      event.preventDefault();
      setActiveIndex((idx) => (idx + 1) % grouped.flat.length);
      return;
    }
    if (event.key === "ArrowUp") {
      event.preventDefault();
      setActiveIndex((idx) => (idx - 1 + grouped.flat.length) % grouped.flat.length);
      return;
    }
    if (event.key === "Enter") {
      const chosen = grouped.flat[safeIndex];
      if (chosen) {
        event.preventDefault();
        runItem(chosen);
      }
    }
  };

  const sectionTitle = (section: PaletteSection) => {
    if (section === "views") return t("palette.sectionViews");
    if (section === "chats") return t("palette.sectionChats");
    return t("palette.sectionActions");
  };

  return (
    <div className="palette" role="presentation">
      <div className="palette__scrim" aria-hidden="true" onClick={onClose} />
      <div className="palette__panel" role="dialog" aria-modal="true" aria-label={t("palette.title")} ref={panelRef}>
        <div className="palette__search-row">
          <span className="palette__search-icon" aria-hidden="true">
            <Icon name="command" />
          </span>
          <input
            ref={inputRef}
            type="search"
            className="palette__input"
            value={query}
            placeholder={t("palette.placeholder")}
            aria-label={t("palette.placeholder")}
            role="combobox"
            aria-expanded="true"
            aria-controls={listId}
            aria-activedescendant={activeOptionId}
            aria-autocomplete="list"
            autoComplete="off"
            onChange={(event) => {
              setQuery(event.target.value);
              setActiveIndex(0);
            }}
            onKeyDown={onKeyDown}
          />
          <kbd className="palette__kbd">Esc</kbd>
        </div>

        <div id={listId} className="palette__results" role="listbox" aria-label={t("palette.title")}>
          {grouped.sections.length === 0 ? (
            <p className="palette__empty">{t("palette.empty")}</p>
          ) : (
            grouped.sections.map((group) => (
              <div key={group.section} className="palette__group" role="group" aria-label={sectionTitle(group.section)}>
                <div className="palette__group-title">{sectionTitle(group.section)}</div>
                {group.items.map(({ item, flatIndex }) => {
                  const selected = flatIndex === safeIndex;
                  return (
                    <button
                      key={item.id}
                      id={`${listId}-item-${flatIndex}`}
                      type="button"
                      role="option"
                      tabIndex={-1}
                      aria-selected={selected}
                      className={selected ? "palette__row palette__row--active" : "palette__row"}
                      onMouseEnter={() => setActiveIndex(flatIndex)}
                      onMouseDown={(event) => event.preventDefault()}
                      onClick={() => runItem(item)}
                    >
                      <span className="palette__row-icon" aria-hidden="true">
                        {item.emoji ? (
                          <span className="palette__emoji">{item.emoji}</span>
                        ) : (
                          <Icon name={item.icon ?? "chevronRight"} />
                        )}
                      </span>
                      <span className="palette__row-label">{item.label}</span>
                      {item.hint ? <span className="palette__row-hint">{item.hint}</span> : null}
                    </button>
                  );
                })}
              </div>
            ))
          )}
        </div>
      </div>
    </div>
  );
}
