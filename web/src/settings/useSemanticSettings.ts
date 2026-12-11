import { useCallback, useEffect, useState } from "react";
import { type KinigeApi, errorCode } from "../api/KinigeApi";
import type { ErrorCode } from "../api/generated/ErrorCode";
import type { SemanticIndexReport } from "../api/generated/SemanticIndexReport";
import type { SemanticModel } from "../api/generated/SemanticModel";
import type { SemanticStatus } from "../api/generated/SemanticStatus";
import { NO_SEMANTIC_CONTROLS, type SemanticControls } from "../ui/prefs/pages/SemanticPage";

/** Settings-window controller for opt-in semantic search (slice 17). Never triggers keychain reads until user acts. */
export function useSemanticSettings(api: KinigeApi, active: boolean): SemanticControls {
  const sem = api.semanticSettings;
  const [status, setStatus] = useState<SemanticStatus | null>(null);
  const [busy, setBusy] = useState(false);
  const [rebuilding, setRebuilding] = useState(false);
  const [error, setError] = useState<ErrorCode | null>(null);
  const [lastReport, setLastReport] = useState<SemanticIndexReport | null>(null);
  const [clearedNotice, setClearedNotice] = useState(false);

  const reload = useCallback(async () => {
    if (!sem) return;
    try {
      setStatus(await sem.getSemanticStatus());
    } catch (reason: unknown) {
      setError(errorCode(reason));
    }
  }, [sem]);

  useEffect(() => {
    if (!active || !sem) return;
    let live = true;
    void sem
      .getSemanticStatus()
      .then((fresh) => {
        if (live) setStatus(fresh);
      })
      .catch((reason: unknown) => {
        if (live) setError(errorCode(reason));
      });
    return () => {
      live = false;
    };
  }, [active, sem]);

  if (!sem) return NO_SEMANTIC_CONTROLS;

  const run = (fn: () => Promise<void>) => {
    setBusy(true);
    setError(null);
    setClearedNotice(false);
    void fn()
      .then(() => reload())
      .catch((reason: unknown) => setError(errorCode(reason)))
      .finally(() => setBusy(false));
  };

  return {
    status,
    busy,
    rebuilding,
    error,
    lastReport,
    clearedNotice,
    onToggle: (enabled: boolean) => run(() => sem.setSemanticSearch(enabled)),
    onModelChange: (model: SemanticModel) =>
      run(() => {
        setLastReport(null);
        return sem.setSemanticModel(model);
      }),
    onSaveKey: (key: string) => run(() => sem.setOpenrouterKey(key)),
    onClearKey: () =>
      run(() => {
        setLastReport(null);
        return sem.clearOpenrouterKey();
      }),
    onRebuild: () => {
      setRebuilding(true);
      setError(null);
      setLastReport(null);
      setClearedNotice(false);
      void sem
        .rebuildSemanticIndex()
        .then((report) => {
          setLastReport(report);
          return reload();
        })
        .catch((reason: unknown) => setError(errorCode(reason)))
        .finally(() => setRebuilding(false));
    },
    onClearIndex: () =>
      run(async () => {
        await sem.clearSemanticIndex();
        setLastReport(null);
        setClearedNotice(true);
      }),
  };
}
