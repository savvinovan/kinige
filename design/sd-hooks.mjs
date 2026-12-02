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

/** themes.css: @font-face, [data-theme] palette overrides, [data-font] fontset overrides, Reduce Motion. */
export function candidatesFormat({ dictionary }) {
  const tokens = dictionary.allTokens;
  const activePalette = dictionary.tokens.active?.palette?.$value;
  const activeFontset = dictionary.tokens.active?.fontset?.$value;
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

  out.push("/* Color themes (KINIG-187): applied via data-theme on html; graphite is the :root default in tokens.css. */");
  const paletteNames = Object.keys(dictionary.tokens.palette ?? {}).sort();
  for (const name of paletteNames) {
    if (name === activePalette) continue;
    const node = dictionary.tokens.palette[name];
    const scheme = node?.$extensions?.kinige?.scheme === "light" ? "light" : "dark";
    const pairs = [["color-scheme", scheme]];
    for (const token of tokens.filter((t) => t.path[0] === "palette" && t.path[1] === name)) {
      pairs.push([`color-${token.path.slice(2).join("-")}`, token.$value]);
    }
    out.push(`:root[data-theme="${name}"],`, `[data-theme="${name}"] {`, declarations(pairs), "}", "");
  }

  out.push("/* Font sets (KINIG-187): applied via data-font on html; inter is the :root default in tokens.css. */");
  const fontsetNames = Object.keys(dictionary.tokens.fontset ?? {}).sort();
  for (const name of fontsetNames) {
    if (name === activeFontset) continue;
    const pairs = [];
    for (const token of tokens.filter((t) => t.path[0] === "fontset" && t.path[1] === name && t.path[2] === "family")) {
      const role = token.path[3];
      if (role === "emoji") continue;
      pairs.push([`font-family-${role}`, formatFontFamily(token.$value)]);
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
