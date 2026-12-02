use super::config::{CinderConfig, DEFAULT_REPORT_ENDPOINT_URL, DEFAULT_REPORT_TOKEN};
use super::models::find_card;
use super::updater;
use super::workers::SharedRuntime;
use bg_card_db::Card;
use bg_sim_core::{Settings, StartMode, observed};
use bg_state_engine::{Combat, CombatSnapshot, CombatStart, Minion};
use serde::Serialize;
use std::{
    collections::HashSet,
    fs::{self, OpenOptions},
    io::Write,
    path::Path,
    sync::{
        Arc,
        atomic::Ordering,
        mpsc::{self, Sender},
    },
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const MAX_LOCAL_REPORT_BYTES: u64 = 4 * 1024 * 1024;
const MAX_SEEN_KEYS: usize = 256;
const CONFIRM_ITERATIONS: u32 = 10_000;
const CONFIRM_BUDGET_MS: u64 = 250;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
#[allow(clippy::enum_variant_names)]
pub enum UnexpectedKind {
    OutcomeImpossible,
    LethalImpossible,
    OutcomeAndLethalImpossible,
}

#[derive(Clone, Debug)]
pub enum ReportJob {
    Candidate {
        match_number: u32,
        round: u32,
        clock: String,
        combat: Combat,
    },
}

#[derive(Clone, Debug, Serialize)]
pub struct PredictedSummary {
    pub win_pct: f32,
    pub tie_pct: f32,
    pub loss_pct: f32,
    pub lethal_pct: f32,
    pub death_pct: f32,
    pub completed: u32,
    pub min_damage: Option<i16>,
    pub max_damage: Option<i16>,
}

#[derive(Clone, Debug, Serialize)]
pub struct UnexpectedOutcomePayload {
    pub schema_version: u32,
    pub ts_unix_ms: u128,
    pub app_version: &'static str,
    pub git_sha: &'static str,
    pub kind: UnexpectedKind,
    pub summary: String,
    pub round: u32,
    pub pre_combat: bool,
    pub observed_damage: i16,
    pub actual_outcome: &'static str,
    pub friendly_ehp: Option<u16>,
    pub opponent_ehp: Option<u16>,
    pub friendly_hero: String,
    pub opponent_hero: String,
    pub friendly_board: Vec<String>,
    pub opponent_board: Vec<String>,
    pub predicted: PredictedSummary,
    pub combat: Combat,
}

/// Returns `Some(kind)` when a clean, resolved combat produced an outcome or lethal result
/// that occurred `0` times in simulation.
pub fn detect_unexpected_outcome(
    combat: &Combat,
    est: &observed::Estimate,
) -> Option<UnexpectedKind> {
    if !combat.combat_resolved {
        return None;
    }
    let real = combat.observed_damage?;
    if !est.unsupported_effects.is_empty() {
        return None;
    }
    let sim = &est.simulation;
    if sim.completed == 0 || sim.indeterminate > 0 {
        return None;
    }
    if combat.snapshot.is_none() && combat.start.is_none() {
        return None;
    }
    if combat.friendly.is_empty() && combat.opposing.is_empty() {
        return None;
    }

    let outcome_impossible = if real > 0 {
        sim.wins == 0
    } else if real == 0 {
        sim.ties == 0
    } else {
        sim.losses == 0
    };

    let real_kill = real > 0
        && combat
            .setup
            .opponent_ehp()
            .is_some_and(|ehp| ehp > 0 && real as u16 >= ehp);
    let real_death = real < 0
        && combat
            .setup
            .friendly
            .effective_health
            .is_some_and(|ehp| ehp > 0 && real.unsigned_abs() >= ehp);
    let lethal_impossible = (real_kill && sim.lethal == 0) || (real_death && sim.death == 0);

    match (outcome_impossible, lethal_impossible) {
        (true, true) => Some(UnexpectedKind::OutcomeAndLethalImpossible),
        (true, false) => Some(UnexpectedKind::OutcomeImpossible),
        (false, true) => Some(UnexpectedKind::LethalImpossible),
        (false, false) => None,
    }
}

trait CombatSetupExt {
    fn opponent_ehp(&self) -> Option<u16>;
}

impl CombatSetupExt for bg_state_engine::CombatSetup {
    fn opponent_ehp(&self) -> Option<u16> {
        self.opposing.effective_health
    }
}

fn strip_logged_entities_from_snapshot(snap: &mut CombatSnapshot) {
    snap.friendly.logged_entities.clear();
    snap.opposing.logged_entities.clear();
}

pub fn sanitize_combat_for_report(combat: &Combat) -> Combat {
    let mut clean = combat.clone();
    if let Some(snap) = clean.snapshot.as_mut() {
        strip_logged_entities_from_snapshot(Arc::make_mut(snap));
    }
    if let Some(start) = clean.start.as_mut() {
        let start_mut: &mut CombatStart = Arc::make_mut(start);
        if let Some(snap) = start_mut.snapshot.as_mut() {
            strip_logged_entities_from_snapshot(Arc::make_mut(snap));
        }
    }
    clean
}

fn resolve_card_name(cards: &[Card], card_id: Option<&str>, fallback: &str) -> String {
    card_id
        .and_then(|id| find_card(cards, id))
        .map(|card| card.name.clone())
        .or_else(|| card_id.map(str::to_owned))
        .unwrap_or_else(|| fallback.to_owned())
}

fn format_board(minions: &[Minion], cards: &[Card]) -> Vec<String> {
    minions
        .iter()
        .take(7)
        .map(|m| {
            let name = resolve_card_name(cards, m.card_id.as_deref(), "Minion");
            let atk = m.attack.unwrap_or(0);
            let hp = m.health.unwrap_or(0);
            if m.golden.unwrap_or(false) {
                format!("{name} [G] ({atk}/{hp})")
            } else {
                format!("{name} ({atk}/{hp})")
            }
        })
        .collect()
}

pub fn build_payload(
    ts_unix_ms: u128,
    kind: UnexpectedKind,
    pre_combat: bool,
    combat: &Combat,
    est: &observed::Estimate,
    cards: &[Card],
) -> UnexpectedOutcomePayload {
    let sim = &est.simulation;
    let real = combat.observed_damage.unwrap_or(0);
    let actual_outcome = if real > 0 {
        "win"
    } else if real == 0 {
        "tie"
    } else {
        "loss"
    };
    let win_pct = sim.resolved_pct(sim.wins);
    let tie_pct = sim.resolved_pct(sim.ties);
    let loss_pct = sim.resolved_pct(sim.losses);
    let lethal_pct = sim.resolved_pct(sim.lethal);
    let death_pct = sim.resolved_pct(sim.death);

    let friendly_hero = combat
        .snapshot
        .as_ref()
        .and_then(|s| s.friendly.hero.as_ref())
        .and_then(|h| h.card_id.as_deref())
        .map_or_else(
            || "Friendly".to_owned(),
            |id| resolve_card_name(cards, Some(id), "Friendly"),
        );
    let opponent_hero = combat
        .observed_opponent_hero
        .as_deref()
        .or_else(|| {
            combat
                .snapshot
                .as_ref()
                .and_then(|s| s.opposing.hero.as_ref())
                .and_then(|h| h.card_id.as_deref())
        })
        .map_or_else(
            || "Opponent".to_owned(),
            |id| resolve_card_name(cards, Some(id), "Opponent"),
        );

    let summary = format!(
        "Round {}: predicted {win_pct:.1}%W/{tie_pct:.1}%T/{loss_pct:.1}%L (Kill {lethal_pct:.1}% / Die {death_pct:.1}%), observed {actual_outcome} ({real:+})",
        combat.round
    );

    UnexpectedOutcomePayload {
        schema_version: 1,
        ts_unix_ms,
        app_version: crate::APP_VERSION,
        git_sha: crate::APP_GIT_SHA,
        kind,
        summary,
        round: combat.round,
        pre_combat,
        observed_damage: real,
        actual_outcome,
        friendly_ehp: combat.setup.friendly.effective_health,
        opponent_ehp: combat.setup.opposing.effective_health,
        friendly_hero,
        opponent_hero,
        friendly_board: format_board(&combat.friendly, cards),
        opponent_board: format_board(&combat.opposing, cards),
        predicted: PredictedSummary {
            win_pct,
            tie_pct,
            loss_pct,
            lethal_pct,
            death_pct,
            completed: sim.completed,
            min_damage: sim.damage.minimum,
            max_damage: sim.damage.maximum,
        },
        combat: sanitize_combat_for_report(combat),
    }
}

pub fn append_unexpected_outcome_line(path: &Path, payload: &UnexpectedOutcomePayload) {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        let _ = fs::create_dir_all(parent);
    }
    if fs::metadata(path).is_ok_and(|m| m.len() >= MAX_LOCAL_REPORT_BYTES) {
        let old = path.with_extension("jsonl.old");
        let _ = fs::rename(path, old);
    }
    let Ok(line) = serde_json::to_string(payload) else {
        return;
    };
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(file, "{line}");
    }
}

