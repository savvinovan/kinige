import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { type KinigeApi, errorCode } from "../../api/KinigeApi";
import type { ErrorCode } from "../../api/generated/ErrorCode";
import type { Language } from "../../api/generated/Language";
import type { MessageRevisionView } from "../../api/generated/MessageRevisionView";
import { CalendarDialog } from "../calendar/CalendarDialog";
import type { FeedActions, FeedSelection } from "../feed/Feed";
import type { FeedMessage } from "../feed/buildFeed";
import { RevisionHistoryModal } from "../history/RevisionHistoryModal";
import type { MoveTarget } from "../message/moveTargets";
import { ActionToast } from "../selection/ActionToast";
import { SelectionBar } from "../selection/SelectionBar";
import { useSelection } from "../selection/useSelection";
import type { FocusTarget } from "./useFeed";

interface UseFeedPowerFeaturesOptions {
  api: KinigeApi;
  selected: string | null;
  today: string;
  language: Language;
  messages: readonly FeedMessage[];
  deletedIds?: ReadonlySet<string>;
  moveTargets: readonly MoveTarget[];
  baseActions: FeedActions;
  onReplyToMessage: (message: FeedMessage) => void;
  onRefreshFeed: () => Promise<void>;
  onRefreshChats: () => Promise<void>;
  onMutated: () => void;
  onOpenEntry: (chatId: string, messageId: string) => void;
  onFocus: (target: FocusTarget) => void;
  onError: (code: ErrorCode | null) => void;
}

interface ToastState {
  message: string;
  undoIds?: readonly string[];
}

interface HistoryState {
  messageId: string;
  currentBody: string;
  readOnly: boolean;
  loading: boolean;
  revisions: readonly MessageRevisionView[];
  restoringId: string | null;
  error: ErrorCode | null;
}

const TOAST_MS = 6000;
const COPIED_MS = 1800;

function isEditableElement(target: EventTarget | null): boolean {
  if (!(target instanceof Element)) return false;
  return Boolean(target.closest("input, textarea, [contenteditable='true'], [contenteditable='']"));
}

/**
 * Orchestrates slice 14 main-window features:
 * 1. Telegram-style multi-select (batch delete with Undo toast, batch move, batch copy)
 * 2. Reply to any live entry in the feed
 * 3. Version History modal with reversible restore
 * 4. Jump to Date from day labels in the feed
 * 5. Weighted Random Entry (⌘R / Ctrl+R and profile menu)
 */
