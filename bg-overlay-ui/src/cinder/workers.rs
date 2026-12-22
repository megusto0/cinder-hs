use super::config::{CinderConfig, OddsDisplayMode};
use super::models::{
    AuditJob, GameMode, LiveFriendlyState, LiveMatchState, LogStatus, MatchDetailEntry,
    MatchRecord, MatchSummaryEntry, OptimizeOutcome, SimJob, SimOutput, SimSummary, SlotDelta,
    StorageReply, StorageReq, TechSuggestion, build_dbf_name_map, build_live_sim_payload,
    empty_overlay_state, evaluate_bg_counters, find_card, has_last_opponent_card_visible,
    local_utc_offset_secs, normalize_match_key, snapshot_to_live_record_with_session,
    snapshot_to_overlay_state,
};
use super::report::{ReportJob, detect_unexpected_outcome};
use crate::hdt_overlay::{
    assets::{
        request_repaint_registered_overlay, request_repaint_registered_overlays,
        request_repaint_root_companion, set_root_companion_occluded,
    },
    counters::hs_popout_overlaps_counters,
    leaderboard::hovered_opponent_index,
    pool::{CombatBarPhase, CombatOdds, OverlayPhase},
    right_rail::RightRailState,
};
#[cfg(windows)]
use crate::windows;
#[cfg(windows)]
pub use crate::windows::ClientRect;
use bg_card_db::Card;
use bg_log_watcher::{LatestUpdate, MatchSpan};
use bg_sim_core::{
    Keyword, PermEval, Settings, Simulation, StartMode, analyze_key_swings,
    compile_scenario_with_mode, eval_scenarios_low_priority_cancellable, eval_scenarios_par,
    observed, replay_combat_steps, simulate_with_mode,
};
use bg_state_engine::{
    Change, Combat, LiveBgCounterState, Phase, Snapshot, Tracker, parse_build_info,
};
use bg_storage::{RoundOddsRow, RoundOrderAuditRow, Store};
use eframe::egui::{self, Pos2, Rect, Vec2, ViewportId};
#[cfg(not(test))]
use std::time::{SystemTime, UNIX_EPOCH};
use std::{
    collections::{HashMap, HashSet},
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, RwLock,
        atomic::{AtomicBool, AtomicIsize, AtomicU64, Ordering},
        mpsc::{Receiver, Sender},
    },
    thread,
    time::{Duration, Instant},
};

#[cfg(not(windows))]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ClientRect {
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
    pub dpi: u32,
}

pub fn overlay_viewport_id() -> ViewportId {
    ViewportId::from_hash_of("cinder-hdt-overlay")
}

pub fn overlay_hud_viewport_id() -> ViewportId {
    ViewportId::from_hash_of("cinder-overlay-hud")
}

pub fn overlay_rail_viewport_id() -> ViewportId {
    ViewportId::from_hash_of("cinder-overlay-rail")
}

pub fn overlay_popover_viewport_id() -> ViewportId {
    ViewportId::from_hash_of("cinder-overlay-popover")
}

pub fn request_repaint_live_overlays(ctx: &egui::Context) {
    request_repaint_registered_overlays(ctx);
}

#[derive(Clone, Debug)]
pub struct OverlayWindowState {
    pub game_client: Option<ClientRect>,
    pub visible: bool,
    pub cursor_logical: Option<Pos2>,
    pub hovered_slot: Option<usize>,
    pub pinned: bool,
    pub lobby_toggle_seq: u64,
    pub close_popover_seq: u64,
    pub companion_toggle_seq: u64,
    pub pixels_per_point: f32,
}

impl Default for OverlayWindowState {
    fn default() -> Self {
        Self {
            game_client: None,
            visible: false,
            cursor_logical: None,
            hovered_slot: None,
            pinned: false,
            lobby_toggle_seq: 0,
            close_popover_seq: 0,
            companion_toggle_seq: 0,
            pixels_per_point: 1.0,
        }
    }
}

#[allow(dead_code)]
#[derive(Clone, Debug)]
pub struct MmrLookupState {
    pub mmr: Option<u32>,
    pub status: String,
}

impl Default for MmrLookupState {
    fn default() -> Self {
        Self {
            mmr: None,
            status: "Placement-only (no BattleTag)".to_owned(),
        }
    }
}

pub struct SharedRuntime {
    pub live: RwLock<LiveMatchState>,
    pub overlay_win: Mutex<OverlayWindowState>,
    pub storage_tx: Mutex<Option<Sender<StorageReq>>>,
    pub log_gen: AtomicU64,
    pub logs_dir: RwLock<Option<PathBuf>>,
    pub db_path: PathBuf,
    pub cards: RwLock<Arc<Vec<Card>>>,
    pub last_opp_card_ids: RwLock<Arc<HashSet<String>>>,
    pub storage_error: Mutex<Option<String>>,
    pub power_log_configured: AtomicBool,
    #[allow(dead_code)]
    pub mmr: Mutex<MmrLookupState>,
    #[allow(dead_code)]
    pub mmr_gen: AtomicU64,
    pub sim_gen: AtomicU64,
    pub audit_yield: AtomicBool,
    pub hs_running: AtomicBool,
    pub live_match_active: AtomicBool,
    pub has_counters: AtomicBool,
    pub has_partial_details: AtomicBool,
    pub odds_hover_reveal: AtomicBool,
    pub popover_open: AtomicBool,
    pub sim_busy: AtomicBool,
    pub live_completed_matches: AtomicU64,
    pub root_hwnd: AtomicIsize,
    pub shutdown: AtomicBool,
    pub report_enabled: AtomicBool,
    pub report_tx: Mutex<Option<Sender<ReportJob>>>,
}

impl SharedRuntime {
    pub fn new(config: &CinderConfig, db_path: PathBuf, cards: Arc<Vec<Card>>) -> Self {
        let dir = {
            let trimmed = config.hs_logs_dir.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(PathBuf::from(trimmed))
            }
        };
        let mmr_status = if config.battletag.trim().is_empty() {
            "Placement-only (no BattleTag)".to_owned()
        } else {
            "Checking public leaderboard...".to_owned()
        };
        let initial_status = if dir.as_deref().is_some_and(Path::is_dir) {
            LogStatus::WaitingForHs
        } else if dir.is_some() {
            LogStatus::InvalidDir
        } else {
            LogStatus::NoDir
        };
        let live = LiveMatchState {
            log_status: initial_status,
            ..Default::default()
        };
        Self {
            live: RwLock::new(live),
            overlay_win: Mutex::new(OverlayWindowState::default()),
            storage_tx: Mutex::new(None),
            log_gen: AtomicU64::new(0),
            logs_dir: RwLock::new(dir),
            db_path,
            cards: RwLock::new(cards),
            last_opp_card_ids: RwLock::new(Arc::new(HashSet::new())),
            storage_error: Mutex::new(None),
            power_log_configured: AtomicBool::new(true),
            mmr: Mutex::new(MmrLookupState {
                mmr: None,
                status: mmr_status,
            }),
            mmr_gen: AtomicU64::new(0),
            sim_gen: AtomicU64::new(0),
            audit_yield: AtomicBool::new(false),
            hs_running: AtomicBool::new(false),
            live_match_active: AtomicBool::new(false),
            has_counters: AtomicBool::new(false),
            has_partial_details: AtomicBool::new(false),
            odds_hover_reveal: AtomicBool::new(
                config.overlay_odds_mode == OddsDisplayMode::HoverOnly,
            ),
            popover_open: AtomicBool::new(false),
            sim_busy: AtomicBool::new(false),
            live_completed_matches: AtomicU64::new(0),
            root_hwnd: AtomicIsize::new(0),
            shutdown: AtomicBool::new(false),
            report_enabled: AtomicBool::new(config.auto_report_unexpected_outcomes),
            report_tx: Mutex::new(None),
        }
    }

    pub fn cards_snapshot(&self) -> Arc<Vec<Card>> {
        Arc::clone(&self.cards.read().unwrap())
    }

    pub fn set_cards(&self, cards: Arc<Vec<Card>>) {
        *self.cards.write().unwrap() = cards;
    }

    pub fn last_opp_cards_snapshot(&self) -> Arc<HashSet<String>> {
        Arc::clone(&self.last_opp_card_ids.read().unwrap())
    }

    pub fn set_last_opp_cards(&self, ids: Arc<HashSet<String>>) {
        *self.last_opp_card_ids.write().unwrap() = ids;
    }

    pub fn set_storage_error(&self, msg: String) {
        *self.storage_error.lock().unwrap() = Some(msg);
    }

    pub fn clear_storage_error(&self) {
        *self.storage_error.lock().unwrap() = None;
    }

    #[cfg_attr(test, allow(dead_code))]
    pub fn set_report_tx(&self, tx: Sender<ReportJob>) {
        *self.report_tx.lock().unwrap() = Some(tx);
    }

    #[cfg_attr(test, allow(dead_code))]
    pub fn set_report_enabled(&self, enabled: bool) {
        self.report_enabled.store(enabled, Ordering::Release);
    }

    pub fn send_report_candidate(&self, job: ReportJob) {
        if let Some(tx) = self.report_tx.lock().unwrap().as_ref() {
            let _ = tx.send(job);
        }
    }

    pub fn refresh_power_log_configured(&self) -> bool {
        let ok = is_power_log_configured();
        self.power_log_configured.store(ok, Ordering::Release);
        ok
    }

    pub fn compute_log_status(
        &self,
        log_connected: bool,
        hs_running: bool,
        in_match: bool,
    ) -> LogStatus {
        if in_match {
            return LogStatus::InMatch;
        }
        let dir_guard = self.logs_dir.read().unwrap();
        let Some(dir) = dir_guard.as_deref() else {
            return LogStatus::NoDir;
        };
        if !dir.is_dir() {
            return LogStatus::InvalidDir;
        }
        drop(dir_guard);
        if !self.power_log_configured.load(Ordering::Acquire) {
            return LogStatus::PowerLogDisabled;
        }
        if hs_running {
            if log_connected {
                LogStatus::Tailing
            } else {
                LogStatus::WaitingForLog
            }
        } else {
            LogStatus::WaitingForHs
        }
    }

    pub fn refresh_audit_yield(&self) {
        self.audit_yield.store(
            self.live_match_active.load(Ordering::Acquire) || self.sim_busy.load(Ordering::Acquire),
            Ordering::Release,
        );
    }

    pub fn set_storage_tx(&self, tx: Sender<StorageReq>) {
        *self.storage_tx.lock().unwrap() = Some(tx);
    }

    pub fn send_storage(&self, req: StorageReq) {
        let tx_opt = self.storage_tx.lock().unwrap().as_ref().cloned();
        if let Some(tx) = tx_opt {
            let _ = tx.send(req);
        }
    }
}

pub fn is_power_log_configured() -> bool {
    let Some(path) = bg_log_watcher::default_log_config() else {
        return false;
    };
    let Ok(contents) = fs::read_to_string(path) else {
        return false;
    };
    let mut in_power = false;
    let mut has_file_printing = false;
    let mut has_log_level = false;
    for raw in contents.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            in_power = line.eq_ignore_ascii_case("[Power]");
            continue;
        }
        if !in_power {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            let k = k.trim();
            let v = v.trim();
            if k.eq_ignore_ascii_case("FilePrinting") && v.eq_ignore_ascii_case("true") {
                has_file_printing = true;
            } else if k.eq_ignore_ascii_case("LogLevel") && v == "1" {
                has_log_level = true;
            }
        }
    }
    has_file_printing && has_log_level
}

pub fn spawn_sim_worker(
    ctx: egui::Context,
    shared: Arc<SharedRuntime>,
    rx: Receiver<SimJob>,
    tx: Sender<SimOutput>,
) {
    thread::spawn(move || {
        let mut store = Store::open(&shared.db_path).ok();
        let hud_vp = overlay_hud_viewport_id();

        while let Ok(job) = rx.recv() {
            if shared.shutdown.load(Ordering::Relaxed) {
                break;
            }
            match job {
                SimJob::LiveCombat {
                    generation,
                    match_number,
                    round,
                    clock,
                    combat,
                    teammate,
                    is_current,
                    db_match_id,
                } => {
                    let _ = clock;
                    let mut cards = shared.cards_snapshot();
                    if cards.is_empty() {
                        let deadline = Instant::now() + Duration::from_millis(400);
                        while cards.is_empty()
                            && !shared.shutdown.load(Ordering::Relaxed)
                            && Instant::now() < deadline
                        {
                            thread::sleep(Duration::from_millis(10));
                            cards = shared.cards_snapshot();
                        }
                    }
                    let (pre_combat, estimate) =
                        run_live_combat_estimate(&combat, teammate.as_ref(), &cards);
                    let Ok(est) = estimate else {
                        let mut updated = false;
                        {
                            let mut live = shared.live.write().unwrap();
                            if live.live_odds_gen == generation {
                                Arc::make_mut(&mut live.overlay_state).odds.calculating = false;
                                live.state_revision += 1;
                                updated = true;
                            }
                        }
                        if updated {
                            request_repaint_registered_overlay(&ctx, hud_vp);
                            request_repaint_root_companion(&ctx);
                        }
                        continue;
                    };

                    let odds = estimate_to_overlay_odds(&est, is_current);
                    let partial_details: Vec<String> = est
                        .unsupported_effects
                        .iter()
                        .map(observed::UnsupportedEffect::describe)
                        .collect();
                    let row = estimate_to_round_odds_row(round, pre_combat, &est);

                    {
                        let mut live = shared.live.write().unwrap();
                        let same_match = live
                            .snapshot
                            .as_ref()
                            .is_some_and(|s| s.match_number == match_number);
                        let match_active = same_match
                            && live.overlay_state.phase != OverlayPhase::GameOver
                            && live
                                .snapshot
                                .as_ref()
                                .is_some_and(|s| s.phase != Phase::Lobby);
                        if match_active && live.live_odds_gen == generation {
                            let mut updated_odds = odds;
                            if matches!(
                                live.overlay_state.odds.bar_phase,
                                CombatBarPhase::CurrentCombat | CombatBarPhase::PreviousCombat
                            ) {
                                updated_odds.bar_phase = live.overlay_state.odds.bar_phase;
                            }
                            let has_partial = !partial_details.is_empty();
                            let ov = Arc::make_mut(&mut live.overlay_state);
                            ov.odds = updated_odds;
                            ov.partial_details = partial_details;
                            shared
                                .has_partial_details
                                .store(has_partial, Ordering::Release);
                        }
                        if same_match
                            && let Some(record) = live.active_match_record.as_mut()
                            && let Some(entry) = record.rounds.iter_mut().find(|r| r.round == round)
                        {
                            entry.predicted_win_pct = Some(row.win_pct);
                            entry.predicted_tie_pct = Some(row.tie_pct);
                            entry.predicted_loss_pct = Some(row.loss_pct);
                            entry.predicted_lethal_pct = Some(row.lethal_pct);
                            entry.predicted_death_pct = Some(row.death_pct);
                            entry.predicted_avg_dmg_dealt = Some(row.avg_dmg_dealt);
                            entry.predicted_avg_dmg_taken = Some(row.avg_dmg_taken);
                            entry.first_attacker_win_pct = row.first_attacker_win_pct;
                            entry.second_attacker_win_pct = row.second_attacker_win_pct;
                            entry.pre_combat = row.pre_combat;
                            entry.partial_effects = row.partial_effects;
                            entry.omitted_summary = row.omitted_summary.clone();
                        }
                        live.state_revision += 1;
                    }

                    let resolved_match_id = db_match_id.or_else(|| {
                        let live = shared.live.read().unwrap();
                        live.snapshot
                            .as_ref()
                            .filter(|s| s.match_number == match_number)
                            .and(live.db_match_id)
                    });
                    #[cfg(not(test))]
                    {
                        let ts_unix_ms = SystemTime::now()
                            .duration_since(UNIX_EPOCH)
                            .unwrap_or_default()
                            .as_millis();
                        let entry = LiveSimBenchEntry::from_estimate(
                            ts_unix_ms,
                            &clock,
                            match_number,
                            resolved_match_id,
                            round,
                            is_current,
                            pre_combat,
                            &combat,
                            &est,
                            &row,
                        );
                        append_live_sim_bench_line(&CinderConfig::live_sim_bench_path(), &entry);
                    }
                    #[cfg(test)]
                    let _ = clock;
                    if teammate.is_none() && detect_unexpected_outcome(&combat, &est).is_some() {
                        shared.send_report_candidate(ReportJob::Candidate {
                            match_number,
                            round,
                            clock: clock.clone(),
                            combat,
                        });
                    }
                    if let Some(match_id) = resolved_match_id {
                        if store.is_none() {
                            store = Store::open(&shared.db_path).ok();
                        }
                        if let Some(db) = store.as_ref()
                            && db.save_round_odds(match_id, &row).is_ok()
                        {
                            shared.send_storage(StorageReq::RefreshMatch {
                                match_id,
                                is_new_save: false,
                            });
                        }
                    }

                    request_repaint_registered_overlay(&ctx, hud_vp);
                    request_repaint_root_companion(&ctx);
                }
                SimJob::ManualSim {
                    generation,
                    request_id,
                    scenario,
                    start_mode,
                    iterations,
                    seed,
                    is_preview,
                    partial_effects,
                    partial_details,
                    friendly_names: _,
                    opponent_names: _,
                } => {
                    if shared.sim_gen.load(Ordering::Acquire) != generation {
                        continue;
                    }
                    let budget = if is_preview {
                        Duration::from_millis(250)
                    } else {
                        Duration::from_secs(3)
                    };
                    let settings = Settings {
                        iterations: iterations.clamp(1, 1_000_000),
                        seed,
                        time_budget: Some(budget),
                        precision: None,
                    };
                    match simulate_with_mode(&scenario, settings, start_mode) {
                        Ok(sim) => {
                            if shared.sim_gen.load(Ordering::Acquire) != generation {
                                continue;
                            }
                            let elapsed_ms = sim.elapsed_ms;
                            let mut summary =
                                SimSummary::from_simulation(&sim, seed, is_preview, Vec::new());
                            summary.partial_effects = partial_effects;
                            summary.partial_details = partial_details;
                            let _ = tx.send(SimOutput::ManualResult {
                                generation,
                                request_id,
                                summary,
                                elapsed_ms,
                            });
                        }
                        Err(err) => {
                            if shared.sim_gen.load(Ordering::Acquire) != generation {
                                continue;
                            }
                            let _ = tx.send(SimOutput::Error {
                                request_id,
                                message: format!("{err:#}"),
                            });
                        }
                    }
                    ctx.request_repaint_of(ViewportId::ROOT);
                }
                SimJob::SlotDeltaSweep {
                    generation,
                    scenario,
                    start_mode,
                    src_idx,
                } => {
                    if shared.sim_gen.load(Ordering::Acquire) != generation {
                        continue;
                    }
                    let n = scenario.friendly.minions.len();
                    if n >= 2 && src_idx < n {
                        let canon = canonical_board_and_seed(&scenario, start_mode);
                        if let Ok(compiled) =
                            compile_scenario_with_mode(&canon.canon_scenario, start_mode)
                        {
                            let canon_orders: Vec<Vec<usize>> = (0..n)
                                .map(|dst| {
                                    let mut order: Vec<usize> =
                                        (0..n).filter(|&i| i != src_idx).collect();
                                    order.insert(dst, src_idx);
                                    order.into_iter().map(|i| canon.orig_to_canon[i]).collect()
                                })
                                .collect();
                            let evals = compiled.eval_friendly_permutations_par(
                                &canon_orders,
                                4_000,
                                canon.canon_seed,
                            );
                            if shared.sim_gen.load(Ordering::Acquire) != generation {
                                continue;
                            }
                            let deltas = compute_paired_slot_deltas(&evals, src_idx);
                            let _ = tx.send(SimOutput::SlotDeltas {
                                generation,
                                src_idx,
                                deltas,
                            });
                            ctx.request_repaint_of(ViewportId::ROOT);
                        }
                    }
                }
                SimJob::TechScan {
                    generation,
                    scenario,
                    start_mode,
                    target_idx,
                    baseline_win_pct,
                    seed,
                    active_tribes,
                    low_priority,
                } => {
                    if shared.sim_gen.load(Ordering::Acquire) != generation {
                        let _ = tx.send(SimOutput::TechScanCancelled { generation });
                        ctx.request_repaint_of(ViewportId::ROOT);
                        continue;
                    }
                    let cards = shared.cards_snapshot();
                    let Some(suggestions) = run_tech_scan(
                        &scenario,
                        start_mode,
                        target_idx,
                        baseline_win_pct,
                        seed,
                        &cards,
                        &active_tribes,
                        low_priority,
                        &shared.sim_gen,
                        generation,
                    ) else {
                        let _ = tx.send(SimOutput::TechScanCancelled { generation });
                        ctx.request_repaint_of(ViewportId::ROOT);
                        continue;
                    };
                    if shared.sim_gen.load(Ordering::Acquire) != generation {
                        let _ = tx.send(SimOutput::TechScanCancelled { generation });
                        ctx.request_repaint_of(ViewportId::ROOT);
                        continue;
                    }
                    let _ = tx.send(SimOutput::TechScanResult {
                        generation,
                        target_idx,
                        suggestions,
                    });
                    ctx.request_repaint_of(ViewportId::ROOT);
                }
                SimJob::OptimizeOrder {
                    request_id,
                    scenario,
                    start_mode,
                    seed,
                } => {
                    match run_order_optimization(&scenario, start_mode, seed) {
                        Ok(outcome) => {
                            let _ = tx.send(SimOutput::OptimizeResult {
                                request_id,
                                outcome,
                            });
                        }
                        Err(err) => {
                            let _ = tx.send(SimOutput::Error {
                                request_id,
                                message: format!("{err:#}"),
                            });
                        }
                    }
                    ctx.request_repaint_of(ViewportId::ROOT);
                }
                SimJob::ReplaySteps {
                    request_id,
                    scenario,
                    start_mode,
                    seed,
                    trial_index,
                    is_best_win,
                    friendly_names,
                    opponent_names,
                } => {
                    match replay_combat_steps(
                        &scenario,
                        seed,
                        trial_index,
                        start_mode,
                        &friendly_names,
                        &opponent_names,
                    ) {
                        Ok(steps) => {
                            let _ = tx.send(SimOutput::ReplayStepsResult {
                                request_id,
                                is_best_win,
                                steps,
                            });
                        }
                        Err(err) => {
                            let _ = tx.send(SimOutput::Error {
                                request_id,
                                message: format!("{err:#}"),
                            });
                        }
                    }
                    ctx.request_repaint_of(ViewportId::ROOT);
                }
                SimJob::AnalyzeKeySwings {
                    generation,
                    request_id,
                    scenario,
                    start_mode,
                    iterations,
                    seed,
                } => {
                    if shared.sim_gen.load(Ordering::Acquire) != generation {
                        continue;
                    }
                    match analyze_key_swings(&scenario, start_mode, iterations, seed) {
                        Ok(report) => {
                            if shared.sim_gen.load(Ordering::Acquire) == generation {
                                let _ = tx.send(SimOutput::KeySwingsResult {
                                    generation,
                                    request_id,
                                    report,
                                });
                            }
                        }
                        Err(err) => {
                            let _ = tx.send(SimOutput::Error {
                                request_id,
                                message: format!("{err:#}"),
                            });
                        }
                    }
                    ctx.request_repaint_of(ViewportId::ROOT);
                }
                SimJob::BackfillMatchRounds {
                    db_match_id,
                    match_key,
                } => {
                    if store.is_none() {
                        store = Store::open(&shared.db_path).ok();
                    }
                    let existing_odds: HashSet<u32> = store
                        .as_ref()
                        .and_then(|db| db.load_round_odds(db_match_id).ok())
                        .unwrap_or_default()
                        .into_iter()
                        .map(|r| r.round)
                        .collect();
                    let pending: Vec<bg_state_engine::Combat> = store
                        .as_ref()
                        .and_then(|db| db.load_combats(db_match_id, None).ok())
                        .unwrap_or_default()
                        .into_iter()
                        .filter(|c| !existing_odds.contains(&c.round))
                        .collect();
                    let total = pending.len() as u32;
                    let mut failed = 0_u32;
                    let _ = tx.send(SimOutput::BackfillProgress {
                        match_key: match_key.clone(),
                        done: 0,
                        total,
                        failed,
                    });
                    ctx.request_repaint_of(ViewportId::ROOT);
                    let settings = Settings {
                        iterations: 4_000,
                        precision: None,
                        time_budget: Some(Duration::from_millis(200)),
                        ..Settings::default()
                    };
                    let cards = shared.cards_snapshot();
                    let mut saved_any = false;
                    for (idx, combat) in pending.into_iter().enumerate() {
                        if shared.shutdown.load(Ordering::Relaxed) {
                            break;
                        }
                        if let Ok((mode, est)) = observed::estimate_for_overlay_with_teammate(
                            &combat, None, &cards, settings,
                        ) {
                            let row = estimate_to_round_odds_row(
                                combat.round,
                                mode == StartMode::PreCombat,
                                &est,
                            );
                            if let Some(db) = store.as_ref()
                                && db.save_round_odds(db_match_id, &row).is_ok()
                            {
                                saved_any = true;
                            }
                            let _ = tx.send(SimOutput::RoundOddsBackfilled {
                                match_key: match_key.clone(),
                                round: row.round,
                                win_pct: row.win_pct,
                                tie_pct: row.tie_pct,
                                loss_pct: row.loss_pct,
                                lethal_pct: row.lethal_pct,
                                death_pct: row.death_pct,
                                avg_dmg_dealt: row.avg_dmg_dealt,
                                avg_dmg_taken: row.avg_dmg_taken,
                                first_attacker_win_pct: row.first_attacker_win_pct,
                                second_attacker_win_pct: row.second_attacker_win_pct,
                                pre_combat: row.pre_combat,
                                partial_effects: row.partial_effects,
                                omitted_summary: row.omitted_summary,
                            });
                        } else {
                            failed += 1;
                        }
                        let _ = tx.send(SimOutput::BackfillProgress {
                            match_key: match_key.clone(),
                            done: (idx + 1) as u32,
                            total,
                            failed,
                        });
                        ctx.request_repaint_of(ViewportId::ROOT);
                    }
                    if saved_any {
                        shared.send_storage(StorageReq::RefreshMatch {
                            match_id: db_match_id,
                            is_new_save: false,
                        });
                    }
                    let _ = tx.send(SimOutput::BackfillFinished { match_key, failed });
                    ctx.request_repaint_of(ViewportId::ROOT);
                }
                SimJob::SimulateRoundOdds {
                    db_match_id,
                    match_key,
                    round,
                    combat,
                    teammate,
                } => {
                    let settings = Settings {
                        iterations: 4_000,
                        precision: None,
                        time_budget: Some(Duration::from_millis(200)),
                        ..Settings::default()
                    };
                    let cards = shared.cards_snapshot();
                    if let Ok((mode, est)) = observed::estimate_for_overlay_with_teammate(
                        &combat,
                        teammate.as_ref(),
                        &cards,
                        settings,
                    ) {
                        let row =
                            estimate_to_round_odds_row(round, mode == StartMode::PreCombat, &est);
                        if let Some(db_id) = db_match_id {
                            if store.is_none() {
                                store = Store::open(&shared.db_path).ok();
                            }
                            if let Some(db) = store.as_ref()
                                && db.save_round_odds(db_id, &row).is_ok()
                            {
                                shared.send_storage(StorageReq::RefreshMatch {
                                    match_id: db_id,
                                    is_new_save: false,
                                });
                            }
                        }
                        let _ = tx.send(SimOutput::RoundOddsBackfilled {
                            match_key,
                            round: row.round,
                            win_pct: row.win_pct,
                            tie_pct: row.tie_pct,
                            loss_pct: row.loss_pct,
                            lethal_pct: row.lethal_pct,
                            death_pct: row.death_pct,
                            avg_dmg_dealt: row.avg_dmg_dealt,
                            avg_dmg_taken: row.avg_dmg_taken,
                            first_attacker_win_pct: row.first_attacker_win_pct,
                            second_attacker_win_pct: row.second_attacker_win_pct,
                            pre_combat: row.pre_combat,
                            partial_effects: row.partial_effects,
                            omitted_summary: row.omitted_summary,
                        });
                    } else {
                        let _ = tx.send(SimOutput::RoundOddsFailed { match_key, round });
                    }
                    ctx.request_repaint_of(ViewportId::ROOT);
                }
            }
        }
    });
}

