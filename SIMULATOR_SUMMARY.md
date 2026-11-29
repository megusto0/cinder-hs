# Hearthstone Battlegrounds Simulator Summary

Summary of completed work across Battlegrounds combat coverage, rules fixes, hot-loop optimization, non-shop entity auditing, and empirical calibration (`bg-sim-core`, `bg-state-engine`, `bg-cli` / `tavern-trace-bg`, and `tools/combat_relevance.py`).

## Scope & Guardrails
- Live in-game HUD overlay and companion UI were left untouched.
- `package-win` / release `.zip` packaging was not run.
- Per-trial simulation state remains 100% stack-allocated (`Copy`) with zero heap allocations per trial (`TRIAL_ALLOCATIONS == 0` verified across all allocation tests).
- The 6 snapshot-dependent partial entries remain unpromoted (`Partial`) so replay audits stay honest when logged carrier, target, opening-board, or multi-turn scaling state is absent:
  - `BG22_HERO_305p` (Broodmother)
  - `BG20_HERO_282p` (Fragrant Phylactery)
  - `BG22_HERO_000p_Alt` (Lock and Load)
  - `BG23_HERO_201p` (Tentacular)
  - `TB_BaconShop_HP_069` (Wingmen)
  - `BG35_MagicItem_732` (Soul Fermenter)

---

## Architecture & Engine Foundation
- **Modularized `bg-sim-core/src/`:**
  - `rules/{mod.rs, minions.rs, buddies.rs, trinkets.rs, hero_powers.rs, quest_rewards.rs, spells_enchantments.rs}`
  - `fight/{mod.rs, state.rs, pools.rs, tests.rs}`
  - `observed/{mod.rs, effects.rs, tests.rs}`
- **Dual-Mode Start of Combat & Reactive Engine:**
  - Supports `StartMode::PreCombat` and `StartMode::FirstAttackSnapshot` with ordered `StartPhase` execution (`Anomaly -> Trinket -> QuestReward -> TavernSpell -> HeroPower -> Minions` left-to-right).
  - Re-evaluates opening first-attacker minion counts after Start-of-Combat summons and destroys (`Karazhan Chess Set`, `Anomalous Twin`, `Flighty Scout`, `Stitched Salvager`, `Soul Fermenter`), with immediate attacks firing during Start of Combat.
  - Added side-level `SideAvenge`, `SpaceSummon` queue, `CombatAura`, temporary vs. innate keyword separation (preventing Reborn keyword leaks), `make_golden`, `build_shop_pool` / `build_undead_creation_pool`, and reactive hooks (`on_reborn`, `on_summon`, `on_friendly_attack`, `on_friendly_death`, `on_lose_shield`, `on_take_damage`, `on_friendly_kill`, `on_ally_stat_gain`, `on_friendly_taunt_attacked`, `on_card_added_to_hand`, `on_battlecry_triggered`, `on_tavern_spell_cast`, `on_blood_gem_effect`).
- **State Extraction (`bg-state-engine`):**
  - Fixed scaled Blood Gem parsing (`BG26_159pe`), expanded `SCALING_TAGS` (`3088`, `3809`, `4768`, `4799`, `4837`, `Bacon_TagTransferPlayerE`), added Kel'Thuzad ghost detection, generalized `first_attacker_is_immediate` (including Golden Scallywag `TB_BaconUps_141`), fixed `Combat.start` capture (including Duos Wave-1 teammate-first handling without leaking into Wave 2), and added `DuosCombat` / `Teammate` snapshots.

---

## Phase 1: Rules & `no_combat_effect` Fixes
Updated `rules/`, `fight/`, `observed/`, `support.rs`, `tools/combat_relevance.py`, and `bg-sim-core/data/combat_relevance.tsv` (`5,788` deterministic rows: `1,154 combat · 149 start_of_combat · 4,485 no_combat_effect`):
1. **Golden Tarecgosa (`BG21_015_G`) & Golden Persistent Poet (`BG29_813_G`):** Implemented immediate 2× additive combat stat doubling; enforced non-stacking (`2×`, never `4×`). Base `BG21_015` remains `no_combat_effect`.
2. **Combat Multiplier Overlays:**
   - `BG30_MagicItem_804` (Ancient Wishbone): doubles combat Hero Power triggers (`Swatting Insects`, `Embrace the Elements`, `ALL Will Burn!`, `Wax Warband`, `Sprout It Out!`, `Wingmen`, `Rapid Reanimation`, `Broodmother`, `Tentacular`, `Frostwolf Fervor`, `Stormpike Strength`, `Glory of Combat`).
   - `BG28_Reward_501` (Temporal Tampering): doubles in-combat Tavern spell casts (`Runic Arcanist`, `Crimson Vindicator`, `Seafloor Recruiter`).
