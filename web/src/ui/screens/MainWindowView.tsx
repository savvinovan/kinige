import type { PointerEvent, ReactNode } from "react";
import type { AttachmentView } from "../../api/generated/AttachmentView";
import { useTranslation } from "react-i18next";
import type { NoteTemplate } from "../../api/generated/NoteTemplate";
import type { ReplyTo } from "../../api/generated/ReplyTo";
import type { TagSummary } from "../../api/generated/TagSummary";
import type { TrashItem } from "../../api/generated/TrashItem";
import type { TrashedChat } from "../../api/generated/TrashedChat";
import { useLanguage } from "../../i18n/I18n";
import { DropOverlay } from "../attachments/DropOverlay";
import { PendingTiles } from "../attachments/PendingTiles";
import type { DraftText } from "../../draft/draftText";
import type { ComposerButtons, ComposerEmoji } from "../composer/Composer";
import { ComposerPane } from "../composer/ComposerPane";
import { Feed, type FeedActions, type FeedPaging, type FeedSelection, type FeedUiState, type ScrollRequest } from "../feed/Feed";
import type { FeedMessage } from "../feed/buildFeed";
import { ChatTopBar } from "./ChatTopBar";
import { LinkPreviewContext, type LinkPreviewContextValue } from "../message/LinkPreviewContext";
import type { MoveTarget } from "../message/moveTargets";
import { displayName } from "../sidebar/chats";
import { type ChatAction, type ChatTint, Sidebar, type SidebarChat, type SidebarSearch, type SidebarSmartNav } from "../sidebar/Sidebar";
import { RevealProvider } from "../attachments/reveal";
import { ReactionChoicesProvider, type ReactionChoices } from "../reactions/ReactionsContext";
import { TagFilterBar } from "../tag/TagFilterBar";
import { TrashView } from "../trash/TrashView";
import type { VoiceController } from "../../voice/useVoiceRecorder";
import "./main-window.css";

/** Sidebar collapsing, chat creation, the chat menu and the trash. */
export interface SidebarControls {
  collapsed: boolean;
  onToggleCollapsed: () => void;
  onCreateChat: () => void;
  onChatAction: (chatId: string, action: ChatAction) => void;
  /** "Colour" in the chat menu; without it the item is not shown. */
  onChatColor?: (chatId: string, color: ChatTint) => void;
  trashCount: number;
  onOpenTrash: () => void;
  smartNav?: SidebarSmartNav;
}

/** The trash in place of the feed. */
export interface TrashControls {
  items: readonly TrashItem[];
  trashedChats?: readonly TrashedChat[];
  today: string;
  busyId?: string | null;
  busyIds?: ReadonlySet<string>;
  busyChatIds?: ReadonlySet<string>;
  error?: string;
  onRestore: (id: string) => void;
  onPurge: (id: string) => void;
  onRestoreChat?: (id: string) => void;
  onPurgeChat?: (id: string) => void;
}

