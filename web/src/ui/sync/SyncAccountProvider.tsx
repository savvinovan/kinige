import { useCallback, useEffect, useMemo, useState, type ReactNode } from "react";
import type { KinigeApi } from "../../api/KinigeApi";
import type { SyncView } from "../../api/generated/SyncView";
import { AccountContext } from "./accountContext";
import { SyncAccountDialog } from "./SyncAccountDialog";

const LOCAL: SyncView = { status: "local", server: null, login: null, fileCredentials: false };

export function SyncAccountProvider({ api, children }: { api: KinigeApi; children: ReactNode }) {
  const [view, setView] = useState(LOCAL);
  const [show, setShow] = useState(false);
  const open = useCallback(() => setShow(true), []);
  const context = useMemo(() => ({ open, status: view.status }), [open, view.status]);

  useEffect(() => {
    let closed = false;
    let off: (() => void) | undefined;
    const refresh = () => {
      if (closed) return;
      void api.syncStatus().then((next) => {
        if (!closed) setView(next);
      }).catch(() => undefined);
    };
    void api.onSyncStatusChanged(refresh).then((unsubscribe) => {
      if (closed) unsubscribe();
      else off = unsubscribe;
    }).finally(refresh).catch(() => undefined);
    return () => {
      closed = true;
      off?.();
    };
  }, [api]);

  return (
    <AccountContext.Provider value={context}>
      {children}
      {show ? <SyncAccountDialog api={api} view={view} onStatus={setView} onClose={() => setShow(false)} /> : null}
    </AccountContext.Provider>
  );
}
