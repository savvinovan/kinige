import { describe, expect, it, vi } from "vitest";
import { observeResize } from "./sharedResizeObserver";

describe("sharedResizeObserver (KINIG-47)", () => {
  it("shares a single ResizeObserver across 200 elements and unobserves cleanly", () => {
    let instances = 0;
    let trigger!: (entries: { target: Element }[]) => void;
    const observed = new Set<Element>();

    class FakeResizeObserver {
      constructor(cb: (entries: { target: Element }[]) => void) {
        instances += 1;
        trigger = cb;
      }
      observe(el: Element) {
        observed.add(el);
      }
      unobserve(el: Element) {
        observed.delete(el);
      }
      disconnect() {
        observed.clear();
      }
    }

    vi.stubGlobal("ResizeObserver", FakeResizeObserver);
    try {
      const parent = document.createElement("div");
      const cleanups: (() => void)[] = [];
      const hits = vi.fn();
      for (let i = 0; i < 200; i += 1) {
        const el = document.createElement("div");
        cleanups.push(observeResize([parent, el], hits));
      }
      expect(instances).toBe(1);
      expect(observed.size).toBe(201);

      trigger([{ target: parent }]);
      expect(hits).toHaveBeenCalledTimes(1); // deduplicated per frame across callbacks

      for (const off of cleanups) off();
      expect(observed.size).toBe(0);
    } finally {
      vi.unstubAllGlobals();
    }
  });
});
