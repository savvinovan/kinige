/**
 * Single shared `ResizeObserver` across the document (KINIG-47): avoids creating one observer per message plate in a
 * 200–2000 entry feed while still respecting `vi.stubGlobal("ResizeObserver", ...)` in tests.
 */

type Listener = () => void;

let activeCtor: typeof ResizeObserver | undefined;
let shared: ResizeObserver | null = null;
let listeners = new Map<Element, Set<Listener>>();

function ensureObserver(): ResizeObserver | null {
  if (typeof ResizeObserver === "undefined") return null;
  if (shared && activeCtor === ResizeObserver) return shared;
  shared?.disconnect();
  activeCtor = ResizeObserver;
  listeners = new Map();
  shared = new ResizeObserver((entries) => {
    const callbacks = new Set<Listener>();
    if (entries && typeof entries[Symbol.iterator] === "function") {
      for (const entry of entries) {
        const set = listeners.get(entry.target);
        if (set) {
          for (const fn of set) callbacks.add(fn);
        }
      }
    } else {
      // Test stubs that invoke the callback without entries notify all subscribed elements.
      for (const set of listeners.values()) {
        for (const fn of set) callbacks.add(fn);
      }
    }
    for (const fn of callbacks) fn();
  });
  return shared;
}

/** Subscribes `cb` to resize notifications on `elements`; returns a cleanup function. */
export function observeResize(elements: readonly Element[], cb: Listener): () => void {
  const observer = ensureObserver();
  if (!observer) return () => undefined;
  const targets = Array.from(new Set(elements));
  for (const el of targets) {
    let set = listeners.get(el);
    if (!set) {
      set = new Set();
      listeners.set(el, set);
      observer.observe(el);
    }
    set.add(cb);
  }
  return () => {
    for (const el of targets) {
      const set = listeners.get(el);
      if (!set) continue;
      set.delete(cb);
      if (set.size === 0) {
        listeners.delete(el);
        observer.unobserve(el);
      }
    }
    if (listeners.size === 0 && shared === observer) {
      observer.disconnect();
      shared = null;
    }
  };
}
