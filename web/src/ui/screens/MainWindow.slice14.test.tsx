import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { INBOX_ID } from "../../api/KinigeApi";
import { DEFAULT_SETTINGS, MockApi, mockMessage } from "../../api/MockApi";
import { I18n } from "../../i18n/I18n";
import { MainWindow } from "./MainWindow";

describe("MainWindow slice 14 feed power features", () => {
  it("supports multi-select batch delete with Undo restore and batch move to another chat", async () => {
    const api = new MockApi({
      language: "en",
      chats: [{ id: "work", title: "Work", icon: "💼" }],
      messages: [
        mockMessage({ id: "m1", bodyMd: "First note", createdAt: Date.UTC(2026, 9, 21, 9, 0) }),
        mockMessage({ id: "m2", bodyMd: "Second note", createdAt: Date.UTC(2026, 9, 21, 9, 5) }),
        mockMessage({ id: "m3", bodyMd: "Third note", createdAt: Date.UTC(2026, 9, 21, 9, 10) }),
      ],
    });

    render(
      <I18n language="en">
        <MainWindow api={api} initialSettings={DEFAULT_SETTINGS} />
      </I18n>,
    );

    await screen.findByText("First note");

    // Enter multi-select via Cmd/Ctrl+click on m1, then Shift+click m2.
    const row1 = screen.getByText("First note").closest("li")!;
    const row2 = screen.getByText("Second note").closest("li")!;
    fireEvent.click(row1, { ctrlKey: true });
    expect(screen.getByText("1 selected")).toBeInTheDocument();
    fireEvent.click(row2, { shiftKey: true });
    expect(screen.getByText("2 selected")).toBeInTheDocument();

    // Batch delete removes m1 & m2 and shows Undo toast.
    fireEvent.click(screen.getByRole("button", { name: "Delete" }));
    await waitFor(() => expect(screen.queryByText("First note")).not.toBeInTheDocument());
    expect(screen.getByText("Deleted 2 entries")).toBeInTheDocument();
    expect(screen.getByText("Third note")).toBeInTheDocument();

    // Clicking Undo restores both entries.
    fireEvent.click(screen.getByRole("button", { name: "Undo" }));
    await screen.findByText("First note");
    await screen.findByText("Second note");

    // Batch move m1 to Work.
    fireEvent.click(screen.getByText("First note").closest("li")!, { metaKey: true });
    fireEvent.click(screen.getByRole("button", { name: "Move" }));
    fireEvent.click(screen.getByRole("menuitem", { name: "Work" }));
    await waitFor(() => expect(screen.queryByText("First note")).not.toBeInTheDocument());
    expect(screen.getByText("Moved 1 entry")).toBeInTheDocument();
  });

  it("replies to any feed entry, opens version history with restore, jumps to date, and handles Ctrl+R", async () => {
    const api = new MockApi({
      language: "en",
      messages: [
        mockMessage({ id: "m1", bodyMd: "Initial body", journalDate: "2026-10-20", createdAt: Date.UTC(2026, 9, 20, 9, 0) }),
      ],
    });
    // Create one edit revision on m1.
    await api.editMessage("m1", "Edited body");

    render(
      <I18n language="en">
        <MainWindow api={api} initialSettings={DEFAULT_SETTINGS} />
      </I18n>,
    );

    await screen.findByText("Edited body");

    // Open context menu on m1 -> Version history -> restore Initial body.
    fireEvent.contextMenu(screen.getByText("Edited body"));
    fireEvent.click(screen.getByRole("menuitem", { name: "Version history" }));
    await screen.findByText("Initial body");
    fireEvent.click(screen.getByRole("button", { name: "Restore this version" }));
    await waitFor(() => expect(screen.getByText("Current version")).toBeInTheDocument());
    fireEvent.click(screen.getByRole("button", { name: "Close" }));
    await screen.findByText("Initial body");

    // Reply on feed entry via context menu.
    fireEvent.contextMenu(screen.getByText("Initial body"));
    fireEvent.click(screen.getByRole("menuitem", { name: "Reply" }));
    expect(screen.getByRole("button", { name: /Cancel/i })).toBeInTheDocument();

    // Jump to date via clicking day label.
    const dayBtn = screen.getByRole("button", { name: /Jump to another date/i });
    fireEvent.click(dayBtn);
    expect(screen.getByRole("dialog", { name: "Jump to date" })).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Close calendar" }));

    // Ctrl+R calls getRandomEntry.
    const spy = vi.spyOn(api.feedExtras, "getRandomEntry").mockResolvedValue({ chatId: INBOX_ID, messageId: "m1" });
    fireEvent.keyDown(window, { key: "r", code: "KeyR", ctrlKey: true });
    await waitFor(() => expect(spy).toHaveBeenCalled());
  });
});
