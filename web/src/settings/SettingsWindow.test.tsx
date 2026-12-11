import { afterEach, describe, expect, it, vi } from "vitest";
import { act, fireEvent, screen, waitFor, within } from "../test/render";
import { openWindow } from "../test/prefsWindow";

afterEach(() => {
  vi.useRealTimers();
  document.documentElement.removeAttribute("data-text-scale");
});

const tree = () => screen.getByRole("navigation", { name: "Разделы настроек" });
const current = () => within(tree()).getByRole("button", { current: "page" });

describe("Окно «Настройки»: дерево разделов", () => {
  it("слева дерево со всеми разделами и вложенными пунктами; выбранный пункт отмечен aria-current", async () => {
    await openWindow();
    const names = within(tree())
      .getAllByRole("button")
      .map((button) => button.textContent);
    // Groups are collapsed by default: nested items are not visible until "Доступ ИИ-агентов" (AI agent access) is open or the chevron is pressed.
    expect(names).toEqual(["Оформление", "Сочетания клавиш", "Копии", "Аккаунт и синхронизация", "Стикеры", "Умный поиск", "Доступ ИИ-агентов"]);
    fireEvent.click(within(tree()).getByRole("button", { name: "Доступ ИИ-агентов" }));
    expect(
      within(tree())
        .getAllByRole("button")
        .map((button) => button.textContent),
    ).toEqual(["Оформление", "Сочетания клавиш", "Копии", "Аккаунт и синхронизация", "Стикеры", "Умный поиск", "Доступ ИИ-агентов", "Видимые чаты", "Журнал обращений"]);
    fireEvent.click(within(tree()).getByRole("button", { name: "Оформление" }));
    expect(current()).toHaveTextContent("Оформление");
    expect(within(tree()).getAllByRole("button", { current: "page" })).toHaveLength(1);
    // The content on the right is the page of the selected section.
    expect(screen.getByRole("region", { name: "Оформление" })).toBeInTheDocument();

    fireEvent.click(within(tree()).getByRole("button", { name: "Сочетания клавиш" }));
    expect(current()).toHaveTextContent("Сочетания клавиш");
    expect(screen.getByRole("region", { name: "Сочетания клавиш" })).toBeInTheDocument();
    expect(screen.queryByRole("region", { name: "Оформление" })).toBeNull();
  });

  it("в обходе Tab один пункт — выбранный; ↑ и ↓ переносят фокус, Home и End — к краям", async () => {
    await openWindow();
    const buttons = within(tree()).getAllByRole("button");
    expect(buttons.filter((button) => button.tabIndex === 0)).toEqual([current()]);
    current().focus();
    fireEvent.keyDown(current(), { key: "ArrowDown" });
    expect(buttons[1]).toHaveFocus();
    fireEvent.keyDown(buttons[1]!, { key: "ArrowDown" });
    expect(buttons[2]).toHaveFocus();
    fireEvent.keyDown(buttons[2]!, { key: "ArrowUp" });
    expect(buttons[1]).toHaveFocus();
    fireEvent.keyDown(buttons[1]!, { key: "End" });
    expect(buttons[buttons.length - 1]).toHaveFocus();
    fireEvent.keyDown(buttons[buttons.length - 1]!, { key: "ArrowDown" });
    expect(buttons[buttons.length - 1]).toHaveFocus();
    fireEvent.keyDown(buttons[buttons.length - 1]!, { key: "Home" });
    expect(buttons[0]).toHaveFocus();
    // Enter on an item is an ordinary button press: the page opens, the selected item changes.
    buttons[buttons.length - 1]!.focus();
    fireEvent.click(buttons[buttons.length - 1]!);
    expect(current()).toHaveTextContent("Доступ ИИ-агентов");
  });

  it("подэкран открывается строкой «Настроить ›», в дереве подсвечен вложенный пункт, заголовок со стрелкой назад", async () => {
    await openWindow();
    fireEvent.click(within(tree()).getByRole("button", { name: "Доступ ИИ-агентов" }));
    fireEvent.click(await screen.findByRole("button", { name: /Видимые чаты.*Настроить/ }));
    expect(current()).toHaveTextContent("Видимые чаты");
    const page = screen.getByRole("region", { name: "Видимые чаты" });
    expect(within(page).getByRole("heading", { level: 2, name: "Видимые чаты" })).toBeInTheDocument();
    expect(within(page).getByText("Доступ ИИ-агентов")).toBeInTheDocument();
    fireEvent.click(within(page).getByRole("button", { name: "Назад: Доступ ИИ-агентов" }));
    expect(current()).toHaveTextContent("Доступ ИИ-агентов");
    expect(screen.getByRole("region", { name: "Доступ ИИ-агентов" })).toBeInTheDocument();

    fireEvent.click(await screen.findByRole("button", { name: /Журнал обращений.*Настроить/ }));
    expect(current()).toHaveTextContent("Журнал обращений");
  });

  it("нет пункта «Файл настроек», метки ошибки и обращения к файлу настроек (слайс 5d)", async () => {
    const api = await openWindow();
    expect(within(tree()).queryByRole("button", { name: /Файл настроек/ })).toBeNull();
    expect(within(tree()).queryByRole("button", { name: /есть проблемы/ })).toBeNull();
    act(() => api.emitSettingsChanged());
    await waitFor(() => expect(api.calls.filter((call) => call.startsWith("getSettings")).length).toBeGreaterThan(1));
    expect(api.calls.some((call) => /SettingsFile/.test(call))).toBe(false);
    expect(document.body.textContent).not.toMatch(/settings\.json/);
  });
});

