# Match History at Scale — Feature Spec

Status: **Draft** · Crates: `bg-storage`, `bg-overlay-ui` (`src/cinder/`)
Related: `AGENTS.md` (performance mandate), `MATCH_OVERVIEW_SPEC.md` (consumes per-match loading from this spec)

---

## 1. Problem

cinder loads **every stored match in full** into memory at startup and after every finished game.

| Issue | Where |
|---|---|
| `load_full_matches(500)` decodes the entire `snapshot` JSON of the latest 500 matches, then runs 4 extra queries per match (decisions, modifiers, round odds, order audits). | `bg-storage/src/lib.rs:873-935`, `cinder/workers.rs:2501` |
| Matches beyond 500 silently disappear from Matches, Analytics and search. | same |
| Every `MatchRecord` keeps every round's full `Combat` (boards, enchantments, tag maps) in RAM. | `cinder/models.rs:131-182, 1362+` |
| After every game the **whole history is reloaded** (repeated "Loading match history…"). | `cinder/app.rs` history reload path |
| The loader can **rewrite rows and run `VACUUM`** on the history-load path (logged-entity compaction). | `bg-storage/src/lib.rs:914-933` |
| Matches list re-dedupes, filters and sorts all rows and lays out every row on every frame (no virtualisation). | `cinder/matches.rs:72-139` |

### Measured on the current database (9 matches, 111 fights, 13.3 MB file)

| Item | Size |
|---|---|
| `snapshot` column | **1,320 KB / match** (11.88 MB total, largest 2.79 MB) |
| …of which `fights` | **96 %** (11.46 MB) |
| Match document without fights | 46.6 KB / match → **6.0 KB** deflated |
| One fight, full `Combat` | ~100 KB avg (up to 314 KB); boards are stored at two moments (`start` = before Start of Combat, `snapshot` = first attack), each with `Minion` lists **and** full entity/tag trees |
| …`Combat.start` only | 51 KB raw → **7.0 KB** deflated |
| …full `Combat` deflated | **12.2 KB** |
| Display-only round boards (card id, position, atk, hp, keywords, golden, tier) | **1.2 KB / round** |
| Minion enchantments | up to ~90 % of a minion's bytes (9 KB for one minion) |

Projection at **2,000 matches**: ~**2.6 GB** on disk; at the 500 cap ~650 MB of JSON decoded at every startup and after every game.

## 2. Goals and budgets

| # | Goal | Budget at 2,000 matches | Budget at 10,000 matches |
|---|---|---|---|
| G1 | No match cap — every stored match is listed, searchable and counted in Analytics | all | all |
| G2 | History visible quickly after first frame (history loads on a worker; first frame is unaffected) | ≤ 150 ms | ≤ 500 ms |
| G3 | RAM held for history (summaries + caches) | ≤ 15 MB | ≤ 60 MB |
| G4 | Post-game update — no full reload | ≤ 20 ms, 1 row | same |
| G5 | Matches list frame cost (search active, scrolling) | ≤ 0.5 ms | ≤ 1 ms |
| G6 | Open one match (Overview) — detail ready | ≤ 30 ms | same |
| G7 | Disk per match | ≤ 180 KB (≈ 7×) | same |
| G8 | Cold start (AGENTS.md) | unchanged, < 300 ms | same |
| G9 | No new crates | `flate2`/`miniz_oxide` are **already in `Cargo.lock`** (via `png`) | — |

### Non-goals
- Cloud sync, export/import, deleting matches from the UI.
- Changing live-match tracking, the log tailer, or the simulator engine.
- Changing what the Simulator receives (it still gets a full `Combat`).

---

## 3. Design: three data tiers

| Tier | Contents | Size | Loaded | Held in RAM |
|---|---|---|---|---|
| **A — Summary** | One row per match: id, match key, times, mode, hero, placement, rounds, build/season/mechanic, duration, final board (display-only), picked modifiers, tribe inputs, odds/luck/order roll-ups, flags | ~0.5–1 KB | **All**, at startup (1 query) | Yes, always |
| **B — Round detail** | Per round: opponent hero, tiers, HP, display-only boards, actual damage; plus odds, order audits, decisions | ~1.5 KB / round | **One match**, when Overview opens | Yes, LRU of 2 matches |
| **C — Combat blob** | Full `Combat` for one round (deflated JSON) | ~12 KB / round | **One round**, on "Open in Simulator" or by backfill worker | No (passed to Simulator, then dropped) |

