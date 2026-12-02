import { useState } from "react";
import { useTranslation } from "react-i18next";
import type { ErrorCode } from "../../api/generated/ErrorCode";
import type { ExportImportMode } from "../../api/generated/ExportImportMode";
import type { ExportImportReport } from "../../api/generated/ExportImportReport";
import type { ExportInspectReport } from "../../api/generated/ExportInspectReport";
import type { ExportReport } from "../../api/generated/ExportReport";
import { errorCode } from "../../api/KinigeApi";
import { Button } from "../controls/Button";
import { Modal } from "../settings/Modal";
import "./export-dialog.css";

type Tab = "export" | "import";

export interface ExportDialogProps {
  onClose: () => void;
  onExport: () => Promise<ExportReport | null>;
  onInspect: () => Promise<ExportInspectReport | null>;
  onImport: (mode: ExportImportMode) => Promise<ExportImportReport>;
  /** Optional initial state for Storybook visual previews. */
  initialTab?: Tab;
  initialPreview?: ExportInspectReport | null;
  initialExportReport?: ExportReport | null;
}

const MODES: readonly ExportImportMode[] = ["restore", "merge", "copy"];

/** Portable full journal Export & Import modal (PRD §16, slice 16). */
export function ExportDialog({
  onClose,
  onExport,
  onInspect,
  onImport,
  initialTab = "export",
  initialPreview = null,
  initialExportReport = null,
}: ExportDialogProps) {
  const { t } = useTranslation();
  const [tab, setTab] = useState<Tab>(initialTab);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<ErrorCode | null>(null);
  const [exportReport, setExportReport] = useState<ExportReport | null>(initialExportReport);
  const [preview, setPreview] = useState<ExportInspectReport | null>(initialPreview);
  const [mode, setMode] = useState<ExportImportMode>(() =>
    initialPreview?.dbIsEmpty ? "restore" : "merge",
  );
  const [importReport, setImportReport] = useState<ExportImportReport | null>(null);

  const runExport = async () => {
    setBusy(true);
    setError(null);
    try {
      const report = await onExport();
      if (report) setExportReport(report);
    } catch (err) {
      setError(errorCode(err));
    } finally {
      setBusy(false);
    }
  };

  const runInspect = async () => {
    setBusy(true);
    setError(null);
    setImportReport(null);
    try {
      const inspected = await onInspect();
      if (inspected) {
        setPreview(inspected);
        setMode(inspected.dbIsEmpty ? "restore" : "merge");
      }
    } catch (err) {
      setError(errorCode(err));
    } finally {
      setBusy(false);
    }
  };

  const runImport = async () => {
    setBusy(true);
    setError(null);
    try {
      const res = await onImport(mode);
      setImportReport(res);
      setPreview(null);
    } catch (err) {
      setError(errorCode(err));
    } finally {
      setBusy(false);
    }
  };

  const modeLabel = (m: ExportImportMode) =>
    m === "restore"
      ? t("exportDialog.modeRestore")
      : m === "merge"
        ? t("exportDialog.modeMerge")
        : t("exportDialog.modeCopy");

  const modeDesc = (m: ExportImportMode) =>
    m === "restore"
      ? t("exportDialog.modeRestoreDesc")
      : m === "merge"
        ? t("exportDialog.modeMergeDesc")
        : t("exportDialog.modeCopyDesc");

  return (
    <Modal title={t("exportDialog.title")} closeLabel={t("common.close")} onClose={onClose}>
      <div className="export-dialog">
        <div className="export-dialog__tabs" role="tablist">
          <button
            type="button"
            role="tab"
            aria-selected={tab === "export"}
            className={tab === "export" ? "export-dialog__tab export-dialog__tab--active" : "export-dialog__tab"}
            onClick={() => {
              setTab("export");
              setError(null);
            }}
          >
            {t("exportDialog.tabExport")}
          </button>
          <button
            type="button"
            role="tab"
            aria-selected={tab === "import"}
            className={tab === "import" ? "export-dialog__tab export-dialog__tab--active" : "export-dialog__tab"}
            onClick={() => {
              setTab("import");
              setError(null);
            }}
          >
            {t("exportDialog.tabImport")}
          </button>
        </div>

        <p className="export-dialog__warning">{t("exportDialog.plainTextWarning")}</p>

        {tab === "export" ? (
          <div className="export-dialog__panel" role="tabpanel">
            <p className="export-dialog__hint">{t("exportDialog.exportHint")}</p>
            <div className="export-dialog__actions">
              <Button variant="accent" disabled={busy} onClick={() => void runExport()}>
                {busy ? t("exportDialog.exporting") : t("exportDialog.chooseExportFolder")}
              </Button>
            </div>
            {exportReport ? (
              <div className="export-dialog__result" role="status">
                <p className="export-dialog__result-title">
                  {t("exportDialog.exportDone", { path: exportReport.outputDir })}
                </p>
                <p className="export-dialog__stats">
                  {t("exportDialog.exportStats", {
                    chats: exportReport.chats,
                    messages: exportReport.messages,
                    trash: exportReport.trashMessages,
                    attachments: exportReport.attachments,
                    revisions: exportReport.revisions,
                  })}
                </p>
                {exportReport.missingFiles > 0 ? (
                  <p className="export-dialog__note">
                    {t("exportDialog.exportMissingFiles", { count: exportReport.missingFiles })}
                  </p>
                ) : null}
              </div>
            ) : null}
          </div>
        ) : (
          <div className="export-dialog__panel" role="tabpanel">
            <p className="export-dialog__hint">{t("exportDialog.importHint")}</p>
            <div className="export-dialog__actions">
              <Button disabled={busy} onClick={() => void runInspect()}>
                {busy && !preview ? t("exportDialog.inspecting") : t("exportDialog.chooseImportFolder")}
              </Button>
            </div>

            {preview ? (
              <div className="export-dialog__preview">
                <p className="export-dialog__result-title">
                  {t("exportDialog.previewTitle", { date: preview.exportedAt.slice(0, 10) })}
                </p>
                <p className="export-dialog__stats">
                  {t("exportDialog.exportStats", {
                    chats: preview.chats,
                    messages: preview.messages,
                    trash: preview.trashMessages,
                    attachments: preview.attachments,
                    revisions: preview.revisions,
                  })}
                </p>
                <fieldset className="export-dialog__modes">
                  <legend className="export-dialog__legend">{t("exportDialog.modeLabel")}</legend>
                  {MODES.map((m) => {
                    const disabled = m === "restore" && !preview.dbIsEmpty;
                    return (
                      <label
                        key={m}
                        className={
                          disabled
                            ? "export-dialog__mode export-dialog__mode--disabled"
                            : mode === m
                              ? "export-dialog__mode export-dialog__mode--selected"
                              : "export-dialog__mode"
                        }
                      >
                        <input
                          type="radio"
                          name="export-import-mode"
                          value={m}
                          checked={mode === m}
                          disabled={disabled || busy}
                          onChange={() => setMode(m)}
                        />
                        <span className="export-dialog__mode-body">
                          <span className="export-dialog__mode-title">{modeLabel(m)}</span>
                          <span className="export-dialog__mode-desc">
                            {disabled ? t("exportDialog.modeRestoreDisabled") : modeDesc(m)}
                          </span>
                        </span>
                      </label>
                    );
                  })}
                </fieldset>
                <div className="export-dialog__actions">
                  <Button variant="accent" disabled={busy} onClick={() => void runImport()}>
                    {busy ? t("exportDialog.importing") : t("exportDialog.runImport")}
                  </Button>
                </div>
              </div>
            ) : null}

            {importReport ? (
              <div className="export-dialog__result" role="status">
                <p className="export-dialog__result-title">{t("exportDialog.importDone")}</p>
                <p className="export-dialog__stats">
                  {t("exportDialog.importStats", {
                    chats: importReport.chatsImported,
                    messages: importReport.messagesImported,
                    attachments: importReport.attachmentsImported,
                    revisions: importReport.revisionsImported,
                  })}
                </p>
                {importReport.conflicts > 0 ? (
                  <p className="export-dialog__note">
                    {t("exportDialog.importConflicts", { count: importReport.conflicts })}
                  </p>
                ) : null}
                {importReport.skipped > 0 ? (
                  <p className="export-dialog__note">
                    {t("exportDialog.importSkipped", { count: importReport.skipped })}
                  </p>
                ) : null}
              </div>
            ) : null}
          </div>
        )}

        {error ? (
          <p className="export-dialog__error" role="alert">
            {t(`error.${error}`)}
          </p>
        ) : null}
      </div>
    </Modal>
  );
}
