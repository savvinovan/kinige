import { useEffect, useMemo, useRef, useState, type KeyboardEvent, type RefObject } from "react";
import type { NoteTemplate } from "../../api/generated/NoteTemplate";
import type { TagSummary } from "../../api/generated/TagSummary";
import type { Language } from "../../i18n";
import { renderContextMarkdown } from "../capture/contextMarkdown";
import {
  activeTagQuery,
  applyFormatCommand,
  applyTagSuggestion,
  applyTextareaEdit,
  type FormatCommand,
} from "./markdownEdit";
import { activeSlashQuery, applyTemplateSuggestion, expandTemplateBody } from "./templateEdit";

interface UseRichComposerOptions {
  enabled: boolean;
  defaultFormatOpen: boolean;
  defaultPreview: boolean;
  value: string;
  onChange: (value: string) => void;
  input: RefObject<HTMLTextAreaElement | null>;
  previewRef: RefObject<HTMLDivElement | null>;
  tagSuggestions?: readonly TagSummary[];
  templates?: readonly NoteTemplate[];
  language?: Language;
  taskLabels: { done: string; todo: string };
}

/**
 * Manages Slice 17 rich composer state: formatting toolbar visibility, inline sanitized Markdown
 * preview (`⌘⇧P`), and live `#tag` autocomplete suggestions & keyboard navigation.
 */
