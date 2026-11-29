# Simulator Modes — Feature Spec

Status: **Implemented (Unified in Match Overview)** · Crate: `bg-overlay-ui` (`src/cinder/simulator.rs`, `match_overview.rs`, `matches.rs`, `app.rs`)
Related: `MATCH_OVERVIEW_SPEC.md` (host surface), `GAME_FPS_IMPACT_SPEC.md` (sim CPU), `AGENTS.md`

---

## 1. Problem

- **The standalone Simulator tab opened on an empty board** outside a match: 14 empty sockets, two placeholder heroes, `0%` everywhere and "Drag minions from Tavern Library to simulate". Nobody builds a board from scratch when starting up.
- **Live mode and Review lived on a duplicated second screen.** Switching between Match Overview and a standalone `Simulator` tab duplicated the board renderer and broke flow.
- **The opponent board's age was buried.** `opponent_round` was shown only as `(R5)` inside a context string, even though it is the main caveat of live mode.

## 2. Goals
- G1. **3-tab navigation (`Analytics | Matches | Settings`)**: drop the standalone `Simulator` tab completely.
- G2. **Always-interactive Match Overview**: every recorded round opens directly in the interactive simulator scene with the same drag-and-drop, slot-delta sweeps, parabolic order animations, Library drawer drag-and-drop, and contextual bottom dock.
- G3. **Live companion inside the `NOW / LIVE` cell**: when a match is active, the right-most cell of the live Match Overview runs Live Mode directly (current recruit board vs opponent's last seen board, board-age badge/opacity, `Δ%`, `Best order`, `Test tech`, `Replay`, `Edit ✎` with auto-resume at combat start).
- G4. **Explicit Sandbox**: reachable on demand via `[Sandbox]` in the Matches toolbar (and `[Open Sandbox]` in empty state).
- G5. No new threads or dependencies. Zero passive Monte Carlo churn when browsing recorded rounds.

---

## 3. Architecture

One interactive `SimulatorView` rendered inside `MatchesView` (`match_overview.rs` and `Sandbox`), fed by context:

| Surface | Trigger | Behaviour |
|---|---|---|
| **Recorded Round Preview & Review** | Click any round cell in Match Overview | Instant non-blocking `load_round_preview` + async `LoadCombat` hydration (`hydrate_combat` preserves `SimMinion::id` across drag/animation). Interactive drag-and-drop, slot-delta sweeps, bottom dock on select or `Edit ✎`, `Best order` (animates immediately when audit differs), `Test tech`, `Replay worst loss`, dirty-edit confirmation guard. |
| **Live Mode (`NOW / LIVE` cell)** | Open active match (`HS: In Match` titlebar shortcut or Matches top row) | Syncs `Arc<LiveSimPayload>` with `150 ms` Recruit debounce (`Phase::Combat` updates immediately bannering `actual fight`). Auto-resumes at combat start and on new match; `Esc` resumes when paused by edits. |
| **Sandbox** | `[Sandbox]` button in Matches | Blank tabletop with full `show_embedded_scene` (`Swap sides`, `Clear board`, `Library ▾/▸`, odds HUD). `← Matches` returns to history. |

---

## 4. Opponent Board Age (Live `NOW` cell)

| Age (rounds since seen) | Display | Opponent row opacity |
|---|---|---|
| No opponent yet | `Waiting for first opponent` | `100%` |
| Combat phase | `actual fight` | `100%` |
| 0 (seen this round) | `board from this round` | `100%` |
| 1 | `board from Rd M (1 round old)` | `100%` |
| 2–3 | `board from Rd M (K rounds old)` in `semantic_warn` | `80%` |
| ≥ 4 | `board from Rd M (K rounds old — likely outdated)` in `semantic_warn` | `60%` |

---

## 5. Edits, Deltas, and Layout

- **Win % delta (`Δ%`)**: changes since previous live board in the same match are shown as `+8%` / `-5%` next to live odds (`win_delta_since_last`), hidden when `|Δ| < 1%`.
- **Titlebar Live Shortcut**: `Matches` shows a green live dot during active matches; clicking `HS: In Match` switches to `Matches` and opens the live Match Overview.
- **Compact Window (`860 × 560`)**: when editing or in Live `NOW` below `500 px` height, the HP arc chart auto-collapses (`show_arc_chart`), the Library drawer overlays on `< 960 px` width, and `show_embedded_scene` switches smoothly to the compact 2-row hero+board interactive layout below `275 px` scene height.

## 6. Verification Checklist
- [x] `Simulator` top-level tab dropped; titlebar has `Analytics | Matches | Settings`.
- [x] Every round in Match Overview has live drag-and-drop, animations, slot deltas, bottom dock, and Library drawer.
- [x] `Live` mode runs in the `NOW / LIVE` cell with board-age labels/opacity, `Δ%`, `150 ms` recruit debounce, combat auto-resume, and `Esc` resume.
- [x] Explicit `Sandbox` accessible from `Matches`.
- [x] AGENTS.md gate passes cleanly.