fn build_tech_minion(
    card_id: &str,
    tier: u8,
    attack: i32,
    health: i32,
    keywords: &[&str],
    cards: &[Card],
) -> bg_sim_core::Minion {
    let raw = bg_state_engine::Minion {
        entity_id: 990_000,
        card_id: Some(card_id.to_owned()),
        position: 1,
        attack: Some(attack),
        health: Some(health),
        keywords: keywords.iter().map(|&k| k.to_owned()).collect(),
        golden: Some(false),
        tavern_tier: Some(tier),
        enchantments: Vec::new(),
    };
    if let Ok(mut parsed) =
        observed::board_minions(&[raw], cards, bg_state_engine::Fighter::default())
        && let Some(first) = parsed.pop()
    {
        return first.stats;
    }
    let parsed_kws = keywords
        .iter()
        .filter_map(|&kw| match kw {
            "TAUNT" => Some(Keyword::Taunt),
            "DIVINE_SHIELD" => Some(Keyword::DivineShield),
            "REBORN" => Some(Keyword::Reborn),
            "VENOMOUS" => Some(Keyword::Venomous),
            "POISONOUS" => Some(Keyword::Poisonous),
            "WINDFURY" => Some(Keyword::Windfury),
            "STEALTH" => Some(Keyword::Stealth),
            "RESILIENT" => Some(Keyword::Resilient),
            "CLEAVE" => Some(Keyword::Cleave),
            _ => None,
        })
        .collect();
    bg_sim_core::Minion {
        attack,
        health,
        tier,
        keywords: parsed_kws,
        ..Default::default()
    }
}

struct CanonicalBoard {
    canon_scenario: bg_sim_core::Scenario,
    orig_keys: Vec<String>,
    canon_keys: Vec<String>,
    canon_to_orig: Vec<usize>,
    orig_to_canon: Vec<usize>,
    canon_seed: u64,
}

fn canonical_board_and_seed(
    scenario: &bg_sim_core::Scenario,
    start_mode: StartMode,
) -> CanonicalBoard {
    let n = scenario.friendly.minions.len();
    let orig_keys: Vec<String> = scenario
        .friendly
        .minions
        .iter()
        .map(|m| format!("{m:?}"))
        .collect();
    let mut canon_entries: Vec<(String, usize)> = orig_keys
        .iter()
        .cloned()
        .enumerate()
        .map(|(i, k)| (k, i))
        .collect();
    canon_entries.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    let canon_to_orig: Vec<usize> = canon_entries.iter().map(|&(_, orig_i)| orig_i).collect();
    let canon_keys: Vec<String> = canon_entries.into_iter().map(|(k, _)| k).collect();
    let mut orig_to_canon = vec![0_usize; n];
    for (canon_i, &orig_i) in canon_to_orig.iter().enumerate() {
        orig_to_canon[orig_i] = canon_i;
    }

    let mut canon_scenario = scenario.clone();
    canon_scenario.friendly.minions = canon_to_orig
        .iter()
        .map(|&orig_i| scenario.friendly.minions[orig_i].clone())
        .collect();
    let canon_seed = fnv1a_64(format!("{canon_scenario:?}|{start_mode:?}").as_bytes());
    CanonicalBoard {
        canon_scenario,
        orig_keys,
        canon_keys,
        canon_to_orig,
        orig_to_canon,
        canon_seed,
    }
}

/// Computes win-% and avg-damage-taken deltas relative to the identity order `evals[src_idx]`
/// within the same CRN batch, guaranteeing zero deltas at `src_idx`.
fn compute_paired_slot_deltas(evals: &[PermEval], src_idx: usize) -> Vec<SlotDelta> {
    let zero = SlotDelta {
        delta_win_pct: 0.0,
        delta_avg_dmg_taken: 0.0,
    };
    let Some(base) = evals.get(src_idx).filter(|eval| eval.completed > 0) else {
        return vec![zero; evals.len()];
    };
    let base_win = base.win_pct();
    let base_dmg = base.avg_dmg_taken();
    evals
        .iter()
        .enumerate()
        .map(|(dst, eval)| {
            if dst == src_idx || eval.completed == 0 {
                zero
            } else {
                SlotDelta {
                    delta_win_pct: eval.win_pct() - base_win,
                    delta_avg_dmg_taken: eval.avg_dmg_taken() - base_dmg,
                }
            }
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn run_tech_scan(
    scenario: &bg_sim_core::Scenario,
    start_mode: StartMode,
    target_idx: usize,
    baseline_win_pct: f32,
    seed: u64,
    cards: &[Card],
    active_tribes: &[String],
    low_priority: bool,
    sim_gen: &AtomicU64,
    expected_gen: u64,
) -> Option<Vec<TechSuggestion>> {
    use bg_sim_core::Tribe as SimTribe;

    let n = scenario.friendly.minions.len();
    if target_idx >= n || scenario.opponent.minions.is_empty() {
        return Some(Vec::new());
    }

    #[derive(Clone, Copy)]
    enum SlotPolicy {
        /// Front, target's current slot, and backline.
        Any,
        /// Front, mid-board (gives room to summon on 7-minion boards), and backline.
        SummonSpread,
        /// Frontline opener (e.g. Sin'dorei, Cleave, Macaw).
        FrontOnly,
        /// Front or backline Taunt / Start-of-Combat unit.
        FrontOrBack,
        /// Protected backline aura (e.g. Titus Rivendare).
        Backline,
    }

    #[derive(Clone, Copy)]
    enum BoardReq {
        Any,
        HasDeathrattle,
        HasTribe(SimTribe),
        HasHandMinions { min_attack: i32 },
    }

    struct TechSpec {
        label: &'static str,
        card_id: &'static str,
        tier: u8,
        attack: i32,
        health: i32,
        keywords: &'static [&'static str],
        /// Required lobby tribe (`None` = Neutral / available in every lobby).
        lobby_tribe: Option<&'static str>,
        board_req: BoardReq,
        slots: SlotPolicy,
        season_15_only: bool,
    }

    const TECH_POOL: &[TechSpec] = &[
        // --- Universal Neutral techs ---
        TechSpec {
            label: "Leeroy the Reckless",
            card_id: "BG23_318",
            tier: 5,
            attack: 6,
            health: 2,
            keywords: &["DEATHRATTLE"],
            lobby_tribe: None,
            board_req: BoardReq::Any,
            slots: SlotPolicy::Any,
            season_15_only: false,
        },
        TechSpec {
            label: "Deadly Spore",
            card_id: "BGS_131",
            tier: 3,
            attack: 1,
            health: 1,
            keywords: &["VENOMOUS"],
            lobby_tribe: None,
            board_req: BoardReq::Any,
            slots: SlotPolicy::Any,
            season_15_only: false,
        },
        TechSpec {
            label: "Sin'dorei Straight Shot",
            card_id: "BG25_016",
            tier: 4,
            attack: 3,
            health: 4,
            keywords: &["DIVINE_SHIELD", "WINDFURY", "BACON_RALLY"],
            lobby_tribe: None,
            board_req: BoardReq::Any,
            slots: SlotPolicy::FrontOnly,
            season_15_only: false,
        },
        TechSpec {
            label: "Boom-in-a-Box",
            card_id: "BG36_620",
            tier: 4,
            attack: 5,
            health: 10,
            keywords: &["START_OF_COMBAT", "TAUNT", "TRIGGER_VISUAL"],
            lobby_tribe: None,
            board_req: BoardReq::Any,
            slots: SlotPolicy::FrontOrBack,
            season_15_only: false,
        },
        TechSpec {
            label: "Heroic Underdog",
            card_id: "BG34_604",
            tier: 4,
            attack: 1,
            health: 10,
            keywords: &["STEALTH", "BACON_RALLY"],
            lobby_tribe: None,
            board_req: BoardReq::Any,
            slots: SlotPolicy::Any,
            season_15_only: false,
        },
        TechSpec {
            label: "Mantid Queen",
            card_id: "BG22_402",
            tier: 6,
            attack: 5,
            health: 5,
            keywords: &["START_OF_COMBAT", "TRIGGER_VISUAL", "VENOMOUS"],
            lobby_tribe: None,
            board_req: BoardReq::Any,
            slots: SlotPolicy::Any,
            season_15_only: true,
        },
        TechSpec {
            label: "Titus Rivendare",
            card_id: "BG25_354",
            tier: 5,
            attack: 1,
            health: 7,
            keywords: &["AURA"],
            lobby_tribe: None,
            board_req: BoardReq::HasDeathrattle,
            slots: SlotPolicy::Backline,
            season_15_only: false,
        },
        TechSpec {
            label: "Kangor's Apprentice",
            card_id: "BGS_012",
            tier: 5,
            attack: 3,
            health: 6,
            keywords: &["DEATHRATTLE"],
            lobby_tribe: Some("MECHANICAL"),
            board_req: BoardReq::HasTribe(SimTribe::Mech),
            slots: SlotPolicy::SummonSpread,
            season_15_only: false,
        },
        // --- High-impact lobby-tribe anti-scam / shield / utility techs ---
        TechSpec {
            label: "Ghastcoiler",
            card_id: "BGS_008",
            tier: 5,
            attack: 7,
            health: 7,
            keywords: &["DEATHRATTLE"],
            lobby_tribe: Some("BEAST"),
            board_req: BoardReq::Any,
            slots: SlotPolicy::SummonSpread,
            season_15_only: false,
        },
        TechSpec {
            label: "Sewer Lord",
            card_id: "BG35_604",
            tier: 5,
            attack: 4,
            health: 6,
            keywords: &["DEATHRATTLE"],
            lobby_tribe: Some("BEAST"),
            board_req: BoardReq::Any,
            slots: SlotPolicy::SummonSpread,
            season_15_only: false,
        },
        TechSpec {
            label: "Defense Mechanism",
            card_id: "BG37_182",
            tier: 5,
            attack: 3,
            health: 10,
            keywords: &["TAUNT", "TRIGGER_VISUAL"],
            lobby_tribe: Some("MECHANICAL"),
            board_req: BoardReq::Any,
            slots: SlotPolicy::FrontOrBack,
            season_15_only: true,
        },
        TechSpec {
            label: "Handless Forsaken",
            card_id: "BG25_010",
            tier: 3,
            attack: 2,
            health: 1,
            keywords: &["DEATHRATTLE"],
            lobby_tribe: Some("UNDEAD"),
            board_req: BoardReq::Any,
            slots: SlotPolicy::Any,
            season_15_only: false,
        },
        TechSpec {
            label: "Blade Collector",
            card_id: "BG26_817",
            tier: 4,
            attack: 3,
            health: 2,
            keywords: &["CLEAVE"],
            lobby_tribe: Some("PIRATE"),
            board_req: BoardReq::Any,
            slots: SlotPolicy::FrontOnly,
            season_15_only: false,
        },
        // --- Board-synergy lobby-tribe techs ---
        TechSpec {
            label: "Monstrous Macaw",
            card_id: "BGS_078",
            tier: 4,
            attack: 4,
            health: 3,
            keywords: &["BACON_RALLY"],
            lobby_tribe: Some("BEAST"),
            board_req: BoardReq::HasDeathrattle,
            slots: SlotPolicy::FrontOnly,
            season_15_only: false,
        },
        TechSpec {
            label: "Amber Guardian",
            card_id: "BG24_500",
            tier: 3,
            attack: 3,
            health: 2,
            keywords: &["START_OF_COMBAT", "TAUNT", "TRIGGER_VISUAL"],
            lobby_tribe: Some("DRAGON"),
            board_req: BoardReq::HasTribe(SimTribe::Dragon),
            slots: SlotPolicy::FrontOrBack,
            season_15_only: false,
        },
        TechSpec {
            label: "Mummifier",
            card_id: "BG28_309",
            tier: 3,
            attack: 5,
            health: 2,
            keywords: &["DEATHRATTLE"],
            lobby_tribe: Some("UNDEAD"),
            board_req: BoardReq::HasTribe(SimTribe::Undead),
            slots: SlotPolicy::Any,
            season_15_only: false,
        },
        TechSpec {
            label: "Costume Enthusiast",
            card_id: "BG34_142",
            tier: 5,
            attack: 4,
            health: 5,
            keywords: &["DIVINE_SHIELD", "START_OF_COMBAT", "TRIGGER_VISUAL"],
            lobby_tribe: Some("MURLOC"),
            board_req: BoardReq::HasHandMinions { min_attack: 10 },
            slots: SlotPolicy::Any,
            season_15_only: false,
        },
        TechSpec {
            label: "Choral Mrrrglr",
            card_id: "BG26_354",
            tier: 6,
            attack: 6,
            health: 6,
            keywords: &["START_OF_COMBAT", "TRIGGER_VISUAL"],
            lobby_tribe: Some("MURLOC"),
            board_req: BoardReq::HasHandMinions { min_attack: 1 },
            slots: SlotPolicy::Any,
            season_15_only: false,
        },
    ];

    struct TechCandidate {
        label: &'static str,
        card_id: Option<&'static str>,
        add_keyword: Option<&'static str>,
        is_tribed: bool,
        slot: usize,
        scenario: bg_sim_core::Scenario,
    }

    let last_slot = n.saturating_sub(1);
    let mid_slot = n / 2;
    let push_unique = |vec: &mut Vec<usize>, idx: usize| {
        if !vec.contains(&idx) {
            vec.push(idx);
        }
    };
    let slots_for = |policy: SlotPolicy| -> Vec<usize> {
        let mut out = Vec::with_capacity(3);
        match policy {
            SlotPolicy::Any => {
                push_unique(&mut out, 0);
                push_unique(&mut out, target_idx);
                push_unique(&mut out, last_slot);
            }
            SlotPolicy::SummonSpread => {
                push_unique(&mut out, 0);
                push_unique(&mut out, mid_slot);
                push_unique(&mut out, last_slot);
            }
            SlotPolicy::FrontOnly => {
                push_unique(&mut out, 0);
                if n >= 3 {
                    push_unique(&mut out, 1);
                }
            }
            SlotPolicy::FrontOrBack => {
                push_unique(&mut out, 0);
                push_unique(&mut out, last_slot);
            }
            SlotPolicy::Backline => {
                push_unique(&mut out, last_slot);
            }
        }
        out
    };

    let tribe_in_lobby = |required: &str| -> bool {
        if active_tribes.is_empty() {
            return true;
        }
        active_tribes.iter().any(|t| {
            t.eq_ignore_ascii_case(required)
                || (required == "MECHANICAL" && t.eq_ignore_ascii_case("MECH"))
                || (required == "QUILBOAR" && t.eq_ignore_ascii_case("BOAR"))
        })
    };

    // Inspect remaining friendly minions (excluding `target_idx`, which will be replaced).
    let remaining_has_deathrattle = scenario.friendly.minions.iter().enumerate().any(|(i, m)| {
        i != target_idx && (m.deathrattle.is_some() || !m.extra_deathrattles.is_empty())
    });
    let remaining_has_tribe = |tribe: SimTribe| -> bool {
        scenario.friendly.minions.iter().enumerate().any(|(i, m)| {
            i != target_idx && (m.tribes.contains(&tribe) || m.tribes.contains(&SimTribe::All))
        })
    };
    let max_hand_attack = scenario
        .friendly
        .hand
        .iter()
        .map(|m| m.attack)
        .max()
        .unwrap_or(0);

    // Only suggest tech obtainable on the current tier or by leveling / tripling next turn.
    let max_tech_tier = scenario.friendly.tavern_tier.saturating_add(1).min(6);
    let season_15 = scenario.friendly.effects.season_15;

    let mut candidates = Vec::new();
    for spec in TECH_POOL {
        if (spec.season_15_only && !season_15)
            || (season_15 && bg_sim_core::season_15::rotates_out(spec.card_id))
        {
            continue;
        }
        if let Some(req_tribe) = spec.lobby_tribe
            && !tribe_in_lobby(req_tribe)
        {
            continue;
        }
        let req_met = match spec.board_req {
            BoardReq::Any => true,
            BoardReq::HasDeathrattle => remaining_has_deathrattle,
            BoardReq::HasTribe(tribe) => remaining_has_tribe(tribe),
            BoardReq::HasHandMinions { min_attack } => {
                !scenario.friendly.hand.is_empty() && max_hand_attack >= min_attack
            }
        };
        if !req_met {
            continue;
        }
        let live_card = find_card(cards, spec.card_id);
        if live_card.is_some_and(|card| !card.pool_minion) {
            continue;
        }
        let tier = live_card.and_then(|card| card.tier).unwrap_or(spec.tier);
        let tier = if season_15 {
            bg_sim_core::season_15::card_changes(spec.card_id, false)
                .tier
                .unwrap_or(tier)
        } else {
            tier
        };
        if tier > max_tech_tier {
            continue;
        }
        let attack = live_card
            .and_then(|card| card.attack)
            .unwrap_or(spec.attack);
        let health = live_card
            .and_then(|card| card.health)
            .unwrap_or(spec.health);
        let mut tech_minion =
            build_tech_minion(spec.card_id, tier, attack, health, spec.keywords, cards);
        if season_15 {
            let changes = bg_sim_core::season_15::card_changes(spec.card_id, false);
            tech_minion.attack = changes.attack.unwrap_or(tech_minion.attack);
            tech_minion.health = changes.health.unwrap_or(tech_minion.health);
            bg_sim_core::apply_season_15_card_rules(spec.card_id, &mut tech_minion);
        }
        for slot in slots_for(spec.slots) {
            let mut next = scenario.clone();
            next.friendly.minions.remove(target_idx);
            let insert_at = slot.min(next.friendly.minions.len());
            next.friendly.minions.insert(insert_at, tech_minion.clone());
            candidates.push(TechCandidate {
                label: spec.label,
                card_id: Some(spec.card_id),
                add_keyword: None,
                is_tribed: spec.lobby_tribe.is_some(),
                slot: insert_at,
                scenario: next,
            });
        }
    }

    let target_unit = &scenario.friendly.minions[target_idx];
    let target_kws = &target_unit.keywords;
    if !target_kws.contains(&Keyword::Taunt) {
        let mut next = scenario.clone();
        next.friendly.minions[target_idx]
            .keywords
            .push(Keyword::Taunt);
        candidates.push(TechCandidate {
            label: "+ Taunt",
            card_id: None,
            add_keyword: Some("TAUNT"),
            is_tribed: false,
            slot: target_idx,
            scenario: next,
        });
    }
    if max_tech_tier >= 4 && !target_kws.contains(&Keyword::DivineShield) {
        let mut next = scenario.clone();
        next.friendly.minions[target_idx]
            .keywords
            .push(Keyword::DivineShield);
        candidates.push(TechCandidate {
            label: "+ Divine Shield",
            card_id: None,
            add_keyword: Some("DIVINE_SHIELD"),
            is_tribed: false,
            slot: target_idx,
            scenario: next,
        });
    }
    let reborn_candidate = target_unit.deathrattle.is_some()
        || !target_unit.extra_deathrattles.is_empty()
        || target_kws.contains(&Keyword::Venomous)
        || target_kws.contains(&Keyword::Poisonous)
        || target_unit.tribes.iter().any(|t| {
            matches!(
                t,
                SimTribe::Beast
                    | SimTribe::Mech
                    | SimTribe::Undead
                    | SimTribe::Quilboar
                    | SimTribe::Aberration
                    | SimTribe::All
            )
        });
    if max_tech_tier >= 3 && reborn_candidate && !target_kws.contains(&Keyword::Reborn) {
        let mut next = scenario.clone();
        next.friendly.minions[target_idx]
            .keywords
            .push(Keyword::Reborn);
        candidates.push(TechCandidate {
            label: "+ Reborn",
            card_id: None,
            add_keyword: Some("REBORN"),
            is_tribed: false,
            slot: target_idx,
            scenario: next,
        });
    }
    if candidates.is_empty() {
        return Some(Vec::new());
    }

    // Include the unmodified baseline scenario at index 0 so every tech candidate
    // is compared against a paired Common Random Numbers (CRN) baseline under the same seed.
    let pairs: Vec<(bg_sim_core::Scenario, StartMode)> =
        std::iter::once((scenario.clone(), start_mode))
            .chain(
                candidates
                    .iter()
                    .map(|cand| (cand.scenario.clone(), start_mode)),
            )
            .collect();
    let evals = if low_priority {
        eval_scenarios_low_priority_cancellable(&pairs, 1_000, seed, sim_gen, expected_gen)?
    } else {
        if sim_gen.load(Ordering::Acquire) != expected_gen {
            return None;
        }
        let res = eval_scenarios_par(&pairs, 1_000, seed);
        if sim_gen.load(Ordering::Acquire) != expected_gen {
            return None;
        }
        res
    };
    let paired_base_win = evals
        .first()
        .filter(|e| e.completed > 0)
        .map_or(baseline_win_pct, |e| e.win_pct());

    struct RankedTech {
        suggestion: TechSuggestion,
        avg_dmg_taken: f32,
        is_tribed: bool,
    }

    let mut best_per_key: HashMap<(Option<&'static str>, Option<&'static str>), RankedTech> =
        HashMap::new();
    for (cand, eval) in candidates.into_iter().zip(evals.into_iter().skip(1)) {
        if eval.completed == 0 {
            continue;
        }
        let new_win_pct = eval.win_pct();
        let delta = new_win_pct - paired_base_win;
        if delta < 0.5 {
            continue;
        }
        let key = (cand.card_id, cand.add_keyword);
        let avg_dmg_taken = eval.avg_dmg_taken();
        let suggestion = TechSuggestion {
            label: cand.label.to_owned(),
            card_id: cand.card_id.map(str::to_owned),
            add_keyword: cand.add_keyword.map(str::to_owned),
            slot: cand.slot,
            target_idx,
            delta_win_pct: delta,
            new_win_pct,
        };
        let replace = match best_per_key.get(&key) {
            None => true,
            Some(existing) => {
                suggestion.delta_win_pct > existing.suggestion.delta_win_pct + 0.05
                    || ((suggestion.delta_win_pct - existing.suggestion.delta_win_pct).abs()
                        <= 0.05
                        && avg_dmg_taken < existing.avg_dmg_taken)
            }
        };
        if replace {
            best_per_key.insert(
                key,
                RankedTech {
                    suggestion,
                    avg_dmg_taken,
                    is_tribed: cand.is_tribed,
                },
            );
        }
    }

    let mut ranked: Vec<RankedTech> = best_per_key.into_values().collect();
    ranked.sort_by(|a, b| {
        b.suggestion
            .delta_win_pct
            .total_cmp(&a.suggestion.delta_win_pct)
            .then_with(|| a.avg_dmg_taken.total_cmp(&b.avg_dmg_taken))
            .then_with(|| a.is_tribed.cmp(&b.is_tribed))
            .then_with(|| a.suggestion.label.cmp(&b.suggestion.label))
    });
    ranked.truncate(4);
    Some(ranked.into_iter().map(|r| r.suggestion).collect())
}

pub fn spawn_post_match_worker(
    ctx: egui::Context,
    shared: Arc<SharedRuntime>,
    rx: Receiver<AuditJob>,
    tx: Sender<SimOutput>,
) {
    thread::spawn(move || {
        #[cfg(windows)]
        {
            use windows_sys::Win32::System::Threading::{
                GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
            };
            let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
        }

        let mut store = Store::open(&shared.db_path).ok();
        let wait_until_unyielded = || -> bool {
            while !shared.shutdown.load(Ordering::Relaxed) {
                if !shared.audit_yield.load(Ordering::Acquire) {
                    return true;
                }
                thread::sleep(Duration::from_millis(350));
            }
            false
        };

        while let Ok(job) = rx.recv() {
            if shared.shutdown.load(Ordering::Relaxed) {
                break;
            }
            if store.is_none() {
                store = Store::open(&shared.db_path).ok();
            }
            if job.teammate.is_some()
                || store
                    .as_ref()
                    .and_then(|db| db.load_summary(job.db_match_id).ok().flatten())
                    .is_some_and(|row| GameMode::from_mode_str(&row.mode) == GameMode::Duos)
            {
                continue;
            }

            let mut odds_by_round: HashMap<u32, RoundOddsRow> = store
                .as_ref()
                .and_then(|db| db.load_round_odds(job.db_match_id).ok())
                .unwrap_or_default()
                .into_iter()
                .map(|row| (row.round, row))
                .collect();
            let existing_audits: HashMap<u32, RoundOrderAuditRow> = store
                .as_ref()
                .and_then(|db| db.load_round_order_audits(job.db_match_id).ok())
                .unwrap_or_default()
                .into_iter()
                .map(|row| (row.round, row))
                .collect();
            let combats = store
                .as_ref()
                .and_then(|db| {
                    db.load_combats(job.db_match_id, job.rounds_filter.as_deref())
                        .ok()
                })
                .unwrap_or_default();

            let odds_settings = Settings {
                iterations: 4_000,
                precision: None,
                time_budget: Some(Duration::from_millis(200)),
                ..Settings::default()
            };

            let cards = shared.cards_snapshot();
            let mut updated_match = false;
            for combat in combats {
                if !wait_until_unyielded() {
                    return;
                }

                // Step A: Backfill missing round odds if absent.
                if !odds_by_round.contains_key(&combat.round)
                    && let Ok((mode, est)) = observed::estimate_for_overlay_with_teammate(
                        &combat,
                        job.teammate.as_ref(),
                        &cards,
                        odds_settings,
                    )
                {
                    let row = estimate_to_round_odds_row(
                        combat.round,
                        mode == StartMode::PreCombat,
                        &est,
                    );
                    if let Some(db) = store.as_ref()
                        && db.save_round_odds(job.db_match_id, &row).is_ok()
                    {
                        updated_match = true;
                    }
                    let _ = tx.send(SimOutput::RoundOddsBackfilled {
                        match_key: job.match_key.clone(),
                        round: row.round,
                        win_pct: row.win_pct,
                        tie_pct: row.tie_pct,
                        loss_pct: row.loss_pct,
                        lethal_pct: row.lethal_pct,
                        death_pct: row.death_pct,
                        avg_dmg_dealt: row.avg_dmg_dealt,
                        avg_dmg_taken: row.avg_dmg_taken,
                        first_attacker_win_pct: row.first_attacker_win_pct,
                        second_attacker_win_pct: row.second_attacker_win_pct,
                        pre_combat: row.pre_combat,
                        partial_effects: row.partial_effects,
                        omitted_summary: row.omitted_summary.clone(),
                    });
                    odds_by_round.insert(row.round, row);
                    ctx.request_repaint_of(ViewportId::ROOT);
                }

                // Step B: Order LUL compact positioning audit.
                let audit_stale = existing_audits.get(&combat.round).is_some_and(|a| {
                    odds_by_round
                        .get(&combat.round)
                        .is_some_and(|r| (a.played_win_pct - r.win_pct).abs() > 10.0)
                });
                if (existing_audits.contains_key(&combat.round) && !audit_stale)
                    || combat.friendly.len() <= 1
                    || odds_by_round
                        .get(&combat.round)
                        .is_some_and(|r| r.loss_pct == 0.0 && r.tie_pct == 0.0)
                {
                    continue;
                }

                // Match the exact StartMode used by Step A / Match Overview: when PreCombat has
                // unmodeled Start-of-Combat effects (e.g., partial opening-only), audit the
                // FirstAttackSnapshot board so `Best order +X%` stays 1:1 with the displayed odds.
                let prefer_pre_combat = combat.start.is_some()
                    && odds_by_round
                        .get(&combat.round)
                        .is_none_or(|r| r.pre_combat)
                    && !observed::is_partial_opening_only(&combat, &cards);
                let (scenario, used_mode) = if prefer_pre_combat {
                    if let Ok(scen) =
                        observed::scenario_from_combat(&combat, &cards, StartMode::PreCombat)
                    {
                        (scen, StartMode::PreCombat)
                    } else if let Ok(scen) = observed::scenario_from_combat(
                        &combat,
                        &cards,
                        StartMode::FirstAttackSnapshot,
                    ) {
                        (scen, StartMode::FirstAttackSnapshot)
                    } else {
                        continue;
                    }
                } else if let Ok(scen) =
                    observed::scenario_from_combat(&combat, &cards, StartMode::FirstAttackSnapshot)
                {
                    (scen, StartMode::FirstAttackSnapshot)
                } else if combat.start.is_some()
                    && let Ok(scen) =
                        observed::scenario_from_combat(&combat, &cards, StartMode::PreCombat)
                {
                    (scen, StartMode::PreCombat)
                } else {
                    continue;
                };

                let n = scenario.friendly.minions.len();
                if n <= 1 || scenario.opponent.minions.is_empty() {
                    continue;
                }
                let canon = canonical_board_and_seed(&scenario, used_mode);
                let Ok(compiled) = compile_scenario_with_mode(&canon.canon_scenario, used_mode)
                else {
                    continue;
                };
                let unique_perms = unique_permutations(&canon.canon_keys);
                if unique_perms.len() <= 1 {
                    continue;
                }

                let baseline_canon: Vec<usize> =
                    (0..n).map(|orig_i| canon.orig_to_canon[orig_i]).collect();
                let baseline_perm_idx = unique_perms
                    .iter()
                    .position(|ord| *ord == baseline_canon)
                    .unwrap_or(0);
                let seed = canon.canon_seed;

                let stages: &[(u32, usize)] = &[(16, 64), (128, 12), (1000, 3), (4000, 1)];
                let audit_opt: Option<RoundOrderAuditRow> = loop {
                    if !wait_until_unyielded() {
                        return;
                    }
                    let mut ranked: Vec<(usize, PermEval)> = (0..unique_perms.len())
                        .map(|i| (i, PermEval::default()))
                        .collect();
                    let mut stage1_evals: Option<Vec<PermEval>> = None;
                    let mut yielded = false;

                    for (stage_idx, &(trials, keep)) in stages.iter().enumerate() {
                        if ranked.len() <= 1 {
                            break;
                        }
                        let batch_orders: Vec<Vec<usize>> = ranked
                            .iter()
                            .map(|&(idx, _)| unique_perms[idx].clone())
                            .collect();
                        let Some(evals) = compiled.eval_friendly_permutations_low_priority(
                            &batch_orders,
                            trials,
                            seed,
                            &shared.audit_yield,
                        ) else {
                            yielded = true;
                            break;
                        };
                        if stage_idx == 0 {
                            stage1_evals = Some(evals.clone());
                        }
                        for (slot, eval) in ranked.iter_mut().zip(evals) {
                            slot.1 = eval;
                        }
                        ranked.sort_by(|a, b| {
                            compare_audit_eval(&a.1, &b.1)
                                .then_with(|| unique_perms[a.0].cmp(&unique_perms[b.0]))
                        });
                        ranked.truncate(keep.max(1));
                    }
                    if yielded {
                        continue;
                    }

                    let best_idx = ranked.first().map_or(0, |&(idx, _)| idx);
                    let best_canon_order = &unique_perms[best_idx];
                    let Some(pair_evals) = compiled.eval_friendly_permutations_low_priority(
                        &[baseline_canon.clone(), best_canon_order.clone()],
                        4_000,
                        seed,
                        &shared.audit_yield,
                    ) else {
                        continue;
                    };
                    let played_eval = pair_evals[0];
                    let best_eval = pair_evals[1];

                    let mut played_rank = 1_u32;
                    if let Some(s1) = stage1_evals.as_ref() {
                        let mut s1_ranked: Vec<(usize, PermEval)> =
                            s1.iter().copied().enumerate().collect();
                        s1_ranked.sort_by(|a, b| {
                            compare_audit_eval(&a.1, &b.1)
                                .then_with(|| unique_perms[a.0].cmp(&unique_perms[b.0]))
                        });
                        if let Some(pos) = s1_ranked
                            .iter()
                            .position(|&(idx, _)| idx == baseline_perm_idx)
                        {
                            played_rank = (pos + 1) as u32;
                        }
                    }
                    let candidate_orig_order: Vec<usize> = best_canon_order
                        .iter()
                        .map(|&canon_i| canon.canon_to_orig[canon_i])
                        .collect();
                    let same_as_baseline = candidate_orig_order
                        .iter()
                        .enumerate()
                        .all(|(pos, &orig_i)| canon.orig_keys[orig_i] == canon.orig_keys[pos]);
                    let played_orig_order: Vec<usize> = (0..n).collect();
                    let best_orig_order = if same_as_baseline
                        || (played_eval.win_pct() >= best_eval.win_pct() - 0.1
                            && played_eval.avg_dmg_taken() <= best_eval.avg_dmg_taken() + 0.05)
                    {
                        played_rank = 1;
                        played_orig_order.clone()
                    } else {
                        candidate_orig_order
                    };

                    break Some(RoundOrderAuditRow {
                        round: combat.round,
                        played_order: played_orig_order.iter().map(|&i| i as u8).collect(),
                        best_order: best_orig_order.iter().map(|&i| i as u8).collect(),
                        played_win_pct: played_eval.win_pct(),
                        best_win_pct: best_eval.win_pct(),
                        played_death_pct: played_eval.death_pct(),
                        best_death_pct: best_eval.death_pct(),
                        played_avg_dmg_taken: played_eval.avg_dmg_taken(),
                        best_avg_dmg_taken: best_eval.avg_dmg_taken(),
                        played_rank,
                        unique_perms: unique_perms.len() as u32,
                    });
                };

                if let Some(audit) = audit_opt {
                    if let Some(db) = store.as_ref()
                        && db.save_round_order_audit(job.db_match_id, &audit).is_ok()
                    {
                        updated_match = true;
                    }
                    let _ = tx.send(SimOutput::RoundAuditCompleted {
                        match_key: job.match_key.clone(),
                        audit,
                    });
                    ctx.request_repaint_of(ViewportId::ROOT);
                }
            }
            if updated_match {
                shared.send_storage(StorageReq::RefreshMatch {
                    match_id: job.db_match_id,
                    is_new_save: false,
                });
            }
        }
    });
}

#[derive(serde::Serialize)]
struct LiveSimBenchEntry<'a> {
    ts_unix_ms: u128,
    clock: &'a str,
    match_number: u32,
    db_match_id: Option<i64>,
    round: u32,
    is_current: bool,
    pre_combat: bool,
    opponent_hero: Option<&'a str>,
    friendly_count: usize,
    opponent_count: usize,
    elapsed_ms: f64,
    iterations: u32,
    indeterminate: u32,
    exact: bool,
    converged: bool,
    budget_reached: bool,
    win_pct: f32,
    tie_pct: f32,
    loss_pct: f32,
    lethal_pct: f32,
    death_pct: f32,
    avg_dmg_dealt: f32,
    avg_dmg_taken: f32,
    partial_effects: u32,
    omitted_summary: &'a str,
}

impl<'a> LiveSimBenchEntry<'a> {
    #[allow(clippy::too_many_arguments)]
    fn from_estimate(
        ts_unix_ms: u128,
        clock: &'a str,
        match_number: u32,
        db_match_id: Option<i64>,
        round: u32,
        is_current: bool,
        pre_combat: bool,
        combat: &'a Combat,
        est: &'a observed::Estimate,
        row: &'a RoundOddsRow,
    ) -> Self {
        let sim = &est.simulation;
        Self {
            ts_unix_ms,
            clock,
            match_number,
            db_match_id,
            round,
            is_current,
            pre_combat,
            opponent_hero: combat.observed_opponent_hero.as_deref(),
            friendly_count: combat.friendly.len(),
            opponent_count: combat.opposing.len(),
            elapsed_ms: sim.elapsed_ms,
            iterations: sim.completed,
            indeterminate: sim.indeterminate,
            exact: sim.exact,
            converged: sim.converged,
            budget_reached: sim.budget_reached,
            win_pct: row.win_pct,
            tie_pct: row.tie_pct,
            loss_pct: row.loss_pct,
            lethal_pct: row.lethal_pct,
            death_pct: row.death_pct,
            avg_dmg_dealt: row.avg_dmg_dealt,
            avg_dmg_taken: row.avg_dmg_taken,
            partial_effects: row.partial_effects,
            omitted_summary: &row.omitted_summary,
        }
    }
}

fn append_live_sim_bench_line(path: &Path, entry: &LiveSimBenchEntry<'_>) {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        let _ = fs::create_dir_all(parent);
    }
    const MAX_LIVE_SIM_BENCH_BYTES: u64 = 2 * 1024 * 1024;
    if fs::metadata(path).is_ok_and(|m| m.len() >= MAX_LIVE_SIM_BENCH_BYTES) {
        let old = path.with_extension("jsonl.old");
        let _ = fs::rename(path, old);
    }
    let Ok(mut line) = serde_json::to_string(entry) else {
        return;
    };
    line.push('\n');
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = file.write_all(line.as_bytes());
    }
}

