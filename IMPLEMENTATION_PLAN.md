# Battlegrounds Tracker — Complete Gap Audit & Implementation Plan

> **Baseline Date:** 2026-11-24  
> **Reference Blueprint:** `rust_hearthstone_battlegrounds_tracker_architecture_plan (1).md`  
> **Workspace:** `rust-tracker` (`bg-card-db`, `bg-log-watcher`, `bg-state-engine`, `bg-sim-core`, `bg-storage`, `bg-plugin-host`, `bg-overlay-ui`, `bg-cli`, `bg-bench`)  
> **Verified simulator milestone (2026-11-25):** Part I combat simulation parity and verification gate **PASSED** across the workspace.
>
> **Workspace checks:** `cargo fmt --all -- --check` passes, `cargo test --workspace --locked` passes (**148 passed, 0 failed, 0 ignored**, including **6 zero-alloc trial tests**), and `cargo clippy --workspace --all-targets --locked -- -D warnings` passes (**0 warnings**).
>
> **Latest saved-log audit (`audit_saved_logs.txt`, `--iterations 2000`):** **5 logs · 76 fights · 76 checked without unsupported effects: 76 agree, 0 contradictions · 0 fights with unsupported effects · GATE: PASS**.
>
> **Catalog coverage (`sim_coverage.md`):** **6 missing · 353 implemented · 1,422 no_combat_effect** (`0` missing across Shop-pool minions `176`, Buddies `46`, Tavern spells `4`, Anomalies `4`, Quest rewards `13`, Selectable heroes, and Quests; `99/100` Trinkets; `11/16` Hero Powers, with the remaining `6` intentionally kept honest for replay guards/multi-turn scaling).

---

## Executive Summary & Priority Order

The workspace has a strong native Rust foundation (~12k LOC across 9 crates) with working `Power.log` tailing, basic state reconstruction, a zero-allocation Monte Carlo combat core (sub-8 ms for 10,000 trials), SQLite match saving, basic Wasmtime component loading, and an `egui`/`wgpu` dashboard + initial Windows HUD.

However, **two major bodies of work remain**:

1. **Priority 1 — A Proper, Accurate, High-Coverage Combat Simulator (`bg-sim-core` + `bg-state-engine`) [VERIFIED / GATE: PASS]:**
   - Saved-log audit (`audit_saved_logs.txt`, `--iterations 2000`) passes **76 / 76** fights across **5 logs** with **0 contradictions** and **0 fights with unsupported effects** (`GATE: PASS`).
   - Current HearthstoneJSON matrix (`sim_coverage.md`) lists **6 missing**, **353 implemented**, and **1,422 no_combat_effect** (`0` missing across Shop-pool minions `176`, Buddies `46`, Tavern spells `4`, Anomalies `4`, Quest rewards `13`; `99/100` Trinkets; `11/16` Hero Powers, with `6` intentionally kept honest for replay guards/multi-turn scaling).
   - Workspace verification passes: `cargo fmt --all -- --check`, `cargo test --workspace --locked` (**148 passed, 0 failed**), `cargo clippy --workspace --all-targets --locked -- -D warnings` (**0 warnings**), and **6 zero-alloc trial tests**.
2. **Priority 2 — Remaining Architecture Blueprint Features (Non-Simulator Crates):**
   - Full click-through HDT-style overlay (top-center odds pill, passive `GetCursorPos` 8-portrait leaderboard hover popups, aspect-ratio coordinate mapping, live widget layout editor), full 8-tab lazy-spawned Native Almanac (`egui_plot`, virtualized table, dynamic patch-accurate hover cards), WAL + `zstd`/`postcard` split SQLite schema, Shared Pool odds, Active/Banned tribes, Hero/Trinket/Curve helpers, OBS exports, WASM `plugin.toml` + whitelisted HTTPS bridge + SDKs, head-to-head HDT benchmark suite, and `< 18 MB` signed release packaging.

**Execution Strategy:** Complete **Part I (Combat Simulation)** end-to-end first until live Solo & Duos combat odds pass the real-log audit gate at high coverage with zero contradictions and zero hot-loop heap allocations. Then execute **Part II (Blueprint Feature Parity)** crate by crate.

---

## Part I (Priority 1): Proper & Complete Combat Simulation

### 1.1 Current Simulator Status (`sim_coverage.md` Verified Final State)

| Coverage Group (`sim_coverage.md`) | Missing | Implemented | No Combat Effect |
| :--- | ---: | ---: | ---: |
| Shop-pool minions and their golden versions (`606`) | 0 | 176 | 430 |
| Buddies (`228`) | 0 | 46 | 182 |
| Shop-pool Tavern spells (`76`) | 0 | 4 | 72 |
| Hero powers of selectable heroes (`123`) | 5 | 11 | 107 |
| Trinkets (`420`) | 1 | 99 | 320 |
| Anomalies (`112`) | 0 | 4 | 108 |
| Quest rewards (`73`) | 0 | 13 | 60 |
| Selectable heroes (`123`) | 0 | 0 | 123 |
| Quests (`20`) | 0 | 0 | 20 |
| **Total (`1,781`)** | **6** | **353** | **1,422** |

*Remaining 6 intentional `missing` / `Partial support` entries (kept honest for replay guards/multi-turn scaling): Hero powers (`5`: `BG22_HERO_305p` Broodmother, `BG20_HERO_282p` Fragrant Phylactery, `BG22_HERO_000p_Alt` Lock and Load, `BG23_HERO_201p` Tentacular, `TB_BaconShop_HP_069` Wingmen) and Trinkets (`1`: `BG35_MagicItem_732` Soul Fermenter).*

**Validation Gate Rules (must hold on every simulator PR):**
- `cargo test --workspace --locked` and `cargo clippy --workspace --all-targets --locked -- -D warnings`.
- Zero-allocation gate: `full_combat_pipeline_allocates_no_heap_memory_per_trial` in `bg-sim-core/src/fight.rs` must assert **0 heap allocations** per trial.
- Real-log audit gate: `tavern-trace-bg audit-combat` must report **0 contradictions** on gated fights while steadily driving the gated percentage from **20% (14/70) → >90%**.

---

### 1.2 Step 1A — Fix Relevance Classifier False Positives (`tools/combat_relevance.py` & `combat_relevance.tsv`)

Before adding simulation code, eliminate phantom "unsupported" flags caused by recruit-only cards and static stat/keyword enchantments that Hearthstone already baked into logged `ATK`/`HEALTH`/`TAUNT`/`REBORN` tags:

