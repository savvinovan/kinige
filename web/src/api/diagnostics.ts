import type { FrontendEventCategory } from "./generated/FrontendEventCategory";
import { call } from "./tauriCall";

/** Closed-category frontend diagnostic logging (KINIG-48, rule 11: no free-form strings). */
export interface KinigeDiagnosticsApi {
  /** Logs an unexpected frontend failure from the main or settings window. */
  logFrontendEvent(category: FrontendEventCategory): Promise<void>;
  /** Logs an unexpected frontend failure from the capture window. */
  captureLogFrontendEvent(category: FrontendEventCategory): Promise<void>;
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
