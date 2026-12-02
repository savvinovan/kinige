import { KinigeApiError } from "../KinigeApi";
import type { FeedExtrasApi } from "../feedExtras";
import type { ForestTarget } from "../generated/ForestTarget";
import type { MessageRevisionView } from "../generated/MessageRevisionView";
import { compareFeed } from "../mockData";
import { isRealDate } from "../mockRules";
import type { MockState } from "./MockState";

/** In-memory implementation of slice 14 batch operations, version history, date jump, and random entry. */
export class MockFeedExtras implements FeedExtrasApi {
  constructor(private readonly s: MockState) {}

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
      if (exact) return { chatId, messageId: exact.id };
      const earlierDays = live.filter((m) => m.journalDate < date);
      if (earlierDays.length > 0) {
        const targetDay = earlierDays[earlierDays.length - 1]?.journalDate;
        const first = live.find((m) => m.journalDate === targetDay);
        return first ? { chatId, messageId: first.id } : null;
      }
      const firstLater = live[0];
      return firstLater ? { chatId, messageId: firstLater.id } : null;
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
      return picked ? { chatId: picked.chatId, messageId: picked.id } : null;
    });
  }
}
