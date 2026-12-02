import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { type KinigeApi, errorCode } from "../../api/KinigeApi";
import type { ErrorCode } from "../../api/generated/ErrorCode";
import type { Language } from "../../api/generated/Language";
import type { MessageView } from "../../api/generated/MessageView";
import type { SmartEntry } from "../../api/generated/SmartEntry";
import type { SmartViewKind } from "../../api/generated/SmartViewKind";
import type { UpdateInfo } from "../../api/generated/UpdateInfo";
import type { AboutUpdater } from "../about/AboutDialog";
import { PinnedBar } from "../pinned/PinnedBar";
import type { SidebarSmartNav } from "../sidebar/Sidebar";
import { SmartViewPane, type SmartViewTab } from "../smart/SmartViewPane";

interface UseDailyComfortOptions {
  api: KinigeApi;
  selected: string | null;
  language: Language;
  mutations: number;
  onMutated: () => void;
  onRefreshFeed: () => Promise<void>;
  onJumpInChat: (messageId: string) => void;
  onOpenEntry: (chatId: string, messageId: string) => void;
  onError: (code: ErrorCode | null) => void;
}

/**
 * Orchestrates slice 15 runtime state:
 * 1. Per-chat pinned messages bar + pin/unpin flag handler
 * 2. Cross-chat Smart Views (Favorites & Tasks) + live sidebar counts
 * 3. Forest undergrowth reread recording on navigation from search / On This Day / random / smart views
 * 4. Built-in signed auto-updater controls inside AboutDialog
 */
