import type { Meta, StoryObj } from "@storybook/react-vite";
import type { ChatColor } from "../../api/generated/ChatColor";
import type { JournalStats } from "../../api/generated/JournalStats";
import type { NoteTemplate } from "../../api/generated/NoteTemplate";
import type { StatsChatCount } from "../../api/generated/StatsChatCount";
import type { FeedMessage } from "../feed/buildFeed";
import { CommandPalette, type PaletteItem } from "../palette/CommandPalette";
import { MainWindowView } from "../screens/MainWindowView";
import type { SidebarChat } from "../sidebar/Sidebar";
import { TemplatesDialog } from "../templates/TemplatesDialog";
import { StatsPane } from "./StatsPane";

const meta: Meta = {
  title: "Экраны/Палитра команд, шаблоны и статистика",
  parameters: { layout: "fullscreen" },
};

export default meta;
type Story = StoryObj;

const NOOP = () => undefined;
const TODAY = "2026-10-21";
const AT = (hour: number, minute: number) => Date.UTC(2026, 9, 21, hour, minute);

const CHATS: SidebarChat[] = [
  { id: "work", name: "Работа", emoji: "💼", tint: "blue", pinned: true, count: 42 },
  { id: "inbox", name: "Входящие", emoji: "", tint: "grey", isInbox: true, count: 18 },
  { id: "ideas", name: "Идеи", emoji: "💡", tint: "orange", count: 27 },
  { id: "reading", name: "Книги", emoji: "📚", tint: "teal", count: 11 },
];

const MESSAGES: FeedMessage[] = [
  {
    id: "m1",
    chatId: "inbox",
    bodyMd: "## Утро — 2026-10-21\nГлавный фокус дня:\n- [x] Собрать статистику журнала\n- [ ] Проверить палитру команд #релиз",
    createdAt: AT(9, 15),
    journalDate: TODAY,
    createdTz: "UTC",
    tags: ["релиз"],
  },
];

const TEMPLATES: NoteTemplate[] = [
  {
    id: "builtin-morning",
    slug: "утро",
    title: "Утренние страницы",
    body: "## Утро — {{date}} ({{weekday}})\n\nГлавный фокус дня:\n- [ ] \n\nНастрой и мысли:\n",
  },
  {
    id: "builtin-review",
    slug: "итоги",
    title: "Итоги дня",
    body: "## Итоги {{date}}\n\n**Что получилось:**\n- \n\n**Что можно улучшить:**\n- ",
  },
  {
    id: "builtin-meeting",
    slug: "встреча",
    title: "Заметки со встречи",
    body: "## Встреча ({{date}} {{time}})\n\n**Участники:** \n**Решения:**\n- [ ] ",
  },
  {
    id: "builtin-idea",
    slug: "идея",
    title: "Идея",
    body: "## Идея #идея\n\n**Суть:** \n**Первый шаг:**\n- [ ] ",
  },
];

const PALETTE_ITEMS: PaletteItem[] = [
  { id: "view:tasks", section: "views", label: "Задачи", icon: "task", onSelect: NOOP },
  { id: "view:favorites", section: "views", label: "Избранное", icon: "favorite", onSelect: NOOP },
  { id: "view:tags", section: "views", label: "Теги", icon: "hash", onSelect: NOOP },
  { id: "view:stats", section: "views", label: "Статистика журнала", icon: "barChart", onSelect: NOOP },
  { id: "chat:work", section: "chats", label: "Работа", emoji: "💼", onSelect: NOOP },
  { id: "chat:inbox", section: "chats", label: "Входящие", icon: "chevronRight", onSelect: NOOP },
  { id: "chat:ideas", section: "chats", label: "Идеи", emoji: "💡", onSelect: NOOP },
  { id: "act:new-chat", section: "actions", label: "Новый чат", icon: "plus", onSelect: NOOP },
  { id: "act:templates", section: "actions", label: "Управление шаблонами…", icon: "template", onSelect: NOOP },
  { id: "act:settings", section: "actions", label: "Открыть настройки", icon: "settings", onSelect: NOOP },
];

const chatStat = (
  chatId: string,
  title: string,
  icon: string | null,
  tint: ChatColor,
  isInbox: boolean,
  entries: number,
): StatsChatCount => ({ chatId, title, icon, color: tint, isInbox, entries });

const SAMPLE_COUNTS = [1, 2, 0, 3, 2, 1, 0, 4, 2, 3, 1, 0, 2, 5, 3, 2, 1, 4, 3, 2, 0, 1, 3, 4, 2, 5, 3, 4, 2, 3];

const SAMPLE_STATS: JournalStats = {
  today: TODAY,
  totalEntries: 98,
  totalWords: 14820,
  activeDays: 47,
  currentStreak: 9,
  longestStreak: 16,
  entriesLast7Days: 22,
  entriesLast30Days: 68,
  openTasks: 7,
  completedTasks: 24,
  last30Days: SAMPLE_COUNTS.map((entries, idx) => {
    const dt = new Date(Date.UTC(2026, 9, 21 - (29 - idx)));
    const date = dt.toISOString().slice(0, 10);
    return { date, entries, words: entries * 145 };
  }),
  byWeekday: [16, 18, 15, 19, 14, 7, 9],
  byHour: [0, 0, 0, 0, 0, 0, 1, 3, 8, 14, 11, 7, 5, 4, 6, 8, 9, 6, 5, 4, 3, 2, 2, 0],
  topChats: [
    chatStat("work", "Работа", "💼", "blue", false, 42),
    chatStat("ideas", "Идеи", "💡", "orange", false, 27),
    chatStat("inbox", "Входящие", null, "grey", true, 18),
    chatStat("reading", "Книги", "📚", "teal", false, 11),
  ],
  topTags: [
    { tag: "релиз", count: 24 },
    { tag: "фокус", count: 19 },
    { tag: "идея", count: 14 },
    { tag: "архитектура", count: 11 },
    { tag: "книги", count: 8 },
  ],
};

export const ПалитраКоманд: Story = {
  render: () => (
    <MainWindowView
      chats={CHATS}
      selectedChatId="inbox"
      messages={MESSAGES}
      today={TODAY}
      overlay={<CommandPalette items={PALETTE_ITEMS} onClose={NOOP} />}
    />
  ),
};

export const ШаблоныЗаметок: Story = {
  render: () => (
    <MainWindowView
      chats={CHATS}
      selectedChatId="inbox"
      messages={MESSAGES}
      today={TODAY}
      overlay={
        <TemplatesDialog
          templates={TEMPLATES}
          onSave={async (tpl) => tpl}
          onDelete={async () => undefined}
          onClose={NOOP}
        />
      }
    />
  ),
};

export const СтатистикаЖурнала: Story = {
  render: () => (
    <MainWindowView
      chats={CHATS}
      selectedChatId="inbox"
      messages={MESSAGES}
      today={TODAY}
      sidebar={{
        collapsed: false,
        onToggleCollapsed: NOOP,
        onCreateChat: NOOP,
        onChatAction: NOOP,
        trashCount: 2,
        onOpenTrash: NOOP,
        smartNav: {
          active: "stats",
          favoritesCount: 5,
          openTasksCount: 7,
          tagsCount: 12,
          onOpenFavorites: NOOP,
          onOpenTasks: NOOP,
          onOpenTags: NOOP,
          onOpenStats: NOOP,
        },
      }}
      smartView={
        <StatsPane
          stats={SAMPLE_STATS}
          loading={false}
          onOpenChat={NOOP}
          onSelectTag={NOOP}
          onClose={NOOP}
        />
      }
    />
  ),
};
