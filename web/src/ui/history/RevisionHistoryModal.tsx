import { useMemo, type MouseEvent } from "react";
import { useTranslation } from "react-i18next";
import type { Language } from "../../api/generated/Language";
import type { MessageRevisionView } from "../../api/generated/MessageRevisionView";
import { Button } from "../controls/Button";
import { renderMarkdown } from "../message/markdown";
import "../message/markdown.css";
import { Modal } from "../settings/Modal";
import "./revision-history.css";

interface RevisionHistoryModalProps {
  currentBody: string;
  revisions: readonly MessageRevisionView[];
  language: Language;
  loading?: boolean;
  restoringId?: string | null;
  readOnly?: boolean;
  error?: string;
  onOpenLink?: (url: string) => void;
  onRestore: (revision: MessageRevisionView) => void;
  onClose: () => void;
}

function formatRevisionTime(ms: number, language: Language): string {
  const locale = language === "ru" ? "ru-RU" : "en-US";
  try {
    return new Intl.DateTimeFormat(locale, {
      dateStyle: "medium",
      timeStyle: "short",
    }).format(new Date(ms));
  } catch {
    return new Date(ms).toISOString();
  }
}

/**
 * Version history dialog for an edited entry (slice 14, PRD §2.3):
 * displays the current text and every saved past snapshot, allowing one-click restore.
 */
export function RevisionHistoryModal({
  currentBody,
  revisions,
  language,
  loading = false,
  restoringId = null,
  readOnly = false,
  error,
  onOpenLink,
  onRestore,
  onClose,
}: RevisionHistoryModalProps) {
  const { t } = useTranslation();
  const handleLinkClick = (event: MouseEvent<HTMLDivElement>) => {
    if (!(event.target instanceof Element)) return;
    const link = event.target.closest("a");
    if (!link) return;
    event.preventDefault();
    const href = link.getAttribute("href");
    if (event.type === "click" && href) onOpenLink?.(href);
  };
  const taskLabels = useMemo(
    () => ({ done: t("message.taskDone"), todo: t("message.taskTodo"), item: t("message.taskItem") }),
    [t],
  );
  const currentHtml = useMemo(
    () => renderMarkdown(currentBody, { timeSpacer: false, taskLabels }),
    [currentBody, taskLabels],
  );
  const rendered = useMemo(
    () =>
      revisions.map((rev) => ({
        rev,
        html: renderMarkdown(rev.bodyMd, { timeSpacer: false, taskLabels }),
        time: formatRevisionTime(rev.savedAt, language),
      })),
    [revisions, language, taskLabels],
  );

  return (
    <Modal title={t("history.title")} closeLabel={t("history.close")} onClose={onClose}>
      <div className="revision-list">
        {error ? (
          <p className="revision-list__error" role="alert">
            {error}
          </p>
        ) : null}

        <article className="revision-card revision-card--current">
          <header className="revision-card__header">
            <span className="revision-card__badge revision-card__badge--current">{t("history.current")}</span>
          </header>
          <div
            className="revision-card__body markdown"
            onClick={handleLinkClick}
            onAuxClick={handleLinkClick}
            dangerouslySetInnerHTML={{ __html: currentHtml }}
          />
        </article>

        {loading ? (
          <p className="revision-list__status">{t("history.loading")}</p>
        ) : rendered.length === 0 ? (
          <p className="revision-list__status">{t("history.empty")}</p>
        ) : (
          rendered.map(({ rev, html, time }) => {
            const busy = restoringId !== null;
            const thisBusy = restoringId === rev.id;
            const sameAsCurrent = rev.bodyMd.trim() === currentBody.trim();
            return (
              <article className="revision-card" key={rev.id}>
                <header className="revision-card__header">
                  <div className="revision-card__meta">
                    <span className="revision-card__badge">
                      {rev.reason === "conflict" ? t("history.conflict") : t("history.edit")}
                    </span>
                    <time className="revision-card__time">{time}</time>
                  </div>
                  <Button
                    disabled={readOnly || busy || sameAsCurrent}
                    onClick={() => onRestore(rev)}
                  >
                    {thisBusy ? t("history.restoring") : t("history.restore")}
                  </Button>
                </header>
                <div
                  className="revision-card__body markdown"
                  onClick={handleLinkClick}
                  onAuxClick={handleLinkClick}
                  dangerouslySetInnerHTML={{ __html: html }}
                />
              </article>
            );
          })
        )}
      </div>
    </Modal>
  );
}