fn confirm_and_process_candidate(shared: &SharedRuntime, combat: &Combat, local_log_path: &Path) {
    let cards = shared.cards_snapshot();
    let settings = Settings {
        iterations: CONFIRM_ITERATIONS,
        precision: None,
        time_budget: Some(Duration::from_millis(CONFIRM_BUDGET_MS)),
        ..Settings::default()
    };
    let Ok((start_mode, est)) =
        observed::estimate_for_overlay_with_teammate(combat, None, &cards, settings)
    else {
        return;
    };
    let Some(kind) = detect_unexpected_outcome(combat, &est) else {
        return;
    };

    let ts_unix_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let payload = build_payload(
        ts_unix_ms,
        kind,
        start_mode == StartMode::PreCombat,
        combat,
        &est,
        &cards,
    );
    append_unexpected_outcome_line(local_log_path, &payload);

    let endpoint = DEFAULT_REPORT_ENDPOINT_URL.trim();
    if !shared.report_enabled.load(Ordering::Acquire) || endpoint.is_empty() {
        return;
    }
    let Ok(body) = serde_json::to_vec(&payload) else {
        return;
    };
    let token = (!DEFAULT_REPORT_TOKEN.is_empty()).then_some(DEFAULT_REPORT_TOKEN);
    let _ = updater::post_json(endpoint, &body, token);
}

