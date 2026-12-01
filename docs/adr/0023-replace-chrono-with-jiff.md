# ADR-0023: Replace `chrono` and `chrono-tz` with `jiff`

Date: 2026-12-01. Status: **accepted** (KINIG-119). Updates code style rule 6 in `CLAUDE.md` and `deny.toml`; no schema, migration, sync protocol or wire format changes.

## Context

In November 2026 the chronotope crates were marked unmaintained in RustSec: `chrono` (`RUSTSEC-2026-0543`), `chrono-tz` (`RUSTSEC-2026-0555`) and `humantime` (`RUSTSEC-2026-0542`, transitive via `object_store` in `kinige-server`). None is a vulnerability, so `deny.toml` ignored them temporarily while `KINIG-119` decided the replacement.

Two concrete reasons to replace `chrono` and `chrono-tz` in our own crates (`kinige-domain` and `kinige-store`):

1. `chrono-tz` ships a frozen 2025b tzdata table that will not receive future IANA timezone updates. `kinige-store/src/time.rs` computes `utc_offset_secs` and `journal_date` from it when entries are written.
2. `CLAUDE.md` code style rule 6 mandates one maintained calendar library so no hand-written date arithmetic creeps into the codebase.

The sync protocol, `kinige-crypto`, and `kinige-server` do not depend on `chrono` directly: `created_at` is integer milliseconds, and a receiving device never recomputes or compares `utc_offset_secs` or `journal_date` from another device's record.

## Decision

1. **Adopt `jiff` (`1.0.0`, `MIT OR Unlicense`)** as the calendar and timezone library for Kinige crates, replacing `chrono` and `chrono-tz` in `kinige-domain` and `kinige-store`.
   - `kinige-domain`: `jiff` with `default-features = false, features = ["std"]` — pure civil/timestamp arithmetic, no IO, builds for `wasm32-unknown-unknown`.
   - `kinige-store`: `jiff` with `default-features = false, features = ["std", "tz-system", "tzdb-bundle-always"]`.
2. **Timezone data source:** on Unix/macOS `jiff` reads the operating system's zoneinfo database (updated by OS security/tzdata updates) and falls back to the bundled `jiff-tzdb`; on Windows it uses the bundled `jiff-tzdb` (kept current via `jiff-tzdb` updates). If an IANA name cannot be resolved, `Now::system` falls back to `jiff::tz::TimeZone::system()`'s offset at that timestamp, matching the previous fallback chain.
3. **Byte-identical formats and semantics:**
   - `journal_date` (`YYYY-MM-DD`, 04:00 boundary) matches the existing oracle tests across all representable years (`-9999..=9999`, which strictly contains Kinige's valid `1000..=9999` range); out-of-range moments clamp to `-9999-01-01` / `9999-12-31` without panicking.
   - `utc_stamp` (`YYYYMMDDTHHMMSSZ`, with `19700101T000000Z` fallback on out-of-range timestamps) stays byte-identical.
   - MCP `local_time` (`YYYY-MM-DDTHH:MM:SS+HH:MM`, including `+00:00` for UTC) stays byte-identical.
   - `reply::years_later` and `reactions::present::years_later` keep exact `years_since` leap-day semantics (29 February in a non-leap year is earlier than 1 March, so `2020-02-29` to `2021-02-28` is 0 full years and to `2021-03-01` is 1).
   - `import_time::local_to_unix` keeps exact DST disambiguation: fold (fall-back) picks the earlier instant; gap (spring-forward nonexistent local hour) returns `None` and falls back to the import moment.
4. **Update `CLAUDE.md` code style rule 6** to name `jiff` instead of `chrono`.
5. **Update `deny.toml`:** remove the `RUSTSEC-2026-0555` (`chrono-tz`) ignore now that `chrono-tz` is gone from `Cargo.lock`. Keep `RUSTSEC-2026-0543` (`chrono`, now transitive only via `rmcp`/`schemars` and `object_store`) and `RUSTSEC-2026-0542` (`humantime`, transitive via `object_store`) with updated transitive-only reasons until upstream drops them.

## Rejected

- **`time`:** has no built-in IANA timezone database, requiring a separate tzdata crate (`time-tz` or similar) and more boilerplate for DST disambiguation. `jiff` covers both civil calendar arithmetic (`kinige-domain`, wasm32-clean) and IANA tzdb (`kinige-store`) in one maintained crate.
- **Keeping `chrono` indefinitely:** leaves `chrono-tz` frozen on 2025b tzdata and keeps an unmaintained direct dependency in the core domain and store crates.
