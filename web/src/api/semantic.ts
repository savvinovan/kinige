import type { SemanticIndexReport } from "./generated/SemanticIndexReport";
import type { SemanticModel } from "./generated/SemanticModel";
import type { SemanticStatus } from "./generated/SemanticStatus";
import { call } from "./tauriCall";

/** Settings-window commands for opt-in semantic search (PRD §12+, Spike S6, slice 17). */
export interface SemanticSettingsApi {
  getSemanticStatus(): Promise<SemanticStatus>;
  setSemanticSearch(enabled: boolean): Promise<void>;
  setSemanticModel(model: SemanticModel): Promise<void>;
  setOpenrouterKey(key: string): Promise<void>;
  clearOpenrouterKey(): Promise<void>;
  rebuildSemanticIndex(): Promise<SemanticIndexReport>;
  clearSemanticIndex(): Promise<void>;
}

export const tauriSemanticSettings: SemanticSettingsApi = {
  getSemanticStatus: () => call("get_semantic_status"),
  setSemanticSearch: (enabled) => call<void>("set_semantic_search", { enabled }).then(() => undefined),
  setSemanticModel: (model) => call<void>("set_semantic_model", { model }).then(() => undefined),
  setOpenrouterKey: (key) => call<void>("set_openrouter_key", { key }).then(() => undefined),
  clearOpenrouterKey: () => call<void>("clear_openrouter_key").then(() => undefined),
  rebuildSemanticIndex: () => call("rebuild_semantic_index"),
  clearSemanticIndex: () => call<void>("clear_semantic_index").then(() => undefined),
};