fn compare_audit_eval(a: &PermEval, b: &PermEval) -> std::cmp::Ordering {
    b.win_pct()
        .total_cmp(&a.win_pct())
        .then_with(|| a.avg_dmg_taken().total_cmp(&b.avg_dmg_taken()))
        .then_with(|| a.death_pct().total_cmp(&b.death_pct()))
}

fn run_live_combat_estimate(
    combat: &Combat,
    teammate: Option<&bg_state_engine::Teammate>,
    cards: &[Card],
) -> (bool, anyhow::Result<observed::Estimate>) {
    let settings = Settings {
        iterations: 10_000,
        precision: Some(0.5),
        time_budget: Some(Duration::from_millis(400)),
        ..Settings::default()
    };
    match bg_sim_core::run_in_live_pool(|| {
        observed::estimate_for_overlay_with_teammate(combat, teammate, cards, settings)
    }) {
        Ok((start_mode, est)) => (start_mode == StartMode::PreCombat, Ok(est)),
        Err(err) => (false, Err(err)),
    }
}

fn estimate_to_overlay_odds(est: &observed::Estimate, is_current: bool) -> CombatOdds {
    let sim = &est.simulation;
    let pct = |n: u32| sim.resolved_pct(n);
    let (avg_dealt, avg_taken) = directional_avg_damage(sim);
    let (avg_dmg_dealt, avg_dmg_taken) = directional_damage_range(sim);

    CombatOdds {
        lethal_win_pct: pct(sim.lethal),
        win_pct: pct(sim.wins),
        tie_pct: pct(sim.ties),
        loss_pct: pct(sim.losses),
        lethal_loss_pct: pct(sim.death),
        avg_dealt,
        avg_taken,
        bar_phase: if is_current {
            CombatBarPhase::CurrentCombat
        } else {
            CombatBarPhase::PreviousCombat
        },
        avg_dmg_dealt,
        avg_dmg_taken,
        partial_effects: est.unsupported_effects.len(),
        calculating: false,
    }
}

fn estimate_to_round_odds_row(
    round: u32,
    pre_combat: bool,
    est: &observed::Estimate,
) -> RoundOddsRow {
    let sim = &est.simulation;
    let pct = |n: u32| sim.resolved_pct(n);
    let (avg_dmg_dealt, avg_dmg_taken) = directional_avg_damage(sim);
    let mut omitted = Vec::with_capacity(est.unsupported_effects.len());
    for eff in &est.unsupported_effects {
        let name = eff.name.as_str();
        if !omitted.contains(&name) {
            omitted.push(name);
        }
    }
    RoundOddsRow {
        round,
        win_pct: pct(sim.wins),
        tie_pct: pct(sim.ties),
        loss_pct: pct(sim.losses),
        lethal_pct: pct(sim.lethal),
        death_pct: pct(sim.death),
        avg_dmg_dealt,
        avg_dmg_taken,
        pre_combat,
        partial_effects: est.unsupported_effects.len() as u32,
        omitted_summary: omitted.join(", "),
        first_attacker_win_pct: sim.first_attacker.win_pct(),
        second_attacker_win_pct: sim.second_attacker.win_pct(),
    }
}

fn directional_damage_range(sim: &Simulation) -> ((u8, u8), (u8, u8)) {
    let quantile_pair = |mut bins: Vec<(u8, u64)>| -> (u8, u8) {
        bins.sort_unstable_by_key(|&(dmg, _)| dmg);
        let total: u64 = bins.iter().map(|&(_, t)| t).sum();
        if total == 0 {
            return (0, 0);
        }
        let lo_target = (total as f64) * 0.10;
        let hi_target = (total as f64) * 0.90;
        let mut cum = 0_u64;
        let mut lo = None;
        let mut hi = None;
        for (dmg, trials) in bins {
            cum += trials;
            if lo.is_none() && (cum as f64) >= lo_target {
                lo = Some(dmg);
            }
            if hi.is_none() && (cum as f64) >= hi_target {
                hi = Some(dmg);
            }
        }
        let lo_v = lo.unwrap_or(0);
        (lo_v, hi.unwrap_or(lo_v))
    };

    let mut wins = Vec::new();
    let mut losses = Vec::new();
    for bin in &sim.damage.distribution {
        let trials = u64::from(bin.trials);
        if trials == 0 {
            continue;
        }
        if bin.damage > 0 {
            wins.push((bin.damage.min(255) as u8, trials));
        } else if bin.damage < 0 {
            losses.push((bin.damage.unsigned_abs().min(255) as u8, trials));
        }
    }
    (quantile_pair(wins), quantile_pair(losses))
}

fn directional_avg_damage(sim: &Simulation) -> (f32, f32) {
    let mut win_sum = 0_u64;
    let mut win_trials = 0_u64;
    let mut loss_sum = 0_u64;
    let mut loss_trials = 0_u64;
    for bin in &sim.damage.distribution {
        if bin.damage > 0 {
            win_sum += u64::from(bin.damage as u16) * u64::from(bin.trials);
            win_trials += u64::from(bin.trials);
        } else if bin.damage < 0 {
            loss_sum += u64::from(bin.damage.unsigned_abs()) * u64::from(bin.trials);
            loss_trials += u64::from(bin.trials);
        }
    }
    let avg_dealt = if win_trials > 0 {
        win_sum as f32 / win_trials as f32
    } else {
        0.0
    };
    let avg_taken = if loss_trials > 0 {
        loss_sum as f32 / loss_trials as f32
    } else {
        0.0
    };
    (avg_dealt, avg_taken)
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    if hash == 0 { 1 } else { hash }
}

fn run_order_optimization(
    scenario: &bg_sim_core::Scenario,
    start_mode: StartMode,
    seed: u64,
) -> anyhow::Result<OptimizeOutcome> {
    let start = Instant::now();
    let cap = Duration::from_millis(2500);
    let n = scenario.friendly.minions.len();
    let baseline: Vec<usize> = (0..n).collect();
    if n < 2 {
        let sim = simulate_with_mode(
            scenario,
            Settings {
                iterations: 1000,
                seed,
                time_budget: Some(Duration::from_millis(500)),
                precision: None,
            },
            start_mode,
        )?;
        let summary = SimSummary::from_simulation(&sim, seed, false, Vec::new());
        return Ok(OptimizeOutcome {
            best_order: baseline,
            reordered_friendly: Vec::new(),
            baseline_win_pct: summary.win_pct,
            delta_win_pct: 0.0,
            delta_avg_dmg_taken: 0.0,
            best_summary: summary,
            note: "Need at least 2 minions to optimize order.".to_owned(),
        });
    }

    let CanonicalBoard {
        canon_scenario,
        orig_keys,
        canon_keys,
        canon_to_orig,
        orig_to_canon,
        canon_seed,
    } = canonical_board_and_seed(scenario, start_mode);
    let canon_compiled = compile_scenario_with_mode(&canon_scenario, start_mode)?;

    let orders = unique_permutations(&canon_keys);
    let tested_count = orders.len();

    let mut ranked: Vec<(usize, f32, f32)> = orders
        .iter()
        .enumerate()
        .map(|(i, _)| (i, 0.0, 0.0))
        .collect();
    let stages: &[(u32, usize)] = &[(32, 80), (160, 16), (1000, 4), (4000, 1)];
    for &(trials, keep) in stages {
        if ranked.len() <= 1 || start.elapsed() >= cap {
            break;
        }
        let batch_orders: Vec<Vec<usize>> = ranked
            .iter()
            .map(|&(idx, _, _)| orders[idx].clone())
            .collect();
        let evals =
            canon_compiled.eval_friendly_permutations_par(&batch_orders, trials, canon_seed);
        for (slot, eval) in ranked.iter_mut().zip(evals) {
            slot.1 = perm_win_pct(eval);
            slot.2 = eval.avg_dmg_taken();
        }
        ranked.sort_by(|a, b| {
            b.1.total_cmp(&a.1)
                .then_with(|| a.2.total_cmp(&b.2))
                .then_with(|| orders[a.0].cmp(&orders[b.0]))
        });
        ranked.truncate(keep.max(1));
    }

    let best_idx = ranked.first().map_or(0, |&(idx, _, _)| idx);
    let best_canon_order = &orders[best_idx];
    let candidate_order: Vec<usize> = best_canon_order
        .iter()
        .map(|&canon_i| canon_to_orig[canon_i])
        .collect();
    let same_as_baseline = candidate_order
        .iter()
        .enumerate()
        .all(|(pos, &orig_idx)| orig_keys[orig_idx] == orig_keys[pos]);

    let baseline_canon: Vec<usize> = (0..n).map(|orig_i| orig_to_canon[orig_i]).collect();
    let head_to_head = canon_compiled.eval_friendly_permutations_par(
        &[baseline_canon, best_canon_order.clone()],
        4000,
        canon_seed,
    );
    let base_eval = head_to_head[0];
    let best_eval = head_to_head[1];
    let baseline_win_pct = perm_win_pct(base_eval);
    let baseline_avg_dmg_taken = base_eval.avg_dmg_taken();
    let best_win_pct = perm_win_pct(best_eval);
    let best_avg_dmg_taken = best_eval.avg_dmg_taken();
    let raw_delta_win = best_win_pct - baseline_win_pct;
    let raw_delta_dmg = best_avg_dmg_taken - baseline_avg_dmg_taken;
    let is_better = !same_as_baseline
        && (raw_delta_win > 0.15 || (raw_delta_win >= -0.05 && raw_delta_dmg < -0.15));

    let (best_order, delta_win_pct, delta_avg_dmg_taken) = if is_better {
        (candidate_order, raw_delta_win, raw_delta_dmg)
    } else {
        (baseline, 0.0, 0.0)
    };

    let mut reordered_scenario = scenario.clone();
    reordered_scenario.friendly.minions = best_order
        .iter()
        .map(|&idx| scenario.friendly.minions[idx].clone())
        .collect();
    let sim = simulate_with_mode(
        &reordered_scenario,
        Settings {
            iterations: 4000,
            seed: canon_seed,
            time_budget: Some(Duration::from_millis(450)),
            precision: None,
        },
        start_mode,
    )?;
    let best_summary = SimSummary::from_simulation(&sim, canon_seed, false, Vec::new());

    Ok(OptimizeOutcome {
        best_order,
        reordered_friendly: Vec::new(),
        baseline_win_pct,
        delta_win_pct,
        delta_avg_dmg_taken,
        best_summary,
        note: format!(
            "Checked {tested_count} unique orders in {} ms",
            start.elapsed().as_millis()
        ),
    })
}

fn perm_win_pct(eval: bg_sim_core::PermEval) -> f32 {
    if eval.completed == 0 {
        return 0.0;
    }
    eval.wins as f32 * 100.0 / eval.completed as f32
}

fn unique_permutations(keys: &[String]) -> Vec<Vec<usize>> {
    let n = keys.len();
    let mut order: Vec<usize> = (0..n).collect();
    let mut out = Vec::new();
    permute_unique(0, &mut order, keys, &mut out);
    out
}

fn permute_unique(pos: usize, order: &mut Vec<usize>, keys: &[String], out: &mut Vec<Vec<usize>>) {
    if pos == order.len() {
        out.push(order.clone());
        return;
    }
    let mut seen: Vec<&str> = Vec::with_capacity(order.len() - pos);
    for idx in pos..order.len() {
        let key = keys[order[idx]].as_str();
        if seen.contains(&key) {
            continue;
        }
        seen.push(key);
        order.swap(pos, idx);
        permute_unique(pos + 1, order, keys, out);
        order.swap(pos, idx);
    }
}

pub fn spawn_log_tailer(
    ctx: egui::Context,
    shared: Arc<SharedRuntime>,
    sim_tx: Sender<SimJob>,
    audit_tx: Sender<AuditJob>,
) {
    thread::spawn(move || {
        let mut tried_discover = false;
        let sync_log_status = |shared: &SharedRuntime, ctx: &egui::Context| {
            let mut live = shared.live.write().unwrap();
            let next_status = shared.compute_log_status(
                live.log_connected,
                live.hs_running,
                live.active_match_record.is_some(),
            );
            if live.log_status != next_status {
                live.log_status = next_status;
                live.state_revision += 1;
                drop(live);
                ctx.request_repaint_of(ViewportId::ROOT);
            }
        };

        loop {
            if shared.shutdown.load(Ordering::Relaxed) {
                break;
            }
            shared.refresh_power_log_configured();
            let active_gen = shared.log_gen.load(Ordering::Acquire);
            let mut dir_opt = shared.logs_dir.read().unwrap().clone();
            if dir_opt.is_none() && !tried_discover {
                tried_discover = true;
                if let Some(found) = bg_log_watcher::discover_logs() {
                    *shared.logs_dir.write().unwrap() = Some(found.clone());
                    dir_opt = Some(found);
                }
            }
            sync_log_status(&shared, &ctx);

            let Some(dir) = dir_opt.filter(|p| p.is_dir()) else {
                thread::sleep(Duration::from_secs(2));
                continue;
            };
            let worker_shared = Arc::clone(&shared);
            let worker_ctx = ctx.clone();
            let worker_sim = sim_tx.clone();
            let worker_audit = audit_tx.clone();
            let follower_dir = dir.clone();

            thread::spawn(move || {
                follow_directory_loop(
                    worker_ctx,
                    worker_shared,
                    worker_sim,
                    worker_audit,
                    follower_dir,
                    active_gen,
                );
            });

            let mut poll_ticks = 0u32;
            while !shared.shutdown.load(Ordering::Relaxed)
                && shared.log_gen.load(Ordering::Acquire) == active_gen
            {
                thread::sleep(Duration::from_millis(500));
                poll_ticks = poll_ticks.wrapping_add(1);
                if poll_ticks.is_multiple_of(10) {
                    shared.refresh_power_log_configured();
                    sync_log_status(&shared, &ctx);
                }
            }
        }
    });
}

