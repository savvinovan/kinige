import { useTranslation } from "react-i18next";
import type { UpdateInfo } from "../../api/generated/UpdateInfo";
import { Button } from "../controls/Button";
import { Modal } from "../settings/Modal";
import "./about.css";

export interface AboutUpdater {
  status: "idle" | "checking" | "up-to-date" | "available" | "downloading" | "error";
  update: UpdateInfo | null;
  progressPct: number | null;
  error?: string;
  onCheck: () => void;
  onInstall: () => void;
}

export interface AboutDialogProps {
  /** The build line from Rust ("Kinige 0.5.0", `KinigeApi.appInfo()`): the version comes from the bundle, not from the web code. */
  title: string;
  updater?: AboutUpdater;
  onClose: () => void;
}

/** "About" over the main window (Modal): app version, tagline, and optional signed auto-updater controls (slice 15). */
export function AboutDialog({ title, updater, onClose }: AboutDialogProps) {
  const { t } = useTranslation();
  return (
    <Modal title={t("profile.about")} closeLabel={t("common.close")} onClose={onClose}>
      <div className="about">
        <p className="about__name">{title}</p>
        <p className="about__text">{t("about.tagline")}</p>
        {updater ? (
          <div className="about__updater">
            {updater.status === "available" && updater.update ? (
              <>
                <p className="about__update-title">{t("updater.available", { version: updater.update.version })}</p>
                {updater.update.body ? <p className="about__update-notes">{updater.update.body}</p> : null}
                <div className="about__actions">
                  <Button variant="accent" onClick={updater.onInstall}>
                    {t("updater.install")}
                  </Button>
                </div>
              </>
            ) : updater.status === "downloading" ? (
              <p className="about__update-status" role="status">
                {updater.progressPct !== null
                  ? t("updater.downloadingPct", { pct: updater.progressPct })
                  : t("updater.downloading")}
              </p>
            ) : (
              <>
                {updater.status === "up-to-date" ? (
                  <p className="about__update-status" role="status">
                    {t("updater.upToDate")}
                  </p>
                ) : null}
                {updater.status === "error" && updater.error ? (
                  <p className="about__update-error" role="alert">
                    {updater.error}
                  </p>
                ) : null}
                <div className="about__actions">
                  <Button disabled={updater.status === "checking"} onClick={updater.onCheck}>
                    {updater.status === "checking" ? t("updater.checking") : t("updater.check")}
                  </Button>
                </div>
              </>
            )}
          </div>
        ) : null}
      </div>
    </Modal>
  );
}
