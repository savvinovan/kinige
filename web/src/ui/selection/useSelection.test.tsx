import { act, fireEvent, render, renderHook, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { mockMessage } from "../../api/mockData";
import { I18n } from "../../i18n/I18n";
import type { MoveTarget } from "../message/moveTargets";
import { SelectionBar } from "./SelectionBar";
import { useSelection } from "./useSelection";

describe("useSelection", () => {
  const messages = [
    mockMessage({ id: "m1", bodyMd: "First", createdAt: 100 }),
    mockMessage({ id: "m2", bodyMd: "Second", createdAt: 200 }),
    mockMessage({ id: "m3", bodyMd: "Third", createdAt: 300 }),
    mockMessage({ id: "m4", bodyMd: "Fourth", createdAt: 400 }),
    mockMessage({ id: "m5", bodyMd: "Future schema", createdAt: 500, readOnly: true }),
  ];

  it("toggles entries, supports Shift+click range, excludes deleted/readOnly, and clears permanently on A -> B -> A chat switch", () => {
    const deletedIds = new Set(["m3"]);
    const { result, rerender } = renderHook(
      ({ chatId }: { chatId: string | null }) => useSelection({ messages, chatId, deletedIds }),
      { initialProps: { chatId: "chat-1" as string | null } },
    );

    expect(result.current.active).toBe(false);

    // Read-only entry cannot be selected.
    act(() => result.current.enter("m5"));
    expect(result.current.active).toBe(false);

    act(() => result.current.enter("m1"));
    expect(result.current.active).toBe(true);
    expect([...result.current.selectedIds]).toEqual(["m1"]);

    // Shift+click m4 selects m1, m2, m4 (skipping deleted m3).
    act(() => result.current.toggle("m4", true));
    expect(result.current.selectedMessages.map((m) => m.id)).toEqual(["m1", "m2", "m4"]);

    // Escape clears selection.
    act(() => {
      window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", cancelable: true }));
    });
    expect(result.current.active).toBe(false);

    // Select in chat-1, switch to chat-2, then back to chat-1 -> selection stays cleared (never resurrects).
    act(() => result.current.enter("m2"));
    expect(result.current.active).toBe(true);
    rerender({ chatId: "chat-2" });
    expect(result.current.active).toBe(false);
    rerender({ chatId: "chat-1" });
    expect(result.current.active).toBe(false);
  });
});

describe("SelectionBar", () => {
  const targets: MoveTarget[] = [
    { id: "inbox", name: "Inbox", emoji: "📥", tint: "grey", group: "chats", current: true },
    { id: "work", name: "Work", emoji: "💼", tint: "blue", group: "chats", current: false },
  ];

  it("dispatches Move, Copy, Delete, and Cancel actions", () => {
    const onMoveTo = vi.fn();
    const onCopy = vi.fn();
    const onDelete = vi.fn();
    const onCancel = vi.fn();

    render(
      <I18n language="en">
        <SelectionBar
          count={3}
          moveTargets={targets}
          canCopy
          onMoveTo={onMoveTo}
          onCopy={onCopy}
          onDelete={onDelete}
          onCancel={onCancel}
        />
      </I18n>,
    );

    expect(screen.getByText("3 selected")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Move" }));
    fireEvent.click(screen.getByRole("menuitem", { name: "Work" }));
    expect(onMoveTo).toHaveBeenCalledWith("work");

    fireEvent.click(screen.getByRole("button", { name: "Copy" }));
    expect(onCopy).toHaveBeenCalledTimes(1);

    fireEvent.click(screen.getByRole("button", { name: "Delete" }));
    expect(onDelete).toHaveBeenCalledTimes(1);

    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(onCancel).toHaveBeenCalledTimes(1);
  });
});
