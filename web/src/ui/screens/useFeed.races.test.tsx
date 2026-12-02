import { act, renderHook, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { INBOX_ID } from "../../api/KinigeApi";
import { MockApi } from "../../api/MockApi";
import type { MessagePage } from "../../api/generated/MessagePage";
import type { MessageView } from "../../api/generated/MessageView";
import { useFeed } from "./useFeed";

function msg(id: string, createdAt: number, body = id): MessageView {
  return {
    id,
    chatId: INBOX_ID,
    bodyMd: body,
    journalDate: "2026-10-21",
    createdAt,
    createdTz: "UTC",
    isTask: false,
    taskDoneAt: null,
    favoriteAt: null,
    tags: [],
    readOnly: false,
    origin: "user",
    replyTo: null,
    attachments: [],
    reactions: [],
    reactionKeysHad: [],
    reactionKeyCount: 0,
    reactionLiveCount: 0,
  };
}

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

describe("useFeed races (KINIG-48)", () => {
  it("allows loadOlder and loadNewer to run concurrently without blocking each other", async () => {
    const api = new MockApi();
    const olderReq = deferred<MessagePage>();
    const newerReq = deferred<MessagePage>();
    const initial: MessagePage = {
      messages: [msg("m2", 200)],
      older: { journalDate: "2026-10-21", createdAt: 200, id: "m2" },
      newer: { journalDate: "2026-10-21", createdAt: 200, id: "m2" },
      today: "2026-10-21",
    };

    const listSpy = vi.spyOn(api, "listMessages").mockImplementation((_chatId, opts) => {
      if (opts?.before) return olderReq.promise;
      if (opts?.after) return newerReq.promise;
      return Promise.resolve(initial);
    });

    const { result } = renderHook(() =>
      useFeed({
        api,
        chatId: INBOX_ID,
        tag: null,
        refreshChats: async () => undefined,
        onError: vi.fn(),
        onTag: vi.fn(),
      }),
    );

    await waitFor(() => expect(result.current.loaded).toBe(true));

    act(() => {
      result.current.paging.onLoadOlder();
      result.current.paging.onLoadNewer();
    });

    // Both edge requests must be dispatched in parallel.
    expect(listSpy).toHaveBeenCalledTimes(3);

    await act(async () => {
      olderReq.resolve({ messages: [msg("m1", 100)], older: null, newer: null, today: "2026-10-21" });
      newerReq.resolve({ messages: [msg("m3", 300)], older: null, newer: null, today: "2026-10-21" });
    });

    await waitFor(() => expect(result.current.messages.map((m) => m.id)).toEqual(["m1", "m2", "m3"]));
    expect(result.current.paging.hasOlder).toBe(false);
    expect(result.current.paging.hasNewer).toBe(false);
  });

  it("drops an older overlapping restart reply when a newer restart finishes first", async () => {
    const api = new MockApi();
    const firstRestart = deferred<MessagePage>();
    const secondRestart = deferred<MessagePage>();
    let call = 0;

    vi.spyOn(api, "listMessages").mockImplementation(() => {
      call += 1;
      if (call === 1) {
        return Promise.resolve({ messages: [msg("m0", 10)], older: null, newer: null, today: "2026-10-21" });
      }
      if (call === 2) return firstRestart.promise;
      return secondRestart.promise;
    });

    const { result } = renderHook(() =>
      useFeed({
        api,
        chatId: INBOX_ID,
        tag: null,
        refreshChats: async () => undefined,
        onError: vi.fn(),
        onTag: vi.fn(),
      }),
    );

    await waitFor(() => expect(result.current.loaded).toBe(true));

    let r1!: Promise<void>;
    let r2!: Promise<void>;
    act(() => {
      r1 = result.current.restart();
      r2 = result.current.restart();
    });

    await act(async () => {
      secondRestart.resolve({ messages: [msg("fresh", 30)], older: null, newer: null, today: "2026-10-21" });
      await r2;
    });
    expect(result.current.messages.map((m) => m.id)).toEqual(["fresh"]);

    // Late arrival of the earlier restart must NOT overwrite `fresh`.
    await act(async () => {
      firstRestart.resolve({ messages: [msg("stale", 20)], older: null, newer: null, today: "2026-10-21" });
      await r1;
    });
    expect(result.current.messages.map((m) => m.id)).toEqual(["fresh"]);
  });

  it("drops a stale background refreshLoaded reply when a restart happens while it is in flight", async () => {
    const api = new MockApi();
    const staleRefresh = deferred<MessagePage>();
    const freshRestart = deferred<MessagePage>();
    let call = 0;

    vi.spyOn(api, "listMessages").mockImplementation(() => {
      call += 1;
      if (call === 1) {
        return Promise.resolve({ messages: [msg("m0", 10)], older: null, newer: null, today: "2026-10-21" });
      }
      if (call === 2) return staleRefresh.promise;
      return freshRestart.promise;
    });

    const { result } = renderHook(() =>
      useFeed({
        api,
        chatId: INBOX_ID,
        tag: null,
        refreshChats: async () => undefined,
        onError: vi.fn(),
        onTag: vi.fn(),
      }),
    );

    await waitFor(() => expect(result.current.loaded).toBe(true));

    // Trigger background reload(), then restart() before reload() settles.
    let reloadDone!: Promise<void>;
    let restartDone!: Promise<void>;
    act(() => {
      reloadDone = result.current.reload();
      restartDone = result.current.restart();
    });

    await act(async () => {
      freshRestart.resolve({ messages: [msg("fresh", 40)], older: null, newer: null, today: "2026-10-21" });
      await restartDone;
    });
    expect(result.current.messages.map((m) => m.id)).toEqual(["fresh"]);

    await act(async () => {
      staleRefresh.resolve({ messages: [msg("stale-refresh", 25)], older: null, newer: null, today: "2026-10-21" });
      await reloadDone;
    });
    expect(result.current.messages.map((m) => m.id)).toEqual(["fresh"]);
  });
});
