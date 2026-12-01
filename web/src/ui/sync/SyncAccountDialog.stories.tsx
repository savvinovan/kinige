import type { Meta, StoryObj } from "@storybook/react-vite";
import { MockApi } from "../../api/MockApi";
import { SyncPage } from "../prefs/pages/SyncPage";
import "../prefs/prefs.css";

const meta = {
  title: "Экраны/Аккаунт и синхронизация",
  component: SyncPage,
  decorators: [
    (Story) => (
      <div className="prefs__column">
        <Story />
      </div>
    ),
  ],
  args: {
    api: new MockApi(),
    view: { status: "local", server: null, login: null, fileCredentials: false },
    onStatus: () => undefined,
  },
} satisfies Meta<typeof SyncPage>;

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
