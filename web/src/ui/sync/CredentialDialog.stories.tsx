import type { Meta, StoryObj } from "@storybook/react-vite";
import { MockApi } from "../../api/MockApi";
import { CredentialDialog } from "./CredentialDialog";

const meta = {
  title: "Экраны/Учётные данные синхронизации",
  component: CredentialDialog,
  args: {
    api: new MockApi(),
    mode: "register",
    view: { status: "local", server: null, login: null, fileCredentials: false },
    options: { minPasswordChars: 8, pending: null },
    onOptions: () => undefined,
    onFinished: () => undefined,
    onClose: () => undefined,
  },
} satisfies Meta<typeof CredentialDialog>;

export default meta;
type Story = StoryObj<typeof meta>;

export const Registration: Story = {};

export const RecoveryWithLargeText: Story = {
  args: { mode: "recover" },
  globals: { language: "en", textScale: "large" },
};

export const ChangePassword: Story = { args: { mode: "change" } };
