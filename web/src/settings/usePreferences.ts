import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { type KinigeApi, errorCode } from "../api/KinigeApi";
import type { AgentAccess } from "../api/generated/AgentAccess";
import type { AgentLogEntry } from "../api/generated/AgentLogEntry";
import type { AgentLogRow } from "../api/generated/AgentLogRow";
import type { AgentMode } from "../api/generated/AgentMode";
import type { ColorTheme } from "../api/generated/ColorTheme";
import type { ErrorCode } from "../api/generated/ErrorCode";
import type { FontFamily } from "../api/generated/FontFamily";
import type { Settings } from "../api/generated/Settings";
import type { ShortcutKind } from "../api/generated/ShortcutKind";
import type { SyncView } from "../api/generated/SyncView";
import type { TextSize } from "../api/generated/TextSize";
import { useLanguage } from "../i18n/I18n";
import type { SettingsWindowViewProps } from "../ui/prefs/SettingsWindowView";
import { type Route, parseSection } from "../ui/prefs/routes";
import { applyAppearance } from "../ui/screens/textSize";
import { useSemanticSettings } from "./useSemanticSettings";
import { useTelegramToken } from "./useTelegramToken";

const LOCAL_SYNC: SyncView = { status: "local", server: null, login: null, fileCredentials: false };

/** How often the open window rereads the backups state, the socket and the first log page (agent calls arrive on their own). */
const REFRESH_MS = 2000;

/** Everything the window reads on opening: it is drawn already with data, without flashing empty. */
export interface PreferencesInitial {
  settings: Settings;
  access: AgentAccess;
  log: { rows: AgentLogRow[]; older: number | null };
  sync?: SyncView;
}

/** Reads the initial data of the settings window (before the first frame). */
export async function loadPreferences(api: KinigeApi): Promise<PreferencesInitial> {
  const [settings, access, log, sync] = await Promise.all([
    api.getSettings(),
    api.getAgentAccess(),
    api.listAgentLog(),
    api.syncStatus().catch(() => LOCAL_SYNC),
  ]);
  return { settings, access, log: { rows: log.rows, older: log.older }, sync };
}

/**
 * The state of the "Настройки" (Settings) window (slice 4b): settings, agent access, the log; the window actions. The window gets no feed:
 * an entry from the log is opened by the `settingsOpenEntry` command (the main window will open the chat itself). The data is reread on the
 * `settings-changed` event (an edit from this window, another window or an agent's text-size change) and once every two seconds (backups
 * state, agent calls).
 */
