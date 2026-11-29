# Match Overview — Feature Spec

Status: **Implemented** · Owner: cinder UI · Crate: `bg-overlay-ui` (`src/cinder/`)
Related: `AGENTS.md` (performance mandate), `cinder/matches.rs`, `cinder/models.rs`

---

## 1. Problem

Reviewing a past match currently happens by expanding a row inline in the Matches tab (`show_round_timeline`, `matches.rs:928`).

| Issue | Evidence |
|---|---|
| **Reviewing all rounds takes ~3 screens of scrolling.** Every round is a full-height row sized to its tokens: `token_w` clamps 48–96 px → `row_h` = 74–127 px (`matches.rs:1019-1021`). A 13-round match is ~1,100–1,650 px; a 20–25-round match is ~2,000–3,000 px. | Screenshot: Dinotamer Brann, 12 rounds, only R01–R05 visible on a full-height window. |
| **Rows are mostly empty.** Early rounds have 1–3 minions, so ~70 % of each 90 px row is black space. "Empty board" rounds still take a full row. | Same screenshot. |
| **You can't see who you fought.** Only `friendly_board` is drawn; `opponent_board` is stored but never shown. | `RoundEntry.opponent_board` (`models.rs:153`). |
| **No overall shape of the game.** `friendly_hp`, `friendly_tier`, `opponent_tier`, `opponent_hp` are recorded per round and never shown. You can't see "when did it go wrong". | `models.rs:136-139`. |
| **Hidden actions.** "Open →" (to Simulator) appears only on hover at the far right edge. | Screenshot, R02. |
| **The list becomes unscannable.** An expanded match pushes all other matches 1–3 screens down; several can be expanded at once. | `expanded_matches: HashSet<String>` (`matches.rs:49`). |

## 2. Goal

One screen that answers **"why did I place #N?"** for any match, where **every round is visible at once with zero vertical scrolling**, sharing the game's centered battlefield scene with in-place review tools and editing.

### Goals
- G1. All rounds of any normal-length match (≤ 28 rounds) visible at once at the **minimum window size (860 × 560)**; longer matches scroll horizontally only.
- G2. Any round's full detail (both heroes, boards, trinkets, odds, outcome) reachable in **one click or one keypress**.
- G3. Show the game's arc (HP + tavern tier) at a glance.
- G4. Keep the Matches list compact and scannable; no inline expansion.
- G5. **Zero bloat:** no new data collection, worker thread, network call, or dependency. Costs nothing when closed. With `MATCH_HISTORY_SCALE_SPEC.md`, opening loads **one** match's round detail via the existing storage worker (§9); Match Overview always renders the shared interactive `SimulatorView` directly (`load_round_preview` + async `LoadCombat` hydration, with Live Mode unified in the `NOW / LIVE` cell).

### Non-goals
- Combat replay (lives in Simulator).
- Per-minion stats, damage graphs per combat, notes/tags/sharing.
- Duos teammate board (later, separate spec).
- Editing anything about a match.

---

## 3. Entry and exit

| Action | Result |
|---|---|
| Click a match row in Matches | Opens Match Overview for that match (replaces the list in the Matches tab; tab stays "Matches"). |
| `Esc`, `Alt+←`, mouse Back button (X1), or clicking **← Matches** | Returns to the list with **scroll position and hovered/selected row restored**. |
| Click another tab and come back | Overview is still open on the same match and round. |
| Match disappears on history reload (deleted/deduped) | Return to list silently. |

- Not a new top-level tab. Navigation depth stays at 2.
- Inline row expansion is **removed** (`expanded_matches`, `show_round_timeline` body is replaced).
- Match rows get a `›` chevron at the right edge on hover to signal drill-in.

---

## 4. Layout

Fixed vertical regions. Only the Round Detail region flexes. Nothing scrolls vertically at ≥ 860 × 560.

