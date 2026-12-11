import { useCallback, useEffect, useRef, useState } from "react";
import { type KinigeApi, errorCode } from "../../api/KinigeApi";
import type { ErrorCode } from "../../api/generated/ErrorCode";
import type { TrashItem } from "../../api/generated/TrashItem";
import type { TrashedChat } from "../../api/generated/TrashedChat";

interface UseTrashOptions {
  api: KinigeApi;
  /** The trash is open instead of a chat (`selected === null`): the list is read on opening. */
  open: boolean;
  /** Chat and trash counters after an entry changes. */
  refreshChats: () => Promise<void>;
  /** Slice 6: a restored entry is a live entry again, so the forest has to be read again. */
  onRestored?: () => void;
}

/** Trash (slice 3): the list of entries kept for 30 days, "Restore" and "Delete forever" (confirmation is in `TrashView`). */
export function useTrash({ api, open, refreshChats, onRestored }: UseTrashOptions) {
  const [items, setItems] = useState<TrashItem[]>([]);
  const [trashedChats, setTrashedChats] = useState<TrashedChat[]>([]);
  const [busyIds, setBusyIds] = useState<ReadonlySet<string>>(() => new Set());
  const busyRef = useRef<Set<string>>(new Set());
  const [busyChatIds, setBusyChatIds] = useState<ReadonlySet<string>>(() => new Set());
  const busyChatRef = useRef<Set<string>>(new Set());
  const [error, setError] = useState<ErrorCode | null>(null);

  useEffect(() => {
    if (!open) return;
    let live = true;
    void Promise.all([
      api.listTrash(),
      api.feedExtras ? api.feedExtras.listTrashedChats() : Promise.resolve<TrashedChat[]>([]),
    ])
      .then(([list, chats]) => {
        if (!live) return;
        setItems(list);
        setTrashedChats(chats);
      })
      .catch((reason: unknown) => live && setError(errorCode(reason)));
    return () => {
      live = false;
    };
  }, [api, open]);

  const remove = useCallback(
    (run: () => Promise<void>, id: string) => {
      if (busyRef.current.has(id)) return;
      busyRef.current.add(id);
      setBusyIds(new Set(busyRef.current));
      run()
        .then(() => {
          setItems((list) => list.filter((item) => item.message.id !== id));
          return refreshChats();
        })
        .catch((reason: unknown) => setError(errorCode(reason)))
        .finally(() => {
          busyRef.current.delete(id);
          setBusyIds(new Set(busyRef.current));
        });
    },
    [refreshChats],
  );

  const restore = useCallback(
    (id: string) => remove(() => api.restoreMessage(id).then(() => onRestored?.()), id),
    [api, remove, onRestored],
  );
  const purge = useCallback((id: string) => remove(() => api.purgeMessage(id), id), [api, remove]);

  const removeChat = useCallback(
    (run: () => Promise<void>, id: string) => {
      if (busyChatRef.current.has(id)) return;
      busyChatRef.current.add(id);
      setBusyChatIds(new Set(busyChatRef.current));
      run()
        .then(() => {
          setTrashedChats((list) => list.filter((chat) => chat.id !== id));
          return refreshChats();
        })
        .catch((reason: unknown) => setError(errorCode(reason)))
        .finally(() => {
          busyChatRef.current.delete(id);
          setBusyChatIds(new Set(busyChatRef.current));
        });
    },
    [refreshChats],
  );

  const restoreChat = useCallback(
    (id: string) => removeChat(() => api.feedExtras.restoreChat(id).then(() => onRestored?.()), id),
    [api, removeChat, onRestored],
  );
  const purgeChat = useCallback(
    (id: string) => removeChat(() => api.feedExtras.purgeChat(id).then(() => onRestored?.()), id),
    [api, removeChat, onRestored],
  );

  const clearError = useCallback(() => setError(null), []);
  const busyId = busyIds.values().next().value ?? null;

  return { items, trashedChats, busyId, busyIds, busyChatIds, error, restore, purge, restoreChat, purgeChat, clearError };
}
