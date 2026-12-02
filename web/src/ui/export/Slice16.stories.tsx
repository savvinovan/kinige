import type { Meta, StoryObj } from "@storybook/react-vite";
import type { ExportInspectReport } from "../../api/generated/ExportInspectReport";
import type { SharedMediaPage } from "../../api/generated/SharedMediaPage";
import type { TagSummary } from "../../api/generated/TagSummary";
import type { FeedMessage } from "../feed/buildFeed";
import { SharedMediaDrawer } from "../media/SharedMediaDrawer";
import { MainWindowView } from "../screens/MainWindowView";
import type { SidebarChat } from "../sidebar/Sidebar";
import { TagsPane } from "../tag/TagsPane";
import { ExportDialog } from "./ExportDialog";

const meta: Meta = {
  title: "Экраны/Экспорт, медиа и теги",
  parameters: { layout: "fullscreen" },
};

export default meta;
type Story = StoryObj;

const CHATS: SidebarChat[] = [
  { id: "work", name: "Работа", emoji: "💼", tint: "blue", pinned: true, count: 14 },
  { id: "inbox", name: "Входящие", emoji: "", tint: "grey", isInbox: true, count: 6 },
  { id: "ideas", name: "Идеи", emoji: "💡", tint: "orange", count: 8 },
];

const TODAY = "2026-10-21";
const AT = (hour: number, minute: number) => Date.UTC(2026, 9, 21, hour, minute);

const MESSAGES: FeedMessage[] = [
  {
    id: "m1",
    chatId: "inbox",
    bodyMd: "Спецификация протокола синхронизации: https://kinige.example/adr-0001 #архитектура #релиз",
    createdAt: AT(9, 10),
    journalDate: TODAY,
    createdTz: "UTC",
    favoriteAt: AT(9, 12),
    tags: ["архитектура", "релиз"],
  },
  {
    id: "m2",
    chatId: "inbox",
    bodyMd: "Полный экспорт теперь проверяет контрольные суммы SHA-256 всех файлов #релиз",
    createdAt: AT(9, 20),
    journalDate: TODAY,
    createdTz: "UTC",
    tags: ["релиз"],
  },
];

const INSPECT_PREVIEW: ExportInspectReport = {
  sourceDir: "/Users/me/Backups/kinige-export-2026-10-21",
  formatVersion: 1,
  exportedAt: "2026-10-21T12:30:00Z",
  chats: 6,
  messages: 1248,
  trashMessages: 14,
  attachments: 86,
  revisions: 93,
  dbIsEmpty: false,
};

const SHARED_LINKS_PAGE: SharedMediaPage = {
  counts: { media: 18, files: 7, links: 4, voice: 3 },
  hasMore: false,
  items: [
    {
      messageId: "m1",
      chatId: "inbox",
      chatTitle: "",
      chatIcon: null,
      chatIsInbox: true,
      chatColor: "grey",
      journalDate: TODAY,
      createdAt: AT(9, 10),
      createdTz: "UTC",
      url: "https://kinige.example/adr-0001",
      snippet: "Спецификация протокола синхронизации и шифрования конвертов",
    },
    {
      messageId: "m3",
      chatId: "work",
      chatTitle: "Работа",
      chatIcon: "💼",
      chatIsInbox: false,
      chatColor: "blue",
      journalDate: "2026-10-19",
      createdAt: AT(9, 10) - 86_400_000 * 2,
      createdTz: "UTC",
      url: "https://doc.rust-lang.org/book/",
      snippet: "Полезная глава про асинхронные потоки и владение памятью",
    },
    {
      messageId: "m4",
      chatId: "ideas",
      chatTitle: "Идеи",
      chatIcon: "💡",
      chatIsInbox: false,
      chatColor: "orange",
      journalDate: "2026-10-17",
      createdAt: AT(9, 10) - 86_400_000 * 4,
      createdTz: "UTC",
      url: "https://developer.mozilla.org/en-US/docs/Web/API/Canvas_API",
      snippet: "Заметки по рендерингу сезонного подлеска на Canvas 2D",
    },
  ],
};

