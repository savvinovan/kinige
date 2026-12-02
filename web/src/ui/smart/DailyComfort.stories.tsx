import type { Meta, StoryObj } from "@storybook/react-vite";
import type { MessageView } from "../../api/generated/MessageView";
import type { SmartEntry } from "../../api/generated/SmartEntry";
import { AboutDialog } from "../about/AboutDialog";
import type { FeedMessage } from "../feed/buildFeed";
import { PinnedBar } from "../pinned/PinnedBar";
import { MainWindowView } from "../screens/MainWindowView";
import type { SidebarChat } from "../sidebar/Sidebar";
import { SmartViewPane } from "../smart/SmartViewPane";

const noop = () => undefined;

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
    createdAt: AT(9, 10),
    createdTz: "UTC",
    journalDate: TODAY,
    bodyMd: "Ключевые ориентиры на квартал: **фокус**, регулярные записи и автообновление.",
    pinnedAt: AT(9, 11),
    favoriteAt: AT(9, 12),
  },
  {
    id: "m2",
    chatId: "inbox",
    createdAt: AT(9, 20),
    createdTz: "UTC",
    journalDate: TODAY,
    bodyMd: "- [x] Добавить горячие клавиши Markdown (`⌘B`, `⌘I`, `⌘K`)\n- [ ] Проверить умные списки задач и избранного",
    isTask: true,
  },
  {
    id: "m3",
    chatId: "inbox",
    createdAt: AT(9, 35),
    createdTz: "UTC",
    journalDate: TODAY,
    bodyMd: "Деревья в лесу теперь оживают и обрастают подлеском, когда перечитываешь прошлые дни.",
    pinnedAt: AT(9, 36),
  },
];

const PINNED: MessageView[] = [
  {
    id: "m3",
    chatId: "inbox",
    bodyMd: "Деревья в лесу теперь оживают и обрастают подлеском, когда перечитываешь прошлые дни.",
    journalDate: TODAY,
    createdAt: AT(9, 35),
    createdTz: "UTC",
    isTask: false,
    taskDoneAt: null,
    favoriteAt: null,
    pinnedAt: AT(9, 36),
    tags: [],
    readOnly: false,
    origin: "user",
    replyTo: null,
    attachments: [],
    reactions: [],
    reactionKeysHad: [],
    reactionKeyCount: 0,
    reactionLiveCount: 0,
  },
  {
    id: "m1",
    chatId: "inbox",
    bodyMd: "Ключевые ориентиры на квартал: фокус, регулярные записи и автообновление.",
    journalDate: TODAY,
    createdAt: AT(9, 10),
    createdTz: "UTC",
    isTask: false,
    taskDoneAt: null,
    favoriteAt: AT(9, 12),
    pinnedAt: AT(9, 11),
    tags: [],
    readOnly: false,
    origin: "user",
    replyTo: null,
    attachments: [],
    reactions: [],
    reactionKeysHad: [],
    reactionKeyCount: 0,
    reactionLiveCount: 0,
  },
];

const SMART_TASKS: SmartEntry[] = [
  {
    message: {
      ...PINNED[0]!,
      id: "t1",
      chatId: "work",
      bodyMd: "Подготовить релиз Kinige v0.15.0 со встроенным автообновлением и Ed25519-подписью",
      isTask: true,
      pinnedAt: null,
    },
    chatTitle: "Работа",
    chatIcon: "💼",
    chatIsInbox: false,
    chatColor: "blue",
  },
  {
    message: {
      ...PINNED[1]!,
      id: "t2",
      chatId: "inbox",
      bodyMd: "Разобрать заметки из путешествия и отметить лучшие моменты в избранное",
      journalDate: "2026-10-19",
      isTask: true,
      pinnedAt: null,
    },
    chatTitle: "",
    chatIcon: null,
    chatIsInbox: true,
    chatColor: "grey",
  },
  {
    message: {
      ...PINNED[1]!,
      id: "t3",
      chatId: "ideas",
      bodyMd: "Проверить горячие клавиши Markdown и автопродолжение чеклистов в редакторе",
      journalDate: "2026-10-17",
      isTask: true,
      pinnedAt: null,
    },
    chatTitle: "Идеи",
    chatIcon: "💡",
    chatIsInbox: false,
    chatColor: "orange",
  },
];

const meta = {
  title: "Экраны/Ежедневный комфорт",
  parameters: { layout: "fullscreen" },
} satisfies Meta;

export default meta;
type Story = StoryObj<typeof meta>;

/** Pinned messages bar (multi-pin rail) + pinned bubble indicator + Favorites/Tasks in the sidebar. */
export const ЗакреплённыеСообщения: Story = {
  render: () => (
    <MainWindowView
      chats={CHATS}
      selectedChatId="inbox"
      messages={MESSAGES}
      today={TODAY}
      sidebar={{
        collapsed: false,
        onToggleCollapsed: noop,
        onCreateChat: noop,
        onChatAction: noop,
        trashCount: 0,
        onOpenTrash: noop,
        smartNav: { active: null, favoritesCount: 4, openTasksCount: 3, onOpenFavorites: noop, onOpenTasks: noop },
      }}
      pinnedBar={<PinnedBar chatId="inbox" messages={PINNED} onJump={noop} onUnpin={noop} />}
    />
  ),
};

/** Cross-chat Tasks smart view with filter pills and one-click completion checkboxes. */
export const УмныйСписокЗадач: Story = {
  render: () => (
    <MainWindowView
      chats={CHATS}
      selectedChatId="inbox"
      messages={MESSAGES}
      today={TODAY}
      sidebar={{
        collapsed: false,
        onToggleCollapsed: noop,
        onCreateChat: noop,
        onChatAction: noop,
        trashCount: 0,
        onOpenTrash: noop,
        smartNav: { active: "tasks", favoritesCount: 4, openTasksCount: 3, onOpenFavorites: noop, onOpenTasks: noop },
      }}
      smartView={
        <SmartViewPane
          tab="tasks"
          kind="tasks_open"
          items={SMART_TASKS}
          hasMore={false}
          loading={false}
          language="ru"
          onChangeKind={noop}
          onOpenEntry={noop}
          onToggleTaskDone={noop}
          onRemoveFavorite={noop}
          onClose={noop}
        />
      }
    />
  ),
};

/** About dialog showing an available signed update ready to download and restart. */
export const ДоступноОбновление: Story = {
  render: () => (
    <MainWindowView
      chats={CHATS}
      selectedChatId="inbox"
      messages={MESSAGES}
      today={TODAY}
      overlay={
        <AboutDialog
          title="Kinige 0.15.0"
          onClose={noop}
          updater={{
            status: "available",
            update: {
              version: "0.16.0",
              currentVersion: "0.15.0",
              body: "• Встроенное автообновление с криптографической проверкой подписи\n• Умные списки задач и избранного по всем чатам\n• Закреплённые сообщения и подлесок в лесу",
              date: "2026-12-03",
            },
            progressPct: null,
            onCheck: noop,
            onInstall: noop,
          }}
        />
      }
    />
  ),
};
