# Bob’s Buddy and Cinder combat simulator audit

1 December 2026 · Installed Windows HDT 1.60.8 with Bob’s Buddy 1.100.12 · Cinder workspace source

**Bob’s Buddy has the stronger live combat integration.** It represents four Duos players explicitly, revises combat input as hidden information becomes observable, and can disable predictions for incompatible builds. **Cinder has a strong structure for a performance-constrained analysis tool.** Its log parser, scenario compiler and fight engine are independently exercisable. The same compiled board can drive repeated trials, order experiments and replay. Its weakest boundary is where those results become player-facing odds. One arithmetic error there can invalidate an otherwise correct simulation.

**Which predicts better?** The available evidence supports choosing Bob’s Buddy for live Duos today. It leaves comparative Solo accuracy and CPU cost open. Neither a count of implemented cards nor a successful replay of one possible outcome measures probability accuracy. No matched-board timing or accuracy benchmark was run for this report.

## Findings in priority order

| Priority | Finding | Player impact |
|---|---|---|
| High | Cinder subtracts indeterminate trials twice | Displayed and saved win/tie/loss percentages can sum to more than 100% |
| High | Cinder’s ordinary live and history workers invoke the Solo estimator | A wave estimate cannot answer the probability of winning the whole Duos round |
| High | Calibration evaluates a different prediction than the live worker | The published score gives limited assurance about what a player actually sees |
| Medium | Missing observations and unsupported rules need different treatment | More trials can tighten the reported margin around the wrong model |
| Medium | Fixed-capacity effect lists discard excess entries silently | The compiler can lose an effect without a coverage warning if a cap is exceeded |
| Medium | Rule and presentation responsibilities overlap | Adding a mechanic can require coordinated changes across capture, execution, warnings and previews |

### 1. Correct the denominator before comparing engines

The core assigns completed = wins + ties + losses and counts indeterminate trials separately. The live overlay conversion, history-row conversion and simulator summary subtract indeterminate from completed again. For a result with 54 wins, 18 ties, 18 losses and 10 indeterminate trials, the resolved odds are 60%, 20%, 20%. The worker divides by 80 and produces 67.5%, 22.5%, 22.5%. The saved history can preserve the error after the fight ends. Use a single conversion owned by the core, show the unresolved fraction separately, and test the same input through all three consumers. Cover zero resolved trials and consider how existing stored rows can be identified or recomputed. [Core totals](bg-sim-core/src/lib.rs) · [Worker conversions, lines 1571 and 1602](bg-overlay-ui/src/cinder/workers.rs) · [Simulator summary, line 307](bg-overlay-ui/src/cinder/models.rs)

### 2. Route team odds through the existing team engine

