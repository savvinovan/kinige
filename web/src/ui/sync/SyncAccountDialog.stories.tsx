import type { Meta, StoryObj } from "@storybook/react-vite";
import { MockApi } from "../../api/MockApi";
import { SyncAccountDialog } from "./SyncAccountDialog";

const meta = {
  title: "Экраны/Аккаунт и синхронизация",
  component: SyncAccountDialog,
  args: {
    api: new MockApi(),
    view: { status: "local", server: null, login: null, fileCredentials: false },
    onStatus: () => undefined,
    onClose: () => undefined,
  },
} satisfies Meta<typeof SyncAccountDialog>;

export default meta;
type Story = StoryObj<typeof meta>;

export const Вход: Story = {};

export const БезСоединения: Story = {
  args: { view: { status: "offline", server: "https://example.test", login: "fixture", fileCredentials: true } },
};

export const АнглийскийКрупный: Story = {
  globals: { language: "en", textScale: "large" },
};

export const НужныВерныеЧасы: Story = {
  args: { view: { status: "clockSkew", server: "https://example.test", login: "fixture", fileCredentials: false } },
};