export function useFeedPowerFeatures({
  api,
  selected,
  today,
  language,
  messages,
  deletedIds,
  moveTargets,
  baseActions,
  onReplyToMessage,
  onRefreshFeed,
  onRefreshChats,
  onMutated,
  onOpenEntry,
  onFocus,
  onError,
}: UseFeedPowerFeaturesOptions) {
  const { t } = useTranslation();
  const selection = useSelection({ messages, chatId: selected, deletedIds });
  const [busy, setBusy] = useState(false);
  const [copied, setCopied] = useState(false);
  const [toast, setToast] = useState<ToastState | null>(null);
  const [history, setHistory] = useState<HistoryState | null>(null);
  const [jumpDate, setJumpDate] = useState<string | null>(null);
  const toastTimer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const copiedTimer = useRef<ReturnType<typeof setTimeout> | null>(null);

  const messagesRef = useRef(messages);
  useEffect(() => {
    messagesRef.current = messages;
  });

  useEffect(() => {
    return () => {
      if (toastTimer.current) clearTimeout(toastTimer.current);
      if (copiedTimer.current) clearTimeout(copiedTimer.current);
    };
  }, []);

  const showToast = useCallback((next: ToastState) => {
    if (toastTimer.current) clearTimeout(toastTimer.current);
    setToast(next);
    toastTimer.current = setTimeout(() => setToast(null), TOAST_MS);
  }, []);

  const handleBatchDelete = useCallback(async () => {
    const ids = selection.selectedMessages.map((m) => m.id);
    if (ids.length === 0 || busy) return;
    setBusy(true);
    try {
      const deleted = await api.feedExtras.deleteMessages(ids);
      selection.clear();
      if (deleted > 0) {
        onMutated();
        await Promise.all([onRefreshChats(), onRefreshFeed()]);
        showToast({ message: t("selection.deletedToast", { count: deleted }), undoIds: ids });
      }
    } catch (reason: unknown) {
      onError(errorCode(reason));
    } finally {
      setBusy(false);
    }
  }, [api, busy, selection, onMutated, onRefreshChats, onRefreshFeed, showToast, t, onError]);

  const handleUndoDelete = useCallback(async () => {
    const ids = toast?.undoIds;
    if (!ids || ids.length === 0) return;
    setToast(null);
    if (toastTimer.current) clearTimeout(toastTimer.current);
    try {
      const restored = await api.feedExtras.restoreMessages(ids);
      if (restored > 0) {
        onMutated();
        await Promise.all([onRefreshChats(), onRefreshFeed()]);
      }
    } catch (reason: unknown) {
      onError(errorCode(reason));
    }
  }, [api, toast, onMutated, onRefreshChats, onRefreshFeed, onError]);

  const handleBatchMove = useCallback(
    async (targetChatId: string) => {
      const ids = selection.selectedMessages.map((m) => m.id);
      if (ids.length === 0 || busy) return;
      setBusy(true);
      try {
        const moved = await api.feedExtras.moveMessages(ids, targetChatId);
        selection.clear();
        if (moved > 0) {
          onMutated();
          await Promise.all([onRefreshChats(), onRefreshFeed()]);
          showToast({ message: t("selection.movedToast", { count: moved }) });
        }
      } catch (reason: unknown) {
        onError(errorCode(reason));
      } finally {
        setBusy(false);
      }
    },
    [api, busy, selection, onMutated, onRefreshChats, onRefreshFeed, showToast, t, onError],
  );

  const handleBatchCopy = useCallback(async () => {
    const text = selection.selectedMessages
      .map((m) => m.bodyMd.trim())
      .filter((s) => s.length > 0)
      .join("\n\n");
    if (!text) return;
    try {
      await navigator.clipboard.writeText(text);
      setCopied(true);
      if (copiedTimer.current) clearTimeout(copiedTimer.current);
      copiedTimer.current = setTimeout(() => setCopied(false), COPIED_MS);
    } catch {
      // Clipboard denied: keep selection open without crashing.
    }
  }, [selection.selectedMessages]);

  const openHistory = useCallback(
    (messageId: string) => {
      const found = messagesRef.current.find((m) => m.id === messageId);
      if (!found) return;
      setHistory({
        messageId,
        currentBody: found.bodyMd,
        readOnly: found.readOnly === true,
        loading: true,
        revisions: [],
        restoringId: null,
        error: null,
      });
      api.feedExtras
        .listMessageRevisions(messageId)
        .then((revisions) =>
          setHistory((cur) => (cur && cur.messageId === messageId ? { ...cur, loading: false, revisions } : cur)),
        )
        .catch((reason: unknown) =>
          setHistory((cur) =>
            cur && cur.messageId === messageId ? { ...cur, loading: false, error: errorCode(reason) } : cur,
          ),
        );
    },
    [api],
  );

  const restoreRevision = useCallback(
    async (revision: MessageRevisionView) => {
      if (!history || history.restoringId !== null) return;
      const targetId = history.messageId;
      setHistory((cur) => (cur ? { ...cur, restoringId: revision.id, error: null } : cur));
      try {
        const updated = await api.editMessage(targetId, revision.bodyMd);
        onMutated();
        await onRefreshFeed();
        const revisions = await api.feedExtras.listMessageRevisions(targetId);
        setHistory((cur) =>
          cur && cur.messageId === targetId
            ? { ...cur, currentBody: updated.bodyMd, revisions, restoringId: null, error: null }
            : cur,
        );
      } catch (reason: unknown) {
        setHistory((cur) =>
          cur && cur.messageId === targetId ? { ...cur, restoringId: null, error: errorCode(reason) } : cur,
        );
      }
    },
    [api, history, onMutated, onRefreshFeed],
  );

  const openRandomEntry = useCallback(async () => {
    try {
      const target = await api.feedExtras.getRandomEntry(null);
      if (!target) {
        showToast({ message: t("randomEntry.empty") });
        return;
      }
      selection.clear();
      onOpenEntry(target.chatId, target.messageId);
    } catch (reason: unknown) {
      onError(errorCode(reason));
    }
  }, [api, selection, onOpenEntry, showToast, t, onError]);

  // Global ⌘R / Ctrl+R shortcut for weighted random entry (PRD §2.3).
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (!(event.metaKey || event.ctrlKey) || event.shiftKey || event.altKey || event.code !== "KeyR") return;
      if (isEditableElement(event.target)) return;
      if (document.querySelector(".modal")) return;
      event.preventDefault();
      void openRandomEntry();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [openRandomEntry]);

  const handlePickJumpDate = useCallback(
    async (date: string) => {
      setJumpDate(null);
      if (!selected) return;
      try {
        const target = await api.feedExtras.getDateJumpTarget(selected, date);
        if (!target) {
          showToast({ message: t("jumpDate.empty") });
          return;
        }
        onFocus({ chatId: target.chatId, messageId: target.messageId, terms: [], nonce: 0 });
      } catch (reason: unknown) {
        onError(errorCode(reason));
      }
    },
    [api, selected, onFocus, showToast, t, onError],
  );

  const feedActions: FeedActions = useMemo(
    () => ({
      ...baseActions,
      onReply: (id: string) => {
        const found = messagesRef.current.find((m) => m.id === id);
        if (found) onReplyToMessage(found);
      },
      onSelect: selection.enter,
      onHistory: openHistory,
    }),
    [baseActions, onReplyToMessage, selection.enter, openHistory],
  );

  const feedSelection: FeedSelection = useMemo(
    () => ({
      active: selection.active,
      selectedIds: selection.selectedIds,
      onToggle: selection.toggle,
    }),
    [selection.active, selection.selectedIds, selection.toggle],
  );

  const canCopy = selection.selectedMessages.some((m) => m.bodyMd.trim().length > 0);
  const selectionBar: ReactNode = selection.active ? (
    <SelectionBar
      count={selection.selectedMessages.length}
      moveTargets={moveTargets}
      canCopy={canCopy}
      copied={copied}
      busy={busy}
      onMoveTo={(chatId) => void handleBatchMove(chatId)}
      onCopy={() => void handleBatchCopy()}
      onDelete={() => void handleBatchDelete()}
      onCancel={selection.clear}
    />
  ) : undefined;

  const overlays: ReactNode = (
    <>
      {history ? (
        <RevisionHistoryModal
          currentBody={history.currentBody}
          revisions={history.revisions}
          language={language}
          loading={history.loading}
          restoringId={history.restoringId}
          readOnly={history.readOnly}
          error={history.error ? t(`error.${history.error}`) : undefined}
          onRestore={(rev) => void restoreRevision(rev)}
          onClose={() => setHistory(null)}
        />
      ) : null}
      {jumpDate !== null ? (
        <CalendarDialog
          value={jumpDate}
          today={today}
          language={language}
          title={t("jumpDate.title")}
          onPick={(date) => void handlePickJumpDate(date)}
          onClose={() => setJumpDate(null)}
        />
      ) : null}
      {toast ? (
        <ActionToast
          message={toast.message}
          onUndo={toast.undoIds ? () => void handleUndoDelete() : undefined}
        />
      ) : null}
    </>
  );

  return {
    feedActions,
    feedSelection,
    selectionBar,
    onDayClick: selected !== null ? setJumpDate : undefined,
    openRandomEntry,
    overlays,
  };
}