fn follow_directory_loop(
    ctx: egui::Context,
    shared: Arc<SharedRuntime>,
    sim_tx: Sender<SimJob>,
    audit_tx: Sender<AuditJob>,
    dir: PathBuf,
    my_gen: u64,
) {
    let overlay_vp = overlay_viewport_id();
    let mut tracker = Tracker::default();
    let mut current_log_path: Option<PathBuf> = None;
    let mut seen_combats: HashMap<(u32, u32, String), (u32, bool)> = HashMap::new();
    let mut saved_rounds: usize = 0;
    let mut saved_game_over = false;
    let mut active_db_match_id: Option<i64> = None;
    let mut store = Store::open(&shared.db_path).ok();
    let build_num = read_nearby_build_number(&dir).unwrap_or(0);
    let mut last_synced_local_seq: u64 = 0;
    let mut pending_backfill: Option<(PathBuf, Vec<MatchSpan>)> = None;

    let is_stale = || {
        shared.shutdown.load(Ordering::Relaxed) || shared.log_gen.load(Ordering::Acquire) != my_gen
    };

    loop {
        if is_stale() {
            return;
        }
        if !dir.is_dir() {
            thread::sleep(Duration::from_secs(2));
            continue;
        }
        let mut dirty = false;
        let mut batch_had_live_lines = false;
        let res = bg_log_watcher::follow_latest_with_poll(
            &dir,
            is_stale,
            || {
                if shared.live_match_active.load(Ordering::Acquire) {
                    Duration::from_millis(25)
                } else if shared.hs_running.load(Ordering::Acquire) {
                    Duration::from_millis(100)
                } else {
                    Duration::from_millis(1000)
                }
            },
            |update| {
                if is_stale() {
                    return;
                }
                match update {
                    LatestUpdate::Reset => {
                        tracker = Tracker::default();
                        if build_num > 0 {
                            tracker.set_build_metadata(build_num, "");
                        }
                        current_log_path = None;
                        seen_combats.clear();
                        seen_combats.shrink_to_fit();
                        saved_rounds = 0;
                        saved_game_over = false;
                        active_db_match_id = None;
                        dirty = false;
                        batch_had_live_lines = false;
                        last_synced_local_seq = 0;
                        pending_backfill = None;
                        {
                            let mut live = shared.live.write().unwrap();
                            live.log_connected = false;
                            live.active_log_path = None;
                            live.active_match_record = None;
                            live.snapshot = None;
                            live.live_sim = None;
                            live.overlay_state = Arc::new(empty_overlay_state());
                            live.db_match_id = None;
                            live.log_status =
                                shared.compute_log_status(false, live.hs_running, false);
                            live.state_revision += 1;
                        }
                        shared.live_match_active.store(false, Ordering::Release);
                        shared.has_counters.store(false, Ordering::Release);
                        shared.has_partial_details.store(false, Ordering::Release);
                        shared.refresh_audit_yield();
                        request_repaint_root_companion(&ctx);
                        request_repaint_live_overlays(&ctx);
                    }
                    LatestUpdate::Opened { path, plan } => {
                        tracker = Tracker::default();
                        if build_num > 0 {
                            tracker.set_build_metadata(build_num, "");
                        }
                        if plan.preceding_matches > 0 {
                            tracker.set_match_number(plan.preceding_matches);
                        }
                        current_log_path = Some(path.to_path_buf());
                        seen_combats.clear();
                        seen_combats.shrink_to_fit();
                        saved_rounds = 0;
                        saved_game_over = false;
                        active_db_match_id = None;
                        dirty = false;
                        batch_had_live_lines = false;
                        last_synced_local_seq = 0;
                        pending_backfill = None;
                        if !plan.skipped_completed.is_empty() {
                            if plan.has_active_match {
                                pending_backfill =
                                    Some((path.to_path_buf(), plan.skipped_completed));
                            } else {
                                spawn_completed_match_backfill(
                                    path.to_path_buf(),
                                    plan.skipped_completed,
                                    build_num,
                                    Arc::clone(&shared),
                                    audit_tx.clone(),
                                );
                            }
                        }
                        let mut live = shared.live.write().unwrap();
                        live.log_connected = true;
                        live.active_log_path = current_log_path.clone();
                        live.db_match_id = None;
                        live.log_status = shared.compute_log_status(
                            true,
                            live.hs_running,
                            live.active_match_record.is_some(),
                        );
                        live.state_revision += 1;
                        drop(live);
                        request_repaint_root_companion(&ctx);
                        request_repaint_live_overlays(&ctx);
                    }
                    LatestUpdate::Line { bytes, historical } => {
                        if !historical {
                            batch_had_live_lines = true;
                        }
                        let change = tracker.ingest(bytes);
                        if change == Change::None {
                            return;
                        }
                        dirty = true;
                        if change == Change::Match {
                            seen_combats.clear();
                            seen_combats.shrink_to_fit();
                            saved_rounds = 0;
                            saved_game_over = false;
                            active_db_match_id = None;
                        }
                        if historical
                            && change == Change::Phase
                            && !saved_game_over
                            && let Some(snapshot) = tracker.snapshot()
                            && snapshot.phase == Phase::GameOver
                        {
                            if store.is_none() {
                                match Store::open(&shared.db_path) {
                                    Ok(db) => store = Some(db),
                                    Err(err) => shared
                                        .set_storage_error(format!("Match DB unavailable: {err}")),
                                }
                            }
                            if let Some(path) = current_log_path.as_deref()
                                && let Some(db) = store.as_ref()
                            {
                                if let Ok(Some(existing_id)) = db.completed_match_id(
                                    path,
                                    snapshot.match_number,
                                    snapshot.round,
                                ) {
                                    saved_game_over = true;
                                    shared.clear_storage_error();
                                    enqueue_post_match_audit(
                                        db,
                                        &audit_tx,
                                        path,
                                        existing_id,
                                        &snapshot,
                                    );
                                } else {
                                    match db.save(path, &snapshot) {
                                        Ok(match_id) => {
                                            saved_game_over = true;
                                            shared.clear_storage_error();
                                            shared.send_storage(StorageReq::RefreshMatch {
                                                match_id,
                                                is_new_save: true,
                                            });
                                            enqueue_post_match_audit(
                                                db, &audit_tx, path, match_id, &snapshot,
                                            );
                                        }
                                        Err(err) => shared.set_storage_error(format!(
                                            "Failed to save match: {err}"
                                        )),
                                    }
                                }
                            }
                        }
                    }
                    LatestUpdate::CaughtUp => {
                        let live_event = batch_had_live_lines;
                        batch_had_live_lines = false;
                        let local_seq = tracker.local_state_seq();
                        let local_changed = live_event && local_seq != last_synced_local_seq;
                        if (dirty || local_changed)
                            && let Some(snapshot) = tracker.snapshot()
                        {
                            let was_dirty = dirty;
                            dirty = false;
                            last_synced_local_seq = local_seq;
                            let live_friendly = tracker.live_friendly_state();
                            let live_counters = tracker.live_bg_counters();
                            sync_snapshot_to_state_with_live_friendly(
                                &ctx,
                                overlay_vp,
                                &shared,
                                &sim_tx,
                                &audit_tx,
                                &mut store,
                                current_log_path.as_deref(),
                                &snapshot,
                                live_friendly.as_ref(),
                                Some(&live_counters),
                                false,
                                live_event,
                                true,
                                was_dirty,
                                &mut seen_combats,
                                &mut saved_rounds,
                                &mut saved_game_over,
                                &mut active_db_match_id,
                            );
                            if saved_game_over
                                && snapshot.phase == Phase::GameOver
                                && (!live_event
                                    || snapshot.visual_phase == Some(Phase::GameOver)
                                    || !shared.hs_running.load(Ordering::Acquire))
                            {
                                tracker.compact_completed_match();
                            }
                        }
                        if let Some((bf_path, bf_spans)) = pending_backfill.take() {
                            spawn_completed_match_backfill(
                                bf_path,
                                bf_spans,
                                build_num,
                                Arc::clone(&shared),
                                audit_tx.clone(),
                            );
                        }
                    }
                }
            },
        );
        if res.is_err() {
            thread::sleep(Duration::from_secs(2));
        }
    }
}

fn spawn_completed_match_backfill(
    log_path: PathBuf,
    spans: Vec<MatchSpan>,
    build_num: u32,
    shared: Arc<SharedRuntime>,
    audit_tx: Sender<AuditJob>,
) {
    let _ = thread::Builder::new()
        .name("cinder-log-backfill".to_owned())
        .spawn(move || {
            #[cfg(windows)]
            {
                use windows_sys::Win32::System::Threading::{
                    GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
                };
                let _ =
                    unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
            }
            let Ok(store) = Store::open(&shared.db_path) else {
                return;
            };
            for span in spans {
                if shared.shutdown.load(Ordering::Relaxed) {
                    return;
                }
                let Some(end_offset) = span.end_offset else {
                    continue;
                };
                if let Ok(Some(_)) = store.completed_match_id(&log_path, span.match_number, 1) {
                    continue;
                }
                while shared.live_match_active.load(Ordering::Acquire) {
                    if shared.shutdown.load(Ordering::Relaxed) {
                        return;
                    }
                    thread::sleep(Duration::from_millis(500));
                }
                if shared.shutdown.load(Ordering::Relaxed) {
                    return;
                }
                let mut replay_tracker = Tracker::default();
                if build_num > 0 {
                    replay_tracker.set_build_metadata(build_num, "");
                }
                if span.match_number > 1 {
                    replay_tracker.set_match_number(span.match_number - 1);
                }
                if bg_log_watcher::read_byte_range_lines(
                    &log_path,
                    span.start_offset,
                    end_offset,
                    |bytes| {
                        let _ = replay_tracker.ingest(bytes);
                    },
                )
                .is_err()
                {
                    continue;
                }
                if let Some(snapshot) = replay_tracker.snapshot()
                    && !is_duos_snapshot(&snapshot)
                    && snapshot.phase == Phase::GameOver
                    && let Ok(match_id) = store.save(&log_path, &snapshot)
                {
                    shared.clear_storage_error();
                    shared.send_storage(StorageReq::RefreshMatch {
                        match_id,
                        is_new_save: true,
                    });
                    enqueue_post_match_audit(&store, &audit_tx, &log_path, match_id, &snapshot);
                }
            }
        });
}

