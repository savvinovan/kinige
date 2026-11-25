import { useEffect, useState, type RefObject } from "react";
import { useTranslation } from "react-i18next";
import { errorCode, type KinigeApi } from "../../api/KinigeApi";
import type { ErrorCode } from "../../api/generated/ErrorCode";
import type { QuarantineCursor } from "../../api/generated/QuarantineCursor";
import type { QuarantineEntry } from "../../api/generated/QuarantineEntry";
import { Button } from "../controls/Button";
import { Modal } from "../settings/Modal";
import { StatusNote } from "../settings/StatusNote";
import "./sync.css";

const nextPage = (entries: QuarantineEntry[]) => entries.length === 50 ? entries.at(-1)?.cursor ?? null : null;

export function QuarantineDialog({ api, onClose, returnFocusRef }: {
  api: KinigeApi;
  onClose: () => void;
  returnFocusRef?: RefObject<HTMLElement | null>;
}) {
  const { t } = useTranslation();
  const [items, setItems] = useState<QuarantineEntry[]>([]);
  const [next, setNext] = useState<QuarantineCursor | null>(null);
  const [busy, setBusy] = useState<"loading" | "restoring" | "discarding" | null>("loading");
  const [error, setError] = useState<ErrorCode | null>(null);
  const [confirm, setConfirm] = useState<string | null>(null);
  const [notice, setNotice] = useState<"restored" | "discarded" | null>(null);

  useEffect(() => {
    let active = true;
    void api.syncListQuarantine().then((entries) => {
      if (active) {
        setItems(entries);
        setNext(nextPage(entries));
      }
    }).catch((reason: unknown) => {
      if (active) setError(errorCode(reason));
    }).finally(() => {
      if (active) setBusy(null);
    });
    return () => { active = false; };
  }, [api]);

  const run = async (status: NonNullable<typeof busy>, operation: () => Promise<void>) => {
    if (busy) return;
    setBusy(status);
    setError(null);
    setNotice(null);
    try {
      await operation();
    } catch (reason) {
      setError(errorCode(reason));
    } finally {
      setBusy(null);
    }
  };

  const more = () => {
    if (!next) return;
    void run("loading", async () => {
      const entries = await api.syncListQuarantine(next);
      setItems((existing) => [...existing, ...entries]);
      setNext(nextPage(entries));
    });
  };

  const resolve = (id: string, discard: boolean) => void run(discard ? "discarding" : "restoring", async () => {
    if (discard) await api.syncDiscardQuarantine(id);
    else await api.syncRestoreQuarantine(id);
    setItems((existing) => existing.filter((entry) => entry.cursor.id !== id));
    setConfirm(null);
    setNotice(discard ? "discarded" : "restored");
  });

  return (
    <Modal title={t("sync.quarantine.title")} closeLabel={t("common.close")} onClose={onClose} closable={!busy} returnFocusRef={returnFocusRef}>
      <div className="sync-account" aria-busy={!!busy}>
        {busy ? <StatusNote icon="info" tone="quiet" role="status">{t(`sync.quarantine.${busy}`)}</StatusNote> : null}
        {!busy && !error && items.length === 0 && !next ? (
          <p className="sync-account__privacy">{t("sync.quarantine.empty")}</p>
        ) : null}
        {items.length ? (
          <ul className="sync-account__found">
            {items.map((entry) => (
              <li key={entry.cursor.id}>
                <p className="sync-account__identity">{entry.label ?? t(`sync.quarantine.entity.${entry.entity}`)}</p>
                <p className="sync-account__privacy">
                  {t(entry.canRestore && entry.reason === "stale" ? "sync.quarantine.stale"
                    : entry.canRestore ? "sync.quarantine.purged" : "sync.quarantine.unreadable")}
                </p>
                {confirm === entry.cursor.id ? (
                  <>
                    <StatusNote icon="alert" tone="error">{t("sync.quarantine.discardWarning")}</StatusNote>
                    <div className="sync-account__found-actions">
                      <Button variant="secondary" disabled={!!busy} onClick={() => setConfirm(null)}>{t("sync.quarantine.keep")}</Button>
                      <Button variant="secondary" disabled={!!busy} onClick={() => resolve(entry.cursor.id, true)}>{t("sync.quarantine.confirmDiscard")}</Button>
                    </div>
                  </>
                ) : (
                  <div className="sync-account__found-actions">
                    {entry.canRestore ? <Button variant="secondary" disabled={!!busy} onClick={() => resolve(entry.cursor.id, false)}>{t("sync.quarantine.syncCopy")}</Button> : null}
                    <Button variant="secondary" disabled={!!busy} onClick={() => setConfirm(entry.cursor.id)}>{t("sync.quarantine.discard")}</Button>
                  </div>
                )}
              </li>
            ))}
          </ul>
        ) : null}
        {next ? <Button variant="secondary" disabled={!!busy} onClick={more}>{t("sync.quarantine.more")}</Button> : null}
        {notice ? <StatusNote icon="info" tone="quiet" role="status">{t(`sync.quarantine.${notice}`)}</StatusNote> : null}
        {error ? <StatusNote icon="alert" tone="error" role="alert">{t(`error.${error}`)}</StatusNote> : null}
      </div>
    </Modal>
  );
}