```
┌──────────────────────────────────────────────────────────────────────────────────┐
│ ← Matches                                                                          │ 28
│ [#6]  (portrait) Dinotamer Brann                                                   │
│                  Demons · Solo · 12 rounds · ~21 min · Nov 26 14:28 · Luck −1.4   │ 56
├──────────────────────────────────────────────────────────────────────────────────┤
│ HP 40 ──────╮  Rd 6 · 26 HP                                                        │
│             ╰──╮___╭──╮                                                           │ 62–76
│ Tier  1  2  2  3  3  4  4  5  5  5  6  6                   ◆ choice · ● luck swing │ 16
├──────────────────────────────────────────────────────────────────────────────────┤
│  1    2    3    4    5   [6]   7    8    9   10   11   12   Final                 │
│  T   L−3  L−5  W+4  L−4  W+6  …                                                   │ 48–52
│ ▬▬▬  ▬▬▬  ▬▬▬  ▬▬▬  ▬▬▬  ▬▬▬                    (odds bar, 4 px)                   │
│                 ◆              ◆         ◆   (choice markers)                      │
├──────────────────────────────────────────────────────────────────────────────────┤
│ Round 6 · vs George the Fallen (★4 · 18 HP)   WIN 61% · Won +6    [Edit ✎]        │ 30
│                        (trinkets) [George]                                         │
│                     ○  ○  ○  ○  ○  (centered opp board)                           │ flex
│ ───────────────────────── (crossed swords) ──────────────────────────             │ 18
│                     ○  ○  ○  ○  ○  ○  (centered your board)                        │ flex
│                        (trinkets) [Brann]                                          │
│ [Best order +9%]  [Test tech]  [Replay worst loss]         ⚠ 1 partial effect     │ 28
├──────────────────────────────────────────────────────────────────────────────────┤
│ Choices  Hero (A)(B)(C)(D) · Rd 4 Trinket (x)(y) · Rd 6 Quest … · Season: Trinkets │ 42
└──────────────────────────────────────────────────────────────────────────────────┘
```

### Heights at minimum window (560 px total, ~36 px titlebar, ~16 px padding)

| Region | Height |
|---|---|
| Back + Header | 28 + 56 = 84 |
| Arc chart + tier row | 62 + 16 = 78 |
| Round strip | 48 |
| Round detail + Action bar | flex (`< 340 px` scene uses compact inline hero card beside centered boards) |
| Choices | 42 |

If the window is shorter than this, the **Arc chart collapses first** (tier row is kept and moves directly above the strip), then the Choices row collapses to a single "Choices ▸" popover. The round strip and both boards are never hidden.

---

## 5. Components

### 5.1 Header
- **Placement chip**: big mono (24 px) `#6`, graded colour: 1st `gold_accent`, 2–4 `semantic_win`, 5–8 `semantic_loss`. Duos uses 1–4 scale. Incomplete → `Incomplete` chip in `text_secondary` with `incomplete_reason` as tooltip.
- **Hero**: portrait 40 px, **base name** (skin stripped, same resolver as Matches row).
- **Second line (grouped directly beneath Hero name)**: tribe, `fmt_match_meta` (`Solo · 12 rounds · ~21 min · Nov 26 14:28` in local time), **Luck** (§6), Order verdict if present (`Order −x.x EV`, **hidden when `|EV| < 0.1`**, coloured `semantic_loss` matching bad Luck).
- **Actions (right)**: `Sim rounds` if any round has `combat.is_some()` and no odds, **hidden when the match is live**. Progress replaces the button (`Simulating 3/7…`); failures show `2 rounds couldn't be simulated`.

### 5.2 Arc chart (HP + tier)
- X axis = rounds, **column-aligned with the Round strip below** (same cell centres), so the chart and strip read as one timeline.
- One line: `friendly_hp` after each round, 1 px `text_primary`; area under it filled with `text_primary` at 6 % alpha. Selected round's HP (`Rd N · X HP`) is labelled directly on the chart.
- Death/elimination point marked with a small `×` in `semantic_loss`.
- **Tier track (`22 px`) below the chart:** Stepped horizontal rectangle spans merge consecutive rounds at the same Tavern Tier (`Tier 1..7`) with subtle stepped warm-gold fill & height progression (`8..20 px`), painting the **official Tavern Tier star badge once at each tier-up turn** instead of repeating bare numerals across columns. Hovering a span shows `Tavern Tier T · Rounds A–B`; clicking any column selects that round. The chart's top-right edge displays `◆ choice · ● luck swing` when width allows (`>= 620 px`).
- Hover on a column highlights that column in chart + strip; click = select round.

### 5.3 Round strip — **the fix for the 3-screens problem**
One horizontal row of equal-width cells, one per round, plus a final `Final` cell.