| Category | Card / Enchantment IDs | Why It's a False Positive |
| :--- | :--- | :--- |
| **Audit-Blocking Hero Power (14 fights!)** | `BG28_HERO_400p2` (*Lucky Roll* — Snake Eyes) | Recruit-phase dice roll for gold; no effect once combat starts. |
| **Static Tag/Keyword Enchantments (11 fights!)** | `BG28_520e3` (*Trousers Off* — taunt removed), `BG25_016e2` (*Tauntn't* — no longer has taunt), `BG36_MidGameEffect_000t12e` (*Persisting Horror* — Reborn), `BG36_MidGameEffect_000t7e2` (*Resistance* — +15 Health) | Already reflected in entity `ATK`/`HEALTH`/`TAUNT`/`REBORN` tags at combat start. |
| **Recruit-Only Shop Minions (18 cards)** | `BGDUO_115`/`_G` (*Jumping Jack* — on sell), `BGDUO_117`/`_G` (*Puddle Prancer* — on pass), `BGDUO_700`/`_G` (*Voidpriest Cloner* — on discard pass), `BG26_525`/`_G` (*Imposing Percussionist* — Battlecry hero damage), `BGDUO31_212`/`_G` (*Mantid King* — on team pass), `BG36_206`/`_G` (*Snarky Shark* — on sell), `BG21_004`/`_G` (*Insatiable Ur'zul* — after you play a Demon), `BG26_523`/`_G` (*Tichondrius* — after hero takes damage; combat hero damage ends combat), `BG26_149`/`_G` (*Polarizing Beatboxer* — recruit Magnetize, only combat-relevant if *Assembler Portrait* is present) | Cannot trigger during normal combat; flagging them blocks valid fights. |
| **Recruit-Only Buddies & Trinkets** | `TB_BaconShop_HERO_34_Buddy`/`_G` (*Weebomination* — end of turn), `BG20_HERO_301_Buddy`/`_G` (*Nightmare Ectoplasm* — Mutanus Devour in recruit), `TB_BaconShop_HERO_15_Buddy`/`_G` (*Karl the Lost* — after HP), `BG26_HERO_102_Buddy`/`_G` (*Solemn Serenader* — after HP), `TB_BaconShop_HERO_60_Buddy`/`_G` (*Crimson Hand Centurion* — Verdant Spheres in recruit), `BG32_MagicItem_204` (*Kel'Thuzad Portrait* — outside combat), `BG36_MagicItem_417` (*Makeshift Master* — outside combat), `BG30_MagicItem_541` (*Nether Pendant* — outside combat), `BG32_MagicItem_276` (*Enigmatic Headstone* — end of turn), `BGDUO_MagicItem_004` (*Charm of Generosity* — on pass), `BG35_MagicItem_433` (*Vinespeaker Portrait* — recruit scaling), `BG36_MagicItem_801` (*Consuming Claw* — recruit consume), `BG36_MagicItem_362` (*Cyclist Portrait* — permanent stats after combat), `BG35_MagicItem_300`/`t` (*Copper Coil* — recruit Magnetize), `BG30_MagicItem_709`/`t` (*Electromagnetic Device* — recruit Magnetize) | Recruit-phase / post-combat-only text misclassified as active combat effects. |

- **Deliverable:** Refine `tools/combat_relevance.py` heuristics (handle "outside combat", "when you sell", "after you play", "after your team Passes", "at the end of your turn", static stat/keyword removal enchantments), regenerate `bg-sim-core/data/combat_relevance.tsv` and `sim_coverage.md`, and verify audit coverage jumps immediately.

---

### 1.3 Step 1B — Core Engine & Pipeline Architecture Upgrades (`bg-sim-core` + `bg-state-engine`)

Implement all missing generic data structures and combat phase hooks **before** writing individual card batches. Every struct inside `fight.rs` must remain `Copy` and stack-allocated (0 heap allocations per trial).

#### 1. Data Model Upgrades (`bg-sim-core/src/lib.rs`, `fight.rs`, `bg-state-engine/src/lib.rs`)
- [ ] **Stack-Allocated Hand (`[HandUnit; 10]` + `hand_len: u8`) on `Board`:**
  - **In progress.** `Board` uses a fixed `[Unit; 10]` from the observed hand. Hidden cards and remaining card-specific hand interactions still need coverage.
  - Populate from `SideSnapshot.hand` in `observed.rs` (stats, tribes, card ID, golden flag, keywords).
  - Required for *Diremuck Forager*, *Deathly Striker*, *Crocheted Sungill*, *Costume Enthusiast*, *Choral Mrrrglr*, *Flighty Scout*, *The Shadow of Doubt*, *Titanic Guardian*.
- [ ] **Multi-Deathrattle / Enchantment-Granted Deathrattle Support per `Unit`:**
  - Replace single `deathrattle: Option<NonZeroUsize>` + hardcoded `fragrant_phylactery: bool` with a compact fixed stack array per `Unit` (e.g., `deathrattles: [Option<NonZeroUsize>; 4]` + overflow table or flat `DeathrattleSlot` ring) so native Deathrattles + enchantment Deathrattles (*Offensive Sacrifice*, *Defensive Sacrifice*, *Golemancy*, *Fragrant Phylactery*, *Hoggy Bank*, *Jarred Frostling*, *Powder Keg*, *Rusty Trident*, *Sky Golem Portrait*) + copied Deathrattles (*Fish of N'Zoth*, *Piloted Whirl-O-Tron*, *Stitched Salvager*) stack cleanly in exact trigger order.
  - Allow dynamic tokens summoned in combat (e.g., *Hoarding Hyena* → *Tasty Lobster*) to carry their own Deathrattle indices.
- [ ] **Missing Combat Keywords & Multi-Hit Divine Shield:**
  - [x] Implement `Keyword::ImmuneWhileAttacking` for native sources, Invulnerability, and the one-attack protection from regular and golden *Eclipsion Illidari*. The engine skips retaliation, including Venomous and Divine Shield loss, without changing defense.
  - [ ] Verify an archived or live replay where a combat snapshot already contains *Darkened Heart* (`TB_BaconShop_HERO_08_Buddy_e`). Its transient state still produces an unsupported-effect warning.
  - [x] Model the three hits from the captured *Toreth's Blessing* enchantment (`BG36_MidGameEffect_000t15e`). The three-hit shield regression passes.
  - [x] Decode **untagged Cleave** in `observed.rs` for both versions of *Blade Collector* (`BG26_817` / `BG26_817_G`).
- [ ] **Missing Persistent & Combat-Scoped Scaling Counters on `Fighter` / `Board`:**
  - `beetle_attack_bonus: u32`, `beetle_health_bonus: u32` (read from player/enchantment script tags; updated mid-combat by *Turquoise Skitterer* & *Ravaging Scorpid*).
  - `deathrattles_triggered: u32` (for *Falling Sky Golem* & *Death's Embrace* live mid-combat scaling).
  - `spells_cast_this_game: u32` & `tavern_spells_cast_this_game: u32` (for *Showy Cyclist*, *Faceless Converter*, *Dazzling Dagger*).
  - `tasty_lobster_bonus: (u32, u32)` (for *Tasty Lobster* & *Hoarding Hyena* dynamic scaling).
  - `sanlayn_scribe_deaths: u32` (team-wide counter for Duos *San'layn Scribe*).
  - `beast_combat_aura: (i32, i32)` (dynamic combat aura for *Goldrinn* & *Humming Bird* — applies to both living and newly summoned Beasts!).
  - `mechs_died_this_combat: u16`, `friendly_died_this_combat: u16` (for *Elementium Squirrel Bomb*, *Rot Hide Gnoll*).
  - `first_dead_mech: Option<Unit>`, `first_dead_demon: Option<Unit>`, `soul_fermenter_stored: [Option<Unit>; 3]` (for *Boom Controller*, *S'Thara Sticker*, *Soul Fermenter*).
  - `deathly_phylactery_charges: u8` (doubles **only the first** Deathrattle per combat, not all Deathrattles!).
  - `in_combat_summon_buff` / per-combat scaling trackers (*Lurking Leviathan*, *All-Purpose Kibble*, *Fang Anklet*, *Tumbling Disaster*, *The Last One Standing*, *Broodmother*).

#### 2. Missing Generic Combat Event Hooks (`bg-sim-core/src/fight.rs`)
Wire clean, zero-allocation hook dispatchers into the deterministic combat pipeline:
- [ ] **`on_summon` / `after_summon` + `on_summon_overflow`:** Fires whenever any unit enters a board in combat (Deathrattle, Rally, Avenge, Reborn, Hero Power, Deity). Handles *Banana Slamma*, *Slamma Sticker*, *Lurking Leviathan*, *Stalwart Kodo* (max 3/combat), *Tamuzo*, *Baby Y'Shaarj*, *Many Whelps*, *Bassgill Portrait*, *Blingtron's Sunglasses*, *Fang Anklet*, *Mama Bear Sticker*, *Reinforced Shield* (max 5/combat), *Twin Sky Lanterns*, *Tumbling Disaster*, and *Mug of the Sire* (when `board.len == MAX_BOARD_SIZE`).
- [ ] **`on_reborn`:** Fires immediately after a Reborn unit spawns (with reference to the reborn unit and its attack). Handles *Snazzy Phantom*, *Barrier Banshee*, *Arfus*, *Deathtouch Apple* (max 3/turn), *Deathwhisper Sticker*, *Funeral Wreath*.
- [ ] **`on_friendly_attack` (before strike) & `after_friendly_attack` (after strike) & `on_attacked`:** Distinct from self-`Rally`! Handles *Prodigious Tusker*, *Roaring Recruiter*, *Cage Gnawer*, *Deathstrider*, *Ravaging Scorpid*, *De-volition-ist*, *All-Purpose Kibble*, *Ceremonial Sword*, *Faerie Dragon Scale* (max 3), *Jar o' Gems*, *Lionfish Portrait*, *Volatile Venom*, *Eclipsion Illidari*, and *Wandering Treant* (when a friendly Taunt is attacked).
- [ ] **`on_lose_divine_shield`:** Fires when `shield_hits` transitions `1 → 0`. Handles *Hopebringer*, *Divine Signet*, *Mechagon Adapter* (max 3).
- [ ] **`on_blood_gem_played`:** Fires whenever a Blood Gem is applied to a unit during combat. Handles *Geomagus Roogug*, *Conductor Portrait*, *Scrapsmith Portrait*.
- [ ] **`on_deathrattle_triggered`:** Fires once per Deathrattle execution (respecting Titus/Echoes/Phylactery repeats). Handles *Falling Sky Golem*, *Death's Embrace*, *Blood Amulet*, *Thornspike Pauldron*, *Unholy Sanctum*, and *Deathly Phylactery* charge consumption.
- [ ] **`on_friendly_death` & `on_last_minion_dies`:** Fires per friendly death and when `board.len` reaches `0` (before combat ends!). Handles *Rot Hide Gnoll*, *Monstrosity*, *Shadowy Construct* (1/2 per combat), *Alliance Keychain* (first death), *Blood Golem Sticker*, *Eternal Portrait*, *Ritual Dagger*, *Fish of N'Zoth* (copies dead friendly Deathrattles), *S'Thara Sticker*, *Soul Fermenter*.
- [ ] **`on_damage_dealt` / `on_damage_taken` / `on_overkill` / `on_attack_threshold`:**
  - **Bug Fix in `hit()` (`fight.rs:1405`):** Currently `Venomous`/`Poisonous` sets `damage = target.health`! Fix to deal actual `source.attack` damage and track a separate `lethal_hit: bool` flag so excess damage (*Wildfire Elemental*) and damage-taken triggers (*Tiger Carving*, *Devout Hellcaller*) remain exact.
  - Add *Wildfire Elemental* excess damage transfer (1 neighbor normal, both neighbors golden).
  - Add *Scarlet Survivor* dynamic check whenever its Attack reaches `>= 6` during combat.
- [ ] **`on_stats_gained` / `on_spell_cast_in_combat` / `on_card_added_to_hand`:** Handles *Sinestra*, *Tentacle of C'Thun*, *Mishmash*, *Titanic Guardian*, *Bewitched Ribbon*, *Tide Raiser Portrait*, *The Shadow of Doubt*, *Cutthroat K'Thir*, *Harbinger Aph'lass*, *Mindbender Ghur'sha*.
- [ ] **Generic "When You Have Space" Queue (`on_board_space_available`):** Generalize the hardcoded `summon_tentacle()` check in `fight.rs` into a prioritized stack queue of pending space-triggered summons (*Tentacular*, *Boon of Beetles*, *Diremuck Forager*, *Frostwolf Fervor*, *Stormpike Strength*, *Lock and Load*, *Rapid Reanimation*, *Automaton Portrait*, *Crocheted Sungill*, *Twin Sky Lanterns*, *Stable Amalgamation*).

#### 3. Combat Semantics, Pre-Combat Capture & Live Duos Fixes
- [ ] **Simultaneous Two-Board Death Resolution (`settle_deaths`):**
  - [x] Capture both sides' deaths in fixed-size waves before resolving any triggers. Preserve each minion's position relative to survivors and its killer. Resolve both sides' Deathrattles and Avenge before either side's Reborn. Deaths caused during resolution enter a new wave.
  - [x] Regression: a defending minion destroyed by Leeroy during a death wave summons its token in the next wave, after the original defender's Fragrant Phylactery resolves.
  - [ ] Verify exact cross-side priority and interactions such as Deity awakening and copied Deathrattles against versioned game traces. The engine currently processes the attacking side first.
- [ ] **True Start-of-Combat Simulation (`Combat.start` at `STEP=MAIN_START`):**
  - Currently `observed::estimate()` simulates from `Combat.snapshot` (first logged attack), meaning Start-of-Combat animations/triggers have already fired (which delays odds and breaks `Wingmen`, `Heroic Broodmother`, `Righteous Charge`, `Ship in a Bottle`, `Stitched Salvager`, `Soul Fermenter`, `Rapid Reanimation`, `Jaws of Death`, `Valdrakken Wind Chimes`, `Promo Portrait`, `Herald Sticker`, `Rylak Portrait`).
  - Support simulating directly from `Combat.start` when all opening effects are supported, while retaining first-attack fallback when a replay starts mid-fight.
  - **Wingmen replay evidence:** The November 13 saved log contains two Wingmen triggers with a `SETASIDE` power entity. The `TB_BaconShop_HP_069e` enchantments identify their recipients with `ATTACHED` and the triggering power with `CREATOR`. The seven-minion example records both edge buffs before the nested attack. This supports attribution from the combat trace when an in-play power entity is absent.
  - [x] Attribute Wingmen at the first attack by verifying the trigger, the creator and recipient of each new edge enchantment, and the expected stat changes. The November 13 log admits both Wingmen fights into the contradiction gate. Keep a warning for uncovered opening interactions and snapshots that lack confirmation.
  - Wire full Start-of-Combat phase ordering: `Anomalies` → `Hero Powers` → `Quest Rewards` → `Trinkets` → `Minions` (alternating by larger board / coin flip, respecting *Valdrakken Wind Chimes* / *Promo Portrait* multipliers).
- [ ] **Live Duos Combat Capture & Simulation:**
  - Extend `DuoWarband` in `bg-sim-core/src/lib.rs` to carry `deity: Option<Deity>` and `effects: CombatEffects` (currently missing!).
  - Extend `bg-state-engine` to capture all 4 Duos warbands + team health + teammate handoff events from `Power.log`.
  - Add `observed::estimate_duos()` and wire live Duos odds into `bg-overlay-ui/src/combat_odds.rs`.
  - Validate against real recorded Duos `Power.log` files (currently untested on live Duos logs).
- [ ] **Complete Old God / Deity Coverage:**
  - `observed.rs` currently models only `C'Thun` (`130610`/`134633`) and `Y'Shaarj` (`132532`/`134634`) and errors if Aberrations died before the first attack. Add remaining `BG_OldGod` Deities (e.g., *N'Zoth*, *Yogg-Saron* if active in Season 36) and capture pre-first-attack Aberration deaths from `Combat.start`.

---

### 1.4 Step 1C — Complete Unsupported Simulation Catalog (Implementation Batches)

Every single unsupported/partial item from `audit_saved_logs.txt` and `sim_coverage.md` is mapped into prioritized mechanic batches below.

#### Batch 0 — Immediate Real-Log Audit Blockers (`audit_saved_logs.txt`)
Implementing Batch 0 (plus Step 1A classifier fixes) unlocks the vast majority of the 56 currently blocked real-world fights:

| Priority | Source | Card ID(s) | Name | Fights Blocked | Required Mechanic / Fix |
| :--- | :--- | :--- | :--- | ---: | :--- |
| P0 | Minion | `BG36_515`, `BG36_515_G` | **Snazzy Phantom** | 15 | `on_reborn`: give stats equal to reborn unit's Attack (2× golden) to right-most Undead. |
| P0 | Trinket | `BG30_MagicItem_700` | **Deathly Phylactery** | 15 | First Deathrattle each combat triggers an extra time (`deathly_phylactery_charges`). |
| P0 | Minion | `BG35_602`, `BG35_602_G` | **Lurking Leviathan** | 10 | `on_summon` (Beast): give +3/+6 Attack (scaled by logged script counter) & increment counter. |
| P0 | Minion (Partial) | `BG33_886`, `BG33_883`, `BG20_104`, `BG33_885` (+ `_G`) | **Blood Gem Rally Suite** (*Tusked Camper*, *Razorfen Vineweaver*, *Bonker*, *Sanguine Refiner*) | 16 | Fix `bg-state-engine` extraction of opposing player's Blood Gem Attack/Health tags when absent on hero entity. |
| P0 | Mid-Game Ench. | `BG36_MidGameEffect_000te2` | **Offensive Sacrifice** | 5 | Enchantment DR: give dying minion's Attack to another random friendly minion. |
| P0 | Mid-Game Ench. | `BG36_MidGameEffect_000t29e`, `...t29te` | **Death's Embrace** | 5 | Aura/trigger: +1/+1 (or +2/+2) per Deathrattle triggered this game; update live on `on_deathrattle_triggered`. |
| P0 | Minion | `BG36_514`, `BG36_514_G` | **Barrier Banshee** | 4 | `on_reborn`: gain Divine Shield and +8/+8 (+16/+16 golden). |
| P0 | Trinket + Minion | `BG30_MagicItem_540`, `BG26_802`, `BG26_802_G` | **Slamma Sticker** & **Banana Slamma** | 6 | `on_summon` (Beast): double (or triple) summoned Beast's Attack. |
| P0 | Mid-Game Ench. | `BG36_MidGameEffect_000t61e` | **Golemancy** | 3 | Enchantment DR: summon a Golem with dying minion's max stats. |
| P0 | Minion | `BG31_835`, `BG31_835_G` | **Deathly Striker** | 5 | Avenge (4): add random Undead to hand; DR: summon it/them from hand for this combat. |
| P0 | Minion (Partial) | `BG25_009`, `BG34_403` (+ `_G`) | **Eternal Summoner** & **Eternal Tycoon** | 5 | Fix missing opposing `BG25_008pe` counter extraction + Tycoon Deathrattle/Avenge tag audit. |
| P0 | Minion | `BG31_809`, `BG31_809_G` | **Turquoise Skitterer** | 3 | DR: Beetles gain +5/+5 (+10/+10) this game; summon 1 (or 2) Beetle(s). |
| P0 | Minion | `BG33_430`, `BG33_430_G` | **Prodigious Tusker** | 3 | `on_friendly_attack` (other): play 1 (or 2) Blood Gem(s) on attacker. |
| P0 | Secret / Spell | `BG28_603` | **Boon of Beetles** | 3 | `on_board_space_available`: summon two Taunt Beetles (using Beetle scaling). |
| P0 | Minion (Bug) | `BG25_010` | **Handless Forsaken** | 3 | Fix spurious `Aura` unsupported warning (attached Undead army aura tag on minion). |
| P0 | Mid-Game Ench. | `BG36_MidGameEffect_000t15e` | **Toreth's Blessing** | 2 | Multi-hit Divine Shield (`shield_hits = 3`). |
| P0 | Hero Power | `TB_BaconShop_HP_069` | **Wingmen** | 0 in the saved Solo corpus | Both archived openings pass with trigger and enchantment evidence. Unverified opening interactions still warn. |
| P0 | Minion | `BG36_208`, `BG36_208_G` | **Deathstrider** | 2 | `after_friendly_attack` (Rally minion): trigger left-most friendly Deathrattle (2× golden). |
| P0 | Trinket | `BG35_MagicItem_732` | **Soul Fermenter** | 2 | Start of Combat: destroy 3 left-most minions; `on_last_minion_dies`: resummon them. |
| P0 | Mid-Game Ench. | `BG36_MidGameEffect_000t16e` | **Jaws of Death** | 1 | Start of Combat: trigger attached minion's Deathrattles. |
| P0 | Mid-Game Ench. | `BG36_MidGameEffect_000t2e2` | **Defensive Sacrifice** | 1 | Enchantment DR: give dying minion's max Health to another friendly minion. |

---

#### Batch 1 — Remaining Shop-Pool Minions (All 100 Missing + 41 Partial)

*Note: Recruit-only false positives (18 cards) are resolved in Step 1A. Every genuinely combat-active missing & partial shop-pool minion is grouped below:*

- **1.1 Beetle Archetype (8 cards):**
  - `BG31_801` / `BG31_801_G` (**Forest Rover**) — DR: summon 1/2 Beetle(s) with player's Beetle scaling.
  - `BG31_803` / `BG31_803_G` (**Buzzing Vermin**, *partial*) — Taunt + DR: summon 1/2 Beetle(s) using player's Beetle scaling (currently hardcoded 2/2, missing scaling + coverage mark).
  - `BG31_809` / `BG31_809_G` (**Turquoise Skitterer**) — DR: Beetles +5/+5 (+10/+10), summon 1/2 Beetle(s).
  - `BG36_209` / `BG36_209_G` (**Ravaging Scorpid**) — After friendly minion attacks: Beetles +4/+4 (+8/+8); DR: summon 1/2 Beetle(s).
- **1.2 Reborn & Undead Scaling (18 cards):**
  - `BG36_514` / `BG36_514_G` (**Barrier Banshee**) — After friendly Reborn: gain Divine Shield and +8/+8 (+16/+16).
  - `BG36_515` / `BG36_515_G` (**Snazzy Phantom**) — After friendly Reborn: give reborn minion's Attack (2×) as stats to right-most Undead.
  - `BG25_013` / `BG25_013_G` (**Rot Hide Gnoll**) — Aura: +1 (+2) Attack per friendly minion that died this combat.
  - `BGDUO31_208` / `BGDUO31_208_G` (**San'layn Scribe**) — Aura + InvisibleDR: +4/+4 (+8/+8) per team San'layn Scribe dead this game.
  - `BG31_835` / `BG31_835_G` (**Deathly Striker**) — Avenge (4): add 1/2 random Undead to hand; DR: summon it/them from hand for combat.
  - `BG25_008` / `BG25_008_G` (**Eternal Knight**, *partial*), `BG25_009` / `BG25_009_G` (**Eternal Summoner**, *partial*), `BG34_403` / `BG34_403_G` (**Eternal Tycoon**, *partial*) — Promote from `partial` to `implemented` by ensuring reliable `BG25_008pe` extraction for both sides and verifying Reborn/summon interaction tests.
  - `BG25_022` / `BG25_022_G` (**Scarlet Skull**, *partial*), `BG28_309` / `BG28_309_G` (**Mummifier**, *partial*), `BG34_690` / `BG34_690_G` (**Plaguerunner**, *partial*) — Promote from `partial` to `implemented` after verifying tribe-targeted DRs & replay logs.
- **1.3 Beast Summon, Attack & Deathrattle Synergy (14 cards):**
  - `BG26_805` / `BG26_805_G` (**Humming Bird**) — Start of Combat: for rest of combat, Beasts have +1 (+2) Attack (dynamic combat aura for future summons).
  - `BGS_018` / `TB_BaconUps_085` (**Goldrinn, the Great Wolf**) — DR: Beasts have +7/+7 (+14/+14) for rest of combat (dynamic combat aura).
  - `BG26_802` / `BG26_802_G` (**Banana Slamma**) — After you summon a Beast in combat, double (triple) its Attack.
  - `BG35_602` / `BG35_602_G` (**Lurking Leviathan**) — Whenever you summon a Beast, give it +3 (+6) Attack (scaled) and improve.
  - `BG36_211` / `BG36_211_G` (**Cage Gnawer**) — Whenever a friendly Beast attacks, give your Beasts +2/+1 (+4/+2).
  - `BG36_202` / `BG36_202_G` (**Tasty Lobster**) — DR: give random friendly Beast +2/+1 (+4/+2) scaled by Lobster improvement counter; improve future Tasty Lobsters.
  - `BG36_210` / `BG36_210_G` (**Hoarding Hyena**) — Rally: summon a (Golden) Tasty Lobster *with its active Deathrattle & scaling attached*.
  - `BG36_208` / `BG36_208_G` (**Deathstrider**) — After a friendly Rally minion attacks, trigger left-most Deathrattle (2× golden).
- **1.4 On-Attack, Cleave, Overkill, & Damage Triggers (14 cards):**
  - `BG26_817` / `BG26_817_G` (**Blade Collector**) — Untagged Cleave (map explicitly to `Keyword::Cleave`).
  - `BGS_126` / `TB_BaconUps_166` (**Wildfire Elemental**) — After attacking & killing, deal excess damage to 1 (or both) adjacent enemy minion(s).
  - `BG33_430` / `BG33_430_G` (**Prodigious Tusker**) — Whenever another friendly minion attacks, play 1 (or 2) Blood Gem(s) on it.
  - `BG29_816` / `BG29_816_G` (**Roaring Recruiter**) — Whenever another friendly Dragon attacks, give it +3/+1 (+6/+2).
  - `BG36_102` / `BG36_102_G` (**De-volition-ist**) — After this attacks, deal damage equal to its Attack (2× golden) to highest-Health enemy minion.
  - `BG33_155` / `BG33_155_G` (**Devout Hellcaller**) — After another friendly Demon deals damage, gain +2/+2 (+4/+4).
  - `BG35_814` / `BG35_814_G` (**Scarlet Survivor**) — Once this reaches 6 Attack (including mid-combat buffs!), gain Divine Shield; also update `sim_coverage.md` (currently marked `missing` despite partial rule in `rules.rs`).
- **1.5 Rally, Blood Gem & Divine Shield Chains (26 cards):**
  - `BG28_583` / `BG28_583_G` (**Geomagus Roogug**, *partial*) — Whenever a Blood Gem is played on this, play 1 (or 2) Blood Gem(s) on a different friendly minion.
  - `BG36_241` / `BG36_241_G` (**Crimson Vindicator**, *partial*) — Rule exists (`MightyDragonbreath`), promote to `implemented` and verify coverage/spell-buff interaction.
  - `BG36_333` / `BG36_333_G` (**Jailbird Juggernaut**) — Rally: summon a Golem with this minion's stats (2× golden) to attack the target *first* (before Juggernaut strikes!).
  - `BG34_320` / `BG34_320_G` (**The Last One Standing**) — Rally: give a friendly minion of each tribe +10/+10 (scaled) and improve (twice golden).
  - `BG34_925` / `BG34_925_G` (**Seafloor Recruiter**) — Rally: cast *Chef's Choice* on minion to the right (adds random same-tribe minion to hand — affects hand-size/hand-trigger cards).
  - `BG33_886`/`_G` (*Tusked Camper*), `BG20_104`/`_G` (*Bonker*), `BG33_883`/`_G` (*Razorfen Vineweaver*), `BG33_885`/`_G` (*Sanguine Refiner*), `BG33_318`/`_G` (*Bile Spitter*), `BG34_405`/`_G` (*Relentless Deflector*), `BGS_040`/`TB_BaconUps_154` (*Nadina the Red*) — Complete replay validation & promote from `partial` → `implemented`.
  - `BG36_849` / `BG36_849_G` (**Heroic Broodmother**, *partial*) — Start of Combat: attack immediately (2× golden) + Rally: gain Divine Shield (needs `Combat.start` replay support).
- **1.6 Start of Combat, Hand, Deity, Random Summons & High-Tier Carries (34 cards):**
  - `BG26_963` / `BG26_963_G` (**Electric Synthesizer**) — Start of Combat: give other Dragons +1/+1 (+2/+2).
  - `BG27_556` / `BG27_556_G` (**Diremuck Forager**) — Start of Combat: when you have space, summon 1 (or 2) highest-Attack Murloc(s) from hand for combat.
  - `BG34_142_G` (**Costume Enthusiast** golden, *partial*) — Fix classification so golden matches non-golden (`applied before first attack` / Start of Combat hand stat gain).
  - `BG36_364` / `BG36_364_G` (**Hopebringer**) — Start of Combat: give minions +4/+3 (+8/+6), improves after friendly minion loses Divine Shield.
  - `BG31_999` / `BG31_999_G` (**Stitched Salvager**) — Start of Combat: destroy left minion (adjacent golden); DR: summon exact copy/copies (except Stitched Salvager).
  - `BG34_322` / `BG34_322_G` (**Stalwart Kodo**) — After you summon a different minion in combat (3×/combat), give it 2× (3×) this minion's max stats.
  - `BG35_342` / `BG35_342_G` (**Falling Sky Golem**, *partial*) — Aura: +4/+2 (+8/+4) per Deathrattle triggered this game (live mid-combat updates!).
  - `BGS_008` / `TB_BaconUps_057` (**Ghastcoiler**) — DR: summon 2 (4 golden) random Deathrattle minions from active lobby pool.
  - `BG31_925` / `BG31_925_G` (**Showy Cyclist**) — DR: give all friendly Naga +2/+1 (+4/+2) scaled by spells cast this game ÷ 3.
  - `BG36_113` / `BG36_113_G` (**Drifting Sacrifice**, *partial*) — Reborn + DR: give your Deity +2/+1 (+4/+2).
  - `BG36_318` / `BG36_318_G` (**Faceless Converter**) — DR: give your Deity +2/+1 (+4/+2) improved by Tavern spells cast this game.
  - `BGDUO_701` / `BGDUO_701_G` (**C'Thrax Wrecker**) — DR & Rally: give your team's Deities +4/+4 (+8/+8).
  - `BG36_109` / `BG36_109_G` (**The Shadow of Doubt**) — Whenever a card is added to your hand in combat, give your Deity +4/+5 (+8/+10).
  - `BG36_106`/`_G` (*Cutthroat K'Thir*), `BGFYM_005`/`_G` (*Harbinger Aph'lass*), `BG36_097`/`_G` (*Mindbender Ghur'sha*) — Combat discard triggers (only fire if a combat discard source exists; otherwise no-op in combat).
  - `BGS_041` / `TB_BaconUps_109` (**Kalecgos, Arcane Aspect**) — Combat Battlecry trigger (fires only with *Battle Horn* / *Rylak* combat Battlecries).
  - `BGDUO_112` / `BGDUO_112_G` (**Grave Narrator**), `BGDUO31_203` / `BGDUO31_203_G` (**Shifty Snake**) — Duos Avenge/DR card generation into teammate's hand (affects hand-size/hand-summon synergies in Duos reserve fight).

---

#### Batch 2 — Tavern Spells (1 Missing) & Hero Powers (9 Missing)

- **Tavern Spell (1):**
  - `BG28_603` (**Boon of Beetles**) — Secret: when you have space in combat, summon two Taunt Beetles (with Beetle scaling).
- **Hero Powers (9):**
  - `TB_BaconShop_HP_105` (**Avatar of N'Zoth**) — Fish of N'Zoth (`TB_BaconShop_HP_105t`) copies all friendly Deathrattles triggered in combat.
  - `BG22_HERO_305p` (**Broodmother** — Onyxia) — Avenge (4): summon a 1/1 (+scaling) Whelp that attacks immediately, improve by +1/+1.
  - `BG20_HERO_282p` (**Fragrant Phylactery** — Tamsin) — Already implemented in engine; finish `Combat.start` + replay validation so it exits `missing`/`partial`.
  - `BG22_HERO_002p` (**Frostwolf Fervor** — Drek'Thar) — When you have space in combat (Turn 7+), summon a copy of highest-Attack minion.
  - `BG22_HERO_003p` (**Stormpike Strength** — Vanndar) — When you have space in combat (Turn 7+), summon a copy of highest-Health minion.
  - `BG22_HERO_000p_Alt` (**Lock and Load** — Tavish) — When you have space next combat, fire stored Tavern minion at random enemy minion.
  - `BG25_HERO_103p` (**Rapid Reanimation** — Teron Gorefiend) — Start of Combat: destroy chosen friendly minion; when you have space, resummon an exact copy.
  - `BG23_HERO_201p` (**Tentacular** — Ozumat) — Engine supports pending Tentacle; finish replay handling when board is not full or summon already occurred.
  - `TB_BaconShop_HP_069` (**Wingmen** — Illidan) — Pre-combat engine support and conditional replay verification are implemented. Verify interactions with other opening effects and replays missing the first attack's trigger.

---

#### Batch 3 — Quest Rewards (7 Missing) & Anomalies

- **Quest Rewards (7):**
  - `BG27_Reward_502` (**Boom Squad**) — Avenge (3): deal 10 damage to highest-Health enemy minion.
  - `BG33_Reward_003` (**Righteous Charge**) — Start of Combat: left-most minion gains Divine Shield and attacks immediately.
  - `BG24_Reward_113` (**Ritual Dagger**) — After a friendly Deathrattle minion dies, give it +5/+5 permanently (matters if Reborn / resummoned!).
  - `BG28_Reward_518` (**Stable Amalgamation**) — Avenge (7): when you have space, summon a 50/50 Amalgam.
  - `BG24_Reward_125` (**The Smoking Gun**) — Static aura: your minions have +4 Attack (verify whether already in logged `ATK` + applies to summons!).
  - `BG28_Reward_505` (**Tumbling Disaster**) — Whenever you summon a minion in combat, give it +4/+4 (+scaled); Avenge (4): improve permanently.
  - `BG24_Reward_364` (**Volatile Venom**) — Your minions have +7/+7; after they attack, they die.
- **Anomalies:** `BG27_Anomaly_802` (*Echoes of Argus*), `BG27_Anomaly_006` (*Curse of Aggramar*), `BG27_Anomaly_726` (*Blessed or Blighted?*), `BG27_Anomaly_560` (*Anomalous Twin*) are implemented; verify Start-of-Combat ordering for all `applied before first attack` anomalies when simulating from `Combat.start`.

---

#### Batch 4 — Trinkets (All 92 Missing, Grouped by Mechanic Hook)

*(12 recruit-only trinkets from this list move to `no_combat_effect` in Step 1A; the remaining ~80 combat trinkets map cleanly onto Step 1B's generic hooks):*

1. **Static & Scaling Combat Auras (10):**
   - `BG30_MagicItem_989` / `t` (*Artisanal Urn* — Undead +3/+20 Atk), `BG30_MagicItem_880` / `t` (*Feral Talisman* — minions +2/+1 / +8/+5), `BG30_MagicItem_843t` (*Horde Keychain* — Tier ≤3 +7/+5), `BG32_MagicItem_934` (*Dazzling Dagger* — +1 Atk per 4 spells), `BG36_MagicItem_403` / `t` (*Hammer of Twilight* — +1 Atk / +2/+1 per discard), `BG30_MagicItem_921` (*Flagbearer Portrait* — Sky Pirates +6 Atk), `BG35_MagicItem_701` (*Fang Anklet* — SoC Beasts +1/+1, improves on Beast summon).
2. **Avenge Trinkets (10):**
   - `BG32_MagicItem_415` (*Battle Horn* — Avenge 2: trigger friendly Battlecry), `BG32_MagicItem_860` / `t` (*Beetle Band* — Avenge 5/8: summon 1/2 Taunt Beetle(s)), `BG32_MagicItem_864` / `t` (*Bird Feeder* — Avenge 2: minions +1/+1 / +4/+4), `BG35_MagicItem_849` (*Cloud Serpent Horn* — Avenge 3: right-most Atk to another Dragon), `BG30_MagicItem_864` (*Gilnean Thorned Rose* — Avenge 3: minions +4/+5 & deal 1 dmg), `BG30_MagicItem_410` / `t2` (*Quilligraphy Set* — Avenge 3/4: Blood Gems +0/+1 / +1/+1), `BG30_MagicItem_437` (*Staff of the Scourge* — Avenge 5: give random Undead Reborn).
3. **On-Attack / After-Attack Trinkets (5):**
   - `BG32_MagicItem_200` (*All-Purpose Kibble* — Beast attacks: +4 Atk & improve), `BG30_MagicItem_925` (*Ceremonial Sword* — minion attacks: +4 Atk), `BG32_MagicItem_363` (*Faerie Dragon Scale* — Dragon attacks: gain Divine Shield, 3×), `BG30_MagicItem_546` (*Jar o' Gems* — Quilboar attacks: play Blood Gem on all Quilboar), `BG36_MagicItem_201` (*Lionfish Portrait* — Beast attacks: +4/+2).
4. **On-Summon, Overflow & Space-Available Trinkets (14):**
   - `BG30_MagicItem_303` (*Automaton Portrait* — SoC/space: summon Ancestral Automaton), `BG32_MagicItem_301` (*Bassgill Portrait* — summon Murloc: Divine Shield), `BG30_MagicItem_978` (*Blingtron's Sunglasses* — summon Mech: give friendly Mech Divine Shield), `BG32_MagicItem_960` (*Crocheted Sungill* — SoC: +4/+4 highest-HP in hand; space: summon it), `BG35_MagicItem_871` (*Mama Bear Sticker* — summon Beast: +7/+7), `BG30_MagicItem_438t` (*Mug of the Sire* — summon overflow: minions +5 Atk), `BG30_MagicItem_886` (*Reinforced Shield* — summon minion: Divine Shield, 5×), `BG30_MagicItem_540` (*Slamma Sticker* — summon Beast: double Attack), `BG30_MagicItem_822` / `t2` (*Twin Sky Lanterns* — space: summon 1/2 copy/copies of first minion summoned), `BG36_MagicItem_416` (*Evil Experiment* — after Deity awakens: give it Reborn), `BG35_MagicItem_713` (*Trusty Crowbar* — get a Pirate: left-most +20/+20), `BG35_MagicItem_156` (*Flaming Portrait* — Flaming Enforcer affects neighbors), `BG36_MagicItem_203` (*Dragon Skull* — Battlecry triggered: left/right-most +5/+5).
5. **On-Reborn, On-Death & Last-Minion-Dies Trinkets (13):**
   - `BG30_MagicItem_433` / `t` (*Alliance Keychain* — first death: give max stats to 1/2 random allies), `BG30_MagicItem_442` (*Blood Golem Sticker* — Quilboar dies: summon Golem with its Blood Gem stats), `BG30_MagicItem_440` (*Boom Controller* — space: summon exact copy of first dead Mech), `BG35_MagicItem_731` (*Deathtouch Apple* — Undead Reborn: give it Reborn, 3×), `BG36_MagicItem_205` (*Deathwhisper Sticker* — minion Reborn: minions +2/+2), `BG36_MagicItem_216` (*Eternal Portrait* — Undead dies: Eternal Knights +4/+2), `BG36_MagicItem_217` (*Funeral Wreath* — minion Reborn: get plain copy, 3×), `BG32_MagicItem_907` (*S'Thara Sticker* — last minion dies: summon first dead Demon at max stats), `BG35_MagicItem_430` (*Scrapsmith Portrait* — Taunt dies: Blood Gem on Scrapsmiths), `BG36_MagicItem_450` (*Snarky Portrait* — Fishbait dies: Beasts +4/+4 & improve), `BG35_MagicItem_732` (*Soul Fermenter* — SoC destroy 3 left-most; last minion dies: resummon them), `BG30_MagicItem_821t2` (*Fishy Sticker* — SoC: summon Golden Fish of N'Zoth).
6. **Deathrattle-Trigger & DR-Granting Trinkets (16):**
   - `BG30_MagicItem_700` (*Deathly Phylactery* — first DR triggers extra time), `BG35_MagicItem_432` (*Blood Amulet* — after DR: Blood Gem on 3 random allies), `BG35_MagicItem_431t` (*Thornspike Pauldron* — after DR: Blood Gems +2/+1), `BG32_MagicItem_862` / `t` (*Unholy Sanctum* — after DR: right-most +2/+2 / +6/+4), `BG32_MagicItem_306` (*Herald Sticker* — SoC: trigger all friendly DRs), `BG30_MagicItem_411` (*Hoggy Bank* — SoC: Quilboar gain DR get 2 Blood Gems), `BG32_MagicItem_820` (*Impulsive Portrait* — Impulsive Trickster DR targets adjacent), `BG30_MagicItem_952` (*Jarred Frostling* — SoC: 3 Elementals gain DR summon Flourishing Frostling), `BG30_MagicItem_803` (*Kaboom Bot Portrait* — Kaboom Bot DR +10 dmg), `BG35_MagicItem_714` (*Powder Keg* — SoC: 3 Pirates gain DR summon Sky Pirate w/ Attack attacking immediately), `BG30_MagicItem_917` (*Rusty Trident* — SoC: Naga gain DR get Spellcraft), `BG35_MagicItem_834` (*Rylak Portrait* — SoC: trigger Rylak Metalhead DRs), `BG35_MagicItem_740` (*Sky Golem Portrait* — SoC: minions gain DR give minions +3/+3), `BG30_MagicItem_918` (*Promo Portrait* — first SoC triggers extra time), `BG32_MagicItem_365` (*Valdrakken Wind Chimes* — SoC triggers extra time).
7. **On-Damage, Shield-Break, Venomous, Spell & Misc Combat Trinkets (12):**
   - `BG30_MagicItem_427` / `t` (*Tiger Carving* — minion takes dmg: another +3/+1 / +6/+2), `BG30_MagicItem_910` (*Mechagon Adapter* — Mech loses Divine Shield: regain it, 3×), `BG32_MagicItem_171` (*Divine Signet* — lose Divine Shield: get Tavern spell, 4×), `BG30_MagicItem_432` / `t` (*Belcher Portrait* — lose Venomous: +4/+4 / +14/+14), `BG35_MagicItem_923` (*Bewitched Ribbon* — cast spell in combat: +2/+2), `BG35_MagicItem_922` (*Tide Raiser Portrait* — cast spell in combat: get copy, 3×), `BG30_MagicItem_402` (*Conductor Portrait* — discard: Blood Gem all), `BG36_MagicItem_841` (*Assembler Portrait* — SoC: Magnetize Auto Assembler to all Mechs), `BG36_MagicItem_213` (*Lightfeather Sticker* — SoC: Rally minions gain Divine Shield), `BG30_MagicItem_407` (*Ship in a Bottle* — SoC: summon random Pirate attacking immediately).

---

#### Batch 5 — Buddies (All 46 Missing + 6 Partial, Grouped by Mechanic Hook)

*(10 recruit-only buddies move to `no_combat_effect` in Step 1A; the remaining 42 combat-active buddies are):*

- **Deathrattle Buddies (14):**
  - `TB_BaconShop_HERO_76_Buddy`/`_G` (*Spirit of Air* — DR: give 1/2 random ally Windfury, Divine Shield, Taunt)
  - `TB_BaconShop_HERO_17_Buddy`/`_G` (*Elementium Squirrel Bomb* — DR: deal 4/8 dmg to random enemy per dead Mech)
  - `BG25_HERO_100_Buddy`/`_G` (*Festergut* — DR: summon 1/2 random Undead Creation(s))
  - `TB_BaconShop_HERO_702_Buddy`/`_G` (*Mawsworn Soulkeeper* — DR: summon 2/4 random Undead)
  - `TB_BaconShop_HERO_41_Buddy`/`_G` (*Sr. Tomb Diver*, *partial* — Taunt + DR: make 1/2 right-most minion(s) Golden)
  - `TB_BaconShop_HERO_43_Buddy`/`_G` (*Brann's Epic Egg*, *partial* — Taunt + DR: summon 1/2 random Battlecry minion(s))
  - `BG22_HERO_001_Buddy`/`_G` (*Spirit Raptor* — DR: call upon remembered Bru'kan Elements 1×/2×)
- **Start-of-Combat & Attack/Damage/Kill Trigger Buddies (8):**
  - `BG21_HERO_030_Buddy`/`_G` (*Piloted Whirl-O-Tron* — SoC: copy 2 left-most DRs 1×/2×)
  - `TB_BaconShop_HERO_08_Buddy`/`_G` (*Eclipsion Illidari* — first 1/2 attacking minions have Immune while Attacking)
  - `TB_BaconShop_HERO_95_Buddy`/`_G` (*Wandering Treant* — whenever friendly Taunt is attacked, minions +1/+1 / +2/+2)
  - `BG20_HERO_100_Buddy`/`_G` (*Icesnarl the Mighty* — after friendly kills enemy, gain +3/+6 Health)
- **Reborn, Death & Summon Trigger Buddies (12):**
  - `TB_BaconShop_HERO_22_Buddy`/`_G` (*Arfus* — after friendly Reborn, give it this minion's Attack 1×/2×)
  - `BG25_HERO_103_Buddy`/`_G` (*Shadowy Construct* — friendly dies (1×/2×): gain its max stats)
  - `BG20_HERO_282_Buddy`/`_G` (*Monstrosity* — after friendly dies, gain its Attack 1×/2×)
  - `TB_BaconShop_HERO_92_Buddy`/`_G` (*Baby Y'Shaarj* — summon minion of your Tier: minions +1/+1 / +2/+2)
  - `BG22_HERO_305_Buddy`/`_G` (*Many Whelps* — summon a Whelp: gain +2/+2 / +4/+4)
  - `BG23_HERO_201_Buddy`/`_G` (*Tamuzo* — summon minion in combat: double/triple its stats)
- **Stat-Gain Trigger Buddies (8):**
  - `TB_BaconShop_HERO_52_Buddy`/`_G` (*Sinestra* — friendly gains Attack in combat: +1/+2 Health)
  - `TB_BaconShop_HERO_29_Buddy`/`_G` (*Tentacle of C'Thun* — different friendly gains stats: +1/+1 / +2/+2)
  - `TB_BaconShop_HERO_33_Buddy`/`_G` (*Mishmash* — Amalgam gains stats: this gains them 1×/2×)
  - `TB_BaconShop_HERO_39_Buddy`/`_G` (*Titanic Guardian* — different minion in hand/board gains Health: gain 1×/2×)

---

## Part II: Everything Currently Not Done from the Architecture Blueprint

### 2.1 Master Blueprint vs. Current Status Matrix

| Blueprint Area | Current Status | Summary of What's Missing |
| :--- | :--- | :--- |
| **1. `bg-card-db`** | **Partial** | Drops `rules_text`; uses `bincode` instead of `postcard`/`zstd`; no patch version / `card_patch_defs` SQLite sync; no Trinket/Anomaly/Quest/Role metadata; no auto-updates. |
| **2. `bg-log-watcher`** | **Mostly Done** | Has `notify` + offset tracking + partial-line preservation + `log.config` setup; still uses a 200 ms poll fallback (necessary on Windows, document/verify) and lacks raw log pruning (keep last 10). |
| **3. `bg-state-engine`** | **Partial** | Missing active/banned tribes, full lobby matchup/ghost matrix & streaks, triple formed-vs-discovered tier breakdown, full aura/scaling tags (only 4 tracked), shop state feed, Hero/Quest/Trinket/Anomaly offerings, Duos portal passes & 4-warband combat capture, match duration & MMR tracking. |
| **4. `bg-sim-core`** | **In Progress (P1)** | Fast zero-alloc loop exists, but 255 missing + 47 partial catalog items, 56/70 real fights blocked, missing core hooks/hand/multi-DR/Start-of-Combat/live Duos (detailed in Part I). |
| **5. `bg-storage`** | **Minimal** | Single table storing uncompressed JSON blobs; no WAL mode, no split `match_replays` (`zstd`+`postcard`), no `card_patch_defs`, no MMR/duration/tribe/anomaly/trinket columns, no async background writer. |
| **6. `bg-overlay-ui` (In-Game HUD)** | **Early Prototype + passive hover foundation** | Single 300px click-through HUD with DPI-aware placement, passive cursor polling, scaled leaderboard hit-testing, and a basic last-seen opponent preview. Still missing the full-screen aspect-ratio-normalized layout, top-center Combat Odds pill, dynamic 8-player/Duos portrait layout, interactive Tier 1�7 Browser, Shared Pool odds, Active/Banned tribes bar, Session Recap, Curve/Hero/Trinket guides, Duos Mini-HUD, OBS export, hotkeys, screenshots, and `rodio` audio. |
| **7. `bg-overlay-ui` (Native Almanac)** | **Not Started** | Currently an always-open simple History list; missing lazy-spawned second OS window (reclaiming RAM on close), 8-tab Analytics Dashboard, `egui_plot` MMR chart, `egui_extras::TableBuilder` virtualized rows, dynamic patch-accurate hover cards, Combat Luck Score, on-demand WebP art cache. |
| **8. `bg-plugin-host`** | **Partial** | Has Wasmtime Component Model + fuel/memory limits + KV storage; missing `plugin.toml` capability manifests & permission UI, domain-whitelisted HTTPS bridge (`reqwest`), rich WIT events/widgets, `on_combat_odds`, `on_shop_update`, in-app plugin manager, Rust & TS SDKs + 3 blueprint reference plugins. |
| **9. `bg-bench` & Release** | **Partial** | Has Criterion microbenches; missing 20-file Golden Log Corpus, head-to-head HDT ETW/PerfMon telemetry suite, live multi-DPI/ultrawide validation, `< 18 MB` binary tuning (currently 25.2 MB), signed `.msi` installer, CI pipeline. |

---

### 2.2 Phase 2 — State Engine & Card Database Completion (`bg-state-engine`, `bg-card-db`)

#### `bg-card-db`
- [ ] **Persist Full Card Metadata:** Retain `rules_text` (currently discarded by `bg_card_db::import`), `patch_version` / build number, Armor values, Hero Power ↔ Hero ↔ Buddy links, Trinket cost/tier (Lesser/Greater), Anomaly & Quest Reward flags, and role classifications (`Economy`, `Scaling`, `Tech`).
- [ ] **Populate `card_patch_defs` in SQLite:** On `sync-cards` / `compile-cards`, upsert the current patch snapshot into `bg-storage`'s `card_patch_defs` table (~300 KB/patch) so historical Almanac hover cards always render exact rules from that match's patch.
- [ ] **Compression & Serialization:** Evaluate migrating binary catalog from `bincode` to `postcard` + `zstd` (aligning with `bg-storage`) and add differential card-DB update checks on startup.

#### `bg-state-engine`
- [ ] **Active & Banned Lobby Tribes:** Parse `BACON_AVAILABLE_RACES` / tavern pool tags at game start to expose the 5 active tribes and banned tribes in `Snapshot`.
- [ ] **Full Lobby Matchup, Streak & Ghost Matrix:**
  - Track every opponent's turn-by-turn damage exchanges (`DAMAGE`/`HEALTH` deltas across lobby heroes) to compute who fought whom, current win/loss/tie streaks, anti-repeat blocked opponents, and bottom-3 Ghost eligibility.
  - Record each opponent's dominant tribe count (`5 Beasts`, `Mixed`), hand size at last combat, active Hero Power, Trinkets, Quests, and Buddy on their last-seen snapshot.
- [ ] **Triple-Tier Event Breakdown:** Aggregate `triples` per opponent into concise per-tier buckets (`T3: 1, T5: 2`) and distinguish triples formed on Tier $N$ vs. triple reward discovered on Tier $N+1$.
- [ ] **Full Aura & Scaling Tag Monitors:** Expand `SCALING_TAGS` (currently only 4 tags) to capture:
  - Eternal Knight deaths (`BG25_008pe`), Undead Army Attack (`BG25_011pe`), Blood Gem Attack/Health, Beetle Attack/Health, Tavern Spell Attack/Health buffs, Elemental Shop buffs, Naga/Spells/Dragons/Pirates played, Deathrattles triggered, End-of-Turn multiplier (*Drakkari*), Battlecry multiplier (*Brann*), Deathrattle multiplier (*Titus*).
- [ ] **Shop State & Shared Pool Tracking:** Track Bob's Tavern shop entities (`ZONE=PLAY`, Bob's controller) and emit `Change::Shop` so the Shared Pool Odds calculator and plugin `on_shop_update` event have live tavern data.
- [ ] **Pre-Game & Seasonal Choice Tracking:** Capture Hero Selection offered heroes (with Armor), Quest/Trinket/Anomaly offered choices, and local match duration (`started_at` / `ended_at`).
- [ ] **Duos Telemetry Completion:** Capture teammate's visible hand (passed/shared cards), portal pass event log, team damage-cap status, and all 4 combat warbands + sequential overflow handoff.
- [ ] **MMR Tracking:** Capture MMR where exposed or support optional local baseline MMR + manual/observed post-match delta tracking for Session Recap & Almanac charts.

---

### 2.3 Phase 3 — Native Click-Through Overlay & Full HDT HUD (`bg-overlay-ui`)

#### Windowing, Geometry & Click-Through Architecture (`windows.rs`)
- [ ] **Aspect-Ratio Logical Coordinate Normalization:** Map Hearthstone's centered `4:3` / `16:9` / `21:9` playfield using `scale = client_height / 1080.0` and `x_origin = (client_width - 1920.0 * scale) / 2.0` with per-monitor DPI (`GetDpiForWindow`).
- [partial] **Passive Hover Leaderboard Hitboxes (Strictly Click-Through):**
  - [x] Poll cursor position passively (`GetCursorPos` mapped to Hearthstone client rect) on the overlay loop **without** removing `WS_EX_TRANSPARENT`.
  - [ ] Compute the 8 left-edge opponent portrait hitboxes with dynamic player-death scaling and the 4-team Duos layout. The current helper scales the standard portrait strip and ignores gaps.
  - [partial] The HUD can identify a hovered lobby hero and render its last-seen board preview while clicks continue to pass through. Placement beside the leaderboard and complete Duos ping-safe popup behavior remain.
- [ ] **Smart Interactive Click-Through Toggling:** Only clear `WS_EX_TRANSPARENT` when the cursor enters clickable tracker widgets (Tier 1–7 Browser tabs, Almanac/Settings buttons, unlocked Layout Editor drag handles), immediately restoring click-through on exit.
- [ ] **True Unlockable Drag-and-Drop Layout Editor:** Replace the single-box preview slider in `Overlay` settings with per-widget draggable/resizable overlays directly over the game viewport (scale, opacity, visibility toggle per widget) saved across Solo, Duos, and Ultrawide profiles.

#### Missing Live In-Game HUD Widgets
- [ ] **Top-Center Combat Odds Pill (HDT Default Anchor):** Dedicated compact pill anchored at `x = 50%, y = 1.5%` displaying `Win % | Tie % | Loss %`, Lethal % / Death %, unsupported-card warning badge, and a hover tooltip with Expected Damage, Min/Max, $P_{10}/P_{90}$, and compact damage histogram.
- [ ] **Enhanced Opponent Last-Seen Popup:**
  - Full oval minion board with Golden borders, all keyword icons (including Windfury/Stealth/Cleave art, not just letter badges), active Hero Power, Trinkets/Quests, and Buddy.
  - Staleness badge (`Seen 2 turns ago`), hand size at last combat, concise triple-tier breakdown (`Triples: 3 (T3: 1, T5: 2)`), Tavern upgrade history, tribe composition (`5 Beasts`), win/loss streak, anti-repeat / bottom-3 Ghost indicators, and **disruptive tech warning badges** (*Leeroy*, *Bramblewitch*, *Sin'dorei*, *Titus*, *Tunnel Blaster*).
- [ ] **Active & Banned Tribes Header Banner** (top-right default).
- [ ] **Interactive In-Game Tier 1–7 Minion & Spell Browser:**
  - Clickable Tier 1–7 tabs auto-filtered to active lobby tribes (excluding banned tribes).
  - Filter chips by **Tribe**, **Keyword**, and **Role** (`Economy`, `Scaling`, `Tech`) + instant search.
  - Optional side panel for **Buddies**, **Trinkets**, and **Anomalies**.
  - Full card hover preview with artwork and rules text.
- [ ] **Live Shared Pool & Shop Odds Calculator:** Remaining tier pool copy estimates (subtracting seen board/hand/shop/recent opponent copies from fixed pool sizes) + exact refresh hit / pair / triple probability.
- [ ] **Live Aura & Scaling Tracker Widget:** Compact HUD counters for Blood Gems, Undead Attack, Eternal Knight, Beetles, Tavern Spells, Elemental shop buffs, and End-of-Turn multiplier.
- [ ] **Pre-Game & Seasonal Choice Overlays:**
  - Hero Selection overlay (Armor, Hero Power/Buddy previews, personal SQLite winrate & avg placement, optional plugin meta tier).
  - Collapsible Interactive Turn 1–7 Curve Guides (Standard, 3-on-3, Jeef, Rafaam, Warrior, Shinese).
  - Quest, Trinket & Anomaly choice assistants showing board tribe synergy & personal placement stats.
- [ ] **Duos Persistent Teammate Mini-HUD & Portal Pass Log:** Always-visible compact strip for partner's board, visible passed/shared hand cards, gold, tier, triples, and team damage cap.
- [ ] **Live Session Recap Mini-Overlay:** Current MMR, session net delta (`+162 MMR`), Games, Top 4 %, 1st %, and recent placement strip (`1st, 4th, 2nd...`) with hero portraits.

#### Classic HDT QoL & Customization
- [ ] **Custom Audio Alerts (`rodio`):** Replace `MessageBeep(MB_OK)` with configurable non-intrusive sounds for Match Found, Hero Select, Recruit Start, and 15-second Rope Warning when unfocused.
- [ ] **Global & Local Hotkeys:** Toggle overlay visibility, Tier Browser, Almanac window, and board screenshots (`RegisterHotKey` or `global-hotkey`).
- [ ] **Automatic Highlight Screenshots:** Optional local auto-capture of 1st-place warbands or high-stat boards.
- [ ] **Streamer / OBS File Export:** Write live `.txt` and `.json` files (MMR, Session Record, Active Tribes, Combat Odds) on state change for OBS Text/Browser sources.

---

### 2.4 Phase 4 — Zero-Bloat Storage & Lazy-Spawned 8-Tab Native Almanac (`bg-storage`, `bg-overlay-ui`)

#### `bg-storage` Schema & Async Pipeline
- [ ] **Enable SQLite WAL Mode:** `PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL;`.
- [ ] **Migrate to Split Blueprint Schema (`user_version = 2`):**
  - `matches`: indexed lightweight summary (`match_id`, `played_at_utc`, `patch_version`, `mode`, `hero_card_id`, `placement`, `mmr_before`, `mmr_after`, `duration_sec`, `dominant_tribe`, `anomaly_card_id`, `trinket_ids_json`, `final_board_blob` via `postcard` ~200 bytes) + index `idx_matches_time_patch`.
  - `match_replays`: lazy-loaded `turns_zstd_blob` (`zstd`-compressed `postcard` `Vec<TurnSnapshot>`), decompressed only on match click / sandbox load.
  - `card_patch_defs`: `(patch_version, card_id)` primary key with `name`, `tier`, `tribe`, `base_attack`, `base_health`, `rules_text`.
- [ ] **Dedicated Async Background Commit Thread:** Move all SQLite writes off the log-ingestion thread so the live overlay never stalls on match save.
- [ ] **Raw Log Pruning:** Keep only the last 10 archived `Power.log` files for simulator bug reproduction.

#### Lazy-Spawned Native Almanac Window & Visuals Pipeline (`bg-overlay-ui`)
- [ ] **Invert Window Lifecycle (True Lazy Almanac):**
  - During gameplay, run **only** the lightweight tray/overlay process (~20–40 MB RAM) — do not keep the full dashboard window open in memory.
  - Spawning the Almanac opens a second native OS window sharing the `wgpu` device; closing it destroys the window and drops its texture cache to reclaim RAM/VRAM.
- [ ] **8-Tab Native Almanac Dashboard:**
  1. **Overview:** KPI cards (Games, Avg Placement, Top-4 %, 1st %, Combat Luck Score) + date/patch/mode filters.
  2. **MMR Trajectory:** Interactive 120 FPS `egui_plot` chart (polyline + placement-colored scatter dots + hover tooltips).
  3. **Match Table:** Virtualized rows (`egui_extras::TableBuilder`) rendering GPU-composited final warband ovals, trinkets, and anomalies/Old Gods smoothly across 10,000+ matches.
  4. **Compositions:** Tribe archetype frequency, winrate, and avg placement breakdowns.
  5. **Tempo & Curves:** Turn-by-turn Tavern Tier upgrade curves & triple timing analysis.
  6. **Minion Stats:** Most played / highest winrate minions & final-board carries.
  7. **Heroes & Winrates:** Per-hero games, avg placement, Top-4 %, 1st %, and placement histograms.
  8. **Combat Luck & Sandbox:** Per-match & lifetime Combat Luck Score (actual outcome vs. simulated expected winrate) with one-click jump into the **Post-Game Combat Positioning Sandbox**.
- [ ] **Dynamic Patch-Accurate Hover Cards:** Composite cached portrait + reusable normal/golden card frame + straight nameplate + exact `card_patch_defs` stats/tribe/rules text for that match's patch.
- [ ] **On-Demand WebP Art Cache (Remove Embedded 3.34 MB Bloat):** Fetch compact `128×128`/`256×256` WebP portraits on demand into local disk cache (`image` crate `webp` feature) with background decode + 200-entry LRU GPU texture eviction, replacing the hardcoded `include_bytes!("portraits.bin")`.
- [ ] **Typography & Unicode Fallbacks:** Load clean paired serif/sans + Cyrillic/Unicode fallback fonts in `egui` for international card/player text.

---

### 2.5 Phase 5 — Sandboxed WASM Plugin Ecosystem (`bg-plugin-host`, `bg-overlay-ui`)

- [ ] **`plugin.toml` Capability Manifest & Permission Prompt:**
  - Parse `[plugin]` (`id`, `name`, `version`) and `[permissions]` (`read_events`, `overlay_widgets`, `local_kv_storage_kb`, `allowed_domains`, `sound_alerts`).
  - Enforce declared event subscriptions and storage quota per plugin; show user approval dialog on install.
- [ ] **Domain-Whitelisted HTTPS Bridge:**
  - Add host-mediated `http-request` WIT import backed by `reqwest` (with strict `allowed_domains` hostname allowlist, HTTPS-only, timeout & response size caps, rate limiting, no redirects to non-whitelisted domains).
- [ ] **Expanded WIT Contract (`bg-plugin-api.wit` v1.0):**
  - Add `on-combat-odds` event and wire `on-shop-update` to the live shop feed.
  - Pass rich read-only structs (local hero, board minions, shop minions, opponent board, combat odds + damage stats, active tribes) instead of the current 6-integer `observation`.
  - Expand declarative UI output beyond `(label, u32)` badges to support **tables**, **badges**, **progress bars**, and **styled text**, plus user-approved **sound alerts**.
- [ ] **In-App Plugin Manager UI:** Install from file/folder, review permissions, enable/disable, reload, and uninstall plugins inside the UI without `--plugin` CLI arguments.
- [ ] **Plugin SDKs & 3 Reference Plugins:**
  - Publish Rust (`wit-bindgen`) and TypeScript (AssemblyScript / ComponentizeJS) starter SDKs.
  - Ship the 3 blueprint reference plugins: **Custom Curve Overlay**, **External Meta API Connector** (exercising `allowed_domains`), and **Twitch Chat Command Bridge**.

---

### 2.6 Phase 6 — Benchmarking, Profiling, Polish & Distribution (`bg-bench`, Packaging)

- [ ] **20-File Golden Log Corpus (`bg-bench/corpus/`):** Curate anonymized `Power.log` fixtures spanning Solo, Duos, Beast/Undead summon chains, Pirate APM turns, and 7v7 late-game combats.
- [ ] **Head-to-Head HDT Telemetry Harness:** Build automated `1×` and `5×` log-stream replay harness using `sysinfo` + Windows ETW/PerfMon measuring Cold Startup, Private Working Set RAM (live & Almanac open), Idle CPU %, Time-to-Result latency, and $P_{99}$ overlay frame times side-by-side against HDT.
- [ ] **Live Windows Validation Matrix:** Verify overlay geometry sync, click-through, passive hover hitboxes, DPI scaling, and Duos live tracking across 1080p, 1440p, 21:9 ultrawide, and mixed-DPI multi-monitor Windows setups.
- [ ] **Binary Size Optimization (`25.2 MB` → `< 18 MB`):**
  - Removing embedded `portraits.bin` saves ~3.34 MB immediately.
  - Enable `lto = true`, `codegen-units = 1`, `opt-level = "z"` / `"s"` on non-sim crates, `strip = "symbols"`, and trim unused `wasmtime` / `wgpu` features.
- [ ] **CI Pipeline & Signed Distribution:**
  - Add GitHub Actions workflow (`cargo test`, `cargo clippy`, zero-alloc gate, simulator audit gate).
  - Build signed Windows installer (`.msi` via WiX/cargo-wix) + portable `.zip` (code-signing via Azure Trusted Signing) with differential card DB & patch hotfix auto-updates.

---

## Suggested Milestone Sequence

| Milestone | Scope | Exit Criteria |
| :--- | :--- | :--- |
| **M1: Simulator Foundation & Audit Breakthrough** | Part I — Steps 1A + 1B + Batch 0 | Classifier false positives fixed; all generic combat hooks + Hand + multi-DR + simultaneous deaths landed with 0 heap allocs; real-log audit gate climbs from **14/70 → 60+/70 fights** with **0 contradictions**. |
| **M2: Full Current-Season Simulator & Live Duos** | Part I — Batches 1, 2, 3, 4, 5 + Live Duos + `Combat.start` | All active shop minions, Tavern spells, Hero Powers, Quest Rewards, Trinkets, Buddies, and 4-warband Duos fights modeled & regression-tested against golden corpus. |
| **M3: HDT-Parity Live Click-Through Overlay** | Part II — Phase 2 (`bg-state-engine`/`bg-card-db`) + Phase 3 (`bg-overlay-ui` HUD) | Top-center Combat Odds pill, passive 8-portrait leaderboard hover popups, Tier 1–7 Browser, Shared Pool odds, Active Tribes, Scaling HUD, Layout Editor, Duos Mini-HUD, Session Recap, OBS export, `rodio` alerts. |
| **M4: Zero-Bloat Storage & 8-Tab Native Almanac** | Part II — Phase 4 (`bg-storage` + Lazy Almanac) | SQLite WAL split schema + `card_patch_defs`; lazy Almanac window reclaiming RAM on close; `egui_plot` MMR chart, virtualized match table, dynamic patch-accurate hover cards, on-demand WebP art cache. |
| **M5: Sandboxed WASM Plugin Ecosystem** | Part II — Phase 5 (`bg-plugin-host`) | `plugin.toml` manifests, domain-whitelisted HTTPS bridge, rich WIT v1.0 events/widgets, in-app manager, Rust/TS SDKs, 3 reference plugins. |
| **M6: Head-to-Head Benchmarks & `< 18 MB` Release** | Part II — Phase 6 (`bg-bench` + Packaging) | 20-file corpus benchmarks vs. HDT published; multi-DPI/ultrawide verified; `< 18 MB` signed `.msi`/`.zip` with card DB auto-updater. |
