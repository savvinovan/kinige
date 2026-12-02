import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { INBOX_ID } from "../../api/KinigeApi";
import { DEFAULT_SETTINGS, MockApi, mockMessage } from "../../api/MockApi";
import { I18n } from "../../i18n/I18n";
import { MainWindow } from "./MainWindow";

const TODAY_AT = Date.UTC(2026, 9, 21, 9, 0);

function setup(api: MockApi, language: "ru" | "en" = "en") {
  return render(
    <I18n language={language}>
      <MainWindow api={api} initialSettings={DEFAULT_SETTINGS} />
    </I18n>,
  );
}

describe("MainWindow slice 15: daily comfort & updater", () => {
  it("pins and unpins messages via menu and PinnedBar, and navigates Tasks & Favorites smart views", async () => {
    const m1 = mockMessage({ id: "m1", bodyMd: "Quarterly roadmap", createdAt: TODAY_AT, isTask: true });
    const m2 = mockMessage({ id: "m2", chatId: "work", bodyMd: "Remember to breathe", createdAt: TODAY_AT + 60_000, favoriteAt: TODAY_AT + 60_000 });
    const api = new MockApi({
      language: "en",
      now: () => new Date(TODAY_AT + 120_000),
      chats: [{ id: "work", title: "Work", icon: "💼" }],
      messages: [m1, m2],
    });
    setup(api);

    const bubble = (await screen.findByText("Quarterly roadmap")).closest("article") as HTMLElement;
    fireEvent.contextMenu(bubble);
    fireEvent.click(within(screen.getByRole("menu")).getByRole("menuitem", { name: "Pin" }));

    // PinnedBar appears above the feed with the pinned excerpt.
    const bar = await screen.findByRole("region", { name: "Pinned message" });
    expect(within(bar).getByText("Quarterly roadmap")).toBeInTheDocument();

    // Unpin via the PinnedBar close button removes the bar.
    fireEvent.click(within(bar).getByRole("button", { name: "Unpin" }));
    await waitFor(() => expect(screen.queryByRole("region", { name: "Pinned message" })).toBeNull());

    // Open Tasks smart view from the sidebar and mark task done directly.
    fireEvent.click(screen.getByRole("button", { name: /^Tasks/ }));
    expect(await screen.findByRole("heading", { name: "Tasks" })).toBeInTheDocument();
    expect(await screen.findByText("Quarterly roadmap")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("checkbox", { name: "Mark done" }));
    await waitFor(() => expect(screen.getByText("No open tasks.")).toBeInTheDocument());

    // Switch filter pill to Done and verify the completed task appears.
    fireEvent.click(screen.getByRole("button", { name: "Done" }));
    expect(await screen.findByText("Quarterly roadmap")).toBeInTheDocument();

    // Open Favorites smart view and click the entry to jump to Work + record forest reread.
    fireEvent.click(screen.getByRole("button", { name: /^Favorites/ }));
    expect(await screen.findByRole("heading", { name: "Favorites" })).toBeInTheDocument();
    fireEvent.click(await screen.findByRole("button", { name: "Open in chat: Work" }));
    await waitFor(() => expect(screen.queryByRole("heading", { name: "Favorites" })).toBeNull());
    expect(api.feedExtras.rereadDays.has(m2.journalDate)).toBe(true);
  });

  it("supports Markdown formatting shortcuts and list continuation in Composer and checks for signed updates in About", async () => {
    const api = new MockApi({ now: () => new Date(TODAY_AT), messages: [mockMessage({ id: "m1", chatId: INBOX_ID, bodyMd: "Hello", createdAt: TODAY_AT })] });
    api.feedExtras.mockUpdate = {
      version: "0.16.0",
      currentVersion: "0.15.0",
      body: "Faster search and new forest art.",
      date: "2026-12-03",
    };
    setup(api);
    await screen.findByText("Hello");

    const field = screen.getByRole("textbox") as HTMLTextAreaElement;
    fireEvent.change(field, { target: { value: "- buy coffee" } });
    field.setSelectionRange(12, 12);
    fireEvent.keyDown(field, { key: "Enter", shiftKey: true });
    expect(field.value).toBe("- buy coffee\n- ");

    field.setSelectionRange(2, 5);
    fireEvent.keyDown(field, { key: "b", code: "KeyB", metaKey: true });
    expect(field.value).toBe("- **buy** coffee\n- ");

    // Open About dialog from ProfileMenu and check for update -> install.
    fireEvent.click(screen.getByRole("button", { name: /Profile/i }));
    fireEvent.click(within(screen.getByRole("menu")).getByRole("menuitem", { name: "About" }));
    expect(await screen.findByRole("button", { name: "Check for updates" })).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Check for updates" }));
    expect(await screen.findByText("Version 0.16.0 is available")).toBeInTheDocument();
    expect(screen.getByText("Faster search and new forest art.")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Download and restart" }));
    await waitFor(() => expect(api.feedExtras.installCalls).toBe(1));
  });
});
