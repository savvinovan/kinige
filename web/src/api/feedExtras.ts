import type { ForestTarget } from "./generated/ForestTarget";
import type { MessageRevisionView } from "./generated/MessageRevisionView";
import { call } from "./tauriCall";

/** Slice 14 main-window commands: atomic batch delete/restore/move, version history, jump-to-date, random entry. */
export interface FeedExtrasApi {
  deleteMessages(ids: readonly string[]): Promise<number>;
  restoreMessages(ids: readonly string[]): Promise<number>;
  moveMessages(ids: readonly string[], chatId: string): Promise<number>;
  listMessageRevisions(id: string): Promise<MessageRevisionView[]>;
  getDateJumpTarget(chatId: string, date: string): Promise<ForestTarget | null>;
  getRandomEntry(chatId?: string | null): Promise<ForestTarget | null>;
}

export const tauriFeedExtras: FeedExtrasApi = {
  deleteMessages: (ids) => call("delete_messages", { ids: [...ids] }),
  restoreMessages: (ids) => call("restore_messages", { ids: [...ids] }),
  moveMessages: (ids, chatId) => call("move_messages", { ids: [...ids], chatId }),
  listMessageRevisions: (id) => call("list_message_revisions", { id }),
  getDateJumpTarget: (chatId, date) => call("get_date_jump_target", { chatId, date }),
  getRandomEntry: (chatId = null) => call("get_random_entry", { chatId }),
};