#[cfg_attr(test, allow(dead_code))]
pub fn spawn_report_worker(shared: Arc<SharedRuntime>) -> Sender<ReportJob> {
    let (tx, rx) = mpsc::channel::<ReportJob>();
    let _ = thread::Builder::new()
        .name("cinder-report".into())
        .spawn(move || {
            #[cfg(windows)]
            {
                use windows_sys::Win32::System::Threading::{
                    GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
                };
                let _ =
                    unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
            }

            let mut seen: HashSet<(u32, u32, String)> = HashSet::new();
            let local_log_path = CinderConfig::unexpected_outcomes_path();

            while let Ok(job) = rx.recv() {
                if shared.shutdown.load(Ordering::Relaxed) {
                    break;
                }
                match job {
                    ReportJob::Candidate {
                        match_number,
                        round,
                        clock,
                        combat,
                    } => {
                        let key = (match_number, round, clock);
                        if seen.len() >= MAX_SEEN_KEYS {
                            seen.clear();
                        }
                        if !seen.insert(key) {
                            continue;
                        }
                        confirm_and_process_candidate(&shared, &combat, &local_log_path);
                    }
                }
            }
        });
    tx
}

#[cfg(test)]
mod tests {
    use super::*;
    use bg_sim_core::{DamageSummary, Simulation};
    use bg_state_engine::{CombatSetup, EntityState, Fighter, SideSnapshot};

