import { useState, type FormEvent } from "react";
import { useTranslation } from "react-i18next";
import { type KinigeApi, errorCode } from "../../api/KinigeApi";
import type { ErrorCode } from "../../api/generated/ErrorCode";
import type { SyncView } from "../../api/generated/SyncView";
import { Button } from "../controls/Button";
import { TextField } from "../controls/TextField";
import { Modal } from "../settings/Modal";
import { StatusNote } from "../settings/StatusNote";
import { RecoveryWordsDialog } from "./RecoveryWordsDialog";
import "./sync.css";

interface Props {
  api: KinigeApi;
  view: SyncView;
  onStatus: (status: SyncView) => void;
  onClose: () => void;
}

export function SyncAccountDialog({ api, view, onStatus, onClose }: Props) {
  const { t } = useTranslation();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<ErrorCode | null>(null);
  const [reissue, setReissue] = useState(false);
  const credentials = view.status === "local" || view.status === "loginRequired";
  const unavailable = view.status === "blocked" || view.status === "clockSkew" || view.status === "updateRequired";

  const login = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    if (busy) return;
    setBusy(true);
    setError(null);
    const values = new FormData(event.currentTarget);
    const password = event.currentTarget.elements.namedItem("password");
    if (password instanceof HTMLInputElement) password.value = "";
    try {
      onStatus(await api.syncLogin(
        String(values.get("server") ?? ""),
        String(values.get("login") ?? ""),
        String(values.get("password") ?? ""),
      ));
    } catch (reason) {
      setError(errorCode(reason));
    } finally {
      setBusy(false);
    }
  };

  return (
    <>
    <Modal title={t("profile.sync")} closeLabel={t("common.close")} onClose={onClose} closable={!busy}>
      <div className="sync-account">
        <StatusNote icon={unavailable ? "alert" : "info"} tone={unavailable ? "error" : "quiet"} role="status">
          {busy ? t("sync.signingIn") : t(`sync.status.${view.status}`)}
        </StatusNote>
        {view.fileCredentials ? <StatusNote icon="alert" tone="quiet">{t("sync.fileCredentials")}</StatusNote> : null}
        {credentials ? (
          <form className="sync-account__form" onSubmit={(event) => void login(event)}>
            <TextField name="server" label={t("sync.server")} caption={t("sync.server")} defaultValue={view.server ?? ""} type="url" autoComplete="url" maxLength={1024} required disabled={busy} />
            <TextField name="login" label={t("sync.login")} caption={t("sync.login")} defaultValue={view.login ?? ""} autoComplete="username" maxLength={254} required disabled={busy} />
            <TextField name="password" label={t("sync.password")} caption={t("sync.password")} type="password" autoComplete="current-password" required disabled={busy} />
            <Button variant="secondary" type="submit" disabled={busy}>
              {busy ? t("sync.signingIn") : t("sync.signIn")}
            </Button>
          </form>
        ) : (
          <>
            {view.login ? <p className="sync-account__identity">{view.login}</p> : null}
            {view.server ? <p className="sync-account__identity">{view.server}</p> : null}
            {view.status === "current" || view.status === "offline" ? (
              <Button variant="secondary" onClick={() => {
                setError(null);
                void api.syncNow().catch((reason: unknown) => setError(errorCode(reason)));
              }}>{t("sync.now")}</Button>
            ) : null}
            {view.login && !unavailable ? (
              <Button variant="secondary" onClick={() => setReissue(true)}>{t("sync.words.title")}</Button>
            ) : null}
          </>
        )}
        {error ? <StatusNote icon="alert" tone="error" role="alert">{t(`error.${error}`)}</StatusNote> : null}
        <p className="sync-account__privacy">{t("sync.privacy")}</p>
      </div>
    </Modal>
    {reissue ? <RecoveryWordsDialog api={api} onClose={() => setReissue(false)} /> : null}
    </>
  );
}
