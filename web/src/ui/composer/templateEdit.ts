import type { Language } from "../../i18n";
import { insideCodeFence, type TextEdit } from "./markdownEdit";

export interface SlashTokenMatch {
  start: number;
  query: string;
}

const SLASH_QUERY_RE = /(^|\s)\/([\p{L}\p{N}_-]*)$/u;
const SLASH_TAIL_RE = /^[\p{L}\p{N}_-]+/u;

/** Detects an active `/template` command being typed at `caret` outside open code fences. */
export function activeSlashQuery(value: string, caret: number): SlashTokenMatch | null {
  if (caret < 1 || insideCodeFence(value, caret)) return null;
  const before = value.slice(0, caret);
  const lineStart = before.lastIndexOf("\n") + 1;
  const linePart = before.slice(lineStart);
  const match = SLASH_QUERY_RE.exec(linePart);
  if (!match) return null;
  const prefixLen = match[1]?.length ?? 0;
  const query = match[2] ?? "";
  if (query.length > 32) return null;
  return { start: lineStart + match.index + prefixLen, query };
}

/** Expands `{{date}}`, `{{time}}`, and `{{weekday}}` dynamic placeholders using local time. */
export function expandTemplateBody(body: string, now: Date, language: Language): string {
  const y = now.getFullYear();
  const m = String(now.getMonth() + 1).padStart(2, "0");
  const d = String(now.getDate()).padStart(2, "0");
  const hh = String(now.getHours()).padStart(2, "0");
  const mm = String(now.getMinutes()).padStart(2, "0");
  const dateStr = `${y}-${m}-${d}`;
  const timeStr = `${hh}:${mm}`;
  const weekday = new Intl.DateTimeFormat(language === "ru" ? "ru-RU" : "en-US", {
    weekday: "long",
  }).format(now);

  return body
    .replaceAll("{{date}}", dateStr)
    .replaceAll("{{time}}", timeStr)
    .replaceAll("{{weekday}}", weekday);
}

/** Replaces the active `/query` token with the expanded template body. */
export function applyTemplateSuggestion(
  value: string,
  tokenStart: number,
  caret: number,
  expanded: string,
): TextEdit {
  const before = value.slice(0, tokenStart);
  const rawAfter = value.slice(caret);
  const tailLen = SLASH_TAIL_RE.exec(rawAfter)?.[0].length ?? 0;
  const after = rawAfter.slice(tailLen);
  const nextCaret = tokenStart + expanded.length;
  return { value: before + expanded + after, start: nextCaret, end: nextCaret };
}
