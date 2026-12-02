import type { Meta, StoryObj } from "@storybook/react-vite";
import { useState } from "react";
import { INBOX_ID } from "../../api/KinigeApi";
import { mockMessage } from "../../api/mockData";
import type { MessageRevisionView } from "../../api/generated/MessageRevisionView";
import { RevisionHistoryModal } from "../history/RevisionHistoryModal";
import type { MoveTarget } from "../message/moveTargets";
import { MainWindowView } from "../screens/MainWindowView";
import type { SidebarChat } from "../sidebar/Sidebar";
import { SelectionBar } from "./SelectionBar";

const CHATS: SidebarChat[] = [
  { id: INBOX_ID, name: "", emoji: "📥", isInbox: true, count: 5, tint: "grey" },
  { id: "work", name: "Работа", emoji: "💼", count: 14, pinned: true, tint: "blue" },
  { id: "ideas", name: "Идеи", emoji: "💡", count: 8, tint: "orange" },
];

const MOVE_TARGETS: MoveTarget[] = [
  { id: INBOX_ID, name: "Входящие", emoji: "📥", tint: "grey", group: "chats", current: true },
  { id: "work", name: "Работа", emoji: "💼", tint: "blue", group: "pinned", current: false },
  { id: "ideas", name: "Идеи", emoji: "💡", tint: "orange", group: "chats", current: false },
];

const MESSAGES = [
  mockMessage({
    id: "m1",
    bodyMd: "Утренние мысли про структуру нового релиза и быстрый разбор входящих.",
    journalDate: "2026-10-21",
    createdAt: Date.UTC(2026, 9, 21, 9, 10),
  }),
  mockMessage({
    id: "m2",
    bodyMd: "Добавить мультивыбор сообщений в стиле Telegram: удалить пачкой, перенести в чат или скопировать.",
    journalDate: "2026-10-21",
    createdAt: Date.UTC(2026, 9, 21, 9, 12),
  }),
  mockMessage({
    id: "m3",
    bodyMd: "Ответ на любую запись в ленте + история правок с возможностью отката.",
    journalDate: "2026-10-21",
    createdAt: Date.UTC(2026, 9, 21, 9, 14),
    hasRevisions: true,
  }),
  mockMessage({
    id: "m4",
    bodyMd: "И переход к нужной дате по клику на плашку дня + случайная запись по ⌘R.",
    journalDate: "2026-10-21",
    createdAt: Date.UTC(2026, 9, 21, 9, 18),
  }),
];

const REVISIONS: MessageRevisionView[] = [
  {
    id: "rev-2",
    savedAt: Date.UTC(2026, 9, 21, 9, 13),
    reason: "edit",
    bodyMd: "Ответ на любую запись в ленте + просмотр истории правок.",
  },
  {
    id: "rev-1",
    savedAt: Date.UTC(2026, 9, 21, 9, 11),
    reason: "edit",
    bodyMd: "Черновик заметки про историю правок.",
  },
];

function MultiSelectDemo() {
  const [selected, setSelected] = useState<ReadonlySet<string>>(() => new Set(["m2", "m3", "m4"]));
  const toggle = (id: string) => {
    setSelected((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  };
  return (
    <MainWindowView
      chats={CHATS}
      selectedChatId={INBOX_ID}
      messages={MESSAGES}
      today="2026-10-21"
      moveTargets={MOVE_TARGETS}
      feedSelection={{ active: selected.size > 0, selectedIds: selected, onToggle: toggle }}
      selectionBar={
        selected.size > 0 ? (
          <SelectionBar
            count={selected.size}
            moveTargets={MOVE_TARGETS}
            canCopy
            onMoveTo={() => undefined}
            onCopy={() => undefined}
            onDelete={() => undefined}
            onCancel={() => setSelected(new Set())}
          />
        ) : undefined
      }
      onFeedDayClick={() => undefined}
    />
  );
}

function RevisionHistoryDemo() {
  return (
    <MainWindowView
      chats={CHATS}
      selectedChatId={INBOX_ID}
      messages={MESSAGES}
      today="2026-10-21"
      moveTargets={MOVE_TARGETS}
      overlay={
        <RevisionHistoryModal
          currentBody={MESSAGES[2]!.bodyMd}
          revisions={REVISIONS}
          language="ru"
          onRestore={() => undefined}
          onClose={() => undefined}
        />
      }
    />
  );
}

const meta = {
  title: "Экраны/Лента: расширенные действия",
  component: MultiSelectDemo,
  parameters: { layout: "fullscreen" },
} satisfies Meta<typeof MultiSelectDemo>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Telegram-style multi-select mode with circular checkboxes and bottom SelectionBar. */
export const Мультивыбор: Story = {};

/** Version History modal over the feed showing current version and past edits. */
export const ИсторияПравок: Story = {
  render: () => <RevisionHistoryDemo />,
};
