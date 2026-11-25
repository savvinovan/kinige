import { listen } from "@tauri-apps/api/event";
import type { KinigeApi } from "./KinigeApi";
import { SYNC_STATUS_CHANGED, call } from "./tauriCall";

export const syncStatus: KinigeApi["syncStatus"] = () => call("sync_status");
export const onSyncStatusChanged: KinigeApi["onSyncStatusChanged"] = (handler) =>
  listen(SYNC_STATUS_CHANGED, () => handler());
export const syncLogin: KinigeApi["syncLogin"] = (server, login, password) =>
  call("sync_login", { server, login, password });
export const syncNow: KinigeApi["syncNow"] = () => call("sync_now");
export const syncListQuarantine: KinigeApi["syncListQuarantine"] = (after) =>
  call("sync_list_quarantine", { after: after ?? null });
export const syncListConflicts: KinigeApi["syncListConflicts"] = (id, after) => call("sync_list_conflicts", { id, after: after ?? null });
export const syncRestoreQuarantine: KinigeApi["syncRestoreQuarantine"] = (id) =>
  call("sync_restore_quarantine", { id });
export const syncDiscardQuarantine: KinigeApi["syncDiscardQuarantine"] = (id) =>
  call("sync_discard_quarantine", { id });
export const syncSignOut: KinigeApi["syncSignOut"] = () => call("sync_sign_out");
export const syncDeleteAccount: KinigeApi["syncDeleteAccount"] = (password) =>
  call("sync_delete_account", { password });
export const syncReissueStatus: KinigeApi["syncReissueStatus"] = () => call("sync_reissue_status");
export const syncPrepareReissue: KinigeApi["syncPrepareReissue"] = (password) =>
  call("sync_prepare_reissue", { password });
export const syncSaveReissue: KinigeApi["syncSaveReissue"] = () => call("sync_save_reissue");
export const syncSubmitReissue: KinigeApi["syncSubmitReissue"] = () => call("sync_submit_reissue");
export const syncCancelReissue: KinigeApi["syncCancelReissue"] = () => call("sync_cancel_reissue");
import type { SyncCredentialsApi } from "./syncCredentials";

export const syncCredentials: SyncCredentialsApi = {
  status: () => call("sync_credentials_status"),
  act: (action) => call("sync_credentials_action", { action }),
};
