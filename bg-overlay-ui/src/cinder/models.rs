use crate::hdt_overlay::pool::{
    CardTypeFilter, CombatOdds, LeaderboardOpponent, OverlayCounter, OverlayPhase, OverlayState,
    TierProgress,
};
use crate::i18n::{current_lang, ru_plural, t, tr};
use bg_card_db::Card;
use bg_sim_core::{
    CombatEffects, DamageBin, Keyword, Scenario, Simulation, StartMode, Warband, observed,
};
pub use bg_sim_core::{KeySwingFactor, KeySwingsReport, ReplayStep, ReplayUnit, SwingKind};
pub use bg_state_engine::{
    Combat, CombatSide, CombatSnapshot, CombatStart, DamageCap, EntityState, Fighter,
    LiveBgCounterState, LiveFriendlyState, MatchDecision, MatchModifier, Minion, ModifierKind,
    Phase, SideSnapshot, Snapshot, Teammate,
};
pub use bg_storage::RoundOrderAuditRow;
use bg_storage::{
    MatchDetail as StorageMatchDetail, MatchSummaryRow, RoundOddsRow, display_board_to_minions,
};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::PathBuf,
    sync::Arc,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum GameMode {
    #[default]
    Solo,
    Duos,
}

impl GameMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Solo => t("Solo", "Соло"),
            Self::Duos => t("Duos", "Дуэты"),
        }
    }

    pub fn from_mode_str(raw: &str) -> Self {
        if raw.to_ascii_lowercase().contains("duo") {
            Self::Duos
        } else {
            Self::Solo
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Tribe {
    #[default]
    Dragons,
    Elementals,
    Mechs,
    Murlocs,
    Pirates,
    Undead,
    Beasts,
    Demons,
    Naga,
    Quilboar,
    Aberrations,
    Mixed,
}

impl Tribe {
    pub const ALL: [Self; 11] = [
        Self::Dragons,
        Self::Elementals,
        Self::Mechs,
        Self::Murlocs,
        Self::Pirates,
        Self::Undead,
        Self::Beasts,
        Self::Demons,
        Self::Naga,
        Self::Quilboar,
        Self::Aberrations,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Dragons => t("Dragons", "Драконы"),
            Self::Elementals => t("Elementals", "Элементали"),
            Self::Mechs => t("Mechs", "Механизмы"),
            Self::Murlocs => t("Murlocs", "Мурлоки"),
            Self::Pirates => t("Pirates", "Пираты"),
            Self::Undead => t("Undead", "Нежить"),
            Self::Beasts => t("Beasts", "Звери"),
            Self::Demons => t("Demons", "Демоны"),
            Self::Naga => t("Naga", "Наги"),
            Self::Quilboar => t("Quilboar", "Свинобразы"),
            Self::Aberrations => t("Aberrations", "Аберрации"),
            Self::Mixed => t("Mixed", "Смеш."),
        }
    }

    pub fn index(self) -> usize {
        match self {
            Self::Dragons => 0,
            Self::Elementals => 1,
            Self::Mechs => 2,
            Self::Murlocs => 3,
            Self::Pirates => 4,
            Self::Undead => 5,
            Self::Beasts => 6,
            Self::Demons => 7,
            Self::Naga => 8,
            Self::Quilboar => 9,
            Self::Aberrations | Self::Mixed => 10,
        }
    }

    pub fn from_race_str(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_uppercase().as_str() {
            "DRAGON" | "DRAGONS" => Some(Self::Dragons),
            "ELEMENTAL" | "ELEMENTALS" => Some(Self::Elementals),
            "MECHANICAL" | "MECH" | "MECHS" => Some(Self::Mechs),
            "MURLOC" | "MURLOCS" => Some(Self::Murlocs),
            "PIRATE" | "PIRATES" => Some(Self::Pirates),
            "UNDEAD" => Some(Self::Undead),
            "BEAST" | "BEASTS" => Some(Self::Beasts),
            "DEMON" | "DEMONS" => Some(Self::Demons),
            "NAGA" => Some(Self::Naga),
            "QUILBOAR" | "QUILBOARS" => Some(Self::Quilboar),
            "ABERRATION" | "ABERRATIONS" => Some(Self::Aberrations),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeroPowerChange {
    pub round: u32,
    pub card_id: String,
}

#[derive(Clone, Debug)]
pub struct RoundEntry {
    pub round: u32,
    #[allow(dead_code)]
    pub opponent_hero_id: String,
    pub opponent_hero: String,
    pub opponent_ghost: bool,
    pub opponent_tier: u8,
    pub friendly_tier: u8,
    pub friendly_hp: u16,
    pub opponent_hp: u16,
    pub predicted_win_pct: Option<f32>,
    pub predicted_tie_pct: Option<f32>,
    pub predicted_loss_pct: Option<f32>,
    pub predicted_lethal_pct: Option<f32>,
    pub predicted_death_pct: Option<f32>,
    pub predicted_avg_dmg_dealt: Option<f32>,
    pub predicted_avg_dmg_taken: Option<f32>,
    pub first_attacker_win_pct: Option<f32>,
    pub second_attacker_win_pct: Option<f32>,
    pub pre_combat: bool,
    #[allow(dead_code)]
    pub partial_effects: u32,
    #[allow(dead_code)]
    pub omitted_summary: String,
    pub actual_damage: Option<i16>,
    pub friendly_hero_power: Option<String>,
    pub opponent_hero_power: Option<String>,
    pub order_audit: Option<RoundOrderAuditRow>,
    pub friendly_board: Vec<Minion>,
    pub opponent_board: Vec<Minion>,
    pub has_combat: bool,
}

#[derive(Clone, Debug)]
pub struct MatchRecord {
    pub is_live: bool,
    pub match_key: String,
    pub db_id: Option<i64>,
    pub timestamp_secs: i64,
    pub date_label: String,
    pub mode: GameMode,
    pub hero_card_id: String,
    pub hero: String,
    pub placement: Option<u8>,
    pub is_incomplete: bool,
    pub incomplete_reason: Option<String>,
    pub mmr_after: Option<u32>,
    pub mmr_delta: Option<i32>,
    pub tribe: Tribe,
    pub duration_mins: u16,
    pub duration_secs: u8,
    pub final_board: Vec<Minion>,
    pub rounds: Vec<RoundEntry>,
    pub hs_build: u32,
    pub season_tag: String,
    pub active_mechanic: String,
    pub decisions: Vec<MatchDecision>,
    pub modifiers: Vec<MatchModifier>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub enum ReviewAction {
    Edit,
    BestOrder,
    TestTech,
    ReplayWorstLoss,
}

#[derive(Clone, Debug)]
pub struct OpenSimContext {
    pub match_key: String,
    pub hero: String,
    pub hero_card_id: String,
    pub round: RoundEntry,
    pub friendly_modifiers: Vec<String>,
    pub opponent_modifiers: Vec<String>,
    pub friendly_hp_history: Vec<HeroPowerChange>,
    pub opponent_hp_history: Vec<HeroPowerChange>,
    pub active_tribes: Vec<String>,
    pub order_audit: Option<RoundOrderAuditRow>,
    #[allow(dead_code)]
    pub show_optimal: bool,
    pub review_action: Option<ReviewAction>,
}

impl OpenSimContext {
    pub fn into_request(self, combat: Option<Combat>) -> OpenSimRequest {
        OpenSimRequest {
            hero: self.hero,
            hero_card_id: self.hero_card_id,
            round: self.round,
            combat,
            friendly_modifiers: self.friendly_modifiers,
            opponent_modifiers: self.opponent_modifiers,
            friendly_hp_history: self.friendly_hp_history,
            opponent_hp_history: self.opponent_hp_history,
            active_tribes: self.active_tribes,
            order_audit: self.order_audit,
            show_optimal: self.show_optimal,
        }
    }
}

#[derive(Clone, Debug)]
pub struct OpenSimRequest {
    pub hero: String,
    #[allow(dead_code)]
    pub hero_card_id: String,
    pub round: RoundEntry,
    pub combat: Option<Combat>,
    pub friendly_modifiers: Vec<String>,
    pub opponent_modifiers: Vec<String>,
    pub friendly_hp_history: Vec<HeroPowerChange>,
    pub opponent_hp_history: Vec<HeroPowerChange>,
    pub active_tribes: Vec<String>,
    pub order_audit: Option<RoundOrderAuditRow>,
    #[allow(dead_code)]
    pub show_optimal: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BackfillStatus {
    pub done: u32,
    pub total: u32,
    pub failed: u32,
    pub active: bool,
    pub active_round: Option<u32>,
}

#[derive(Clone, Debug)]
pub struct DamageBucket {
    pub dmg: i16,
    pub pct: f32,
}

#[derive(Clone, Debug, Default)]
pub struct SimSummary {
    pub win_pct: f32,
    pub tie_pct: f32,
    pub loss_pct: f32,
    pub lethal_pct: f32,
    pub death_pct: f32,
    pub first_attacker_win_pct: Option<f32>,
    pub second_attacker_win_pct: Option<f32>,
    pub elapsed_ms: f64,
    #[allow(dead_code)]
    pub completed: u32,
    #[allow(dead_code)]
    pub converged: bool,
    pub buckets: Vec<DamageBucket>,
    pub worst_seed: Option<u32>,
    pub worst_loss_dmg: Option<i16>,
    #[allow(dead_code)]
    pub worst_log: Vec<String>,
    pub best_win_seed: Option<u32>,
    pub best_win_dmg: Option<i16>,
    pub is_preview: bool,
    pub seed: u64,
    pub partial_effects: u32,
    pub partial_details: Vec<String>,
    pub friendly_deity_awaken_pct: f32,
    pub opponent_deity_awaken_pct: f32,
}

impl SimSummary {
    pub fn from_simulation(
        sim: &Simulation,
        seed: u64,
        is_preview: bool,
        worst_log: Vec<String>,
    ) -> Self {
        let to_pct = |n: u32| sim.resolved_pct(n);
        let buckets = sim
            .damage
            .distribution
            .iter()
            .map(|DamageBin { damage, trials }| DamageBucket {
                dmg: *damage,
                pct: to_pct(*trials),
            })
            .collect();
        Self {
            win_pct: to_pct(sim.wins),
            tie_pct: to_pct(sim.ties),
            loss_pct: to_pct(sim.losses),
            lethal_pct: to_pct(sim.lethal),
            death_pct: to_pct(sim.death),
            first_attacker_win_pct: sim.first_attacker.win_pct(),
            second_attacker_win_pct: sim.second_attacker.win_pct(),
            elapsed_ms: sim.elapsed_ms,
            completed: sim.completed,
            converged: sim.converged,
            buckets,
            worst_seed: sim.worst_loss_trial,
            worst_loss_dmg: sim.worst_loss_damage,
            worst_log,
            best_win_seed: sim.best_win_trial,
            best_win_dmg: sim.best_win_damage,
            is_preview,
            seed,
            partial_effects: 0,
            partial_details: Vec::new(),
            friendly_deity_awaken_pct: to_pct(sim.friendly_deity_awakened),
            opponent_deity_awaken_pct: to_pct(sim.opponent_deity_awakened),
        }
    }

    #[allow(dead_code)]
    pub fn avg_dmg_taken(&self) -> f32 {
        self.buckets
            .iter()
            .filter(|b| b.dmg < 0)
            .map(|b| f32::from(b.dmg.unsigned_abs()) * (b.pct / 100.0))
            .sum()
    }
}

#[derive(Clone, Debug)]
pub struct TechSuggestion {
    pub label: String,
    pub card_id: Option<String>,
    pub add_keyword: Option<String>,
    pub slot: usize,
    pub target_idx: usize,
    pub delta_win_pct: f32,
    #[allow(dead_code)]
    pub new_win_pct: f32,
}

#[derive(Clone, Debug)]
pub struct AuditJob {
    pub db_match_id: i64,
    pub match_key: String,
    pub rounds_filter: Option<Vec<u32>>,
    pub teammate: Option<Teammate>,
}

#[derive(Clone, Debug)]
pub struct MatchSummaryEntry {
    pub is_live: bool,
    pub match_key: String,
    pub db_id: Option<i64>,
    pub timestamp_secs: i64,
    pub date_label: String,
    pub compact_date_label: String,
    pub mode: GameMode,
    pub hero_card_id: String,
    pub hero: String,
    pub hero_base_name: String,
    pub placement: Option<u8>,
    pub is_incomplete: bool,
    pub incomplete_reason: Option<String>,
    pub mmr_after: Option<u32>,
    pub mmr_delta: Option<i32>,
    pub tribe: Tribe,
    pub duration_mins: u16,
    pub duration_secs: u8,
    pub rounds_count: u32,
    pub final_board: Vec<Minion>,
    pub friendly_mods: Vec<String>,
    pub timewarp_tiers: Vec<(String, bg_state_engine::TimewarpTier)>,
    pub active_tribes: Vec<String>,
    pub hs_build: u32,
    pub season_tag: String,
    pub active_mechanic: String,
    #[allow(dead_code)]
    pub rounds_simulated: u32,
    #[allow(dead_code)]
    pub luck: Option<f32>,
    #[allow(dead_code)]
    pub order_ev: Option<f32>,
    pub order_lul_receipt: Option<String>,
    pub search_haystack: String,
    pub v7_failed: bool,
    pub cards_enriched: bool,
}

#[derive(Clone, Debug)]
pub struct MatchDetailEntry {
    #[allow(dead_code)]
    pub db_id: i64,
    pub match_key: String,
    pub rounds: Vec<RoundEntry>,
    pub decisions: Vec<MatchDecision>,
    pub modifiers: Vec<MatchModifier>,
    pub cards_enriched: bool,
}

pub enum StorageReq {
    LoadHistory,
    RefreshMatch {
        match_id: i64,
        is_new_save: bool,
    },
    LoadDetail {
        match_id: i64,
    },
    LoadCombat {
        match_id: i64,
        round: u32,
        context: Box<OpenSimContext>,
    },
    QueryPendingAudits {
        limit: usize,
    },
}

pub enum StorageReply {
    HistoryLoaded {
        summaries: Vec<Arc<MatchSummaryEntry>>,
        pending_migration: u64,
    },
    MatchSaved(Arc<MatchSummaryEntry>),
    MatchUpdated(Arc<MatchSummaryEntry>),
    MigrationBatch {
        updated: Vec<Arc<MatchSummaryEntry>>,
        remaining: u64,
        total: u64,
        paused: bool,
    },
    DetailLoaded {
        match_id: i64,
        detail: Option<Arc<MatchDetailEntry>>,
    },
    CombatLoaded {
        #[allow(dead_code)]
        match_id: i64,
        #[allow(dead_code)]
        round: u32,
        combat: Option<Box<Combat>>,
        context: Box<OpenSimContext>,
    },
    PendingAuditMatches(Vec<(i64, String)>),
    StorageError(String),
}

const DETAIL_LRU_CAP: usize = 2;

#[derive(Default)]
pub struct HistoryStore {
    entries: Vec<Arc<MatchSummaryEntry>>,
    rev: u64,
    detail_rev: u64,
    detail_lru: VecDeque<(i64, Arc<MatchDetailEntry>)>,
    demo_details: HashMap<String, Arc<MatchDetailEntry>>,
}

impl HistoryStore {
    pub fn entries(&self) -> &[Arc<MatchSummaryEntry>] {
        &self.entries
    }

    pub fn rev(&self) -> u64 {
        self.rev
    }

    pub fn detail_rev(&self) -> u64 {
        self.detail_rev
    }

    pub fn find_by_key(&self, key: &str) -> Option<&Arc<MatchSummaryEntry>> {
        self.entries
            .iter()
            .find(|e| e.match_key == key || e.db_id.is_some_and(|id| format!("db:{id}") == key))
    }

    pub fn set_all(&mut self, entries: Vec<Arc<MatchSummaryEntry>>) {
        self.entries = sort_and_dedupe_summaries(entries);
        self.detail_lru.clear();
        self.rev = self.rev.wrapping_add(1);
        self.detail_rev = self.detail_rev.wrapping_add(1);
    }

    pub fn set_demo(&mut self, records: &[MatchRecord], cards: &[Card]) {
        let mut summaries = Vec::with_capacity(records.len());
        self.demo_details.clear();
        for rec in records {
            let entry = Arc::new(MatchSummaryEntry::from_match_record(rec, cards));
            let detail = Arc::new(MatchDetailEntry::from_match_record(rec));
            if !entry.match_key.is_empty() {
                self.demo_details.insert(entry.match_key.clone(), detail);
            }
            summaries.push(entry);
        }
        self.entries = sort_and_dedupe_summaries(summaries);
        self.rev = self.rev.wrapping_add(1);
        self.detail_rev = self.detail_rev.wrapping_add(1);
    }

    /// Inserts or replaces one summary entry in descending `(timestamp_secs, db_id)` order without reloading.
    pub fn upsert(&mut self, entry: Arc<MatchSummaryEntry>) {
        if let Some(existing_idx) = self.entries.iter().position(|e| {
            (entry.db_id.is_some() && e.db_id == entry.db_id)
                || (!entry.match_key.is_empty() && e.match_key == entry.match_key)
        }) {
            self.entries[existing_idx] = entry;
            self.entries.sort_by(|a, b| compare_summaries_desc(a, b));
        } else {
            let pos = self
                .entries
                .binary_search_by(|probe| compare_summaries_desc(probe, &entry))
                .unwrap_or_else(|p| p);
            self.entries.insert(pos, entry);
        }
        self.rev = self.rev.wrapping_add(1);
    }

    pub fn apply_migration_batch(&mut self, updated: Vec<Arc<MatchSummaryEntry>>) {
        if updated.is_empty() {
            return;
        }
        for entry in updated {
            if let Some(pos) = self.entries.iter().position(|e| {
                (entry.db_id.is_some() && e.db_id == entry.db_id)
                    || (!entry.match_key.is_empty() && e.match_key == entry.match_key)
            }) {
                self.entries[pos] = entry;
            }
        }
        self.rev = self.rev.wrapping_add(1);
    }

    pub fn re_enrich(&mut self, cards: &[Card]) {
        self.re_enrich_inner(cards, false);
    }

    pub fn re_enrich_force(&mut self, cards: &[Card]) {
        self.re_enrich_inner(cards, true);
    }

    fn re_enrich_inner(&mut self, cards: &[Card], force: bool) {
        if cards.is_empty() {
            return;
        }
        let dbf_map = build_dbf_name_map(cards);
        let offset = local_utc_offset_secs();
        let mut any_summary = false;
        for item in &mut self.entries {
            if !force && item.cards_enriched {
                continue;
            }
            let entry = Arc::make_mut(item);
            entry.re_enrich_with_dbf(cards, &dbf_map, offset);
            any_summary = true;
        }
        if any_summary {
            self.rev = self.rev.wrapping_add(1);
        }
        let mut any_detail = false;
        for (_, item) in &mut self.detail_lru {
            if !force && item.cards_enriched {
                continue;
            }
            let detail = Arc::make_mut(item);
            detail.re_enrich(cards);
            any_detail = true;
        }
        if any_detail {
            self.detail_rev = self.detail_rev.wrapping_add(1);
        }
    }

    pub fn failed_migration_count(&self) -> usize {
        self.entries.iter().filter(|e| e.v7_failed).count()
    }

    pub fn peek_detail(&self, match_id: i64) -> Option<&Arc<MatchDetailEntry>> {
        self.detail_lru
            .iter()
            .find(|(id, _)| *id == match_id)
            .map(|(_, d)| d)
    }

    pub fn demo_detail(&self, match_key: &str) -> Option<&Arc<MatchDetailEntry>> {
        self.demo_details.get(match_key)
    }

    pub fn put_detail(&mut self, match_id: i64, detail: Arc<MatchDetailEntry>) {
        self.detail_lru.retain(|(id, _)| *id != match_id);
        self.detail_lru.push_front((match_id, detail));
        while self.detail_lru.len() > DETAIL_LRU_CAP {
            self.detail_lru.pop_back();
        }
        self.detail_rev = self.detail_rev.wrapping_add(1);
    }

    pub fn invalidate_detail(&mut self, match_id: i64) {
        self.detail_lru.retain(|(id, _)| *id != match_id);
        self.detail_rev = self.detail_rev.wrapping_add(1);
    }

    #[allow(clippy::too_many_arguments)]
    #[allow(clippy::too_many_arguments)]
    pub fn patch_detail_odds(
        &mut self,
        match_key: &str,
        round: u32,
        win_pct: f32,
        tie_pct: f32,
        loss_pct: f32,
        lethal_pct: f32,
        death_pct: f32,
        avg_dmg_dealt: f32,
        avg_dmg_taken: f32,
        first_attacker_win_pct: Option<f32>,
        second_attacker_win_pct: Option<f32>,
        pre_combat: bool,
        partial_effects: u32,
        omitted_summary: &str,
    ) -> bool {
        let mut hit = false;
        for (_, item) in &mut self.detail_lru {
            if item.match_key == match_key {
                let d = Arc::make_mut(item);
                if let Some(entry) = d.rounds.iter_mut().find(|r| r.round == round) {
                    entry.predicted_win_pct = Some(win_pct);
                    entry.predicted_tie_pct = Some(tie_pct);
                    entry.predicted_loss_pct = Some(loss_pct);
                    entry.predicted_lethal_pct = Some(lethal_pct);
                    entry.predicted_death_pct = Some(death_pct);
                    entry.predicted_avg_dmg_dealt = Some(avg_dmg_dealt);
                    entry.predicted_avg_dmg_taken = Some(avg_dmg_taken);
                    entry.first_attacker_win_pct = first_attacker_win_pct;
                    entry.second_attacker_win_pct = second_attacker_win_pct;
                    entry.pre_combat = pre_combat;
                    entry.partial_effects = partial_effects;
                    entry.omitted_summary = omitted_summary.to_owned();
                }
                hit = d
                    .rounds
                    .iter()
                    .all(|r| !r.has_combat || r.predicted_win_pct.is_some());
            }
        }
        if hit
            || self
                .detail_lru
                .iter()
                .any(|(_, item)| item.match_key == match_key)
        {
            self.detail_rev = self.detail_rev.wrapping_add(1);
        }
        hit
    }

    pub fn patch_detail_audit(&mut self, match_key: &str, audit: &RoundOrderAuditRow) {
        let mut updated = false;
        for (_, item) in &mut self.detail_lru {
            if item.match_key == match_key {
                let d = Arc::make_mut(item);
                if let Some(entry) = d.rounds.iter_mut().find(|r| r.round == audit.round) {
                    entry.order_audit = Some(audit.clone());
                    updated = true;
                }
            }
        }
        if updated {
            self.detail_rev = self.detail_rev.wrapping_add(1);
        }
    }
}

fn compare_summaries_desc(a: &MatchSummaryEntry, b: &MatchSummaryEntry) -> std::cmp::Ordering {
    b.timestamp_secs
        .cmp(&a.timestamp_secs)
        .then_with(|| b.db_id.unwrap_or(0).cmp(&a.db_id.unwrap_or(0)))
}

fn sort_and_dedupe_summaries(
    mut entries: Vec<Arc<MatchSummaryEntry>>,
) -> Vec<Arc<MatchSummaryEntry>> {
    entries.sort_by(|a, b| compare_summaries_desc(a, b));
    let mut seen_db = HashSet::new();
    let mut seen_keys = HashSet::new();
    entries.retain(|item| {
        if let Some(id) = item.db_id
            && !seen_db.insert(id)
        {
            return false;
        }
        if !item.match_key.is_empty() && !seen_keys.insert(item.match_key.clone()) {
            return false;
        }
        true
    });
    entries
}

pub fn build_dbf_name_map(cards: &[Card]) -> HashMap<u32, &str> {
    let mut map = HashMap::with_capacity(cards.len());
    for c in cards {
        if !c.name.is_empty() {
            map.insert(c.dbf_id, c.name.as_str());
        }
    }
    map
}

pub fn round_delta_ev(audit: &RoundOrderAuditRow) -> f32 {
    (audit.played_avg_dmg_taken - audit.best_avg_dmg_taken).max(0.0)
}

#[derive(Clone, Debug, PartialEq)]
pub struct OrderLulVerdict {
    pub total_leaked_ev: f32,
    pub leaked_rounds: usize,
    pub final_dmg_taken: u16,
    pub worst_round: u32,
    pub worst_delta_ev: f32,
    pub worst_played_rank: u32,
    pub worst_unique_perms: u32,
    pub lethal_round_throw: bool,
    pub receipt: String,
}

pub fn evaluate_order_lul(m: &MatchRecord) -> Option<OrderLulVerdict> {
    if m.is_live || m.placement.is_none_or(|p| p <= 1) {
        return None;
    }
    let final_round = m.rounds.last()?;
    let final_dmg_taken = match final_round.actual_damage {
        Some(dmg) if dmg < 0 => dmg.unsigned_abs(),
        _ => return None,
    };

    let mut total_leaked_ev = 0.0_f32;
    let mut leaked_rounds = 0_usize;
    let mut worst_round = 0_u32;
    let mut worst_delta_ev = 0.0_f32;
    let mut worst_played_rank = 0_u32;
    let mut worst_unique_perms = 0_u32;

    for r in &m.rounds {
        let Some(audit) = r.order_audit.as_ref() else {
            continue;
        };
        let delta_ev = round_delta_ev(audit);
        if delta_ev < 1.0 {
            continue;
        }
        total_leaked_ev += delta_ev;
        leaked_rounds += 1;
        if worst_round == 0 || delta_ev > worst_delta_ev {
            worst_round = r.round;
            worst_delta_ev = delta_ev;
            worst_played_rank = audit.played_rank;
            worst_unique_perms = audit.unique_perms;
        }
    }

    let hp_before = final_round.friendly_hp;
    let cumulative_leak = total_leaked_ev > f32::from(final_dmg_taken)
        || (hp_before > 0
            && final_dmg_taken >= hp_before
            && total_leaked_ev >= f32::from(final_dmg_taken - hp_before + 1));
    let lethal_round_throw = final_round
        .order_audit
        .as_ref()
        .is_some_and(|a| a.played_death_pct - a.best_death_pct >= 20.0);

    if !cumulative_leak && !lethal_round_throw {
        return None;
    }

    if worst_round == 0
        && let Some(audit) = final_round.order_audit.as_ref()
    {
        worst_round = final_round.round;
        worst_delta_ev = round_delta_ev(audit);
        worst_played_rank = audit.played_rank;
        worst_unique_perms = audit.unique_perms;
    }

    let receipt = format!(
        "Leaked {total_leaked_ev:.1} avg dmg across {leaked_rounds} {} (died to -{final_dmg_taken}) · Worst: R{worst_round:02} (-{worst_delta_ev:.1} dmg, #{} / {})",
        if leaked_rounds == 1 {
            "round"
        } else {
            "rounds"
        },
        fmt_commas_u32(worst_played_rank),
        fmt_commas_u32(worst_unique_perms),
    );

    Some(OrderLulVerdict {
        total_leaked_ev,
        leaked_rounds,
        final_dmg_taken,
        worst_round,
        worst_delta_ev,
        worst_played_rank,
        worst_unique_perms,
        lethal_round_throw,
        receipt,
    })
}

fn fmt_commas_u32(n: u32) -> String {
    let s = n.to_string();
    let mut rev = String::with_capacity(s.len() + s.len() / 3);
    let mut group = 0_u8;
    for ch in s.chars().rev() {
        if group == 3 {
            rev.push(',');
            group = 0;
        }
        rev.push(ch);
        group += 1;
    }
    rev.chars().rev().collect()
}

#[derive(Clone, Debug)]
pub struct OptimizeOutcome {
    pub best_order: Vec<usize>,
    #[allow(dead_code)]
    pub reordered_friendly: Vec<Minion>,
    #[allow(dead_code)]
    pub baseline_win_pct: f32,
    pub delta_win_pct: f32,
    pub delta_avg_dmg_taken: f32,
    #[allow(dead_code)]
    pub best_summary: SimSummary,
    pub note: String,
}

#[derive(Clone, Debug)]
pub struct LiveSimPayload {
    pub signature: u64,
    pub match_number: u32,
    pub round: u32,
    #[allow(dead_code)]
    pub phase: Phase,
    pub friendly_hero_card_id: String,
    pub friendly_hero: String,
    pub opponent_round: Option<u32>,
    pub opponent_hero_card_id: String,
    pub opponent_hero: String,
    pub opponent_is_ghost: bool,
    pub damage_cap: u8,
    pub friendly_tier: u8,
    pub opponent_tier: u8,
    pub friendly_hp: u16,
    pub opponent_hp: u16,
    pub friendly_armor: u16,
    pub opponent_armor: u16,
    pub friendly_hero_power: Option<String>,
    pub opponent_hero_power: Option<String>,
    pub friendly_board: Vec<Minion>,
    pub opponent_board: Vec<Minion>,
    pub friendly_modifiers: Vec<String>,
    pub opponent_modifiers: Vec<String>,
    pub active_tribes: Vec<String>,
    pub opponent_is_first_attack_snapshot: bool,
    pub synthetic_combat: Option<Combat>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LogStatus {
    #[default]
    NoDir,
    InvalidDir,
    PowerLogDisabled,
    WaitingForHs,
    WaitingForLog,
    Tailing,
    InMatch,
}

#[derive(Clone, Debug)]
pub struct LiveMatchState {
    pub snapshot: Option<Snapshot>,
    pub active_match_record: Option<MatchRecord>,
    pub live_sim: Option<LiveSimPayload>,
    pub overlay_state: Arc<OverlayState>,
    pub log_connected: bool,
    pub log_status: LogStatus,
    pub hs_running: bool,
    pub active_log_path: Option<PathBuf>,
    pub db_match_id: Option<i64>,
    pub state_revision: u64,
    pub live_odds_gen: u64,
    pub live_odds_round: Option<(u32, u32)>,
}

impl Default for LiveMatchState {
    fn default() -> Self {
        Self {
            snapshot: None,
            active_match_record: None,
            live_sim: None,
            overlay_state: Arc::new(empty_overlay_state()),
            log_connected: false,
            log_status: LogStatus::NoDir,
            hs_running: false,
            active_log_path: None,
            db_match_id: None,
            state_revision: 0,
            live_odds_gen: 0,
            live_odds_round: None,
        }
    }
}

pub enum SimJob {
    LiveCombat {
        generation: u64,
        match_number: u32,
        round: u32,
        clock: String,
        combat: Combat,
        teammate: Option<Teammate>,
        is_current: bool,
        db_match_id: Option<i64>,
    },
    BackfillMatchRounds {
        db_match_id: i64,
        match_key: String,
    },
    ManualSim {
        generation: u64,
        request_id: u64,
        scenario: Scenario,
        start_mode: StartMode,
        iterations: u32,
        seed: u64,
        is_preview: bool,
        partial_effects: u32,
        partial_details: Vec<String>,
        #[allow(dead_code)]
        friendly_names: Vec<String>,
        #[allow(dead_code)]
        opponent_names: Vec<String>,
    },
    SlotDeltaSweep {
        generation: u64,
        scenario: Scenario,
        start_mode: StartMode,
        src_idx: usize,
    },
    TechScan {
        generation: u64,
        scenario: Scenario,
        start_mode: StartMode,
        target_idx: usize,
        baseline_win_pct: f32,
        seed: u64,
        active_tribes: Vec<String>,
        low_priority: bool,
    },
    OptimizeOrder {
        request_id: u64,
        scenario: Scenario,
        start_mode: StartMode,
        seed: u64,
    },
    ReplaySteps {
        request_id: u64,
        scenario: Scenario,
        start_mode: StartMode,
        seed: u64,
        trial_index: u32,
        is_best_win: bool,
        friendly_names: Vec<String>,
        opponent_names: Vec<String>,
    },
    AnalyzeKeySwings {
        generation: u64,
        request_id: u64,
        scenario: Scenario,
        start_mode: StartMode,
        iterations: u32,
        seed: u64,
    },
    SimulateRoundOdds {
        db_match_id: Option<i64>,
        match_key: String,
        round: u32,
        combat: Combat,
        teammate: Option<bg_state_engine::Teammate>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SlotDelta {
    pub delta_win_pct: f32,
    /// Negative means less average damage taken (better).
    pub delta_avg_dmg_taken: f32,
}

pub enum SimOutput {
    ManualResult {
        generation: u64,
        request_id: u64,
        summary: SimSummary,
        elapsed_ms: f64,
    },
    OptimizeResult {
        request_id: u64,
        outcome: OptimizeOutcome,
    },
    SlotDeltas {
        generation: u64,
        src_idx: usize,
        deltas: Vec<SlotDelta>,
    },
    TechScanResult {
        generation: u64,
        target_idx: usize,
        suggestions: Vec<TechSuggestion>,
    },
    TechScanCancelled {
        generation: u64,
    },
    ReplayStepsResult {
        request_id: u64,
        is_best_win: bool,
        steps: Vec<ReplayStep>,
    },
    KeySwingsResult {
        generation: u64,
        request_id: u64,
        report: KeySwingsReport,
    },
    RoundOddsBackfilled {
        match_key: String,
        round: u32,
        win_pct: f32,
        tie_pct: f32,
        loss_pct: f32,
        lethal_pct: f32,
        death_pct: f32,
        avg_dmg_dealt: f32,
        avg_dmg_taken: f32,
        first_attacker_win_pct: Option<f32>,
        second_attacker_win_pct: Option<f32>,
        pre_combat: bool,
        partial_effects: u32,
        omitted_summary: String,
    },
    RoundOddsFailed {
        match_key: String,
        round: u32,
    },
    BackfillProgress {
        match_key: String,
        done: u32,
        total: u32,
        failed: u32,
    },
    BackfillFinished {
        match_key: String,
        failed: u32,
    },
    RoundAuditCompleted {
        match_key: String,
        audit: RoundOrderAuditRow,
    },
    Error {
        request_id: u64,
        message: String,
    },
}

pub fn empty_overlay_state() -> OverlayState {
    OverlayState {
        phase: OverlayPhase::GameOver,
        turn: 1,
        tier7_active: false,
        is_duos: false,
        odds: CombatOdds::default(),
        partial_details: Vec::new(),
        active_tribes: Vec::new(),
        banned_tribes: Vec::new(),
        leaderboard: Vec::new(),
        counters: Vec::new(),
        choice_open: false,
        highlight_last_opponent: false,
        combat_est_secs: None,
    }
}

pub fn is_placeholder_modifier(card_id: &str) -> bool {
    matches!(
        card_id,
        "BG30_Trinket_1st"
            | "BG30_Trinket_2nd"
            | "BG30_Trinket_1st_t"
            | "BG30_Trinket_2nd_t"
            | "BG_OldGod"
    )
}

pub fn normalize_match_key(session: &str, match_number: u32) -> String {
    let trimmed = session.trim();
    let stripped = trimmed
        .strip_prefix(r"\\?\")
        .or_else(|| trimmed.strip_prefix("//?/"))
        .unwrap_or(trimmed);
    let mut norm = stripped.replace('\\', "/");
    while norm.ends_with('/') {
        norm.pop();
    }
    #[cfg(windows)]
    let norm = norm.to_ascii_lowercase();
    format!("{norm}#{match_number}")
}

pub fn deduplicate_summaries<'a>(
    live: Option<&'a MatchSummaryEntry>,
    history: &'a [Arc<MatchSummaryEntry>],
) -> Vec<&'a MatchSummaryEntry> {
    let same_match = |a: &MatchSummaryEntry, b: &MatchSummaryEntry| -> bool {
        (a.db_id.is_some() && a.db_id == b.db_id)
            || (!a.match_key.is_empty() && a.match_key == b.match_key)
    };

    let active_live = live.filter(|m| m.is_live).filter(|l| {
        !history
            .iter()
            .any(|h| same_match(l, h) && h.placement.is_some())
    });

    let mut out = Vec::with_capacity(history.len() + usize::from(active_live.is_some()));
    if let Some(l) = active_live {
        out.push(l);
    }

    let mut seen_db = HashSet::new();
    let mut seen_keys = HashSet::new();
    if let Some(l) = active_live {
        if let Some(id) = l.db_id {
            seen_db.insert(id);
        }
        if !l.match_key.is_empty() {
            seen_keys.insert(l.match_key.as_str());
        }
    }

    for item in history {
        if let Some(l) = active_live
            && same_match(l, item)
        {
            continue;
        }
        if let Some(id) = item.db_id
            && !seen_db.insert(id)
        {
            continue;
        }
        if !item.match_key.is_empty() && !seen_keys.insert(item.match_key.as_str()) {
            continue;
        }
        out.push(item.as_ref());
    }
    out
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn deduplicate_matches<'a>(
    live: Option<&'a MatchRecord>,
    history: &'a [MatchRecord],
) -> Vec<&'a MatchRecord> {
    let same_match = |a: &MatchRecord, b: &MatchRecord| -> bool {
        (a.db_id.is_some() && a.db_id == b.db_id)
            || (!a.match_key.is_empty() && a.match_key == b.match_key)
    };

    let active_live = live.filter(|m| m.is_live).filter(|l| {
        !history
            .iter()
            .any(|h| same_match(l, h) && h.placement.is_some())
    });

    let mut out = Vec::with_capacity(history.len() + usize::from(active_live.is_some()));
    if let Some(l) = active_live {
        out.push(l);
    }

    let mut seen_db = HashSet::new();
    let mut seen_keys = HashSet::new();
    if let Some(l) = active_live {
        if let Some(id) = l.db_id {
            seen_db.insert(id);
        }
        if !l.match_key.is_empty() {
            seen_keys.insert(l.match_key.as_str());
        }
    }

    for item in history {
        if let Some(l) = active_live
            && same_match(l, item)
        {
            continue;
        }
        if let Some(id) = item.db_id
            && !seen_db.insert(id)
        {
            continue;
        }
        if !item.match_key.is_empty() && !seen_keys.insert(item.match_key.as_str()) {
            continue;
        }
        out.push(item);
    }
    out
}

#[allow(dead_code)]
pub fn snapshot_to_live_record(snapshot: &Snapshot, cards: &[Card]) -> MatchRecord {
    snapshot_to_live_record_with_session(snapshot, cards, "")
}

pub fn snapshot_to_live_record_with_session(
    snapshot: &Snapshot,
    cards: &[Card],
    session: &str,
) -> MatchRecord {
    let odds_by_round = HashMap::new();
    let audits_by_round = HashMap::new();
    let match_key = if session.is_empty() {
        String::new()
    } else {
        normalize_match_key(session, snapshot.match_number)
    };
    build_match_record(
        snapshot,
        cards,
        RecordOverrides {
            is_live: true,
            match_key,
            db_id: None,
            timestamp_secs: 0,
            date_label: "Live".to_owned(),
            mode_raw: &snapshot.mode,
            hero_card_id: snapshot.local_hero.clone().unwrap_or_default(),
            placement: snapshot.observed_placement,
            hs_build: snapshot.hs_build,
            season_tag: snapshot.season_tag.clone(),
            active_mechanic: snapshot.active_mechanic.clone(),
            decisions: snapshot.decisions.clone(),
            modifiers: snapshot.modifiers.clone(),
            odds_by_round: &odds_by_round,
            audits_by_round: &audits_by_round,
        },
    )
}

fn fnv1a_byte(h: &mut u64, b: u8) {
    *h ^= u64::from(b);
    *h = h.wrapping_mul(0x0000_0100_0000_01B3);
}

fn fnv1a_bytes(h: &mut u64, bytes: &[u8]) {
    for &b in bytes {
        fnv1a_byte(h, b);
    }
}

fn fnv1a_u32(h: &mut u64, v: u32) {
    fnv1a_bytes(h, &v.to_le_bytes());
}

fn fnv1a_i64(h: &mut u64, v: i64) {
    fnv1a_bytes(h, &v.to_le_bytes());
}

fn fnv1a_str(h: &mut u64, s: &str) {
    fnv1a_u32(h, s.len() as u32);
    fnv1a_bytes(h, s.as_bytes());
}

fn fnv1a_opt_u32(h: &mut u64, v: Option<u32>) {
    match v {
        Some(n) => {
            fnv1a_byte(h, 1);
            fnv1a_u32(h, n);
        }
        None => fnv1a_byte(h, 0),
    }
}

fn hash_fighter(h: &mut u64, f: Fighter) {
    fnv1a_opt_u32(h, f.tavern_tier.map(u32::from));
    fnv1a_opt_u32(h, f.effective_health.map(u32::from));
    fnv1a_opt_u32(h, f.eternal_knight_deaths);
    fnv1a_opt_u32(h, f.undead_attack_bonus);
    match f.blood_gem {
        Some(bg) => {
            fnv1a_byte(h, 1);
            fnv1a_u32(h, bg.attack);
            fnv1a_u32(h, bg.health);
        }
        None => fnv1a_byte(h, 0),
    }
    fnv1a_opt_u32(h, f.beetle_attack_bonus);
    fnv1a_opt_u32(h, f.beetle_health_bonus);
    fnv1a_opt_u32(h, f.whelps_summoned);
    fnv1a_opt_u32(h, f.automatons_summoned);
    fnv1a_opt_u32(h, f.sanlayn_scribe_deaths);
    fnv1a_opt_u32(h, f.spells_cast_this_game);
    fnv1a_opt_u32(h, f.tavern_spells_cast_this_game);
    fnv1a_opt_u32(h, f.discards_this_game);
}

fn hash_board(h: &mut u64, board: &[Minion]) {
    fnv1a_u32(h, board.len() as u32);
    for m in board {
        fnv1a_str(h, m.card_id.as_deref().unwrap_or(""));
        fnv1a_byte(h, m.position);
        fnv1a_i64(h, i64::from(m.attack.unwrap_or(0)));
        fnv1a_i64(h, i64::from(m.health.unwrap_or(0)));
        fnv1a_byte(h, u8::from(m.golden == Some(true)));
        fnv1a_byte(h, m.tavern_tier.unwrap_or(0));
        fnv1a_u32(h, m.keywords.len() as u32);
        for kw in &m.keywords {
            fnv1a_str(h, kw);
        }
        fnv1a_u32(h, m.enchantments.len() as u32);
        for ench in &m.enchantments {
            fnv1a_str(h, ench.card_id.as_deref().unwrap_or(""));
            fnv1a_i64(h, ench.script_num(1).unwrap_or(0));
            fnv1a_i64(h, ench.script_num(2).unwrap_or(0));
        }
    }
}

fn hash_side_hand(h: &mut u64, side: Option<&SideSnapshot>) {
    let Some(s) = side else {
        fnv1a_byte(h, 0);
        return;
    };
    fnv1a_byte(h, 1);
    fnv1a_u32(h, s.hand.len() as u32);
    for ent in &s.hand {
        fnv1a_str(h, ent.card_id.as_deref().unwrap_or(""));
        fnv1a_i64(h, ent.tag_i64("ATK").unwrap_or(0));
        fnv1a_i64(h, ent.tag_i64("HEALTH").unwrap_or(0));
    }
}

pub fn build_live_sim_payload(
    snapshot: &Snapshot,
    live_friendly: Option<&LiveFriendlyState>,
    cards: &[Card],
) -> Option<LiveSimPayload> {
    if matches!(snapshot.phase, Phase::Lobby | Phase::GameOver) {
        return None;
    }

    let local_seat = snapshot
        .local_seat
        .or_else(|| live_friendly.map(|lf| lf.seat))
        .unwrap_or(1);
    let latest_fight = snapshot.fights.last();
    let active_combat_fight = (snapshot.phase == Phase::Combat)
        .then(|| latest_fight.filter(|f| f.round == snapshot.round))
        .flatten();

    let local_lobby_hero = snapshot.lobby_heroes.iter().find(|h| {
        snapshot
            .local_hero
            .as_deref()
            .is_some_and(|lh| h.card_id.as_deref() == Some(lh))
    });

    let (
        mut friendly_board,
        mut friendly_fighter,
        friendly_side_opt,
        friendly_anomalies,
        friendly_game,
        friendly_cap,
        friendly_hero_raw,
    ) = if let Some(fight) = active_combat_fight {
        if let Some(start) = fight
            .start
            .as_deref()
            .filter(|s| !s.friendly.is_empty() || fight.friendly.is_empty())
        {
            (
                start.friendly.clone(),
                start.setup.friendly,
                start.snapshot.as_ref().map(|c| c.friendly.clone()),
                start
                    .snapshot
                    .as_ref()
                    .map(|c| c.anomalies.clone())
                    .unwrap_or_default(),
                start.snapshot.as_ref().and_then(|c| c.game.clone()),
                start.setup.damage_cap,
                snapshot.local_hero.clone(),
            )
        } else {
            (
                fight.friendly.clone(),
                fight.setup.friendly,
                fight.snapshot.as_ref().map(|c| c.friendly.clone()),
                fight
                    .snapshot
                    .as_ref()
                    .map(|c| c.anomalies.clone())
                    .unwrap_or_default(),
                fight.snapshot.as_ref().and_then(|c| c.game.clone()),
                fight.setup.damage_cap,
                snapshot.local_hero.clone(),
            )
        }
    } else if let Some(lf) = live_friendly {
        let mut side = lf.side_snapshot.clone();
        side.logged_entities.clear();
        side.logged_entities.shrink_to_fit();
        (
            lf.board.clone(),
            lf.fighter,
            Some(side),
            lf.anomalies.clone(),
            lf.game.clone(),
            lf.damage_cap,
            lf.hero_card_id
                .clone()
                .or_else(|| snapshot.local_hero.clone()),
        )
    } else {
        let fallback_fighter = Fighter {
            tavern_tier: local_lobby_hero.and_then(|h| h.tavern_tier),
            effective_health: local_lobby_hero
                .and_then(|h| h.health)
                .and_then(|hp| u16::try_from(hp.max(1)).ok()),
            ..Fighter::default()
        };
        (
            snapshot.friendly.clone(),
            fallback_fighter,
            None,
            Vec::new(),
            None,
            None,
            snapshot.local_hero.clone(),
        )
    };

    if friendly_fighter.tavern_tier.is_none() {
        friendly_fighter.tavern_tier = local_lobby_hero
            .and_then(|h| h.tavern_tier)
            .or_else(|| latest_fight.and_then(|f| f.setup.friendly.tavern_tier));
    }
    if friendly_fighter.effective_health.is_none() {
        friendly_fighter.effective_health = local_lobby_hero
            .and_then(|h| h.health)
            .and_then(|hp| u16::try_from(hp.max(1)).ok())
            .or_else(|| latest_fight.and_then(|f| f.setup.friendly.effective_health));
    }
    for (idx, m) in friendly_board.iter_mut().enumerate() {
        m.position = idx as u8 + 1;
    }

    let friendly_hero_card_id = friendly_hero_raw.unwrap_or_default();
    let friendly_hero = if friendly_hero_card_id.is_empty() {
        "You".to_owned()
    } else {
        resolve_card_name(&friendly_hero_card_id, cards)
    };
    let friendly_tier = friendly_fighter.tavern_tier.unwrap_or(1).clamp(1, 7);
    let friendly_armor = friendly_side_opt
        .as_ref()
        .and_then(|s| s.hero.as_ref())
        .and_then(|h| h.tag_i64("ARMOR"))
        .and_then(|v| u16::try_from(v.max(0)).ok())
        .unwrap_or(0);
    let f_eff = friendly_fighter.effective_health.unwrap_or(30).max(1);
    let friendly_hp = if friendly_armor > 0 && f_eff > friendly_armor {
        f_eff - friendly_armor
    } else {
        f_eff
    };
    let friendly_hero_power = friendly_side_opt
        .as_ref()
        .and_then(|s| s.hero_powers.first())
        .and_then(|hp| hp.card_id.clone());

    let default_cap = if snapshot.round >= 11 { 15 } else { 10 };

    let (
        opponent_round,
        opponent_hero_card_id,
        opponent_hero,
        opponent_is_ghost,
        damage_cap,
        opponent_tier,
        opponent_hp,
        opponent_armor,
        opponent_hero_power,
        opponent_board,
        opponent_fighter,
        friendly_modifiers,
        opponent_modifiers,
        opponent_is_first_attack_snapshot,
        combined_friendly_side,
        combined_opp_side,
        synthetic_combat,
    ) = if let Some(fight) = latest_fight {
        // Keep Live `Now` aligned with the exact board shown on that round:
        // when the round fell back to `FirstAttackSnapshot` due to an unmodeled opening effect
        // (e.g. Teron/Wingmen/etc.), copy `fight.opposing` instead of reverting to `fight.start.opposing`.
        let prefer_first_attack_opp = !matches!(snapshot.phase, Phase::Combat)
            && bg_sim_core::observed::is_partial_opening_only(fight, cards);
        let (
            mut opp_board,
            opp_fighter,
            opp_side_opt,
            fight_anomalies,
            fight_game,
            fight_cap,
            opp_from_first_attack,
        ) = if !prefer_first_attack_opp
            && let Some(start) = fight
                .start
                .as_deref()
                .filter(|s| !s.opposing.is_empty() || fight.opposing.is_empty())
        {
            (
                start.opposing.clone(),
                start.setup.opposing,
                start.snapshot.as_ref().map(|c| c.opposing.clone()),
                start
                    .snapshot
                    .as_ref()
                    .map(|c| c.anomalies.clone())
                    .unwrap_or_default(),
                start.snapshot.as_ref().and_then(|c| c.game.clone()),
                start.setup.damage_cap,
                false,
            )
        } else {
            (
                fight.opposing.clone(),
                fight.setup.opposing,
                fight.snapshot.as_ref().map(|c| c.opposing.clone()),
                fight
                    .snapshot
                    .as_ref()
                    .map(|c| c.anomalies.clone())
                    .unwrap_or_default(),
                fight.snapshot.as_ref().and_then(|c| c.game.clone()),
                fight.setup.damage_cap,
                fight.start.is_some(),
            )
        };
        for (idx, m) in opp_board.iter_mut().enumerate() {
            m.position = idx as u8 + 1;
        }

        let opp_hero_id = fight.observed_opponent_hero.clone().unwrap_or_default();
        let opp_hero_name = if opp_hero_id.is_empty() {
            fight
                .observed_opponent_seat
                .or(fight.expected_opponent_seat)
                .map_or_else(|| "Opponent".to_owned(), |s| format!("Seat {s}"))
        } else {
            resolve_card_name(&opp_hero_id, cards)
        };
        let opp_armor = opp_side_opt
            .as_ref()
            .and_then(|s| s.hero.as_ref())
            .and_then(|h| h.tag_i64("ARMOR"))
            .and_then(|v| u16::try_from(v.max(0)).ok())
            .unwrap_or(0);
        let o_eff = opp_fighter.effective_health.unwrap_or(30).max(1);
        let opp_hp = if opp_armor > 0 && o_eff > opp_armor {
            o_eff - opp_armor
        } else {
            o_eff
        };
        let opp_tier = opp_fighter.tavern_tier.unwrap_or(1).clamp(1, 7);
        let opp_is_ghost = fight.observed_ghost == Some(true)
            || opp_hp >= 900
            || opp_hero_name.contains("Kel'Thuzad")
            || opp_hero_id.contains("KelThuzad");
        let opp_hp_card = opp_side_opt
            .as_ref()
            .and_then(|s| s.hero_powers.first())
            .and_then(|hp| hp.card_id.clone());

        let mut f_side = friendly_side_opt.unwrap_or_else(|| SideSnapshot {
            seat: local_seat,
            ..SideSnapshot::default()
        });
        f_side.logged_entities.clear();
        f_side.logged_entities.shrink_to_fit();

        let fallback_opp_seat = fight
            .observed_opponent_seat
            .or(fight.expected_opponent_seat)
            .filter(|&s| s != f_side.seat)
            .unwrap_or(if f_side.seat == 1 { 2 } else { 1 });
        let mut o_side = opp_side_opt.unwrap_or_else(|| SideSnapshot {
            seat: fallback_opp_seat,
            ..SideSnapshot::default()
        });
        if o_side.seat == f_side.seat {
            o_side.seat = if f_side.seat == 1 { 2 } else { 1 };
        }
        o_side.logged_entities.clear();
        o_side.logged_entities.shrink_to_fit();

        let has_friendly_side = f_side.player.is_some()
            || f_side.hero.is_some()
            || !f_side.trinkets.is_empty()
            || !f_side.quests.is_empty()
            || !f_side.hero_powers.is_empty();
        let anomalies = if !friendly_anomalies.is_empty() {
            friendly_anomalies
        } else {
            fight_anomalies
        };
        let game = friendly_game.or(fight_game);
        let cap_opt = friendly_cap.or(fight_cap);
        let cap_u8 = match cap_opt {
            Some(DamageCap::Capped(c)) => c,
            Some(DamageCap::Uncapped) => 0,
            None => default_cap,
        };

        let mut f_fighter_synced = friendly_fighter;
        f_fighter_synced.blood_gem.get_or_insert_default();
        f_fighter_synced.eternal_knight_deaths.get_or_insert(0);
        let mut o_fighter_synced = opp_fighter;
        o_fighter_synced.blood_gem.get_or_insert_default();
        o_fighter_synced.eternal_knight_deaths.get_or_insert(0);

        let combined_snap = CombatSnapshot {
            game,
            unassigned_effects: Vec::new(),
            anomalies,
            friendly: f_side,
            opposing: o_side,
        };
        let f_mods = {
            let mut merged = if has_friendly_side {
                extract_round_modifiers(&combined_snap, CombatSide::Friendly, cards)
            } else {
                Vec::new()
            };
            for m in &snapshot.modifiers {
                if m.side == CombatSide::Friendly && !merged.iter().any(|id| id == &m.card_id) {
                    merged.push(m.card_id.clone());
                }
            }
            filter_display_modifiers(&merged, cards)
        };
        let o_mods = extract_round_modifiers(&combined_snap, CombatSide::Opposing, cards);

        let setup = bg_state_engine::CombatSetup {
            friendly: f_fighter_synced,
            opposing: o_fighter_synced,
            damage_cap: cap_opt,
            first_attacker: None,
            ..bg_state_engine::CombatSetup::default()
        };
        let snap_arc = Arc::new(combined_snap);
        let start = Arc::new(CombatStart {
            clock: fight.clock.clone(),
            friendly: friendly_board.clone(),
            opposing: opp_board.clone(),
            setup,
            snapshot: Some(Arc::clone(&snap_arc)),
        });
        let combat = Combat {
            round: snapshot.round,
            clock: fight.clock.clone(),
            expected_opponent_seat: fight.expected_opponent_seat,
            observed_opponent_seat: fight.observed_opponent_seat,
            observed_opponent_hero: fight.observed_opponent_hero.clone(),
            observed_ghost: Some(opp_is_ghost),
            friendly: friendly_board.clone(),
            opposing: opp_board.clone(),
            setup,
            observed_damage: None,
            snapshot: Some(Arc::clone(&snap_arc)),
            start: Some(start),
            combat_resolved: false,
            lookahead_revision: 0,
            estimated_combat_secs: None,
        };
        (
            Some(fight.round),
            opp_hero_id,
            opp_hero_name,
            opp_is_ghost,
            cap_u8,
            opp_tier,
            opp_hp,
            opp_armor,
            opp_hp_card,
            opp_board,
            o_fighter_synced,
            f_mods,
            o_mods,
            opp_from_first_attack,
            Some(snap_arc.friendly.clone()),
            Some(snap_arc.opposing.clone()),
            Some(combat),
        )
    } else {
        let cap_u8 = match friendly_cap {
            Some(DamageCap::Capped(c)) => c,
            Some(DamageCap::Uncapped) => 0,
            None => default_cap,
        };
        let f_mods = {
            let mut merged = if let Some(ref f_side) = friendly_side_opt {
                let mut tmp_side = f_side.clone();
                tmp_side.logged_entities.clear();
                let tmp_snap = CombatSnapshot {
                    game: friendly_game,
                    unassigned_effects: Vec::new(),
                    anomalies: friendly_anomalies,
                    friendly: tmp_side,
                    opposing: SideSnapshot::default(),
                };
                extract_round_modifiers(&tmp_snap, CombatSide::Friendly, cards)
            } else {
                Vec::new()
            };
            for m in &snapshot.modifiers {
                if m.side == CombatSide::Friendly && !merged.iter().any(|id| id == &m.card_id) {
                    merged.push(m.card_id.clone());
                }
            }
            filter_display_modifiers(&merged, cards)
        };
        (
            None,
            String::new(),
            "Waiting for first opponent".to_owned(),
            false,
            cap_u8,
            1,
            30,
            0,
            None,
            Vec::new(),
            Fighter::default(),
            f_mods,
            Vec::new(),
            false,
            friendly_side_opt,
            None,
            None,
        )
    };

    let mut sig = 0xCBF2_9CE4_8422_2325_u64;
    fnv1a_u32(&mut sig, snapshot.match_number);
    fnv1a_u32(&mut sig, snapshot.round);
    fnv1a_opt_u32(&mut sig, opponent_round);
    fnv1a_str(&mut sig, &friendly_hero_card_id);
    fnv1a_str(&mut sig, &opponent_hero_card_id);
    fnv1a_byte(&mut sig, u8::from(opponent_is_ghost));
    fnv1a_byte(&mut sig, damage_cap);
    fnv1a_byte(&mut sig, friendly_tier);
    fnv1a_byte(&mut sig, opponent_tier);
    fnv1a_u32(&mut sig, u32::from(friendly_hp));
    fnv1a_u32(&mut sig, u32::from(opponent_hp));
    fnv1a_u32(&mut sig, u32::from(friendly_armor));
    fnv1a_u32(&mut sig, u32::from(opponent_armor));
    fnv1a_str(&mut sig, friendly_hero_power.as_deref().unwrap_or(""));
    fnv1a_str(&mut sig, opponent_hero_power.as_deref().unwrap_or(""));
    fnv1a_u32(&mut sig, friendly_modifiers.len() as u32);
    for cid in &friendly_modifiers {
        fnv1a_str(&mut sig, cid);
    }
    fnv1a_u32(&mut sig, opponent_modifiers.len() as u32);
    for cid in &opponent_modifiers {
        fnv1a_str(&mut sig, cid);
    }
    fnv1a_byte(&mut sig, u8::from(opponent_is_first_attack_snapshot));
    hash_board(&mut sig, &friendly_board);
    hash_board(&mut sig, &opponent_board);
    hash_fighter(&mut sig, friendly_fighter);
    hash_fighter(&mut sig, opponent_fighter);
    hash_side_hand(&mut sig, combined_friendly_side.as_ref());
    hash_side_hand(&mut sig, combined_opp_side.as_ref());

    Some(LiveSimPayload {
        signature: sig,
        match_number: snapshot.match_number,
        round: snapshot.round,
        phase: snapshot.phase,
        friendly_hero_card_id,
        friendly_hero,
        opponent_round,
        opponent_hero_card_id,
        opponent_hero,
        opponent_is_ghost,
        damage_cap,
        friendly_tier,
        opponent_tier,
        friendly_hp,
        opponent_hp,
        friendly_armor,
        opponent_armor,
        friendly_hero_power,
        opponent_hero_power,
        friendly_board,
        opponent_board,
        friendly_modifiers,
        opponent_modifiers,
        active_tribes: snapshot.active_tribes.clone(),
        opponent_is_first_attack_snapshot,
        synthetic_combat,
    })
}

struct RecordOverrides<'a> {
    is_live: bool,
    match_key: String,
    db_id: Option<i64>,
    timestamp_secs: i64,
    date_label: String,
    mode_raw: &'a str,
    hero_card_id: String,
    placement: Option<u8>,
    hs_build: u32,
    season_tag: String,
    active_mechanic: String,
    decisions: Vec<MatchDecision>,
    modifiers: Vec<MatchModifier>,
    odds_by_round: &'a HashMap<u32, &'a RoundOddsRow>,
    audits_by_round: &'a HashMap<u32, &'a RoundOrderAuditRow>,
}

fn build_match_record(snapshot: &Snapshot, cards: &[Card], ov: RecordOverrides<'_>) -> MatchRecord {
    let hero = if ov.hero_card_id.is_empty() {
        "Unknown Hero".to_owned()
    } else {
        resolve_card_name(&ov.hero_card_id, cards)
    };
    let rounds: Vec<RoundEntry> = snapshot
        .fights
        .iter()
        .map(|fight| {
            let opp_id = fight.observed_opponent_hero.clone().unwrap_or_default();
            let opp_name = if opp_id.is_empty() {
                fight
                    .observed_opponent_seat
                    .or(fight.expected_opponent_seat)
                    .map_or_else(|| "Opponent".to_owned(), |s| format!("Seat {s}"))
            } else {
                resolve_card_name(&opp_id, cards)
            };
            let odds = ov.odds_by_round.get(&fight.round).copied();
            let order_audit = ov.audits_by_round.get(&fight.round).copied().cloned();
            let hp_snap = fight
                .start
                .as_deref()
                .and_then(|s| s.snapshot.as_ref())
                .or(fight.snapshot.as_ref());
            let friendly_hero_power = hp_snap
                .and_then(|s| s.friendly.hero_powers.first())
                .and_then(|hp| hp.card_id.clone());
            let opponent_hero_power = hp_snap
                .and_then(|s| s.opposing.hero_powers.first())
                .and_then(|hp| hp.card_id.clone());
            let use_pre_combat_board = odds.map_or_else(
                || !bg_sim_core::observed::is_partial_opening_only(fight, cards),
                |r| r.pre_combat,
            );
            let (friendly_board, opponent_board) = if use_pre_combat_board
                && let Some(start) = fight.start.as_deref()
                && (!start.friendly.is_empty() || fight.friendly.is_empty())
                && (!start.opposing.is_empty() || fight.opposing.is_empty())
            {
                (start.friendly.clone(), start.opposing.clone())
            } else {
                (fight.friendly.clone(), fight.opposing.clone())
            };
            RoundEntry {
                round: fight.round,
                opponent_hero_id: opp_id,
                opponent_hero: opp_name,
                opponent_ghost: fight.observed_ghost == Some(true),
                opponent_tier: fight.setup.opposing.tavern_tier.unwrap_or(1),
                friendly_tier: fight.setup.friendly.tavern_tier.unwrap_or(1),
                friendly_hp: fight.setup.friendly.effective_health.unwrap_or(0),
                opponent_hp: fight.setup.opposing.effective_health.unwrap_or(0),
                predicted_win_pct: odds.map(|r| r.win_pct),
                predicted_tie_pct: odds.map(|r| r.tie_pct),
                predicted_loss_pct: odds.map(|r| r.loss_pct),
                predicted_lethal_pct: odds.map(|r| r.lethal_pct),
                predicted_death_pct: odds.map(|r| r.death_pct),
                predicted_avg_dmg_dealt: odds.map(|r| r.avg_dmg_dealt),
                predicted_avg_dmg_taken: odds.map(|r| r.avg_dmg_taken),
                first_attacker_win_pct: odds.and_then(|r| r.first_attacker_win_pct),
                second_attacker_win_pct: odds.and_then(|r| r.second_attacker_win_pct),
                pre_combat: odds.is_some_and(|r| r.pre_combat),
                partial_effects: odds.map_or(0, |r| r.partial_effects),
                omitted_summary: odds.map(|r| r.omitted_summary.clone()).unwrap_or_default(),
                actual_damage: fight.observed_damage,
                friendly_hero_power,
                opponent_hero_power,
                order_audit,
                friendly_board,
                opponent_board,
                has_combat: true,
            }
        })
        .collect();

    let final_board = if !snapshot.friendly.is_empty() {
        snapshot.friendly.clone()
    } else {
        snapshot
            .fights
            .last()
            .map(|f| f.friendly.clone())
            .unwrap_or_default()
    };
    let tribe = infer_dominant_tribe(&final_board, &snapshot.active_tribes, cards);

    let mut seen_mods: HashSet<(bool, String)> = HashSet::new();
    let modifiers: Vec<MatchModifier> = ov
        .modifiers
        .into_iter()
        .filter(|m| !is_placeholder_modifier(&m.card_id))
        .filter(|m| seen_mods.insert((matches!(m.side, CombatSide::Opposing), m.card_id.clone())))
        .collect();

    let decisions: Vec<MatchDecision> = ov
        .decisions
        .into_iter()
        .filter_map(|mut d| {
            d.offered
                .retain(|opt| !is_placeholder_modifier(&opt.card_id));
            d.chosen.retain(|cid| !is_placeholder_modifier(cid));
            if d.offered.is_empty() && d.chosen.is_empty() {
                None
            } else {
                Some(d)
            }
        })
        .collect();

    let is_incomplete = !ov.is_live && ov.placement.is_none();
    let incomplete_reason = is_incomplete
        .then(|| "Missing final placement — match ended early or log was truncated".to_owned());

    let total_secs = estimate_duration_secs(snapshot);
    MatchRecord {
        is_live: ov.is_live,
        match_key: ov.match_key,
        db_id: ov.db_id,
        timestamp_secs: ov.timestamp_secs,
        date_label: ov.date_label,
        mode: GameMode::from_mode_str(ov.mode_raw),
        hero_card_id: ov.hero_card_id,
        hero,
        placement: ov.placement,
        is_incomplete,
        incomplete_reason,
        mmr_after: None,
        mmr_delta: None,
        tribe,
        duration_mins: (total_secs / 60) as u16,
        duration_secs: (total_secs % 60) as u8,
        final_board,
        rounds,
        hs_build: ov.hs_build,
        season_tag: ov.season_tag,
        active_mechanic: ov.active_mechanic,
        decisions,
        modifiers,
    }
}

pub fn snapshot_to_overlay_state(
    snapshot: &Snapshot,
    cards: &[Card],
    current_odds: CombatOdds,
) -> OverlayState {
    let phase = match snapshot.phase {
        Phase::Lobby | Phase::GameOver => OverlayPhase::GameOver,
        Phase::HeroSelect => OverlayPhase::HeroSelect,
        Phase::Recruit if snapshot.visual_phase == Some(Phase::Combat) => OverlayPhase::Combat,
        Phase::Recruit => OverlayPhase::Recruit,
        Phase::Combat => OverlayPhase::Combat,
    };

    let mut active_tribes = Vec::new();
    for tag in &snapshot.active_tribes {
        if let Some(filter) = CardTypeFilter::from_race_tag(tag)
            && !matches!(
                filter,
                CardTypeFilter::All | CardTypeFilter::Neutral | CardTypeFilter::Spells
            )
            && !active_tribes.contains(&filter)
        {
            active_tribes.push(filter);
        }
    }
    let banned_tribes = if active_tribes.is_empty() {
        Vec::new()
    } else {
        CardTypeFilter::ALL_TRIBES
            .iter()
            .filter(|t| !active_tribes.contains(t))
            .map(|t| t.label())
            .collect()
    };

    let effective_place =
        |h: &bg_state_engine::Hero| h.visual_leaderboard_place.unwrap_or(h.leaderboard_place);
    let mut heroes: Vec<_> = snapshot.lobby_heroes.iter().collect();
    heroes.sort_by_key(|h| {
        let place = effective_place(h);
        if place == 0 { u8::MAX } else { place }
    });

    let mut latest_by_seat: HashMap<u8, &Combat> = HashMap::new();
    let mut latest_by_hero: HashMap<&str, &Combat> = HashMap::new();
    let mut seat_to_hero: HashMap<u8, &str> = HashMap::new();
    for fight in &snapshot.fights {
        let fight_seat = fight
            .observed_opponent_seat
            .or(fight.expected_opponent_seat);
        if let Some(seat) = fight_seat {
            latest_by_seat.insert(seat, fight);
        }
        if let Some(hero_id) = fight.observed_opponent_hero.as_deref() {
            latest_by_hero.insert(hero_id, fight);
            if let Some(seat) = fight_seat {
                seat_to_hero.insert(seat, hero_id);
            }
        }
    }
    let next_hero_id = snapshot
        .next_opponent_seat
        .and_then(|s| seat_to_hero.get(&s).copied());
    let last_opp_seat = snapshot
        .fights
        .last()
        .and_then(|f| f.observed_opponent_seat.or(f.expected_opponent_seat));
    let last_hero_id = snapshot
        .fights
        .last()
        .and_then(|f| f.observed_opponent_hero.as_deref());

    let leaderboard = heroes
        .into_iter()
        .enumerate()
        .take(8)
        .map(|(idx, hero)| {
            let hero_id = hero.card_id.clone().unwrap_or_default();
            let raw_place = effective_place(hero);
            let place = if raw_place > 0 {
                raw_place
            } else {
                (idx + 1) as u8
            };
            let hero_name = if hero_id.is_empty() {
                format!("Player {place}")
            } else {
                resolve_card_name(&hero_id, cards)
            };
            let is_local = (hero.seat.is_some() && hero.seat == snapshot.local_seat)
                || (!hero_id.is_empty()
                    && snapshot.local_hero.as_deref() == Some(hero_id.as_str()));
            let last_fight = hero
                .seat
                .and_then(|s| latest_by_seat.get(&s).copied())
                .or_else(|| {
                    if !hero_id.is_empty() {
                        latest_by_hero.get(hero_id.as_str()).copied()
                    } else {
                        None
                    }
                });
            let board = if is_local {
                snapshot.friendly.clone()
            } else {
                last_fight.map(|f| f.opposing.clone()).unwrap_or_default()
            };
            let turns_ago = if is_local {
                Some(0)
            } else {
                last_fight
                    .map(|f| f.round)
                    .or(hero.last_seen_round)
                    .and_then(|r| u8::try_from(snapshot.round.saturating_sub(r)).ok())
            };
            let is_next_opponent = !is_local
                && ((hero.seat.is_some() && snapshot.next_opponent_seat == hero.seat)
                    || (!hero_id.is_empty() && next_hero_id == Some(hero_id.as_str())));
            let is_last_opponent = !is_local
                && ((hero.seat.is_some() && last_opp_seat == hero.seat)
                    || (!hero_id.is_empty() && last_hero_id == Some(hero_id.as_str())));

            let mut tier_history: [Option<TierProgress>; 6] = [None; 6];
            tier_history[0] = Some(TierProgress {
                reached_turn: 1,
                triples: 0,
            });
            for up in &snapshot.upgrades {
                let matches = (hero.seat.is_some() && up.seat == hero.seat)
                    || up.entity_id == hero.entity_id
                    || (!hero_id.is_empty() && up.hero.as_deref() == Some(hero_id.as_str()));
                if matches && (1..=6).contains(&up.to_tier) {
                    let slot = &mut tier_history[usize::from(up.to_tier - 1)];
                    let turn = u8::try_from(up.round.max(1)).unwrap_or(u8::MAX);
                    match slot {
                        Some(tp) => tp.reached_turn = turn,
                        None => {
                            *slot = Some(TierProgress {
                                reached_turn: turn,
                                triples: 0,
                            })
                        }
                    }
                }
            }
            for tr in &snapshot.triples {
                let matches = (hero.seat.is_some() && tr.seat == hero.seat)
                    || tr.entity_id == hero.entity_id
                    || (!hero_id.is_empty() && tr.hero.as_deref() == Some(hero_id.as_str()));
                if matches {
                    let tier = tr.tavern_tier.unwrap_or(1).clamp(1, 6);
                    let slot = &mut tier_history[usize::from(tier - 1)];
                    let add = u8::try_from(tr.increase.max(1)).unwrap_or(u8::MAX);
                    let turn = u8::try_from(tr.round.max(1)).unwrap_or(u8::MAX);
                    match slot {
                        Some(tp) => tp.triples = tp.triples.saturating_add(add),
                        None => {
                            *slot = Some(TierProgress {
                                reached_turn: turn,
                                triples: add,
                            })
                        }
                    }
                }
            }

            LeaderboardOpponent {
                place,
                seat: hero.seat,
                hero_id,
                hero_name,
                tier: hero.tavern_tier.unwrap_or(1).clamp(1, 7),
                hp: u16::try_from(hero.health.unwrap_or(0).max(0)).unwrap_or(0),
                armor: 0,
                turns_ago,
                is_next_opponent,
                is_last_opponent,
                is_local,
                board,
                tier_history,
            }
        })
        .collect();

    let combat_est_secs = if phase == OverlayPhase::Combat {
        snapshot
            .fights
            .last()
            .filter(|f| {
                f.combat_resolved && (snapshot.phase != Phase::Combat || f.round == snapshot.round)
            })
            .and_then(|f| f.estimated_combat_secs)
    } else {
        None
    };

    OverlayState {
        phase,
        turn: u8::try_from(snapshot.round.max(1)).unwrap_or(u8::MAX),
        tier7_active: snapshot.tier7_active,
        is_duos: false,
        odds: current_odds,
        partial_details: Vec::new(),
        active_tribes,
        banned_tribes,
        leaderboard,
        counters: Vec::new(),
        choice_open: false,
        highlight_last_opponent: false,
        combat_est_secs,
    }
}

fn text_mentions_last_opponent(raw_text: &str) -> bool {
    let normalized = raw_text
        .replace('\u{a0}', " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    normalized.contains("last opponent")
        || normalized.contains("прошлого противника")
        || normalized.contains("последнего противника")
}

/// Builds the set of card IDs whose catalog rules text references the player's last opponent.
pub fn collect_last_opponent_card_ids(card_texts: &HashMap<String, String>) -> HashSet<String> {
    let mut out = HashSet::new();
    for (id, text) in card_texts {
        if text_mentions_last_opponent(text) {
            out.insert(super::assets::base_card_id(id).to_owned());
            out.insert(id.clone());
        }
    }
    out
}

/// Returns true when `card_id` references "your last opponent's warband / Buddy"
/// (Tess Hero Power, Murozond, Cry Foul, Time Thief, Hunter of Old, Doppelganger's Locket,
/// Burgling Claw, or any card dynamically matched via loaded catalog rules text).
pub fn is_last_opponent_card(card_id: &str, dynamic_ids: &HashSet<String>) -> bool {
    let base = super::assets::base_card_id(card_id);
    matches!(
        base,
        "TB_BaconShop_HP_077"
            | "BG30_800"
            | "BGS_043"
            | "TB_BaconUps_110"
            | "BGS_Treasures_010"
            | "BG27_Reward_806"
            | "BG30_MagicItem_930"
            | "TB_BaconShop_HERO_50_Buddy"
    ) || dynamic_ids.contains(base)
        || dynamic_ids.contains(card_id)
}

/// Returns true when any active Hero Power, board/quest entity, hand card, shop offering,
/// or open Discover/Choice option references the local player's last opponent.
pub fn has_last_opponent_card_visible(
    raw: &LiveBgCounterState,
    dynamic_ids: &HashSet<String>,
) -> bool {
    raw.local_hero_power_card_id
        .as_deref()
        .is_some_and(|cid| is_last_opponent_card(cid, dynamic_ids))
        || raw
            .board_entities
            .iter()
            .any(|ent| is_last_opponent_card(&ent.card_id, dynamic_ids))
        || raw
            .hand_card_ids
            .iter()
            .any(|cid| is_last_opponent_card(cid, dynamic_ids))
        || raw
            .shop_card_ids
            .iter()
            .any(|cid| is_last_opponent_card(cid, dynamic_ids))
        || raw
            .choice_card_ids
            .iter()
            .any(|cid| is_last_opponent_card(cid, dynamic_ids))
}

/// Evaluates the full HDT Battlegrounds counter catalog (all 17 counters) from passive
/// `Power.log` state, returning visible pills sorted descending by importance.
pub fn evaluate_bg_counters(raw: &LiveBgCounterState, cards: &[Card]) -> Vec<OverlayCounter> {
    if !raw.in_bg_match {
        return Vec::new();
    }

    let resolve_card_with_triple = |id: &str| -> Option<&Card> {
        find_card(cards, id).or_else(|| {
            let base = super::assets::base_card_id(id);
            (base != id).then(|| find_card(cards, base)).flatten()
        })
    };

    let matches_related_or_triple = |board_id: &str, related: &[&str]| -> bool {
        if related.contains(&board_id) {
            return true;
        }
        let base = super::assets::base_card_id(board_id);
        if related.contains(&base) {
            return true;
        }
        if let Some(board_card) = find_card(cards, board_id) {
            return related.iter().any(|&rel| {
                find_card(cards, rel).is_some_and(|rc| {
                    rc.golden_dbf_id == Some(board_card.dbf_id)
                        || (rc.name == board_card.name && !rc.name.is_empty())
                })
            });
        }
        false
    };

    let card_has_race = |card_id: &str, live_race: Option<&str>, target_race: &str| -> bool {
        if let Some(lr) = live_race
            && (lr.eq_ignore_ascii_case(target_race)
                || lr
                    == match target_race {
                        "ABERRATION" => "43",
                        "QUILBOAR" => "20",
                        "UNDEAD" => "11",
                        _ => "",
                    })
        {
            return true;
        }
        resolve_card_with_triple(card_id)
            .is_some_and(|c| c.races.iter().any(|r| r.eq_ignore_ascii_case(target_race)))
    };

    let card_is_all_race = |card_id: &str, live_race: Option<&str>| -> bool {
        card_has_race(card_id, live_race, "ALL") || live_race.is_some_and(|r| r == "26")
    };

    let board_has_any = |ids: &[&str]| -> bool {
        raw.board_entities
            .iter()
            .any(|b| ids.contains(&b.card_id.as_str()))
    };
    let board_has_any_or_triple = |ids: &[&str]| -> bool {
        raw.board_entities
            .iter()
            .any(|b| matches_related_or_triple(&b.card_id, ids))
    };

    let board_has_pure_quilboar = raw.board_entities.iter().any(|b| {
        b.is_minion
            && card_has_race(&b.card_id, b.live_race.as_deref(), "QUILBOAR")
            && !card_is_all_race(&b.card_id, b.live_race.as_deref())
    });
    let hand_has_pure_quilboar = raw
        .hand_card_ids
        .iter()
        .any(|cid| card_has_race(cid, None, "QUILBOAR") && !card_is_all_race(cid, None));
    let board_has_undead = raw.board_entities.iter().any(|b| {
        b.is_minion
            && (card_has_race(&b.card_id, b.live_race.as_deref(), "UNDEAD")
                || card_is_all_race(&b.card_id, b.live_race.as_deref()))
    });
    let aberrations_on_board = raw
        .board_entities
        .iter()
        .filter(|b| {
            b.is_minion
                && (card_has_race(&b.card_id, b.live_race.as_deref(), "ABERRATION")
                    || card_is_all_race(&b.card_id, b.live_race.as_deref()))
        })
        .count();

    let mut out = Vec::new();

    // 1. Blood Gem
    {
        let atk = (raw.blood_gem_bonus.0 + 1).max(1);
        let hp = (raw.blood_gem_bonus.1 + 1).max(1);
        if atk > 3 || hp > 3 || board_has_pure_quilboar || hand_has_pure_quilboar {
            out.push(OverlayCounter {
                id: "blood_gem",
                title: "Blood Gem".to_owned(),
                value: format!("+{atk} / +{hp}"),
                icon_card_id: "BG20_GEM".to_owned(),
                tooltip: format!("Your Blood Gems currently give +{atk} / +{hp}"),
                sort_value: atk + hp,
            });
        }
    }

    // 2. Blood Gem Barrage
    {
        let (atk, hp) = raw.blood_gem_barrage;
        if atk > 0 || hp > 0 {
            out.push(OverlayCounter {
                id: "blood_gem_barrage",
                title: "Blood Gem Barrage".to_owned(),
                value: format!("+{atk} / +{hp}"),
                icon_card_id: "BG34_689".to_owned(),
                tooltip: format!("Blood Gem Barrage grants +{atk} / +{hp}"),
                sort_value: atk + hp,
            });
        }
    }

    // 3. Tavern Spells Buff
    {
        let (atk, hp) = raw.tavern_spells_buff;
        if atk > 1 || hp > 1 {
            out.push(OverlayCounter {
                id: "tavern_spells_buff",
                title: "Tavern Spells".to_owned(),
                value: format!("+{atk} / +{hp}"),
                icon_card_id: "BG28_168".to_owned(),
                tooltip: format!("Tavern spells that give stats give an extra +{atk} / +{hp}"),
                sort_value: atk + hp,
            });
        }
    }

    // 4. Elemental Tavern Buff
    {
        let atk = raw.elemental_tavern_buff.0.max(1);
        let hp = raw.elemental_tavern_buff.1.max(1);
        if atk > 1 || hp > 1 {
            out.push(OverlayCounter {
                id: "elemental_tavern_buff",
                title: "Elemental Tavern Buff".to_owned(),
                value: format!("+{atk} / +{hp}"),
                icon_card_id: "BGS_104".to_owned(),
                tooltip: format!("Elementals in the Tavern have +{atk} / +{hp}"),
                sort_value: atk + hp,
            });
        }
    }

    // 5. Elemental Extra Stats
    {
        let atk = raw.elemental_extra_stats.0.max(0);
        let hp = raw.elemental_extra_stats.1.max(0);
        if atk > 0 || hp > 0 {
            out.push(OverlayCounter {
                id: "elemental_extra_stats",
                title: "Elemental Extra Stats".to_owned(),
                value: format!("+{atk} / +{hp}"),
                icon_card_id: "BG32_841".to_owned(),
                tooltip: format!("Cards that give Elementals stats grant an extra +{atk} / +{hp}"),
                sort_value: atk + hp,
            });
        }
    }

    // 6. Random Tavern Minion Buff
    {
        let (atk, hp) = raw.random_tavern_minion_buff;
        if atk > 0 || hp > 0 {
            out.push(OverlayCounter {
                id: "random_tavern_minion_buff",
                title: "Tavern Minion Buff".to_owned(),
                value: format!("+{atk} / +{hp}"),
                icon_card_id: "BG34_856".to_owned(),
                tooltip: format!("Random Tavern minion buffs grant +{atk} / +{hp}"),
                sort_value: atk + hp,
            });
        }
    }

    // 7. Undead Army Buff
    {
        let (atk, hp) = raw.undead_buff;
        if (atk > 0 || hp > 0) && board_has_undead {
            let value = if hp > 0 {
                format!("+{atk} / +{hp}")
            } else {
                format!("+{atk}")
            };
            out.push(OverlayCounter {
                id: "undead_buff",
                title: "Undead Army".to_owned(),
                value: value.clone(),
                icon_card_id: "BG25_011".to_owned(),
                tooltip: format!("Your Undead have {value} extra stats this game"),
                sort_value: atk + hp,
            });
        }
    }

    // 8. Beetles Size
    {
        let (bonus_atk, bonus_hp) = raw.beetle_bonus;
        let atk = 1 + bonus_atk;
        let hp = 1 + bonus_hp;
        const BEETLE_CARDS: &[&str] = &[
            "BG28_603t",
            "BG31_803",
            "BG31_801",
            "BG31_809",
            "BG31_808",
            "BG31_807",
            "BG32_204",
        ];
        if (atk > 1 || hp > 1) && board_has_any_or_triple(BEETLE_CARDS) {
            out.push(OverlayCounter {
                id: "beetles_size",
                title: "Beetles".to_owned(),
                value: format!("{atk} / {hp}"),
                icon_card_id: "BG28_603t".to_owned(),
                tooltip: format!("Your Beetles are {atk} / {hp} this game"),
                sort_value: atk + hp,
            });
        }
    }

    // 9. Ancestral Automaton
    {
        let n = raw.automaton_summons;
        let atk = 3 + n * 3;
        let hp = 4 + n * 2;
        const SOURCES: &[&str] = &[
            "BG30_MagicItem_303",
            "BG32_172",
            "BG32_172_G",
            "BG32_172e",
            "BG32_172_Ge",
        ];
        if n > 0 && board_has_any(SOURCES) {
            out.push(OverlayCounter {
                id: "ancestral_automaton",
                title: "Ancestral Automaton".to_owned(),
                value: format!("{atk} / {hp}"),
                icon_card_id: "BG_TTN_401".to_owned(),
                tooltip: format!("Next Ancestral Automaton summoned is {atk} / {hp}"),
                sort_value: atk + hp,
            });
        }
    }

    // 10. Eternal Knight
    {
        let n = raw.eternal_knight_deaths;
        let atk = 4 + n;
        let hp = 2 + n;
        if n > 0 && board_has_any(&["BG25_009", "BG25_009_G"]) {
            out.push(OverlayCounter {
                id: "eternal_knight",
                title: "Eternal Knight".to_owned(),
                value: format!("{atk} / {hp}"),
                icon_card_id: "BG25_008".to_owned(),
                tooltip: format!("Your Eternal Knights are {atk} / {hp} this game"),
                sort_value: atk + hp,
            });
        }
    }

    // 11. Deity Size
    {
        let (atk, hp) = raw.deity_stats;
        let has_value = atk > 0 || hp > 0;
        if atk >= 25 || hp >= 25 || (has_value && aberrations_on_board >= 3) {
            let icon_card_id = raw
                .deity_dbf_id
                .and_then(|dbf| cards.iter().find(|c| c.dbf_id == dbf))
                .map(|c| c.id.clone())
                .unwrap_or_else(|| "TB_BaconShop_HP_041l".to_owned());
            out.push(OverlayCounter {
                id: "deity_size",
                title: "Deity".to_owned(),
                value: format!("{atk} / {hp}"),
                icon_card_id,
                tooltip: format!("Current Deity stats: {atk} / {hp}"),
                sort_value: atk + hp,
            });
        }
    }

    // 12. Gold Next Turn
    {
        let sure = raw.gold_next_turn_sure.max(0) + raw.accordotron_gold as i32;
        let over_extra = raw.overconfidence_count as i32 * 3;
        if sure > 0 || raw.overconfidence_count > 0 {
            let value = if over_extra > 0 {
                format!("+{sure} (+{})", sure + over_extra)
            } else {
                format!("+{sure}")
            };
            let tooltip = if over_extra > 0 {
                format!(
                    "+{sure} guaranteed gold next turn (+{} if you win)",
                    sure + over_extra
                )
            } else {
                format!("+{sure} extra gold next turn")
            };
            out.push(OverlayCounter {
                id: "gold_next_turn",
                title: "Gold Next Turn".to_owned(),
                value,
                icon_card_id: "BG28_800".to_owned(),
                tooltip,
                sort_value: sure + over_extra,
            });
        }
    }

    // 13. Free Refreshes
    if raw.free_refreshes > 0 {
        out.push(OverlayCounter {
            id: "free_refresh",
            title: "Free Refreshes".to_owned(),
            value: raw.free_refreshes.to_string(),
            icon_card_id: "BGS_116".to_owned(),
            tooltip: format!("{} free Tavern refreshes available", raw.free_refreshes),
            sort_value: raw.free_refreshes,
        });
    }

    // 14. Next Refresh Demon Fodder
    if raw.demon_fodder_next_refresh > 0 {
        out.push(OverlayCounter {
            id: "next_refresh_demon_fodder",
            title: "Demon Fodder".to_owned(),
            value: raw.demon_fodder_next_refresh.to_string(),
            icon_card_id: "BG35_150t".to_owned(),
            tooltip: format!(
                "{} extra Demon Fodder in your next Refresh",
                raw.demon_fodder_next_refresh
            ),
            sort_value: raw.demon_fodder_next_refresh,
        });
    }

    // 15. Spells Played For Nagas
    {
        let n = raw.naga_spells_played;
        const NAGA_SPELL_CARDS: &[&str] = &["BG31_924", "BG31_928", "BG31_925", "BG31_035"];
        if n > 1 && board_has_any_or_triple(NAGA_SPELL_CARDS) {
            let tier_val = 1 + (n / 3);
            let rem = n % 3;
            out.push(OverlayCounter {
                id: "spells_played_for_nagas",
                title: "Spells for Nagas".to_owned(),
                value: format!("{tier_val} ({rem}/3)"),
                icon_card_id: "BG31_924".to_owned(),
                tooltip: format!("{n} spells cast ({rem}/3 toward next tier)"),
                sort_value: n,
            });
        }
    }

    // 16. Volumizer Buff
    {
        let (atk, hp) = raw.volumizer_buff;
        if atk > 0 || hp > 0 {
            out.push(OverlayCounter {
                id: "volumizer_buff",
                title: "Volumizer Buff".to_owned(),
                value: format!("+{atk} / +{hp}"),
                icon_card_id: "BG34_170t".to_owned(),
                tooltip: format!("Magnetic Volumizers grant an extra +{atk} / +{hp}"),
                sort_value: atk + hp,
            });
        }
    }

    // 17. Whelp Stats Buff
    {
        let (atk, hp) = raw.whelp_buff;
        if atk > 0 || hp > 0 {
            out.push(OverlayCounter {
                id: "whelp_stats_buff",
                title: "Whelp Buff".to_owned(),
                value: format!("+{atk} / +{hp}"),
                icon_card_id: "BG34_630t".to_owned(),
                tooltip: format!("Your Whelps have an extra +{atk} / +{hp} this game"),
                sort_value: atk + hp,
            });
        }
    }

    out.sort_by_key(|c| std::cmp::Reverse(c.sort_value));
    out
}

#[allow(clippy::too_many_arguments)]
pub fn build_scenario_from_ui(
    friendly: &[Minion],
    opponent: &[Minion],
    friendly_tier: u8,
    opponent_tier: u8,
    friendly_hp: u16,
    opponent_hp: u16,
    damage_cap: u8,
    friendly_modifiers: &[String],
    opponent_modifiers: &[String],
    cards: &[Card],
) -> Scenario {
    let (friendly_side, mut anomalies) = side_snapshot_from_modifiers(1, friendly_modifiers, cards);
    let (opponent_side, opp_anomalies) = side_snapshot_from_modifiers(2, opponent_modifiers, cards);
    anomalies.extend(opp_anomalies);
    let combat_snap = CombatSnapshot {
        game: None,
        unassigned_effects: Vec::new(),
        anomalies,
        friendly: friendly_side.clone(),
        opposing: opponent_side.clone(),
    };

    let friendly_effects = observed::combat_effects(&combat_snap, &friendly_side);
    let opponent_effects = observed::combat_effects(&combat_snap, &opponent_side);

    Scenario {
        friendly: build_warband(
            friendly,
            friendly_tier,
            friendly_hp,
            friendly_effects,
            cards,
        ),
        opponent: build_warband(
            opponent,
            opponent_tier,
            opponent_hp,
            opponent_effects,
            cards,
        ),
        damage_cap: (damage_cap > 0).then_some(damage_cap),
    }
}

fn normalize_ui_minion(idx: usize, m: &Minion) -> Minion {
    Minion {
        entity_id: if m.entity_id == 0 {
            (idx + 1) as u32
        } else {
            m.entity_id
        },
        card_id: m.card_id.clone(),
        position: (idx + 1) as u8,
        attack: Some(m.attack.unwrap_or(1).max(0)),
        health: Some(m.health.unwrap_or(1).max(1)),
        keywords: m.keywords.clone(),
        golden: m.golden,
        tavern_tier: m.tavern_tier,
        enchantments: m.enchantments.clone(),
    }
}

pub fn compile_single_ui_minion(
    m: &Minion,
    idx: usize,
    fighter: Fighter,
    cards: &[Card],
) -> bg_sim_core::Minion {
    let normalized = [normalize_ui_minion(idx, m)];
    match observed::board_minions(&normalized, cards, fighter) {
        Ok(mut observed_units) if !observed_units.is_empty() => observed_units.swap_remove(0).stats,
        _ => fallback_sim_minion(&normalized[0]),
    }
}

fn is_raw_enchantment_id(card_id: &str, cards: &[Card]) -> bool {
    if let Some(card) = find_card(cards, card_id) {
        return card.kind.eq_ignore_ascii_case("ENCHANTMENT");
    }
    card_id.ends_with("pe")
        || card_id.ends_with("Ench")
        || card_id.ends_with("_PlayerE")
        || card_id.ends_with("Watcher")
        || (card_id.contains("e") && (card_id.ends_with('e') || card_id.ends_with("e2")))
}

pub fn filter_display_modifiers(raw_ids: &[String], cards: &[Card]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for cid in raw_ids {
        if cid.is_empty()
            || is_placeholder_modifier(cid)
            || is_raw_enchantment_id(cid, cards)
            || !seen.insert(cid.clone())
        {
            continue;
        }
        out.push(cid.clone());
    }
    out
}

pub fn is_hero_power_card_id(card_id: &str, cards: &[Card]) -> bool {
    if let Some(card) = find_card(cards, card_id) {
        return card.kind.eq_ignore_ascii_case("HERO_POWER");
    }
    card_id.contains("_HP_")
        || card_id.split_once("_HERO_").is_some_and(|(_, tail)| {
            tail.trim_start_matches(|c: char| c.is_ascii_digit())
                .starts_with('p')
        })
}

pub fn build_hero_power_history(
    rounds: &[RoundEntry],
    up_to_round: u32,
    side: CombatSide,
    target_opponent_hero_id: Option<&str>,
) -> Vec<HeroPowerChange> {
    let mut matching: Vec<&RoundEntry> = rounds
        .iter()
        .filter(|r| r.round <= up_to_round)
        .filter(|r| match side {
            CombatSide::Friendly => true,
            CombatSide::Opposing => target_opponent_hero_id
                .filter(|id| !id.is_empty())
                .is_some_and(|id| r.opponent_hero_id == id),
        })
        .collect();
    matching.sort_by_key(|r| r.round);

    let mut out: Vec<HeroPowerChange> = Vec::new();
    for r in matching {
        let hp_id = match side {
            CombatSide::Friendly => r.friendly_hero_power.as_deref(),
            CombatSide::Opposing => r.opponent_hero_power.as_deref(),
        };
        let Some(cid) = hp_id.map(str::trim).filter(|s| !s.is_empty()) else {
            continue;
        };
        if out.last().is_some_and(|prev| prev.card_id == cid) {
            continue;
        }
        out.push(HeroPowerChange {
            round: r.round,
            card_id: cid.to_owned(),
        });
    }
    out
}

pub fn extract_round_modifiers(
    snapshot: &CombatSnapshot,
    side: CombatSide,
    cards: &[Card],
) -> Vec<String> {
    let side_snap = match side {
        CombatSide::Friendly => &snapshot.friendly,
        CombatSide::Opposing => &snapshot.opposing,
    };
    let mut raw = Vec::new();
    for entity in side_snap
        .trinkets
        .iter()
        .chain(&side_snap.quests)
        .chain(&snapshot.anomalies)
    {
        if let Some(cid) = entity.card_id.as_deref() {
            raw.push(cid.to_owned());
        }
    }
    for entity in &side_snap.hero_powers {
        if let Some(cid) = entity.card_id.as_deref()
            && bg_sim_core::relevance::lookup(cid)
                .is_some_and(|e| e.relevance != bg_sim_core::relevance::Relevance::NoCombatEffect)
        {
            raw.push(cid.to_owned());
        }
    }
    for entity in &side_snap.other {
        if let Some(cid) = entity.card_id.as_deref()
            && (entity.zone.as_deref() == Some("SECRET")
                || find_card(cards, cid).is_some_and(|c| c.mechanics.iter().any(|m| m == "SECRET")))
        {
            raw.push(cid.to_owned());
        }
    }
    filter_display_modifiers(&raw, cards)
}

pub fn recompute_effects_from_snapshot(
    base_snapshot: Option<&CombatSnapshot>,
    friendly_base_mods: &[String],
    friendly_mods: &[String],
    opponent_base_mods: &[String],
    opponent_mods: &[String],
    cards: &[Card],
) -> (Option<CombatEffects>, Option<CombatEffects>) {
    let friendly_changed = friendly_mods != friendly_base_mods;
    let opponent_changed = opponent_mods != opponent_base_mods;
    if !friendly_changed && !opponent_changed {
        return (None, None);
    }

    let mut snap = base_snapshot.cloned().unwrap_or_else(|| CombatSnapshot {
        game: None,
        unassigned_effects: Vec::new(),
        anomalies: Vec::new(),
        friendly: SideSnapshot {
            seat: 1,
            ..SideSnapshot::default()
        },
        opposing: SideSnapshot {
            seat: 2,
            ..SideSnapshot::default()
        },
    });

    if friendly_changed {
        let f_seat = snap.friendly.seat;
        apply_modifier_edits_to_side(
            &mut snap.friendly,
            &mut snap.anomalies,
            f_seat.max(1),
            friendly_base_mods,
            friendly_mods,
            cards,
        );
    }
    if opponent_changed {
        let o_seat = snap.opposing.seat;
        apply_modifier_edits_to_side(
            &mut snap.opposing,
            &mut snap.anomalies,
            o_seat.max(2),
            opponent_base_mods,
            opponent_mods,
            cards,
        );
    }

    let f_effects = friendly_changed.then(|| observed::combat_effects(&snap, &snap.friendly));
    let o_effects = opponent_changed.then(|| observed::combat_effects(&snap, &snap.opposing));
    (f_effects, o_effects)
}

fn build_warband(
    board: &[Minion],
    tier: u8,
    hp: u16,
    effects: CombatEffects,
    cards: &[Card],
) -> Warband {
    let normalized: Vec<Minion> = board
        .iter()
        .take(bg_sim_core::MAX_BOARD_SIZE)
        .enumerate()
        .map(|(idx, m)| normalize_ui_minion(idx, m))
        .collect();

    let minions = match observed::board_minions(&normalized, cards, Fighter::default()) {
        Ok(observed_units) => observed_units.into_iter().map(|u| u.stats).collect(),
        Err(_) => normalized.iter().map(fallback_sim_minion).collect(),
    };

    Warband {
        tavern_tier: tier.clamp(1, 7),
        hero_health: hp.max(1),
        minions,
        effects,
        ..Warband::default()
    }
}

fn fallback_sim_minion(m: &Minion) -> bg_sim_core::Minion {
    let mut keywords = Vec::new();
    for kw in &m.keywords {
        let mapped = match kw.as_str() {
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
        };
        if let Some(k) = mapped
            && !keywords.contains(&k)
        {
            keywords.push(k);
        }
    }
    bg_sim_core::Minion {
        attack: m.attack.unwrap_or(1).max(0),
        health: m.health.unwrap_or(1).max(1),
        tier: m.tavern_tier.unwrap_or(1).clamp(1, 7),
        keywords,
        golden: m.golden == Some(true) || m.card_id.as_deref().is_some_and(|id| id.ends_with("_G")),
        ..bg_sim_core::Minion::default()
    }
}

fn is_anomaly_card(card_id: &str, card_kind: &str) -> bool {
    card_id.contains("Anomaly") || card_kind.eq_ignore_ascii_case("BATTLEGROUND_ANOMALY")
}

fn push_modifier_entity(
    side: &mut SideSnapshot,
    anomalies: &mut Vec<EntityState>,
    entity: EntityState,
    card_id: &str,
    cards: &[Card],
) {
    let card_kind = find_card(cards, card_id)
        .map(|c| c.kind.as_str())
        .unwrap_or("");
    if is_anomaly_card(card_id, card_kind) {
        anomalies.push(entity);
    } else if card_id.contains("MagicItem")
        || card_kind.eq_ignore_ascii_case("BATTLEGROUND_TRINKET")
    {
        side.trinkets.push(entity);
    } else if card_id.contains("Quest")
        || card_kind.eq_ignore_ascii_case("BATTLEGROUND_QUEST")
        || card_kind.eq_ignore_ascii_case("BATTLEGROUND_QUEST_REWARD")
    {
        side.quests.push(entity);
    } else if card_id.contains("HERO") || card_kind.eq_ignore_ascii_case("HERO_POWER") {
        side.hero_powers.push(entity);
    } else {
        side.trinkets.push(entity);
    }
}

fn retain_matching_entities(entities: &mut Vec<EntityState>, desired: &mut Vec<String>) {
    entities.retain(|entity| {
        let Some(cid) = entity.card_id.as_deref() else {
            return true;
        };
        if let Some(pos) = desired.iter().position(|d| d == cid) {
            desired.swap_remove(pos);
            true
        } else {
            false
        }
    });
}

fn apply_modifier_edits_to_side(
    side: &mut SideSnapshot,
    anomalies: &mut Vec<EntityState>,
    seat: u8,
    base_mods: &[String],
    mods: &[String],
    cards: &[Card],
) {
    let mut non_anomaly_desired: Vec<String> = Vec::new();
    let mut desired_anomalies: Vec<String> = Vec::new();
    for cid in mods {
        let card_kind = find_card(cards, cid).map(|c| c.kind.as_str()).unwrap_or("");
        if is_anomaly_card(cid, card_kind) {
            desired_anomalies.push(cid.clone());
        } else {
            non_anomaly_desired.push(cid.clone());
        }
    }

    retain_matching_entities(&mut side.trinkets, &mut non_anomaly_desired);
    retain_matching_entities(&mut side.quests, &mut non_anomaly_desired);

    let mut base_hero_powers = Vec::new();
    let mut base_anomalies = 0_usize;
    for base_cid in base_mods {
        let card_kind = find_card(cards, base_cid)
            .map(|c| c.kind.as_str())
            .unwrap_or("");
        if is_anomaly_card(base_cid, card_kind) {
            base_anomalies += 1;
        } else if base_cid.contains("HERO") || card_kind.eq_ignore_ascii_case("HERO_POWER") {
            base_hero_powers.push(base_cid.as_str());
        }
    }
    side.hero_powers.retain(|entity| {
        let Some(cid) = entity.card_id.as_deref() else {
            return true;
        };
        if !base_hero_powers.contains(&cid) {
            return true;
        }
        if let Some(pos) = non_anomaly_desired.iter().position(|d| d == cid) {
            non_anomaly_desired.swap_remove(pos);
            true
        } else {
            false
        }
    });
    let mut other_desired: Vec<String> = Vec::new();
    for cid in non_anomaly_desired {
        if !side
            .hero_powers
            .iter()
            .any(|e| e.card_id.as_deref() == Some(cid.as_str()))
        {
            other_desired.push(cid);
        }
    }
    if base_anomalies > 0 || !desired_anomalies.is_empty() {
        retain_matching_entities(anomalies, &mut desired_anomalies);
    }

    let mut idx =
        side.trinkets.len() + side.quests.len() + side.hero_powers.len() + anomalies.len();
    for cid in other_desired.into_iter().chain(desired_anomalies) {
        idx += 1;
        let entity = EntityState {
            entity_id: u32::from(seat) * 1000 + idx as u32 + 100,
            card_id: Some(cid.clone()),
            ..EntityState::default()
        };
        push_modifier_entity(side, anomalies, entity, &cid, cards);
    }
}

fn side_snapshot_from_modifiers(
    seat: u8,
    modifiers: &[String],
    cards: &[Card],
) -> (SideSnapshot, Vec<EntityState>) {
    let mut side = SideSnapshot {
        seat,
        ..SideSnapshot::default()
    };
    let mut anomalies = Vec::new();
    for (idx, card_id) in modifiers.iter().enumerate() {
        let entity = EntityState {
            entity_id: u32::from(seat) * 1000 + idx as u32 + 1,
            card_id: Some(card_id.clone()),
            ..EntityState::default()
        };
        push_modifier_entity(&mut side, &mut anomalies, entity, card_id, cards);
    }
    (side, anomalies)
}

pub fn find_card<'a>(cards: &'a [Card], id: &str) -> Option<&'a Card> {
    if cards.len() <= 64 {
        return cards.iter().find(|c| c.id == id);
    }
    cards
        .binary_search_by(|c| c.id.as_str().cmp(id))
        .ok()
        .map(|idx| &cards[idx])
}

pub const PLACEHOLDER_HERO_ID: &str = "TB_BaconShop_HERO_PH";

pub fn is_placeholder_hero(id_or_name: &str) -> bool {
    let trimmed = id_or_name.trim();
    trimmed == PLACEHOLDER_HERO_ID || trimmed.eq_ignore_ascii_case("baconphhero")
}

pub fn placeholder_hero_label_for(lang: crate::i18n::Language) -> &'static str {
    match lang {
        crate::i18n::Language::En => "Choosing hero…",
        crate::i18n::Language::Ru => "Выбор героя…",
    }
}

pub fn placeholder_hero_label() -> &'static str {
    placeholder_hero_label_for(crate::i18n::current_lang())
}

pub fn resolve_card_name_for(card_id: &str, cards: &[Card], lang: crate::i18n::Language) -> String {
    if is_placeholder_hero(card_id) {
        return placeholder_hero_label_for(lang).to_owned();
    }
    let base = card_id.strip_suffix("_G").unwrap_or(card_id);
    let skin_base = super::assets::strip_skin_suffix(base);
    find_card(cards, card_id)
        .or_else(|| (base != card_id).then(|| find_card(cards, base)).flatten())
        .or_else(|| {
            (skin_base != base)
                .then(|| find_card(cards, skin_base))
                .flatten()
        })
        .filter(|c| !c.name.is_empty())
        .map(|c| {
            if is_placeholder_hero(&c.name) {
                placeholder_hero_label_for(lang).to_owned()
            } else {
                c.name.clone()
            }
        })
        .unwrap_or_else(|| card_id.to_owned())
}

pub fn resolve_card_name(card_id: &str, cards: &[Card]) -> String {
    resolve_card_name_for(card_id, cards, crate::i18n::current_lang())
}

fn infer_dominant_tribe(board: &[Minion], _active_tribes: &[String], cards: &[Card]) -> Tribe {
    let mut counts = [0_usize; 11];
    for unit in board {
        let Some(id) = unit.card_id.as_deref() else {
            continue;
        };
        let base = id.strip_suffix("_G").unwrap_or(id);
        if let Some(card) =
            find_card(cards, id).or_else(|| (base != id).then(|| find_card(cards, base)).flatten())
        {
            for race in &card.races {
                if let Some(tribe) = Tribe::from_race_str(race)
                    && tribe != Tribe::Mixed
                {
                    counts[tribe.index()] += 1;
                }
            }
        }
    }
    if let Some((idx, &count)) = counts.iter().enumerate().max_by_key(|(_, c)| *c)
        && count > 0
    {
        return Tribe::ALL[idx];
    }
    Tribe::Mixed
}

fn estimate_duration_secs(snapshot: &Snapshot) -> u32 {
    if let (Some(first), Some(last)) = (snapshot.fights.first(), snapshot.fights.last())
        && let (Some(a), Some(b)) = (
            parse_clock_secs(&first.clock),
            parse_clock_secs(&last.clock),
        )
    {
        let diff = if b >= a { b - a } else { 86_400 - a + b };
        return diff + 90;
    }
    snapshot.round.saturating_mul(78).max(90)
}

fn parse_clock_secs(clock: &str) -> Option<u32> {
    let mut parts = clock.split(':');
    let h: u32 = parts.next()?.trim().parse().ok()?;
    let m: u32 = parts.next()?.trim().parse().ok()?;
    let s_raw = parts.next()?.split('.').next()?.trim();
    let s: u32 = s_raw.parse().ok()?;
    Some(h * 3600 + m * 60 + s)
}

pub(crate) fn local_utc_offset_secs() -> i64 {
    #[cfg(windows)]
    {
        crate::windows::local_utc_offset_secs()
    }
    #[cfg(not(windows))]
    {
        0
    }
}

pub(crate) fn format_epoch_label_with_offset(epoch_secs: i64, offset_secs: i64) -> String {
    if epoch_secs <= 0 {
        return "Live".to_owned();
    }
    let local_secs = epoch_secs.saturating_add(offset_secs);
    let days = local_secs.div_euclid(86_400);
    let secs_of_day = local_secs.rem_euclid(86_400);
    let hour = secs_of_day / 3600;
    let minute = (secs_of_day % 3600) / 60;
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02} · {hour:02}:{minute:02}")
}

pub(crate) fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i64::from(m <= 2);
    (year, m as u32, d as u32)
}

pub(crate) fn format_compact_match_date(epoch_secs: i64, fallback_date: &str) -> String {
    format_compact_match_date_with_offset(epoch_secs, fallback_date, local_utc_offset_secs())
}

pub(crate) fn format_compact_match_date_with_offset(
    epoch_secs: i64,
    fallback_date: &str,
    offset_secs: i64,
) -> String {
    if epoch_secs <= 0 {
        return fallback_date.to_owned();
    }
    let local_secs = epoch_secs.saturating_add(offset_secs);
    let days = local_secs.div_euclid(86_400);
    let secs_of_day = local_secs.rem_euclid(86_400);
    let hour = secs_of_day / 3600;
    let minute = (secs_of_day % 3600) / 60;
    let (_, month, day) = civil_from_days(days);
    let mon = match month {
        1 => "Jan",
        2 => "Feb",
        3 => "Mar",
        4 => "Apr",
        5 => "May",
        6 => "Jun",
        7 => "Jul",
        8 => "Aug",
        9 => "Sep",
        10 => "Oct",
        11 => "Nov",
        _ => "Dec",
    };
    format!("{mon} {day:02} · {hour:02}:{minute:02}")
}

pub(crate) fn resolve_hero_base_name(
    hero_card_id: &str,
    fallback_name: &str,
    cards: &[Card],
    dbf_map: &HashMap<u32, &str>,
) -> String {
    if hero_card_id.is_empty() {
        return if fallback_name.is_empty() {
            "Unknown Hero".to_owned()
        } else {
            fallback_name.to_owned()
        };
    }
    if let Some(card) = find_card(cards, hero_card_id)
        && let Some(parent_dbf) = card.hero_dbf_id
        && let Some(&parent_name) = dbf_map.get(&parent_dbf)
        && !parent_name.is_empty()
    {
        return parent_name.to_owned();
    }
    let stripped = super::assets::strip_skin_suffix(hero_card_id);
    if stripped != hero_card_id
        && let Some(parent) = find_card(cards, stripped)
        && !parent.name.is_empty()
    {
        return parent.name.clone();
    }
    if let Some(card) = find_card(cards, hero_card_id)
        && !card.name.is_empty()
    {
        return card.name.clone();
    }
    if fallback_name.is_empty() {
        hero_card_id.to_owned()
    } else {
        fallback_name.to_owned()
    }
}

#[allow(clippy::too_many_arguments)]
fn build_search_haystack(
    hero: &str,
    hero_base_name: &str,
    tribe: Tribe,
    season_tag: &str,
    active_mechanic: &str,
    final_board: &[Minion],
    friendly_mods: &[String],
    cards: &[Card],
) -> String {
    let mut s = String::with_capacity(128);
    let mut push = |part: &str| {
        let t = part.trim();
        if !t.is_empty() {
            if !s.is_empty() {
                s.push('\n');
            }
            s.push_str(&t.to_lowercase());
        }
    };
    push(hero);
    if !hero_base_name.eq_ignore_ascii_case(hero) {
        push(hero_base_name);
    }
    push(tribe.label());
    push(season_tag);
    push(active_mechanic);
    for unit in final_board {
        if let Some(id) = unit.card_id.as_deref() {
            push(&resolve_card_name(id, cards));
        }
    }
    for cid in friendly_mods {
        push(&resolve_card_name(cid, cards));
    }
    s
}

impl MatchSummaryEntry {
    pub fn timewarp_tier_for(
        &self,
        card_id: &str,
        cards: &[Card],
    ) -> Option<bg_state_engine::TimewarpTier> {
        if let Some((_, tier)) = self.timewarp_tiers.iter().find(|(cid, _)| cid == card_id) {
            return Some(*tier);
        }
        if let Some(card) = find_card(cards, card_id)
            && card.mechanics.iter().any(|m| m == "BACON_TIMEWARPED")
        {
            return match card.tier {
                Some(3) => Some(bg_state_engine::TimewarpTier::Minor),
                Some(5) => Some(bg_state_engine::TimewarpTier::Major),
                _ => None,
            };
        }
        None
    }

    pub fn from_storage_row(
        row: &MatchSummaryRow,
        cards: &[Card],
        dbf_map: &HashMap<u32, &str>,
        offset_secs: i64,
    ) -> Self {
        let hero_card_id = row.hero_card.clone().unwrap_or_default();
        let hero = if hero_card_id.is_empty() {
            "Unknown Hero".to_owned()
        } else {
            resolve_card_name(&hero_card_id, cards)
        };
        let hero_base_name = resolve_hero_base_name(&hero_card_id, &hero, cards, dbf_map);
        let final_board = display_board_to_minions(&row.final_board);
        let tribe = if let Some(ref t_str) = row.tribe
            && let Some(t) = Tribe::ALL
                .iter()
                .copied()
                .find(|tr| tr.label().eq_ignore_ascii_case(t_str))
        {
            t
        } else {
            infer_dominant_tribe(&final_board, &row.active_tribes, cards)
        };
        let match_key = if row.session.is_empty() && row.match_number == 0 {
            normalize_match_key("db", u32::try_from(row.id.max(0)).unwrap_or(0))
        } else {
            normalize_match_key(&row.session, row.match_number)
        };
        let date_label = format_epoch_label_with_offset(row.imported_at, offset_secs);
        let compact_date_label =
            format_compact_match_date_with_offset(row.imported_at, &date_label, offset_secs);
        let dur = row
            .duration_secs
            .unwrap_or_else(|| row.rounds.saturating_mul(78).max(90));
        let is_incomplete = row.observed_placement.is_none();
        let v7_failed = row.v7 < 0;
        let incomplete_reason = if v7_failed {
            Some("Match upgrade failed (v6 corrupt JSON)".to_owned())
        } else if is_incomplete {
            Some("Missing final placement — match ended early or log was truncated".to_owned())
        } else {
            None
        };
        let friendly_mods: Vec<String> = row
            .friendly_mods
            .iter()
            .filter(|cid| !is_placeholder_modifier(cid))
            .cloned()
            .collect();
        let search_haystack = build_search_haystack(
            &hero,
            &hero_base_name,
            tribe,
            &row.season_tag,
            &row.active_mechanic,
            &final_board,
            &friendly_mods,
            cards,
        );
        Self {
            is_live: false,
            match_key,
            db_id: Some(row.id),
            timestamp_secs: row.imported_at,
            date_label,
            compact_date_label,
            mode: GameMode::from_mode_str(&row.mode),
            hero_card_id,
            hero,
            hero_base_name,
            placement: row.observed_placement,
            is_incomplete,
            incomplete_reason,
            mmr_after: None,
            mmr_delta: None,
            tribe,
            duration_mins: (dur / 60) as u16,
            duration_secs: (dur % 60) as u8,
            rounds_count: row.rounds,
            final_board,
            friendly_mods,
            timewarp_tiers: row.timewarp_tiers.clone(),
            active_tribes: row.active_tribes.clone(),
            hs_build: row.hs_build,
            season_tag: row.season_tag.clone(),
            active_mechanic: row.active_mechanic.clone(),
            rounds_simulated: row.rounds_simulated,
            luck: row.luck,
            order_ev: row.order_ev,
            order_lul_receipt: row.order_lul_receipt.clone(),
            search_haystack,
            v7_failed,
            cards_enriched: !cards.is_empty(),
        }
    }

    pub fn from_match_record(rec: &MatchRecord, cards: &[Card]) -> Self {
        let dbf_map = build_dbf_name_map(cards);
        let hero = if is_placeholder_hero(&rec.hero_card_id) || is_placeholder_hero(&rec.hero) {
            placeholder_hero_label().to_owned()
        } else if !rec.hero_card_id.is_empty() && !cards.is_empty() && rec.hero == rec.hero_card_id
        {
            resolve_card_name(&rec.hero_card_id, cards)
        } else {
            rec.hero.clone()
        };
        let hero_base_name = resolve_hero_base_name(&rec.hero_card_id, &hero, cards, &dbf_map);
        let mut seen_mods = HashSet::new();
        let mut friendly_mods: Vec<String> = rec
            .modifiers
            .iter()
            .filter(|md| md.side == CombatSide::Friendly)
            .filter(|md| !is_placeholder_modifier(&md.card_id))
            .filter(|md| seen_mods.insert(md.card_id.clone()))
            .map(|md| md.card_id.clone())
            .collect();
        let mut timewarp_tiers = Vec::new();
        for decision in &rec.decisions {
            let tier = match decision.kind {
                bg_state_engine::DecisionKind::TimewarpMinor => {
                    bg_state_engine::TimewarpTier::Minor
                }
                bg_state_engine::DecisionKind::TimewarpMajor => {
                    bg_state_engine::TimewarpTier::Major
                }
                _ => continue,
            };
            for card_id in &decision.chosen {
                if card_id.is_empty() || is_placeholder_modifier(card_id) {
                    continue;
                }
                if seen_mods.insert(card_id.clone()) {
                    friendly_mods.push(card_id.clone());
                }
                if !timewarp_tiers
                    .iter()
                    .any(|(existing, _)| existing == card_id)
                {
                    timewarp_tiers.push((card_id.clone(), tier));
                }
            }
        }
        let compact_date_label = if rec.is_live {
            "Live".to_owned()
        } else {
            format_compact_match_date(rec.timestamp_secs, &rec.date_label)
        };
        let order_lul_receipt = evaluate_order_lul(rec).map(|v| v.receipt);
        let rounds_simulated = rec
            .rounds
            .iter()
            .filter(|r| r.predicted_win_pct.is_some())
            .count() as u32;
        let search_haystack = build_search_haystack(
            &rec.hero,
            &hero_base_name,
            rec.tribe,
            &rec.season_tag,
            &rec.active_mechanic,
            &rec.final_board,
            &friendly_mods,
            cards,
        );
        Self {
            is_live: rec.is_live,
            match_key: rec.match_key.clone(),
            db_id: rec.db_id,
            timestamp_secs: rec.timestamp_secs,
            date_label: rec.date_label.clone(),
            compact_date_label,
            mode: rec.mode,
            hero_card_id: rec.hero_card_id.clone(),
            hero: rec.hero.clone(),
            hero_base_name,
            placement: rec.placement,
            is_incomplete: rec.is_incomplete,
            incomplete_reason: rec.incomplete_reason.clone(),
            mmr_after: rec.mmr_after,
            mmr_delta: rec.mmr_delta,
            tribe: rec.tribe,
            duration_mins: rec.duration_mins,
            duration_secs: rec.duration_secs,
            rounds_count: rec.rounds.len() as u32,
            final_board: rec.final_board.clone(),
            friendly_mods,
            timewarp_tiers,
            active_tribes: Vec::new(),
            hs_build: rec.hs_build,
            season_tag: rec.season_tag.clone(),
            active_mechanic: rec.active_mechanic.clone(),
            rounds_simulated,
            luck: None,
            order_ev: None,
            order_lul_receipt,
            search_haystack,
            v7_failed: false,
            cards_enriched: !cards.is_empty(),
        }
    }

    pub fn re_enrich_with_dbf(
        &mut self,
        cards: &[Card],
        dbf_map: &HashMap<u32, &str>,
        offset_secs: i64,
    ) {
        if !self.hero_card_id.is_empty() {
            self.hero = resolve_card_name(&self.hero_card_id, cards);
        }
        self.hero_base_name =
            resolve_hero_base_name(&self.hero_card_id, &self.hero, cards, dbf_map);
        if self.tribe == Tribe::Mixed && !self.final_board.is_empty() {
            self.tribe = infer_dominant_tribe(&self.final_board, &self.active_tribes, cards);
        }
        if !self.is_live && self.timestamp_secs > 0 {
            self.date_label = format_epoch_label_with_offset(self.timestamp_secs, offset_secs);
            self.compact_date_label = format_compact_match_date_with_offset(
                self.timestamp_secs,
                &self.date_label,
                offset_secs,
            );
        }
        self.search_haystack = build_search_haystack(
            &self.hero,
            &self.hero_base_name,
            self.tribe,
            &self.season_tag,
            &self.active_mechanic,
            &self.final_board,
            &self.friendly_mods,
            cards,
        );
        self.cards_enriched = true;
    }
}

impl MatchDetailEntry {
    pub fn from_storage_detail(detail: &StorageMatchDetail, cards: &[Card]) -> Self {
        let s = &detail.summary;
        let match_key = if s.session.is_empty() && s.match_number == 0 {
            normalize_match_key("db", u32::try_from(s.id.max(0)).unwrap_or(0))
        } else {
            normalize_match_key(&s.session, s.match_number)
        };
        let rounds = detail
            .rounds
            .iter()
            .map(|r| {
                let opp_id = r.opponent_hero.clone().unwrap_or_default();
                let opp_hero = if opp_id.is_empty() {
                    r.opponent_seat
                        .map_or_else(|| "Opponent".to_owned(), |seat| format!("Seat {seat}"))
                } else {
                    resolve_card_name(&opp_id, cards)
                };
                RoundEntry {
                    round: r.round,
                    opponent_hero_id: opp_id,
                    opponent_hero: opp_hero,
                    opponent_ghost: r.opponent_ghost,
                    opponent_tier: r.opponent_tier,
                    friendly_tier: r.friendly_tier,
                    friendly_hp: r.friendly_hp,
                    opponent_hp: r.opponent_hp,
                    predicted_win_pct: r.odds.as_ref().map(|o| o.win_pct),
                    predicted_tie_pct: r.odds.as_ref().map(|o| o.tie_pct),
                    predicted_loss_pct: r.odds.as_ref().map(|o| o.loss_pct),
                    predicted_lethal_pct: r.odds.as_ref().map(|o| o.lethal_pct),
                    predicted_death_pct: r.odds.as_ref().map(|o| o.death_pct),
                    predicted_avg_dmg_dealt: r.odds.as_ref().map(|o| o.avg_dmg_dealt),
                    predicted_avg_dmg_taken: r.odds.as_ref().map(|o| o.avg_dmg_taken),
                    first_attacker_win_pct: r.odds.as_ref().and_then(|o| o.first_attacker_win_pct),
                    second_attacker_win_pct: r
                        .odds
                        .as_ref()
                        .and_then(|o| o.second_attacker_win_pct),
                    pre_combat: r.odds.as_ref().is_some_and(|o| o.pre_combat),
                    partial_effects: r.odds.as_ref().map_or(0, |o| o.partial_effects),
                    omitted_summary: r
                        .odds
                        .as_ref()
                        .map(|o| o.omitted_summary.clone())
                        .unwrap_or_default(),
                    actual_damage: r.actual_damage,
                    friendly_hero_power: r.friendly_hero_power.clone(),
                    opponent_hero_power: r.opponent_hero_power.clone(),
                    order_audit: r.order_audit.clone(),
                    friendly_board: display_board_to_minions(&r.friendly_board),
                    opponent_board: display_board_to_minions(&r.opponent_board),
                    has_combat: r.has_combat,
                }
            })
            .collect();

        let mut seen_mods: HashSet<(bool, String)> = HashSet::new();
        let modifiers: Vec<MatchModifier> = detail
            .modifiers
            .iter()
            .filter(|m| !is_placeholder_modifier(&m.card_id))
            .filter(|m| {
                seen_mods.insert((matches!(m.side, CombatSide::Opposing), m.card_id.clone()))
            })
            .cloned()
            .collect();

        let decisions: Vec<MatchDecision> = detail
            .decisions
            .iter()
            .cloned()
            .filter_map(|mut d| {
                d.offered
                    .retain(|opt| !is_placeholder_modifier(&opt.card_id));
                d.chosen.retain(|cid| !is_placeholder_modifier(cid));
                if d.offered.is_empty() && d.chosen.is_empty() {
                    None
                } else {
                    Some(d)
                }
            })
            .collect();

        Self {
            db_id: s.id,
            match_key,
            rounds,
            decisions,
            modifiers,
            cards_enriched: !cards.is_empty(),
        }
    }

    pub fn from_match_record(rec: &MatchRecord) -> Self {
        Self {
            db_id: rec.db_id.unwrap_or(0),
            match_key: rec.match_key.clone(),
            rounds: rec.rounds.clone(),
            decisions: rec.decisions.clone(),
            modifiers: rec.modifiers.clone(),
            cards_enriched: true,
        }
    }

    pub fn re_enrich(&mut self, cards: &[Card]) {
        if cards.is_empty() {
            return;
        }
        for r in &mut self.rounds {
            if !r.opponent_hero_id.is_empty() {
                r.opponent_hero = resolve_card_name(&r.opponent_hero_id, cards);
            }
        }
        self.cards_enriched = true;
    }
}

pub fn fmt_match_meta(m: &MatchSummaryEntry) -> String {
    let lang = current_lang();
    let rds = match lang {
        crate::i18n::Language::En => {
            if m.rounds_count == 1 {
                "round"
            } else {
                "rounds"
            }
        }
        crate::i18n::Language::Ru => {
            ru_plural(u64::from(m.rounds_count), "раунд", "раунда", "раундов")
        }
    };
    let min_unit = tr(lang, "min", "мин");
    let total_secs = u32::from(m.duration_mins) * 60 + u32::from(m.duration_secs);
    let est_mins = if total_secs == 0 && m.rounds_count > 0 {
        ((m.rounds_count * 78) + 30) / 60
    } else {
        ((total_secs + 30) / 60).max(u32::from(m.rounds_count > 0))
    };
    if m.is_live {
        format!("{} · {} {rds}", m.mode.label(), m.rounds_count)
    } else {
        let date_part = m.compact_date_label.replace(" · ", " ");
        format!(
            "{} · {} {rds} · ~{est_mins} {min_unit} · {date_part}",
            m.mode.label(),
            m.rounds_count
        )
    }
}

pub fn placement_color(
    pal: crate::theme::Palette,
    mode: GameMode,
    placement: Option<u8>,
    is_incomplete: bool,
    is_live: bool,
) -> eframe::egui::Color32 {
    if is_live {
        return pal.accent_coral;
    }
    if is_incomplete {
        return pal.text_secondary;
    }
    match placement {
        Some(1) => pal.gold_accent,
        Some(pl) => {
            let top_half = match mode {
                GameMode::Solo => pl <= 4,
                GameMode::Duos => pl <= 2,
            };
            if top_half {
                pal.semantic_win
            } else {
                pal.semantic_loss
            }
        }
        None => pal.text_muted,
    }
}

/// Offline sample matches used ONLY when `--demo` / `--overlay-mockup` is passed.
pub fn demo_matches() -> Vec<MatchRecord> {
    let samples = [
        (
            1,
            GameMode::Solo,
            "TB_BaconShop_HERO_18",
            "Patches the Pirate",
            Some(1_u8),
            Tribe::Pirates,
            vec![
                demo_minion(1, "BG26_817", 74, 56, true, 4, &["CLEAVE", "WINDFURY"]),
                demo_minion(
                    2,
                    "BG34_765",
                    92,
                    64,
                    false,
                    6,
                    &["DIVINE_SHIELD", "BACON_RALLY"],
                ),
                demo_minion(3, "BG31_820", 48, 162, true, 6, &["TAUNT"]),
                demo_minion(4, "BG33_828", 44, 52, false, 5, &["DEATHRATTLE", "REBORN"]),
            ],
            "BG36",
            "trinkets",
            vec![("BG36_MagicItem_220", ModifierKind::TrinketLesser)],
        ),
        (
            2,
            GameMode::Solo,
            "BG20_HERO_283",
            "Galewing",
            Some(2_u8),
            Tribe::Dragons,
            vec![
                demo_minion(1, "BG27_017", 88, 72, true, 7, &["BACON_RALLY"]),
                demo_minion(2, "BG33_240", 62, 118, false, 6, &["DIVINE_SHIELD"]),
                demo_minion(3, "BG32_822", 54, 84, true, 5, &[]),
                demo_minion(4, "BG24_500", 32, 46, false, 3, &["TAUNT"]),
            ],
            "BG36",
            "trinkets",
            vec![("BG36_MagicItem_200", ModifierKind::TrinketLesser)],
        ),
        (
            3,
            GameMode::Duos,
            "TB_BaconShop_HERO_41",
            "Reno Jackson",
            Some(1_u8),
            Tribe::Undead,
            vec![
                demo_minion(1, "BG34_322", 64, 88, true, 5, &["TAUNT", "REBORN"]),
                demo_minion(2, "BG32_204", 38, 44, false, 5, &["DEATHRATTLE", "REBORN"]),
                demo_minion(3, "BG34_321", 52, 56, false, 6, &["CLEAVE"]),
                demo_minion(4, "BG25_354", 18, 34, true, 5, &[]),
            ],
            "BG36",
            "trinkets",
            vec![("BG36_MagicItem_214", ModifierKind::TrinketGreater)],
        ),
        (
            4,
            GameMode::Solo,
            "TB_BaconShop_HERO_49",
            "Millhouse Manastorm",
            Some(4_u8),
            Tribe::Elementals,
            vec![
                demo_minion(1, "BG36_245", 52, 74, true, 4, &["DIVINE_SHIELD"]),
                demo_minion(2, "BG29_813", 38, 54, false, 4, &["DIVINE_SHIELD"]),
                demo_minion(
                    3,
                    "BG21_015",
                    86,
                    124,
                    true,
                    2,
                    &["DIVINE_SHIELD", "REBORN"],
                ),
            ],
            "BG34",
            "timewarps",
            vec![("BG34_Chronum_101", ModifierKind::TimewarpPassive)],
        ),
    ];

    samples
        .into_iter()
        .map(
            |(idx, mode, hero_id, hero_name, placement, tribe, board, season, mechanic, mods)| {
                let opp_board = vec![
                    demo_minion(1, "BG34_322", 42, 60, false, 5, &["TAUNT"]),
                    demo_minion(2, "BG31_809", 36, 48, false, 4, &["DEATHRATTLE"]),
                    demo_minion(3, "BG26_817", 48, 42, false, 4, &["CLEAVE"]),
                ];
                let rounds = vec![
                    RoundEntry {
                        round: 8,
                        opponent_hero_id: "TB_BaconShop_HERO_58".to_owned(),
                        opponent_hero: "Malygos".to_owned(),
                        opponent_ghost: false,
                        opponent_tier: 4,
                        friendly_tier: 4,
                        friendly_hp: 31,
                        opponent_hp: 24,
                        predicted_win_pct: Some(58.4),
                        predicted_tie_pct: Some(14.2),
                        predicted_loss_pct: Some(27.4),
                        predicted_lethal_pct: None,
                        predicted_death_pct: None,
                        predicted_avg_dmg_dealt: None,
                        predicted_avg_dmg_taken: None,
                        first_attacker_win_pct: None,
                        second_attacker_win_pct: None,
                        pre_combat: true,
                        partial_effects: 0,
                        omitted_summary: String::new(),
                        actual_damage: Some(7),
                        friendly_hero_power: None,
                        opponent_hero_power: None,
                        order_audit: None,
                        friendly_board: board.clone(),
                        opponent_board: opp_board.clone(),
                        has_combat: false,
                    },
                    RoundEntry {
                        round: 11,
                        opponent_hero_id: "BG24_HERO_100".to_owned(),
                        opponent_hero: "Sire Denathrius".to_owned(),
                        opponent_ghost: false,
                        opponent_tier: 6,
                        friendly_tier: 6,
                        friendly_hp: 26,
                        opponent_hp: 15,
                        predicted_win_pct: Some(71.8),
                        predicted_tie_pct: Some(8.6),
                        predicted_loss_pct: Some(19.6),
                        predicted_lethal_pct: None,
                        predicted_death_pct: None,
                        predicted_avg_dmg_dealt: None,
                        predicted_avg_dmg_taken: None,
                        first_attacker_win_pct: None,
                        second_attacker_win_pct: None,
                        pre_combat: true,
                        partial_effects: 0,
                        omitted_summary: String::new(),
                        actual_damage: Some(15),
                        friendly_hero_power: None,
                        opponent_hero_power: None,
                        order_audit: None,
                        friendly_board: board.clone(),
                        opponent_board: opp_board,
                        has_combat: false,
                    },
                ];
                let modifiers = mods
                    .into_iter()
                    .map(|(cid, kind)| MatchModifier {
                        side: CombatSide::Friendly,
                        kind,
                        card_id: cid.to_owned(),
                        acquired_turn: 6,
                    })
                    .collect();
                MatchRecord {
                    is_live: false,
                    match_key: format!("demo#{idx}"),
                    db_id: None,
                    timestamp_secs: 1_764_000_000 - i64::from(idx) * 3_600,
                    date_label: format!("Demo #{idx}"),
                    mode,
                    hero_card_id: hero_id.to_owned(),
                    hero: hero_name.to_owned(),
                    placement,
                    is_incomplete: false,
                    incomplete_reason: None,
                    mmr_after: Some(8120 - u32::try_from(idx).unwrap_or(0) * 25),
                    mmr_delta: Some(match placement {
                        Some(1) => 98,
                        Some(2) => 62,
                        Some(4) => 8,
                        _ => -34,
                    }),
                    tribe,
                    duration_mins: 22 + idx as u16,
                    duration_secs: 18,
                    final_board: board,
                    rounds,
                    hs_build: if season == "BG36" { 236_001 } else { 234_001 },
                    season_tag: season.to_owned(),
                    active_mechanic: mechanic.to_owned(),
                    decisions: Vec::new(),
                    modifiers,
                }
            },
        )
        .collect()
}

fn demo_minion(
    pos: u8,
    card_id: &str,
    atk: i32,
    hp: i32,
    golden: bool,
    tier: u8,
    keywords: &[&str],
) -> Minion {
    Minion {
        entity_id: u32::from(pos),
        position: pos,
        card_id: Some(if golden {
            format!("{card_id}_G")
        } else {
            card_id.to_owned()
        }),
        attack: Some(atk),
        health: Some(hp),
        keywords: keywords.iter().map(|s| (*s).to_owned()).collect(),
        golden: Some(golden),
        tavern_tier: Some(tier),
        enchantments: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlay_state_maps_tribes_tier_history_and_board() {
        let mut snap: Snapshot = serde_json::from_value(serde_json::json!({
            "match_number": 1,
            "mode": "solo",
            "phase": "combat",
            "round": 5,
            "local_seat": 1,
            "local_hero": "TB_BaconShop_HERO_18",
            "observed_placement": null,
            "next_opponent_seat": 2,
            "reported_timeout_seconds": null,
            "friendly": [],
            "lobby_heroes": [
                {
                    "entity_id": 10,
                    "card_id": "TB_BaconShop_HERO_18",
                    "tavern_tier": 4,
                    "leaderboard_place": 2,
                    "triples": 1,
                    "health": 32,
                    "last_seen_round": 5
                },
                {
                    "entity_id": 20,
                    "card_id": "TB_BaconShop_HERO_49",
                    "tavern_tier": 4,
                    "leaderboard_place": 1,
                    "triples": 0,
                    "health": 35,
                    "last_seen_round": 4
                }
            ],
            "fights": [
                {
                    "round": 4,
                    "clock": "12:00:00",
                    "expected_opponent_seat": 2,
                    "observed_opponent_seat": 2,
                    "observed_opponent_hero": "TB_BaconShop_HERO_49",
                    "observed_ghost": false,
                    "friendly": [],
                    "opposing": [
                        {
                            "entity_id": 1,
                            "card_id": "BG21_015",
                            "position": 1,
                            "attack": 12,
                            "health": 14,
                            "keywords": ["DIVINE_SHIELD"],
                            "golden": false
                        }
                    ]
                }
            ],
            "triples": [
                {
                    "round": 5,
                    "hero": "TB_BaconShop_HERO_18",
                    "entity_id": 10,
                    "tavern_tier": 3,
                    "increase": 1
                }
            ],
            "upgrades": [
                {
                    "round": 2,
                    "entity_id": 10,
                    "hero": "TB_BaconShop_HERO_18",
                    "from_tier": 1,
                    "to_tier": 2
                }
            ],
            "actions": [],
            "scaling": {},
            "active_tribes": ["DRAGON", "PIRATE"],
            "tier7_active": true
        }))
        .expect("valid snapshot json");
        snap.friendly
            .push(demo_minion(1, "BG26_817", 10, 10, false, 4, &[]));

        let overlay = snapshot_to_overlay_state(&snap, &[], CombatOdds::default());
        assert_eq!(overlay.phase, OverlayPhase::Combat);
        assert_eq!(overlay.turn, 5);
        assert!(overlay.tier7_active);
        assert_eq!(
            overlay.active_tribes,
            vec![CardTypeFilter::Dragons, CardTypeFilter::Pirates]
        );
        assert_eq!(overlay.leaderboard.len(), 2);
        assert!(overlay.leaderboard[0].is_next_opponent);
        assert_eq!(overlay.leaderboard[0].turns_ago, Some(1));
        assert_eq!(overlay.leaderboard[0].board.len(), 1);
        assert!(overlay.leaderboard[1].is_local);
        assert_eq!(
            overlay.leaderboard[1].tier_history[1].map(|t| t.reached_turn),
            Some(2)
        );
        assert_eq!(
            overlay.leaderboard[1].tier_history[2].map(|t| t.triples),
            Some(1)
        );
    }

    #[test]
    fn overlay_leaderboard_uses_visual_place_during_combat_animation_lag() {
        let mut snap: Snapshot = serde_json::from_value(serde_json::json!({
            "match_number": 7,
            "mode": "solo",
            "phase": "recruit",
            "visual_phase": "combat",
            "round": 11,
            "local_seat": 1,
            "local_hero": "TB_BaconShop_HERO_ KelThuzad",
            "observed_placement": null,
            "next_opponent_seat": 2,
            "reported_timeout_seconds": null,
            "friendly": [],
            "lobby_heroes": [
                {
                    "entity_id": 10,
                    "card_id": "TB_BaconShop_HERO_ KelThuzad",
                    "tavern_tier": 6,
                    "leaderboard_place": 4,
                    "visual_leaderboard_place": 2,
                    "triples": 0,
                    "health": 20,
                    "last_seen_round": null
                },
                {
                    "entity_id": 20,
                    "card_id": "BG31_HERO_802",
                    "tavern_tier": 6,
                    "leaderboard_place": 2,
                    "visual_leaderboard_place": 4,
                    "triples": 0,
                    "health": 16,
                    "last_seen_round": 8
                }
            ],
            "fights": [],
            "triples": [],
            "upgrades": [],
            "actions": [],
            "scaling": {},
            "active_tribes": [],
            "tier7_active": false
        }))
        .expect("valid snapshot json");

        let during_lag = snapshot_to_overlay_state(&snap, &[], CombatOdds::default());
        assert_eq!(during_lag.phase, OverlayPhase::Combat);
        assert_eq!(
            during_lag.leaderboard[0].hero_id,
            "TB_BaconShop_HERO_ KelThuzad"
        );
        assert_eq!(during_lag.leaderboard[0].place, 2);
        assert_eq!(during_lag.leaderboard[1].hero_id, "BG31_HERO_802");
        assert_eq!(during_lag.leaderboard[1].place, 4);

        for hero in &mut snap.lobby_heroes {
            hero.visual_leaderboard_place = None;
        }
        snap.visual_phase = Some(Phase::Recruit);
        let caught_up = snapshot_to_overlay_state(&snap, &[], CombatOdds::default());
        assert_eq!(caught_up.phase, OverlayPhase::Recruit);
        assert_eq!(caught_up.leaderboard[0].hero_id, "BG31_HERO_802");
        assert_eq!(caught_up.leaderboard[0].place, 2);
        assert_eq!(
            caught_up.leaderboard[1].hero_id,
            "TB_BaconShop_HERO_ KelThuzad"
        );
        assert_eq!(caught_up.leaderboard[1].place, 4);
    }

    #[test]
    fn build_scenario_normalizes_boards_without_errors() {
        let friendly = vec![demo_minion(3, "BG26_817", 12, 10, false, 4, &["CLEAVE"])];
        let opponent = vec![demo_minion(
            9,
            "BG21_015",
            8,
            8,
            false,
            2,
            &["DIVINE_SHIELD"],
        )];
        let scenario =
            build_scenario_from_ui(&friendly, &opponent, 4, 3, 28, 25, 10, &[], &[], &[]);
        assert_eq!(scenario.friendly.minions.len(), 1);
        assert_eq!(scenario.opponent.minions.len(), 1);
        assert_eq!(scenario.damage_cap, Some(10));
    }

    #[test]
    fn normalize_match_key_unifies_windows_prefixes_and_slashes() {
        let a = normalize_match_key(r"\\?\C:\Program Files (x86)\Hearthstone\Logs\Power.log", 3);
        let b = normalize_match_key("c:/program files (x86)/hearthstone/logs/power.log/", 3);
        assert_eq!(a, b);
        assert!(a.ends_with("#3"));
    }

    #[test]
    fn deduplicate_matches_suppresses_live_when_finished_and_suppresses_in_progress_history() {
        let mut base = demo_matches().into_iter().next().expect("demo match");
        base.match_key = normalize_match_key("C:/Logs/Power.log", 2);
        base.db_id = Some(42);

        // Case 1: finished match in history supersedes live
        let mut live_finished = base.clone();
        live_finished.is_live = true;
        live_finished.placement = None;

        let mut saved_finished = base.clone();
        saved_finished.is_live = false;
        saved_finished.placement = Some(1);

        let res1 = deduplicate_matches(Some(&live_finished), std::slice::from_ref(&saved_finished));
        assert_eq!(res1.len(), 1);
        assert!(!res1[0].is_live);
        assert_eq!(res1[0].placement, Some(1));

        // Case 2: in-progress saved match appears once as LIVE
        let mut saved_in_progress = base.clone();
        saved_in_progress.is_live = false;
        saved_in_progress.placement = None;

        let history = [saved_in_progress];
        let res2 = deduplicate_matches(Some(&live_finished), &history);
        assert_eq!(res2.len(), 1);
        assert!(res2[0].is_live);
    }

    #[test]
    fn build_match_record_strips_placeholder_trinkets_and_deduplicates_modifiers() {
        let snap: Snapshot = serde_json::from_value(serde_json::json!({
            "match_number": 7,
            "mode": "solo",
            "phase": "recruit",
            "round": 6,
            "local_seat": 1,
            "local_hero": "BG26_HERO_104_SKIN_A",
            "observed_placement": null,
            "next_opponent_seat": null,
            "reported_timeout_seconds": null,
            "friendly": [],
            "lobby_heroes": [],
            "fights": [],
            "triples": [],
            "upgrades": [],
            "actions": [],
            "scaling": {},
            "modifiers": [
                {
                    "side": "friendly",
                    "kind": "trinket_lesser",
                    "card_id": "BG30_Trinket_1st",
                    "acquired_turn": 1
                },
                {
                    "side": "friendly",
                    "kind": "trinket_greater",
                    "card_id": "BG30_Trinket_2nd",
                    "acquired_turn": 1
                },
                {
                    "side": "friendly",
                    "kind": "trinket_lesser",
                    "card_id": "BG30_MagicItem_707",
                    "acquired_turn": 6
                },
                {
                    "side": "friendly",
                    "kind": "trinket_lesser",
                    "card_id": "BG30_MagicItem_707",
                    "acquired_turn": 6
                }
            ]
        }))
        .expect("valid snapshot");

        let rec = snapshot_to_live_record_with_session(&snap, &[], "C:/Logs/Power.log");
        assert_eq!(rec.modifiers.len(), 1);
        assert_eq!(rec.modifiers[0].card_id, "BG30_MagicItem_707");
    }

    #[allow(clippy::too_many_arguments)]
    fn make_audit_round(
        round: u32,
        friendly_hp: u16,
        actual_damage: Option<i16>,
        played_avg_dmg_taken: f32,
        best_avg_dmg_taken: f32,
        played_death_pct: f32,
        best_death_pct: f32,
        played_rank: u32,
        unique_perms: u32,
    ) -> RoundEntry {
        RoundEntry {
            round,
            opponent_hero_id: "TB_BaconShop_HERO_58".to_owned(),
            opponent_hero: "Malygos".to_owned(),
            opponent_ghost: false,
            opponent_tier: 5,
            friendly_tier: 5,
            friendly_hp,
            opponent_hp: 20,
            predicted_win_pct: Some(45.0),
            predicted_tie_pct: Some(10.0),
            predicted_loss_pct: Some(45.0),
            predicted_lethal_pct: Some(played_death_pct),
            predicted_death_pct: Some(played_death_pct),
            predicted_avg_dmg_dealt: None,
            predicted_avg_dmg_taken: None,
            first_attacker_win_pct: Some(52.0),
            second_attacker_win_pct: Some(38.0),
            pre_combat: true,
            partial_effects: 0,
            omitted_summary: String::new(),
            actual_damage,
            friendly_hero_power: None,
            opponent_hero_power: None,
            order_audit: Some(RoundOrderAuditRow {
                round,
                played_order: vec![0, 1, 2],
                best_order: vec![1, 0, 2],
                played_win_pct: 45.0,
                best_win_pct: 58.0,
                played_death_pct,
                best_death_pct,
                played_avg_dmg_taken,
                best_avg_dmg_taken,
                played_rank,
                unique_perms,
            }),
            friendly_board: Vec::new(),
            opponent_board: Vec::new(),
            has_combat: false,
        }
    }

    #[test]
    fn order_lul_ignores_noise_floor_under_one_dmg() {
        let mut m = demo_matches().into_iter().next().expect("demo match");
        m.placement = Some(5);
        m.rounds = vec![
            make_audit_round(7, 25, Some(-5), 3.4, 2.6, 0.0, 0.0, 2, 24),
            make_audit_round(8, 20, Some(-4), 3.9, 3.0, 5.0, 0.0, 3, 24),
            make_audit_round(9, 10, Some(-10), 6.2, 5.3, 18.0, 2.0, 4, 120),
        ];
        assert!(evaluate_order_lul(&m).is_none());
    }

    #[test]
    fn order_lul_flags_cumulative_leak_and_formats_receipt() {
        let mut m = demo_matches().into_iter().next().expect("demo match");
        m.placement = Some(6);
        m.rounds = vec![
            make_audit_round(8, 22, Some(-6), 4.0, 1.5, 0.0, 0.0, 12, 120),
            make_audit_round(9, 16, Some(-6), 3.5, 2.8, 0.0, 0.0, 2, 24), // 0.7 < 1.0 noise floor
            make_audit_round(10, 10, Some(-12), 7.8, 3.2, 15.0, 5.0, 1245, 5040),
        ];
        let verdict = evaluate_order_lul(&m).expect("expected cumulative leak verdict");
        assert!((verdict.total_leaked_ev - 7.1).abs() < 0.01);
        assert_eq!(verdict.leaked_rounds, 2);
        assert_eq!(verdict.final_dmg_taken, 12);
        assert_eq!(verdict.worst_round, 10);
        assert_eq!(verdict.worst_played_rank, 1245);
        assert_eq!(verdict.worst_unique_perms, 5040);
        assert!(!verdict.lethal_round_throw);
        assert_eq!(
            verdict.receipt,
            "Leaked 7.1 avg dmg across 2 rounds (died to -12) · Worst: R10 (-4.6 dmg, #1,245 / 5,040)"
        );
    }

    #[test]
    fn order_lul_flags_lethal_round_throw_and_skips_first_place() {
        let mut m = demo_matches().into_iter().next().expect("demo match");
        m.placement = Some(1);
        m.rounds = vec![make_audit_round(
            12,
            8,
            Some(-15),
            9.0,
            4.0,
            42.0,
            18.0,
            84,
            720,
        )];
        assert!(evaluate_order_lul(&m).is_none());

        m.placement = Some(2);
        let verdict = evaluate_order_lul(&m).expect("expected lethal throw verdict");
        assert!(verdict.lethal_round_throw);
        assert_eq!(verdict.leaked_rounds, 1);
        assert_eq!(
            verdict.receipt,
            "Leaked 5.0 avg dmg across 1 round (died to -15) · Worst: R12 (-5.0 dmg, #84 / 720)"
        );
    }

    #[test]
    fn evaluate_bg_counters_covers_all_17_hdt_counters_and_visibility_gates() {
        use bg_state_engine::BoardCounterEntity;

        let empty = LiveBgCounterState::default();
        assert!(evaluate_bg_counters(&empty, &[]).is_empty());

        let hidden_only = LiveBgCounterState {
            in_bg_match: true,
            blood_gem_bonus: (2, 2), // +3/+3 without Quilboar -> hidden (threshold > 3)
            tavern_spells_buff: (1, 1), // hidden (threshold > 1)
            elemental_tavern_buff: (1, 1), // hidden (threshold > 1)
            undead_buff: (12, 0),    // hidden without Undead on board
            beetle_bonus: (5, 5),    // hidden without Beetle card on board
            automaton_summons: 3,    // hidden without Automaton source on board
            eternal_knight_deaths: 4, // hidden without Eternal Summoner on board
            deity_stats: (10, 10),   // hidden (< 25 and < 3 Aberrations)
            naga_spells_played: 5,   // hidden without Naga spell scaler on board
            ..Default::default()
        };
        assert!(evaluate_bg_counters(&hidden_only, &[]).is_empty());

        let full = LiveBgCounterState {
            in_bg_match: true,
            choice_open: false,
            blood_gem_bonus: (3, 3),           // +4 / +4 (> 3)
            blood_gem_barrage: (2, 1),         // +2 / +1
            tavern_spells_buff: (8, 8),        // +8 / +8
            elemental_tavern_buff: (4, 6),     // +4 / +6
            elemental_extra_stats: (3, 3),     // +3 / +3
            random_tavern_minion_buff: (2, 2), // +2 / +2
            undead_buff: (9, 0),               // +9
            beetle_bonus: (6, 8),              // 7 / 9
            automaton_summons: 3,              // 12 / 10
            eternal_knight_deaths: 4,          // 8 / 6
            deity_stats: (30, 32),             // 30 / 32
            deity_dbf_id: None,
            gold_next_turn_sure: 1,
            overconfidence_count: 1,
            accordotron_gold: 2,          // +3 (+6)
            free_refreshes: 2,            // 2
            demon_fodder_next_refresh: 3, // 3
            naga_spells_played: 7,        // 3 (1/3)
            volumizer_buff: (5, 5),       // +5 / +5
            whelp_buff: (3, 4),           // +3 / +4
            board_entities: vec![
                BoardCounterEntity {
                    card_id: "BG25_011".into(),
                    is_minion: true,
                    live_race: Some("UNDEAD".into()),
                },
                BoardCounterEntity {
                    card_id: "BG31_808".into(),
                    is_minion: true,
                    live_race: Some("BEAST".into()),
                },
                BoardCounterEntity {
                    card_id: "BG32_172_G".into(),
                    is_minion: true,
                    live_race: Some("MECHANICAL".into()),
                },
                BoardCounterEntity {
                    card_id: "BG25_009".into(),
                    is_minion: true,
                    live_race: Some("UNDEAD".into()),
                },
                BoardCounterEntity {
                    card_id: "BG31_924".into(),
                    is_minion: true,
                    live_race: Some("NAGA".into()),
                },
            ],
            hand_card_ids: Vec::new(),
            ..Default::default()
        };
        let evaluated = evaluate_bg_counters(&full, &[]);
        assert_eq!(evaluated.len(), 17);
        let find = |id: &str| {
            evaluated
                .iter()
                .find(|c| c.id == id)
                .map(|c| c.value.as_str())
                .unwrap_or("")
        };
        assert_eq!(find("blood_gem"), "+4 / +4");
        assert_eq!(find("blood_gem_barrage"), "+2 / +1");
        assert_eq!(find("tavern_spells_buff"), "+8 / +8");
        assert_eq!(find("elemental_tavern_buff"), "+4 / +6");
        assert_eq!(find("elemental_extra_stats"), "+3 / +3");
        assert_eq!(find("random_tavern_minion_buff"), "+2 / +2");
        assert_eq!(find("undead_buff"), "+9");
        assert_eq!(find("beetles_size"), "7 / 9");
        assert_eq!(find("ancestral_automaton"), "12 / 10");
        assert_eq!(find("eternal_knight"), "8 / 6");
        assert_eq!(find("deity_size"), "30 / 32");
        assert_eq!(find("gold_next_turn"), "+3 (+6)");
        assert_eq!(find("free_refresh"), "2");
        assert_eq!(find("next_refresh_demon_fodder"), "3");
        assert_eq!(find("spells_played_for_nagas"), "3 (1/3)");
        assert_eq!(find("volumizer_buff"), "+5 / +5");
        assert_eq!(find("whelp_stats_buff"), "+3 / +4");
    }

    #[test]
    fn history_store_inserts_saved_match_without_reload() {
        let mut store = HistoryStore::default();
        let dbf = HashMap::new();
        let mk = |id: i64, ts: i64| -> Arc<MatchSummaryEntry> {
            Arc::new(MatchSummaryEntry::from_storage_row(
                &MatchSummaryRow {
                    id,
                    imported_at: ts,
                    session: "s".to_owned(),
                    match_number: id as u32,
                    mode: "GT_BATTLEGROUNDS".to_owned(),
                    rounds: 10,
                    hero_card: Some("TB_BaconShop_HERO_18".to_owned()),
                    observed_placement: Some(2),
                    hs_build: 237_001,
                    season_tag: "BG37".to_owned(),
                    active_mechanic: "timewarps".to_owned(),
                    duration_secs: Some(900),
                    tribe: None,
                    final_board: Vec::new(),
                    friendly_mods: Vec::new(),
                    timewarp_tiers: Vec::new(),
                    active_tribes: Vec::new(),
                    rounds_simulated: 0,
                    luck: None,
                    order_ev: None,
                    order_lul_receipt: None,
                    v7: 1,
                },
                &[],
                &dbf,
                0,
            ))
        };

        let initial: Vec<Arc<MatchSummaryEntry>> =
            (1..=100).map(|i| mk(i, 1_795_000_000 + i * 100)).collect();
        store.set_all(initial);
        let rev_after_set = store.rev();
        assert_eq!(store.entries().len(), 100);

        // Insert a brand-new newest match without triggering any full reload.
        store.upsert(mk(101, 1_795_999_999));
        assert_eq!(store.rev(), rev_after_set + 1);
        assert_eq!(store.entries().len(), 101);
        assert_eq!(store.entries()[0].db_id, Some(101));

        // Updating an existing match replaces in place and bumps rev without adding duplicates.
        let mut updated_101 = (*store.entries()[0]).clone();
        updated_101.rounds_simulated = 6;
        store.upsert(Arc::new(updated_101));
        assert_eq!(store.rev(), rev_after_set + 2);
        assert_eq!(store.entries().len(), 101);
        assert_eq!(store.entries()[0].rounds_simulated, 6);
    }

    #[test]
    fn hero_skin_summaries_and_details_re_enrich_when_cards_arrive_late() {
        let mk_hero_card =
            |id: &str, dbf_id: u32, name: &str, hero_dbf_id: Option<u32>| bg_card_db::Card {
                id: id.to_owned(),
                dbf_id,
                name: name.to_owned(),
                kind: "HERO".to_owned(),
                tier: None,
                attack: None,
                health: Some(30),
                cost: None,
                pool_minion: false,
                pool_spell: false,
                duos_exclusive: false,
                buddy: false,
                hero_dbf_id,
                normal_dbf_id: None,
                golden_dbf_id: None,
                races: Vec::new(),
                mechanics: Vec::new(),
            };
        let mut cards = vec![
            mk_hero_card("TB_BaconShop_HERO_41", 60212, "Reno Jackson", None),
            mk_hero_card("TB_BaconShop_HERO_42", 60213, "Elise Starseeker", None),
            mk_hero_card("TB_BaconShop_HERO_43", 60214, "Dinotamer Brann", None),
            mk_hero_card("BG24_HERO_100", 92960, "Sire Denathrius", None),
            mk_hero_card(
                "TB_BaconShop_HERO_42_SKIN_D",
                89702,
                "Magic Guardian Elise",
                Some(60213),
            ),
            mk_hero_card(
                "TB_BaconShop_HERO_43_SKIN_A",
                78751,
                "Orgrimmar Grunt Brann",
                Some(60214),
            ),
            mk_hero_card(
                "BG24_HERO_100_SKIN_E",
                117884,
                "Boss Denathrius",
                Some(92960),
            ),
        ];
        cards.sort_by(|a, b| a.id.cmp(&b.id));

        assert_eq!(
            super::resolve_card_name("BG24_HERO_100_SKIN_Z", &cards),
            "Sire Denathrius"
        );

        let empty_dbf = HashMap::new();
        let skins = [
            (1_i64, "TB_BaconShop_HERO_42_SKIN_D", "Elise Starseeker"),
            (2_i64, "TB_BaconShop_HERO_43_SKIN_A", "Dinotamer Brann"),
            (3_i64, "TB_BaconShop_HERO_41_SKIN_F", "Reno Jackson"),
            (4_i64, "TB_BaconShop_HERO_41_SKIN_E", "Reno Jackson"),
            (5_i64, "BG24_HERO_100_SKIN_E", "Sire Denathrius"),
        ];
        let initial: Vec<Arc<MatchSummaryEntry>> = skins
            .iter()
            .map(|(id, cid, _)| {
                let entry = MatchSummaryEntry::from_storage_row(
                    &MatchSummaryRow {
                        id: *id,
                        imported_at: 1_795_000_000 + *id,
                        session: "late".to_owned(),
                        match_number: *id as u32,
                        mode: "GT_BATTLEGROUNDS".to_owned(),
                        rounds: 12,
                        hero_card: Some((*cid).to_owned()),
                        observed_placement: Some(3),
                        hs_build: 237_001,
                        season_tag: "BG37".to_owned(),
                        active_mechanic: "timewarps".to_owned(),
                        duration_secs: Some(900),
                        tribe: None,
                        final_board: Vec::new(),
                        friendly_mods: Vec::new(),
                        timewarp_tiers: Vec::new(),
                        active_tribes: Vec::new(),
                        rounds_simulated: 0,
                        luck: None,
                        order_ev: None,
                        order_lul_receipt: None,
                        v7: 1,
                    },
                    &[],
                    &empty_dbf,
                    0,
                );
                assert!(!entry.cards_enriched);
                assert_eq!(entry.hero_base_name, *cid);
                Arc::new(entry)
            })
            .collect();

        let mut store = HistoryStore::default();
        store.set_all(initial);
        let detail = MatchDetailEntry::from_storage_detail(
            &bg_storage::MatchDetail {
                summary: MatchSummaryRow {
                    id: 1,
                    imported_at: 1_795_000_001,
                    session: "late".to_owned(),
                    match_number: 1,
                    mode: "GT_BATTLEGROUNDS".to_owned(),
                    rounds: 1,
                    hero_card: Some("TB_BaconShop_HERO_42_SKIN_D".to_owned()),
                    observed_placement: Some(3),
                    hs_build: 237_001,
                    season_tag: "BG37".to_owned(),
                    active_mechanic: "timewarps".to_owned(),
                    duration_secs: Some(900),
                    tribe: None,
                    final_board: Vec::new(),
                    friendly_mods: Vec::new(),
                    timewarp_tiers: Vec::new(),
                    active_tribes: Vec::new(),
                    rounds_simulated: 0,
                    luck: None,
                    order_ev: None,
                    order_lul_receipt: None,
                    v7: 1,
                },
                rounds: vec![bg_storage::MatchRoundRow {
                    round: 1,
                    opponent_hero: Some("BG24_HERO_100_SKIN_E".to_owned()),
                    opponent_seat: Some(2),
                    opponent_ghost: false,
                    friendly_tier: 1,
                    opponent_tier: 1,
                    friendly_hp: 30,
                    opponent_hp: 30,
                    actual_damage: None,
                    friendly_hero_power: None,
                    opponent_hero_power: None,
                    friendly_board: Vec::new(),
                    opponent_board: Vec::new(),
                    has_combat: true,
                    odds: None,
                    order_audit: None,
                }],
                decisions: Vec::new(),
                modifiers: Vec::new(),
            },
            &[],
        );
        assert!(!detail.cards_enriched);
        assert_eq!(detail.rounds[0].opponent_hero, "BG24_HERO_100_SKIN_E");
        store.put_detail(1, Arc::new(detail));

        let rev_before = store.rev();
        let detail_rev_before = store.detail_rev();
        store.re_enrich(&cards);

        assert_eq!(store.rev(), rev_before + 1);
        assert_eq!(store.detail_rev(), detail_rev_before + 1);
        for (id, _, expected_base) in skins {
            let entry = store
                .entries()
                .iter()
                .find(|e| e.db_id == Some(id))
                .expect("summary present");
            assert!(entry.cards_enriched);
            assert_eq!(entry.hero_base_name, expected_base);
        }
        let enriched_detail = store.peek_detail(1).expect("detail cached");
        assert!(enriched_detail.cards_enriched);
        assert_eq!(enriched_detail.rounds[0].opponent_hero, "Boss Denathrius");

        // Second re_enrich call is a no-op because all items are marked cards_enriched.
        store.re_enrich(&cards);
        assert_eq!(store.rev(), rev_before + 1);
        assert_eq!(store.detail_rev(), detail_rev_before + 1);
    }

    #[test]
    fn patch_detail_odds_updates_win_tie_loss_lethal_and_death() {
        let mut store = HistoryStore::default();
        let summary = MatchSummaryRow {
            id: 7,
            imported_at: 1_795_000_001,
            session: "s".to_owned(),
            match_number: 1,
            mode: "GT_BATTLEGROUNDS".to_owned(),
            rounds: 1,
            hero_card: Some("BG24_HERO_100".to_owned()),
            observed_placement: Some(2),
            hs_build: 237_001,
            season_tag: "BG37".to_owned(),
            active_mechanic: "trinkets".to_owned(),
            duration_secs: Some(900),
            tribe: None,
            final_board: Vec::new(),
            friendly_mods: Vec::new(),
            timewarp_tiers: Vec::new(),
            active_tribes: Vec::new(),
            rounds_simulated: 0,
            luck: None,
            order_ev: None,
            order_lul_receipt: None,
            v7: 1,
        };
        let detail = MatchDetailEntry::from_storage_detail(
            &bg_storage::MatchDetail {
                summary: summary.clone(),
                rounds: vec![bg_storage::MatchRoundRow {
                    round: 14,
                    opponent_hero: Some("BG36_HERO_101".to_owned()),
                    opponent_seat: Some(2),
                    opponent_ghost: false,
                    friendly_tier: 6,
                    opponent_tier: 6,
                    friendly_hp: 14,
                    opponent_hp: 19,
                    actual_damage: Some(-14),
                    friendly_hero_power: None,
                    opponent_hero_power: None,
                    friendly_board: Vec::new(),
                    opponent_board: Vec::new(),
                    has_combat: true,
                    odds: None,
                    order_audit: None,
                }],
                decisions: Vec::new(),
                modifiers: Vec::new(),
            },
            &[],
        );
        let key = detail.match_key.clone();
        store.put_detail(7, Arc::new(detail));

        let all_done = store.patch_detail_odds(
            &key,
            14,
            7.85,
            9.05,
            83.10,
            2.28,
            5.35,
            16.0,
            10.7,
            Some(10.0),
            Some(5.0),
            true,
            0,
            "",
        );
        assert!(all_done);
        let updated = store.peek_detail(7).expect("updated detail");
        assert_eq!(updated.rounds[0].predicted_win_pct, Some(7.85));
        assert_eq!(updated.rounds[0].predicted_tie_pct, Some(9.05));
        assert_eq!(updated.rounds[0].predicted_loss_pct, Some(83.10));
        assert_eq!(updated.rounds[0].predicted_lethal_pct, Some(2.28));
        assert_eq!(updated.rounds[0].predicted_death_pct, Some(5.35));
        assert_eq!(updated.rounds[0].predicted_avg_dmg_dealt, Some(16.0));
        assert_eq!(updated.rounds[0].predicted_avg_dmg_taken, Some(10.7));
    }

    #[test]
    fn placeholder_hero_resolves_to_choosing_hero_in_both_languages() {
        let cards = vec![Card {
            id: PLACEHOLDER_HERO_ID.to_owned(),
            dbf_id: 99999,
            name: "BaconPHhero".to_owned(),
            kind: "HERO".to_owned(),
            tier: None,
            attack: None,
            health: Some(30),
            cost: None,
            pool_minion: false,
            pool_spell: false,
            duos_exclusive: false,
            buddy: false,
            hero_dbf_id: None,
            normal_dbf_id: None,
            golden_dbf_id: None,
            races: Vec::new(),
            mechanics: Vec::new(),
        }];

        assert_eq!(
            resolve_card_name_for(PLACEHOLDER_HERO_ID, &cards, crate::i18n::Language::En),
            "Choosing hero…"
        );
        assert_eq!(
            resolve_card_name_for("BaconPHhero", &[], crate::i18n::Language::En),
            "Choosing hero…"
        );
        assert_eq!(
            resolve_card_name_for(PLACEHOLDER_HERO_ID, &cards, crate::i18n::Language::Ru),
            "Выбор героя…"
        );
        assert_eq!(
            resolve_card_name_for("BaconPHhero", &[], crate::i18n::Language::Ru),
            "Выбор героя…"
        );
    }

    #[test]
    fn last_opponent_visibility_detects_static_and_catalog_cards_across_zones() {
        let texts = HashMap::from([(
            "BG37_NEW_COPY".to_owned(),
            "<b>Discover</b> a minion from your last\u{a0}opponent's warband.".to_owned(),
        )]);
        let dynamic_ids = collect_last_opponent_card_ids(&texts);

        assert!(is_last_opponent_card("TB_BaconShop_HP_077", &dynamic_ids));
        assert!(is_last_opponent_card("BGS_043", &dynamic_ids));
        assert!(is_last_opponent_card("BG30_800", &dynamic_ids));
        assert!(is_last_opponent_card("BG37_NEW_COPY", &dynamic_ids));
        assert!(!is_last_opponent_card("BG21_015", &dynamic_ids));

        let empty = LiveBgCounterState {
            in_bg_match: true,
            ..Default::default()
        };
        assert!(!has_last_opponent_card_visible(&empty, &dynamic_ids));

        let with_tess = LiveBgCounterState {
            local_hero_power_card_id: Some("TB_BaconShop_HP_077".to_owned()),
            ..empty.clone()
        };
        assert!(has_last_opponent_card_visible(&with_tess, &dynamic_ids));

        let with_shop = LiveBgCounterState {
            shop_card_ids: vec!["BG37_NEW_COPY".to_owned()],
            ..empty.clone()
        };
        assert!(has_last_opponent_card_visible(&with_shop, &dynamic_ids));

        let with_choice = LiveBgCounterState {
            choice_card_ids: vec!["BG30_800".to_owned()],
            ..empty
        };
        assert!(has_last_opponent_card_visible(&with_choice, &dynamic_ids));
    }

    #[test]
    fn snapshot_to_overlay_state_keeps_hovered_slot_aligned_after_mid_recruit_place_swap() {
        let mut tracker = bg_state_engine::Tracker::default();
        for line in [
            "D 18:08:30.0000000 GameState.DebugPrintPower() - CREATE_GAME",
            "D 18:08:30.0000001 GameState.DebugPrintPower() - GameEntity EntityID=1",
            "D 18:08:30.0000002 GameState.DebugPrintPower() - Player EntityID=2 PlayerID=6",
            "D 18:08:30.0000003 GameState.DebugPrintPower() - Player EntityID=3 PlayerID=14",
            "D 18:08:30.0000004 GameState.DebugPrintGame() - GameType=GT_BATTLEGROUNDS",
            "D 18:08:30.0000005 GameState.DebugPrintGame() - PlayerID=6, PlayerName=Local",
            "D 18:08:36.6932686 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=TURN value=25",
            "D 18:08:36.6932687 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=91 CardID=BG36_HERO_105",
            "D 18:08:36.6932688 GameState.DebugPrintPower() -     tag=CARDTYPE value=HERO",
            "D 18:08:36.6932689 GameState.DebugPrintPower() -     tag=CONTROLLER value=6",
            "D 18:08:36.6932690 GameState.DebugPrintPower() -     tag=ZONE value=PLAY",
            "D 18:08:36.6932691 GameState.DebugPrintPower() -     tag=PLAYER_LEADERBOARD_PLACE value=1",
            "D 18:08:36.6932692 GameState.DebugPrintPower() - TAG_CHANGE Entity=2 tag=HERO_ENTITY value=91",
            "D 18:08:36.6932693 GameState.DebugPrintPower() - FULL_ENTITY - Creating ID=148 CardID=BG26_HERO_104",
            "D 18:08:36.6932694 GameState.DebugPrintPower() -     tag=CARDTYPE value=HERO",
            "D 18:08:36.6932695 GameState.DebugPrintPower() -     tag=CONTROLLER value=14",
            "D 18:08:36.6932696 GameState.DebugPrintPower() -     tag=ZONE value=SETASIDE",
            "D 18:08:36.6932697 GameState.DebugPrintPower() -     tag=PLAYER_LEADERBOARD_PLACE value=2",
            "D 18:08:36.6932698 GameState.DebugPrintPower() - TAG_CHANGE Entity=3 tag=HERO_ENTITY value=148",
            "D 18:08:36.9816817 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=STEP value=MAIN_ACTION",
            "D 18:09:23.1129840 PowerTaskList.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=TURN value=25",
            // Mid-recruit armor spell swaps server places, visual sidebar stays Xavius #1 / Voone #2.
            "D 18:09:28.2369085 GameState.DebugPrintPower() - TAG_CHANGE Entity=148 tag=ARMOR value=5",
            "D 18:09:28.2474286 GameState.DebugPrintPower() - TAG_CHANGE Entity=148 tag=PLAYER_LEADERBOARD_PLACE value=1",
            "D 18:09:28.2564093 GameState.DebugPrintPower() - TAG_CHANGE Entity=91 tag=PLAYER_LEADERBOARD_PLACE value=2",
        ] {
            tracker.ingest(line.as_bytes());
        }
        let snap = tracker.snapshot().expect("live recruit snapshot");
        let ov = snapshot_to_overlay_state(&snap, &[], CombatOdds::default());
        assert_eq!(ov.leaderboard.len(), 2);
        // Slot #1 must remain local player (Xavius), Slot #2 must remain Rock Master Voone.
        assert_eq!(ov.leaderboard[0].place, 1);
        assert_eq!(ov.leaderboard[0].hero_id, "BG36_HERO_105");
        assert!(ov.leaderboard[0].is_local);
        assert_eq!(ov.leaderboard[1].place, 2);
        assert_eq!(ov.leaderboard[1].hero_id, "BG26_HERO_104");
        assert!(!ov.leaderboard[1].is_local);
    }
}