interface MainWindowViewProps {
  chats: readonly SidebarChat[];
  /** The selected chat; `null` means the trash is open. */
  selectedChatId: string | null;
  messages: readonly FeedMessage[];
  /** Today's `journal_date` for the "Today" and "Yesterday" labels: Rust sends it in the app, it is fixed in stories. */
  today: string;
  onSelectChat?: (chatId: string) => void;
  onRetry?: (messageId: string) => void;
  onOpenLink?: (url: string) => void;
  /** Which buttons to show in the composer. By default all three are drawn and declared unavailable ("Coming later"), as in D1; the app shows only the working ones. */
  composerButtons?: ComposerButtons;
  /** The composer works (the app); without it, it is only drawn. */
  interactive?: boolean;
  /** The text in the composer, owned below the view (`ComposerPane`: typing does not render the feed). Without it, the pane keeps the text itself (stories). */
  draftText?: DraftText;
  /** Stories: the text the pane starts with when it keeps the text itself. */
  draft?: string;
  /** The person typed; the handler puts the text into `draftText` (and may refuse). */
  onDraftChange?: (value: string) => void;
  onSubmit?: () => void;
  /** The error above the composer (already translated text). */
  composerError?: string;
  /** The emoji picker in the composer: recent ones, the language and "picked" (remember in recents). */
  emoji?: ComposerEmoji;
  onOpenSettings?: () => void;
  /** Slice 5a: the three quick emoji of the hover bar and the recent reactions of the picker; without it the bar has none to offer. */
  reactionChoices?: ReactionChoices;
  /** The "Search" field in the sidebar, drawn without working (D1 stories). The working field is `search`. */
  showSearch?: boolean;
  /** Working search (slice 4): the sidebar field; the results are `searchResults`. */
  search?: SidebarSearch;
  /** Search results in place of the feed and the composer (the trash and search are not shown together: search wins). */
  searchResults?: ReactNode;
  /** "Import from Telegram..." in the profile menu. */
  onOpenImport?: () => void;
  /** "Export..." in the profile menu (slice 16). */
  onOpenExport?: () => void;
  /** "About" in the profile menu. */
  onOpenAbout?: () => void;
  sidebar?: SidebarControls;
  feedUi?: FeedUiState;
  feedActions?: FeedActions;
  /** Loading older and newer feed pages, scrolling to an entry and clearing the highlight of the entry opened from search (slice 4). */
  feedPaging?: FeedPaging;
  feedScrollTo?: ScrollRequest | null;
  onFeedPointerDown?: () => void;
  /** Slice 5: the "On this day" card in the feed, a click on a reply quote, the feed waiting for the first frame and the "Reply to entry" strip above the composer. */
  onThisDay?: { journalDate: string; node: ReactNode };
  onOpenReply?: (quote: ReplyTo) => void;
  /** A new number makes the feed scroll to the bottom edge (after the card is hidden). */
  feedToBottom?: number;
  feedLoading?: boolean;
  replyStrip?: ReactNode;
  /** The feed tag filter: the "#tag x" strip above the feed. */
  tagFilter?: { tag: string; onClear: () => void };
  trash?: TrashControls;
  /** Chats for "Move to chat" (the current one is marked). */
  moveTargets?: readonly MoveTarget[];
  /** Dragging an entry onto a chat (`useRecordDrag`): the plate press handler, the highlighted chat and the "ghost". */
  drag?: {
    onDragStart: (messageId: string) => (event: PointerEvent<HTMLElement>, plate: HTMLElement) => void;
    dropTargetId: string | null;
    ghost: ReactNode;
  };
  /**
   * Slice 6: the forest pane above the feed (not in the trash or in search results), the feed's top day for it, and the one switch
   * of its visibility. KINIG-134: the switch is the button of the top bar above the pane and the item of the profile menu; both
   * read `hidden` and call `onToggle`, so they cannot disagree. Without it there is neither the bar nor the menu item.
   */
  forest?: ReactNode;
  onFeedTopDay?: (journalDate: string | null) => void;
  forestMenu?: { hidden: boolean; onToggle: () => void };
  /** On top of the window: modal windows (settings, chat, calendar). */
  overlay?: ReactNode;
  /** Slice 7: the tiles above the composer, the paperclip, a paste, the drop overlay and opening a photo or a file from the feed. */
  attachments?: AttachmentControls;
  /** The microphone of the composer (slice 7a); without it the button is only drawn. */
  voice?: VoiceController;
  /** Slice 14: multi-select state, bottom SelectionBar (replaces ComposerPane when active), clickable day pills, and random entry. */
  feedSelection?: FeedSelection;
  selectionBar?: ReactNode;
  onFeedDayClick?: (journalDate: string) => void;
  onRandomEntry?: () => void;
  /** Slice 15: pinned message banner above the feed, and cross-chat Smart View pane (Favorites / Tasks). */
  pinnedBar?: ReactNode;
  smartView?: ReactNode;
  /** Slice 16: Shared Media drawer & toggle button, plus opt-in link preview context. */
  sharedMediaButton?: { open: boolean; onToggle: () => void };
  sharedMediaDrawer?: ReactNode;
  linkPreview?: LinkPreviewContextValue;
  /** Slice 17–18: rich Markdown toolbar, inline preview, `#tag` autocomplete, and `/` note templates. */
  composerRich?: {
    enabled?: boolean;
    defaultFormatOpen?: boolean;
    defaultPreview?: boolean;
    tagSuggestions?: readonly TagSummary[];
    templates?: readonly NoteTemplate[];
    onOpenTemplates?: () => void;
  };
}

