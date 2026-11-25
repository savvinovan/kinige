import { KinigeApiError } from "../KinigeApi";
import type { AppInfo } from "../generated/AppInfo";
import type { Language } from "../generated/Language";
import type { RestoreOutcome } from "../generated/RestoreOutcome";
import type { RecoveryKitStatus } from "../generated/RecoveryKitStatus";
import type { StartupState } from "../generated/StartupState";
import type { SyncView } from "../generated/SyncView";
import type { MockState } from "./MockState";

const ALLOWED_SCHEMES = ["http:", "https:", "mailto:"];

/** The app itself in `MockApi`: its name and language, links to the system browser, and the start-up recovery from a backup. */
export class MockApp {
  /** Links that were "opened in the system browser". */
  readonly openedUrls: string[] = [];
  /** Restoring from a backup was requested: the backup name. */
  restoredFrom: string | null = null;
  /** A restart for the restore was requested. */
  restartRequested = false;
  sync: SyncView = { status: "local", login: null, server: null, fileCredentials: false };
  private recoveryKit: RecoveryKitStatus = "none";
  private readonly corruptListeners = new Set<() => void>();
  private readonly syncListeners = new Set<() => void>();
  private readonly hidingListeners = new Set<() => void>();

  constructor(private readonly s: MockState) {}

  appInfo(): Promise<AppInfo> {
    return Promise.resolve({ title: "Kinige mock" });
  }

  getLanguage(): Promise<Language> {
    return Promise.resolve(this.s.language);
  }

  openExternalUrl(url: string): Promise<void> {
    let scheme = "";
    try {
      scheme = new URL(url).protocol;
    } catch {
      // a relative or empty address
    }
    if (!ALLOWED_SCHEMES.includes(scheme)) return Promise.reject(new KinigeApiError("link_not_allowed"));
    this.openedUrls.push(url);
    return Promise.resolve();
  }

  startupState(): Promise<StartupState> {
    return Promise.resolve(this.s.startup);
  }

  confirmDatabaseUpgrade(): Promise<StartupState> {
    return this.s.run("confirmDatabaseUpgrade", "", () => {
      if (!this.s.startup.databaseUpgradeRequired) throw new KinigeApiError("internal");
      this.s.startup = { ...this.s.startup, databaseUpgradeRequired: false };
      return this.s.startup;
    });
  }

  syncStatus(): Promise<SyncView> {
    return Promise.resolve(this.sync);
  }

  onSyncStatusChanged(handler: () => void): Promise<() => void> {
    this.syncListeners.add(handler);
    return Promise.resolve(() => { this.syncListeners.delete(handler); });
  }

  syncLogin(server: string, login: string): Promise<SyncView> {
    return this.s.run("syncLogin", "", () => {
      this.sync = { status: "connecting", login, server, fileCredentials: false };
      for (const listener of this.syncListeners) listener();
      return this.sync;
    });
  }

  syncNow(): Promise<void> {
    return this.s.run("syncNow", "", () => undefined);
  }

  syncEnd(call: "syncSignOut" | "syncDeleteAccount", status: "loginRequired" | "deleted"): Promise<SyncView> {
    return this.s.run(call, "", () => {
      this.sync = { ...this.sync, status };
      for (const listener of this.syncListeners) listener();
      return this.sync;
    });
  }

  syncReissueStatus(): Promise<RecoveryKitStatus> {
    return Promise.resolve(this.recoveryKit);
  }

  syncPrepareReissue(): Promise<string> {
    return this.s.run("syncPrepareReissue", "", () => {
      if (this.recoveryKit !== "none") throw new KinigeApiError("sync_credential_pending");
      this.recoveryKit = "unsaved";
      return Array.from({ length: 24 }, (_, index) => `sample-${index + 1}`).join(" ");
    });
  }

  syncSaveReissue(): Promise<boolean> {
    return this.s.run("syncSaveReissue", "", () => {
      if (this.recoveryKit !== "unsaved") throw new KinigeApiError("sync_credential_pending");
      this.recoveryKit = "saved";
      return true;
    });
  }

  syncSubmitReissue(): Promise<boolean> {
    return this.s.run("syncSubmitReissue", "", () => {
      if (this.recoveryKit !== "saved") throw new KinigeApiError("sync_recovery_save_required");
      this.recoveryKit = "none";
      return true;
    });
  }

  syncCancelReissue(): Promise<void> {
    return this.s.run("syncCancelReissue", "", () => {
      if (this.recoveryKit !== "unsaved") throw new KinigeApiError("sync_credential_pending");
      this.recoveryKit = "none";
    });
  }

  restoreBackup(name: string): Promise<RestoreOutcome> {
    return this.s.run("restoreBackup", name, () => {
      if (!this.s.startup.backups.some((b) => b.name === name)) throw new KinigeApiError("backup_not_found");
      this.restoredFrom = name;
      const folder = this.s.settings.mirror.folder;
      const previousMirror = folder ? `${folder}-before-restore-20261021T061200Z` : null;
      this.s.startup = { needsRecovery: false, backups: [], databaseTooNew: false, databaseUpgradeRequired: false, corruptionFound: false };
      return { previousMirror };
    });
  }

  onDatabaseCorrupt(handler: () => void): Promise<() => void> {
    this.corruptListeners.add(handler);
    return Promise.resolve(() => {
      this.corruptListeners.delete(handler);
    });
  }

  /** Like the "integrity check found corruption" event. */
  emitDatabaseCorrupt(): void {
    for (const handler of [...this.corruptListeners]) handler();
  }

  onMainWindowHiding(handler: () => void): Promise<() => void> {
    this.hidingListeners.add(handler);
    return Promise.resolve(() => {
      this.hidingListeners.delete(handler);
    });
  }

  /** Like the Rust event sent when the main window is closed (hidden) by the red button or ⌘W. */
  emitMainWindowHiding(): void {
    for (const handler of [...this.hidingListeners]) handler();
  }

  restartForRecovery(): Promise<void> {
    this.restartRequested = true;
    return Promise.resolve();
  }
}
