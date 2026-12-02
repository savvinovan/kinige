import { KinigeApiError } from "../KinigeApi";
import type { ExportImportMode } from "../generated/ExportImportMode";
import type { ExportImportReport } from "../generated/ExportImportReport";
import type { ExportInspectReport } from "../generated/ExportInspectReport";
import type { ExportReport } from "../generated/ExportReport";
import type { LinkPreview } from "../generated/LinkPreview";
import type { SharedMediaItem } from "../generated/SharedMediaItem";
import type { SharedMediaKind } from "../generated/SharedMediaKind";
import type { SharedMediaPage } from "../generated/SharedMediaPage";
import type { TagRenameReport } from "../generated/TagRenameReport";
import type { TagSummary } from "../generated/TagSummary";
import { mockTags } from "../mockTags";
import type { MockState } from "./MockState";

const URL_RE = /https?:\/\/[^\s<>"'`)]+/gi;

function extractMockUrls(body: string): string[] {
  const withoutCode = body.replace(/```[\s\S]*?```/g, "").replace(/`[^`]*`/g, "");
  const found = withoutCode.match(URL_RE) ?? [];
  const unique: string[] = [];
  for (const raw of found) {
    const cleaned = raw.replace(/[.,;:!?\]}]+$/, "");
    if (!unique.includes(cleaned)) unique.push(cleaned);
  }
  return unique;
}

function normalizeTag(raw: string): string | null {
  const stripped = raw.trim().replace(/^#/, "");
  if (stripped.length === 0 || stripped.length > 64) return null;
  if (!/^[\p{L}\p{N}_]+$/u.test(stripped)) return null;
  if (/^[0-9]+$/.test(stripped)) return null;
  return stripped.toLowerCase();
}

/** In-memory mock implementation of slice 16 commands (export/import, shared media, tags, link previews). */
export class MockSlice16 {
  mockExportReport: ExportReport | null = null;
  mockInspectReport: ExportInspectReport | null = null;
  mockImportReport: ExportImportReport | null = null;
  readonly mockPreviews = new Map<string, LinkPreview | null>();
  private inspected = false;

  constructor(private readonly s: MockState) {}

  exportJournal(): Promise<ExportReport | null> {
    return this.s.run("feedExtras", "export", () => {
      if (this.mockExportReport) return this.mockExportReport;
      const live = this.s.rows.filter((r) => r.deletedAt === null).length;
      const trash = this.s.rows.filter((r) => r.deletedAt !== null).length;
      const attachments = this.s.rows.reduce((sum, r) => sum + r.view.attachments.length, 0);
      const revisions = this.s.rows.reduce((sum, r) => sum + r.revisions.length, 0);
      return {
        outputDir: "/Users/me/Exports/kinige-export-2026-10-21",
        chats: this.s.chats.length,
        messages: live,
        trashMessages: trash,
        attachments,
        revisions,
        missingFiles: 0,
      };
    });
  }

  inspectJournalExport(): Promise<ExportInspectReport | null> {
    return this.s.run("feedExtras", "inspect", () => {
      this.inspected = true;
      if (this.mockInspectReport) return this.mockInspectReport;
      const dbIsEmpty = this.s.rows.length === 0 && this.s.chats.length <= 1;
      return {
        sourceDir: "/Users/me/Exports/kinige-export-2026-10-21",
        formatVersion: 1,
        exportedAt: "2026-10-21T12:00:00Z",
        chats: Math.max(1, this.s.chats.length),
        messages: Math.max(1, this.s.rows.filter((r) => r.deletedAt === null).length),
        trashMessages: this.s.rows.filter((r) => r.deletedAt !== null).length,
        attachments: 0,
        revisions: 0,
        dbIsEmpty,
      };
    });
  }

  importJournalExport(mode: ExportImportMode): Promise<ExportImportReport> {
    return this.s.run("feedExtras", `import ${mode}`, () => {
      if (!this.inspected && !this.mockImportReport) throw new KinigeApiError("import_session_expired");
      if (mode === "restore" && (this.s.rows.length > 0 || this.s.chats.length > 1) && !this.mockImportReport) {
        throw new KinigeApiError("export_restore_not_empty");
      }
      this.inspected = false;
      return (
        this.mockImportReport ?? {
          chatsImported: 1,
          messagesImported: 3,
          attachmentsImported: 0,
          revisionsImported: 0,
          conflicts: mode === "merge" ? 1 : 0,
          skipped: 0,
        }
      );
    });
  }

  listSharedMedia(chatId: string | null, kind: SharedMediaKind, limit = 100): Promise<SharedMediaPage> {
    return this.s.run("feedExtras", `media ${kind}`, () => {
      if (chatId && !this.s.chats.some((c) => c.id === chatId)) throw new KinigeApiError("chat_not_found");
      const chatById = new Map(this.s.chats.map((c) => [c.id, c]));
      const liveRows = this.s.rows
        .filter((r) => r.deletedAt === null && (!chatId || r.view.chatId === chatId))
        .sort((a, b) => b.view.createdAt - a.view.createdAt || b.view.id.localeCompare(a.view.id));

      const media: SharedMediaItem[] = [];
      const files: SharedMediaItem[] = [];
      const voice: SharedMediaItem[] = [];
      const links: SharedMediaItem[] = [];

      for (const row of liveRows) {
        const chat = chatById.get(row.view.chatId);
        const base = {
          messageId: row.view.id,
          chatId: row.view.chatId,
          chatTitle: chat?.title ?? "",
          chatIcon: chat?.icon ?? null,
          chatIsInbox: chat?.isInbox ?? false,
          chatColor: chat?.color ?? "grey",
          journalDate: row.view.journalDate,
          createdAt: row.view.createdAt,
          createdTz: row.view.createdTz,
          snippet: row.view.bodyMd.replace(/\s+/g, " ").trim().slice(0, 160),
        } as const;
        for (const att of row.view.attachments) {
          if (att.kind === "image" && !att.sticker) media.push({ ...base, attachment: att });
          else if (att.kind === "audio" && att.durationMs !== null) voice.push({ ...base, attachment: att });
          else if (att.kind !== "image") files.push({ ...base, attachment: att });
        }
        for (const url of extractMockUrls(row.view.bodyMd)) {
          links.push({ ...base, url });
        }
      }

      const selected = kind === "media" ? media : kind === "files" ? files : kind === "voice" ? voice : links;
      return {
        items: selected.slice(0, limit),
        counts: { media: media.length, files: files.length, voice: voice.length, links: links.length },
        hasMore: selected.length > limit,
      };
    });
  }

  listTags(chatId: string | null = null): Promise<TagSummary[]> {
    return this.s.run("feedExtras", "listTags", () => {
      const counts = new Map<string, number>();
      for (const row of this.s.rows) {
        if (row.deletedAt !== null) continue;
        if (chatId && row.view.chatId !== chatId) continue;
        for (const tag of row.view.tags) {
          counts.set(tag, (counts.get(tag) ?? 0) + 1);
        }
      }
      return [...counts.entries()]
        .map(([tag, count]) => ({ tag, count }))
        .sort((a, b) => b.count - a.count || a.tag.localeCompare(b.tag));
    });
  }

  renameTag(fromTag: string, toTag: string): Promise<TagRenameReport> {
    return this.s.run("feedExtras", `renameTag ${fromTag} -> ${toTag}`, () => {
      const from = normalizeTag(fromTag);
      const to = normalizeTag(toTag);
      if (!from || !to) throw new KinigeApiError("tag_invalid");
      if (from === to) return { updated: 0, skipped: 0 };
      let updated = 0;
      let skipped = 0;
      const escaped = from.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
      const re = new RegExp(`(^|[^\\p{L}\\p{N}_#&\\\\])#${escaped}(?=[^\\p{L}\\p{N}_]|$)`, "giu");
      for (const row of this.s.rows) {
        if (row.deletedAt !== null) continue;
        if (!row.view.tags.includes(from)) continue;
        if (row.view.readOnly) {
          skipped += 1;
          continue;
        }
        const nextBody = row.view.bodyMd.replace(re, `$1#${to}`);
        if (nextBody !== row.view.bodyMd) {
          row.revisions.push(row.view.bodyMd);
          row.view = { ...row.view, bodyMd: nextBody, tags: mockTags(nextBody), hasRevisions: true };
          updated += 1;
        }
      }
      return { updated, skipped };
    });
  }

  fetchLinkPreview(url: string): Promise<LinkPreview | null> {
    return this.s.run("feedExtras", "linkPreview", () => {
      if (!this.s.settings.linkPreviews) return null;
      if (this.mockPreviews.has(url)) return this.mockPreviews.get(url) ?? null;
      try {
        const parsed = new URL(url);
        return {
          url,
          title: parsed.hostname,
          description: parsed.pathname === "/" ? undefined : parsed.pathname,
          siteName: parsed.hostname,
        };
      } catch {
        return null;
      }
    });
  }
}
