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
  searchOpen: boolean;
  scrollTo: unknown;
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
 * 1. Per-chat pinned messages bar (keyed by chatId to prevent cross-chat flash/overwrite) + pin/unpin handler
 * 2. Cross-chat Smart Views (Favorites & Tasks, keyed by active kind to avoid stale actions) + Escape dismissal
 * 3. Forest undergrowth reread recording on navigation from search / On This Day / random / smart views
 * 4. Built-in signed auto-updater controls inside AboutDialog (unmount-safe listener cleanup + status reset)
 */
export function useDailyComfort(opts: UseDailyComfortOptions) {
  const { api, selected, searchOpen, scrollTo, language, mutations, onMutated, onRefreshFeed, onJumpInChat, onOpenEntry, onError } = opts;
  const { t } = useTranslation();
  const mountedRef = useRef(true);
  const updateUnlistenRef = useRef<(() => void) | null>(null);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      updateUnlistenRef.current?.();
      updateUnlistenRef.current = null;
    };
  }, []);

  // --- 1. Pinned messages for the open chat (keyed by chatId) ---
  const [pinnedState, setPinnedState] = useState<{ chatId: string | null; list: MessageView[] }>({
    chatId: null,
    list: [],
  });
  const pinnedSeq = useRef(0);

  useEffect(() => {
    let active = true;
    const seq = (pinnedSeq.current += 1);
    if (selected === null) {
      queueMicrotask(() => {
        if (active && pinnedSeq.current === seq) setPinnedState({ chatId: null, list: [] });
      });
      return () => {
        active = false;
      };
    }
    api.feedExtras
      .listPinnedMessages(selected)
      .then((list) => {
        if (active && pinnedSeq.current === seq) setPinnedState({ chatId: selected, list });
      })
      .catch(() => {
        if (active && pinnedSeq.current === seq) setPinnedState({ chatId: selected, list: [] });
      });
    return () => {
      active = false;
    };
  }, [api, selected, mutations]);

  // `onMutated()` increments `mutations`, triggering the race-free effect above for whichever chat is open.
  const togglePin = useCallback(
    (id: string, on: boolean) => {
      api
        .setMessageFlag(id, "pinned", on)
        .then(() => {
          onMutated();
          return onRefreshFeed();
        })
        .catch((reason: unknown) => onError(errorCode(reason)));
    },
    [api, onMutated, onRefreshFeed, onError],
  );

  // --- 2. Cross-chat Smart Views (Favorites & Tasks) ---
  const [smartTab, setSmartTab] = useState<SmartViewTab | null>(null);
  const [taskKind, setTaskKind] = useState<SmartViewKind>("tasks_open");
  const [smartData, setSmartData] = useState<{ kind: SmartViewKind | null; items: SmartEntry[]; hasMore: boolean }>({
    kind: null,
    items: [],
    hasMore: false,
  });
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
          setSmartData({ kind: activeKind, items: page.items, hasMore: page.hasMore });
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

  // Any external navigation (chat switch, search opening, jump to entry from tray/settings) closes Smart View synchronously during render.
  const [prevNav, setPrevNav] = useState({ selected, scrollTo, searchOpen });
  if (prevNav.selected !== selected || prevNav.scrollTo !== scrollTo || (searchOpen && !prevNav.searchOpen)) {
    setPrevNav({ selected, scrollTo, searchOpen });
    if (smartTab !== null) setSmartTab(null);
  } else if (prevNav.searchOpen !== searchOpen) {
    setPrevNav({ selected, scrollTo, searchOpen });
  }

  // Escape closes Smart View when no modal, dialog, or menu is open above it.
  useEffect(() => {
    if (smartTab === null) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || event.defaultPrevented) return;
      if (document.querySelector(".modal, [role='dialog'], [role='menu']")) return;
      event.preventDefault();
      setSmartTab(null);
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [smartTab]);

  // --- 3. Forest undergrowth reread recording ---
  const recordReread = useCallback(
    (journalDate: string) => {
      if (!journalDate) return;
      api.feedExtras
        .recordForestReread(journalDate)
        .then(() => {
          if (mountedRef.current) onMutated();
        })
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
        .catch((reason: unknown) => {
          if (mountedRef.current) setSmartError(errorCode(reason));
        });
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
        .catch((reason: unknown) => {
          if (mountedRef.current) setSmartError(errorCode(reason));
        });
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
        if (!mountedRef.current) return;
        setUpdateInfo(info);
        setUpdateStatus(info ? "available" : "up-to-date");
      })
      .catch((reason: unknown) => {
        if (!mountedRef.current) return;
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
    api.feedExtras
      .onUpdateDownloadProgress(({ downloaded, total }) => {
        if (!mountedRef.current) return;
        if (total && total > 0) {
          setProgressPct(Math.min(100, Math.round((downloaded / total) * 100)));
        }
      })
      .then((off) => {
        if (!mountedRef.current) {
          off();
          return;
        }
        updateUnlistenRef.current = off;
        return api.feedExtras.installUpdate().then(() => {
          // If installUpdate returned without restarting (e.g. already up-to-date or mock), recover status cleanly.
          if (mountedRef.current) {
            setUpdateInfo(null);
            setUpdateStatus("up-to-date");
          }
        });
      })
      .catch((reason: unknown) => {
        if (!mountedRef.current) return;
        setUpdateError(errorCode(reason));
        setUpdateStatus("error");
      })
      .finally(() => {
        updateUnlistenRef.current?.();
        updateUnlistenRef.current = null;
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

  const pinnedList = pinnedState.chatId === selected ? pinnedState.list : [];
  const pinnedBar: ReactNode =
    selected !== null && pinnedList.length > 0 ? (
      <PinnedBar
        chatId={selected}
        messages={pinnedList}
        onJump={onJumpInChat}
        onUnpin={(id) => togglePin(id, false)}
      />
    ) : undefined;

  // Never show stale rows from another tab/filter while switching (prevents clicking task checkboxes on favorite rows).
  const smartMatches = smartData.kind === activeKind;
  const smartView: ReactNode =
    smartTab !== null ? (
      <SmartViewPane
        tab={smartTab}
        kind={activeKind}
        items={smartMatches ? smartData.items : []}
        hasMore={smartMatches ? smartData.hasMore : false}
        loading={smartLoading || !smartMatches}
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
