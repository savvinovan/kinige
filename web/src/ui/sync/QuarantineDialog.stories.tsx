import type { Meta, StoryObj } from "@storybook/react-vite";
import { MockApi } from "../../api/MockApi";
import { QuarantineDialog } from "./QuarantineDialog";

const api = new MockApi();
api.syncListQuarantine = () => Promise.resolve([
  { cursor: { id: "placeholder-chat", createdAt: 2 }, entity: "chat", label: "Книги", reason: "stale", canRestore: true },
  { cursor: { id: "placeholder-attachment", createdAt: 1 }, entity: "attachment", label: null, reason: "malformed", canRestore: false },
]);

const meta = {
  title: "Экраны/Найденные старые записи",
  component: QuarantineDialog,
  args: { api, onClose: () => undefined },
} satisfies Meta<typeof QuarantineDialog>;

export default meta;
type Story = StoryObj<typeof meta>;

export const НайденныеЗаписи: Story = {};
export const КрупныйТекст: Story = { globals: { language: "ru", textScale: "large" } };
