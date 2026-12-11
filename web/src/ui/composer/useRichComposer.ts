import { useEffect, useMemo, useRef, useState, type KeyboardEvent, type RefObject } from "react";
import type { TagSummary } from "../../api/generated/TagSummary";
import { renderContextMarkdown } from "../capture/contextMarkdown";
import {
  activeTagQuery,
  applyFormatCommand,
  applyTagSuggestion,
  applyTextareaEdit,
  type FormatCommand,
} from "./markdownEdit";

interface UseRichComposerOptions {
  enabled: boolean;
  defaultFormatOpen: boolean;
  defaultPreview: boolean;
  value: string;
  onChange: (value: string) => void;
  input: RefObject<HTMLTextAreaElement | null>;
  previewRef: RefObject<HTMLDivElement | null>;
  tagSuggestions?: readonly TagSummary[];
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
  taskLabels,
}: UseRichComposerOptions) {
  const [formatOpen, setFormatOpen] = useState(defaultFormatOpen);
  const [preview, setPreview] = useState(defaultPreview);
  const [caret, setCaret] = useState(0);
  const [tagIndex, setTagIndex] = useState(0);
  const [dismissedTagAt, setDismissedTagAt] = useState<number | null>(null);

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

  const handleKeyDown = (event: KeyboardEvent<HTMLTextAreaElement>): boolean => {
    if (enabled && (event.metaKey || event.ctrlKey) && event.shiftKey && !event.altKey && event.code === "KeyP") {
      event.preventDefault();
      setPreview((was) => !was);
      return true;
    }
    if (filteredTags.length === 0 || !tagMatch) return false;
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
  };

  const onTextChange = (nextValue: string, nextCaret: number) => {
    setCaret(nextCaret);
    setDismissedTagAt(null);
    setTagIndex(0);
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
    setCaret,
    runFormat,
    pickTag,
    handleKeyDown,
    onTextChange,
  };
}
