import { KinigeApiError } from "../KinigeApi";
import { DEFAULT_SHORTCUTS } from "../mockData";
import type { ColorTheme } from "../generated/ColorTheme";
import type { ErrorCode } from "../generated/ErrorCode";
import type { FontFamily } from "../generated/FontFamily";
import type { Settings } from "../generated/Settings";
import type { ShortcutKind } from "../generated/ShortcutKind";
import type { TextSize } from "../generated/TextSize";
import type { MockState } from "./MockState";

/**
 * Settings in `MockApi`: the text size, the copy folder, the shortcuts, the "settings window is open" counter and opening an
 * entry from the log.
 */
export class MockSettings {
  /** The next folder choice fails with this error. */
  failNextPick: ErrorCode | null = null;
  /** The next shortcut change or reset fails with this error. */
  failNextShortcut: ErrorCode | null = null;
  /** The next folder the system dialog will "pick"; `null` - the user cancelled. */
  pickedFolder: string | null;
  /** Shortcut recording mode records: `true` at the start, `false` at the end. */
  readonly recordingLog: boolean[] = [];
  /** How many times the settings window was asked to open. */
  openSettingsCount = 0;
  lastOpenSettingsSection: string | undefined = undefined;
  /** Entries that the settings window asked to open in the feed: `settingsOpenEntry` sends them to the main window. */
  readonly openedEntries: string[] = [];
  private readonly openMessageListeners = new Set<(target: { chatId: string; messageId: string }) => void>();
  private readonly navigateListeners = new Set<(section: string) => void>();

  constructor(
    private readonly s: MockState,
    pickedFolder: string | null | undefined,
  ) {
    this.pickedFolder = pickedFolder === undefined ? "/Users/me/Notes/Kinige" : pickedFolder;
  }

  getSettings(): Promise<Settings> {
    return this.s.run("getSettings", "", () => this.s.settings);
  }

  setTextSize(size: TextSize): Promise<void> {
    return this.s.run("setTextSize", size, () => {
      this.s.settings = { ...this.s.settings, textSize: size };
      this.s.emitSettingsChanged();
    });
  }

  setTheme(theme: ColorTheme): Promise<void> {
    return this.s.run("setTheme", theme, () => {
      this.s.settings = { ...this.s.settings, theme };
      this.s.emitSettingsChanged();
    });
  }

  setFont(font: FontFamily): Promise<void> {
    return this.s.run("setFont", font, () => {
      this.s.settings = { ...this.s.settings, font };
      this.s.emitSettingsChanged();
    });
  }

  setLinkPreviews(enabled: boolean): Promise<void> {
    return this.s.run("setLinkPreviews", String(enabled), () => {
      this.s.settings = { ...this.s.settings, linkPreviews: enabled };
      this.s.emitSettingsChanged();
    });
  }

  clearLinkPreviewCache(): Promise<void> {
    return this.s.run("clearLinkPreviewCache", "", () => undefined);
  }

  chooseMirrorFolder(): Promise<Settings> {
    if (this.failNextPick) {
      const code = this.failNextPick;
      this.failNextPick = null;
      return Promise.reject(new KinigeApiError(code));
    }
    if (this.pickedFolder) {
      this.s.settings = { ...this.s.settings, mirror: { folder: this.pickedFolder, isDefault: false, error: null, pendingDays: 0 } };
      this.s.emitSettingsChanged();
    }
    return Promise.resolve(this.s.settings);
  }

  setShortcut(kind: ShortcutKind, accelerator: string): Promise<Settings> {
    return this.changeShortcut(kind, accelerator);
  }

  resetShortcut(kind: ShortcutKind): Promise<Settings> {
    return this.changeShortcut(kind, DEFAULT_SHORTCUTS[kind]);
  }

  shortcutRecording(active: boolean): Promise<void> {
    this.recordingLog.push(active);
    return Promise.resolve();
  }

  openSettings(section?: string): Promise<void> {
    return this.s.run("openSettings", section ?? "", () => {
      this.openSettingsCount += 1;
      this.lastOpenSettingsSection = section;
      if (section) for (const handler of [...this.navigateListeners]) handler(section);
    });
  }

  onSettingsNavigate(handler: (section: string) => void): Promise<() => void> {
    this.navigateListeners.add(handler);
    return Promise.resolve(() => {
      this.navigateListeners.delete(handler);
    });
  }

  settingsOpenEntry(id: string): Promise<void> {
    return this.s.run("settingsOpenEntry", id, () => {
      const row = this.s.rows.find((r) => r.view.id === id);
      if (!row || row.deletedAt !== null) throw new KinigeApiError("message_not_found");
      this.openedEntries.push(id);
      for (const handler of [...this.openMessageListeners]) handler({ chatId: row.view.chatId, messageId: id });
    });
  }

  onOpenMessage(handler: (target: { chatId: string; messageId: string }) => void): Promise<() => void> {
    this.openMessageListeners.add(handler);
    return Promise.resolve(() => {
      this.openMessageListeners.delete(handler);
    });
  }

  private changeShortcut(kind: ShortcutKind, accelerator: string): Promise<Settings> {
    if (this.failNextShortcut) {
      const code = this.failNextShortcut;
      this.failNextShortcut = null;
      return Promise.reject(new KinigeApiError(code));
    }
    const other = this.s.settings.shortcuts.find((s) => s.kind !== kind);
    if (other?.accelerator === accelerator) return Promise.reject(new KinigeApiError("shortcut_duplicate"));
    this.s.settings = {
      ...this.s.settings,
      shortcuts: this.s.settings.shortcuts.map((s) =>
        s.kind === kind
          ? { kind, accelerator, isDefault: accelerator === DEFAULT_SHORTCUTS[kind], state: "assigned" as const }
          : s,
      ),
    };
    this.s.emitSettingsChanged();
    return Promise.resolve(this.s.settings);
  }
}
