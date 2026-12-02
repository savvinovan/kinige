import type { KeyboardEvent } from "react";

export interface TextEdit {
  value: string;
  start: number;
  end: number;
}

const URL_RE = /^https?:\/\/\S+$/i;
const CHECKLIST_RE = /^([ \t]*)([-*+]\s+\[[ xX]\] )(.*)$/;
const BULLET_RE = /^([ \t]*)([-*+] )(.*)$/;
const ORDERED_RE = /^([ \t]*)(\d+)(\. )(.*)$/;

/** Inside a code block (an odd number of ``` fences is open) Enter is a new line, not submit (spec §5). */
export function insideCodeFence(text: string, caret: number): boolean {
  const fences = text.slice(0, caret).match(/^```/gm);
  return (fences?.length ?? 0) % 2 === 1;
}

/** True when `marker` wraps `[start, end]` externally without being part of a double-asterisk `**` delimiter. */
function wrappedOutside(before: string, after: string, marker: string): boolean {
  if (!before.endsWith(marker) || !after.startsWith(marker)) return false;
  if (marker === "*" && before.endsWith("**") && after.startsWith("**")) return false;
  return true;
}

/** Wraps or unwraps the selection `[start, end]` with a symmetric Markdown delimiter (`**`, `*`, `` ` ``, `~~`). */
function toggleWrap(value: string, start: number, end: number, marker: string): TextEdit {
  const m = marker.length;
  const before = value.slice(0, start);
  const selected = value.slice(start, end);
  const after = value.slice(end);

  // Case 1: markers immediately outside the selection -> unwrap.
  if (wrappedOutside(before, after, marker)) {
    return {
      value: before.slice(0, -m) + selected + after.slice(m),
      start: start - m,
      end: end - m,
    };
  }
  // Case 2: selection itself is a single wrapped span -> unwrap (avoid corrupting `**a** and **b**`).
  if (selected.length >= m * 2 && selected.startsWith(marker) && selected.endsWith(marker)) {
    const inner = selected.slice(m, -m);
    const isSingleItalic = marker !== "*" || !(selected.startsWith("**") && selected.endsWith("**"));
    if (isSingleItalic && !inner.includes(marker)) {
      return {
        value: before + inner + after,
        start,
        end: start + inner.length,
      };
    }
  }
  // Case 3: wrap selection (or insert pair with caret inside when collapsed).
  return {
    value: before + marker + selected + marker + after,
    start: start + m,
    end: end + m,
  };
}

/** Inserts or wraps a Markdown link `[label](url)` around `[start, end]`. */
function applyLink(value: string, start: number, end: number): TextEdit {
  const before = value.slice(0, start);
  const selected = value.slice(start, end);
  const after = value.slice(end);
  if (selected.length > 0 && URL_RE.test(selected.trim())) {
    const url = selected.trim();
    const inserted = `[](${url})`;
    return { value: before + inserted + after, start: start + 1, end: start + 1 };
  }
  if (selected.length > 0) {
    const inserted = `[${selected}](url)`;
    const urlStart = start + selected.length + 3;
    return { value: before + inserted + after, start: urlStart, end: urlStart + 3 };
  }
  const inserted = "[](url)";
  return { value: before + inserted + after, start: start + 1, end: start + 1 };
}

/**
 * Handles Markdown formatting keyboard shortcuts using physical `event.code` (works on Russian layouts too):
 * `⌘/Ctrl+B` bold, `⌘/Ctrl+I` italic, `⌘/Ctrl+E` inline code, `⌘/Ctrl+Shift+X` strikethrough, `⌘/Ctrl+K` link.
 */
export function applyMarkdownShortcut(
  value: string,
  start: number,
  end: number,
  event: Pick<KeyboardEvent, "metaKey" | "ctrlKey" | "shiftKey" | "altKey" | "code">,
): TextEdit | null {
  if (!(event.metaKey || event.ctrlKey) || event.altKey) return null;
  if (!event.shiftKey && event.code === "KeyB") return toggleWrap(value, start, end, "**");
  if (!event.shiftKey && event.code === "KeyI") return toggleWrap(value, start, end, "*");
  if (!event.shiftKey && event.code === "KeyE") return toggleWrap(value, start, end, "`");
  if (event.shiftKey && event.code === "KeyX") return toggleWrap(value, start, end, "~~");
  if (!event.shiftKey && event.code === "KeyK") return applyLink(value, start, end);
  return null;
}

/**
 * Auto-continues bullet lists (`- `, `* `, `+ `), checklists (`- [ ] `, `- [x] ` → `- [ ] `), and numbered
 * lists (`1. ` → `2. `) when inserting a newline via `Shift+Enter` outside open code fences.
 * Pressing `Shift+Enter` on an empty list item removes the marker cleanly.
 */
export function continueListOnNewline(value: string, start: number, end: number): TextEdit | null {
  if (insideCodeFence(value, start)) return null;
  const lineStart = value.lastIndexOf("\n", start - 1) + 1;
  const lineBeforeCaret = value.slice(lineStart, start);
  const restAfterEnd = value.slice(end);

  const check = CHECKLIST_RE.exec(lineBeforeCaret);
  if (check) {
    const [, indent = "", , content = ""] = check;
    if (content.trim() === "" && (restAfterEnd === "" || restAfterEnd.startsWith("\n"))) {
      return { value: value.slice(0, lineStart) + indent + restAfterEnd, start: lineStart + indent.length, end: lineStart + indent.length };
    }
    const next = `\n${indent}- [ ] `;
    return { value: value.slice(0, start) + next + restAfterEnd, start: start + next.length, end: start + next.length };
  }

  const bullet = BULLET_RE.exec(lineBeforeCaret);
  if (bullet) {
    const [, indent = "", marker = "- ", content = ""] = bullet;
    if (content.trim() === "" && (restAfterEnd === "" || restAfterEnd.startsWith("\n"))) {
      return { value: value.slice(0, lineStart) + indent + restAfterEnd, start: lineStart + indent.length, end: lineStart + indent.length };
    }
    const next = `\n${indent}${marker}`;
    return { value: value.slice(0, start) + next + restAfterEnd, start: start + next.length, end: start + next.length };
  }

  const ordered = ORDERED_RE.exec(lineBeforeCaret);
  if (ordered) {
    const [, indent = "", digits = "1", suffix = ". ", content = ""] = ordered;
    if (content.trim() === "" && (restAfterEnd === "" || restAfterEnd.startsWith("\n"))) {
      return { value: value.slice(0, lineStart) + indent + restAfterEnd, start: lineStart + indent.length, end: lineStart + indent.length };
    }
    const nextNum = Number.parseInt(digits, 10) + 1;
    if (!Number.isSafeInteger(nextNum)) return null;
    const next = `\n${indent}${nextNum}${suffix}`;
    return { value: value.slice(0, start) + next + restAfterEnd, start: start + next.length, end: start + next.length };
  }

  return null;
}

/** Applies a `TextEdit` to a controlled textarea and restores its caret/selection on the next frame. */
export function applyTextareaEdit(
  field: HTMLTextAreaElement,
  edit: TextEdit,
  onChange: (value: string) => void,
): void {
  onChange(edit.value);
  requestAnimationFrame(() => {
    if (document.activeElement === field) {
      field.setSelectionRange(edit.start, edit.end);
    }
  });
}