    fn dummy_minion(id: &str) -> Minion {
        Minion {
            entity_id: 1,
            card_id: Some(id.to_owned()),
            position: 1,
            attack: Some(5),
            health: Some(5),
            keywords: Vec::new(),
            golden: Some(false),
            tavern_tier: Some(2),
            enchantments: Vec::new(),
        }
    }

    fn base_combat(observed_damage: Option<i16>, combat_resolved: bool) -> Combat {
        Combat {
            round: 7,
            clock: "12:00:00".to_owned(),
            expected_opponent_seat: Some(2),
            observed_opponent_seat: Some(2),
            observed_opponent_hero: Some("TB_BaconShop_HERO_01".to_owned()),
            observed_ghost: Some(false),
            friendly: vec![dummy_minion("BG_TEST_1")],
            opposing: vec![dummy_minion("BG_TEST_2")],
            setup: CombatSetup {
                friendly: Fighter {
                    effective_health: Some(15),
                    ..Default::default()
                },
                opposing: Fighter {
                    effective_health: Some(12),
                    ..Default::default()
                },
                ..Default::default()
            },
            observed_damage,
            snapshot: Some(Arc::new(CombatSnapshot {
                game: None,
                unassigned_effects: Vec::new(),
                anomalies: Vec::new(),
                friendly: SideSnapshot {
                    seat: 1,
                    player: None,
                    hero: None,
                    hero_powers: Vec::new(),
                    trinkets: Vec::new(),
                    quests: Vec::new(),
                    hand: Vec::new(),
                    minions: Vec::new(),
                    other: Vec::new(),
                    logged_entities: vec![EntityState {
                        entity_id: 999,
                        card_id: Some("DEAD_LOGGED_ENTITY".to_owned()),
                        ..Default::default()
                    }],
                },
                opposing: SideSnapshot {
                    seat: 2,
                    player: None,
                    hero: None,
                    hero_powers: Vec::new(),
                    trinkets: Vec::new(),
                    quests: Vec::new(),
                    hand: Vec::new(),
                    minions: Vec::new(),
                    other: Vec::new(),
                    logged_entities: vec![EntityState {
                        entity_id: 998,
                        card_id: Some("DEAD_OPP_ENTITY".to_owned()),
                        ..Default::default()
                    }],
                },
            })),
            start: None,
            combat_resolved,
            lookahead_revision: 1,
            estimated_combat_secs: None,
        }
    }

    fn base_estimate(
        wins: u32,
        ties: u32,
        losses: u32,
        lethal: u32,
        death: u32,
    ) -> observed::Estimate {
        observed::Estimate {
            simulation: Simulation {
                completed: wins + ties + losses,
                indeterminate: 0,
                wins,
                ties,
                losses,
                lethal,
                death,
                exact: false,
                budget_reached: false,
                converged: true,
                win_margin_95_percentage_points: Some(1.0),
                elapsed_ms: 5.0,
                worst_loss_trial: None,
                worst_loss_damage: None,
                best_win_trial: None,
                best_win_damage: None,
                first_attacker: Default::default(),
                second_attacker: Default::default(),
                friendly_deity_awakened: 0,
                opponent_deity_awakened: 0,
                damage: DamageSummary {
                    mean: Some(0.0),
                    minimum: Some(-10),
                    maximum: Some(10),
                    p10: Some(-5),
                    p90: Some(5),
                    distribution: Vec::new(),
                },
            },
            cards_absent_from_catalog: 0,
            minions_with_unmodeled_effects: 0,
            coverage_warnings: Vec::new(),
            unsupported_effects: Vec::new(),
        }
    }

