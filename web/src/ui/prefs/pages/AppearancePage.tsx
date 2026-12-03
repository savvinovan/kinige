import { useId, useRef, useState, type KeyboardEvent } from "react";
import { useTranslation } from "react-i18next";
import type { ColorTheme } from "../../../api/generated/ColorTheme";
import type { FontFamily } from "../../../api/generated/FontFamily";
import type { TextSize } from "../../../api/generated/TextSize";
import { Button } from "../../controls/Button";
import { Checkbox } from "../../controls/Checkbox";
import { SegmentedChoice } from "../../settings/SegmentedChoice";
import { StatusNote } from "../../settings/StatusNote";
import "../../settings/settings.css";
import "./appearance-page.css";

export const DARK_THEMES: readonly ColorTheme[] = [
  "graphite",
  "nord",
  "catppuccin-mocha",
  "catppuccin-macchiato",
  "dracula",
  "darcula",
  "solarized-dark",
  "monokai",
  "gruvbox-dark",
  "tokyo-night",
  "rose-pine",
  "one-dark",
];

export const LIGHT_THEMES: readonly ColorTheme[] = [
  "catppuccin-latte",
  "solarized-light",
  "gruvbox-light",
  "rose-pine-dawn",
];

export const ALL_THEMES: readonly ColorTheme[] = [...DARK_THEMES, ...LIGHT_THEMES];

export const ALL_FONTS: readonly FontFamily[] = [
  "inter",
  "ibm-plex",
  "literata",
  "source-serif",
  "jetbrains-mono",
];

interface AppearancePageProps {
  textSize: TextSize;
  theme: ColorTheme;
  font: FontFamily;
  linkPreviews?: boolean;
  error?: string;
  onTextSizeChange: (size: TextSize) => void;
  onThemeChange: (theme: ColorTheme) => void;
  onFontChange: (font: FontFamily) => void;
  onLinkPreviewsChange?: (enabled: boolean) => void;
  onClearLinkPreviewCache?: () => Promise<void>;
}

function handleRadioKeyDown<T extends string>(
  event: KeyboardEvent<HTMLDivElement>,
  items: readonly T[],
  value: T,
  buttons: (HTMLButtonElement | null)[],
  onChange: (next: T) => void,
): void {
  const current = items.indexOf(value);
  let targetIndex: number;
  switch (event.key) {
    case "ArrowRight":
    case "ArrowDown":
      targetIndex = (current + 1) % items.length;
      break;
    case "ArrowLeft":
    case "ArrowUp":
      targetIndex = (current - 1 + items.length) % items.length;
      break;
    case "Home":
      targetIndex = 0;
      break;
    case "End":
      targetIndex = items.length - 1;
      break;
    default:
      return;
  }
  event.preventDefault();
  const next = items[targetIndex];
  if (!next) return;
  buttons[targetIndex]?.focus();
  onChange(next);
}

