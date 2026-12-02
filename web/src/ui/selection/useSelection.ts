import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { FeedMessage } from "../feed/buildFeed";

interface UseSelectionOptions {
  messages: readonly FeedMessage[];
  /** Currently open chat (or `null` for trash); changing chats clears selection automatically. */
  chatId: string | null;
  /** Deleted ids still displayed muted in place; excluded from range selection. */
  deletedIds?: ReadonlySet<string>;
}

const EMPTY_SET: ReadonlySet<string> = new Set();

/**
 * Telegram-style multi-select state for the open feed (slice 14):
 * - enter via context menu "Select" or Cmd/Ctrl + click;
 * - click toggles an entry, Shift + click selects the contiguous range from the last anchor;
 * - Escape or switching chats clears the selection.
 */
export function useSelection({ messages, chatId, deletedIds }: UseSelectionOptions) {
  const [state, setState] = useState<{ chatId: string | null; ids: ReadonlySet<string> }>({
    chatId,
    ids: EMPTY_SET,
  });
  const anchorRef = useRef<{ chatId: string | null; id: string | null }>({ chatId, id: null });
  const messagesRef = useRef(messages);
  const deletedRef = useRef(deletedIds);
  const chatIdRef = useRef(chatId);
  useEffect(() => {
    messagesRef.current = messages;
    deletedRef.current = deletedIds;
    chatIdRef.current = chatId;
  });

  const selectedIds = state.chatId === chatId ? state.ids : EMPTY_SET;
  const active = selectedIds.size > 0;

  const clear = useCallback(() => {
    setState((prev) => (prev.ids.size === 0 && prev.chatId === chatIdRef.current ? prev : { chatId: chatIdRef.current, ids: EMPTY_SET }));
    anchorRef.current = { chatId: chatIdRef.current, id: null };
  }, []);

  // Escape exits selection mode when no modal/menu intercepted it first.
  useEffect(() => {
    if (!active) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || event.defaultPrevented) return;
      if (document.querySelector(".modal, [role='menu']")) return;
      event.preventDefault();
      clear();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [active, clear]);

  const enter = useCallback((id: string) => {
    if (deletedRef.current?.has(id)) return;
    const currentChat = chatIdRef.current;
    setState({ chatId: currentChat, ids: new Set([id]) });
    anchorRef.current = { chatId: currentChat, id };
  }, []);

  const toggle = useCallback((id: string, shiftKey = false) => {
    if (deletedRef.current?.has(id)) return;
    const currentChat = chatIdRef.current;
    setState((prev) => {
      const base = prev.chatId === currentChat ? prev.ids : EMPTY_SET;
      const next = new Set(base);
      const anchor = anchorRef.current.chatId === currentChat ? anchorRef.current.id : null;
      if (shiftKey && anchor !== null) {
        const list = messagesRef.current;
        const from = list.findIndex((m) => m.id === anchor);
        const to = list.findIndex((m) => m.id === id);
        if (from >= 0 && to >= 0) {
          const [start, end] = from <= to ? [from, to] : [to, from];
          for (let i = start; i <= end; i += 1) {
            const item = list[i];
            if (item && !deletedRef.current?.has(item.id)) next.add(item.id);
          }
          return { chatId: currentChat, ids: next };
        }
      }
      if (next.has(id)) next.delete(id);
      else next.add(id);
      anchorRef.current = { chatId: currentChat, id: next.size === 0 ? null : id };
      return { chatId: currentChat, ids: next };
    });
  }, []);

  /** Selected entries in chronological feed order (for copying text cleanly). */
  const selectedMessages = useMemo(
    () => messages.filter((m) => selectedIds.has(m.id) && !deletedIds?.has(m.id)),
    [messages, selectedIds, deletedIds],
  );

  return { selectedIds, active, enter, toggle, clear, selectedMessages };
}
