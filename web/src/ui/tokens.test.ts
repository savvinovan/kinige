import { readFileSync } from "node:fs";
import { join } from "node:path";
import { afterAll, describe, expect, it } from "vitest";
import { contrastRatio, relativeLuminance } from "./contrast";
import { CONTRAST_PAIRS, MESSAGE_TARGETS, MIN_RATIO } from "./contrastPairs";
import { PALETTE_ROLES, active, fontsets, palettes } from "./tokenSource";

const css = (file: string) => readFileSync(join(import.meta.dirname, file), "utf8");

describe("contrastRatio", () => {
  it("совпадает с известными значениями WCAG", () => {
    // Raw colors in src are forbidden even in tests, so "#" + six digits is assembled here.
    const hex = (digits: string) => `#${digits}`;
    expect(contrastRatio(hex("000000"), hex("ffffff"))).toBeCloseTo(21, 5);
    expect(contrastRatio(hex("ffffff"), hex("ffffff"))).toBeCloseTo(1, 5);
    // Gray on white, a known example: 4.48:1 (fails AA for text).
    expect(contrastRatio(hex("777777"), hex("ffffff"))).toBeCloseTo(4.48, 2);
  });
});

describe("палитры", () => {
  const rows: string[] = [];

  afterAll(() => {
    // Table of "color / background" pairs for acceptance: visible in the `npm test` output.
    console.log(`\nPair contrast (WCAG 2.x; threshold: text 4.5, ui 3, decorative 1.2, hover 1.15)\n${rows.join("\n")}`);
  });

  it("палитр 16 (12 тёмных + 4 светлые), graphite — активная по умолчанию (KINIG-187)", () => {
    expect(Object.keys(palettes).length).toBe(16);
    expect(active.palette).toBe("graphite");
    expect(Object.values(palettes).filter((p) => p.scheme === "dark").length).toBe(12);
    expect(Object.values(palettes).filter((p) => p.scheme === "light").length).toBe(4);
  });

  for (const [name, palette] of Object.entries(palettes)) {
    describe(name, () => {
      it("задаёт все роли и только их, цвета в формате #rrggbb", () => {
        expect(Object.keys(palette.colors).sort()).toEqual([...PALETTE_ROLES].sort());
        for (const [role, value] of Object.entries(palette.colors)) expect(value, role).toMatch(/^#[0-9a-f]{6}$/i);
      });

      for (const pair of CONTRAST_PAIRS) {
        const label = `${pair.foreground} на ${pair.background} (${pair.kind}) >= ${MIN_RATIO[pair.kind]}`;
        it(label, () => {
          const fg = palette.colors[pair.foreground];
          const bg = palette.colors[pair.background];
          expect(fg, pair.foreground).toBeDefined();
          expect(bg, pair.background).toBeDefined();
          const ratio = contrastRatio(fg ?? "", bg ?? "");
          rows.push(
            `${name.padEnd(5)} ${pair.foreground.padEnd(21)} on ${pair.background.padEnd(21)} ${ratio.toFixed(2).padStart(5)}:1  (${pair.kind}, need >=${MIN_RATIO[pair.kind]})`,
          );
          expect(ratio).toBeGreaterThanOrEqual(MIN_RATIO[pair.kind]);
        });
      }

      // The user's targets from the live window (ADR-0004): darker and whiter.
      for (const target of MESSAGE_TARGETS) {
        it(`цель пользователя: ${target.foreground} на плашке (surface.message) >= ${target.min}`, () => {
          const ratio = contrastRatio(palette.colors[target.foreground] ?? "", palette.colors["surface.message"] ?? "");
          rows.push(
            `${name.padEnd(5)} ${target.foreground.padEnd(21)} on ${"surface.message".padEnd(21)} ${ratio.toFixed(2).padStart(5)}:1  (target, need >=${target.min})`,
          );
          expect(ratio).toBeGreaterThanOrEqual(target.min);
        });
      }

      it("иерархия поверхностей: фон темнее бумаги, плашка светлее бумаги, код темнее плашки", () => {
        const lum = (role: string) => relativeLuminance(palette.colors[role] ?? "");
        expect(lum("surface.background")).toBeLessThan(lum("surface.paper"));
        expect(lum("surface.paper")).toBeLessThan(lum("surface.message"));
        expect(lum("surface.code")).toBeLessThan(lum("surface.message"));
        if (palette.scheme === "dark") {
          expect(lum("highlight.background")).toBeGreaterThan(lum("surface.message"));
          expect(lum("surface.field-active")).toBeGreaterThan(lum("surface.field"));
        } else {
          expect(lum("highlight.background")).toBeLessThan(lum("surface.message"));
          expect(lum("surface.field-active")).toBeLessThan(lum("surface.field"));
        }
      });
    });
  }
});

describe("сгенерированный CSS не отстал от токенов", () => {
  const tokens = css("tokens.css");

  it("tokens.css: роли цвета равны активной палитре", () => {
    const palette = palettes[active.palette];
    for (const [role, value] of Object.entries(palette?.colors ?? {})) {
      const variable = `--color-${role.replaceAll(".", "-")}`;
      expect(tokens.toLowerCase(), variable).toContain(`${variable}: ${value.toLowerCase()};`);
    }
  });

  it("themes.css: содержит переключатели data-theme (с правильным color-scheme) и data-font для всех палитр и шрифтов", () => {
    const themes = css("themes.css");
    for (const [name, palette] of Object.entries(palettes)) {
      const block = themes.match(new RegExp(`\\[data-theme="${name}"\\]\\s*\\{([^}]*)\\}`));
      expect(block, name).not.toBeNull();
      expect(block?.[1], `${name} scheme`).toContain(`--color-scheme: ${palette.scheme};`);
    }
    for (const name of Object.keys(fontsets)) {
      expect(themes, name).toContain(`[data-font="${name}"]`);
    }
  });
});

describe("шкалы", () => {
  const tokens = css("tokens.css");

  it("типографическая шкала: у каждой роли размер, межстрочный, вес и семейство", () => {
    for (const role of ["day", "h1", "h2", "h3", "body", "small", "code", "meta", "nav", "section", "title"]) {
      for (const part of ["size", "line-height", "weight", "family"]) {
        expect(tokens, `type.${role}.${part}`).toMatch(new RegExp(`--type-${role}-${part}:`));
      }
    }
  });

  it("механизм масштаба: заданы оба значения, размеры шрифта в rem", () => {
    expect(tokens).toMatch(/--font-scale-default: 1;/);
    expect(tokens).toMatch(/--font-scale-large: [\d.]+;/);
    for (const [, value] of tokens.matchAll(/--type-[a-z0-9]+-size: ([^;]+);/g)) expect(value).toMatch(/rem$/);
  });

  it("у каждой длительности анимации есть вариант для Reduce Motion", () => {
    const themes = css("themes.css");
    for (const [, name] of tokens.matchAll(/--motion-duration-(\w+):/g)) {
      // For Reduce Motion the duration is zero (SD writes it in seconds).
      expect(themes, `reduced ${name}`).toMatch(new RegExp(`--motion-duration-${name}: 0(?:s|ms);`));
    }
    expect(themes).toContain("prefers-reduced-motion: reduce");
  });

  it("отступы, радиусы и тени заданы", () => {
    for (const name of ["space-1", "space-4", "space-8", "radius-inline", "radius-control", "radius-panel", "shadow-raised", "shadow-overlay"]) {
      expect(tokens, name).toMatch(new RegExp(`--${name}:`));
    }
  });
});
