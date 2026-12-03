import { useEffect, useMemo, useState } from "react";
import type { LinkPreview } from "../../api/generated/LinkPreview";
import { Icon } from "../icons/Icon";
import { useLinkPreviewContext } from "./LinkPreviewContext";
import "./link-preview.css";

const FIRST_URL_RE = /(?:^|[^a-zA-Z0-9_])(https?:\/\/[^\s<>"'`]+)/i;

function trimBalancedParens(raw: string): string {
  let out = raw;
  while (out.length > 0) {
    const last = out[out.length - 1];
    if (last === "." || last === "," || last === ";" || last === ":" || last === "!" || last === "?" || last === "]" || last === "}") {
      out = out.slice(0, -1);
    } else if (last === ")") {
      const opens = (out.match(/\(/g) ?? []).length;
      const closes = (out.match(/\)/g) ?? []).length;
      if (closes > opens) out = out.slice(0, -1);
      else break;
    } else {
      break;
    }
  }
  return out;
}

function firstHttpUrl(markdown: string): string | null {
  const withoutCode = markdown
    .replace(/```[\s\S]*?```/g, "")
    .replace(/~~~[\s\S]*?~~~/g, "")
    .replace(/`[^`]*`/g, "");
  const match = withoutCode.match(FIRST_URL_RE);
  if (!match?.[1]) return null;
  const cleaned = trimBalancedParens(match[1]);
  try {
    const parsed = new URL(cleaned);
    if (parsed.protocol !== "http:" && parsed.protocol !== "https:") return null;
    return parsed.href;
  } catch {
    return null;
  }
}

function hostOf(url: string): string {
  try {
    return new URL(url).hostname;
  } catch {
    return url;
  }
}

interface LinkPreviewCardProps {
  markdown: string;
  onOpenLink?: (url: string) => void;
}

/**
 * Opt-in text-only OpenGraph link preview card (PRD §2.3, slice 16).
 * Fires zero requests when `LinkPreviewContext.enabled` is false.
 */
export function LinkPreviewCard({ markdown, onOpenLink }: LinkPreviewCardProps) {
  const { enabled, fetchPreview } = useLinkPreviewContext();
  const url = useMemo(() => (enabled ? firstHttpUrl(markdown) : null), [enabled, markdown]);
  const [result, setResult] = useState<{ url: string; preview: LinkPreview | null } | null>(null);

  useEffect(() => {
    if (!enabled || !url) return;
    let active = true;
    void fetchPreview(url)
      .then((preview) => {
        if (active) setResult({ url, preview });
      })
      .catch(() => {
        if (active) setResult({ url, preview: null });
      });
    return () => {
      active = false;
    };
  }, [enabled, url, fetchPreview]);

  if (!enabled || !url || result?.url !== url || !result.preview) return null;
  const { preview } = result;
  const site = preview.siteName ?? hostOf(preview.url);

  return (
    <button
      type="button"
      className="link-preview"
      onClick={() => onOpenLink?.(url)}
    >
      <span className="link-preview__site">
        <Icon name="link" />
        <span>{site}</span>
      </span>
      <span className="link-preview__title">{preview.title}</span>
      {preview.description ? <span className="link-preview__desc">{preview.description}</span> : null}
    </button>
  );
}
