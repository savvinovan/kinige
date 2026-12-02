import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { FeedMessage } from "../feed/buildFeed";

interface UseSelectionOptions {
  messages: readonly FeedMessage[];
  /** Currently open chat (or `null` for trash); changing chats clears selection permanently. */
  chatId: string | null;
  /** Deleted ids still displayed muted in place; excluded from selection and range selection. */
  deletedIds?: ReadonlySet<string>;
}

const EMPTY_SET: ReadonlySet<string> = new Set();

function isSelectable(message: FeedMessage, deletedIds?: ReadonlySet<string>): boolean {
  return message.readOnly !== true && !deletedIds?.has(message.id);
}

/**
 * Telegram-style multi-select state for the open feed (slice 14):
 * - enter via context menu "Select" or Cmd/Ctrl + click;
 * - click toggles an entry, Shift + click selects the contiguous range from the last anchor;
 * - read-only and deleted entries are never selected;
 * - Escape or switching chats clears the selection permanently.
 */
export function useSelection({ messages, chatId, deletedIds }: UseSelectionOptions) {
  const [prevChat, setPrevChat] = useState(chatId);
  const [selectedIds, setSelectedIds] = useState<ReadonlySet<string>>(EMPTY_SET);
  const anchorRef = useRef<string | null>(null);
  const messagesRef = useRef(messages);
  const deletedRef = useRef(deletedIds);

  // Render-time reset on chat switch (A -> B -> A never resurrects Chat A's selection).
  if (prevChat !== chatId) {
    setPrevChat(chatId);
    if (selectedIds.size > 0) setSelectedIds(EMPTY_SET);
  }

  useEffect(() => {
    messagesRef.current = messages;
    deletedRef.current = deletedIds;
  });

  useEffect(() => {
    anchorRef.current = null;
  }, [chatId]);

  /** Selected live, writable entries in chronological feed order. */
  const selectedMessages = useMemo(
    () => messages.filter((m) => selectedIds.has(m.id) && isSelectable(m, deletedIds)),
    [messages, selectedIds, deletedIds],
  );
  const active = selectedMessages.length > 0;

  const clear = useCallback(() => {
    setSelectedIds((prev) => (prev.size === 0 ? prev : EMPTY_SET));
    anchorRef.current = null;
  }, []);

  // Escape exits selection mode when no modal, dialog (e.g. Lightbox, EmojiPopover), or menu is open.
  useEffect(() => {
    if (!active) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || event.defaultPrevented) return;
      if (document.querySelector(".modal, [role='dialog'], [role='menu']")) return;
      event.preventDefault();
      clear();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [active, clear]);

  const enter = useCallback((id: string) => {
    const found = messagesRef.current.find((m) => m.id === id);
    if (!found || !isSelectable(found, deletedRef.current)) return;
    setSelectedIds(new Set([id]));
    anchorRef.current = id;
  }, []);

  const toggle = useCallback((id: string, shiftKey = false) => {
    const target = messagesRef.current.find((m) => m.id === id);
    if (!target || !isSelectable(target, deletedRef.current)) return;
    setSelectedIds((prev) => {
      const next = new Set(prev);
      const anchor = anchorRef.current;
      if (shiftKey && anchor !== null) {
        const list = messagesRef.current;
        const from = list.findIndex((m) => m.id === anchor);
        const to = list.findIndex((m) => m.id === id);
        if (from >= 0 && to >= 0) {
          const [start, end] = from <= to ? [from, to] : [to, from];
          for (let i = start; i <= end; i += 1) {
            const item = list[i];
            if (item && isSelectable(item, deletedRef.current)) next.add(item.id);
          }
          return next;
        }
      }
      if (next.has(id)) next.delete(id);
      else next.add(id);
      anchorRef.current = next.size === 0 ? null : id;
      return next;
    });
  }, []);

  return { selectedIds, active, enter, toggle, clear, selectedMessages };
}
