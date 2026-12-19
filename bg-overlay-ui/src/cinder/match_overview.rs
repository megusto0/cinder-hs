use super::assets::{SharedAssets, attach_card_link_context_menu, classify_trinket_tint};
use super::matches::{show_hero_hover_tooltip, truncate_with_ellipsis};
use super::models::{
    BackfillStatus, CombatSide, LiveSimPayload, MatchDetailEntry, MatchRecord, MatchSummaryEntry,
    Minion, OpenSimContext, ReviewAction, RoundEntry, SimJob, SimSummary, build_hero_power_history,
    fmt_match_meta, is_hero_power_card_id, placement_color, round_delta_ev,
};
use super::patch_notes::{
    PATCH_36_6_3_BUILD, historical_card_for_build, historical_patch_label_for_build,
    historical_trinket_cost_for_build,
};
use super::simulator::{
    SimulatorView, TechButtonState, format_tech_gain_pct, is_anomaly_card_id_pub,
    paint_crossed_swords,
};
use super::theme::{
    ActionIcon, PAGE_PAD_X, PAGE_PAD_Y, Palette, TYPE_BODY, TYPE_CARD, TYPE_EYEBROW, TYPE_SECTION,
    h_hairline, hairline_action, hairline_icon_action, hairline_icon_action_sized,
    measure_hairline_icon_action_width, mono, sans, sans_bold,
};
use crate::hdt_overlay::{
    odds_bar::{OddsBarExtras, OddsBarStyle, paint_odds_hud_in_ui},
    pool::{CombatBarPhase, CombatOdds, PoolCard},
};
use crate::i18n::{Language, current_lang, ru_plural, t};
use bg_state_engine::{DecisionKind, DecisionOption, MatchDecision, MatchModifier, Phase};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, Id, Key, Modifiers, Order, PointerButton, Pos2, Rect,
    Sense, Shape, Stroke, StrokeKind, Vec2,
};
use std::sync::{
    atomic::{AtomicU64, Ordering},
    mpsc::Sender,
};

const BACK_BAR_H: f32 = 28.0;
const HEADER_H: f32 = 56.0;
const TIER_ROW_H: f32 = 26.0;
const TIMELINE_GAP_H: f32 = 2.0;
const TIMELINE_LABEL_W: f32 = 42.0;
const DETAIL_TITLE_H: f32 = 30.0;
const DETAIL_MID_H: f32 = 18.0;
const ACTION_BAR_H: f32 = 28.0;
const CHOICES_H: f32 = 42.0;

pub struct MatchDetailRef<'a> {
    pub rounds: &'a [RoundEntry],
    pub decisions: &'a [MatchDecision],
    pub modifiers: &'a [MatchModifier],
}

impl<'a> MatchDetailRef<'a> {
    pub fn from_detail(d: &'a MatchDetailEntry) -> Self {
        Self {
            rounds: &d.rounds,
            decisions: &d.decisions,
            modifiers: &d.modifiers,
        }
    }

