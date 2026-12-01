import { useState } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { listen } from "@tauri-apps/api/event";
import { INBOX_ID } from "../api/KinigeApi";
import { MockApi } from "../api/MockApi";
import { listenWindow } from "../api/tauriCall";
import { act, fireEvent, render, renderHook, screen } from "../test/render";
import { useVoiceRecorder } from "../voice/useVoiceRecorder";
import { ContextMenu } from "./menu/ContextMenu";
import { useTrash } from "./screens/useTrash";

vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn(() => Promise.resolve(() => undefined)),
}));

afterEach(() => {
  vi.clearAllMocks();
  vi.unstubAllGlobals();
  Reflect.deleteProperty(globalThis, "__TAURI_INTERNALS__");
  Reflect.deleteProperty(navigator, "mediaDevices");
});

describe("review hardening regressions", () => {
  it("listenWindow scopes Tauri event listeners to the current WebviewWindow label", async () => {
    Object.defineProperty(globalThis, "__TAURI_INTERNALS__", {
      value: { metadata: { currentWindow: { label: "settings" } } },
      configurable: true,
    });
    const handler = vi.fn();
    await listenWindow("settings-changed", handler);
    expect(listen).toHaveBeenCalledWith("settings-changed", handler, {
      target: { kind: "WebviewWindow", label: "settings" },
    });
  });

  it("ContextMenu returns focus on Escape but not on an outside pointer click", () => {
    function Harness() {
      const [open, setOpen] = useState(false);
      return (
        <div>
          <button type="button" onClick={() => setOpen(true)}>
            Opener
          </button>
          <input aria-label="Other field" />
          {open ? (
            <ContextMenu
              items={[{ id: "copy", label: "Copy" }]}
              position={{ x: 10, y: 10 }}
              label="Menu"
              onSelect={() => setOpen(false)}
              onClose={() => setOpen(false)}
            />
          ) : null}
        </div>
      );
    }
    render(<Harness />);
    const opener = screen.getByRole("button", { name: "Opener" });
    const other = screen.getByRole("textbox", { name: "Other field" });
    opener.focus();
    fireEvent.click(opener);
    expect(screen.getByRole("menuitem", { name: "Copy" })).toHaveFocus();
    fireEvent.keyDown(screen.getByRole("menu"), { key: "Escape" });
    expect(opener).toHaveFocus();

    fireEvent.click(opener);
    expect(screen.getByRole("menuitem", { name: "Copy" })).toHaveFocus();
    other.focus();
    fireEvent.pointerDown(other);
    expect(other).toHaveFocus();
    expect(opener).not.toHaveFocus();
  });

  it("useTrash tracks concurrent rows independently and ignores duplicate clicks on the same row", async () => {
    const api = new MockApi();
    const first = await api.sendMessage(INBOX_ID, "One");
    const second = await api.sendMessage(INBOX_ID, "Two");
    await api.deleteMessage(first.id);
    await api.deleteMessage(second.id);

    const pending = new Map<string, () => void>();
    const restoreSpy = vi.spyOn(api, "restoreMessage").mockImplementation(
      (id) =>
        new Promise<void>((resolve) => {
          pending.set(id, resolve);
        }),
    );
    const refreshChats = vi.fn(() => Promise.resolve());
    const { result } = renderHook(() => useTrash({ api, open: true, refreshChats }));
    await act(async () => {
      await Promise.resolve();
    });

    act(() => {
      result.current.restore(first.id);
      result.current.restore(first.id);
      result.current.restore(second.id);
    });
    expect(restoreSpy).toHaveBeenCalledTimes(2);
    expect(result.current.busyIds.has(first.id)).toBe(true);
    expect(result.current.busyIds.has(second.id)).toBe(true);

    await act(async () => {
      pending.get(first.id)?.();
      await Promise.resolve();
    });
    expect(result.current.busyIds.has(first.id)).toBe(false);
    expect(result.current.busyIds.has(second.id)).toBe(true);

    await act(async () => {
      pending.get(second.id)?.();
      await Promise.resolve();
    });
    expect(result.current.busyIds.size).toBe(0);
  });

  it("useVoiceRecorder stops the stream and releases the microphone if unmounted during getUserMedia", async () => {
    let resolveStream: ((value: unknown) => void) | undefined;
    const getUserMedia = vi.fn(
      () =>
        new Promise((resolve) => {
          resolveStream = resolve;
        }),
    );
    Object.defineProperty(navigator, "mediaDevices", { value: { getUserMedia }, configurable: true });
    vi.stubGlobal(
      "MediaRecorder",
      class extends EventTarget {
        static isTypeSupported = (mime: string) => mime === "audio/mp4;codecs=mp4a.40.2";
        state = "inactive";
        start() {
          this.state = "recording";
        }
        stop() {
          this.state = "inactive";
        }
      },
    );
    const api = new MockApi();
    const { result, unmount } = renderHook(() =>
      useVoiceRecorder({ api, chatId: INBOX_ID, replyToId: null, onSent: vi.fn() }),
    );
    act(() => {
      result.current.start();
    });
    await act(async () => {
      await Promise.resolve();
    });
    expect(api.microphoneHolder).toBe("main");
    unmount();

    const track = { stop: vi.fn() };
    await act(async () => {
      resolveStream?.({ getTracks: () => [track], getAudioTracks: () => [track] });
      await Promise.resolve();
      await Promise.resolve();
    });
    expect(track.stop).toHaveBeenCalledTimes(1);
    expect(api.microphoneHolder).toBeNull();
  });
});