describe("Окно «Настройки»: прокрутка страницы", () => {
  // One scrollable block for all pages: a navigation (the tree, "Настроить ›", "back") opens the page from the top.
  const scroller = () => document.querySelector<HTMLElement>(".prefs__page") as HTMLElement;
  const scrollTo300 = () => {
    // jsdom does not compute layout: the scroll position is stored in a property, like on a real element.
    let top = 300;
    Object.defineProperty(scroller(), "scrollTop", { configurable: true, get: () => top, set: (value: number) => (top = value) });
  };

  it("дерево: страница, на которую перешли, открывается сверху", async () => {
    await openWindow();
    fireEvent.click(within(tree()).getByRole("button", { name: "Доступ ИИ-агентов" }));
    scrollTo300();
    expect(scroller().scrollTop).toBe(300);
    fireEvent.click(within(tree()).getByRole("button", { name: "Копии" }));
    expect(scroller().scrollTop).toBe(0);
  });

  it("«Настроить ›» и «назад»: подэкран и возврат тоже сверху", async () => {
    await openWindow();
    fireEvent.click(within(tree()).getByRole("button", { name: "Доступ ИИ-агентов" }));
    scrollTo300();
    fireEvent.click(await screen.findByRole("button", { name: /Журнал обращений.*Настроить/ }));
    expect(scroller().scrollTop).toBe(0);
    scrollTo300();
    fireEvent.click(screen.getByRole("button", { name: "Назад: Доступ ИИ-агентов" }));
    expect(scroller().scrollTop).toBe(0);
  });

  it("правка данных на странице (событие «настройки изменились») прокрутку не сбрасывает", async () => {
    const api = await openWindow();
    fireEvent.click(within(tree()).getByRole("button", { name: "Доступ ИИ-агентов" }));
    scrollTo300();
    act(() => api.emitSettingsChanged());
    await waitFor(() => expect(api.calls.filter((call) => call.startsWith("getSettings")).length).toBeGreaterThan(1));
    expect(scroller().scrollTop).toBe(300);
  });
});

