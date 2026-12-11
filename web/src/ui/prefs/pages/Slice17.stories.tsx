import type { Meta, StoryObj } from "@storybook/react-vite";
import { MOCK_AGENT_SOCKET } from "../../../api/MockApi";
import type { AgentAccess } from "../../../api/generated/AgentAccess";
import type { ChatColor } from "../../../api/generated/ChatColor";
import type { SearchHit } from "../../../api/generated/SearchHit";
import type { TagSummary } from "../../../api/generated/TagSummary";
import type { TrashedChat } from "../../../api/generated/TrashedChat";
import { DEFAULT_SETTINGS, mockMessage } from "../../../api/mockData";
import type { FeedMessage } from "../../feed/buildFeed";
import { MainWindowView } from "../../screens/MainWindowView";
import { NO_FILTERS, SearchResults } from "../../search/SearchResults";
import type { SidebarChat } from "../../sidebar/Sidebar";
import { SettingsWindowView } from "../SettingsWindowView";
import { NO_SEMANTIC_CONTROLS, type SemanticControls } from "./SemanticPage";

const meta: Meta = {
  title: "Экраны/Умный поиск, редактор и корзина чатов",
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
    bodyMd: "Подготовить заметки к релизу `v0.17.0`:\n- [x] Умный поиск по смыслу\n- [ ] Панель форматирования и автодополнение #релиз",
    createdAt: AT(9, 10),
    journalDate: TODAY,
    createdTz: "UTC",
    tags: ["релиз"],
  },
  {
    id: "m2",
    chatId: "inbox",
    bodyMd: "Ключ OpenRouter хранится только в системной связке ключей, а исключённые чаты не индексируются #безопасность",
    createdAt: AT(9, 24),
    journalDate: TODAY,
    createdTz: "UTC",
    tags: ["безопасность"],
  },
];

const TAG_SUGGESTIONS: TagSummary[] = [
  { tag: "релиз", count: 24 },
  { tag: "архитектура", count: 16 },
  { tag: "безопасность", count: 12 },
  { tag: "идеи", count: 9 },
];

const SEMANTIC_STATUS: SemanticControls = {
  ...NO_SEMANTIC_CONTROLS,
  status: {
    enabled: true,
    model: "text_embedding3_small",
    hasKey: true,
    indexedCount: 342,
    totalEligible: 356,
    usingFileFallback: false,
  },
  lastReport: { indexed: 18, skipped: 324, removed: 2, totalIndexed: 342 },
};

const trashed = (
  id: string,
  title: string,
  icon: string | null,
  tint: ChatColor,
  messageCount: number,
  deletedAt: number,
  daysLeft: number,
): TrashedChat => ({ id, title, icon, color: tint, messageCount, deletedAt, daysLeft });

const TRASHED_CHATS: TrashedChat[] = [
  trashed("old-sprint", "Старый спринт", "🗂️", "violet", 19, AT(8, 0), 28),
  trashed("temp-notes", "Черновики поездки", "✈️", "teal", 7, AT(7, 0), 14),
];

const SEMANTIC_HITS: SearchHit[] = [
  {
    message: mockMessage({
      id: "h1",
      chatId: "work",
      bodyMd: "Проверить шифрование локального хранилища и ротацию ключей перед релизом",
      createdAt: AT(10, 5),
      journalDate: TODAY,
      tags: ["безопасность"],
    }),
    chatTitle: "Работа",
    chatIcon: "💼",
    chatColor: "blue",
    chatIsInbox: false,
    snippet: "Проверить шифрование локального хранилища и ротацию ключей перед релизом",
    terms: ["шифрование"],
  },
  {
    message: mockMessage({
      id: "h2",
      chatId: "ideas",
      bodyMd: "Хранить API-секреты исключительно в macOS Keychain, не записывая их в SQLite",
      createdAt: AT(8, 40),
      journalDate: "2026-10-19",
      tags: ["архитектура"],
    }),
    chatTitle: "Идеи",
    chatIcon: "💡",
    chatColor: "orange",
    chatIsInbox: false,
    snippet: "Хранить API-секреты исключительно в macOS Keychain, не записывая их в SQLite",
    terms: [],
  },
];

const EMPTY_ACCESS: AgentAccess = { enabled: false, mode: "read", chats: [], socket: MOCK_AGENT_SOCKET };
const NOOP = () => undefined;

export const УмныйПоискНастройки: Story = {
  render: () => (
    <SettingsWindowView
      route="semantic"
      onNavigate={NOOP}
      settings={{ ...DEFAULT_SETTINGS, semanticSearch: true }}
      access={EMPTY_ACCESS}
      log={{ rows: [], hasMore: false, expandedId: null, entries: {}, gone: new Set() }}
      language="ru"
      warning={false}
      semantic={SEMANTIC_STATUS}
      onTextSizeChange={NOOP}
      onThemeChange={NOOP}
      onFontChange={NOOP}
      onChooseFolder={NOOP}
      onShortcutChange={NOOP}
      onShortcutReset={NOOP}
      onShortcutRecording={NOOP}
      onEnabledChange={NOOP}
      onConfirmEnable={NOOP}
      onCancelEnable={NOOP}
      onModeChange={NOOP}
      onChatToggle={NOOP}
      onToggleRow={NOOP}
      onOpenEntry={NOOP}
      onMoreLog={NOOP}
    />
  ),
};

export const УмныйПоискВыдача: Story = {
  render: () => (
    <MainWindowView
      chats={CHATS}
      selectedChatId="inbox"
      messages={MESSAGES}
      today={TODAY}
      showSearch={false}
      search={{ value: "защита секретов", onChange: NOOP, onKeyDown: NOOP }}
      searchResults={
        <SearchResults
          listId="story-semantic"
          query="защита секретов"
          chats={[]}
          hits={SEMANTIC_HITS}
          hasMore={false}
          loading={false}
          searched
          today={TODAY}
          language="ru"
          filters={NO_FILTERS}
          onFiltersChange={NOOP}
          canScopeChat
          onPickDate={NOOP}
          activeIndex={1}
          onActiveChange={NOOP}
          onOpenChat={NOOP}
          onOpenHit={NOOP}
          onLoadMore={NOOP}
          semanticEnabled
          semanticMode
          onSemanticModeChange={NOOP}
          semanticIds={new Set(["h2"])}
        />
      }
    />
  ),
};

export const КомпозерФорматирование: Story = {
  render: () => (
    <MainWindowView
      interactive
      chats={CHATS}
      selectedChatId="inbox"
      messages={MESSAGES}
      today={TODAY}
      draft="План на неделю: **главное** — выкатить `v0.17.0` #рел"
      composerRich={{ enabled: true, defaultFormatOpen: true, tagSuggestions: TAG_SUGGESTIONS }}
    />
  ),
};

export const КорзинаЧатов: Story = {
  render: () => (
    <MainWindowView
      chats={CHATS}
      selectedChatId={null}
      messages={[]}
      today={TODAY}
      sidebar={{
        collapsed: false,
        onToggleCollapsed: NOOP,
        onCreateChat: NOOP,
        onChatAction: NOOP,
        trashCount: 26,
        onOpenTrash: NOOP,
      }}
      trash={{
        items: [],
        trashedChats: TRASHED_CHATS,
        today: TODAY,
        onRestore: NOOP,
        onPurge: NOOP,
        onRestoreChat: NOOP,
        onPurgeChat: NOOP,
      }}
    />
  ),
};
