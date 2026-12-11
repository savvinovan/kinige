import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { KinigeApi } from "../../api/KinigeApi";
import type { AttachmentView } from "../../api/generated/AttachmentView";
import type { ExportImportMode } from "../../api/generated/ExportImportMode";
import type { LinkPreview } from "../../api/generated/LinkPreview";
import type { SharedMediaItem } from "../../api/generated/SharedMediaItem";
import type { SharedMediaKind } from "../../api/generated/SharedMediaKind";
import type { SharedMediaPage } from "../../api/generated/SharedMediaPage";
import type { TagSummary } from "../../api/generated/TagSummary";
import { ExportDialog } from "../export/ExportDialog";
import { SharedMediaDrawer } from "../media/SharedMediaDrawer";
import type { LinkPreviewContextValue } from "../message/LinkPreviewContext";
import { TagsPane } from "../tag/TagsPane";

interface UseSlice16Options {
  api: KinigeApi;
  selectedChatId: string | null;
  mutations: number;
  linkPreviewsEnabled: boolean;
  searchOpen: boolean;
  smartActive: boolean;
  closeSmartView: () => void;
  onJumpToEntry: (chatId: string, messageId: string, journalDate: string) => void;
  onSelectTagFilter: (tag: string) => void;
  onOpenImage: (attachments: readonly AttachmentView[], attachmentId: string) => void;
  onOpenLink: (url: string) => void;
  onJournalMutated: () => void;
}

/**
 * Encapsulates Slice 16 main-window state: Export/Import dialog, Shared Media drawer,
 * Tag Explorer & bulk rename/merge pane, and opt-in client-side Link Preview context.
 */
