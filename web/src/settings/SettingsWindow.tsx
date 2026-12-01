import type { KinigeApi } from "../api/KinigeApi";
import { SettingsWindowView } from "../ui/prefs/SettingsWindowView";
import type { Route } from "../ui/prefs/routes";
import { useInputModality } from "../ui/useInputModality";
import { type PreferencesInitial, usePreferences } from "./usePreferences";

interface SettingsWindowProps {
  api: KinigeApi;
  initial: PreferencesInitial;
  initialRoute?: Route;
}

/** The "Настройки" (Settings) window on the real `KinigeApi` (slice 4b): `index.html#settings`, a separate OS window. */
export function SettingsWindow({ api, initial, initialRoute }: SettingsWindowProps) {
  useInputModality();
  const view = usePreferences(api, initial, initialRoute);
  return <SettingsWindowView {...view} />;
}
