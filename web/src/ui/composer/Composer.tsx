import { useEffect, useId, useMemo, useRef, useState, useSyncExternalStore, type ClipboardEvent, type KeyboardEvent, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import type { NoteTemplate } from "../../api/generated/NoteTemplate";
import type { TagSummary } from "../../api/generated/TagSummary";
import { useLanguage } from "../../i18n/I18n";
import { NO_VOICE_STORE, type VoiceController, type VoiceState } from "../../voice/useVoiceRecorder";
import { IconButton } from "../controls/IconButton";
import { RecordingBar } from "../voice/RecordingBar";
import { VoiceNotice } from "../voice/VoiceNotice";
import { EmojiButton, type ComposerEmoji } from "./EmojiButton";
import { FormatBar } from "./FormatBar";
import { TagAutocomplete, tagOptionId } from "./TagAutocomplete";
import { TemplateAutocomplete, templateOptionId } from "./TemplateAutocomplete";
import { applyMarkdownShortcut, applyTextareaEdit, continueListOnNewline, insideCodeFence } from "./markdownEdit";
import { useRichComposer } from "./useRichComposer";
import "../message/markdown.css";
import "./composer.css";
import "./composer-rich.css";

export { insideCodeFence };
export type { ComposerEmoji };

export interface ComposerButtons {
  /** "Attach file" (slice 7). */
  attach?: boolean;
  /** "Emoji" (slice 3). */
  emoji?: boolean;
  /** "Record voice message" (slice 7a). */
  voice?: boolean;
}

interface ComposerProps {
  value: string;
  onChange: (value: string) => void;
  /** Enter without Shift (and not inside a code block) submits. D1 has no submitting: the field only shows the look. */
  onSubmit?: () => void;
  /**
   * ⌘Enter (Ctrl+Enter on non-macOS) is "append" (quick capture window, slice 2). Works inside a code block too: it does not
   * insert a line break. Not during IME input; does nothing in an empty field. Without a handler ⌘Enter behaves like Enter.
   */
  onAppend?: () => void;
  /** Which buttons to show; all three by default. In the app a button appears in the slice where its function works. */
  buttons?: ComposerButtons;
  /**
   * Emoji picker. Together with `buttons.emoji` the "emoji" button is live: it opens a panel above itself, the chosen emoji
   * is inserted at the caret position (a selection is replaced), the caret goes after it, the value goes out through `onChange`.
   * Without it the button is only drawn and disabled ("Coming later"), as in D1.
   */
  emoji?: ComposerEmoji;
  /** Buttons are only drawn (D1): announced as disabled ("Coming later") and do nothing. */
  viewOnly?: boolean;
  /** Send error: shown above the field, the draft stays. */
  error?: string;
  /**
   * Floating panel (quick capture window): the field has no fill, border, margins or column width limit: the background, border
   * and rounding are set by the panel around it. The error and the hint stand in a line UNDER the field: when they appear, the window grows down and
   * the field stays in place. The `role="alert"` area is always in the tree (empty, no height), the text arrives in it later, so
   * the screen reader announces the error reliably.
   */
  floating?: boolean;
  /** Hint under the field in the floating panel ("⌘Enter - append"): the field is described by it; while there is an error, there is no hint. */
  hint?: string;
  placeholder?: string;
  /** Focus in the field on display: after sending and when a chat opens. */
  autoFocus?: boolean;
  /** The "Reply to entry" line above the field (slice 5, `ReplyStrip`); main window only. */
  replyStrip?: ReactNode;
  /** The unsent attachments (slice 7, `PendingTiles`): inside the field's box, on a line above the text (KINIG-135). Main window only. */
  tiles?: ReactNode;
  /** There is at least one tile: the tiles are drawn, and the entry can be sent with no text. */
  hasTiles?: boolean;
  /** The paperclip (slice 7): opens the file dialog. Without it the button is only drawn and unavailable. */
  onAttach?: () => void;
  /**
   * Files in the pasted clipboard (slice 7), only when the clipboard has no text: a screenshot or a copied image. They are not
   * pasted into the field; the handler attaches them. A paste with text is the usual text paste.
   */
  onPasteFiles?: (files: readonly File[]) => void;
  /**
   * The microphone (slice 7a, main window only): with it the "microphone" button is live. While a recording runs, the bar takes the
   * place of the field; when the microphone cannot be used, one line above the field says why. Without it the button is only drawn.
   */
  voice?: VoiceController;
  /** Slice 17: enables the Markdown formatting toolbar toggle, inline preview (`⌘⇧P`), and `#tag` autocomplete. */
  richMarkdown?: boolean;
  /** Slice 17: initial state of the formatting toolbar (for stories / tests). */
  defaultFormatOpen?: boolean;
  /** Slice 17: initial state of the inline Markdown preview (for stories / tests). */
  defaultPreview?: boolean;
  /** Slice 17: known journal tags for `#tag` autocomplete suggestions. */
  tagSuggestions?: readonly TagSummary[];
  /** Slice 18: local note templates for `/` command autocomplete and template manager shortcut. */
  templates?: readonly NoteTemplate[];
  onOpenTemplates?: () => void;
}

/** The states in which the recording bar stands in for the field. */
function barOf(state: VoiceState) {
  return state.kind === "recording" ||
    state.kind === "confirming" ||
    state.kind === "lost" ||
    state.kind === "sending" ||
    state.kind === "send-failed"
    ? state
    : null;
}

/** The classes of the field's box: `hidden` while the recording bar stands in for the field, but the tiles stay (`tiles-only`). */
function barClass(invalid: boolean, hidden: boolean, hasTiles: boolean): string {
  const classes = ["composer__bar"];
  if (invalid) classes.push("composer__bar--invalid");
  if (hidden) classes.push("composer__bar--hidden");
  if (hidden && hasTiles) classes.push("composer__bar--tiles-only");
  return classes.join(" ");
}

/**
 * Input field as in Telegram: "file" on the left, an ordinary "Write a note..." field in the middle, "emoji" and "microphone" on the right;
 * when the field has text, the "microphone" is replaced by a round accent "Send" button (as in ChatGPT and Claude).
 * Grows with the text up to 40% of the window height, then scrolls inside (spec §5). We do not show a hint about Enter.
 */
export function Composer({
  value,
  onChange,
  onSubmit,
  onAppend,
  buttons = { attach: true, emoji: true, voice: true },
  emoji,
  viewOnly = false,
  error,
  floating = false,
  hint,
  placeholder,
  autoFocus,
  replyStrip,
  tiles,
  hasTiles = false,
  onAttach,
  onPasteFiles,
  voice,
  richMarkdown = false,
  defaultFormatOpen = false,
  defaultPreview = false,
  tagSuggestions,
  templates,
  onOpenTemplates,
}: ComposerProps) {
  const { t } = useTranslation();
  const language = useLanguage();
  const errorId = useId();
  const hintId = useId();
  const tagListId = useId();
  const templateListId = useId();
  const input = useRef<HTMLTextAreaElement>(null);
  const previewRef = useRef<HTMLDivElement>(null);
  const [emojiHost, setEmojiHost] = useState<HTMLDivElement | null>(null);
  const hasText = value.trim() !== "";
  // An entry may be sent with no text if it has attachments.
  const canSend = hasText || hasTiles;
  // A recording in progress (or kept after a lost device / a failed save) takes the place of the field.
  // The state is read here, not in the window: the timer ticks four times a second and redraws the composer only (KINIG-47).
  const store = voice?.store ?? NO_VOICE_STORE;
  const voiceState = useSyncExternalStore(store.subscribe, store.get);
  const bar = voice && barOf(voiceState);
  const taskLabels = useMemo(() => ({ done: t("message.taskDone"), todo: t("message.taskTodo") }), [t]);
  const rich = useRichComposer({
    enabled: richMarkdown,
    defaultFormatOpen,
    defaultPreview,
    value,
    onChange,
    input,
    previewRef,
    tagSuggestions,
    templates,
    language,
    taskLabels,
  });

  // Focus in the field on appearance, but only if nobody else has it: the feed with the field is mounted again when the search results
  // close (the query was erased), while the person is still typing in the search field - its focus must not be taken away.
  useEffect(() => {
    if (!autoFocus) return;
    const active = document.activeElement;
    const elsewhere = active && active !== document.body && active !== document.documentElement && active.closest("input, textarea, select, [contenteditable]");
    if (!elsewhere) input.current?.focus();
  }, [autoFocus]);

  // The last tile was removed: if its x had the focus, the focus fell to the page; it goes to the text field instead (PRD §12.2). Where the focus
  // is somewhere else (a send, another chat opened from the sidebar) it is not taken.
  const hadTiles = useRef(hasTiles);
  useEffect(() => {
    const lastGone = hadTiles.current && !hasTiles;
    hadTiles.current = hasTiles;
    const active = document.activeElement;
    if (lastGone && (active === null || active === document.body || active === document.documentElement)) input.current?.focus();
  }, [hasTiles]);

  // The "Send" button does the same as Enter. After a click focus returns to the field: the button itself disappears as soon as the field is empty.
  const send = () => {
    rich.setPreview(false);
    onSubmit?.();
    input.current?.focus();
  };

  const onKeyDown = (event: KeyboardEvent<HTMLTextAreaElement>) => {
    // IME (Russian layout, dictation): never hijack keys while composing.
    if (event.nativeEvent.isComposing) return;
    const field = event.currentTarget;
    if (rich.handleKeyDown(event)) return;
    const shortcut = applyMarkdownShortcut(field.value, field.selectionStart, field.selectionEnd, event);
    if (shortcut) {
      event.preventDefault();
      rich.setCaret(shortcut.end);
      applyTextareaEdit(field, shortcut, onChange);
      return;
    }
    if (event.key === "Enter" && event.shiftKey) {
      const listEdit = continueListOnNewline(field.value, field.selectionStart, field.selectionEnd);
      if (listEdit) {
        event.preventDefault();
        rich.setCaret(listEdit.end);
        applyTextareaEdit(field, listEdit, onChange);
      }
      return;
    }
    if (event.key !== "Enter") return;
    // ⌘Enter / Ctrl+Enter: "append". A line break is inserted nowhere, including inside a code block.
    if (onAppend && (event.metaKey || event.ctrlKey)) {
      event.preventDefault();
      if (hasText) onAppend();
      return;
    }
    if (!onSubmit) return;
    if (insideCodeFence(field.value, field.selectionStart)) return;
    event.preventDefault();
    if (canSend) {
      rich.setPreview(false);
      onSubmit();
    }
  };

  // A screenshot or a copied image: the clipboard has files and no text. WKWebView's handling of a Finder file is not verified.
  const onPaste = (event: ClipboardEvent<HTMLTextAreaElement>) => {
    if (!onPasteFiles) return;
    const files = [...event.clipboardData.files];
    if (files.length === 0 || event.clipboardData.getData("text/plain") !== "") return;
    event.preventDefault();
    onPasteFiles(files);
  };

  const errorLine = (
    <p className="composer__error" id={errorId} role="alert">
      {error}
    </p>
  );
  const hintShown = floating && !error && hint;

  return (
    <div className={floating ? "composer composer--floating" : "composer"}>
      {error && !floating ? errorLine : null}
      {replyStrip}
      {voice && (voiceState.kind === "notice" || voiceState.kind === "starting") ? (
        <VoiceNotice state={voiceState} onOpenSettings={voice.openSettings} onDismiss={voice.dismissNotice} />
      ) : null}
      {/* The place of the "inline" emoji picker (capture window): empty it has no height, with the panel it pushes the field up. */}
      {floating && emoji?.placement === "inline" ? <div className="composer__emoji-host" ref={setEmojiHost} /> : null}
      {rich.filteredTags.length > 0 && !bar ? (
        <TagAutocomplete listId={tagListId} items={rich.filteredTags} activeIndex={rich.activeTagIndex} onSelect={rich.pickTag} onHover={rich.setTagIndex} />
      ) : null}
      {rich.filteredTemplates.length > 0 && !bar ? (
        <TemplateAutocomplete
          listId={templateListId}
          items={rich.filteredTemplates}
          activeIndex={rich.activeTemplateIndex}
          onSelect={rich.pickTemplate}
          onHover={rich.setTemplateIndex}
          onManage={onOpenTemplates}
        />
      ) : null}
      {richMarkdown && rich.formatOpen && !bar ? (
        <FormatBar preview={rich.preview} onCommand={rich.runFormat} onTogglePreview={rich.togglePreview} onOpenTemplates={onOpenTemplates} />
      ) : null}
      <div className={barClass(Boolean(error), Boolean(bar), hasTiles)}>
        {/* The tiles stand inside the box, on the line above the text, so the box and its focus line surround both. */}
        {hasTiles ? <div className="composer__tiles">{tiles}</div> : null}
        {buttons.attach ? (
          <IconButton icon="attach" label={t("composer.attach")} unavailable={viewOnly || !onAttach} onClick={onAttach} />
        ) : null}
        {/* The copy of the text in ::after sets the field height: it grows without measuring scripts. */}
        {richMarkdown && rich.preview ? (
          <div
            ref={previewRef}
            className={hasText ? "composer-preview markdown" : "composer-preview composer-preview--empty"}
            role="region"
            aria-label={t("composerFormat.preview")}
            tabIndex={0}
            onKeyDown={(event) => {
              if (event.key === "Escape" || ((event.metaKey || event.ctrlKey) && event.shiftKey && event.code === "KeyP")) {
                event.preventDefault();
                rich.setPreview(false);
              }
            }}
            {...(hasText ? { dangerouslySetInnerHTML: { __html: rich.previewHtml } } : { children: t("composerFormat.previewEmpty") })}
          />
        ) : (
          <div className="composer__field" data-replicated-value={value}>
            <textarea
              className="composer__input"
              ref={input}
              rows={1}
              value={value}
              placeholder={placeholder ?? t("composer.placeholder")}
              aria-label={t("composer.label")}
              aria-invalid={error ? true : undefined}
              aria-describedby={error ? errorId : hintShown ? hintId : undefined}
              aria-controls={
                rich.filteredTags.length > 0 && !bar
                  ? tagListId
                  : rich.filteredTemplates.length > 0 && !bar
                    ? templateListId
                    : undefined
              }
              aria-activedescendant={
                rich.filteredTags.length > 0 && !bar
                  ? tagOptionId(tagListId, rich.activeTagIndex)
                  : rich.filteredTemplates.length > 0 && !bar
                    ? templateOptionId(templateListId, rich.activeTemplateIndex)
                    : undefined
              }
              onChange={(event) => rich.onTextChange(event.target.value, event.target.selectionStart)}
              onSelect={(event) => rich.setCaret(event.currentTarget.selectionStart)}
              onClick={(event) => rich.setCaret(event.currentTarget.selectionStart)}
              onKeyDown={onKeyDown}
              onPaste={onPaste}
            />
          </div>
        )}
        {richMarkdown ? (
          <IconButton
            icon="format"
            label={t("composerFormat.toggle")}
            aria-pressed={rich.formatOpen}
            className={rich.formatOpen ? "composer-format__btn--active" : undefined}
            onClick={rich.toggleFormat}
          />
        ) : null}
        {buttons.emoji && emoji ? (
          <EmojiButton {...emoji} field={input} value={value} onChange={onChange} host={emojiHost} />
        ) : buttons.emoji ? (
          <IconButton icon="emoji" label={t("composer.emoji")} unavailable={viewOnly} />
        ) : null}
        {/* The right slot: "Send" for non-blank text, otherwise "microphone". Both buttons are the same size, the width does not jump. */}
        {canSend ? (
          <span className="composer__action" key="send">
            <IconButton icon="send" label={t("composer.send")} tone="accent" unavailable={!onSubmit} onClick={send} />
          </span>
        ) : buttons.voice ? (
          <span className="composer__action" key="voice">
            <IconButton
              icon="voice"
              label={t("composer.voice")}
              unavailable={viewOnly || !voice}
              onClick={voice?.start}
              aria-busy={voiceState.kind === "starting" ? true : undefined}
            />
          </span>
        ) : null}
      </div>
      {/* While recording, the bar stands under the tiles (the box above shows only them). */}
      {voice && bar ? <RecordingBar state={bar} controls={voice} /> : null}
      {floating ? (
        <div className="composer__status">
          {errorLine}
          {hintShown ? (
            <p className="composer__hint" id={hintId}>
              {hint}
            </p>
          ) : null}
        </div>
      ) : null}
    </div>
  );
}