    pub fn from_record(r: &'a MatchRecord) -> Self {
        Self {
            rounds: &r.rounds,
            decisions: &r.decisions,
            modifiers: &r.modifiers,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RoundSel {
    Round(usize),
    #[default]
    Final,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StripLayout {
    pub total_cells: usize,
    pub cell_w: f32,
    pub content_w: f32,
    pub overflows: bool,
}

impl StripLayout {
    pub fn compute(avail_w: f32, n_rounds: usize) -> Self {
        let total_cells = n_rounds + 1;
        let safe_w = avail_w.max(28.0);
        let cell_w = (safe_w / total_cells as f32).clamp(28.0, 72.0);
        let content_w = cell_w * total_cells as f32;
        let overflows = content_w > safe_w + 0.5;
        Self {
            total_cells,
            cell_w,
            content_w,
            overflows,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LuckSummary {
    pub total: Option<f32>,
    pub simulated_rounds: u8,
    pub upset_wins: u16,
    pub upset_losses: u16,
}

pub fn compute_luck(rounds: &[RoundEntry]) -> LuckSummary {
    let mut sum = 0.0_f32;
    let mut simulated_rounds = 0_u8;
    let mut upset_wins = 0_u16;
    let mut upset_losses = 0_u16;

    for r in rounds {
        let (Some(w), Some(l)) = (r.predicted_win_pct, r.predicted_loss_pct) else {
            continue;
        };
        simulated_rounds = simulated_rounds.saturating_add(1);
        let expected = ((w - l) / 100.0).clamp(-1.0, 1.0);
        let Some(dmg) = r.actual_damage else {
            continue;
        };
        let actual = if dmg > 0 {
            1.0_f32
        } else if dmg < 0 {
            -1.0_f32
        } else {
            0.0_f32
        };
        sum += actual - expected;
        if actual > 0.0 && expected < 0.0 {
            upset_wins = upset_wins.saturating_add(1);
        } else if actual < 0.0 && expected > 0.0 {
            upset_losses = upset_losses.saturating_add(1);
        }
    }

    LuckSummary {
        total: (simulated_rounds >= 3).then_some(sum),
        simulated_rounds,
        upset_wins,
        upset_losses,
    }
}

#[derive(Clone, Debug)]
struct RoundCell {
    round: u32,
    actual_damage: Option<i16>,
    win_pct: Option<f32>,
    tie_pct: Option<f32>,
    loss_pct: Option<f32>,
    round_luck: Option<f32>,
    has_choice: bool,
    has_combat: bool,
}

#[derive(Clone, Debug)]
enum ChoiceChipKind {
    Decision {
        round: u32,
        label: String,
        options: Vec<(String, bool, Option<u8>, &'static str)>,
    },
    Anomaly {
        card_id: Option<String>,
        label: String,
    },
}

#[derive(Clone, Debug)]
struct ChoiceChip {
    kind: ChoiceChipKind,
}

#[derive(Default)]
struct OverviewModel {
    match_key: String,
    meta_line: String,
    hero_base_name: String,
    hp: Vec<u16>,
    eliminated_last: bool,
    tier: Vec<u8>,
    cells: Vec<RoundCell>,
    luck: LuckSummary,
    order_ev_total: Option<f32>,
    opponent_names: Vec<String>,
    choices: Vec<ChoiceChip>,
    has_unsimulated: bool,
}

fn format_season_mechanic_label(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let words: Vec<String> = trimmed
        .split(['_', '-'])
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut chars = w.chars();
            match chars.next() {
                Some(first) => {
                    let mut s = first.to_uppercase().to_string();
                    s.push_str(&chars.as_str().to_lowercase());
                    s
                }
                None => String::new(),
            }
        })
        .collect();
    if words.is_empty() {
        String::new()
    } else if current_lang() == Language::Ru {
        format!("Сезон: {}", words.join(" "))
    } else {
        format!("Season: {}", words.join(" "))
    }
}

impl OverviewModel {
    fn build(
        summary: &MatchSummaryEntry,
        detail: Option<&MatchDetailRef<'_>>,
        assets: &SharedAssets,
    ) -> Self {
        let meta_line = fmt_match_meta(summary);
        let hero_base_name = if summary.hero_base_name.is_empty()
            || summary.hero_base_name == summary.hero_card_id
        {
            assets
                .hero_display_info(&summary.hero_card_id, &summary.hero)
                .base_name
        } else {
            summary.hero_base_name.clone()
        };

        let Some(detail) = detail else {
            return Self {
                match_key: summary.match_key.clone(),
                meta_line,
                hero_base_name,
                order_ev_total: summary.order_ev.filter(|ev| ev.abs() >= 0.1),
                ..Self::default()
            };
        };

        let rounds = detail.rounds;
        let decision_rounds: std::collections::HashSet<u32> = detail
            .decisions
            .iter()
            .filter(|d| !d.offered.is_empty() || !d.chosen.is_empty())
            .map(|d| u32::from(d.turn.max(1)))
            .collect();

        let mut hp = Vec::with_capacity(rounds.len());
        let mut tier = Vec::with_capacity(rounds.len());
        let mut cells = Vec::with_capacity(rounds.len());
        let mut opponent_names = Vec::with_capacity(rounds.len());
        let mut has_unsimulated = false;
        let mut order_ev_sum = 0.0_f32;
        let mut has_order_ev = false;

        let is_eliminated =
            !summary.is_live && !summary.is_incomplete && summary.placement.is_some_and(|p| p > 1);

        for (i, r) in rounds.iter().enumerate() {
            let hp_after = if let Some(next) = rounds.get(i + 1) {
                next.friendly_hp
            } else if let Some(d) = r.actual_damage
                && d < 0
            {
                r.friendly_hp.saturating_sub(d.unsigned_abs())
            } else if is_eliminated && i + 1 == rounds.len() {
                0
            } else {
                r.friendly_hp
            };
            hp.push(hp_after);
            tier.push(r.friendly_tier);

            if r.predicted_win_pct.is_none() && r.has_combat {
                has_unsimulated = true;
            }
            if let Some(audit) = r.order_audit.as_ref() {
                let ev = round_delta_ev(audit);
                if ev >= 0.1 {
                    has_order_ev = true;
                }
                order_ev_sum += ev;
            }

            let round_luck = match (r.predicted_win_pct, r.predicted_loss_pct, r.actual_damage) {
                (Some(w), Some(l), Some(dmg)) => {
                    let e = ((w - l) / 100.0).clamp(-1.0, 1.0);
                    let a = if dmg > 0 {
                        1.0
                    } else if dmg < 0 {
                        -1.0
                    } else {
                        0.0
                    };
                    Some(a - e)
                }
                _ => None,
            };

            cells.push(RoundCell {
                round: r.round,
                actual_damage: r.actual_damage,
                win_pct: r.predicted_win_pct,
                tie_pct: r.predicted_tie_pct,
                loss_pct: r.predicted_loss_pct,
                round_luck,
                has_choice: decision_rounds.contains(&r.round) || r.round == 1,
                has_combat: r.has_combat,
            });

            let opp_name = if r.opponent_ghost {
                t("Ghost", "Призрак").to_owned()
            } else {
                assets
                    .hero_display_info(&r.opponent_hero_id, &r.opponent_hero)
                    .base_name
            };
            opponent_names.push(opp_name);
        }

        let luck = compute_luck(rounds);
        // Audit #6: hide Order EV when below 0.1 (no "Order -0.0 EV" noise).
        let raw_ev = summary.order_ev.or_else(|| {
            if summary.order_lul_receipt.is_some() && has_order_ev {
                Some(order_ev_sum)
            } else {
                None
            }
        });
        let order_ev_total = raw_ev.filter(|ev| ev.abs() >= 0.1);

        let choices = build_choices(summary, detail, assets);

        let eliminated_last = is_eliminated && !hp.is_empty();

        Self {
            match_key: summary.match_key.clone(),
            meta_line,
            hero_base_name,
            hp,
            eliminated_last,
            tier,
            cells,
            luck,
            order_ev_total,
            opponent_names,
            choices,
            has_unsimulated,
        }
    }
}

fn decision_kind_label(kind: &DecisionKind) -> &'static str {
    match kind {
        DecisionKind::HeroSelect => t("Hero", "Герой"),
        DecisionKind::QuestOffer => t("Quest", "Задача"),
        DecisionKind::TrinketLesser | DecisionKind::TrinketGreater => t("Trinket", "Аксессуар"),
        DecisionKind::TimewarpMinor => t("Minor Timewarp", "Малый сдвиг"),
        DecisionKind::TimewarpMajor => t("Major Timewarp", "Большой сдвиг"),
        DecisionKind::Other(_) => t("Discovery", "Раскопка"),
    }
}

fn order_decision_options(
    offered: &[DecisionOption],
    chosen: &[String],
    suffix: &'static str,
) -> Vec<(String, bool, Option<u8>, &'static str)> {
    let mut out = Vec::with_capacity(offered.len().max(chosen.len()));
    for opt in offered {
        let picked = chosen.iter().any(|c| c == &opt.card_id);
        out.push((
            opt.card_id.clone(),
            picked,
            opt.cost.filter(|&c| c > 0),
            suffix,
        ));
    }
    for c in chosen {
        if !offered.iter().any(|opt| &opt.card_id == c) {
            out.push((c.clone(), true, None, suffix));
        }
    }
    out
}

fn build_choices(
    summary: &MatchSummaryEntry,
    detail: &MatchDetailRef<'_>,
    assets: &SharedAssets,
) -> Vec<ChoiceChip> {
    let mut chips = Vec::new();
    let has_hero_decision = detail
        .decisions
        .iter()
        .any(|d| matches!(d.kind, DecisionKind::HeroSelect));
    if !has_hero_decision && !summary.hero_card_id.is_empty() {
        chips.push(ChoiceChip {
            kind: ChoiceChipKind::Decision {
                round: 1,
                label: t("Hero", "Герой").to_owned(),
                options: vec![(summary.hero_card_id.clone(), true, None, "g")],
            },
        });
    }

    for d in detail.decisions {
        let suffix = d.currency.suffix();
        let options = order_decision_options(&d.offered, &d.chosen, suffix);
        if options.is_empty() {
            continue;
        }
        let kind_str = decision_kind_label(&d.kind);
        let label = if matches!(d.kind, DecisionKind::HeroSelect) {
            kind_str.to_owned()
        } else if current_lang() == Language::Ru {
            format!("Рд {} {kind_str}", d.turn.max(1))
        } else {
            format!("Rd {} {kind_str}", d.turn.max(1))
        };
        chips.push(ChoiceChip {
            kind: ChoiceChipKind::Decision {
                round: u32::from(d.turn.max(1)),
                label,
                options,
            },
        });
    }

    if detail.decisions.is_empty() {
        for md in detail.modifiers.iter().filter(|m| {
            m.side == CombatSide::Friendly && !is_anomaly_card_id_pub(&m.card_id, assets.cards())
        }) {
            let round = u32::from(md.acquired_turn.max(1));
            chips.push(ChoiceChip {
                kind: ChoiceChipKind::Decision {
                    round,
                    label: if current_lang() == Language::Ru {
                        format!("Рд {round}")
                    } else {
                        format!("Rd {round}")
                    },
                    options: vec![(md.card_id.clone(), true, None, "g")],
                },
            });
        }
    }

    // Audit #6: show actual anomaly card name when present, or clean season mechanic label.
    if let Some(anom) = detail
        .modifiers
        .iter()
        .find(|m| is_anomaly_card_id_pub(&m.card_id, assets.cards()))
    {
        let cname = assets.card_name(&anom.card_id);
        chips.push(ChoiceChip {
            kind: ChoiceChipKind::Anomaly {
                card_id: Some(anom.card_id.clone()),
                label: if cname.is_empty() {
                    anom.card_id.clone()
                } else {
                    cname
                },
            },
        });
    } else if !summary.active_mechanic.trim().is_empty() {
        let nice = format_season_mechanic_label(&summary.active_mechanic);
        if !nice.is_empty() {
            chips.push(ChoiceChip {
                kind: ChoiceChipKind::Anomaly {
                    card_id: None,
                    label: nice,
                },
            });
        }
    }
    chips
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PendingSwitch {
    Round(RoundSel),
    ExitEdit,
    Back,
}

pub struct OverviewState {
    pub match_key: String,
    pub selected: RoundSel,
    pub user_pinned: bool,
    pub editing: bool,
    pub drawer_open: bool,
    pub(crate) pending_switch: Option<PendingSwitch>,
    requested_combat_key: Option<(String, u32)>,
    model: OverviewModel,
    built_for_rev: Option<(u64, bool)>,
    pub(crate) model_rebuilds: u64,
    hovered_col: Option<usize>,
    strip_scroll_x: f32,
    choices_popover_open: bool,
    initialized_selection: bool,
    last_round_count: usize,
    needs_scroll_to_selected: bool,
}

impl OverviewState {
    pub fn new(match_key: String) -> Self {
        Self {
            match_key,
            selected: RoundSel::Final,
            user_pinned: false,
            editing: false,
            drawer_open: false,
            pending_switch: None,
            requested_combat_key: None,
            model: OverviewModel::default(),
            built_for_rev: None,
            model_rebuilds: 0,
            hovered_col: None,
            strip_scroll_x: 0.0,
            choices_popover_open: false,
            initialized_selection: false,
            last_round_count: 0,
            needs_scroll_to_selected: true,
        }
    }

    pub(crate) fn sync_model(
        &mut self,
        summary: &MatchSummaryEntry,
        detail: Option<&MatchDetailRef<'_>>,
        source_rev: u64,
        has_live_sim: bool,
        assets: &SharedAssets,
    ) {
        let has_detail = detail.is_some();
        if self.built_for_rev != Some((source_rev, has_detail))
            || self.model.match_key != summary.match_key
        {
            if self.model.match_key != summary.match_key {
                self.requested_combat_key = None;
            }
            self.model = OverviewModel::build(summary, detail, assets);
            self.built_for_rev = Some((source_rev, has_detail));
            self.model_rebuilds = self.model_rebuilds.saturating_add(1);
        }

        let n_rounds = self.model.cells.len();
        if has_detail {
            if !self.initialized_selection {
                self.selected = if summary.is_live && has_live_sim {
                    RoundSel::Final
                } else if n_rounds > 0 {
                    RoundSel::Round(n_rounds - 1)
                } else {
                    RoundSel::Final
                };
                self.initialized_selection = true;
                self.last_round_count = n_rounds;
                self.needs_scroll_to_selected = true;
            } else if summary.is_live
                && n_rounds > self.last_round_count
                && !self.user_pinned
                && !self.editing
                && (!has_live_sim || self.selected != RoundSel::Final)
            {
                self.selected = RoundSel::Round(n_rounds - 1);
                self.needs_scroll_to_selected = true;
            }
            self.last_round_count = n_rounds;
            if let RoundSel::Round(idx) = self.selected
                && idx >= n_rounds
            {
                self.selected = if n_rounds > 0 {
                    RoundSel::Round(n_rounds - 1)
                } else {
                    RoundSel::Final
                };
            }
        }
    }

    pub(crate) fn select(&mut self, sel: RoundSel, pin: bool) {
        if self.selected != sel {
            self.selected = sel;
            self.needs_scroll_to_selected = true;
            self.editing = false;
            self.drawer_open = false;
            self.pending_switch = None;
        }
        if pin {
            self.user_pinned = true;
        }
    }

    pub(crate) fn request_round_switch(&mut self, sel: RoundSel, has_edits: bool) {
        if sel == self.selected {
            self.user_pinned = true;
            return;
        }
        if self.editing && has_edits {
            self.pending_switch = Some(PendingSwitch::Round(sel));
        } else {
            self.select(sel, true);
        }
    }

    pub(crate) fn request_back(&mut self, has_edits: bool) -> bool {
        if self.editing && has_edits {
            self.pending_switch = Some(PendingSwitch::Back);
            false
        } else {
            true
        }
    }

    fn selected_cell_index(&self) -> usize {
        match self.selected {
            RoundSel::Round(idx) => idx.min(self.model.cells.len()),
            RoundSel::Final => self.model.cells.len(),
        }
    }

    pub(crate) fn selected_round(&self, detail: Option<&MatchDetailRef<'_>>) -> Option<u32> {
        match self.selected {
            RoundSel::Round(idx) => detail.and_then(|d| d.rounds.get(idx)).map(|r| r.round),
            RoundSel::Final => None,
        }
    }
}

#[derive(Default)]
pub struct OverviewOutput {
    pub back: bool,
    pub load_review_live: Option<(String, u32, OpenSimContext)>,
    pub load_review_stored: Option<(i64, String, u32, OpenSimContext)>,
    pub backfill_match: Option<(i64, String)>,
    pub clear_review_session: bool,
}

#[allow(clippy::too_many_arguments)]
pub fn show_overview(
    ui: &mut egui::Ui,
    summary: &MatchSummaryEntry,
    detail: Option<MatchDetailRef<'_>>,
    live_sim: Option<&LiveSimPayload>,
    source_rev: u64,
    state: &mut OverviewState,
    sim: &mut SimulatorView,
    pool: &[PoolCard],
    sim_tx: &Sender<SimJob>,
    sim_gen: &AtomicU64,
    assets: &mut SharedAssets,
    backfill: Option<BackfillStatus>,
    pal: Palette,
) -> OverviewOutput {
    let mut out = OverviewOutput::default();
    state.sync_model(
        summary,
        detail.as_ref(),
        source_rev,
        live_sim.is_some(),
        assets,
    );

    let active_review_round = match state.selected {
        RoundSel::Round(idx) => detail
            .as_ref()
            .and_then(|d| d.rounds.get(idx))
            .map(|r| r.round),
        RoundSel::Final => None,
    };
    let review_matches_selected = active_review_round
        .is_some_and(|rd| sim.loaded_review_key() == Some((summary.match_key.as_str(), rd)));
    let has_dirty_edits =
        state.selected != RoundSel::Final && review_matches_selected && sim.has_edits();
    let in_live_now = summary.is_live && state.selected == RoundSel::Final && live_sim.is_some();
    let sim_captures_nav = sim.is_dragging() || sim.is_replay_active() || sim.has_selected_minion();
    let live_paused_esc = in_live_now && sim.is_live_paused_by_edit();

    let key_action = handle_keyboard_and_back_button(
        ui,
        state,
        has_dirty_edits,
        sim_captures_nav,
        live_paused_esc,
    );
    if key_action.resume_live
        && let Some(payload) = live_sim
    {
        sim.resume_live_sync(payload, Some(ui.ctx()), assets.cards(), sim_tx, sim_gen);
    }
    if key_action.back {
        out.back = true;
        out.clear_review_session = true;
        return out;
    }

    egui::CentralPanel::default()
        .frame(
            egui::Frame::new()
                .fill(pal.bg)
                .inner_margin(egui::Margin::symmetric(PAGE_PAD_X, PAGE_PAD_Y)),
        )
        .show_inside(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let avail_w = ui.available_width().max(640.0);

            // 1. Back bar (28 px)
            if paint_back_bar(ui, avail_w, pal) && state.request_back(has_dirty_edits) {
                out.back = true;
                out.clear_review_session = true;
            }

            // 2. Match Header (56 px) — meta grouped under hero name (Audit #7)
            if let Some(req) = paint_header(ui, avail_w, summary, state, assets, backfill, pal) {
                out.backfill_match = Some(req);
            }
            h_hairline(ui, pal.hairline);

            if !summary.is_live
                && summary.hs_build > 0
                && summary.hs_build < PATCH_36_6_3_BUILD
                && let Some(ver) = historical_patch_label_for_build(summary.hs_build)
            {
                let (notice_rect, _) =
                    ui.allocate_exact_size(Vec2::new(avail_w, 24.0), Sense::hover());
                let p = ui.painter();
                p.rect_filled(notice_rect, CornerRadius::ZERO, pal.surface);
                p.rect_filled(
                    Rect::from_min_size(notice_rect.min, Vec2::new(2.0, notice_rect.height())),
                    CornerRadius::ZERO,
                    pal.accent_coral,
                );
                let msg = if current_lang() == Language::Ru {
                    format!(
                        "ИСТОРИЧЕСКИЙ ПАТЧ ({ver}) · Карты и цена аксессуаров отражают значения до 36.6.3 · Симулятор использует текущие правила"
                    )
                } else {
                    format!(
                        "HISTORICAL PATCH ({ver}) · Hover cards & trinket coins reflect pre-36.6.3 values · Simulator runs current rules"
                    )
                };
                p.text(
                    Pos2::new(notice_rect.left() + 10.0, notice_rect.center().y),
                    Align2::LEFT_CENTER,
                    truncate_with_ellipsis(
                        p,
                        &msg,
                        mono(TYPE_EYEBROW),
                        (avail_w - 20.0).max(120.0),
                    ),
                    mono(TYPE_EYEBROW),
                    pal.text_secondary,
                );
                h_hairline(ui, pal.hairline);
            }

            let rem_h = ui.available_height();
            let has_rounds = !state.model.cells.is_empty();
            let show_strip = has_rounds || in_live_now;
            let waiting_detail = detail.is_none() && !summary.is_live;

            let show_arc_chart =
                has_rounds && rem_h >= 340.0 && !((state.editing || in_live_now) && rem_h < 500.0);
            let collapse_choices = rem_h < 290.0;
            let choices_bar_h = if state.model.choices.is_empty() {
                0.0
            } else if collapse_choices {
                26.0
            } else {
                CHOICES_H
            };
            let arc_h = if rem_h >= 580.0 { 76.0 } else { 62.0 };
            let strip_h = if rem_h >= 580.0 { 52.0 } else { 48.0 };

            // 3. Arc Chart + Tier Row + Round Strip
            if waiting_detail {
                let placeholder_h = if summary.rounds_count > 0 && rem_h >= 340.0 {
                    arc_h + TIER_ROW_H + TIMELINE_GAP_H + strip_h + 2.0
                } else {
                    strip_h + TIER_ROW_H + TIMELINE_GAP_H + 2.0
                };
                let (rect, _) =
                    ui.allocate_exact_size(Vec2::new(avail_w, placeholder_h), Sense::hover());
                paint_hairline_placeholder(ui, rect, pal);
                h_hairline(ui, pal.hairline);
            } else if show_strip {
                let label_w =
                    if avail_w - TIMELINE_LABEL_W >= (state.model.cells.len() + 1) as f32 * 28.0 {
                        TIMELINE_LABEL_W
                    } else {
                        0.0
                    };
                let plot_w = (avail_w - label_w).max(28.0);
                let layout = StripLayout::compute(plot_w, state.model.cells.len());
                ensure_selected_visible(state, &layout, plot_w);

                let combined_h = if show_arc_chart {
                    arc_h + TIER_ROW_H + TIMELINE_GAP_H + strip_h
                } else {
                    TIER_ROW_H + TIMELINE_GAP_H + strip_h
                };
                if let Some(pos) = ui.ctx().pointer_hover_pos() {
                    let top = ui.cursor().top();
                    let zone = Rect::from_min_size(
                        Pos2::new(ui.min_rect().left(), top),
                        Vec2::new(avail_w, combined_h),
                    );
                    if zone.contains(pos) && pos.x >= zone.left() + label_w {
                        let local_x = pos.x - (zone.left() + label_w) + state.strip_scroll_x;
                        let col = (local_x / layout.cell_w).floor() as isize;
                        state.hovered_col = if col >= 0 && (col as usize) < layout.total_cells {
                            Some(col as usize)
                        } else {
                            None
                        };
                    } else {
                        state.hovered_col = None;
                    }
                } else {
                    state.hovered_col = None;
                }

                if layout.overflows {
                    let top = ui.cursor().top();
                    let zone = Rect::from_min_size(
                        Pos2::new(ui.min_rect().left(), top),
                        Vec2::new(avail_w, combined_h),
                    );
                    if ui.rect_contains_pointer(zone) {
                        let scroll_delta = ui.ctx().input(|i| {
                            if i.raw_scroll_delta.x.abs() > 0.1 {
                                -i.raw_scroll_delta.x
                            } else {
                                -i.raw_scroll_delta.y
                            }
                        });
                        if scroll_delta.abs() > 0.1 {
                            let max_scroll = (layout.content_w - plot_w).max(0.0);
                            state.strip_scroll_x =
                                (state.strip_scroll_x + scroll_delta).clamp(0.0, max_scroll);
                        }
                    }
                } else {
                    state.strip_scroll_x = 0.0;
                }

                if show_arc_chart {
                    paint_arc_chart(
                        ui,
                        avail_w,
                        label_w,
                        arc_h,
                        &layout,
                        state,
                        has_dirty_edits,
                        pal,
                    );
                }
                if has_rounds {
                    paint_tier_row(
                        ui,
                        avail_w,
                        label_w,
                        &layout,
                        state,
                        !show_arc_chart,
                        has_dirty_edits,
                        assets,
                        pal,
                    );
                    ui.add_space(TIMELINE_GAP_H);
                }
                let live_cell_sum = in_live_now.then(|| sim.summary()).flatten();
                let live_round = live_sim.map(|p| p.round);
                paint_round_strip(
                    ui,
                    avail_w,
                    label_w,
                    strip_h,
                    &layout,
                    summary,
                    live_round,
                    live_cell_sum,
                    state,
                    has_dirty_edits,
                    pal,
                );
                h_hairline(ui, pal.hairline);
            } else {
                let (empty_rect, _) =
                    ui.allocate_exact_size(Vec2::new(avail_w, strip_h), Sense::hover());
                ui.painter().text(
                    empty_rect.center(),
                    Align2::CENTER_CENTER,
                    t("No combat rounds recorded.", "Боевые раунды не записаны."),
                    sans(TYPE_BODY),
                    pal.text_muted,
                );
                h_hairline(ui, pal.hairline);
            }

            // 4. Round Detail (flex) + Interactive Shared Simulator Scene
            let detail_h = (ui.available_height() - choices_bar_h - 2.0).max(150.0);
            if waiting_detail {
                let (rect, _) =
                    ui.allocate_exact_size(Vec2::new(avail_w, detail_h), Sense::hover());
                paint_hairline_placeholder(ui, rect, pal);
            } else if let Some(ref d) = detail {
                paint_round_detail(
                    ui,
                    avail_w,
                    detail_h,
                    summary,
                    d,
                    live_sim,
                    state,
                    sim,
                    pool,
                    sim_tx,
                    sim_gen,
                    assets,
                    backfill,
                    pal,
                    key_action.toggle_edit,
                    &mut out,
                );
            }

            // 5. Choices row (42 px or collapsed popover trigger)
            if choices_bar_h > 0.0 {
                h_hairline(ui, pal.hairline);
                if collapse_choices {
                    paint_collapsed_choices(
                        ui,
                        avail_w,
                        choices_bar_h,
                        summary,
                        state,
                        has_dirty_edits,
                        assets,
                        pal,
                    );
                } else {
                    paint_choices_row(
                        ui,
                        avail_w,
                        CHOICES_H,
                        summary,
                        state,
                        has_dirty_edits,
                        assets,
                        pal,
                    );
                }
            }
        });

    out
}

#[derive(Default)]
struct KeyAction {
    back: bool,
    toggle_edit: bool,
    resume_live: bool,
}

fn handle_keyboard_and_back_button(
    ui: &mut egui::Ui,
    state: &mut OverviewState,
    has_dirty_edits: bool,
    sim_captures_nav: bool,
    live_paused_esc: bool,
) -> KeyAction {
    let mut act = KeyAction::default();
    let x1_clicked = ui.input(|i| i.pointer.button_clicked(PointerButton::Extra1));
    if x1_clicked {
        if state.request_back(has_dirty_edits) {
            act.back = true;
        }
        return act;
    }

    if ui.ctx().wants_keyboard_input() {
        return act;
    }

    let n_rounds = state.model.cells.len();
    ui.input_mut(|i| {
        if !sim_captures_nav && i.consume_key(Modifiers::NONE, Key::Escape) {
            if live_paused_esc {
                act.resume_live = true;
            } else if state.editing {
                if has_dirty_edits {
                    state.pending_switch = Some(PendingSwitch::ExitEdit);
                } else {
                    state.editing = false;
                }
            } else {
                act.back = true;
            }
            return;
        }
        if i.consume_key(Modifiers::ALT, Key::ArrowLeft) {
            if state.request_back(has_dirty_edits) {
                act.back = true;
            }
            return;
        }
        if i.consume_key(Modifiers::NONE, Key::E) {
            act.toggle_edit = true;
        }
        if !sim_captures_nav && i.consume_key(Modifiers::NONE, Key::ArrowLeft) {
            let next = match state.selected {
                RoundSel::Final => {
                    if n_rounds > 0 {
                        RoundSel::Round(n_rounds - 1)
                    } else {
                        RoundSel::Final
                    }
                }
                RoundSel::Round(idx) => RoundSel::Round(idx.saturating_sub(1)),
            };
            state.request_round_switch(next, has_dirty_edits);
        }
        if !sim_captures_nav && i.consume_key(Modifiers::NONE, Key::ArrowRight) {
            let next = match state.selected {
                RoundSel::Round(idx) if idx + 1 < n_rounds => RoundSel::Round(idx + 1),
                RoundSel::Round(_) | RoundSel::Final => RoundSel::Final,
            };
            state.request_round_switch(next, has_dirty_edits);
        }
        if i.consume_key(Modifiers::NONE, Key::Home) {
            let next = if n_rounds > 0 {
                RoundSel::Round(0)
            } else {
                RoundSel::Final
            };
            state.request_round_switch(next, has_dirty_edits);
        }
        if i.consume_key(Modifiers::NONE, Key::End) {
            state.request_round_switch(RoundSel::Final, has_dirty_edits);
        }
        let digit_keys = [
            (Key::Num1, 0_usize),
            (Key::Num2, 1),
            (Key::Num3, 2),
            (Key::Num4, 3),
            (Key::Num5, 4),
            (Key::Num6, 5),
            (Key::Num7, 6),
            (Key::Num8, 7),
            (Key::Num9, 8),
            (Key::Num0, 9),
        ];
        for (key, idx) in digit_keys {
            if idx < n_rounds && i.consume_key(Modifiers::NONE, key) {
                state.request_round_switch(RoundSel::Round(idx), has_dirty_edits);
            }
        }
    });
    act
}

fn ensure_selected_visible(state: &mut OverviewState, layout: &StripLayout, avail_w: f32) {
    if !layout.overflows {
        state.strip_scroll_x = 0.0;
        state.needs_scroll_to_selected = false;
        return;
    }
    if !state.needs_scroll_to_selected {
        return;
    }
    state.needs_scroll_to_selected = false;
    let idx = state.selected_cell_index();
    let cell_left = idx as f32 * layout.cell_w;
    let cell_right = cell_left + layout.cell_w;
    let max_scroll = (layout.content_w - avail_w).max(0.0);
    if cell_left < state.strip_scroll_x {
        state.strip_scroll_x = cell_left.clamp(0.0, max_scroll);
    } else if cell_right > state.strip_scroll_x + avail_w {
        state.strip_scroll_x = (cell_right - avail_w).clamp(0.0, max_scroll);
    }
}

fn paint_back_bar(ui: &mut egui::Ui, avail_w: f32, pal: Palette) -> bool {
    let (bar_rect, _resp) = ui.allocate_exact_size(Vec2::new(avail_w, BACK_BAR_H), Sense::hover());
    let btn_rect = Rect::from_min_size(bar_rect.min, Vec2::new(104.0, BACK_BAR_H));
    let btn_resp = ui.interact(
        btn_rect,
        ui.make_persistent_id("cinder_overview_back"),
        Sense::click(),
    );
    let hovered = btn_resp.hovered();
    let color = if hovered {
        pal.accent_coral
    } else {
        pal.text_primary
    };
    ui.painter().text(
        Pos2::new(btn_rect.left(), btn_rect.center().y),
        Align2::LEFT_CENTER,
        t("← Matches", "← Матчи"),
        sans_bold(TYPE_BODY),
        color,
    );
    btn_resp
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

fn paint_header(
    ui: &mut egui::Ui,
    avail_w: f32,
    summary: &MatchSummaryEntry,
    state: &OverviewState,
    assets: &mut SharedAssets,
    backfill: Option<BackfillStatus>,
    pal: Palette,
) -> Option<(i64, String)> {
    let mut backfill_req = None;
    let (hdr_rect, mut hdr_resp) =
        ui.allocate_exact_size(Vec2::new(avail_w, HEADER_H), Sense::hover());
    let cy = hdr_rect.center().y;
    let p_col = placement_color(
        pal,
        summary.mode,
        summary.placement,
        summary.is_incomplete,
        summary.is_live,
    );

    // Placement chip
    let place_rect = Rect::from_min_size(
        Pos2::new(hdr_rect.left(), hdr_rect.top() + 4.0),
        Vec2::new(58.0, HEADER_H - 8.0),
    );
    if summary.is_live {
        let b = Rect::from_center_size(place_rect.center(), Vec2::new(50.0, 22.0));
        ui.painter().rect(
            b,
            CornerRadius::ZERO,
            pal.coral_fill,
            Stroke::new(1.0, pal.accent_coral),
            StrokeKind::Inside,
        );
        ui.painter().text(
            b.center(),
            Align2::CENTER_CENTER,
            t("LIVE", "LIVE"),
            mono(TYPE_EYEBROW),
            pal.accent_coral,
        );
    } else if summary.is_incomplete {
        let inc_lbl = t("Incomplete", "Незаверш.");
        let b_w = if current_lang() == Language::Ru {
            68.0
        } else {
            58.0
        };
        let b = Rect::from_center_size(place_rect.center(), Vec2::new(b_w, 22.0));
        ui.painter().rect(
            b,
            CornerRadius::ZERO,
            pal.surface,
            Stroke::new(1.0, pal.hairline),
            StrokeKind::Inside,
        );
        ui.painter().text(
            b.center(),
            Align2::CENTER_CENTER,
            inc_lbl,
            mono(TYPE_EYEBROW),
            pal.text_secondary,
        );
        if ui.rect_contains_pointer(b) {
            let reason = summary
                .incomplete_reason
                .as_deref()
                .unwrap_or(t("Incomplete match record", "Неполная запись матча"));
            hdr_resp = hdr_resp.on_hover_text(reason);
        }
    } else {
        let label = match summary.placement {
            Some(pl) => format!("#{pl}"),
            None => "—".to_owned(),
        };
        ui.painter().text(
            place_rect.center(),
            Align2::CENTER_CENTER,
            label,
            mono(24.0),
            p_col,
        );
    }

    // Hero portrait
    let port_rect = Rect::from_min_size(
        Pos2::new(place_rect.right() + 6.0, cy - 22.0),
        Vec2::new(38.0, 44.0),
    );
    assets.paint_hero_portrait(ui, port_rect, &summary.hero_card_id, pal);
    let hero_info = assets.hero_display_info(&summary.hero_card_id, &summary.hero);
    if ui.rect_contains_pointer(port_rect)
        && (hero_info.skin_name.is_some() || hero_info.hero_power_name.is_some())
    {
        show_hero_hover_tooltip(ui.ctx(), port_rect, &hero_info, assets, pal);
    }

    let text_x = port_rect.right() + 12.0;
    let line1_y = cy - 11.0;
    let line2_y = cy + 12.0;

    // Right side action: Sim rounds / progress / failure notice (hidden when LIVE)
    let mut action_reserve = 0.0_f32;
    if !summary.is_live {
        if let Some(status) = backfill.filter(|b| b.active) {
            let txt = if status.total > 0 {
                if current_lang() == Language::Ru {
                    format!("Симуляция {}/{}…", status.done, status.total)
                } else {
                    format!("Simulating {}/{}…", status.done, status.total)
                }
            } else {
                t("Simulating…", "Симуляция…").to_owned()
            };
            let g = ui
                .painter()
                .layout_no_wrap(txt, mono(TYPE_EYEBROW), pal.text_muted);
            action_reserve = g.size().x + 12.0;
            ui.painter().galley(
                Pos2::new(hdr_rect.right() - g.size().x, cy - g.size().y * 0.5),
                g,
                pal.text_muted,
            );
        } else if let Some(status) = backfill.filter(|b| b.failed > 0) {
            let txt = if current_lang() == Language::Ru {
                format!(
                    "{} {} не удалось симулировать",
                    status.failed,
                    ru_plural(status.failed as u64, "раунд", "раунда", "раундов")
                )
            } else {
                format!(
                    "{} {} couldn't be simulated",
                    status.failed,
                    if status.failed == 1 {
                        "round"
                    } else {
                        "rounds"
                    }
                )
            };
            let g = ui
                .painter()
                .layout_no_wrap(txt, mono(TYPE_EYEBROW), pal.semantic_warn);
            action_reserve = g.size().x + 12.0;
            ui.painter().galley(
                Pos2::new(hdr_rect.right() - g.size().x, cy - g.size().y * 0.5),
                g,
                pal.semantic_warn,
            );
        } else if state.model.has_unsimulated
            && let Some(db_id) = summary.db_id
        {
            let btn_w = if current_lang() == Language::Ru {
                124.0_f32
            } else {
                112.0_f32
            };
            let btn_rect = Rect::from_min_size(
                Pos2::new(hdr_rect.right() - btn_w, cy - 13.0),
                Vec2::new(btn_w, 26.0),
            );
            action_reserve = btn_w + 12.0;
            let clicked = {
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(btn_rect));
                hairline_icon_action(
                    &mut child,
                    ActionIcon::SimRounds,
                    t("Sim rounds", "Сим. раунды"),
                    false,
                    false,
                    true,
                )
                .clicked()
            };
            if clicked {
                backfill_req = Some((db_id, summary.match_key.clone()));
            }
        }
    }

    // Line 1: Hero base name
    let max_left_x = hdr_rect.right() - action_reserve - 8.0;
    let name_max_w = (max_left_x - text_x).max(120.0);
    let hero_name = truncate_with_ellipsis(
        ui.painter(),
        &state.model.hero_base_name,
        sans_bold(TYPE_SECTION),
        name_max_w,
    );
    ui.painter().text(
        Pos2::new(text_x, line1_y),
        Align2::LEFT_CENTER,
        hero_name,
        sans_bold(TYPE_SECTION),
        pal.text_primary,
    );

    // Line 2 grouped directly under Hero name (Audit #7): Tribe · Meta · Luck · Order EV
    let mut x = text_x;
    let patch_tag = historical_patch_label_for_build(summary.hs_build)
        .filter(|_| !summary.is_live)
        .map(|v| format!(" · {v}"))
        .unwrap_or_default();
    let tribe_and_meta = format!(
        "{} · {}{}",
        summary.tribe.label(),
        state.model.meta_line,
        patch_tag
    );
    let meta_g = ui
        .painter()
        .layout_no_wrap(tribe_and_meta, mono(TYPE_BODY), pal.text_secondary);
    let meta_w = meta_g.size().x;
    if x + meta_w <= max_left_x {
        ui.painter().galley(
            Pos2::new(x, line2_y - meta_g.size().y * 0.5),
            meta_g,
            pal.text_secondary,
        );
        x += meta_w;
    }

    if let Some(luck_val) = state.model.luck.total {
        let sep_g = ui
            .painter()
            .layout_no_wrap(" · ".to_owned(), mono(TYPE_BODY), pal.text_muted);
        let luck_txt = if current_lang() == Language::Ru {
            format!("Удача {luck_val:+.1}")
        } else {
            format!("Luck {luck_val:+.1}")
        };
        let luck_col = if luck_val.abs() < 0.3 {
            pal.text_secondary
        } else if luck_val > 0.0 {
            pal.semantic_win
        } else {
            pal.semantic_loss
        };
        let luck_g = ui
            .painter()
            .layout_no_wrap(luck_txt, mono(TYPE_BODY), luck_col);
        if x + sep_g.size().x + luck_g.size().x <= max_left_x {
            ui.painter().galley(
                Pos2::new(x, line2_y - sep_g.size().y * 0.5),
                sep_g,
                pal.text_muted,
            );
            x += 18.0;
            let luck_rect = Rect::from_min_size(
                Pos2::new(x, line2_y - 9.0),
                Vec2::new(luck_g.size().x, 18.0),
            );
            ui.painter().galley(
                Pos2::new(x, line2_y - luck_g.size().y * 0.5),
                luck_g,
                luck_col,
            );
            x = luck_rect.right();
            if ui.rect_contains_pointer(luck_rect) {
                let lk = state.model.luck;
                let tip = if current_lang() == Language::Ru {
                    format!(
                        "Выиграно {} {}, где ожидалось поражение, проиграно {} — где ожидалась победа (симулировано {} из {} раундов)",
                        lk.upset_wins,
                        ru_plural(lk.upset_wins as u64, "бой", "боя", "боёв"),
                        lk.upset_losses,
                        lk.simulated_rounds,
                        summary.rounds_count,
                    )
                } else {
                    format!(
                        "Won {} {} you were expected to lose, lost {} you were expected to win ({} of {} rounds simulated)",
                        lk.upset_wins,
                        if lk.upset_wins == 1 {
                            "fight"
                        } else {
                            "fights"
                        },
                        lk.upset_losses,
                        lk.simulated_rounds,
                        summary.rounds_count,
                    )
                };
                hdr_resp = hdr_resp.on_hover_text(tip);
            }
        }
    }

    // Unified bad-number color (semantic_loss) and hidden < 0.1 (Audit #6 & #7)
    if let Some(order_ev) = state.model.order_ev_total {
        let sep_g = ui
            .painter()
            .layout_no_wrap(" · ".to_owned(), mono(TYPE_BODY), pal.text_muted);
        let ord_txt = if current_lang() == Language::Ru {
            format!("Расстан. -{:.1} EV", order_ev.abs())
        } else {
            format!("Order -{:.1} EV", order_ev.abs())
        };
        let ord_g = ui
            .painter()
            .layout_no_wrap(ord_txt, mono(TYPE_BODY), pal.semantic_loss);
        if x + sep_g.size().x + ord_g.size().x <= max_left_x {
            ui.painter().galley(
                Pos2::new(x, line2_y - sep_g.size().y * 0.5),
                sep_g,
                pal.text_muted,
            );
            x += 18.0;
            let ord_rect =
                Rect::from_min_size(Pos2::new(x, line2_y - 9.0), Vec2::new(ord_g.size().x, 18.0));
            ui.painter().galley(
                Pos2::new(x, line2_y - ord_g.size().y * 0.5),
                ord_g,
                pal.semantic_loss,
            );
            if ui.rect_contains_pointer(ord_rect) {
                let tip = summary.order_lul_receipt.as_deref().unwrap_or(t(
                    "Cumulative expected damage leaked by sub-optimal minion ordering.",
                    "Суммарный ожидаемый урон, потерянный из-за неоптимальной расстановки существ.",
                ));
                hdr_resp = hdr_resp.on_hover_text(tip);
            }
        }
    }
    let _ = hdr_resp;
    backfill_req
}

fn paint_timeline_legend(painter: &egui::Painter, right_x: f32, cy: f32, pal: Palette) {
    let g_choice = painter.layout_no_wrap(
        t("choice", "выбор").to_owned(),
        mono(TYPE_EYEBROW),
        pal.text_secondary,
    );
    let g_sep = painter.layout_no_wrap(" · ".to_owned(), mono(TYPE_EYEBROW), pal.text_secondary);
    let g_luck = painter.layout_no_wrap(
        t("luck swing", "перевес удачи").to_owned(),
        mono(TYPE_EYEBROW),
        pal.text_secondary,
    );
    let diamond_w = 6.0_f32;
    let dot_w = 6.0_f32;
    let icon_gap = 4.0_f32;
    let total_w = diamond_w
        + icon_gap
        + g_choice.size().x
        + g_sep.size().x
        + dot_w
        + icon_gap
        + g_luck.size().x;
    let mut x = right_x - total_w;
    let d_center = Pos2::new(x + diamond_w * 0.5, cy);
    let dr = 2.6_f32;
    painter.add(Shape::convex_polygon(
        vec![
            d_center + Vec2::new(0.0, -dr),
            d_center + Vec2::new(dr, 0.0),
            d_center + Vec2::new(0.0, dr),
            d_center + Vec2::new(-dr, 0.0),
        ],
        pal.accent_coral,
        Stroke::NONE,
    ));
    x += diamond_w + icon_gap;
    let c_w = g_choice.size().x;
    painter.galley(
        Pos2::new(x, cy - g_choice.size().y * 0.5),
        g_choice,
        pal.text_secondary,
    );
    x += c_w;
    let s_w = g_sep.size().x;
    painter.galley(
        Pos2::new(x, cy - g_sep.size().y * 0.5),
        g_sep,
        pal.text_secondary,
    );
    x += s_w;
    painter.circle_filled(Pos2::new(x + dot_w * 0.5, cy), 2.4, pal.semantic_win);
    x += dot_w + icon_gap;
    painter.galley(
        Pos2::new(x, cy - g_luck.size().y * 0.5),
        g_luck,
        pal.text_secondary,
    );
}

#[allow(clippy::too_many_arguments)]
fn paint_arc_chart(
    ui: &mut egui::Ui,
    avail_w: f32,
    label_w: f32,
    arc_h: f32,
    layout: &StripLayout,
    state: &mut OverviewState,
    has_dirty_edits: bool,
    pal: Palette,
) {
    let (chart_rect, resp) = ui.allocate_exact_size(Vec2::new(avail_w, arc_h), Sense::click());
    if !ui.is_rect_visible(chart_rect) {
        return;
    }

    let n = state.model.hp.len();
    if n == 0 {
        return;
    }

    let plot_left = chart_rect.left() + label_w;
    let plot_rect = Rect::from_min_max(Pos2::new(plot_left, chart_rect.top()), chart_rect.max);

    if resp.clicked()
        && let Some(pos) = resp.interact_pointer_pos()
        && pos.x >= plot_left
    {
        let col = ((pos.x - plot_left + state.strip_scroll_x) / layout.cell_w).floor() as isize;
        if col >= 0 && (col as usize) < n {
            state.request_round_switch(RoundSel::Round(col as usize), has_dirty_edits);
        } else if col as usize == n {
            state.request_round_switch(RoundSel::Final, has_dirty_edits);
        }
    }

    let plot_painter = ui.painter_at(plot_rect);

    if let Some(hov) = state.hovered_col {
        let hx = plot_left - state.strip_scroll_x + hov as f32 * layout.cell_w;
        plot_painter.rect_filled(
            Rect::from_min_size(
                Pos2::new(hx, chart_rect.top()),
                Vec2::new(layout.cell_w, chart_rect.height()),
            ),
            CornerRadius::ZERO,
            pal.hover_bg,
        );
    }

    let selected_col = state.selected_cell_index();
    if selected_col < n {
        let sx = plot_left - state.strip_scroll_x + selected_col as f32 * layout.cell_w;
        plot_painter.rect_filled(
            Rect::from_min_size(
                Pos2::new(sx, chart_rect.top()),
                Vec2::new(layout.cell_w, chart_rect.height()),
            ),
            CornerRadius::ZERO,
            pal.below_fill,
        );
    }

    let max_hp = state.model.hp.iter().copied().max().unwrap_or(40).max(30) as f32;
    let plot_top = chart_rect.top() + 8.0;
    let plot_bot = chart_rect.bottom() - 6.0;
    let plot_h = (plot_bot - plot_top).max(16.0);

    let pts: Vec<Pos2> = state
        .model
        .hp
        .iter()
        .enumerate()
        .map(|(i, &hp_val)| {
            let cx = plot_left - state.strip_scroll_x + (i as f32 + 0.5) * layout.cell_w;
            let t = (hp_val as f32 / max_hp).clamp(0.0, 1.0);
            let py = plot_bot - t * plot_h;
            Pos2::new(cx, py)
        })
        .collect();

    let fill_col = Color32::from_rgba_unmultiplied(
        pal.text_primary.r(),
        pal.text_primary.g(),
        pal.text_primary.b(),
        15,
    );
    for w in pts.windows(2) {
        let (a, b) = (w[0], w[1]);
        let mut mesh = egui::Mesh::default();
        let i0 = mesh.vertices.len() as u32;
        mesh.colored_vertex(a, fill_col);
        mesh.colored_vertex(b, fill_col);
        mesh.colored_vertex(Pos2::new(b.x, plot_bot), fill_col);
        mesh.colored_vertex(Pos2::new(a.x, plot_bot), fill_col);
        mesh.add_triangle(i0, i0 + 1, i0 + 2);
        mesh.add_triangle(i0, i0 + 2, i0 + 3);
        plot_painter.add(Shape::mesh(mesh));
    }

    if pts.len() >= 2 {
        plot_painter.add(Shape::line(pts.clone(), Stroke::new(1.0, pal.text_primary)));
    } else if let Some(&pt) = pts.first() {
        plot_painter.circle_filled(pt, 2.0, pal.text_primary);
    }

    // Selected round dot + HP readout (Audit #7)
    let readout_idx = match state.selected {
        RoundSel::Round(idx) => Some(idx),
        RoundSel::Final => pts.len().checked_sub(1),
    };
    if let Some(idx) = readout_idx
        && let Some(&pt) = pts.get(idx)
        && let Some(&hp_val) = state.model.hp.get(idx)
        && let Some(cell) = state.model.cells.get(idx)
    {
        plot_painter.circle_filled(pt, 3.0, pal.accent_coral);
        let lbl = if current_lang() == Language::Ru {
            format!("Рд {} · {} ОЗ", cell.round, hp_val)
        } else {
            format!("Rd {} · {} HP", cell.round, hp_val)
        };
        let g = plot_painter.layout_no_wrap(lbl, mono(TYPE_EYEBROW), pal.text_primary);
        let lw = g.size().x + 6.0;
        let lx = (pt.x - lw * 0.5).clamp(
            plot_left + 4.0,
            (chart_rect.right() - lw).max(plot_left + 4.0),
        );
        let ly = (pt.y - g.size().y - 5.0).clamp(
            chart_rect.top() + 2.0,
            chart_rect.bottom() - g.size().y - 2.0,
        );
        plot_painter.galley(Pos2::new(lx + 3.0, ly), g, pal.text_primary);
    }

    if state.model.eliminated_last
        && let Some(&last_pt) = pts.last()
    {
        let r = 3.5_f32;
        plot_painter.line_segment(
            [last_pt + Vec2::new(-r, -r), last_pt + Vec2::new(r, r)],
            Stroke::new(1.5, pal.semantic_loss),
        );
        plot_painter.line_segment(
            [last_pt + Vec2::new(-r, r), last_pt + Vec2::new(r, -r)],
            Stroke::new(1.5, pal.semantic_loss),
        );
    }

    let full_painter = ui.painter_at(chart_rect);
    full_painter.text(
        Pos2::new(chart_rect.left() + 2.0, plot_top),
        Align2::LEFT_TOP,
        if current_lang() == Language::Ru {
            format!("ОЗ {}", max_hp as u32)
        } else {
            format!("HP {}", max_hp as u32)
        },
        mono(TYPE_EYEBROW),
        pal.text_secondary,
    );
    if avail_w >= 620.0 {
        paint_timeline_legend(&full_painter, chart_rect.right() - 2.0, plot_top + 6.0, pal);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TierSpan {
    tier: u8,
    start_idx: usize,
    end_idx: usize,
}

fn compute_tier_spans(tiers: &[u8]) -> Vec<TierSpan> {
    let mut spans: Vec<TierSpan> = Vec::new();
    for (i, &t) in tiers.iter().enumerate() {
        if let Some(last) = spans.last_mut()
            && last.tier == t
        {
            last.end_idx = i;
        } else {
            spans.push(TierSpan {
                tier: t,
                start_idx: i,
                end_idx: i,
            });
        }
    }
    spans
}

#[allow(clippy::too_many_arguments)]
fn paint_tier_row(
    ui: &mut egui::Ui,
    avail_w: f32,
    label_w: f32,
    layout: &StripLayout,
    state: &mut OverviewState,
    show_legend: bool,
    has_dirty_edits: bool,
    assets: &SharedAssets,
    pal: Palette,
) {
    let (tier_rect, resp) = ui.allocate_exact_size(Vec2::new(avail_w, TIER_ROW_H), Sense::click());
    if !ui.is_rect_visible(tier_rect) {
        return;
    }

    let n = state.model.tier.len();
    let plot_left = tier_rect.left() + label_w;
    let plot_rect = Rect::from_min_max(Pos2::new(plot_left, tier_rect.top()), tier_rect.max);

    if resp.clicked()
        && let Some(pos) = resp.interact_pointer_pos()
        && pos.x >= plot_left
    {
        let col = ((pos.x - plot_left + state.strip_scroll_x) / layout.cell_w).floor() as isize;
        if col >= 0 && (col as usize) < n {
            state.request_round_switch(RoundSel::Round(col as usize), has_dirty_edits);
        } else if col as usize == n {
            state.request_round_switch(RoundSel::Final, has_dirty_edits);
        }
    }

    let spans = compute_tier_spans(&state.model.tier);
    let selected_col = match state.selected {
        RoundSel::Round(idx) => Some(idx),
        RoundSel::Final => None,
    };
    let hovered_pos = ui.ctx().pointer_hover_pos();
    let mut hovered_span_tip: Option<String> = None;
    let badge_sz = 18.0_f32.min(layout.cell_w - 4.0).max(14.0);
    let mut spans_right = plot_left;
    let cy = tier_rect.center().y;

    if label_w > 0.0 {
        ui.painter_at(tier_rect).text(
            Pos2::new(tier_rect.left() + 2.0, cy),
            Align2::LEFT_CENTER,
            t("Tier", "Тир"),
            mono(TYPE_EYEBROW),
            pal.text_secondary,
        );
    }

    let plot_painter = ui.painter_at(plot_rect);
    for span in spans {
        let span_left =
            plot_left - state.strip_scroll_x + span.start_idx as f32 * layout.cell_w + 1.0;
        let span_right =
            plot_left - state.strip_scroll_x + (span.end_idx + 1) as f32 * layout.cell_w - 1.0;
        spans_right = spans_right.max(span_right);
        if span_right < plot_rect.left() || span_left > plot_rect.right() {
            continue;
        }
        let bar_h = (6.0 + f32::from(span.tier.clamp(1, 7)) * 2.5).min(TIER_ROW_H - 4.0);
        let bar_rect = Rect::from_min_max(
            Pos2::new(span_left, tier_rect.bottom() - bar_h - 1.0),
            Pos2::new(span_right.max(span_left + 4.0), tier_rect.bottom() - 1.0),
        );
        let has_selected = selected_col.is_some_and(|c| c >= span.start_idx && c <= span.end_idx);
        let span_hovered = hovered_pos.is_some_and(|p| bar_rect.contains(p));
        let t_clamped = f32::from(span.tier.clamp(1, 7));
        let fill_alpha = (14.0 + t_clamped * 7.0 + if span_hovered { 16.0 } else { 0.0 })
            .round()
            .clamp(14.0, 96.0) as u8;
        let fill = Color32::from_rgba_unmultiplied(
            pal.gold_accent.r(),
            pal.gold_accent.g(),
            pal.gold_accent.b(),
            fill_alpha,
        );
        let border_col = if has_selected || span_hovered {
            pal.gold_accent
        } else {
            pal.hairline
        };
        plot_painter.rect(
            bar_rect,
            CornerRadius::ZERO,
            fill,
            Stroke::new(1.0, border_col),
            StrokeKind::Inside,
        );
        let top_alpha = (80.0 + t_clamped * 16.0).round().clamp(80.0, 220.0) as u8;
        let top_col = Color32::from_rgba_unmultiplied(
            pal.gold_accent.r(),
            pal.gold_accent.g(),
            pal.gold_accent.b(),
            top_alpha,
        );
        plot_painter.line_segment(
            [
                Pos2::new(bar_rect.left() + 1.0, bar_rect.top() + 0.5),
                Pos2::new(bar_rect.right() - 1.0, bar_rect.top() + 0.5),
            ],
            Stroke::new(1.0, top_col),
        );

        let first_cx =
            plot_left - state.strip_scroll_x + (span.start_idx as f32 + 0.5) * layout.cell_w;
        let badge_rect = Rect::from_center_size(Pos2::new(first_cx, cy), Vec2::splat(badge_sz));
        assets.paint_hero_tier_token_on_painter(
            &plot_painter,
            badge_rect,
            span.tier,
            span_hovered,
            pal,
        );

        if span_hovered {
            let r0 = state
                .model
                .cells
                .get(span.start_idx)
                .map_or(span.start_idx as u32 + 1, |c| c.round);
            let r1 = state
                .model
                .cells
                .get(span.end_idx)
                .map_or(span.end_idx as u32 + 1, |c| c.round);
            hovered_span_tip = Some(if current_lang() == Language::Ru {
                if r0 == r1 {
                    format!("Тир таверны {} · Раунд {r0}", span.tier)
                } else {
                    format!("Тир таверны {} · Раунды {r0}–{r1}", span.tier)
                }
            } else if r0 == r1 {
                format!("Tavern Tier {} · Round {r0}", span.tier)
            } else {
                format!("Tavern Tier {} · Rounds {r0}–{r1}", span.tier)
            });
        }
    }

    if show_legend
        && avail_w >= 620.0
        && !layout.overflows
        && spans_right + 160.0 < tier_rect.right()
    {
        paint_timeline_legend(&plot_painter, tier_rect.right() - 2.0, cy, pal);
    }

    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    if let Some(tip) = hovered_span_tip {
        let _ = resp.on_hover_text(tip);
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_round_strip(
    ui: &mut egui::Ui,
    avail_w: f32,
    label_w: f32,
    strip_h: f32,
    layout: &StripLayout,
    summary: &MatchSummaryEntry,
    live_round: Option<u32>,
    live_sim_summary: Option<&SimSummary>,
    state: &mut OverviewState,
    has_dirty_edits: bool,
    pal: Palette,
) {
    let (strip_rect, strip_resp) =
        ui.allocate_exact_size(Vec2::new(avail_w, strip_h), Sense::click());
    if !ui.is_rect_visible(strip_rect) {
        return;
    }

    let plot_left = strip_rect.left() + label_w;
    let plot_rect = Rect::from_min_max(Pos2::new(plot_left, strip_rect.top()), strip_rect.max);

    if strip_resp.clicked()
        && let Some(pos) = strip_resp.interact_pointer_pos()
        && pos.x >= plot_left
    {
        let col = ((pos.x - plot_left + state.strip_scroll_x) / layout.cell_w).floor() as isize;
        let n = state.model.cells.len();
        if col >= 0 && (col as usize) < n {
            state.request_round_switch(RoundSel::Round(col as usize), has_dirty_edits);
        } else if col as usize == n {
            state.request_round_switch(RoundSel::Final, has_dirty_edits);
        }
    }

    if label_w > 0.0 {
        ui.painter_at(strip_rect).text(
            Pos2::new(strip_rect.left() + 2.0, strip_rect.top() + 10.0),
            Align2::LEFT_CENTER,
            t("Rd", "Рд"),
            mono(TYPE_EYEBROW),
            pal.text_muted,
        );
    }

    let mut cell_tooltip: Option<String> = None;
    let painter = ui.painter_at(plot_rect);
    let n_rounds = state.model.cells.len();
    let selected_col = state.selected_cell_index();

    for col in 0..layout.total_cells {
        let cell_left = plot_left - state.strip_scroll_x + col as f32 * layout.cell_w;
        let cell_rect = Rect::from_min_size(
            Pos2::new(cell_left, strip_rect.top()),
            Vec2::new(layout.cell_w, strip_h),
        );
        if cell_rect.right() < plot_rect.left() || cell_rect.left() > plot_rect.right() {
            continue;
        }

        let is_selected = col == selected_col;
        let is_hovered = state.hovered_col == Some(col);
        if is_selected || is_hovered {
            painter.rect_filled(cell_rect, CornerRadius::ZERO, pal.hover_bg);
        }
        if is_selected {
            painter.line_segment(
                [cell_rect.left_top(), cell_rect.right_top()],
                Stroke::new(1.0, pal.accent_coral),
            );
            painter.line_segment(
                [
                    Pos2::new(cell_rect.left(), cell_rect.bottom() - 1.0),
                    Pos2::new(cell_rect.right(), cell_rect.bottom() - 1.0),
                ],
                Stroke::new(1.0, pal.accent_coral),
            );
        }
        if col > 0 {
            let sx = cell_rect.left().floor() + 0.5;
            painter.line_segment(
                [
                    Pos2::new(sx, cell_rect.top() + 5.0),
                    Pos2::new(sx, cell_rect.bottom() - 5.0),
                ],
                Stroke::new(1.0, pal.row_hairline),
            );
        }

        let cx = cell_rect.center().x;
        let y_line1 = cell_rect.top() + 10.0;
        let y_line2 = cell_rect.top() + 24.0;
        let y_bar = cell_rect.top() + 35.0;
        let y_marker = cell_rect.top() + 43.0;

        if col < n_rounds {
            let cell = &state.model.cells[col];
            painter.text(
                Pos2::new(cx, y_line1),
                Align2::CENTER_CENTER,
                cell.round.to_string(),
                mono(TYPE_EYEBROW),
                pal.text_secondary,
            );
            if let Some(lk) = cell.round_luck
                && lk.abs() >= 0.6
            {
                let dot_col = if lk > 0.0 {
                    pal.semantic_win
                } else {
                    pal.semantic_loss
                };
                let dot_x = (cx + 11.0).min(cell_rect.right() - 4.0);
                painter.circle_filled(Pos2::new(dot_x, y_line1), 2.2, dot_col);
            }

            let (out_lbl, out_col) = match cell.actual_damage {
                Some(d) if d > 0 => (
                    if layout.cell_w < 34.0 {
                        format!("+{d}")
                    } else if current_lang() == Language::Ru {
                        format!("В+{d}")
                    } else {
                        format!("W+{d}")
                    },
                    pal.semantic_win,
                ),
                Some(d) if d < 0 => (
                    if layout.cell_w < 34.0 {
                        format!("{d}")
                    } else if current_lang() == Language::Ru {
                        format!("П{d}")
                    } else {
                        format!("L{d}")
                    },
                    pal.semantic_loss,
                ),
                Some(_) => (t("T", "Н").to_owned(), pal.text_secondary),
                None => ("—".to_owned(), pal.text_secondary),
            };
            let font_sz = if layout.cell_w < 34.0 && out_lbl.len() >= 4 {
                10.5
            } else {
                TYPE_EYEBROW
            };
            painter.text(
                Pos2::new(cx, y_line2),
                Align2::CENTER_CENTER,
                out_lbl,
                mono(font_sz),
                out_col,
            );

            let bar_w = (layout.cell_w - 6.0).max(12.0);
            let bar_rect = Rect::from_center_size(Pos2::new(cx, y_bar), Vec2::new(bar_w, 4.0));
            if let (Some(w), Some(t), Some(l)) = (cell.win_pct, cell.tie_pct, cell.loss_pct) {
                let sum = (w + t + l).max(1.0);
                let ww = bar_w * (w / sum);
                let tw = bar_w * (t / sum);
                let lw = (bar_w - ww - tw).max(0.0);
                if ww > 0.2 {
                    painter.rect_filled(
                        Rect::from_min_size(bar_rect.min, Vec2::new(ww, 4.0)),
                        CornerRadius::ZERO,
                        pal.semantic_win,
                    );
                }
                if tw > 0.2 {
                    painter.rect_filled(
                        Rect::from_min_size(
                            Pos2::new(bar_rect.left() + ww, bar_rect.top()),
                            Vec2::new(tw, 4.0),
                        ),
                        CornerRadius::ZERO,
                        pal.text_muted,
                    );
                }
                if lw > 0.2 {
                    painter.rect_filled(
                        Rect::from_min_size(
                            Pos2::new(bar_rect.left() + ww + tw, bar_rect.top()),
                            Vec2::new(lw, 4.0),
                        ),
                        CornerRadius::ZERO,
                        pal.semantic_loss,
                    );
                }
            } else {
                painter.rect_stroke(
                    bar_rect,
                    CornerRadius::ZERO,
                    Stroke::new(1.0, pal.hairline),
                    StrokeKind::Inside,
                );
            }

            if cell.has_choice {
                let c = Pos2::new(cx, y_marker);
                let r = 2.6_f32;
                painter.add(Shape::convex_polygon(
                    vec![
                        c + Vec2::new(0.0, -r),
                        c + Vec2::new(r, 0.0),
                        c + Vec2::new(0.0, r),
                        c + Vec2::new(-r, 0.0),
                    ],
                    pal.accent_coral,
                    Stroke::NONE,
                ));
            }

            if ui.rect_contains_pointer(cell_rect) {
                let mut parts = vec![if current_lang() == Language::Ru {
                    format!("Рд {}", cell.round)
                } else {
                    format!("Rd {}", cell.round)
                }];
                if cell.win_pct.is_none() && cell.has_combat {
                    parts.push(t("Not simulated", "Не симулировано").to_owned());
                }
                if let Some(lk) = cell.round_luck
                    && lk.abs() >= 0.6
                {
                    parts.push(if current_lang() == Language::Ru {
                        format!("Удача {lk:+.1}")
                    } else {
                        format!("Luck swing {lk:+.1}")
                    });
                }
                if cell.has_choice {
                    parts.push(t("Choice offered", "Был выбор").to_owned());
                }
                if parts.len() > 1 {
                    cell_tooltip = Some(parts.join(" · "));
                }
            }
        } else {
            let top_lbl = if summary.is_live {
                live_round.unwrap_or(n_rounds as u32 + 1).to_string()
            } else {
                t("Final", "Итог").to_owned()
            };
            painter.text(
                Pos2::new(cx, y_line1),
                Align2::CENTER_CENTER,
                top_lbl,
                mono(TYPE_EYEBROW),
                pal.text_secondary,
            );
            let final_lbl = if summary.is_live {
                t("Now", "Сейчас").to_owned()
            } else if summary.is_incomplete {
                t("INC", "НЗВ").to_owned()
            } else if let Some(pl) = summary.placement {
                format!("#{pl}")
            } else {
                "—".to_owned()
            };
            let final_col = placement_color(
                pal,
                summary.mode,
                summary.placement,
                summary.is_incomplete,
                summary.is_live,
            );
            painter.text(
                Pos2::new(cx, y_line2),
                Align2::CENTER_CENTER,
                final_lbl,
                mono(TYPE_EYEBROW),
                final_col,
            );
            if summary.is_live
                && let Some(lsum) = live_sim_summary
            {
                let bar_w = (layout.cell_w - 6.0).max(12.0);
                let bar_rect = Rect::from_center_size(Pos2::new(cx, y_bar), Vec2::new(bar_w, 4.0));
                let sum = (lsum.win_pct + lsum.tie_pct + lsum.loss_pct).max(1.0);
                let ww = bar_w * (lsum.win_pct / sum);
                let tw = bar_w * (lsum.tie_pct / sum);
                let lw = (bar_w - ww - tw).max(0.0);
                if ww > 0.2 {
                    painter.rect_filled(
                        Rect::from_min_size(bar_rect.min, Vec2::new(ww, 4.0)),
                        CornerRadius::ZERO,
                        pal.semantic_win,
                    );
                }
                if tw > 0.2 {
                    painter.rect_filled(
                        Rect::from_min_size(
                            Pos2::new(bar_rect.left() + ww, bar_rect.top()),
                            Vec2::new(tw, 4.0),
                        ),
                        CornerRadius::ZERO,
                        pal.text_muted,
                    );
                }
                if lw > 0.2 {
                    painter.rect_filled(
                        Rect::from_min_size(
                            Pos2::new(bar_rect.left() + ww + tw, bar_rect.top()),
                            Vec2::new(lw, 4.0),
                        ),
                        CornerRadius::ZERO,
                        pal.semantic_loss,
                    );
                }
            }
        }
    }

    if layout.overflows {
        let max_scroll = (layout.content_w - (avail_w - label_w)).max(0.0);
        if state.strip_scroll_x > 1.0 {
            let fade = Color32::from_rgba_unmultiplied(pal.bg.r(), pal.bg.g(), pal.bg.b(), 200);
            painter.rect_filled(
                Rect::from_min_size(plot_rect.min, Vec2::new(14.0, strip_h)),
                CornerRadius::ZERO,
                fade,
            );
        }
        if state.strip_scroll_x + 1.0 < max_scroll {
            let fade = Color32::from_rgba_unmultiplied(pal.bg.r(), pal.bg.g(), pal.bg.b(), 200);
            painter.rect_filled(
                Rect::from_min_size(
                    Pos2::new(plot_rect.right() - 14.0, plot_rect.top()),
                    Vec2::new(14.0, strip_h),
                ),
                CornerRadius::ZERO,
                fade,
            );
        }
    }

    let strip_resp = strip_resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    if let Some(tip) = cell_tooltip {
        let _ = strip_resp.on_hover_text(tip);
    }
}

fn format_live_opponent_age(payload: &LiveSimPayload, pal: Palette) -> (String, Color32, f32) {
    if payload.phase == Phase::Combat {
        return (
            t("actual fight", "идёт бой").to_owned(),
            pal.text_secondary,
            1.0,
        );
    }
    let Some(opp_r) = payload.opponent_round else {
        return (
            t("Waiting for first opponent", "Ожидание первого соперника").to_owned(),
            pal.text_secondary,
            1.0,
        );
    };
    let ru = current_lang() == Language::Ru;
    let prefix = if payload.opponent_is_ghost {
        if ru {
            "стол призрака"
        } else {
            "Ghost's last board"
        }
    } else if ru {
        "стол"
    } else {
        "board"
    };
    let age = payload.round.saturating_sub(opp_r);
    match age {
        0 => (
            if ru {
                format!("{prefix} этого раунда")
            } else {
                format!("{prefix} from this round")
            },
            pal.text_secondary,
            1.0,
        ),
        1 => (
            if ru {
                format!("{prefix} с рд {opp_r} (1 раунд назад)")
            } else {
                format!("{prefix} from Rd {opp_r} (1 round old)")
            },
            pal.text_secondary,
            1.0,
        ),
        2..=3 => (
            if ru {
                format!(
                    "{prefix} с рд {opp_r} ({age} {} назад)",
                    ru_plural(age as u64, "раунд", "раунда", "раундов")
                )
            } else {
                format!("{prefix} from Rd {opp_r} ({age} rounds old)")
            },
            pal.semantic_warn,
            0.80,
        ),
        _ => (
            if ru {
                format!(
                    "{prefix} с рд {opp_r} ({age} {} назад — возможно устарел)",
                    ru_plural(age as u64, "раунд", "раунда", "раундов")
                )
            } else {
                format!("{prefix} from Rd {opp_r} ({age} rounds old — likely outdated)")
            },
            pal.semantic_warn,
            0.60,
        ),
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_round_detail(
    ui: &mut egui::Ui,
    avail_w: f32,
    detail_h: f32,
    summary: &MatchSummaryEntry,
    detail: &MatchDetailRef<'_>,
    live_sim: Option<&LiveSimPayload>,
    state: &mut OverviewState,
    sim: &mut SimulatorView,
    pool: &[PoolCard],
    sim_tx: &Sender<SimJob>,
    sim_gen: &AtomicU64,
    assets: &mut SharedAssets,
    backfill: Option<BackfillStatus>,
    pal: Palette,
    toggle_edit_key: bool,
    out: &mut OverviewOutput,
) {
    match state.selected {
        RoundSel::Round(idx) => {
            let Some(round) = detail.rounds.get(idx) else {
                return;
            };
            let can_interact = !round.friendly_board.is_empty()
                || !round.opponent_board.is_empty()
                || round.has_combat;
            if can_interact
                && sim.loaded_review_key() != Some((summary.match_key.as_str(), round.round))
                && let Some(ctx_open) = build_open_sim_context(summary, detail, idx, false, None)
            {
                let _ = sim_gen.fetch_add(1, Ordering::AcqRel);
                sim.load_round_preview(
                    ctx_open.clone().into_request(None),
                    summary.match_key.clone(),
                    assets.cards(),
                );
                let req_key = (summary.match_key.clone(), round.round);
                if state.requested_combat_key.as_ref() != Some(&req_key) {
                    state.requested_combat_key = Some(req_key);
                    if summary.is_live || summary.db_id.is_none() {
                        out.load_review_live =
                            Some((summary.match_key.clone(), round.round, ctx_open));
                    } else if let Some(db_id) = summary.db_id
                        && round.has_combat
                    {
                        out.load_review_stored =
                            Some((db_id, summary.match_key.clone(), round.round, ctx_open));
                    }
                }
            }
            let review_loaded =
                sim.loaded_review_key() == Some((summary.match_key.as_str(), round.round));
            let has_edits = review_loaded && sim.has_edits();

            // 1. Title line (30 px) with prominent result right beside the round title (Audit #2)
            let (title_rect, mut title_resp) =
                ui.allocate_exact_size(Vec2::new(avail_w, DETAIL_TITLE_H), Sense::hover());
            let cy = title_rect.center().y;

            let mut right_edge = title_rect.right();
            if can_interact {
                let (next_right_edge, lib_clicked, rst_clicked) = {
                    let mut child = ui.new_child(
                        egui::UiBuilder::new()
                            .max_rect(title_rect)
                            .layout(egui::Layout::right_to_left(egui::Align::Center)),
                    );
                    child.spacing_mut().item_spacing.x = 8.0;
                    let lib_resp = hairline_icon_action(
                        &mut child,
                        ActionIcon::Library,
                        t("Library", "Библиотека"),
                        false,
                        state.drawer_open,
                        true,
                    );
                    let mut edge = lib_resp.rect.left() - 8.0;
                    let rst_clicked = if has_edits {
                        let rst_resp = hairline_icon_action(
                            &mut child,
                            ActionIcon::Revert,
                            t("Reset", "Сбросить"),
                            false,
                            false,
                            true,
                        );
                        edge = rst_resp.rect.left() - 8.0;
                        rst_resp.clicked()
                    } else {
                        false
                    };
                    (edge, lib_resp.clicked(), rst_clicked)
                };
                right_edge = next_right_edge;
                if lib_clicked || toggle_edit_key {
                    state.drawer_open = !state.drawer_open;
                    state.editing = state.drawer_open;
                }
                if rst_clicked {
                    sim.reset_review_to_actual(assets.cards(), sim_tx, sim_gen);
                }
            }

            // Left title: Round N · vs Hero (★tier · hp HP) + LARGE RESULT + actual + note
            let mut lx = title_rect.left();
            let opp_title_name = state
                .model
                .opponent_names
                .get(idx)
                .map(String::as_str)
                .unwrap_or(t("Opponent", "Соперник"));
            let title_text = if current_lang() == Language::Ru {
                if round.opponent_ghost {
                    format!(
                        "Раунд {} · против Призрака (Тир {})",
                        round.round, round.opponent_tier
                    )
                } else {
                    format!(
                        "Раунд {} · против {} (Тир {} · {} ОЗ)",
                        round.round, opp_title_name, round.opponent_tier, round.opponent_hp
                    )
                }
            } else if round.opponent_ghost {
                format!(
                    "Round {} · vs Ghost (Tier {})",
                    round.round, round.opponent_tier
                )
            } else {
                format!(
                    "Round {} · vs {} (Tier {} · {} HP)",
                    round.round, opp_title_name, round.opponent_tier, round.opponent_hp
                )
            };
            let max_left_title = (right_edge - lx - 140.0).max(160.0);
            let title_trunc = truncate_with_ellipsis(
                ui.painter(),
                &title_text,
                sans_bold(TYPE_CARD),
                max_left_title,
            );
            let tg =
                ui.painter()
                    .layout_no_wrap(title_trunc, sans_bold(TYPE_CARD), pal.text_primary);
            let tw = tg.size().x;
            ui.painter()
                .galley(Pos2::new(lx, cy - tg.size().y * 0.5), tg, pal.text_primary);
            lx += tw + 14.0;

            let is_modified = review_loaded && (sim.is_board_modified() || sim.is_optimizing());
            let live_summary = if is_modified { sim.summary() } else { None };
            let baseline_win_pct = round
                .predicted_win_pct
                .or_else(|| round.order_audit.as_ref().map(|a| a.played_win_pct));

            if is_modified {
                if let Some(sim_sum) = live_summary.filter(|s| {
                    s.completed > 0 && !sim.is_optimizing() && !sim.is_order_animating()
                }) {
                    let mut showed_win_delta = false;
                    if let Some(base_w) = baseline_win_pct {
                        let delta = sim_sum.win_pct - base_w;
                        if delta.abs() >= 1.0 {
                            let d_col = if delta > 0.0 {
                                pal.semantic_win
                            } else {
                                pal.semantic_loss
                            };
                            let dg = ui.painter().layout_no_wrap(
                                format!("{delta:+.0}%"),
                                mono(TYPE_BODY),
                                d_col,
                            );
                            let dw = dg.size().x;
                            if lx + dw <= right_edge {
                                ui.painter().galley(
                                    Pos2::new(lx, cy - dg.size().y * 0.5),
                                    dg,
                                    d_col,
                                );
                                showed_win_delta = true;
                            }
                        }
                    }
                    if !showed_win_delta
                        && sim.can_revert_order()
                        && let Some(out) = sim.optimize_outcome()
                        && out.delta_avg_dmg_taken <= -0.2
                    {
                        let dg = ui.painter().layout_no_wrap(
                            format!("{:.1} avg dmg", out.delta_avg_dmg_taken),
                            mono(TYPE_BODY),
                            pal.semantic_win,
                        );
                        if lx + dg.size().x <= right_edge {
                            ui.painter().galley(
                                Pos2::new(lx, cy - dg.size().y * 0.5),
                                dg,
                                pal.semantic_win,
                            );
                        }
                    }
                }
            } else {
                let (act_txt, act_col) = match round.actual_damage {
                    Some(d) if d > 0 => (format!("· Won +{d}"), pal.semantic_win),
                    Some(d) if d < 0 => (format!("· Lost {d}"), pal.semantic_loss),
                    Some(_) => ("· Tie".to_owned(), pal.text_secondary),
                    None => (String::new(), pal.text_secondary),
                };
                if !act_txt.is_empty() {
                    let g = ui
                        .painter()
                        .layout_no_wrap(act_txt, mono(TYPE_CARD), act_col);
                    if lx + g.size().x <= right_edge {
                        ui.painter()
                            .galley(Pos2::new(lx, cy - g.size().y * 0.5), g, act_col);
                    }
                }
            }
            let _ = &mut title_resp;

            let mut odds_hud_h = 0.0_f32;
            if can_interact {
                let compact_hud = detail_h < 500.0 || avail_w < 680.0;
                let (hud_odds, hud_status, hud_partial_details, hud_coinflip) = if is_modified {
                    if let Some(sim_sum) = live_summary.filter(|s| {
                        s.completed > 0 && !sim.is_optimizing() && !sim.is_order_animating()
                    }) {
                        let sim_running = sim.is_sim_running();
                        let odds = sim.summary_to_combat_odds(sim_sum, sim_running);
                        let status = if sim_running {
                            t("Simulating…", "Симуляция…").to_owned()
                        } else {
                            t("Simulated Combat", "Симуляция боя").to_owned()
                        };
                        (
                            odds,
                            status,
                            sim_sum.partial_details.clone(),
                            Some((
                                sim_sum.first_attacker_win_pct,
                                sim_sum.second_attacker_win_pct,
                            )),
                        )
                    } else {
                        let status = if sim.is_optimizing() || sim.is_order_animating() {
                            t("Optimizing…", "Оптимизация…").to_owned()
                        } else {
                            t("Simulating…", "Симуляция…").to_owned()
                        };
                        (
                            CombatOdds {
                                calculating: true,
                                bar_phase: CombatBarPhase::CurrentCombat,
                                ..CombatOdds::default()
                            },
                            status,
                            Vec::new(),
                            None,
                        )
                    }
                } else if let (Some(w), Some(t_pct), Some(l)) = (
                    round.predicted_win_pct,
                    round.predicted_tie_pct,
                    round.predicted_loss_pct,
                ) {
                    let odds = CombatOdds {
                        lethal_win_pct: round.predicted_lethal_pct.unwrap_or(0.0),
                        win_pct: w,
                        tie_pct: t_pct,
                        loss_pct: l,
                        lethal_loss_pct: round.predicted_death_pct.unwrap_or(0.0),
                        avg_dealt: round.predicted_avg_dmg_dealt.unwrap_or(0.0),
                        avg_taken: round.predicted_avg_dmg_taken.unwrap_or(0.0),
                        bar_phase: CombatBarPhase::CurrentCombat,
                        partial_effects: round.partial_effects as usize,
                        ..CombatOdds::default()
                    };
                    let status = if round.pre_combat {
                        t("Pre-combat", "До боя").to_owned()
                    } else {
                        t("First attack", "Первая атака").to_owned()
                    };
                    let partials = if round.omitted_summary.is_empty() {
                        Vec::new()
                    } else {
                        vec![round.omitted_summary.clone()]
                    };
                    (
                        odds,
                        status,
                        partials,
                        Some((round.first_attacker_win_pct, round.second_attacker_win_pct)),
                    )
                } else {
                    let is_simulating_round =
                        backfill.is_some_and(|b| b.active || b.active_round == Some(round.round));
                    let status = if is_simulating_round {
                        t("Simulating…", "Симуляция…").to_owned()
                    } else {
                        t("Not simulated", "Не симулировано").to_owned()
                    };
                    (
                        CombatOdds {
                            calculating: is_simulating_round,
                            bar_phase: CombatBarPhase::CurrentCombat,
                            ..CombatOdds::default()
                        },
                        status,
                        Vec::new(),
                        None,
                    )
                };

                let opp_hp = if review_loaded {
                    sim.opponent_hp.saturating_add(sim.opponent_armor)
                } else {
                    round.opponent_hp
                };
                let fr_hp = if review_loaded {
                    sim.friendly_hp.saturating_add(sim.friendly_armor)
                } else {
                    round.friendly_hp
                };
                let hud_top_y = ui.cursor().top();
                ui.vertical_centered(|ui| {
                    paint_odds_hud_in_ui(
                        ui,
                        hud_odds,
                        &hud_status,
                        &hud_partial_details,
                        None,
                        OddsBarStyle {
                            alpha: 1.0,
                            compact: compact_hud,
                            dark_mode: pal.is_dark(),
                        },
                        Some(OddsBarExtras {
                            status_override: Some(&hud_status),
                            coinflip_split: hud_coinflip,
                            damage_buckets: &[],
                            opponent_hp: opp_hp,
                            friendly_hp: fr_hp,
                            damage_bar_width: None,
                        }),
                    );
                });
                ui.add_space(4.0);
                odds_hud_h = (ui.cursor().top() - hud_top_y).max(0.0);
            }

            let show_action_bar = can_interact;
            let action_h = if show_action_bar { ACTION_BAR_H } else { 0.0 };
            let scene_h = (detail_h - DETAIL_TITLE_H - odds_hud_h - action_h - 4.0).max(118.0);
            let (scene_rect, _) =
                ui.allocate_exact_size(Vec2::new(avail_w, scene_h), Sense::hover());

            // Optional floating unsaved-edits confirmation banner (never shifts the board!)
            if let Some(pend) = state.pending_switch {
                let warn_w = avail_w.min(460.0);
                let warn_pos = Pos2::new(
                    (scene_rect.center().x - warn_w * 0.5).round(),
                    scene_rect.top() + 4.0,
                );
                let mut discard_clicked = false;
                let mut keep_clicked = false;
                egui::Area::new(Id::new("cinder_overview_unsaved_banner"))
                    .order(Order::Foreground)
                    .fixed_pos(warn_pos)
                    .show(ui.ctx(), |ui| {
                        let (warn_rect, _) =
                            ui.allocate_exact_size(Vec2::new(warn_w, 26.0), Sense::hover());
                        ui.painter().rect(
                            warn_rect,
                            CornerRadius::ZERO,
                            pal.surface,
                            Stroke::new(1.0, pal.accent_coral),
                            StrokeKind::Inside,
                        );
                        let mut child = ui.new_child(
                            egui::UiBuilder::new()
                                .max_rect(warn_rect.shrink2(Vec2::new(10.0, 2.0))),
                        );
                        child.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 10.0;
                            ui.label(
                                egui::RichText::new(t(
                                    "Unsaved what-if edits on this round:",
                                    "Несохранённые изменения в раунде:",
                                ))
                                .font(sans(TYPE_BODY))
                                .color(pal.text_primary),
                            );
                            if hairline_action(
                                ui,
                                t("Discard & continue", "Сбросить и перейти"),
                                false,
                                true,
                            )
                            .clicked()
                            {
                                discard_clicked = true;
                            }
                            if hairline_action(ui, t("Keep editing", "Продолжить"), true, true)
                                .clicked()
                            {
                                keep_clicked = true;
                            }
                        });
                    });
                if discard_clicked {
                    state.pending_switch = None;
                    state.editing = false;
                    state.drawer_open = false;
                    sim.clear_review_session();
                    match pend {
                        PendingSwitch::Round(sel) => state.select(sel, true),
                        PendingSwitch::ExitEdit => {}
                        PendingSwitch::Back => {
                            out.back = true;
                            out.clear_review_session = true;
                        }
                    }
                } else if keep_clicked {
                    state.pending_switch = None;
                }
            }

            if can_interact {
                sim.show_embedded_scene(
                    ui,
                    scene_rect,
                    &mut state.editing,
                    &mut state.drawer_open,
                    1.0,
                    false,
                    assets,
                    pool,
                    sim_tx,
                    sim_gen,
                    pal,
                );
            } else {
                ui.painter().text(
                    scene_rect.center(),
                    Align2::CENTER_CENTER,
                    t(
                        "No combat recorded for this round.",
                        "Для этого раунда бой не записан.",
                    ),
                    sans(TYPE_BODY),
                    pal.text_muted,
                );
            }

            // Action bar under the boards: fixed-slot Order, precalculated Test tech, Replay worst loss
            if show_action_bar {
                let (act_rect, _) =
                    ui.allocate_exact_size(Vec2::new(avail_w, ACTION_BAR_H), Sense::hover());
                let both_boards =
                    !round.friendly_board.is_empty() && !round.opponent_board.is_empty();
                let bars = show_round_action_bar(
                    ui,
                    act_rect,
                    avail_w,
                    Some(round),
                    has_edits,
                    both_boards,
                    t("Optimize order", "Лучший порядок"),
                    true,
                    sim,
                    assets,
                    sim_tx,
                    sim_gen,
                    pal,
                );
                if let Some(anchor) = bars.test_tech_rect {
                    sim.show_tech_token_popout(ui, anchor, assets, sim_tx, sim_gen, pal);
                }
                if let Some(anchor) = bars.key_swings_rect {
                    sim.paint_hovered_swing_spotlight(ui, pal);
                    sim.show_key_swings_popout(ui, anchor, assets, sim_tx, sim_gen, pal);
                }

                let (partial_count, partial_tip) = if review_loaded
                    && let Some(sim_sum) = sim.summary().filter(|s| s.completed > 0)
                {
                    (sim_sum.partial_effects, sim_sum.partial_details.join("\n"))
                } else {
                    (round.partial_effects, round.omitted_summary.clone())
                };
                if partial_count > 0 {
                    let warn_txt = if current_lang() == Language::Ru {
                        format!(
                            "⚠ {partial_count} {}",
                            ru_plural(
                                partial_count as u64,
                                "упрощённый эффект",
                                "упрощённых эффекта",
                                "упрощённых эффектов"
                            )
                        )
                    } else {
                        format!(
                            "⚠ {partial_count} partial {}",
                            if partial_count == 1 {
                                "effect"
                            } else {
                                "effects"
                            }
                        )
                    };
                    let g =
                        ui.painter()
                            .layout_no_wrap(warn_txt, mono(TYPE_BODY), pal.semantic_warn);
                    let w_rect = Rect::from_min_size(
                        Pos2::new(act_rect.right() - g.size().x, act_rect.center().y - 9.0),
                        Vec2::new(g.size().x, 18.0),
                    );
                    ui.painter().galley(w_rect.min, g, pal.semantic_warn);
                    let w_resp = ui.interact(
                        w_rect,
                        ui.make_persistent_id(("round_partial_effect_warn", round.round)),
                        Sense::hover(),
                    );
                    if w_resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::Help);
                    }
                    let tip = if partial_tip.trim().is_empty() {
                        t(
                            "Some combat effects were simplified in simulation.",
                            "Некоторые эффекты боя были упрощены в симуляции.",
                        )
                    } else {
                        partial_tip.as_str()
                    };
                    w_resp.on_hover_text(tip);
                }
            }
        }
        RoundSel::Final if summary.is_live && live_sim.is_some() => {
            let payload = live_sim.expect("checked is_some");
            sim.sync_live_payload(payload, Some(ui.ctx()), assets.cards(), sim_tx, sim_gen);
            let (age_txt, age_col, opp_opacity) = format_live_opponent_age(payload, pal);

            // 1. Live Title Line (30 px)
            let (title_rect, _) =
                ui.allocate_exact_size(Vec2::new(avail_w, DETAIL_TITLE_H), Sense::hover());
            let cy = title_rect.center().y;
            let (right_edge, lib_clicked, chip_clicked) = {
                let mut child = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(title_rect)
                        .layout(egui::Layout::right_to_left(egui::Align::Center)),
                );
                child.spacing_mut().item_spacing.x = 8.0;
                let lib_resp = hairline_icon_action(
                    &mut child,
                    ActionIcon::Library,
                    t("Library", "Библиотека"),
                    false,
                    state.drawer_open,
                    true,
                );
                let mut edge = lib_resp.rect.left() - 8.0;
                let chip_clicked = if sim.is_live_paused_by_edit() {
                    let n_changes = sim.live_changes_while_paused();
                    let chip_lbl = if current_lang() == Language::Ru {
                        if n_changes > 0 {
                            format!("Стол в игре изменён {n_changes}× · К живому столу")
                        } else {
                            "Ваши правки · К живому столу".to_owned()
                        }
                    } else if n_changes > 0 {
                        format!("Game board changed {n_changes}× · Back to live board")
                    } else {
                        "Your changes · Back to live board".to_owned()
                    };
                    let chip_resp = hairline_action(&mut child, &chip_lbl, true, true);
                    edge = chip_resp.rect.left() - 8.0;
                    chip_resp.clicked()
                } else {
                    false
                };
                (edge, lib_resp.clicked(), chip_clicked)
            };
            if lib_clicked || toggle_edit_key {
                state.drawer_open = !state.drawer_open;
                state.editing = state.drawer_open;
            }
            if chip_clicked {
                sim.resume_live_sync(payload, Some(ui.ctx()), assets.cards(), sim_tx, sim_gen);
            }

            let mut lx = title_rect.left();
            let opp_display_name = assets
                .hero_display_info(&payload.opponent_hero_card_id, &payload.opponent_hero)
                .base_name;
            let title_text = if current_lang() == Language::Ru {
                if payload.opponent_round.is_some() {
                    format!("Раунд {} · против {opp_display_name}", payload.round)
                } else {
                    format!("Раунд {}", payload.round)
                }
            } else if payload.opponent_round.is_some() {
                format!("Round {} · vs {opp_display_name}", payload.round)
            } else {
                format!("Round {}", payload.round)
            };
            let title_trunc = truncate_with_ellipsis(
                ui.painter(),
                &title_text,
                sans_bold(TYPE_CARD),
                (right_edge - lx - 140.0).max(150.0),
            );
            let tg =
                ui.painter()
                    .layout_no_wrap(title_trunc, sans_bold(TYPE_CARD), pal.text_primary);
            let tw = tg.size().x;
            ui.painter()
                .galley(Pos2::new(lx, cy - tg.size().y * 0.5), tg, pal.text_primary);
            lx += tw + 10.0;

            let age_g =
                ui.painter()
                    .layout_no_wrap(format!("({age_txt})"), mono(TYPE_BODY), age_col);
            let agw = age_g.size().x;
            if lx + agw <= right_edge {
                ui.painter()
                    .galley(Pos2::new(lx, cy - age_g.size().y * 0.5), age_g, age_col);
                lx += agw + 10.0;
            }

            if let Some(delta) = sim.win_delta_since_last().filter(|d| d.abs() >= 0.5) {
                let d_col = if delta > 0.0 {
                    pal.semantic_win
                } else {
                    pal.semantic_loss
                };
                let d_txt = if current_lang() == Language::Ru {
                    format!("{delta:+.0}% побед")
                } else {
                    format!("{delta:+.0}% win")
                };
                let dg = ui.painter().layout_no_wrap(d_txt, mono(TYPE_BODY), d_col);
                if lx + dg.size().x <= right_edge {
                    ui.painter()
                        .galley(Pos2::new(lx, cy - dg.size().y * 0.5), dg, d_col);
                }
            }
            let _ = lx;

            let can_show_live_odds = !sim.friendly.is_empty() && !sim.opponent.is_empty();
            let mut odds_hud_h = 0.0_f32;
            if can_show_live_odds {
                let compact_hud = detail_h < 500.0 || avail_w < 680.0;
                let live_summary = sim.summary().cloned();
                let (hud_odds, hud_status, hud_partial_details, hud_coinflip) =
                    if let Some(sim_sum) = live_summary.filter(|s| {
                        s.completed > 0 && !sim.is_optimizing() && !sim.is_order_animating()
                    }) {
                        let sim_running = sim.is_sim_running();
                        let odds = sim.summary_to_combat_odds(&sim_sum, sim_running);
                        let status = if sim_running {
                            t("Simulating…", "Симуляция…").to_owned()
                        } else if payload.phase == Phase::Combat {
                            t("Live combat", "Текущий бой").to_owned()
                        } else if let Some(opp_r) = payload.opponent_round {
                            if current_lang() == Language::Ru {
                                format!("Текущее усиление · против стола рд {opp_r}")
                            } else {
                                format!("Live scaling · vs Rd {opp_r} board")
                            }
                        } else {
                            t("Live simulation", "Живая симуляция").to_owned()
                        };
                        (
                            odds,
                            status,
                            sim_sum.partial_details.clone(),
                            Some((
                                sim_sum.first_attacker_win_pct,
                                sim_sum.second_attacker_win_pct,
                            )),
                        )
                    } else {
                        let status = if sim.is_optimizing() || sim.is_order_animating() {
                            t("Optimizing…", "Оптимизация…").to_owned()
                        } else {
                            t("Simulating…", "Симуляция…").to_owned()
                        };
                        (
                            CombatOdds {
                                calculating: true,
                                bar_phase: CombatBarPhase::CurrentCombat,
                                ..CombatOdds::default()
                            },
                            status,
                            Vec::new(),
                            None,
                        )
                    };

                let opp_hp = sim.opponent_hp.saturating_add(sim.opponent_armor);
                let fr_hp = sim.friendly_hp.saturating_add(sim.friendly_armor);
                let hud_top_y = ui.cursor().top();
                ui.vertical_centered(|ui| {
                    paint_odds_hud_in_ui(
                        ui,
                        hud_odds,
                        &hud_status,
                        &hud_partial_details,
                        None,
                        OddsBarStyle {
                            alpha: 1.0,
                            compact: compact_hud,
                            dark_mode: pal.is_dark(),
                        },
                        Some(OddsBarExtras {
                            status_override: Some(&hud_status),
                            coinflip_split: hud_coinflip,
                            damage_buckets: &[],
                            opponent_hp: opp_hp,
                            friendly_hp: fr_hp,
                            damage_bar_width: None,
                        }),
                    );
                });
                ui.add_space(4.0);
                odds_hud_h = (ui.cursor().top() - hud_top_y).max(0.0);
            }

            let show_action_bar = can_show_live_odds;
            let action_h = if show_action_bar { ACTION_BAR_H } else { 0.0 };
            let scene_h = (detail_h - DETAIL_TITLE_H - odds_hud_h - action_h - 4.0).max(118.0);
            let (scene_rect, _) =
                ui.allocate_exact_size(Vec2::new(avail_w, scene_h), Sense::hover());

            sim.show_embedded_scene(
                ui,
                scene_rect,
                &mut state.editing,
                &mut state.drawer_open,
                opp_opacity,
                false,
                assets,
                pool,
                sim_tx,
                sim_gen,
                pal,
            );

            if show_action_bar {
                let (act_rect, _) =
                    ui.allocate_exact_size(Vec2::new(avail_w, ACTION_BAR_H), Sense::hover());
                let bars = show_round_action_bar(
                    ui,
                    act_rect,
                    avail_w,
                    None,
                    false,
                    true,
                    t("Best order", "Лучший порядок"),
                    payload.phase != Phase::Combat,
                    sim,
                    assets,
                    sim_tx,
                    sim_gen,
                    pal,
                );
                if let Some(anchor) = bars.test_tech_rect {
                    sim.show_tech_token_popout(ui, anchor, assets, sim_tx, sim_gen, pal);
                }
                if let Some(anchor) = bars.key_swings_rect {
                    sim.paint_hovered_swing_spotlight(ui, pal);
                    sim.show_key_swings_popout(ui, anchor, assets, sim_tx, sim_gen, pal);
                }
                if let Some(lsum) = sim.summary()
                    && lsum.partial_effects > 0
                {
                    let warn_txt = if current_lang() == Language::Ru {
                        format!(
                            "⚠ {} {}",
                            lsum.partial_effects,
                            ru_plural(
                                lsum.partial_effects as u64,
                                "упрощённый эффект",
                                "упрощённых эффекта",
                                "упрощённых эффектов"
                            )
                        )
                    } else {
                        format!(
                            "⚠ {} partial {}",
                            lsum.partial_effects,
                            if lsum.partial_effects == 1 {
                                "effect"
                            } else {
                                "effects"
                            }
                        )
                    };
                    let g =
                        ui.painter()
                            .layout_no_wrap(warn_txt, mono(TYPE_BODY), pal.semantic_warn);
                    let w_rect = Rect::from_min_size(
                        Pos2::new(act_rect.right() - g.size().x, act_rect.center().y - 9.0),
                        Vec2::new(g.size().x, 18.0),
                    );
                    ui.painter().galley(w_rect.min, g, pal.semantic_warn);
                    let w_resp = ui.interact(
                        w_rect,
                        ui.make_persistent_id("live_partial_effect_warn"),
                        Sense::hover(),
                    );
                    if w_resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::Help);
                    }
                    let tip = if lsum.partial_details.is_empty() {
                        t(
                            "Some combat effects were simplified in simulation.",
                            "Некоторые эффекты боя были упрощены в симуляции.",
                        )
                        .to_owned()
                    } else {
                        lsum.partial_details.join("\n")
                    };
                    w_resp.on_hover_text(tip);
                }
            }
        }
        RoundSel::Final => {
            let last_round = detail.rounds.last();
            let last_idx = detail.rounds.len().saturating_sub(1);
            let can_open_last = last_round.is_some_and(|r| {
                !r.friendly_board.is_empty() || !r.opponent_board.is_empty() || r.has_combat
            });

            let (title_rect, _) =
                ui.allocate_exact_size(Vec2::new(avail_w, DETAIL_TITLE_H), Sense::hover());
            let cy = title_rect.center().y;
            if can_open_last {
                let edit_w = if current_lang() == Language::Ru {
                    114.0_f32
                } else {
                    104.0_f32
                };
                let edit_rect = Rect::from_min_size(
                    Pos2::new(title_rect.right() - edit_w, cy - 11.0),
                    Vec2::new(edit_w, 22.0),
                );
                let clicked = {
                    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(edit_rect));
                    hairline_action(&mut child, t("Review last Rd", "Посл. раунд"), false, true)
                        .clicked()
                };
                if clicked {
                    state.select(RoundSel::Round(last_idx), true);
                }
            }

            let final_title = if summary.is_live {
                t("Final state · Live match", "Итог · Живой матч").to_owned()
            } else if summary.is_incomplete {
                t("Final state · Incomplete", "Итог · Не завершён").to_owned()
            } else if summary.placement == Some(1) {
                t("Final state · #1 Lobby victory", "Итог · #1 Победа в лобби").to_owned()
            } else if let Some(pl) = summary.placement {
                if current_lang() == Language::Ru {
                    format!("Итог · Место #{pl}")
                } else {
                    format!("Final state · Placed #{pl}")
                }
            } else {
                t("Final state", "Итог").to_owned()
            };
            ui.painter().text(
                Pos2::new(title_rect.left(), cy),
                Align2::LEFT_CENTER,
                final_title,
                sans_bold(TYPE_CARD),
                pal.text_primary,
            );

            let scene_h = (detail_h - DETAIL_TITLE_H - 4.0).max(130.0);
            let (scene_rect, _) =
                ui.allocate_exact_size(Vec2::new(avail_w, scene_h), Sense::hover());
            ui.scope_builder(egui::UiBuilder::new().max_rect(scene_rect), |ui| {
                paint_final_state_scene(ui, scene_rect, summary, state, last_round, assets, pal);
            });
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_centered_hero_cluster(
    ui: &mut egui::Ui,
    avail_w: f32,
    hero_h: f32,
    hero_card_id: &str,
    hero_name: &str,
    tier: u8,
    hp: Option<u16>,
    mods: &[&str],
    hs_build: u32,
    assets: &mut SharedAssets,
    pal: Palette,
) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(avail_w, hero_h), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let cy = rect.center().y;
    let cx = rect.center().x;
    let port_h = (hero_h - 8.0).clamp(48.0, 88.0);
    let port_w = (port_h * (48.0 / 56.0)).round();
    let port_rect = Rect::from_center_size(Pos2::new(cx, cy), Vec2::new(port_w, port_h));
    assets.paint_hero_portrait(ui, port_rect, hero_card_id, pal);
    let hero_ctx_resp = ui.interact(
        port_rect,
        ui.make_persistent_id(("cinder_ov_hero_ctx", hero_card_id, hp.is_some())),
        Sense::click(),
    );
    attach_card_link_context_menu(&hero_ctx_resp, hero_card_id, false, assets);
    let info = assets.hero_display_info(hero_card_id, hero_name);
    if ui.rect_contains_pointer(port_rect)
        && (info.skin_name.is_some() || info.hero_power_name.is_some())
    {
        show_hero_hover_tooltip(ui.ctx(), port_rect, &info, assets, pal);
    }

    // Left wing: trinkets/mods anchored left of portrait (Hero Powers stay strictly on the right)
    let mod_sq = (hero_h * 0.50).clamp(28.0, 44.0);
    let mod_gap = 6.0_f32;
    let visible_mods: Vec<&str> = mods
        .iter()
        .copied()
        .filter(|cid| !is_hero_power_card_id(cid, assets.cards()))
        .collect();
    for (i, cid) in visible_mods.into_iter().enumerate() {
        let sx = port_rect.left() - 14.0 - mod_sq - i as f32 * (mod_sq + mod_gap);
        if sx < rect.left() {
            break;
        }
        let mr = Rect::from_min_size(Pos2::new(sx, cy - mod_sq * 0.5), Vec2::splat(mod_sq));
        let tint = classify_trinket_tint(cid, i, assets.cards());
        let hist_cost = historical_trinket_cost_for_build(cid, hs_build);
        assets.paint_trinket_token_with_cost(
            ui,
            mr,
            cid,
            tint,
            None,
            hist_cost.map(Some),
            Color32::WHITE,
            pal,
        );
        let mod_resp = ui.interact(
            mr,
            ui.make_persistent_id(("cinder_ov_mod_ctx", cid, i, hp.is_some())),
            Sense::click(),
        );
        attach_card_link_context_menu(&mod_resp, cid, false, assets);
        if historical_card_for_build(cid, hs_build).is_some() {
            let dot_pos = Pos2::new(mr.right() - 4.0, mr.top() + 4.0);
            ui.painter().circle_filled(dot_pos, 3.2, Color32::BLACK);
            ui.painter().circle_filled(dot_pos, 2.2, pal.accent_coral);
        }
        if ui.rect_contains_pointer(mr) {
            assets.show_tile_card_preview(ui.ctx(), mr, cid, Some(hs_build));
        }
    }

    // Right wing: Hero base name + Tier + HP in strong contrast
    let rx = port_rect.right() + 12.0;
    let display_name = if hero_name.is_empty() || hero_name == hero_card_id {
        info.base_name.as_str()
    } else {
        hero_name
    };
    let name_g = ui.painter().layout_no_wrap(
        display_name.to_owned(),
        sans_bold(TYPE_CARD),
        pal.text_primary,
    );
    ui.painter().galley(
        Pos2::new(rx, cy - 10.0 - name_g.size().y * 0.5),
        name_g,
        pal.text_primary,
    );
    let stats_lbl = if current_lang() == Language::Ru {
        match hp {
            Some(h) => format!("Тир {tier} · {h} ОЗ"),
            None => format!("Тир {tier} · Призрак"),
        }
    } else {
        match hp {
            Some(h) => format!("Tier {tier} · {h} HP"),
            None => format!("Tier {tier} · Ghost"),
        }
    };
    let stats_g = ui
        .painter()
        .layout_no_wrap(stats_lbl, mono(TYPE_BODY), pal.text_secondary);
    ui.painter().galley(
        Pos2::new(rx, cy + 9.0 - stats_g.size().y * 0.5),
        stats_g,
        pal.text_secondary,
    );
}

#[allow(clippy::too_many_arguments)]
fn paint_centered_board_tokens(
    ui: &mut egui::Ui,
    avail_w: f32,
    token_w: f32,
    token_h: f32,
    slot_gap: f32,
    board: &[Minion],
    hs_build: u32,
    assets: &mut SharedAssets,
    pal: Palette,
) {
    let (row_rect, _) = ui.allocate_exact_size(Vec2::new(avail_w, token_h + 2.0), Sense::hover());
    if !ui.is_rect_visible(row_rect) {
        return;
    }
    let count = board.len().min(7);
    if count == 0 {
        ui.painter().text(
            row_rect.center(),
            Align2::CENTER_CENTER,
            t("No minions", "Нет существ"),
            sans(12.0),
            pal.text_muted,
        );
        return;
    }
    let total_w = count as f32 * token_w + (count - 1) as f32 * slot_gap;
    let start_x = row_rect.center().x - total_w * 0.5;
    let top_y = row_rect.center().y - token_h * 0.5;
    for (i, minion) in board.iter().take(7).enumerate() {
        let tx = start_x + i as f32 * (token_w + slot_gap);
        let tr = Rect::from_min_size(Pos2::new(tx, top_y), Vec2::new(token_w, token_h));
        assets.paint_minion_token_in_rect_with_build(ui, tr, minion, false, Some(hs_build));
        if let Some(cid) = minion.card_id.as_deref() {
            let tok_resp = ui.interact(
                tr,
                ui.make_persistent_id(("cinder_ov_final_tok_ctx", i, cid)),
                Sense::click(),
            );
            attach_card_link_context_menu(&tok_resp, cid, minion.golden.unwrap_or(false), assets);
        }
        if ui.rect_contains_pointer(tr) {
            assets.show_card_preview_tooltip_with_build(ui.ctx(), tr, minion, Some(hs_build));
        }
    }
}

fn paint_sword_divider_row(ui: &mut egui::Ui, avail_w: f32, height: f32, pal: Palette) {
    let (div_rect, _) = ui.allocate_exact_size(Vec2::new(avail_w, height), Sense::hover());
    if !ui.is_rect_visible(div_rect) {
        return;
    }
    let y = div_rect.center().y.floor() + 0.5;
    let cx = div_rect.center().x;
    let p = ui.painter();
    p.line_segment(
        [Pos2::new(div_rect.left(), y), Pos2::new(cx - 18.0, y)],
        Stroke::new(1.0, pal.row_hairline),
    );
    p.line_segment(
        [Pos2::new(cx + 18.0, y), Pos2::new(div_rect.right(), y)],
        Stroke::new(1.0, pal.row_hairline),
    );
    paint_crossed_swords(
        p,
        Pos2::new(cx, div_rect.center().y),
        12.0,
        pal.text_secondary,
    );
}

#[allow(clippy::too_many_arguments)]
fn paint_final_state_scene(
    ui: &mut egui::Ui,
    scene_rect: Rect,
    summary: &MatchSummaryEntry,
    state: &OverviewState,
    last_round: Option<&RoundEntry>,
    assets: &mut SharedAssets,
    pal: Palette,
) {
    let avail_w = scene_rect.width();
    let rem_h = scene_rect.height();
    let card_h = 84.0_f32;
    let mid_h = DETAIL_MID_H;
    let hero_h = if rem_h >= 320.0 { 72.0 } else { 0.0 };
    let board_h = (rem_h - card_h - mid_h - hero_h - 16.0).max(60.0);
    let slot_gap = 8.0_f32;
    let token_w = ((avail_w - 6.0 * slot_gap - 16.0) / 7.0)
        .min((board_h - 4.0) / 1.18)
        .clamp(44.0, 120.0);
    let token_h = (token_w * 1.18).round();

    let (summary_rect, _) = ui.allocate_exact_size(Vec2::new(avail_w, card_h), Sense::hover());
    let card_w = avail_w.min(620.0);
    let card_r = Rect::from_center_size(summary_rect.center(), Vec2::new(card_w, card_h - 8.0));
    ui.painter().rect(
        card_r,
        CornerRadius::ZERO,
        pal.surface,
        Stroke::new(1.0, pal.hairline),
        StrokeKind::Inside,
    );

    let p_col = placement_color(
        pal,
        summary.mode,
        summary.placement,
        summary.is_incomplete,
        summary.is_live,
    );
    let ru = current_lang() == Language::Ru;
    let headline = if summary.is_live {
        t("Match in progress", "Матч идёт").to_owned()
    } else if summary.is_incomplete {
        let reason = summary.incomplete_reason.as_deref().unwrap_or(t(
            "Match ended before completion",
            "Матч завершился раньше времени",
        ));
        if ru {
            format!("Не завершён · {reason}")
        } else {
            format!("Incomplete · {reason}")
        }
    } else if summary.placement == Some(1) {
        t("#1 · Won the lobby", "#1 · Победа в лобби").to_owned()
    } else if let Some(last) = last_round {
        let opp_base = state
            .model
            .opponent_names
            .last()
            .map(String::as_str)
            .unwrap_or(t("Opponent", "Соперник"));
        let pl_lbl = summary
            .placement
            .map_or_else(|| t("Final", "Итог").to_owned(), |pl| format!("#{pl}"));
        if ru {
            format!("{pl_lbl} · Выбил {opp_base} в раунде {}", last.round)
        } else {
            format!(
                "{pl_lbl} · Eliminated by {opp_base} in Round {}",
                last.round
            )
        }
    } else {
        t(
            "No elimination round recorded",
            "Раунд выбывания не записан",
        )
        .to_owned()
    };

    let final_tier = last_round.map_or(1, |r| r.friendly_tier);
    let post_hp = state.model.hp.last().copied().unwrap_or(0);
    let hp_detail = match last_round {
        Some(last) => match last.actual_damage {
            Some(d) if d < 0 => {
                if ru {
                    format!(
                        "Итоговый тир {final_tier} · {} ОЗ до рд {} → {} ОЗ после ({d})",
                        last.friendly_hp, last.round, post_hp
                    )
                } else {
                    format!(
                        "Final Tier {final_tier} · {} HP before Rd {} → {} HP after ({d})",
                        last.friendly_hp, last.round, post_hp
                    )
                }
            }
            Some(d) if d > 0 => {
                if ru {
                    format!(
                        "Итоговый тир {final_tier} · {post_hp} ОЗ (Победа рд {} +{d})",
                        last.round
                    )
                } else {
                    format!(
                        "Final Tier {final_tier} · {post_hp} HP (Won Rd {} +{d})",
                        last.round
                    )
                }
            }
            _ => {
                if ru {
                    format!("Итоговый тир {final_tier} · {post_hp} ОЗ")
                } else {
                    format!("Final Tier {final_tier} · {post_hp} HP")
                }
            }
        },
        None => {
            if ru {
                format!("Итоговый тир {final_tier}")
            } else {
                format!("Final Tier {final_tier}")
            }
        }
    };

    ui.painter().text(
        Pos2::new(card_r.center().x, card_r.center().y - 12.0),
        Align2::CENTER_CENTER,
        headline,
        sans_bold(TYPE_CARD),
        p_col,
    );
    ui.painter().text(
        Pos2::new(card_r.center().x, card_r.center().y + 12.0),
        Align2::CENTER_CENTER,
        hp_detail,
        mono(TYPE_BODY),
        pal.text_secondary,
    );

    paint_sword_divider_row(ui, avail_w, mid_h, pal);
    paint_centered_board_tokens(
        ui,
        avail_w,
        token_w,
        token_h,
        slot_gap,
        &summary.final_board,
        summary.hs_build,
        assets,
        pal,
    );
    if hero_h > 0.0 {
        ui.add_space(6.0);
        paint_centered_hero_cluster(
            ui,
            avail_w,
            hero_h,
            &summary.hero_card_id,
            &state.model.hero_base_name,
            final_tier,
            Some(post_hp),
            &[],
            summary.hs_build,
            assets,
            pal,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_choices_row(
    ui: &mut egui::Ui,
    avail_w: f32,
    row_h: f32,
    summary: &MatchSummaryEntry,
    state: &mut OverviewState,
    has_dirty_edits: bool,
    assets: &mut SharedAssets,
    pal: Palette,
) {
    let (rect, mut row_resp) = ui.allocate_exact_size(Vec2::new(avail_w, row_h), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let cy = rect.center().y;
    let sq = 28.0_f32;
    let sq_top = cy - sq * 0.5;
    let unpicked_border = if ui.ctx().style().visuals.dark_mode {
        Color32::from_rgb(0x26, 0x26, 0x26)
    } else {
        pal.hairline
    };

    let mut x = rect.left();
    let title_g = ui.painter().layout_no_wrap(
        t("Choices", "Выборы").to_owned(),
        mono(TYPE_EYEBROW),
        pal.text_secondary,
    );
    let title_w = title_g.size().x;
    ui.painter().galley(
        Pos2::new(x, cy - title_g.size().y * 0.5),
        title_g,
        pal.text_secondary,
    );
    x += title_w.max(46.0) + 12.0;

    let mut jump_to_round: Option<u32> = None;
    let choices_len = state.model.choices.len();
    for ci in 0..choices_len {
        let chip = &state.model.choices[ci];
        if x + 64.0 > rect.right() {
            break;
        }
        if ci > 0 {
            x += 8.0;
            let sx = x.floor() + 0.5;
            ui.painter().line_segment(
                [
                    Pos2::new(sx, rect.top() + 8.0),
                    Pos2::new(sx, rect.bottom() - 8.0),
                ],
                Stroke::new(1.0, pal.hairline),
            );
            x += 10.0;
        }
        match &chip.kind {
            ChoiceChipKind::Decision {
                round,
                label,
                options,
            } => {
                let lbl_g = ui.painter().layout_no_wrap(
                    label.clone(),
                    mono(TYPE_EYEBROW),
                    pal.text_secondary,
                );
                let lbl_w = lbl_g.size().x;
                let lbl_rect =
                    Rect::from_min_size(Pos2::new(x, cy - 11.0), Vec2::new(lbl_w + 4.0, 22.0));
                let lbl_resp = ui
                    .interact(
                        lbl_rect,
                        ui.make_persistent_id(("cinder_choice_lbl", ci)),
                        Sense::click(),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                if lbl_resp.clicked() {
                    jump_to_round = Some(*round);
                }
                ui.painter().galley(
                    Pos2::new(x, cy - lbl_g.size().y * 0.5),
                    lbl_g,
                    pal.text_secondary,
                );
                x += lbl_w + 8.0;

                for (oi, (card_id, picked, cost, suffix)) in options.iter().enumerate() {
                    if x + sq > rect.right() {
                        break;
                    }
                    let tile_rect = Rect::from_min_size(Pos2::new(x, sq_top), Vec2::splat(sq));
                    let border = if *picked {
                        pal.accent_coral
                    } else {
                        unpicked_border
                    };
                    let badge = cost.map(|c| (c, *suffix));
                    assets.paint_square_tile_with_unit(
                        ui, tile_rect, card_id, *picked, border, badge, pal,
                    );
                    let tile_resp = ui
                        .interact(
                            tile_rect,
                            ui.make_persistent_id(("cinder_choice_opt", ci, oi)),
                            Sense::click(),
                        )
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    attach_card_link_context_menu(&tile_resp, card_id, false, assets);
                    if tile_resp.clicked() {
                        jump_to_round = Some(*round);
                    }
                    if ui.rect_contains_pointer(tile_rect) {
                        assets.show_tile_card_preview(
                            ui.ctx(),
                            tile_rect,
                            card_id,
                            Some(summary.hs_build),
                        );
                    }
                    x += sq + 4.0;
                }
            }
            ChoiceChipKind::Anomaly { card_id, label } => {
                if let Some(cid) = card_id
                    && x + sq + 80.0 <= rect.right()
                {
                    let tile_rect = Rect::from_min_size(Pos2::new(x, sq_top), Vec2::splat(sq));
                    assets.paint_square_tile(ui, tile_rect, cid, true, pal.gold_accent, None, pal);
                    let anom_resp = ui.interact(
                        tile_rect,
                        ui.make_persistent_id(("cinder_choice_anom", ci, cid)),
                        Sense::click(),
                    );
                    attach_card_link_context_menu(&anom_resp, cid, false, assets);
                    if ui.rect_contains_pointer(tile_rect) {
                        assets.show_tile_card_preview(
                            ui.ctx(),
                            tile_rect,
                            cid,
                            Some(summary.hs_build),
                        );
                    }
                    x += sq + 6.0;
                    let g = ui.painter().layout_no_wrap(
                        label.clone(),
                        mono(TYPE_EYEBROW),
                        pal.text_primary,
                    );
                    if x + g.size().x <= rect.right() {
                        ui.painter().galley(
                            Pos2::new(x, cy - g.size().y * 0.5),
                            g,
                            pal.text_primary,
                        );
                    }
                } else {
                    let g = ui.painter().layout_no_wrap(
                        label.clone(),
                        mono(TYPE_EYEBROW),
                        pal.text_secondary,
                    );
                    if x + g.size().x <= rect.right() {
                        let lr = Rect::from_min_size(
                            Pos2::new(x, cy - 10.0),
                            Vec2::new(g.size().x, 20.0),
                        );
                        ui.painter().galley(
                            Pos2::new(x, cy - g.size().y * 0.5),
                            g,
                            pal.text_secondary,
                        );
                        if ui.rect_contains_pointer(lr) {
                            row_resp = row_resp.on_hover_text(t(
                                "Match season mechanic",
                                "Сезонная механика матча",
                            ));
                        }
                    }
                }
            }
        }
    }
    let _ = row_resp;

    if let Some(target_round) = jump_to_round
        && let Some(pos) = state
            .model
            .cells
            .iter()
            .position(|c| c.round == target_round)
            .or_else(|| {
                (!state.model.cells.is_empty())
                    .then_some(target_round.saturating_sub(1) as usize)
                    .map(|idx| idx.min(state.model.cells.len() - 1))
            })
    {
        state.request_round_switch(RoundSel::Round(pos), has_dirty_edits);
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_collapsed_choices(
    ui: &mut egui::Ui,
    avail_w: f32,
    row_h: f32,
    summary: &MatchSummaryEntry,
    state: &mut OverviewState,
    has_dirty_edits: bool,
    assets: &mut SharedAssets,
    pal: Palette,
) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(avail_w, row_h), Sense::hover());
    let btn_rect = Rect::from_min_size(
        Pos2::new(rect.left(), rect.top() + 2.0),
        Vec2::new(110.0, row_h - 4.0),
    );
    let label = if state.choices_popover_open {
        t("Choices ▾", "Выборы ▾")
    } else {
        t("Choices ▸", "Выборы ▸")
    };
    let clicked = {
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(btn_rect));
        hairline_action(&mut child, label, state.choices_popover_open, true).clicked()
    };
    if clicked {
        state.choices_popover_open = !state.choices_popover_open;
    }

    if state.choices_popover_open {
        let pop_pos = Pos2::new(
            btn_rect.left(),
            (btn_rect.top() - CHOICES_H - 8.0).max(40.0),
        );
        egui::Area::new(Id::new("cinder_choices_popover"))
            .order(Order::Foreground)
            .fixed_pos(pop_pos)
            .show(ui.ctx(), |ui| {
                egui::Frame::new()
                    .fill(pal.surface)
                    .stroke(Stroke::new(1.0, pal.hairline))
                    .corner_radius(CornerRadius::ZERO)
                    .inner_margin(egui::Margin::symmetric(10, 4))
                    .show(ui, |ui| {
                        paint_choices_row(
                            ui,
                            (avail_w - 24.0).max(320.0),
                            CHOICES_H,
                            summary,
                            state,
                            has_dirty_edits,
                            assets,
                            pal,
                        );
                    });
            });
    }
}

fn paint_hairline_placeholder(ui: &mut egui::Ui, rect: Rect, pal: Palette) {
    let p = ui.painter();
    p.rect_stroke(
        rect.shrink(4.0),
        CornerRadius::ZERO,
        Stroke::new(1.0, pal.row_hairline),
        StrokeKind::Inside,
    );
}

pub(crate) fn build_open_sim_context(
    summary: &MatchSummaryEntry,
    detail: &MatchDetailRef<'_>,
    round_idx: usize,
    show_optimal: bool,
    review_action: Option<ReviewAction>,
) -> Option<OpenSimContext> {
    let round = detail.rounds.get(round_idx)?.clone();
    let friendly_modifiers = detail
        .modifiers
        .iter()
        .filter(|md| md.side == CombatSide::Friendly && u32::from(md.acquired_turn) <= round.round)
        .map(|md| md.card_id.clone())
        .collect();
    // `detail.modifiers` aggregates opposing trinkets/quests across all opponents
    // faced in the match without per-opponent attribution; populating them during
    // `load_round_preview` flashes every opponent's combined trinkets before
    // `hydrate_combat` loads that round's exact `CombatSnapshot`. Only preserve
    // match-level opposing modifiers for synthetic single-round preview matches.
    let use_match_opposing_fallback =
        !summary.is_live && summary.db_id.is_none() && detail.rounds.len() <= 1;
    let opponent_modifiers = if use_match_opposing_fallback {
        detail
            .modifiers
            .iter()
            .filter(|md| {
                md.side == CombatSide::Opposing && u32::from(md.acquired_turn) <= round.round
            })
            .map(|md| md.card_id.clone())
            .collect()
    } else {
        Vec::new()
    };
    let friendly_hp_history =
        build_hero_power_history(detail.rounds, round.round, CombatSide::Friendly, None);
    let target_opp =
        (!round.opponent_hero_id.is_empty()).then_some(round.opponent_hero_id.as_str());
    let opponent_hp_history =
        build_hero_power_history(detail.rounds, round.round, CombatSide::Opposing, target_opp);
    Some(OpenSimContext {
        match_key: summary.match_key.clone(),
        hero: if summary.hero_base_name.is_empty() {
            summary.hero.clone()
        } else {
            summary.hero_base_name.clone()
        },
        hero_card_id: summary.hero_card_id.clone(),
        round: round.clone(),
        friendly_modifiers,
        opponent_modifiers,
        friendly_hp_history,
        opponent_hp_history,
        active_tribes: summary.active_tribes.clone(),
        order_audit: round.order_audit,
        show_optimal,
        review_action,
    })
}

#[derive(Clone, Copy, Debug, Default)]
struct ActionBarRects {
    order_rect: Option<Rect>,
    test_tech_rect: Option<Rect>,
    replay_rect: Option<Rect>,
    key_swings_rect: Option<Rect>,
    right_zone_rect: Option<Rect>,
}

#[allow(clippy::too_many_arguments)]
fn show_round_action_bar(
    ui: &mut egui::Ui,
    act_rect: Rect,
    avail_w: f32,
    round: Option<&RoundEntry>,
    has_edits: bool,
    both_boards: bool,
    default_opt_label: &str,
    allow_live_precalc: bool,
    sim: &mut SimulatorView,
    assets: &SharedAssets,
    sim_tx: &Sender<SimJob>,
    sim_gen: &AtomicU64,
    pal: Palette,
) -> ActionBarRects {
    let compact_actions = avail_w < 640.0;
    let round_audit = round.map(classify_round_order_audit);
    let audit_verdict = (!has_edits)
        .then_some(round_audit.as_ref())
        .flatten()
        .cloned();

    let mut order_slot_w = 0.0_f32;
    let mut tech_slot_w = 0.0_f32;
    if !compact_actions {
        let ru = current_lang() == Language::Ru;
        let order_candidates: &[&str] = if ru {
            &[
                "Лучший порядок",
                "Лучший +99%",
                "Уже оптимально",
                "Сбросить порядок",
                "Оптимизация…",
            ]
        } else {
            &[
                "Optimize order",
                "Best order +99%",
                "Already optimal",
                "Revert order",
                "Optimizing…",
            ]
        };
        for cand in order_candidates {
            order_slot_w = order_slot_w.max(measure_hairline_icon_action_width(ui, cand));
        }
        if let Some(AuditOrderVerdict::BetterAvailable { button_label, .. }) = &round_audit {
            order_slot_w = order_slot_w.max(measure_hairline_icon_action_width(ui, button_label));
        }

        let tech_candidates: &[&str] = if ru {
            &["Проверить тех", "Нет тех-плюса", "Тех +99%", "Поиск…"]
        } else {
            &["Test tech", "Test tech +99%", "No tech gains", "Scanning…"]
        };
        for cand in tech_candidates {
            tech_slot_w = tech_slot_w.max(measure_hairline_icon_action_width(ui, cand));
        }
    }

    let can_reorder = if let Some(r) = round {
        r.friendly_board.len() >= 2 && !r.opponent_board.is_empty()
    } else {
        sim.friendly.len() >= 2 && !sim.opponent.is_empty()
    };
    let show_order_slot = sim.is_order_optimal()
        || matches!(
            audit_verdict,
            Some(
                AuditOrderVerdict::BetterAvailable { .. }
                    | AuditOrderVerdict::AlreadyOptimal { .. }
            )
        )
        || can_reorder;

    let inner = act_rect.shrink2(Vec2::new(0.0, 1.0));
    let mut out = ActionBarRects::default();
    let mut left_end_x = inner.left();
    let mut order_status_badge: Option<(String, String, bool)> = None;

    {
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(inner));
        child.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let opt_min_w = (!compact_actions).then_some(order_slot_w);
            let tech_min_w = (!compact_actions).then_some(tech_slot_w);

            if show_order_slot {
                let order_resp = if sim.is_order_optimal() && sim.can_revert_order() {
                    let (opt_lbl, opt_tip, is_improved) =
                        format_optimize_status(true, sim.optimize_outcome());
                    let resp = hairline_icon_action_sized(
                        ui,
                        ActionIcon::Revert,
                        t("Revert order", "Сбросить порядок"),
                        compact_actions,
                        false,
                        true,
                        opt_min_w,
                    );
                    let resp = if compact_actions {
                        resp
                    } else {
                        resp.on_hover_text(&opt_tip)
                    };
                    if resp.clicked() {
                        sim.revert_order(Some(ui.ctx()), assets.cards(), sim_tx, sim_gen);
                    }
                    order_status_badge = Some((opt_lbl, opt_tip, is_improved));
                    resp
                } else if sim.is_order_optimal() {
                    let (opt_lbl, opt_tip, _) =
                        format_optimize_status(false, sim.optimize_outcome());
                    let resp = hairline_icon_action_sized(
                        ui,
                        ActionIcon::SwapOrder,
                        &opt_lbl,
                        compact_actions,
                        false,
                        false,
                        opt_min_w,
                    );
                    if compact_actions {
                        resp
                    } else {
                        resp.on_hover_text(opt_tip)
                    }
                } else if let Some(AuditOrderVerdict::BetterAvailable {
                    button_label,
                    tooltip,
                }) = &audit_verdict
                {
                    if sim.is_optimizing() {
                        hairline_icon_action_sized(
                            ui,
                            ActionIcon::SwapOrder,
                            t("Optimizing…", "Оптимизация…"),
                            compact_actions,
                            false,
                            false,
                            opt_min_w,
                        )
                    } else {
                        let resp = hairline_icon_action_sized(
                            ui,
                            ActionIcon::SwapOrder,
                            button_label,
                            compact_actions,
                            true,
                            true,
                            opt_min_w,
                        );
                        let resp = if compact_actions {
                            resp
                        } else {
                            resp.on_hover_text(tooltip)
                        };
                        if resp.clicked() {
                            sim.trigger_best_order(assets.cards(), sim_tx);
                        }
                        resp
                    }
                } else if let Some(AuditOrderVerdict::AlreadyOptimal { tooltip }) = &audit_verdict
                {
                    let resp = hairline_icon_action_sized(
                        ui,
                        ActionIcon::SwapOrder,
                        t("Already optimal", "Уже оптимально"),
                        compact_actions,
                        false,
                        false,
                        opt_min_w,
                    );
                    if compact_actions {
                        resp
                    } else {
                        resp.on_hover_text(tooltip)
                    }
                } else {
                    let lbl = if sim.is_optimizing() {
                        t("Optimizing…", "Оптимизация…")
                    } else {
                        default_opt_label
                    };
                    let resp = hairline_icon_action_sized(
                        ui,
                        ActionIcon::SwapOrder,
                        lbl,
                        compact_actions,
                        false,
                        !sim.is_optimizing(),
                        opt_min_w,
                    );
                    let resp = if compact_actions {
                        resp
                    } else {
                        resp.on_hover_text(t(
                            "Find highest-winrate minion positioning",
                            "Найти лучший порядок существ",
                        ))
                    };
                    if resp.clicked() {
                        sim.trigger_best_order(assets.cards(), sim_tx);
                    }
                    resp
                };
                out.order_rect = Some(order_resp.rect);
                left_end_x = left_end_x.max(order_resp.rect.right());
            }

            if both_boards {
                sim.ensure_tech_precalc(assets.cards(), sim_tx, sim_gen, allow_live_precalc);
                let ru = current_lang() == Language::Ru;
                let (tech_lbl, tech_accent, tech_enabled, tech_tip) =
                    match sim.tech_button_state(sim_gen) {
                        TechButtonState::ScanningForeground => (
                            t("Scanning…", "Поиск…").to_owned(),
                            true,
                            false,
                            t("Scanning tech minions…", "Поиск тех-существ…").to_owned(),
                        ),
                        TechButtonState::HasGains {
                            count,
                            top_delta,
                            top_label,
                        } => {
                            let pct = format_tech_gain_pct(top_delta);
                            let lbl = if ru {
                                format!("Тех {pct}")
                            } else {
                                format!("Test tech {pct}")
                            };
                            let tip = if ru {
                                format!(
                                    "Найдено тех-замен: {count} (лучшая: {top_label} {top_delta:+.1}%)"
                                )
                            } else {
                                format!(
                                    "{count} tech swaps found (best: {top_label} {top_delta:+.1}%)"
                                )
                            };
                            (lbl, sim.is_tech_popout_open(), true, tip)
                        }
                        TechButtonState::NoGains => (
                            t("No tech gains", "Нет тех-плюса").to_owned(),
                            false,
                            false,
                            t(
                                "No tech swaps improved winrate (≥+0.5%) for this target. Select another minion to test replacing it.",
                                "Ни одна тех-замена не дала ≥+0.5% к победе. Выберите другое существо для проверки.",
                            )
                            .to_owned(),
                        ),
                        TechButtonState::Idle => (
                            t("Test tech", "Проверить тех").to_owned(),
                            sim.is_tech_popout_open(),
                            true,
                            t(
                                "Test swapping in Tavern tech minions",
                                "Проверить замену на тех-существ",
                            )
                            .to_owned(),
                        ),
                    };

                let tech_resp = hairline_icon_action_sized(
                    ui,
                    ActionIcon::TechScan,
                    &tech_lbl,
                    compact_actions,
                    tech_accent,
                    tech_enabled,
                    tech_min_w,
                );
                let tech_resp = if compact_actions {
                    tech_resp
                } else {
                    tech_resp.on_hover_text(tech_tip)
                };
                out.test_tech_rect = Some(tech_resp.rect);
                left_end_x = left_end_x.max(tech_resp.rect.right());
                if tech_resp.clicked() {
                    if sim.is_tech_popout_open() {
                        sim.close_tech_popout();
                    } else {
                        sim.trigger_tech_scan(assets.cards(), sim_tx, sim_gen);
                    }
                }

                let replay_resp = hairline_icon_action(
                    ui,
                    ActionIcon::ReplayLoss,
                    t("Replay worst loss", "Худший проигрыш"),
                    compact_actions,
                    false,
                    true,
                );
                let replay_resp = if compact_actions {
                    replay_resp
                } else {
                    replay_resp.on_hover_text(t(
                        "Step through the worst simulated outcome",
                        "Посмотреть худший исход симуляции",
                    ))
                };
                out.replay_rect = Some(replay_resp.rect);
                left_end_x = left_end_x.max(replay_resp.rect.right());
                if replay_resp.clicked() {
                    sim.ensure_replay_worst_loss(assets.cards(), sim_tx, sim_gen);
                }

                let swings_lbl = if sim.is_key_swings_scanning() {
                    t("Analyzing…", "Анализ…")
                } else {
                    t("Key swings", "Факторы боя")
                };
                let swings_resp = hairline_icon_action(
                    ui,
                    ActionIcon::KeySwings,
                    swings_lbl,
                    compact_actions,
                    sim.is_key_swings_popout_open(),
                    true,
                );
                let swings_resp = if compact_actions {
                    swings_resp
                } else {
                    swings_resp.on_hover_text(t(
                        "Show the RNG forks (first attack, scam hits, value trades, snipes) that swing this fight",
                        "Показать ключевые факторы боя (первый удар, скам, размены, снайп)",
                    ))
                };
                out.key_swings_rect = Some(swings_resp.rect);
                left_end_x = left_end_x.max(swings_resp.rect.right());
                if swings_resp.clicked() {
                    if sim.is_key_swings_popout_open() {
                        sim.close_key_swings_popout();
                    } else {
                        sim.trigger_key_swings(assets.cards(), sim_tx, sim_gen);
                    }
                }
            }
        });
    }

    let show_revert_tech = both_boards && sim.can_revert_tech() && !sim.is_tech_popout_open();
    if show_revert_tech || order_status_badge.is_some() {
        let right_rect = Rect::from_min_max(Pos2::new(left_end_x + 10.0, inner.top()), inner.max);
        if right_rect.width() >= 40.0 {
            out.right_zone_rect = Some(right_rect);
            let mut right_ui = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(right_rect)
                    .layout(egui::Layout::right_to_left(egui::Align::Center)),
            );
            right_ui.spacing_mut().item_spacing.x = 8.0;
            if show_revert_tech
                && hairline_icon_action(
                    &mut right_ui,
                    ActionIcon::Revert,
                    t("Revert tech", "Убрать тех"),
                    compact_actions,
                    false,
                    true,
                )
                .clicked()
            {
                sim.revert_tech(Some(ui.ctx()), assets.cards(), sim_tx, sim_gen);
            }
            if let Some((opt_lbl, opt_tip, is_improved)) = order_status_badge {
                let opt_col = if is_improved {
                    pal.semantic_win
                } else {
                    pal.text_secondary
                };
                right_ui
                    .add(
                        egui::Label::new(
                            egui::RichText::new(opt_lbl)
                                .font(mono(TYPE_BODY))
                                .color(opt_col),
                        )
                        .truncate(),
                    )
                    .on_hover_text(opt_tip);
            }
        }
    }

    out
}

fn format_optimize_status(
    moved: bool,
    outcome: Option<&crate::models::OptimizeOutcome>,
) -> (String, String, bool) {
    let ru = current_lang() == Language::Ru;
    if !moved {
        let mut tip = t(
            "No better ordering found (win % and avg damage taken unchanged).",
            "Лучшей расстановки не найдено (% побед и средний урон без изменений).",
        )
        .to_owned();
        if let Some(note) = outcome.map(|o| o.note.trim()).filter(|n| !n.is_empty()) {
            tip.push('\n');
            tip.push_str(note);
        }
        return (
            t("Already optimal", "Уже оптимально").to_owned(),
            tip,
            false,
        );
    }

    let Some(out) = outcome else {
        return (
            t("Order optimized", "Порядок улучшен").to_owned(),
            t(
                "Click Revert order to restore original positioning.",
                "Нажмите «Сбросить порядок», чтобы вернуть исходную расстановку.",
            )
            .to_owned(),
            true,
        );
    };

    let d_win = out.delta_win_pct;
    let d_dmg = out.delta_avg_dmg_taken;
    let mut parts = Vec::new();
    if d_win >= 1.0 {
        parts.push(if ru {
            format!("+{d_win:.0}% поб.")
        } else {
            format!("+{d_win:.0}% win")
        });
    } else if d_win > 0.15 {
        parts.push(if ru {
            format!("+{d_win:.1}% поб.")
        } else {
            format!("+{d_win:.1}% win")
        });
    }
    if d_dmg <= -0.2 {
        parts.push(if ru {
            format!("{d_dmg:.1} ср. ур.")
        } else {
            format!("{d_dmg:.1} avg dmg")
        });
    }
    let label = if parts.is_empty() {
        t("Order optimized", "Порядок улучшен").to_owned()
    } else if ru {
        format!("Улучшено · {}", parts.join(" · "))
    } else {
        format!("Optimized · {}", parts.join(" · "))
    };
    let mut tip = if ru {
        format!("Победа {d_win:+.1}% · Ср. получ. урон {d_dmg:+.1} ОЗ")
    } else {
        format!("Win {d_win:+.1}% · Avg dmg taken {d_dmg:+.1} HP")
    };
    if !out.note.trim().is_empty() {
        tip.push('\n');
        tip.push_str(out.note.trim());
    }
    tip.push('\n');
    tip.push_str(t(
        "Click Revert order to restore original positioning.",
        "Нажмите «Сбросить порядок», чтобы вернуть исходную расстановку.",
    ));
    (label, tip, true)
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum AuditOrderVerdict {
    NotApplicable,
    NeedsManualCheck,
    AlreadyOptimal {
        tooltip: String,
    },
    BetterAvailable {
        button_label: String,
        tooltip: String,
    },
}

fn classify_round_order_audit(round: &RoundEntry) -> AuditOrderVerdict {
    if round.friendly_board.len() < 2 || round.opponent_board.is_empty() {
        return AuditOrderVerdict::NotApplicable;
    }

    if let Some(a) = round.order_audit.as_ref() {
        // Reject stale audits computed under a different snapshot mode or sim rule version
        // (e.g., PreCombat before an unmodeled Start-of-Combat card vs FirstAttack displayed odds).
        if let Some(pred_win) = round.predicted_win_pct
            && (a.played_win_pct - pred_win).abs() > 10.0
        {
            return AuditOrderVerdict::NeedsManualCheck;
        }
        let ru = current_lang() == Language::Ru;
        let d_win = a.best_win_pct - a.played_win_pct;
        let d_dmg = a.best_avg_dmg_taken - a.played_avg_dmg_taken;
        if a.best_order != a.played_order && (d_win >= 1.0 || (d_win >= -0.05 && d_dmg <= -0.2)) {
            let button_label = if d_win >= 1.0 {
                if ru {
                    format!("Лучший +{d_win:.0}%")
                } else {
                    format!("Best order +{d_win:.0}%")
                }
            } else if ru {
                format!("Лучший {d_dmg:.1} ср.ур.")
            } else {
                format!("Best order {d_dmg:.1} avg dmg")
            };
            let tooltip = if ru {
                format!(
                    "Лучший из {} расстановок: Победа {d_win:+.1}% · Ср. получ. урон {d_dmg:+.1} ОЗ",
                    a.unique_perms
                )
            } else {
                format!(
                    "Best of {} unique orders: Win {d_win:+.1}% · Avg dmg taken {d_dmg:+.1} HP",
                    a.unique_perms
                )
            };
            return AuditOrderVerdict::BetterAvailable {
                button_label,
                tooltip,
            };
        }
        return AuditOrderVerdict::AlreadyOptimal {
            tooltip: if ru {
                format!(
                    "Проверено {} расстановок — нет порядка, повышающего шанс на ≥1% или снижающего урон на ≥0.2 ОЗ.",
                    a.unique_perms
                )
            } else {
                format!(
                    "Audited {} unique orders — no order improves win % by ≥1% or cuts avg damage by ≥0.2 HP.",
                    a.unique_perms
                )
            },
        };
    }

    if round.predicted_loss_pct == Some(0.0) && round.predicted_tie_pct == Some(0.0) {
        return AuditOrderVerdict::AlreadyOptimal {
            tooltip: t(
                "100% win with 0 damage taken — already optimal.",
                "100% победа без получения урона — уже оптимально.",
            )
            .to_owned(),
        };
    }

    let first = &round.friendly_board[0];
    let first_sig = (
        first.card_id.as_deref(),
        first.attack,
        first.health,
        first.golden,
        first.keywords.as_slice(),
    );
    let all_identical = round.friendly_board[1..].iter().all(|m| {
        (
            m.card_id.as_deref(),
            m.attack,
            m.health,
            m.golden,
            m.keywords.as_slice(),
        ) == first_sig
    });
    if all_identical {
        return AuditOrderVerdict::AlreadyOptimal {
            tooltip: t(
                "All friendly minions are identical — only 1 unique ordering.",
                "Все ваши существа одинаковы — доступна только 1 расстановка.",
            )
            .to_owned(),
        };
    }

    AuditOrderVerdict::NeedsManualCheck
}

#[cfg(test)]
mod tests {
    use super::{
        MatchDetailRef, OverviewModel, OverviewState, RoundSel, StripLayout, compute_luck,
        show_overview,
    };
    use crate::assets::SharedAssets;
    use crate::models::{GameMode, HistoryStore, MatchDetailEntry, MatchRecord, RoundEntry, Tribe};
    use crate::simulator::SimulatorView;
    use crate::theme::{Palette, ThemeMode, apply_theme};
    use bg_storage::RoundOrderAuditRow;
    use eframe::egui::{self, Pos2, Rect, Vec2};
    use std::{
        collections::HashMap,
        sync::{Arc, atomic::AtomicU64, mpsc::channel},
    };

    fn mk_round(
        round: u32,
        w: Option<f32>,
        t: Option<f32>,
        l: Option<f32>,
        dmg: Option<i16>,
    ) -> RoundEntry {
        RoundEntry {
            round,
            opponent_hero_id: "TB_BaconShop_HERO_58".to_owned(),
            opponent_hero: "Malygos".to_owned(),
            opponent_ghost: false,
            opponent_tier: 4,
            friendly_tier: 4,
            friendly_hp: 30,
            opponent_hp: 24,
            predicted_win_pct: w,
            predicted_tie_pct: t,
            predicted_loss_pct: l,
            predicted_lethal_pct: None,
            predicted_death_pct: None,
            predicted_avg_dmg_dealt: None,
            predicted_avg_dmg_taken: None,
            first_attacker_win_pct: None,
            second_attacker_win_pct: None,
            pre_combat: true,
            partial_effects: 0,
            omitted_summary: String::new(),
            actual_damage: dmg,
            friendly_hero_power: None,
            opponent_hero_power: None,
            order_audit: None,
            friendly_board: Vec::new(),
            opponent_board: Vec::new(),
            has_combat: true,
        }
    }

    #[test]
    fn overview_strip_fits_28_rounds_at_min_width() {
        let min_content_w = 860.0 - f32::from(crate::theme::PAGE_PAD_X) * 2.0;
        let layout = StripLayout::compute(min_content_w, 28);
        assert_eq!(layout.total_cells, 29);
        assert!((layout.cell_w - 28.0).abs() < 0.01);
        assert!(!layout.overflows);
    }

    #[test]
    fn overview_strip_scrolls_only_above_28_rounds_at_min_width() {
        let min_content_w = 860.0 - f32::from(crate::theme::PAGE_PAD_X) * 2.0;
        let at_28 = StripLayout::compute(min_content_w, 28);
        assert!(!at_28.overflows);

        let at_29 = StripLayout::compute(min_content_w, 29);
        assert!(at_29.overflows);
        assert!(at_29.content_w > min_content_w);
    }

    #[test]
    fn luck_matches_definition() {
        let two_rounds = vec![
            mk_round(1, Some(20.0), Some(0.0), Some(80.0), Some(6)),
            mk_round(2, Some(50.0), Some(0.0), Some(50.0), Some(0)),
        ];
        let lk2 = compute_luck(&two_rounds);
        assert_eq!(lk2.simulated_rounds, 2);
        assert_eq!(lk2.total, None);

        let rounds = vec![
            mk_round(1, Some(20.0), Some(80.0), Some(0.0), Some(5)),
            mk_round(2, Some(70.0), Some(0.0), Some(30.0), Some(-8)),
            mk_round(3, Some(50.0), Some(50.0), Some(0.0), Some(0)),
        ];
        let lk = compute_luck(&rounds);
        assert_eq!(lk.simulated_rounds, 3);
        let tot = lk.total.expect("3 rounds >= 3 threshold");
        assert!((tot - (-1.1)).abs() < 1e-4, "expected -1.1, got {tot}");
        assert_eq!(lk.upset_wins, 0);
        assert_eq!(lk.upset_losses, 1);
    }

    #[test]
    fn overview_model_rebuilds_only_on_revision_change() {
        let mut records = crate::models::demo_matches();
        let rec = records.remove(0);
        let mut history = HistoryStore::default();
        let key = rec.match_key.clone();
        let summary = Arc::new(crate::models::MatchSummaryEntry::from_match_record(
            &rec,
            &[],
        ));
        let detail = MatchDetailEntry::from_match_record(&rec);
        history.set_all(vec![Arc::clone(&summary)]);

        let ctx = egui::Context::default();
        let assets = SharedAssets::new(ctx, Arc::new(Vec::new()), Arc::new(HashMap::new()));
        let mut state = OverviewState::new(key);
        let dref = MatchDetailRef::from_detail(&detail);

        state.sync_model(&summary, Some(&dref), history.rev(), false, &assets);
        state.sync_model(&summary, Some(&dref), history.rev(), false, &assets);
        state.sync_model(&summary, Some(&dref), history.rev(), false, &assets);
        assert_eq!(state.model_rebuilds, 1);

        history.upsert(Arc::clone(&summary));
        state.sync_model(&summary, Some(&dref), history.rev(), false, &assets);
        assert_eq!(state.model_rebuilds, 2);
    }

    #[test]
    fn live_overview_auto_advances_unless_pinned() {
        let mut rec = MatchRecord {
            is_live: true,
            match_key: "live#1".to_owned(),
            db_id: None,
            timestamp_secs: 1_795_667_520,
            date_label: "Live".to_owned(),
            mode: GameMode::Solo,
            hero_card_id: "TB_BaconShop_HERO_18".to_owned(),
            hero: "Patches the Pirate".to_owned(),
            placement: None,
            is_incomplete: false,
            incomplete_reason: None,
            mmr_after: None,
            mmr_delta: None,
            tribe: Tribe::Pirates,
            duration_mins: 5,
            duration_secs: 0,
            final_board: Vec::new(),
            rounds: vec![
                mk_round(1, Some(50.0), Some(10.0), Some(40.0), Some(3)),
                mk_round(2, Some(55.0), Some(10.0), Some(35.0), Some(4)),
            ],
            hs_build: 237_001,
            season_tag: "BG37".to_owned(),
            active_mechanic: String::new(),
            decisions: Vec::new(),
            modifiers: Vec::new(),
        };
        let ctx = egui::Context::default();
        let assets = SharedAssets::new(ctx, Arc::new(Vec::new()), Arc::new(HashMap::new()));
        let mut state = OverviewState::new("live#1".to_owned());

        let sum1 = crate::models::MatchSummaryEntry::from_match_record(&rec, &[]);
        let dref1 = MatchDetailRef::from_record(&rec);
        state.sync_model(&sum1, Some(&dref1), 1, false, &assets);
        assert_eq!(state.selected, RoundSel::Round(1));

        rec.rounds
            .push(mk_round(3, Some(60.0), Some(10.0), Some(30.0), Some(5)));
        let sum2 = crate::models::MatchSummaryEntry::from_match_record(&rec, &[]);
        let dref2 = MatchDetailRef::from_record(&rec);
        state.sync_model(&sum2, Some(&dref2), 2, false, &assets);
        assert_eq!(state.selected, RoundSel::Round(2));

        state.select(RoundSel::Round(0), true);
        rec.rounds
            .push(mk_round(4, Some(45.0), Some(10.0), Some(45.0), Some(-4)));
        let sum3 = crate::models::MatchSummaryEntry::from_match_record(&rec, &[]);
        let dref3 = MatchDetailRef::from_record(&rec);
        state.sync_model(&sum3, Some(&dref3), 3, false, &assets);
        assert_eq!(state.selected, RoundSel::Round(0));
    }

    #[test]
    fn overview_hides_zero_noise_order_ev_and_audit_below_threshold() {
        let mut rec = crate::models::demo_matches().remove(0);
        let mut r = mk_round(1, Some(50.0), Some(10.0), Some(40.0), Some(-3));
        r.order_audit = Some(RoundOrderAuditRow {
            round: 1,
            played_order: vec![0, 1],
            best_order: vec![1, 0],
            played_win_pct: 50.0,
            best_win_pct: 50.4,
            played_death_pct: 0.0,
            best_death_pct: 0.0,
            played_avg_dmg_taken: 2.0,
            best_avg_dmg_taken: 1.98,
            played_rank: 2,
            unique_perms: 2,
        });
        rec.rounds = vec![r];
        let mut sum = crate::models::MatchSummaryEntry::from_match_record(&rec, &[]);
        sum.order_ev = Some(0.03);
        let dref = MatchDetailRef::from_record(&rec);
        let ctx = egui::Context::default();
        let assets = SharedAssets::new(ctx, Arc::new(Vec::new()), Arc::new(HashMap::new()));

        let model = OverviewModel::build(&sum, Some(&dref), &assets);
        assert_eq!(
            model.order_ev_total, None,
            "order EV < 0.1 must be suppressed"
        );
    }

    #[test]
    fn overview_dirty_edit_prompts_before_switching_round() {
        let mut state = OverviewState::new("m1".to_owned());
        state.selected = RoundSel::Round(3);
        state.editing = true;

        // With dirty edits, switching round sets pending_switch instead of changing selected.
        state.request_round_switch(RoundSel::Round(1), true);
        assert_eq!(state.selected, RoundSel::Round(3));
        assert!(state.pending_switch.is_some());

        // Without dirty edits, switching round applies immediately and clears editing.
        state.pending_switch = None;
        state.request_round_switch(RoundSel::Round(1), false);
        assert_eq!(state.selected, RoundSel::Round(1));
        assert!(!state.editing);
    }

    #[test]
    fn overview_renders_25_rounds_without_vertical_overflow_at_min_and_tall_windows() {
        let mut rec = crate::models::demo_matches().remove(0);
        rec.rounds = (1..=25)
            .map(|rd| mk_round(rd, Some(52.0), Some(10.0), Some(38.0), Some(3)))
            .collect();
        let sum = crate::models::MatchSummaryEntry::from_match_record(&rec, &[]);
        let dref = MatchDetailRef::from_record(&rec);
        let (sim_tx, _sim_rx) = channel();
        let sim_gen = AtomicU64::new(0);

        for (w, h) in [(860.0_f32, 560.0_f32), (1280.0, 720.0), (1920.0, 1080.0)] {
            let ctx = egui::Context::default();
            apply_theme(&ctx, ThemeMode::Dark);
            let mut assets =
                SharedAssets::new(ctx.clone(), Arc::new(Vec::new()), Arc::new(HashMap::new()));
            let mut state = OverviewState::new(rec.match_key.clone());
            let mut sim = SimulatorView::default();
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(w, h))),
                ..Default::default()
            };
            let _ = ctx.run(raw, |ctx| {
                let pal = Palette::of(ctx);
                egui::CentralPanel::default().show(ctx, |ui| {
                    show_overview(
                        ui,
                        &sum,
                        Some(MatchDetailRef {
                            rounds: dref.rounds,
                            decisions: dref.decisions,
                            modifiers: dref.modifiers,
                        }),
                        None,
                        1,
                        &mut state,
                        &mut sim,
                        &[],
                        &sim_tx,
                        &sim_gen,
                        &mut assets,
                        None,
                        pal,
                    );
                });
            });
            assert_eq!(state.model.cells.len(), 25);
            let min_w = 860.0 - f32::from(crate::theme::PAGE_PAD_X) * 2.0;
            assert!(!StripLayout::compute(min_w, 25).overflows);
        }
    }

    #[test]
    fn live_opponent_board_age_labels_and_opacity() {
        let pal = Palette::dark();
        let mut p = crate::models::LiveSimPayload {
            signature: 1,
            match_number: 1,
            round: 7,
            phase: bg_state_engine::Phase::Recruit,
            friendly_hero_card_id: String::new(),
            friendly_hero: "You".to_owned(),
            opponent_round: None,
            opponent_hero_card_id: String::new(),
            opponent_hero: "Boss".to_owned(),
            opponent_is_ghost: false,
            damage_cap: 15,
            friendly_tier: 4,
            opponent_tier: 4,
            friendly_hp: 30,
            opponent_hp: 30,
            friendly_armor: 0,
            opponent_armor: 0,
            friendly_hero_power: None,
            opponent_hero_power: None,
            friendly_board: Vec::new(),
            opponent_board: Vec::new(),
            friendly_modifiers: Vec::new(),
            opponent_modifiers: Vec::new(),
            active_tribes: Vec::new(),
            opponent_is_first_attack_snapshot: false,
            synthetic_combat: None,
        };

        let (lbl0, _, op0) = super::format_live_opponent_age(&p, pal);
        assert!(lbl0.contains("Waiting"));
        assert!((op0 - 1.0).abs() < 0.01);

        p.opponent_round = Some(6);
        let (lbl1, col1, op1) = super::format_live_opponent_age(&p, pal);
        assert!(lbl1.contains("1 round old"));
        assert_eq!(col1, pal.text_secondary);
        assert!((op1 - 1.0).abs() < 0.01);

        p.opponent_round = Some(5);
        let (lbl2, col2, op2) = super::format_live_opponent_age(&p, pal);
        assert!(lbl2.contains("2 rounds old"));
        assert_eq!(col2, pal.semantic_warn);
        assert!((op2 - 0.80).abs() < 0.01);

        p.opponent_round = Some(3);
        let (lbl4, col4, op4) = super::format_live_opponent_age(&p, pal);
        assert!(lbl4.contains("likely outdated"));
        assert_eq!(col4, pal.semantic_warn);
        assert!((op4 - 0.60).abs() < 0.01);
    }

    #[test]
    fn overview_round_loads_preview_immediately_without_sim_churn() {
        let mut rec = crate::models::demo_matches().remove(0);
        rec.db_id = Some(42);
        for r in &mut rec.rounds {
            r.has_combat = true;
        }
        let sum = crate::models::MatchSummaryEntry::from_match_record(&rec, &[]);
        let dref = MatchDetailRef::from_record(&rec);
        let (sim_tx, sim_rx) = channel();
        let sim_gen = AtomicU64::new(0);
        let ctx = egui::Context::default();
        apply_theme(&ctx, ThemeMode::Dark);
        let mut assets =
            SharedAssets::new(ctx.clone(), Arc::new(Vec::new()), Arc::new(HashMap::new()));
        let mut state = OverviewState::new(rec.match_key.clone());
        let mut sim = SimulatorView::default();

        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0))),
            ..Default::default()
        };
        let mut out_load = None;
        let _ = ctx.run(raw, |ctx| {
            let pal = Palette::of(ctx);
            egui::CentralPanel::default().show(ctx, |ui| {
                let out = show_overview(
                    ui,
                    &sum,
                    Some(MatchDetailRef {
                        rounds: dref.rounds,
                        decisions: dref.decisions,
                        modifiers: dref.modifiers,
                    }),
                    None,
                    1,
                    &mut state,
                    &mut sim,
                    &[],
                    &sim_tx,
                    &sim_gen,
                    &mut assets,
                    None,
                    pal,
                );
                out_load = out.load_review_stored.map(|(id, k, r, _)| (id, k, r));
            });
        });

