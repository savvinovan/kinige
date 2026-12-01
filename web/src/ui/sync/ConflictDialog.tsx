import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { errorCode, type KinigeApi } from "../../api/KinigeApi";
import type { ConflictVersion } from "../../api/generated/ConflictVersion";
import type { ErrorCode } from "../../api/generated/ErrorCode";
import { Button } from "../controls/Button";
import { Modal } from "../settings/Modal";
import { StatusNote } from "../settings/StatusNote";
import "./sync.css";

export function ConflictDialog({ api, id, onClose }: { api: KinigeApi; id: string; onClose: () => void }) {
  const { t } = useTranslation();
  const [items, setItems] = useState<ConflictVersion[]>([]);
  const [next, setNext] = useState<string | null>(null);
  const [busy, setBusy] = useState(true);
  const [error, setError] = useState<ErrorCode | null>(null);

  useEffect(() => {
    let active = true;
    void api.syncListConflicts(id).then((page) => {
      if (active) {
        setItems(page.versions);
        setNext(page.next);
      }
    }).catch((reason: unknown) => {
      if (active) setError(errorCode(reason));
    }).finally(() => {
      if (active) setBusy(false);
    });
    return () => { active = false; };
  }, [api, id]);

  const more = async () => {
    if (busy || !next) return;
    setBusy(true);
    setError(null);
    try {
      const page = await api.syncListConflicts(id, next);
      setItems((previous) => [...previous, ...page.versions]);
      setNext(page.next);
    } catch (reason) {
      setError(errorCode(reason));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Modal title={t("sync.conflicts.title")} closeLabel={t("common.close")} onClose={onClose}>
      <div className="sync-account" aria-busy={busy}>
        {busy ? <StatusNote icon="info" tone="quiet" role="status">{t("sync.conflicts.loading")}</StatusNote> : null}
        {!busy && !error && items.length === 0 && next === null ? <p>{t("sync.conflicts.empty")}</p> : null}
        {items.length ? (
          <ul className="sync-account__found">
            {items.map((version) => (
              <li key={version.id}>
                {version.kind === "text" ? (
                  <p className="sync-account__version">{version.markdown}</p>
                ) : (
                  <p className="sync-account__identity">
                    {t("sync.conflicts.placement", {
                      chat: version.chatTitle === null ? t("sync.conflicts.missingChat") : version.chatTitle || t("chat.inbox"),
                      date: version.journalDate,
                    })}
                  </p>
                )}
              </li>
            ))}
          </ul>
        ) : null}
        {next ? <Button variant="secondary" disabled={busy} onClick={() => void more()}>{t("sync.quarantine.more")}</Button> : null}
        {error ? <StatusNote icon="alert" tone="error" role="alert">{t(`error.${error}`)}</StatusNote> : null}
      </div>
    </Modal>
  );
}
