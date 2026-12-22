import { KinigeApiError } from "../KinigeApi";
import { DEFAULT_RU_TEMPLATES } from "../demoData";
import type { JournalStats } from "../generated/JournalStats";
import type { NoteTemplate } from "../generated/NoteTemplate";
import type { StatsChatCount } from "../generated/StatsChatCount";
import type { StatsDayPoint } from "../generated/StatsDayPoint";
import type { TagSummary } from "../generated/TagSummary";
import { mockJournalDate } from "../mockRules";
import type { MockState } from "./MockState";

const MAX_TEMPLATES = 50;

const DEFAULT_EN_TEMPLATES: readonly NoteTemplate[] = [
  {
    id: "builtin-morning",
    slug: "morning",
    title: "Morning Pages",
    body: "## Morning — {{date}} ({{weekday}})\n\nTop focus today:\n- [ ] \n\nThoughts:\n",
  },
  {
    id: "builtin-review",
    slug: "review",
    title: "Daily Review",
    body: "## Daily Review — {{date}}\n\n**Wins:**\n- \n\n**To improve:**\n- \n\n**Grateful for:**\n- ",
  },
  {
    id: "builtin-meeting",
    slug: "meeting",
    title: "Meeting Notes",
    body: "## Meeting ({{date}} {{time}})\n\n**Attendees:** \n**Context:** \n\n**Action items:**\n- [ ] ",
  },
  {
    id: "builtin-idea",
    slug: "idea",
    title: "Idea",
    body: "## Idea #idea\n\n**Core thought:** \n**Why it matters:** \n**First step:**\n- [ ] ",
  },
];

