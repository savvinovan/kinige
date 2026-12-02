import { useCallback, useEffect, useState } from "react";
import type { KinigeApi } from "../../api/KinigeApi";
import type { Settings } from "../../api/generated/Settings";
import { applyAppearance } from "./textSize";

/**
 * Settings of the main window: text size, theme, font, collapsed sidebar, recent emoji. The settings themselves are changed in the
 * separate "Settings" window (slice 4b); the main window learns about it from the `settings-changed` event (an edit in
 * the window or in the file) and rereads the settings, so appearance changes apply at once, without a restart.
 */
export function useSettingsState(api: KinigeApi, initialSettings: Settings) {
  const [settings, setSettings] = useState(initialSettings);

  useEffect(
    () => applyAppearance({ textSize: settings.textSize, theme: settings.theme, font: settings.font }),
    [settings.textSize, settings.theme, settings.font],
  );

  useEffect(() => {
    let closed = false;
    let off: (() => void) | undefined;
    api
      .onSettingsChanged(() => {
        api
          .getSettings()
          // The collapsed sidebar and recent emoji belong to this window: no other window changes them, so we keep ours.
          .then((fresh) => setSettings((old) => ({ ...fresh, sidebarCollapsed: old.sidebarCollapsed, recentEmoji: old.recentEmoji })))
          .catch(() => void api.logFrontendEvent("settings_sync_failed"));
      })
      .then((unlisten) => {
        if (closed) unlisten();
        else off = unlisten;
      })
      .catch(() => void api.logFrontendEvent("event_listener_failed"));
    return () => {
      closed = true;
      off?.();
    };
  }, [api]);

  const recordEmoji = useCallback(
    (emoji: string) => {
      api
        .addRecentEmoji(emoji)
        .then((recentEmoji) => setSettings((old) => ({ ...old, recentEmoji })))
        .catch(() => undefined);
    },
    [api],
  );

  /** A reaction was put on this device: the quick set and the recent reactions are read again (they are local to the device). */
  const refreshReactions = useCallback(() => {
    api
      .getSettings()
      .then((fresh) => setSettings((old) => ({ ...old, quickReactions: fresh.quickReactions, recentReactions: fresh.recentReactions })))
      .catch(() => undefined);
  }, [api]);

  const toggleCollapsed = () => {
    const collapsed = !settings.sidebarCollapsed;
    setSettings((old) => ({ ...old, sidebarCollapsed: collapsed }));
    api.setSidebarCollapsed(collapsed).catch(() => undefined);
  };

  return { settings, recordEmoji, refreshReactions, toggleCollapsed };
}
