import { INBOX_ID, KinigeApiError } from "../KinigeApi";
import type { ChatSummary } from "../generated/ChatSummary";
import type { SearchFilters } from "../generated/SearchFilters";
import type { SearchHit } from "../generated/SearchHit";
import type { SemanticIndexReport } from "../generated/SemanticIndexReport";
import type { SemanticModel } from "../generated/SemanticModel";
import type { SemanticSearchPage } from "../generated/SemanticSearchPage";
import type { SemanticStatus } from "../generated/SemanticStatus";
import type { TrashedChat } from "../generated/TrashedChat";
import type { SemanticSettingsApi } from "../semantic";
import type { MockState } from "./MockState";

interface TrashedChatRecord {
  chat: ChatSummary;
  deletedAt: number;
}

/** In-memory mock for Slice 17: chat trash (delete/restore/purge) and opt-in semantic search. */
export class MockSlice17 implements SemanticSettingsApi {
  private readonly trashedChats = new Map<string, TrashedChatRecord>();
  private model: SemanticModel = "text_embedding3_small";
  private savedKey: string | null = null;
  private indexedIds = new Set<string>();
  semanticAliases = new Map<string, string[]>();

  constructor(private readonly s: MockState) {}

  trashedChatCount(): number {
    return this.trashedChats.size;
  }

  deleteChat(id: string): Promise<void> {
    return this.s.run("feedExtras", `deleteChat ${id}`, () => {
      if (id === INBOX_ID) throw new KinigeApiError("inbox_protected");
      const idx = this.s.chats.findIndex((c) => c.id === id);
      if (idx === -1) throw new KinigeApiError("chat_not_found");
      const [removed] = this.s.chats.splice(idx, 1);
      if (!removed) throw new KinigeApiError("chat_not_found");
      this.trashedChats.set(id, { chat: removed, deletedAt: this.s.now().getTime() });
    });
  }

  restoreChat(id: string): Promise<ChatSummary> {
    return this.s.run("feedExtras", `restoreChat ${id}`, () => {
      if (id === INBOX_ID) throw new KinigeApiError("inbox_protected");
      const rec = this.trashedChats.get(id);
      if (!rec) throw new KinigeApiError("chat_not_found");
      this.trashedChats.delete(id);
      this.s.chats.push(rec.chat);
      return rec.chat;
    });
  }

  listTrashedChats(): Promise<TrashedChat[]> {
    return this.s.run("feedExtras", "listTrashedChats", () => {
      const nowMs = this.s.now().getTime();
      return [...this.trashedChats.values()]
        .sort((a, b) => b.deletedAt - a.deletedAt)
        .map(({ chat, deletedAt }) => {
          const messageCount = this.s.rows.filter((r) => r.view.chatId === chat.id && r.deletedAt === null).length;
          const elapsedDays = Math.floor(Math.max(0, nowMs - deletedAt) / 86_400_000);
          return {
            id: chat.id,
            title: chat.title,
            icon: chat.icon,
            color: chat.color,
            messageCount,
            deletedAt,
            daysLeft: Math.max(0, 30 - elapsedDays),
          };
        });
    });
  }

  purgeChat(id: string): Promise<void> {
    return this.s.run("feedExtras", `purgeChat ${id}`, () => {
      if (id === INBOX_ID) throw new KinigeApiError("inbox_protected");
      if (!this.trashedChats.has(id)) {
        if (this.s.chats.some((c) => c.id === id)) throw new KinigeApiError("not_in_trash");
        throw new KinigeApiError("chat_not_found");
      }
      this.trashedChats.delete(id);
      for (let i = this.s.rows.length - 1; i >= 0; i -= 1) {
        if (this.s.rows[i]?.view.chatId === id) this.s.rows.splice(i, 1);
      }
    });
  }

  getSemanticStatus(): Promise<SemanticStatus> {
    return this.s.run("feedExtras", "getSemanticStatus", () => {
      const liveChatIds = new Set(this.s.chats.map((c) => c.id));
      const eligible = this.s.rows.filter((r) => r.deletedAt === null && liveChatIds.has(r.view.chatId) && r.view.bodyMd.trim() !== "");
      return {
        enabled: this.s.settings.semanticSearch ?? false,
        model: this.model,
        hasKey: this.savedKey !== null,
        indexedCount: [...this.indexedIds].filter((id) => eligible.some((r) => r.view.id === id)).length,
        totalEligible: eligible.length,
        usingFileFallback: false,
      };
    });
  }

