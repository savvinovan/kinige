import { fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { I18n } from "../../../i18n/I18n";
import { applyAppearance, FONT_ATTRIBUTE, TEXT_SCALE_ATTRIBUTE, THEME_ATTRIBUTE } from "../../screens/textSize";
import { ALL_FONTS, ALL_THEMES, AppearancePage, DARK_THEMES, LIGHT_THEMES } from "./AppearancePage";

afterEach(() => {
  document.documentElement.removeAttribute(TEXT_SCALE_ATTRIBUTE);
  document.documentElement.removeAttribute(THEME_ATTRIBUTE);
  document.documentElement.removeAttribute(FONT_ATTRIBUTE);
});

describe("AppearancePage", () => {
  it("renders all 16 color themes (12 dark + 4 light) and 5 fonts with accurate selection", () => {
    const onTextSizeChange = vi.fn();
    const onThemeChange = vi.fn();
    const onFontChange = vi.fn();

    render(
      <I18n language="en">
        <AppearancePage
          textSize="normal"
          theme="nord"
          font="literata"
          onTextSizeChange={onTextSizeChange}
          onThemeChange={onThemeChange}
          onFontChange={onFontChange}
        />
      </I18n>,
    );

    const themeGroup = screen.getByRole("radiogroup", { name: "Color theme" });
    const themeRadios = within(themeGroup).getAllByRole("radio");
    expect(themeRadios).toHaveLength(ALL_THEMES.length);
    expect(DARK_THEMES).toHaveLength(12);
    expect(LIGHT_THEMES).toHaveLength(4);
    expect(within(themeGroup).getByRole("radio", { name: "Nord" })).toHaveAttribute("aria-checked", "true");
    expect(within(themeGroup).getByRole("radio", { name: "Graphite" })).toHaveAttribute("aria-checked", "false");

    const fontGroup = screen.getByRole("radiogroup", { name: "Font" });
    const fontRadios = within(fontGroup).getAllByRole("radio");
    expect(fontRadios).toHaveLength(ALL_FONTS.length);
    expect(within(fontGroup).getByRole("radio", { name: /Literata/ })).toHaveAttribute("aria-checked", "true");

    fireEvent.click(within(themeGroup).getByRole("radio", { name: "Catppuccin Latte" }));
    expect(onThemeChange).toHaveBeenCalledWith("catppuccin-latte");

    fireEvent.click(within(fontGroup).getByRole("radio", { name: /JetBrains Mono/ }));
    expect(onFontChange).toHaveBeenCalledWith("jetbrains-mono");
  });

  it("supports roving keyboard navigation across themes and fonts", () => {
    const onThemeChange = vi.fn();
    const onFontChange = vi.fn();

    render(
      <I18n language="en">
        <AppearancePage
          textSize="normal"
          theme="graphite"
          font="inter"
          onTextSizeChange={vi.fn()}
          onThemeChange={onThemeChange}
          onFontChange={onFontChange}
        />
      </I18n>,
    );

    const themeGroup = screen.getByRole("radiogroup", { name: "Color theme" });
    fireEvent.keyDown(themeGroup, { key: "ArrowRight" });
    expect(onThemeChange).toHaveBeenLastCalledWith("nord");
    fireEvent.keyDown(themeGroup, { key: "End" });
    expect(onThemeChange).toHaveBeenLastCalledWith("rose-pine-dawn");

    const fontGroup = screen.getByRole("radiogroup", { name: "Font" });
    fireEvent.keyDown(fontGroup, { key: "ArrowDown" });
    expect(onFontChange).toHaveBeenLastCalledWith("ibm-plex");
    fireEvent.keyDown(fontGroup, { key: "ArrowLeft" });
    expect(onFontChange).toHaveBeenLastCalledWith("jetbrains-mono");
  });
});

describe("applyAppearance", () => {
  it("sets and clears html attributes for default vs non-default values", () => {
    applyAppearance({ textSize: "large", theme: "solarized-light", font: "source-serif" });
    expect(document.documentElement.getAttribute(TEXT_SCALE_ATTRIBUTE)).toBe("large");
    expect(document.documentElement.getAttribute(THEME_ATTRIBUTE)).toBe("solarized-light");
    expect(document.documentElement.getAttribute(FONT_ATTRIBUTE)).toBe("source-serif");

    applyAppearance({ textSize: "normal", theme: "graphite", font: "inter" });
    expect(document.documentElement.hasAttribute(TEXT_SCALE_ATTRIBUTE)).toBe(false);
    expect(document.documentElement.hasAttribute(THEME_ATTRIBUTE)).toBe(false);
    expect(document.documentElement.hasAttribute(FONT_ATTRIBUTE)).toBe(false);
  });
});
