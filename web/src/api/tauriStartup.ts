import type { KinigeApi } from "./KinigeApi";
import { DATABASE_CORRUPT, call, listenWindow } from "./tauriCall";

export const startupState: KinigeApi["startupState"] = () => call("startup_state");
export const confirmDatabaseUpgrade: KinigeApi["confirmDatabaseUpgrade"] = () => call("confirm_database_upgrade");
export const restoreBackup: KinigeApi["restoreBackup"] = (name) => call("restore_backup", { name });
export const onDatabaseCorrupt: KinigeApi["onDatabaseCorrupt"] = (handler) =>
  listenWindow(DATABASE_CORRUPT, () => handler());
export const restartForRecovery: KinigeApi["restartForRecovery"] = () => call("restart_for_recovery");
