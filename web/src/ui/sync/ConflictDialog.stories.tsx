import type { Meta, StoryObj } from "@storybook/react-vite";
import { MockApi } from "../../api/MockApi";
import { ConflictDialog } from "./ConflictDialog";

const api = new MockApi();
api.syncListConflicts = () => Promise.resolve({
  versions: [{ kind: "text", id: "sample", markdown: "Запись о книгах для поездки." }],
  next: null,
});

const meta = {
  title: "Экраны/Другие версии",
  component: ConflictDialog,
  args: { api, id: "sample-entry", onClose: () => undefined },
} satisfies Meta<typeof ConflictDialog>;

export default meta;
type Story = StoryObj<typeof meta>;

export const СохранённаяВерсия: Story = {};
export const КрупныйТекст: Story = { globals: { textScale: "large" } };
