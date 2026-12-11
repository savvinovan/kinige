import type { ColorTheme } from "./generated/ColorTheme";
import type { FontFamily } from "./generated/FontFamily";
import type { FrontendEventCategory } from "./generated/FrontendEventCategory";
import { type SemanticSettingsApi, tauriSemanticSettings } from "./semantic";
import { call } from "./tauriCall";

/** Closed-category frontend diagnostic logging (KINIG-48) and Settings window extensions (slices 13–17). */
export interface KinigeDiagnosticsApi {
  /** Logs an unexpected frontend failure from the main or settings window. */
  logFrontendEvent(category: FrontendEventCategory): Promise<void>;
  /** Logs an unexpected frontend failure from the capture window. */
  captureLogFrontendEvent(category: FrontendEventCategory): Promise<void>;
  /** Changes the device-local color theme (settings window only). */
  setTheme(theme: ColorTheme): Promise<void>;
  /** Changes the device-local embedded font set (settings window only). */
  setFont(font: FontFamily): Promise<void>;
  /** Turns opt-in client-side link previews on or off (settings window only, PRD §2.3). */
  setLinkPreviews(enabled: boolean): Promise<void>;
  /** Clears the local link preview cache file (settings window only). */
  clearLinkPreviewCache(): Promise<void>;
  /** Opt-in semantic search settings & OpenRouter key commands (settings window only, slice 17). */
  readonly semanticSettings?: SemanticSettingsApi;
}

export async function logFrontendEvent(category: FrontendEventCategory): Promise<void> {
  try {
    await call("log_frontend_event", { category });
  } catch {
    // Logging itself must never cascade into a second failure.
  }
}

export async function captureLogFrontendEvent(category: FrontendEventCategory): Promise<void> {
  try {
    await call("capture_log_frontend_event", { category });
  } catch {
    // Logging itself must never cascade into a second failure.
  }
}

export async function setTheme(theme: ColorTheme): Promise<void> {
  await call("set_theme", { theme });
}

export async function setFont(font: FontFamily): Promise<void> {
  await call("set_font", { font });
}

export async function setLinkPreviews(enabled: boolean): Promise<void> {
  await call("set_link_previews", { enabled });
}

export async function clearLinkPreviewCache(): Promise<void> {
  await call("clear_link_preview_cache");
}

export const semanticSettings: SemanticSettingsApi = tauriSemanticSettings;