    #[test]
    fn detects_impossible_outcomes_and_lethal_results() {
        // 100% Win predicted, actual loss (-8)
        let combat = base_combat(Some(-8), true);
        let est = base_estimate(1000, 0, 0, 0, 0);
        assert_eq!(
            detect_unexpected_outcome(&combat, &est),
            Some(UnexpectedKind::OutcomeImpossible)
        );

        // 0% Tie predicted, actual tie (0)
        let tie_combat = base_combat(Some(0), true);
        let tie_est = base_estimate(500, 0, 500, 0, 0);
        assert_eq!(
            detect_unexpected_outcome(&tie_combat, &tie_est),
            Some(UnexpectedKind::OutcomeImpossible)
        );

        // Loss was predicted, 0% Die predicted, actual lethal loss (-15 vs 15 ehp)
        let die_combat = base_combat(Some(-15), true);
        let die_est = base_estimate(500, 0, 500, 0, 0);
        assert_eq!(
            detect_unexpected_outcome(&die_combat, &die_est),
            Some(UnexpectedKind::LethalImpossible)
        );

        // 0% Kill predicted, actual lethal win (+12 vs 12 ehp) while win was > 0
        let kill_combat = base_combat(Some(12), true);
        let kill_est = base_estimate(900, 100, 0, 0, 0);
        assert_eq!(
            detect_unexpected_outcome(&kill_combat, &kill_est),
            Some(UnexpectedKind::LethalImpossible)
        );

        // Both outcome and lethal impossible
        let both_combat = base_combat(Some(-20), true);
        let both_est = base_estimate(1000, 0, 0, 0, 0);
        assert_eq!(
            detect_unexpected_outcome(&both_combat, &both_est),
            Some(UnexpectedKind::OutcomeAndLethalImpossible)
        );
    }

    #[test]
    fn skips_partial_unresolved_stalled_and_expected_combats() {
        // Unresolved combat
        let unresolved = base_combat(Some(-10), false);
        assert_eq!(
            detect_unexpected_outcome(&unresolved, &base_estimate(1000, 0, 0, 0, 0)),
            None
        );

        // Matching outcome
        let matched = base_combat(Some(5), true);
        assert_eq!(
            detect_unexpected_outcome(&matched, &base_estimate(1000, 0, 0, 0, 0)),
            None
        );

        // Stalled trials present
        let mut stalled = base_estimate(1000, 0, 0, 0, 0);
        stalled.simulation.indeterminate = 3;
        assert_eq!(
            detect_unexpected_outcome(&base_combat(Some(-5), true), &stalled),
            None
        );

        // Unsupported effects present (partial fight)
        let mut partial = base_estimate(1000, 0, 0, 0, 0);
        partial
            .unsupported_effects
            .push(observed::UnsupportedEffect {
                side: Some(bg_state_engine::CombatSide::Friendly),
                source: observed::EffectSource::Trinket,
                card_id: Some("BG_TEST".to_owned()),
                name: "Partial Trinket".to_owned(),
                carrier: None,
                detail: "unsupported".to_owned(),
                count: 1,
            });
        assert_eq!(
            detect_unexpected_outcome(&base_combat(Some(-5), true), &partial),
            None
        );
    }

    #[test]
    fn sanitize_and_jsonl_append_strip_logged_entities() {
        let combat = base_combat(Some(-9), true);
        let est = base_estimate(1000, 0, 0, 0, 0);
        let payload = build_payload(
            1_796_130_000_000,
            UnexpectedKind::OutcomeImpossible,
            true,
            &combat,
            &est,
            &[],
        );
        let snap = payload.combat.snapshot.as_ref().unwrap();
        assert!(snap.friendly.logged_entities.is_empty());
        assert!(snap.opposing.logged_entities.is_empty());

        let path =
            std::env::temp_dir().join(format!("cinder_report_test_{}.jsonl", std::process::id()));
        let _ = fs::remove_file(&path);
        append_unexpected_outcome_line(&path, &payload);
        let raw = fs::read_to_string(&path).expect("unexpected outcome jsonl written");
        let parsed: serde_json::Value = serde_json::from_str(raw.trim()).expect("valid json line");
        assert_eq!(parsed["schema_version"], 1);
        assert_eq!(parsed["kind"], "outcome_impossible");
        assert_eq!(parsed["round"], 7);
        let _ = fs::remove_file(&path);
    }
}
