import type { ColorTheme } from "./generated/ColorTheme";
import type { FontFamily } from "./generated/FontFamily";
import type { FrontendEventCategory } from "./generated/FrontendEventCategory";
import { call } from "./tauriCall";

/** Closed-category frontend diagnostic logging (KINIG-48) and Appearance theme/font setters (KINIG-187). */
export interface KinigeDiagnosticsApi {
  /** Logs an unexpected frontend failure from the main or settings window. */
  logFrontendEvent(category: FrontendEventCategory): Promise<void>;
  /** Logs an unexpected frontend failure from the capture window. */
  captureLogFrontendEvent(category: FrontendEventCategory): Promise<void>;
  /** Changes the device-local color theme (settings window only). */
  setTheme(theme: ColorTheme): Promise<void>;
  /** Changes the device-local embedded font set (settings window only). */
  setFont(font: FontFamily): Promise<void>;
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