3. **In-Combat Spell Cast Hook (`on_tavern_spell_cast` / `cast_combat_spell`):**
   - Wired reactive spell-cast dispatch and implemented all 23 combat payoffs/scalers (`BG27_005`, `BG28_741` + `BG32_MagicItem_283`, `BG34_692`, `BG36_108` + `BG36_MagicItem_402`, `BG36_111`, `BG35_921`, `BG33_924`, `BG32_880`, `BG36_104`, `BG35_341`, `BG32_341`, `BG35_883`, `BG30_MagicItem_547`/`t`, `BG35_MagicItem_710`, `BG32_MagicItem_281`, `BG36_MagicItem_404`/`t`, `BG32_MagicItem_893`, `BG36_MagicItem_820`, `BG30_MagicItem_422`/`t`, `BG36_MagicItem_211`, `BG35_MagicItem_922`, plus `BG32_MagicItem_270`/`t`).
4. **Combat Hand Buffs & Card-Generating Events:**
   - Implemented mid-combat hand buffs (`BG27_023` Murcules, `BG29_300` Very Hungry Winterfinner, `BG27_513` Tide Oracle Morgl, Silver Goose) feeding hand-summons (`Diremuck Forager`, `Crocheted Sungill`, `Bassgill`) and `Titanic Guardian`.
   - Wired card-generating Deathrattles, Rallies, and Avenges (`BG20_101`, `BG36_854`, `BG34_171`, `BG32_820`, `BG36_103`, `BG33_822`, `BG36_242`, `BG34_319`, `BG32_324`, `BG36_848`, and matching Trinkets) to fire Deathrattle/Rally/Avenge and `on_card_added_to_hand`.
5. **Hero Lethal Prevention & Tribe Auras:**
   - Implemented `BG27_Anomaly_575` (Eleventh Hour), `BG35_MagicItem_820` (Safety Patch), and `TB_Bacon_Secrets_12` (Ice Block) so lethal hero damage reports `0.0%` when active.
   - Applied tribe-override auras (`BG31_Anomaly_112` Incubation Mutation, `BG33_Anomaly_005` Colorful Camaraderie, and Portrait overrides) to both starting boards and mid-combat summoned units.
6. **Cleanup & Consistency:**
   - Removed dead combat dispatch for `BG35_MagicItem_156` (Flaming Portrait) and removed dead `on_discard` dispatch from the combat hot loop.
   - Standardized `Partial support · ...` detail strings in `support.rs` across all 6 unpromoted entries (`BG22_HERO_305p` and `BG35_MagicItem_732` included).

---

## Phase 2: Simulator Coverage & Non-Shop Combat Entities (`sim_coverage.md`)
Added an explicit 10th audit group (`non_shop_combat` — **Non-Shop Combat Entities**) in `bg-cli/src/coverage.rs` covering BG36 Deities & awakening triggers, Combat Secrets, Hero-spawned tokens/upgrades, Trinket-granted retired & Timewarped minions, and Dark Gift combat enchantments. Wired high-impact non-shop entities (`BG26_350`/`_G` Bassgill, `BG26_888`/`_G` Operatic Belcher, `BG34_Giant_031`/`_G` Timewarped Leapfrogger, `BG21_HERO_030pe` Replicate, Combat Secrets `TB_Bacon_Secrets_01/04/05/07/10/12`, and BG36 Deities).

**Coverage Progression:** moved from `227 missing · 136 implemented` to **`64 missing · 501 implemented · 1,411 no_combat_effect`**:

| Group | missing | implemented | no_combat_effect |
| --- | ---: | ---: | ---: |
| Shop-pool minions and their golden versions | 0 | 225 | 381 |
| Buddies | 0 | 46 | 182 |
| Shop-pool Tavern spells | 0 | 4 | 72 |
| Hero powers of selectable heroes | 5 | 11 | 107 |
| Trinkets | 1 | 121 | 298 |
| Anomalies | 0 | 7 | 105 |
| Quest rewards | 0 | 14 | 59 |
| Selectable heroes | 0 | 0 | 123 |
| Quests | 0 | 0 | 20 |
| Non-Shop Combat Entities | 58 | 73 | 64 |

---

