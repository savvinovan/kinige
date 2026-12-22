import { describe, expect, it } from "vitest";
import { INBOX_ID } from "../../api/KinigeApi";
import { MockApi } from "../../api/MockApi";
import { fireEvent, render, screen, waitFor, within } from "../../test/render";
import { MainWindow } from "./MainWindow";

async function mountMain() {
  const api = new MockApi();
  const initialSettings = await api.getSettings();
  const view = render(<MainWindow api={api} initialSettings={initialSettings} />);
  await waitFor(() => expect(screen.getByLabelText("Новая заметка")).toBeInTheDocument());
  return { api, ...view };
}

describe("Slice 18: Command Palette, note templates, and journal statistics", () => {
  it("opens Command Palette via ⌘⇧K from composer, filters items, and switches to Stats", async () => {
    const { api } = await mountMain();
    await api.sendMessage(INBOX_ID, "Первая запись для статистики #фокус");
    const field = screen.getByLabelText("Новая заметка") as HTMLTextAreaElement;
    field.focus();

    // Plain ⌘K inside composer keeps Markdown link insertion (does NOT open Command Palette)
    fireEvent.keyDown(field, { key: "k", code: "KeyK", metaKey: true });
    expect(screen.queryByRole("dialog", { name: "Палитра команд" })).toBeNull();
    expect(field.value).toBe("[](url)");

    // ⌘⇧K opens Command Palette even while composer is focused
    fireEvent.keyDown(field, { key: "K", code: "KeyK", metaKey: true, shiftKey: true });
    const palette = await screen.findByRole("dialog", { name: "Палитра команд" });
    const input = within(palette).getByRole("combobox");

    fireEvent.change(input, { target: { value: "Статистика" } });
    fireEvent.keyDown(input, { key: "Enter" });

    // StatsPane renders with KPI cards and clickable top tags
    const statsRegion = await screen.findByRole("region", { name: "Статистика журнала" });
    expect(within(statsRegion).getByText("Текущая серия")).toBeInTheDocument();
    expect(within(statsRegion).getByRole("button", { name: /#фокус/ })).toBeInTheDocument();

    // Clicking a tag chip closes stats and filters search by #tag
    fireEvent.click(within(statsRegion).getByRole("button", { name: /#фокус/ }));
    await waitFor(() => expect(screen.queryByRole("region", { name: "Статистика журнала" })).toBeNull());
  });

  it("inserts a /template with dynamic date expansion and supports creating a custom template", async () => {
    await mountMain();
    const field = screen.getByLabelText("Новая заметка") as HTMLTextAreaElement;

    // Typing /утр shows starter template popover
    fireEvent.change(field, { target: { value: "/утр", selectionStart: 4 } });
    const listbox = await screen.findByRole("listbox", { name: "Подсказки шаблонов" });
    expect(within(listbox).getByRole("option", { name: /Утренние страницы/ })).toBeInTheDocument();

    // Pressing Enter expands template with today's YYYY-MM-DD date
    fireEvent.keyDown(field, { key: "Enter" });
    expect(field.value).toMatch(/^## Утро — \d{4}-\d{2}-\d{2}/);

    // Open Templates dialog via formatting toolbar and create a custom template
    fireEvent.click(screen.getByRole("button", { name: "Панель форматирования" }));
    fireEvent.click(screen.getByRole("button", { name: /Шаблоны заметок/ }));
    const dialog = await screen.findByRole("dialog", { name: "Шаблоны заметок" });
    fireEvent.click(within(dialog).getByRole("button", { name: "Новый шаблон" }));
    fireEvent.change(within(dialog).getByLabelText("Название"), { target: { value: "Ретро недели" } });
    fireEvent.change(within(dialog).getByLabelText("Команда после /"), { target: { value: "ретро" } });
    fireEvent.change(within(dialog).getByLabelText("Текст шаблона (Markdown)"), { target: { value: "## Ретро {{date}}" } });
    fireEvent.click(within(dialog).getByRole("button", { name: "Сохранить шаблон" }));

    expect(await within(dialog).findByText("Ретро недели")).toBeInTheDocument();
    fireEvent.click(within(dialog).getByRole("button", { name: "Закрыть" }));

    // New template immediately appears in / autocomplete
    fireEvent.change(field, { target: { value: "/рет", selectionStart: 4 } });
    const updatedList = await screen.findByRole("listbox", { name: "Подсказки шаблонов" });
    expect(within(updatedList).getByRole("option", { name: /Ретро недели/ })).toBeInTheDocument();
  });

  it("keeps StatsPane open when switching from Tasks, traps Tab in CommandPalette, clears Search on jump, and ignores ⌘K over open modals", async () => {
    await mountMain();

    // Switching from Tasks -> Stats must keep StatsPane open (regression for Blocker 2)
    fireEvent.click(screen.getByRole("button", { name: /^Задачи/ }));
    fireEvent.click(screen.getByRole("button", { name: "Статистика" }));
    expect(await screen.findByRole("region", { name: "Статистика журнала" })).toBeInTheDocument();

    // Open Search, then jump to Stats via CommandPalette -> Search must clear so StatsPane is visible
    const searchInput = screen.getByRole("combobox", { name: "Поиск" });
    fireEvent.change(searchInput, { target: { value: "заметка" } });
    fireEvent.keyDown(window, { key: "k", code: "KeyK", metaKey: true });
    const palette = await screen.findByRole("dialog", { name: "Палитра команд" });
    const paletteInput = within(palette).getByRole("combobox");
    // Tab stays trapped on the palette input and Escape still closes the palette
    fireEvent.keyDown(paletteInput, { key: "Tab" });
    expect(document.activeElement).toBe(paletteInput);
    fireEvent.change(paletteInput, { target: { value: "Статистика" } });
    fireEvent.keyDown(paletteInput, { key: "Enter" });
    expect(await screen.findByRole("region", { name: "Статистика журнала" })).toBeInTheDocument();

    // While a Modal (TemplatesDialog) is open, ⌘⇧K must NOT open CommandPalette on top of it
    fireEvent.keyDown(window, { key: "K", code: "KeyK", metaKey: true, shiftKey: true });
    const p2 = await screen.findByRole("dialog", { name: "Палитра команд" });
    const p2Input = within(p2).getByRole("combobox");
    fireEvent.change(p2Input, { target: { value: "шаблонами" } });
    fireEvent.keyDown(p2Input, { key: "Enter" });
    expect(await screen.findByRole("dialog", { name: "Шаблоны заметок" })).toBeInTheDocument();

    fireEvent.keyDown(window, { key: "K", code: "KeyK", metaKey: true, shiftKey: true });
    expect(screen.queryByRole("dialog", { name: "Палитра команд" })).toBeNull();
  });
});
