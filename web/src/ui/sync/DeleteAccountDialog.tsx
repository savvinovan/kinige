import { useState, type FormEvent, type RefObject } from "react";
import { useTranslation } from "react-i18next";
import { errorCode, type KinigeApi } from "../../api/KinigeApi";
import type { ErrorCode } from "../../api/generated/ErrorCode";
import type { SyncView } from "../../api/generated/SyncView";
import { Button } from "../controls/Button";
import { TextField } from "../controls/TextField";
import { Modal } from "../settings/Modal";
import { StatusNote } from "../settings/StatusNote";

export function DeleteAccountDialog({ api, onDeleted, onClose, returnFocusRef }: {
  api: KinigeApi;
  onDeleted: (view: SyncView) => void;
  onClose: () => void;
  returnFocusRef: RefObject<HTMLElement | null>;
}) {
  const { t } = useTranslation();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<ErrorCode | null>(null);

  const submit = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    if (busy) return;
    const password = event.currentTarget.elements.namedItem("password");
    if (!(password instanceof HTMLInputElement)) return;
    const value = password.value;
    password.value = "";
    setError(null);
    setBusy(true);
    try {
      onDeleted(await api.syncDeleteAccount(value));
    } catch (reason) {
      setError(errorCode(reason));
      setBusy(false);
    }
  };

  return (
    <Modal title={t("sync.deleteAccount.title")} closeLabel={t("common.close")} onClose={onClose} closable={!busy} returnFocusRef={returnFocusRef}>
      <div className="sync-account">
        <StatusNote icon="alert" tone="error">{t("sync.deleteAccount.warning")}</StatusNote>
        <p className="sync-account__privacy">{t("sync.deleteAccount.retention")}</p>
        <form className="sync-account__form" onSubmit={(event) => void submit(event)}>
          <TextField name="password" label={t("sync.password")} caption={t("sync.password")} type="password" autoComplete="current-password" required disabled={busy} />
          <Button variant="secondary" type="submit" disabled={busy}>
            {busy ? t("sync.deleteAccount.working") : t("sync.deleteAccount.confirm")}
          </Button>
        </form>
        {busy ? <StatusNote icon="info" tone="quiet" role="status">{t("sync.deleteAccount.working")}</StatusNote> : null}
        {error ? <StatusNote icon="alert" tone="error" role="alert">{t(`error.${error}`)}</StatusNote> : null}
      </div>
    </Modal>
  );
}
