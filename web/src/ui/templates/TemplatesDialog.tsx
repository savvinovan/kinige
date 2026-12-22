import { useId, useState, type FormEvent } from "react";
import { useTranslation } from "react-i18next";
import type { ErrorCode } from "../../api/generated/ErrorCode";
import type { NoteTemplate } from "../../api/generated/NoteTemplate";
import { errorCode } from "../../api/KinigeApi";
import { Button } from "../controls/Button";
import { IconButton } from "../controls/IconButton";
import { Modal } from "../settings/Modal";
import "./templates-dialog.css";

export interface TemplatesDialogProps {
  templates: readonly NoteTemplate[];
  onSave: (template: NoteTemplate) => Promise<NoteTemplate>;
  onDelete: (id: string) => Promise<void>;
  onClose: () => void;
  /** Optional initial template id to open in editor (for Storybook stories). */
  initialEditingId?: string | null;
}

function makeTemplateId(): string {
  return `tpl-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 8)}`;
}

/** Modal dialog for listing, creating, editing, and deleting local Markdown note templates (slice 18). */
export function TemplatesDialog({
  templates,
  onSave,
  onDelete,
  onClose,
  initialEditingId = null,
}: TemplatesDialogProps) {
  const { t } = useTranslation();
  const slugId = useId();
  const initialItem = initialEditingId ? templates.find((item) => item.id === initialEditingId) ?? null : null;
  const [editingId, setEditingId] = useState<string | null>(initialItem?.id ?? null);
  const [creating, setCreating] = useState(false);
  const [title, setTitle] = useState(initialItem?.title ?? "");
  const [slug, setSlug] = useState(initialItem?.slug ?? "");
  const [body, setBody] = useState(initialItem?.body ?? "");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<ErrorCode | null>(null);

  const inEditor = creating || editingId !== null;

  const startCreate = () => {
    setCreating(true);
    setEditingId(null);
    setTitle("");
    setSlug("");
    setBody("");
    setError(null);
  };

  const startEdit = (item: NoteTemplate) => {
    setCreating(false);
    setEditingId(item.id);
    setTitle(item.title);
    setSlug(item.slug);
    setBody(item.body);
    setError(null);
  };

  const cancelEditor = () => {
    setCreating(false);
    setEditingId(null);
    setError(null);
  };

  const handleSubmit = async (event: FormEvent) => {
    event.preventDefault();
    if (busy) return;
    setBusy(true);
    setError(null);
    try {
      await onSave({
        id: editingId ?? makeTemplateId(),
        slug: slug.trim(),
        title: title.trim(),
        body,
      });
      setCreating(false);
      setEditingId(null);
    } catch (err) {
      setError(errorCode(err));
    } finally {
      setBusy(false);
    }
  };

  const handleDelete = async (id: string) => {
    if (busy) return;
    setBusy(true);
    setError(null);
    try {
      await onDelete(id);
      if (editingId === id) cancelEditor();
    } catch (err) {
      setError(errorCode(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Modal title={t("templates.title")} closeLabel={t("common.close")} onClose={onClose}>
      <div className="templates-dialog">
        {error ? (
          <p className="templates-dialog__error" role="alert">
            {t(`error.${error}`)}
          </p>
        ) : null}

        {inEditor ? (
          <form className="templates-dialog__form" onSubmit={(e) => void handleSubmit(e)}>
            <label className="templates-dialog__field">
              <span className="templates-dialog__label">{t("templates.titleLabel")}</span>
              <input
                type="text"
                className="templates-dialog__input"
                value={title}
                placeholder={t("templates.titlePlaceholder")}
                disabled={busy}
                maxLength={80}
                onChange={(e) => setTitle(e.target.value)}
                required
              />
            </label>
            <div className="templates-dialog__field">
              <label className="templates-dialog__label" htmlFor={slugId}>
                {t("templates.slugLabel")}
              </label>
              <div className="templates-dialog__slug-wrap">
                <span className="templates-dialog__slash" aria-hidden="true">/</span>
                <input
                  id={slugId}
                  type="text"
                  className="templates-dialog__input templates-dialog__input--slug"
                  value={slug}
                  placeholder={t("templates.slugPlaceholder")}
                  disabled={busy}
                  maxLength={32}
                  onChange={(e) => setSlug(e.target.value)}
                  required
                />
              </div>
            </div>
            <label className="templates-dialog__field">
              <span className="templates-dialog__label">{t("templates.bodyLabel")}</span>
              <textarea
                className="templates-dialog__textarea"
                rows={7}
                value={body}
                placeholder={t("templates.bodyPlaceholder")}
                disabled={busy}
                maxLength={8000}
                onChange={(e) => setBody(e.target.value)}
                required
              />
            </label>
            <p className="templates-dialog__hint">{t("templates.placeholdersHint")}</p>
            <div className="templates-dialog__actions">
              <Button type="button" variant="secondary" disabled={busy} onClick={cancelEditor}>
                {t("templates.cancel")}
              </Button>
              <Button
                type="submit"
                variant="accent"
                disabled={busy || title.trim() === "" || slug.trim() === "" || body.trim() === ""}
              >
                {t("templates.save")}
              </Button>
            </div>
          </form>
        ) : (
          <>
            <p className="templates-dialog__hint">{t("templates.placeholdersHint")}</p>
            {templates.length === 0 ? (
              <p className="templates-dialog__empty">{t("templates.empty")}</p>
            ) : (
              <ul className="templates-dialog__list">
                {templates.map((item) => (
                  <li key={item.id} className="templates-dialog__item">
                    <div className="templates-dialog__item-main">
                      <span className="templates-dialog__item-title">{item.title}</span>
                      <span className="templates-dialog__item-slug">/{item.slug}</span>
                    </div>
                    <div className="templates-dialog__item-actions">
                      <IconButton
                        small
                        icon="edit"
                        label={t("templates.edit", { title: item.title })}
                        disabled={busy}
                        onClick={() => startEdit(item)}
                      />
                      <IconButton
                        small
                        icon="trash"
                        label={t("templates.delete", { title: item.title })}
                        disabled={busy}
                        onClick={() => void handleDelete(item.id)}
                      />
                    </div>
                  </li>
                ))}
              </ul>
            )}
            <div className="templates-dialog__actions">
              <Button type="button" variant="accent" disabled={busy} onClick={startCreate}>
                {t("templates.create")}
              </Button>
            </div>
          </>
        )}
      </div>
    </Modal>
  );
}