export function usePreferences(api: KinigeApi, initial: PreferencesInitial, initialRoute: Route = "appearance") {
  const { t } = useTranslation();
  const language = useLanguage();
  const [route, setRoute] = useState<Route>(initialRoute);
  const [settings, setSettings] = useState(initial.settings);
  const [access, setAccess] = useState(initial.access);
  const [syncView, setSyncView] = useState<SyncView>(initial.sync ?? LOCAL_SYNC);
  const [first, setFirst] = useState(initial.log);
  const [extra, setExtra] = useState<{ rows: AgentLogRow[]; older: number | null } | null>(null);
  const [expandedId, setExpandedId] = useState<number | null>(null);
  const [entries, setEntries] = useState<Record<number, readonly AgentLogEntry[] | undefined>>({});
  const [gone, setGone] = useState<ReadonlySet<string>>(new Set());
  const [warning, setWarning] = useState(false);
  const [choosing, setChoosing] = useState(false);
  const [appearanceError, setAppearanceError] = useState<ErrorCode | null>(null);
  const [pickError, setPickError] = useState<ErrorCode | null>(null);
  const [accessError, setAccessError] = useState<ErrorCode | null>(null);
  const [shortcutErrors, setShortcutErrors] = useState<Partial<Record<ShortcutKind, string>>>({});
  const loadingMore = useRef(false);
  const pendingChats = useRef<string[] | null>(null);

  useEffect(
    () => applyAppearance({ textSize: settings.textSize, theme: settings.theme, font: settings.font }),
    [settings.textSize, settings.theme, settings.font],
  );
  const token = useTelegramToken(api, route === "stickers");
  const semantic = useSemanticSettings(api, route === "semantic");

  const refresh = useCallback(async () => {
    try {
      const [fresh, freshAccess, page] = await Promise.all([api.getSettings(), api.getAgentAccess(), api.listAgentLog()]);
      setSettings(fresh);
      setAccess(freshAccess);
      setFirst({ rows: page.rows, older: page.older });
    } catch {
      // The window keeps its previous data; the next refresh will retry.
    }
  }, [api]);

  useEffect(() => {
    let closed = false;
    let offSettings: (() => void) | undefined;
    let offSync: (() => void) | undefined;
    let offNav: (() => void) | undefined;
    const refreshSync = () => {
      if (closed) return;
      void api.syncStatus().then((next) => {
        if (!closed) setSyncView(next);
      }).catch(() => undefined);
    };
    api
      .onSettingsChanged(() => void refresh())
      .then((unlisten) => {
        if (closed) unlisten();
        else offSettings = unlisten;
      })
      .catch(() => undefined);
    api
      .onSyncStatusChanged(refreshSync)
      .then((unlisten) => {
        if (closed) unlisten();
        else offSync = unlisten;
      })
      .finally(refreshSync)
      .catch(() => undefined);
    api
      .onSettingsNavigate?.((section) => {
        const next = parseSection(section);
        if (next) {
          setRoute(next);
          setWarning(false);
        }
      })
      .then((unlisten) => {
        if (closed) unlisten();
        else offNav = unlisten;
      })
      .catch(() => undefined);
    const timer = setInterval(() => void refresh(), REFRESH_MS);
    return () => {
      closed = true;
      offSettings?.();
      offSync?.();
      offNav?.();
      clearInterval(timer);
    };
  }, [api, refresh]);

  const navigate = (next: Route) => {
    setRoute(next);
    setWarning(false);
  };

  const applyShortcut = (kind: ShortcutKind, request: Promise<Settings>) => {
    setShortcutErrors((old) => ({ ...old, [kind]: undefined }));
    request
      .then(setSettings)
      .catch((reason: unknown) => setShortcutErrors((old) => ({ ...old, [kind]: t(`error.${errorCode(reason)}`) })))
      .finally(() => void refresh());
  };

  const toggleRow = (id: number) => {
    if (expandedId === id) {
      setExpandedId(null);
      return;
    }
    setExpandedId(id);
    if (entries[id] !== undefined) return;
    api
      .listAgentLogEntries(id)
      .then((list) => setEntries((old) => ({ ...old, [id]: list })))
      .catch(() => setEntries((old) => ({ ...old, [id]: [] })));
  };

  // The entry opens in the main window. It could have been deleted forever after the log was read: then it stays a quiet "Запись удалена" (Entry deleted) line.
  const openEntry = (_logId: number, entry: AgentLogEntry) => {
    const message = entry.message;
    if (!message) return;
    api.settingsOpenEntry(message.id).catch((reason: unknown) => {
      if (errorCode(reason) === "message_not_found") setGone((old) => new Set(old).add(message.id));
    });
  };

  const loadMore = () => {
    const cursor = extra ? extra.older : first.older;
    if (cursor === null || loadingMore.current) return;
    loadingMore.current = true;
    api
      .listAgentLog(cursor)
      .then((page) =>
        setExtra((old) => {
          const prev = old?.rows ?? [];
          const seen = new Set(prev.map((row) => row.id));
          return { rows: [...prev, ...page.rows.filter((row) => !seen.has(row.id))], older: page.older };
        }),
      )
      .catch(() => undefined)
      .finally(() => {
        loadingMore.current = false;
      });
  };

  const rows = useMemo(() => {
    const seen = new Set(first.rows.map((row) => row.id));
    return [...first.rows, ...(extra?.rows.filter((row) => !seen.has(row.id)) ?? [])];
  }, [first.rows, extra]);
  const visibleIds = access.chats.filter((chat) => chat.visible).map((chat) => chat.id);

  const view: SettingsWindowViewProps = {
    route,
    onNavigate: navigate,
    settings,
    access,
    log: { rows, hasMore: (extra ? extra.older : first.older) !== null, expandedId, entries, gone },
    language,
    warning,
    choosing,
    appearanceError: appearanceError ? t(`error.${appearanceError}`) : undefined,
    pickError: pickError ? t(`error.${pickError}`) : undefined,
    shortcutErrors,
    accessError: accessError ? t(`error.${accessError}`) : undefined,
    token,
    sync: { api, view: syncView, onStatus: setSyncView },
    semantic,
    onTextSizeChange: (size: TextSize) => {
      // The size is applied at once; a failure brings the previous one back on reread.
      setSettings((old) => ({ ...old, textSize: size }));
      api
        .setTextSize(size)
        .then(() => setAppearanceError(null))
        .catch((reason: unknown) => setAppearanceError(errorCode(reason)))
        .finally(() => void refresh());
    },
    onThemeChange: (theme: ColorTheme) => {
      setSettings((old) => ({ ...old, theme }));
      api
        .setTheme(theme)
        .then(() => setAppearanceError(null))
        .catch((reason: unknown) => setAppearanceError(errorCode(reason)))
        .finally(() => void refresh());
    },
    onFontChange: (font: FontFamily) => {
      setSettings((old) => ({ ...old, font }));
      api
        .setFont(font)
        .then(() => setAppearanceError(null))
        .catch((reason: unknown) => setAppearanceError(errorCode(reason)))
        .finally(() => void refresh());
    },
    onLinkPreviewsChange: (enabled: boolean) => {
      setSettings((old) => ({ ...old, linkPreviews: enabled }));
      api
        .setLinkPreviews(enabled)
        .then(() => setAppearanceError(null))
        .catch((reason: unknown) => setAppearanceError(errorCode(reason)))
        .finally(() => void refresh());
    },
    onClearLinkPreviewCache: () => api.clearLinkPreviewCache(),
    onChooseFolder: () => {
      setChoosing(true);
      setPickError(null);
      api
        .chooseMirrorFolder()
        .then(setSettings)
        .catch((reason: unknown) => setPickError(errorCode(reason)))
        .finally(() => {
          setChoosing(false);
          void refresh();
        });
    },
    onShortcutChange: (kind, accelerator) => applyShortcut(kind, api.setShortcut(kind, accelerator)),
    onShortcutReset: (kind) => applyShortcut(kind, api.resetShortcut(kind)),
    onShortcutRecording: (active) => void api.shortcutRecording(active).catch(() => undefined),
    onEnabledChange: (on) => (on ? setWarning(true) : accessAction(api.setAgentEnabled(false))),
    onConfirmEnable: () => {
      setWarning(false);
      accessAction(api.setAgentEnabled(true));
    },
    onCancelEnable: () => setWarning(false),
    onModeChange: (mode: AgentMode) => accessAction(api.setAgentMode(mode)),
    onChatToggle: (id, on) => {
      const base = pendingChats.current ?? visibleIds;
      const next = on ? (base.includes(id) ? base : [...base, id]) : base.filter((visible) => visible !== id);
      pendingChats.current = next;
      accessAction(
        api.setAgentChats(next).finally(() => {
          if (pendingChats.current === next) pendingChats.current = null;
        }),
      );
    },
    onToggleRow: toggleRow,
    onOpenEntry: openEntry,
    onMoreLog: loadMore,
  };

  function accessAction(action: Promise<void>) {
    action
      .then(() => setAccessError(null))
      .catch((reason: unknown) => setAccessError(errorCode(reason)))
      .finally(() => void refresh());
  }

  return view;
}