describe("Окно «Настройки»: оформление и копии", () => {
  it("«Размер текста» → «Крупный»: атрибут на <html> сразу и сохранён в настройках", async () => {
    const api = await openWindow();
    expect(document.documentElement).not.toHaveAttribute("data-text-scale");
    fireEvent.click(screen.getByRole("radio", { name: "Крупный" }));
    await waitFor(() => expect(document.documentElement).toHaveAttribute("data-text-scale", "large"));
    expect((await api.getSettings()).textSize).toBe("large");
    fireEvent.click(screen.getByRole("radio", { name: "Обычный" }));
    await waitFor(() => expect(document.documentElement).not.toHaveAttribute("data-text-scale"));
  });

  it("отказ сохранить размер текста: возвращается прежний, ошибка не падает", async () => {
    const api = await openWindow();
    api.failNext("setTextSize", "store_write_failed");
    fireEvent.click(screen.getByRole("radio", { name: "Крупный" }));
    await waitFor(() => expect(document.documentElement).not.toHaveAttribute("data-text-scale"));
    expect((await api.getSettings()).textSize).toBe("normal");
  });

  it("раздел «Копии» показывает папку и предупреждение «открытый текст»; «Выбрать…» меняет папку", async () => {
    const api = await openWindow({ pickedFolder: "/Volumes/Backup/Журнал" });
    fireEvent.click(within(tree()).getByRole("button", { name: "Копии" }));
    expect(screen.getByText("/Users/me/Documents/Kinige")).toBeInTheDocument();
    expect(screen.getByText(/открытый текст/)).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Выбрать…" }));
    expect(await screen.findByText("/Volumes/Backup/Журнал")).toBeInTheDocument();
    expect((await api.getSettings()).mirror.folder).toBe("/Volumes/Backup/Журнал");
  });

  it("отмена системного диалога оставляет папку; ошибка выбора видна", async () => {
    const api = await openWindow({ pickedFolder: null });
    fireEvent.click(within(tree()).getByRole("button", { name: "Копии" }));
    fireEvent.click(screen.getByRole("button", { name: "Выбрать…" }));
    await waitFor(() => expect(screen.getByRole("button", { name: "Выбрать…" })).not.toHaveAttribute("aria-disabled", "true"));
    expect(screen.getByText("/Users/me/Documents/Kinige")).toBeInTheDocument();
    api.failNextPick = "folder_pick_failed";
    fireEvent.click(screen.getByRole("button", { name: "Выбрать…" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("Не удалось выбрать папку.");
  });

  it("окно открывается со свежим состоянием копии и перечитывает его само: нет ложного «Копия актуальна»", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const api = await openWindow();
    fireEvent.click(within(tree()).getByRole("button", { name: "Копии" }));
    expect(screen.getByText("Копия актуальна")).toBeInTheDocument();
    // The folder became unavailable while the window was already open.
    const settings = await api.getSettings();
    api.getSettings = () => Promise.resolve({ ...settings, mirror: { ...settings.mirror, error: "folder_unavailable", pendingDays: 2 } });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(2100);
    });
    expect(await screen.findByText(/Папка недоступна/)).toBeInTheDocument();
    expect(screen.queryByText("Копия актуальна")).toBeNull();
  });

  it("событие «настройки изменились» перечитывает размер текста: смена агентом видна без перезапуска", async () => {
    const api = await openWindow();
    await api.setTextSize("large");
    await waitFor(() => expect(document.documentElement).toHaveAttribute("data-text-scale", "large"));
    expect(screen.getByRole("radio", { name: "Крупный" })).toBeChecked();
  });
});

describe("Окно «Настройки»: английский", () => {
  it("те же страницы и подписи на английском", async () => {
    await openWindow({}, "en");
    const names = within(screen.getByRole("navigation", { name: "Settings sections" }))
      .getAllByRole("button")
      .map((button) => button.textContent);
    // The group is collapsed by default; the chevron expands it.
    expect(names).toEqual(["Appearance", "Keyboard shortcuts", "Copies", "Account and sync", "Stickers", "Semantic search", "AI agent access"]);
    fireEvent.click(screen.getByTestId("tree-chevron-access"));
    expect(screen.getByRole("button", { name: "Visible chats" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Access log" })).toBeInTheDocument();
    expect(screen.getByRole("radio", { name: "Large" })).toBeInTheDocument();
  });

  it("switches to Account and sync when settings-navigate fires", async () => {
    const api = await openWindow({}, "en");
    await api.openSettings("sync");
    expect(await screen.findByRole("region", { name: "Account and sync" })).toBeInTheDocument();
    expect(screen.getByLabelText("Kinige server address")).toBeInTheDocument();
  });
});
