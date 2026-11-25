import type { Meta, StoryObj } from "@storybook/react-vite";
import { MockApi } from "../../api/MockApi";
import { RecoveryWordsDialog } from "./RecoveryWordsDialog";

const saved = new MockApi();
saved.syncReissueStatus = () => Promise.resolve("saved");

const meta = {
  title: "Экраны/Слова восстановления",
  component: RecoveryWordsDialog,
  args: { api: saved, onClose: () => undefined },
} satisfies Meta<typeof RecoveryWordsDialog>;

export default meta;
type Story = StoryObj<typeof meta>;

export const ПодтверждениеPDF: Story = {};

export const АнглийскийКрупный: Story = {
  globals: { language: "en", textScale: "large" },
};
