import { listen } from "@tauri-apps/api/event";
import type { KinigeApi } from "./KinigeApi";
import { SYNC_STATUS_CHANGED, call } from "./tauriCall";

export const syncStatus: KinigeApi["syncStatus"] = () => call("sync_status");
export const onSyncStatusChanged: KinigeApi["onSyncStatusChanged"] = (handler) =>
  listen(SYNC_STATUS_CHANGED, () => handler());
export const syncLogin: KinigeApi["syncLogin"] = (server, login, password) =>
  call("sync_login", { server, login, password });
export const syncNow: KinigeApi["syncNow"] = () => call("sync_now");
