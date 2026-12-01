import { useEffect, useState, type FormEvent } from "react";
import { useTranslation } from "react-i18next";
import { errorCode, type KinigeApi } from "../../api/KinigeApi";
import type { ErrorCode } from "../../api/generated/ErrorCode";
import type { RecoveryKitStatus } from "../../api/generated/RecoveryKitStatus";
import { Button } from "../controls/Button";
import { TextField } from "../controls/TextField";
import { Modal } from "../settings/Modal";
import { StatusNote } from "../settings/StatusNote";
import "./sync.css";

type Stage = RecoveryKitStatus | "loading" | "complete";

export function RecoveryWordsDialog({ api, onClose }: { api: KinigeApi; onClose: () => void }) {
  const { t } = useTranslation();
  const [stage, setStage] = useState<Stage>("loading");
  const [words, setWords] = useState<string[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<ErrorCode | null>(null);

  useEffect(() => {
    let active = true;
    void api.syncReissueStatus().then((next) => {
      if (active) setStage(next);
    }).catch((reason: unknown) => {
      if (active) {
        setError(errorCode(reason));
        setStage("none");
      }
    });
    return () => { active = false; };
  }, [api]);

  const run = async (operation: () => Promise<void>) => {
    if (busy) return;
    setError(null);
    setBusy(true);
    try {
      await operation();
    } catch (reason) {
      setError(errorCode(reason));
    } finally {
      setBusy(false);
    }
  };

  const prepare = (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    const password = event.currentTarget.elements.namedItem("password");
    if (!(password instanceof HTMLInputElement)) return;
    const value = password.value;
    password.value = "";
    void run(async () => {
      const phrase = await api.syncPrepareReissue(value);
      setWords(phrase.split(" "));
      setStage("unsaved");
    });
  };

  const save = () => void run(async () => {
    if (await api.syncSaveReissue()) {
      setWords([]);
      setStage("saved");
    }
  });

  const submit = () => void run(async () => {
    if (await api.syncSubmitReissue()) {
      setStage("complete");
    } else {
      setStage("none");
      setError("sync_credentials_changed");
    }
  });

  const cancel = () => void run(async () => {
    await api.syncCancelReissue();
    setWords([]);
    setStage("none");
  });

  return (
    <Modal title={t("sync.words.title")} closeLabel={t("common.close")} onClose={onClose} closable={!busy}>
      <div className="sync-account" aria-busy={busy}>
        {stage !== "complete" ? (
          <StatusNote icon="alert" tone="error">{t("sync.words.warning")}</StatusNote>
        ) : null}
        {stage === "loading" || busy ? (
          <StatusNote icon="info" tone="quiet" role="status">{t("sync.words.working")}</StatusNote>
        ) : null}
        {stage === "none" ? (
          <form className="sync-account__form" onSubmit={prepare}>
            <TextField name="password" label={t("sync.password")} caption={t("sync.password")} type="password" autoComplete="current-password" required disabled={busy} />
            <Button type="submit" variant="secondary" disabled={busy}>{t("sync.words.prepare")}</Button>
          </form>
        ) : null}
        {stage === "unsaved" ? (
          <>
            {words.length ? (
              <>
                <ol className="sync-account__words" aria-label={t("sync.words.list")} lang="en" data-screen-private="">
                  {words.map((word, index) => <li key={index}>{word}</li>)}
                </ol>
                <Button variant="secondary" disabled={busy} onClick={save}>{t("sync.words.save")}</Button>
              </>
            ) : <p>{t("sync.words.interrupted")}</p>}
            <Button variant="secondary" disabled={busy} onClick={cancel}>{t("sync.words.discard")}</Button>
          </>
        ) : null}
        {stage === "saved" ? (
          <>
            <StatusNote icon="info" tone="quiet" role="status">{t("sync.words.savedNote")}</StatusNote>
            <Button variant="secondary" disabled={busy} onClick={submit}>{t("sync.words.confirm")}</Button>
          </>
        ) : null}
        {stage === "complete" ? (
          <StatusNote icon="info" tone="quiet" role="status">{t("sync.words.complete")}</StatusNote>
        ) : null}
        {error ? <StatusNote icon="alert" tone="error" role="alert">{t(`error.${error}`)}</StatusNote> : null}
      </div>
    </Modal>
  );
}