- The Matches list and Analytics use **only Tier A**.
- Match Overview uses **A + B** (strip, arc chart, both boards — all from display-only data).
- The Simulator and post-match backfill use **C**, one round at a time.
- The remaining match document (actions, triples, upgrades, scaling, lobby heroes) is stored deflated in a doc table and loaded only by features that need it (none in the list/overview).

---

## 4. Schema v7

Current `user_version` is 6. v7 adds tables and summary columns; it does not drop anything until migration of a row succeeds.

```sql
-- Tier A: summary columns on matches (NULL until migrated)
ALTER TABLE matches ADD COLUMN v7 INTEGER NOT NULL DEFAULT 0;      -- 0 pending, 1 done, -1 failed
ALTER TABLE matches ADD COLUMN started_at INTEGER;                 -- game time if known, else imported_at
ALTER TABLE matches ADD COLUMN duration_secs INTEGER;
ALTER TABLE matches ADD COLUMN final_board TEXT;                   -- JSON [DisplayMinion]
ALTER TABLE matches ADD COLUMN picked_modifiers TEXT;              -- JSON [card_id]
ALTER TABLE matches ADD COLUMN active_tribes TEXT;                 -- JSON [tag], tribe inferred at load
ALTER TABLE matches ADD COLUMN rounds_with_combat INTEGER NOT NULL DEFAULT 0;
ALTER TABLE matches ADD COLUMN rounds_simulated INTEGER NOT NULL DEFAULT 0;
ALTER TABLE matches ADD COLUMN luck REAL;                          -- see MATCH_OVERVIEW_SPEC §6
ALTER TABLE matches ADD COLUMN order_ev REAL;                      -- Order verdict roll-up
ALTER TABLE matches ADD COLUMN is_incomplete INTEGER NOT NULL DEFAULT 0;
CREATE INDEX IF NOT EXISTS idx_matches_started_at ON matches(started_at DESC, id DESC);

-- Tier B
CREATE TABLE IF NOT EXISTS match_rounds (
    match_id INTEGER NOT NULL REFERENCES matches(id) ON DELETE CASCADE,
    round INTEGER NOT NULL,
    opponent_hero TEXT, opponent_seat INTEGER, ghost INTEGER NOT NULL DEFAULT 0,
    friendly_tier INTEGER, opponent_tier INTEGER,
    friendly_hp INTEGER, opponent_hp INTEGER,
    actual_damage INTEGER, pre_combat INTEGER NOT NULL DEFAULT 0,
    friendly_board TEXT NOT NULL,                                  -- JSON [DisplayMinion]
    opponent_board TEXT NOT NULL,
    PRIMARY KEY (match_id, round)
);

-- Tier C
CREATE TABLE IF NOT EXISTS match_combats (
    match_id INTEGER NOT NULL REFERENCES matches(id) ON DELETE CASCADE,
    round INTEGER NOT NULL,
    codec INTEGER NOT NULL,                                        -- 0 = JSON, 1 = deflate(JSON)
    blob BLOB NOT NULL,
    PRIMARY KEY (match_id, round)
);

-- Rest of the match document (fights removed)
CREATE TABLE IF NOT EXISTS match_docs (
    match_id INTEGER PRIMARY KEY REFERENCES matches(id) ON DELETE CASCADE,
    codec INTEGER NOT NULL,
    blob BLOB NOT NULL
);
PRAGMA user_version = 7;
```

- After a row is migrated, `matches.snapshot` is set to `''` (column stays for v6 compatibility of the DDL; never read for v7 rows).
- `DisplayMinion = { card_id, position, attack, health, keywords, golden, tavern_tier }` — exactly what list/overview tokens draw.
- The "requires a newer version" guard message is renamed from "Tavern Trace" to "cinder".

---

## 5. Write path

`Store::save` / `save_in_progress` write all tiers **in one transaction**:
1. Summary columns (duration from fight clocks, final board, picked modifiers, active tribes, counts).
2. `match_rounds` rows from each `Combat` (display-only boards, HP/tier, damage).
3. `match_combats` rows: one deflated `Combat` per round.
4. `match_docs`: deflated document without `fights`.
5. Decisions/modifiers as today.

