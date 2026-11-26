import { describe, expect, it } from "vitest";
import { MockApi } from "../../api/MockApi";
import { fireEvent, render, screen, waitFor } from "../../test/render";
import { ProfileMenu } from "../sidebar/ProfileMenu";
import { SyncAccountProvider } from "./SyncAccountProvider";

describe("account and sync in the profile", () => {
  it("can sign in with an existing account and returns focus to the profile on Escape", async () => {
    const api = new MockApi();
    render(<SyncAccountProvider api={api}><ProfileMenu /></SyncAccountProvider>);
    const profile = screen.getByRole("button", { name: "Профиль: Я" });
    fireEvent.keyDown(profile, { key: "ArrowDown" });
    fireEvent.click(screen.getByRole("menuitem", { name: "Аккаунт и синхронизация" }));
    expect(screen.getByRole("dialog", { name: "Аккаунт и синхронизация" })).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText("Адрес сервера Kinige"), { target: { value: "https://example.test" } });
    fireEvent.change(screen.getByLabelText("Логин"), { target: { value: "fixture" } });
    fireEvent.change(screen.getByLabelText("Пароль"), { target: { value: "synthetic password" } });
    fireEvent.click(screen.getByRole("button", { name: "Войти" }));
    expect(await screen.findByText("Подключаемся к серверу…", { selector: ".status-note__text" })).toBeInTheDocument();
    expect(api.calls).toContain("syncLogin");
    expect(api.calls.join()).not.toContain("synthetic password");
    await waitFor(() => expect(screen.getByRole("button", { name: "Закрыть" })).toBeEnabled());
    fireEvent.keyDown(document.activeElement ?? document.body, { key: "Escape" });
    await waitFor(() => expect(profile).toHaveFocus());
    expect(profile).toHaveAccessibleDescription("Подключаемся к серверу…");
  });

  it("shows offline and file storage with text, and offers another sync attempt", async () => {
    const api = new MockApi();
    api.syncStatus = () => Promise.resolve({
      status: "offline", login: "fixture", server: "https://example.test", fileCredentials: true,
    });
    render(<SyncAccountProvider api={api}><ProfileMenu compact /></SyncAccountProvider>, { language: "en" });
    const profile = screen.getByRole("button", { name: "Profile: Me" });
    await waitFor(() => expect(profile).toHaveAccessibleDescription("The server is unreachable. You can keep writing here."));
    fireEvent.click(profile);
    fireEvent.click(screen.getByRole("menuitem", { name: "Account and sync" }));
    expect(screen.getByText(/System credential storage is unavailable/)).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Sync now" }));
    expect(api.calls).toContain("syncNow");
  });

  it("requires PDF save and separate confirmation, then resumes a saved kit on reopening", async () => {
    const api = new MockApi();
    api.syncStatus = () => Promise.resolve({
      status: "current", login: "fixture", server: "https://example.test", fileCredentials: false,
    });
    const save = api.syncSaveReissue;
    let cancels = true;
    api.syncSaveReissue = () => {
      if (!cancels) return save();
      cancels = false;
      return Promise.resolve(false);
    };
    render(<SyncAccountProvider api={api}><ProfileMenu /></SyncAccountProvider>, { language: "en" });
    const profile = screen.getByRole("button", { name: "Profile: Me" });
    await waitFor(() => expect(profile).toHaveAccessibleDescription("Your journal is up to date."));
    fireEvent.click(profile);
    fireEvent.click(screen.getByRole("menuitem", { name: "Account and sync" }));
    const words = screen.getByRole("button", { name: "Replace recovery words" });
    fireEvent.click(words);
    expect(await screen.findByText(/no one can restore your journal from the server/)).toBeInTheDocument();
    const password = await screen.findByLabelText("Password");
    fireEvent.change(password, { target: { value: "synthetic credential" } });
    fireEvent.click(screen.getByRole("button", { name: "Show new words" }));
    expect(await screen.findAllByRole("listitem")).toHaveLength(24);
    expect(api.calls.join()).not.toContain("synthetic credential");
    expect(screen.queryByRole("button", { name: "Saved" })).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Save PDF…" }));
    await waitFor(() => expect(screen.getByRole("button", { name: "Save PDF…" })).toBeEnabled());
    expect(screen.queryByRole("button", { name: "Saved" })).not.toBeInTheDocument();
    expect(api.calls).not.toContain("syncSubmitReissue");

    fireEvent.click(screen.getByRole("button", { name: "Save PDF…" }));
    expect(await screen.findByRole("button", { name: "Saved" })).toBeEnabled();
    expect(screen.queryByRole("listitem")).not.toBeInTheDocument();
    expect(api.calls).not.toContain("syncSubmitReissue");
    fireEvent.keyDown(document.activeElement ?? document.body, { key: "Escape" });
    expect(screen.queryByRole("dialog", { name: "Replace recovery words" })).not.toBeInTheDocument();
    fireEvent.click(words);
    fireEvent.click(await screen.findByRole("button", { name: "Saved" }));
    expect(await screen.findByText("Your new recovery words are active.")).toBeInTheDocument();
    expect(api.calls).toContain("syncSubmitReissue");
  });

  it("requires explicit deletion with password and explains the backup retention", async () => {
    const api = new MockApi();
    await api.syncLogin("https://example.test", "fixture", "synthetic initial password");
    render(<SyncAccountProvider api={api}><ProfileMenu /></SyncAccountProvider>, { language: "en" });
    const profile = screen.getByRole("button", { name: "Profile: Me" });
    await waitFor(() => expect(profile).toHaveAccessibleDescription("Connecting to your server…"));
    fireEvent.click(profile);
    fireEvent.click(screen.getByRole("menuitem", { name: "Account and sync" }));
    const open = screen.getByRole("button", { name: "Delete server account" });
    fireEvent.click(open);
    expect(screen.getByText(/backups are kept for 30 days/)).toHaveTextContent("keeps its newest backup until it creates another");
    expect(api.calls).not.toContain("syncDeleteAccount");
    fireEvent.keyDown(document.activeElement ?? document.body, { key: "Escape" });
    expect(open).toHaveFocus();
    expect(api.calls).not.toContain("syncDeleteAccount");

    fireEvent.click(open);
    fireEvent.change(screen.getByLabelText("Password"), { target: { value: "synthetic deletion password" } });
    fireEvent.click(screen.getByRole("button", { name: "Delete account permanently" }));
    const deleted = "Your server account was deleted. You can keep using this local journal.";
    expect(await screen.findByText(deleted, { selector: ".status-note__text" })).toBeInTheDocument();
    expect(profile).toHaveAccessibleDescription(deleted);
    expect(api.calls).toContain("syncDeleteAccount");
    expect(api.calls.join()).not.toContain("synthetic deletion password");
    expect(screen.queryByRole("button", { name: "Delete server account" })).not.toBeInTheDocument();
  });

  it("offers sign-in again after ending the session on the current device", async () => {
    const api = new MockApi();
    await api.syncLogin("https://example.test", "fixture", "synthetic initial password");
    render(<SyncAccountProvider api={api}><ProfileMenu /></SyncAccountProvider>);
    const profile = screen.getByRole("button", { name: "Профиль: Я" });
    await waitFor(() => expect(profile).toHaveAccessibleDescription("Подключаемся к серверу…"));
    fireEvent.click(profile);
    fireEvent.click(screen.getByRole("menuitem", { name: "Аккаунт и синхронизация" }));
    fireEvent.click(screen.getByRole("button", { name: "Выйти на этом устройстве" }));
    expect(await screen.findByRole("button", { name: "Войти" })).toBeInTheDocument();
    expect(screen.getByLabelText("Логин")).toHaveValue("fixture");
    expect(api.calls).toContain("syncSignOut");
  });
});