export function useSlice16({
  api,
  selectedChatId,
  mutations,
  linkPreviewsEnabled,
  searchOpen,
  smartActive,
  closeSmartView,
  onJumpToEntry,
  onSelectTagFilter,
  onOpenImage,
  onOpenLink,
  onJournalMutated,
}: UseSlice16Options) {
  const extras = api.feedExtras;
  const [exportOpen, setExportOpen] = useState(false);

  // ---- Shared Media Drawer ----
  const [mediaOpen, setMediaOpen] = useState(false);
  const [mediaKind, setMediaKind] = useState<SharedMediaKind>("media");
  const [mediaScope, setMediaScope] = useState<"chat" | "all">("chat");
  const [mediaState, setMediaState] = useState<{ key: string; page: SharedMediaPage | null }>({
    key: "",
    page: null,
  });
  const effectiveScope: "chat" | "all" = selectedChatId === null ? "all" : mediaScope;
  const mediaChatId = effectiveScope === "chat" ? selectedChatId : null;
  const mediaKey = `${mediaChatId ?? "all"}|${mediaKind}|${mutations}`;

  useEffect(() => {
    if (!mediaOpen || !extras) return;
    let active = true;
    void extras
      .listSharedMedia(mediaChatId, mediaKind, 100)
      .then((page) => {
        if (active) setMediaState({ key: mediaKey, page });
      })
      .catch(() => {
        if (active) setMediaState({ key: mediaKey, page: null });
      });
    return () => {
      active = false;
    };
  }, [extras, mediaOpen, mediaChatId, mediaKind, mediaKey]);

  // ---- Tag Explorer ----
  const [tagsOpen, setTagsOpen] = useState(false);
  const [tagsEpoch, setTagsEpoch] = useState(0);
  const [tagsState, setTagsState] = useState<{ key: string; items: TagSummary[] }>({
    key: "",
    items: [],
  });
  const tagsKey = `${mutations}|${tagsEpoch}`;
  const tags = tagsState.items;
  const tagsLoading = tagsState.key !== tagsKey;

  // Dismiss Tags pane on navigation to chat/trash/search/smart view
  const [prevNav, setPrevNav] = useState({ selectedChatId, searchOpen, smartActive });
  if (
    prevNav.selectedChatId !== selectedChatId ||
    prevNav.searchOpen !== searchOpen ||
    prevNav.smartActive !== smartActive
  ) {
    setPrevNav({ selectedChatId, searchOpen, smartActive });
    if (tagsOpen) setTagsOpen(false);
  }

  useEffect(() => {
    if (!extras) return;
    let active = true;
    void extras
      .listTags(null)
      .then((items) => {
        if (active) setTagsState({ key: tagsKey, items });
      })
      .catch(() => {
        if (active) setTagsState((prev) => ({ key: tagsKey, items: prev.items }));
      });
    return () => {
      active = false;
    };
  }, [extras, tagsKey]);

  useEffect(() => {
    if (!tagsOpen || exportOpen) return;
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape" && !event.defaultPrevented) setTagsOpen(false);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [tagsOpen, exportOpen]);

  const openTags = useCallback(() => {
    closeSmartView();
    setTagsOpen(true);
    setTagsEpoch((n) => n + 1);
  }, [closeSmartView]);

  const closeTags = useCallback(() => setTagsOpen(false), []);

  // ---- Link Previews (bounded session-memoized per URL; cleared on settings/cache change) ----
  const previewCacheRef = useRef(new Map<string, Promise<LinkPreview | null>>());
  const [previewEpoch, setPreviewEpoch] = useState(0);
  useEffect(() => {
    previewCacheRef.current.clear();
  }, [linkPreviewsEnabled]);
  useEffect(() => {
    if (!api.onSettingsChanged) return;
    let active = true;
    const off = api.onSettingsChanged(() => {
      if (!active) return;
      previewCacheRef.current.clear();
      setPreviewEpoch((n) => n + 1);
    });
    return () => {
      active = false;
      void off.then((unlisten) => unlisten());
    };
  }, [api]);

  const fetchPreview = useCallback(
    (url: string): Promise<LinkPreview | null> => {
      if (!linkPreviewsEnabled || !extras) return Promise.resolve(null);
      const cached = previewCacheRef.current.get(url);
      if (cached) return cached;
      if (previewCacheRef.current.size >= 500) {
        const oldest = previewCacheRef.current.keys().next().value;
        if (oldest !== undefined) previewCacheRef.current.delete(oldest);
      }
      const promise = extras.fetchLinkPreview(url).catch(() => null);
      previewCacheRef.current.set(url, promise);
      return promise;
    },
    // `previewEpoch` intentionally invalidates callbacks after a settings/cache clear.
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [extras, linkPreviewsEnabled, previewEpoch],
  );
  const linkPreview = useMemo<LinkPreviewContextValue>(
    () => ({ enabled: linkPreviewsEnabled, fetchPreview }),
    [linkPreviewsEnabled, fetchPreview],
  );

  // ---- Export / Import Dialog ----
  const exportOverlay =
    exportOpen && extras ? (
      <ExportDialog
        onClose={() => setExportOpen(false)}
        onExport={() => extras.exportJournal()}
        onInspect={() => extras.inspectJournalExport()}
        onImport={async (mode: ExportImportMode) => {
          const report = await extras.importJournalExport(mode);
          onJournalMutated();
          return report;
        }}
      />
    ) : null;

  const sharedMediaButton = extras
    ? { open: mediaOpen, onToggle: () => setMediaOpen((was) => !was) }
    : undefined;

  const sharedMediaDrawer =
    mediaOpen && extras ? (
      <SharedMediaDrawer
        kind={mediaKind}
        scope={effectiveScope}
        canScopeChat={selectedChatId !== null}
        page={mediaState.key === mediaKey ? mediaState.page : null}
        loading={mediaState.key !== mediaKey}
        onChangeKind={setMediaKind}
        onChangeScope={setMediaScope}
        onClose={() => setMediaOpen(false)}
        onJump={(item: SharedMediaItem) => {
          setTagsOpen(false);
          closeSmartView();
          onJumpToEntry(item.chatId, item.messageId, item.journalDate);
        }}
        onOpenImage={(att) => onOpenImage([att], att.id)}
        onOpenLink={onOpenLink}
      />
    ) : null;

  const tagsPane =
    tagsOpen && extras ? (
      <TagsPane
        tags={tags}
        loading={tagsLoading}
        onSelectTag={(chosen) => {
          setTagsOpen(false);
          onSelectTagFilter(chosen);
        }}
        onRenameTag={async (fromTag, toTag) => {
          const report = await extras.renameTag(fromTag, toTag);
          onJournalMutated();
          setTagsEpoch((n) => n + 1);
          return report;
        }}
        onClose={closeTags}
      />
    ) : null;

  return {
    openExport: extras ? () => setExportOpen(true) : undefined,
    exportOverlay,
    sharedMediaButton,
    sharedMediaDrawer,
    tags,
    tagsOpen,
    tagsCount: tags.length,
    openTags: extras ? openTags : undefined,
    closeTags,
    tagsPane,
    linkPreview,
  };
}
