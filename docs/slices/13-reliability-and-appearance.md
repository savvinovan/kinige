# KINIG-48, KINIG-187: Reliability, feed performance & Appearance themes/fonts (v0.13.0)

**Tasks:** Huly `KINIG-48` (Tech debt D: reliability), `KINIG-47` / `KINIG-17` (feed speed & large journals), `KINIG-169` (cold-start cost), and `KINIG-187` (Appearance: selectable open-source color themes and embedded fonts).
**Branch:** `feat/v0.13-reliability-appearance`. **Base:** `origin/main` (`v0.12.0`). **Target release:** `v0.13.0`.

## Scope

### Part A — Reliability, feed performance & cold start (`KINIG-48`, `KINIG-47`, `KINIG-17`, `KINIG-169`)

1. **Feed paging & reload races (`KINIG-48`, `web/src/ui/screens/useFeed.ts`):**
   - Separate `loadingEdge` into independent `{ older, newer }` generation slots so paging up and down never block each other.
   - Advance `restarts.current` *before* awaiting in `restart()` and guard `refreshLoaded()` / `checkDay()` with generation checks so stale replies never overwrite newer chat/filter state.
   - Regression tests covering concurrent `loadOlder` + `loadNewer`, overlapping `restart()`, and stale `refreshLoaded()`.
2. **Frontend `ErrorBoundary` and safe error logging (`KINIG-48`):**
   - Add closed `FrontendEventCategory` enum in `kinige-domain` (no free-form strings — privacy safe, Rule 11) and `log_frontend_event(category)` IPC command available to `main`, `capture`, and `settings` windows.
   - Wrap all three windows with a bilingual `ErrorBoundary` component showing a calm recovery view with reload action.
   - Route critical silent `.catch(() => undefined)` handlers to `api.logFrontendEvent(...)`.
3. **Orderly shutdown & write discipline (`KINIG-48`):**
   - Store `JoinHandle`s in `MirrorShared` and `MaintenanceShared`; expose `Store::shutdown(&self)` and `desktop_sync::shutdown(app)` and invoke them alongside `mcp::shutdown(app)` on `RunEvent::Exit`.
   - Automate Markdown mirror wake-ups inside `Store::write_with_sync` whenever a writer transaction marks `mirror_dirty`, removing 24 manual `self.wake_mirror()` calls.
   - Add a static audit test in `src-tauri/tests/` verifying mutating `Store` commands are `async`.
   - Replace flaky fixed `thread::sleep` waits in Rust integration tests with condition-based polling helpers where applicable.
4. **Large-journal & cold-start measurements (`KINIG-47`, `KINIG-17`, `KINIG-169`):**
   - Defer the initial `kinige-mirror` startup pass behind `defer_maintenance` / `begin_maintenance()` (waking immediately on any write) so mirror I/O never competes with cold start (`page-loaded`).
   - Measure 200 / 2000-entry chat open latency, 100k-entry FTS rebuild duration, and add interleaved A/B cold-start measurement support (`scripts/measure-cold-start.sh --ab <seed-dir>`). Apply targeted optimizations if any measurement misses PRD §15 budgets.

### Part B — Color themes & embedded fonts in Settings → Appearance (`KINIG-187`)

1. **Open-source color themes (12 dark + 4 light):**
   - **Dark:** `graphite` (default), `nord`, `catppuccin-mocha`, `catppuccin-macchiato`, `dracula`, `darcula`, `solarized-dark`, `monokai`, `gruvbox-dark`, `tokyo-night`, `rose-pine`, `one-dark`.
   - **Light:** `catppuccin-latte`, `solarized-light`, `gruvbox-light`, `rose-pine-dawn`.
   - Every palette lives in `design/tokens/palettes/<id>.json` with `color-scheme` (`dark` | `light`), official source values in `design/sources/official-palettes.json`, license attribution in `ATTRIBUTION.md`, and automatic WCAG AA contrast verification in `web/src/ui/tokens.test.ts`.
   - `design/sd-hooks.mjs` emits `[data-theme="<id>"]` CSS custom property overrides + `color-scheme` into `web/src/ui/themes.css` via `npm run tokens`.
2. **Embedded Cyrillic-ready SIL OFL font sets (5 sets):**
   - `inter` (default: Inter + JetBrains Mono), `ibm-plex` (IBM Plex Sans + IBM Plex Mono), `literata` (Literata + JetBrains Mono), `source-serif` (Source Serif 4 + JetBrains Mono), `jetbrains-mono` (JetBrains Mono + JetBrains Mono).
   - Every font set lives in `design/tokens/fontsets/<id>.json` with local `.woff2` files and `OFL.txt`, verified by `web/src/ui/fonts.test.ts` (full Russian Cyrillic `А–я, Ё, ё`, weights 400/600/700, italic, OFL license) and listed in `ATTRIBUTION.md`.
   - `design/sd-hooks.mjs` emits `@font-face` rules and `[data-font="<id>"]` overrides into `web/src/ui/themes.css`.
3. **Persistence, cross-window sync, MCP & UI:**
   - Device-local `theme` (`ThemeId`) and `font` (`FontId`) stored in SQLite `app_setting` (not synced between devices), exposed in `Settings`, mutated via `set_theme` / `set_font` Tauri commands (settings window) and MCP `get_settings` / `set_setting` tools.
   - Applied immediately to `document.documentElement` (`data-theme`, `data-font`) across `main`, `capture`, and `settings` windows via startup settings + live `settings-changed` broadcast without startup flash.
   - `AppearancePage` renders Text size, Color theme (grouped Dark / Light swatch cards), and Font selector (with live typeface preview), with bilingual `en`/`ru` strings, keyboard accessibility, Storybook stories, visual baselines, and PR screenshots.