const TAGS: TagSummary[] = [
  { tag: "релиз", count: 24 },
  { tag: "архитектура", count: 16 },
  { tag: "идеи", count: 11 },
  { tag: "книги", count: 8 },
  { tag: "путешествия", count: 5 },
];

const NOOP_ASYNC = () => Promise.resolve(null);

export const ЭкспортИИмпорт: Story = {
  render: () => (
    <MainWindowView
      chats={CHATS}
      selectedChatId="inbox"
      messages={MESSAGES}
      today={TODAY}
      composerButtons={{ attach: true, emoji: true, voice: true }}
      sidebar={{
        collapsed: false,
        onToggleCollapsed: () => undefined,
        onCreateChat: () => undefined,
        onChatAction: () => undefined,
        trashCount: 0,
        onOpenTrash: () => undefined,
        smartNav: {
          active: null,
          favoritesCount: 4,
          openTasksCount: 3,
          tagsCount: 5,
          onOpenFavorites: () => undefined,
          onOpenTasks: () => undefined,
          onOpenTags: () => undefined,
        },
      }}
      overlay={
        <ExportDialog
          initialTab="import"
          initialPreview={INSPECT_PREVIEW}
          onClose={() => undefined}
          onExport={NOOP_ASYNC}
          onInspect={NOOP_ASYNC}
          onImport={() =>
            Promise.resolve({
              chatsImported: 0,
              messagesImported: 0,
              attachmentsImported: 0,
              revisionsImported: 0,
              conflicts: 0,
              skipped: 0,
            })
          }
        />
      }
    />
  ),
};

export const ПанельМедиа: Story = {
  render: () => (
    <MainWindowView
      chats={CHATS}
      selectedChatId="inbox"
      messages={MESSAGES}
      today={TODAY}
      composerButtons={{ attach: true, emoji: true, voice: true }}
      sharedMediaButton={{ open: true, onToggle: () => undefined }}
      sharedMediaDrawer={
        <SharedMediaDrawer
          kind="links"
          scope="all"
          canScopeChat
          page={SHARED_LINKS_PAGE}
          loading={false}
          onChangeKind={() => undefined}
          onChangeScope={() => undefined}
          onClose={() => undefined}
          onJump={() => undefined}
          onOpenLink={() => undefined}
        />
      }
      sidebar={{
        collapsed: false,
        onToggleCollapsed: () => undefined,
        onCreateChat: () => undefined,
        onChatAction: () => undefined,
        trashCount: 0,
        onOpenTrash: () => undefined,
        smartNav: {
          active: null,
          favoritesCount: 4,
          openTasksCount: 3,
          tagsCount: 5,
          onOpenFavorites: () => undefined,
          onOpenTasks: () => undefined,
          onOpenTags: () => undefined,
        },
      }}
    />
  ),
};

export const ОбозревательТегов: Story = {
  render: () => (
    <MainWindowView
      chats={CHATS}
      selectedChatId="inbox"
      messages={MESSAGES}
      today={TODAY}
      composerButtons={{ attach: true, emoji: true, voice: true }}
      sidebar={{
        collapsed: false,
        onToggleCollapsed: () => undefined,
        onCreateChat: () => undefined,
        onChatAction: () => undefined,
        trashCount: 0,
        onOpenTrash: () => undefined,
        smartNav: {
          active: "tags",
          favoritesCount: 4,
          openTasksCount: 3,
          tagsCount: 5,
          onOpenFavorites: () => undefined,
          onOpenTasks: () => undefined,
          onOpenTags: () => undefined,
        },
      }}
      smartView={
        <TagsPane
          tags={TAGS}
          loading={false}
          initialEditingTag="идеи"
          initialDraft="архитектура"
          onSelectTag={() => undefined}
          onRenameTag={() => Promise.resolve({ updated: 11, skipped: 0 })}
          onClose={() => undefined}
        />
      }
    />
  ),
};