fn should_dispatch_live_combat(
    prev: Option<(u32, bool)>,
    lookahead_revision: u32,
    combat_resolved: bool,
    historical: bool,
    from_caught_up: bool,
) -> bool {
    if historical {
        return false;
    }
    let state_ver = (lookahead_revision, combat_resolved);
    let advanced = prev.is_none_or(|p| state_ver > p);
    advanced && (combat_resolved || from_caught_up)
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
fn sync_snapshot_to_state(
    ctx: &egui::Context,
    overlay_vp: ViewportId,
    shared: &SharedRuntime,
    sim_tx: &Sender<SimJob>,
    audit_tx: &Sender<AuditJob>,
    store: &mut Option<Store>,
    log_path: Option<&Path>,
    snapshot: &Snapshot,
    historical: bool,
    live_event: bool,
    from_caught_up: bool,
    seen_combats: &mut HashMap<(u32, u32, String), (u32, bool)>,
    saved_rounds: &mut usize,
    saved_game_over: &mut bool,
    active_db_match_id: &mut Option<i64>,
) {
    sync_snapshot_to_state_with_live_friendly(
        ctx,
        overlay_vp,
        shared,
        sim_tx,
        audit_tx,
        store,
        log_path,
        snapshot,
        None,
        None,
        historical,
        live_event,
        from_caught_up,
        true,
        seen_combats,
        saved_rounds,
        saved_game_over,
        active_db_match_id,
    );
}

fn is_duos_snapshot(snapshot: &Snapshot) -> bool {
    GameMode::from_mode_str(&snapshot.mode) == GameMode::Duos || snapshot.teammate.is_some()
}

#[allow(clippy::too_many_arguments)]
fn sync_snapshot_to_state_with_live_friendly(
    ctx: &egui::Context,
    _overlay_vp: ViewportId,
    shared: &SharedRuntime,
    sim_tx: &Sender<SimJob>,
    audit_tx: &Sender<AuditJob>,
    store: &mut Option<Store>,
    log_path: Option<&Path>,
    snapshot: &Snapshot,
    live_friendly: Option<&LiveFriendlyState>,
    live_counters: Option<&LiveBgCounterState>,
    historical: bool,
    live_event: bool,
    from_caught_up: bool,
    was_dirty: bool,
    seen_combats: &mut HashMap<(u32, u32, String), (u32, bool)>,
    saved_rounds: &mut usize,
    saved_game_over: &mut bool,
    active_db_match_id: &mut Option<i64>,
) {
    if is_duos_snapshot(snapshot) {
        *active_db_match_id = None;
        *saved_rounds = 0;
        *saved_game_over = false;
        shared.live_match_active.store(false, Ordering::Release);
        shared.has_counters.store(false, Ordering::Release);
        shared.has_partial_details.store(false, Ordering::Release);
        shared.refresh_audit_yield();
        let mut changed = false;
        {
            let idle_overlay = empty_overlay_state();
            let mut live = shared.live.write().unwrap();
            let was_active = live.snapshot.is_some()
                || live.active_match_record.is_some()
                || live.live_sim.is_some()
                || *live.overlay_state != idle_overlay
                || live.db_match_id.is_some();
            if was_active {
                live.snapshot = None;
                live.active_match_record = None;
                live.live_sim = None;
                live.overlay_state = Arc::new(idle_overlay);
                live.live_odds_round = None;
                live.live_odds_gen = live.live_odds_gen.wrapping_add(1);
                live.db_match_id = None;
                live.state_revision += 1;
                changed = true;
            }
            live.log_connected = true;
            live.log_status = shared.compute_log_status(true, live.hs_running, false);
            live.active_log_path = log_path.map(Path::to_path_buf);
        }
        if changed {
            request_repaint_root_companion(ctx);
            request_repaint_registered_overlay(ctx, overlay_hud_viewport_id());
            request_repaint_registered_overlay(ctx, overlay_rail_viewport_id());
        }
        return;
    }

    #[cfg(windows)]
    let hs_running = shared.live.read().unwrap().hs_running;
    #[cfg(not(windows))]
    let hs_running = !historical;

    let cards = shared.cards_snapshot();
    let next_counters =
        if hs_running && snapshot.phase != Phase::GameOver && snapshot.phase != Phase::Lobby {
            live_counters
                .map(|raw| evaluate_bg_counters(raw, &cards))
                .unwrap_or_default()
        } else {
            Vec::new()
        };
    let next_choice_open = hs_running
        && snapshot.phase != Phase::GameOver
        && snapshot.phase != Phase::Lobby
        && live_counters.is_some_and(|raw| raw.choice_open);
    let last_opp_ids = shared.last_opp_cards_snapshot();
    let next_highlight_last_opp = hs_running
        && snapshot.phase == Phase::Recruit
        && live_counters.is_some_and(|raw| has_last_opponent_card_visible(raw, &last_opp_ids));
    let live_sim =
        if hs_running && snapshot.phase != Phase::GameOver && snapshot.phase != Phase::Lobby {
            build_live_sim_payload(snapshot, live_friendly, &cards)
        } else {
            None
        };

    if !was_dirty {
        let mut changed = false;
        let mut overlay_changed = false;
        {
            let mut live = shared.live.write().unwrap();
            let live_sim_changed = live.live_sim.as_ref().map(|p| p.signature)
                != live_sim.as_ref().map(|p| p.signature);
            let highlight_vis_changed =
                live.overlay_state.highlight_last_opponent != next_highlight_last_opp;
            let counters_changed = live.overlay_state.counters != next_counters
                || live.overlay_state.choice_open != next_choice_open
                || highlight_vis_changed;
            let counters_vis_changed =
                live.overlay_state.counters.is_empty() != next_counters.is_empty();
            if live_sim_changed || counters_changed {
                if live_sim_changed {
                    live.live_sim = live_sim;
                    changed = true;
                }
                if counters_changed {
                    shared
                        .has_counters
                        .store(!next_counters.is_empty(), Ordering::Release);
                    let ov = Arc::make_mut(&mut live.overlay_state);
                    ov.counters = next_counters;
                    ov.choice_open = next_choice_open;
                    ov.highlight_last_opponent = next_highlight_last_opp;
                    overlay_changed = true;
                    if counters_vis_changed || highlight_vis_changed {
                        changed = true;
                    }
                }
                live.state_revision += 1;
            }
        }
        if changed {
            request_repaint_root_companion(ctx);
        }
        if overlay_changed {
            request_repaint_registered_overlay(ctx, overlay_hud_viewport_id());
        }
        return;
    }

    enum OddsAction<'a> {
        ClearToDefault,
        ResetWaiting,
        DispatchFight { fight: &'a Combat, is_current: bool },
        UpdateBarPhase { is_current: bool },
        Keep,
    }

    let mask_live_game_over = !historical
        && live_event
        && snapshot.phase == Phase::GameOver
        && snapshot.visual_phase != Some(Phase::GameOver)
        && !snapshot.fights.is_empty();

    let action = if snapshot.phase == Phase::Lobby
        || (snapshot.phase == Phase::GameOver && !mask_live_game_over)
    {
        OddsAction::ClearToDefault
    } else if snapshot.phase == Phase::HeroSelect
        || (snapshot.round <= 1 && snapshot.phase == Phase::Recruit)
    {
        OddsAction::ResetWaiting
    } else if let Some(fight) = snapshot.fights.last() {
        let key = (snapshot.match_number, fight.round, fight.clock.clone());
        let is_current = mask_live_game_over
            || snapshot.phase == Phase::Combat
            || snapshot.visual_phase == Some(Phase::Combat)
            || (snapshot.visual_phase.is_none()
                && snapshot.phase == Phase::Recruit
                && snapshot.recruit_timer.is_none()
                && fight.round + 1 >= snapshot.round);
        if should_dispatch_live_combat(
            seen_combats.get(&key).copied(),
            fight.lookahead_revision,
            fight.combat_resolved,
            historical,
            from_caught_up,
        ) {
            seen_combats.insert(key, (fight.lookahead_revision, fight.combat_resolved));
            OddsAction::DispatchFight { fight, is_current }
        } else {
            OddsAction::UpdateBarPhase { is_current }
        }
    } else {
        OddsAction::Keep
    };

    let mut overlay_state = snapshot_to_overlay_state(snapshot, &cards, CombatOdds::default());
    let mut live_record =
        if hs_running && snapshot.phase != Phase::GameOver && snapshot.phase != Phase::Lobby {
            let session_key = log_path.map(session_key_for_log).unwrap_or_default();
            let mut rec: MatchRecord =
                snapshot_to_live_record_with_session(snapshot, &cards, &session_key);
            rec.db_id = *active_db_match_id;
            Some(rec)
        } else {
            None
        };

    shared
        .live_match_active
        .store(live_record.is_some(), Ordering::Release);
    shared.refresh_audit_yield();

    let has_hovered_slot = shared.overlay_win.lock().unwrap().hovered_slot.is_some();
    let top_changed;
    let rail_changed;
    let counters_changed;
    let mut dispatch_job: Option<(u64, Combat, bool)> = None;
    {
        let mut live = shared.live.write().unwrap();
        let same_match = live
            .snapshot
            .as_ref()
            .is_some_and(|s| s.match_number == snapshot.match_number);
        if same_match
            && let (Some(rec), Some(prev_rec)) =
                (live_record.as_mut(), live.active_match_record.as_ref())
        {
            for r in &mut rec.rounds {
                if let Some(old) = prev_rec.rounds.iter().find(|o| o.round == r.round)
                    && r.predicted_win_pct.is_none()
                {
                    r.predicted_win_pct = old.predicted_win_pct;
                    r.predicted_tie_pct = old.predicted_tie_pct;
                    r.predicted_loss_pct = old.predicted_loss_pct;
                    r.predicted_lethal_pct = old.predicted_lethal_pct;
                    r.predicted_death_pct = old.predicted_death_pct;
                    r.predicted_avg_dmg_dealt = old.predicted_avg_dmg_dealt;
                    r.predicted_avg_dmg_taken = old.predicted_avg_dmg_taken;
                    r.first_attacker_win_pct = old.first_attacker_win_pct;
                    r.second_attacker_win_pct = old.second_attacker_win_pct;
                    r.pre_combat = old.pre_combat;
                    r.partial_effects = old.partial_effects;
                    r.omitted_summary = old.omitted_summary.clone();
                }
            }
        }

        let mut next_odds = live.overlay_state.odds;
        let mut next_partial_details =
            std::mem::take(&mut Arc::make_mut(&mut live.overlay_state).partial_details);
        match action {
            OddsAction::ClearToDefault => {
                next_odds = CombatOdds::default();
                next_partial_details.clear();
                live.live_odds_round = None;
                live.live_odds_gen = live.live_odds_gen.wrapping_add(1);
            }
            OddsAction::ResetWaiting => {
                next_odds = CombatOdds {
                    bar_phase: CombatBarPhase::Waiting,
                    ..CombatOdds::default()
                };
                next_partial_details.clear();
                live.live_odds_round = None;
                live.live_odds_gen = live.live_odds_gen.wrapping_add(1);
            }
            OddsAction::DispatchFight { fight, is_current } => {
                let target = (snapshot.match_number, fight.round);
                let same_round = live.live_odds_round == Some(target);
                if !same_round {
                    next_odds = CombatOdds::default();
                    next_partial_details.clear();
                }
                next_odds.bar_phase = if is_current {
                    CombatBarPhase::CurrentCombat
                } else {
                    CombatBarPhase::PreviousCombat
                };
                next_odds.calculating = true;
                live.live_odds_round = Some(target);
                live.live_odds_gen = live.live_odds_gen.wrapping_add(1);
                dispatch_job = Some((live.live_odds_gen, fight.clone(), is_current));
            }
            OddsAction::UpdateBarPhase { is_current } => {
                if live
                    .live_odds_round
                    .is_some_and(|(m, _)| m != snapshot.match_number)
                {
                    next_odds = CombatOdds::default();
                    next_partial_details.clear();
                    live.live_odds_round = None;
                    live.live_odds_gen = live.live_odds_gen.wrapping_add(1);
                }
                next_odds.bar_phase = if is_current {
                    CombatBarPhase::CurrentCombat
                } else {
                    CombatBarPhase::PreviousCombat
                };
            }
            OddsAction::Keep => {
                if live
                    .live_odds_round
                    .is_some_and(|(m, _)| m != snapshot.match_number)
                {
                    next_odds = CombatOdds::default();
                    next_partial_details.clear();
                    live.live_odds_round = None;
                    live.live_odds_gen = live.live_odds_gen.wrapping_add(1);
                }
            }
        }

        if mask_live_game_over {
            overlay_state.phase = OverlayPhase::Combat;
            overlay_state.combat_est_secs = snapshot
                .fights
                .last()
                .filter(|f| f.combat_resolved)
                .and_then(|f| f.estimated_combat_secs);
            if same_match
                && !live.overlay_state.leaderboard.is_empty()
                && snapshot
                    .lobby_heroes
                    .iter()
                    .all(|h| h.visual_leaderboard_place.is_none())
            {
                overlay_state.leaderboard = live.overlay_state.leaderboard.clone();
            }
        }
        overlay_state.odds = next_odds;
        overlay_state.partial_details = next_partial_details;
        overlay_state.counters = next_counters;
        overlay_state.choice_open = next_choice_open;
        overlay_state.highlight_last_opponent = next_highlight_last_opp;
        let in_match = live_record.is_some();
        live.snapshot =
            if !matches!(snapshot.phase, Phase::Lobby | Phase::GameOver) || mask_live_game_over {
                Some(snapshot.clone())
            } else {
                None
            };
        live.active_match_record = live_record;
        live.live_sim = live_sim;
        top_changed = live.overlay_state.phase != overlay_state.phase
            || live.overlay_state.turn != overlay_state.turn
            || live.overlay_state.odds != overlay_state.odds
            || live.overlay_state.partial_details != overlay_state.partial_details
            || live.overlay_state.highlight_last_opponent != overlay_state.highlight_last_opponent
            || live.overlay_state.combat_est_secs != overlay_state.combat_est_secs
            || (has_hovered_slot && live.overlay_state.leaderboard != overlay_state.leaderboard);
        rail_changed = live.overlay_state.phase != overlay_state.phase
            || live.overlay_state.turn != overlay_state.turn
            || live.overlay_state.tier7_active != overlay_state.tier7_active
            || live.overlay_state.is_duos != overlay_state.is_duos
            || live.overlay_state.active_tribes != overlay_state.active_tribes
            || live.overlay_state.banned_tribes != overlay_state.banned_tribes;
        counters_changed = live.overlay_state.phase != overlay_state.phase
            || live.overlay_state.counters != overlay_state.counters
            || live.overlay_state.choice_open != overlay_state.choice_open;
        shared
            .has_counters
            .store(!overlay_state.counters.is_empty(), Ordering::Release);
        shared
            .has_partial_details
            .store(!overlay_state.partial_details.is_empty(), Ordering::Release);
        live.overlay_state = Arc::new(overlay_state);
        live.log_connected = true;
        live.log_status = shared.compute_log_status(true, live.hs_running, in_match);
        live.active_log_path = log_path.map(Path::to_path_buf);
        live.db_match_id = *active_db_match_id;
        live.state_revision += 1;
    }

    let mut dispatched_sim = false;
    if let Some((generation, combat, is_current)) = dispatch_job {
        dispatched_sim = sim_tx
            .send(SimJob::LiveCombat {
                generation,
                match_number: snapshot.match_number,
                round: combat.round,
                clock: combat.clock.clone(),
                combat,
                teammate: snapshot.teammate.clone(),
                is_current,
                db_match_id: *active_db_match_id,
            })
            .is_ok();
    }

    if !historical || dispatched_sim {
        request_repaint_root_companion(ctx);
    }
    if !historical {
        if top_changed || counters_changed || dispatched_sim {
            request_repaint_registered_overlay(ctx, overlay_hud_viewport_id());
            #[cfg(windows)]
            if !windows::is_overlay_window_visible("cinder-overlay-hud") {
                ctx.request_repaint_of(ViewportId::ROOT);
            }
        }
        if rail_changed {
            request_repaint_registered_overlay(ctx, overlay_rail_viewport_id());
        }
    } else if dispatched_sim {
        request_repaint_registered_overlay(ctx, overlay_hud_viewport_id());
    }

    if let Some(path) = log_path {
        if store.is_none() {
            match Store::open(&shared.db_path) {
                Ok(db) => *store = Some(db),
                Err(err) => shared.set_storage_error(format!("Match DB unavailable: {err}")),
            }
        }
        if let Some(db) = store.as_ref() {
            let mut completed_match_id = None;
            let saved_id = if snapshot.phase == Phase::GameOver && !*saved_game_over {
                match db.save(path, snapshot) {
                    Ok(id) => {
                        shared.clear_storage_error();
                        *saved_game_over = true;
                        completed_match_id = Some(id);
                        Some(id)
                    }
                    Err(err) => {
                        shared.set_storage_error(format!("Failed to save match: {err}"));
                        None
                    }
                }
            } else if should_persist_in_progress(
                snapshot.fights.len(),
                *saved_rounds,
                snapshot.phase,
            ) {
                match db.save_in_progress(path, snapshot) {
                    Ok(id) => {
                        shared.clear_storage_error();
                        *saved_rounds = snapshot.fights.len();
                        Some(id)
                    }
                    Err(err) => {
                        shared.set_storage_error(format!("Failed to save live round: {err}"));
                        None
                    }
                }
            } else {
                None
            };
            if let Some(id) = saved_id {
                *active_db_match_id = Some(id);
                {
                    let mut live = shared.live.write().unwrap();
                    live.db_match_id = Some(id);
                    if let Some(rec) = live.active_match_record.as_mut() {
                        rec.db_id = Some(id);
                    }
                }
                shared.send_storage(StorageReq::RefreshMatch {
                    match_id: id,
                    is_new_save: completed_match_id.is_some(),
                });
            }
            if let Some(match_id) = completed_match_id {
                if live_event && !historical {
                    shared.live_completed_matches.fetch_add(1, Ordering::AcqRel);
                    request_repaint_root_companion(ctx);
                }
                enqueue_post_match_audit(db, audit_tx, path, match_id, snapshot);
            }
        }
    }
}

fn enqueue_post_match_audit(
    db: &Store,
    audit_tx: &Sender<AuditJob>,
    log_path: &Path,
    db_match_id: i64,
    snapshot: &Snapshot,
) {
    if is_duos_snapshot(snapshot) {
        return;
    }
    let odds_by_round: HashMap<u32, RoundOddsRow> = db
        .load_round_odds(db_match_id)
        .unwrap_or_default()
        .into_iter()
        .map(|row| (row.round, row))
        .collect();
    let existing_audit_rounds: HashSet<u32> = db
        .load_round_order_audits(db_match_id)
        .unwrap_or_default()
        .into_iter()
        .map(|audit| audit.round)
        .collect();
    let rounds: Vec<u32> = snapshot
        .fights
        .iter()
        .filter(|fight| {
            let Some(odds) = odds_by_round.get(&fight.round) else {
                return true;
            };
            if existing_audit_rounds.contains(&fight.round)
                || fight.friendly.len() <= 1
                || fight.opposing.is_empty()
                || (odds.loss_pct == 0.0 && odds.tie_pct == 0.0)
            {
                return false;
            }
            let first = &fight.friendly[0];
            let first_sig = (
                first.card_id.as_deref(),
                first.attack,
                first.health,
                first.golden,
                first.keywords.as_slice(),
            );
            fight.friendly[1..].iter().any(|m| {
                (
                    m.card_id.as_deref(),
                    m.attack,
                    m.health,
                    m.golden,
                    m.keywords.as_slice(),
                ) != first_sig
            })
        })
        .map(|fight| fight.round)
        .collect();
    if rounds.is_empty() {
        return;
    }
    let (session, match_num) = db
        .match_session_and_number(db_match_id)
        .ok()
        .flatten()
        .unwrap_or_else(|| (session_key_for_log(log_path), snapshot.match_number));
    let match_key = normalize_match_key(&session, match_num);
    let _ = audit_tx.send(AuditJob {
        db_match_id,
        match_key,
        rounds_filter: Some(rounds),
        teammate: snapshot.teammate.clone(),
    });
}

fn session_key_for_log(source: &Path) -> String {
    let source = source
        .canonicalize()
        .unwrap_or_else(|_| source.to_path_buf());
    if let Some(parent) = source.parent()
        && parent
            .file_name()
            .is_some_and(|name| name.to_string_lossy().starts_with("Hearthstone_"))
    {
        return parent.to_string_lossy().into_owned();
    }
    let created = source
        .metadata()
        .and_then(|metadata| metadata.created())
        .ok()
        .and_then(|time| time.duration_since(std::time::SystemTime::UNIX_EPOCH).ok());
    format!("{}::{created:?}", source.to_string_lossy())
}

fn read_nearby_build_number(logs_dir: &Path) -> Option<u32> {
    let candidates = [
        logs_dir.join(".build.info"),
        logs_dir
            .parent()
            .map(|p| p.join(".build.info"))
            .unwrap_or_default(),
        logs_dir
            .parent()
            .and_then(Path::parent)
            .map(|p| p.join(".build.info"))
            .unwrap_or_default(),
    ];
    for path in candidates {
        if path.is_file()
            && let Ok(text) = fs::read_to_string(&path)
            && let Some(build) = parse_build_info(&text)
        {
            return Some(build);
        }
    }
    None
}

#[cfg_attr(not(test), allow(dead_code))]
const PASSTHROUGH_EXIT_DEBOUNCE: Duration = Duration::from_millis(150);

fn should_persist_in_progress(fights_len: usize, saved_rounds: usize, phase: Phase) -> bool {
    fights_len > saved_rounds && phase != Phase::Combat
}

#[cfg_attr(not(test), allow(dead_code))]
fn resolve_overlay_passthrough(
    visible: bool,
    pinned: bool,
    in_hit: bool,
    prev_passthrough: bool,
    leave_at: Option<Instant>,
    now: Instant,
) -> (bool, Option<Instant>) {
    if !visible {
        return (true, None);
    }
    if pinned || in_hit {
        return (false, None);
    }
    if !prev_passthrough {
        let start = leave_at.unwrap_or(now);
        if now.duration_since(start) >= PASSTHROUGH_EXIT_DEBOUNCE {
            return (true, None);
        }
        return (false, Some(start));
    }
    (true, None)
}

fn window_tracker_timer_ms(hs_running: bool, visible: bool) -> u32 {
    if !hs_running {
        1500
    } else if !visible {
        1000
    } else {
        60
    }
}

#[cfg(windows)]
pub fn spawn_window_tracker(ctx: egui::Context, shared: Arc<SharedRuntime>) {
    use std::cell::Cell;
    use windows_sys::Win32::{
        Foundation::{ERROR_NO_MORE_FILES, HWND, INVALID_HANDLE_VALUE, POINT, RECT},
        Graphics::Gdi::ClientToScreen,
        System::{
            Diagnostics::ToolHelp::{
                CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
                TH32CS_SNAPPROCESS,
            },
            Threading::GetCurrentThreadId,
        },
        UI::{
            Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent},
            HiDpi::{
                DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow,
                SetThreadDpiAwarenessContext,
            },
            WindowsAndMessaging::{
                DispatchMessageW, EVENT_OBJECT_LOCATIONCHANGE, EVENT_SYSTEM_FOREGROUND,
                EVENT_SYSTEM_MINIMIZEEND, EVENT_SYSTEM_MINIMIZESTART, GetClientRect,
                GetForegroundWindow, GetMessageW, GetWindowThreadProcessId, IsIconic, IsWindow,
                IsWindowVisible, KillTimer, MSG, OBJID_WINDOW, PM_NOREMOVE, PM_REMOVE,
                PeekMessageW, PostThreadMessageW, SetTimer, WINEVENT_OUTOFCONTEXT,
                WINEVENT_SKIPOWNPROCESS, WM_APP, WM_TIMER,
            },
        },
    };

    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetAsyncKeyState(v_key: i32) -> i16;
    }

    const VK_LBUTTON: i32 = 0x01;
    const VK_RBUTTON: i32 = 0x02;
    const VK_TAB: i32 = 0x09;
    const VK_SHIFT: i32 = 0x10;
    const VK_CONTROL: i32 = 0x11;
    const VK_MENU: i32 = 0x12;
    const WM_TRACKER_WAKE: u32 = WM_APP + 1;

    thread_local! {
        static TRACKER_WAKE: Cell<(u32, bool, bool)> = const { Cell::new((0, false, false)) };
        static WATCHED_HS_HWND: Cell<usize> = const { Cell::new(0) };
    }

    unsafe extern "system" fn win_event_proc(
        _hook: HWINEVENTHOOK,
        event: u32,
        hwnd: HWND,
        id_object: i32,
        id_child: i32,
        _event_thread: u32,
        _event_time: u32,
    ) {
        if event == EVENT_OBJECT_LOCATIONCHANGE {
            let watched = WATCHED_HS_HWND.with(Cell::get);
            if id_object != OBJID_WINDOW
                || id_child != 0
                || watched == 0
                || hwnd as usize != watched
            {
                return;
            }
        }
        TRACKER_WAKE.with(|cell| {
            let (tid, queued, fg) = cell.get();
            if tid == 0 {
                return;
            }
            let next_fg = fg || event == EVENT_SYSTEM_FOREGROUND;
            if !queued {
                cell.set((tid, true, next_fg));
                unsafe {
                    let _ = PostThreadMessageW(tid, WM_TRACKER_WAKE, 0, 0);
                }
            } else if next_fg && !fg {
                cell.set((tid, queued, true));
            }
        });
    }

    fn hearthstone_pids() -> Vec<u32> {
        use std::{
            ffi::OsString,
            os::windows::{
                ffi::OsStringExt,
                io::{FromRawHandle, OwnedHandle},
            },
        };
        let mut pids = Vec::new();
        let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
        if snapshot == INVALID_HANDLE_VALUE {
            return pids;
        }
        let _snapshot = unsafe { OwnedHandle::from_raw_handle(snapshot) };
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut ok = unsafe { Process32FirstW(snapshot, &mut entry) };
        while ok != 0 {
            let name = entry.szExeFile.split(|&u| u == 0).next().unwrap_or(&[]);
            if OsString::from_wide(name).eq_ignore_ascii_case("Hearthstone.exe") {
                pids.push(entry.th32ProcessID);
            }
            ok = unsafe { Process32NextW(snapshot, &mut entry) };
        }
        let _ = ERROR_NO_MORE_FILES;
        pids
    }

    fn window_client_rect(hwnd: HWND) -> Option<ClientRect> {
        if hwnd.is_null() || unsafe { IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 } {
            return None;
        }
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        let mut origin = POINT { x: 0, y: 0 };
        if unsafe { GetClientRect(hwnd, &mut rect) != 0 && ClientToScreen(hwnd, &mut origin) != 0 }
            && rect.right >= 200
            && rect.bottom >= 200
        {
            Some(ClientRect {
                left: origin.x,
                top: origin.y,
                width: rect.right,
                height: rect.bottom,
                dpi: unsafe { GetDpiForWindow(hwnd).max(96) },
            })
        } else {
            None
        }
    }

    fn key_down(vk: i32) -> bool {
        (unsafe { GetAsyncKeyState(vk) } as u16 & 0x8000) != 0
    }

    let _ =
        thread::Builder::new()
            .name("cinder-window-tracker".to_owned())
            .spawn(move || {
                let original_dpi_ctx = unsafe {
                    SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)
                };
                let hud_vp = overlay_hud_viewport_id();
                let rail_vp = overlay_rail_viewport_id();
                let popover_vp = overlay_popover_viewport_id();
                let mut msg: MSG = unsafe { std::mem::zeroed() };
                unsafe { PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_NOREMOVE) };
                let tid = unsafe { GetCurrentThreadId() };
                TRACKER_WAKE.with(|cell| cell.set((tid, false, false)));
                WATCHED_HS_HWND.with(|cell| cell.set(0));

                let fg_hook = unsafe {
                    SetWinEventHook(
                        EVENT_SYSTEM_FOREGROUND,
                        EVENT_SYSTEM_FOREGROUND,
                        std::ptr::null_mut(),
                        Some(win_event_proc),
                        0,
                        0,
                        WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
                    )
                };
                let mut hs_hooks: [HWINEVENTHOOK; 2] = [std::ptr::null_mut(); 2];
                let mut hooked_hs_pid: u32 = 0;
                let own_pid = std::process::id();

                let mut active_timer_ms = window_tracker_timer_ms(false, false);
                let timer_id = unsafe { SetTimer(std::ptr::null_mut(), 0, active_timer_ms, None) };
                let mut last_hs_hwnd: HWND = std::ptr::null_mut();
                let mut last_hs_pid: u32 = 0;
                let mut rail_hwnd: HWND = std::ptr::null_mut();
                let mut popover_hwnd: HWND = std::ptr::null_mut();
                let mut prev_tab = false;
                let mut prev_pin = false;
                let mut prev_mouse_down = false;
                let mut cached_pids: Vec<u32> = Vec::new();
                let mut last_pid_scan: Option<Instant> = None;
                let mut pending_fg_wake = false;

                loop {
                    if shared.shutdown.load(Ordering::Relaxed) {
                        break;
                    }
                    let now = Instant::now();
                    if std::mem::take(&mut pending_fg_wake)
                        && cached_pids.is_empty()
                        && last_pid_scan
                            .is_some_and(|t| now.duration_since(t) >= Duration::from_secs(1))
                    {
                        last_pid_scan = None;
                    }
                    if last_pid_scan.is_none_or(|t| now.duration_since(t) >= Duration::from_secs(1))
                    {
                        cached_pids = hearthstone_pids();
                        last_pid_scan = Some(now);
                    }
                    let pids = &cached_pids;
                    let hs_now = !pids.is_empty();
                    let hs_changed = {
                        let mut live = shared.live.write().unwrap();
                        let next_hs = hs_now;
                        let next_in_match = if next_hs {
                            live.active_match_record.is_some()
                        } else {
                            false
                        };
                        let next_status =
                            shared.compute_log_status(live.log_connected, next_hs, next_in_match);
                        if live.hs_running != hs_now || live.log_status != next_status {
                            live.hs_running = hs_now;
                            live.log_status = next_status;
                            if !hs_now {
                                live.active_match_record = None;
                                live.snapshot = None;
                                live.live_sim = None;
                                live.overlay_state = Arc::new(empty_overlay_state());
                                live.db_match_id = None;
                            }
                            live.state_revision += 1;
                            true
                        } else {
                            false
                        }
                    };
                    if hs_changed {
                        shared.hs_running.store(hs_now, Ordering::Release);
                        if !hs_now {
                            shared.live_match_active.store(false, Ordering::Release);
                            shared.has_counters.store(false, Ordering::Release);
                            shared.has_partial_details.store(false, Ordering::Release);
                            shared.refresh_audit_yield();
                            request_repaint_live_overlays(&ctx);
                        }
                        ctx.request_repaint_of(ViewportId::ROOT);
                    }
                    let (loop_visible, active_hs_pid) = if pids.is_empty() {
                        last_hs_hwnd = std::ptr::null_mut();
                        last_hs_pid = 0;
                        WATCHED_HS_HWND.with(|cell| cell.set(0));
                        let changed = {
                            let mut st = shared.overlay_win.lock().unwrap();
                            let was_visible = st.visible || st.game_client.is_some();
                            st.game_client = None;
                            st.visible = false;
                            st.cursor_logical = None;
                            st.hovered_slot = None;
                            was_visible
                        };
                        if changed {
                            for title in [
                                "cinder-overlay-hud",
                                "cinder-overlay-rail",
                                "cinder-overlay-popover",
                            ] {
                                let _ = windows::sync_transparent_overlay_window(
                                    title, None, false, true,
                                );
                            }
                            ctx.request_repaint_of(ViewportId::ROOT);
                            request_repaint_live_overlays(&ctx);
                        }
                        prev_tab = false;
                        prev_pin = false;
                        prev_mouse_down = false;
                        (false, 0)
                    } else {
                        let fg = unsafe { GetForegroundWindow() };
                        let mut fg_pid = 0_u32;
                        if !fg.is_null() {
                            unsafe { GetWindowThreadProcessId(fg, &mut fg_pid) };
                        }
                        if fg_pid == own_pid {
                            if rail_hwnd.is_null() || unsafe { IsWindow(rail_hwnd) == 0 } {
                                rail_hwnd = windows::find_own_window_by_title("cinder-overlay-rail")
                                    as HWND;
                            }
                            if popover_hwnd.is_null() || unsafe { IsWindow(popover_hwnd) == 0 } {
                                popover_hwnd =
                                    windows::find_own_window_by_title("cinder-overlay-popover")
                                        as HWND;
                            }
                        }
                        let own_overlay_fg = (!rail_hwnd.is_null() && fg == rail_hwnd)
                            || (!popover_hwnd.is_null() && fg == popover_hwnd);
                        let (visible, client, cur_hs_pid) = if !fg.is_null()
                            && pids.contains(&fg_pid)
                            && let Some(c) = window_client_rect(fg)
                        {
                            last_hs_hwnd = fg;
                            last_hs_pid = fg_pid;
                            (true, Some(c), fg_pid)
                        } else if own_overlay_fg
                            && !last_hs_hwnd.is_null()
                            && let Some(c) = window_client_rect(last_hs_hwnd)
                        {
                            (true, Some(c), last_hs_pid)
                        } else {
                            (false, None, 0)
                        };
                        WATCHED_HS_HWND.with(|cell| {
                            cell.set(if visible { last_hs_hwnd as usize } else { 0 });
                        });

                        let tab = visible && key_down(VK_TAB);
                        let pin_chord = visible
                            && key_down(VK_MENU)
                            && key_down(VK_SHIFT)
                            && !key_down(VK_CONTROL);
                        let tab_edge = tab && !prev_tab;
                        let pin_edge = pin_chord && !prev_pin;
                        prev_tab = tab;
                        prev_pin = pin_chord;
                        let click_outside_popover = if visible
                            && shared.popover_open.load(Ordering::Relaxed)
                        {
                            let mouse_down = key_down(VK_LBUTTON) || key_down(VK_RBUTTON);
                            let clicked_edge = mouse_down && !prev_mouse_down;
                            prev_mouse_down = mouse_down;
                            clicked_edge
                                && !windows::cursor_inside_overlay_window("cinder-overlay-rail")
                                && !windows::cursor_inside_overlay_window("cinder-overlay-popover")
                        } else {
                            prev_mouse_down = false;
                            false
                        };

                        // Read `live` before locking `overlay_win` to preserve lock ordering.
                        let overlay_state = Arc::clone(&shared.live.read().unwrap().overlay_state);

                        let (
                            became_visible,
                            hid_now,
                            client_changed,
                            hud_wake,
                            rail_wake,
                            slot_diff,
                        ) = {
                            let mut st = shared.overlay_win.lock().unwrap();
                            let prev_client = st.game_client;
                            let prev_visible = st.visible;
                            let prev_cursor = st.cursor_logical;
                            let prev_slot = st.hovered_slot;
                            let prev_pinned = st.pinned;
                            if let Some(c) = client
                                && (!prev_visible || prev_client.is_none_or(|p| p.dpi != c.dpi))
                            {
                                st.pixels_per_point = (c.dpi as f32 / 96.0).max(0.5);
                            }
                            let ppp = st.pixels_per_point.max(0.5);

                            let cursor_logical = if visible {
                                client
                                    .and_then(windows::cursor_in_client)
                                    .map(|(px, py)| Pos2::new(px / ppp, py / ppp))
                            } else {
                                None
                            };
                            let next_pinned = if !visible {
                                false
                            } else if pin_edge {
                                !st.pinned
                            } else {
                                st.pinned
                            };
                            let logical_rect = client.map(|c| {
                                centered_16_9(Vec2::new(
                                    c.width as f32 / ppp,
                                    c.height as f32 / ppp,
                                ))
                            });
                            let next_slot = if visible {
                                logical_rect.zip(cursor_logical).and_then(|(rect, pos)| {
                                    hovered_opponent_index(rect, &overlay_state, pos)
                                })
                            } else {
                                None
                            };
                            let (in_top_tip, in_counters_zone, in_counters_popout, in_rail_zone) =
                                if visible {
                                    logical_rect.zip(cursor_logical).map_or(
                                        (false, false, false, false),
                                        |(rect, pos)| {
                                            let top_zone = Rect::from_min_size(
                                                Pos2::new(rect.center().x - 270.0, rect.top()),
                                                Vec2::new(540.0, 96.0),
                                            );
                                            let counters_zone = Rect::from_min_max(
                                                Pos2::new(
                                                    rect.left() + rect.width() * 0.62,
                                                    rect.top() + rect.height() * 0.64,
                                                ),
                                                rect.max,
                                            );
                                            let counters_popout =
                                                hs_popout_overlaps_counters(rect, pos);
                                            let rail_zone =
                                                RightRailState::rail_proximity_rect(rect);
                                            (
                                                top_zone.contains(pos),
                                                counters_zone.contains(pos),
                                                counters_popout,
                                                rail_zone.contains(pos),
                                            )
                                        },
                                    )
                                } else {
                                    (false, false, false, false)
                                };
                            let (
                                was_in_top_tip,
                                was_in_counters_zone,
                                was_in_counters_popout,
                                was_in_rail_zone,
                            ) = if prev_visible {
                                prev_client.zip(prev_cursor).map_or(
                                    (false, false, false, false),
                                    |(c, pos)| {
                                        let rect = centered_16_9(Vec2::new(
                                            c.width as f32 / ppp,
                                            c.height as f32 / ppp,
                                        ));
                                        let top_zone = Rect::from_min_size(
                                            Pos2::new(rect.center().x - 270.0, rect.top()),
                                            Vec2::new(540.0, 96.0),
                                        );
                                        let counters_zone = Rect::from_min_max(
                                            Pos2::new(
                                                rect.left() + rect.width() * 0.62,
                                                rect.top() + rect.height() * 0.64,
                                            ),
                                            rect.max,
                                        );
                                        let counters_popout =
                                            hs_popout_overlaps_counters(rect, pos);
                                        let rail_zone = RightRailState::rail_proximity_rect(rect);
                                        (
                                            top_zone.contains(pos),
                                            counters_zone.contains(pos),
                                            counters_popout,
                                            rail_zone.contains(pos),
                                        )
                                    },
                                )
                            } else {
                                (false, false, false, false)
                            };

                            st.game_client = client;
                            st.visible = visible;
                            st.cursor_logical = cursor_logical;
                            st.pinned = next_pinned;
                            st.hovered_slot = next_slot;
                            if tab_edge {
                                st.lobby_toggle_seq += 1;
                            }
                            if click_outside_popover {
                                st.close_popover_seq = st.close_popover_seq.wrapping_add(1);
                            }

                            let has_counters = shared.has_counters.load(Ordering::Relaxed);
                            let has_partial = shared.has_partial_details.load(Ordering::Relaxed);
                            let odds_hover_reveal =
                                shared.odds_hover_reveal.load(Ordering::Relaxed);
                            let client_diff = prev_client != client;
                            let slot_diff = prev_slot != next_slot;
                            let pin_diff = prev_pinned != next_pinned;
                            let cursor_diff = prev_cursor != cursor_logical;
                            let top_wake = client_diff
                                || slot_diff
                                || pin_diff
                                || ((has_partial || odds_hover_reveal)
                                    && cursor_diff
                                    && (in_top_tip || was_in_top_tip));
                            let rail_zone_edge = in_rail_zone != was_in_rail_zone;
                            let rail_wake =
                                client_diff || tab_edge || rail_zone_edge || click_outside_popover;
                            let counters_wake = has_counters
                                && cursor_diff
                                && (in_counters_zone
                                    || was_in_counters_zone
                                    || in_counters_popout != was_in_counters_popout);
                            let hud_wake = top_wake || counters_wake;
                            let became_vis = !prev_visible && visible;
                            let became_hidden = prev_visible && !visible;
                            (
                                became_vis,
                                became_hidden,
                                client_diff,
                                hud_wake,
                                rail_wake,
                                slot_diff,
                            )
                        };

                        let occluded = visible
                            && !last_hs_hwnd.is_null()
                            && windows::is_window_occluded_by(
                                shared.root_hwnd.load(Ordering::Relaxed),
                                last_hs_hwnd as isize,
                            );
                        let was_occluded = set_root_companion_occluded(occluded);
                        if was_occluded && !occluded {
                            request_repaint_root_companion(&ctx);
                        }

                        if became_visible {
                            ctx.request_repaint_of(ViewportId::ROOT);
                            request_repaint_live_overlays(&ctx);
                        } else if hid_now {
                            for title in [
                                "cinder-overlay-hud",
                                "cinder-overlay-rail",
                                "cinder-overlay-popover",
                            ] {
                                let _ = windows::sync_transparent_overlay_window(
                                    title, None, false, true,
                                );
                            }
                            ctx.request_repaint_of(ViewportId::ROOT);
                            request_repaint_live_overlays(&ctx);
                        } else {
                            if visible && (client_changed || slot_diff) {
                                request_repaint_root_companion(&ctx);
                            }
                            if hud_wake {
                                request_repaint_registered_overlay(&ctx, hud_vp);
                            }
                            if rail_wake {
                                request_repaint_registered_overlay(&ctx, rail_vp);
                            }
                            if tab_edge || click_outside_popover || (visible && client_changed) {
                                request_repaint_registered_overlay(&ctx, popover_vp);
                            }
                        }
                        (visible, cur_hs_pid)
                    };

                    let target_hook_pid = if loop_visible { active_hs_pid } else { 0 };
                    if target_hook_pid != hooked_hs_pid {
                        for hook in &mut hs_hooks {
                            if !hook.is_null() {
                                unsafe {
                                    let _ = UnhookWinEvent(*hook);
                                }
                                *hook = std::ptr::null_mut();
                            }
                        }
                        hooked_hs_pid = target_hook_pid;
                        if hooked_hs_pid != 0 {
                            hs_hooks = unsafe {
                                [
                                    SetWinEventHook(
                                        EVENT_SYSTEM_MINIMIZESTART,
                                        EVENT_SYSTEM_MINIMIZEEND,
                                        std::ptr::null_mut(),
                                        Some(win_event_proc),
                                        hooked_hs_pid,
                                        0,
                                        WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
                                    ),
                                    SetWinEventHook(
                                        EVENT_OBJECT_LOCATIONCHANGE,
                                        EVENT_OBJECT_LOCATIONCHANGE,
                                        std::ptr::null_mut(),
                                        Some(win_event_proc),
                                        hooked_hs_pid,
                                        0,
                                        WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
                                    ),
                                ]
                            };
                        }
                    }

                    let next_timer_ms = window_tracker_timer_ms(hs_now, loop_visible);
                    if timer_id != 0 && next_timer_ms != active_timer_ms {
                        active_timer_ms = next_timer_ms;
                        unsafe {
                            let _ = SetTimer(std::ptr::null_mut(), timer_id, active_timer_ms, None);
                        }
                    }
                    if unsafe { GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) } <= 0 {
                        break;
                    }
                    let handle_msg = |m: &MSG| {
                        if m.message != WM_TIMER && m.message != WM_TRACKER_WAKE {
                            unsafe {
                                DispatchMessageW(m);
                            }
                        }
                    };
                    handle_msg(&msg);
                    while unsafe { PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) }
                        != 0
                    {
                        handle_msg(&msg);
                    }
                    pending_fg_wake = TRACKER_WAKE.with(|c| {
                        let (t, _, fg) = c.get();
                        c.set((t, false, false));
                        fg
                    });
                }

                if timer_id != 0 {
                    unsafe {
                        let _ = KillTimer(std::ptr::null_mut(), timer_id);
                    }
                }
                for hook in std::iter::once(fg_hook)
                    .chain(hs_hooks)
                    .filter(|hook| !hook.is_null())
                {
                    unsafe {
                        let _ = UnhookWinEvent(hook);
                    }
                }
                TRACKER_WAKE.with(|c| c.set((0, false, false)));
                WATCHED_HS_HWND.with(|c| c.set(0));
                if !original_dpi_ctx.is_null() {
                    unsafe {
                        let _ = SetThreadDpiAwarenessContext(original_dpi_ctx);
                    }
                }
            });
}

