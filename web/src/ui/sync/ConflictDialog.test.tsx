import { describe, expect, it, vi } from "vitest";
import { MockApi } from "../../api/MockApi";
import { fireEvent, render, screen } from "../../test/render";
import { Feed } from "../feed/Feed";
import { SyncAccountProvider } from "./SyncAccountProvider";

describe("versions saved by sync", () => {
  it("opens a previous version from the feed and pages through the same entry", async () => {
    const api = new MockApi();
    const list = vi.fn<typeof api.syncListConflicts>()
      .mockResolvedValueOnce({
        versions: [{ kind: "text", id: "text-revision", markdown: "A saved **synthetic** version." }],
        next: "text-revision",
      })
      .mockResolvedValueOnce({
        versions: [{ kind: "placement", id: "placement-revision", chatTitle: "", journalDate: "2026-11-22" }],
        next: null,
      });
    api.syncListConflicts = list;
    render(
      <SyncAccountProvider api={api}>
        <Feed today="2026-11-25" messages={[{
          id: "fixture-entry", bodyMd: "The current synthetic version.", hasConflict: true,
          journalDate: "2026-11-25", createdAt: Date.UTC(2026, 10, 25, 10), createdTz: "UTC",
        }]} />
      </SyncAccountProvider>,
      { language: "en" },
    );
    const open = screen.getByRole("button", { name: "Another version" });
    open.focus();
    fireEvent.click(open);
    expect(await screen.findByRole("dialog", { name: "Other versions" })).toBeInTheDocument();
    expect(await screen.findByText("A saved **synthetic** version.")).toBeInTheDocument();
    expect(list).toHaveBeenNthCalledWith(1, "fixture-entry");
    fireEvent.click(screen.getByRole("button", { name: "Load more" }));
    expect(await screen.findByText("Journal day 2026-11-22 · Inbox")).toBeInTheDocument();
    expect(list).toHaveBeenNthCalledWith(2, "fixture-entry", "text-revision");
    fireEvent.keyDown(document.activeElement ?? document.body, { key: "Escape" });
    expect(open).toHaveFocus();
    expect(screen.getByText("The current synthetic version.")).toBeInTheDocument();
  });
});
