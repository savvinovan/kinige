// Style Dictionary hooks for the Kinige design system: choosing the active defaults, the core filter, and the themes.css format
// (which emits deduplicated @font-face declarations, [data-theme="..."] palette blocks, [data-font="..."] fontset blocks, and Reduce Motion).

/** Copies the active default palette and fontset into the color.* and font.family.* roles (:root in tokens.css). */
export function selectActive(tokens) {
  const next = structuredClone(tokens);
  const pick = (group, key) => {
    const name = next.active?.[key]?.$value;
    const candidate = next[group]?.[name];
    if (!candidate) {
      const known = Object.keys(next[group] ?? {}).join(", ");
      throw new Error(`design/tokens/active.json: ${key} = "${name}" not found in ${group} (known: ${known})`);
    }
    return structuredClone(candidate);
  };
  // The palette supplies the roles; other `color.*` groups from their own files (`forest.json`, slice 6) stay.
  next.color = { ...pick("palette", "palette"), ...next.color };
  next.font = { ...next.font, family: pick("fontset", "fontset").family };
  return next;
}

const CANDIDATE_ROOTS = new Set(["palette", "fontset", "active"]);

/** tokens.css gets everything except the candidates, the choice and the Reduce Motion values. */
export function coreFilter(token) {
  const [root, second] = token.path;
  return !CANDIDATE_ROOTS.has(root) && !(root === "motion" && second === "reduced");
}

const declarations = (pairs, indent = "  ") => pairs.map(([name, value]) => `${indent}--${name}: ${value};`).join("\n");

const formatFontFamily = (families) =>
  Array.isArray(families) ? families.map((f) => (/\s/.test(f) ? `'${f}'` : f)).join(", ") : String(families);

const hexLuminance = (hex) => {
  const m = /^#([0-9a-f]{2})([0-9a-f]{2})([0-9a-f]{2})$/i.exec(String(hex));
  if (!m) return 0;
  const ch = [1, 2, 3].map((i) => {
    const v = parseInt(m[i], 16) / 255;
    return v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * ch[0] + 0.7152 * ch[1] + 0.0722 * ch[2];
};

/** themes.css: @font-face, [data-theme] palette overrides, [data-font] fontset overrides, Reduce Motion. */
export function candidatesFormat({ dictionary }) {
  const tokens = dictionary.allTokens;
  const out = ["/* Generated from design/tokens (npm run tokens). Do not edit by hand. */", ""];

  out.push("/* Font faces: paths are relative to this file (deduplicated across fontsets). */");
  const seenFaces = new Set();
  for (const face of tokens.filter((t) => t.path[0] === "fontset" && t.path[2] === "face")) {
    const { family, style, weight, file } = face.$value;
    const key = `${family}|${style}|${weight}|${file}`;
    if (seenFaces.has(key)) continue;
    seenFaces.add(key);
    out.push(
      "@font-face {",
      `  font-family: "${family}";`,
      `  font-style: ${style};`,
      `  font-weight: ${weight};`,
      "  font-display: block;",
      `  src: url("./${file}") format("woff2");`,
      "}",
      "",
    );
  }

  out.push("/* Color themes (KINIG-187): applied via data-theme on html or preview cards; graphite is also the :root default in tokens.css. */");
  const paletteNames = Object.keys(dictionary.tokens.palette ?? {}).sort();
  for (const name of paletteNames) {
    const paletteTokens = tokens.filter((t) => t.path[0] === "palette" && t.path[1] === name);
    const paper = paletteTokens.find((t) => t.path[2] === "surface" && t.path[3] === "paper")?.$value;
    const scheme = hexLuminance(paper) > 0.35 ? "light" : "dark";
    const pairs = [["color-scheme", scheme]];
    for (const token of paletteTokens) {
      pairs.push([`color-${token.path.slice(2).join("-")}`, token.$value]);
    }
    if (scheme === "light") {
      // Keep Forest canvas/strip chrome legible on light paper (forest.json defaults target dark graphite).
      pairs.push(
        ["color-forest-void", "var(--color-surface-background)"],
        ["color-forest-strip-empty", "var(--color-surface-hover)"],
        ["color-forest-label", "var(--color-text-primary)"],
        ["color-forest-label-halo", "var(--color-surface-paper)"],
        ["color-forest-outline", "var(--color-accent-default)"],
        ["color-forest-outline-today", "var(--color-text-primary)"],
        ["color-forest-outline-hover", "var(--color-text-primary)"],
      );
    }
    out.push(`:root[data-theme="${name}"],`, `[data-theme="${name}"] {`, declarations(pairs), "}", "");
  }

  out.push("/* Font sets (KINIG-187): applied via data-font on html or preview cards; inter is also the :root default in tokens.css. */");
  const typeFamilyTokens = tokens.filter((t) => t.path[0] === "type" && t.path[2] === "family");
  const fontsetNames = Object.keys(dictionary.tokens.fontset ?? {}).sort();
  for (const name of fontsetNames) {
    const pairs = [];
    for (const token of tokens.filter((t) => t.path[0] === "fontset" && t.path[1] === name && t.path[2] === "family")) {
      const role = token.path[3];
      if (role === "emoji") continue;
      pairs.push([`font-family-${role}`, formatFontFamily(token.$value)]);
    }
    // Re-bind --type-*-family inside [data-font] so non-:root subtrees (e.g. Storybook frames) pick up the font too.
    for (const token of typeFamilyTokens) {
      const role = token.path[1];
      const ref = role === "code" ? "var(--font-family-mono)" : "var(--font-family-sans)";
      pairs.push([`type-${role}-family`, ref]);
    }
    out.push(`:root[data-font="${name}"],`, `[data-font="${name}"] {`, declarations(pairs), "}", "");
  }

  const reduced = tokens
    .filter((t) => t.path[0] === "motion" && t.path[1] === "reduced")
    .map((t) => [`motion-${t.path.slice(2).join("-")}`, t.$value]);
  out.push(
    "/* Reduce Motion: the OS setting or the data-reduce-motion attribute on any element (the switch in Storybook and in the settings). */",
    "@media (prefers-reduced-motion: reduce) {",
    "  :root {",
    declarations(reduced, "    "),
    "  }",
    "}",
    "",
    "[data-reduce-motion] {",
    declarations(reduced),
    "}",
    "",
  );
  return out.join("\n");
}