#[cfg(not(windows))]
pub fn spawn_window_tracker(_ctx: egui::Context, _shared: Arc<SharedRuntime>) {}

pub fn centered_16_9(size: Vec2) -> Rect {
    let target = 16.0 / 9.0;
    let cur = size.x / size.y.max(1.0);
    let game_size = if cur > target {
        Vec2::new(size.y * target, size.y)
    } else {
        Vec2::new(size.x, size.x / target)
    };
    Rect::from_center_size(Pos2::new(size.x * 0.5, size.y * 0.5), game_size)
}

struct MigrationWorkerState {
    total_to_migrate: u64,
    remaining: u64,
    paused_reported: bool,
    backup_prepared: bool,
}

pub fn spawn_storage_worker(
    ctx: egui::Context,
    shared: Arc<SharedRuntime>,
    req_rx: Receiver<StorageReq>,
    reply_tx: Sender<StorageReply>,
) {
    thread::Builder::new()
        .name("cinder-storage-worker".to_owned())
        .spawn(move || {
            let mut store = match Store::open(&shared.db_path) {
                Ok(db) => Some(db),
                Err(err) => {
                    let msg = format!("Failed to open match history DB: {err}");
                    shared.set_storage_error(msg.clone());
                    let _ = reply_tx.send(StorageReply::StorageError(msg));
                    None
                }
            };
            let mut migration: Option<MigrationWorkerState> = None;

            let ensure_store = |store: &mut Option<Store>| -> bool {
                if store.is_some() {
                    return true;
                }
                match Store::open(&shared.db_path) {
                    Ok(db) => {
                        shared.clear_storage_error();
                        *store = Some(db);
                        true
                    }
                    Err(err) => {
                        let msg = format!("Failed to open match history DB: {err}");
                        shared.set_storage_error(msg.clone());
                        let _ = reply_tx.send(StorageReply::StorageError(msg));
                        false
                    }
                }
            };

            let handle_req = |req: StorageReq,
                              store: &mut Option<Store>,
                              migration: &mut Option<MigrationWorkerState>|
             -> bool {
                if shared.shutdown.load(Ordering::Relaxed) {
                    return false;
                }
                if !ensure_store(store) {
                    ctx.request_repaint_of(ViewportId::ROOT);
                    return true;
                }
                let db = store.as_ref().unwrap();
                let offset = local_utc_offset_secs();

                match req {
                    StorageReq::LoadHistory => {
                        match (db.load_summaries(), db.pending_v7_migration_count()) {
                            (Ok(rows), Ok(pending)) => {
                                shared.clear_storage_error();
                                let cards = shared.cards_snapshot();
                                let dbf_map = build_dbf_name_map(&cards);
                                let summaries: Vec<Arc<MatchSummaryEntry>> = rows
                                    .iter()
                                    .map(|r| {
                                        Arc::new(MatchSummaryEntry::from_storage_row(
                                            r, &cards, &dbf_map, offset,
                                        ))
                                    })
                                    .collect();
                                if pending > 0 {
                                    *migration = Some(MigrationWorkerState {
                                        total_to_migrate: pending,
                                        remaining: pending,
                                        paused_reported: false,
                                        backup_prepared: false,
                                    });
                                } else {
                                    *migration = None;
                                    let _ = db.ensure_v6_backup_and_cleanup(&shared.db_path);
                                }
                                let _ = reply_tx.send(StorageReply::HistoryLoaded {
                                    summaries,
                                    pending_migration: pending,
                                });
                            }
                            (Err(err), _) | (_, Err(err)) => {
                                let msg = format!("Failed to load match history: {err}");
                                shared.set_storage_error(msg.clone());
                                let _ = reply_tx.send(StorageReply::StorageError(msg));
                            }
                        }
                    }
                    StorageReq::RefreshMatch {
                        match_id,
                        is_new_save,
                    } => match db.load_summary(match_id) {
                        Ok(Some(row)) => {
                            shared.clear_storage_error();
                            let cards = shared.cards_snapshot();
                            let dbf_map = build_dbf_name_map(&cards);
                            let entry = Arc::new(MatchSummaryEntry::from_storage_row(
                                &row, &cards, &dbf_map, offset,
                            ));
                            let reply = if is_new_save {
                                StorageReply::MatchSaved(entry)
                            } else {
                                StorageReply::MatchUpdated(entry)
                            };
                            let _ = reply_tx.send(reply);
                        }
                        Ok(None) => {}
                        Err(err) => {
                            let msg = format!("Failed to refresh saved match #{match_id}: {err}");
                            shared.set_storage_error(msg.clone());
                            let _ = reply_tx.send(StorageReply::StorageError(msg));
                        }
                    },
                    StorageReq::LoadDetail { match_id } => match db.load_match_detail(match_id) {
                        Ok(opt) => {
                            let cards = shared.cards_snapshot();
                            let detail = opt.map(|d| {
                                Arc::new(MatchDetailEntry::from_storage_detail(&d, &cards))
                            });
                            let _ = reply_tx.send(StorageReply::DetailLoaded { match_id, detail });
                        }
                        Err(err) => {
                            let msg = format!("Failed to load match detail #{match_id}: {err}");
                            shared.set_storage_error(msg.clone());
                            let _ = reply_tx.send(StorageReply::StorageError(msg));
                            let _ = reply_tx.send(StorageReply::DetailLoaded {
                                match_id,
                                detail: None,
                            });
                        }
                    },
                    StorageReq::LoadCombat {
                        match_id,
                        round,
                        context,
                    } => match db.load_combat(match_id, round) {
                        Ok(combat) => {
                            let _ = reply_tx.send(StorageReply::CombatLoaded {
                                match_id,
                                round,
                                combat: combat.map(Box::new),
                                context,
                            });
                        }
                        Err(err) => {
                            let msg = format!(
                                "Failed to load combat round {round} for match #{match_id}: {err}"
                            );
                            shared.set_storage_error(msg.clone());
                            let _ = reply_tx.send(StorageReply::StorageError(msg));
                            let _ = reply_tx.send(StorageReply::CombatLoaded {
                                match_id,
                                round,
                                combat: None,
                                context,
                            });
                        }
                    },
                    StorageReq::QueryPendingAudits { limit } => {
                        if let Ok(rows) = db.load_pending_audit_match_ids(limit) {
                            let out = rows
                                .into_iter()
                                .map(|(id, session, num)| (id, normalize_match_key(&session, num)))
                                .collect();
                            let _ = reply_tx.send(StorageReply::PendingAuditMatches(out));
                        }
                    }
                }
                ctx.request_repaint_of(ViewportId::ROOT);
                true
            };

            loop {
                if shared.shutdown.load(Ordering::Relaxed) {
                    break;
                }

                if let Some(ref mut mig) = migration {
                    while let Ok(req) = req_rx.try_recv() {
                        if !handle_req(req, &mut store, &mut None) {
                            return;
                        }
                    }
                    if shared.audit_yield.load(Ordering::Acquire) {
                        if !mig.paused_reported {
                            mig.paused_reported = true;
                            let _ = reply_tx.send(StorageReply::MigrationBatch {
                                updated: Vec::new(),
                                remaining: mig.remaining,
                                total: mig.total_to_migrate,
                                paused: true,
                            });
                            ctx.request_repaint_of(ViewportId::ROOT);
                        }
                        match req_rx.recv_timeout(Duration::from_millis(250)) {
                            Ok(req) => {
                                if !handle_req(req, &mut store, &mut migration) {
                                    return;
                                }
                            }
                            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                        }
                        continue;
                    }

                    mig.paused_reported = false;
                    if let Some(db) = store.as_ref() {
                        if !mig.backup_prepared {
                            mig.backup_prepared = true;
                            let _ = db.ensure_v6_backup_and_cleanup(&shared.db_path);
                        }
                        match db.migrate_v6_batch(20) {
                            Ok(report) => {
                                let cards = shared.cards_snapshot();
                                let dbf_map = build_dbf_name_map(&cards);
                                let offset = local_utc_offset_secs();
                                let mut updated = Vec::with_capacity(
                                    report.migrated_ids.len() + report.failed_ids.len(),
                                );
                                for &id in
                                    report.migrated_ids.iter().chain(report.failed_ids.iter())
                                {
                                    if let Ok(Some(row)) = db.load_summary(id) {
                                        updated.push(Arc::new(
                                            MatchSummaryEntry::from_storage_row(
                                                &row, &cards, &dbf_map, offset,
                                            ),
                                        ));
                                    }
                                }
                                mig.remaining = report.remaining;
                                let total = mig.total_to_migrate;
                                let remaining = report.remaining;
                                let _ = reply_tx.send(StorageReply::MigrationBatch {
                                    updated,
                                    remaining,
                                    total,
                                    paused: false,
                                });
                                ctx.request_repaint_of(ViewportId::ROOT);
                                if remaining == 0 {
                                    migration = None;
                                    let hs_running = shared.live.read().unwrap().hs_running;
                                    if !hs_running && !shared.audit_yield.load(Ordering::Acquire) {
                                        let _ = db.vacuum_if_idle();
                                    }
                                }
                            }
                            Err(err) => {
                                let msg = format!("Match history upgrade paused: {err}");
                                shared.set_storage_error(msg.clone());
                                let _ = reply_tx.send(StorageReply::StorageError(msg));
                                migration = None;
                                ctx.request_repaint_of(ViewportId::ROOT);
                            }
                        }
                    }
                    continue;
                }

                match req_rx.recv() {
                    Ok(req) => {
                        if !handle_req(req, &mut store, &mut migration) {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
        })
        .expect("spawn storage worker");
}

#[allow(dead_code)]
pub fn spawn_mmr_lookup(
    ctx: egui::Context,
    shared: Arc<SharedRuntime>,
    battletag: String,
    region: String,
) {
    let generation = shared.mmr_gen.fetch_add(1, Ordering::AcqRel) + 1;
    thread::spawn(move || {
        let trimmed = battletag.trim();
        let next = if trimmed.is_empty() {
            MmrLookupState {
                mmr: None,
                status: "Placement-only (no BattleTag)".to_owned(),
            }
        } else {
            let _ = region;
            // Passive non-blocking check with zero external HTTP crates.
            MmrLookupState {
                mmr: None,
                status: "Placement-only (offline/unavailable)".to_owned(),
            }
        };
        if shared.mmr_gen.load(Ordering::Acquire) == generation {
            *shared.mmr.lock().unwrap() = next;
            ctx.request_repaint_of(ViewportId::ROOT);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_combat_dispatch_respects_lookahead_resolution_and_caught_up() {
        // Streaming lines wait until combat_resolved == true.
        assert!(!should_dispatch_live_combat(None, 0, false, false, false));
        // Once combat resolves, dispatch immediately.
        assert!(should_dispatch_live_combat(None, 0, true, false, false));
        // Duplicate observation of same (rev, resolved) does not re-dispatch.
        assert!(!should_dispatch_live_combat(
            Some((0, true)),
            0,
            true,
            false,
            true
        ));
        // Lookahead backfill advancing revision triggers re-simulation.
        assert!(should_dispatch_live_combat(
            Some((0, true)),
            1,
            true,
            false,
            false
        ));
        // CaughtUp dispatches even if log paused before combat_resolved.
        assert!(should_dispatch_live_combat(None, 0, false, false, true));
        // Historical replay lines never dispatch live overlay simulations.
        assert!(!should_dispatch_live_combat(None, 1, true, true, true));
    }

    #[test]
    fn game_over_phase_maps_to_overlay_game_over_and_clears_odds() {
        let mut snap: Snapshot = serde_json::from_value(serde_json::json!({
            "match_number": 3,
            "mode": "GT_BATTLEGROUNDS",
            "phase": "game_over",
            "round": 11,
            "local_seat": 1,
            "local_hero": "TB_BaconShop_HERO_18",
            "observed_placement": 2,
            "next_opponent_seat": null,
            "reported_timeout_seconds": null,
            "friendly": [],
            "lobby_heroes": [],
            "fights": [],
            "triples": [],
            "upgrades": [],
            "actions": [],
            "scaling": {}
        }))
        .unwrap();
        let cleared = CombatOdds::default();
        let ov = snapshot_to_overlay_state(&snap, &[], cleared);
        assert_eq!(ov.phase, crate::hdt_overlay::pool::OverlayPhase::GameOver);
        assert_eq!(ov.odds.bar_phase, CombatBarPhase::Waiting);
        assert!(!ov.odds.calculating);
        assert_eq!(ov.odds.win_pct, 0.0);

        snap.phase = Phase::Lobby;
        let lobby_ov = snapshot_to_overlay_state(&snap, &[], cleared);
        assert_eq!(
            lobby_ov.phase,
            crate::hdt_overlay::pool::OverlayPhase::GameOver
        );
    }

    #[test]
    fn stale_generation_manual_sim_is_canceled() {
        let mut db_path = std::env::temp_dir();
        db_path.push(format!(
            "cinder_workers_stale_gen_{}.sqlite3",
            std::process::id()
        ));
        let shared = Arc::new(SharedRuntime::new(
            &CinderConfig::default(),
            db_path.clone(),
            Arc::new(Vec::new()),
        ));
        shared.sim_gen.store(2, Ordering::Release);

        let (job_tx, job_rx) = std::sync::mpsc::channel();
        let (out_tx, out_rx) = std::sync::mpsc::channel();
        spawn_sim_worker(
            egui::Context::default(),
            Arc::clone(&shared),
            job_rx,
            out_tx,
        );

        let scenario: bg_sim_core::Scenario = serde_json::from_value(serde_json::json!({
            "friendly": {
                "tavern_tier": 1,
                "hero_health": 30,
                "minions": [{ "attack": 4, "health": 4, "tier": 1 }]
            },
            "opponent": {
                "tavern_tier": 1,
                "hero_health": 30,
                "minions": [{ "attack": 2, "health": 2, "tier": 1 }]
            },
            "damage_cap": null
        }))
        .unwrap();

        job_tx
            .send(SimJob::ManualSim {
                generation: 1,
                request_id: 10,
                scenario: scenario.clone(),
                start_mode: StartMode::PreCombat,
                iterations: 200,
                seed: 7,
                is_preview: true,
                partial_effects: 0,
                partial_details: Vec::new(),
                friendly_names: Vec::new(),
                opponent_names: Vec::new(),
            })
            .unwrap();
        job_tx
            .send(SimJob::ManualSim {
                generation: 2,
                request_id: 20,
                scenario,
                start_mode: StartMode::PreCombat,
                iterations: 200,
                seed: 7,
                is_preview: false,
                partial_effects: 0,
                partial_details: Vec::new(),
                friendly_names: Vec::new(),
                opponent_names: Vec::new(),
            })
            .unwrap();

        let output = out_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("matching generation simulation result");
        match output {
            SimOutput::ManualResult {
                generation,
                request_id,
                summary,
                ..
            } => {
                assert_eq!(generation, 2);
                assert_eq!(request_id, 20);
                assert!(!summary.is_preview);
                assert_eq!(summary.seed, 7);
                assert!(summary.completed > 0);
            }
            _ => panic!("expected ManualResult for generation 2"),
        }
        assert!(out_rx.try_recv().is_err(), "stale gen=1 must be skipped");

        shared.shutdown.store(true, Ordering::Release);
        drop(job_tx);
        let _ = fs::remove_file(&db_path);
    }

    fn test_snapshot_with_fights(
        match_number: u32,
        phase: Phase,
        round: u32,
        recruit_timer: Option<bg_state_engine::RecruitTimer>,
        fights: Vec<Combat>,
    ) -> Snapshot {
        let mut snap: Snapshot = serde_json::from_value(serde_json::json!({
            "match_number": match_number,
            "mode": "GT_BATTLEGROUNDS",
            "phase": "combat",
            "round": round,
            "local_seat": 1,
            "local_hero": "TB_BaconShop_HERO_41",
            "observed_placement": null,
            "next_opponent_seat": null,
            "reported_timeout_seconds": null,
            "friendly": [],
            "lobby_heroes": [],
            "fights": [],
            "triples": [],
            "upgrades": [],
            "actions": [],
            "scaling": {}
        }))
        .unwrap();
        snap.phase = phase;
        snap.recruit_timer = recruit_timer;
        snap.fights = fights;
        snap
    }

    fn test_minion(
        entity_id: u32,
        position: u8,
        attack: i32,
        health: i32,
        kws: &[&str],
    ) -> bg_state_engine::Minion {
        bg_state_engine::Minion {
            entity_id,
            card_id: Some("BG_TEST_MINION".to_owned()),
            position,
            attack: Some(attack),
            health: Some(health),
            keywords: kws.iter().map(|&k| k.to_owned()).collect(),
            golden: Some(false),
            tavern_tier: Some(1),
            enchantments: Vec::new(),
        }
    }

    fn test_combat(
        round: u32,
        friendly: Vec<bg_state_engine::Minion>,
        opposing: Vec<bg_state_engine::Minion>,
        lookahead_revision: u32,
    ) -> Combat {
        Combat {
            round,
            clock: format!("05:3{round}:00.0000000"),
            expected_opponent_seat: Some(2),
            observed_opponent_seat: Some(2),
            observed_opponent_hero: Some("TB_BaconShop_HERO_01".to_owned()),
            observed_ghost: Some(false),
            friendly,
            opposing,
            setup: Default::default(),
            observed_damage: None,
            snapshot: None,
            start: None,
            combat_resolved: true,
            lookahead_revision,
            estimated_combat_secs: None,
        }
    }

    #[test]
    fn fast_early_round_live_combat_never_reverts_to_round_one_odds() {
        let mut db_path = std::env::temp_dir();
        db_path.push(format!(
            "cinder_workers_fast_early_rounds_{}.sqlite3",
            std::process::id()
        ));
        let _ = fs::remove_file(&db_path);
        let shared = Arc::new(SharedRuntime::new(
            &CinderConfig::default(),
            db_path.clone(),
            Arc::new(Vec::new()),
        ));
        shared.live.write().unwrap().hs_running = true;

        let (sim_tx, sim_rx) = std::sync::mpsc::channel();
        let (out_tx, _out_rx) = std::sync::mpsc::channel();
        let (audit_tx, _audit_rx) = std::sync::mpsc::channel();
        spawn_sim_worker(
            egui::Context::default(),
            Arc::clone(&shared),
            sim_rx,
            out_tx,
        );

        let ctx = egui::Context::default();
        let overlay_vp = overlay_viewport_id();
        let mut store = None;
        let mut seen_combats = HashMap::new();
        let mut saved_rounds = 0_usize;
        let mut saved_game_over = false;
        let mut active_db_match_id = None;

        let f1 = test_combat(
            1,
            vec![test_minion(10, 1, 4, 3, &[])],
            vec![test_minion(20, 1, 4, 3, &[])],
            0,
        );
        let f2 = test_combat(
            2,
            vec![test_minion(10, 1, 4, 3, &[])],
            vec![
                test_minion(21, 1, 6, 6, &["DIVINE_SHIELD"]),
                test_minion(22, 2, 3, 3, &[]),
            ],
            0,
        );
        let f3 = test_combat(
            3,
            Vec::new(),
            vec![
                test_minion(23, 1, 2, 2, &[]),
                test_minion(24, 2, 2, 2, &[]),
                test_minion(25, 3, 2, 2, &[]),
            ],
            0,
        );

        let wait_until_settled = || {
            let start = Instant::now();
            loop {
                {
                    let live = shared.live.read().unwrap();
                    if !live.overlay_state.odds.calculating {
                        return live.overlay_state.odds;
                    }
                }
                assert!(
                    start.elapsed() < Duration::from_secs(5),
                    "timed out waiting for live combat sim"
                );
                thread::sleep(Duration::from_millis(5));
            }
        };

        // Round 1: 4/3 vs 4/3 -> 100% tie.
        let s1 = test_snapshot_with_fights(1, Phase::Combat, 1, None, vec![f1.clone()]);
        sync_snapshot_to_state(
            &ctx,
            overlay_vp,
            &shared,
            &sim_tx,
            &audit_tx,
            &mut store,
            None,
            &s1,
            false,
            true,
            true,
            &mut seen_combats,
            &mut saved_rounds,
            &mut saved_game_over,
            &mut active_db_match_id,
        );
        let odds1 = wait_until_settled();
        assert!((odds1.tie_pct - 100.0).abs() < 0.01);
        assert_eq!(odds1.loss_pct, 0.0);

        // Round 2: fast 1v2 deterministic loss (previously raced back to R1 100% tie).
        let s2 = test_snapshot_with_fights(1, Phase::Combat, 2, None, vec![f1.clone(), f2.clone()]);
        sync_snapshot_to_state(
            &ctx,
            overlay_vp,
            &shared,
            &sim_tx,
            &audit_tx,
            &mut store,
            None,
            &s2,
            false,
            true,
            true,
            &mut seen_combats,
            &mut saved_rounds,
            &mut saved_game_over,
            &mut active_db_match_id,
        );
        let odds2 = wait_until_settled();
        assert!(
            (odds2.loss_pct - 100.0).abs() < 0.01,
            "expected R2 100% loss, got {odds2:?}"
        );
        assert_eq!(odds2.tie_pct, 0.0);

        // Round 3: empty friendly board -> 100% loss.
        let s3 = test_snapshot_with_fights(
            1,
            Phase::Combat,
            3,
            None,
            vec![f1.clone(), f2.clone(), f3.clone()],
        );
        sync_snapshot_to_state(
            &ctx,
            overlay_vp,
            &shared,
            &sim_tx,
            &audit_tx,
            &mut store,
            None,
            &s3,
            false,
            true,
            true,
            &mut seen_combats,
            &mut saved_rounds,
            &mut saved_game_over,
            &mut active_db_match_id,
        );
        let odds3 = wait_until_settled();
        assert!(
            (odds3.loss_pct - 100.0).abs() < 0.01,
            "expected R3 100% loss, got {odds3:?}"
        );
        assert_eq!(odds3.tie_pct, 0.0);

        // Recruit transition after R3 keeps R3 odds and switches bar_phase to PreviousCombat.
        let s3_recruit = test_snapshot_with_fights(
            1,
            Phase::Recruit,
            4,
            Some(bg_state_engine::RecruitTimer {
                started_ms: 1000,
                seconds: 60,
            }),
            vec![f1.clone(), f2.clone(), f3.clone()],
        );
        sync_snapshot_to_state(
            &ctx,
            overlay_vp,
            &shared,
            &sim_tx,
            &audit_tx,
            &mut store,
            None,
            &s3_recruit,
            false,
            true,
            true,
            &mut seen_combats,
            &mut saved_rounds,
            &mut saved_game_over,
            &mut active_db_match_id,
        );
        let live = shared.live.read().unwrap();
        assert_eq!(
            live.overlay_state.odds.bar_phase,
            CombatBarPhase::PreviousCombat
        );
        assert!((live.overlay_state.odds.loss_pct - 100.0).abs() < 0.01);
        assert_eq!(live.overlay_state.odds.tie_pct, 0.0);
        assert!(!live.overlay_state.odds.calculating);
        let rec = live
            .active_match_record
            .as_ref()
            .expect("active_match_record");
        assert_eq!(rec.rounds.len(), 3);
        assert_eq!(rec.rounds[0].predicted_tie_pct, Some(100.0));
        assert_eq!(rec.rounds[1].predicted_loss_pct, Some(100.0));
        assert_eq!(rec.rounds[2].predicted_loss_pct, Some(100.0));

        // Visual combat animation lag: GameState jumped to Recruit + timer while PowerTaskList is still in Combat -> keep CurrentCombat.
        let mut lagging_recruit = test_snapshot_with_fights(
            1,
            Phase::Recruit,
            4,
            Some(bg_state_engine::RecruitTimer {
                started_ms: 1000,
                seconds: 60,
            }),
            vec![f1, f2, f3],
        );
        lagging_recruit.visual_phase = Some(Phase::Combat);
        drop(live);
        sync_snapshot_to_state(
            &ctx,
            overlay_vp,
            &shared,
            &sim_tx,
            &audit_tx,
            &mut store,
            None,
            &lagging_recruit,
            false,
            true,
            true,
            &mut seen_combats,
            &mut saved_rounds,
            &mut saved_game_over,
            &mut active_db_match_id,
        );
        {
            let live = shared.live.read().unwrap();
            assert_eq!(
                live.overlay_state.odds.bar_phase,
                CombatBarPhase::CurrentCombat
            );
            assert_eq!(live.overlay_state.phase, OverlayPhase::Combat);
        }

        // Once PowerTaskList catches up to Recruit, switch to PreviousCombat + Recruit overlay.
        lagging_recruit.visual_phase = Some(Phase::Recruit);
        sync_snapshot_to_state(
            &ctx,
            overlay_vp,
            &shared,
            &sim_tx,
            &audit_tx,
            &mut store,
            None,
            &lagging_recruit,
            false,
            true,
            true,
            &mut seen_combats,
            &mut saved_rounds,
            &mut saved_game_over,
            &mut active_db_match_id,
        );
        {
            let live = shared.live.read().unwrap();
            assert_eq!(
                live.overlay_state.odds.bar_phase,
                CombatBarPhase::PreviousCombat
            );
            assert_eq!(live.overlay_state.phase, OverlayPhase::Recruit);
        }

        shared.shutdown.store(true, Ordering::Release);
        drop(sim_tx);
        let _ = fs::remove_file(&db_path);
    }

    #[test]
    fn new_round_clears_stale_odds_and_rejects_stale_live_combat_generation() {
        let mut db_path = std::env::temp_dir();
        db_path.push(format!(
            "cinder_workers_live_gen_{}.sqlite3",
            std::process::id()
        ));
        let _ = fs::remove_file(&db_path);
        let shared = Arc::new(SharedRuntime::new(
            &CinderConfig::default(),
            db_path.clone(),
            Arc::new(Vec::new()),
        ));

        let f1 = test_combat(
            1,
            vec![test_minion(10, 1, 4, 3, &[])],
            vec![test_minion(20, 1, 4, 3, &[])],
            0,
        );
        let f1_rev1 = test_combat(
            1,
            vec![test_minion(10, 1, 4, 3, &[])],
            vec![test_minion(20, 1, 4, 3, &[])],
            1,
        );
        let f2 = test_combat(
            2,
            vec![test_minion(10, 1, 4, 3, &[])],
            vec![
                test_minion(21, 1, 6, 6, &["DIVINE_SHIELD"]),
                test_minion(22, 2, 3, 3, &[]),
            ],
            0,
        );

        let ctx = egui::Context::default();
        let overlay_vp = overlay_viewport_id();
        let mut store = None;
        let mut seen_combats = HashMap::new();
        seen_combats.insert((1, 1, f1.clock.clone()), (0, true));
        let mut saved_rounds = 0_usize;
        let mut saved_game_over = false;
        let mut active_db_match_id = None;

        {
            let mut live = shared.live.write().unwrap();
            live.snapshot = Some(test_snapshot_with_fights(
                1,
                Phase::Combat,
                1,
                None,
                vec![f1.clone()],
            ));
            live.live_odds_round = Some((1, 1));
            live.live_odds_gen = 1;
            Arc::make_mut(&mut live.overlay_state).odds = CombatOdds {
                tie_pct: 100.0,
                bar_phase: CombatBarPhase::CurrentCombat,
                calculating: false,
                ..CombatOdds::default()
            };
        }

        // Unconsumed channel lets us inspect the exact synchronous state transition.
        let (dummy_sim_tx, dummy_sim_rx) = std::sync::mpsc::channel();
        let (audit_tx, _audit_rx) = std::sync::mpsc::channel();

        // Same-round lookahead revision bump keeps prior R1 percentages while re-simulating.
        let s1_rev1 = test_snapshot_with_fights(1, Phase::Combat, 1, None, vec![f1_rev1]);
        sync_snapshot_to_state(
            &ctx,
            overlay_vp,
            &shared,
            &dummy_sim_tx,
            &audit_tx,
            &mut store,
            None,
            &s1_rev1,
            false,
            true,
            true,
            &mut seen_combats,
            &mut saved_rounds,
            &mut saved_game_over,
            &mut active_db_match_id,
        );
        {
            let live = shared.live.read().unwrap();
            assert!(live.overlay_state.odds.calculating);
            assert_eq!(live.overlay_state.odds.tie_pct, 100.0);
            assert_eq!(live.live_odds_gen, 2);
        }

        // Advancing to Round 2 clears R1's 100% tie to 0.0 so HUD renders dashes while simulating.
        let s2 = test_snapshot_with_fights(1, Phase::Combat, 2, None, vec![f1.clone(), f2.clone()]);
        sync_snapshot_to_state(
            &ctx,
            overlay_vp,
            &shared,
            &dummy_sim_tx,
            &audit_tx,
            &mut store,
            None,
            &s2,
            false,
            true,
            true,
            &mut seen_combats,
            &mut saved_rounds,
            &mut saved_game_over,
            &mut active_db_match_id,
        );
        let gen2 = {
            let live = shared.live.read().unwrap();
            assert!(live.overlay_state.odds.calculating);
            assert_eq!(live.overlay_state.odds.win_pct, 0.0);
            assert_eq!(live.overlay_state.odds.tie_pct, 0.0);
            assert_eq!(live.overlay_state.odds.loss_pct, 0.0);
            assert_eq!(live.live_odds_round, Some((1, 2)));
            assert_eq!(live.live_odds_gen, 3);
            live.live_odds_gen
        };
        drop(dummy_sim_rx);

        // Now verify spawn_sim_worker ignores stale generation=1 but applies current generation=3.
        let (sim_tx, sim_rx) = std::sync::mpsc::channel();
        let (out_tx, out_rx) = std::sync::mpsc::channel();
        spawn_sim_worker(
            egui::Context::default(),
            Arc::clone(&shared),
            sim_rx,
            out_tx,
        );

        let barrier_scenario: bg_sim_core::Scenario = serde_json::from_value(serde_json::json!({
            "friendly": { "tavern_tier": 1, "hero_health": 30, "minions": [{ "attack": 2, "health": 2, "tier": 1 }] },
            "opponent": { "tavern_tier": 1, "hero_health": 30, "minions": [{ "attack": 2, "health": 2, "tier": 1 }] },
            "damage_cap": null
        }))
        .unwrap();

        sim_tx
            .send(SimJob::LiveCombat {
                generation: 1,
                match_number: 1,
                round: 1,
                clock: f1.clock.clone(),
                combat: f1,
                teammate: None,
                is_current: true,
                db_match_id: None,
            })
            .unwrap();
        shared.sim_gen.store(1, Ordering::Release);
        sim_tx
            .send(SimJob::ManualSim {
                generation: 1,
                request_id: 9001,
                scenario: barrier_scenario.clone(),
                start_mode: StartMode::PreCombat,
                iterations: 10,
                seed: 1,
                is_preview: true,
                partial_effects: 0,
                partial_details: Vec::new(),
                friendly_names: Vec::new(),
                opponent_names: Vec::new(),
            })
            .unwrap();
        let _ = out_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("barrier 1");

        {
            let live = shared.live.read().unwrap();
            assert_eq!(
                live.overlay_state.odds.tie_pct, 0.0,
                "stale gen=1 must not overwrite gen=3"
            );
            assert!(live.overlay_state.odds.calculating);
        }

        sim_tx
            .send(SimJob::LiveCombat {
                generation: gen2,
                match_number: 1,
                round: 2,
                clock: f2.clock.clone(),
                combat: f2,
                teammate: None,
                is_current: true,
                db_match_id: None,
            })
            .unwrap();
        sim_tx
            .send(SimJob::ManualSim {
                generation: 1,
                request_id: 9002,
                scenario: barrier_scenario,
                start_mode: StartMode::PreCombat,
                iterations: 10,
                seed: 1,
                is_preview: true,
                partial_effects: 0,
                partial_details: Vec::new(),
                friendly_names: Vec::new(),
                opponent_names: Vec::new(),
            })
            .unwrap();
        let _ = out_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("barrier 2");

        {
            let live = shared.live.read().unwrap();
            assert!(!live.overlay_state.odds.calculating);
            assert!((live.overlay_state.odds.loss_pct - 100.0).abs() < 0.01);
            assert_eq!(live.overlay_state.odds.tie_pct, 0.0);
        }

        shared.shutdown.store(true, Ordering::Release);
        drop(sim_tx);
        let _ = fs::remove_file(&db_path);
    }

    #[test]
    fn live_game_over_keeps_combat_overlay_simulates_final_fight_and_preserves_leaderboard() {
        use crate::hdt_overlay::leaderboard::hovered_opponent;

        let mut db_path = std::env::temp_dir();
        db_path.push(format!(
            "cinder_workers_anti_spoiler_live_{}.sqlite3",
            std::process::id()
        ));
        let _ = fs::remove_file(&db_path);
        let shared = Arc::new(SharedRuntime::new(
            &CinderConfig::default(),
            db_path.clone(),
            Arc::new(Vec::new()),
        ));
        shared.live.write().unwrap().hs_running = true;

        let (sim_tx, sim_rx) = std::sync::mpsc::channel();
        let (out_tx, _out_rx) = std::sync::mpsc::channel();
        let (audit_tx, _audit_rx) = std::sync::mpsc::channel();
        spawn_sim_worker(
            egui::Context::default(),
            Arc::clone(&shared),
            sim_rx,
            out_tx,
        );

        let ctx = egui::Context::default();
        let overlay_vp = overlay_viewport_id();
        let mut store = None;
        let mut seen_combats = HashMap::new();
        let mut saved_rounds = 0_usize;
        let mut saved_game_over = false;
        let mut active_db_match_id = None;

        let mk_hero = |entity_id: u32, card_id: &str, place: u8, hp: i32| bg_state_engine::Hero {
            entity_id,
            seat: None,
            card_id: Some(card_id.to_owned()),
            tavern_tier: Some(4),
            leaderboard_place: place,
            visual_leaderboard_place: None,
            triples: Some(0),
            health: Some(hp),
            last_seen_round: Some(7),
        };
        let pre_heroes = vec![
            mk_hero(101, "TB_BaconShop_HERO_01", 1, 32),
            mk_hero(102, "TB_BaconShop_HERO_02", 2, 24),
            mk_hero(103, "TB_BaconShop_HERO_41", 3, 15),
            mk_hero(104, "TB_BaconShop_HERO_08", 4, 14),
        ];
        let post_heroes = vec![
            mk_hero(101, "TB_BaconShop_HERO_01", 1, 32),
            mk_hero(102, "TB_BaconShop_HERO_02", 2, 24),
            mk_hero(104, "TB_BaconShop_HERO_08", 3, 14),
            mk_hero(103, "TB_BaconShop_HERO_41", 6, 0),
        ];

        let f_prev = test_combat(
            7,
            vec![test_minion(10, 1, 5, 5, &[])],
            vec![test_minion(20, 1, 3, 3, &[])],
            0,
        );
        let f_lethal = test_combat(
            8,
            vec![test_minion(11, 1, 1, 1, &[])],
            vec![
                test_minion(21, 1, 20, 20, &["DIVINE_SHIELD"]),
                test_minion(22, 2, 20, 20, &[]),
            ],
            0,
        );

        let mut s_pre = test_snapshot_with_fights(5, Phase::Recruit, 8, None, vec![f_prev.clone()]);
        s_pre.lobby_heroes = pre_heroes;
        sync_snapshot_to_state(
            &ctx,
            overlay_vp,
            &shared,
            &sim_tx,
            &audit_tx,
            &mut store,
            None,
            &s_pre,
            false,
            true,
            true,
            &mut seen_combats,
            &mut saved_rounds,
            &mut saved_game_over,
            &mut active_db_match_id,
        );

        let mut s_game_over =
            test_snapshot_with_fights(5, Phase::GameOver, 8, None, vec![f_prev, f_lethal]);
        s_game_over.lobby_heroes = post_heroes;
        s_game_over.observed_placement = Some(6);
        sync_snapshot_to_state(
            &ctx,
            overlay_vp,
            &shared,
            &sim_tx,
            &audit_tx,
            &mut store,
            None,
            &s_game_over,
            false,
            true,
            true,
            &mut seen_combats,
            &mut saved_rounds,
            &mut saved_game_over,
            &mut active_db_match_id,
        );

        // Wait for spawn_sim_worker to complete the final fight simulation.
        let start = Instant::now();
        loop {
            {
                let live = shared.live.read().unwrap();
                if !live.overlay_state.odds.calculating {
                    break;
                }
            }
            assert!(
                start.elapsed() < Duration::from_secs(5),
                "timed out waiting for masked GameOver final combat sim"
            );
            thread::sleep(Duration::from_millis(5));
        }

        let live = shared.live.read().unwrap();
        assert_eq!(live.overlay_state.phase, OverlayPhase::Combat);
        assert_eq!(
            live.overlay_state.odds.bar_phase,
            CombatBarPhase::CurrentCombat
        );
        assert!(
            (live.overlay_state.odds.loss_pct - 100.0).abs() < 0.01,
            "expected final lethal fight odds to land cleanly, got {:?}",
            live.overlay_state.odds
        );

        // Leaderboard preserves pre-combat order & HP (local hero still #3, 15 HP) and hover stays enabled.
        let local = live
            .overlay_state
            .leaderboard
            .iter()
            .find(|h| h.is_local)
            .expect("local hero in leaderboard");
        assert_eq!(local.place, 3);
        assert_eq!(local.hp, 15);

        let game_rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0));
        let slot0 = crate::hdt_overlay::leaderboard::leaderboard_slot_rects(game_rect)[0];
        let hovered = hovered_opponent(&ctx, game_rect, &live.overlay_state, Some(slot0.center()));
        assert!(
            hovered.is_some(),
            "hovering leaderboard opponents must keep working during lethal fight"
        );
        assert_eq!(hovered.unwrap().hero_id, "TB_BaconShop_HERO_01");

        drop(live);

        // Once PowerTaskList finishes final combat animations (visual_phase == GameOver), unmask and clear odds.
        s_game_over.visual_phase = Some(Phase::GameOver);
        sync_snapshot_to_state(
            &ctx,
            overlay_vp,
            &shared,
            &sim_tx,
            &audit_tx,
            &mut store,
            None,
            &s_game_over,
            false,
            true,
            true,
            &mut seen_combats,
            &mut saved_rounds,
            &mut saved_game_over,
            &mut active_db_match_id,
        );
        let cleared = shared.live.read().unwrap();
        assert_eq!(cleared.overlay_state.phase, OverlayPhase::GameOver);
        assert_eq!(
            cleared.overlay_state.odds.bar_phase,
            CombatBarPhase::Waiting
        );
        drop(cleared);

        shared.shutdown.store(true, Ordering::Release);
        drop(sim_tx);
        let _ = fs::remove_file(&db_path);
    }

    #[test]
    fn historical_game_over_hides_overlay_and_clears_odds() {
        use crate::hdt_overlay::leaderboard::hovered_opponent;

        let mut db_path = std::env::temp_dir();
        db_path.push(format!(
            "cinder_workers_hist_game_over_{}.sqlite3",
            std::process::id()
        ));
        let _ = fs::remove_file(&db_path);
        let shared = Arc::new(SharedRuntime::new(
            &CinderConfig::default(),
            db_path.clone(),
            Arc::new(Vec::new()),
        ));

        let ctx = egui::Context::default();
        let overlay_vp = overlay_viewport_id();
        let (dummy_sim_tx, dummy_sim_rx) = std::sync::mpsc::channel();
        let (audit_tx, _audit_rx) = std::sync::mpsc::channel();
        let mut store = None;
        let mut seen_combats = HashMap::new();
        let mut saved_rounds = 0_usize;
        let mut saved_game_over = false;
        let mut active_db_match_id = None;

        let f_lethal = test_combat(
            8,
            vec![test_minion(11, 1, 1, 1, &[])],
            vec![test_minion(21, 1, 20, 20, &[])],
            0,
        );
        let mut s_game_over =
            test_snapshot_with_fights(9, Phase::GameOver, 8, None, vec![f_lethal]);
        s_game_over.lobby_heroes = vec![bg_state_engine::Hero {
            entity_id: 101,
            seat: Some(1),
            card_id: Some("TB_BaconShop_HERO_01".to_owned()),
            tavern_tier: Some(4),
            leaderboard_place: 1,
            visual_leaderboard_place: None,
            triples: Some(0),
            health: Some(32),
            last_seen_round: Some(8),
        }];

        sync_snapshot_to_state(
            &ctx,
            overlay_vp,
            &shared,
            &dummy_sim_tx,
            &audit_tx,
            &mut store,
            None,
            &s_game_over,
            false,
            false,
            true,
            &mut seen_combats,
            &mut saved_rounds,
            &mut saved_game_over,
            &mut active_db_match_id,
        );

        let live = shared.live.read().unwrap();
        assert_eq!(live.overlay_state.phase, OverlayPhase::GameOver);
        assert_eq!(live.overlay_state.odds.bar_phase, CombatBarPhase::Waiting);
        assert!(!live.overlay_state.odds.calculating);
        assert!(dummy_sim_rx.try_recv().is_err());

        let game_rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0));
        let slot0 = crate::hdt_overlay::leaderboard::leaderboard_slot_rects(game_rect)[0];
        assert!(
            hovered_opponent(&ctx, game_rect, &live.overlay_state, Some(slot0.center())).is_none()
        );

        drop(live);
        let _ = fs::remove_file(&db_path);
    }

    #[test]
    fn order_optimization_is_permutation_invariant_and_idempotent() {
        use bg_sim_core::{Minion as SimCoreMinion, Scenario, Warband};

        let m_opener = SimCoreMinion {
            attack: 1,
            health: 2,
            tier: 1,
            keywords: Vec::new(),
            ..Default::default()
        };
        let m_poison = SimCoreMinion {
            attack: 1,
            health: 2,
            tier: 4,
            keywords: vec![Keyword::Venomous],
            ..Default::default()
        };
        let m_cleave = SimCoreMinion {
            attack: 16,
            health: 12,
            tier: 4,
            keywords: vec![Keyword::Cleave],
            ..Default::default()
        };
        let m_finisher = SimCoreMinion {
            attack: 10,
            health: 10,
            tier: 3,
            keywords: vec![Keyword::Taunt],
            ..Default::default()
        };

        let opponent = Warband {
            tavern_tier: 5,
            hero_health: 20,
            minions: vec![
                SimCoreMinion {
                    attack: 10,
                    health: 10,
                    tier: 3,
                    keywords: vec![Keyword::Taunt, Keyword::DivineShield],
                    ..Default::default()
                },
                SimCoreMinion {
                    attack: 15,
                    health: 15,
                    tier: 5,
                    ..Default::default()
                },
                SimCoreMinion {
                    attack: 15,
                    health: 15,
                    tier: 5,
                    ..Default::default()
                },
                SimCoreMinion {
                    attack: 15,
                    health: 15,
                    tier: 5,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };

        let minions_a = vec![
            m_finisher.clone(),
            m_poison.clone(),
            m_cleave.clone(),
            m_opener.clone(),
        ];
        let mut minions_b = minions_a.clone();
        minions_b.reverse();

        let scen_a = Scenario {
            friendly: Warband {
                tavern_tier: 5,
                hero_health: 30,
                minions: minions_a.clone(),
                ..Default::default()
            },
            opponent: opponent.clone(),
            damage_cap: Some(15),
        };
        let scen_b = Scenario {
            friendly: Warband {
                tavern_tier: 5,
                hero_health: 30,
                minions: minions_b.clone(),
                ..Default::default()
            },
            opponent: opponent.clone(),
            damage_cap: Some(15),
        };

        let out_a = run_order_optimization(&scen_a, StartMode::PreCombat, 1).expect("opt a");
        let out_b = run_order_optimization(&scen_b, StartMode::PreCombat, 999).expect("opt b");

        let seq_a: Vec<String> = out_a
            .best_order
            .iter()
            .map(|&i| format!("{:?}", minions_a[i]))
            .collect();
        let seq_b: Vec<String> = out_b
            .best_order
            .iter()
            .map(|&i| format!("{:?}", minions_b[i]))
            .collect();
        assert_eq!(
            seq_a, seq_b,
            "optimal minion ordering should be invariant to starting order and caller seed"
        );
        assert!(
            out_a.delta_win_pct > 1.0 || out_b.delta_win_pct > 1.0,
            "expected at least one suboptimal starting order to measurably improve (deltas: a={}, b={})",
            out_a.delta_win_pct,
            out_b.delta_win_pct
        );

        let optimal_minions: Vec<SimCoreMinion> = out_a
            .best_order
            .iter()
            .map(|&i| minions_a[i].clone())
            .collect();
        let scen_opt = Scenario {
            friendly: Warband {
                tavern_tier: 5,
                hero_health: 30,
                minions: optimal_minions,
                ..Default::default()
            },
            opponent,
            damage_cap: Some(15),
        };
        let out_repeat =
            run_order_optimization(&scen_opt, StartMode::PreCombat, 4242).expect("opt repeat");
        assert_eq!(out_repeat.best_order, vec![0, 1, 2, 3]);
        assert_eq!(out_repeat.delta_win_pct, 0.0);
        assert_eq!(out_repeat.delta_avg_dmg_taken, 0.0);
    }

    #[test]
    fn directional_damage_range_computes_conditional_p10_p90() {
        use bg_sim_core::{CoinflipStats, DamageBin, DamageSummary};

        let sim = Simulation {
            completed: 250,
            indeterminate: 0,
            wins: 100,
            ties: 50,
            losses: 100,
            lethal: 0,
            death: 0,
            exact: false,
            budget_reached: false,
            converged: false,
            win_margin_95_percentage_points: None,
            elapsed_ms: 0.0,
            worst_loss_trial: None,
            worst_loss_damage: None,
            best_win_trial: None,
            best_win_damage: None,
            first_attacker: CoinflipStats::default(),
            second_attacker: CoinflipStats::default(),
            friendly_deity_awakened: 0,
            opponent_deity_awakened: 0,
            damage: DamageSummary {
                mean: None,
                minimum: Some(-15),
                maximum: Some(18),
                p10: None,
                p90: None,
                distribution: vec![
                    DamageBin {
                        damage: -15,
                        trials: 70,
                    },
                    DamageBin {
                        damage: -10,
                        trials: 20,
                    },
                    DamageBin {
                        damage: -6,
                        trials: 10,
                    },
                    DamageBin {
                        damage: 0,
                        trials: 50,
                    },
                    DamageBin {
                        damage: 8,
                        trials: 10,
                    },
                    DamageBin {
                        damage: 12,
                        trials: 60,
                    },
                    DamageBin {
                        damage: 18,
                        trials: 30,
                    },
                ],
            },
        };
        let (dealt, taken) = directional_damage_range(&sim);
        assert_eq!(dealt, (8, 18));
        assert_eq!(taken, (6, 15));
    }

    #[test]
    fn paired_slot_deltas_always_zero_on_source_slot_and_eliminate_seed_bias() {
        let mk_eval = |wins: u32, dmg_sum: u64, completed: u32| PermEval {
            completed,
            wins,
            ties: 0,
            losses: completed.saturating_sub(wins),
            death: 0,
            damage_taken_sum: dmg_sum,
            exact: false,
        };
        // Even if the batch under a given seed sits higher than an external baseline,
        // paired subtraction against evals[src_idx] ensures staying put is exact 0.0
        // for both win% and avg damage taken.
        let evals = [
            mk_eval(467, 6_000, 1_000), // 46.7% / 6.0 HP -> -5.3% / +2.0 HP
            mk_eval(520, 4_000, 1_000), // 52.0% / 4.0 HP -> 0.0% / 0.0 HP (src_idx)
            mk_eval(513, 3_200, 1_000), // 51.3% / 3.2 HP -> -0.7% / -0.8 HP
            mk_eval(503, 4_500, 1_000), // 50.3% / 4.5 HP -> -1.7% / +0.5 HP
            mk_eval(482, 5_100, 1_000), // 48.2% / 5.1 HP -> -3.8% / +1.1 HP
        ];
        let deltas = compute_paired_slot_deltas(&evals, 1);
        assert_eq!(deltas.len(), 5);
        assert_eq!(deltas[1].delta_win_pct, 0.0);
        assert_eq!(deltas[1].delta_avg_dmg_taken, 0.0);
        assert!((deltas[0].delta_win_pct - (-5.3)).abs() < 0.01);
        assert!((deltas[0].delta_avg_dmg_taken - 2.0).abs() < 0.01);
        assert!((deltas[2].delta_win_pct - (-0.7)).abs() < 0.01);
        assert!((deltas[2].delta_avg_dmg_taken - (-0.8)).abs() < 0.01);
        assert!((deltas[3].delta_win_pct - (-1.7)).abs() < 0.01);
        assert!((deltas[4].delta_win_pct - (-3.8)).abs() < 0.01);

        // Incomplete baseline yields safe zeros across all slots.
        let empty = [mk_eval(0, 0, 0), mk_eval(10, 500, 100)];
        let zeros = compute_paired_slot_deltas(&empty, 0);
        assert_eq!(zeros.len(), 2);
        assert!(
            zeros
                .iter()
                .all(|d| d.delta_win_pct == 0.0 && d.delta_avg_dmg_taken == 0.0)
        );
    }

    #[test]
    fn audit_objective_prefers_win_pct_then_avg_damage_and_canonical_seed_is_order_invariant() {
        let mk_eval = |wins: u32, dmg_sum: u64, completed: u32| PermEval {
            completed,
            wins,
            ties: 0,
            losses: completed.saturating_sub(wins),
            death: 0,
            damage_taken_sum: dmg_sum,
            exact: false,
        };
        let higher_win = mk_eval(530, 5_000, 1_000);
        let lower_dmg_lower_win = mk_eval(510, 3_000, 1_000);
        assert_eq!(
            compare_audit_eval(&higher_win, &lower_dmg_lower_win),
            std::cmp::Ordering::Less
        );

        let same_win_less_dmg = mk_eval(500, 3_200, 1_000);
        let same_win_more_dmg = mk_eval(500, 4_500, 1_000);
        assert_eq!(
            compare_audit_eval(&same_win_less_dmg, &same_win_more_dmg),
            std::cmp::Ordering::Less
        );

        let scenario = bg_sim_core::Scenario {
            friendly: bg_sim_core::Warband {
                tavern_tier: 3,
                hero_health: 30,
                minions: vec![
                    bg_sim_core::Minion {
                        attack: 4,
                        health: 6,
                        tier: 2,
                        ..Default::default()
                    },
                    bg_sim_core::Minion {
                        attack: 8,
                        health: 4,
                        tier: 3,
                        keywords: vec![Keyword::DivineShield],
                        ..Default::default()
                    },
                ],
                ..Default::default()
            },
            opponent: bg_sim_core::Warband {
                tavern_tier: 3,
                hero_health: 30,
                minions: vec![bg_sim_core::Minion {
                    attack: 5,
                    health: 5,
                    tier: 2,
                    ..Default::default()
                }],
                ..Default::default()
            },
            damage_cap: Some(15),
        };
        let mut swapped = scenario.clone();
        swapped.friendly.minions.swap(0, 1);
        let c1 = canonical_board_and_seed(&scenario, StartMode::PreCombat);
        let c2 = canonical_board_and_seed(&swapped, StartMode::PreCombat);
        assert_eq!(c1.canon_seed, c2.canon_seed);
        assert_eq!(c1.canon_keys, c2.canon_keys);
    }

    #[test]
    fn combat_defers_in_progress_saves_until_recruit_and_debounces_passthrough_exit() {
        assert!(!should_persist_in_progress(3, 2, Phase::Combat));
        assert!(should_persist_in_progress(3, 2, Phase::Recruit));
        assert!(should_persist_in_progress(3, 2, Phase::Lobby));
        assert!(!should_persist_in_progress(2, 2, Phase::Recruit));

        assert_eq!(window_tracker_timer_ms(false, false), 1500);
        assert_eq!(window_tracker_timer_ms(true, false), 1000);
        assert_eq!(window_tracker_timer_ms(true, true), 60);

        let t0 = Instant::now();
        assert_eq!(
            resolve_overlay_passthrough(false, true, true, false, Some(t0), t0),
            (true, None)
        );
        assert_eq!(
            resolve_overlay_passthrough(true, false, true, true, Some(t0), t0),
            (false, None)
        );
        let (pt_early, leave_early) =
            resolve_overlay_passthrough(true, false, false, false, None, t0);
        assert!(!pt_early);
        assert_eq!(leave_early, Some(t0));

        let (pt_before, leave_before) = resolve_overlay_passthrough(
            true,
            false,
            false,
            false,
            leave_early,
            t0 + Duration::from_millis(100),
        );
        assert!(!pt_before);
        assert_eq!(leave_before, Some(t0));

        let (pt_after, leave_after) = resolve_overlay_passthrough(
            true,
            false,
            false,
            false,
            leave_before,
            t0 + Duration::from_millis(150),
        );
        assert!(pt_after);
        assert_eq!(leave_after, None);
    }

    #[test]
    fn live_sim_bench_writes_valid_jsonl_record() {
        let dir = std::env::temp_dir().join(format!("cinder-bench-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join("live_sim_bench.jsonl");

        let combat = Combat {
            round: 9,
            clock: "13:06:58.1234567".to_owned(),
            expected_opponent_seat: Some(2),
            observed_opponent_seat: Some(2),
            observed_opponent_hero: Some("TB_BaconShop_HERO_29".to_owned()),
            observed_ghost: Some(false),
            friendly: Vec::new(),
            opposing: Vec::new(),
            setup: Default::default(),
            observed_damage: None,
            snapshot: None,
            start: None,
            combat_resolved: false,
            lookahead_revision: 0,
            estimated_combat_secs: None,
        };
        let sim = Simulation {
            completed: 9_996,
            indeterminate: 0,
            wins: 7_307,
            ties: 1_849,
            losses: 840,
            lethal: 0,
            death: 0,
            exact: false,
            budget_reached: false,
            converged: true,
            win_margin_95_percentage_points: Some(0.45),
            elapsed_ms: 42.37,
            worst_loss_trial: None,
            worst_loss_damage: None,
            best_win_trial: None,
            best_win_damage: None,
            first_attacker: Default::default(),
            second_attacker: Default::default(),
            friendly_deity_awakened: 0,
            opponent_deity_awakened: 0,
            damage: bg_sim_core::DamageSummary {
                mean: Some(5.2),
                minimum: Some(-4),
                maximum: Some(12),
                p10: Some(0),
                p90: Some(10),
                distribution: Vec::new(),
            },
        };
        let est = observed::Estimate {
            simulation: sim,
            cards_absent_from_catalog: 0,
            minions_with_unmodeled_effects: 0,
            coverage_warnings: Vec::new(),
            unsupported_effects: Vec::new(),
        };
        let row = estimate_to_round_odds_row(9, true, &est);
        let entry = LiveSimBenchEntry::from_estimate(
            1_795_867_619_000,
            "13:06:58.1234567",
            4,
            Some(12),
            9,
            true,
            true,
            &combat,
            &est,
            &row,
        );
        append_live_sim_bench_line(&path, &entry);

        let raw = fs::read_to_string(&path).expect("bench jsonl written");
        let parsed: serde_json::Value = serde_json::from_str(raw.trim()).expect("valid JSON line");
        assert_eq!(parsed["round"], 9);
        assert_eq!(parsed["clock"], "13:06:58.1234567");
        assert_eq!(parsed["iterations"], 9_996);
        assert!((parsed["elapsed_ms"].as_f64().unwrap() - 42.37).abs() < 1e-6);
        assert!(parsed["win_pct"].as_f64().unwrap() > 73.0);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn live_completed_matches_increments_only_once_for_non_historical_live_game_over() {
        let dir = std::env::temp_dir().join(format!(
            "cinder_live_completed_match_count_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp dir");
        let db_path = dir.join("matches.sqlite3");
        let log_path = dir.join("Power.log");
        fs::write(&log_path, "").expect("touch log");

        let shared = Arc::new(SharedRuntime::new(
            &CinderConfig::default(),
            db_path.clone(),
            Arc::new(Vec::new()),
        ));
        let (sim_tx, _sim_rx) = std::sync::mpsc::channel();
        let (audit_tx, _audit_rx) = std::sync::mpsc::channel();
        let ctx = egui::Context::default();
        let overlay_vp = overlay_viewport_id();
        let mut store = Some(Store::open(&db_path).expect("open store"));
        let mut seen_combats = HashMap::new();
        let mut saved_rounds = 0_usize;

        // 1. Historical replay of a finished match must NOT count as an active live game.
        let mut saved_game_over = false;
        let mut active_db_match_id = None;
        let snap1 = test_snapshot_with_fights(1, Phase::GameOver, 10, None, Vec::new());
        sync_snapshot_to_state(
            &ctx,
            overlay_vp,
            &shared,
            &sim_tx,
            &audit_tx,
            &mut store,
            Some(&log_path),
            &snap1,
            true,
            false,
            true,
            &mut seen_combats,
            &mut saved_rounds,
            &mut saved_game_over,
            &mut active_db_match_id,
        );
        assert!(saved_game_over);
        assert_eq!(shared.live_completed_matches.load(Ordering::Acquire), 0);

        // 2. Startup catch-up (historical=false, live_event=false) must NOT count either.
        saved_game_over = false;
        active_db_match_id = None;
        let snap2 = test_snapshot_with_fights(2, Phase::GameOver, 11, None, Vec::new());
        sync_snapshot_to_state(
            &ctx,
            overlay_vp,
            &shared,
            &sim_tx,
            &audit_tx,
            &mut store,
            Some(&log_path),
            &snap2,
            false,
            false,
            true,
            &mut seen_combats,
            &mut saved_rounds,
            &mut saved_game_over,
            &mut active_db_match_id,
        );
        assert!(saved_game_over);
        assert_eq!(shared.live_completed_matches.load(Ordering::Acquire), 0);

        // 3. Live completion (historical=false, live_event=true) increments once; repeat sync does not.
        saved_game_over = false;
        active_db_match_id = None;
        let snap3 = test_snapshot_with_fights(3, Phase::GameOver, 12, None, Vec::new());
        sync_snapshot_to_state(
            &ctx,
            overlay_vp,
            &shared,
            &sim_tx,
            &audit_tx,
            &mut store,
            Some(&log_path),
            &snap3,
            false,
            true,
            true,
            &mut seen_combats,
            &mut saved_rounds,
            &mut saved_game_over,
            &mut active_db_match_id,
        );
        assert_eq!(shared.live_completed_matches.load(Ordering::Acquire), 1);

        sync_snapshot_to_state(
            &ctx,
            overlay_vp,
            &shared,
            &sim_tx,
            &audit_tx,
            &mut store,
            Some(&log_path),
            &snap3,
            false,
            true,
            true,
            &mut seen_combats,
            &mut saved_rounds,
            &mut saved_game_over,
            &mut active_db_match_id,
        );
        assert_eq!(shared.live_completed_matches.load(Ordering::Acquire), 1);

        drop(store);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn tech_scan_filters_out_unobtainable_tiers_for_current_and_next_turn() {
        use bg_sim_core::{Minion as SimCoreMinion, Scenario, Warband};

        let mk_pool_card = |id: &str, name: &str, tier: u8, attack: i32, health: i32| Card {
            dbf_id: 1,
            id: id.to_owned(),
            name: name.to_owned(),
            kind: "MINION".to_owned(),
            tier: Some(tier),
            attack: Some(attack),
            health: Some(health),
            cost: None,
            pool_minion: true,
            pool_spell: false,
            duos_exclusive: false,
            buddy: false,
            hero_dbf_id: None,
            normal_dbf_id: None,
            golden_dbf_id: None,
            races: Vec::new(),
            mechanics: Vec::new(),
        };
        let mut cards = vec![
            mk_pool_card("BG23_318", "Leeroy the Reckless", 5, 6, 2),
            mk_pool_card("BGS_131", "Deadly Spore", 3, 1, 1),
            mk_pool_card("BG25_016", "Sin'dorei Straight Shot", 4, 3, 4),
            mk_pool_card("BG36_620", "Boom-in-a-Box", 4, 5, 10),
        ];
        cards.sort_by(|a, b| a.id.cmp(&b.id));

        let scenario_at_tier = |tier: u8| Scenario {
            friendly: Warband {
                tavern_tier: tier,
                hero_health: 30,
                minions: vec![
                    SimCoreMinion {
                        attack: 2,
                        health: 2,
                        tier: 1,
                        ..Default::default()
                    },
                    SimCoreMinion {
                        attack: 4,
                        health: 4,
                        tier: 1,
                        ..Default::default()
                    },
                ],
                ..Default::default()
            },
            opponent: Warband {
                tavern_tier: 3,
                hero_health: 30,
                minions: vec![SimCoreMinion {
                    attack: 6,
                    health: 20,
                    tier: 3,
                    keywords: vec![Keyword::Taunt],
                    ..Default::default()
                }],
                ..Default::default()
            },
            damage_cap: None,
        };

        let sim_gen = AtomicU64::new(1);

        // Turn 1 (Tavern Tier 1 -> max reachable tier 2): cannot suggest T3-T5 cards or Divine Shield.
        let t1 = run_tech_scan(
            &scenario_at_tier(1),
            StartMode::PreCombat,
            0,
            0.0,
            7,
            &cards,
            &[],
            false,
            &sim_gen,
            1,
        )
        .unwrap();
        assert!(
            t1.iter()
                .all(|s| s.card_id.is_none() && s.add_keyword.as_deref() != Some("DIVINE_SHIELD")),
            "Tier 1 scan must exclude T3+ tech and Divine Shield, got: {t1:?}"
        );

        // Tier 2 -> max reachable tier 3: Deadly Spore (T3) is allowed, T4/T5 still blocked.
        let t2 = run_tech_scan(
            &scenario_at_tier(2),
            StartMode::PreCombat,
            0,
            0.0,
            7,
            &cards,
            &[],
            false,
            &sim_gen,
            1,
        )
        .unwrap();
        assert!(
            t2.iter().any(|s| s.card_id.as_deref() == Some("BGS_131")),
            "Tier 2 scan should include next-turn T3 Deadly Spore, got: {t2:?}"
        );
        assert!(
            t2.iter().all(|s| !matches!(
                s.card_id.as_deref(),
                Some("BG23_318" | "BG25_016" | "BG36_620")
            )),
            "Tier 2 scan must exclude T4/T5 tech, got: {t2:?}"
        );

        // Tier 4 -> max reachable tier 5: Leeroy (T5) is eligible and winning against 6/8.
        let t4 = run_tech_scan(
            &scenario_at_tier(4),
            StartMode::PreCombat,
            0,
            0.0,
            7,
            &cards,
            &[],
            false,
            &sim_gen,
            1,
        )
        .unwrap();
        assert!(
            t4.iter().any(|s| s.card_id.as_deref() == Some("BG23_318")),
            "Tier 4 scan should allow T5 Leeroy on next turn, got: {t4:?}"
        );
    }

    #[test]
    fn indeterminate_trials_are_not_double_subtracted_across_all_conversions() {
        use bg_sim_core::{DamageBin, DamageSummary, Simulation, observed};

        let make_sim = |completed, indeterminate, wins, ties, losses| Simulation {
            completed,
            indeterminate,
            wins,
            ties,
            losses,
            lethal: wins / 6,
            death: 0,
            exact: false,
            budget_reached: false,
            converged: false,
            win_margin_95_percentage_points: None,
            elapsed_ms: 1.0,
            worst_loss_trial: None,
            worst_loss_damage: None,
            best_win_trial: None,
            best_win_damage: None,
            first_attacker: Default::default(),
            second_attacker: Default::default(),
            friendly_deity_awakened: 0,
            opponent_deity_awakened: 0,
            damage: DamageSummary {
                mean: None,
                minimum: None,
                maximum: None,
                p10: None,
                p90: None,
                distribution: vec![
                    DamageBin {
                        damage: 5,
                        trials: wins,
                    },
                    DamageBin {
                        damage: 0,
                        trials: ties,
                    },
                    DamageBin {
                        damage: -5,
                        trials: losses,
                    },
                ],
            },
        };

        let sim = make_sim(90, 10, 54, 18, 18);
        let sum = SimSummary::from_simulation(&sim, 1, false, Vec::new());
        assert!((sum.win_pct - 60.0).abs() < 1e-4);
        assert!((sum.tie_pct - 20.0).abs() < 1e-4);
        assert!((sum.loss_pct - 20.0).abs() < 1e-4);

        let est = observed::Estimate {
            simulation: sim,
            cards_absent_from_catalog: 0,
            minions_with_unmodeled_effects: 0,
            coverage_warnings: Vec::new(),
            unsupported_effects: Vec::new(),
        };
        let ov = estimate_to_overlay_odds(&est, true);
        assert!((ov.win_pct - 60.0).abs() < 1e-4);
        assert!((ov.tie_pct - 20.0).abs() < 1e-4);
        assert!((ov.loss_pct - 20.0).abs() < 1e-4);

        let row = estimate_to_round_odds_row(1, true, &est);
        assert!((row.win_pct - 60.0).abs() < 1e-4);
        assert!((row.tie_pct - 20.0).abs() < 1e-4);
        assert!((row.loss_pct - 20.0).abs() < 1e-4);

        let zero_resolved = observed::Estimate {
            simulation: make_sim(0, 10, 0, 0, 0),
            cards_absent_from_catalog: 0,
            minions_with_unmodeled_effects: 0,
            coverage_warnings: Vec::new(),
            unsupported_effects: Vec::new(),
        };
        let ov0 = estimate_to_overlay_odds(&zero_resolved, true);
        assert_eq!((ov0.win_pct, ov0.tie_pct, ov0.loss_pct), (0.0, 0.0, 0.0));
    }

    #[test]
    fn duos_live_snapshot_is_ignored_without_saving_or_dispatching_odds() {
        let dir = std::env::temp_dir().join(format!(
            "cinder_duos_disable_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("matches.sqlite3");
        let log_path = dir.join("Power.log");
        fs::write(&log_path, "").unwrap();

        let ctx = egui::Context::default();
        let shared = Arc::new(SharedRuntime::new(
            &CinderConfig::default(),
            db_path.clone(),
            Arc::new(Vec::new()),
        ));
        let (sim_tx, sim_rx) = std::sync::mpsc::channel();
        let (audit_tx, audit_rx) = std::sync::mpsc::channel();
        let mut store = Some(Store::open(&db_path).unwrap());
        let mut seen_combats = HashMap::new();
        let mut saved_rounds = 0_usize;
        let mut saved_game_over = false;
        let mut active_db_match_id = None;

        let f1 = test_combat(1, Vec::new(), Vec::new(), 15);
        let mut snap = test_snapshot_with_fights(1, Phase::Combat, 4, None, vec![f1]);
        snap.mode = "Duos".to_owned();
        snap.teammate = Some(bg_state_engine::Teammate::default());

        sync_snapshot_to_state(
            &ctx,
            overlay_viewport_id(),
            &shared,
            &sim_tx,
            &audit_tx,
            &mut store,
            Some(&log_path),
            &snap,
            false,
            true,
            true,
            &mut seen_combats,
            &mut saved_rounds,
            &mut saved_game_over,
            &mut active_db_match_id,
        );

        assert!(
            sim_rx.try_recv().is_err(),
            "Duos must not dispatch LiveCombat"
        );
        assert!(audit_rx.try_recv().is_err(), "Duos must not enqueue audits");
        assert!(active_db_match_id.is_none());
        assert!(store.as_ref().unwrap().load_summaries().unwrap().is_empty());
        let live = shared.live.read().unwrap();
        assert!(live.active_match_record.is_none());
        assert_eq!(*live.overlay_state, empty_overlay_state());

        drop(live);
        drop(store);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn run_tech_scan_offers_mantid_queen_only_in_season_15() {
        let base = |season_15| bg_sim_core::Scenario {
            friendly: bg_sim_core::Warband {
                tavern_tier: 6,
                hero_health: 30,
                minions: vec![bg_sim_core::Minion {
                    attack: 1,
                    health: 1,
                    tier: 1,
                    ..Default::default()
                }],
                effects: bg_sim_core::CombatEffects {
                    season_15,
                    ..Default::default()
                },
                ..Default::default()
            },
            opponent: bg_sim_core::Warband {
                tavern_tier: 6,
                hero_health: 30,
                minions: vec![bg_sim_core::Minion {
                    attack: 1,
                    health: 30,
                    tier: 6,
                    ..Default::default()
                }],
                ..Default::default()
            },
            damage_cap: None,
        };
        let sim_gen = AtomicU64::new(0);
        let s14 = run_tech_scan(
            &base(false),
            StartMode::PreCombat,
            0,
            0.0,
            1,
            &[],
            &[],
            false,
            &sim_gen,
            0,
        )
        .expect("tech scan should complete");
        assert!(
            !s14.iter().any(|s| s.card_id.as_deref() == Some("BG22_402")),
            "Mantid Queen should not be offered outside Season 15"
        );

        let s15 = run_tech_scan(
            &base(true),
            StartMode::PreCombat,
            0,
            0.0,
            1,
            &[],
            &[],
            false,
            &sim_gen,
            0,
        )
        .expect("tech scan should complete");
        assert!(
            s15.iter().any(|s| s.card_id.as_deref() == Some("BG22_402")),
            "Mantid Queen should be suggested in Season 15: {s15:?}"
        );
    }

    #[test]
    fn tech_scan_finds_ghastcoiler_and_sewer_lord_vs_scam_and_respects_lobby_tribes() {
        use bg_sim_core::{CombatEffects, Minion as SimCoreMinion, Scenario, Warband};

        // Two 3000/3000 stat sticks lose 100% to 3 Poisonous 1/4 scam minions (every trade kills
        // a 3000/3000 and leaves the 3rd scam unit alive). Swapping one 3000/3000 for Ghastcoiler
        // or Sewer Lord spawns multiple tokens that absorb & clear the Poisonous board and win!
        let scenario = Scenario {
            friendly: Warband {
                tavern_tier: 5,
                hero_health: 30,
                minions: vec![
                    SimCoreMinion {
                        attack: 3000,
                        health: 3000,
                        tier: 6,
                        ..Default::default()
                    },
                    SimCoreMinion {
                        attack: 3000,
                        health: 3000,
                        tier: 6,
                        ..Default::default()
                    },
                ],
                effects: CombatEffects {
                    season_15: true,
                    ..Default::default()
                },
                ..Default::default()
            },
            opponent: Warband {
                tavern_tier: 5,
                hero_health: 30,
                minions: vec![
                    SimCoreMinion {
                        attack: 1,
                        health: 4,
                        tier: 3,
                        keywords: vec![Keyword::Poisonous],
                        ..Default::default()
                    },
                    SimCoreMinion {
                        attack: 1,
                        health: 4,
                        tier: 3,
                        keywords: vec![Keyword::Poisonous],
                        ..Default::default()
                    },
                    SimCoreMinion {
                        attack: 1,
                        health: 4,
                        tier: 3,
                        keywords: vec![Keyword::Poisonous],
                        ..Default::default()
                    },
                ],
                effects: CombatEffects {
                    season_15: true,
                    ..Default::default()
                },
                ..Default::default()
            },
            damage_cap: None,
        };

        let sim_gen = AtomicU64::new(1);
        let with_beasts = run_tech_scan(
            &scenario,
            StartMode::PreCombat,
            0,
            0.0,
            11,
            &[],
            &["BEAST".to_owned(), "PIRATE".to_owned()],
            false,
            &sim_gen,
            1,
        )
        .unwrap();
        assert!(
            with_beasts
                .iter()
                .any(|s| s.card_id.as_deref() == Some("BGS_008")),
            "Ghastcoiler should be suggested vs Poisonous scam when Beasts are in lobby: {with_beasts:?}"
        );
        assert!(
            with_beasts
                .iter()
                .any(|s| s.card_id.as_deref() == Some("BG35_604")),
            "Sewer Lord should be suggested vs Poisonous scam when Beasts are in lobby: {with_beasts:?}"
        );

        let without_beasts = run_tech_scan(
            &scenario,
            StartMode::PreCombat,
            0,
            0.0,
            11,
            &[],
            &["DRAGON".to_owned(), "PIRATE".to_owned()],
            false,
            &sim_gen,
            1,
        )
        .unwrap();
        assert!(
            without_beasts
                .iter()
                .all(|s| !matches!(s.card_id.as_deref(), Some("BGS_008" | "BG35_604"))),
            "Beast techs must be filtered out when Beasts are not in lobby: {without_beasts:?}"
        );
    }

    #[test]
    fn tech_scan_finds_defense_mechanism_and_respects_mech_lobby() {
        use bg_sim_core::{CombatEffects, Minion as SimCoreMinion, Scenario, Warband};

        // Friendly has 1/1 flex slot + two 50/51 carries vs five enemies (two 2/50 + three 50/50).
        // Baseline and single-target scam lose because 2 carries cannot clear 3× 50/50 + 2× 2/50.
        // Defense Mechanism (3/10 Taunt) survives the 2/50 attacks and hands out multiple Divine
        // Shields to the 50/51 carries so they sweep the board!
        let enemy = |attack, health| SimCoreMinion {
            attack,
            health,
            tier: 5,
            ..Default::default()
        };
        let scenario = Scenario {
            friendly: Warband {
                tavern_tier: 5,
                hero_health: 30,
                minions: vec![
                    SimCoreMinion {
                        attack: 1,
                        health: 1,
                        tier: 1,
                        ..Default::default()
                    },
                    SimCoreMinion {
                        attack: 50,
                        health: 51,
                        tier: 6,
                        ..Default::default()
                    },
                    SimCoreMinion {
                        attack: 50,
                        health: 51,
                        tier: 6,
                        ..Default::default()
                    },
                ],
                effects: CombatEffects {
                    season_15: true,
                    ..Default::default()
                },
                ..Default::default()
            },
            opponent: Warband {
                tavern_tier: 5,
                hero_health: 30,
                minions: vec![
                    enemy(2, 50),
                    enemy(2, 50),
                    enemy(50, 50),
                    enemy(50, 50),
                    enemy(50, 50),
                ],
                effects: CombatEffects {
                    season_15: true,
                    ..Default::default()
                },
                ..Default::default()
            },
            damage_cap: None,
        };

        let sim_gen = AtomicU64::new(1);
        let with_mechs = run_tech_scan(
            &scenario,
            StartMode::PreCombat,
            0,
            0.0,
            17,
            &[],
            &["MECHANICAL".to_owned()],
            false,
            &sim_gen,
            1,
        )
        .unwrap();
        assert!(
            with_mechs
                .iter()
                .any(|s| s.card_id.as_deref() == Some("BG37_182")),
            "Defense Mechanism should be suggested when Mechs are in lobby: {with_mechs:?}"
        );

        let without_mechs = run_tech_scan(
            &scenario,
            StartMode::PreCombat,
            0,
            0.0,
            17,
            &[],
            &["DRAGON".to_owned()],
            false,
            &sim_gen,
            1,
        )
        .unwrap();
        assert!(
            without_mechs
                .iter()
                .all(|s| s.card_id.as_deref() != Some("BG37_182")),
            "Defense Mechanism must not be suggested when Mechs are not in lobby: {without_mechs:?}"
        );
    }

    #[test]
    fn tech_scan_finds_titus_and_macaw_on_deathrattle_board() {
        use bg_sim_core::{
            CombatEffects, Deathrattle, FriendlyDeathrattle, Minion as SimCoreMinion, Scenario,
            Tribe, Warband,
        };

        // Friendly has Goldrinn (6/6 DR: Beasts +6/+6) + 1/1 flex slot + three 10/10 Beasts
        // vs four 17/17 enemy minions. Single-target scam (Spore/Leeroy/Mantid) cannot beat 4× 17/17,
        // while Titus Rivendare / Monstrous Macaw double Goldrinn (+12/+12 -> 22/22 Beasts) and win!
        let beast = |atk, hp| SimCoreMinion {
            attack: atk,
            health: hp,
            tier: 5,
            tribes: vec![Tribe::Beast],
            ..Default::default()
        };
        let enemy = || SimCoreMinion {
            attack: 17,
            health: 17,
            tier: 5,
            ..Default::default()
        };
        let scenario = Scenario {
            friendly: Warband {
                tavern_tier: 5,
                hero_health: 30,
                minions: vec![
                    SimCoreMinion {
                        attack: 6,
                        health: 6,
                        tier: 6,
                        tribes: vec![Tribe::Beast],
                        deathrattle: Some(Deathrattle {
                            count: 0,
                            friendly_effect: Some(FriendlyDeathrattle::BuffBeastsThisCombat {
                                attack: 6,
                                health: 6,
                            }),
                            ..Default::default()
                        }),
                        ..Default::default()
                    },
                    SimCoreMinion {
                        attack: 1,
                        health: 1,
                        tier: 1,
                        ..Default::default()
                    },
                    beast(10, 10),
                    beast(10, 10),
                    beast(10, 10),
                ],
                effects: CombatEffects {
                    season_15: true,
                    ..Default::default()
                },
                ..Default::default()
            },
            opponent: Warband {
                tavern_tier: 5,
                hero_health: 30,
                minions: vec![enemy(), enemy(), enemy(), enemy()],
                effects: CombatEffects {
                    season_15: true,
                    ..Default::default()
                },
                ..Default::default()
            },
            damage_cap: None,
        };

        let sim_gen = AtomicU64::new(1);
        let res = run_tech_scan(
            &scenario,
            StartMode::PreCombat,
            1,
            0.0,
            23,
            &[],
            &["BEAST".to_owned()],
            false,
            &sim_gen,
            1,
        )
        .unwrap();
        assert!(
            res.iter().any(|s| s.card_id.as_deref() == Some("BG25_354")),
            "Titus Rivendare should be suggested on a Deathrattle board: {res:?}"
        );
        assert!(
            res.iter().any(|s| s.card_id.as_deref() == Some("BGS_078")),
            "Monstrous Macaw should be suggested on a Deathrattle board when Beasts are in lobby: {res:?}"
        );
    }
}