Bob’s Buddy’s installed Input exposes both teammate slots. HDT’s invoker has a partial-Duos phase, a teammate re-snapshot path and handlers for revealed partner-dependent effects. Cinder already has backup-board simulation, wave reconstruction and Duos tests. Its live worker calls estimate_for_overlay_with_teammate, however, and that function always finishes with simulate_solo. Passing a teammate enriches the prepared input but does not execute the backup fights. Round-history jobs use the same helper. The CLI separately calls estimate_duos with the wave sequence. This is a routing and input-availability problem before it is a combat-rules problem. [Observed estimators](bg-sim-core/src/observed/mod.rs) · [Live and history workers](bg-overlay-ui/src/cinder/workers.rs) · [Duos tests](bg-sim-core/tests/duos.rs) · [HDT snapshot integration](https://github.com/HearthSim/Hearthstone-Deck-Tracker/blob/master/Hearthstone%20Deck%20Tracker/BobsBuddy/BobsBuddyInvoker.cs)

Give the live worker a match mode and explicit board availability. Show “current wave” while partners are unknown. Compute team odds when the necessary boards are available and retain the information cutoff in history. Test a fight in which the first friendly board loses and its partner wins. The wave and team views should then give different answers by construction.

### 3. Measure the forecast the player received

Cinder’s saved summary reports a Solo score of 0.0231 on 76 rounds and zero Duos rounds. The CLI uses the first-attack snapshot and can pass the observed attacker. The live estimator prefers a pre-combat board, can switch to a first-attack snapshot when fewer effects are omitted, and passes no forced attacker. These estimates answer different questions even on identical logs. The CLI also skips unsupported cases and scores squared error on win + half the tie probability. An even split between wins and losses and a guaranteed tie both score perfectly on an actual tie under this formula. It cannot validate the three displayed probabilities independently. [Calibration implementation](bg-cli/src/audit.rs) · [Estimator selection](bg-sim-core/src/observed/mod.rs) · [Recorded results](SIMULATOR_SUMMARY.md)

Run a held-out replay set through the production worker’s input-selection policy at the original information cutoff. Record the three-class Brier score, coverage and unresolved-trial fraction by patch, Solo/Duos, and pre-combat/first-attack mode. For a head-to-head comparison, pair forecasts at the same cutoff, report how often each engine declines a prediction, and aggregate uncertainty by match. Otherwise the engine that abstains on difficult boards can appear more accurate. Keep the existing seeded replay checks for mechanics regressions. [Replay fixtures](bg-sim-core/tests/corpus/README.md)

### 4. Distinguish missing state from an unimplemented mechanic

HDT exposes targeted updates for opponent secrets, Lock and Load, Soul Fermenter and Duos transforms, together with rerun, reconnect and end-of-combat validation paths. Its installed ShouldRun consults disable and minimum-version state. Cinder’s named partial support and omission tooltip are valuable. A concrete risk sits earlier in compilation: the observed San’layn Scribe death counter is optional, yet effect construction uses unwrap_or_default. An unavailable count and a known zero reach that calculation identically. Whether a particular log can lack the counter with an active Scribe needs a fixture. A narrow sampling margin cannot settle that question. [Counter capture](bg-state-engine/src/lib.rs) · [Effect compilation](bg-sim-core/src/observed/effects.rs) · [HUD partial-state rendering](bg-overlay-ui/src/hdt_overlay/odds_bar.rs)

Carry unknown values to scenario compilation, classify omissions by their effect on the forecast, and invalidate only affected estimates on new passive log evidence. Preserve the six snapshot-dependent Partial entries for Broodmother, Fragrant Phylactery, Lock and Load, Tentacular, Wingmen and Soul Fermenter. A new handler deserves promotion only when a captured board proves that the required carrier, target or history can be recovered. [Support registry](bg-sim-core/src/support.rs)

### 5. Keep bounded memory and make overflow observable

CombatEffects has room for 12 side start effects, six side Avenge entries and five secrets. Each push method silently returns when its array is full. This inspection establishes the behavior at capacity. The frequency of legal boards that exceed a cap is unknown. Keep fixed arrays in the hot loop and either establish a legal upper bound at compilation or return a truncation flag before trials start. Test capacity and capacity plus one. [CombatEffects and push methods](bg-sim-core/src/lib.rs)

### 6. Structure the code around changes that must agree

Bob’s Buddy separates card-family types and factories from SimulationRunner and Simulator. Its integration is less tidy: one invoker owns snapshot capture, special-case reveals, reruns, version gating and result validation. Cinder’s separation between state extraction, observed-board compilation, trial execution and UI workers is worth preserving. Within those layers, fight/mod.rs is 8,221 lines and cinder/simulator.rs is 10,763 lines in this checkout, including tests. Size matters here because the latter contains both start-of-combat ghost prediction and UI painting, while the actual opener is resolved elsewhere. An edited-board preview can drift from the engine when only one implementation changes. Derive preview events from a core projection where the rule is deterministic. For ambiguous outcomes, label a preview as one possible opener. Test parity on summon, transform and positioning cases. [Simulator preview and scenario builder](bg-overlay-ui/src/cinder/simulator.rs) · [Fight resolution](bg-sim-core/src/fight/mod.rs) · [Rule families](bg-sim-core/src/rules/mod.rs)

## Performance and release decision

Cinder’s live worker requests up to 10,000 trials, a 0.5 percentage-point sampling target and a 400 ms budget inside the live pool. Stored round jobs examined here request 4,000 trials and 200 ms. The HDT invoker contains a 10,000-iteration target and limits of 1,500, 3,000 and 5,000 ms for different boards. These are policy settings. They do not measure throughput, UI latency, dropped game frames or probability error. Keep Cinder’s bounded worker design. Benchmark identical small, summon-heavy and four-board scenarios at equal precision, collecting resolved trials per CPU-second, p95 time to first useful odds and the fraction that exhaust the budget. [Cinder workers](bg-overlay-ui/src/cinder/workers.rs) · [Cinder sampling and pools](bg-sim-core/src/lib.rs) · [HDT invoker](https://github.com/HearthSim/Hearthstone-Deck-Tracker/blob/master/Hearthstone%20Deck%20Tracker/BobsBuddy/BobsBuddyInvoker.cs)

Fix the denominator first. Then distinguish wave and team forecasts, and evaluate both through the production path. Those changes directly affect every subsequent comparison of card coverage, tuning and latency.

## Evidence and verification

- Inspected installed HearthstoneDeckTracker.exe 1.60.8 and BobsBuddy.dll 1.100.12+bd6628c17de59e8adcffdacfe1a13c972d0fbdc9 through managed metadata, invoker constants and selected IL calls. DLL SHA-256 is FCF94F8CFC9DFF651051748E942C6426DFBF7B1546000E7A3066460A4EEFF408. The indexed public invoker supplied readable integration details. The current public default branch inspected was documentation-only, so the installed binaries anchor the version-specific comparison. Method presence establishes structure, with individual card accuracy requiring behavioral evidence. [Public repository snapshot](https://github.com/HearthSim/Hearthstone-Deck-Tracker/tree/725e1ff8011682ada933a19748b666a35f72bcb0)
- Inspected the local Cinder checkout and traced the default cinder binary’s workers. Ran `cargo test --locked -p bg-sim-core --test duos --test replay_corpus --test outcomes --quiet`. All 14 tests passed. These suites exercise engine behavior. The percentage example above is a direct arithmetic reproduction from the conversion code. The historical 76-round score was read from the repository. No new gameplay session, paired-engine trial or startup benchmark was performed.