export function useDailyComfort(opts: UseDailyComfortOptions) {
  const { api, selected, language, mutations, onMutated, onRefreshFeed, onJumpInChat, onOpenEntry, onError } = opts;
  const { t } = useTranslation();

  // --- 1. Pinned messages for the open chat ---
  const [pinned, setPinned] = useState<MessageView[]>([]);
  const pinnedSeq = useRef(0);
  const refreshPinned = useCallback(
    async (chatId: string | null) => {
      const seq = (pinnedSeq.current += 1);
      if (chatId === null) {
        setPinned([]);
        return;
      }
      try {
        const list = await api.feedExtras.listPinnedMessages(chatId);
        if (pinnedSeq.current === seq) setPinned(list);
      } catch {
        if (pinnedSeq.current === seq) setPinned([]);
      }
    },
    [api],
  );

  useEffect(() => {
    let active = true;
    const seq = (pinnedSeq.current += 1);
    if (selected === null) {
      queueMicrotask(() => {
        if (active && pinnedSeq.current === seq) setPinned([]);
      });
      return () => {
        active = false;
      };
    }
    api.feedExtras
      .listPinnedMessages(selected)
      .then((list) => {
        if (active && pinnedSeq.current === seq) setPinned(list);
      })
      .catch(() => {
        if (active && pinnedSeq.current === seq) setPinned([]);
      });
    return () => {
      active = false;
    };
  }, [api, selected, mutations]);

  const togglePin = useCallback(
    (id: string, on: boolean) => {
      api
        .setMessageFlag(id, "pinned", on)
        .then(() => {
          onMutated();
          return Promise.all([onRefreshFeed(), refreshPinned(selected)]);
        })
        .catch((reason: unknown) => onError(errorCode(reason)));
    },
    [api, selected, onMutated, onRefreshFeed, refreshPinned, onError],
  );

  // --- 2. Cross-chat Smart Views (Favorites & Tasks) ---
  const [smartTab, setSmartTab] = useState<SmartViewTab | null>(null);
  const [taskKind, setTaskKind] = useState<SmartViewKind>("tasks_open");
  const [smartItems, setSmartItems] = useState<SmartEntry[]>([]);
  const [smartHasMore, setSmartHasMore] = useState(false);
  const [smartLoading, setSmartLoading] = useState(false);
  const [smartError, setSmartError] = useState<ErrorCode | null>(null);
  const [counts, setCounts] = useState({ favorites: 0, openTasks: 0 });
  const smartSeq = useRef(0);

  const activeKind: SmartViewKind = smartTab === "favorites" ? "favorites" : taskKind;

  useEffect(() => {
    let active = true;
    const seq = (smartSeq.current += 1);
    const kindToFetch: SmartViewKind = smartTab === null ? "tasks_open" : activeKind;
    const limit = smartTab === null ? 1 : 100;
    if (smartTab !== null) {
      queueMicrotask(() => {
        if (active && smartSeq.current === seq) setSmartLoading(true);
      });
    }
    api.feedExtras
      .listSmartEntries(kindToFetch, limit)
      .then((page) => {
        if (!active || smartSeq.current !== seq) return;
        setCounts({ favorites: page.favoritesCount, openTasks: page.openTasksCount });
        if (smartTab !== null) {
          setSmartItems(page.items);
          setSmartHasMore(page.hasMore);
          setSmartError(null);
          setSmartLoading(false);
        }
      })
      .catch((reason: unknown) => {
        if (!active || smartSeq.current !== seq) return;
        if (smartTab !== null) {
          setSmartError(errorCode(reason));
          setSmartLoading(false);
        }
      });
    return () => {
      active = false;
    };
  }, [api, smartTab, activeKind, mutations]);

  // --- 3. Forest undergrowth reread recording ---
  const recordReread = useCallback(
    (journalDate: string) => {
      if (!journalDate) return;
      api.feedExtras
        .recordForestReread(journalDate)
        .then(() => onMutated())
        .catch(() => undefined);
    },
    [api, onMutated],
  );

  const closeSmartView = useCallback(() => setSmartTab(null), []);

  const openSmartEntry = useCallback(
    (chatId: string, messageId: string, journalDate: string) => {
      setSmartTab(null);
      recordReread(journalDate);
      onOpenEntry(chatId, messageId);
    },
    [recordReread, onOpenEntry],
  );

  const toggleSmartTaskDone = useCallback(
    (messageId: string, done: boolean) => {
      api
        .setMessageFlag(messageId, "task_done", done)
        .then(() => {
          onMutated();
          return onRefreshFeed();
        })
        .catch((reason: unknown) => setSmartError(errorCode(reason)));
    },
    [api, onMutated, onRefreshFeed],
  );

  const removeSmartFavorite = useCallback(
    (messageId: string) => {
      api
        .setMessageFlag(messageId, "favorite", false)
        .then(() => {
          onMutated();
          return onRefreshFeed();
        })
        .catch((reason: unknown) => setSmartError(errorCode(reason)));
    },
    [api, onMutated, onRefreshFeed],
  );

  // --- 4. Built-in Signed Auto-Updater ---
  const [updateStatus, setUpdateStatus] = useState<AboutUpdater["status"]>("idle");
  const [updateInfo, setUpdateInfo] = useState<UpdateInfo | null>(null);
  const [progressPct, setProgressPct] = useState<number | null>(null);
  const [updateError, setUpdateError] = useState<ErrorCode | null>(null);
  const updateBusy = useRef(false);

  const checkForUpdate = useCallback(() => {
    if (updateBusy.current) return;
    updateBusy.current = true;
    setUpdateStatus("checking");
    setUpdateError(null);
    api.feedExtras
      .checkForUpdate()
      .then((info) => {
        setUpdateInfo(info);
        setUpdateStatus(info ? "available" : "up-to-date");
      })
      .catch((reason: unknown) => {
        setUpdateError(errorCode(reason));
        setUpdateStatus("error");
      })
      .finally(() => {
        updateBusy.current = false;
      });
  }, [api]);

  const installUpdate = useCallback(() => {
    if (updateBusy.current) return;
    updateBusy.current = true;
    setUpdateStatus("downloading");
    setProgressPct(null);
    setUpdateError(null);
    let unlisten: (() => void) | null = null;
    api.feedExtras
      .onUpdateDownloadProgress(({ downloaded, total }) => {
        if (total && total > 0) {
          setProgressPct(Math.min(100, Math.round((downloaded / total) * 100)));
        }
      })
      .then((off) => {
        unlisten = off;
        return api.feedExtras.installUpdate();
      })
      .catch((reason: unknown) => {
        setUpdateError(errorCode(reason));
        setUpdateStatus("error");
      })
      .finally(() => {
        unlisten?.();
        updateBusy.current = false;
      });
  }, [api]);

  const aboutUpdater: AboutUpdater = useMemo(
    () => ({
      status: updateStatus,
      update: updateInfo,
      progressPct,
      error: updateError ? t(`error.${updateError}`) : undefined,
      onCheck: checkForUpdate,
      onInstall: installUpdate,
    }),
    [updateStatus, updateInfo, progressPct, updateError, t, checkForUpdate, installUpdate],
  );

  const smartNav: SidebarSmartNav = useMemo(
    () => ({
      active: smartTab,
      favoritesCount: counts.favorites,
      openTasksCount: counts.openTasks,
      onOpenFavorites: () => setSmartTab("favorites"),
      onOpenTasks: () => setSmartTab("tasks"),
    }),
    [smartTab, counts],
  );

  const pinnedBar: ReactNode =
    selected !== null && pinned.length > 0 ? (
      <PinnedBar
        chatId={selected}
        messages={pinned}
        onJump={onJumpInChat}
        onUnpin={(id) => togglePin(id, false)}
      />
    ) : undefined;

  const smartView: ReactNode =
    smartTab !== null ? (
      <SmartViewPane
        tab={smartTab}
        kind={activeKind}
        items={smartItems}
        hasMore={smartHasMore}
        loading={smartLoading}
        error={smartError ? t(`error.${smartError}`) : undefined}
        language={language}
        onChangeKind={(next) => {
          if (next === "favorites") setSmartTab("favorites");
          else {
            setSmartTab("tasks");
            setTaskKind(next);
          }
        }}
        onOpenEntry={openSmartEntry}
        onToggleTaskDone={toggleSmartTaskDone}
        onRemoveFavorite={removeSmartFavorite}
        onClose={closeSmartView}
      />
    ) : undefined;

  return {
    togglePin,
    pinnedBar,
    smartNav,
    smartView,
    closeSmartView,
    recordReread,
    aboutUpdater,
  };
}
