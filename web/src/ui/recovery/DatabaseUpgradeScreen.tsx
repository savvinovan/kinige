import { useTranslation } from "react-i18next";
import { Button } from "../controls/Button";
import { StatusNote } from "../settings/StatusNote";
import "./recovery.css";

export function DatabaseUpgradeScreen({
  busy,
  error,
  onConfirm,
}: {
  busy: boolean;
  error?: string;
  onConfirm: () => void;
}) {
  const { t } = useTranslation();
  return (
    <main className="recovery" aria-labelledby="upgrade-title">
      <div className="recovery__column">
        <h1 className="recovery__title" id="upgrade-title">{t("recovery.upgradeTitle")}</h1>
        <p className="recovery__text">{t("recovery.upgradeBackup")}</p>
        <p className="recovery__text">{t("recovery.upgradeRollback")}</p>
        {error ? <StatusNote tone="error" icon="alert" role="alert">{error}</StatusNote> : null}
        <Button
          variant="secondary"
          className="recovery__primary"
          aria-disabled={busy || undefined}
          aria-busy={busy || undefined}
          onClick={() => {
            if (!busy) onConfirm();
          }}
        >
          {busy ? t("recovery.upgrading") : t("recovery.upgrade")}
        </Button>
      </div>
    </main>
  );
}
