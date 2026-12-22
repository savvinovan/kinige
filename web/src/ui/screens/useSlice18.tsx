import { useCallback, useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import type { KinigeApi } from "../../api/KinigeApi";
import type { JournalStats } from "../../api/generated/JournalStats";
import type { NoteTemplate } from "../../api/generated/NoteTemplate";
import { CommandPalette, type PaletteItem } from "../palette/CommandPalette";
import { displayName, type SidebarChat } from "../sidebar/chats";
import { StatsPane } from "../stats/StatsPane";
import { TemplatesDialog } from "../templates/TemplatesDialog";

interface UseSlice18Options {
  api: KinigeApi;
  chats: readonly SidebarChat[];
  selectedChatId: string | null;
  mutations: number;
  searchOpen: boolean;
  smartActive: boolean;
  tagsOpen: boolean;
  forestHidden: boolean;
  onSelectChat: (chatId: string) => void;
  onOpenTrash: () => void;
  onOpenFavorites?: () => void;
  onOpenTasks?: () => void;
  onOpenTags?: () => void;
  onSelectTagFilter: (tag: string) => void;
  onCreateChat: () => void;
  onRandomEntry: () => void;
  onToggleForest: () => void;
  onOpenExport?: () => void;
  onOpenSettings: () => void;
  closeOtherPanes: () => void;
}

/**
 * Encapsulates Slice 18 main-window features: Command Palette (`⌘K` / `⌘⇧K`),
 * local Note Templates (`/`-commands + TemplatesDialog), and Journal Statistics & Streaks (`StatsPane`).
 */
export function useSlice18({
  api,
  chats,
  selectedChatId,
  mutations,
  searchOpen,
  smartActive,
  tagsOpen,
  forestHidden,
  onSelectChat,
  onOpenTrash,
  onOpenFavorites,
  onOpenTasks,
  onOpenTags,
  onSelectTagFilter,
  onCreateChat,
  onRandomEntry,
  onToggleForest,
  onOpenExport,
  onOpenSettings,
  closeOtherPanes,
}: UseSlice18Options) {
  const { t } = useTranslation();
  const extras = api.feedExtras;

  // ---- Command Palette ----
  const [paletteOpen, setPaletteOpen] = useState(false);

  // ---- Note Templates ----
  const [templatesOpen, setTemplatesOpen] = useState(false);
  const [templates, setTemplates] = useState<NoteTemplate[]>([]);

  useEffect(() => {
    if (!extras) return;
    let active = true;
    void extras
      .listNoteTemplates()
      .then((list) => {
        if (active) setTemplates(list);
      })
      .catch(() => undefined);
    return () => {
      active = false;
    };
  }, [extras]);

  const saveTemplate = useCallback(
    async (template: NoteTemplate) => {
      if (!extras) throw new Error("unavailable");
      const saved = await extras.saveNoteTemplate(template);
      const list = await extras.listNoteTemplates();
      setTemplates(list);
      return saved;
    },
    [extras],
  );

  const deleteTemplate = useCallback(
    async (id: string) => {
      if (!extras) return;
      await extras.deleteNoteTemplate(id);
      const list = await extras.listNoteTemplates();
      setTemplates(list);
    },
    [extras],
  );

  // ---- Journal Statistics & Streaks ----
  const [statsOpen, setStatsOpen] = useState(false);
  const [statsEpoch, setStatsEpoch] = useState(0);
  const [statsState, setStatsState] = useState<{ key: string; data: JournalStats | null }>({
    key: "",
    data: null,
  });
  const statsKey = `${mutations}|${statsEpoch}`;
  const statsLoading = statsState.key !== statsKey;

  const [prevNav, setPrevNav] = useState({ selectedChatId, searchOpen, smartActive, tagsOpen });
  if (
    prevNav.selectedChatId !== selectedChatId ||
    prevNav.searchOpen !== searchOpen ||
    prevNav.smartActive !== smartActive ||
    prevNav.tagsOpen !== tagsOpen
  ) {
    const navigatedElsewhere =
      prevNav.selectedChatId !== selectedChatId ||
      (!prevNav.searchOpen && searchOpen) ||
      (!prevNav.smartActive && smartActive) ||
      (!prevNav.tagsOpen && tagsOpen);
    setPrevNav({ selectedChatId, searchOpen, smartActive, tagsOpen });
    if (statsOpen && navigatedElsewhere) setStatsOpen(false);
  }

  useEffect(() => {
    if (!statsOpen || !extras) return;
    let active = true;
    void extras
      .getJournalStats()
      .then((data) => {
        if (active) setStatsState({ key: statsKey, data });
      })
      .catch(() => {
        if (active) setStatsState((prev) => ({ key: statsKey, data: prev.data }));
      });
    return () => {
      active = false;
    };
  }, [extras, statsOpen, statsKey]);

  const openStats = useCallback(() => {
    closeOtherPanes();
    setStatsOpen(true);
    setStatsEpoch((n) => n + 1);
  }, [closeOtherPanes]);

  const closeStats = useCallback(() => setStatsOpen(false), []);

  useEffect(() => {
    if (!statsOpen || paletteOpen || templatesOpen) return;
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape" && !event.defaultPrevented) setStatsOpen(false);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [statsOpen, paletteOpen, templatesOpen]);

  // Global ⌘K / Ctrl+K (outside text editors) and ⌘⇧K / Ctrl+Shift+K (anywhere when no Modal is open)
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.isComposing || event.altKey || event.defaultPrevented) return;
      if (!(event.metaKey || event.ctrlKey) || event.code !== "KeyK") return;
      if (document.querySelector(".modal__panel")) return;
      if (!event.shiftKey) {
        const target = event.target;
        if (
          target instanceof HTMLElement &&
          target.closest("textarea.composer__input, textarea.message-edit__input")
        ) {
          return;
        }
      }
      event.preventDefault();
      setPaletteOpen((was) => !was);
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, []);

  const paletteItems = useMemo<PaletteItem[]>(() => {
    const items: PaletteItem[] = [];
    if (onOpenTasks) {
      items.push({ id: "view:tasks", section: "views", label: t("smart.tasks"), icon: "task", onSelect: onOpenTasks });
    }
    if (onOpenFavorites) {
      items.push({ id: "view:favorites", section: "views", label: t("smart.favorites"), icon: "favorite", onSelect: onOpenFavorites });
    }
    if (onOpenTags) {
      items.push({ id: "view:tags", section: "views", label: t("tagExplorer.nav"), icon: "hash", onSelect: onOpenTags });
    }
    if (extras) {
      items.push({ id: "view:stats", section: "views", label: t("stats.title"), keywords: t("stats.nav"), icon: "barChart", onSelect: openStats });
    }
    items.push({ id: "view:trash", section: "views", label: t("sidebar.trash"), icon: "trash", onSelect: onOpenTrash });

    for (const chat of chats) {
      const label = displayName(chat, t);
      items.push({
        id: `chat:${chat.id}`,
        section: "chats",
        label,
        hint: chat.archived ? t("sidebar.archive") : undefined,
        emoji: chat.emoji ?? null,
        icon: "chevronRight",
        onSelect: () => onSelectChat(chat.id),
      });
    }

    items.push({ id: "act:new-chat", section: "actions", label: t("palette.actionNewChat"), icon: "plus", onSelect: onCreateChat });
    items.push({ id: "act:random", section: "actions", label: t("palette.actionRandom"), icon: "random", onSelect: onRandomEntry });
    items.push({
      id: "act:forest",
      section: "actions",
      label: forestHidden ? t("palette.actionForestShow") : t("palette.actionForestHide"),
      icon: "forest",
      onSelect: onToggleForest,
    });
    if (extras) {
      items.push({
        id: "act:templates",
        section: "actions",
        label: t("palette.actionTemplates"),
        icon: "template",
        onSelect: () => setTemplatesOpen(true),
      });
    }
    if (onOpenExport) {
      items.push({ id: "act:export", section: "actions", label: t("palette.actionExport"), icon: "upload", onSelect: onOpenExport });
    }
    items.push({ id: "act:settings", section: "actions", label: t("palette.actionSettings"), icon: "settings", onSelect: onOpenSettings });
    return items;
  }, [
    chats,
    extras,
    forestHidden,
    onCreateChat,
    onOpenExport,
    onOpenFavorites,
    onOpenSettings,
    onOpenTags,
    onOpenTasks,
    onOpenTrash,
    onRandomEntry,
    onSelectChat,
    onToggleForest,
    openStats,
    t,
  ]);

  const statsPane =
    statsOpen && extras ? (
      <StatsPane
        stats={statsState.data}
        loading={statsLoading}
        onOpenChat={(chatId) => {
          setStatsOpen(false);
          onSelectChat(chatId);
        }}
        onSelectTag={(chosen) => {
          setStatsOpen(false);
          onSelectTagFilter(chosen);
        }}
        onClose={closeStats}
      />
    ) : null;

  const overlays = (
    <>
      {paletteOpen ? <CommandPalette items={paletteItems} onClose={() => setPaletteOpen(false)} /> : null}
      {templatesOpen && extras ? (
        <TemplatesDialog
          templates={templates}
          onSave={saveTemplate}
          onDelete={deleteTemplate}
          onClose={() => setTemplatesOpen(false)}
        />
      ) : null}
    </>
  );

  return {
    templates,
    openTemplates: extras ? () => setTemplatesOpen(true) : undefined,
    statsOpen,
    openStats: extras ? openStats : undefined,
    closeStats,
    statsPane,
    overlays,
  };
}
