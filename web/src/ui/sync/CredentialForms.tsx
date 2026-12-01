import { useId, type FormEvent } from "react";
import { useTranslation } from "react-i18next";
import type { CredentialAction } from "../../api/generated/CredentialAction";
import type { SyncView } from "../../api/generated/SyncView";
import { Button } from "../controls/Button";
import { Checkbox } from "../controls/Checkbox";
import { TextAreaField } from "../controls/TextAreaField";
import { TextField } from "../controls/TextField";

export type CredentialMode = "register" | "recover" | "change";

interface FormProps {
  busy: boolean;
  run: (action: CredentialAction) => void;
}

export function PrepareCredentialsForm({
  mode, view, min, busy, run,
}: FormProps & { mode: CredentialMode; view: SyncView; min: number }) {
  const { t } = useTranslation();
  const submit = (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    const form = event.currentTarget;
    const password = read(form, "password", true);
    if (mode === "change") {
      run({
        kind: "changePassword",
        currentPassword: read(form, "currentPassword", true),
        newPassword: password,
        revokeOthers: new FormData(form).has("revokeOthers"),
      });
    } else {
      const identity = { server: read(form, "server"), login: read(form, "login"), password };
      run(mode === "recover"
        ? { kind: "prepareRecovery", ...identity, oldWords: read(form, "words", true) }
        : { kind: "prepareRegistration", ...identity });
    }
  };
  return (
    <form className="sync-account__form" onSubmit={submit}>
      {mode === "change" ? (
        <PasswordField name="currentPassword" label={t("sync.credentials.currentPassword")} busy={busy} />
      ) : (
        <>
          <TextField name="server" label={t("sync.server")} caption={t("sync.server")} type="url" autoComplete="url" defaultValue={view.server ?? ""} maxLength={1024} required disabled={busy} />
          <TextField name="login" label={t("sync.login")} caption={t("sync.login")} autoComplete="username" defaultValue={view.login ?? ""} maxLength={254} required disabled={busy} />
        </>
      )}
      {mode === "recover" ? <WordsField label={t("sync.credentials.previousWords")} busy={busy} /> : null}
      <PasswordField name="password" label={t("sync.credentials.newPassword")} busy={busy} min={min} />
      {mode === "change" ? (
        <Checkbox className="checkbox--wrap" name="revokeOthers" disabled={busy}>{t("sync.credentials.revokeOthers")}</Checkbox>
      ) : null}
      <Button type="submit" variant="secondary" disabled={busy}>
        {mode === "change" ? t("sync.credentials.change") : t("sync.credentials.prepare")}
      </Button>
    </form>
  );
}

export function RenewRegistrationForm({ busy, run, login, withWords }: FormProps & { login: string; withWords: boolean }) {
  const { t } = useTranslation();
  const submit = (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    const form = event.currentTarget;
    run(withWords
      ? { kind: "replaceRegistrationId", password: read(form, "password", true), words: read(form, "words", true) }
      : { kind: "renameRegistration", login: read(form, "login") });
  };
  return (
    <form className="sync-account__form" onSubmit={submit}>
      <p className="sync-account__privacy">{t(withWords ? "error.sync_registration_id_taken" : "error.sync_registration_login_taken")}</p>
      {withWords ? (
        <>
          <PasswordField name="password" label={t("sync.password")} busy={busy} />
          <WordsField label={t("sync.credentials.pdfWords")} busy={busy} />
        </>
      ) : (
        <TextField name="login" label={t("sync.login")} caption={t("sync.login")} autoComplete="username" maxLength={254} defaultValue={login} required disabled={busy} />
      )}
      <Button type="submit" variant="secondary" disabled={busy}>{t("sync.credentials.continue")}</Button>
    </form>
  );
}

export function SettleCredentialsForm({ busy, run, recovery }: FormProps & { recovery: boolean }) {
  const { t } = useTranslation();
  const submit = (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    const password = read(event.currentTarget, "password", true);
    const previous = (event.nativeEvent as SubmitEvent).submitter?.getAttribute("data-previous") === "true";
    run(recovery ? { kind: "settleRecovery", password } : { kind: "settlePasswordChange", password, previous });
  };
  return (
    <form className="sync-account__form" onSubmit={submit}>
      <p className="sync-account__privacy">{t(recovery ? "sync.credentials.settleRecovery" : "sync.credentials.settleChange")}</p>
      <PasswordField name="password" label={t("sync.password")} busy={busy} />
      <div className="sync-account__found-actions">
        <Button type="submit" variant="secondary" disabled={busy}>{t("sync.credentials.tryNewPassword")}</Button>
        {recovery ? null : (
          <Button type="submit" data-previous="true" variant="secondary" disabled={busy}>{t("sync.credentials.tryPreviousPassword")}</Button>
        )}
      </div>
    </form>
  );
}

export function ConfirmRecoveryForm({ busy, run }: FormProps) {
  const { t } = useTranslation();
  return (
    <form className="sync-account__form" onSubmit={(event) => {
      event.preventDefault();
      run({ kind: "confirmKit", oldWords: read(event.currentTarget, "words", true) });
    }}>
      <WordsField label={t("sync.credentials.previousWords")} busy={busy} />
      <Button type="submit" variant="secondary" disabled={busy}>{t("sync.words.confirm")}</Button>
    </form>
  );
}

function PasswordField({ label, name, min, busy }: { label: string; name: string; min?: number; busy: boolean }) {
  const { t } = useTranslation();
  const hint = useId();
  return (
    <>
      <TextField
        name={name} label={label} caption={label} type="password" required disabled={busy}
        autoComplete={min === undefined ? "current-password" : "new-password"}
        aria-describedby={min === undefined ? undefined : hint}
      />
      {min === undefined ? null : <p id={hint} className="sync-account__privacy">{t("sync.credentials.passwordHint", { count: min })}</p>}
    </>
  );
}

function WordsField({ label, busy }: { label: string; busy: boolean }) {
  return (
    <TextAreaField
      name="words" label={label} caption={label} required disabled={busy}
      autoComplete="off" autoCapitalize="off" spellCheck={false} data-screen-private=""
    />
  );
}

function read(form: HTMLFormElement, name: string, secret = false): string {
  const field = form.elements.namedItem(name);
  if (!(field instanceof HTMLInputElement || field instanceof HTMLTextAreaElement)) return "";
  const text = field.value;
  if (secret) field.value = "";
  return text;
}
