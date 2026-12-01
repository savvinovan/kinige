import { useEffect, useRef, useState, type FormEvent } from "react";
import { useTranslation } from "react-i18next";
import { type KinigeApi, errorCode } from "../../api/KinigeApi";
import type { ErrorCode } from "../../api/generated/ErrorCode";
import type { CredentialOptions } from "../../api/generated/CredentialOptions";
import type { SyncView } from "../../api/generated/SyncView";
import { Button } from "../controls/Button";
import { TextField } from "../controls/TextField";
import { Modal } from "../settings/Modal";
import { StatusNote } from "../settings/StatusNote";
import { CredentialDialog, modeForStage } from "./CredentialDialog";
import type { CredentialMode } from "./CredentialForms";
import { DeleteAccountDialog } from "./DeleteAccountDialog";
import { QuarantineDialog } from "./QuarantineDialog";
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
  const [busy, setBusy] = useState<"login" | "logout" | null>(null);
  const [error, setError] = useState<ErrorCode | null>(null);
  const [operation, setOperation] = useState<"reissue" | "delete" | "quarantine" | null>(null);
  const [credentialOptions, setCredentialOptions] = useState<CredentialOptions | null>(null);
  const [credentialMode, setCredentialMode] = useState<CredentialMode | null>(null);
  const [credentialError, setCredentialError] = useState<ErrorCode | null>(null);
  const deleteButton = useRef<HTMLButtonElement>(null);
  const quarantineButton = useRef<HTMLButtonElement>(null);
  const credentials = view.status === "local" || view.status === "loginRequired";
  const unavailable = view.status === "blocked" || view.status === "clockSkew" || view.status === "updateRequired";
  const accountActions = view.login && !credentials && view.status !== "deleted" && !unavailable;
  const pending = credentialOptions?.pending;
  const pendingMode = pending ? modeForStage(pending.stage) : null;

  const [refreshTick, setRefreshTick] = useState(0);
  useEffect(() => {
    if (operation === "reissue") return;
    let active = true;
    void api.syncCredentials.status().then((options) => {
      if (active) {
        setCredentialError(null);
        setCredentialOptions(options);
      }
    }).catch((reason: unknown) => {
      if (active) setCredentialError(errorCode(reason));
    });
    return () => { active = false; };
  }, [api, operation, view.status, refreshTick]);

  const login = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    if (busy) return;
    setBusy("login");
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
      setRefreshTick((n) => n + 1);
    } catch (reason) {
      setError(errorCode(reason));
    } finally {
      setBusy(null);
    }
  };

  const logout = async () => {
    if (busy) return;
    setBusy("logout");
    setError(null);
    try {
      onStatus(await api.syncSignOut());
      setRefreshTick((n) => n + 1);
    } catch (reason) {
      setError(errorCode(reason));
    } finally {
      setBusy(null);
    }
  };
  const closeOperation = () => setOperation(null);

  return (
    <>
    <Modal title={t("profile.sync")} closeLabel={t("common.close")} onClose={onClose} closable={!busy}>
      <div className="sync-account">
        <StatusNote icon={unavailable ? "alert" : "info"} tone={unavailable ? "error" : "quiet"} role="status">
          {busy === "login" ? t("sync.signingIn") : busy === "logout" ? t("sync.signingOut") : t(`sync.status.${view.status}`)}
        </StatusNote>
        {view.fileCredentials ? <StatusNote icon="alert" tone="quiet">{t("sync.fileCredentials")}</StatusNote> : null}
        {pendingMode ? (
          <Button variant="secondary" disabled={!!busy} onClick={() => setCredentialMode(pendingMode)}>
            {t(`sync.credentials.resume.${pendingMode}`)}
          </Button>
        ) : pending?.stage === "reissue" ? (
          <Button variant="secondary" disabled={!!busy} onClick={() => setOperation("reissue")}>
            {t("sync.words.title")}
          </Button>
        ) : null}
        {credentials && (!pendingMode || pending?.stage === "changePassword") ? (
          <form className="sync-account__form" onSubmit={(event) => void login(event)}>
            <TextField name="server" label={t("sync.server")} caption={t("sync.server")} defaultValue={view.server ?? ""} type="url" autoComplete="url" maxLength={1024} required disabled={!!busy} />
            <TextField name="login" label={t("sync.login")} caption={t("sync.login")} defaultValue={view.login ?? ""} autoComplete="username" maxLength={254} required disabled={!!busy} />
            <TextField name="password" label={t("sync.password")} caption={t("sync.password")} type="password" autoComplete="current-password" required disabled={!!busy} />
            <Button variant="secondary" type="submit" disabled={!!busy}>
              {busy ? t("sync.signingIn") : t("sync.signIn")}
            </Button>
          </form>
        ) : (
          <>
            {view.login ? <p className="sync-account__identity">{view.login}</p> : null}
            {view.server ? <p className="sync-account__identity">{view.server}</p> : null}
            {["current", "offline", "blocked", "mediaQuota", "mediaUnavailable", "clockWarning", "clockBehind", "clockSkew"].includes(view.status) ? (
              <Button variant="secondary" disabled={!!busy} onClick={() => {
                setError(null);
                void api.syncNow().catch((reason: unknown) => setError(errorCode(reason)));
              }}>{t("sync.now")}</Button>
            ) : null}
            {accountActions && !pendingMode ? (
              <>
                {credentialOptions && !pending ? (
                  <Button variant="secondary" disabled={!!busy} onClick={() => setCredentialMode("change")}>{t("sync.credentials.change")}</Button>
                ) : null}
                <Button variant="secondary" disabled={!!busy} onClick={() => setOperation("reissue")}>{t("sync.words.title")}</Button>
                <Button variant="secondary" disabled={!!busy} onClick={() => void logout()}>{t("sync.signOut")}</Button>
                <Button ref={deleteButton} variant="secondary" disabled={!!busy} onClick={() => setOperation("delete")}>{t("sync.deleteAccount.title")}</Button>
              </>
            ) : null}
          </>
        )}
        {credentials && credentialOptions && !pending ? (
          <div className="sync-account__found-actions">
            {view.status === "local" ? (
              <Button variant="secondary" disabled={!!busy} onClick={() => setCredentialMode("register")}>{t("sync.credentials.register")}</Button>
            ) : null}
            <Button variant="secondary" disabled={!!busy} onClick={() => setCredentialMode("recover")}>{t("sync.credentials.recover")}</Button>
          </div>
        ) : null}
        {credentialError ? <StatusNote icon="alert" tone="error" role="alert">{t(`error.${credentialError}`)}</StatusNote> : null}
        {error ? <StatusNote icon="alert" tone="error" role="alert">{t(`error.${error}`)}</StatusNote> : null}
        {view.status !== "local" ? (
          <Button ref={quarantineButton} variant="secondary" disabled={!!busy} onClick={() => setOperation("quarantine")}>{t("sync.quarantine.title")}</Button>
        ) : null}
        <p className="sync-account__privacy">{t("sync.privacy")}</p>
      </div>
    </Modal>
    {credentialOptions && credentialMode ? (
      <CredentialDialog api={api} mode={credentialMode} view={view} options={credentialOptions} onOptions={setCredentialOptions}
        onFinished={onStatus} onClose={() => setCredentialMode(null)} />
    ) : null}
    {operation === "reissue" ? <RecoveryWordsDialog api={api} onClose={closeOperation} /> : null}
    {operation === "quarantine" ? <QuarantineDialog api={api} onClose={closeOperation} returnFocusRef={quarantineButton} /> : null}
    {operation === "delete" ? (
      <DeleteAccountDialog api={api} onClose={closeOperation} returnFocusRef={deleteButton} onDeleted={(next) => {
        onStatus(next);
        closeOperation();
      }} />
    ) : null}
    </>
  );
}