const ID_RE = /^[a-zA-Z0-9_-]{1,64}$/;
const SLUG_RE = /^[\p{L}\p{N}_-]{1,32}$/u;
const TAG_RE = /(?:^|[\s([{"'«])#([\p{L}\p{N}_-]+)/gu;

function normalizeTemplate(raw: NoteTemplate): NoteTemplate | null {
  const id = raw.id.trim();
  const slug = raw.slug.trim().replace(/^\/+/, "").toLowerCase();
  const title = raw.title.trim();
  const body = raw.body.replaceAll("\0", "");
  if (!ID_RE.test(id) || !SLUG_RE.test(slug)) return null;
  if (title.length === 0 || title.length > 80) return null;
  if (body.trim().length === 0 || body.length > 8000) return null;
  return { id, slug, title, body };
}

function countWords(text: string): number {
  return text.split(/\s+/).filter((tok) => /[\p{L}\p{N}]/u.test(tok)).length;
}

function formatYmdUtc(d: Date): string {
  const y = d.getUTCFullYear();
  const m = String(d.getUTCMonth() + 1).padStart(2, "0");
  const day = String(d.getUTCDate()).padStart(2, "0");
  return `${y}-${m}-${day}`;
}

function addDaysYmd(ymd: string, delta: number): string {
  const [y = 1970, m = 1, d = 1] = ymd.split("-").map(Number);
  const dt = new Date(Date.UTC(y, m - 1, d + delta));
  return formatYmdUtc(dt);
}

function weekdayMon0(ymd: string): number {
  const [y = 1970, m = 1, d = 1] = ymd.split("-").map(Number);
  const jsDay = new Date(Date.UTC(y, m - 1, d)).getUTCDay(); // 0=Sun..6=Sat
  return (jsDay + 6) % 7;
}

function computeStreaks(dates: Set<string>, today: string): [number, number] {
  if (dates.size === 0) return [0, 0];
  const sorted = [...dates].sort();
  let longest = 1;
  let run = 1;
  for (let i = 1; i < sorted.length; i += 1) {
    const prev = sorted[i - 1];
    const curr = sorted[i];
    if (prev && curr && addDaysYmd(prev, 1) === curr) {
      run += 1;
      if (run > longest) longest = run;
    } else {
      run = 1;
    }
  }
  const yesterday = addDaysYmd(today, -1);
  let anchor = dates.has(today) ? today : dates.has(yesterday) ? yesterday : null;
  if (!anchor) return [0, longest];
  let current = 0;
  while (anchor && dates.has(anchor)) {
    current += 1;
    anchor = addDaysYmd(anchor, -1);
  }
  return [current, Math.max(longest, current)];
}

/** In-memory mock for Slice 18: Note Templates and Journal Statistics & Streaks. */
export class MockSlice18 {
  private templates: NoteTemplate[] | null = null;

  constructor(private readonly s: MockState) {}

  private ensureTemplates(): NoteTemplate[] {
    if (this.templates === null) {
      const defaults = this.s.language === "en" ? DEFAULT_EN_TEMPLATES : DEFAULT_RU_TEMPLATES;
      this.templates = defaults.map((t) => ({ ...t }));
    }
    return this.templates;
  }

  listNoteTemplates(): Promise<NoteTemplate[]> {
    return this.s.run("feedExtras", "listNoteTemplates", () => this.ensureTemplates().map((t) => ({ ...t })));
  }

  saveNoteTemplate(raw: NoteTemplate): Promise<NoteTemplate> {
    return this.s.run("feedExtras", `saveNoteTemplate ${raw.id}`, () => {
      const norm = normalizeTemplate(raw);
      if (!norm) throw new KinigeApiError("template_invalid");
      const list = this.ensureTemplates();
      if (list.some((item) => item.id !== norm.id && item.slug === norm.slug)) {
        throw new KinigeApiError("template_invalid");
      }
      const idx = list.findIndex((item) => item.id === norm.id);
      if (idx >= 0) {
        list[idx] = norm;
      } else {
        if (list.length >= MAX_TEMPLATES) throw new KinigeApiError("template_limit");
        list.push(norm);
      }
      return { ...norm };
    });
  }

  deleteNoteTemplate(id: string): Promise<void> {
    return this.s.run("feedExtras", `deleteNoteTemplate ${id}`, () => {
      const trimmed = id.trim();
      if (!trimmed) throw new KinigeApiError("template_invalid");
      const list = this.ensureTemplates();
      this.templates = list.filter((item) => item.id !== trimmed);
    });
  }

  getJournalStats(): Promise<JournalStats> {
    return this.s.run("feedExtras", "getJournalStats", () => {
      const today = mockJournalDate(this.s.now());
      const chatMap = new Map(this.s.chats.map((c) => [c.id, c]));
      const perDay = new Map<string, { entries: number; words: number }>();
      const perChat = new Map<string, number>();
      const perTag = new Map<string, number>();
      const activeDates = new Set<string>();
      const byWeekday = Array<number>(7).fill(0);
      const byHour = Array<number>(24).fill(0);
      let totalEntries = 0;
      let totalWords = 0;
      let openTasks = 0;
      let completedTasks = 0;

      for (const row of this.s.rows) {
        if (row.deletedAt !== null) continue;
        if (!chatMap.has(row.view.chatId)) continue;
        totalEntries += 1;
        const words = countWords(row.view.bodyMd);
        totalWords += words;
        const d = row.view.journalDate;
        activeDates.add(d);
        const dayAcc = perDay.get(d) ?? { entries: 0, words: 0 };
        dayAcc.entries += 1;
        dayAcc.words += words;
        perDay.set(d, dayAcc);
        byWeekday[weekdayMon0(d)] = (byWeekday[weekdayMon0(d)] ?? 0) + 1;
        const hr = new Date(row.view.createdAt).getHours();
        byHour[hr] = (byHour[hr] ?? 0) + 1;
        if (row.view.isTask) {
          if (row.view.taskDoneAt !== null) completedTasks += 1;
          else openTasks += 1;
        }
        perChat.set(row.view.chatId, (perChat.get(row.view.chatId) ?? 0) + 1);
        const seenTags = new Set<string>();
        for (const m of row.view.bodyMd.matchAll(TAG_RE)) {
          const tag = m[1]?.toLowerCase();
          if (tag && !seenTags.has(tag)) {
            seenTags.add(tag);
            perTag.set(tag, (perTag.get(tag) ?? 0) + 1);
          }
        }
      }

      const last30Days: StatsDayPoint[] = [];
      for (let offset = -29; offset <= 0; offset += 1) {
        const date = addDaysYmd(today, offset);
        const bucket = perDay.get(date);
        last30Days.push({ date, entries: bucket?.entries ?? 0, words: bucket?.words ?? 0 });
      }
      const entriesLast30Days = last30Days.reduce((acc, p) => acc + p.entries, 0);
      const entriesLast7Days = last30Days.slice(-7).reduce((acc, p) => acc + p.entries, 0);
      const [currentStreak, longestStreak] = computeStreaks(activeDates, today);

      const topChats: StatsChatCount[] = [...perChat.entries()]
        .map(([chatId, entries]) => {
          const chat = chatMap.get(chatId)!;
          return {
            chatId,
            title: chat.title,
            icon: chat.icon,
            color: chat.color,
            isInbox: chat.isInbox,
            entries,
          };
        })
        .sort((a, b) => b.entries - a.entries || Number(b.isInbox) - Number(a.isInbox) || a.title.localeCompare(b.title))
        .slice(0, 6);

      const topTags: TagSummary[] = [...perTag.entries()]
        .map(([tag, count]) => ({ tag, count }))
        .sort((a, b) => b.count - a.count || a.tag.localeCompare(b.tag))
        .slice(0, 10);

      return {
        today,
        totalEntries,
        totalWords,
        activeDays: activeDates.size,
        currentStreak,
        longestStreak,
        entriesLast7Days,
        entriesLast30Days,
        openTasks,
        completedTasks,
        last30Days,
        byWeekday,
        byHour,
        topChats,
        topTags,
      };
    });
  }
}