/** "Appearance": text size, open-source color theme (12 dark + 4 light), and embedded font family (5 sets). */
export function AppearancePage({
  textSize,
  theme,
  font,
  linkPreviews = false,
  error,
  onTextSizeChange,
  onThemeChange,
  onFontChange,
  onLinkPreviewsChange,
  onClearLinkPreviewCache,
}: AppearancePageProps) {
  const { t } = useTranslation();
  const titleId = useId();
  const [cacheCleared, setCacheCleared] = useState(false);
  const themeButtons = useRef<(HTMLButtonElement | null)[]>([]);
  const fontButtons = useRef<(HTMLButtonElement | null)[]>([]);

  const renderThemeCard = (id: ColorTheme, index: number) => {
    const selected = id === theme;
    return (
      <button
        key={id}
        type="button"
        role="radio"
        className="appearance-card"
        aria-checked={selected}
        tabIndex={selected ? 0 : -1}
        ref={(element) => {
          themeButtons.current[index] = element;
        }}
        onClick={() => onThemeChange(id)}
      >
        <span className="appearance-theme-preview" data-theme={id} aria-hidden="true">
          <span className="appearance-theme-preview__sidebar">
            <span className="appearance-theme-preview__nav" />
            <span className="appearance-theme-preview__nav appearance-theme-preview__nav--muted" />
          </span>
          <span className="appearance-theme-preview__feed">
            <span className="appearance-theme-preview__bubble">
              <span className="appearance-theme-preview__line" />
              <span className="appearance-theme-preview__line appearance-theme-preview__line--accent" />
            </span>
          </span>
        </span>
        <span className="appearance-card__label">
          <span className="appearance-card__name">{t(`prefs.appearance.themes.${id}`)}</span>
          {selected ? <span className="appearance-card__check" aria-hidden="true" /> : null}
        </span>
      </button>
    );
  };

  return (
    <section className="prefs-page" aria-labelledby={titleId}>
      <h2 className="prefs-page__title" id={titleId}>
        {t("prefs.section.appearance")}
      </h2>
      {error ? (
        <StatusNote tone="error" icon="alert" role="alert">
          {error}
        </StatusNote>
      ) : null}

      <div className="prefs-block">
        <h3 className="settings__heading" id={`${titleId}-size`}>
          {t("settings.textSize.title")}
        </h3>
        <p className="settings__description">{t("prefs.appearance.description")}</p>
        <SegmentedChoice<TextSize>
          labelledBy={`${titleId}-size`}
          value={textSize}
          onChange={onTextSizeChange}
          options={[
            { value: "normal", label: t("settings.textSize.normal") },
            { value: "large", label: t("settings.textSize.large") },
          ]}
        />
      </div>

      <div className="prefs-block">
        <h3 className="settings__heading" id={`${titleId}-theme`}>
          {t("prefs.appearance.themeTitle")}
        </h3>
        <p className="settings__description">{t("prefs.appearance.themeDescription")}</p>
        <div
          role="radiogroup"
          aria-labelledby={`${titleId}-theme`}
          onKeyDown={(event) => handleRadioKeyDown(event, ALL_THEMES, theme, themeButtons.current, onThemeChange)}
        >
          <div className="appearance-group">
            <h4 className="appearance-group__label">{t("prefs.appearance.darkThemes")}</h4>
            <div className="appearance-themes">
              {DARK_THEMES.map((id, i) => renderThemeCard(id, i))}
            </div>
          </div>
          <div className="appearance-group">
            <h4 className="appearance-group__label">{t("prefs.appearance.lightThemes")}</h4>
            <div className="appearance-themes">
              {LIGHT_THEMES.map((id, i) => renderThemeCard(id, DARK_THEMES.length + i))}
            </div>
          </div>
        </div>
      </div>

      <div className="prefs-block">
        <h3 className="settings__heading" id={`${titleId}-font`}>
          {t("prefs.appearance.fontTitle")}
        </h3>
        <p className="settings__description">{t("prefs.appearance.fontDescription")}</p>
        <div
          className="appearance-fonts"
          role="radiogroup"
          aria-labelledby={`${titleId}-font`}
          onKeyDown={(event) => handleRadioKeyDown(event, ALL_FONTS, font, fontButtons.current, onFontChange)}
        >
          {ALL_FONTS.map((id, index) => {
            const selected = id === font;
            return (
              <button
                key={id}
                type="button"
                role="radio"
                className="appearance-card appearance-font-card"
                aria-checked={selected}
                tabIndex={selected ? 0 : -1}
                ref={(element) => {
                  fontButtons.current[index] = element;
                }}
                onClick={() => onFontChange(id)}
              >
                <span className="appearance-font-card__sample" data-font={id} aria-hidden="true">
                  {t("prefs.appearance.fontSample")}
                </span>
                <span className="appearance-card__label">
                  <span className="appearance-card__name">{t(`prefs.appearance.fonts.${id}.name`)}</span>
                  {selected ? <span className="appearance-card__check" aria-hidden="true" /> : null}
                </span>
                <span className="appearance-font-card__meta">{t(`prefs.appearance.fonts.${id}.hint`)}</span>
              </button>
            );
          })}
        </div>
      </div>

      {onLinkPreviewsChange ? (
        <div className="prefs-block">
          <h3 className="settings__heading">{t("linkPreviews.sectionTitle")}</h3>
          <Checkbox
            className="checkbox--wrap"
            checked={linkPreviews}
            description={t("linkPreviews.privacyNote")}
            onChange={(event) => {
              setCacheCleared(false);
              onLinkPreviewsChange(event.target.checked);
            }}
          >
            {t("linkPreviews.toggleLabel")}
          </Checkbox>
          {onClearLinkPreviewCache ? (
            <div className="settings__row">
              <Button
                onClick={() => {
                  void onClearLinkPreviewCache().then(() => setCacheCleared(true));
                }}
              >
                {t("linkPreviews.clearCache")}
              </Button>
              {cacheCleared ? <StatusNote tone="quiet" icon="done">{t("linkPreviews.cacheCleared")}</StatusNote> : null}
            </div>
          ) : null}
        </div>
      ) : null}
    </section>
  );
}
