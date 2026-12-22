import { KinigeApiError } from "../KinigeApi";
import type { FeedExtrasApi } from "../feedExtras";
import type { ForestTarget } from "../generated/ForestTarget";
import type { MessageRevisionView } from "../generated/MessageRevisionView";
import type { MessageView } from "../generated/MessageView";
import type { SmartEntry } from "../generated/SmartEntry";
import type { SmartViewKind } from "../generated/SmartViewKind";
import type { SmartViewPage } from "../generated/SmartViewPage";
import type { UpdateInfo } from "../generated/UpdateInfo";
import { compareFeed } from "../mockData";
import { isRealDate } from "../mockRules";
import { MockSlice16 } from "./MockSlice16";
import { MockSlice17 } from "./MockSlice17";
import { MockSlice18 } from "./MockSlice18";
import type { MockState } from "./MockState";

/** In-memory implementation of slice 14–18 main-window feed extras, updater, export, media, tags, previews, chat trash, semantic search, templates & stats. */
export class MockFeedExtras implements FeedExtrasApi {
  readonly rereadDays = new Set<string>();
  mockUpdate: UpdateInfo | null = null;
  installCalls = 0;
  readonly slice16: MockSlice16;
  readonly slice17: MockSlice17;
  readonly slice18: MockSlice18;

  constructor(private readonly s: MockState) {
    this.slice16 = new MockSlice16(s);
    this.slice17 = new MockSlice17(s);
    this.slice18 = new MockSlice18(s);
  }

  deleteMessages(ids: readonly string[]): Promise<number> {
    return this.s.run("feedExtras", `delete ${ids.length}`, () => {
      const now = this.s.now().getTime();
      const unique = [...new Set(ids)];
      const targets = unique.map((id) => this.s.rows.find((r) => r.view.id === id)).filter((r) => r !== undefined);
      for (const row of targets) this.s.writable(row);
      let changed = 0;
      for (const row of targets) {
        if (row.deletedAt === null) {
          row.deletedAt = now;
          changed += 1;
        }
      }
      return changed;
    });
  }

  restoreMessages(ids: readonly string[]): Promise<number> {
    return this.s.run("feedExtras", `restore ${ids.length}`, () => {
      const unique = [...new Set(ids)];
      const targets = unique.map((id) => this.s.rows.find((r) => r.view.id === id)).filter((r) => r !== undefined);
      for (const row of targets) this.s.writable(row);
      let restored = 0;
      for (const row of targets) {
        if (row.deletedAt !== null) {
          row.deletedAt = null;
          restored += 1;
        }
      }
      return restored;
    });
  }

  moveMessages(ids: readonly string[], chatId: string): Promise<number> {
    return this.s.run("feedExtras", `move ${ids.length} ${chatId}`, () => {
      if (!this.s.chats.some((c) => c.id === chatId)) throw new KinigeApiError("chat_not_found");
      const unique = [...new Set(ids)];
      const targets = unique.map((id) => this.s.rows.find((r) => r.view.id === id)).filter((r) => r !== undefined);
      for (const row of targets) {
        this.s.writable(row);
        if (row.deletedAt !== null) throw new KinigeApiError("message_in_trash");
      }
      let moved = 0;
      for (const row of targets) {
        if (row.view.chatId !== chatId) {
          row.view = { ...row.view, chatId };
          moved += 1;
        }
      }
      return moved;
    });
  }

  listMessageRevisions(id: string): Promise<MessageRevisionView[]> {
    return this.s.run("feedExtras", `revisions ${id}`, () => {
      const row = this.s.row(id);
      const baseTime = row.view.createdAt;
      return [...row.revisions]
        .map((bodyMd, index) => ({
          id: `${id}-rev-${index + 1}`,
          savedAt: baseTime + (index + 1) * 60_000,
          reason: "edit",
          bodyMd,
        }))
        .reverse();
    });
  }

  getDateJumpTarget(chatId: string, date: string): Promise<ForestTarget | null> {
    return this.s.run("feedExtras", `jump ${chatId} ${date}`, () => {
      if (!isRealDate(date)) throw new KinigeApiError("invalid_date");
      if (!this.s.chats.some((c) => c.id === chatId)) throw new KinigeApiError("chat_not_found");
      const live = this.s.rows
        .filter((r) => r.view.chatId === chatId && r.deletedAt === null)
        .map((r) => r.view)
        .sort(compareFeed);
      if (live.length === 0) return null;
      const exact = live.find((m) => m.journalDate === date);
      if (exact) return { chatId, messageId: exact.id, journalDate: exact.journalDate };
      const earlierDays = live.filter((m) => m.journalDate < date);
      if (earlierDays.length > 0) {
        const targetDay = earlierDays[earlierDays.length - 1]?.journalDate;
        const first = live.find((m) => m.journalDate === targetDay);
        return first ? { chatId, messageId: first.id, journalDate: first.journalDate } : null;
      }
      const firstLater = live[0];
      return firstLater ? { chatId, messageId: firstLater.id, journalDate: firstLater.journalDate } : null;
    });
  }

  getRandomEntry(chatId?: string | null): Promise<ForestTarget | null> {
    return this.s.run("feedExtras", `random ${chatId ?? "all"}`, () => {
      if (chatId && !this.s.chats.some((c) => c.id === chatId)) throw new KinigeApiError("chat_not_found");
      const live = this.s.rows
        .filter((r) => r.deletedAt === null && (!chatId || r.view.chatId === chatId))
        .map((r) => r.view);
      if (live.length === 0) return null;
      const picked = live[Math.floor(Math.random() * live.length)] ?? live[0];
      return picked ? { chatId: picked.chatId, messageId: picked.id, journalDate: picked.journalDate } : null;
    });
  }