**Cell content (48–52 px tall):**
| Line | Content |
|---|---|
| 1 | Round number (mono 10.5, `text_secondary`) |
| 2 | Outcome: `W+6` / `L−4` / `T` in mono 11.5; colour `semantic_win` / `semantic_loss` / `text_secondary`. Damage from `actual_damage`. |
| 3 | 4 px stacked odds bar W/T/L from `predicted_*_pct`. If no odds: hairline outline only. |
| Marker | ◆ under cells where a decision (hero, trinket, quest) was made that round. Small dot ● above the outcome when luck for that round is large (`|luck| ≥ 0.6`), coloured win/loss. Hover tooltips explain all markers and unsimulated rounds. |

**Sizing:** `cell_w = clamp(avail_w / (n_rounds + 1), 28, 72)`.
- At 860 px window (~812 px content): matches with **≤ 28 rounds** (29 cells × 28 px = 812 px) fit with no scroll.
- Longer matches (≥ 29 rounds) overflow horizontally with wheel scrolling, keeping the selected cell in view with edge fades.

**Selection:** selected cell has a 1 px `accent_coral` top+bottom rule and `hover_bg` fill.

**Default selection on open:** the **last round** (the fight that decided placement). For live matches, the latest round, and it auto-advances as new rounds arrive **unless** pinned or editing.

### 5.4 Shared Round Battlefield & In-Place Simulator
- **Title line (`30 px`)**: Left shows `Round N · vs Hero (Tier T · hp HP)` (Ghost hides HP) immediately followed by prominent dominant odds (`WIN 61%` / `LOSS 100%` / `TIE 52%`, tooltip with full W/T/L breakdown) and actual result (`· Won +6` / `· Lost −7`), plus subtle `pre-combat` note. Right side shows `[Edit]` (`Done`, `Library ▾/▸`, `Reset to actual` whenever edited). For Live matches in the `NOW / LIVE` cell, shows `LIVE · Rd N · vs Hero`, opponent board-age tag, live odds + `Δ%`, and `Back to live board` when paused by edits.
- **Interactive Game Battlefield (`show_embedded_scene`)**:
  - Always live with drag-and-drop minion reordering, slot-delta sweeps (`+X%` pills), off-board release-to-delete, sequential parabolic `Best order` / `Revert order` animations, Library drawer drag-and-drop (Side rail `>= 960 px`, Foreground overlay `< 960 px`), and contextual bottom editor/replay dock.
  - Responsive layout: stacked 4-row arena (`Opp Hero` / `Opp Board` / `Crossed Swords` / `Friendly Board` / `Friendly Hero`) when height allows, or compact 2-row interactive layout (`< 275 px` scene height, e.g. `860 × 560` min window) with auto-collapsed HP arc chart when editing/live on tight heights.
- **Action bar (`28 px`) directly below boards (when not editing / no minion selected)**: `[Best order +X%]` / `[Optimize order]` / `Order is optimal` + `[Revert order]` (when applied), `[Test tech]`, `[Replay worst loss]`, plus right-aligned `⚠ N partial effect(s)` when present.
- **Final cell selected (completed matches)**: top slot shows a centered flat placement/elimination summary card (`#N · Eliminated by <hero> in Round <N>`, final `Tier T`, pre→post HP progression consistent with Arc chart) and centered `final_board` below.

### 5.5 Choices row
Chronological `42 px` strip with crisp `28 px` icons:
- `Hero`, `Rd 4 Trinket`, `Rd 6 Quest`, plus resolved Anomaly card when an anomaly modifier exists (or clean `Season: <Mechanic>` label instead of raw lowercase `active_mechanic`).
- Picked options full opacity with coral border; unpicked 35 % alpha; clicking selects the round it was offered in.

---

## 6. Luck (definition)

Simple and explainable; computed once from data already stored.

- Expected score per round: `E = win_pct − loss_pct` (range −1 … +1; tie counts 0).
- Actual score: `A = +1` win, `0` tie, `−1` loss.
- Round luck: `A − E`. Match luck: sum over rounds that have odds.
- Display: `Luck +0.8` (mono, coloured win/loss, `text_secondary` when |luck| < 0.3).
- Tooltip: `Won 2 fights you were expected to lose, lost 1 you were expected to win (7 of 12 rounds simulated)`.
- Hidden when fewer than 3 rounds have odds.

---

## 7. Keyboard and mouse

