# Patch 37.2 — Battlegrounds Season 15 (*Warped Empire*) Engineering Specification

- **Target Hearthstone Patch:** `37.2` (Season 15: *Warped Empire*, releasing **December 1, 2026**)
- **Primary Source:** [An Early Look at Patch 37.2: Battlegrounds Season 15, 2v2 Tavern Brawl, and More](https://hearthstone.blizzard.com/en-us/news/24316976/an-early-look-at-patch-372-battlegrounds-season-15-2v2-tavern-brawl-and-more) (Blizzard preview blog — official full patch notes & HearthstoneJSON build data arrive **Dec 1**)
- **Goal:** Ship complete, performance-budget-compliant (`AGENTS.md`) support for Season 15 across data sync, `Power.log` ingestion, combat simulation, overlay/companion UI, EN/RU localization, in-app Patch Notes, and auto-update release rollout.

---

## 0. Executive Split: Pre-Patch vs. Patch-Day Work

| Workstream | Can Be Built Before Dec 1 | Must Wait for Dec 1 Drop / `Power.log` |
|---|---|---|
| **Core Sim Primitives (`bg-sim-core`)** | `Keyword::Resilient` + half-dmg-ceil math, Bonus Keyword pool swap (`+Resilient`, `-Stealth`), `Sin'dorei Straight Shot` all-keyword strip, Deity variable threshold `X` + death-site summon, post-SoC space-summon ordering, generalized multi-hit shield (`shield_hits`), new event hooks (`OnAttacked`, `OnBonusKeywordGained`, `OnShieldPreventedDamage`, `OnExcessSummon`, `OnMinionStatGain`, `InCombatMission`) | Exact `N'Zoth` Deity combat effect/card ID, exact text/stats of returning/reworked cards not spelled out in the preview, Cleave vs `Resilient` edge-case confirmation from `Power.log` |
| **Log Engine (`bg-state-engine`)** | Player counter fields (`cards_discarded`, `elementals_played`, `hero_damage_taken`), `Eternus` Turn-1 Major Timewarp & 45g counter wiring | Exact `Power.log` tag name for `Resilient`, `Mission` progress tag, `Activate` tag noise check, `N'Zoth` DBF ID, and real Season 15 `hs_build` number |
| **Card DB & Bundles (`assets/`, `bg-overlay-ui/assets/`)** | Update bundle pipeline scripts if needed | Sync `cards_snapshot.json` + `cards_snapshot_ruRU.json` from HearthstoneJSON, rebuild `.bin`/`.json` portrait/render bundles, refresh `bg36_pool.json` → Season 15 pool |
| **UI (`bg-overlay-ui`)** | `Resilient` token badge & `EDIT_KEYWORDS`/`PRINTED_KEYWORDS` toggle, multi-hit shield visuals, `N'Zoth` Deity selector, `MECHANIC_FILTERS` (`Resilient`, `Mission`, `Activate`), multi-patch `patch_notes.rs` architecture + draft `37.2` doc | Confirm exact official Russian terms from `cards_snapshot_ruRU.json`, wire `PATCH_37_2_BUILD` divider in `matches.rs`, audit real Season 15 matches |

> [!IMPORTANT]
> **Guardrails (`AGENTS.md`):**
> - Keep the 6 snapshot-dependent `Partial` entries in `bg-sim-core/src/support.rs` (`BG22_HERO_305p`, `BG20_HERO_282p`, `BG22_HERO_000p_Alt`, `BG23_HERO_201p`, `TB_BaconShop_HP_069`, `BG35_MagicItem_732`) strictly unpromoted.
> - Zero UI-thread blocking, `< 300 ms` warm startup (`< 500 ms` ceiling), `0%` idle CPU, and `0` occurrences of process memory reading (`OpenProcess|ReadProcessMemory`) in `bg-overlay-ui/src/`.

### 0.1 Pre-Day-1 Actionable Checklist (Can Be Built Before Dec 1 on a `season-15` Branch)

1. **`bg-sim-core` Core Mechanics & Engine Primitives (~70% of simulator work)**
   - Add `Keyword::Resilient` to `bg-sim-core/src/lib.rs`, `fight/state.rs`, and `fight/mod.rs` with attack-only ceiling-halving (`(dmg + 1) / 2`), leaving own-attack recoil, non-attack snipes, shields, and Venomous/Poisonous intact; update random Bonus Keyword pool (`+Resilient`, `-Stealth`).
   - Update `Sin'dorei Straight Shot` (`BG25_016`) Rally to strip all Bonus Keywords and reset `shield_hits = 0`.
   - Generalize multi-hit Divine Shield (`shield_hits: u8`) so `Timewarped Bubblebot` can add `+2` shield hits (up to 3+ hits) and add `OnShieldPreventedDamage` hook (`Timewarped Hardlight`).
   - Rework Deity awakening (`bg-sim-core/src/lib.rs`, `fight/mod.rs::awaken_deity`): add `DeityKind::NZoth`, per-Deity threshold (`C'Thun = 4`, `Y'Shaarj = 4`, `N'Zoth = 3`), and summon at the slot of the most recently deceased Aberration rather than far-right.
   - Enforce `"When you have space in combat"` timing rework (`resolve_space_summon` strictly after all Start-of-Combat effects resolve across all 13 affected cards + `Prototype Builder`).
   - Add new combat event hooks (`OnAttacked`, `OnBonusKeywordGained`, `OnExcessSummon`, `OnMinionStatGain`, `InCombatMission`) plus unit tests with zero-allocation hot-loop verification.
   - Apply known numeric rule updates on returning/changed cards that already have stable IDs (`Manasaber` `0/1` / `0/2` Cublings, `Goldrinn` `+5/+5` / `+10/+10`, `Bloodsnout Warlord` Rally trigger, `Thundering Abomination` Undead summon, `Underrot Spawn` `1/1` Tentacle, `Timewarped Collector` `>= 1` other Golden minion, `Mantid Queen` `+5/+5` + updated Bonus Keyword pool) — keep Season 14 rules intact or version-gated so historical replays remain accurate.
2. **`bg-state-engine` Counters & Eternus Turn-1 Handling**
   - Add game-scoped counter fields (`cards_discarded_this_game`, `elementals_played_this_game`) to `SideSnapshot` / `counters.rs`.
   - Update `DecisionTracker` (`decisions.rs`) so **Eternus**'s Turn-1 `TimewarpMajor` (skipping Turn-1 Recruit) is accepted cleanly without desync.
   - Prepare `infer_season_tag` (`decisions.rs`) to accept a `PATCH_37_2_BUILD` constant once the Dec 1 `hs_build` is observed.
3. **`bg-overlay-ui` Visuals, Simulator & Filters**
   - Add `Resilient` token badge (`cinder/assets.rs`, `hdt_overlay/assets.rs`) and hover-card keyword highlighting (`Resilient`, `Mission`, `Activate`, `Elemental Invocation`).
   - Add `Resilient` toggle to `EDIT_KEYWORDS` / `PRINTED_KEYWORDS` in `cinder/simulator.rs` and `N'Zoth` option + dynamic remaining counter in Deity controls.
   - Add `Resilient` (and compact filter entries) to `MECHANIC_FILTERS` (`hdt_overlay/pool.rs`, `right_rail.rs`, `i18n.rs`).
   - Keep `Stealth` supported for legacy/historical boards.
4. **Multi-Patch `patch_notes.rs` Architecture & `37.2` Draft**
   - Refactor `bg-overlay-ui/src/cinder/patch_notes.rs` from a single `OnceLock` (`PATCH_36_6_3`) to `PatchId { V36_6_3, V37_2 }` with per-patch historical lookup (`PATCH_36_6_3_BUILD <= hs_build < PATCH_37_2_BUILD` returns pre-37.2 snapshots).
   - Scaffold `PatchSectionFilter` extensions (`Keywords & Heroes`, `Minions`, `Timewarped Tavern`, `Spells & Trinkets`) and draft EN/RU system/hero/rule notes ready to hydrate with official `BG37_*` card IDs and `ruRU` localization on Dec 1.
5. **Explicitly Blocked Until Dec 1 Drop / Real `Power.log`**
   - Official `BG37_*` / `BG37_MagicItem_*` / `BG37_HERO_*` card IDs & DBF IDs (including `N'Zoth` Deity DBF ID and exact `N'Zoth` combat ability text).
   - Official `cards_snapshot.json` + `cards_snapshot_ruRU.json`, rebuilt `.bin`/`.json` art atlases, and Season 15 pool JSON.
   - Real `Power.log` verification of: exact `hs_build` (`PATCH_37_2_BUILD`), exact `Resilient` / `Mission` / `Activate` tag names, Cleave vs `Resilient` interaction, and real-match `sim-audit`.

---

## 1. Summary of Season 15 Changes (from Blizzard Preview)

1. **System Rotation:** **Trinkets** rotate out of default lobbies (*Marin the Manager* and *Buttons* still access the updated Trinket pool); **Timewarped Tavern** returns on **Turn 6 (Minor)** and **Turn 9 (Major)** using Chronum.
2. **Three New Keywords:**
   - **Resilient:** *Takes half damage when attacked (rounded up).* Added to the Bonus Keyword pool.
   - **Mission:** *Goal on a minion for a one-time reward* (both recruit-phase and combat-phase missions exist).
   - **Elemental Invocation:** 4 new Tavern spells granting stats + a temporary Bonus Keyword (`Windfury`, `Taunt`, `Reborn`, `Divine Shield`) until next turn if cast on an Elemental.
3. **Bonus Keyword Pool Change:** `+ Resilient`, `- Stealth` (Stealth temporarily leaves random Bonus Keyword generation).
4. **Deity Rework + New Deity (`N'Zoth`):**
   - Each Deity now has its own Aberration death requirement `X`: **`C'Thun` = 4**, **`Y'Shaarj` = 4**, **`N'Zoth` = 3**.
   - Awakening position changed: **summons where the most recent Aberration died** instead of the far-right end of the board.
5. **`"When you have space in combat"` Timing Rework:** All 13 affected cards (`Sharptooth Snapper`, `Diremuck Forager`, `Lock and Load`, `Frostwolf Fervor`, `Tentacular`, `Rapid Reanimation`, `Stormpike Strength`, `Boon of Beetles`, `Twin Sky Lanterns`, `Crocheted Sungill`, `Automaton Portrait`, `Stable Amalgamation`, `Boom Controller`) plus `Prototype Builder` now trigger **only after all Start of Combat effects resolve**.
6. **New Heroes:**
   - **Eternus (*Dawn of the Infinite*):** Skip Turn 1 to visit Major Timewarp instead; bought cards lock until you spend 45 Gold.
   - **Vanessa the Ringleader (*Strategic Edge*):** Discover a Tier 1 minion (improved by minions bought this turn).
   - **Hero tweaks & bans:** *King Mukla* (`Bananarama` gives **Tavern Dish Bananas**); *Zerek* Timewarp restriction removed; *Sindragosa* & *Millhouse* banned from Pirate lobbies; *Murozond* & *Morchie* unbanned from Aberration lobbies.
7. **Massive Card Pool Refresh:**
   - **Minions:** `108` removed, **`66` new**, `23` returning unchanged, `19` returning with changes (`42` returning total), `22` changed minions (`2` wording-only: `Y'Shaarj`, `C'Thun`, `Diremuck Forager` — wait: `23` listed under *Changed Minions*).
   - **Tavern Spells:** `9` removed, **`9` new**, `2` returning unchanged, `2` returning with changes.
   - **Timewarped Tavern — Minor:** `8` removed, **`37` new** (`5` Powers + `32` cards), `42` returning unchanged, `11` returning with changes.
   - **Timewarped Tavern — Major:** `15` removed, **`44` new**, `53` returning unchanged, `11` returning with changes.
   - **Trinkets (for Marin / Buttons):** `7` Lesser removed + `1` Lesser returning (`Macaw Portrait`); `13` Greater removed.

---

## 2. Phase 1 — Card DB, Pool JSON & Asset Bundle Pipeline (Dec 1 Drop)

### 2.1 Sync `cards_snapshot.json` & Localized `ruRU` Catalog
1. Sync latest HearthstoneJSON Battlegrounds snapshots once Patch 37.2 goes live:
   - `assets/cards_snapshot.json` (`https://api.hearthstonejson.com/v1/latest/enUS/cards.json`)
   - `assets/cards_snapshot_ruRU.json` (`https://api.hearthstonejson.com/v1/latest/ruRU/cards.json`)
   - Update via `bg-cli` (`tavern-trace-bg sync-cards` / filter to BG + relevant cards preserving fast `serde_json::from_slice` startup speed).
2. Extract and record:
   - Exact Season 15 **`hs_build`** number (observe `Power.log` / `Hearthstone.exe` file version — remember live Season 14 currently reports `hs_build = 255790`, so `PATCH_37_2_BUILD` will be `> 255790`, e.g. `257xxx+` — do **not** use the older placeholder `237_000`!).
   - Exact Blizzard card IDs (`BG37_*` / `BG37_MagicItem_*` / `BG37_HERO_*` / `BG37_TIMEWARP_*`) and DBF IDs for all 66 new minions, 9 new spells, 81 new Timewarped cards, `N'Zoth`, `Eternus`, and `Vanessa`.

### 2.2 Rebuild Pre-Decoded Art Bundles (`.bin` + `.json`) & Season Pool
1. Update the overlay pool bundle referenced by `bg-overlay-ui/src/hdt_overlay/pool.rs` (`BG36_POOL_JSON`, `load_bg36_pool()`):
   - Either replace `bg-overlay-ui/assets/overlay/bg36_pool.json` contents or introduce `season_pool.json` (and update `pool.rs` + tests such as `resolves_bg36_portraits_from_overlay_index` and `sample_bg36_lobby()`).
   - Ensure all **108 removed minions** and **9 removed spells** leave the active pool, all **66 new minions**, **42 returning minions**, **9 new spells**, and **4 returning spells** enter with accurate `races`, `mechanics`, `golden_id`, and `duos_exclusive` flags.
2. Regenerate pre-baked binary art atlases so cold start stays `< 300 ms` with crisp offline art:
   - `bg-overlay-ui/assets/tokens/portraits.bin` + `.json` (18× new heroes/skins/deity/tokens + returning tokens)
   - `bg-overlay-ui/assets/cards/card_portraits.{bin,json}`
   - `bg-overlay-ui/assets/cards/bgs_renders.{bin,json}` (normal + `_triple` + `_G_triple` card renders for Season 15 cards)
   - `bg-overlay-ui/assets/cards/modifier_cards.{bin,json}` & `modifier_tiles.{bin,json}` (updated Timewarped cards + Timewarp Powers + Macaw Portrait)
   - `bg-overlay-ui/assets/overlay/bgs_cards.{bin,json}` & `portraits.{bin,json}`
3. If any file paths are renamed (e.g. `bg36_pool.json` → `pool.json`), update `package-windows.ps1` (`$expected` list) and verify `cinder/assets.rs::resolve_assets_dir` / `hdt_overlay/assets.rs`.

### 2.3 Regenerate Coverage & Relevance Tables
1. Re-run `python tools/combat_relevance.py` against the updated `assets/cards_snapshot.json` and review every new entry in `bg-sim-core/data/combat_relevance.tsv` so zero combat-relevant cards fall through as `"not classified"` (`Support::Missing`).
2. Re-run `tavern-trace-bg sim-coverage assets/cards_snapshot.json` to regenerate `sim_coverage.md`.

---

## 3. Phase 2 — `bg-state-engine` Log Ingestion, Tags & Season Boundaries

### 3.1 New Keywords & Entity Tags (`bg-state-engine/src/lib.rs`)
1. **Capture real Season 15 `Power.log` on Dec 1** and inspect the exact `TAG_CHANGE` / `FULL_ENTITY` tag strings emitted for:
   - **Resilient:** Likely `RESILIENT=1` or `BACON_RESILIENT=1` — map to canonical keyword string `"RESILIENT"` in the keyword extractor & bitmask (`bg-state-engine/src/lib.rs:664-675` and `3699-3730`).
   - **Mission:** Verify whether `MISSION` / progress tags mutate mid-combat (important: ensure progress updates like `5 left! → 4 left!` do not cause false reconnect/desync noise or drop combat snapshots).
   - **Activate (Timewarp / Recruit):** Confirm `ACTIVATE` cost/cooldown tags stay scoped to Recruit/Timewarp and don't trigger spurious combat events.
   - **Sin'dorei Straight Shot rework:** Confirm whether `Rally` stripping Bonus Keywords logs standard `TAG_CHANGE ... value=0` on `TAUNT`, `DIVINE_SHIELD`, `REBORN`, `WINDFURY`, `VENOMOUS`, `RESILIENT`, etc.
2. **Deity Tracking (`bg-state-engine/src/counters.rs`, `lib.rs:1367-1380`):**
   - Record `N'Zoth` Deity DBF ID and card ID alongside `C'Thun` and `Y'Shaarj`.
   - Ensure `deity_stats` and `deity_dbf_id` decode cleanly both while unawakened in hand/secret-zone and after awakening on board.

### 3.2 Timewarped Tavern & Hero Tracking (`bg-state-engine/src/decisions.rs`)
1. Verify Turn 6 (`TimewarpMinor`) & Turn 9 (`TimewarpMajor`) choice parsing still matches Season 15 Timewarp cards (`Power of *`, `Timewarped *`, Chronum costs) and sets `active_mechanic = "timewarps"`.
2. Verify **Eternus (*Dawn of the Infinite*)** Turn 1 Major Timewarp (`turn == 1` producing `DecisionKind::TimewarpMajor` with no Turn-1 Recruit shop) is accepted by `DecisionTracker` without misclassifying Turn 1 as corrupted/desynced, and track the `45 Gold left` unlock state if exposed in `Power.log` tags.
3. Update `infer_season_tag` (`bg-state-engine/src/decisions.rs:234-259`):
   - Keep `extract_bg_set_number` picking up `BG37` automatically from `BG37_*` cards/modifiers.
   - Update fallback build thresholds using actual Season 15 `hs_build` (`PATCH_37_2_BUILD` — e.g. `if hs_build >= PATCH_37_2_BUILD { "BG37" } else if hs_build >= 236_000 { "BG36" }`) so Season 15 matches without `BG37_*` modifiers never get grouped with Season 14 (`BG36`) in Analytics!

### 3.3 Live & Post-Match Scaling Counters (`bg-state-engine/src/counters.rs`, `SideSnapshot`)
Audit `SideSnapshot` / `CombatSetup` for Season 15 combat-scaling counters:
- **Already tracked (verify accuracy):**
  - `undead_attack_bonus` (`Crypt Crawler`, `Shackled Shade`)
  - `tavern_spells_cast_this_game` (`U'cha the Mighty`, `Land Upheaver` uses elementals played)
  - `blood_gem` stats (`BloodGem` atk/hp for `Voidtouched Geopriestess`, `Timewarped Gem Smuggler`, `Timewarped Cage Gnawer` / spells)
  - `deity_stats` + `deity_dbf_id` (`C'Thun`, `Y'Shaarj`, `N'Zoth`, `Timewarped Eye of Go'rath`, `Timewarped Spawn of N'Zoth`, `Timewarped Converter`)
- **Verify / add new game-scoped counters:**
  - `cards_discarded_this_game: Option<u16>` → needed for `Tainted Tormentor` (+3/+0 per discard on Aberration summon), `Timewarped Converter` (Deathrattle: Deity +4/+4 improved by discards), `Timewarped Duke` (wherever stats).
  - `elementals_played_this_game: Option<u16>` → needed for `Land Upheaver` (Deathrattle: Elementals +2/+2 improved by Elementals played this game).
  - Verify whether Enchantment/Player `TAG_CHANGE` script data values on `Land Upheaver`, `Timewarped Converter`, and `U'cha the Mighty` already expose pre-computed buff amounts in `Power.log` (`TAG_SCRIPT_DATA_NUM_1` / enchantments), or whether tracking the game counter directly in `bg-state-engine` is cleaner and handles edited Sandbox boards.

---

## 4. Phase 3 — `bg-sim-core` Simulator Mechanics & Full Card Matrix

### 4.1 Core Engine Primitives (`bg-sim-core/src/lib.rs`, `fight/state.rs`, `fight/mod.rs`)

1. **`Keyword::Resilient` (`bg-sim-core/src/lib.rs:23`, `fight/state.rs`, `fight/mod.rs`):**
   - Add `Resilient` to `pub enum Keyword` and unit flag bitmask (`u16` currently holds 10 variants `0..9`, so plenty of room up to 16 bits!). Support both permanent `keywords` and `temporary_keywords` (for `Timewarped Endurer`).
   - **Attack Damage Rule:** When `defender` has `Keyword::Resilient`, damage dealt by an **attacker's combat strike** becomes `effective_dmg = (raw_dmg + 1) / 2` (integer ceiling division — e.g. `1 → 1`, `2 → 1`, `3 → 2`, `10 → 5`).
   - **Explicit Exclusions to Verify Against Blizzard / `Power.log`:**
     - Does *not* halve damage when the `Resilient` minion itself attacks into a higher-attack defender (*"takes half damage when attacked"*).
     - Does *not* halve non-attack effect damage (`Avenge (4)` snipes like `Merciless Warden` or Start-of-Combat bombs).
     - Check on Dec 1 whether **Cleave** adjacent hits (`Timewarped Collector`) count as *"when attacked"* for `Resilient`.
   - **Order of operations with Shields & Poison:** Divine Shield (multi-hit `shield_hits`) absorbs the strike *before* HP damage is computed; Venomous/Poisonous only kills if post-shield, post-`Resilient` damage `> 0` (since minimum positive attack `1` halves ceil to `1`, poison still kills on `raw_dmg >= 1`).

2. **Bonus Keyword Pool & Keyword Stripping:**
   - Update random Bonus Keyword helper (used by `Mantid Queen`, `Brutal Bristlethorn`, `Temple Keeper`, `Timewarped Story`) to sample from Season 15 pool:
     `{ Taunt, DivineShield, Reborn, Windfury, Venomous, Resilient }` (remove `Stealth`).
   - Note: `Sin'dorei Straight Shot` (`BG25_016`) **Changed:** `"Rally: Remove all Bonus Keywords from the target."` Strip all Bonus Keywords (`Taunt`, `DivineShield`, `Reborn`, `Windfury`, `Venomous`, `Resilient`, plus legacy `Stealth` if present) and clear multi-hit `shield_hits = 0`.
   - Note: `Prototype Builder` (*"Once you have space each combat, summon an Ancestral Automaton. Give it this minion's Bonus Keywords."*) — copy Bonus Keyword bitmask from source entity when summoning.

3. **Deity Awakening Rework (`bg-sim-core/src/lib.rs:1148`, `fight/mod.rs::awaken_deity`):**
   - Add `DeityKind::NZoth` and `required_aberrations: u8` (`C'Thun = 4`, `Y'Shaarj = 4`, `N'Zoth = 3`). Note Blizzard wording: *"After X friendly Aberrations die each combat"* — handle **repeat awakening** if N'Zoth triggers again after dying (check exact official Dec 1 `N'Zoth` text & counter reset behavior in `Power.log`!).
   - Track the **slot index of the most recent dead Aberration** during each death wave; pass `insert_at` into `awaken_deity` so the awakened Deity spawns cleanly at that position rather than always appending to `side.len()`.

4. **`"When you have space in combat"` Timing Rework (`bg-sim-core/src/fight/mod.rs`):**
   - Ensure the Start-of-Combat phase executes **all** `StartOfCombat` / `StartOfCombatRule` effects first, and **then** runs `resolve_space_summon` for queued `SpaceSummon` triggers (`Sharptooth Snapper`, `Diremuck Forager`, `Lock and Load`, `Frostwolf Fervor`, `Tentacular`, `Rapid Reanimation`, `Stormpike Strength`, `Boon of Beetles`, `Twin Sky Lanterns`, `Crocheted Sungill`, `Automaton Portrait`, `Stable Amalgamation`, `Boom Controller`, and new `Prototype Builder`).
   - Add dedicated unit tests verifying a Start-of-Combat board clear / stat change completes *before* space-summon minions appear.

5. **Multi-Hit Divine Shield (`Timewarped Bubblebot`):**
   - Generalize existing `shield_hits: u8` (`TorethShield` currently uses `2` hits) so `Timewarped Bubblebot` can increment adjacent minions' `shield_hits` by `+2` (bringing a normal `1`-hit Divine Shield to `3` hits, or granting `1` hit if unshielded).
   - Check `DivineShield` loss triggers (`Defense Mechanism`, `Hammer Hero`, `Timewarped Mecherel`, `Timewarped Hardlight`, `Bot Launcher`) — confirm whether intermediate shield-hit decrements count as *"loses Divine Shield"* (`Timewarped Hardlight` explicitly says *"After a friendly Divine Shield prevents damage"* — trigger on every shield hit prevented!).

6. **New & Expanded Combat Hooks (`bg-sim-core/src/lib.rs`, `fight/mod.rs`):**
   - `OnAttacked`: fires when a unit is attacked (`Defense Mechanism` → give a different friendly minion Divine Shield; `Nonchalant Napper` → add card to hand → fires `OnHandAddEffect`; `Imp-erial` counter).
   - `OnBonusKeywordGained`: fires when a friendly minion gains a Bonus Keyword in combat (`Desert Duelist` → warband `+6/+6`, `Driftaway Djinni` → self `+3/+4`, `Voidtouched Geopriestess` → play 2 Blood Gems on all friendly minions).
   - `OnShieldPreventedDamage`: fires whenever friendly Divine Shield absorbs combat/effect damage (`Timewarped Hardlight` → gain prevented damage amount as Attack).
   - `OnExcessSummon`: fires whenever a friendly summon fails due to full 7-minion board (`Saronite Colossus` → highest-HP ally `+10/+10`, `Catacomb Crasher`, `Thundering Abomination`). Verify on Dec 1 whether **two simultaneous deaths** vs overflow interact identically with existing `overflow` handling.
   - `OnMinionStatGain`: fires when `Timewarped Soldier` gains stats in combat → mirror `+atk/+hp` onto friendly Deity (`buff_deity_stats`).
   - `InCombatMission`: one-time in-combat mission triggers (`Crypt Crawler` at 18 friendly deaths → permanent Undead `+10/+0` aura for rest of fight/game; `Scarlet Survivor` at 6+ Attack → gain Divine Shield; `Greymist Infiltrator` at 20 damage taken; `Loti, Devilsaur Form` at 60 damage dealt → card to hand (`OnHandAddEffect`); `Bot Launcher` at 5 shields lost → 2 cards to hand).

### 4.2 Combat-Active Cards Implementation Checklist

#### A. New Minions with Combat Effects (Implement in `rules/minions.rs` + `observed/mod.rs`)
| Card Name | Tier / Stats / Type | Combat Effect to Simulate |
|---|---|---|
| **Bot Launcher** | T3 · 3/1 Mech | Divine Shield + Mission (5 DS lost → 2 cards to hand: triggers `OnHandAddEffect` if reached mid-combat) |
| **Defense Mechanism** | T5 · 3/10 Mech | Taunt. Whenever attacked, give a different friendly minion Divine Shield |
| **Desert Duelist** | T6 · 6/6 Elemental | Whenever a friendly minion gains a Bonus Keyword, give warband `+6/+6` (`+12/+12` golden) |
| **Driftaway Djinni** | T3 · 6/5 Elemental | Whenever a friendly minion gains a Bonus Keyword, gain `+3/+4` (`+6/+8` golden) |
| **Effusive Dancer** | T4 · 4/4 Elemental | Battlecry + Deathrattle: Get random Elemental Invocation (hand gain in combat + card-to-hand hook) |
| **Erupting Eyestalk** | T3 · 1/6 Aberration | Whenever you summon an Aberration, give this and Deity `+2/+1` |
| **Flying Monkey** | T3 · 4/4 Beast | Deathrattle: Get 2 Tavern Dish Bananas (hand gain in combat) |
| **Great Direwolf** | T4 · 6/6 Beast | Rally: Get Goldrinn's Blessing (hand gain in combat) |
| **Greymist Infiltrator** | T3 · 4/6 Murloc | Mission (takes 20 damage → hand gain hook) |
| **Hammer Hero** | T4 · 4/4 Mech | After friendly minion loses Divine Shield, give warband `+1/+1` (improved by Magnetize; verify scaling counter) |
| **Hardy Felhound** | T2 · 1/4 Demon | `Resilient` |
| **Imp-erial** | T3 · 4/6 Demon | `Taunt`, `Resilient`, Mission (attacked 5 times → card to hand hook) |
| **Land Upheaver** | T6 · 8/3 Elemental | Deathrattle: Give Elementals `+2/+2` scaled by Elementals played this game |
| **Light Generator** | T6 · 6/6 Mech | Verify if Tavern-only aura (`NoCombatEffect`) |
| **Loti, Devilsaur Form** | T5 · 10/10 Beast | Mission (60 damage dealt → card to hand hook) |
| **Merciless Warden** | T6 · 5/11 Aberration | `Avenge (4)`: Deal damage equal to Attack to highest-Health enemy minion |
| **Nonchalant Napper** | T5 · 6/5 Demon | `Resilient`. Whenever attacked, get random Tavern spell (hand gain in combat) |
| **Ominous Ooze** | T5 · 5/3 Aberration | Battlecry + Deathrattle: Get Growing Ooze (hand gain) |
| **Prototype Builder** | T3 · 1/1 Mech | Once you have space each combat (post-SoC), summon Ancestral Automaton with this minion's Bonus Keywords |
| **Crypt Crawler** | T3 · 5/6 Undead | Mission (18 friendly deaths → Undead `+10` Attack wherever they are) |
| **Ribbiting Magician** | T5 · 4/8 Beast | `Avenge (4)`: Combat side mostly aura (`NoCombatEffect` unless spells cast in combat — verify) |
| **Saronite Colossus** | T4 · 4/6 Undead | Whenever you would summon an excess minion, give highest-Health ally `+10/+10` (`+20/+20`) |
| **Shackled Shade** | T5 · 4/8 Undead | Whenever a friendly Deathrattle minion dies, Undead gain `+2` Attack (`+4` golden) wherever they are |
| **Sickly Ooze** | T3 · 2/4 Aberration | Rally: Get Growing Ooze (hand gain) |
| **Tainted Tormentor** | T5 · 4/9 Aberration | Whenever you summon an Aberration, give it `+3` Attack (improved by discards this game) |
| **Timeless Mount** | T4 · 4/6 Dragon | Deathrattle + Rally: Get Echoing Roar (hand gain) |
| **U'cha the Mighty** | T4 · 4/4 Beast | Deathrattle: Summon 2/2 Monkey (improved by Tavern spells cast this game) |
| **Underrot Infestor** | T4 · 6/4 Aberration | Deathrattle: Summon two 1/1 Tentacles, give them this minion's Attack (`2x` golden) |
| **Vindictive Preacher** | T4 · 2/7 Aberration | `Avenge (3)`: Give your Deity `+7/+7` |
| **Voidtouched Geopriestess** | T5 · 5/7 Quilboar | Whenever friendly minion gains Bonus Keyword, play 2 Blood Gems on all friendly minions |

*(All recruit-only New Minions — e.g. `Ambitious Cannoneer`, `Ambitious Recruit`, `Bloodfin Scholar`, `Brutal Bristlethorn`, `Crafty Cookfire`, `Crooked Banker`, `Cunning Chameleon`, `Cut-rate Crewman`, `Dauntless Adventurer`, `Eclectic Musician`, `Faceless Necromancer`, `Freedom Fighter`, `Future Fighter`, `Gorloc Gardener`, `Graveyard Skulker`, `Great Wolf Cub`, `Hostile Haggler`, `Obsessive Artisan`, `Ossifier`, `Pain Promoter`, `Patrolling Gargoyle`, `Patron Gatherer`, `Ruthless Pursuer`, `Scaled Sovereign`, `Scaretaker`, `Shambling Shadowfiend`, `Squirky`, `Surging Sanctifier`, `Temple Keeper`, `Tenacious Thorn-witch`, `Thunder Knight`, `Tsunami Surfer`, `Twilight Traverser`, `Wave Watcher`, `Young Mukla` — map to `NoCombatEffect` once `combat_relevance.tsv` confirms no hidden combat triggers, keeping `Pain Promoter` / etc. passive stats intact on snapshots.)*

#### B. Returning & Changed Minions Requiring Rule Updates
- **Returning Unchanged (re-verify existing `bg-sim-core` mappings & card IDs):** `Alleycat`, `Ancestral Automaton`, `Apprentice of Sefin`, `Auto Assembler`, `Batty Terrorguard`, `Bristleback Bully`, `Clunker Junker`, `Deepwater Chieftain`, `Deflect-o-Bot`, `Earthsong Shaman`, `Fire-forged Evoker`, `Hog Watcher`, `Kangor's Apprentice`, `Moon-Bacon Jazzer`, `Prickly Piper`, `Redtusk Thornraiser`, `Reef Explorer`, `Reverber Drake`, `Scrap Scraper`, `Sewer Rat`, `Three Lil' Quilboar`, `Void Pup Trainer`, `Wintergrasp Ghoul`.
- **Returning with Changes (update existing rules):**
  - `Mantid Queen` → SoC gains `+5/+5` and a random Bonus Keyword per type (`Resilient` in pool, `Stealth` out).
  - `Manasaber` / Golden → Cublings now `0/1` (`0/2` golden) instead of `0/2` (`0/4`).
  - `Bloodsnout Warlord` → Triggers whenever a friendly **Rally** minion attacks (`plays 3 Blood Gems`), not Quilboar.
  - `Thundering Abomination` → T5, whenever you summon an **Undead** (`+2/+2`, `+6/+6` if excess).
  - `Catacomb Crasher` → T6 (`+2/+2` on excess summon; keep matching existing rule + verify card ID/tier).
  - `Gentle Djinni` → T5, Deathrattle only (Battlecry removed).
  - Stat/Tier tweaks: `Monstrous Macaw` (`T3 4/3`), `Shadowdancer` (`T4 4/3`), `Dream Inquisitor` (`T5 5/5`), `Emerald Proto-Whelp` (`0/3`), `Nether Drake` (`4/12`), `Divine Sparkbot` (`T4 4/1`), `Junk Jouster` (`T5 5/5`), `Primitive Painter` (`3/7`), `Peggy Sturdybone` (`2/2`), `Wizened Captain` (`T6 6/6`).
- **Changed Minions (update existing rules):**
  - `Sin'dorei Straight Shot` → Rally strips **all Bonus Keywords**.
  - `Scarlet Survivor` → Mission wording + verify whether in-combat Attack gains still trigger Divine Shield.
  - `Treasure Parrot` → Mission wording (verify in-combat 35 damage card gain).
  - `Underrot Spawn` → Deathrattle summons **1/1 Tentacle** (no longer `0/2 Taunt`).
  - `Zoatroid` → Sell only, 1/1 Tentacle.
  - `Drifting Sacrifice` → Gains `Taunt`.
  - `Goldrinn, the Great Wolf` → `T6 5/5`, Deathrattle `+5/+5` Beasts this game (`+10/+10` golden).
  - `Harbinger Aph'lass` → `+1/+1` Deity on discard (`+2/+2` golden).
  - `Lurking Leviathan` → `3/8`, `+2` Attack on Beast summon (`+4` golden).
  - `Rescue Bot` → `T4 4/1`, Battlecry + Deathrattle: Get Repair Job.
  - `Diremuck Forager` → Triggers **after** all Start of Combat effects resolve.
  - `Bubble Gunner` (`2/2`), `Felfire Conjurer` (`T6 8/7`), `Tichondrius` (`T6 4/8`), `Hooktusk` (`8/8`).

#### C. Timewarped Tavern & Trinket Combat Updates
- **New Major Timewarped Combat Cards:**
  - `Timewarped Amalgadon` (`8/8 DS/Taunt/WF/Venomous`, DR: summon two 1/1 Plants)
  - `Timewarped Bronze Gatekeeper` (`1/20 Magnetic, Resilient`)
  - `Timewarped Bubblebot` (SoC: give adjacent Divine Shield; already shielded takes **+2 more hits to break** → `shield_hits += 2`)
  - `Timewarped Cage Gnawer` (Whenever another friendly Beast attacks → cast `Goldrinn's Blessing`, `+1/+1` Beasts + spell-cast hook!)
  - `Timewarped Converter` (DR: give Deity `+4/+4` improved by discards this game)
  - `Timewarped Endurer` (temporary `Resilient` granted via Blood Gems during Recruit → ensure keyword survives from snapshot)
  - `Timewarped Eye of Go'rath` (`1/1`, SoC: gain stats of Deity)
  - `Timewarped Hardlight` (`7/7 DS`, after friendly DS prevents damage, gain that much Attack)
  - `Timewarped Mecherel` (`12/5 DS`, after different friendly minion loses DS, gain DS)
  - `Timewarped Nightmare` (`8/5`, DR: give different friendly Undead `"Deathrattle: Summon a Timewarped Nightmare"`)
  - `Timewarped Phalanx` (`5/5`, DR: give 1 ally of each type `+2/+2`, improves per typeless played)
  - `Timewarped Replicator` (`12/4`, DR: discard 2 right-most cards → summon `Timewarped Replicator`; guard/check interaction with `on_card_discarded` if in combat!)
  - `Timewarped Sabercat` (`10/6`, check if Tavern spells affect combat)
  - `Timewarped Sergeant` (`8/5`, DR: give other allies `+3` HP, improves after Attack gain — also check if combat Attack gains improve it mid-combat!)
  - `Timewarped Spawn of N'Zoth` (`7/7`, DR: give maximum stats to Deity)
  - `Timewarped Sweet Tooth` (`8/3`, DR: get Corrupted Coin → hand gain)
  - `Timewarped Thunder Knight` (`5/5`, DR: get Command the Elements → hand gain)
  - `Timewarped Voidpriest` (`4/8`, after discard get copy)
- **Changed Returning Major Timewarped:**
  - `Timewarped Collector` → Rally DS condition drops from `4` Golden minions to **1 other Golden minion** (`>= 2` total including self, or `other_golden >= 1`).
  - `Timewarped Goldrinn` → `1 Cost 12/12`, Deathrattle: cast `Goldrinn's Blessing` twice (check if permanent +2/+2 Beasts buff during combat!).
  - `Timewarped Nalaa` → `All` tribe, `13/13`, end-of-turn (no longer in-combat spell trigger).
- **New Minor Timewarped Combat Cards:**
  - `Timewarped Assistant` (Rally → Refresh Fodder, no combat board change), `Timewarped Breakout` (Rally → Lockbox to hand), `Timewarped Contortionist` (Rally → spell aura), `Timewarped Cub` (`8/5`, DR → Goldrinn's Blessing to hand), `Timewarped Mosher` (`10/11 Resilient` in Major — also check Minor `Timewarped Rylak` (`6/4 Taunt`, DR: adjacent Battlecries), `Timewarped Scrapsmith` (`7/3`, DR → gem to hand), `Timewarped Soldier` (`4/6`, whenever this gains stats also give to Deity), `Timewarped Tumor` (`2/8`, whenever discard minion gain keywords+stats), plus `Timewarped Geomancer` (`Avenge (5): Get 2 Blood Gems`) and `Timewarped Story` (grants every Bonus Keyword, including `Resilient` instead of `Stealth`)).
- **Removed Cards to Clean Up / Keep for Historical Replays:**
  - Retain pre-37.2 simulator rules for removed minions (`Eternal Knight`, `Flittering Bat`, `Bile Spitter`, `Red/Blue/Green Volumizer`, `Hopebringer`, `Nadina`, etc.) and removed Trinkets so historical Season 14 replays in `cinder_matches.sqlite3` keep simulating accurately! Only remove them from **active Season 15** pool/tech pickers.

---

## 5. Phase 4 — `bg-overlay-ui` Visuals, Overlay, Simulator & RU Localization

### 5.1 Token Indicators & Hover Keyword Highlights (`cinder/assets.rs`, `hdt_overlay/assets.rs`)
1. **`Resilient` Visual Badge (`bg-overlay-ui/src/cinder/assets.rs`, `hdt_overlay/assets.rs`):**
   - Render a clean angular/bordered **"half-damage / Resilient" emblem or subtle cool-silver/indigo corner shield** distinct from Divine Shield's gold bubble, Taunt's shield, and Stealth's dim overlay.
   - Verify crisp legibility at small token sizes (Matches table 48px–64px tokens, Simulator board, and Opponent Hover Panel).
2. **Hover Card Highlighting (`hdt_overlay/assets.rs:2443`):**
   - Add `Resilient`, `Mission`, `Activate`, and `Elemental Invocation` (plus Russian equivalents) to keyword bolding/color highlights.

### 5.2 Simulator & Tech Tester (`bg-overlay-ui/src/cinder/simulator.rs`)
1. **`EDIT_KEYWORDS` & `PRINTED_KEYWORDS` (`simulator.rs:204-226`):**
   - Add `("RESILIENT", "Resil", "Стойк.")` *(confirm exact official RU word from `cards_snapshot_ruRU.json`)* to `EDIT_KEYWORDS` and `"RESILIENT"` to `PRINTED_KEYWORDS`.
   - Map `Keyword::Resilient` ↔ `"RESILIENT"` in `simulator.rs:7622` / `7974-7995`.
   - Keep `"STEALTH"` supported for existing/historical cards (`PRINTED_KEYWORDS` / legacy boards), or toggleable cleanly without overflowing the inspector row.
2. **Deity Controls:**
   - Add `N'Zoth` option + dynamic remaining Aberrations (`3` default for `N'Zoth`, `4` for `C'Thun`/`Y'Shaarj`) when inspecting/editing a Deity setup.
3. **Tech Swap Candidates (`Test tech`):**
   - Audit hardcoded tech candidate IDs in `simulator.rs` against Season 15 removals/additions (keep `Leeroy`, `Sin'dorei Straight Shot` updated with all-keyword strip, remove any Season 14-only tech card that rotated out, verify `Bramblewitch` / `Mantid Queen` / `Relentless Deflector` replacement availability!).

### 5.3 Overlay Right Rail, Filters & Counters (`hdt_overlay/`)
1. **Right Rail Mechanic Filters (`bg-overlay-ui/src/hdt_overlay/pool.rs`, `right_rail.rs`, `i18n.rs`):**
   - Add `Resilient` (and optionally `Mission` / `Activate`) to `MECHANIC_FILTERS` while keeping the filter popover compact (verify layout tests in `right_rail.rs` still fit cleanly on narrow viewports).
   - Add EN/RU translations in `i18n.rs::keyword_label` using exact Blizzard `ruRU` localization from `cards_snapshot_ruRU.json`.
2. **Live Counters (`hdt_overlay/counters.rs`, `i18n.rs`):**
   - Ensure `deity_size` / `N'Zoth` counter works with the `3`-death threshold.
   - Surface Season 15 scaling counters cleanly if helpful (`Discards` for Aberrations, `Spells`, `Elementals`) keeping HUD footprint tiny and zero-bloat.
3. **Demo Mode Fixture (`hdt_overlay/pool.rs::sample_bg36_lobby`, `cinder/models.rs::demo_matches`):**
   - Update `--demo` lobby fixtures so demo overlay reflects Season 15 cards/mechanics (`Resilient`, `Timewarped Tavern`) without stale removed cards.

### 5.4 Analytics (`bg-overlay-ui/src/cinder/analytics.rs`)
- Verify Season 15 matches tag cleanly (`season_tag = "BG37"` or `"37.2"`, `active_mechanic = "timewarps"`).
- Confirm Season filter (`Season` pill in `analytics.rs:1997`) isolates Season 15 games cleanly from Season 14 (`BG36`) games and handles post-patch MMR reset without fake MMR-delta spikes across seasons (`season_changed` check in `analytics.rs:959`).

---

## 6. Phase 5 — In-App Patch Notes (`patch_notes.rs` + `matches.rs`)

### 6.1 Multi-Patch Architecture in `bg-overlay-ui/src/cinder/patch_notes.rs`
Currently `patch_notes.rs` only stores one `OnceLock<PatchNoteDoc>` (`PATCH_36_6_3`). Upgrade cleanly to support multiple historical patches:
1. Define `pub enum PatchId { V36_6_3, V37_2 }` (and `PATCH_37_2_BUILD: u32 = <real_dec1_build>`).
2. Store `static PATCH_37_2: OnceLock<PatchNoteDoc>` and `static HISTORICAL_37_2_INDEX: OnceLock<HashMap<&'static str, HistoricalCardSnapshot>>`.
3. Update `patch_label_for_build(hs_build)` and `historical_card_for_build(card_id, hs_build)`:
   - For matches played on Season 14 (`PATCH_36_6_3_BUILD <= hs_build < PATCH_37_2_BUILD`), return `Some("v36.6.3")` / pre-37.2 values (for example: Goldrinn T5 `7/7`, Underrot Spawn `0/2 Taunt`, Tichondrius T5 `4/4`, Manasaber `0/2` Cublings, Echoing Roar `[3 Cost]`).
   - Keep `hs_build < PATCH_36_6_3_BUILD` working for legacy Season 14 pre-36.6.3 matches.
4. Extend `PatchSectionFilter` (`patch_notes.rs:65`) cleanly for Season 15 scale:
   - `All`, `Keywords & Heroes` (`Deities, Heroes, Rules`), `Minions` (`New`, `Returning`, `Changed`, `Removed`), `Timewarped Tavern` (`Minor` & `Major`), `Spells & Trinkets`.
   - Support EN + RU localization on section titles, keyword callouts, hero notes, and card summaries.

### 6.2 Wire Real `hs_build` Divider in `bg-overlay-ui/src/cinder/matches.rs`
- Reuse the preserved `paint_patch_note_row` in `matches.rs` (no fake preview rows!).
- Insert a single real Patch 37.2 divider row automatically in `MatchesView` **only between consecutive real matches where `above.hs_build >= PATCH_37_2_BUILD && below.hs_build > 0 && below.hs_build < PATCH_37_2_BUILD`** (or at the top if `PATCH_37_2_BUILD` is live and user has pre-37.2 history).
- Clicking `"Open patch notes →"` opens `self.patch_notes = Some(PatchNotesState::new(PatchId::V37_2))`.

### 6.3 Patch 37.2 Content Skeleton (Ready to Hydrate on Dec 1)
When `cards_snapshot.json` drops on Dec 1, populate `build_patch_37_2() -> PatchNoteDoc`:
- **Title / Metadata:** `"Battlegrounds Season 15: Warped Empire (37.2)"` · Published `"Dec 1, 2026"` (`version: "37.2"`).
- **Keywords & System Notes (`general_changes`):**
  - New Keywords: **Resilient** (half damage when attacked, rounded up; added to Bonus Keyword pool), **Mission** (one-time goal reward), **Elemental Invocation** (4 stat spells granting temporary Bonus Keywords to Elementals).
  - **Stealth** temporarily rotated out of Bonus Keyword pool.
  - **Timewarped Tavern** returns on Turns 6 & 9 (Trinkets rotate out of base pool).
  - **Deity Rework:** Individual thresholds (**C'Thun = 4**, **Y'Shaarj = 4**, **N'Zoth = 3**); spawns at most recent dead Aberration's position.
  - **`"When you have space in combat"` timing change:** Triggers strictly after all Start of Combat effects resolve (13 listed cards).
- **Hero Updates:** New heroes (`Eternus`, `Vanessa the Ringleader`), `King Mukla` (*Tavern Dish Bananas*), `Zerek`, `Sindragosa`, `Millhouse`, `Murozond`, `Morchie`.
- **Card Diffs (`minion_changes`, `tavern_spell_changes`, `timewarp_changes`, `trinket_changes`):**
  - 23 changed minions (incl. `Sin'dorei Straight Shot`, `Goldrinn`, `Tichondrius`, `Scarlet Survivor`, `Rescue Bot`, `Stone Age Slab`, `Diremuck Forager`, `Hackerfin`, `Surfing Sylvar`, `Hooktusk`, etc.) + 19 returning-with-changes (`Mantid Queen`, `Manasaber`, `Bloodsnout Warlord`, `Thundering Abomination`, `Catacomb Crasher`, `Wizened Captain`, `Efficient Engineer`, `Gentle Djinni`, etc.) + 2 spell changes (`Echoing Roar`, `Sanctify`) + 22 Timewarp changes (`Timewarped Collector`, `Timewarped Goldrinn`, `Timewarped Nalaa`, `Timewarped Nomi`, etc.).
- **Pools (`new_minions` = 66, `returning_minions` = 23, `removed_minions` = 108, plus New/Returning/Removed Tavern Spells, Timewarped Minor/Major, and Trinkets):** Hydrate card IDs & localized names automatically from `cards_snapshot.json` + `cards_snapshot_ruRU.json` (zero manual typos!).

---

## 7. Phase 6 — Verification, Real-Log Audit & Release Rollout

1. **Automated Unit Tests to Add Before Shipping:**
   - `bg-sim-core`: `Resilient` ceil-halving on attack, `Resilient` ignored on own attack, `Resilient` + Divine Shield / Venomous, `Sin'dorei Straight Shot` stripping all Bonus Keywords + multi-hit shield, `DeityKind::NZoth` threshold `3` & death-slot summon, post-SoC space-summon order, `Timewarped Bubblebot` 3-hit shields, `OnAttacked` (`Defense Mechanism`), `OnBonusKeywordGained` (`Desert Duelist`, `Driftaway Djinni`, `Voidtouched Geopriestess`), `OnShieldPreventedDamage` (`Timewarped Hardlight`), `OnExcessSummon` (`Saronite Colossus`), `OnMinionStatGain` (`Timewarped Soldier`), zero trial heap allocations asserted on full Season 15 combat boards.
   - `bg-state-engine`: Season 15 `Resilient` keyword decode, `Eternus` Turn-1 Major Timewarp choice decode, `N'Zoth` counter & `BG37` season tag boundary.
   - `bg-overlay-ui`: `Keyword::Resilient` simulator roundtrip, `RightRail` new mechanic filter fit test, `PatchNotes` `37.2` headless render (EN & RU) + pre-37.2 historical lookup test, `MatchesView` real `hs_build` divider test.
2. **Real-Log Audit (Dec 1 Post-Patch):**
   - Play/collect 3–5 real Season 15 matches covering Timewarp turns, Aberrations/N'Zoth, Resilient boards, and Space-Summons.
   - Run `tavern-trace-bg sim-audit cards_snapshot.json <Power.log>` and inspect `bg-sim-core` accuracy / zero `Missing` surprises.
3. **Mandatory Verification Gate (`AGENTS.md`) & Auto-Update Release:**
   - `cargo fmt --all -- --check`
   - `cargo clippy --locked -p bg-overlay-ui --all-targets -- -D warnings` (plus all CI workspace crates cleanly on Rust `1.95.0`)
   - Full `cargo test --locked` across CI crates (`bg-overlay-ui`, `bg-log-watcher`, `bg-state-engine`, `bg-sim-core`, `bg-storage`, `bg-card-db`)
   - `OPENPROCESS_HITS=0` check & 6 `Partial` entries unpromoted check
   - Warm startup (`< 300 ms`), idle CPU (`0%`), FPS capture parity check
   - Bump workspace version in `Cargo.toml` (e.g. `0.2.0` or `0.1.0-beta.2`), push to `megusto0/cinder-hs` (green `Windows CI`), run `.\package-windows.ps1`, and publish the GitHub Release so existing users receive the one-click auto-update prompt automatically.