export function useRichComposer({
  enabled,
  defaultFormatOpen,
  defaultPreview,
  value,
  onChange,
  input,
  previewRef,
  tagSuggestions,
  templates,
  language = "ru",
  taskLabels,
}: UseRichComposerOptions) {
  const [formatOpen, setFormatOpen] = useState(defaultFormatOpen);
  const [preview, setPreview] = useState(defaultPreview);
  const [caret, setCaret] = useState(0);
  const [tagIndex, setTagIndex] = useState(0);
  const [dismissedTagAt, setDismissedTagAt] = useState<number | null>(null);
  const [templateIndex, setTemplateIndex] = useState(0);
  const [dismissedSlashAt, setDismissedSlashAt] = useState<number | null>(null);

  const tagMatch = useMemo(
    () => (enabled && !preview && tagSuggestions && tagSuggestions.length > 0 ? activeTagQuery(value, caret) : null),
    [enabled, preview, tagSuggestions, value, caret],
  );
  const filteredTags = useMemo(() => {
    if (!tagMatch || !tagSuggestions || dismissedTagAt === tagMatch.start) return [];
    const needle = tagMatch.query.toLowerCase();
    const starts: TagSummary[] = [];
    const contains: TagSummary[] = [];
    for (const item of tagSuggestions) {
      const lower = item.tag.toLowerCase();
      if (needle === "" || lower.startsWith(needle)) starts.push(item);
      else if (lower.includes(needle)) contains.push(item);
    }
    return [...starts, ...contains].slice(0, 8);
  }, [tagMatch, tagSuggestions, dismissedTagAt]);
  const activeTagIndex = filteredTags.length === 0 ? 0 : Math.min(tagIndex, filteredTags.length - 1);

  const slashMatch = useMemo(
    () => (enabled && !preview && filteredTags.length === 0 && templates && templates.length > 0 ? activeSlashQuery(value, caret) : null),
    [enabled, preview, filteredTags.length, templates, value, caret],
  );
  const filteredTemplates = useMemo(() => {
    if (!slashMatch || !templates || dismissedSlashAt === slashMatch.start) return [];
    const needle = slashMatch.query.toLowerCase();
    const starts: NoteTemplate[] = [];
    const contains: NoteTemplate[] = [];
    for (const item of templates) {
      const slug = item.slug.toLowerCase();
      const title = item.title.toLowerCase();
      if (needle === "" || slug.startsWith(needle) || title.startsWith(needle)) starts.push(item);
      else if (slug.includes(needle) || title.includes(needle)) contains.push(item);
    }
    return [...starts, ...contains].slice(0, 8);
  }, [slashMatch, templates, dismissedSlashAt]);
  const activeTemplateIndex = filteredTemplates.length === 0 ? 0 : Math.min(templateIndex, filteredTemplates.length - 1);

  const hasText = value.trim() !== "";
  const previewHtml = useMemo(
    () => (enabled && preview && hasText ? renderContextMarkdown(value, taskLabels) : ""),
    [enabled, preview, hasText, value, taskLabels],
  );

  // Entering preview moves focus to the preview region (so Escape / ⌘⇧P work immediately); exiting returns focus to the textarea.
  const wasPreview = useRef(preview);
  useEffect(() => {
    const entered = !wasPreview.current && preview;
    const exited = wasPreview.current && !preview;
    wasPreview.current = preview;
    if (entered) previewRef.current?.focus();
    else if (exited) input.current?.focus();
  }, [preview, input, previewRef]);

  const runFormat = (command: FormatCommand) => {
    const field = input.current;
    if (!field || preview) return;
    const edit = applyFormatCommand(field.value, field.selectionStart, field.selectionEnd, command);
    setCaret(edit.end);
    applyTextareaEdit(field, edit, onChange);
    field.focus();
  };

  const pickTag = (tag: string) => {
    const field = input.current;
    if (!field || !tagMatch) return;
    const edit = applyTagSuggestion(field.value, tagMatch.start, caret, tag);
    setCaret(edit.end);
    setDismissedTagAt(null);
    setTagIndex(0);
    applyTextareaEdit(field, edit, onChange);
    field.focus();
  };

  const pickTemplate = (template: NoteTemplate) => {
    const field = input.current;
    if (!field || !slashMatch) return;
    const expanded = expandTemplateBody(template.body, new Date(), language);
    const edit = applyTemplateSuggestion(field.value, slashMatch.start, caret, expanded);
    setCaret(edit.end);
    setDismissedSlashAt(null);
    setTemplateIndex(0);
    applyTextareaEdit(field, edit, onChange);
    field.focus();
  };

  const handleKeyDown = (event: KeyboardEvent<HTMLTextAreaElement>): boolean => {
    if (enabled && (event.metaKey || event.ctrlKey) && event.shiftKey && !event.altKey && event.code === "KeyP") {
      event.preventDefault();
      setPreview((was) => !was);
      return true;
    }
    if (filteredTags.length > 0 && tagMatch) {
      if (event.key === "ArrowDown") {
        event.preventDefault();
        setTagIndex((i) => (i + 1) % filteredTags.length);
        return true;
      }
      if (event.key === "ArrowUp") {
        event.preventDefault();
        setTagIndex((i) => (i - 1 + filteredTags.length) % filteredTags.length);
        return true;
      }
      if (event.key === "Escape") {
        event.preventDefault();
        setDismissedTagAt(tagMatch.start);
        return true;
      }
      if ((event.key === "Enter" && !event.shiftKey && !event.metaKey && !event.ctrlKey) || event.key === "Tab") {
        const chosen = filteredTags[activeTagIndex];
        if (chosen) {
          event.preventDefault();
          pickTag(chosen.tag);
          return true;
        }
      }
      return false;
    }
    if (filteredTemplates.length > 0 && slashMatch) {
      if (event.key === "ArrowDown") {
        event.preventDefault();
        setTemplateIndex((i) => (i + 1) % filteredTemplates.length);
        return true;
      }
      if (event.key === "ArrowUp") {
        event.preventDefault();
        setTemplateIndex((i) => (i - 1 + filteredTemplates.length) % filteredTemplates.length);
        return true;
      }
      if (event.key === "Escape") {
        event.preventDefault();
        setDismissedSlashAt(slashMatch.start);
        return true;
      }
      if ((event.key === "Enter" && !event.shiftKey && !event.metaKey && !event.ctrlKey) || event.key === "Tab") {
        const chosen = filteredTemplates[activeTemplateIndex];
        if (chosen) {
          event.preventDefault();
          pickTemplate(chosen);
          return true;
        }
      }
    }
    return false;
  };

  const onTextChange = (nextValue: string, nextCaret: number) => {
    setCaret(nextCaret);
    setDismissedTagAt(null);
    setTagIndex(0);
    setDismissedSlashAt(null);
    setTemplateIndex(0);
    onChange(nextValue);
  };

  return {
    formatOpen,
    toggleFormat: () => setFormatOpen((was) => !was),
    preview,
    setPreview,
    togglePreview: () => setPreview((was) => !was),
    previewHtml,
    filteredTags,
    activeTagIndex,
    setTagIndex,
    filteredTemplates,
    activeTemplateIndex,
    setTemplateIndex,
    setCaret,
    runFormat,
    pickTag,
    pickTemplate,
    handleKeyDown,
    onTextChange,
  };
}