        assert!(sim.loaded_review_key().is_some());
        assert!(out_load.is_some());
        assert!(
            sim_rx.try_recv().is_err(),
            "passive browsing must not enqueue unsolicited Monte Carlo sims"
        );
    }

    #[test]
    fn tier_spans_merge_consecutive_same_tier_rounds() {
        let spans = super::compute_tier_spans(&[1, 2, 3, 3, 4, 4, 5, 6, 6, 6, 6, 6, 6]);
        let got: Vec<(u8, usize, usize)> = spans
            .into_iter()
            .map(|s| (s.tier, s.start_idx, s.end_idx))
            .collect();
        assert_eq!(
            got,
            vec![
                (1, 0, 0),
                (2, 1, 1),
                (3, 2, 3),
                (4, 4, 5),
                (5, 6, 6),
                (6, 7, 12),
            ]
        );
    }

    #[test]
    fn timeline_tier_row_and_round_strip_never_overlap() {
        fn collect_texts(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
            match shape {
                egui::Shape::Text(t) => {
                    out.push((t.galley.text().to_owned(), t.visual_bounding_rect()));
                }
                egui::Shape::Vec(v) => {
                    for s in v {
                        collect_texts(s, out);
                    }
                }
                _ => {}
            }
        }

        let ctx = egui::Context::default();
        apply_theme(&ctx, ThemeMode::Dark);
        let tiers = [1_u8, 2, 3, 3, 4, 4, 5, 6, 6, 6, 6, 6, 6];
        let mut rec = crate::models::demo_matches().remove(0);
        rec.rounds = tiers
            .iter()
            .enumerate()
            .map(|(i, &t)| {
                let mut r = mk_round(i as u32 + 1, Some(52.0), Some(10.0), Some(38.0), Some(3));
                r.friendly_tier = t;
                r
            })
            .collect();
        let sum = crate::models::MatchSummaryEntry::from_match_record(&rec, &[]);
        let dref = MatchDetailRef::from_record(&rec);
        let mut state = OverviewState::new(rec.match_key.clone());
        let mut sim = SimulatorView::default();
        let (sim_tx, _sim_rx) = channel();
        let sim_gen = AtomicU64::new(0);
        let mut assets =
            SharedAssets::new(ctx.clone(), Arc::new(Vec::new()), Arc::new(HashMap::new()));

        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 760.0))),
            ..Default::default()
        };
        let output = ctx.run(raw, |ctx| {
            let pal = Palette::of(ctx);
            egui::CentralPanel::default().show(ctx, |ui| {
                show_overview(
                    ui,
                    &sum,
                    Some(MatchDetailRef {
                        rounds: dref.rounds,
                        decisions: dref.decisions,
                        modifiers: dref.modifiers,
                    }),
                    None,
                    1,
                    &mut state,
                    &mut sim,
                    &[],
                    &sim_tx,
                    &sim_gen,
                    &mut assets,
                    None,
                    pal,
                );
            });
        });

        let mut texts = Vec::new();
        for cs in &output.shapes {
            collect_texts(&cs.shape, &mut texts);
        }
        for (txt, _) in &texts {
            assert!(
                !txt.contains('◆') && !txt.contains('●'),
                "timeline text must not use missing glyph box characters: {txt:?}"
            );
        }

        let tier_lbl = texts
            .iter()
            .find(|(t, _)| t == "Tier")
            .map(|(_, r)| *r)
            .expect("missing Tier gutter label");
        let _rd_lbl = texts
            .iter()
            .find(|(t, _)| t == "Rd")
            .map(|(_, r)| *r)
            .expect("missing Rd gutter label");

        let r1_rect = texts
            .iter()
            .find(|(t, _)| t == "1")
            .map(|(_, r)| *r)
            .expect("missing Round 1 label");
        assert!(
            r1_rect.left() >= tier_lbl.right(),
            "Round 1 label ({r1_rect:?}) overlapped horizontally with Tier label ({tier_lbl:?})"
        );
        for round_num in 1..=tiers.len() {
            let key = round_num.to_string();
            let rect = texts
                .iter()
                .find(|(t, r)| t == &key && r.top() >= tier_lbl.top() - 2.0)
                .map(|(_, r)| *r)
                .unwrap_or_else(|| panic!("missing Round {key} label"));
            assert!(
                rect.top() >= tier_lbl.bottom(),
                "Round {key} label ({rect:?}) overlapped vertically with Tier row ({tier_lbl:?})"
            );
        }
    }

    #[test]
    fn overview_displays_live_odds_delta_and_refreshes_partial_badge_after_optimize() {
        fn collect_texts(shape: &egui::Shape, out: &mut Vec<String>) {
            match shape {
                egui::Shape::Text(t) => out.push(t.galley.text().to_owned()),
                egui::Shape::Vec(v) => {
                    for s in v {
                        collect_texts(s, out);
                    }
                }
                _ => {}
            }
        }

        let ctx = egui::Context::default();
        apply_theme(&ctx, ThemeMode::Dark);
        let mut rec = crate::models::demo_matches().remove(0);
        let mut rd = mk_round(12, Some(48.0), Some(0.0), Some(52.0), Some(-15));
        rd.partial_effects = 1;
        rd.omitted_summary = "Old saved partial warning".to_owned();
        rec.rounds = vec![rd];
        let sum = crate::models::MatchSummaryEntry::from_match_record(&rec, &[]);
        let dref = MatchDetailRef::from_record(&rec);
        let mut state = OverviewState::new(rec.match_key.clone());
        state.selected = RoundSel::Round(0);
        let mut sim = SimulatorView::default();
        let (sim_tx, _sim_rx) = channel();
        let sim_gen = AtomicU64::new(0);
        let mut assets =
            SharedAssets::new(ctx.clone(), Arc::new(Vec::new()), Arc::new(HashMap::new()));

        let run_texts = |ctx: &egui::Context,
                         state: &mut OverviewState,
                         sim: &mut SimulatorView,
                         assets: &mut SharedAssets|
         -> Vec<String> {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 760.0))),
                ..Default::default()
            };
            let output = ctx.run(raw, |ctx| {
                let pal = Palette::of(ctx);
                egui::CentralPanel::default().show(ctx, |ui| {
                    show_overview(
                        ui,
                        &sum,
                        Some(MatchDetailRef {
                            rounds: dref.rounds,
                            decisions: dref.decisions,
                            modifiers: dref.modifiers,
                        }),
                        None,
                        1,
                        state,
                        sim,
                        &[],
                        &sim_tx,
                        &sim_gen,
                        assets,
                        None,
                        pal,
                    );
                });
            });
            let mut texts = Vec::new();
            for cs in &output.shapes {
                collect_texts(&cs.shape, &mut texts);
            }
            texts
        };

        // 1. Before any optimization/sim completes: shows saved 52.0% loss in the HUD bar and saved partial badge.
        sim.set_test_review_state(&rec.match_key, 12, None, false);
        let before = run_texts(&ctx, &mut state, &mut sim, &mut assets);
        assert!(before.iter().any(|t| t == "LOSS"), "got: {before:?}");
        assert!(before.iter().any(|t| t == "52.0%"), "got: {before:?}");
        assert!(before.iter().any(|t| t == "⚠ 1 partial effect"));

        // 2. After optimization with a fresh sim showing 0 partial effects: shows +26% win delta, 74.0% WIN / 22.0% LOSS in the HUD bar, and clears stale partial badge.
        let fresh_sum = crate::models::SimSummary {
            win_pct: 74.0,
            tie_pct: 4.0,
            loss_pct: 22.0,
            completed: 10_000,
            partial_effects: 0,
            ..Default::default()
        };
        sim.set_test_review_state(&rec.match_key, 12, Some(fresh_sum), true);

        let after = run_texts(&ctx, &mut state, &mut sim, &mut assets);
        assert!(after.iter().any(|t| t == "+26%"), "got: {after:?}");
        assert!(after.iter().any(|t| t == "74.0%"), "got: {after:?}");
        assert!(after.iter().any(|t| t == "22.0%"), "got: {after:?}");
        assert!(
            after.iter().any(|t| t == "Simulated Combat"),
            "got: {after:?}"
        );
        assert!(
            !after.iter().any(|t| t.contains("partial effect")),
            "stale saved partial warning must clear after fresh sim with 0 partials: {after:?}"
        );
    }

    #[test]
    fn optimize_status_explains_already_optimal_and_damage_reduction_at_full_loss() {
        let mut out_no_gain = crate::models::OptimizeOutcome {
            best_order: vec![0, 1, 2],
            reordered_friendly: Vec::new(),
            baseline_win_pct: 0.0,
            delta_win_pct: 0.0,
            delta_avg_dmg_taken: 0.0,
            best_summary: crate::models::SimSummary::default(),
            note: "Checked 42 unique orders in 18 ms".to_owned(),
        };
        let (lbl0, tip0, imp0) = super::format_optimize_status(false, Some(&out_no_gain));
        assert_eq!(lbl0, "Already optimal");
        assert!(!imp0);
        assert!(tip0.contains("win % and avg damage taken unchanged"));
        assert!(tip0.contains("Checked 42 unique orders"));

        out_no_gain.delta_avg_dmg_taken = -3.4;
        let (lbl_dmg, tip_dmg, imp_dmg) = super::format_optimize_status(true, Some(&out_no_gain));
        assert_eq!(lbl_dmg, "Optimized · -3.4 avg dmg");
        assert!(imp_dmg);
        assert!(tip_dmg.contains("-3.4 HP"));

        out_no_gain.delta_win_pct = 18.0;
        out_no_gain.delta_avg_dmg_taken = -2.1;
        let (lbl_both, _, imp_both) = super::format_optimize_status(true, Some(&out_no_gain));
        assert_eq!(lbl_both, "Optimized · +18% win · -2.1 avg dmg");
        assert!(imp_both);

        // Full UI frame check at 100% loss with damage reduction from optimizing order.
        let ctx = egui::Context::default();
        apply_theme(&ctx, ThemeMode::Dark);
        let mut rec = crate::models::demo_matches().remove(0);
        rec.rounds = vec![mk_round(12, Some(0.0), Some(0.0), Some(100.0), Some(-15))];
        let sum = crate::models::MatchSummaryEntry::from_match_record(&rec, &[]);
        let dref = MatchDetailRef::from_record(&rec);
        let mut state = OverviewState::new(rec.match_key.clone());
        state.selected = RoundSel::Round(0);
        let mut sim = SimulatorView::default();
        let (sim_tx, _sim_rx) = channel();
        let sim_gen = AtomicU64::new(0);
        let mut assets =
            SharedAssets::new(ctx.clone(), Arc::new(Vec::new()), Arc::new(HashMap::new()));
        let loss_sum = crate::models::SimSummary {
            win_pct: 0.0,
            tie_pct: 0.0,
            loss_pct: 100.0,
            completed: 4_000,
            ..Default::default()
        };
        sim.set_test_review_state(&rec.match_key, 12, Some(loss_sum), true);
        sim.set_test_optimize_outcome(Some(crate::models::OptimizeOutcome {
            best_order: vec![1, 0],
            reordered_friendly: Vec::new(),
            baseline_win_pct: 0.0,
            delta_win_pct: 0.0,
            delta_avg_dmg_taken: -3.4,
            best_summary: crate::models::SimSummary::default(),
            note: String::new(),
        }));

        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 760.0))),
            ..Default::default()
        };
        let output = ctx.run(raw, |ctx| {
            let pal = Palette::of(ctx);
            egui::CentralPanel::default().show(ctx, |ui| {
                show_overview(
                    ui,
                    &sum,
                    Some(MatchDetailRef {
                        rounds: dref.rounds,
                        decisions: dref.decisions,
                        modifiers: dref.modifiers,
                    }),
                    None,
                    1,
                    &mut state,
                    &mut sim,
                    &[],
                    &sim_tx,
                    &sim_gen,
                    &mut assets,
                    None,
                    pal,
                );
            });
        });
        let mut texts = Vec::new();
        fn collect(s: &egui::Shape, out: &mut Vec<String>) {
            match s {
                egui::Shape::Text(t) => out.push(t.galley.text().to_owned()),
                egui::Shape::Vec(v) => {
                    for x in v {
                        collect(x, out);
                    }
                }
                _ => {}
            }
        }
        for cs in &output.shapes {
            collect(&cs.shape, &mut texts);
        }
        assert!(
            texts.iter().any(|t| t == "Optimized · -3.4 avg dmg"),
            "missing action-bar optimization summary: {texts:?}"
        );
        assert!(
            texts.iter().any(|t| t == "-3.4 avg dmg"),
            "missing titlebar damage reduction readout at 100% loss: {texts:?}"
        );
    }

    #[test]
    fn audit_verdict_automatically_shows_already_optimal_or_damage_savings() {
        let mk_minion = |id: &str, pos: u8, atk: i32| crate::models::Minion {
            entity_id: u32::from(pos),
            card_id: Some(id.to_owned()),
            position: pos,
            attack: Some(atk),
            health: Some(10),
            keywords: Vec::new(),
            golden: None,
            tavern_tier: Some(3),
            enchantments: Vec::new(),
        };

        let mut audited_same = mk_round(8, Some(0.0), Some(0.0), Some(100.0), Some(-12));
        audited_same.friendly_board =
            vec![mk_minion("BG_MIN_A", 1, 10), mk_minion("BG_MIN_B", 2, 20)];
        audited_same.opponent_board = vec![mk_minion("BG_OPP_A", 1, 30)];
        audited_same.order_audit = Some(RoundOrderAuditRow {
            round: 8,
            played_order: vec![0, 1],
            best_order: vec![0, 1],
            played_win_pct: 0.0,
            best_win_pct: 0.0,
            played_death_pct: 0.0,
            best_death_pct: 0.0,
            played_avg_dmg_taken: 12.0,
            best_avg_dmg_taken: 12.0,
            played_rank: 1,
            unique_perms: 2,
        });
        assert!(matches!(
            super::classify_round_order_audit(&audited_same),
            super::AuditOrderVerdict::AlreadyOptimal { .. }
        ));

        let mut audited_dmg = audited_same.clone();
        audited_dmg.order_audit = Some(RoundOrderAuditRow {
            round: 8,
            played_order: vec![0, 1],
            best_order: vec![1, 0],
            played_win_pct: 0.0,
            best_win_pct: 0.0,
            played_death_pct: 0.0,
            best_death_pct: 0.0,
            played_avg_dmg_taken: 15.0,
            best_avg_dmg_taken: 11.6,
            played_rank: 2,
            unique_perms: 2,
        });
        assert!(matches!(
            super::classify_round_order_audit(&audited_dmg),
            super::AuditOrderVerdict::BetterAvailable { ref button_label, .. } if button_label == "Best order -3.4 avg dmg"
        ));

        let mut audited_win = audited_same.clone();
        audited_win.predicted_win_pct = Some(40.0);
        audited_win.order_audit = Some(RoundOrderAuditRow {
            round: 8,
            played_order: vec![0, 1],
            best_order: vec![1, 0],
            played_win_pct: 40.0,
            best_win_pct: 52.0,
            played_death_pct: 0.0,
            best_death_pct: 0.0,
            played_avg_dmg_taken: 6.0,
            best_avg_dmg_taken: 4.5,
            played_rank: 2,
            unique_perms: 2,
        });
        assert!(matches!(
            super::classify_round_order_audit(&audited_win),
            super::AuditOrderVerdict::BetterAvailable { ref button_label, .. } if button_label == "Best order +12%"
        ));

        // Stale audit whose baseline disagrees with displayed predicted_win_pct by >10pp must
        // fall back to NeedsManualCheck instead of showing a misleading "+28%" badge.
        let mut mismatched_audit = mk_round(11, Some(69.6), Some(22.1), Some(8.4), Some(-11));
        mismatched_audit.friendly_board = audited_same.friendly_board.clone();
        mismatched_audit.opponent_board = audited_same.opponent_board.clone();
        mismatched_audit.order_audit = Some(RoundOrderAuditRow {
            round: 11,
            played_order: vec![0, 1],
            best_order: vec![1, 0],
            played_win_pct: 7.2,
            best_win_pct: 34.85,
            played_death_pct: 76.5,
            best_death_pct: 59.0,
            played_avg_dmg_taken: 9.8,
            best_avg_dmg_taken: 9.7,
            played_rank: 2,
            unique_perms: 2,
        });
        assert_eq!(
            super::classify_round_order_audit(&mismatched_audit),
            super::AuditOrderVerdict::NeedsManualCheck
        );

        let mut guaranteed_win = mk_round(4, Some(100.0), Some(0.0), Some(0.0), Some(8));
        guaranteed_win.friendly_board = audited_same.friendly_board.clone();
        guaranteed_win.opponent_board = audited_same.opponent_board.clone();
        assert!(matches!(
            super::classify_round_order_audit(&guaranteed_win),
            super::AuditOrderVerdict::AlreadyOptimal { .. }
        ));

        let mut identical_board = mk_round(5, Some(50.0), Some(10.0), Some(40.0), Some(2));
        identical_board.friendly_board =
            vec![mk_minion("BG_MIN_A", 1, 10), mk_minion("BG_MIN_A", 2, 10)];
        identical_board.opponent_board = audited_same.opponent_board.clone();
        assert!(matches!(
            super::classify_round_order_audit(&identical_board),
            super::AuditOrderVerdict::AlreadyOptimal { .. }
        ));

        let mut unaudited_distinct = mk_round(6, Some(50.0), Some(10.0), Some(40.0), Some(2));
        unaudited_distinct.friendly_board = audited_same.friendly_board.clone();
        unaudited_distinct.opponent_board = audited_same.opponent_board.clone();
        assert_eq!(
            super::classify_round_order_audit(&unaudited_distinct),
            super::AuditOrderVerdict::NeedsManualCheck
        );

        // Full UI render of audited_same shows "Already optimal" automatically without clicking.
        let ctx = egui::Context::default();
        apply_theme(&ctx, ThemeMode::Dark);
        let mut rec = crate::models::demo_matches().remove(0);
        rec.rounds = vec![audited_same];
        let sum = crate::models::MatchSummaryEntry::from_match_record(&rec, &[]);
        let dref = MatchDetailRef::from_record(&rec);
        let mut state = OverviewState::new(rec.match_key.clone());
        state.selected = RoundSel::Round(0);
        let mut sim = SimulatorView::default();
        let (sim_tx, _sim_rx) = channel();
        let sim_gen = AtomicU64::new(0);
        let mut assets =
            SharedAssets::new(ctx.clone(), Arc::new(Vec::new()), Arc::new(HashMap::new()));
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 760.0))),
                ..Default::default()
            },
            |ctx| {
                let pal = Palette::of(ctx);
                egui::CentralPanel::default().show(ctx, |ui| {
                    show_overview(
                        ui,
                        &sum,
                        Some(MatchDetailRef {
                            rounds: dref.rounds,
                            decisions: dref.decisions,
                            modifiers: dref.modifiers,
                        }),
                        None,
                        1,
                        &mut state,
                        &mut sim,
                        &[],
                        &sim_tx,
                        &sim_gen,
                        &mut assets,
                        None,
                        pal,
                    );
                });
            },
        );
        let mut texts = Vec::new();
        fn collect(s: &egui::Shape, out: &mut Vec<String>) {
            match s {
                egui::Shape::Text(t) => out.push(t.galley.text().to_owned()),
                egui::Shape::Vec(v) => {
                    for x in v {
                        collect(x, out);
                    }
                }
                _ => {}
            }
        }
        for cs in &output.shapes {
            collect(&cs.shape, &mut texts);
        }
        assert!(
            texts.iter().any(|t| t == "Already optimal"),
            "audited optimal round must show Already optimal automatically: {texts:?}"
        );
        assert!(
            !texts.iter().any(|t| t == "Optimize order"),
            "must not prompt user to click Optimize order when already audited optimal: {texts:?}"
        );
    }

    #[test]
    fn live_overview_shows_live_badge_only_once() {
        use crate::assets::SharedAssets;
        use crate::models::LiveSimPayload;
        use crate::simulator::SimulatorView;
        use crate::theme::{Palette, ThemeMode, apply_theme};
        use std::collections::HashMap;
        use std::sync::{Arc, atomic::AtomicU64, mpsc::channel};

        let ctx = egui::Context::default();
        apply_theme(&ctx, ThemeMode::Dark);
        let rec = MatchRecord {
            is_live: true,
            match_key: "live#single".to_owned(),
            db_id: None,
            timestamp_secs: 0,
            date_label: "Live".to_owned(),
            mode: GameMode::Solo,
            hero_card_id: "TB_BaconShop_HERO_27".to_owned(),
            hero: "A. F. Kay".to_owned(),
            placement: None,
            is_incomplete: false,
            incomplete_reason: None,
            mmr_after: None,
            mmr_delta: None,
            tribe: crate::models::Tribe::Mixed,
            duration_mins: 0,
            duration_secs: 0,
            final_board: Vec::new(),
            rounds: Vec::new(),
            hs_build: 237_001,
            season_tag: String::new(),
            active_mechanic: String::new(),
            decisions: Vec::new(),
            modifiers: Vec::new(),
        };
        let _ = rec.rounds.len();
        let sum = crate::models::MatchSummaryEntry::from_match_record(&rec, &[]);
        let dref = MatchDetailRef::from_record(&rec);
        let live_sim = LiveSimPayload {
            signature: 1,
            match_number: 1,
            round: 1,
            phase: bg_state_engine::Phase::Recruit,
            friendly_hero_card_id: rec.hero_card_id.clone(),
            friendly_hero: rec.hero.clone(),
            opponent_round: None,
            opponent_hero_card_id: String::new(),
            opponent_hero: "Opponent".to_owned(),
            opponent_is_ghost: false,
            damage_cap: 5,
            friendly_tier: 1,
            opponent_tier: 1,
            friendly_hp: 30,
            opponent_hp: 30,
            friendly_armor: 15,
            opponent_armor: 0,
            friendly_hero_power: None,
            opponent_hero_power: None,
            friendly_board: Vec::new(),
            opponent_board: Vec::new(),
            friendly_modifiers: Vec::new(),
            opponent_modifiers: Vec::new(),
            active_tribes: Vec::new(),
            opponent_is_first_attack_snapshot: false,
            synthetic_combat: None,
        };
        let mut state = OverviewState::new(rec.match_key.clone());
        let mut sim = SimulatorView::default();
        let (sim_tx, _sim_rx) = channel();
        let sim_gen = AtomicU64::new(1);
        let mut assets =
            SharedAssets::new(ctx.clone(), Arc::new(Vec::new()), Arc::new(HashMap::new()));
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 760.0))),
                ..Default::default()
            },
            |ctx| {
                let pal = Palette::of(ctx);
                egui::CentralPanel::default().show(ctx, |ui| {
                    show_overview(
                        ui,
                        &sum,
                        Some(MatchDetailRef {
                            rounds: dref.rounds,
                            decisions: dref.decisions,
                            modifiers: dref.modifiers,
                        }),
                        Some(&live_sim),
                        1,
                        &mut state,
                        &mut sim,
                        &[],
                        &sim_tx,
                        &sim_gen,
                        &mut assets,
                        None,
                        pal,
                    );
                });
            },
        );
        let mut texts = Vec::new();
        fn collect(s: &egui::Shape, out: &mut Vec<String>) {
            match s {
                egui::Shape::Text(t) => out.push(t.galley.text().to_owned()),
                egui::Shape::Vec(v) => {
                    for x in v {
                        collect(x, out);
                    }
                }
                _ => {}
            }
        }
        for cs in &output.shapes {
            collect(&cs.shape, &mut texts);
        }
        let live_hits: Vec<&String> = texts
            .iter()
            .filter(|t| t.to_ascii_lowercase().contains("live"))
            .collect();
        assert_eq!(
            live_hits,
            vec!["LIVE"],
            "expected only the single header LIVE pill, got {live_hits:?} (all texts: {texts:?})"
        );
        assert!(
            texts.iter().any(|t| t == "Round 1"),
            "expected Round 1 subheader in live overview: {texts:?}"
        );
        assert!(
            texts.iter().any(|t| t == "Now"),
            "expected Now label in live round strip cell: {texts:?}"
        );
        assert!(
            !texts
                .iter()
                .any(|t| t.contains("· Live") || t.contains("LIVE ·"))
        );
    }

    #[test]
    fn overview_header_rtl_buttons_never_overlap() {
        use super::super::theme::{hairline_action, setup_fonts};
        use super::DETAIL_TITLE_H;

        let ctx = egui::Context::default();
        setup_fonts(&ctx);
        for chip_lbl in [
            "Your changes · Back to live board",
            "Game board changed 3× · Back to live board",
        ] {
            let mut lib_rect = Rect::NOTHING;
            let mut chip_rect = Rect::NOTHING;
            let title_rect =
                Rect::from_min_size(Pos2::new(20.0, 120.0), Vec2::new(1160.0, DETAIL_TITLE_H));
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0))),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let mut child = ui.new_child(
                            egui::UiBuilder::new()
                                .max_rect(title_rect)
                                .layout(egui::Layout::right_to_left(egui::Align::Center)),
                        );
                        child.spacing_mut().item_spacing.x = 8.0;
                        lib_rect = hairline_action(&mut child, "Library", true, true).rect;
                        chip_rect = hairline_action(&mut child, chip_lbl, true, true).rect;
                    });
                },
            );
            assert!(
                chip_rect.right() <= lib_rect.left() - 7.5,
                "chip {chip_rect:?} overlapped or touched Library {lib_rect:?}"
            );
            assert!(
                lib_rect.top() >= title_rect.top() && lib_rect.bottom() <= title_rect.bottom(),
                "Library {lib_rect:?} exceeded header bounds {title_rect:?}"
            );
            assert!(
                chip_rect.top() >= title_rect.top() && chip_rect.bottom() <= title_rect.bottom(),
                "chip {chip_rect:?} exceeded header bounds {title_rect:?}"
            );
        }
    }

    #[test]
    fn round_header_renders_hud_odds_bar_and_simulating_state() {
        let mut rec = crate::models::demo_matches().remove(0);
        rec.rounds.truncate(1);
        rec.rounds[0].round = 14;
        rec.rounds[0].has_combat = true;
        rec.rounds[0].predicted_win_pct = Some(7.86);
        rec.rounds[0].predicted_tie_pct = Some(9.06);
        rec.rounds[0].predicted_loss_pct = Some(83.08);
        rec.rounds[0].predicted_lethal_pct = Some(2.28);
        rec.rounds[0].predicted_death_pct = Some(5.36);
        rec.rounds[0].predicted_avg_dmg_dealt = Some(16.0);
        rec.rounds[0].predicted_avg_dmg_taken = Some(10.7);

        let sum = crate::models::MatchSummaryEntry::from_match_record(&rec, &[]);
        let dref = MatchDetailRef::from_record(&rec);
        let (sim_tx, _sim_rx) = channel();
        let sim_gen = AtomicU64::new(0);
        let ctx = egui::Context::default();
        apply_theme(&ctx, ThemeMode::Dark);
        let mut assets =
            SharedAssets::new(ctx.clone(), Arc::new(Vec::new()), Arc::new(HashMap::new()));
        let mut state = OverviewState::new(rec.match_key.clone());
        let mut sim = SimulatorView::default();

        let render = |state: &mut OverviewState,
                      sim: &mut SimulatorView,
                      assets: &mut SharedAssets,
                      dref: MatchDetailRef<'_>,
                      rev: u64,
                      bf: Option<crate::models::BackfillStatus>| {
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0))),
                    ..Default::default()
                },
                |ctx| {
                    let pal = Palette::of(ctx);
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let _ = show_overview(
                            ui,
                            &sum,
                            Some(MatchDetailRef {
                                rounds: dref.rounds,
                                decisions: dref.decisions,
                                modifiers: dref.modifiers,
                            }),
                            None,
                            rev,
                            state,
                            sim,
                            &[],
                            &sim_tx,
                            &sim_gen,
                            assets,
                            bf,
                            pal,
                        );
                    });
                },
            );
            fn collect(s: &egui::Shape, out: &mut Vec<String>) {
                match s {
                    egui::Shape::Text(t) => out.push(t.galley.text().to_owned()),
                    egui::Shape::Vec(v) => {
                        for x in v {
                            collect(x, out);
                        }
                    }
                    _ => {}
                }
            }
            let mut texts = Vec::new();
            for cs in &out.shapes {
                collect(&cs.shape, &mut texts);
            }
            texts
        };

        let texts = render(&mut state, &mut sim, &mut assets, dref, 1, None);
        for expected in [
            "DEALT",
            "KILL",
            "WIN",
            "TIE",
            "LOSS",
            "DIE",
            "TKN",
            "16",
            "2.3%",
            "7.9%",
            "9.1%",
            "83.1%",
            "5.4%",
            "10.7",
            "Pre-combat",
        ] {
            assert!(
                texts.iter().any(|t| t == expected),
                "missing {expected} in {texts:?}"
            );
        }
        assert!(
            !texts
                .iter()
                .any(|t| t == "W 7.9%" || t.starts_with("LOSS ")),
            "cluttered inline odds string should not appear: {texts:?}"
        );

        rec.rounds[0].predicted_win_pct = None;
        rec.rounds[0].predicted_tie_pct = None;
        rec.rounds[0].predicted_loss_pct = None;
        rec.rounds[0].predicted_lethal_pct = None;
        rec.rounds[0].predicted_death_pct = None;
        rec.rounds[0].predicted_avg_dmg_dealt = None;
        rec.rounds[0].predicted_avg_dmg_taken = None;
        let dref_simming = MatchDetailRef::from_record(&rec);
        let texts_sim = render(
            &mut state,
            &mut sim,
            &mut assets,
            dref_simming,
            2,
            Some(crate::models::BackfillStatus {
                active_round: Some(14),
                ..Default::default()
            }),
        );
        assert!(
            texts_sim.iter().any(|t| t == "Simulating…"),
            "{texts_sim:?}"
        );
    }

    #[test]
    fn build_open_sim_context_excludes_match_wide_opposing_and_future_friendly_modifiers() {
        use bg_state_engine::{CombatSide, MatchModifier, ModifierKind};

        let mut rec = crate::models::demo_matches().remove(0);
        let base_round = rec.rounds[0].clone();
        let mut r4 = base_round.clone();
        r4.round = 4;
        let mut r10 = base_round;
        r10.round = 10;
        rec.rounds = vec![r4, r10];
        rec.db_id = Some(42);
        rec.is_live = false;
        rec.modifiers = vec![
            MatchModifier {
                side: CombatSide::Friendly,
                kind: ModifierKind::QuestReward,
                card_id: "FRIEND_T1".to_owned(),
                acquired_turn: 1,
            },
            MatchModifier {
                side: CombatSide::Friendly,
                kind: ModifierKind::TrinketLesser,
                card_id: "FRIEND_T6".to_owned(),
                acquired_turn: 6,
            },
            MatchModifier {
                side: CombatSide::Friendly,
                kind: ModifierKind::TrinketGreater,
                card_id: "FRIEND_T9".to_owned(),
                acquired_turn: 9,
            },
            MatchModifier {
                side: CombatSide::Opposing,
                kind: ModifierKind::TrinketLesser,
                card_id: "OPP_1".to_owned(),
                acquired_turn: 6,
            },
            MatchModifier {
                side: CombatSide::Opposing,
                kind: ModifierKind::TrinketLesser,
                card_id: "OPP_2".to_owned(),
                acquired_turn: 7,
            },
            MatchModifier {
                side: CombatSide::Opposing,
                kind: ModifierKind::TrinketLesser,
                card_id: "OPP_3".to_owned(),
                acquired_turn: 8,
            },
            MatchModifier {
                side: CombatSide::Opposing,
                kind: ModifierKind::TrinketGreater,
                card_id: "OPP_4".to_owned(),
                acquired_turn: 9,
            },
            MatchModifier {
                side: CombatSide::Opposing,
                kind: ModifierKind::TrinketGreater,
                card_id: "OPP_5".to_owned(),
                acquired_turn: 10,
            },
        ];

        let sum = crate::models::MatchSummaryEntry::from_match_record(&rec, &[]);
        let dref = MatchDetailRef::from_record(&rec);

        let ctx_r4 = super::build_open_sim_context(&sum, &dref, 0, false, None)
            .expect("round 4 open context");
        assert_eq!(ctx_r4.friendly_modifiers, vec!["FRIEND_T1".to_owned()]);
        assert!(ctx_r4.opponent_modifiers.is_empty());

        let ctx_r10 = super::build_open_sim_context(&sum, &dref, 1, false, None)
            .expect("round 10 open context");
        assert_eq!(
            ctx_r10.friendly_modifiers,
            vec![
                "FRIEND_T1".to_owned(),
                "FRIEND_T6".to_owned(),
                "FRIEND_T9".to_owned(),
            ]
        );
        assert!(ctx_r10.opponent_modifiers.is_empty());

        let mut live_rec = rec.clone();
        live_rec.rounds.truncate(1);
        live_rec.db_id = None;
        live_rec.is_live = true;
        let live_sum = crate::models::MatchSummaryEntry::from_match_record(&live_rec, &[]);
        let live_dref = MatchDetailRef::from_record(&live_rec);
        let ctx_live = super::build_open_sim_context(&live_sum, &live_dref, 0, false, None)
            .expect("live open context");
        assert!(ctx_live.opponent_modifiers.is_empty());

        let mut preview_rec = rec;
        preview_rec.rounds.truncate(1);
        preview_rec.rounds[0].round = 14;
        preview_rec.db_id = None;
        preview_rec.is_live = false;
        preview_rec.modifiers = vec![
            MatchModifier {
                side: CombatSide::Friendly,
                kind: ModifierKind::TrinketGreater,
                card_id: "FRIEND_T9".to_owned(),
                acquired_turn: 9,
            },
            MatchModifier {
                side: CombatSide::Opposing,
                kind: ModifierKind::TrinketGreater,
                card_id: "PREVIEW_OPP_T9".to_owned(),
                acquired_turn: 9,
            },
        ];
        let preview_sum = crate::models::MatchSummaryEntry::from_match_record(&preview_rec, &[]);
        let preview_dref = MatchDetailRef::from_record(&preview_rec);
        let ctx_preview =
            super::build_open_sim_context(&preview_sum, &preview_dref, 0, false, None)
                .expect("synthetic single-round preview open context");
        assert_eq!(ctx_preview.friendly_modifiers, vec!["FRIEND_T9".to_owned()]);
        assert_eq!(
            ctx_preview.opponent_modifiers,
            vec!["PREVIEW_OPP_T9".to_owned()]
        );
    }

    #[test]
    fn action_bar_icon_buttons_render_full_and_compact_without_overlap() {
        use super::super::theme::{ActionIcon, hairline_icon_action};

        fn collect_shape_texts(shape: &egui::epaint::Shape, out: &mut Vec<String>) {
            match shape {
                egui::epaint::Shape::Text(ts) => out.push(ts.galley.text().to_owned()),
                egui::epaint::Shape::Vec(v) => {
                    for inner in v {
                        collect_shape_texts(inner, out);
                    }
                }
                _ => {}
            }
        }

        let ctx = egui::Context::default();
        super::super::theme::setup_fonts(&ctx);
        for (compact, expected_has_text) in [(false, true), (true, false)] {
            let mut rects = Vec::new();
            let mut texts = Vec::new();
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(720.0, 120.0))),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            rects.push(
                                hairline_icon_action(
                                    ui,
                                    ActionIcon::SwapOrder,
                                    "Optimize order",
                                    compact,
                                    true,
                                    true,
                                )
                                .rect,
                            );
                            rects.push(
                                hairline_icon_action(
                                    ui,
                                    ActionIcon::TechScan,
                                    "Test tech",
                                    compact,
                                    false,
                                    true,
                                )
                                .rect,
                            );
                            rects.push(
                                hairline_icon_action(
                                    ui,
                                    ActionIcon::ReplayLoss,
                                    "Replay worst loss",
                                    compact,
                                    false,
                                    true,
                                )
                                .rect,
                            );
                        });
                    });
                },
            );
            for cs in &out.shapes {
                collect_shape_texts(&cs.shape, &mut texts);
            }
            for pair in rects.windows(2) {
                assert!(!pair[0].intersects(pair[1]), "overlap in {rects:?}");
            }
            if expected_has_text {
                assert!(texts.iter().any(|t| t == "Optimize order"));
                assert!(texts.iter().any(|t| t == "Test tech"));
                assert!(texts.iter().any(|t| t == "Replay worst loss"));
            } else {
                assert!(
                    texts.is_empty(),
                    "compact icon-only must omit labels: {texts:?}"
                );
                for r in &rects {
                    assert!((r.width() - 26.0).abs() < 0.1, "compact rect={r:?}");
                }
            }
        }
    }

    #[test]
    fn round_action_bar_buttons_never_shift_across_order_and_tech_states() {
        use super::{ACTION_BAR_H, show_round_action_bar};
        use crate::assets::SharedAssets;
        use crate::models::{SimOutput, SimSummary, TechSuggestion};
        use crate::simulator::SimulatorView;
        use crate::theme::{Palette, ThemeMode, apply_theme};
        use bg_storage::RoundOrderAuditRow;
        use std::collections::HashMap;
        use std::sync::{
            Arc,
            atomic::{AtomicU64, Ordering},
            mpsc::channel,
        };

        let ctx = egui::Context::default();
        super::super::theme::setup_fonts(&ctx);
        apply_theme(&ctx, ThemeMode::Dark);

        let mk_minion = |id: &str, pos: u8, atk: i32| crate::models::Minion {
            entity_id: u32::from(pos),
            card_id: Some(id.to_owned()),
            position: pos,
            attack: Some(atk),
            health: Some(10),
            keywords: Vec::new(),
            golden: None,
            tavern_tier: Some(3),
            enchantments: Vec::new(),
        };
        let mut round = mk_round(7, Some(48.0), Some(12.0), Some(40.0), Some(-4));
        round.friendly_board = vec![mk_minion("BGS_004", 1, 2), mk_minion("BGS_004", 2, 5)];
        round.opponent_board = vec![mk_minion("BGS_004", 1, 3)];
        round.order_audit = Some(RoundOrderAuditRow {
            round: 7,
            played_order: vec![0, 1],
            best_order: vec![1, 0],
            played_win_pct: 48.0,
            best_win_pct: 56.0,
            played_death_pct: 0.0,
            best_death_pct: 0.0,
            played_avg_dmg_taken: 2.5,
            best_avg_dmg_taken: 1.8,
            played_rank: 2,
            unique_perms: 2,
        });

        let assets = SharedAssets::new(ctx.clone(), Arc::new(Vec::new()), Arc::new(HashMap::new()));
        let (sim_tx, _sim_rx) = channel();
        let sim_gen = AtomicU64::new(1);

        for width in [840.0_f32, 520.0_f32] {
            let mut tech_lefts = Vec::new();
            let mut replay_lefts = Vec::new();

            let mut sim = SimulatorView::default();
            sim.friendly = sim.wrap_board_test_only(round.friendly_board.clone());
            sim.opponent = sim.wrap_board_test_only(round.opponent_board.clone());
            sim.summary = Some(SimSummary {
                completed: 1_000,
                win_pct: 48.0,
                ..SimSummary::default()
            });

            let render_once = |sim: &mut SimulatorView| {
                let mut bars_out = super::ActionBarRects::default();
                let act_rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(width, ACTION_BAR_H));
                let _ = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(width, 80.0))),
                        ..Default::default()
                    },
                    |ctx| {
                        let pal = Palette::of(ctx);
                        egui::CentralPanel::default()
                            .frame(egui::Frame::NONE)
                            .show(ctx, |ui| {
                                bars_out = show_round_action_bar(
                                    ui,
                                    act_rect,
                                    width,
                                    Some(&round),
                                    false,
                                    true,
                                    "Optimize order",
                                    true,
                                    sim,
                                    &assets,
                                    &sim_tx,
                                    &sim_gen,
                                    pal,
                                );
                            });
                    },
                );
                bars_out
            };

            // State 1: BetterAvailable + Idle/queued tech
            let b1 = render_once(&mut sim);
            // State 2: Tech HasGains (+6%)
            let cur_gen = sim_gen.load(Ordering::Acquire);
            sim.handle_sim_output(
                SimOutput::TechScanResult {
                    generation: cur_gen,
                    target_idx: 0,
                    suggestions: vec![TechSuggestion {
                        label: "Leeroy the Reckless".to_owned(),
                        card_id: Some("BG23_318".to_owned()),
                        add_keyword: None,
                        slot: 0,
                        target_idx: 0,
                        delta_win_pct: 6.4,
                        new_win_pct: 54.4,
                    }],
                },
                &sim_gen,
            );
            let b2 = render_once(&mut sim);
            // State 3: Order optimized + Revert order + Right-zone status badge
            sim.mark_order_optimal_test_only(true);
            let b3 = render_once(&mut sim);
            // State 4: Order optimized + No tech gains
            sim.set_tech_no_gains_test_only(cur_gen);
            let b4 = render_once(&mut sim);
            // State 5: Order optimized + Tech applied (Revert tech in right zone)
            sim.handle_sim_output(
                SimOutput::TechScanResult {
                    generation: cur_gen,
                    target_idx: 0,
                    suggestions: vec![],
                },
                &sim_gen,
            );
            sim.set_tech_applied_test_only();
            let b5 = render_once(&mut sim);
            // State 6: Already optimal (disabled Slot 1) + Revert tech
            sim.mark_order_optimal_test_only(false);
            let b6 = render_once(&mut sim);

            for b in [b1, b2, b3, b4, b5, b6] {
                let tr = b.test_tech_rect.expect("test_tech_rect");
                let rr = b.replay_rect.expect("replay_rect");
                if let Some(rz) = b.right_zone_rect {
                    assert!(
                        rz.left() >= rr.right() + 9.0,
                        "width={width}: right_zone ({rz:?}) must not overlap replay_rect ({rr:?})"
                    );
                }
                tech_lefts.push(tr.left());
                replay_lefts.push(rr.left());
            }

            for w in tech_lefts.windows(2) {
                assert!(
                    (w[0] - w[1]).abs() < 0.01,
                    "width={width}: Test tech jumped horizontally: {tech_lefts:?}"
                );
            }
            for w in replay_lefts.windows(2) {
                assert!(
                    (w[0] - w[1]).abs() < 0.01,
                    "width={width}: Replay worst loss jumped horizontally: {replay_lefts:?}"
                );
            }
        }
    }
}
