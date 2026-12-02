import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import type { MessageRevisionView } from "../../api/generated/MessageRevisionView";
import { I18n } from "../../i18n/I18n";
import { RevisionHistoryModal } from "./RevisionHistoryModal";

describe("RevisionHistoryModal", () => {
  const revisions: MessageRevisionView[] = [
    { id: "r2", savedAt: Date.UTC(2026, 9, 21, 10, 15), reason: "edit", bodyMd: "Second draft" },
    { id: "r1", savedAt: Date.UTC(2026, 9, 21, 9, 0), reason: "conflict", bodyMd: "Original text" },
  ];

  it("renders current version and past revisions and calls onRestore", () => {
    const onRestore = vi.fn();
    const onClose = vi.fn();

    render(
      <I18n language="en">
        <RevisionHistoryModal
          currentBody="Latest version"
          revisions={revisions}
          language="en"
          onRestore={onRestore}
          onClose={onClose}
        />
      </I18n>,
    );

    expect(screen.getByText("Current version")).toBeInTheDocument();
    expect(screen.getByText("Latest version")).toBeInTheDocument();
    expect(screen.getByText("Second draft")).toBeInTheDocument();
    expect(screen.getByText("Original text")).toBeInTheDocument();
    expect(screen.getByText("Sync conflict")).toBeInTheDocument();

    const restoreButtons = screen.getAllByRole("button", { name: "Restore this version" });
    expect(restoreButtons).toHaveLength(2);
    fireEvent.click(restoreButtons[1]!);
    expect(onRestore).toHaveBeenCalledWith(revisions[1]);
  });

  it("disables restore buttons when readOnly is true and shows empty state", () => {
    render(
      <I18n language="en">
        <RevisionHistoryModal
          currentBody="Only version"
          revisions={[]}
          language="en"
          readOnly
          onRestore={vi.fn()}
          onClose={vi.fn()}
        />
      </I18n>,
    );

    expect(screen.getByText("No earlier versions saved.")).toBeInTheDocument();
  });
});
