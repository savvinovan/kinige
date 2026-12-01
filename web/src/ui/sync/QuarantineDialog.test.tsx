import { describe, expect, it, vi } from "vitest";
import { MockApi } from "../../api/MockApi";
import { fireEvent, render, screen } from "../../test/render";
import { QuarantineDialog } from "./QuarantineDialog";

describe("found old entries", () => {
  it("restores a supported copy and asks before discarding an unreadable record", async () => {
    const api = new MockApi();
    api.syncListQuarantine = () => Promise.resolve([
      { cursor: { id: "fixture-message", createdAt: 2 }, entity: "message", label: "A synthetic old entry", reason: "stale", canRestore: true },
      { cursor: { id: "fixture-malformed", createdAt: 1 }, entity: "unknown", label: null, reason: "malformed", canRestore: false },
    ]);
    const restore = vi.fn<(id: string) => Promise<void>>().mockResolvedValue(undefined);
    const discard = vi.fn<(id: string) => Promise<void>>().mockResolvedValue(undefined);
    api.syncRestoreQuarantine = restore;
    api.syncDiscardQuarantine = discard;
    render(<QuarantineDialog api={api} onClose={() => undefined} />, { language: "en" });
    expect(await screen.findByText("A synthetic old entry")).toBeInTheDocument();
    expect(screen.getByText("This record cannot be restored in this version of Kinige.")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Restore as a copy" }));
    expect(await screen.findByText("Restored to your journal.")).toBeInTheDocument();
    expect(restore).toHaveBeenCalledWith("fixture-message");
    expect(screen.queryByText("A synthetic old entry")).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Discard…" }));
    expect(discard).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "Keep for now" }));
    expect(discard).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "Discard…" }));
    fireEvent.click(screen.getByRole("button", { name: "Discard from this device" }));
    expect(await screen.findByText("Removed from this device.")).toBeInTheDocument();
    expect(discard).toHaveBeenCalledWith("fixture-malformed");
    expect(screen.getByText("No old entries were found.")).toBeInTheDocument();
  });
});