| Input | Action |
|---|---|
| `←` / `→` | Previous / next round (incl. Final) |
| `Home` / `End` | First round / Final |
| `1`…`9`, `0` | Jump to round 1–10 (only when no text field has focus) |
| `E` | Toggle in-place `Edit ✎` mode on the selected round |
| `Enter` / `Done` | Finish / close edit controls (or use action buttons) |
| `Esc`, `Alt+←`, mouse X1 | Exit `Edit ✎` (prompting if edited) / Back to list |
| Click strip cell or chart column | Select round |
| Mouse wheel over strip | Horizontal scroll (only when it overflows) |

All key handling is gated on `!ctx.wants_keyboard_input()` and consumes the key (`consume_key`) so it doesn't leak to other views.

---

## 8. Matches list changes

- Row click → open Overview (replaces toggle-expand).
- Remove `expanded_matches`, `expand_key` usage for expansion, and the inline round timeline.
- `Sim rounds` / backfill button moves to the Overview header (§5.1).
- Hover shows `›` chevron at row end; row hover fill stays as is.
- Row height can then drop to a compact target (~44–56 px) in a follow-up; not required by this spec.

---

## 9. State and data flow

```rust
// matches.rs
pub struct MatchesView {
    pub search: String,
    pub mode: ModeFilter,
    list_scroll_offset: f32,          // restored on Back
    overview: Option<OverviewState>,  // Some = overview open
}

// match_overview.rs (new file)
pub struct OverviewState {
    match_key: String,        // identity (falls back to db_id / "live")
    selected: RoundSel,       // Round(index) | Final
    user_pinned: bool,        // stops live auto-advance
    model: OverviewModel,     // built once per (match_key, revision)
    built_for_rev: u64,       // history_rev or live state_revision
}

struct OverviewModel {
    hp: Vec<u16>, tier: Vec<u8>,
    cells: Vec<RoundCell>,            // outcome, dmg, w/t/l, luck, has_choice
    luck_total: Option<f32>, simulated_rounds: u8,
    opponent_names: Vec<String>,      // base names resolved once
    meta_line: String, hero_base_name: String,
    choices: Vec<ChoiceChip>,
}
```

**Data loading (with `MATCH_HISTORY_SCALE_SPEC.md`):**
- Header renders immediately from the in-memory match summary.
- On open, send `LoadDetail { id }` to the storage worker; the arc chart, round strip and boards render on `DetailLoaded` (expected next frame, ≤ 30 ms). Until then those regions keep their fixed heights and show hairline placeholders (no spinner, no layout jump).
- Details are kept in an LRU of 2 matches; closing the overview doesn't drop them immediately, so Back → reopen is instant.
- `Open in Simulator` sends `LoadCombat { id, round }`; the Simulator opens on `CombatLoaded`. `Sim rounds` sends only `{ id, rounds }`; the worker loads combats itself.
- The live match is still read from in-memory live state (no storage round-trip).
- Until the scale spec lands, the overview reads the already-loaded `MatchRecord` directly; the view code is the same, only the source of `MatchDetail` changes.

- The match data is **looked up by key each frame and borrowed**; it is never cloned in `show()`.
- `OverviewModel` is rebuilt only when `match_key` changes or the source revision changes (history reload, or live `state_revision` bump). Build cost is O(rounds) ≤ 30 small structs.
- `OpenSimRequest` and backfill `Vec<Combat>` are built **only on click** (existing behaviour).
- No changes to `bg-storage`, workers, or `MatchRecord` schema.

---

## 10. Performance budget (AGENTS.md)

| Budget | Requirement |
|---|---|
| Open latency | Model built in the click frame; < 1 ms for 30 rounds. No loading state. |
| Per-frame cost | No allocation in `show()` other than egui text layout; no clones of `MatchRecord`, `RoundEntry`, boards or `Combat`. |
| Textures | Max ~16 visible tokens + 3 portraits + ~10 choice icons; served by the existing LRU. No new caches. |
| Idle CPU | No repaint unless input, live `state_revision` change, or a bounded < 100 ms hover fade. |
| Threads / I/O | None added. The view never touches SQLite; at most one `LoadDetail` per open and one `LoadCombat` per "Open in Simulator", handled by the existing storage worker. |
| Startup | Untouched (view is constructed lazily on first open). |
| Binary | No new dependencies. |

---

## 11. Visual rules