  setSemanticSearch(enabled: boolean): Promise<void> {
    return this.s.run("feedExtras", `setSemanticSearch ${enabled}`, () => {
      if (enabled && this.savedKey === null) throw new KinigeApiError("open_router_key_missing");
      this.s.settings = { ...this.s.settings, semanticSearch: enabled };
      this.s.emitSettingsChanged();
    });
  }

  setSemanticModel(model: SemanticModel): Promise<void> {
    return this.s.run("feedExtras", `setSemanticModel ${model}`, () => {
      if (this.model !== model) {
        this.model = model;
        this.indexedIds.clear();
      }
      this.s.emitSettingsChanged();
    });
  }

  setOpenrouterKey(key: string): Promise<void> {
    return this.s.run("feedExtras", "setOpenrouterKey", () => {
      const trimmed = key.trim();
      if (trimmed.length < 16 || /\s/.test(trimmed)) throw new KinigeApiError("open_router_key_invalid");
      this.savedKey = trimmed;
      this.s.emitSettingsChanged();
    });
  }

  clearOpenrouterKey(): Promise<void> {
    return this.s.run("feedExtras", "clearOpenrouterKey", () => {
      this.savedKey = null;
      this.indexedIds.clear();
      this.s.settings = { ...this.s.settings, semanticSearch: false };
      this.s.emitSettingsChanged();
    });
  }

  rebuildSemanticIndex(): Promise<SemanticIndexReport> {
    return this.s.run("feedExtras", "rebuildSemanticIndex", () => {
      if (this.savedKey === null) throw new KinigeApiError("open_router_key_missing");
      const liveChatIds = new Set(this.s.chats.map((c) => c.id));
      const eligible = this.s.rows.filter((r) => r.deletedAt === null && liveChatIds.has(r.view.chatId) && r.view.bodyMd.trim() !== "");
      const prevCount = this.indexedIds.size;
      const next = new Set(eligible.map((r) => r.view.id));
      let indexed = 0;
      let skipped = 0;
      for (const id of next) {
        if (this.indexedIds.has(id)) skipped += 1;
        else indexed += 1;
      }
      const removed = Math.max(0, prevCount - skipped);
      this.indexedIds = next;
      this.s.emitSettingsChanged();
      return { indexed, skipped, removed, totalIndexed: next.size };
    });
  }

  clearSemanticIndex(): Promise<void> {
    return this.s.run("feedExtras", "clearSemanticIndex", () => {
      this.indexedIds.clear();
      this.s.emitSettingsChanged();
    });
  }

  searchSemantic(query: string, filters: SearchFilters, limit = 30): Promise<SemanticSearchPage> {
    return this.s.run("feedExtras", `searchSemantic ${query}`, () => {
      const q = query.trim().toLowerCase();
      if (q === "") return { chats: [], hits: [], semanticIds: [], degraded: false };
      const chatsById = new Map(this.s.chats.map((c) => [c.id, c]));
      const chats = this.s.chats.filter((c) => !c.isInbox && c.title.toLowerCase().includes(q));
      const enabled = this.s.settings.semanticSearch ?? false;
      const aliasIds = enabled ? new Set(this.semanticAliases.get(q) ?? []) : new Set<string>();
      const hits: SearchHit[] = [];
      const semanticIds: string[] = [];

      for (const row of this.s.rows) {
        if (row.deletedAt !== null) continue;
        const chat = chatsById.get(row.view.chatId);
        if (!chat) continue;
        if (filters.chatId && row.view.chatId !== filters.chatId) continue;
        if (filters.favorite && row.view.favoriteAt === null) continue;
        if (filters.tasks && !row.view.isTask) continue;
        if (filters.from && row.view.journalDate < filters.from) continue;
        if (filters.to && row.view.journalDate > filters.to) continue;
        const literal = row.view.bodyMd.toLowerCase().includes(q);
        const semantic = enabled && this.indexedIds.has(row.view.id) && (aliasIds.has(row.view.id) || (aliasIds.size === 0 && !literal && q.length >= 4 && row.view.bodyMd.toLowerCase().includes(q.slice(0, 4))));
        if (!literal && !semantic) continue;
        hits.push({
          message: row.view,
          chatTitle: chat.title,
          chatIcon: chat.icon,
          chatIsInbox: chat.isInbox,
          chatColor: chat.color,
          snippet: row.view.bodyMd.slice(0, 200),
          terms: literal ? [q] : [],
        });
        if (!literal && semantic) semanticIds.push(row.view.id);
        if (hits.length >= limit) break;
      }
      return { chats, hits, semanticIds, degraded: false };
    });
  }
}
