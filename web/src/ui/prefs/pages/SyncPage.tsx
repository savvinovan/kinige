import { useEffect, useId, useRef, useState, type FormEvent } from "react";
import { useTranslation } from "react-i18next";
import { type KinigeApi, errorCode } from "../../../api/KinigeApi";
import type { CredentialOptions } from "../../../api/generated/CredentialOptions";
import type { ErrorCode } from "../../../api/generated/ErrorCode";
import type { SyncView } from "../../../api/generated/SyncView";
import { Button } from "../../controls/Button";
import { TextField } from "../../controls/TextField";
import { StatusNote } from "../../settings/StatusNote";
import "../../settings/settings.css";
import { CredentialDialog, modeForStage } from "../../sync/CredentialDialog";
import type { CredentialMode } from "../../sync/CredentialForms";
import { DeleteAccountDialog } from "../../sync/DeleteAccountDialog";
import { QuarantineDialog } from "../../sync/QuarantineDialog";
import { RecoveryWordsDialog } from "../../sync/RecoveryWordsDialog";
import "../../sync/sync.css";

export interface SyncControls {
  api: KinigeApi;
  view: SyncView;
  onStatus: (status: SyncView) => void;
}

/** "Account and sync" page inside the Settings window. Sub-flows (registration, recovery, reissue, delete, quarantine) open as modals over Settings. */
export function SyncPage({ api, view, onStatus }: SyncControls) {
  const { t } = useTranslation();
  const titleId = useId();
  const [busy, setBusy] = useState<"login" | "logout" | null>(null);
  const [error, setError] = useState<ErrorCode | null>(null);
  const [operation, setOperation] = useState<"reissue" | "delete" | "quarantine" | null>(null);
  const [credentialOptions, setCredentialOptions] = useState<CredentialOptions | null>(null);
  const [credentialMode, setCredentialMode] = useState<CredentialMode | null>(null);
  const [credentialError, setCredentialError] = useState<ErrorCode | null>(null);
  const [refreshTick, setRefreshTick] = useState(0);
  const deleteButton = useRef<HTMLButtonElement>(null);
  const quarantineButton = useRef<HTMLButtonElement>(null);

  const credentials = view.status === "local" || view.status === "loginRequired";
  const unavailable = view.status === "blocked" || view.status === "clockSkew" || view.status === "updateRequired";
  const accountActions = view.login && !credentials && view.status !== "deleted" && !unavailable;
  const pending = credentialOptions?.pending;
  const pendingMode = pending ? modeForStage(pending.stage) : null;

  useEffect(() => {
    if (operation === "reissue") return;
    let active = true;
    void api.syncCredentials
      .status()
      .then((options) => {
        if (active) {
          setCredentialError(null);
          setCredentialOptions(options);
        }
      })
      .catch((reason: unknown) => {
        if (active) setCredentialError(errorCode(reason));
      });
    return () => {
      active = false;
    };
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
      onStatus(
        await api.syncLogin(
          String(values.get("server") ?? ""),
          String(values.get("login") ?? ""),
          String(values.get("password") ?? ""),
        ),
      );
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
  const canSyncNow = ["current", "offline", "blocked", "mediaQuota", "mediaUnavailable", "clockWarning", "clockBehind", "clockSkew"].includes(view.status);

  return (
    <>
      <section className="prefs-page" aria-labelledby={titleId}>
        <h2 className="prefs-page__title" id={titleId}>
          {t("prefs.section.sync")}
        </h2>
        <div className="prefs-block">
          <StatusNote icon={unavailable ? "alert" : "info"} tone={unavailable ? "error" : "quiet"} role="status">
            {busy === "login" ? t("sync.signingIn") : busy === "logout" ? t("sync.signingOut") : t(`sync.status.${view.status}`)}
          </StatusNote>
          {view.fileCredentials ? <StatusNote icon="alert" tone="quiet">{t("sync.fileCredentials")}</StatusNote> : null}
          {pendingMode ? (
            <div className="sync-account__actions">
              <Button variant="secondary" disabled={!!busy} onClick={() => setCredentialMode(pendingMode)}>
                {t(`sync.credentials.resume.${pendingMode}`)}
              </Button>
            </div>
          ) : pending?.stage === "reissue" ? (
            <div className="sync-account__actions">
              <Button variant="secondary" disabled={!!busy} onClick={() => setOperation("reissue")}>
                {t("sync.words.title")}
              </Button>
            </div>
          ) : null}
          {credentials && (!pendingMode || pending?.stage === "changePassword") ? (
            <form className="sync-account__form" onSubmit={(event) => void login(event)}>
              <TextField name="server" label={t("sync.server")} caption={t("sync.server")} defaultValue={view.server ?? ""} type="url" autoComplete="url" maxLength={1024} required disabled={!!busy} />
              <TextField name="login" label={t("sync.login")} caption={t("sync.login")} defaultValue={view.login ?? ""} autoComplete="username" maxLength={254} required disabled={!!busy} />
              <TextField name="password" label={t("sync.password")} caption={t("sync.password")} type="password" autoComplete="current-password" required disabled={!!busy} />
              <div className="sync-account__actions">
                <Button variant="secondary" type="submit" disabled={!!busy}>
                  {busy ? t("sync.signingIn") : t("sync.signIn")}
                </Button>
                {credentialOptions && !pending ? (
                  <>
                    {view.status === "local" ? (
                      <Button variant="secondary" disabled={!!busy} onClick={() => setCredentialMode("register")}>{t("sync.credentials.register")}</Button>
                    ) : null}
                    <Button variant="secondary" disabled={!!busy} onClick={() => setCredentialMode("recover")}>{t("sync.credentials.recover")}</Button>
                  </>
                ) : null}
              </div>
            </form>
          ) : (
            <>
              {view.login ? <p className="sync-account__identity">{view.login}</p> : null}
              {view.server ? <p className="sync-account__identity sync-account__identity--secondary">{view.server}</p> : null}
              <div className="sync-account__actions">
                {canSyncNow ? (
                  <Button variant="secondary" disabled={!!busy} onClick={() => {
                    setError(null);
                    void api.syncNow().catch((reason: unknown) => setError(errorCode(reason)));
                  }}>
                    {t("sync.now")}
                  </Button>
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
              </div>
            </>
          )}
          {credentialError ? <StatusNote icon="alert" tone="error" role="alert">{t(`error.${credentialError}`)}</StatusNote> : null}
          {error ? <StatusNote icon="alert" tone="error" role="alert">{t(`error.${error}`)}</StatusNote> : null}
        </div>
        <div className="prefs-block">
          {view.status !== "local" ? (
            <div className="sync-account__actions">
              <Button ref={quarantineButton} variant="secondary" disabled={!!busy} onClick={() => setOperation("quarantine")}>
                {t("sync.quarantine.title")}
              </Button>
            </div>
          ) : null}
          <StatusNote icon="info" tone="quiet">
            {t("sync.privacy")}
          </StatusNote>
        </div>
      </section>
      {credentialOptions && credentialMode ? (
        <CredentialDialog
          api={api}
          mode={credentialMode}
          view={view}
          options={credentialOptions}
          onOptions={setCredentialOptions}
          onFinished={onStatus}
          onClose={() => setCredentialMode(null)}
        />
      ) : null}
      {operation === "reissue" ? <RecoveryWordsDialog api={api} onClose={closeOperation} /> : null}
      {operation === "quarantine" ? <QuarantineDialog api={api} onClose={closeOperation} returnFocusRef={quarantineButton} /> : null}
      {operation === "delete" ? (
        <DeleteAccountDialog
          api={api}
          onClose={closeOperation}
          returnFocusRef={deleteButton}
          onDeleted={(next) => {
            onStatus(next);
            closeOperation();
          }}
        />
      ) : null}
    </>
  );
}
