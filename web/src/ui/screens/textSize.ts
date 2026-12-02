import type { ColorTheme } from "../../api/generated/ColorTheme";
import type { FontFamily } from "../../api/generated/FontFamily";
import type { TextSize } from "../../api/generated/TextSize";

/** The attribute on `<html>` the tokens read for the window text size (ADR-0004). */
export const TEXT_SCALE_ATTRIBUTE = "data-text-scale";
/** The attribute on `<html>` the themes stylesheet reads for the active color theme (KINIG-187). */
export const THEME_ATTRIBUTE = "data-theme";
/** The attribute on `<html>` the themes stylesheet reads for the active font family set (KINIG-187). */
export const FONT_ATTRIBUTE = "data-font";

/** Window text size: the tokens read the attribute on `<html>` (`TEXT_SCALE_ATTRIBUTE`, ADR-0004). */
export function applyTextSize(size: TextSize): void {
  const root = document.documentElement;
  if (size === "large") root.setAttribute(TEXT_SCALE_ATTRIBUTE, "large");
  else root.removeAttribute(TEXT_SCALE_ATTRIBUTE);
}

/** Window color theme: default `graphite` lives on `:root` in `tokens.css`; all other themes override via `data-theme`. */
export function applyTheme(theme: ColorTheme): void {
  const root = document.documentElement;
  if (theme === "graphite") root.removeAttribute(THEME_ATTRIBUTE);
  else root.setAttribute(THEME_ATTRIBUTE, theme);
}

/** Window font family set: default `inter` lives on `:root` in `tokens.css`; all other fontsets override via `data-font`. */
export function applyFont(font: FontFamily): void {
  const root = document.documentElement;
  if (font === "inter") root.removeAttribute(FONT_ATTRIBUTE);
  else root.setAttribute(FONT_ATTRIBUTE, font);
}

/** Applies all device-local appearance attributes together before first paint or after a settings change. */
export function applyAppearance(appearance: { textSize: TextSize; theme: ColorTheme; font: FontFamily }): void {
  applyTextSize(appearance.textSize);
  applyTheme(appearance.theme);
  applyFont(appearance.font);
}