- Pure `#000000` / `#F6F4EF` backgrounds; 1 px hairlines between regions; `CornerRadius::ZERO` (including the board area — no rounded panels like the Simulator).
- All numbers in mono (tabular): placement, HP, tier, damage, odds, luck, round numbers.
- Colour semantics: `semantic_win` / `semantic_loss` for outcomes, damage and luck; `accent_coral` only for the selected round and primary action; `gold_accent` only for 1st place.
- Minimum font size 10.5 px; `text_muted` only for decorative text, never for data.
- Card art in tokens at full contrast; golden = gold frame only (no washed overlay).

---

## 12. Edge cases

| Case | Behaviour |
|---|---|
| Live match | Header shows `LIVE` pill instead of placement; strip grows as rounds arrive; auto-advance unless pinned; no `Sim rounds`; Final cell shows current board. |
| Incomplete match | `Incomplete` chip; Final cell shows last known board with reason. |
| No rounds recorded | Arc + strip replaced by `No combat rounds recorded.`; Final board + Choices still shown. |
| Rounds without odds | Cell shows outcome only, outlined odds bar; detail shows `Not simulated` + `Sim rounds` hint. |
| Ghost opponent | Opponent name `Ghost`, HP hidden. |
| `pre_combat` entries | Shown, labelled in title line. |
| > 28 rounds at min width | Strip scrolls horizontally (§5.3); everything else unchanged. |
| Duos | Placement scale 1–4; teammate not shown (non-goal). |
| Window resized while open | Pure relayout; selection kept. |

---

## 13. Acceptance criteria

- [x] A 25-round match shows **every round** in the strip **without vertical scrolling** at 860 × 560, 1280 × 720 and 1920 × 1080.
- [x] Any round's both boards are visible after **one click or one keypress** from the overview.
- [x] Opponent board, opponent tier and HP are shown for every recorded round.
- [x] `Esc` / Back returns to the list at the **same scroll position**.
- [x] Switching rounds causes **no layout jump** (fixed region heights; empty boards keep row height).
- [x] Large stats (`≥ 1k`) never overlap within or between tokens.
- [x] `Sim rounds` is never offered on a live match.
- [x] No `MatchRecord`/`RoundEntry`/`Combat` clone in any `show()` path (code review + grep).
- [x] Idle CPU 0 % with the overview open and no live match.
- [x] AGENTS.md verification gate passes: `rustfmt --edition 2024 --check`, `cargo clippy --locked -D warnings`, `cargo test --locked` on `bg-overlay-ui`, guardrail grep for `OpenProcess|ReadProcessMemory` = 0, release build + cold-start timing unchanged (< 300 ms target).

### Tests to add
- `overview_strip_fits_28_rounds_at_min_width` (layout math, like the existing `table_cols_*` tests).
- `overview_strip_scrolls_only_above_28_rounds_at_min_width`.
- `luck_matches_definition` (win at 20 % → +0.8 contribution, etc.; hidden with < 3 simulated rounds).
- `overview_model_rebuilds_only_on_revision_change`.
- `back_restores_list_scroll_offset`.
- `live_overview_auto_advances_unless_pinned`.

---

## 14. Implementation plan

1. **`cinder/match_overview.rs`** (new): `OverviewState`, `OverviewModel::build(&MatchRecord, &SharedAssets)`, `show_overview(ui, &MatchRecord, &mut OverviewState, assets, pal) -> MatchesOutput`. Reuse token, portrait and decision-icon painters from `matches.rs` / `assets.rs` (move shared helpers, don't copy).
2. **`cinder/matches.rs`**: replace toggle-expand with `overview = Some(...)`; remove `expanded_matches` and inline `show_round_timeline`; save/restore `list_scroll_offset`; add chevron on hover.
3. **Shared formatters** (`models.rs`): `fmt_match_meta(m)` (local time, `~N min`), `placement_color(pal, m)`, `hero_base_name` resolution — used by both list and overview.
4. **Keyboard** handling inside `show_overview`, gated on `wants_keyboard_input`.
5. Tests from §13, then the AGENTS.md verification gate.

Estimated size: ~600–800 lines new, ~300 lines removed from `matches.rs`.

## 15. Later (explicitly out of scope)
- Compact list rows (44 px) — separate small change once expansion is gone.
- Chart click in Analytics → open this overview.
- Duos teammate board.
- Per-round "what if" from the overview without leaving to the Simulator.
