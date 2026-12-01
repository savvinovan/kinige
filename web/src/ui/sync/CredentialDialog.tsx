import { useState } from "react";
import { useTranslation } from "react-i18next";
import { errorCode, type KinigeApi } from "../../api/KinigeApi";
import type { CredentialAction } from "../../api/generated/CredentialAction";
import type { CredentialOptions } from "../../api/generated/CredentialOptions";
import type { ErrorCode } from "../../api/generated/ErrorCode";
import type { PendingCredentialStage } from "../../api/generated/PendingCredentialStage";
import type { SyncView } from "../../api/generated/SyncView";
import { Button } from "../controls/Button";
import { Modal } from "../settings/Modal";
import { StatusNote } from "../settings/StatusNote";
import {
  ConfirmRecoveryForm, PrepareCredentialsForm, RenewRegistrationForm, SettleCredentialsForm, type CredentialMode,
} from "./CredentialForms";

interface Props {
  api: KinigeApi;
  mode: CredentialMode;
  view: SyncView;
  options: CredentialOptions;
  onOptions: (options: CredentialOptions) => void;
  onFinished: (view: SyncView) => void;
  onClose: () => void;
}

export function modeForStage(stage: PendingCredentialStage): CredentialMode | null {
  if (stage === "reissue") return null;
  if (stage === "changePassword") return "change";
  return stage.startsWith("register") ? "register" : "recover";
}

export function CredentialDialog({ api, mode, view, options, onOptions, onFinished, onClose }: Props) {
  const { t } = useTranslation();
  const [words, setWords] = useState<string[]>([]);
  const [busy, setBusy] = useState(false);
  const [needPreviousWords, setNeedPreviousWords] = useState(false);
  const [error, setError] = useState<ErrorCode | null>(null);
  const [complete, setComplete] = useState<"changed" | "previous" | "registered" | "recovered" | null>(null);
  const stage = options.pending?.stage;
  const run = async (action: CredentialAction) => {
    if (busy) return;
    setBusy(true);
    let failure: ErrorCode | null = null;
    let finished = false;
    setError(null);
    try {
      const result = await api.syncCredentials.act(action);
      if (result.kind === "finished") {
        finished = true;
        setWords([]);
        setComplete(mode === "register" ? "registered" : mode === "recover" ? "recovered"
          : action.kind === "settlePasswordChange" && action.previous ? "previous" : "changed");
        onFinished(result.view);
        onOptions({ ...options, pending: null });
        return;
      }
      if (result.kind === "prepared") {
        setWords(result.phrase.split(/\s+/));
      } else if (
        (result.kind === "kitSave" && result.saved)
        || action.kind === "discardUnsavedKit"
        || action.kind === "discardPendingKit"
      ) {
        setWords([]);
        if (action.kind === "discardPendingKit") setNeedPreviousWords(false);
      }
    } catch (reason) {
      failure = errorCode(reason);
      if (failure === "sync_recovery_words_required") setNeedPreviousWords(true);
    } finally {
      if (!finished) {
        try {
          onOptions(await api.syncCredentials.status());
        } catch (reason) {
          failure ??= errorCode(reason);
        }
        setError(failure);
      }
      setBusy(false);
    }
  };

  const unsaved = stage === "registerUnsaved" || stage === "recoverUnsaved";
  const saved = stage === "registerSaved" || stage === "recoverSaved" || stage === "recoverSent";
  const runAsForm = (action: CredentialAction) => void run(action);
  const form = { busy, run: runAsForm };
  const typedOldWords = mode === "recover" && needPreviousWords;
  const errorShownByForm = (stage === "registerLoginTaken" && error === "sync_registration_login_taken")
    || (stage === "registerIdTaken" && error === "sync_registration_id_taken");

  return (
    <Modal title={t(`sync.credentials.${mode}`)} closeLabel={t("common.close")} onClose={onClose} closable={!busy}>
      <div className="sync-account" aria-busy={busy}>
        {busy ? <StatusNote icon="info" tone="quiet" role="status">{t("sync.credentials.working")}</StatusNote> : null}
        {complete ? (
          <StatusNote icon="info" tone="quiet" role="status">{t(`sync.credentials.${complete}`)}</StatusNote>
        ) : (
          <>
            {options.pending?.login ? <p className="sync-account__identity">{options.pending.login}</p> : null}
            {options.pending?.server ? <p className="sync-account__identity">{options.pending.server}</p> : null}
            {mode === "recover" && !stage ? <p className="sync-account__privacy">{t("sync.credentials.recoveryEffect")}</p> : null}
            {mode !== "change" ? <StatusNote icon="alert" tone="error">{t("sync.words.warning")}</StatusNote> : null}
            {!stage ? <PrepareCredentialsForm {...form} mode={mode} view={view} min={options.minPasswordChars} /> : null}
            {stage === "registerLoginTaken" || stage === "registerIdTaken" ? (
              <>
                <RenewRegistrationForm {...form} login={options.pending?.login ?? ""} withWords={stage === "registerIdTaken"} />
                <Button variant="secondary" disabled={busy} onClick={() => void run({ kind: "discardPendingKit" })}>{t("sync.credentials.discardPending")}</Button>
              </>
            ) : null}
            {unsaved ? (
              <>
                {words.length ? (
                  <>
                    <ol className="sync-account__words" aria-label={t("sync.words.list")} lang="en" data-screen-private="">
                      {words.map((word, index) => <li key={index}>{word}</li>)}
                    </ol>
                    <Button variant="secondary" disabled={busy} onClick={() => void run({ kind: "saveKit" })}>{t("sync.words.save")}</Button>
                  </>
                ) : <p>{t("sync.words.interrupted")}</p>}
                <Button variant="secondary" disabled={busy} onClick={() => void run({ kind: "discardUnsavedKit" })}>{t("sync.words.discard")}</Button>
              </>
            ) : null}
            {saved ? (
              <>
                <StatusNote icon="info" tone="quiet">{t("sync.words.savedNote")}</StatusNote>
                {stage === "recoverSent" ? <SettleCredentialsForm {...form} recovery /> : null}
                {typedOldWords ? <ConfirmRecoveryForm {...form} /> : stage === "recoverSent" ? (
                  <Button variant="secondary" disabled={busy} onClick={() => setNeedPreviousWords(true)}>{t("sync.credentials.usePreviousWords")}</Button>
                ) : (
                  <Button variant="secondary" disabled={busy} onClick={() => void run({ kind: "confirmKit", oldWords: null })}>{t("sync.words.confirm")}</Button>
                )}
                {stage === "recoverSaved" ? (
                  <Button variant="secondary" disabled={busy} onClick={() => void run({ kind: "discardPendingKit" })}>{t("sync.credentials.discardPending")}</Button>
                ) : null}
              </>
            ) : null}
            {stage === "changePassword" ? <SettleCredentialsForm {...form} recovery={false} /> : null}
          </>
        )}
        {error && !errorShownByForm ? <StatusNote icon="alert" tone="error" role="alert">{t(`error.${error}`)}</StatusNote> : null}
      </div>
    </Modal>
  );
}
