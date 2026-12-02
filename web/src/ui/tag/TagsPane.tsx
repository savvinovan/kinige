import { useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import type { ErrorCode } from "../../api/generated/ErrorCode";
import type { TagRenameReport } from "../../api/generated/TagRenameReport";
import type { TagSummary } from "../../api/generated/TagSummary";
import { errorCode } from "../../api/KinigeApi";
import { Button } from "../controls/Button";
import { IconButton } from "../controls/IconButton";
import { Icon } from "../icons/Icon";
import "./tags-pane.css";

export interface TagsPaneProps {
  tags: readonly TagSummary[];
  loading: boolean;
  onSelectTag: (tag: string) => void;
  onRenameTag: (fromTag: string, toTag: string) => Promise<TagRenameReport>;
  onClose: () => void;
  /** Optional initial rename target for Storybook visual previews. */
  initialEditingTag?: string | null;
  initialDraft?: string;
}

/** Cross-chat Tag Explorer with frequency counts, search filter, and inline rename / merge (slice 16). */
export function TagsPane({
  tags,
  loading,
  onSelectTag,
  onRenameTag,
  onClose,
  initialEditingTag = null,
  initialDraft = "",
}: TagsPaneProps) {
  const { t } = useTranslation();
  const [filter, setFilter] = useState("");
  const [editing, setEditing] = useState<string | null>(initialEditingTag);
  const [draft, setDraft] = useState(initialDraft);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<ErrorCode | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  const normalizedQuery = filter.trim().replace(/^#/, "").toLowerCase();
  const filtered = useMemo(
    () => (normalizedQuery === "" ? tags : tags.filter((item) => item.tag.includes(normalizedQuery))),
    [tags, normalizedQuery],
  );

  const existingSet = useMemo(() => new Set(tags.map((item) => item.tag)), [tags]);
  const normalizedDraft = draft.trim().replace(/^#/, "").toLowerCase();
  const isMerge = editing !== null && normalizedDraft !== "" && normalizedDraft !== editing && existingSet.has(normalizedDraft);

  const startEdit = (tag: string) => {
    setEditing(tag);
    setDraft(tag);
    setError(null);
    setNotice(null);
  };

  const cancelEdit = () => {
    setEditing(null);
    setDraft("");
    setError(null);
  };

  const commitRename = async () => {
    if (!editing) return;
    setBusy(true);
    setError(null);
    setNotice(null);
    try {
      const report = await onRenameTag(editing, draft);
      setEditing(null);
      setDraft("");
      setNotice(
        report.skipped > 0
          ? t("tagExplorer.renamedSkipped", { updated: report.updated, skipped: report.skipped })
          : t("tagExplorer.renamed", { updated: report.updated }),
      );
    } catch (err) {
      setError(errorCode(err));
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className="tags-pane" aria-label={t("tagExplorer.title")}>
      <header className="tags-pane__header">
        <h1 className="tags-pane__title">{t("tagExplorer.title")}</h1>
        <input
          type="search"
          className="tags-pane__search"
          value={filter}
          placeholder={t("tagExplorer.searchPlaceholder")}
          aria-label={t("tagExplorer.searchPlaceholder")}
          onChange={(event) => setFilter(event.target.value)}
        />
        <IconButton icon="close" label={t("common.close")} onClick={onClose} />
      </header>

      {notice ? (
        <p className="tags-pane__notice" role="status">
          {notice}
        </p>
      ) : null}
      {error ? (
        <p className="tags-pane__error" role="alert">
          {t(`error.${error}`)}
        </p>
      ) : null}

      <div className="tags-pane__body">
        {loading && tags.length === 0 ? null : filtered.length === 0 ? (
          <p className="tags-pane__empty">
            {tags.length === 0 ? t("tagExplorer.empty") : t("tagExplorer.emptyFiltered")}
          </p>
        ) : (
          <ul className="tags-pane__list">
            {filtered.map((item) => {
              const isEditing = editing === item.tag;
              return (
                <li key={item.tag} className="tags-pane__item">
                  {isEditing ? (
                    <form
                      className="tags-pane__editor"
                      onSubmit={(event) => {
                        event.preventDefault();
                        void commitRename();
                      }}
                    >
                      <div className="tags-pane__editor-row">
                        <span className="tags-pane__hash" aria-hidden="true">#</span>
                        <input
                          type="text"
                          className="tags-pane__input"
                          value={draft}
                          aria-label={t("tagExplorer.renamePlaceholder")}
                          placeholder={t("tagExplorer.renamePlaceholder")}
                          disabled={busy}
                          autoFocus
                          onChange={(event) => setDraft(event.target.value)}
                          onKeyDown={(event) => {
                            if (event.key === "Escape") {
                              event.preventDefault();
                              event.stopPropagation();
                              cancelEdit();
                            }
                          }}
                        />
                        <Button type="submit" variant="accent" disabled={busy || normalizedDraft === "" || normalizedDraft === item.tag}>
                          {isMerge ? t("tagExplorer.merge") : t("tagExplorer.save")}
                        </Button>
                        <Button type="button" disabled={busy} onClick={cancelEdit}>
                          {t("tagExplorer.cancel")}
                        </Button>
                      </div>
                      {isMerge ? (
                        <p className="tags-pane__merge-hint">
                          {t("tagExplorer.mergeHint", { from: item.tag, to: normalizedDraft })}
                        </p>
                      ) : null}
                    </form>
                  ) : (
                    <div className="tags-pane__row">
                      <button
                        type="button"
                        className="tags-pane__tag-btn"
                        onClick={() => onSelectTag(item.tag)}
                      >
                        <span className="tags-pane__icon">
                          <Icon name="hash" />
                        </span>
                        <span className="tags-pane__name">{item.tag}</span>
                        <span className="tags-pane__count">{item.count}</span>
                      </button>
                      <IconButton
                        icon="edit"
                        label={t("tagExplorer.rename")}
                        onClick={() => startEdit(item.tag)}
                      />
                    </div>
                  )}
                </li>
              );
            })}
          </ul>
        )}
      </div>
    </section>
  );
}
