import { useCallback, useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { INBOX_ID, type KinigeApi, errorCode } from "../../api/KinigeApi";
import type { ChatList } from "../../api/generated/ChatList";
import type { ErrorCode } from "../../api/generated/ErrorCode";
import type { ReplyTo } from "../../api/generated/ReplyTo";
import type { Settings } from "../../api/generated/Settings";
import { useLanguage } from "../../i18n/I18n";
import { AboutDialog } from "../about/AboutDialog";
import { Lightbox } from "../attachments/Lightbox";
import { ChatDialog } from "../chat/ChatDialog";
import { useRecordDrag } from "../drag/useRecordDrag";
import { ImportDialog } from "../import/ImportDialog";
import { OnThisDayCard } from "../onthisday/OnThisDayCard";
import { ReplyStrip } from "../reply/ReplyStrip";
import { SearchResults } from "../search/SearchResults";
import { DeleteChatConfirm } from "../trash/TrashView";
import { DateDialogs } from "./DateDialogs";
import { DetailsHost } from "./DetailsHost";
import { EMPTY_LIST, focusComposer, toSidebar, useCheckOnWindowFocus, useMoveTargets } from "./mainWindowParts";
import { MainWindowView } from "./MainWindowView";
import { useAttachments } from "./useAttachments";
import { useCardReactions } from "./useCardReactions";
import { useChatDialog } from "./useChatDialog";
import { useDailyComfort } from "./useDailyComfort";
import { useDetails } from "./useDetails";
import { useComposerDraft } from "./useComposerDraft";
import { type FocusTarget, useFeed } from "./useFeed";
import { useFeedPowerFeatures } from "./useFeedPowerFeatures";
import { useImport } from "./useImport";
import { useMainSearch } from "./useMainSearch";
import { useOnThisDay } from "./useOnThisDay";
import { useOpenMessage } from "./useOpenMessage";
import { useReplyActions } from "./useReplyActions";
import { useStickers } from "./useStickers";
import { useVoice } from "./useVoice";
import { useSettingsState } from "./useSettingsState";
import { useSlice16 } from "./useSlice16";
import { useSlice18 } from "./useSlice18";
import { useChangeCounter, useForestPane } from "./useForestPane";
import { useTrash } from "./useTrash";

interface MainWindowProps {
  api: KinigeApi;
  /** Settings read before the first frame (the text size is applied without flicker). */
  initialSettings: Settings;
}

/** Main window on `KinigeApi`: chats, paged feed, entry actions, trash, drafts, settings (no optimistic display, §5). */
export function MainWindow({ api, initialSettings }: MainWindowProps) {
  const { t } = useTranslation();
  const language = useLanguage();
  const [list, setList] = useState<ChatList>(EMPTY_LIST);
  const [selected, setSelected] = useState<string | null>(INBOX_ID);
  const [tag, setTag] = useState<string | null>(null);
  const [composerError, setComposerError] = useState<ErrorCode | null>(null);
  const [dateError, setDateError] = useState<ErrorCode | null>(null);
  const [about, setAbout] = useState<string | null>(null);
  const [toBottom, setToBottom] = useState(0);
  const { text: draftText, reply, tiles, addTiles, updateTile, dropTile, changeReply, refreshReply, clear: clearDraft, plan: planDraft, saver: draftSaver, switchChat, type: typeDraft } =
    useComposerDraft(api, selected);
  const prefs = useSettingsState(api, initialSettings);
  const { settings } = prefs;

  const refreshChats = useCallback(
    () =>
      api
        .listChats()
        .then(setList)
        .catch(() => undefined),
    [api],
  );

  // Jump to an entry from search: the feed opens the chat at it (the page around it, found words highlighted).
  const [focus, setFocus] = useState<FocusTarget | null>(null);
  // Jumps to an entry come from search, the "Settings" window, the card and quotes: the `nonce` is shared and grows,
  // otherwise a second source with its own counter would get a number lower than one already handled and the feed would skip it.
  const focusOn = useCallback(
    (target: FocusTarget) => setFocus((previous) => ({ ...target, nonce: (previous?.nonce ?? 0) + 1 })),
    [],
  );
  // The forest reloads when the journal changes: through this feed (`onMutated`) or from outside (the capture window).
  const [mutations, bumpMutations] = useChangeCounter();
  const feed = useFeed({
    api,
    chatId: selected,
    tag,
    refreshChats,
    onError: setComposerError,
    onTag: setTag,
    focus,
    onMutated: bumpMutations,
    onReacted: prefs.refreshReactions,
  });
  const { reload: reloadFeed, restart: restartFeed } = feed;
  const attachments = useAttachments({ api, selected, tiles, addTiles, dropTile, onError: setComposerError });
  const details = useDetails({ api, tiles, updateTile, patchAttachment: feed.patchAttachment, onError: setComposerError });
  const onThisDay = useOnThisDay({ api, enabled: selected === INBOX_ID && tag === null });
  const { choices: reactionChoices, reactOnCard } = useCardReactions({
    api,
    settings,
    refreshCard: onThisDay.refresh,
    refreshReactions: prefs.refreshReactions,
    onError: setComposerError,
  });
  useCheckOnWindowFocus(feed.checkDay);
  const sidebarChats = useMemo(() => list.chats.map(toSidebar), [list.chats]);
  const moveTargets = useMoveTargets(sidebarChats, selected, t);
  // Dragging a plate onto a chat: a drop on any chat except the one where the entry lives.
  const drag = useRecordDrag({
    canDrop: (chatId) => chatId !== selected,
    onDrop: (messageId, chatId) => feed.actions.onMoveTo(messageId, chatId),
  });
  const trash = useTrash({ api, open: selected === null, refreshChats, onRestored: bumpMutations });
  const { clearError: clearTrashError } = trash;

  /** Open a chat (or the trash on `null`). The previous chat's draft goes to Rust before switching. */
  const select = useCallback(
    async (next: string | null) => {
      await draftSaver.flush();
      switchChat(next);
      setSelected(next);
      setTag(null);
      setComposerError(null);
      clearTrashError();
    },
    [draftSaver, switchChat, clearTrashError],
  );

  const { search, sidebarSearch, datePick, setDatePick } = useMainSearch({
    api, selected, select, sidebarCollapsed: settings.sidebarCollapsed, toggleCollapsed: prefs.toggleCollapsed,
    onFocus: focusOn, onReread: bumpMutations, semanticEnabled: settings.semanticSearch ?? false,
    inbox: { chat: list.chats.find((c) => c.isInbox), name: t("chat.inbox") },
  });
  // An entry from the access log (the "Settings" window) is opened in this window's feed.
  useOpenMessage({ api, select, onFocus: focusOn });
  const importer = useImport({
    api,
    // An import puts entries into the middle of the history: the open feed is reread from scratch together with the cursors.
    onChanged: () => void Promise.all([refreshChats(), restartFeed()]),
    // "Done": the Saved chat (Inbox), where the entries landed, is opened.
    onDone: () => void select(INBOX_ID),
  });

  useEffect(() => {
    void refreshChats();
  }, [refreshChats]);

  useEffect(() => {
    const offs: (() => void)[] = [];
    let closed = false;
    const keep = (off: () => void) => {
      if (closed) off();
      else offs.push(off);
    };
    // An entry came from the capture window or from the clipboard; the tray menu asks to open a chat.
    api
      .onEntriesChanged(() => {
        bumpMutations();
        void Promise.all([refreshChats(), reloadFeed()]);
      })
      .then(keep)
      .catch(() => undefined);
    api
      .onOpenChat((id) => void select(id))
      .then(keep)
      .catch(() => undefined);
    return () => {
      closed = true;
      for (const off of offs) off();
    };
  }, [api, refreshChats, reloadFeed, select, bumpMutations]);

  const { isSending, submit, openEntry, startReply, startReplyToMessage, hideCard } = useReplyActions({
    api, selected, select, focusOn, draftText, tileIds: tiles.map((tile) => tile.id), reply, saver: draftSaver,
    changeReply, refreshReply, clearDraft, planDraft, appendSent: feed.appendSent, refreshChats,
    setComposerError, dismissCard: onThisDay.dismiss, onDismissed: () => setToBottom((count) => count + 1),
  });
  const openLink = useCallback(
    (url: string) => {
      api.openExternalUrl(url).catch((reason: unknown) => setComposerError(errorCode(reason)));
    },
    [api],
  );
  const jumpInChat = useCallback((messageId: string) => {
    if (selected !== null) { setTag(null); focusOn({ chatId: selected, messageId, terms: [], nonce: 0 }); }
  }, [selected, focusOn]);
  const comfort = useDailyComfort({
    api, selected, searchOpen: search.open, scrollTo: feed.scrollTo, language, mutations,
    onMutated: bumpMutations, onRefreshFeed: restartFeed, onJumpInChat: jumpInChat, onOpenEntry: openEntry, onError: setComposerError,
  });
  const power = useFeedPowerFeatures({
    api, selected, today: feed.today, language, messages: feed.messages, deletedIds: feed.ui.deletedIds,
    moveTargets, baseActions: feed.actions, onReplyToMessage: startReplyToMessage, onTogglePin: comfort.togglePin,
    onRecordReread: comfort.recordReread, onCloseSmartView: comfort.closeSmartView,
    onOpenLink: openLink, onClearSearch: search.clear, onClearTag: () => setTag(null),
    onRefreshFeed: restartFeed, onRefreshChats: refreshChats, onMutated: bumpMutations,
    onOpenEntry: openEntry, onFocus: focusOn, onError: setComposerError,
  });
  const voice = useVoice({ api, selected, composerHidden: search.open || selected === null, reply, appendSent: feed.appendSent, refreshChats, changeReply });
  const slice16 = useSlice16({
    api, selectedChatId: selected, mutations,
    linkPreviewsEnabled: settings.linkPreviews ?? false, searchOpen: search.open,
    smartActive: comfort.smartNav?.active !== null, closeSmartView: comfort.closeSmartView,
    onJumpToEntry: (chatId, messageId, date) => { comfort.recordReread(date); openEntry(chatId, messageId); },
    onSelectTagFilter: (chosen) => sidebarSearch.onChange(`#${chosen}`),
    onOpenImage: attachments.controls.onOpenImage, onOpenLink: openLink,
    onJournalMutated: () => { void refreshChats(); void restartFeed(); bumpMutations(); },
  });
  const stickers = useStickers({ api, selected, reply, appendSent: feed.appendSent, refreshChats, changeReply, onError: setComposerError, onChooseGif: attachments.controls.onAttach });
  const forest = useForestPane({
    api,
    initial: { view: initialSettings.forestView, shown: initialSettings.forestShownView, mode: initialSettings.forestMode },
    chatId: selected, ready: feed.loaded, refreshKey: `${mutations}:${feed.today}`, openEntry,
  });

  const chatMenu = useChatDialog({ api, selected, select, refreshChats, recordEmoji: prefs.recordEmoji, onError: setComposerError, onMutated: bumpMutations });
  const deletingChat = chatMenu.deletingChatId ? list.chats.find((c) => c.id === chatMenu.deletingChatId) : undefined;
  const openSettings = useCallback(() => void api.openSettings().catch(() => undefined), [api]);
  const openChatById = useCallback((id: string) => { search.clear(); comfort.closeSmartView(); slice16.closeTags(); void select(id); }, [search, comfort, slice16, select]);
  const openTrashView = useCallback(() => { search.clear(); comfort.closeSmartView(); slice16.closeTags(); void select(null); }, [search, comfort, slice16, select]);
  const slice18 = useSlice18({
    api, chats: sidebarChats, selectedChatId: selected, mutations, searchOpen: search.open,
    smartActive: comfort.smartNav?.active !== null, tagsOpen: slice16.tagsOpen, forestHidden: forest.hidden,
    onSelectChat: openChatById, onOpenTrash: openTrashView,
    onOpenFavorites: comfort.smartNav ? () => { search.clear(); slice16.closeTags(); comfort.smartNav?.onOpenFavorites(); } : undefined,
    onOpenTasks: comfort.smartNav ? () => { search.clear(); slice16.closeTags(); comfort.smartNav?.onOpenTasks(); } : undefined,
    onOpenTags: slice16.openTags ? () => { search.clear(); slice16.openTags?.(); } : undefined,
    onSelectTagFilter: (chosen) => sidebarSearch.onChange(`#${chosen}`),
    onCreateChat: chatMenu.openCreate, onRandomEntry: () => void power.openRandomEntry(),
    onToggleForest: forest.toggleHidden, onOpenExport: slice16.openExport, onOpenSettings: openSettings,
    closeOtherPanes: () => { search.clear(); comfort.closeSmartView(); slice16.closeTags(); },
  });

  const openReply = useCallback((quote: ReplyTo) => { if (quote.chatId !== null) openEntry(quote.chatId, quote.id); }, [openEntry]);
  const changeDraft = useCallback((value: string) => { if (isSending()) return; typeDraft(value); setComposerError(null); }, [isSending, typeDraft]);

  if (feed.loadError) return <p role="alert">{`${t("error.loadFailed")}: ${t(`error.${feed.loadError}`)}`}</p>;

  const chatDialog = chatMenu.dialog;
  const dialogChat = chatDialog && chatDialog.mode !== "create" ? list.chats.find((c) => c.id === chatDialog.chatId) : undefined;
  const dateTarget = feed.dateTarget;

  return (
    <MainWindowView
      interactive
      showSearch={false}
      search={sidebarSearch}
      searchResults={
        search.open ? (
          <SearchResults
            listId={search.listId} query={search.query} chats={search.results.chats} hits={search.results.hits}
            hasMore={search.results.hasMore} loading={search.results.loading} searched={search.results.searched}
            error={search.results.error} today={feed.today} language={language} filters={search.filters}
            onFiltersChange={search.setFilters} canScopeChat={selected !== null} onPickDate={setDatePick}
            activeIndex={search.results.activeIndex} onActiveChange={search.results.setActiveIndex}
            onOpenChat={search.openChat} onOpenHit={search.openHit} onLoadMore={search.loadMore}
            semanticEnabled={settings.semanticSearch ?? false} semanticMode={search.semanticMode}
            onSemanticModeChange={search.setSemanticMode} semanticIds={search.results.semanticIds}
            semanticDegraded={search.results.semanticDegraded}
          />
        ) : undefined
      }
      onOpenImport={importer.start}
      onOpenExport={slice16.openExport}
      onOpenAbout={() => void api.appInfo().then((info) => setAbout(info.title), () => setAbout(t("about.unknown")))}
      composerButtons={{ attach: true, emoji: true, voice: true }}
      voice={voice}
      emoji={{ recent: settings.recentEmoji, language, onPicked: prefs.recordEmoji, stickers: stickers.host }}
      reactionChoices={reactionChoices}
      chats={sidebarChats}
      moveTargets={moveTargets}
      drag={{ onDragStart: drag.begin, dropTargetId: drag.overChatId, ghost: drag.ghost }}
      selectedChatId={selected}
      onSelectChat={(id) => { slice18.closeStats(); openChatById(id); }}
      sidebar={{
        collapsed: settings.sidebarCollapsed,
        onToggleCollapsed: prefs.toggleCollapsed,
        onCreateChat: chatMenu.openCreate,
        onChatAction: chatMenu.chatAction,
        onChatColor: chatMenu.chatColor,
        trashCount: list.trashCount,
        onOpenTrash: () => { slice18.closeStats(); openTrashView(); },
        smartNav: comfort.smartNav ? {
          ...comfort.smartNav,
          active: slice18.statsOpen ? "stats" : slice16.tagsOpen ? "tags" : comfort.smartNav.active,
          tagsCount: slice16.tagsCount,
          onOpenTags: () => { slice18.closeStats(); slice16.openTags?.(); },
          onOpenStats: slice18.openStats,
          onOpenFavorites: () => { slice18.closeStats(); slice16.closeTags(); comfort.smartNav?.onOpenFavorites(); },
          onOpenTasks: () => { slice18.closeStats(); slice16.closeTags(); comfort.smartNav?.onOpenTasks(); },
        } : undefined,
      }}
      pinnedBar={comfort.pinnedBar}
      smartView={slice18.statsPane ?? slice16.tagsPane ?? comfort.smartView}
      sharedMediaButton={slice16.sharedMediaButton}
      sharedMediaDrawer={slice16.sharedMediaDrawer}
      linkPreview={slice16.linkPreview}
      messages={feed.messages}
      today={feed.today}
      feedUi={feed.ui}
      feedActions={power.feedActions}
      feedSelection={power.feedSelection}
      selectionBar={power.selectionBar}
      onFeedDayClick={power.onDayClick}
      onRandomEntry={() => void power.openRandomEntry()}
      // "Jump to latest": the composer takes the focus, as after sending (the feed itself scrolls to its bottom edge), and also when the
      // button goes away under the focus without a press (the feed reached its end by another way).
      feedPaging={{
        ...feed.paging,
        onJumpToLatest: () => feed.paging.onJumpToLatest().finally(focusComposer),
        onJumpFocusLost: focusComposer,
      }}
      feedScrollTo={feed.scrollTo}
      feedToBottom={toBottom}
      feedLoading={selected === INBOX_ID && tag === null && !(feed.loaded && onThisDay.ready)}
      forest={forest.pane}
      onFeedTopDay={forest.onTopDay}
      forestMenu={{ hidden: forest.hidden, onToggle: forest.toggleHidden }}
      // The card sits at the end of the live feed, not in the middle of the history (after a jump to an entry from search).
      onThisDay={
        onThisDay.card !== null && !feed.paging.hasNewer
          ? {
              journalDate: onThisDay.card.today,
              node: (
                <OnThisDayCard
                  card={onThisDay.card}
                  onOpen={(messageId) => {
                    const hit = onThisDay.card?.years.flatMap((y) => y.entries).find((e) => e.message.id === messageId);
                    if (hit) comfort.recordReread(hit.message.journalDate);
                    openEntry(INBOX_ID, messageId);
                  }}
                  onReply={startReply}
                  onDismiss={hideCard}
                  onReact={reactOnCard}
                />
              ),
            }
          : undefined
      }
      onOpenReply={openReply}
      replyStrip={reply ? <ReplyStrip quote={reply} onCancel={() => changeReply(null)} /> : undefined}
      onFeedPointerDown={feed.clearMark}
      tagFilter={tag === null ? undefined : { tag, onClear: () => setTag(null) }}
      trash={{
        items: trash.items, trashedChats: trash.trashedChats, today: feed.today,
        busyId: trash.busyId, busyIds: trash.busyIds, busyChatIds: trash.busyChatIds,
        error: trash.error ? t(`error.${trash.error}`) : undefined,
        onRestore: trash.restore, onPurge: trash.purge,
        onRestoreChat: trash.restoreChat, onPurgeChat: trash.purgeChat,
      }}
      composerRich={{ enabled: true, tagSuggestions: slice16.tags, templates: slice18.templates, onOpenTemplates: slice18.openTemplates }}
      draftText={draftText}
      onDraftChange={changeDraft}
      onSubmit={submit}
      composerError={composerError ? t(`error.${composerError}`) : undefined}
      attachments={{ ...attachments.controls, onDetailsTile: details.openDraft, onAttachmentDetails: details.openSent, onAttachmentSpoiler: details.setSpoiler }}
      onOpenLink={openLink}
      onOpenSettings={openSettings}
      overlay={
        <>
          {chatDialog ? (
            <ChatDialog mode={chatDialog.mode} initialName={dialogChat?.title} initialEmoji={dialogChat?.icon ?? null} recentEmoji={settings.recentEmoji} language={language} error={chatMenu.dialogError ? t(`error.${chatMenu.dialogError}`) : undefined} onSubmit={chatMenu.submitDialog} onClose={chatMenu.closeDialog} />
          ) : null}
          {importer.dialog ? <ImportDialog {...importer.dialog} /> : null}
          {attachments.lightbox ? (
            <Lightbox images={attachments.lightbox.images} index={attachments.lightbox.index} onIndexChange={attachments.setLightboxIndex} onClose={attachments.closeLightbox} onOpenExternal={attachments.lightbox.unsent ? undefined : attachments.openFile} />
          ) : null}
          <DetailsHost details={details} />
          {stickers.overlay}
          {about !== null ? <AboutDialog title={about} updater={comfort.aboutUpdater} onClose={() => setAbout(null)} /> : null}
          <DateDialogs language={language} today={feed.today} datePick={datePick} filters={search.filters} onFilters={search.setFilters} onDatePick={setDatePick} dateTarget={dateTarget} dateError={dateError ? t(`error.${dateError}`) : undefined} onPickEntryDate={(date) => { setDateError(null); void feed.pickDate(date).then(setDateError); }} onCloseEntryDate={() => { setDateError(null); feed.closeDate(); }} />
          {power.overlays}
          {slice16.exportOverlay}
          {slice18.overlays}
          {deletingChat ? (
            <DeleteChatConfirm name={deletingChat.title} count={deletingChat.count} onCancel={chatMenu.cancelDeleteChat} onConfirm={chatMenu.confirmDeleteChat} />
          ) : null}
        </>
      }
    />
  );
}