- `save_in_progress` during a live match **upserts only changed rounds** (new fight → one row in B and C), never rewriting the whole document.
- Odds and order audits (`save_round_odds`, `save_round_order_audit`) also update the summary roll-ups (`rounds_simulated`, `luck`, `order_ev`) in the same statement batch.
- Tribe is **inferred at load** from `final_board` + `active_tribes` (needs the card DB, which bg-storage doesn't have; 7 O(log N) lookups per match).
- Compression: `flate2` deflate level 6, on the storage worker only; never on the UI thread.

---

## 6. Read path (bg-storage API)

```rust
pub fn load_summaries(&self) -> Result<Vec<MatchSummaryRow>>;                 // Tier A, 1 query, no JSON except small columns
pub fn load_match_detail(&self, id: i64) -> Result<MatchDetail>;             // Tier B + odds + audits + decisions (4 small queries, one match)
pub fn load_combat(&self, id: i64, round: u32) -> Result<Option<Combat>>;    // Tier C, inflate + decode one round
pub fn load_combats(&self, id: i64, rounds: &[u32]) -> Result<Vec<Combat>>;  // backfill
pub fn load_summary(&self, id: i64) -> Result<MatchSummaryRow>;              // after save/backfill
```

- `load_full_matches` is removed after the UI moves over (kept only for tests/CLI until then).
- No read path rewrites rows or runs `VACUUM`.

---

## 7. Worker protocol (bg-overlay-ui)

The existing history-loader thread becomes the **storage worker** (one thread, request queue). No new threads.

| Request (UI → worker) | Reply (worker → UI) |
|---|---|
| `LoadHistory` (startup) | `HistoryLoaded { summaries }` — or `HistoryBatch { summaries, progress }` while migrating (§8) |
| `LoadDetail { id }` | `DetailLoaded { id, detail }` |
| `LoadCombat { id, round, purpose: OpenSim }` | `CombatLoaded { id, round, combat }` |
| — (after GameOver save) | `MatchSaved { summary }` |
| — (after backfill/odds update) | `MatchUpdated { summary }` |
| any failure | `StorageError { context, message }` → shown in UI (no silent `.ok()`) |

- **Backfill** sends only `{ match_id, rounds }`; the sim worker loads combats itself via `load_combats`. The UI no longer clones `Vec<Combat>` into the request.
- Backfill and migration never run while a match is **LIVE** or the Simulator is busy (AGENTS.md), and run at below-normal thread priority.

---

## 8. Migration v6 → v7

1. **DDL** in `Store::open` (milliseconds).
2. **Backup once**: `VACUUM INTO 'cinder_matches.v6.bak.sqlite3'` on the storage worker before the first data batch. Deleted automatically 7 days after migration completed with no `v7 = -1` rows.
3. **Data migration** on the storage worker, **newest first**, **20 matches per transaction**:
   decode old `snapshot` → write tiers A/B/C/doc → set `snapshot = ''`, `v7 = 1`.
   After each batch, send `HistoryBatch` so the list fills top-down while migrating.
4. **Pausing**: between batches, check live/sim state; while LIVE, pause and show `Upgrading match history · 120 / 500 · paused during match`.
5. **Failures**: a match that fails to decode is marked `v7 = -1`, still listed from the v6 columns (hero, placement, mode, rounds), and counted in a single notice: `1 match couldn't be upgraded`.
6. **Space reclaim**: one `VACUUM` after migration completes, only when Hearthstone is not running. Optional; freed pages are otherwise reused by new matches.
7. Pre-v7 builds refuse to open a v7 database (existing guard) — expected, documented in release notes.

At today's size (9 matches) migration takes well under a second. At 500 matches it is a one-time background job of a few seconds.

---

## 9. UI changes

### 9.1 History store (app.rs)
- `history: Vec<Arc<MatchSummary>>` sorted by `started_at DESC`, plus `history_rev: u64` bumped on any change.
- `MatchSaved` / `MatchUpdated` → insert or replace one entry (dedupe by match key once, here), bump `history_rev`. **No full reload.**
- Each summary precomputes once: base hero name, lowercase search haystack (hero, final-board card names, tribe, modifiers), placement colour class, formatted meta line (local time).

### 9.2 Matches list (matches.rs)
- Cached `Vec<u32>` of filtered/sorted indices keyed on `(history_rev, search, mode)`; recomputed only when the key changes.
- **Virtualised** with `ScrollArea::show_rows` (fixed row height). This requires that rows don't expand inline — delivered by `MATCH_OVERVIEW_SPEC.md` (rows drill into the Overview instead). If day-group headers are added later, switch to `show_viewport` with a precomputed offsets table.
- Live match row stays pinned at the top from in-memory live state (unchanged).

### 9.3 Analytics (analytics.rs)
- Uses the same summaries — "All" now really means all.
- Filtered set + KPIs + chart series cached on `(history_rev, mode, range, metric)`.
- Chart down-samples to ≤ 1 point per 2 px (bucketed mean) when the range has more points than pixels.
- `self.metric` is never overwritten by the fallback (bug fix from the audit; same code path).

### 9.4 Match Overview / Simulator
- Overview on open: header renders from the summary immediately, sends `LoadDetail`; strip/boards render on `DetailLoaded` (expected next frame, ≤ 30 ms). LRU of 2 details.
- "Open in Simulator": sends `LoadCombat`; Simulator receives the full `Combat` on `CombatLoaded` (≤ 10 ms).
- `MatchRecord` no longer carries `Option<Combat>` per round.

---

## 10. Phases

| Phase | Scope | Exit criteria |
|---|---|---|
| **P0 — Benchmark** | Synthetic DB generator: clone real matches with new ids/keys to 500 / 2,000 / 10,000. Bench (in `bg-bench`): history load time, peak RAM, list frame time with search, post-game update, disk size. Record baseline. | Baseline table committed in this spec. |
| **P1 — Storage v7** | Schema, write path (all tiers, deflate), read API, migration + backup, worker protocol, `MatchSaved` incremental update, error surfacing, remove VACUUM from load path. | G1–G4, G7 met on the 2,000 DB; v6 → v7 migration test passes on a copy of a real DB. |
| **P2 — List & Analytics** | Summary-based history store, cached filtered indices, `show_rows` virtualisation (lands with Match Overview), Analytics cache + down-sampling. | G5 met at 2,000 and 10,000. |
| **P3 — Per-match loading** | Overview `LoadDetail`, Open in Simulator `LoadCombat`, backfill loads combats itself; drop `Combat` from `MatchRecord`. | G6 met; Simulator results identical to pre-change for the same round + seed. |
| **P4 — Optional slimming** | Drop `Combat.snapshot` (first-attack copy) from Tier C when `Combat.start` exists; consider trimming enchantment tags to what `bg-sim-core` reads. Only if P0/P1 numbers say it's worth it. | Sim equivalence test across all stored fights (same seed → identical W/T/L and damage); the 6 snapshot-dependent `Partial` entries in `support.rs` stay correct and unpromoted. |

Projected disk per match (from the measurements in §1, avg 12.3 rounds):

| Variant | Per match | 2,000 matches |
|---|---|---|
| Today | 1,320 KB | ~2.6 GB |
| v7 (P1: tiers + deflate, full `Combat` kept) | ~170 KB (6 doc + 15 rounds + 150 combats) | ~340 MB |
| v7 + P4 (start-only combats) | ~105 KB | ~215 MB |

Compression gives most of the win; P4 adds ~1.6× more and carries simulator risk, so it stays optional.

---

## 11. Acceptance criteria

- [x] With 2,000 matches: all listed, searchable, counted in Analytics "All"; no 500 cap anywhere.
- [x] Budgets G2–G8 measured by the P0 bench and recorded here (before/after).
- [x] Finishing a game adds exactly one row; no "Loading match history…" after the first load.
- [x] Storage errors (locked/corrupt DB, failed save) are shown in the UI, never presented as an empty history.
- [x] Migration: resumable after kill at any batch; backup created; failed rows listed and counted; paused while LIVE.
- [x] Simulator receives byte-identical `Combat` data for the same round before and after migration (round-trip test).
- [x] No `VACUUM` or row rewrites on any read path.
- [x] No new crates in `Cargo.lock`.
- [x] AGENTS.md verification gate on `bg-storage` and `bg-overlay-ui`: rustfmt, clippy `-D warnings`, tests, `OpenProcess|ReadProcessMemory` guardrail = 0, release build + cold start < 300 ms.

### Tests
- `bg-storage`: `v6_to_v7_migration_roundtrip` (real-DB fixture), `migration_resumes_after_partial_batch`, `failed_row_marked_and_listed`, `combat_blob_roundtrip_deflate`, `save_in_progress_upserts_only_new_rounds`, `summaries_query_reads_no_snapshot_json`, `roll_ups_update_on_round_odds_save`.
- `bg-overlay-ui`: `history_store_inserts_saved_match_without_reload`, `filtered_indices_cached_on_key`, `list_virtualisation_lays_out_only_visible_rows`, `analytics_metric_not_overwritten_by_fallback`, `chart_downsamples_above_pixel_width`.

---

## 12. Risks

| Risk | Mitigation |
|---|---|
| Migration bug corrupts history | Backup via `VACUUM INTO` before first batch; per-row transactions; old snapshot cleared only after new rows are written in the same transaction. |
| Summary fields drift from what the full record would compute | Single function computes summary fields from a `Snapshot` and is used by both the write path and migration; test compares against today's `build_match_record` output for all fixtures. |
| Sim results change (P4) | P4 gated on the equivalence test; never touches the 6 snapshot-dependent `Partial` entries. |
| Large one-time migration during first launch after update | Background, newest first, list fills progressively; paused while LIVE. |
| Downgrade to an older build | Old builds refuse v7 (existing guard); backup file allows manual rollback. |

---

## Measured Results

Measured with `history_scale_bench` (`bg-bench`, `--release --locked --offline`) cloning real matches from `%LOCALAPPDATA%\TavernTrace\cinder_matches.sqlite3` into isolated `%TEMP%` SQLite databases:

### Before (`--mode baseline`, Schema v6 full-snapshot load)

| Match count | Disk size | Size / match | Load 500 | Load all | Delta WS (Load all) | Search scan (500) | `save()` |
|---|---|---|---|---|---|---|---|
| 500 | 630.60 MB | 1,291.5 KB | 35,633.6 ms | 34,859.8 ms | 4,105.8 MB | 7.87 ms | 47.00 ms |
| 2,000 | 2,522.09 MB | 1,291.3 KB | 12,657.6 ms | 207,193.8 ms | 8,117.4 MB | 8.65 ms | 29.80 ms |

### After (`--mode v7`, Schema v7 tiered summaries + deflate level-3 combats/docs)

| Match count | Disk size | Size / match | `load_summaries` | Delta WS | Search scan | `gameover_save` | `ui_refresh` | Open detail | Open combat |
|---|---|---|---|---|---|---|---|---|---|
| 500 | 87.25 MB | 178.7 KB | 2.53 ms | 0.0 MB | 0.004 ms | 5.78 ms | 0.097 ms | 0.37 ms | 2.84 ms |
| 2,000 | 348.57 MB | 178.5 KB | 11.47 ms | 0.9 MB | 0.022 ms | 6.00 ms | 0.051 ms | 0.55 ms | 1.89 ms |
| 10,000 | 1,742.53 MB | 178.4 KB | 55.61 ms | 11.5 MB | 0.137 ms | 5.98 ms | 0.091 ms | 0.41 ms | 1.57 ms |

### Goal & Gate Summary

- **G1 (No 500 cap):** All stored matches loaded as `Arc<MatchSummaryEntry>`, searchable via `search_haystack`, and counted in Analytics.
- **G2 / G3 (Load latency & memory):** 11.47 ms and 0.9 MB delta working set at 2,000 matches (vs 207.2 s and 8.1 GB baseline); 55.61 ms and 11.5 MB at 10,000 matches.
- **G4 (Post-game incremental update):** `gameover_save` = 5.98–6.00 ms, `ui_refresh` = 0.051–0.097 ms, single-row `HistoryStore::upsert`.
- **G6 (Lazy detail & sim load):** `load_match_detail` <= 0.55 ms; `load_combat` <= 2.84 ms.
- **G7 (Disk footprint):** 178.4–178.7 KB/match (`<= 180 KB` target; 7.23x smaller than baseline 1,291.3 KB/match).
- **G8 (Cold start & idle CPU):** Isolated `target/release/cinder.exe` reached `MainWindowHandle` in 132 ms (run 1) / 29 ms (run 2), settled 3 s idle CPU delta = 31.25 ms / 46.88 ms.
- **G9 / Verification Gate:** `Cargo.lock` unchanged at 443 packages (`0` new crates); `cargo fmt -p bg-storage -p bg-bench -p bg-overlay-ui -- --check` passed; `cargo clippy --locked --offline ... -- -D warnings` = 0 warnings; `cargo test --locked --offline -p bg-storage -p bg-overlay-ui` = 114 passed (14 `bg-storage`, 81 `cinder`, 5 `companion-mockup`, 14 `overlay-mockup`), 0 failed; `OpenProcess|ReadProcessMemory` scan in `bg-overlay-ui/src/` = 0 hits.