/** What the window gives the feed and the composer for attachments (slice 7). */
export interface AttachmentControls {
  tiles: readonly AttachmentView[];
  onAttach: () => void;
  /** Removes a pending tile; the promise says whether it is gone (`false`: the removal failed and the tile stays). */
  onRemoveTile: (attachmentId: string) => Promise<boolean>;
  /** A click on a picture tile above the field: the viewer opens on it (KINIG-135). */
  onOpenTile: (attachmentId: string) => void;
  onPasteFiles: (files: readonly File[]) => void;
  /** Files are dragged over the window: "Drop to attach" over the feed. */
  dragOver: boolean;
  /** A photo of an entry: the entry's attachments (the lightbox pages through its photos) and the photo clicked. */
  onOpenImage: (entryAttachments: readonly AttachmentView[], attachmentId: string) => void;
  onOpenFile: (attachmentId: string) => void;
  /** KINIG-136: "Details" on a tile above the field; "Attachment details…" and "Details…" of a sent attachment (with the entry's attachments); the spoiler alone. */
  onDetailsTile?: (attachmentId: string) => void;
  onAttachmentDetails?: (entryAttachments: readonly AttachmentView[], attachmentId: string) => void;
  onAttachmentSpoiler?: (attachmentId: string, spoiler: boolean) => void;
}

const NO_CHOICES: ReactionChoices = { quick: [], recent: [] };
const NO_LINK_PREVIEW: LinkPreviewContextValue = { enabled: false, fetchPreview: () => Promise.resolve(null) };

/**
 * Main window: sidebar + feed (or trash) + composer. Above the feed (not in the trash or in search results) is the thin bar
 * with the open chat's name and the forest switch (§6, KINIG-150); the chat is highlighted in the sidebar as well. View only:
 * data comes from outside (in Storybook directly, in the app via `MainWindow`).
 */
export function MainWindowView(props: MainWindowViewProps) {
  // A hidden photo is shown only until the chat (or the trash) is left, the window hides or the app restarts (KINIG-136): the state lives here, so the feed,
  // the trash, the viewer and the details dialog share it, and so does every story of this view.
  return (
    <RevealProvider viewKey={props.selectedChatId}>
      <ReactionChoicesProvider value={props.reactionChoices ?? NO_CHOICES}>
        <LinkPreviewContext.Provider value={props.linkPreview ?? NO_LINK_PREVIEW}>
          <MainWindowBody {...props} />
        </LinkPreviewContext.Provider>
      </ReactionChoicesProvider>
    </RevealProvider>
  );
}