## Phase 3: Performance Optimization (`sim-bench`, `--release`)
- **Hot-Loop Refactor (`bg-sim-core`, `Cargo.toml`, `bg-cli/src/bench.rs`):**
  - Hoisted immutable `UnitTemplate`, `StaticEffects`, shop/Undead Creation/golden pools, and Duos backup boards out of per-trial `Copy` state.
  - Packed unit/board boolean flags into compact bitfields and moved overflow/side units into compact `Board` pools.
  - Added per-side `Board::active_hooks: u32` bitmask with O(1) short-circuiting when no listener exists for a hook.
  - Replaced `Xoshiro256PlusPlus` with an 8-byte `Copy` `WyRand` PRNG seeded deterministically per trial index, keeping `used_rng` 1-trial short-circuiting for deterministic fights.
  - Exposed `CompiledScenario` + `eval_friendly_permutations_par` (chunked Rayon parallelization without per-candidate scenario recompilation) and enabled `[profile.release]` `lto = "thin"`, `codegen-units = 1`.
  - Added early-return checks in `settle_deaths` / `remove_dead`.

### Before vs. After Struct Sizes (`bg_sim_core::state_sizes()`)
| Type | Before | After | Reduction |
| --- | ---: | ---: | ---: |
| `FightState` | 35,880 B | 3,992 B | 9.0× |
| `Board` | 17,864 B | 1,996 B | 9.0× |
| `Unit` | 416 B | 64 B | 6.5× |
| `Minion` | 472 B | 472 B | — |

### Before vs. After Release Timings (`tavern-trace-bg sim-bench`)
| Benchmark Fixture | Before | After | Speedup |
| --- | ---: | ---: | ---: |
| Standard mid-game (6v6, 10k sims) | 55.32 ms (5,531.9 ns/trial) | 15.36 ms (1,535.6 ns/trial) | 3.6× |
| Heavy late-game DR/Titus/Reborn (7v7, 10k sims) | 112.65 ms (11,406.0 ns/trial) | 41.78 ms (4,221.9 ns/trial) | 2.7× |
| Successive Halving optimizer (`7!` unique perms, 2.5s budget) | 37,948 fights in 2,500.25 ms (capped, 65,886.3 ns/trial) | 278,953 fights in 1,037.13 ms (`capped=false`, 3,717.9 ns/trial) | 17.7× per trial |

---

## Phase 4: Timing Tests & Empirical Calibration (`sim-audit`, `--release`)
- **Regression Unit Tests:** Covered Titus Rivendare additive stacking vs. Brann Bronzebeard non-stacking (max 2×/3×) vs. Golden Tarecgosa + Golden Poet non-stacking (2×), Start-of-Combat phase ordering, post-SoC first-attacker minion counts, and simultaneous Cleave / `Boom-in-a-Box` Avenge ticking.
- **Replay Gate (`audit-combat`, `audit_saved_logs.txt`):** `5 logs · 76 fights · 76 checked without unsupported effects: 76 agree, 0 contradictions · 0 estimate failures · 0 fights with unsupported effects · GATE: PASS`.
- **Empirical Calibration (`sim-audit`, `--iterations 2000`, `bg-cli/src/audit.rs`):**
  - **Solo Brier Score:** `0.0231` (`n = 76`, target `< 0.150`: **PASS**; 0 unsupported, 0 no result, 0 failed)
  - **Duos Brier Score:** `N/A` (`n = 0`, no Duos matches in the recorded log corpus)
  - **`80–100%` High-Confidence Gap:** `-1.05%` (`OK` — predicted `98.95%` vs. empirical `100.00%`, `n = 30`)
  - **`0%`-Impossibility List:** none (`0` fights)

| Bucket | Count | Predicted Win % | Empirical Win % | Gap (Pred − Emp) |
| --- | ---: | ---: | ---: | ---: |
| 0–20% | 29 | 1.34% | 0.00% | +1.34% |
| 20–40% | 2 | 25.85% | 50.00% | −24.15% |
| 40–60% | 10 | 51.42% | 35.00% | +16.42% |
| 60–80% | 5 | 73.98% | 90.00% | −16.02% |
| 80–100% | 30 | 98.95% | 100.00% | −1.05% |

---

## Final Verification Status
- `cargo test --workspace --locked`: **162 passed, 0 failed, 0 ignored** (`bg-sim-core` re-verified after final 1-line clippy fix with **106 passed, 0 failed**).
- `cargo clippy --workspace --all-targets --locked -- -D warnings`: **0 warnings** across the workspace.
- `rustfmt --edition 2024 --check`: clean across all modified `bg-sim-core/` and `bg-cli/` files.
