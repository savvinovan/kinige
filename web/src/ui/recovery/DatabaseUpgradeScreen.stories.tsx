import type { Meta, StoryObj } from "@storybook/react-vite";
import { DatabaseUpgradeScreen } from "./DatabaseUpgradeScreen";

const meta = {
  title: "Экраны/Обновление базы журнала",
  component: DatabaseUpgradeScreen,
  parameters: { layout: "fullscreen" },
  args: { busy: false, onConfirm: () => undefined },
} satisfies Meta<typeof DatabaseUpgradeScreen>;

export default meta;
type Story = StoryObj<typeof meta>;

export const Обычное: Story = {};

export const АнглийскийКрупный: Story = { globals: { language: "en", textScale: "large" } };

export const Обновляется: Story = { args: { busy: true } };
