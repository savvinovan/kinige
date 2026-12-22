import { useId, useState, type FormEvent } from "react";
import { useTranslation } from "react-i18next";
import type { ErrorCode } from "../../../api/generated/ErrorCode";
import type { SemanticIndexReport } from "../../../api/generated/SemanticIndexReport";
import type { SemanticModel } from "../../../api/generated/SemanticModel";
import type { SemanticStatus } from "../../../api/generated/SemanticStatus";
import { Button } from "../../controls/Button";
import { Checkbox } from "../../controls/Checkbox";
import { TextField } from "../../controls/TextField";
import { StatusNote } from "../../settings/StatusNote";
import "../../settings/settings.css";
import "./semantic-page.css";

export interface SemanticControls {
  status: SemanticStatus | null;
  busy: boolean;
  rebuilding: boolean;
  error: ErrorCode | null;
  lastReport: SemanticIndexReport | null;
  clearedNotice: boolean;
  onToggle: (enabled: boolean) => void;
  onModelChange: (model: SemanticModel) => void;
  onSaveKey: (key: string) => void;
  onClearKey: () => void;
  onRebuild: () => void;
  onClearIndex: () => void;
}

export const NO_SEMANTIC_CONTROLS: SemanticControls = {
  status: {
    enabled: false,
    model: "text_embedding3_small",
    hasKey: false,
    indexedCount: 0,
    totalEligible: 0,
    usingFileFallback: false,
  },
  busy: false,
  rebuilding: false,
  error: null,
  lastReport: null,
  clearedNotice: false,
  onToggle: () => undefined,
  onModelChange: () => undefined,
  onSaveKey: () => undefined,
  onClearKey: () => undefined,
  onRebuild: () => undefined,
  onClearIndex: () => undefined,
};

const MODELS: readonly { value: SemanticModel; labelKey: "semantic.modelSmall" | "semantic.modelBge" | "semantic.modelQwen" }[] = [
  { value: "text_embedding3_small", labelKey: "semantic.modelSmall" },
  { value: "bge_m3", labelKey: "semantic.modelBge" },
  { value: "qwen3_embedding8b", labelKey: "semantic.modelQwen" },
];

/**
 * Settings page for opt-in semantic search by meaning (PRD §12+, Spike S6, slice 17).
 * OpenRouter API key is never echoed back after saving; AI-excluded chats and Trash are never indexed.
 */
export function SemanticPage({
  status,
  busy,
  rebuilding,
  error,
  lastReport,
  clearedNotice,
  onToggle,
  onModelChange,
  onSaveKey,
  onClearKey,
  onRebuild,
  onClearIndex,
}: SemanticControls) {
  const { t } = useTranslation();
  const titleId = useId();
  const [draftKey, setDraftKey] = useState("");
  const current = status ?? NO_SEMANTIC_CONTROLS.status!;

  const submitKey = (event: FormEvent) => {
    event.preventDefault();
    const trimmed = draftKey.trim();
    if (trimmed === "" || busy) return;
    setDraftKey("");
    onSaveKey(trimmed);
  };

  return (
    <section className="prefs-page" aria-labelledby={titleId}>
      <h2 className="prefs-page__title" id={titleId}>
        {t("semantic.title")}
      </h2>
      <div className="prefs-block">
        <p className="settings__description">{t("semantic.lead")}</p>
        <StatusNote tone="quiet" icon="info">
          {t("semantic.privacyNote")}
        </StatusNote>
        {current.usingFileFallback ? (
          <StatusNote tone="quiet" icon="alert">
            {t("semantic.fileFallbackNote")}
          </StatusNote>
        ) : null}

        <div className="semantic-page__section">
          <Checkbox
            checked={current.enabled}
            disabled={busy || (!current.enabled && !current.hasKey)}
            onChange={(event) => onToggle(event.target.checked)}
          >
            {t("semantic.toggleLabel")}
          </Checkbox>
        </div>

        <div className="semantic-page__section">
          <h3 className="settings__heading">{t("semantic.apiKeyLabel")}</h3>
          {current.hasKey ? (
            <div className="token-row">
              <StatusNote tone="quiet" icon="done" role="status">
                {t("semantic.apiKeySaved")}
              </StatusNote>
              <Button variant="secondary" disabled={busy || rebuilding} onClick={onClearKey}>
                {t("semantic.clearKey")}
              </Button>
            </div>
          ) : (
            <form className="token-row" onSubmit={submitKey}>
              <TextField
                className="token-row__field"
                type="password"
                label={t("semantic.apiKeyLabel")}
                placeholder={t("semantic.apiKeyPlaceholder")}
                value={draftKey}
                onChange={(event) => setDraftKey(event.target.value)}
                autoComplete="off"
                autoCapitalize="off"
                spellCheck={false}
              />
              <Button variant="secondary" type="submit" disabled={busy || draftKey.trim() === ""}>
                {t("semantic.saveKey")}
              </Button>
            </form>
          )}
        </div>

        <div className="semantic-page__section">
          <h3 className="settings__heading">{t("semantic.modelLabel")}</h3>
          <div className="semantic-page__models" role="radiogroup" aria-label={t("semantic.modelLabel")}>
            {MODELS.map((item) => (
              <label key={item.value} className="semantic-page__model-option">
                <input
                  type="radio"
                  name="semantic-model"
                  checked={current.model === item.value}
                  disabled={busy || rebuilding}
                  onChange={() => onModelChange(item.value)}
                />
                <span>{t(item.labelKey)}</span>
              </label>
            ))}
          </div>
        </div>

        <div className="semantic-page__section">
          <h3 className="settings__heading">{t("semantic.indexSection")}</h3>
          <p className="settings__description">
            {t("semantic.indexStats", { indexed: current.indexedCount, total: current.totalEligible })}
          </p>
          <p className="settings__description">{t("semantic.autoIndexNote")}</p>
          <div className="semantic-page__actions">
            <Button
              variant="accent"
              disabled={!current.hasKey || busy || rebuilding}
              onClick={onRebuild}
            >
              {rebuilding ? t("semantic.rebuilding") : t("semantic.rebuild")}
            </Button>
            <Button
              variant="secondary"
              disabled={busy || rebuilding || current.indexedCount === 0}
              onClick={onClearIndex}
            >
              {t("semantic.clearIndex")}
            </Button>
          </div>
          {lastReport ? (
            <StatusNote tone="quiet" icon="done" role="status">
              {t("semantic.rebuildDone", {
                indexed: lastReport.indexed,
                skipped: lastReport.skipped,
                removed: lastReport.removed,
              })}
            </StatusNote>
          ) : null}
          {clearedNotice ? (
            <StatusNote tone="quiet" icon="done" role="status">
              {t("semantic.indexCleared")}
            </StatusNote>
          ) : null}
        </div>

        {error ? (
          <StatusNote tone="error" icon="alert" role="alert">
            {t(`error.${error}`)}
          </StatusNote>
        ) : null}
      </div>
    </section>
  );
}