function MainWindowBody({
  chats,
  selectedChatId,
  messages,
  today,
  onSelectChat,
  onRetry,
  onOpenLink,
  composerButtons,
  interactive = false,
  draftText,
  draft,
  onDraftChange,
  onSubmit,
  composerError,
  emoji,
  onOpenSettings,
  showSearch = true,
  search,
  searchResults,
  onOpenImport,
  onOpenExport,
  onOpenAbout,
  sidebar,
  feedUi,
  feedActions,
  feedPaging,
  feedScrollTo,
  onFeedPointerDown,
  onThisDay,
  onOpenReply,
  feedToBottom,
  feedLoading,
  replyStrip,
  tagFilter,
  trash,
  moveTargets,
  drag,
  forest,
  onFeedTopDay,
  forestMenu,
  overlay,
  attachments,
  voice,
  feedSelection,
  selectionBar,
  onFeedDayClick,
  onRandomEntry,
  pinnedBar,
  smartView,
  sharedMediaButton,
  sharedMediaDrawer,
  composerRich,
}: MainWindowViewProps) {
  const language = useLanguage();
  const { t } = useTranslation();
  const openChat = chats.find((chat) => chat.id === selectedChatId);
  return (
    <div className="main-window">
      <Sidebar
        chats={chats}
        selectedId={selectedChatId}
        onSelect={onSelectChat}
        onOpenSettings={onOpenSettings}
        onOpenImport={onOpenImport}
        onOpenExport={onOpenExport}
        onOpenAbout={onOpenAbout}
        forestMenu={forestMenu}
        onRandomEntry={onRandomEntry}
        showSearch={showSearch}
        search={search}
        collapsed={sidebar?.collapsed}
        onToggleCollapsed={sidebar?.onToggleCollapsed}
        onCreateChat={sidebar?.onCreateChat}
        onChatAction={sidebar?.onChatAction}
        onChatColor={sidebar?.onChatColor}
        trashCount={sidebar?.trashCount}
        onOpenTrash={sidebar?.onOpenTrash}
        smartNav={sidebar?.smartNav}
        dropTargetId={drag?.dropTargetId}
      />
      <main className="main-window__chat">
        {searchResults ? (
          searchResults
        ) : smartView ? (
          smartView
        ) : selectedChatId === null && trash ? (
          <TrashView
            items={trash.items}
            trashedChats={trash.trashedChats}
            language={language}
            today={trash.today}
            busyId={trash.busyId}
            busyIds={trash.busyIds}
            busyChatIds={trash.busyChatIds}
            error={trash.error}
            onRestore={trash.onRestore}
            onPurge={trash.onPurge}
            onRestoreChat={trash.onRestoreChat}
            onPurgeChat={trash.onPurgeChat}
            onOpenAttachment={attachments?.onOpenFile}
          />
        ) : (
          <>
            <ChatTopBar title={openChat ? displayName(openChat, t) : ""} forestMenu={forestMenu} sharedMedia={sharedMediaButton} />
            {pinnedBar}
            {forest}
            {tagFilter ? <TagFilterBar tag={tagFilter.tag} onClear={tagFilter.onClear} /> : null}
            <Feed
              messages={messages}
              today={today}
              onRetry={onRetry}
              onOpenLink={onOpenLink}
              ui={feedUi}
              actions={feedActions}
              moveTargets={moveTargets}
              onDragStart={drag?.onDragStart}
              paging={feedPaging}
              scrollTo={feedScrollTo}
              onPointerDownFeed={onFeedPointerDown}
              card={onThisDay}
              onOpenReply={onOpenReply}
              toBottom={feedToBottom}
              loading={feedLoading}
              onTopDay={onFeedTopDay}
              listKey={selectedChatId ?? "trash"}
              onOpenImage={attachments?.onOpenImage}
              onOpenFile={attachments?.onOpenFile}
              onAttachmentDetails={attachments?.onAttachmentDetails}
              onAttachmentSpoiler={attachments?.onAttachmentSpoiler}
              selection={feedSelection}
              onDayClick={onFeedDayClick}
            />
            {attachments ? <DropOverlay visible={attachments.dragOver} /> : null}
            {selectionBar ?? (
              <ComposerPane
                key={selectedChatId ?? "trash"}
                text={draftText}
                initialText={draft}
                onChange={onDraftChange}
                onSubmit={onSubmit}
                buttons={composerButtons}
                viewOnly={!interactive}
                error={composerError}
                autoFocus={interactive}
                emoji={emoji}
                replyStrip={replyStrip}
                tiles={
                  attachments ? (
                    <PendingTiles items={attachments.tiles} onRemove={attachments.onRemoveTile} onOpen={attachments.onOpenTile} onDetails={attachments.onDetailsTile} />
                  ) : undefined
                }
                hasTiles={(attachments?.tiles.length ?? 0) > 0}
                onAttach={attachments?.onAttach}
                onPasteFiles={attachments?.onPasteFiles}
                voice={voice}
                richMarkdown={composerRich?.enabled}
                defaultFormatOpen={composerRich?.defaultFormatOpen}
                defaultPreview={composerRich?.defaultPreview}
                tagSuggestions={composerRich?.tagSuggestions}
                templates={composerRich?.templates}
                onOpenTemplates={composerRich?.onOpenTemplates}
              />
            )}
          </>
        )}
      </main>
      {sharedMediaDrawer}
      {drag?.ghost}
      {overlay}
    </div>
  );
}
