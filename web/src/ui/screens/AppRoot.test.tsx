import { describe, expect, it } from "vitest";
import { DEFAULT_SETTINGS, MockApi } from "../../api/MockApi";
import type { StartupState } from "../../api/generated/StartupState";
import { act, fireEvent, render, screen, waitFor } from "../../test/render";
import { AppRoot } from "./AppRoot";

const NOW = () => new Date(Date.UTC(2026, 9, 21, 6, 12));
const BACKUP = { name: "kinige-2026-10-20.db", kind: "daily" as const, createdAt: Date.UTC(2026, 9, 20, 6, 5) };

const NORMAL: StartupState = {
  needsRecovery: false,
  backups: [],
  databaseTooNew: false,
  databaseUpgradeRequired: false,
  corruptionFound: false,
};

function setup(startup: StartupState) {
  const api = new MockApi({ now: NOW, startup });
  render(<AppRoot api={api} initialSettings={DEFAULT_SETTINGS} startup={startup} />);
  return api;
}

describe("AppRoot: запуск и восстановление (слайс 3)", () => {
  it("база в порядке: главное окно, окна восстановления нет", async () => {
    setup(NORMAL);
    expect(await screen.findByRole("textbox", { name: "Новая заметка" })).toBeInTheDocument();
    expect(screen.queryByRole("main", { name: "База повреждена" })).toBeNull();
  });

  it("база повреждена при запуске: окно с копиями вместо журнала; восстановление открывает журнал", async () => {
    const api = setup({ ...NORMAL, needsRecovery: true, backups: [BACKUP] });
    expect(await screen.findByRole("main", { name: "База повреждена" })).toBeInTheDocument();
    expect(screen.queryByRole("textbox", { name: "Новая заметка" })).toBeNull();
    // The Markdown copy folder will be set aside: the person sees this before pressing.
    expect(screen.getByText(/Папка Markdown-копии будет переименована в «…-before-restore-…»/)).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: /^Восстановить из копии/ }));
    expect(await screen.findByRole("textbox", { name: "Новая заметка" })).toBeInTheDocument();
    expect(api.restoredFrom).toBe(BACKUP.name);
  });

  it("повреждение найдено во время восстановления: после него окно «перезапустить», а не журнал на повреждённой базе", async () => {
    const api = setup({ ...NORMAL, needsRecovery: true, backups: [BACKUP] });
    await screen.findByRole("main", { name: "База повреждена" });
    // The event reaches the "startup" window and is ignored; by the end of the restore Rust already knows about the finding.
    const restoreBackup = api.restoreBackup.bind(api);
    api.restoreBackup = async (name) => {
      const outcome = await restoreBackup(name);
      act(() => api.emitDatabaseCorrupt());
      api.startupState = () => Promise.resolve({ ...NORMAL, corruptionFound: true });
      return outcome;
    };
    fireEvent.click(screen.getByRole("button", { name: /^Восстановить из копии/ }));
    expect(await screen.findByRole("button", { name: "Перезапустить" })).toBeInTheDocument();
    expect(screen.queryByRole("textbox", { name: "Новая заметка" })).toBeNull();
  });

  it("восстановленная копия повреждена в странице настроек: окно «перезапустить», а не застрявшее «startup»", async () => {
    const api = setup({ ...NORMAL, needsRecovery: true, backups: [BACKUP] });
    await screen.findByRole("main", { name: "База повреждена" });
    api.failNext("getSettings", "database_corrupt");
    fireEvent.click(screen.getByRole("button", { name: /^Восстановить из копии/ }));
    expect(await screen.findByRole("button", { name: "Перезапустить" })).toBeInTheDocument();
    expect(screen.queryByRole("radiogroup")).toBeNull();
    expect(screen.queryByRole("alert")).toBeNull();
    expect(api.restoredFrom).toBe(BACKUP.name);
  });

  it("ошибка восстановления: окно остаётся, текст ошибки виден", async () => {
    const api = setup({ ...NORMAL, needsRecovery: true, backups: [BACKUP] });
    await screen.findByRole("main", { name: "База повреждена" });
    api.failNext("restoreBackup", "backup_not_found");
    fireEvent.click(screen.getByRole("button", { name: /^Восстановить из копии/ }));
    expect(await screen.findByRole("alert")).toHaveTextContent("Копия не найдена или не открывается.");
    expect(screen.getByRole("main", { name: "База повреждена" })).toBeInTheDocument();
  });

  it("повреждение найдено в работающей базе: окно со «Перезапустить», кнопка просит перезапуск", async () => {
    const api = setup(NORMAL);
    await screen.findByRole("textbox", { name: "Новая заметка" });
    await waitFor(() => {
      act(() => api.emitDatabaseCorrupt());
      expect(screen.getByRole("main", { name: "База повреждена" })).toBeInTheDocument();
    });
    fireEvent.click(screen.getByRole("button", { name: "Перезапустить" }));
    await waitFor(() => expect(api.restartRequested).toBe(true));
  });

  it("повреждение найдено до подписки страницы на событие: отметка в состоянии запуска открывает окно без события", async () => {
    const api = new MockApi({ now: NOW });
    // The page got the state before the check, and by the time of subscribing Rust had already set the flag.
    api.startupState = () => Promise.resolve({ ...NORMAL, corruptionFound: true });
    render(<AppRoot api={api} initialSettings={DEFAULT_SETTINGS} startup={NORMAL} />);
    expect(await screen.findByRole("main", { name: "База повреждена" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Перезапустить" })).toBeInTheDocument();
  });

  it("база создана более новой версией: сообщение без кнопок, журнал не открыт", async () => {
    setup({ ...NORMAL, databaseTooNew: true });
    expect(await screen.findByText("База создана более новой версией Kinige")).toBeInTheDocument();
    expect(screen.queryByRole("button")).toBeNull();
    expect(screen.queryByRole("textbox", { name: "Новая заметка" })).toBeNull();
  });

  it("shows the rollback limitation and keeps the journal closed when the backup fails", async () => {
    const api = setup({ ...NORMAL, databaseUpgradeRequired: true });
    expect(screen.getByRole("main", { name: "Обновление базы журнала" })).toBeInTheDocument();
    expect(screen.getByText(/Старые версии Kinige смогут открыть только резервную копию/)).toBeInTheDocument();
    expect(api.calls).not.toContain("confirmDatabaseUpgrade");
    api.failNext("confirmDatabaseUpgrade", "migration_backup_failed");
    fireEvent.click(screen.getByRole("button", { name: "Сделать копию и обновить" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("База осталась в прежнем формате.");
    expect(screen.queryByRole("textbox", { name: "Новая заметка" })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Сделать копию и обновить" }));
    expect(await screen.findByRole("textbox", { name: "Новая заметка" })).toBeInTheDocument();
  });
});