  listSmartEntries(kind: SmartViewKind, limit = 100): Promise<SmartViewPage> {
    return this.s.run("feedExtras", `smart ${kind}`, () => {
      const clamped = Math.max(1, Math.min(200, limit));
      const chatById = new Map(this.s.chats.map((c) => [c.id, c]));
      const live = this.s.rows.filter((r) => r.deletedAt === null && chatById.has(r.view.chatId));
      const favoritesCount = live.filter((r) => r.view.favoriteAt !== null).length;
      const openTasksCount = live.filter((r) => r.view.isTask && r.view.taskDoneAt === null).length;
      const filtered = live
        .filter((r) => {
          if (kind === "favorites") return r.view.favoriteAt !== null;
          if (kind === "tasks_open") return r.view.isTask && r.view.taskDoneAt === null;
          if (kind === "tasks_done") return r.view.isTask && r.view.taskDoneAt !== null;
          return r.view.isTask;
        })
        .sort((a, b) => {
          if (kind === "favorites") return (b.view.favoriteAt ?? 0) - (a.view.favoriteAt ?? 0);
          if (kind === "tasks_done") return (b.view.taskDoneAt ?? 0) - (a.view.taskDoneAt ?? 0);
          if (kind === "tasks_all") {
            const doneDiff = Number(a.view.taskDoneAt !== null) - Number(b.view.taskDoneAt !== null);
            if (doneDiff !== 0) return doneDiff;
          }
          return compareFeed(b.view, a.view);
        });
      const hasMore = filtered.length > clamped;
      const items: SmartEntry[] = filtered.slice(0, clamped).map((r) => {
        const chat = chatById.get(r.view.chatId)!;
        return {
          message: r.view,
          chatTitle: chat.title,
          chatIcon: chat.icon,
          chatIsInbox: chat.isInbox,
          chatColor: chat.color,
        };
      });
      return { items, favoritesCount, openTasksCount, hasMore };
    });
  }

  listPinnedMessages(chatId: string): Promise<MessageView[]> {
    return this.s.run("feedExtras", `pinned ${chatId}`, () => {
      if (!this.s.chats.some((c) => c.id === chatId)) throw new KinigeApiError("chat_not_found");
      return this.s.rows
        .filter((r) => r.deletedAt === null && r.view.chatId === chatId && (r.view.pinnedAt ?? null) !== null)
        .map((r) => r.view)
        .sort((a, b) => (b.pinnedAt ?? 0) - (a.pinnedAt ?? 0))
        .slice(0, 50);
    });
  }

  recordForestReread(date: string): Promise<void> {
    return this.s.run("feedExtras", `reread ${date}`, () => {
      if (!isRealDate(date)) throw new KinigeApiError("invalid_date");
      this.rereadDays.add(date);
    });
  }

  checkForUpdate(): Promise<UpdateInfo | null> {
    return this.s.run("feedExtras", "check update", () => this.mockUpdate);
  }

  installUpdate(): Promise<void> {
    return this.s.run("feedExtras", "install update", () => {
      this.installCalls += 1;
    });
  }

  onUpdateDownloadProgress(): Promise<() => void> {
    return Promise.resolve(() => undefined);
  }

  exportJournal: FeedExtrasApi["exportJournal"] = () => this.slice16.exportJournal();
  inspectJournalExport: FeedExtrasApi["inspectJournalExport"] = () => this.slice16.inspectJournalExport();
  importJournalExport: FeedExtrasApi["importJournalExport"] = (mode) => this.slice16.importJournalExport(mode);
  listSharedMedia: FeedExtrasApi["listSharedMedia"] = (chatId, kind, limit) => this.slice16.listSharedMedia(chatId, kind, limit);
  listTags: FeedExtrasApi["listTags"] = (chatId) => this.slice16.listTags(chatId);
  renameTag: FeedExtrasApi["renameTag"] = (fromTag, toTag) => this.slice16.renameTag(fromTag, toTag);
  fetchLinkPreview: FeedExtrasApi["fetchLinkPreview"] = (url) => this.slice16.fetchLinkPreview(url);
  deleteChat: FeedExtrasApi["deleteChat"] = (id) => this.slice17.deleteChat(id);
  restoreChat: FeedExtrasApi["restoreChat"] = (id) => this.slice17.restoreChat(id);
  listTrashedChats: FeedExtrasApi["listTrashedChats"] = () => this.slice17.listTrashedChats();
  purgeChat: FeedExtrasApi["purgeChat"] = (id) => this.slice17.purgeChat(id);
  searchSemantic: FeedExtrasApi["searchSemantic"] = (query, filters, limit) => this.slice17.searchSemantic(query, filters, limit);
  getJournalStats: FeedExtrasApi["getJournalStats"] = () => this.slice18.getJournalStats();
  listNoteTemplates: FeedExtrasApi["listNoteTemplates"] = () => this.slice18.listNoteTemplates();
  saveNoteTemplate: FeedExtrasApi["saveNoteTemplate"] = (template) => this.slice18.saveNoteTemplate(template);
  deleteNoteTemplate: FeedExtrasApi["deleteNoteTemplate"] = (id) => this.slice18.deleteNoteTemplate(id);
}
