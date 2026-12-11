import { describe, expect, it } from "vitest";
import { INBOX_ID } from "../../api/KinigeApi";
import { MockApi } from "../../api/MockApi";
import { fireEvent, render, screen, waitFor, within } from "../../test/render";
import { MainWindow } from "./MainWindow";

async function mountMain(semanticSearch = false) {
  const api = new MockApi();
  const baseSettings = await api.getSettings();
  const initialSettings = { ...baseSettings, semanticSearch };
  if (semanticSearch) {
    await api.semanticSettings.setOpenrouterKey("test-openrouter-placeholder-token");
    await api.semanticSettings.setSemanticSearch(true);
    await api.semanticSettings.rebuildSemanticIndex();
  }
  const view = render(<MainWindow api={api} initialSettings={initialSettings} />);
  await waitFor(() => expect(screen.getByLabelText("Новая заметка")).toBeInTheDocument());
  return { api, ...view };
}

describe("Slice 17: rich composer, chat trash, and hybrid semantic search", () => {
  it("opens formatting toolbar, inserts Markdown, previews safely, and completes #tags", async () => {
    const { api } = await mountMain();
    await api.sendMessage(INBOX_ID, "Заметка про #архитектура и #релиз");
    const field = screen.getByLabelText("Новая заметка") as HTMLTextAreaElement;

    // Open formatting toolbar and wrap selection in bold
    fireEvent.click(screen.getByRole("button", { name: "Панель форматирования" }));
    const toolbar = screen.getByRole("toolbar", { name: "Форматирование Markdown" });
    fireEvent.change(field, { target: { value: "важно", selectionStart: 5 } });
    field.setSelectionRange(0, 5);
    fireEvent.click(within(toolbar).getByRole("button", { name: /Жирный/ }));
    expect(field.value).toBe("**важно**");

    // Toggle inline Markdown preview and verify sanitized HTML output (no script execution)
    fireEvent.change(field, { target: { value: "**жирный** <script>alert(1)</script>", selectionStart: 36 } });
    fireEvent.click(within(toolbar).getByRole("button", { name: /Предпросмотр/ }));
    const preview = screen.getByRole("region", { name: /Предпросмотр/ });
    expect(preview.querySelector("strong")?.textContent).toBe("жирный");
    expect(preview.querySelector("script")).toBeNull();

    // Return to editor and trigger #tag autocomplete
    fireEvent.click(within(toolbar).getByRole("button", { name: /Предпросмотр/ }));
    const edited = screen.getByLabelText("Новая заметка") as HTMLTextAreaElement;
    // Wait for tags from initial seeded mock entries (or send one via UI so mutations bump)
    fireEvent.change(edited, { target: { value: "Тест #новый_тег", selectionStart: 15 } });
    fireEvent.keyDown(edited, { key: "Enter" });
    await waitFor(() => expect(edited.value).toBe(""));

    fireEvent.change(edited, { target: { value: "Идея #нов", selectionStart: 9 } });
    const listbox = await screen.findByRole("listbox", { name: "Подсказки тегов" });
    expect(within(listbox).getByRole("option", { name: /новый_тег/ })).toBeInTheDocument();
    fireEvent.keyDown(edited, { key: "Enter" });
    expect(edited.value).toBe("Идея #новый_тег ");
  });

  it("moves a non-Inbox chat to Trash with confirmation and restores it back to the sidebar", async () => {
    const { api } = await mountMain();
    await api.createChat("Черновики", "📝");
    // Reload sidebar by opening settings or selecting Trash then back — wait: trigger via UI chat creation
    fireEvent.click(screen.getByRole("button", { name: "Новый чат" }));
    const dialog = screen.getByRole("dialog");
    fireEvent.change(within(dialog).getByLabelText("Название"), { target: { value: "Временный" } });
    fireEvent.click(within(dialog).getByRole("button", { name: "Создать" }));

    const chatBtn = await screen.findByRole("button", { name: /^Временный/ });
    fireEvent.contextMenu(chatBtn);
    fireEvent.click(within(screen.getByRole("menu")).getByRole("menuitem", { name: "Удалить в корзину" }));

    const confirm = screen.getByRole("dialog");
    expect(within(confirm).getByText(/Удалить чат «Временный» в корзину/)).toBeInTheDocument();
    fireEvent.click(within(confirm).getByRole("button", { name: "В корзину" }));

    await waitFor(() => expect(screen.queryByRole("button", { name: /^Временный/ })).toBeNull());

    // Open Trash and verify the deleted chat is listed under "Удалённые чаты"
    fireEvent.click(screen.getByRole("button", { name: /^Корзина/ }));
    expect(await screen.findByText("Удалённые чаты")).toBeInTheDocument();
    expect(screen.getByText("Временный")).toBeInTheDocument();

    // Restore chat and confirm it returns to sidebar
    fireEvent.click(screen.getByRole("button", { name: "Восстановить чат Временный" }));
    await waitFor(() => expect(screen.getByRole("button", { name: /^Временный/ })).toBeInTheDocument());
  });

  it("shows Exact/By Meaning mode switch and semantic badge when semanticSearch is enabled", async () => {
    const { api } = await mountMain(true);
    const created = await api.sendMessage(INBOX_ID, "Хранение секретов только в системной связке ключей");
    await api.semanticSettings.rebuildSemanticIndex();
    api.feedExtras.slice17.semanticAliases.set("безопасность", [created.id]);

    const searchInput = screen.getByRole("combobox", { name: "Поиск" });
    fireEvent.change(searchInput, { target: { value: "безопасность" } });

    await waitFor(() => expect(screen.getByRole("radio", { name: "По смыслу" })).toBeChecked());
    expect(screen.getByRole("radio", { name: "Точный" })).not.toBeChecked();
    expect(await screen.findByText("Хранение секретов только в системной связке ключей")).toBeInTheDocument();
    expect(screen.getAllByText("По смыслу").length).toBeGreaterThanOrEqual(2);
  });
});
