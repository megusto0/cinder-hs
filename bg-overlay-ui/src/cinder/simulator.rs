use super::assets::{SharedAssets, attach_card_link_context_menu, classify_trinket_tint};
use super::models::{
    CombatSide, CombatSnapshot, DamageBucket, DamageCap, Fighter, HeroPowerChange, KeySwingFactor,
    KeySwingsReport, LiveSimPayload, Minion, OpenSimRequest, OptimizeOutcome, ReplayStep,
    ReplayUnit, ReviewAction, RoundOrderAuditRow, SimJob, SimOutput, SimSummary, SlotDelta,
    SwingKind, TechSuggestion, compile_single_ui_minion, extract_round_modifiers,
    filter_display_modifiers, find_card, is_hero_power_card_id, recompute_effects_from_snapshot,
    resolve_card_name,
};
use super::theme::{
    Palette, TYPE_BODY, TYPE_EYEBROW, hairline_action, mono, sans, sans_bold, text_action,
};
use crate::hdt_overlay::{
    odds_bar::{OddsBarExtras, OddsBarStyle, paint_odds_hud_in_ui},
    pool::{CombatBarPhase, CombatOdds, PoolCard},
    right_rail::{GalleryDragPayload, RightRailState, TavernGalleryConfig},
};
use crate::i18n::{Language, current_lang, ru_plural, t};
use bg_card_db::Card;
use bg_sim_core::{Keyword, StartMode, observed};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, CursorIcon, Id, Order, Pos2, Rect, Response, Sense,
    Stroke, StrokeKind, UiBuilder, Vec2,
};
use std::{
    collections::{HashMap, VecDeque},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc::Sender,
    },
    time::{Duration, Instant},
};

const DEFAULT_SIM_ITERATIONS: u32 = 10_000;
const PREVIEW_SIM_ITERATIONS: u32 = 1_000;
const REFINE_DELAY_MS: u64 = 60;
const ANIM_DURATION_SECS: f32 = 0.12;
const ORDER_MOVE_SECS: f32 = 0.55;
const ORDER_MOVE_PAUSE_SECS: f32 = 0.12;
const ORDER_PART_SECS: f32 = 0.28;
const MAX_SEARCH_RESULTS: usize = 60;
const DOCK_H: f32 = 60.0;

fn format_slot_delta_pill(
    slot: usize,
    src_idx: usize,
    delta: SlotDelta,
    pal: Palette,
) -> (String, Color32) {
    if slot == src_idx {
        ("0.0%".to_owned(), pal.text_muted)
    } else if delta.delta_win_pct >= 1.0 {
        (format!("+{:.1}%", delta.delta_win_pct), pal.hero_win)
    } else if delta.delta_win_pct <= -1.0 {
        (format!("{:.1}%", delta.delta_win_pct), pal.hero_loss)
    } else if delta.delta_avg_dmg_taken <= -0.2 {
        (format!("{:.1} HP", delta.delta_avg_dmg_taken), pal.hero_win)
    } else if delta.delta_avg_dmg_taken >= 0.2 {
        (
            format!("+{:.1} HP", delta.delta_avg_dmg_taken),
            pal.hero_loss,
        )
    } else {
        ("0.0%".to_owned(), pal.text_muted)
    }
}

fn is_multi_start_hp_hero(hero_card_id: &str) -> bool {
    let base = hero_card_id.split("_SKIN_").next().unwrap_or(hero_card_id);
    matches!(base, "TB_BaconShop_HERO_40" | "BG20_HERO_202")
}

fn effective_hp_history(
    history: &[HeroPowerChange],
    active_hp: Option<&str>,
    hero_card_id: &str,
    innate_hp: Option<&str>,
    is_opponent: bool,
    current_round: Option<u32>,
) -> Vec<HeroPowerChange> {
    let mut out = history.to_vec();
    if out.is_empty()
        && let Some(cur) = active_hp.map(str::trim).filter(|s| !s.is_empty())
    {
        out.push(HeroPowerChange {
            round: current_round.unwrap_or(1),
            card_id: cur.to_owned(),
        });
    }
    if out.len() == 1
        && !is_multi_start_hp_hero(hero_card_id)
        && let Some(innate) = innate_hp.map(str::trim).filter(|s| !s.is_empty())
        && innate != out[0].card_id
        && (is_opponent || out[0].round > 1)
    {
        out.insert(
            0,
            HeroPowerChange {
                round: 0,
                card_id: innate.to_owned(),
            },
        );
    }
    if let Some(cur) = active_hp.map(str::trim).filter(|s| !s.is_empty())
        && out.last().is_none_or(|last| last.card_id != cur)
    {
        out.push(HeroPowerChange {
            round: current_round.unwrap_or(0),
            card_id: cur.to_owned(),
        });
    }
    out
}

fn format_hp_change_badge(changes: &[HeroPowerChange]) -> Option<String> {
    if changes.len() < 2 {
        return None;
    }
    let swaps = changes.len() - 1;
    let last_r = changes.last().map_or(0, |c| c.round);
    let ru = current_lang() == Language::Ru;
    let rd = if ru { "Рд" } else { "Rd" };
    Some(if swaps == 1 {
        if changes[0].round == 0 && last_r > 0 {
            format!("≤{rd} {last_r}")
        } else if last_r > 0 {
            format!("{rd} {last_r}")
        } else {
            t("Swapped", "Замена").to_owned()
        }
    } else if last_r > 0 {
        format!("{swaps}× · {rd} {last_r}")
    } else {
        format!("{swaps}×")
    })
}

fn format_hp_history_tooltip(
    changes: &[HeroPowerChange],
    mut name_of: impl FnMut(&str) -> String,
) -> String {
    if changes.len() < 2 {
        return String::new();
    }
    let ru = current_lang() == Language::Ru;
    let swaps = changes.len() - 1;
    let mut lines = Vec::with_capacity(changes.len().min(13) + 2);
    lines.push(if ru {
        format!(
            "История силы героя ({swaps} {})",
            ru_plural(swaps as u64, "замена", "замены", "замен")
        )
    } else {
        format!(
            "Hero Power History ({swaps} {})",
            if swaps == 1 { "swap" } else { "swaps" }
        )
    });

    let fmt_step = |idx: usize, c: &HeroPowerChange, name: String| -> String {
        let rd = if c.round == 0 {
            t("Start", "Старт").to_owned()
        } else if ru {
            format!("Рд {}", c.round)
        } else {
            format!("Rd {}", c.round)
        };
        if idx == 0 {
            if ru {
                format!("{rd}  {name} (исходная)")
            } else {
                format!("{rd}  {name} (original)")
            }
        } else if idx + 1 == changes.len() {
            if ru {
                format!("{rd}  → {name} (активна)")
            } else {
                format!("{rd}  → {name} (active)")
            }
        } else {
            format!("{rd}  → {name}")
        }
    };

    lines.push(fmt_step(0, &changes[0], name_of(&changes[0].card_id)));
    if changes.len() > 11 {
        let skipped = changes.len() - 11;
        lines.push(format!("… +{skipped} earlier swaps"));
        let tail_start = changes.len() - 10;
        for (offset, c) in changes[tail_start..].iter().enumerate() {
            lines.push(fmt_step(tail_start + offset, c, name_of(&c.card_id)));
        }
    } else {
        for (idx, c) in changes.iter().enumerate().skip(1) {
            lines.push(fmt_step(idx, c, name_of(&c.card_id)));
        }
    }
    lines.join("\n")
}
const LESSER_RING: Color32 = Color32::from_rgb(0xB8, 0xC0, 0xCC);
const GREATER_RING: Color32 = Color32::from_rgb(0xE2, 0xB7, 0x4B);
const TIMEWARP_RING: Color32 = Color32::from_rgb(0x9E, 0x7B, 0xE0);
const MAX_MOD_MEDALLIONS: usize = 4;

fn edit_sandbox_deity(
    ui: &mut egui::Ui,
    idx: usize,
    label: &str,
    deity: &mut Option<bg_sim_core::Deity>,
) -> bool {
    use bg_sim_core::{Deity, DeityKind};
    let name = |kind| match kind {
        Some(DeityKind::CThun) => "C'Thun",
        Some(DeityKind::YShaarj) => "Y'Shaarj",
        Some(DeityKind::NZoth) => "N'Zoth",
        None => t("None", "Нет"),
    };
    ui.label(label);
    let original = deity.map(|d| d.kind);
    let mut kind = original;
    egui::ComboBox::from_id_salt(("sandbox_deity", idx))
        .selected_text(name(kind))
        .show_ui(ui, |ui| {
            for option in [
                None,
                Some(DeityKind::CThun),
                Some(DeityKind::YShaarj),
                Some(DeityKind::NZoth),
            ] {
                ui.selectable_value(&mut kind, option, name(option));
            }
        });
    let mut changed = kind != original;
    if changed {
        *deity = kind.map(|kind| Deity {
            kind,
            golden: false,
            remaining: kind.awakening_threshold(),
            attack: 1,
            health: 1,
        });
    }
    if let Some(d) = deity {
        ui.horizontal_wrapped(|ui| {
            ui.label(t("Deaths left", "Осталось гибелей"));
            changed |= ui
                .add(egui::DragValue::new(&mut d.remaining).range(0..=d.kind.awakening_threshold()))
                .changed();
            changed |= ui
                .add(
                    egui::DragValue::new(&mut d.attack)
                        .range(0..=i32::MAX)
                        .suffix(" ATK"),
                )
                .changed();
            changed |= ui
                .add(
                    egui::DragValue::new(&mut d.health)
                        .range(1..=i32::MAX)
                        .suffix(" HP"),
                )
                .changed();
        });
        if d.kind == DeityKind::NZoth {
            ui.label(t("Awakening preview", "Предпоказ пробуждения"));
        } else {
            changed |= ui.checkbox(&mut d.golden, t("Golden", "Золотое")).changed();
        }
    }
    changed
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct AwakeningDeityDisplay {
    deity: bg_sim_core::Deity,
    reborn: bool,
}

fn deity_card_id(kind: bg_sim_core::DeityKind, golden: bool) -> &'static str {
    use bg_sim_core::DeityKind;
    match (kind, golden) {
        (DeityKind::CThun, false) => "BGFYM_000",
        (DeityKind::CThun, true) => "BGFYM_000_G",
        (DeityKind::NZoth, false) => "BGFYM_009",
        (DeityKind::NZoth, true) => "BGFYM_009_G",
        (DeityKind::YShaarj, false) => "BGFYM_011",
        (DeityKind::YShaarj, true) => "BGFYM_011_G",
    }
}

fn deity_display_minion(deity: bg_sim_core::Deity, reborn: bool) -> Minion {
    use bg_sim_core::DeityKind;
    let mut keywords = Vec::with_capacity(3);
    if deity.kind == DeityKind::NZoth {
        keywords.push("TAUNT".to_owned());
    }
    if matches!(deity.kind, DeityKind::NZoth | DeityKind::YShaarj) {
        keywords.push("DEATHRATTLE".to_owned());
    }
    if reborn {
        keywords.push("REBORN".to_owned());
    }
    Minion {
        entity_id: 0,
        card_id: Some(deity_card_id(deity.kind, deity.golden).to_owned()),
        position: 0,
        attack: Some(deity.attack.max(0)),
        health: Some(deity.health.max(1)),
        keywords,
        golden: Some(deity.golden),
        // `Some(0)` suppresses the catalog's fallback Tier 1 star on Deity tokens.
        tavern_tier: Some(0),
        enchantments: Vec::new(),
    }
}

fn board_can_awaken_deity(deity: bg_sim_core::Deity, board: &[SimMinion], cards: &[Card]) -> bool {
    use bg_sim_core::Tribe;
    let needed = usize::from(deity.remaining);
    if needed == 0 {
        return !board.is_empty() || board.len() < bg_sim_core::MAX_BOARD_SIZE;
    }
    let is_aberration_tribe = |t: &Tribe| matches!(t, Tribe::Aberration | Tribe::All);
    let mut possible_deaths = 0_usize;
    for item in board {
        let has_reborn = item.minion.keywords.iter().any(|k| k == "REBORN");
        let is_aberration = if let Some(sim) = item.orig_sim.as_ref() {
            sim.tribes.iter().any(is_aberration_tribe)
        } else if let Some(cid) = item.minion.card_id.as_deref() {
            let base = cid.strip_suffix("_G").unwrap_or(cid);
            find_card(cards, cid)
                .or_else(|| (base != cid).then(|| find_card(cards, base)).flatten())
                .is_some_and(|card| {
                    card.races.iter().any(|r| {
                        r.eq_ignore_ascii_case("ABERRATION") || r.eq_ignore_ascii_case("ALL")
                    })
                })
        } else {
            false
        };
        if is_aberration {
            possible_deaths += if has_reborn { 2 } else { 1 };
        }
        if let Some(sim) = item.orig_sim.as_ref() {
            let mult = if has_reborn { 2 } else { 1 };
            let dr_spawns = sim
                .deathrattle
                .iter()
                .chain(sim.extra_deathrattles.iter())
                .filter(|dr| dr.count > 0 && dr.tribes.iter().any(is_aberration_tribe))
                .map(|dr| usize::from(dr.count))
                .sum::<usize>();
            possible_deaths += dr_spawns * mult;
        }
        if possible_deaths >= needed {
            return true;
        }
    }
    possible_deaths >= needed
}

const EDIT_KEYWORDS: [(&str, &str, &str); 9] = [
    ("RESILIENT", "Resil.", "Стойк."),
    ("TAUNT", "Taunt", "Провок."),
    ("DIVINE_SHIELD", "DS", "Щит"),
    ("REBORN", "Reborn", "Перерожд."),
    ("VENOMOUS", "Venom", "Токсичн."),
    ("POISONOUS", "Poison", "Яд"),
    ("WINDFURY", "WF", "Ветер"),
    ("CLEAVE", "Cleave", "Клив"),
    ("STEALTH", "Stealth", "Скрытн."),
];

const PRINTED_KEYWORDS: &[&str] = &[
    "TAUNT",
    "DIVINE_SHIELD",
    "REBORN",
    "VENOMOUS",
    "POISONOUS",
    "WINDFURY",
    "CLEAVE",
    "STEALTH",
    "RESILIENT",
    "DEATHRATTLE",
    "BACON_RALLY",
    "AURA",
    "AVENGE",
    "START_OF_COMBAT",
    "TRIGGER_VISUAL",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Opponent,
    Friendly,
}

#[derive(Clone, Debug)]
pub(crate) struct SocGhostMinion {
    pub minion: Minion,
    pub source_label: String,
    pub source_slot: Option<usize>,
    pub insert_at: usize,
    pub observed: bool,
}

impl SocGhostMinion {
    fn tooltip_note(&self) -> String {
        let tag = if self.observed {
            "Start of Combat (observed)"
        } else {
            "Start of Combat"
        };
        format!("{tag} · {}", self.source_label)
    }
}

fn infer_soc_source(
    summoned: &Minion,
    pre_board: &[Minion],
    modifiers: &[String],
    hero_power: Option<&str>,
) -> (String, Option<usize>) {
    let cid = summoned.card_id.as_deref().unwrap_or("");
    let base = cid.strip_suffix("_G").unwrap_or(cid);
    let has_mod = |target: &str| modifiers.iter().any(|m| m == target);

    if let Some((idx, _)) = pre_board.iter().enumerate().find(|(_, m)| {
        m.card_id.as_deref() == Some(cid)
            && m.enchantments
                .iter()
                .any(|e| e.card_id.as_deref() == Some("BG36_MidGameEffect_000t90e"))
    }) {
        return ("Doppelganger (Dark Gift)".to_owned(), Some(idx));
    }

    if matches!(base, "BG27_503" | "BG31_HERO_811t2")
        && let Some((idx, _)) = pre_board
            .iter()
            .enumerate()
            .find(|(_, m)| m.card_id.as_deref() == Some(cid))
    {
        let label = if base == "BG27_503" {
            "Carbonic Copy"
        } else {
            "Zergling"
        };
        return (label.to_owned(), Some(idx));
    }

    if has_mod("BG30_MagicItem_972")
        && pre_board
            .first()
            .is_some_and(|m| m.card_id.as_deref() == Some(cid))
    {
        return ("Karazhan Chess Set".to_owned(), Some(0));
    }

    if has_mod("BG24_Reward_111") || has_mod("BG27_Anomaly_560") {
        let best_hp_idx = pre_board
            .iter()
            .enumerate()
            .max_by_key(|(idx, m)| (m.health.unwrap_or(0), usize::MAX - idx))
            .map(|(idx, _)| idx);
        if let Some(idx) = best_hp_idx
            && pre_board[idx].card_id.as_deref() == Some(cid)
        {
            let label = if has_mod("BG24_Reward_111") {
                "Evil Twin"
            } else {
                "Anomalous Twin"
            };
            return (label.to_owned(), Some(idx));
        }
    }

    if has_mod("BG30_MagicItem_821t2")
        && (cid == "TB_BaconUps_307" || cid.starts_with("TB_BaconShop_HP_105t"))
    {
        return ("Fishy Sticker".to_owned(), None);
    }

    if has_mod("BG30_MagicItem_303") && matches!(base, "BG_TTN_401") {
        return ("Automaton Portrait".to_owned(), None);
    }

    if hero_power == Some("BG23_HERO_201p") && cid == "BG23_HERO_201pt" {
        return ("Tentacular (Hero Power)".to_owned(), None);
    }

    if hero_power == Some("TB_BaconShop_HP_103") {
        return ("Embrace Your Rage (Hero Power)".to_owned(), None);
    }

    if hero_power == Some("BG22_HERO_002p") {
        let best_atk_idx = pre_board
            .iter()
            .enumerate()
            .max_by_key(|(idx, m)| (m.attack.unwrap_or(0), usize::MAX - idx))
            .map(|(idx, _)| idx);
        if let Some(idx) = best_atk_idx
            && pre_board[idx].card_id.as_deref() == Some(cid)
        {
            return ("Frostwolf Fervor (Hero Power)".to_owned(), Some(idx));
        }
    }

    if hero_power == Some("BG22_HERO_003p") {
        let best_hp_idx = pre_board
            .iter()
            .enumerate()
            .max_by_key(|(idx, m)| (m.health.unwrap_or(0), usize::MAX - idx))
            .map(|(idx, _)| idx);
        if let Some(idx) = best_hp_idx
            && pre_board[idx].card_id.as_deref() == Some(cid)
        {
            return ("Stormpike Strength (Hero Power)".to_owned(), Some(idx));
        }
    }

    if matches!(base, "BG32_330") {
        return ("Flighty Scout (Hand)".to_owned(), None);
    }

    ("Summoned in fight".to_owned(), None)
}

fn extract_observed_soc_ghosts(
    pre_board: &[Minion],
    post_board: &[Minion],
    modifiers: &[String],
    hero_power: Option<&str>,
) -> Vec<SocGhostMinion> {
    let cap = bg_sim_core::MAX_BOARD_SIZE.saturating_sub(pre_board.len());
    if cap == 0 || pre_board.is_empty() {
        return Vec::new();
    }
    let pre_pos_by_id: HashMap<u32, usize> = pre_board
        .iter()
        .enumerate()
        .filter(|(_, m)| m.entity_id != 0)
        .map(|(idx, m)| (m.entity_id, idx))
        .collect();
    if pre_pos_by_id.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut next_pre_slot = 0_usize;
    for m in post_board {
        if m.entity_id == 0 {
            continue;
        }
        if let Some(&pre_idx) = pre_pos_by_id.get(&m.entity_id) {
            next_pre_slot = next_pre_slot.max(pre_idx + 1);
            continue;
        }
        if out.len() >= cap {
            break;
        }
        let insert_at = next_pre_slot.min(pre_board.len());
        let (source_label, mut source_slot) = infer_soc_source(m, pre_board, modifiers, hero_power);
        if source_slot.is_none() && insert_at > 0 && pre_board[insert_at - 1].card_id == m.card_id {
            source_slot = Some(insert_at - 1);
        }
        let mut clean = m.clone();
        clean.entity_id = 0;
        out.push(SocGhostMinion {
            minion: clean,
            source_label,
            source_slot,
            insert_at,
            observed: true,
        });
    }
    out
}

fn make_ghost_copy(src: &Minion, source_label: &str, source_slot: usize) -> SocGhostMinion {
    let mut copy = src.clone();
    copy.entity_id = 0;
    copy.enchantments.clear();
    SocGhostMinion {
        minion: copy,
        source_label: source_label.to_owned(),
        source_slot: Some(source_slot),
        insert_at: source_slot + 1,
        observed: false,
    }
}

fn predict_soc_ghosts(
    board: &[SimMinion],
    modifiers: &[String],
    hero_power: Option<&str>,
) -> Vec<SocGhostMinion> {
    let cap = bg_sim_core::MAX_BOARD_SIZE.saturating_sub(board.len());
    if cap == 0 || board.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let push_ghost = |out: &mut Vec<SocGhostMinion>, g: SocGhostMinion| {
        if out.len() < cap {
            out.push(g);
        }
    };

    // 1. Dark Gift: Doppelganger (BG36_MidGameEffect_000t90e)
    for (idx, item) in board.iter().enumerate() {
        if out.len() >= cap {
            break;
        }
        if item
            .minion
            .enchantments
            .iter()
            .any(|e| e.card_id.as_deref() == Some("BG36_MidGameEffect_000t90e"))
        {
            push_ghost(
                &mut out,
                make_ghost_copy(&item.minion, "Doppelganger (Dark Gift)", idx),
            );
        }
    }

    // 2. Minion Start-of-Combat self-copiers (Carbonic Copy, Zergling)
    for (idx, item) in board.iter().enumerate() {
        if out.len() >= cap {
            break;
        }
        let cid = item.minion.card_id.as_deref().unwrap_or("");
        let (label, copies) = match cid {
            "BG27_503" => ("Carbonic Copy", 1_usize),
            "BG27_503_G" => ("Carbonic Copy", 2_usize),
            "BG31_HERO_811t2" => ("Zergling", 1_usize),
            "BG31_HERO_811t2_G" => ("Zergling", 2_usize),
            _ => continue,
        };
        for _ in 0..copies {
            push_ghost(&mut out, make_ghost_copy(&item.minion, label, idx));
        }
    }

    // 3. Trinkets / Quest Rewards / Anomalies that summon at Start of Combat
    for m in modifiers {
        if out.len() >= cap {
            break;
        }
        match m.as_str() {
            "BG30_MagicItem_972" => {
                if let Some(first) = board.first() {
                    push_ghost(
                        &mut out,
                        make_ghost_copy(&first.minion, "Karazhan Chess Set", 0),
                    );
                }
            }
            "BG24_Reward_111" | "BG27_Anomaly_560" => {
                if let Some((idx, best)) = board
                    .iter()
                    .enumerate()
                    .max_by_key(|(i, it)| (it.minion.health.unwrap_or(0), usize::MAX - i))
                {
                    let label = if m == "BG24_Reward_111" {
                        "Evil Twin"
                    } else {
                        "Anomalous Twin"
                    };
                    push_ghost(&mut out, make_ghost_copy(&best.minion, label, idx));
                }
            }
            "BG30_MagicItem_821t2" => {
                push_ghost(
                    &mut out,
                    SocGhostMinion {
                        minion: Minion {
                            entity_id: 0,
                            card_id: Some("TB_BaconUps_307".to_owned()),
                            position: 0,
                            attack: Some(4),
                            health: Some(4),
                            keywords: Vec::new(),
                            golden: Some(true),
                            tavern_tier: Some(1),
                            enchantments: Vec::new(),
                        },
                        source_label: "Fishy Sticker".to_owned(),
                        source_slot: None,
                        insert_at: board.len(),
                        observed: false,
                    },
                );
            }
            "BG30_MagicItem_303" => {
                push_ghost(
                    &mut out,
                    SocGhostMinion {
                        minion: Minion {
                            entity_id: 0,
                            card_id: Some("BG_TTN_401".to_owned()),
                            position: 0,
                            attack: Some(3),
                            health: Some(4),
                            keywords: Vec::new(),
                            golden: Some(false),
                            tavern_tier: Some(2),
                            enchantments: Vec::new(),
                        },
                        source_label: "Automaton Portrait".to_owned(),
                        source_slot: None,
                        insert_at: board.len(),
                        observed: false,
                    },
                );
            }
            _ => {}
        }
    }

    // 4. Hero Powers with deterministic Start-of-Combat summons
    if out.len() < cap
        && let Some(hp_id) = hero_power
    {
        match hp_id {
            "BG23_HERO_201p" => {
                push_ghost(
                    &mut out,
                    SocGhostMinion {
                        minion: Minion {
                            entity_id: 0,
                            card_id: Some("BG23_HERO_201pt".to_owned()),
                            position: 0,
                            attack: Some(2),
                            health: Some(2),
                            keywords: vec!["TAUNT".to_owned()],
                            golden: Some(false),
                            tavern_tier: Some(1),
                            enchantments: Vec::new(),
                        },
                        source_label: "Tentacular (Hero Power)".to_owned(),
                        source_slot: None,
                        insert_at: board.len(),
                        observed: false,
                    },
                );
            }
            "BG22_HERO_002p" => {
                if let Some((idx, best)) = board
                    .iter()
                    .enumerate()
                    .max_by_key(|(i, it)| (it.minion.attack.unwrap_or(0), usize::MAX - i))
                {
                    push_ghost(
                        &mut out,
                        make_ghost_copy(&best.minion, "Frostwolf Fervor (Hero Power)", idx),
                    );
                }
            }
            "BG22_HERO_003p" => {
                if let Some((idx, best)) = board
                    .iter()
                    .enumerate()
                    .max_by_key(|(i, it)| (it.minion.health.unwrap_or(0), usize::MAX - i))
                {
                    push_ghost(
                        &mut out,
                        make_ghost_copy(&best.minion, "Stormpike Strength (Hero Power)", idx),
                    );
                }
            }
            _ => {}
        }
    }

    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TabletopSlot {
    Real(usize),
    Ghost(usize),
    Empty,
}

fn build_tabletop_slots(
    board_len: usize,
    ghosts: &[SocGhostMinion],
) -> (
    [TabletopSlot; bg_sim_core::MAX_BOARD_SIZE],
    [usize; bg_sim_core::MAX_BOARD_SIZE],
) {
    let capped_len = board_len.min(bg_sim_core::MAX_BOARD_SIZE);
    let max_ghosts = bg_sim_core::MAX_BOARD_SIZE.saturating_sub(capped_len);
    let active = &ghosts[..ghosts.len().min(max_ghosts)];

    let mut slots = [TabletopSlot::Empty; bg_sim_core::MAX_BOARD_SIZE];
    let mut real_visual_slot = [0_usize; bg_sim_core::MAX_BOARD_SIZE];
    let mut cursor = 0_usize;

    let emit_ghosts_at =
        |target: usize,
         cursor: &mut usize,
         slots: &mut [TabletopSlot; bg_sim_core::MAX_BOARD_SIZE]| {
            for (g_idx, g) in active.iter().enumerate() {
                if g.insert_at == target && *cursor < bg_sim_core::MAX_BOARD_SIZE {
                    slots[*cursor] = TabletopSlot::Ghost(g_idx);
                    *cursor += 1;
                }
            }
        };

    emit_ghosts_at(0, &mut cursor, &mut slots);
    for (real_idx, visual_out) in real_visual_slot.iter_mut().enumerate().take(capped_len) {
        if cursor < bg_sim_core::MAX_BOARD_SIZE {
            slots[cursor] = TabletopSlot::Real(real_idx);
            *visual_out = cursor;
            cursor += 1;
        }
        emit_ghosts_at(real_idx + 1, &mut cursor, &mut slots);
    }
    for (g_idx, g) in active.iter().enumerate() {
        if g.insert_at > capped_len && cursor < bg_sim_core::MAX_BOARD_SIZE {
            slots[cursor] = TabletopSlot::Ghost(g_idx);
            cursor += 1;
        }
    }
    (slots, real_visual_slot)
}

#[derive(Clone)]
pub struct SimMinion {
    pub id: u64,
    pub minion: Minion,
    orig_ui: Option<Minion>,
    orig_sim: Option<bg_sim_core::Minion>,
}

#[derive(Clone)]
struct SimBaseContext {
    scenario: bg_sim_core::Scenario,
    start_mode: StartMode,
    opponent_soc_already_resolved: bool,
    friendly_fighter: Fighter,
    opponent_fighter: Fighter,
    snapshot: Option<CombatSnapshot>,
    friendly_base_modifiers: Vec<String>,
    opponent_base_modifiers: Vec<String>,
    #[allow(dead_code)]
    friendly_comp_orig: Vec<bg_sim_core::Minion>,
    #[allow(dead_code)]
    opponent_comp_orig: Vec<bg_sim_core::Minion>,
}

fn resolve_combat_scenario(
    combat: &bg_state_engine::Combat,
    cards: &[Card],
) -> anyhow::Result<(bg_sim_core::Scenario, StartMode)> {
    if observed::is_partial_opening_only(combat, cards) {
        observed::scenario_from_combat(combat, cards, StartMode::FirstAttackSnapshot)
            .map(|s| (s, StartMode::FirstAttackSnapshot))
            .or_else(|_| {
                observed::scenario_from_combat(combat, cards, StartMode::PreCombat)
                    .map(|s| (s, StartMode::PreCombat))
            })
    } else {
        observed::scenario_from_combat(combat, cards, StartMode::PreCombat)
            .map(|s| (s, StartMode::PreCombat))
            .or_else(|_| {
                observed::scenario_from_combat(combat, cards, StartMode::FirstAttackSnapshot)
                    .map(|s| (s, StartMode::FirstAttackSnapshot))
            })
    }
}

fn strip_already_resolved_start_of_combat(warband: &mut bg_sim_core::Warband) {
    for minion in &mut warband.minions {
        minion.start_of_combat = None;
        minion.start_of_combat_rule = None;
    }
    warband.effects.start_effects = [None; bg_sim_core::MAX_SIDE_START_EFFECTS];
    warband.effects.start_effects_len = 0;
    warband.effects.wingmen = false;
    warband.effects.blessed_or_blighted = false;
    warband.effects.anomalous_twin = false;
    warband.effects.fragrant_phylactery = None;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RightRailMode {
    Minions(Side),
    Heroes(Side),
    Modifiers(Side),
    HeroPowers(Side),
    Anomalies,
}

#[derive(Clone)]
struct SimInitialSnapshot {
    context_label: String,
    opponent_hero_card_id: String,
    friendly_hero_card_id: String,
    opponent_hero: String,
    friendly_hero: String,
    opponent_tier: u8,
    friendly_tier: u8,
    opponent_hp: u16,
    friendly_hp: u16,
    opponent_armor: u16,
    friendly_armor: u16,
    opponent_is_ghost: bool,
    opponent_hero_power: Option<String>,
    friendly_hero_power: Option<String>,
    opponent_hp_history: Vec<HeroPowerChange>,
    friendly_hp_history: Vec<HeroPowerChange>,
    damage_cap: u8,
    opponent: Vec<SimMinion>,
    friendly: Vec<SimMinion>,
    opponent_modifiers: Vec<String>,
    friendly_modifiers: Vec<String>,
    base_ctx: Option<SimBaseContext>,
    loaded_audit: Option<RoundOrderAuditRow>,
    played_friendly_snapshot: Vec<Minion>,
    played_friendly_compiled: Option<Vec<bg_sim_core::Minion>>,
    observed_friendly_soc_ghosts: Vec<SocGhostMinion>,
    observed_opponent_soc_ghosts: Vec<SocGhostMinion>,
}

#[derive(Clone, Copy)]
struct BoardDragState {
    side: Side,
    src_idx: usize,
    dst_idx: usize,
    token_id: u64,
    grab_offset: Vec2,
    last_pointer: Pos2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct OrderMoveStep {
    token_id: u64,
    src_idx: usize,
    dst_idx: usize,
}

struct OrderAnimState {
    current: OrderMoveStep,
    remaining: VecDeque<OrderMoveStep>,
    started_at: Instant,
}

pub struct SimulatorView {
    pub context_label: String,
    pub opponent_hero_card_id: String,
    pub friendly_hero_card_id: String,
    pub opponent_hero: String,
    pub friendly_hero: String,
    pub opponent_tier: u8,
    pub friendly_tier: u8,
    pub opponent_hp: u16,
    pub friendly_hp: u16,
    pub opponent_armor: u16,
    pub friendly_armor: u16,
    pub opponent_is_ghost: bool,
    pub opponent_hero_power: Option<String>,
    pub friendly_hero_power: Option<String>,
    pub opponent_hp_history: Vec<HeroPowerChange>,
    pub friendly_hp_history: Vec<HeroPowerChange>,
    pub damage_cap: u8,
    pub opponent: Vec<SimMinion>,
    pub friendly: Vec<SimMinion>,
    pub opponent_modifiers: Vec<String>,
    pub friendly_modifiers: Vec<String>,
    active_tribes: Vec<String>,
    base_ctx: Option<SimBaseContext>,
    sandbox_season_15: bool,
    sandbox_preview_pool: Arc<Vec<PoolCard>>,
    sandbox_deities: [Option<bg_sim_core::Deity>; 2],
    pub selected: Option<(Side, u64)>,
    pub summary: Option<SimSummary>,
    pub optimize_result: Option<OptimizeOutcome>,
    pub error_message: Option<String>,
    pub gallery_rail: RightRailState,
    pub rail_mode: RightRailMode,
    pub rail_search: String,
    pub dock_show_replay: bool,
    drag: Option<BoardDragState>,
    order_anim: Option<OrderAnimState>,
    next_token_id: u64,
    next_request_id: u64,
    seed_counter: u64,
    pending_sim_req: Option<u64>,
    pending_opt_req: Option<u64>,
    pending_refine_at: Option<Instant>,
    pending_sim_gen: Option<u64>,
    active_sim_gen: Option<u64>,
    pending_replay_on_summary: bool,
    summary_gen: u64,
    prev_summary_win_pct: Option<f32>,
    last_win_delta: Option<f32>,
    has_edits: bool,
    loaded_review_key: Option<(String, u32)>,
    last_active_at: Option<Instant>,
    slot_deltas: Option<(u64, usize, Vec<SlotDelta>)>,
    pending_slot_sweep_gen: Option<u64>,
    tech_suggestions: Option<Vec<TechSuggestion>>,
    tech_cache_key: Option<(u64, usize)>,
    pending_tech_gen: Option<u64>,
    pending_tech_target: Option<usize>,
    tech_popout_open: bool,
    pre_tech_friendly: Option<Vec<SimMinion>>,
    applied_tech_idx: Option<usize>,
    key_swings_report: Option<KeySwingsReport>,
    key_swings_cache_gen: Option<u64>,
    pending_key_swings_req: Option<(u64, u64)>,
    key_swings_popout_open: bool,
    hovered_swing: Option<SwingKind>,
    last_opponent_slot_rects: Vec<Rect>,
    last_friendly_slot_rects: Vec<Rect>,
    last_vs_center: Option<Pos2>,
    review_hydrated: bool,
    pre_opt_friendly: Option<Vec<SimMinion>>,
    is_order_optimal: bool,
    initial_load: Option<SimInitialSnapshot>,
    loaded_audit: Option<RoundOrderAuditRow>,
    played_friendly_snapshot: Vec<Minion>,
    played_friendly_compiled: Option<Vec<bg_sim_core::Minion>>,
    observed_friendly_soc_ghosts: Vec<SocGhostMinion>,
    observed_opponent_soc_ghosts: Vec<SocGhostMinion>,
    showing_optimal: bool,
    replay_steps: Option<Vec<ReplayStep>>,
    replay_step_idx: usize,
    pending_replay_req: Option<u64>,
    replay_is_best_win: bool,
    pub live_sync: bool,
    live_sync_paused_by_edit: bool,
    live_match_available: bool,
    last_live_sig: Option<u64>,
    last_live_match_number: Option<u32>,
    last_live_phase: Option<bg_state_engine::Phase>,
    live_changes_while_paused: u32,
    last_seen_live_sig_while_paused: Option<u64>,
    pending_live_apply: Option<(Instant, u64)>,
}

impl Default for SimulatorView {
    fn default() -> Self {
        Self {
            context_label: "Combat Sandbox".to_owned(),
            opponent_hero_card_id: String::new(),
            friendly_hero_card_id: String::new(),
            opponent_hero: "Opponent".to_owned(),
            friendly_hero: "You".to_owned(),
            opponent_tier: 6,
            friendly_tier: 6,
            opponent_hp: 30,
            friendly_hp: 30,
            opponent_armor: 0,
            friendly_armor: 0,
            opponent_is_ghost: false,
            opponent_hero_power: None,
            friendly_hero_power: None,
            opponent_hp_history: Vec::new(),
            friendly_hp_history: Vec::new(),
            damage_cap: 15,
            opponent: Vec::new(),
            friendly: Vec::new(),
            opponent_modifiers: Vec::new(),
            friendly_modifiers: Vec::new(),
            active_tribes: Vec::new(),
            base_ctx: None,
            sandbox_season_15: true,
            sandbox_preview_pool: Arc::default(),
            sandbox_deities: [None; 2],
            selected: None,
            summary: None,
            optimize_result: None,
            error_message: None,
            gallery_rail: RightRailState::simulator_default(),
            rail_mode: RightRailMode::Minions(Side::Friendly),
            rail_search: String::new(),
            dock_show_replay: false,
            drag: None,
            order_anim: None,
            next_token_id: 1,
            next_request_id: 1,
            seed_counter: 1,
            pending_sim_req: None,
            pending_opt_req: None,
            pending_refine_at: None,
            pending_sim_gen: None,
            active_sim_gen: None,
            pending_replay_on_summary: false,
            summary_gen: 0,
            prev_summary_win_pct: None,
            last_win_delta: None,
            has_edits: false,
            loaded_review_key: None,
            last_active_at: None,
            slot_deltas: None,
            pending_slot_sweep_gen: None,
            tech_suggestions: None,
            tech_cache_key: None,
            pending_tech_gen: None,
            pending_tech_target: None,
            tech_popout_open: false,
            pre_tech_friendly: None,
            applied_tech_idx: None,
            key_swings_report: None,
            key_swings_cache_gen: None,
            pending_key_swings_req: None,
            key_swings_popout_open: false,
            hovered_swing: None,
            last_opponent_slot_rects: Vec::new(),
            last_friendly_slot_rects: Vec::new(),
            last_vs_center: None,
            review_hydrated: false,
            pre_opt_friendly: None,
            is_order_optimal: false,
            initial_load: None,
            loaded_audit: None,
            played_friendly_snapshot: Vec::new(),
            played_friendly_compiled: None,
            observed_friendly_soc_ghosts: Vec::new(),
            observed_opponent_soc_ghosts: Vec::new(),
            showing_optimal: false,
            replay_steps: None,
            replay_step_idx: 0,
            pending_replay_req: None,
            replay_is_best_win: false,
            live_sync: true,
            live_sync_paused_by_edit: false,
            live_match_available: false,
            last_live_sig: None,
            last_live_match_number: None,
            last_live_phase: None,
            live_changes_while_paused: 0,
            last_seen_live_sig_while_paused: None,
            pending_live_apply: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum TechButtonState {
    ScanningForeground,
    HasGains {
        count: usize,
        top_delta: f32,
        top_label: String,
    },
    NoGains,
    Idle,
}

impl SimulatorView {
    fn clear_key_swings_state(&mut self) {
        self.key_swings_report = None;
        self.key_swings_cache_gen = None;
        self.pending_key_swings_req = None;
        self.key_swings_popout_open = false;
        self.hovered_swing = None;
    }

    fn clear_tech_state(&mut self, keep_pre_tech: bool) {
        self.tech_suggestions = None;
        self.tech_cache_key = None;
        self.pending_tech_gen = None;
        self.pending_tech_target = None;
        self.tech_popout_open = false;
        self.clear_key_swings_state();
        if !keep_pre_tech {
            self.pre_tech_friendly = None;
            self.applied_tech_idx = None;
        }
    }

    pub fn has_edits(&self) -> bool {
        self.has_edits
    }

    pub fn loaded_review_key(&self) -> Option<(&str, u32)> {
        self.loaded_review_key
            .as_ref()
            .map(|(k, r)| (k.as_str(), *r))
    }

    pub fn clear_review_session(&mut self) {
        self.loaded_review_key = None;
        self.has_edits = false;
        self.initial_load = None;
        self.summary = None;
        self.prev_summary_win_pct = None;
        self.last_win_delta = None;
        self.optimize_result = None;
        self.clear_tech_state(false);
        self.review_hydrated = false;
        self.pre_opt_friendly = None;
        self.replay_steps = None;
        self.replay_step_idx = 0;
        self.dock_show_replay = false;
        self.drag = None;
        self.order_anim = None;
        self.selected = None;
        self.pending_sim_req = None;
        self.pending_opt_req = None;
        self.pending_replay_req = None;
        self.pending_slot_sweep_gen = None;
        self.active_sim_gen = None;
        self.pending_replay_on_summary = false;
        self.pending_live_apply = None;
        self.error_message = None;
        self.observed_friendly_soc_ghosts.clear();
        self.observed_opponent_soc_ghosts.clear();
    }

    pub fn clear_sandbox(&mut self, sim_gen: &AtomicU64) {
        let _ = sim_gen.fetch_add(1, Ordering::AcqRel);
        self.clear_review_session();
        self.context_label = "Combat Sandbox".to_owned();
        self.opponent_hero_card_id.clear();
        self.friendly_hero_card_id.clear();
        self.opponent_hero = "Opponent".to_owned();
        self.friendly_hero = "You".to_owned();
        self.opponent_tier = 6;
        self.friendly_tier = 6;
        self.opponent_hp = 30;
        self.friendly_hp = 30;
        self.opponent_armor = 0;
        self.friendly_armor = 0;
        self.opponent_is_ghost = false;
        self.opponent_hero_power = None;
        self.friendly_hero_power = None;
        self.opponent_hp_history.clear();
        self.friendly_hp_history.clear();
        self.damage_cap = 15;
        self.opponent.clear();
        self.friendly.clear();
        self.opponent_modifiers.clear();
        self.friendly_modifiers.clear();
        self.base_ctx = None;
        self.sandbox_deities = [None; 2];
        self.loaded_audit = None;
        self.played_friendly_snapshot.clear();
        self.played_friendly_compiled = None;
        self.observed_friendly_soc_ghosts.clear();
        self.observed_opponent_soc_ghosts.clear();
        self.showing_optimal = false;
        self.is_order_optimal = false;
        self.rail_mode = RightRailMode::Minions(Side::Friendly);
        self.rail_search.clear();
        self.live_sync = false;
        self.live_sync_paused_by_edit = false;
        self.last_live_sig = None;
        self.live_changes_while_paused = 0;
        self.last_seen_live_sig_while_paused = None;
    }

    fn active_soc_ghosts(&self, side: Side) -> Vec<SocGhostMinion> {
        let (board, mods, hero_power, observed) = match side {
            Side::Friendly => (
                &self.friendly,
                &self.friendly_modifiers,
                self.friendly_hero_power.as_deref(),
                &self.observed_friendly_soc_ghosts,
            ),
            Side::Opponent => (
                &self.opponent,
                &self.opponent_modifiers,
                self.opponent_hero_power.as_deref(),
                &self.observed_opponent_soc_ghosts,
            ),
        };
        let cap = bg_sim_core::MAX_BOARD_SIZE.saturating_sub(board.len());
        if cap == 0 {
            return Vec::new();
        }
        if !self.has_edits {
            if !observed.is_empty() {
                return observed.iter().take(cap).cloned().collect();
            }
            if self
                .base_ctx
                .as_ref()
                .is_some_and(|c| c.start_mode == StartMode::FirstAttackSnapshot)
            {
                return Vec::new();
            }
        }
        predict_soc_ghosts(board, mods, hero_power)
    }

    fn active_awakening_deity(&self, side: Side, cards: &[Card]) -> Option<AwakeningDeityDisplay> {
        let (deity, reborn) = if let Some(base) = self.base_ctx.as_ref() {
            let wb = match side {
                Side::Friendly => &base.scenario.friendly,
                Side::Opponent => &base.scenario.opponent,
            };
            (wb.deity?, wb.effects.evil_experiment)
        } else if self.sandbox_season_15 {
            let idx = match side {
                Side::Friendly => 0,
                Side::Opponent => 1,
            };
            (self.sandbox_deities[idx]?, false)
        } else {
            return None;
        };

        if let Some(sum) = self.summary.as_ref()
            && sum.completed > 0
        {
            let pct = match side {
                Side::Friendly => sum.friendly_deity_awaken_pct,
                Side::Opponent => sum.opponent_deity_awaken_pct,
            };
            return (pct > 0.0).then_some(AwakeningDeityDisplay { deity, reborn });
        }

        let board = match side {
            Side::Friendly => &self.friendly,
            Side::Opponent => &self.opponent,
        };
        board_can_awaken_deity(deity, board, cards)
            .then_some(AwakeningDeityDisplay { deity, reborn })
    }

    pub fn summary(&self) -> Option<&SimSummary> {
        self.summary.as_ref()
    }

    pub fn is_optimizing(&self) -> bool {
        self.pending_opt_req.is_some()
    }

    pub fn is_sim_running(&self) -> bool {
        self.pending_sim_req.is_some()
    }

    pub fn is_order_animating(&self) -> bool {
        self.order_anim.is_some()
    }

    pub fn is_board_modified(&self) -> bool {
        self.has_edits
            || self.pre_opt_friendly.is_some()
            || self.pre_tech_friendly.is_some()
            || self.drag.as_ref().is_some_and(|d| d.dst_idx != d.src_idx)
    }

    #[cfg(test)]
    pub(crate) fn set_test_review_state(
        &mut self,
        key: &str,
        round: u32,
        summary: Option<SimSummary>,
        optimized: bool,
    ) {
        self.loaded_review_key = Some((key.to_owned(), round));
        self.summary = summary;
        self.pre_opt_friendly = if optimized {
            Some(self.friendly.clone())
        } else {
            None
        };
        self.is_order_optimal = optimized;
    }

    pub fn is_order_optimal(&self) -> bool {
        self.is_order_optimal
    }

    pub fn optimize_outcome(&self) -> Option<&OptimizeOutcome> {
        self.optimize_result.as_ref()
    }

    #[cfg(test)]
    pub(crate) fn set_test_optimize_outcome(&mut self, outcome: Option<OptimizeOutcome>) {
        self.optimize_result = outcome;
    }

    pub fn is_live_paused_by_edit(&self) -> bool {
        self.live_sync_paused_by_edit
    }

    pub fn live_changes_while_paused(&self) -> u32 {
        self.live_changes_while_paused
    }

    pub fn win_delta_since_last(&self) -> Option<f32> {
        self.last_win_delta
    }

    pub fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    pub fn is_replay_active(&self) -> bool {
        self.replay_steps.is_some() || self.pending_replay_req.is_some()
    }

    pub fn has_selected_minion(&self) -> bool {
        self.selected.is_some()
    }

    pub fn can_revert_order(&self) -> bool {
        self.pre_opt_friendly.is_some()
    }

    pub fn revert_order(
        &mut self,
        ctx: Option<&egui::Context>,
        cards: &[Card],
        sim_tx: &Sender<SimJob>,
        sim_gen: &AtomicU64,
    ) {
        let Some(prev) = self.pre_opt_friendly.take() else {
            return;
        };
        if prev.len() == self.friendly.len() {
            let mut target_order = Vec::with_capacity(prev.len());
            for item in &prev {
                if let Some(pos) = self.friendly.iter().position(|cur| cur.id == item.id) {
                    target_order.push(pos);
                } else {
                    break;
                }
            }
            if target_order.len() == self.friendly.len() {
                let current_ids: Vec<u64> = self.friendly.iter().map(|m| m.id).collect();
                let moves = plan_order_moves(&current_ids, &target_order);
                if let Some((&first, rest)) = moves.split_first() {
                    self.optimize_result = None;
                    self.is_order_optimal = false;
                    self.showing_optimal = false;
                    self.drag = None;
                    self.slot_deltas = None;
                    self.pending_slot_sweep_gen = None;
                    self.clear_tech_state(true);
                    self.order_anim = Some(OrderAnimState {
                        current: first,
                        remaining: rest.iter().copied().collect(),
                        started_at: Instant::now(),
                    });
                    self.last_active_at = Some(Instant::now());
                    return;
                }
            }
        }
        self.friendly = prev;
        reindex_positions(&mut self.friendly);
        self.order_anim = None;
        self.optimize_result = None;
        self.is_order_optimal = false;
        self.showing_optimal = false;
        self.drag = None;
        self.slot_deltas = None;
        self.pending_slot_sweep_gen = None;
        self.clear_tech_state(true);
        self.schedule_progressive_sim(ctx, cards, sim_tx, sim_gen, true);
    }

    pub fn trigger_best_order(&mut self, cards: &[Card], sim_tx: &Sender<SimJob>) {
        if !self.has_edits
            && self.order_anim.is_none()
            && let Some(audit) = self.loaded_audit.clone()
            && audit.best_order != audit.played_order
            && audit.best_order.len() == self.friendly.len()
            && self
                .summary
                .as_ref()
                .is_none_or(|s| (audit.played_win_pct - s.win_pct).abs() <= 10.0)
        {
            let best_order: Vec<usize> = audit.best_order.iter().map(|&i| i as usize).collect();
            let current_ids: Vec<u64> = self.friendly.iter().map(|m| m.id).collect();
            let moves = plan_order_moves(&current_ids, &best_order);
            if let Some((&first, rest)) = moves.split_first() {
                self.prev_summary_win_pct = self
                    .summary
                    .as_ref()
                    .map(|s| s.win_pct)
                    .or(Some(audit.played_win_pct));
                self.pre_opt_friendly = Some(self.friendly.clone());
                self.showing_optimal = false;
                self.drag = None;
                self.slot_deltas = None;
                self.pending_slot_sweep_gen = None;
                self.clear_tech_state(true);
                self.is_order_optimal = true;
                self.order_anim = Some(OrderAnimState {
                    current: first,
                    remaining: rest.iter().copied().collect(),
                    started_at: Instant::now(),
                });
                self.optimize_result = Some(OptimizeOutcome {
                    best_order,
                    reordered_friendly: Vec::new(),
                    baseline_win_pct: audit.played_win_pct,
                    delta_win_pct: audit.best_win_pct - audit.played_win_pct,
                    delta_avg_dmg_taken: audit.best_avg_dmg_taken - audit.played_avg_dmg_taken,
                    best_summary: SimSummary::default(),
                    note: String::new(),
                });
                self.last_active_at = Some(Instant::now());
                return;
            }
        }
        self.dispatch_optimize_order(cards, sim_tx);
    }

    pub fn trigger_tech_scan(
        &mut self,
        cards: &[Card],
        sim_tx: &Sender<SimJob>,
        sim_gen: &AtomicU64,
    ) {
        self.key_swings_popout_open = false;
        self.hovered_swing = None;
        self.tech_popout_open = true;
        if self.friendly.is_empty() || self.opponent.is_empty() {
            return;
        }
        let generation = sim_gen.load(Ordering::Acquire);
        let target_idx = self.pick_tech_target_idx();
        let has_cached = (self.pre_tech_friendly.is_some() && self.tech_suggestions.is_some())
            || (self.tech_suggestions.is_some()
                && self.tech_cache_key == Some((generation, target_idx)));
        if has_cached {
            self.last_active_at = Some(Instant::now());
            return;
        }
        if self.pending_tech_gen == Some(generation) && self.pending_tech_target == Some(target_idx)
        {
            self.last_active_at = Some(Instant::now());
            return;
        }
        self.dispatch_tech_scan_internal(cards, sim_tx, sim_gen, false);
    }

    pub(crate) fn is_tech_popout_open(&self) -> bool {
        self.tech_popout_open
    }

    pub(crate) fn tech_button_state(&self, sim_gen: &AtomicU64) -> TechButtonState {
        if self.pending_tech_gen.is_some() && self.tech_popout_open {
            return TechButtonState::ScanningForeground;
        }
        if let Some(list) = self.tech_suggestions.as_ref() {
            let valid = self.pre_tech_friendly.is_some()
                || self.tech_cache_key
                    == Some((sim_gen.load(Ordering::Acquire), self.pick_tech_target_idx()));
            if valid {
                if let Some(first) = list.first() {
                    return TechButtonState::HasGains {
                        count: list.len(),
                        top_delta: first.delta_win_pct,
                        top_label: first.label.clone(),
                    };
                }
                if !self.can_revert_tech() {
                    return TechButtonState::NoGains;
                }
            }
        }
        TechButtonState::Idle
    }

    pub(crate) fn ensure_tech_precalc(
        &mut self,
        cards: &[Card],
        sim_tx: &Sender<SimJob>,
        sim_gen: &AtomicU64,
        allow_live_precalc: bool,
    ) {
        if self.friendly.is_empty()
            || self.opponent.is_empty()
            || self.drag.is_some()
            || self.order_anim.is_some()
            || self.pending_sim_req.is_some()
            || self.pending_refine_at.is_some()
            || self.pending_opt_req.is_some()
            || self.replay_steps.is_some()
            || self.pre_tech_friendly.is_some()
            || (self.loaded_review_key.is_some() && !self.review_hydrated)
            || !allow_live_precalc
            || (self.live_sync && self.last_live_phase == Some(bg_state_engine::Phase::Combat))
        {
            return;
        }
        let generation = sim_gen.load(Ordering::Acquire);
        let target_idx = self.pick_tech_target_idx();
        if self.tech_cache_key == Some((generation, target_idx)) {
            return;
        }
        if self.pending_tech_gen == Some(generation) && self.pending_tech_target == Some(target_idx)
        {
            return;
        }
        if self
            .summary
            .as_ref()
            .is_some_and(|s| !s.is_preview && s.win_pct >= 99.5)
        {
            self.tech_suggestions = Some(Vec::new());
            self.tech_cache_key = Some((generation, target_idx));
            self.pending_tech_gen = None;
            self.pending_tech_target = None;
            return;
        }
        self.dispatch_tech_scan_internal(cards, sim_tx, sim_gen, true);
    }

    pub(crate) fn can_revert_tech(&self) -> bool {
        self.pre_tech_friendly.is_some()
    }

    pub(crate) fn close_tech_popout(&mut self) {
        self.tech_popout_open = false;
    }

    pub(crate) fn is_key_swings_popout_open(&self) -> bool {
        self.key_swings_popout_open
    }

    pub(crate) fn is_key_swings_scanning(&self) -> bool {
        self.pending_key_swings_req.is_some()
    }

    pub(crate) fn close_key_swings_popout(&mut self) {
        self.key_swings_popout_open = false;
        self.hovered_swing = None;
    }

    pub(crate) fn trigger_key_swings(
        &mut self,
        cards: &[Card],
        sim_tx: &Sender<SimJob>,
        sim_gen: &AtomicU64,
    ) {
        if self.friendly.is_empty() || self.opponent.is_empty() {
            return;
        }
        self.tech_popout_open = false;
        self.key_swings_popout_open = true;
        self.hovered_swing = None;
        let cur_gen = sim_gen.load(Ordering::Acquire);
        if self.key_swings_report.is_some() && self.key_swings_cache_gen == Some(cur_gen) {
            return;
        }
        if self
            .pending_key_swings_req
            .is_some_and(|(pending_gen, _)| pending_gen == cur_gen)
        {
            return;
        }
        let (scenario, start_mode) = self.build_scenario_and_mode(cards);
        let request_id = self.alloc_request_id();
        let seed = self.summary.as_ref().filter(|s| s.seed != 0).map_or_else(
            || {
                self.seed_counter = self.seed_counter.wrapping_add(1);
                0xC1AD_E400_u64 ^ self.seed_counter.wrapping_mul(0x9E37_79B9_7F4A_7C15)
            },
            |s| s.seed,
        );
        self.last_active_at = Some(Instant::now());
        self.pending_key_swings_req = Some((cur_gen, request_id));
        let _ = sim_tx.send(SimJob::AnalyzeKeySwings {
            generation: cur_gen,
            request_id,
            scenario,
            start_mode,
            iterations: 1_000,
            seed,
        });
    }

    pub(crate) fn trigger_replay_trial(
        &mut self,
        seed: u64,
        trial_index: u32,
        is_best_win: bool,
        cards: &[Card],
        sim_tx: &Sender<SimJob>,
    ) {
        if self.friendly.is_empty() || self.opponent.is_empty() {
            return;
        }
        self.pending_replay_on_summary = false;
        self.key_swings_popout_open = false;
        self.hovered_swing = None;
        self.order_anim = None;
        let (scenario, start_mode) = self.build_scenario_and_mode(cards);
        let request_id = self.alloc_request_id();
        let friendly_names = Self::board_names(&self.friendly, cards);
        let opponent_names = Self::board_names(&self.opponent, cards);
        self.last_active_at = Some(Instant::now());
        self.pending_replay_req = Some(request_id);
        self.dock_show_replay = true;
        let _ = sim_tx.send(SimJob::ReplaySteps {
            request_id,
            scenario,
            start_mode,
            seed,
            trial_index,
            is_best_win,
            friendly_names,
            opponent_names,
        });
    }

    pub(crate) fn revert_tech(
        &mut self,
        ctx: Option<&egui::Context>,
        cards: &[Card],
        sim_tx: &Sender<SimJob>,
        sim_gen: &AtomicU64,
    ) {
        if let Some(prev) = self.pre_tech_friendly.take() {
            self.friendly = prev;
            reindex_positions(&mut self.friendly);
            self.applied_tech_idx = None;
            self.tech_cache_key = None;
            self.optimize_result = None;
            self.is_order_optimal = false;
            self.showing_optimal = false;
            self.selected = None;
            self.schedule_progressive_sim(ctx, cards, sim_tx, sim_gen, true);
        }
    }

    pub fn trigger_replay_worst_loss(&mut self, cards: &[Card], sim_tx: &Sender<SimJob>) {
        let Some(summary) = self.summary.as_ref() else {
            self.pending_replay_on_summary = true;
            return;
        };
        if (summary.is_preview || summary.completed == 0) && summary.worst_seed.is_none() {
            self.pending_replay_on_summary = true;
            return;
        }
        let Some(trial_index) = summary.worst_seed else {
            self.pending_replay_on_summary = false;
            return;
        };
        self.pending_replay_on_summary = false;
        let seed = summary.seed;
        self.trigger_replay_trial(seed, trial_index, false, cards, sim_tx);
    }

    pub(crate) fn ensure_replay_worst_loss(
        &mut self,
        cards: &[Card],
        sim_tx: &Sender<SimJob>,
        sim_gen: &AtomicU64,
    ) {
        if let Some(sum) = self.summary.as_ref()
            && sum.worst_seed.is_some()
        {
            self.trigger_replay_worst_loss(cards, sim_tx);
            return;
        }
        self.pending_replay_on_summary = true;
        if self.pending_sim_req.is_none() && !self.friendly.is_empty() && !self.opponent.is_empty()
        {
            self.schedule_progressive_sim(None, cards, sim_tx, sim_gen, true);
        }
    }

    pub fn reset_review_to_actual(
        &mut self,
        cards: &[Card],
        sim_tx: &Sender<SimJob>,
        sim_gen: &AtomicU64,
    ) {
        self.reset_to_initial(cards, sim_tx, sim_gen);
    }

    pub fn was_recently_active(&self) -> bool {
        self.drag.is_some()
            || self.order_anim.is_some()
            || self.pending_sim_req.is_some()
            || self.pending_opt_req.is_some()
            || (self.pending_tech_gen.is_some() && self.tech_popout_open)
            || self.pending_key_swings_req.is_some()
            || self.pending_replay_req.is_some()
            || self.pending_refine_at.is_some()
            || self
                .last_active_at
                .is_some_and(|t| t.elapsed() < Duration::from_millis(150))
    }

    fn alloc_token_id(&mut self) -> u64 {
        let id = self.next_token_id;
        self.next_token_id += 1;
        id
    }

    fn alloc_request_id(&mut self) -> u64 {
        let id = self.next_request_id;
        self.next_request_id += 1;
        id
    }

    fn wrap_board(&mut self, minions: Vec<Minion>) -> Vec<SimMinion> {
        self.wrap_board_with_compiled(minions, None)
    }

    fn wrap_board_with_compiled(
        &mut self,
        minions: Vec<Minion>,
        compiled: Option<Vec<bg_sim_core::Minion>>,
    ) -> Vec<SimMinion> {
        let clipped: Vec<Minion> = minions
            .into_iter()
            .take(bg_sim_core::MAX_BOARD_SIZE)
            .collect();
        let paired = compiled.filter(|c| c.len() == clipped.len());
        let mut board: Vec<SimMinion> = match paired {
            Some(comp) => clipped
                .into_iter()
                .zip(comp)
                .map(|(minion, sim_m)| {
                    let id = self.alloc_token_id();
                    SimMinion {
                        id,
                        orig_ui: Some(minion.clone()),
                        orig_sim: Some(sim_m),
                        minion,
                    }
                })
                .collect(),
            None => clipped
                .into_iter()
                .map(|minion| {
                    let id = self.alloc_token_id();
                    SimMinion {
                        id,
                        minion,
                        orig_ui: None,
                        orig_sim: None,
                    }
                })
                .collect(),
        };
        reindex_positions(&mut board);
        board
    }

    pub(crate) fn load_round_preview(
        &mut self,
        req: OpenSimRequest,
        match_key: String,
        cards: &[Card],
    ) {
        self.pending_replay_on_summary = false;
        self.pending_live_apply = None;
        self.pending_refine_at = None;
        self.pending_sim_gen = None;
        self.pending_sim_req = None;
        self.pending_opt_req = None;
        self.pending_replay_req = None;
        self.pending_slot_sweep_gen = None;
        self.active_sim_gen = None;
        self.prev_summary_win_pct = None;
        self.last_win_delta = None;
        self.clear_tech_state(false);
        self.review_hydrated = !req.round.has_combat;

        let cap = if req.round.round >= 11 { 15 } else { 10 };
        let ru = current_lang() == Language::Ru;
        let cap_label = if ru {
            format!("Кап {cap}")
        } else {
            format!("Cap {cap}")
        };
        self.context_label = if ru {
            format!(
                "Раунд {} · {} против {} · {cap_label}",
                req.round.round, req.hero, req.round.opponent_hero
            )
        } else {
            format!(
                "Round {} · {} vs {} · {cap_label}",
                req.round.round, req.hero, req.round.opponent_hero
            )
        };
        self.friendly_hero_card_id = req.hero_card_id;
        self.opponent_hero_card_id = req.round.opponent_hero_id.clone();
        self.friendly_hero = req.hero;
        self.opponent_hero = req.round.opponent_hero;
        self.damage_cap = cap;
        self.loaded_audit = req.order_audit;
        self.loaded_review_key = Some((match_key, req.round.round));
        self.showing_optimal = false;
        self.has_edits = false;
        self.opponent_armor = 0;
        self.friendly_armor = 0;
        self.opponent_hero_power = req.round.opponent_hero_power;
        self.friendly_hero_power = req.round.friendly_hero_power;
        self.opponent_hp_history = req.opponent_hp_history;
        self.friendly_hp_history = req.friendly_hp_history;
        self.active_tribes = req.active_tribes;
        self.opponent_is_ghost = req.round.opponent_ghost
            || req.round.opponent_hp >= 900
            || self.opponent_hero.contains("Kel'Thuzad")
            || self.opponent_hero_card_id.contains("KelThuzad");
        self.friendly_tier = req.round.friendly_tier.clamp(1, 7);
        self.opponent_tier = req.round.opponent_tier.clamp(1, 7);
        self.friendly_hp = req.round.friendly_hp.max(1);
        self.opponent_hp = req.round.opponent_hp.max(1);
        self.played_friendly_snapshot = req.round.friendly_board.clone();
        self.played_friendly_compiled = None;
        self.observed_friendly_soc_ghosts.clear();
        self.observed_opponent_soc_ghosts.clear();
        self.friendly = self.wrap_board(req.round.friendly_board);
        self.opponent = self.wrap_board(req.round.opponent_board);
        self.friendly_modifiers = filter_display_modifiers(&req.friendly_modifiers, cards);
        self.opponent_modifiers = filter_display_modifiers(&req.opponent_modifiers, cards);
        self.base_ctx = None;
        self.initial_load = Some(SimInitialSnapshot {
            context_label: self.context_label.clone(),
            opponent_hero_card_id: self.opponent_hero_card_id.clone(),
            friendly_hero_card_id: self.friendly_hero_card_id.clone(),
            opponent_hero: self.opponent_hero.clone(),
            friendly_hero: self.friendly_hero.clone(),
            opponent_tier: self.opponent_tier,
            friendly_tier: self.friendly_tier,
            opponent_hp: self.opponent_hp,
            friendly_hp: self.friendly_hp,
            opponent_armor: self.opponent_armor,
            friendly_armor: self.friendly_armor,
            opponent_is_ghost: self.opponent_is_ghost,
            opponent_hero_power: self.opponent_hero_power.clone(),
            friendly_hero_power: self.friendly_hero_power.clone(),
            opponent_hp_history: self.opponent_hp_history.clone(),
            friendly_hp_history: self.friendly_hp_history.clone(),
            damage_cap: self.damage_cap,
            opponent: self.opponent.clone(),
            friendly: self.friendly.clone(),
            opponent_modifiers: self.opponent_modifiers.clone(),
            friendly_modifiers: self.friendly_modifiers.clone(),
            base_ctx: None,
            loaded_audit: self.loaded_audit.clone(),
            played_friendly_snapshot: self.played_friendly_snapshot.clone(),
            played_friendly_compiled: None,
            observed_friendly_soc_ghosts: Vec::new(),
            observed_opponent_soc_ghosts: Vec::new(),
        });
        self.selected = None;
        self.summary = match (
            req.round.predicted_win_pct,
            req.round.predicted_tie_pct,
            req.round.predicted_loss_pct,
        ) {
            (Some(w), Some(t), Some(l)) => Some(SimSummary {
                win_pct: w,
                tie_pct: t,
                loss_pct: l,
                lethal_pct: req.round.predicted_lethal_pct.unwrap_or(0.0),
                death_pct: req.round.predicted_death_pct.unwrap_or(0.0),
                first_attacker_win_pct: req.round.first_attacker_win_pct,
                second_attacker_win_pct: req.round.second_attacker_win_pct,
                partial_effects: req.round.partial_effects,
                partial_details: if req.round.omitted_summary.is_empty() {
                    Vec::new()
                } else {
                    vec![req.round.omitted_summary]
                },
                ..SimSummary::default()
            }),
            _ => None,
        };
        self.summary_gen = 0;
        self.optimize_result = None;
        self.error_message = None;
        self.rail_mode = RightRailMode::Minions(Side::Friendly);
        self.rail_search.clear();
        self.dock_show_replay = false;
        self.drag = None;
        self.order_anim = None;
        self.slot_deltas = None;
        self.clear_tech_state(false);
        self.pre_opt_friendly = None;
        self.is_order_optimal = false;
        self.replay_steps = None;
        self.replay_step_idx = 0;
        self.replay_is_best_win = false;
        self.live_sync = false;
        self.live_sync_paused_by_edit = false;
        self.last_live_sig = None;
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn hydrate_combat(
        &mut self,
        match_key: &str,
        round_num: u32,
        req: OpenSimRequest,
        cards: &[Card],
        sim_tx: &Sender<SimJob>,
        sim_gen: &AtomicU64,
        pending_action: Option<ReviewAction>,
    ) {
        if self.loaded_review_key() != Some((match_key, round_num)) {
            return;
        }
        if let Some(combat) = req.combat.as_ref() {
            let resolved = resolve_combat_scenario(combat, cards);
            if let Ok((base_scenario, start_mode)) = resolved {
                let (friendly_board, opponent_board, setup, active_snapshot) = if start_mode
                    == StartMode::PreCombat
                    && let Some(start) = combat.start.as_deref()
                {
                    (
                        &start.friendly,
                        &start.opposing,
                        &start.setup,
                        start.snapshot.as_deref(),
                    )
                } else {
                    (
                        &combat.friendly,
                        &combat.opposing,
                        &combat.setup,
                        combat.snapshot.as_deref(),
                    )
                };
                let has_snap = active_snapshot.is_some();
                let mut friendly_fighter = setup.friendly;
                let mut opponent_fighter = setup.opposing;
                if has_snap {
                    friendly_fighter.blood_gem.get_or_insert_default();
                    friendly_fighter.eternal_knight_deaths.get_or_insert(0);
                    opponent_fighter.blood_gem.get_or_insert_default();
                    opponent_fighter.eternal_knight_deaths.get_or_insert(0);
                }
                let (mods, f_armor, o_armor, f_hp_card, o_hp_card) =
                    if let Some(snap) = active_snapshot {
                        let f_ar = snap
                            .friendly
                            .hero
                            .as_ref()
                            .and_then(|h| h.tags.get("ARMOR"))
                            .and_then(|v| v.parse::<u16>().ok())
                            .unwrap_or(0);
                        let o_ar = snap
                            .opposing
                            .hero
                            .as_ref()
                            .and_then(|h| h.tags.get("ARMOR"))
                            .and_then(|v| v.parse::<u16>().ok())
                            .unwrap_or(0);
                        (
                            (
                                extract_round_modifiers(snap, CombatSide::Friendly, cards),
                                extract_round_modifiers(snap, CombatSide::Opposing, cards),
                            ),
                            f_ar,
                            o_ar,
                            snap.friendly
                                .hero_powers
                                .first()
                                .and_then(|e| e.card_id.clone()),
                            snap.opposing
                                .hero_powers
                                .first()
                                .and_then(|e| e.card_id.clone()),
                        )
                    } else {
                        (
                            (
                                filter_display_modifiers(&req.friendly_modifiers, cards),
                                filter_display_modifiers(&req.opponent_modifiers, cards),
                            ),
                            0,
                            0,
                            None,
                            None,
                        )
                    };
                let f_comp = base_scenario.friendly.minions.clone();
                let o_comp = base_scenario.opponent.minions.clone();
                let (obs_f_ghosts, obs_o_ghosts) = if start_mode == StartMode::PreCombat
                    && let Some(start) = combat.start.as_deref()
                {
                    (
                        extract_observed_soc_ghosts(
                            &start.friendly,
                            &combat.friendly,
                            &mods.0,
                            f_hp_card.as_deref(),
                        ),
                        extract_observed_soc_ghosts(
                            &start.opposing,
                            &combat.opposing,
                            &mods.1,
                            o_hp_card.as_deref(),
                        ),
                    )
                } else {
                    (Vec::new(), Vec::new())
                };
                let base_ctx = SimBaseContext {
                    friendly_comp_orig: f_comp.clone(),
                    opponent_comp_orig: o_comp.clone(),
                    scenario: base_scenario.clone(),
                    start_mode,
                    opponent_soc_already_resolved: false,
                    friendly_fighter,
                    opponent_fighter,
                    snapshot: active_snapshot.cloned(),
                    friendly_base_modifiers: mods.0.clone(),
                    opponent_base_modifiers: mods.1.clone(),
                };
                self.played_friendly_compiled = Some(f_comp.clone());
                self.played_friendly_snapshot = friendly_board.clone();

                if !self.has_edits {
                    self.damage_cap = match setup.damage_cap {
                        Some(DamageCap::Capped(c)) => c,
                        Some(DamageCap::Uncapped) => 0,
                        None => self.damage_cap,
                    };
                    self.friendly_tier = base_scenario.friendly.tavern_tier.clamp(1, 7);
                    self.opponent_tier = base_scenario.opponent.tavern_tier.clamp(1, 7);
                    self.friendly_armor = f_armor;
                    self.opponent_armor = o_armor;
                    let f_eff = base_scenario.friendly.hero_health.max(1);
                    let o_eff = base_scenario.opponent.hero_health.max(1);
                    self.friendly_hp = if f_armor > 0 && f_eff > f_armor {
                        f_eff - f_armor
                    } else {
                        f_eff
                    };
                    self.opponent_hp = if o_armor > 0 && o_eff > o_armor {
                        o_eff - o_armor
                    } else {
                        o_eff
                    };
                    self.friendly_hero_power = f_hp_card;
                    self.opponent_hero_power = o_hp_card;
                    self.friendly_modifiers = mods.0;
                    self.opponent_modifiers = mods.1;
                    self.observed_friendly_soc_ghosts = obs_f_ghosts;
                    self.observed_opponent_soc_ghosts = obs_o_ghosts;
                    self.opponent_is_ghost = self.opponent_is_ghost
                        || combat.observed_ghost == Some(true)
                        || self.opponent_hp >= 900;

                    if self.friendly.len() == friendly_board.len()
                        && self.friendly.len() == f_comp.len()
                    {
                        for ((sm, ui_m), comp_m) in self
                            .friendly
                            .iter_mut()
                            .zip(friendly_board.iter())
                            .zip(f_comp)
                        {
                            sm.minion = ui_m.clone();
                            sm.orig_ui = Some(ui_m.clone());
                            sm.orig_sim = Some(comp_m);
                        }
                        reindex_positions(&mut self.friendly);
                    } else {
                        self.friendly =
                            self.wrap_board_with_compiled(friendly_board.clone(), Some(f_comp));
                    }

                    if self.opponent.len() == opponent_board.len()
                        && self.opponent.len() == o_comp.len()
                    {
                        for ((sm, ui_m), comp_m) in self
                            .opponent
                            .iter_mut()
                            .zip(opponent_board.iter())
                            .zip(o_comp)
                        {
                            sm.minion = ui_m.clone();
                            sm.orig_ui = Some(ui_m.clone());
                            sm.orig_sim = Some(comp_m);
                        }
                        reindex_positions(&mut self.opponent);
                    } else {
                        self.opponent =
                            self.wrap_board_with_compiled(opponent_board.clone(), Some(o_comp));
                    }

                    self.base_ctx = Some(base_ctx.clone());
                    self.initial_load = Some(SimInitialSnapshot {
                        context_label: self.context_label.clone(),
                        opponent_hero_card_id: self.opponent_hero_card_id.clone(),
                        friendly_hero_card_id: self.friendly_hero_card_id.clone(),
                        opponent_hero: self.opponent_hero.clone(),
                        friendly_hero: self.friendly_hero.clone(),
                        opponent_tier: self.opponent_tier,
                        friendly_tier: self.friendly_tier,
                        opponent_hp: self.opponent_hp,
                        friendly_hp: self.friendly_hp,
                        opponent_armor: self.opponent_armor,
                        friendly_armor: self.friendly_armor,
                        opponent_is_ghost: self.opponent_is_ghost,
                        opponent_hero_power: self.opponent_hero_power.clone(),
                        friendly_hero_power: self.friendly_hero_power.clone(),
                        opponent_hp_history: self.opponent_hp_history.clone(),
                        friendly_hp_history: self.friendly_hp_history.clone(),
                        damage_cap: self.damage_cap,
                        opponent: self.opponent.clone(),
                        friendly: self.friendly.clone(),
                        opponent_modifiers: self.opponent_modifiers.clone(),
                        friendly_modifiers: self.friendly_modifiers.clone(),
                        base_ctx: Some(base_ctx),
                        loaded_audit: self.loaded_audit.clone(),
                        played_friendly_snapshot: self.played_friendly_snapshot.clone(),
                        played_friendly_compiled: self.played_friendly_compiled.clone(),
                        observed_friendly_soc_ghosts: self.observed_friendly_soc_ghosts.clone(),
                        observed_opponent_soc_ghosts: self.observed_opponent_soc_ghosts.clone(),
                    });
                } else {
                    self.base_ctx = Some(base_ctx);
                }
            }
        }

        self.review_hydrated = true;
        let _ = sim_gen.fetch_add(1, Ordering::AcqRel);
        self.clear_tech_state(false);
        match pending_action {
            Some(ReviewAction::BestOrder) => self.trigger_best_order(cards, sim_tx),
            Some(ReviewAction::TestTech) => self.trigger_tech_scan(cards, sim_tx, sim_gen),
            Some(ReviewAction::ReplayWorstLoss) => {
                if self.summary.as_ref().and_then(|s| s.worst_seed).is_none() {
                    self.pending_replay_on_summary = true;
                    self.schedule_progressive_sim(None, cards, sim_tx, sim_gen, true);
                } else {
                    self.trigger_replay_worst_loss(cards, sim_tx);
                }
            }
            Some(ReviewAction::Edit) | None => {}
        }
    }

    #[cfg(test)]
    pub(crate) fn wrap_board_test_only(&mut self, minions: Vec<Minion>) -> Vec<SimMinion> {
        self.wrap_board(minions)
    }

    #[cfg(test)]
    pub(crate) fn mark_order_optimal_test_only(&mut self, can_revert: bool) {
        self.is_order_optimal = true;
        self.pre_opt_friendly = can_revert.then(|| self.friendly.clone());
        self.optimize_result = can_revert.then(|| OptimizeOutcome {
            best_order: (0..self.friendly.len()).collect(),
            reordered_friendly: Vec::new(),
            baseline_win_pct: 48.0,
            delta_win_pct: 8.0,
            delta_avg_dmg_taken: -0.7,
            best_summary: SimSummary::default(),
            note: String::new(),
        });
    }

    #[cfg(test)]
    pub(crate) fn set_tech_no_gains_test_only(&mut self, generation: u64) {
        self.pre_tech_friendly = None;
        self.tech_suggestions = Some(Vec::new());
        self.tech_cache_key = Some((generation, self.pick_tech_target_idx()));
        self.pending_tech_gen = None;
        self.pending_tech_target = None;
    }

    #[cfg(test)]
    pub(crate) fn set_tech_applied_test_only(&mut self) {
        self.pre_tech_friendly = Some(self.friendly.clone());
        self.tech_popout_open = false;
    }

    #[cfg(test)]
    pub fn load_round(
        &mut self,
        req: OpenSimRequest,
        cards: &[Card],
        sim_tx: &Sender<SimJob>,
        sim_gen: &AtomicU64,
    ) {
        self.pending_replay_on_summary = false;
        let cap = match req.combat.as_ref().and_then(|c| c.setup.damage_cap) {
            Some(DamageCap::Capped(c)) => c,
            Some(DamageCap::Uncapped) => 0,
            None => {
                if req.round.round >= 11 {
                    15
                } else {
                    10
                }
            }
        };
        let ru = current_lang() == Language::Ru;
        let cap_label = if cap == 0 {
            t("Uncapped", "Без капа").to_owned()
        } else if ru {
            format!("Кап {cap}")
        } else {
            format!("Cap {cap}")
        };
        self.context_label = if ru {
            format!(
                "Раунд {} · {} против {} · {cap_label}",
                req.round.round, req.hero, req.round.opponent_hero
            )
        } else {
            format!(
                "Round {} · {} vs {} · {cap_label}",
                req.round.round, req.hero, req.round.opponent_hero
            )
        };
        self.friendly_hero_card_id = req.hero_card_id;
        self.opponent_hero_card_id = req.round.opponent_hero_id.clone();
        self.friendly_hero = req.hero;
        self.opponent_hero = req.round.opponent_hero;
        self.damage_cap = cap;
        self.loaded_audit = req.order_audit;
        self.showing_optimal = false;
        self.has_edits = false;
        self.opponent_armor = 0;
        self.friendly_armor = 0;
        self.opponent_hero_power = req.round.opponent_hero_power.clone();
        self.friendly_hero_power = req.round.friendly_hero_power.clone();
        self.opponent_hp_history = req.opponent_hp_history;
        self.friendly_hp_history = req.friendly_hp_history;
        self.active_tribes = req.active_tribes;
        self.opponent_is_ghost = req
            .combat
            .as_ref()
            .and_then(|c| c.observed_ghost)
            .unwrap_or(false);

        let mut loaded_base_ctx = None;
        let mut played_compiled = None;
        let mut resolved_friendly_board: Option<Vec<Minion>> = None;
        let mut resolved_opponent_board: Option<Vec<Minion>> = None;
        let mut resolved_mods: Option<(Vec<String>, Vec<String>)> = None;
        let mut obs_f_ghosts: Vec<SocGhostMinion> = Vec::new();
        let mut obs_o_ghosts: Vec<SocGhostMinion> = Vec::new();

        if let Some(combat) = req.combat.as_ref() {
            let resolved = resolve_combat_scenario(combat, cards);
            if let Ok((base_scenario, start_mode)) = resolved {
                let (friendly_board, opponent_board, setup, active_snapshot) = if start_mode
                    == StartMode::PreCombat
                    && let Some(start) = combat.start.as_deref()
                {
                    (
                        &start.friendly,
                        &start.opposing,
                        &start.setup,
                        start.snapshot.as_deref(),
                    )
                } else {
                    (
                        &combat.friendly,
                        &combat.opposing,
                        &combat.setup,
                        combat.snapshot.as_deref(),
                    )
                };
                let has_snap = active_snapshot.is_some();
                let mut friendly_fighter = setup.friendly;
                let mut opponent_fighter = setup.opposing;
                if has_snap {
                    friendly_fighter.blood_gem.get_or_insert_default();
                    friendly_fighter.eternal_knight_deaths.get_or_insert(0);
                    opponent_fighter.blood_gem.get_or_insert_default();
                    opponent_fighter.eternal_knight_deaths.get_or_insert(0);
                }
                let (mods, f_armor, o_armor, f_hp_card, o_hp_card) =
                    if let Some(snap) = active_snapshot {
                        let f_ar = snap
                            .friendly
                            .hero
                            .as_ref()
                            .and_then(|h| h.tags.get("ARMOR"))
                            .and_then(|v| v.parse::<u16>().ok())
                            .unwrap_or(0);
                        let o_ar = snap
                            .opposing
                            .hero
                            .as_ref()
                            .and_then(|h| h.tags.get("ARMOR"))
                            .and_then(|v| v.parse::<u16>().ok())
                            .unwrap_or(0);
                        (
                            (
                                extract_round_modifiers(snap, CombatSide::Friendly, cards),
                                extract_round_modifiers(snap, CombatSide::Opposing, cards),
                            ),
                            f_ar,
                            o_ar,
                            snap.friendly
                                .hero_powers
                                .first()
                                .and_then(|e| e.card_id.clone()),
                            snap.opposing
                                .hero_powers
                                .first()
                                .and_then(|e| e.card_id.clone()),
                        )
                    } else {
                        (
                            (
                                filter_display_modifiers(&req.friendly_modifiers, cards),
                                filter_display_modifiers(&req.opponent_modifiers, cards),
                            ),
                            0,
                            0,
                            None,
                            None,
                        )
                    };
                self.friendly_tier = base_scenario.friendly.tavern_tier.clamp(1, 7);
                self.opponent_tier = base_scenario.opponent.tavern_tier.clamp(1, 7);
                self.friendly_armor = f_armor;
                self.opponent_armor = o_armor;
                let f_eff = base_scenario.friendly.hero_health.max(1);
                let o_eff = base_scenario.opponent.hero_health.max(1);
                self.friendly_hp = if f_armor > 0 && f_eff > f_armor {
                    f_eff - f_armor
                } else {
                    f_eff
                };
                self.opponent_hp = if o_armor > 0 && o_eff > o_armor {
                    o_eff - o_armor
                } else {
                    o_eff
                };
                self.friendly_hero_power =
                    f_hp_card.or_else(|| req.round.friendly_hero_power.clone());
                self.opponent_hero_power =
                    o_hp_card.or_else(|| req.round.opponent_hero_power.clone());
                let fb: Vec<Minion> = friendly_board.clone();
                let ob: Vec<Minion> = opponent_board.clone();
                if start_mode == StartMode::PreCombat
                    && let Some(start) = combat.start.as_deref()
                {
                    obs_f_ghosts = extract_observed_soc_ghosts(
                        &start.friendly,
                        &combat.friendly,
                        &mods.0,
                        self.friendly_hero_power.as_deref(),
                    );
                    obs_o_ghosts = extract_observed_soc_ghosts(
                        &start.opposing,
                        &combat.opposing,
                        &mods.1,
                        self.opponent_hero_power.as_deref(),
                    );
                }
                self.played_friendly_snapshot = fb.clone();
                played_compiled = Some(base_scenario.friendly.minions.clone());
                resolved_friendly_board = Some(fb);
                resolved_opponent_board = Some(ob);
                resolved_mods = Some(mods.clone());
                loaded_base_ctx = Some(SimBaseContext {
                    friendly_comp_orig: base_scenario.friendly.minions.clone(),
                    opponent_comp_orig: base_scenario.opponent.minions.clone(),
                    scenario: base_scenario,
                    start_mode,
                    opponent_soc_already_resolved: false,
                    friendly_fighter,
                    opponent_fighter,
                    snapshot: active_snapshot.cloned(),
                    friendly_base_modifiers: mods.0,
                    opponent_base_modifiers: mods.1,
                });
            }
        }

        if let Some(mut ctx) = loaded_base_ctx {
            let f_comp = std::mem::take(&mut ctx.friendly_comp_orig);
            let o_comp = std::mem::take(&mut ctx.opponent_comp_orig);
            let fb = resolved_friendly_board.unwrap_or_default();
            let ob = resolved_opponent_board.unwrap_or_default();
            let (fm, om) = resolved_mods.unwrap_or_default();
            self.friendly = self.wrap_board_with_compiled(fb, Some(f_comp));
            self.opponent = self.wrap_board_with_compiled(ob, Some(o_comp));
            self.friendly_modifiers = fm;
            self.opponent_modifiers = om;
            self.played_friendly_compiled = played_compiled;
            self.base_ctx = Some(ctx);
        } else {
            self.friendly_tier = req.round.friendly_tier.clamp(1, 7);
            self.opponent_tier = req.round.opponent_tier.clamp(1, 7);
            self.friendly_hp = req.round.friendly_hp.max(1);
            self.opponent_hp = req.round.opponent_hp.max(1);
            self.played_friendly_snapshot = req.round.friendly_board.clone();
            self.played_friendly_compiled = None;
            self.friendly = self.wrap_board(req.round.friendly_board);
            self.opponent = self.wrap_board(req.round.opponent_board);
            self.friendly_modifiers = filter_display_modifiers(&req.friendly_modifiers, cards);
            self.opponent_modifiers = filter_display_modifiers(&req.opponent_modifiers, cards);
            self.base_ctx = None;
        }
        self.observed_friendly_soc_ghosts = obs_f_ghosts;
        self.observed_opponent_soc_ghosts = obs_o_ghosts;
        self.opponent_is_ghost = self.opponent_is_ghost
            || self.opponent_hp >= 900
            || self.opponent_hero.contains("Kel'Thuzad")
            || self.opponent_hero_card_id.contains("KelThuzad");
        self.initial_load = Some(SimInitialSnapshot {
            context_label: self.context_label.clone(),
            opponent_hero_card_id: self.opponent_hero_card_id.clone(),
            friendly_hero_card_id: self.friendly_hero_card_id.clone(),
            opponent_hero: self.opponent_hero.clone(),
            friendly_hero: self.friendly_hero.clone(),
            opponent_tier: self.opponent_tier,
            friendly_tier: self.friendly_tier,
            opponent_hp: self.opponent_hp,
            friendly_hp: self.friendly_hp,
            opponent_armor: self.opponent_armor,
            friendly_armor: self.friendly_armor,
            opponent_is_ghost: self.opponent_is_ghost,
            opponent_hero_power: self.opponent_hero_power.clone(),
            friendly_hero_power: self.friendly_hero_power.clone(),
            opponent_hp_history: self.opponent_hp_history.clone(),
            friendly_hp_history: self.friendly_hp_history.clone(),
            damage_cap: self.damage_cap,
            opponent: self.opponent.clone(),
            friendly: self.friendly.clone(),
            opponent_modifiers: self.opponent_modifiers.clone(),
            friendly_modifiers: self.friendly_modifiers.clone(),
            base_ctx: self.base_ctx.clone(),
            loaded_audit: self.loaded_audit.clone(),
            played_friendly_snapshot: self.played_friendly_snapshot.clone(),
            played_friendly_compiled: self.played_friendly_compiled.clone(),
            observed_friendly_soc_ghosts: self.observed_friendly_soc_ghosts.clone(),
            observed_opponent_soc_ghosts: self.observed_opponent_soc_ghosts.clone(),
        });
        self.selected = None;
        if req.show_optimal
            && let Some(best) = self
                .loaded_audit
                .as_ref()
                .map(|a| a.best_order.iter().map(|&i| i as usize).collect::<Vec<_>>())
            && best.len() == self.friendly.len()
        {
            apply_permutation(&mut self.friendly, &best);
            self.showing_optimal = true;
        }
        self.summary = None;
        self.summary_gen = 0;
        self.optimize_result = None;
        self.error_message = None;
        self.rail_mode = RightRailMode::Minions(Side::Friendly);
        self.rail_search.clear();
        self.dock_show_replay = false;
        self.drag = None;
        self.order_anim = None;
        self.pending_opt_req = None;
        self.pending_refine_at = None;
        self.pending_sim_gen = None;
        self.slot_deltas = None;
        self.pending_slot_sweep_gen = None;
        self.clear_tech_state(false);
        self.review_hydrated = true;
        self.pre_opt_friendly = None;
        self.is_order_optimal = false;
        self.replay_steps = None;
        self.replay_step_idx = 0;
        self.pending_replay_req = None;
        self.replay_is_best_win = false;
        self.live_sync = false;
        self.live_sync_paused_by_edit = false;
        self.last_live_sig = None;

        self.schedule_progressive_sim(None, cards, sim_tx, sim_gen, true);
    }

    pub fn apply_live_payload(
        &mut self,
        payload: &LiveSimPayload,
        ctx: Option<&egui::Context>,
        cards: &[Card],
        sim_tx: &Sender<SimJob>,
        sim_gen: &AtomicU64,
    ) {
        let prev_selected_entity_id = match self.selected {
            Some((Side::Friendly, tok_id)) => self
                .friendly
                .iter()
                .find(|m| m.id == tok_id)
                .map(|m| m.minion.entity_id),
            _ => None,
        };

        let cap = payload.damage_cap;
        let ru = current_lang() == Language::Ru;
        let cap_label = if cap == 0 {
            t("Uncapped", "Без капа").to_owned()
        } else if ru {
            format!("Кап {cap}")
        } else {
            format!("Cap {cap}")
        };
        self.context_label = match payload.opponent_round {
            Some(opp_r) if opp_r == payload.round => {
                if ru {
                    format!(
                        "LIVE · Р{} против {} · {cap_label}",
                        payload.round, payload.opponent_hero
                    )
                } else {
                    format!(
                        "LIVE · R{} vs {} · {cap_label}",
                        payload.round, payload.opponent_hero
                    )
                }
            }
            Some(opp_r) => {
                if ru {
                    format!(
                        "LIVE · Р{} против {} (Р{opp_r}) · {cap_label}",
                        payload.round, payload.opponent_hero
                    )
                } else {
                    format!(
                        "LIVE · R{} vs {} (R{opp_r}) · {cap_label}",
                        payload.round, payload.opponent_hero
                    )
                }
            }
            None => {
                if ru {
                    format!("LIVE · Р{} · Ожидание первого соперника", payload.round)
                } else {
                    format!("LIVE · R{} · Waiting for first opponent", payload.round)
                }
            }
        };
        let same_match = self.last_live_match_number == Some(payload.match_number);
        if !same_match {
            self.friendly_hp_history.clear();
            self.opponent_hp_history.clear();
        }
        self.active_tribes = payload.active_tribes.clone();
        let opp_changed =
            !same_match || self.opponent_hero_card_id != payload.opponent_hero_card_id;
        if opp_changed {
            self.opponent_hp_history.clear();
        }
        if let Some(ref f_hp) = payload.friendly_hero_power
            && self
                .friendly_hp_history
                .last()
                .is_none_or(|c| c.card_id != *f_hp)
        {
            self.friendly_hp_history.push(HeroPowerChange {
                round: payload.round.max(1),
                card_id: f_hp.clone(),
            });
        }
        if let Some(ref o_hp) = payload.opponent_hero_power
            && self
                .opponent_hp_history
                .last()
                .is_none_or(|c| c.card_id != *o_hp)
        {
            self.opponent_hp_history.push(HeroPowerChange {
                round: payload.opponent_round.unwrap_or(payload.round).max(1),
                card_id: o_hp.clone(),
            });
        }
        self.friendly_hero_card_id = payload.friendly_hero_card_id.clone();
        self.opponent_hero_card_id = payload.opponent_hero_card_id.clone();
        self.friendly_hero = payload.friendly_hero.clone();
        self.opponent_hero = payload.opponent_hero.clone();
        self.friendly_tier = payload.friendly_tier.clamp(1, 7);
        self.opponent_tier = payload.opponent_tier.clamp(1, 7);
        self.friendly_hp = payload.friendly_hp.max(1);
        self.opponent_hp = payload.opponent_hp.max(1);
        self.friendly_armor = payload.friendly_armor;
        self.opponent_armor = payload.opponent_armor;
        self.opponent_is_ghost = payload.opponent_is_ghost;
        self.friendly_hero_power = payload.friendly_hero_power.clone();
        self.opponent_hero_power = payload.opponent_hero_power.clone();
        self.damage_cap = cap;
        self.loaded_audit = None;
        self.showing_optimal = false;
        self.played_friendly_snapshot = payload.friendly_board.clone();

        let mut resolved_base_ctx = None;
        let mut compiled_friendly = None;
        if let Some(combat) = payload.synthetic_combat.as_ref() {
            let resolved = observed::scenario_from_combat(combat, cards, StartMode::PreCombat)
                .map(|s| (s, StartMode::PreCombat))
                .or_else(|_| {
                    observed::scenario_from_combat(combat, cards, StartMode::FirstAttackSnapshot)
                        .map(|s| (s, StartMode::FirstAttackSnapshot))
                });
            if let Ok((mut base_scenario, start_mode)) = resolved {
                let opponent_soc_already_resolved =
                    payload.opponent_is_first_attack_snapshot && start_mode == StartMode::PreCombat;
                if opponent_soc_already_resolved {
                    strip_already_resolved_start_of_combat(&mut base_scenario.opponent);
                }
                let (setup, active_snapshot) = if start_mode == StartMode::PreCombat
                    && let Some(start) = combat.start.as_deref()
                {
                    (&start.setup, start.snapshot.as_deref())
                } else {
                    (&combat.setup, combat.snapshot.as_deref())
                };
                let mut friendly_fighter = setup.friendly;
                let mut opponent_fighter = setup.opposing;
                if active_snapshot.is_some() {
                    friendly_fighter.blood_gem.get_or_insert_default();
                    friendly_fighter.eternal_knight_deaths.get_or_insert(0);
                    opponent_fighter.blood_gem.get_or_insert_default();
                    opponent_fighter.eternal_knight_deaths.get_or_insert(0);
                }
                compiled_friendly = Some(base_scenario.friendly.minions.clone());
                let f_comp = base_scenario.friendly.minions.clone();
                let o_comp = base_scenario.opponent.minions.clone();
                resolved_base_ctx = Some((
                    SimBaseContext {
                        friendly_comp_orig: f_comp.clone(),
                        opponent_comp_orig: o_comp.clone(),
                        scenario: base_scenario,
                        start_mode,
                        opponent_soc_already_resolved,
                        friendly_fighter,
                        opponent_fighter,
                        snapshot: active_snapshot.cloned(),
                        friendly_base_modifiers: payload.friendly_modifiers.clone(),
                        opponent_base_modifiers: payload.opponent_modifiers.clone(),
                    },
                    f_comp,
                    o_comp,
                ));
            }
        }

        let (obs_f_live, obs_o_live) = if let Some(combat) = payload.synthetic_combat.as_ref()
            && resolved_base_ctx
                .as_ref()
                .is_some_and(|(ctx, _, _)| ctx.start_mode == StartMode::PreCombat)
            && let Some(start) = combat.start.as_deref()
        {
            (
                extract_observed_soc_ghosts(
                    &start.friendly,
                    &combat.friendly,
                    &payload.friendly_modifiers,
                    payload.friendly_hero_power.as_deref(),
                ),
                extract_observed_soc_ghosts(
                    &start.opposing,
                    &combat.opposing,
                    &payload.opponent_modifiers,
                    payload.opponent_hero_power.as_deref(),
                ),
            )
        } else {
            (Vec::new(), Vec::new())
        };
        if let Some((base_ctx, f_comp, o_comp)) = resolved_base_ctx {
            self.friendly =
                self.wrap_board_with_compiled(payload.friendly_board.clone(), Some(f_comp));
            self.opponent =
                self.wrap_board_with_compiled(payload.opponent_board.clone(), Some(o_comp));
            self.played_friendly_compiled = compiled_friendly;
            self.base_ctx = Some(base_ctx);
        } else {
            self.friendly = self.wrap_board(payload.friendly_board.clone());
            self.opponent = self.wrap_board(payload.opponent_board.clone());
            self.played_friendly_compiled = None;
            self.base_ctx = None;
        }
        self.observed_friendly_soc_ghosts = obs_f_live;
        self.observed_opponent_soc_ghosts = obs_o_live;
        self.friendly_modifiers = payload.friendly_modifiers.clone();
        self.opponent_modifiers = payload.opponent_modifiers.clone();

        self.selected = prev_selected_entity_id.and_then(|eid| {
            self.friendly
                .iter()
                .find(|m| m.minion.entity_id == eid)
                .map(|m| (Side::Friendly, m.id))
        });

        self.initial_load = Some(SimInitialSnapshot {
            context_label: self.context_label.clone(),
            opponent_hero_card_id: self.opponent_hero_card_id.clone(),
            friendly_hero_card_id: self.friendly_hero_card_id.clone(),
            opponent_hero: self.opponent_hero.clone(),
            friendly_hero: self.friendly_hero.clone(),
            opponent_tier: self.opponent_tier,
            friendly_tier: self.friendly_tier,
            opponent_hp: self.opponent_hp,
            friendly_hp: self.friendly_hp,
            opponent_armor: self.opponent_armor,
            friendly_armor: self.friendly_armor,
            opponent_is_ghost: self.opponent_is_ghost,
            opponent_hero_power: self.opponent_hero_power.clone(),
            friendly_hero_power: self.friendly_hero_power.clone(),
            opponent_hp_history: self.opponent_hp_history.clone(),
            friendly_hp_history: self.friendly_hp_history.clone(),
            damage_cap: self.damage_cap,
            opponent: self.opponent.clone(),
            friendly: self.friendly.clone(),
            opponent_modifiers: self.opponent_modifiers.clone(),
            friendly_modifiers: self.friendly_modifiers.clone(),
            base_ctx: self.base_ctx.clone(),
            loaded_audit: None,
            played_friendly_snapshot: self.played_friendly_snapshot.clone(),
            played_friendly_compiled: self.played_friendly_compiled.clone(),
            observed_friendly_soc_ghosts: self.observed_friendly_soc_ghosts.clone(),
            observed_opponent_soc_ghosts: self.observed_opponent_soc_ghosts.clone(),
        });

        if self.last_live_match_number == Some(payload.match_number)
            && let Some(prev) = self.summary.as_ref()
        {
            self.prev_summary_win_pct = Some(prev.win_pct);
        } else {
            self.prev_summary_win_pct = None;
            self.last_win_delta = None;
        }
        self.live_changes_while_paused = 0;
        self.last_seen_live_sig_while_paused = None;
        self.summary_gen = 0;
        self.optimize_result = None;
        self.error_message = None;
        self.dock_show_replay = false;
        self.drag = None;
        self.order_anim = None;
        self.pending_opt_req = None;
        self.pending_refine_at = None;
        self.pending_sim_gen = None;
        self.slot_deltas = None;
        self.pending_slot_sweep_gen = None;
        self.clear_tech_state(false);
        self.review_hydrated = true;
        self.pre_opt_friendly = None;
        self.is_order_optimal = false;
        self.replay_steps = None;
        self.replay_step_idx = 0;
        self.pending_replay_req = None;
        self.replay_is_best_win = false;
        self.last_live_sig = Some(payload.signature);
        self.last_live_match_number = Some(payload.match_number);
        self.last_live_phase = Some(payload.phase);
        self.has_edits = false;

        self.schedule_progressive_sim(ctx, cards, sim_tx, sim_gen, true);
    }

    pub(crate) fn sync_live_payload(
        &mut self,
        payload: &LiveSimPayload,
        ctx: Option<&egui::Context>,
        cards: &[Card],
        sim_tx: &Sender<SimJob>,
        sim_gen: &AtomicU64,
    ) {
        self.live_match_available = true;
        self.loaded_review_key = None;

        let match_changed = self
            .last_live_match_number
            .is_some_and(|m| m != payload.match_number);
        let entered_combat = self.last_live_phase != Some(bg_state_engine::Phase::Combat)
            && payload.phase == bg_state_engine::Phase::Combat;

        if match_changed || entered_combat {
            self.live_sync = true;
            self.live_sync_paused_by_edit = false;
            self.has_edits = false;
            self.live_changes_while_paused = 0;
            self.last_seen_live_sig_while_paused = None;
            self.pending_live_apply = None;
        } else if !self.live_sync && !self.live_sync_paused_by_edit {
            self.live_sync = true;
        }
        self.last_live_phase = Some(payload.phase);

        if self.live_sync_paused_by_edit {
            if self.last_live_sig != Some(payload.signature)
                && self.last_seen_live_sig_while_paused != Some(payload.signature)
            {
                self.live_changes_while_paused = self.live_changes_while_paused.saturating_add(1);
                self.last_seen_live_sig_while_paused = Some(payload.signature);
            }
            return;
        }

        if self.live_sync
            && self.drag.is_none()
            && self.order_anim.is_none()
            && self.pending_opt_req.is_none()
            && self.last_live_sig != Some(payload.signature)
        {
            let should_debounce = payload.phase == bg_state_engine::Phase::Recruit
                && self.last_live_sig.is_some()
                && ctx.is_some();
            if should_debounce {
                let apply_now = match self.pending_live_apply {
                    Some((at, pending_sig)) if pending_sig == payload.signature => {
                        Instant::now() >= at
                    }
                    _ => {
                        let deadline = Instant::now() + Duration::from_millis(150);
                        self.pending_live_apply = Some((deadline, payload.signature));
                        if let Some(c) = ctx {
                            c.request_repaint_after(Duration::from_millis(155));
                        }
                        false
                    }
                };
                if apply_now {
                    self.pending_live_apply = None;
                    self.apply_live_payload(payload, ctx, cards, sim_tx, sim_gen);
                }
            } else {
                self.pending_live_apply = None;
                self.apply_live_payload(payload, ctx, cards, sim_tx, sim_gen);
            }
        }
    }

    pub(crate) fn resume_live_sync(
        &mut self,
        payload: &LiveSimPayload,
        ctx: Option<&egui::Context>,
        cards: &[Card],
        sim_tx: &Sender<SimJob>,
        sim_gen: &AtomicU64,
    ) {
        self.live_sync = true;
        self.live_sync_paused_by_edit = false;
        self.has_edits = false;
        self.live_changes_while_paused = 0;
        self.last_seen_live_sig_while_paused = None;
        self.pending_live_apply = None;
        self.last_live_sig = None;
        self.apply_live_payload(payload, ctx, cards, sim_tx, sim_gen);
    }

    fn reset_to_initial(&mut self, cards: &[Card], sim_tx: &Sender<SimJob>, sim_gen: &AtomicU64) {
        let Some(init) = self.initial_load.clone() else {
            return;
        };
        self.context_label = init.context_label;
        self.opponent_hero_card_id = init.opponent_hero_card_id;
        self.friendly_hero_card_id = init.friendly_hero_card_id;
        self.opponent_hero = init.opponent_hero;
        self.friendly_hero = init.friendly_hero;
        self.opponent_tier = init.opponent_tier;
        self.friendly_tier = init.friendly_tier;
        self.opponent_hp = init.opponent_hp;
        self.friendly_hp = init.friendly_hp;
        self.opponent_armor = init.opponent_armor;
        self.friendly_armor = init.friendly_armor;
        self.opponent_is_ghost = init.opponent_is_ghost;
        self.opponent_hero_power = init.opponent_hero_power;
        self.friendly_hero_power = init.friendly_hero_power;
        self.opponent_hp_history = init.opponent_hp_history;
        self.friendly_hp_history = init.friendly_hp_history;
        self.damage_cap = init.damage_cap;
        self.opponent = init.opponent;
        self.friendly = init.friendly;
        self.opponent_modifiers = init.opponent_modifiers;
        self.friendly_modifiers = init.friendly_modifiers;
        self.base_ctx = init.base_ctx;
        self.loaded_audit = init.loaded_audit;
        self.played_friendly_snapshot = init.played_friendly_snapshot;
        self.played_friendly_compiled = init.played_friendly_compiled;
        self.observed_friendly_soc_ghosts = init.observed_friendly_soc_ghosts;
        self.observed_opponent_soc_ghosts = init.observed_opponent_soc_ghosts;
        self.showing_optimal = false;
        self.has_edits = false;
        self.selected = None;
        self.optimize_result = None;
        self.pending_opt_req = None;
        self.clear_tech_state(false);
        self.pre_opt_friendly = None;
        self.is_order_optimal = false;
        self.error_message = None;
        self.rail_mode = RightRailMode::Minions(Side::Friendly);
        self.rail_search.clear();
        self.dock_show_replay = false;
        self.drag = None;
        self.order_anim = None;
        self.slot_deltas = None;
        self.pending_slot_sweep_gen = None;
        self.schedule_progressive_sim(None, cards, sim_tx, sim_gen, true);
    }

    pub fn handle_sim_output(&mut self, output: SimOutput, sim_gen: &AtomicU64) {
        match output {
            SimOutput::ManualResult {
                generation,
                request_id,
                mut summary,
                elapsed_ms,
            } => {
                if generation == sim_gen.load(Ordering::Acquire) {
                    if self.pending_sim_req == Some(request_id) || !summary.is_preview {
                        self.pending_sim_req = None;
                    }
                    if summary.elapsed_ms <= 0.0 {
                        summary.elapsed_ms = elapsed_ms;
                    }
                    let keep_full = self.summary_gen == generation
                        && self.summary.as_ref().is_some_and(|s| !s.is_preview)
                        && summary.is_preview;
                    if !keep_full {
                        if let Some(prev) = self.prev_summary_win_pct {
                            let d = summary.win_pct - prev;
                            self.last_win_delta = (d.abs() >= 1.0).then_some(d);
                        } else {
                            self.last_win_delta = None;
                        }
                        self.summary_gen = generation;
                        self.summary = Some(summary);
                    }
                    self.error_message = None;
                }
            }
            SimOutput::OptimizeResult {
                request_id,
                outcome,
            } => {
                if self.pending_opt_req == Some(request_id) {
                    self.pending_opt_req = None;
                    self.error_message = None;
                    self.is_order_optimal = true;
                    let current_ids: Vec<u64> = self.friendly.iter().map(|m| m.id).collect();
                    let moves = plan_order_moves(&current_ids, &outcome.best_order);
                    if let Some((&first, rest)) = moves.split_first() {
                        self.pre_opt_friendly = Some(self.friendly.clone());
                        self.showing_optimal = false;
                        self.drag = None;
                        self.slot_deltas = None;
                        self.pending_slot_sweep_gen = None;
                        self.clear_tech_state(true);
                        self.order_anim = Some(OrderAnimState {
                            current: first,
                            remaining: rest.iter().copied().collect(),
                            started_at: Instant::now(),
                        });
                    } else {
                        self.pre_opt_friendly = None;
                        self.showing_optimal = false;
                        if outcome.best_summary.completed > 0 {
                            self.summary = Some(outcome.best_summary.clone());
                        }
                    }
                    self.optimize_result = Some(outcome);
                }
            }
            SimOutput::SlotDeltas {
                generation,
                src_idx,
                deltas,
            } => {
                if self.pending_slot_sweep_gen == Some(generation)
                    && self
                        .drag
                        .as_ref()
                        .is_some_and(|d| d.side == Side::Friendly && d.src_idx == src_idx)
                {
                    self.pending_slot_sweep_gen = None;
                    self.slot_deltas = Some((generation, src_idx, deltas));
                }
            }
            SimOutput::TechScanResult {
                generation,
                target_idx,
                suggestions,
            } => {
                if self.pending_tech_gen == Some(generation)
                    && self.pending_tech_target == Some(target_idx)
                    && generation == sim_gen.load(Ordering::Acquire)
                {
                    self.pending_tech_gen = None;
                    self.pending_tech_target = None;
                    self.tech_suggestions = Some(suggestions);
                    self.tech_cache_key = Some((generation, target_idx));
                    self.applied_tech_idx = None;
                    self.error_message = None;
                }
            }
            SimOutput::TechScanCancelled { generation } => {
                if self.pending_tech_gen == Some(generation) {
                    self.pending_tech_gen = None;
                    self.pending_tech_target = None;
                }
            }
            SimOutput::ReplayStepsResult {
                request_id,
                is_best_win,
                steps,
            } => {
                if self.pending_replay_req == Some(request_id) {
                    self.pending_replay_req = None;
                    self.replay_is_best_win = is_best_win;
                    self.replay_step_idx = 0;
                    self.replay_steps = Some(steps);
                    self.error_message = None;
                }
            }
            SimOutput::KeySwingsResult {
                generation,
                request_id,
                report,
            } => {
                if self.pending_key_swings_req == Some((generation, request_id))
                    && generation == sim_gen.load(Ordering::Acquire)
                {
                    self.pending_key_swings_req = None;
                    self.key_swings_cache_gen = Some(generation);
                    self.key_swings_report = Some(report);
                    self.error_message = None;
                }
            }
            SimOutput::Error {
                request_id,
                message,
            } => {
                if self.pending_sim_req == Some(request_id) {
                    self.pending_sim_req = None;
                    self.error_message = Some(message);
                } else if self.pending_opt_req == Some(request_id) {
                    self.pending_opt_req = None;
                    self.error_message = Some(message);
                } else if self.pending_replay_req == Some(request_id) {
                    self.pending_replay_req = None;
                    self.error_message = Some(message);
                } else if self
                    .pending_key_swings_req
                    .is_some_and(|(_, id)| id == request_id)
                {
                    self.pending_key_swings_req = None;
                    self.error_message = Some(message);
                }
            }
            SimOutput::RoundOddsBackfilled { .. }
            | SimOutput::RoundOddsFailed { .. }
            | SimOutput::BackfillProgress { .. }
            | SimOutput::BackfillFinished { .. }
            | SimOutput::RoundAuditCompleted { .. } => {}
        }
    }

    pub(crate) fn set_season_15_preview_pool(&mut self, pool: Arc<Vec<PoolCard>>) {
        self.sandbox_preview_pool = pool;
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn show_sandbox(
        &mut self,
        ui: &mut egui::Ui,
        drawer_open: &mut bool,
        assets: &mut SharedAssets,
        pool: &[PoolCard],
        sim_tx: &Sender<SimJob>,
        sim_gen: &AtomicU64,
        pal: Palette,
    ) -> bool {
        let mut back_clicked = false;
        let mut do_swap = false;
        let mut rules_changed = false;
        let mut do_clear = false;
        let full = ui.available_rect_before_wrap();
        let pad_x = f32::from(super::theme::PAGE_PAD_X);
        let pad_y = f32::from(super::theme::PAGE_PAD_Y);
        let inner = Rect::from_min_max(
            Pos2::new(full.left() + pad_x, full.top() + pad_y),
            Pos2::new(
                (full.right() - pad_x).max(full.left() + 620.0),
                (full.bottom() - pad_y).max(full.top() + 360.0),
            ),
        );
        ui.scope_builder(UiBuilder::new().max_rect(inner), |ui| {
            let avail_w = inner.width();
            let (bar_rect, _) = ui.allocate_exact_size(Vec2::new(avail_w, 28.0), Sense::hover());
            let back_r = Rect::from_min_size(bar_rect.min, Vec2::new(104.0, 28.0));
            let back_resp = ui.interact(
                back_r,
                ui.make_persistent_id("cinder_sandbox_back"),
                Sense::click(),
            );
            let back_col = if back_resp.hovered() {
                pal.accent_coral
            } else {
                pal.text_primary
            };
            ui.painter().text(
                Pos2::new(back_r.left(), back_r.center().y),
                Align2::LEFT_CENTER,
                t("← Matches", "← Матчи"),
                sans_bold(TYPE_BODY),
                back_col,
            );
            if back_resp
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
            {
                back_clicked = true;
            }
            ui.painter().text(
                Pos2::new(back_r.right() + 8.0, bar_rect.center().y),
                Align2::LEFT_CENTER,
                t("Combat Sandbox", "Песочница боя"),
                sans_bold(TYPE_BODY),
                pal.text_secondary,
            );

            let right_box = Rect::from_min_max(
                Pos2::new(
                    (back_r.right() + 140.0).min(bar_rect.right()),
                    bar_rect.top(),
                ),
                bar_rect.max,
            );
            ui.scope_builder(UiBuilder::new().max_rect(right_box), |ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let lib_lbl = if *drawer_open {
                        t("Library ▾", "Библиотека ▾")
                    } else {
                        t("Library ▸", "Библиотека ▸")
                    };
                    if hairline_action(ui, t("Season 15", "Сезон 15"), self.sandbox_season_15, true)
                        .clicked()
                    {
                        self.sandbox_season_15 = !self.sandbox_season_15;
                        rules_changed = true;
                    }
                    if self.sandbox_season_15 {
                        ui.menu_button(t("Deities", "Божества"), |ui| {
                            for (idx, label) in [t("You", "Вы"), t("Opponent", "Противник")]
                                .into_iter()
                                .enumerate()
                            {
                                rules_changed |= edit_sandbox_deity(
                                    ui,
                                    idx,
                                    label,
                                    &mut self.sandbox_deities[idx],
                                );
                            }
                        });
                    }
                    if hairline_action(ui, lib_lbl, *drawer_open, true).clicked() {
                        *drawer_open = !*drawer_open;
                    }
                    if hairline_action(ui, t("Clear board", "Очистить стол"), false, true).clicked()
                    {
                        do_clear = true;
                    }
                    if (!self.friendly.is_empty() || !self.opponent.is_empty())
                        && hairline_action(ui, t("Swap sides", "Поменять стороны"), false, true)
                            .clicked()
                    {
                        do_swap = true;
                    }
                });
            });
            super::theme::h_hairline(ui, pal.hairline);

            if do_clear {
                self.clear_sandbox(sim_gen);
            } else if do_swap {
                self.swap_sides();
                self.sandbox_deities.swap(0, 1);
                self.mark_manual_edit(Some(ui.ctx()), assets.cards(), sim_tx, sim_gen, true);
            }

            if rules_changed && !do_clear && !do_swap {
                self.mark_manual_edit(Some(ui.ctx()), assets.cards(), sim_tx, sim_gen, true);
            }
            let scene_h = (inner.bottom() - ui.cursor().top()).max(220.0);
            let (scene_rect, _) =
                ui.allocate_exact_size(Vec2::new(avail_w, scene_h), Sense::hover());
            let mut editing = true;
            let preview_pool = (self.sandbox_season_15 && !self.sandbox_preview_pool.is_empty())
                .then(|| Arc::clone(&self.sandbox_preview_pool));
            let pool = preview_pool.as_deref().map_or(pool, Vec::as_slice);
            self.show_embedded_scene(
                ui,
                scene_rect,
                &mut editing,
                drawer_open,
                1.0,
                true,
                assets,
                pool,
                sim_tx,
                sim_gen,
                pal,
            );
        });
        back_clicked
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn show_embedded_scene(
        &mut self,
        ui: &mut egui::Ui,
        rect: Rect,
        editing: &mut bool,
        drawer_open: &mut bool,
        opponent_row_opacity: f32,
        show_odds_hud: bool,
        assets: &mut SharedAssets,
        pool: &[PoolCard],
        sim_tx: &Sender<SimJob>,
        sim_gen: &AtomicU64,
        pal: Palette,
    ) {
        if let Some(steps) = self.replay_steps.as_ref()
            && !steps.is_empty()
        {
            self.pending_replay_on_summary = false;
        } else if self.pending_replay_on_summary
            && let Some(sum) = self.summary.as_ref()
            && (!sum.is_preview || sum.worst_seed.is_some())
        {
            self.trigger_replay_worst_loss(assets.cards(), sim_tx);
        }

        let mut cancel_drag_revert = false;
        if let Some(drag) = self.drag {
            let cancel = ui.ctx().input(|i| {
                i.key_pressed(egui::Key::Escape) || i.pointer.secondary_pressed() || !i.focused
            });
            if cancel {
                cancel_drag_revert = drag.dst_idx != drag.src_idx;
                self.drag = None;
                self.slot_deltas = None;
                self.pending_slot_sweep_gen = None;
            }
        }
        if cancel_drag_revert {
            self.schedule_progressive_sim(Some(ui.ctx()), assets.cards(), sim_tx, sim_gen, true);
        }

        if let Some(at) = self.pending_refine_at
            && Instant::now() >= at
        {
            self.pending_refine_at = None;
            if let Some(next_gen) = self.pending_sim_gen.take()
                && next_gen == sim_gen.load(Ordering::Acquire)
                && !self.friendly.is_empty()
                && !self.opponent.is_empty()
            {
                self.dispatch_manual_sim_with_gen(
                    assets.cards(),
                    sim_tx,
                    DEFAULT_SIM_ITERATIONS,
                    next_gen,
                    false,
                    false,
                );
            }
        }

        if self.drag.is_none()
            && let Some(steps) = self.replay_steps.as_ref()
            && !steps.is_empty()
        {
            let total = steps.len();
            if ui.ctx().input(|i| i.key_pressed(egui::Key::Escape)) {
                self.replay_steps = None;
                self.replay_step_idx = 0;
                self.dock_show_replay = false;
            } else if ui.ctx().input(|i| i.key_pressed(egui::Key::ArrowLeft)) {
                self.replay_step_idx = self.replay_step_idx.saturating_sub(1);
            } else if ui.ctx().input(|i| i.key_pressed(egui::Key::ArrowRight)) {
                self.replay_step_idx = (self.replay_step_idx + 1).min(total - 1);
            }
        }

        if self.drag.is_none()
            && self.replay_steps.is_none()
            && self.selected.is_some()
            && !ui.ctx().wants_keyboard_input()
            && ui
                .ctx()
                .input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            self.selected = None;
        }

        if !ui.ctx().wants_keyboard_input()
            && ui
                .ctx()
                .input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::F))
        {
            *editing = true;
            *drawer_open = true;
        }

        let was_animating = self.order_anim.is_some();
        let mut lifted_draw: Option<(Minion, Rect, bool)> = None;
        let mut edit_mode = EditTrigger::None;
        let prev_rail_mode = self.rail_mode;

        // Board & HUD geometry stays 100% invariant regardless of Library drawer or bottom popouts.
        let rail_w = if *drawer_open {
            (rect.width() * 0.26).clamp(260.0, 310.0)
        } else {
            0.0
        };
        let scene_rect = rect;
        let rail_rect = Rect::from_min_size(
            Pos2::new((rect.right() - rail_w).max(rect.left()), rect.top()),
            Vec2::new(rail_w, rect.height()),
        );

        let mut open_drawer_requested = false;
        ui.scope_builder(UiBuilder::new().max_rect(scene_rect), |ui| {
            let arena_w = scene_rect.width();
            if show_odds_hud {
                self.show_top_center_odds_hud(ui, arena_w, pal);
                ui.add_space(4.0);
            }
            let remaining_h = (scene_rect.bottom() - ui.cursor().top()).max(118.0);
            let compact_two_row = remaining_h < 275.0;

            if compact_two_row {
                let hero_card_w = 148.0_f32;
                let col_inner_gap = 8.0_f32;
                let midline_h = 18.0_f32;
                let row_h = ((remaining_h - midline_h - 4.0) * 0.5).max(52.0);
                let boards_w = (arena_w - hero_card_w - col_inner_gap).max(220.0);
                let slot_gap = 6.0_f32;
                let reserve_b = if self.drag.is_some() || self.slot_deltas.is_some() {
                    16.0
                } else {
                    2.0
                };
                let max_w_from_w = ((boards_w - 6.0 * slot_gap - 8.0) / 7.0).clamp(44.0, 120.0);
                let max_w_from_h = ((row_h - reserve_b) / 1.18).clamp(44.0, 120.0);
                let token_w = max_w_from_w.min(max_w_from_h);
                let token_h = (token_w * 1.18).round();
                let actual_row_h = token_h + reserve_b;
                let total_h = actual_row_h * 2.0 + midline_h + 2.0;
                let top_pad = ((remaining_h - total_h) * 0.5).max(0.0);
                ui.add_space(top_pad);

                let (opp_r, _) =
                    ui.allocate_exact_size(Vec2::new(arena_w, actual_row_h), Sense::hover());
                let opp_hero_r =
                    Rect::from_min_size(opp_r.min, Vec2::new(hero_card_w, actual_row_h));
                let opp_board_r = Rect::from_min_size(
                    Pos2::new(opp_hero_r.right() + col_inner_gap, opp_r.top()),
                    Vec2::new(boards_w, actual_row_h),
                );
                ui.scope_builder(UiBuilder::new().max_rect(opp_hero_r), |ui| {
                    edit_mode = edit_mode.merge(self.show_compact_hero_card(
                        ui,
                        Side::Opponent,
                        opp_hero_r,
                        assets,
                        pal,
                    ));
                });
                ui.scope_builder(UiBuilder::new().max_rect(opp_board_r), |ui| {
                    let (opp_edit, opp_lifted, opp_sock) = self.show_board_row(
                        ui,
                        Side::Opponent,
                        token_w,
                        token_h,
                        slot_gap,
                        scene_rect,
                        opponent_row_opacity,
                        assets,
                        sim_tx,
                        sim_gen,
                        pal,
                    );
                    edit_mode = edit_mode.merge(opp_edit);
                    open_drawer_requested |= opp_sock;
                    if opp_lifted.is_some() {
                        lifted_draw = opp_lifted;
                    }
                });

                edit_mode =
                    edit_mode.merge(self.show_midline_bar(ui, arena_w, midline_h, assets, pal));

                let (you_r, _) =
                    ui.allocate_exact_size(Vec2::new(arena_w, actual_row_h), Sense::hover());
                let you_hero_r =
                    Rect::from_min_size(you_r.min, Vec2::new(hero_card_w, actual_row_h));
                let you_board_r = Rect::from_min_size(
                    Pos2::new(you_hero_r.right() + col_inner_gap, you_r.top()),
                    Vec2::new(boards_w, actual_row_h),
                );
                ui.scope_builder(UiBuilder::new().max_rect(you_hero_r), |ui| {
                    edit_mode = edit_mode.merge(self.show_compact_hero_card(
                        ui,
                        Side::Friendly,
                        you_hero_r,
                        assets,
                        pal,
                    ));
                });
                ui.scope_builder(UiBuilder::new().max_rect(you_board_r), |ui| {
                    let (you_edit, you_lifted, you_sock) = self.show_board_row(
                        ui,
                        Side::Friendly,
                        token_w,
                        token_h,
                        slot_gap,
                        scene_rect,
                        1.0,
                        assets,
                        sim_tx,
                        sim_gen,
                        pal,
                    );
                    edit_mode = edit_mode.merge(you_edit);
                    open_drawer_requested |= you_sock;
                    if you_lifted.is_some() {
                        lifted_draw = you_lifted;
                    }
                });
            } else {
                let ui_scale = ((remaining_h / 460.0).min(arena_w / 880.0)).clamp(0.72, 1.35);
                let hero_cluster_h = (82.0 * ui_scale).clamp(58.0, 120.0);
                let midline_h = (24.0 * ui_scale).clamp(18.0, 34.0);
                let row_gap = (6.0 * ui_scale).clamp(2.0, 12.0);
                let slot_gap = (10.0 * ui_scale).clamp(6.0, 16.0);
                let max_token_w_from_w =
                    ((arena_w - 6.0 * slot_gap - 16.0) / 7.0).clamp(44.0, 120.0);
                let avail_boards_h =
                    (remaining_h - hero_cluster_h * 2.0 - midline_h - row_gap * 2.0 - 8.0)
                        .max(108.0);
                let max_token_w_from_h = (avail_boards_h / (2.0 * 1.18)).clamp(44.0, 120.0);
                let token_w = max_token_w_from_w.min(max_token_w_from_h);
                let token_h = (token_w * 1.18).round();
                let content_h =
                    hero_cluster_h * 2.0 + token_h * 2.0 + midline_h + row_gap * 2.0 + 4.0;
                let top_pad = ((remaining_h - content_h) * 0.5).max(0.0);
                ui.add_space(top_pad);

                edit_mode = edit_mode.merge(self.show_hero_cluster(
                    ui,
                    Side::Opponent,
                    hero_cluster_h,
                    ui_scale,
                    assets,
                    pal,
                ));
                ui.add_space(row_gap);

                let (opp_edit, opp_lifted, opp_sock) = self.show_board_row(
                    ui,
                    Side::Opponent,
                    token_w,
                    token_h,
                    slot_gap,
                    scene_rect,
                    opponent_row_opacity,
                    assets,
                    sim_tx,
                    sim_gen,
                    pal,
                );
                edit_mode = edit_mode.merge(opp_edit);
                open_drawer_requested |= opp_sock;
                if opp_lifted.is_some() {
                    lifted_draw = opp_lifted;
                }

                edit_mode =
                    edit_mode.merge(self.show_midline_bar(ui, arena_w, midline_h, assets, pal));

                let (you_edit, you_lifted, you_sock) = self.show_board_row(
                    ui,
                    Side::Friendly,
                    token_w,
                    token_h,
                    slot_gap,
                    scene_rect,
                    1.0,
                    assets,
                    sim_tx,
                    sim_gen,
                    pal,
                );
                edit_mode = edit_mode.merge(you_edit);
                open_drawer_requested |= you_sock;
                if you_lifted.is_some() {
                    lifted_draw = you_lifted;
                }

                ui.add_space(row_gap);
                edit_mode = edit_mode.merge(self.show_hero_cluster(
                    ui,
                    Side::Friendly,
                    hero_cluster_h,
                    ui_scale,
                    assets,
                    pal,
                ));
            }
        });

        if open_drawer_requested
            || (self.rail_mode != prev_rail_mode
                && !matches!(self.rail_mode, RightRailMode::Minions(_)))
        {
            *drawer_open = true;
            *editing = true;
        }

        let mut popout_rect: Option<Rect> = None;
        let show_replay_popout = self.replay_steps.is_some() || self.pending_replay_req.is_some();
        let show_editor_popout = !show_replay_popout && self.selected.is_some();

        if show_replay_popout || show_editor_popout {
            let pop_h = if show_replay_popout { 52.0 } else { DOCK_H };
            let pop_w = (scene_rect.width() - 24.0).clamp(320.0, 880.0);
            let pop_pos = Pos2::new(
                (scene_rect.center().x - pop_w * 0.5).round(),
                (scene_rect.bottom() - pop_h - 4.0).max(scene_rect.top()),
            );
            let pop_rect = Rect::from_min_size(pop_pos, Vec2::new(pop_w, pop_h));
            popout_rect = Some(pop_rect);
            egui::Area::new(Id::new("cinder_overview_bottom_popout"))
                .order(Order::Foreground)
                .fixed_pos(pop_rect.min)
                .show(ui.ctx(), |ui| {
                    let (r, _) = ui.allocate_exact_size(pop_rect.size(), Sense::hover());
                    if show_replay_popout {
                        ui.painter().rect(
                            r,
                            CornerRadius::ZERO,
                            pal.surface,
                            Stroke::new(1.0, pal.hairline),
                            StrokeKind::Inside,
                        );
                        let inner = r.shrink2(Vec2::new(10.0, 6.0));
                        ui.scope_builder(UiBuilder::new().max_rect(inner), |ui| {
                            self.show_dock_replay_bar(ui, assets.cards(), sim_tx, pal);
                        });
                    } else {
                        edit_mode =
                            edit_mode.merge(self.show_bottom_dock(ui, r, assets, sim_tx, pal));
                    }
                });
        }

        let mut drawer_area_rect: Option<Rect> = None;
        if *drawer_open {
            let mut close_drawer = false;
            let show_solver_footer = show_odds_hud;
            egui::Area::new(Id::new("cinder_overview_drawer_overlay"))
                .order(Order::Foreground)
                .fixed_pos(rail_rect.min)
                .show(ui.ctx(), |ui| {
                    let (area_rect, _) = ui.allocate_exact_size(rail_rect.size(), Sense::hover());
                    drawer_area_rect = Some(area_rect);
                    let (rail_edit, closed) = self.show_right_rail_panel(
                        ui,
                        area_rect,
                        rect,
                        show_solver_footer,
                        assets,
                        pool,
                        sim_tx,
                        sim_gen,
                        pal,
                    );
                    edit_mode = edit_mode.merge(rail_edit);
                    close_drawer = closed;
                });
            if close_drawer {
                *drawer_open = false;
                *editing = false;
            }
        }

        if self.selected.is_some()
            && self.drag.is_none()
            && !ui.ctx().wants_pointer_input()
            && ui.ctx().input(|i| i.pointer.primary_clicked())
            && let Some(pos) = ui.ctx().input(|i| i.pointer.interact_pos())
            && scene_rect.contains(pos)
            && !popout_rect.is_some_and(|r| r.contains(pos))
            && !drawer_area_rect.is_some_and(|r| r.contains(pos))
        {
            self.selected = None;
        }

        match edit_mode {
            EditTrigger::Immediate => {
                self.mark_manual_edit(Some(ui.ctx()), assets.cards(), sim_tx, sim_gen, true);
            }
            EditTrigger::Scrub => {
                self.mark_manual_edit(Some(ui.ctx()), assets.cards(), sim_tx, sim_gen, false);
            }
            EditTrigger::TransientPreview => {
                self.schedule_progressive_sim(
                    Some(ui.ctx()),
                    assets.cards(),
                    sim_tx,
                    sim_gen,
                    false,
                );
            }
            EditTrigger::None => {
                if was_animating && self.order_anim.is_none() {
                    self.schedule_progressive_sim(
                        Some(ui.ctx()),
                        assets.cards(),
                        sim_tx,
                        sim_gen,
                        true,
                    );
                }
            }
        }

        if self.order_anim.is_some() {
            ui.ctx().request_repaint();
        }
        self.paint_lifted_drag_token(ui, lifted_draw, assets, pal);
    }

    fn show_compact_hero_card(
        &mut self,
        ui: &mut egui::Ui,
        side: Side,
        rect: Rect,
        assets: &mut SharedAssets,
        pal: Palette,
    ) -> EditTrigger {
        let mut edit_mode = EditTrigger::None;
        let is_ghost =
            side == Side::Opponent && (self.opponent_is_ghost || self.opponent_hp >= 900);
        let active_deity = self.active_awakening_deity(side, assets.cards());
        let (hero_name, hero_card_id, hero_power, tier, hp, armor, current_mods) = match side {
            Side::Opponent => (
                self.opponent_hero.clone(),
                self.opponent_hero_card_id.clone(),
                self.opponent_hero_power.clone(),
                &mut self.opponent_tier,
                &mut self.opponent_hp,
                &mut self.opponent_armor,
                self.opponent_modifiers.clone(),
            ),
            Side::Friendly => (
                self.friendly_hero.clone(),
                self.friendly_hero_card_id.clone(),
                self.friendly_hero_power.clone(),
                &mut self.friendly_tier,
                &mut self.friendly_hp,
                &mut self.friendly_armor,
                self.friendly_modifiers.clone(),
            ),
        };
        let visible_mods: Vec<(usize, String)> = current_mods
            .iter()
            .enumerate()
            .filter(|(_, cid)| {
                !is_anomaly_card_id(cid, assets.cards())
                    && !is_hero_power_card_id(cid, assets.cards())
            })
            .map(|(i, cid)| (i, cid.clone()))
            .collect();

        let cy = rect.center().y;
        let port_h = (rect.height() - 18.0).clamp(32.0, 44.0);
        let port_w = (port_h * (40.0 / 48.0)).round();
        let port_rect = Rect::from_min_size(
            Pos2::new(rect.left() + 2.0, rect.top() + 4.0),
            Vec2::new(port_w, port_h),
        );
        let hero_open = self.rail_mode == RightRailMode::Heroes(side);
        let port_resp = ui.interact(
            port_rect,
            ui.make_persistent_id(("sim_compact_hero", side as u8)),
            Sense::click(),
        );
        if !hero_card_id.is_empty() {
            assets.paint_hero_portrait(ui, port_rect, &hero_card_id, pal);
        } else {
            ui.painter().rect(
                port_rect,
                CornerRadius::same(4),
                pal.tonal_fill,
                Stroke::new(1.0, pal.hairline),
                StrokeKind::Inside,
            );
        }
        if hero_open || port_resp.hovered() {
            ui.painter().rect_stroke(
                port_rect,
                CornerRadius::same(4),
                Stroke::new(1.2, pal.accent_coral),
                StrokeKind::Inside,
            );
        }

        let hero_info = assets.hero_display_info(&hero_card_id, &hero_name);
        let display_name = hero_info.base_name;
        let tip = if let Some(ref skin) = hero_info.skin_name {
            format!("{display_name} ({skin}) · Click to swap Hero")
        } else {
            format!("{display_name} · Click to swap Hero")
        };

        let clicked_heroes = port_resp.clicked();
        let mut clicked_hp = false;
        let mut clicked_mods = false;
        let mut remove_mod_idx: Option<usize> = None;
        if !hero_card_id.is_empty() {
            attach_card_link_context_menu(&port_resp, &hero_card_id, false, assets);
        }
        port_resp
            .on_hover_text(tip)
            .on_hover_cursor(CursorIcon::PointingHand);

        // Tier badge + Hero Power pill right of portrait
        let rx = port_rect.right() + 6.0;
        let side_lbl = if side == Side::Friendly {
            t("YOU", "ВЫ")
        } else {
            t("OPP", "СОП")
        };
        ui.painter().text(
            Pos2::new(rx, port_rect.top() + 7.0),
            Align2::LEFT_CENTER,
            side_lbl,
            mono(9.5),
            if side == Side::Friendly {
                pal.accent_coral
            } else {
                pal.text_secondary
            },
        );

        let hp_sz = 20.0_f32;
        let hp_r = Rect::from_min_size(
            Pos2::new((rect.right() - hp_sz - 2.0).max(rx + 36.0), port_rect.top()),
            Vec2::splat(hp_sz),
        );
        let hp_resp = ui.interact(
            hp_r,
            ui.make_persistent_id(("sim_compact_hp_pow", side as u8)),
            Sense::click(),
        );
        assets.paint_hero_power_token(
            ui,
            hp_r,
            hero_power.as_deref(),
            self.rail_mode == RightRailMode::HeroPowers(side) || hp_resp.hovered(),
            pal,
        );
        if let Some(ref cid) = hero_power {
            attach_card_link_context_menu(&hp_resp, cid, false, assets);
        }
        if hp_resp.hovered()
            && let Some(ref cid) = hero_power
        {
            assets.show_tile_card_preview(ui.ctx(), hp_r, cid, None);
        }
        if hp_resp.clicked() {
            clicked_hp = true;
        }
        hp_resp
            .on_hover_text(t(
                "Click to select Hero Power",
                "Нажмите, чтобы выбрать силу героя",
            ))
            .on_hover_cursor(CursorIcon::PointingHand);

        let tier_r = Rect::from_min_size(Pos2::new(rx, port_rect.top() + 14.0), Vec2::splat(18.0));
        let tier_resp = ui.interact(
            tier_r,
            ui.make_persistent_id(("sim_compact_tier", side as u8)),
            Sense::click_and_drag(),
        );
        assets.paint_hero_tier_token(ui, tier_r, *tier, tier_resp.hovered(), pal);
        if tier_resp.clicked() {
            *tier = (*tier % 7) + 1;
            edit_mode = edit_mode.merge(EditTrigger::Immediate);
        } else if tier_resp.secondary_clicked() {
            *tier = if *tier <= 1 { 7 } else { *tier - 1 };
            edit_mode = edit_mode.merge(EditTrigger::Immediate);
        } else if scrub_u8_token(ui.ctx(), tier_resp.id, &tier_resp, tier, 1, 7, 14.0) {
            edit_mode = edit_mode.merge(EditTrigger::Scrub);
        }
        tier_resp
            .on_hover_text(t("Tavern tier (click/drag)", "Тир таверны (клик/тянуть)"))
            .on_hover_cursor(CursorIcon::ResizeHorizontal);

        let health_r = Rect::from_min_size(
            Pos2::new(tier_r.right() + 2.0, port_rect.top() + 14.0),
            Vec2::new((rect.right() - tier_r.right() - 4.0).max(40.0), 16.0),
        );
        let h_resp = ui.interact(
            health_r,
            ui.make_persistent_id(("sim_compact_health", side as u8)),
            Sense::click_and_drag(),
        );
        let h_txt = if is_ghost {
            t("Ghost", "Призрак").to_owned()
        } else if *armor > 0 {
            format!("{}+{}", *hp, *armor)
        } else if current_lang() == Language::Ru {
            format!("{} ОЗ", *hp)
        } else {
            format!("{} HP", *hp)
        };
        ui.painter().text(
            Pos2::new(health_r.left(), health_r.center().y),
            Align2::LEFT_CENTER,
            h_txt,
            mono(TYPE_EYEBROW),
            pal.text_secondary,
        );
        if is_ghost && h_resp.clicked() && side == Side::Opponent {
            self.opponent_is_ghost = false;
            self.opponent_hp = 30;
            edit_mode = edit_mode.merge(EditTrigger::Immediate);
        } else if !is_ghost {
            if h_resp.secondary_clicked() && *hp > 1 {
                *hp -= 1;
                edit_mode = edit_mode.merge(EditTrigger::Immediate);
            } else if h_resp.clicked() {
                *hp = hp.saturating_add(1).min(999);
                edit_mode = edit_mode.merge(EditTrigger::Immediate);
            } else if scrub_u16_token(ui.ctx(), h_resp.id, &h_resp, hp, 1, 999) {
                edit_mode = edit_mode.merge(EditTrigger::Scrub);
            }
        }
        h_resp.on_hover_cursor(CursorIcon::ResizeHorizontal);

        // Bottom strip inside compact card: up to 3 small modifier medallions + '+'
        let mod_y = (port_rect.bottom() + 10.0).min(rect.bottom() - 9.0);
        let _ = cy;
        let mod_sz = 16.0_f32;
        let mut mx = rect.left() + 2.0;
        for (t_idx, (orig_idx, cid)) in visible_mods.iter().take(3).enumerate() {
            let mr = Rect::from_min_size(Pos2::new(mx, mod_y - mod_sz * 0.5), Vec2::splat(mod_sz));
            let mr_resp = ui.interact(
                mr,
                ui.make_persistent_id(("sim_compact_mod", side as u8, *orig_idx)),
                Sense::click(),
            );
            let tint = classify_trinket_tint(cid, t_idx, assets.cards());
            assets.paint_trinket_token(
                ui,
                mr,
                cid,
                tint,
                mr_resp.hovered().then_some(pal.semantic_loss),
                pal,
            );
            if mr_resp.hovered() {
                assets.show_tile_card_preview(ui.ctx(), mr, cid, None);
            }
            if mr_resp.clicked() || mr_resp.secondary_clicked() {
                remove_mod_idx = Some(*orig_idx);
            }
            mr_resp.on_hover_cursor(CursorIcon::PointingHand);
            mx += mod_sz + 4.0;
        }
        let plus_r = Rect::from_min_size(Pos2::new(mx, mod_y - mod_sz * 0.5), Vec2::splat(mod_sz));
        let plus_resp = ui.interact(
            plus_r,
            ui.make_persistent_id(("sim_compact_mod_plus", side as u8)),
            Sense::click(),
        );
        ui.painter().circle(
            plus_r.center(),
            mod_sz * 0.48,
            if plus_resp.hovered() {
                pal.tonal_hover
            } else {
                pal.tonal_fill
            },
            Stroke::new(1.0, pal.hairline),
        );
        ui.painter().text(
            plus_r.center(),
            Align2::CENTER_CENTER,
            "+",
            mono(10.0),
            pal.text_secondary,
        );
        if plus_resp.clicked() {
            clicked_mods = true;
        }
        plus_resp
            .on_hover_text(t(
                "Add Trinket, Quest, or Modifier",
                "Добавить аксессуар, задачу или модификатор",
            ))
            .on_hover_cursor(CursorIcon::PointingHand);

        if let Some(info) = active_deity {
            let pill_x = mx + mod_sz + 5.0;
            let avail = rect.right() - pill_x - 2.0;
            if avail >= 38.0 {
                let stats_txt =
                    format!("{}/{}", info.deity.attack.max(0), info.deity.health.max(1));
                let pill_w = (stats_txt.len() as f32 * 6.0 + 10.0).clamp(38.0, avail);
                let pill_r = Rect::from_min_size(
                    Pos2::new(pill_x, mod_y - mod_sz * 0.5),
                    Vec2::new(pill_w, mod_sz),
                );
                let pill_resp = ui.interact(
                    pill_r,
                    ui.make_persistent_id(("sim_compact_deity", side as u8)),
                    Sense::hover(),
                );
                let cid = deity_card_id(info.deity.kind, info.deity.golden);
                ui.painter()
                    .rect_filled(pill_r, CornerRadius::same(3), pal.tonal_fill);
                ui.painter().rect_stroke(
                    pill_r,
                    CornerRadius::same(3),
                    Stroke::new(
                        1.0,
                        if info.deity.golden {
                            GREATER_RING
                        } else {
                            TIMEWARP_RING
                        },
                    ),
                    StrokeKind::Inside,
                );
                ui.painter().text(
                    pill_r.center(),
                    Align2::CENTER_CENTER,
                    stats_txt,
                    mono(9.0),
                    if info.deity.golden {
                        GREATER_RING
                    } else {
                        pal.text_primary
                    },
                );
                attach_card_link_context_menu(&pill_resp, cid, info.deity.golden, assets);
                if pill_resp.hovered() {
                    assets.show_tile_card_preview(ui.ctx(), pill_r, cid, None);
                }
            }
        }

        if let Some(m_idx) = remove_mod_idx {
            let mods = match side {
                Side::Opponent => &mut self.opponent_modifiers,
                Side::Friendly => &mut self.friendly_modifiers,
            };
            if m_idx < mods.len() {
                mods.remove(m_idx);
                edit_mode = edit_mode.merge(EditTrigger::Immediate);
            }
        }
        if clicked_heroes {
            self.rail_mode = if self.rail_mode == RightRailMode::Heroes(side) {
                RightRailMode::Minions(side)
            } else {
                RightRailMode::Heroes(side)
            };
            self.rail_search.clear();
        } else if clicked_mods {
            self.rail_mode = if self.rail_mode == RightRailMode::Modifiers(side) {
                RightRailMode::Minions(side)
            } else {
                RightRailMode::Modifiers(side)
            };
            self.rail_search.clear();
        } else if clicked_hp {
            self.rail_mode = if self.rail_mode == RightRailMode::HeroPowers(side) {
                RightRailMode::Minions(side)
            } else {
                RightRailMode::HeroPowers(side)
            };
            self.rail_search.clear();
        }
        edit_mode
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn show_tech_token_popout(
        &mut self,
        ui: &mut egui::Ui,
        anchor_rect: Rect,
        assets: &mut SharedAssets,
        sim_tx: &Sender<SimJob>,
        sim_gen: &AtomicU64,
        pal: Palette,
    ) -> Option<Rect> {
        if !self.is_tech_popout_open() {
            return None;
        }

        const MAX_SHOWN: usize = 4;
        const TOK_W: f32 = 64.0;
        const TOK_H: f32 = 84.0;
        const TILE_W: f32 = 72.0;
        const TILE_GAP: f32 = 10.0;
        const PAD_X: f32 = 10.0;
        const PAD_Y: f32 = 8.0;
        const HEADER_H: f32 = 16.0;
        const HEADER_GAP: f32 = 6.0;
        const DELTA_GAP: f32 = 4.0;
        const DELTA_H: f32 = 16.0;

        let is_scanning = self.pending_tech_gen.is_some();
        let suggestions: Vec<TechSuggestion> = self
            .tech_suggestions
            .as_ref()
            .map(|list| list.iter().take(MAX_SHOWN).cloned().collect())
            .unwrap_or_default();

        let content_size = if is_scanning {
            Vec2::new(196.0, 34.0)
        } else if suggestions.is_empty() {
            Vec2::new(220.0, 34.0)
        } else {
            let n = suggestions.len();
            let row_w = (n as f32) * TILE_W + (n.saturating_sub(1) as f32) * TILE_GAP;
            let total_w = (PAD_X * 2.0 + row_w).max(176.0);
            let total_h = PAD_Y * 2.0 + HEADER_H + HEADER_GAP + TOK_H + DELTA_GAP + DELTA_H;
            Vec2::new(total_w, total_h)
        };

        let pop_rect = compute_tech_popout_rect(anchor_rect, content_size, ui.ctx().content_rect());
        let mut clicked_apply: Option<(usize, TechSuggestion)> = None;
        let mut clicked_revert = false;
        let mut clicked_close = false;
        let base_friendly = self
            .pre_tech_friendly
            .as_deref()
            .unwrap_or(&self.friendly)
            .to_vec();

        egui::Area::new(Id::new("cinder_tech_token_popout"))
            .order(Order::Foreground)
            .fixed_pos(pop_rect.min)
            .show(ui.ctx(), |ui| {
                let (r, _) = ui.allocate_exact_size(pop_rect.size(), Sense::hover());
                ui.painter().rect(
                    r,
                    CornerRadius::ZERO,
                    pal.surface,
                    Stroke::new(1.0, pal.hairline),
                    StrokeKind::Inside,
                );

                if is_scanning {
                    let inner = r.shrink2(Vec2::new(10.0, 4.0));
                    ui.scope_builder(UiBuilder::new().max_rect(inner), |ui| {
                        ui.horizontal_centered(|ui| {
                            ui.label(
                                egui::RichText::new(t("Scanning tech…", "Поиск тех-карт…"))
                                    .font(mono(TYPE_EYEBROW))
                                    .color(pal.text_secondary),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if text_action(ui, "×", pal.text_muted, mono(TYPE_BODY))
                                        .clicked()
                                    {
                                        clicked_close = true;
                                    }
                                },
                            );
                        });
                    });
                } else if suggestions.is_empty() {
                    let inner = r.shrink2(Vec2::new(10.0, 4.0));
                    ui.scope_builder(UiBuilder::new().max_rect(inner), |ui| {
                        ui.horizontal_centered(|ui| {
                            ui.label(
                                egui::RichText::new(t(
                                    "No improving tech found",
                                    "Улучшающих тех-карт не найдено",
                                ))
                                .font(mono(TYPE_EYEBROW))
                                .color(pal.text_muted),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if text_action(ui, "×", pal.text_muted, mono(TYPE_BODY))
                                        .clicked()
                                    {
                                        clicked_close = true;
                                    }
                                },
                            );
                        });
                    });
                } else {
                    let header_rect = Rect::from_min_size(
                        Pos2::new(r.left() + PAD_X, r.top() + PAD_Y),
                        Vec2::new(r.width() - PAD_X * 2.0, HEADER_H),
                    );
                    ui.scope_builder(UiBuilder::new().max_rect(header_rect), |ui| {
                        ui.horizontal_centered(|ui| {
                            ui.label(
                                egui::RichText::new(t("TECH", "ТЕХ"))
                                    .font(mono(9.5))
                                    .color(pal.text_muted),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.spacing_mut().item_spacing.x = 10.0;
                                    if text_action(ui, "×", pal.text_muted, mono(TYPE_BODY))
                                        .clicked()
                                    {
                                        clicked_close = true;
                                    }
                                    if self.pre_tech_friendly.is_some()
                                        && text_action(
                                            ui,
                                            t("Revert", "Убрать"),
                                            pal.accent_coral,
                                            mono(TYPE_EYEBROW),
                                        )
                                        .clicked()
                                    {
                                        clicked_revert = true;
                                    }
                                },
                            );
                        });
                    });

                    let row_top = header_rect.bottom() + HEADER_GAP;
                    let row_w = (suggestions.len() as f32) * TILE_W
                        + (suggestions.len().saturating_sub(1) as f32) * TILE_GAP;
                    let start_x = (r.center().x - row_w * 0.5).round();

                    for (idx, sug) in suggestions.iter().enumerate() {
                        let tile_x = start_x + (idx as f32) * (TILE_W + TILE_GAP);
                        let tile_rect = Rect::from_min_size(
                            Pos2::new(tile_x, row_top),
                            Vec2::new(TILE_W, TOK_H + DELTA_GAP + DELTA_H),
                        );
                        let tok_rect = Rect::from_min_size(
                            Pos2::new((tile_rect.center().x - TOK_W * 0.5).round(), row_top),
                            Vec2::new(TOK_W, TOK_H),
                        );
                        let preview_minion =
                            tech_suggestion_preview_minion(sug, &base_friendly, assets);

                        let resp = ui.interact(
                            tile_rect,
                            Id::new(("cinder_tech_token_btn", idx)),
                            Sense::click(),
                        );
                        if let Some(cid) = preview_minion.card_id.as_deref() {
                            attach_card_link_context_menu(&resp, cid, false, assets);
                        }

                        assets.paint_sim_minion_token_in_rect(ui, tok_rect, &preview_minion, false);

                        if sug.card_id.is_none() {
                            let badge_txt = match sug.add_keyword.as_deref() {
                                Some("TAUNT") => t("+TAUNT", "+ПРОВОК."),
                                Some("DIVINE_SHIELD") => t("+SHIELD", "+ЩИТ"),
                                Some("REBORN") => t("+REBORN", "+ПЕРЕР."),
                                Some(other) => other,
                                None => sug.label.as_str(),
                            };
                            let badge_rect = Rect::from_center_size(
                                Pos2::new(tok_rect.center().x, tok_rect.bottom() - 10.0),
                                Vec2::new(56.0, 14.0),
                            );
                            ui.painter().rect(
                                badge_rect,
                                CornerRadius::same(3),
                                pal.dock_bg,
                                Stroke::new(1.0, pal.hairline),
                                StrokeKind::Inside,
                            );
                            ui.painter().text(
                                badge_rect.center(),
                                Align2::CENTER_CENTER,
                                badge_txt,
                                mono(8.5),
                                pal.semantic_win,
                            );
                        }

                        let is_applied = self.applied_tech_idx == Some(idx);
                        if is_applied {
                            SharedAssets::paint_token_highlight_ring(
                                ui.painter(),
                                tok_rect,
                                pal.accent_coral,
                            );
                        } else if resp.hovered() {
                            SharedAssets::paint_token_highlight_ring(
                                ui.painter(),
                                tok_rect,
                                pal.semantic_win,
                            );
                        }

                        let delta_col = if is_applied {
                            pal.accent_coral
                        } else {
                            pal.semantic_win
                        };
                        ui.painter().text(
                            Pos2::new(
                                tile_rect.center().x,
                                tok_rect.bottom() + DELTA_GAP + DELTA_H * 0.5,
                            ),
                            Align2::CENTER_CENTER,
                            format!("{:+.1}%", sug.delta_win_pct),
                            mono(TYPE_EYEBROW),
                            delta_col,
                        );

                        if resp.hovered() {
                            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                            let ru = current_lang() == Language::Ru;
                            let note = if is_applied {
                                if ru {
                                    format!(
                                        "Активно на столе (слот {}) · Нажмите, чтобы убрать",
                                        sug.slot + 1
                                    )
                                } else {
                                    format!(
                                        "Active on board (Slot {}) · Click to revert",
                                        sug.slot + 1
                                    )
                                }
                            } else if sug.card_id.is_some() {
                                if ru {
                                    format!(
                                        "Нажмите, чтобы поставить в слот {} ({:+.1}% к победе)",
                                        sug.slot + 1,
                                        sug.delta_win_pct
                                    )
                                } else {
                                    format!(
                                        "Click to try in Slot {} ({:+.1}% win)",
                                        sug.slot + 1,
                                        sug.delta_win_pct
                                    )
                                }
                            } else if ru {
                                format!(
                                    "{} в слот {} · Нажмите, чтобы применить ({:+.1}% к победе)",
                                    sug.label,
                                    sug.target_idx + 1,
                                    sug.delta_win_pct
                                )
                            } else {
                                format!(
                                    "{} in Slot {} · Click to apply ({:+.1}% win)",
                                    sug.label,
                                    sug.target_idx + 1,
                                    sug.delta_win_pct
                                )
                            };
                            assets.show_card_preview_tooltip_with_note(
                                ui.ctx(),
                                tok_rect,
                                &preview_minion,
                                None,
                                Some(&note),
                            );
                        }

                        if resp.clicked() {
                            if is_applied {
                                clicked_revert = true;
                            } else {
                                clicked_apply = Some((idx, sug.clone()));
                            }
                        }
                    }
                }
            });

        let esc_dismiss =
            self.drag.is_none() && ui.ctx().input(|i| i.key_pressed(egui::Key::Escape));
        let outside_dismiss = self.drag.is_none()
            && !clicked_close
            && !clicked_revert
            && clicked_apply.is_none()
            && ui.ctx().input(|i| i.pointer.primary_clicked())
            && ui
                .ctx()
                .input(|i| i.pointer.interact_pos())
                .is_some_and(|pos| !pop_rect.contains(pos) && !anchor_rect.contains(pos));

        if clicked_close || esc_dismiss || outside_dismiss {
            self.close_tech_popout();
        } else if clicked_revert {
            self.revert_tech(Some(ui.ctx()), assets.cards(), sim_tx, sim_gen);
        } else if let Some((idx, sug)) = clicked_apply
            && self.apply_tech_suggestion(&sug, assets, false)
        {
            self.applied_tech_idx = Some(idx);
            self.optimize_result = None;
            self.pending_opt_req = None;
            self.order_anim = None;
            self.is_order_optimal = false;
            self.showing_optimal = false;
            self.has_edits = true;
            self.error_message = None;
            self.schedule_progressive_sim(Some(ui.ctx()), assets.cards(), sim_tx, sim_gen, true);
        }

        Some(pop_rect)
    }

    pub(crate) fn paint_hovered_swing_spotlight(&self, ui: &egui::Ui, pal: Palette) {
        if !self.key_swings_popout_open || self.replay_steps.is_some() {
            return;
        }
        let Some(kind) = self.hovered_swing else {
            return;
        };
        let p = ui.painter();
        let dark = ui.ctx().style().visuals.dark_mode;
        let scrim = if dark {
            Color32::from_black_alpha(120)
        } else {
            Color32::from_rgba_unmultiplied(246, 244, 239, 135)
        };

        let (hl_friendly, hl_enemy, arrow_pair, avoid_style, highlight_vs) = match kind {
            SwingKind::FirstAttacker { friendly_first } => {
                (None, None, None, false, Some(friendly_first))
            }
            SwingKind::EnemyIntoScam {
                enemy_slot,
                friendly_slot,
            } => (
                Some(usize::from(friendly_slot)),
                Some(usize::from(enemy_slot)),
                Some((
                    (Side::Opponent, usize::from(enemy_slot)),
                    (Side::Friendly, usize::from(friendly_slot)),
                )),
                false,
                None,
            ),
            SwingKind::ScamIntoEnemy {
                friendly_slot,
                enemy_slot,
            }
            | SwingKind::CarryFreeKill {
                friendly_slot,
                enemy_slot,
            } => (
                Some(usize::from(friendly_slot)),
                Some(usize::from(enemy_slot)),
                Some((
                    (Side::Friendly, usize::from(friendly_slot)),
                    (Side::Opponent, usize::from(enemy_slot)),
                )),
                false,
                None,
            ),
            SwingKind::AvoidedBigEnemy {
                friendly_slot,
                enemy_slot,
            } => (
                Some(usize::from(friendly_slot)),
                Some(usize::from(enemy_slot)),
                Some((
                    (Side::Friendly, usize::from(friendly_slot)),
                    (Side::Opponent, usize::from(enemy_slot)),
                )),
                true,
                None,
            ),
            SwingKind::ValueTrade { friendly_slot }
            | SwingKind::OpeningKill { friendly_slot }
            | SwingKind::KeptDivineShield { friendly_slot }
            | SwingKind::CarryMultiKill { friendly_slot, .. }
            | SwingKind::BacklineSurvived { friendly_slot }
            | SwingKind::CleaveThreeTargets { friendly_slot } => {
                (Some(usize::from(friendly_slot)), None, None, false, None)
            }
            SwingKind::EnemyBacklineSniped { enemy_slot }
            | SwingKind::EnemyCleaveEdge { enemy_slot } => {
                (None, Some(usize::from(enemy_slot)), None, false, None)
            }
        };

        // Dim unrelated tokens on both boards when focusing specific minion(s).
        if hl_friendly.is_some() || hl_enemy.is_some() {
            for (idx, &r) in self.last_opponent_slot_rects.iter().enumerate() {
                if hl_enemy != Some(idx) {
                    p.circle_filled(r.center(), r.width().min(r.height()) * 0.48, scrim);
                }
            }
            for (idx, &r) in self.last_friendly_slot_rects.iter().enumerate() {
                if hl_friendly != Some(idx) {
                    p.circle_filled(r.center(), r.width().min(r.height()) * 0.48, scrim);
                }
            }
        }

        if let Some(f_idx) = hl_friendly
            && let Some(&r) = self.last_friendly_slot_rects.get(f_idx)
        {
            SharedAssets::paint_token_highlight_ring(p, r, pal.semantic_win);
        }
        if let Some(e_idx) = hl_enemy
            && let Some(&r) = self.last_opponent_slot_rects.get(e_idx)
        {
            let ring_col = if avoid_style {
                pal.semantic_loss
            } else {
                pal.accent_coral
            };
            SharedAssets::paint_token_highlight_ring(p, r, ring_col);
        }

        if let Some(((src_side, src_idx), (dst_side, dst_idx))) = arrow_pair {
            let src_rect = match src_side {
                Side::Opponent => self.last_opponent_slot_rects.get(src_idx).copied(),
                Side::Friendly => self.last_friendly_slot_rects.get(src_idx).copied(),
            };
            let dst_rect = match dst_side {
                Side::Opponent => self.last_opponent_slot_rects.get(dst_idx).copied(),
                Side::Friendly => self.last_friendly_slot_rects.get(dst_idx).copied(),
            };
            if let (Some(sr), Some(dr)) = (src_rect, dst_rect) {
                let col = if avoid_style {
                    pal.semantic_loss
                } else {
                    pal.semantic_win
                };
                paint_curved_swing_arrow(p, sr, dr, col, avoid_style, pal.dock_bg);
            }
        }

        if let Some(friendly_first) = highlight_vs
            && let Some(vc) = self.last_vs_center
        {
            p.circle_stroke(vc, 16.0, Stroke::new(1.5, pal.semantic_win));
            // Directional arrow above/below crossed swords showing which side going first helps.
            let dir_y = if friendly_first { -1.0_f32 } else { 1.0_f32 };
            let tip = Pos2::new(vc.x, vc.y + dir_y * 25.0);
            let wing_y = tip.y - dir_y * 5.0;
            p.line_segment(
                [tip, Pos2::new(tip.x - 5.0, wing_y)],
                Stroke::new(1.5, pal.semantic_win),
            );
            p.line_segment(
                [tip, Pos2::new(tip.x + 5.0, wing_y)],
                Stroke::new(1.5, pal.semantic_win),
            );
        }
    }

    pub(crate) fn show_key_swings_popout(
        &mut self,
        ui: &mut egui::Ui,
        anchor_rect: Rect,
        assets: &mut SharedAssets,
        sim_tx: &Sender<SimJob>,
        sim_gen: &AtomicU64,
        pal: Palette,
    ) -> Option<Rect> {
        if !self.key_swings_popout_open {
            self.hovered_swing = None;
            return None;
        }

        const POP_W: f32 = 436.0;
        const PAD_X: f32 = 10.0;
        const PAD_Y: f32 = 8.0;
        const HEADER_H: f32 = 18.0;
        const ROW_H: f32 = 48.0;

        let cur_gen = sim_gen.load(Ordering::Acquire);
        let is_scanning = self.pending_key_swings_req.is_some();
        let report_opt = self
            .key_swings_report
            .as_ref()
            .filter(|_| self.key_swings_cache_gen == Some(cur_gen))
            .cloned();

        let content_size = if is_scanning {
            Vec2::new(260.0, 36.0)
        } else if let Some(ref rep) = report_opt {
            if rep.factors.is_empty() {
                Vec2::new(316.0, 48.0)
            } else {
                let n = rep.factors.len();
                let total_h = PAD_Y * 2.0 + HEADER_H + 6.0 + (n as f32) * ROW_H;
                Vec2::new(POP_W, total_h)
            }
        } else {
            Vec2::new(260.0, 36.0)
        };

        let pop_rect = compute_tech_popout_rect(anchor_rect, content_size, ui.ctx().content_rect());
        let mut clicked_close = false;
        let mut clicked_replay: Option<(u64, u32, bool)> = None;
        let mut next_hovered: Option<SwingKind> = None;
        let ru = current_lang() == Language::Ru;

        egui::Area::new(Id::new("cinder_key_swings_popout"))
            .order(Order::Foreground)
            .fixed_pos(pop_rect.min)
            .show(ui.ctx(), |ui| {
                let (r, _) = ui.allocate_exact_size(pop_rect.size(), Sense::hover());
                ui.painter().rect(
                    r,
                    CornerRadius::ZERO,
                    pal.surface,
                    Stroke::new(1.0, pal.hairline),
                    StrokeKind::Inside,
                );

                if is_scanning {
                    let inner = r.shrink2(Vec2::new(PAD_X, 4.0));
                    ui.scope_builder(UiBuilder::new().max_rect(inner), |ui| {
                        ui.horizontal_centered(|ui| {
                            ui.label(
                                egui::RichText::new(t(
                                    "Analyzing key swings…",
                                    "Анализ ключевых факторов…",
                                ))
                                .font(mono(TYPE_EYEBROW))
                                .color(pal.text_secondary),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if text_action(ui, "×", pal.text_muted, mono(TYPE_BODY))
                                        .clicked()
                                    {
                                        clicked_close = true;
                                    }
                                },
                            );
                        });
                    });
                } else if let Some(ref rep) = report_opt {
                    if rep.factors.is_empty() {
                        let inner = r.shrink2(Vec2::new(PAD_X, 6.0));
                        ui.scope_builder(UiBuilder::new().max_rect(inner), |ui| {
                            ui.horizontal_centered(|ui| {
                                let msg = if (rep.baseline_win_pct >= 99.0
                                    || (rep.baseline_win_pct <= 1.0 && rep.baseline_tie_pct <= 1.0))
                                    && rep.iterations > 0
                                {
                                    t(
                                        "Deterministic outcome — RNG doesn't swing this fight",
                                        "Исход детерминирован — рандом не влияет на бой",
                                    )
                                } else {
                                    t(
                                        "No single RNG fork dominates this fight",
                                        "Нет одного решающего фактора в этом бою",
                                    )
                                };
                                ui.label(
                                    egui::RichText::new(msg)
                                        .font(mono(TYPE_EYEBROW))
                                        .color(pal.text_muted),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if text_action(ui, "×", pal.text_muted, mono(TYPE_BODY))
                                            .clicked()
                                        {
                                            clicked_close = true;
                                        }
                                    },
                                );
                            });
                        });
                    } else {
                        let header_rect = Rect::from_min_size(
                            Pos2::new(r.left() + PAD_X, r.top() + PAD_Y),
                            Vec2::new(r.width() - PAD_X * 2.0, HEADER_H),
                        );
                        ui.scope_builder(UiBuilder::new().max_rect(header_rect), |ui| {
                            ui.horizontal_centered(|ui| {
                                let hdr = if ru {
                                    format!(
                                        "ФАКТОРЫ БОЯ · {:.1}% ПОБ. ({} боёв)",
                                        rep.baseline_win_pct, rep.iterations
                                    )
                                } else {
                                    format!(
                                        "KEY SWINGS · {:.1}% WIN ({} fights)",
                                        rep.baseline_win_pct, rep.iterations
                                    )
                                };
                                ui.label(
                                    egui::RichText::new(hdr)
                                        .font(mono(9.5))
                                        .color(pal.text_muted),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if text_action(ui, "×", pal.text_muted, mono(TYPE_BODY))
                                            .clicked()
                                        {
                                            clicked_close = true;
                                        }
                                    },
                                );
                            });
                        });

                        let list_top = header_rect.bottom() + 6.0;
                        let max_delta = rep
                            .factors
                            .iter()
                            .map(|f| f.delta_pct)
                            .fold(15.0_f32, f32::max);

                        for (idx, factor) in rep.factors.iter().enumerate() {
                            let row_rect = Rect::from_min_size(
                                Pos2::new(r.left() + 1.0, list_top + (idx as f32) * ROW_H),
                                Vec2::new(r.width() - 2.0, ROW_H),
                            );
                            ui.painter().line_segment(
                                [
                                    Pos2::new(row_rect.left() + PAD_X, row_rect.top()),
                                    Pos2::new(row_rect.right() - PAD_X, row_rect.top()),
                                ],
                                Stroke::new(1.0, pal.hairline),
                            );

                            let row_hovered = ui.rect_contains_pointer(row_rect);
                            if row_hovered {
                                ui.painter().rect_filled(
                                    row_rect.shrink2(Vec2::new(0.0, 1.0)),
                                    CornerRadius::ZERO,
                                    pal.tonal_fill,
                                );
                                next_hovered = Some(factor.kind);
                            }

                            let (title, subtitle, left_icon, right_icon) =
                                self.describe_swing_factor(factor, ru);

                            // Left portrait cluster (58px wide)
                            let thumb_sz = 24.0_f32;
                            let thumb_y = row_rect.center().y - thumb_sz * 0.5;
                            let left_x = row_rect.left() + PAD_X;
                            match (left_icon, right_icon) {
                                (Some(m1), Some(m2)) => {
                                    let r1 = Rect::from_min_size(
                                        Pos2::new(left_x, thumb_y),
                                        Vec2::splat(thumb_sz),
                                    );
                                    assets.paint_minion_portrait_thumb(ui, r1, m1, pal);
                                    ui.painter().text(
                                        Pos2::new(r1.right() + 5.0, row_rect.center().y),
                                        Align2::CENTER_CENTER,
                                        "→",
                                        mono(9.5),
                                        pal.text_muted,
                                    );
                                    let r2 = Rect::from_min_size(
                                        Pos2::new(r1.right() + 10.0, thumb_y),
                                        Vec2::splat(thumb_sz),
                                    );
                                    assets.paint_minion_portrait_thumb(ui, r2, m2, pal);
                                }
                                (Some(m1), None) => {
                                    let r1 = Rect::from_min_size(
                                        Pos2::new(left_x + 16.0, thumb_y),
                                        Vec2::splat(thumb_sz),
                                    );
                                    assets.paint_minion_portrait_thumb(ui, r1, m1, pal);
                                }
                                _ => {
                                    let box_r = Rect::from_min_size(
                                        Pos2::new(left_x + 16.0, thumb_y),
                                        Vec2::splat(thumb_sz),
                                    );
                                    ui.painter().rect(
                                        box_r,
                                        CornerRadius::ZERO,
                                        pal.dock_bg,
                                        Stroke::new(1.0, pal.hairline),
                                        StrokeKind::Inside,
                                    );
                                    paint_crossed_swords(
                                        ui.painter(),
                                        box_r.center(),
                                        12.0,
                                        pal.semantic_win,
                                    );
                                }
                            }

                            // Center label + subtitle
                            let text_x = left_x + 64.0;
                            let title_y = row_rect.top() + 15.0;
                            let sub_y = row_rect.top() + 32.0;
                            ui.painter().text(
                                Pos2::new(text_x, title_y),
                                Align2::LEFT_CENTER,
                                title,
                                sans_bold(11.0),
                                pal.text_primary,
                            );
                            ui.painter().text(
                                Pos2::new(text_x, sub_y),
                                Align2::LEFT_CENTER,
                                subtitle,
                                mono(9.5),
                                pal.text_muted,
                            );

                            // Right stats column (tabular swing + conditional rates + impact bar)
                            let replay_zone_w = 50.0_f32;
                            let stats_right = row_rect.right() - PAD_X - replay_zone_w - 8.0;
                            let stats_w = 112.0_f32;
                            let stats_left = stats_right - stats_w;

                            ui.painter().text(
                                Pos2::new(stats_left, title_y),
                                Align2::LEFT_CENTER,
                                format!("+{:.0}%", factor.delta_pct.round()),
                                mono(11.0),
                                pal.semantic_win,
                            );
                            ui.painter().text(
                                Pos2::new(stats_right, title_y),
                                Align2::RIGHT_CENTER,
                                format!(
                                    "{:.0}% vs {:.0}%",
                                    factor.win_pct_when_true.round(),
                                    factor.win_pct_when_false.round()
                                ),
                                mono(9.5),
                                pal.text_secondary,
                            );

                            // Proportional bar + frequency
                            let freq_txt = format!("({:.0}%)", factor.frequency_pct.round());
                            ui.painter().text(
                                Pos2::new(stats_right, sub_y),
                                Align2::RIGHT_CENTER,
                                freq_txt,
                                mono(9.0),
                                pal.text_muted,
                            );
                            let bar_w = (stats_w - 36.0).max(24.0);
                            let bar_rect = Rect::from_min_size(
                                Pos2::new(stats_left, sub_y - 2.0),
                                Vec2::new(bar_w, 4.0),
                            );
                            ui.painter()
                                .rect_filled(bar_rect, CornerRadius::ZERO, pal.hairline);
                            let fill_frac = (factor.delta_pct / max_delta).clamp(0.1, 1.0);
                            let fill_rect = Rect::from_min_size(
                                bar_rect.min,
                                Vec2::new(bar_rect.width() * fill_frac, bar_rect.height()),
                            );
                            ui.painter().rect_filled(
                                fill_rect,
                                CornerRadius::ZERO,
                                pal.semantic_win,
                            );

                            // Replay buttons: ▶ (happened) & ✕ (missed)
                            let btn_y = row_rect.center().y - 10.0;
                            let btn_true_r = Rect::from_min_size(
                                Pos2::new(row_rect.right() - PAD_X - replay_zone_w, btn_y),
                                Vec2::new(22.0, 20.0),
                            );
                            let btn_false_r = Rect::from_min_size(
                                Pos2::new(btn_true_r.right() + 4.0, btn_y),
                                Vec2::new(22.0, 20.0),
                            );

                            if let Some(trial_t) = factor.sample_true_trial {
                                let resp = ui
                                    .interact(
                                        btn_true_r,
                                        Id::new(("cinder_swing_replay_t", idx)),
                                        Sense::click(),
                                    )
                                    .on_hover_text(t(
                                        "Replay a fight where this happened",
                                        "Повтор боя, где это сработало",
                                    ));
                                let hov = resp.hovered();
                                if hov {
                                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                                    next_hovered = Some(factor.kind);
                                }
                                ui.painter().rect(
                                    btn_true_r,
                                    CornerRadius::ZERO,
                                    if hov { pal.dock_bg } else { pal.surface },
                                    Stroke::new(
                                        1.0,
                                        if hov { pal.semantic_win } else { pal.hairline },
                                    ),
                                    StrokeKind::Inside,
                                );
                                ui.painter().text(
                                    btn_true_r.center(),
                                    Align2::CENTER_CENTER,
                                    "▶",
                                    mono(9.0),
                                    if hov {
                                        pal.semantic_win
                                    } else {
                                        pal.text_secondary
                                    },
                                );
                                if resp.clicked() {
                                    clicked_replay = Some((rep.seed, trial_t, true));
                                }
                            }

                            if let Some(trial_f) = factor.sample_false_trial {
                                let resp = ui
                                    .interact(
                                        btn_false_r,
                                        Id::new(("cinder_swing_replay_f", idx)),
                                        Sense::click(),
                                    )
                                    .on_hover_text(t(
                                        "Replay a fight where this missed",
                                        "Повтор боя, где это не сработало",
                                    ));
                                let hov = resp.hovered();
                                if hov {
                                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                                    next_hovered = Some(factor.kind);
                                }
                                ui.painter().rect(
                                    btn_false_r,
                                    CornerRadius::ZERO,
                                    if hov { pal.dock_bg } else { pal.surface },
                                    Stroke::new(
                                        1.0,
                                        if hov { pal.semantic_loss } else { pal.hairline },
                                    ),
                                    StrokeKind::Inside,
                                );
                                ui.painter().text(
                                    btn_false_r.center(),
                                    Align2::CENTER_CENTER,
                                    "×",
                                    mono(11.0),
                                    if hov {
                                        pal.semantic_loss
                                    } else {
                                        pal.text_muted
                                    },
                                );
                                if resp.clicked() {
                                    clicked_replay = Some((rep.seed, trial_f, false));
                                }
                            }
                        }
                    }
                }
            });

        self.hovered_swing = next_hovered;

        let esc_dismiss =
            self.drag.is_none() && ui.ctx().input(|i| i.key_pressed(egui::Key::Escape));
        let outside_dismiss = self.drag.is_none()
            && !clicked_close
            && clicked_replay.is_none()
            && ui.ctx().input(|i| i.pointer.primary_clicked())
            && ui
                .ctx()
                .input(|i| i.pointer.interact_pos())
                .is_some_and(|pos| !pop_rect.contains(pos) && !anchor_rect.contains(pos));

        if let Some((seed, trial_idx, is_win_sample)) = clicked_replay {
            self.trigger_replay_trial(seed, trial_idx, is_win_sample, assets.cards(), sim_tx);
        } else if clicked_close || esc_dismiss || outside_dismiss {
            self.close_key_swings_popout();
        }

        Some(pop_rect)
    }

    fn describe_swing_factor<'a>(
        &'a self,
        factor: &KeySwingFactor,
        ru: bool,
    ) -> (String, String, Option<&'a Minion>, Option<&'a Minion>) {
        let f_minion = |slot: u8| -> Option<&'a Minion> {
            self.friendly.get(usize::from(slot)).map(|s| &s.minion)
        };
        let e_minion = |slot: u8| -> Option<&'a Minion> {
            self.opponent.get(usize::from(slot)).map(|s| &s.minion)
        };
        let f_stats = |slot: u8| -> String {
            f_minion(slot).map_or_else(|| format!("#{}", slot + 1), fmt_minion_compact_stats)
        };
        let e_stats = |slot: u8| -> String {
            e_minion(slot).map_or_else(|| format!("#{}", slot + 1), fmt_minion_compact_stats)
        };

        match factor.kind {
            SwingKind::FirstAttacker { friendly_first } => {
                if friendly_first {
                    (
                        if ru {
                            "Вы атакуете первым".to_owned()
                        } else {
                            "You attack first".to_owned()
                        },
                        if ru {
                            "Монетка первого удара".to_owned()
                        } else {
                            "Opening coin flip".to_owned()
                        },
                        None,
                        None,
                    )
                } else {
                    (
                        if ru {
                            "Второй удар выгоднее".to_owned()
                        } else {
                            "Opponent attacks first".to_owned()
                        },
                        if ru {
                            "Монетка первого удара".to_owned()
                        } else {
                            "Going second wins more".to_owned()
                        },
                        None,
                        None,
                    )
                }
            }
            SwingKind::EnemyIntoScam {
                enemy_slot,
                friendly_slot,
            } => (
                if ru {
                    "Крупный враг → ваш скам".to_owned()
                } else {
                    "Big enemy hits scam".to_owned()
                },
                if ru {
                    format!("{} бьёт в {}", e_stats(enemy_slot), f_stats(friendly_slot))
                } else {
                    format!("{} hits {}", e_stats(enemy_slot), f_stats(friendly_slot))
                },
                e_minion(enemy_slot),
                f_minion(friendly_slot),
            ),
            SwingKind::ScamIntoEnemy {
                friendly_slot,
                enemy_slot,
            } => (
                if ru {
                    "Ваш скам → крупный враг".to_owned()
                } else {
                    "Scam hits big enemy".to_owned()
                },
                if ru {
                    format!("{} бьёт в {}", f_stats(friendly_slot), e_stats(enemy_slot))
                } else {
                    format!("{} hits {}", f_stats(friendly_slot), e_stats(enemy_slot))
                },
                f_minion(friendly_slot),
                e_minion(enemy_slot),
            ),
            SwingKind::ValueTrade { friendly_slot } => (
                if ru {
                    "Выгодный размен".to_owned()
                } else {
                    "Value trade".to_owned()
                },
                if ru {
                    format!("{} убивает цель и выживает", f_stats(friendly_slot))
                } else {
                    format!("{} kills target & survives", f_stats(friendly_slot))
                },
                f_minion(friendly_slot),
                None,
            ),
            SwingKind::OpeningKill { friendly_slot } => (
                if ru {
                    "Добивание в 1-й атаке".to_owned()
                } else {
                    "Opening kill".to_owned()
                },
                if ru {
                    format!("{} добивает цель со щитом", f_stats(friendly_slot))
                } else {
                    format!("{} finishes target with shield", f_stats(friendly_slot))
                },
                f_minion(friendly_slot),
                None,
            ),
            SwingKind::KeptDivineShield { friendly_slot } => (
                if ru {
                    "Сохраняет Бож. щит".to_owned()
                } else {
                    "Keeps Divine Shield".to_owned()
                },
                if ru {
                    format!("{} бьёт с целым щитом", f_stats(friendly_slot))
                } else {
                    format!("{} attacks with shield intact", f_stats(friendly_slot))
                },
                f_minion(friendly_slot),
                None,
            ),
            SwingKind::CarryFreeKill {
                friendly_slot,
                enemy_slot,
            } => (
                if ru {
                    "Керри забирает со щитом".to_owned()
                } else {
                    "Free kill on big enemy".to_owned()
                },
                if ru {
                    format!(
                        "{} убивает {} без урона",
                        f_stats(friendly_slot),
                        e_stats(enemy_slot)
                    )
                } else {
                    format!(
                        "{} kills {} with shield",
                        f_stats(friendly_slot),
                        e_stats(enemy_slot)
                    )
                },
                f_minion(friendly_slot),
                e_minion(enemy_slot),
            ),
            SwingKind::CarryMultiKill {
                friendly_slot,
                min_kills,
            } => (
                if ru {
                    format!("Керри: {min_kills}+ убийств")
                } else {
                    format!("Carry gets {min_kills}+ kills")
                },
                if ru {
                    format!("{} забирает {min_kills}+ врагов", f_stats(friendly_slot))
                } else {
                    format!("{} clears {min_kills}+ enemies", f_stats(friendly_slot))
                },
                f_minion(friendly_slot),
                None,
            ),
            SwingKind::AvoidedBigEnemy {
                friendly_slot,
                enemy_slot,
            } => (
                if ru {
                    "Обходит крупного врага".to_owned()
                } else {
                    "Avoids big enemy".to_owned()
                },
                if ru {
                    format!(
                        "{} не бьёт в {}",
                        f_stats(friendly_slot),
                        e_stats(enemy_slot)
                    )
                } else {
                    format!("{} dodges {}", f_stats(friendly_slot), e_stats(enemy_slot))
                },
                f_minion(friendly_slot),
                e_minion(enemy_slot),
            ),
            SwingKind::BacklineSurvived { friendly_slot } => (
                if ru {
                    "Ключевой юнит живёт".to_owned()
                } else {
                    "Engine survives early".to_owned()
                },
                if ru {
                    format!("{} избегает раннего снайпа", f_stats(friendly_slot))
                } else {
                    format!("{} dodges early snipe", f_stats(friendly_slot))
                },
                f_minion(friendly_slot),
                None,
            ),
            SwingKind::EnemyBacklineSniped { enemy_slot } => (
                if ru {
                    "Ранний снайп движка".to_owned()
                } else {
                    "Snipe enemy engine".to_owned()
                },
                if ru {
                    format!("{} умирает в начале боя", e_stats(enemy_slot))
                } else {
                    format!("{} dies early", e_stats(enemy_slot))
                },
                e_minion(enemy_slot),
                None,
            ),
            SwingKind::CleaveThreeTargets { friendly_slot } => (
                if ru {
                    "Клив по 3 целям".to_owned()
                } else {
                    "3-target cleave".to_owned()
                },
                if ru {
                    format!("{} бьёт не в край", f_stats(friendly_slot))
                } else {
                    format!("{} hits interior target", f_stats(friendly_slot))
                },
                f_minion(friendly_slot),
                None,
            ),
            SwingKind::EnemyCleaveEdge { enemy_slot } => (
                if ru {
                    "Вражеский клив в край".to_owned()
                } else {
                    "Enemy cleave hits edge".to_owned()
                },
                if ru {
                    format!("{} задевает ≤2 цели", e_stats(enemy_slot))
                } else {
                    format!("{} avoids 3-target hit", e_stats(enemy_slot))
                },
                e_minion(enemy_slot),
                None,
            ),
        }
    }

    fn paint_lifted_drag_token(
        &self,
        ui: &mut egui::Ui,
        lifted_draw: Option<(Minion, Rect, bool)>,
        assets: &mut SharedAssets,
        pal: Palette,
    ) {
        if let Some((minion, lifted_rect, off_board)) = lifted_draw {
            if self.drag.is_some() {
                ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
            }
            egui::Area::new(Id::new("cinder_sim_lifted_token"))
                .order(Order::Tooltip)
                .interactable(false)
                .fixed_pos(lifted_rect.min)
                .show(ui.ctx(), |ui| {
                    let alloc_h = lifted_rect.height() + if off_board { 24.0 } else { 0.0 };
                    let (rect, _) = ui.allocate_exact_size(
                        Vec2::new(lifted_rect.width(), alloc_h),
                        Sense::hover(),
                    );
                    let tok_r = Rect::from_min_size(rect.min, lifted_rect.size());
                    assets.paint_sim_minion_token_in_rect(ui, tok_r, &minion, false);
                    if off_board {
                        SharedAssets::paint_token_highlight_ring(
                            ui.painter(),
                            tok_r,
                            pal.semantic_loss,
                        );
                        let badge = Rect::from_center_size(
                            Pos2::new(tok_r.center().x, tok_r.bottom() + 10.0),
                            Vec2::new(112.0, 18.0),
                        );
                        ui.painter().rect_filled(
                            badge,
                            CornerRadius::same(4),
                            Color32::from_rgba_unmultiplied(36, 14, 16, 238),
                        );
                        ui.painter().rect_stroke(
                            badge,
                            CornerRadius::same(4),
                            Stroke::new(1.0, pal.semantic_loss),
                            StrokeKind::Inside,
                        );
                        ui.painter().text(
                            badge.center(),
                            Align2::CENTER_CENTER,
                            t("Release to remove", "Отпустите для удаления"),
                            sans_bold(10.0),
                            pal.semantic_loss,
                        );
                    }
                });
        }
    }

    fn swap_sides(&mut self) {
        std::mem::swap(&mut self.friendly, &mut self.opponent);
        std::mem::swap(&mut self.friendly_modifiers, &mut self.opponent_modifiers);
        std::mem::swap(
            &mut self.observed_friendly_soc_ghosts,
            &mut self.observed_opponent_soc_ghosts,
        );
        std::mem::swap(
            &mut self.friendly_hero_card_id,
            &mut self.opponent_hero_card_id,
        );
        std::mem::swap(&mut self.friendly_hero, &mut self.opponent_hero);
        std::mem::swap(&mut self.friendly_hp, &mut self.opponent_hp);
        std::mem::swap(&mut self.friendly_armor, &mut self.opponent_armor);
        std::mem::swap(&mut self.friendly_hero_power, &mut self.opponent_hero_power);
        std::mem::swap(&mut self.friendly_hp_history, &mut self.opponent_hp_history);
        self.opponent_is_ghost = self.opponent_hp >= 900
            || self.opponent_hero.contains("Kel'Thuzad")
            || self.opponent_hero_card_id.contains("KelThuzad");
        std::mem::swap(&mut self.friendly_tier, &mut self.opponent_tier);
        if let Some(ctx) = self.base_ctx.as_mut() {
            std::mem::swap(&mut ctx.scenario.friendly, &mut ctx.scenario.opponent);
            std::mem::swap(&mut ctx.friendly_fighter, &mut ctx.opponent_fighter);
            std::mem::swap(
                &mut ctx.friendly_base_modifiers,
                &mut ctx.opponent_base_modifiers,
            );
            if let Some(snap) = ctx.snapshot.as_mut() {
                std::mem::swap(&mut snap.friendly, &mut snap.opposing);
            }
        }
        self.played_friendly_compiled = None;
        self.loaded_audit = None;
        if let Some((side, id)) = self.selected {
            self.selected = Some((
                match side {
                    Side::Friendly => Side::Opponent,
                    Side::Opponent => Side::Friendly,
                },
                id,
            ));
        }
        self.drag = None;
        self.order_anim = None;
        self.is_order_optimal = false;
        self.slot_deltas = None;
        self.pending_slot_sweep_gen = None;
        if self.live_sync && self.live_match_available {
            self.live_sync = false;
            self.live_sync_paused_by_edit = true;
        }
    }

    fn mark_manual_edit(
        &mut self,
        ctx: Option<&egui::Context>,
        cards: &[Card],
        sim_tx: &Sender<SimJob>,
        sim_gen: &AtomicU64,
        immediate_full: bool,
    ) {
        if self.live_sync && self.live_match_available {
            self.live_sync = false;
            self.live_sync_paused_by_edit = true;
        }
        self.optimize_result = None;
        self.pending_opt_req = None;
        self.order_anim = None;
        self.is_order_optimal = false;
        self.clear_tech_state(false);
        self.showing_optimal = false;
        self.has_edits = true;
        self.error_message = None;
        self.schedule_progressive_sim(ctx, cards, sim_tx, sim_gen, immediate_full);
    }

    fn build_scenario_and_mode(&self, cards: &[Card]) -> (bg_sim_core::Scenario, StartMode) {
        let apply_drag = |board: &[SimMinion], side: Side| -> Vec<SimMinion> {
            let mut items = board.to_vec();
            if let Some(drag) = self.drag
                && drag.side == side
                && drag.dst_idx != drag.src_idx
                && drag.src_idx < items.len()
                && drag.dst_idx < items.len()
            {
                let item = items.remove(drag.src_idx);
                items.insert(drag.dst_idx, item);
            }
            items
        };

        let friendly_items = apply_drag(&self.friendly, Side::Friendly);
        let opponent_items = apply_drag(&self.opponent, Side::Opponent);

        if let Some(base) = &self.base_ctx {
            let mut scenario = base.scenario.clone();
            scenario.friendly.tavern_tier = self.friendly_tier.clamp(1, 7);
            scenario.friendly.hero_health =
                self.friendly_hp.saturating_add(self.friendly_armor).max(1);
            scenario.opponent.tavern_tier = self.opponent_tier.clamp(1, 7);
            scenario.opponent.hero_health =
                self.opponent_hp.saturating_add(self.opponent_armor).max(1);
            scenario.damage_cap = (self.damage_cap > 0).then_some(self.damage_cap);
            scenario.friendly.minions = compile_sim_board(
                &friendly_items,
                base.friendly_fighter,
                cards,
                scenario.friendly.effects.season_15,
            );
            scenario.opponent.minions = compile_sim_board(
                &opponent_items,
                base.opponent_fighter,
                cards,
                scenario.opponent.effects.season_15,
            );
            let (f_eff, o_eff) = recompute_effects_from_snapshot(
                base.snapshot.as_ref(),
                &base.friendly_base_modifiers,
                &self.friendly_modifiers,
                &base.opponent_base_modifiers,
                &self.opponent_modifiers,
                cards,
            );
            if let Some(mut effects) = f_eff {
                effects.season_15 = scenario.friendly.effects.season_15;
                scenario.friendly.effects = effects;
            }
            if let Some(mut effects) = o_eff {
                effects.season_15 = scenario.opponent.effects.season_15;
                scenario.opponent.effects = effects;
            }
            if base.opponent_soc_already_resolved {
                strip_already_resolved_start_of_combat(&mut scenario.opponent);
            }
            return (scenario, base.start_mode);
        }

        let mut friendly_raw: Vec<Minion> = friendly_items.into_iter().map(|s| s.minion).collect();
        let mut opponent_raw: Vec<Minion> = opponent_items.into_iter().map(|s| s.minion).collect();
        for (i, m) in friendly_raw.iter_mut().enumerate() {
            m.position = i as u8 + 1;
        }
        for (i, m) in opponent_raw.iter_mut().enumerate() {
            m.position = i as u8 + 1;
        }
        let mut scenario = super::models::build_scenario_from_ui(
            &friendly_raw,
            &opponent_raw,
            self.friendly_tier,
            self.opponent_tier,
            self.friendly_hp.saturating_add(self.friendly_armor).max(1),
            self.opponent_hp.saturating_add(self.opponent_armor).max(1),
            self.damage_cap,
            &self.friendly_modifiers,
            &self.opponent_modifiers,
            cards,
        );
        if self.sandbox_season_15 {
            for (idx, (warband, board)) in [
                (&mut scenario.friendly, &friendly_raw),
                (&mut scenario.opponent, &opponent_raw),
            ]
            .into_iter()
            .enumerate()
            {
                warband.effects.season_15 = true;
                warband.deity = self.sandbox_deities[idx];
                for (unit, raw) in warband.minions.iter_mut().zip(board) {
                    if let Some(id) = raw.card_id.as_deref() {
                        bg_sim_core::apply_season_15_card_rules(id, unit);
                    }
                }
            }
        }
        (scenario, StartMode::PreCombat)
    }

    fn board_names(board: &[SimMinion], cards: &[Card]) -> Vec<String> {
        board
            .iter()
            .enumerate()
            .map(|(idx, item)| {
                item.minion
                    .card_id
                    .as_deref()
                    .map(|id| resolve_card_name(id, cards))
                    .unwrap_or_else(|| format!("Minion {}", idx + 1))
            })
            .collect()
    }

    fn schedule_progressive_sim(
        &mut self,
        ctx: Option<&egui::Context>,
        cards: &[Card],
        sim_tx: &Sender<SimJob>,
        sim_gen: &AtomicU64,
        immediate_full: bool,
    ) {
        self.replay_steps = None;
        self.replay_step_idx = 0;
        self.pending_replay_req = None;
        self.pending_tech_gen = None;
        self.pending_tech_target = None;
        self.pending_slot_sweep_gen = None;
        self.last_active_at = Some(Instant::now());
        if self.friendly.is_empty() || self.opponent.is_empty() {
            let _ = sim_gen.fetch_add(1, Ordering::AcqRel);
            self.summary = None;
            self.pending_sim_req = None;
            self.pending_refine_at = None;
            self.pending_sim_gen = None;
            self.active_sim_gen = None;
            return;
        }
        let next_gen = sim_gen.fetch_add(1, Ordering::AcqRel) + 1;
        self.active_sim_gen = Some(next_gen);
        self.dispatch_manual_sim_with_gen(
            cards,
            sim_tx,
            PREVIEW_SIM_ITERATIONS,
            next_gen,
            true,
            true,
        );
        if immediate_full {
            self.pending_refine_at = None;
            self.pending_sim_gen = None;
            self.dispatch_manual_sim_with_gen(
                cards,
                sim_tx,
                DEFAULT_SIM_ITERATIONS,
                next_gen,
                false,
                false,
            );
        } else {
            self.pending_refine_at = Some(Instant::now() + Duration::from_millis(REFINE_DELAY_MS));
            self.pending_sim_gen = Some(next_gen);
            if let Some(c) = ctx {
                c.request_repaint_after(Duration::from_millis(REFINE_DELAY_MS + 5));
            }
        }
    }

    fn is_partial_effect_simulated_in_warband(
        card_id: &str,
        warband: &bg_sim_core::Warband,
        start_mode: StartMode,
    ) -> bool {
        let mut side_avenges = warband
            .effects
            .side_avenges
            .iter()
            .take(usize::from(warband.effects.side_avenge_len));
        match card_id {
            "TB_BaconShop_HP_069" => {
                warband.effects.wingmen || start_mode == StartMode::FirstAttackSnapshot
            }
            "BG20_HERO_282p" => warband.effects.fragrant_phylactery.is_some(),
            "BG23_HERO_201p" => {
                warband.effects.tentacular.is_some() || start_mode == StartMode::FirstAttackSnapshot
            }
            "BG22_HERO_000p_Alt" => {
                start_mode == StartMode::FirstAttackSnapshot
                    || warband
                        .space_queue
                        .iter()
                        .any(|s| matches!(s, bg_sim_core::SpaceSummon::LockAndLoadSaved { .. }))
            }
            "BG22_HERO_305p" => side_avenges.any(|a| {
                a.as_ref().is_some_and(|sa| {
                    matches!(
                        sa.effect,
                        bg_sim_core::SideAvengeEffect::SummonAttackingWhelp { .. }
                    )
                })
            }),
            "BG35_MagicItem_732" => {
                !warband.soul_fermenter_minions.is_empty()
                    || (start_mode == StartMode::PreCombat
                        && warband
                            .effects
                            .start_effects
                            .iter()
                            .take(usize::from(warband.effects.start_effects_len))
                            .any(|e| {
                                matches!(e, Some(bg_sim_core::SideStartEffect::SoulFermenter))
                            }))
            }
            _ => false,
        }
    }

    fn collect_manual_sim_partial_effects(
        &self,
        scenario: &bg_sim_core::Scenario,
        start_mode: StartMode,
        cards: &[Card],
    ) -> (u32, Vec<String>) {
        let mut details = Vec::new();
        let mut seen = std::collections::HashSet::new();
        let opponent_soc_already_resolved = self
            .base_ctx
            .as_ref()
            .is_some_and(|b| b.opponent_soc_already_resolved);
        let mut check_id = |side_label: &'static str,
                            warband: &bg_sim_core::Warband,
                            raw_id: &str| {
            let Some(card) = find_card(cards, raw_id).or_else(|| {
                let base = super::assets::base_card_id(raw_id);
                (base != raw_id).then(|| find_card(cards, base)).flatten()
            }) else {
                return;
            };
            let effective_mode = if side_label == "Opponent" && opponent_soc_already_resolved {
                StartMode::FirstAttackSnapshot
            } else {
                start_mode
            };
            let (sup, reason) = bg_sim_core::support::status(&card.id, &card.kind, &card.mechanics);
            if sup == bg_sim_core::support::Support::Partial
                && Self::is_partial_effect_simulated_in_warband(&card.id, warband, effective_mode)
            {
                return;
            }
            let partial = matches!(
                sup,
                bg_sim_core::support::Support::Partial | bg_sim_core::support::Support::Missing
            ) || (effective_mode == StartMode::PreCombat
                && sup == bg_sim_core::support::Support::BeforeFirstAttack);
            if !partial {
                return;
            }
            let dedup_key = (side_label, card.id.clone());
            if !seen.insert(dedup_key) {
                return;
            }
            let ru = current_lang() == Language::Ru;
            let why = if reason.is_empty() {
                match sup {
                    bg_sim_core::support::Support::Missing => t("not simulated", "не симулируется"),
                    bg_sim_core::support::Support::BeforeFirstAttack => t(
                        "not simulated before first attack",
                        "не симулируется до первой атаки",
                    ),
                    _ => t("partially simulated", "частично симулируется"),
                }
            } else {
                reason.as_str()
            };
            let disp_side = if ru {
                if side_label == "Friendly" {
                    "Вы"
                } else {
                    "Соперник"
                }
            } else {
                side_label
            };
            details.push(format!("{disp_side} {}: {why}", card.name));
        };

        for item in &self.friendly {
            if let Some(cid) = item.minion.card_id.as_deref() {
                check_id("Friendly", &scenario.friendly, cid);
            }
        }
        for item in &self.opponent {
            if let Some(cid) = item.minion.card_id.as_deref() {
                check_id("Opponent", &scenario.opponent, cid);
            }
        }
        for cid in &self.friendly_modifiers {
            check_id("Friendly", &scenario.friendly, cid);
        }
        for cid in &self.opponent_modifiers {
            check_id("Opponent", &scenario.opponent, cid);
        }
        if let Some(hp) = self.friendly_hero_power.as_deref() {
            check_id("Friendly", &scenario.friendly, hp);
        }
        if let Some(hp) = self.opponent_hero_power.as_deref() {
            check_id("Opponent", &scenario.opponent, hp);
        }
        let count = details.len() as u32;
        (count, details)
    }

    fn dispatch_manual_sim_with_gen(
        &mut self,
        cards: &[Card],
        sim_tx: &Sender<SimJob>,
        iterations: u32,
        generation: u64,
        is_preview: bool,
        bump_seed: bool,
    ) {
        if self.friendly.is_empty() || self.opponent.is_empty() {
            return;
        }
        let (scenario, start_mode) = self.build_scenario_and_mode(cards);
        let (partial_effects, partial_details) =
            self.collect_manual_sim_partial_effects(&scenario, start_mode, cards);
        let request_id = self.alloc_request_id();
        if bump_seed {
            self.seed_counter = self.seed_counter.wrapping_add(1);
        }
        let seed = self.seed_counter;
        let friendly_names = Self::board_names(&self.friendly, cards);
        let opponent_names = Self::board_names(&self.opponent, cards);

        self.last_active_at = Some(Instant::now());
        self.pending_sim_req = Some(request_id);
        let _ = sim_tx.send(SimJob::ManualSim {
            generation,
            request_id,
            scenario,
            start_mode,
            iterations,
            seed,
            is_preview,
            partial_effects,
            partial_details,
            friendly_names,
            opponent_names,
        });
    }

    fn dispatch_optimize_order(&mut self, cards: &[Card], sim_tx: &Sender<SimJob>) {
        if self.friendly.len() < 2 || self.opponent.is_empty() {
            return;
        }
        let (scenario, start_mode) = self.build_scenario_and_mode(cards);
        let request_id = self.alloc_request_id();
        self.seed_counter = self.seed_counter.wrapping_add(1);
        let seed = self.seed_counter;

        self.last_active_at = Some(Instant::now());
        self.pending_opt_req = Some(request_id);
        self.optimize_result = None;
        self.order_anim = None;
        let _ = sim_tx.send(SimJob::OptimizeOrder {
            request_id,
            scenario,
            start_mode,
            seed,
        });
    }

    fn pick_tech_target_idx(&self) -> usize {
        if let Some((Side::Friendly, sel_id)) = self.selected
            && let Some(idx) = self.friendly.iter().position(|m| m.id == sel_id)
        {
            return idx;
        }
        self.friendly
            .iter()
            .enumerate()
            .min_by_key(|(_, item)| {
                item.minion.attack.unwrap_or(0) + item.minion.health.unwrap_or(0)
            })
            .map(|(i, _)| i)
            .unwrap_or(0)
    }

    fn dispatch_tech_scan_internal(
        &mut self,
        cards: &[Card],
        sim_tx: &Sender<SimJob>,
        sim_gen: &AtomicU64,
        low_priority: bool,
    ) {
        if self.friendly.is_empty() || self.opponent.is_empty() {
            return;
        }
        let (scenario, start_mode) = self.build_scenario_and_mode(cards);
        let target_idx = self.pick_tech_target_idx();
        let baseline_win_pct = self.summary.as_ref().map_or(50.0, |s| s.win_pct);
        let generation = sim_gen.load(Ordering::Acquire);
        self.seed_counter = self.seed_counter.wrapping_add(1);
        let seed = self.seed_counter;

        if !low_priority {
            self.last_active_at = Some(Instant::now());
        }
        self.pending_tech_gen = Some(generation);
        self.pending_tech_target = Some(target_idx);
        self.applied_tech_idx = None;
        let _ = sim_tx.send(SimJob::TechScan {
            generation,
            scenario,
            start_mode,
            target_idx,
            baseline_win_pct,
            seed,
            active_tribes: self.active_tribes.clone(),
            low_priority,
        });
    }

    fn apply_tech_suggestion(
        &mut self,
        sug: &TechSuggestion,
        assets: &SharedAssets,
        select_inserted: bool,
    ) -> bool {
        let base_len = self
            .pre_tech_friendly
            .as_ref()
            .map_or(self.friendly.len(), Vec::len);
        if sug.target_idx >= base_len {
            return false;
        }
        if let Some(orig) = self.pre_tech_friendly.as_ref() {
            self.friendly = orig.clone();
        } else {
            self.pre_tech_friendly = Some(self.friendly.clone());
        }
        if sug.card_id.is_some() {
            let preview = tech_suggestion_preview_minion(sug, &self.friendly, assets);
            let tok_id = self.alloc_token_id();
            self.friendly.remove(sug.target_idx);
            let insert_at = sug.slot.min(self.friendly.len());
            self.friendly.insert(
                insert_at,
                SimMinion {
                    id: tok_id,
                    minion: Minion {
                        entity_id: u32::from(insert_at as u8) + 200,
                        position: insert_at as u8 + 1,
                        ..preview
                    },
                    orig_ui: None,
                    orig_sim: None,
                },
            );
            reindex_positions(&mut self.friendly);
            self.selected = select_inserted.then_some((Side::Friendly, tok_id));
            if self.live_sync && self.live_match_available {
                self.live_sync = false;
                self.live_sync_paused_by_edit = true;
            }
            return true;
        }
        if let Some(kw) = sug.add_keyword.as_ref() {
            let minion = &mut self.friendly[sug.target_idx].minion;
            if !minion.keywords.iter().any(|k| k == kw) {
                minion.keywords.push(kw.clone());
                self.selected =
                    select_inserted.then_some((Side::Friendly, self.friendly[sug.target_idx].id));
                if self.live_sync && self.live_match_available {
                    self.live_sync = false;
                    self.live_sync_paused_by_edit = true;
                }
                return true;
            }
        }
        false
    }

    pub(crate) fn apply_gallery_insert(
        &mut self,
        side: Side,
        insert_idx: usize,
        payload: &GalleryDragPayload,
        golden: bool,
        cards: &[Card],
    ) -> bool {
        let board_len = match side {
            Side::Opponent => self.opponent.len(),
            Side::Friendly => self.friendly.len(),
        };
        if board_len >= bg_sim_core::MAX_BOARD_SIZE {
            return false;
        }
        let tok_id = self.alloc_token_id();
        let minion = minion_from_gallery_payload(
            u32::from(tok_id as u16) + 100,
            insert_idx as u8 + 1,
            payload,
            golden,
            cards,
        );
        let board = match side {
            Side::Opponent => &mut self.opponent,
            Side::Friendly => &mut self.friendly,
        };
        let pos = insert_idx.min(board.len());
        board.insert(
            pos,
            SimMinion {
                id: tok_id,
                minion,
                orig_ui: None,
                orig_sim: None,
            },
        );
        reindex_positions(board);
        self.selected = Some((side, tok_id));
        self.dock_show_replay = false;
        true
    }

    pub(crate) fn apply_gallery_replace(
        &mut self,
        side: Side,
        slot_idx: usize,
        payload: &GalleryDragPayload,
        golden: bool,
        cards: &[Card],
    ) -> bool {
        let new_minion = minion_from_gallery_payload(
            u32::from(slot_idx as u8) + 200,
            slot_idx as u8 + 1,
            payload,
            golden,
            cards,
        );
        let board = match side {
            Side::Opponent => &mut self.opponent,
            Side::Friendly => &mut self.friendly,
        };
        if slot_idx >= board.len() {
            return false;
        }
        let id = board[slot_idx].id;
        board[slot_idx] = SimMinion {
            id,
            minion: new_minion,
            orig_ui: None,
            orig_sim: None,
        };
        reindex_positions(board);
        self.selected = Some((side, id));
        self.dock_show_replay = false;
        true
    }

    pub(crate) fn apply_board_remove(&mut self, side: Side, idx: usize) -> bool {
        let board = match side {
            Side::Opponent => &mut self.opponent,
            Side::Friendly => &mut self.friendly,
        };
        if idx >= board.len() {
            return false;
        }
        let removed_id = board[idx].id;
        board.remove(idx);
        reindex_positions(board);
        if self.selected == Some((side, removed_id)) {
            self.selected = board
                .get(idx.min(board.len().saturating_sub(1)))
                .map(|m| (side, m.id));
        }
        true
    }

    pub(crate) fn summary_to_combat_odds(
        &self,
        summary: &SimSummary,
        sim_running: bool,
    ) -> CombatOdds {
        let (avg_dealt, avg_taken) = avg_dealt_taken_from_buckets(&summary.buckets);
        let (avg_dmg_dealt, avg_dmg_taken) = damage_range_from_buckets(&summary.buckets);
        CombatOdds {
            lethal_win_pct: summary.lethal_pct,
            win_pct: summary.win_pct,
            tie_pct: summary.tie_pct,
            loss_pct: summary.loss_pct,
            lethal_loss_pct: summary.death_pct,
            avg_dealt,
            avg_taken,
            bar_phase: CombatBarPhase::CurrentCombat,
            avg_dmg_dealt,
            avg_dmg_taken,
            partial_effects: summary.partial_effects as usize,
            calculating: sim_running
                && summary.win_pct == 0.0
                && summary.tie_pct == 0.0
                && summary.loss_pct == 0.0,
        }
    }

    fn show_top_center_odds_hud(&self, ui: &mut egui::Ui, avail_w: f32, pal: Palette) {
        let dark_mode = pal.is_dark();
        let sim_running = self.pending_sim_req.is_some();
        let compact = avail_w < 680.0;

        if let Some(summary) = &self.summary {
            let odds = self.summary_to_combat_odds(summary, sim_running);
            let ru = current_lang() == Language::Ru;
            let status_override = if sim_running {
                t("Simulating…", "Симуляция…").to_owned()
            } else if self.live_sync && self.live_match_available {
                t("Current Combat", "Текущий бой").to_owned()
            } else {
                t("Simulated Combat", "Симуляция боя").to_owned()
            };
            let hud_out = ui
                .vertical_centered(|ui| {
                    paint_odds_hud_in_ui(
                        ui,
                        odds,
                        &status_override,
                        &summary.partial_details,
                        None,
                        OddsBarStyle {
                            alpha: 1.0,
                            compact,
                            dark_mode,
                        },
                        Some(OddsBarExtras {
                            status_override: Some(&status_override),
                            coinflip_split: Some((
                                summary.first_attacker_win_pct,
                                summary.second_attacker_win_pct,
                            )),
                            damage_buckets: &[],
                            opponent_hp: self.opponent_hp.saturating_add(self.opponent_armor),
                            friendly_hp: self.friendly_hp.saturating_add(self.friendly_armor),
                            damage_bar_width: None,
                        }),
                    )
                })
                .inner;
            if summary.partial_effects == 0 && ui.rect_contains_pointer(hud_out.sub_rect) {
                ui.interact(
                    hud_out.sub_rect,
                    ui.make_persistent_id("sim_odds_sub_elapsed_tip"),
                    Sense::hover(),
                )
                .on_hover_text(if ru {
                    format!(
                        "{} симуляций выполнено за {:.1} мс",
                        summary.completed, summary.elapsed_ms
                    )
                } else {
                    format!(
                        "{} trials completed in {:.1} ms",
                        summary.completed, summary.elapsed_ms
                    )
                });
            }
        } else {
            let empty_odds = CombatOdds {
                calculating: sim_running,
                bar_phase: CombatBarPhase::CurrentCombat,
                ..CombatOdds::default()
            };
            let status = if sim_running {
                t("Simulating…", "Симуляция…")
            } else if self.live_sync && self.live_match_available && self.opponent.is_empty() {
                t(
                    "Live board synced · Waiting for first opponent",
                    "Живой стол синхронизирован · Ожидание первого соперника",
                )
            } else {
                t(
                    "Drag minions from Tavern Library to simulate",
                    "Перетащите существ из библиотеки таверны для симуляции",
                )
            };
            ui.vertical_centered(|ui| {
                paint_odds_hud_in_ui(
                    ui,
                    empty_odds,
                    status,
                    &[],
                    None,
                    OddsBarStyle {
                        alpha: 1.0,
                        compact,
                        dark_mode,
                    },
                    Some(OddsBarExtras {
                        status_override: Some(status),
                        coinflip_split: None,
                        damage_buckets: &[],
                        opponent_hp: self.opponent_hp,
                        friendly_hp: self.friendly_hp,
                        damage_bar_width: None,
                    }),
                );
            });
        }
    }

    fn show_hero_cluster(
        &mut self,
        ui: &mut egui::Ui,
        side: Side,
        cluster_h: f32,
        ui_scale: f32,
        assets: &mut SharedAssets,
        pal: Palette,
    ) -> EditTrigger {
        let mut edit_mode = EditTrigger::None;
        let is_ghost =
            side == Side::Opponent && (self.opponent_is_ghost || self.opponent_hp >= 900);
        let current_round = self.loaded_review_key.as_ref().map(|(_, r)| *r);
        let active_deity = self.active_awakening_deity(side, assets.cards());
        let (hero_name, hero_card_id, hero_power, hp_history, tier, hp, armor, current_mods) =
            match side {
                Side::Opponent => (
                    self.opponent_hero.clone(),
                    self.opponent_hero_card_id.clone(),
                    self.opponent_hero_power.clone(),
                    self.opponent_hp_history.clone(),
                    &mut self.opponent_tier,
                    &mut self.opponent_hp,
                    &mut self.opponent_armor,
                    self.opponent_modifiers.clone(),
                ),
                Side::Friendly => (
                    self.friendly_hero.clone(),
                    self.friendly_hero_card_id.clone(),
                    self.friendly_hero_power.clone(),
                    self.friendly_hp_history.clone(),
                    &mut self.friendly_tier,
                    &mut self.friendly_hp,
                    &mut self.friendly_armor,
                    self.friendly_modifiers.clone(),
                ),
            };

        let visible_mods: Vec<(usize, String)> = current_mods
            .iter()
            .enumerate()
            .filter(|(_, cid)| {
                !is_anomaly_card_id(cid, assets.cards())
                    && !is_hero_power_card_id(cid, assets.cards())
            })
            .map(|(i, cid)| (i, cid.clone()))
            .collect();

        let portrait_h = (cluster_h - 4.0).clamp(78.0, 140.0);
        let portrait_w = (portrait_h * (72.0 / 84.0)).round();
        let trinket_sz = (46.0 * ui_scale).clamp(40.0, 72.0);
        let plus_sz = (36.0 * ui_scale).clamp(32.0, 50.0);
        let hp_med_sz = (52.0 * ui_scale).clamp(44.0, 80.0);
        let deity_h = (portrait_h * 0.96).clamp(72.0, 124.0);
        let deity_w = if active_deity.is_some() {
            (deity_h / 1.18).round()
        } else {
            0.0
        };
        let deity_extra = if deity_w > 0.0 {
            (deity_w + 12.0) * 2.0
        } else {
            0.0
        };
        let cluster_w = (portrait_w + (trinket_sz + 8.0) * 5.0 + deity_extra + hp_med_sz + 185.0)
            .min(ui.available_width())
            .max(460.0_f32.min(ui.available_width()));

        let mut remove_mod_idx: Option<usize> = None;
        let mut clicked_heroes = false;
        let mut clicked_mods = false;
        let mut clicked_hp = false;
        let mut cleared_ghost = false;

        ui.vertical_centered(|ui| {
            ui.allocate_ui_with_layout(
                Vec2::new(cluster_w, cluster_h),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    // Left Wing: Trinket & Modifier Tokens (right-aligned toward portrait)
                    let wing_w = ((cluster_w - portrait_w - 8.0) * 0.5).max(110.0);
                    ui.allocate_ui_with_layout(
                        Vec2::new(wing_w, cluster_h),
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| {
                            ui.spacing_mut().item_spacing.x = (6.0 * ui_scale).clamp(5.0, 10.0);
                            let mod_open = self.rail_mode == RightRailMode::Modifiers(side);
                            let (plus_r, plus_resp) =
                                ui.allocate_exact_size(Vec2::splat(plus_sz), Sense::click());
                            let plus_border = if mod_open || plus_resp.hovered() {
                                pal.accent_coral
                            } else {
                                pal.hairline
                            };
                            ui.painter().circle(
                                plus_r.center(),
                                plus_sz * 0.48,
                                if plus_resp.hovered() {
                                    pal.tonal_hover
                                } else {
                                    pal.tonal_fill
                                },
                                Stroke::new(1.5, plus_border),
                            );
                            ui.painter().text(
                                plus_r.center(),
                                Align2::CENTER_CENTER,
                                "+",
                                mono((15.0 * ui_scale).clamp(14.0, 21.0)),
                                if mod_open || plus_resp.hovered() {
                                    pal.accent_coral
                                } else {
                                    pal.text_secondary
                                },
                            );
                            if plus_resp.clicked() {
                                clicked_mods = true;
                            }
                            plus_resp
                                .on_hover_text(t(
                                    "Add Trinket, Quest, or Modifier",
                                    "Добавить аксессуар, задачу или модификатор",
                                ))
                                .on_hover_cursor(CursorIcon::PointingHand);

                            let vis_n = visible_mods.len().min(MAX_MOD_MEDALLIONS);
                            if visible_mods.len() > MAX_MOD_MEDALLIONS {
                                let extra = visible_mods.len() - MAX_MOD_MEDALLIONS;
                                let ov_sz = (28.0 * ui_scale).clamp(26.0, 38.0);
                                let (ov_r, ov_resp) =
                                    ui.allocate_exact_size(Vec2::splat(ov_sz), Sense::hover());
                                ui.painter().circle(
                                    ov_r.center(),
                                    ov_sz * 0.48,
                                    pal.tonal_fill,
                                    Stroke::new(1.0, pal.hairline),
                                );
                                ui.painter().text(
                                    ov_r.center(),
                                    Align2::CENTER_CENTER,
                                    format!("+{extra}"),
                                    mono((9.5 * ui_scale).clamp(9.0, 13.0)),
                                    pal.text_secondary,
                                );
                                let tip = visible_mods[MAX_MOD_MEDALLIONS..]
                                    .iter()
                                    .map(|(_, cid)| assets.card_name(cid))
                                    .collect::<Vec<_>>()
                                    .join("\n");
                                ov_resp.on_hover_text(tip);
                            }

                            for (t_idx, (orig_idx, cid)) in
                                visible_mods.iter().take(vis_n).enumerate()
                            {
                                let (med_r, med_resp) =
                                    ui.allocate_exact_size(Vec2::splat(trinket_sz), Sense::click());
                                let frame_tint = classify_trinket_tint(cid, t_idx, assets.cards());
                                let hover_ring = med_resp.hovered().then_some(pal.semantic_loss);
                                assets.paint_trinket_token(
                                    ui, med_r, cid, frame_tint, hover_ring, pal,
                                );
                                if med_resp.hovered() {
                                    assets.show_tile_card_preview(ui.ctx(), med_r, cid, None);
                                }
                                if med_resp.clicked() || med_resp.secondary_clicked() {
                                    remove_mod_idx = Some(*orig_idx);
                                }
                                med_resp.on_hover_cursor(CursorIcon::PointingHand);
                            }

                            if let Some(info) = active_deity {
                                ui.add_space((4.0 * ui_scale).clamp(4.0, 8.0));
                                let (deity_r, deity_resp) = ui.allocate_exact_size(
                                    Vec2::new(deity_w, deity_h),
                                    Sense::hover(),
                                );
                                let deity_minion = deity_display_minion(info.deity, info.reborn);
                                let cid = deity_card_id(info.deity.kind, info.deity.golden);
                                assets.paint_sim_minion_token_in_rect(
                                    ui,
                                    deity_r,
                                    &deity_minion,
                                    false,
                                );
                                attach_card_link_context_menu(
                                    &deity_resp,
                                    cid,
                                    info.deity.golden,
                                    assets,
                                );
                                if deity_resp.hovered() {
                                    assets.show_tile_card_preview(ui.ctx(), deity_r, cid, None);
                                }
                            }
                        },
                    );

                    // Center: Framed Arched Hero Portrait + Tier / Armor Shield / Health Drop (or Ghost)
                    let (port_rect, port_resp) =
                        ui.allocate_exact_size(Vec2::new(portrait_w, portrait_h), Sense::click());
                    let hero_open = self.rail_mode == RightRailMode::Heroes(side);
                    if !hero_card_id.is_empty() {
                        assets.paint_hero_portrait(ui, port_rect, &hero_card_id, pal);
                    } else {
                        let arch_r = (22.0 * ui_scale).clamp(18.0, 34.0) as u8;
                        ui.painter().rect(
                            port_rect,
                            CornerRadius {
                                nw: arch_r,
                                ne: arch_r,
                                sw: 4,
                                se: 4,
                            },
                            pal.tonal_fill,
                            Stroke::new(1.0, pal.hairline),
                            StrokeKind::Inside,
                        );
                    }
                    if hero_open || port_resp.hovered() {
                        ui.painter().rect_stroke(
                            port_rect,
                            CornerRadius::same(6),
                            Stroke::new(
                                1.5,
                                if hero_open {
                                    GREATER_RING
                                } else {
                                    pal.text_secondary
                                },
                            ),
                            StrokeKind::Inside,
                        );
                    }

                    // Top-left Tier Token (`T1..T7`, click/right-click/drag to adjust)
                    let tier_sz = (28.0 * ui_scale).clamp(24.0, 42.0);
                    let tier_rect = Rect::from_min_size(
                        Pos2::new(port_rect.left() - 6.0, port_rect.top() - 2.0),
                        Vec2::splat(tier_sz),
                    );
                    let tier_resp = ui.interact(
                        tier_rect,
                        ui.make_persistent_id(("sim_hero_tier", side as u8)),
                        Sense::click_and_drag(),
                    );
                    assets.paint_hero_tier_token(ui, tier_rect, *tier, tier_resp.hovered(), pal);
                    if tier_resp.clicked() {
                        *tier = (*tier % 7) + 1;
                        edit_mode = edit_mode.merge(EditTrigger::Immediate);
                    } else if tier_resp.secondary_clicked() {
                        *tier = if *tier <= 1 { 7 } else { *tier - 1 };
                        edit_mode = edit_mode.merge(EditTrigger::Immediate);
                    } else if scrub_u8_token(ui.ctx(), tier_resp.id, &tier_resp, tier, 1, 7, 14.0) {
                        edit_mode = edit_mode.merge(EditTrigger::Scrub);
                    }
                    tier_resp
                        .on_hover_text(if current_lang() == Language::Ru {
                            format!("Тир таверны {tier} (нажмите или потяните)")
                        } else {
                            format!("Tavern Tier {tier} (click or drag to adjust)")
                        })
                        .on_hover_cursor(CursorIcon::ResizeHorizontal);

                    let armor_sz = (28.0 * ui_scale).clamp(24.0, 40.0);
                    let hp_sz = (32.0 * ui_scale).clamp(26.0, 46.0);

                    // Bottom-right Armor Shield Token (above Health drop, matching Hearthstone)
                    let armor_rect = Rect::from_min_size(
                        Pos2::new(
                            port_rect.right() - armor_sz * 0.60,
                            port_rect.bottom() - hp_sz * 1.48,
                        ),
                        Vec2::splat(armor_sz),
                    );
                    let armor_resp = ui.interact(
                        armor_rect,
                        ui.make_persistent_id(("sim_hero_armor", side as u8)),
                        Sense::click_and_drag(),
                    );
                    assets.paint_hero_armor_token(ui, armor_rect, *armor, armor_resp.hovered());
                    if armor_resp.secondary_clicked() {
                        if *armor != 0 {
                            *armor = 0;
                            edit_mode = edit_mode.merge(EditTrigger::Immediate);
                        }
                    } else if armor_resp.clicked() {
                        *armor = armor.saturating_add(1).min(999);
                        edit_mode = edit_mode.merge(EditTrigger::Immediate);
                    } else if scrub_u16_token(ui.ctx(), armor_resp.id, &armor_resp, armor, 0, 999) {
                        edit_mode = edit_mode.merge(EditTrigger::Scrub);
                    }
                    armor_resp
                        .on_hover_text(if current_lang() == Language::Ru {
                            format!("Броня {armor} (тяните для изменения, ПКМ — сброс)")
                        } else {
                            format!("Armor {armor} (drag to scrub, right-click to clear)")
                        })
                        .on_hover_cursor(CursorIcon::ResizeHorizontal);

                    // Bottom-right Health Blood-Drop Token OR muted Ghost badge
                    let hp_rect = Rect::from_min_size(
                        Pos2::new(
                            port_rect.right() - hp_sz * 0.60,
                            port_rect.bottom() - hp_sz * 0.86,
                        ),
                        Vec2::splat(hp_sz),
                    );
                    if is_ghost {
                        let ghost_badge = Rect::from_center_size(
                            Pos2::new(hp_rect.center().x + 4.0, port_rect.bottom() - 9.0),
                            Vec2::new(40.0, 18.0),
                        );
                        let g_resp = ui.interact(
                            ghost_badge,
                            ui.make_persistent_id(("sim_hero_ghost_badge", side as u8)),
                            Sense::click(),
                        );
                        ui.painter().rect_filled(
                            ghost_badge,
                            CornerRadius::same(4),
                            pal.tonal_fill,
                        );
                        ui.painter().rect_stroke(
                            ghost_badge,
                            CornerRadius::same(4),
                            Stroke::new(1.0, pal.hairline),
                            StrokeKind::Inside,
                        );
                        ui.painter().text(
                            ghost_badge.center(),
                            Align2::CENTER_CENTER,
                            t("Ghost", "Призрак"),
                            sans_bold(9.5),
                            pal.text_secondary,
                        );
                        if g_resp.clicked() {
                            cleared_ghost = true;
                        }
                        g_resp.on_hover_text(t(
                            "Ghost opponent (click to set custom HP)",
                            "Соперник-призрак (нажмите, чтобы задать ОЗ)",
                        ));
                    } else {
                        let hp_resp = ui.interact(
                            hp_rect,
                            ui.make_persistent_id(("sim_hero_hp", side as u8)),
                            Sense::click_and_drag(),
                        );
                        assets.paint_hero_health_token(ui, hp_rect, *hp);
                        if hp_resp.secondary_clicked() {
                            if *hp > 1 {
                                *hp -= 1;
                                edit_mode = edit_mode.merge(EditTrigger::Immediate);
                            }
                        } else if hp_resp.clicked() {
                            *hp = hp.saturating_add(1).min(999);
                            edit_mode = edit_mode.merge(EditTrigger::Immediate);
                        } else if scrub_u16_token(ui.ctx(), hp_resp.id, &hp_resp, hp, 1, 999) {
                            edit_mode = edit_mode.merge(EditTrigger::Scrub);
                        }
                        hp_resp
                            .on_hover_text(if current_lang() == Language::Ru {
                                format!("Здоровье {hp} (тяните для изменения)")
                            } else {
                                format!("Health {hp} (drag to scrub)")
                            })
                            .on_hover_cursor(CursorIcon::ResizeHorizontal);
                    }

                    // Trigger Hero picker only when clicking portrait center outside corner tokens
                    if port_resp.clicked() {
                        clicked_heroes = true;
                    }
                    if !hero_card_id.is_empty() {
                        attach_card_link_context_menu(&port_resp, &hero_card_id, false, assets);
                    }
                    let hero_info = assets.hero_display_info(&hero_card_id, &hero_name);
                    let display_name = hero_info.base_name;
                    let swap_hint = t("Click to swap Hero", "Нажмите, чтобы сменить героя");
                    let hero_tip = if let Some(ref skin) = hero_info.skin_name {
                        format!("{display_name} ({skin}) · {swap_hint}")
                    } else {
                        format!("{display_name} · {swap_hint}")
                    };
                    port_resp
                        .on_hover_text(hero_tip)
                        .on_hover_cursor(CursorIcon::PointingHand);

                    // Right Wing: Official Hero Power Token + Swapped/Original History + Hero Name
                    let eff_hp_history = effective_hp_history(
                        &hp_history,
                        hero_power.as_deref(),
                        &hero_card_id,
                        hero_info.hero_power_id.as_deref(),
                        side == Side::Opponent,
                        current_round,
                    );
                    let active_hp_cid = hero_power
                        .as_deref()
                        .or_else(|| eff_hp_history.last().map(|c| c.card_id.as_str()));
                    ui.allocate_ui_with_layout(
                        Vec2::new(wing_w, cluster_h),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.spacing_mut().item_spacing.x = (8.0 * ui_scale).clamp(6.0, 12.0);
                            let hp_open = self.rail_mode == RightRailMode::HeroPowers(side);
                            let (hp_r, hp_resp) =
                                ui.allocate_exact_size(Vec2::splat(hp_med_sz), Sense::click());
                            assets.paint_hero_power_token(
                                ui,
                                hp_r,
                                active_hp_cid,
                                hp_open || hp_resp.hovered(),
                                pal,
                            );
                            if let Some(cid) = active_hp_cid {
                                attach_card_link_context_menu(&hp_resp, cid, false, assets);
                            }
                            if hp_resp.hovered()
                                && let Some(cid) = active_hp_cid
                            {
                                assets.show_tile_card_preview(ui.ctx(), hp_r, cid, None);
                            }
                            if hp_resp.clicked() {
                                clicked_hp = true;
                            }
                            hp_resp
                                .on_hover_text(t(
                                    "Click to select Hero Power",
                                    "Нажмите, чтобы выбрать силу героя",
                                ))
                                .on_hover_cursor(CursorIcon::PointingHand);

                            if eff_hp_history.len() >= 2
                                && let Some(cur_cid) = active_hp_cid
                            {
                                let secondary_cid = if eff_hp_history[0].card_id != cur_cid {
                                    eff_hp_history[0].card_id.as_str()
                                } else {
                                    eff_hp_history[eff_hp_history.len() - 2].card_id.as_str()
                                };
                                let orig_sz = (hp_med_sz * 0.64).clamp(28.0, 44.0);
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 2.0;
                                    let (orig_r, orig_resp) = ui
                                        .allocate_exact_size(Vec2::splat(orig_sz), Sense::hover());
                                    assets.paint_hero_power_token(
                                        ui,
                                        orig_r,
                                        Some(secondary_cid),
                                        false,
                                        pal,
                                    );
                                    ui.painter().circle_filled(
                                        Pos2::new(
                                            orig_r.center().x,
                                            orig_r.top() + orig_r.height() * 0.55,
                                        ),
                                        orig_r.width() * 0.34,
                                        Color32::from_rgba_unmultiplied(0, 0, 0, 80),
                                    );
                                    if orig_resp.hovered() {
                                        assets.show_tile_card_preview(
                                            ui.ctx(),
                                            orig_r,
                                            secondary_cid,
                                            None,
                                        );
                                    }
                                    if let Some(badge_txt) = format_hp_change_badge(&eff_hp_history)
                                    {
                                        let badge_resp = ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(&badge_txt)
                                                    .font(mono((8.5 * ui_scale).clamp(8.5, 10.5)))
                                                    .color(pal.text_secondary),
                                            )
                                            .sense(Sense::hover()),
                                        );
                                        if badge_resp.hovered() {
                                            let tip =
                                                format_hp_history_tooltip(&eff_hp_history, |cid| {
                                                    assets.card_name(cid)
                                                });
                                            badge_resp.on_hover_text(tip);
                                        }
                                    }
                                });
                            }

                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 1.0;
                                ui.label(
                                    egui::RichText::new(if side == Side::Friendly {
                                        t("YOU", "ВЫ")
                                    } else {
                                        t("OPPONENT", "СОПЕРНИК")
                                    })
                                    .font(mono((9.5 * ui_scale).clamp(9.5, 11.5)))
                                    .color(
                                        if side == Side::Friendly {
                                            pal.accent_coral
                                        } else {
                                            pal.text_muted
                                        },
                                    ),
                                );
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(&display_name)
                                            .font(sans_bold((12.0 * ui_scale).clamp(11.5, 15.0)))
                                            .color(pal.text_primary),
                                    )
                                    .truncate(),
                                );
                            });
                        },
                    );
                },
            );
        });

        if cleared_ghost && side == Side::Opponent {
            self.opponent_is_ghost = false;
            self.opponent_hp = 30;
            edit_mode = EditTrigger::Immediate;
        }
        if let Some(m_idx) = remove_mod_idx {
            let mods = match side {
                Side::Opponent => &mut self.opponent_modifiers,
                Side::Friendly => &mut self.friendly_modifiers,
            };
            if m_idx < mods.len() {
                mods.remove(m_idx);
                edit_mode = EditTrigger::Immediate;
            }
        }
        if clicked_heroes {
            self.rail_mode = if self.rail_mode == RightRailMode::Heroes(side) {
                RightRailMode::Minions(side)
            } else {
                RightRailMode::Heroes(side)
            };
            self.rail_search.clear();
        } else if clicked_mods {
            self.rail_mode = if self.rail_mode == RightRailMode::Modifiers(side) {
                RightRailMode::Minions(side)
            } else {
                RightRailMode::Modifiers(side)
            };
            self.rail_search.clear();
        } else if clicked_hp {
            self.rail_mode = if self.rail_mode == RightRailMode::HeroPowers(side) {
                RightRailMode::Minions(side)
            } else {
                RightRailMode::HeroPowers(side)
            };
            self.rail_search.clear();
        }
        edit_mode
    }

    fn show_midline_bar(
        &mut self,
        ui: &mut egui::Ui,
        avail_w: f32,
        midline_h: f32,
        assets: &mut SharedAssets,
        pal: Palette,
    ) -> EditTrigger {
        let mut edit_mode = EditTrigger::None;
        let (mid_rect, _) = ui.allocate_exact_size(Vec2::new(avail_w, midline_h), Sense::hover());
        let vy = mid_rect.center().y.floor() + 0.5;
        let cx = mid_rect.center().x;

        // Find active Anomaly if any
        let active_anomaly = self
            .friendly_modifiers
            .iter()
            .chain(&self.opponent_modifiers)
            .find(|cid| is_anomaly_card_id(cid, assets.cards()))
            .cloned();

        let ru = current_lang() == Language::Ru;
        let cap_label = if self.damage_cap == 0 {
            t("Uncapped", "Без капа").to_owned()
        } else if ru {
            format!("Кап {}", self.damage_cap)
        } else {
            format!("Cap {}", self.damage_cap)
        };
        let cap_w = if self.damage_cap == 0 { 66.0 } else { 52.0 };
        let cap_rect = Rect::from_center_size(
            Pos2::new(mid_rect.right() - cap_w * 0.5, mid_rect.center().y),
            Vec2::new(cap_w, 20.0),
        );
        let anomaly_r = Rect::from_center_size(
            Pos2::new(cap_rect.left() - 20.0, mid_rect.center().y),
            Vec2::splat(26.0),
        );

        let p = ui.painter();
        p.line_segment(
            [Pos2::new(mid_rect.left(), vy), Pos2::new(cx - 22.0, vy)],
            Stroke::new(1.0, pal.hairline),
        );
        p.line_segment(
            [
                Pos2::new(cx + 22.0, vy),
                Pos2::new((anomaly_r.left() - 10.0).max(cx + 24.0), vy),
            ],
            Stroke::new(1.0, pal.hairline),
        );

        self.last_vs_center = Some(Pos2::new(cx, vy));
        paint_crossed_swords(p, Pos2::new(cx, vy), 13.0, pal.text_secondary);

        // Anomaly circular medallion
        let anm_resp = ui.interact(
            anomaly_r,
            ui.make_persistent_id("sim_midline_anomaly"),
            Sense::click(),
        );
        let anm_open = self.rail_mode == RightRailMode::Anomalies;
        if let Some(ref cid) = active_anomaly {
            attach_card_link_context_menu(&anm_resp, cid, false, assets);
            assets.paint_circular_medallion(
                ui,
                anomaly_r.center(),
                12.5,
                cid,
                if anm_open || anm_resp.hovered() {
                    pal.accent_coral
                } else {
                    TIMEWARP_RING
                },
                1.8,
                pal,
            );
            if anm_resp.hovered() {
                assets.show_tile_card_preview(ui.ctx(), anomaly_r, cid, None);
            }
        } else {
            ui.painter().circle(
                anomaly_r.center(),
                12.5,
                if anm_resp.hovered() {
                    pal.tonal_hover
                } else {
                    pal.tonal_fill
                },
                Stroke::new(
                    1.2,
                    if anm_open || anm_resp.hovered() {
                        TIMEWARP_RING
                    } else {
                        pal.hairline
                    },
                ),
            );
            ui.painter().text(
                anomaly_r.center(),
                Align2::CENTER_CENTER,
                t("A", "А"),
                mono(9.5),
                if anm_open {
                    TIMEWARP_RING
                } else {
                    pal.text_muted
                },
            );
            if anm_resp.hovered() {
                anm_resp.clone().on_hover_text(t(
                    "Click to choose Anomaly",
                    "Нажмите, чтобы выбрать аномалию",
                ));
            }
        }
        if anm_resp.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        if anm_resp.clicked() {
            self.rail_mode = if self.rail_mode == RightRailMode::Anomalies {
                RightRailMode::Minions(Side::Friendly)
            } else {
                RightRailMode::Anomalies
            };
            self.rail_search.clear();
        }

        // Damage Cap tonal pill
        let cap_resp = ui.interact(
            cap_rect,
            ui.make_persistent_id("sim_midline_cap"),
            Sense::click(),
        );
        ui.painter().rect_filled(
            cap_rect,
            CornerRadius::same(4),
            if cap_resp.hovered() {
                pal.tonal_hover
            } else {
                pal.tonal_fill
            },
        );
        if cap_resp.hovered() {
            ui.painter().rect_stroke(
                cap_rect,
                CornerRadius::same(4),
                Stroke::new(1.0, pal.hairline),
                StrokeKind::Inside,
            );
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        ui.painter().text(
            cap_rect.center(),
            Align2::CENTER_CENTER,
            cap_label,
            mono(10.0),
            pal.text_secondary,
        );
        if cap_resp.clicked() {
            self.damage_cap = match self.damage_cap {
                15 => 10,
                10 => 0,
                _ => 15,
            };
            edit_mode = EditTrigger::Immediate;
        }
        cap_resp.on_hover_text(t(
            "Click to cycle Damage Cap (15 -> 10 -> Uncapped)",
            "Нажмите для переключения капа урона (15 -> 10 -> Без капа)",
        ));

        edit_mode
    }

    #[allow(clippy::too_many_arguments)]
    fn show_board_row(
        &mut self,
        ui: &mut egui::Ui,
        side: Side,
        token_w: f32,
        token_h: f32,
        slot_gap: f32,
        board_keep_rect: Rect,
        opponent_opacity: f32,
        assets: &mut SharedAssets,
        sim_tx: &Sender<SimJob>,
        sim_gen: &AtomicU64,
        pal: Palette,
    ) -> (EditTrigger, Option<(Minion, Rect, bool)>, bool) {
        if side == Side::Opponent && opponent_opacity < 0.99 {
            ui.multiply_opacity(opponent_opacity);
        }
        let active_replay = self.replay_steps.as_ref().and_then(|steps| {
            steps
                .get(self.replay_step_idx.min(steps.len().saturating_sub(1)))
                .cloned()
        });
        let avail_w = ui.available_width().max(200.0);
        let gap = slot_gap;
        let step = token_w + gap;
        let full_row_w = (7.0 * token_w) + (6.0 * gap);

        if let Some(step_data) = active_replay {
            let (units, orig_board, side_idx) = match side {
                Side::Opponent => (&step_data.opponent, &self.opponent, 1_u8),
                Side::Friendly => (&step_data.friendly, &self.friendly, 0_u8),
            };
            let reserve_bottom = 2.0_f32;
            let (strip_rect, _) = ui
                .allocate_exact_size(Vec2::new(avail_w, token_h + reserve_bottom), Sense::hover());
            let start_x = strip_rect.center().x - full_row_w * 0.5;
            let slot_center_y = strip_rect.top() + token_h * 0.5;
            for slot in 0..bg_sim_core::MAX_BOARD_SIZE {
                let r = Rect::from_center_size(
                    Pos2::new(start_x + token_w * 0.5 + slot as f32 * step, slot_center_y),
                    Vec2::new(token_w, token_h),
                );
                SharedAssets::paint_etched_oval_socket(ui.painter(), r, pal, false, None);
            }
            let ctx = ui.ctx().clone();
            let mut hovered_preview: Option<(Rect, Minion)> = None;
            for (idx, unit) in units.iter().take(bg_sim_core::MAX_BOARD_SIZE).enumerate() {
                let cx = start_x + token_w * 0.5 + idx as f32 * step;
                let token_rect = Rect::from_center_size(
                    Pos2::new(cx, slot_center_y),
                    Vec2::new(token_w, token_h),
                );
                let display_minion = replay_unit_to_minion(idx, unit, orig_board);
                assets.paint_sim_minion_token_in_rect(ui, token_rect, &display_minion, false);
                if unit.shield_hits > 1 {
                    let center = token_rect.min + Vec2::new(token_w * 0.24, token_h * 0.25);
                    let painter = ui.painter();
                    painter.circle_filled(center, 7.0, Color32::from_rgb(0x4d, 0x38, 0x13));
                    painter.text(
                        center,
                        Align2::CENTER_CENTER,
                        unit.shield_hits,
                        mono(10.0),
                        Color32::from_rgb(0xff, 0xe0, 0x66),
                    );
                }
                if step_data.active_attacker == Some((side_idx, idx)) {
                    SharedAssets::paint_token_highlight_ring(
                        ui.painter(),
                        token_rect,
                        pal.accent_coral,
                    );
                }
                if step_data.active_defender == Some((side_idx, idx)) {
                    SharedAssets::paint_token_highlight_ring(
                        ui.painter(),
                        token_rect,
                        pal.semantic_loss,
                    );
                }
                if display_minion.card_id.is_some() && ui.rect_contains_pointer(token_rect) {
                    hovered_preview = Some((token_rect, display_minion));
                }
            }
            if let Some((rect, minion)) = hovered_preview {
                assets.show_card_preview_tooltip_with_build(&ctx, rect, &minion, None);
            }
            return (EditTrigger::None, None, false);
        }

        let mut edit_mode = EditTrigger::None;
        let mut empty_socket_clicked = false;
        let board_len = match side {
            Side::Opponent => self.opponent.len(),
            Side::Friendly => self.friendly.len(),
        };
        let reserve_bottom =
            if side == Side::Friendly && (self.drag.is_some() || self.slot_deltas.is_some()) {
                16.0
            } else {
                2.0
            };
        let (strip_rect, _) =
            ui.allocate_exact_size(Vec2::new(avail_w, token_h + reserve_bottom), Sense::hover());

        let start_x = strip_rect.center().x - full_row_w * 0.5;
        let slot_center_x = |slot: usize| -> f32 { start_x + token_w * 0.5 + (slot as f32) * step };
        let slot_center_y = strip_rect.top() + token_h * 0.5;
        let ctx = ui.ctx().clone();

        // Update active board-minion drag or commit reorder / off-board delete
        let mut active_drag_on_side: Option<BoardDragState> = None;
        let mut dragging_off_board = false;
        if let Some(mut drag) = self.drag
            && drag.side == side
        {
            if drag.src_idx >= board_len {
                self.drag = None;
                self.slot_deltas = None;
                self.pending_slot_sweep_gen = None;
            } else {
                if let Some(ptr) =
                    ctx.input(|i| i.pointer.interact_pos().or(i.pointer.latest_pos()))
                {
                    drag.last_pointer = ptr;
                }
                dragging_off_board = !board_keep_rect.contains(drag.last_pointer);
                let dragged_center_x = drag.last_pointer.x - drag.grab_offset.x;
                let rel = (dragged_center_x - (start_x + token_w * 0.5)) / step;
                let prev_dst = drag.dst_idx;
                drag.dst_idx = if dragging_off_board {
                    drag.src_idx
                } else {
                    (rel.round() as isize).clamp(0, board_len.saturating_sub(1) as isize) as usize
                };

                if !ctx.input(|i| i.pointer.primary_down()) {
                    if dragging_off_board {
                        if self.apply_board_remove(side, drag.src_idx) {
                            edit_mode = EditTrigger::Immediate;
                        }
                    } else {
                        ctx.animate_value_with_time(
                            Id::new(("cinder_sim_tok_x", drag.token_id)),
                            dragged_center_x,
                            0.0,
                        );
                        if drag.dst_idx != drag.src_idx {
                            let board = match side {
                                Side::Opponent => &mut self.opponent,
                                Side::Friendly => &mut self.friendly,
                            };
                            let item = board.remove(drag.src_idx);
                            board.insert(drag.dst_idx, item);
                            reindex_positions(board);
                            edit_mode = EditTrigger::Immediate;
                        } else if self.pending_refine_at.take().is_some() {
                            edit_mode = EditTrigger::TransientPreview;
                        }
                    }
                    self.drag = None;
                    self.slot_deltas = None;
                    self.pending_slot_sweep_gen = None;
                } else {
                    ctx.animate_value_with_time(
                        Id::new(("cinder_sim_tok_x", drag.token_id)),
                        dragged_center_x,
                        0.0,
                    );
                    if drag.dst_idx != prev_dst {
                        edit_mode = edit_mode.merge(EditTrigger::TransientPreview);
                    }
                    self.drag = Some(drag);
                    active_drag_on_side = Some(drag);
                }
            }
        }

        // Process sequential Optimize Order animation
        if side == Side::Friendly && self.order_anim.is_some() {
            while self.order_anim.as_ref().is_some_and(|a| {
                let step_dur = if a.remaining.is_empty() {
                    ORDER_MOVE_SECS
                } else {
                    ORDER_MOVE_SECS + ORDER_MOVE_PAUSE_SECS
                };
                a.started_at.elapsed().as_secs_f32() >= step_dur
            }) {
                let step_info = self.order_anim.as_ref().unwrap().current;
                if step_info.src_idx < self.friendly.len()
                    && step_info.dst_idx < self.friendly.len()
                    && self.friendly[step_info.src_idx].id == step_info.token_id
                {
                    let item = self.friendly.remove(step_info.src_idx);
                    self.friendly.insert(step_info.dst_idx, item);
                    reindex_positions(&mut self.friendly);
                    ctx.animate_value_with_time(
                        Id::new(("cinder_sim_tok_x", step_info.token_id)),
                        slot_center_x(step_info.dst_idx),
                        0.0,
                    );
                }
                let anim = self.order_anim.as_mut().unwrap();
                if let Some(next_step) = anim.remaining.pop_front() {
                    anim.current = next_step;
                    anim.started_at = Instant::now();
                } else {
                    self.order_anim = None;
                }
            }
        }
        let active_order_anim = if side == Side::Friendly {
            self.order_anim.as_ref().map(|a| (a.current, a.started_at))
        } else {
            None
        };

        // Check active Gallery -> Tabletop DragAndDrop payload hover & drop
        let dnd_payload = egui::DragAndDrop::payload::<GalleryDragPayload>(&ctx);
        let mut dnd_insert_idx: Option<usize> = None;
        let mut dnd_replace_idx: Option<usize> = None;
        let dnd_hit_rect = Rect::from_min_max(
            Pos2::new(start_x - 16.0, strip_rect.top() - 8.0),
            Pos2::new(start_x + full_row_w + 16.0, strip_rect.bottom() + 8.0),
        );
        if dnd_payload.is_some()
            && self.drag.is_none()
            && active_order_anim.is_none()
            && let Some(ptr) = ctx.input(|i| i.pointer.interact_pos().or(i.pointer.latest_pos()))
            && dnd_hit_rect.contains(ptr)
        {
            let over_minion =
                (0..board_len).find(|&idx| (ptr.x - slot_center_x(idx)).abs() <= token_w * 0.34);
            if let Some(idx) = over_minion {
                dnd_replace_idx = Some(idx);
            } else if board_len < bg_sim_core::MAX_BOARD_SIZE {
                let raw_ins = ((ptr.x - start_x) / step).round() as isize;
                dnd_insert_idx = Some(raw_ins.clamp(0, board_len as isize) as usize);
            } else if board_len > 0 {
                let nearest = (0..board_len)
                    .min_by(|&a, &b| {
                        (ptr.x - slot_center_x(a))
                            .abs()
                            .total_cmp(&(ptr.x - slot_center_x(b)).abs())
                    })
                    .unwrap_or(0);
                dnd_replace_idx = Some(nearest);
            }

            if !ctx.input(|i| i.pointer.primary_down())
                && let Some(payload) = egui::DragAndDrop::take_payload::<GalleryDragPayload>(&ctx)
            {
                let golden = ctx.input(|i| i.modifiers.shift);
                if let Some(rep_idx) = dnd_replace_idx {
                    if self.apply_gallery_replace(side, rep_idx, &payload, golden, assets.cards()) {
                        edit_mode = EditTrigger::Immediate;
                    }
                    dnd_replace_idx = None;
                } else if let Some(ins_idx) = dnd_insert_idx {
                    if self.apply_gallery_insert(side, ins_idx, &payload, golden, assets.cards()) {
                        edit_mode = EditTrigger::Immediate;
                    }
                    dnd_insert_idx = None;
                }
            }
        }

        // Paint 7 etched oval sockets (Start-of-Combat ghost minions interleave immediately right of
        // their owner / at observed post-SoC position; remaining slots show subtle `+` hint & switch rail side on click)
        let show_ghosts =
            dnd_payload.is_none() && self.drag.is_none() && active_order_anim.is_none();
        let soc_ghosts = if show_ghosts {
            self.active_soc_ghosts(side)
        } else {
            Vec::new()
        };
        let (tabletop_slots, real_visual_slot) = build_tabletop_slots(board_len, &soc_ghosts);
        let dark_mode = ctx.style().visuals.dark_mode;
        let ghost_highlight_col = if dark_mode {
            Color32::from_rgb(0x78, 0xCE, 0xFF)
        } else {
            Color32::from_rgb(0x24, 0x72, 0xA8)
        };
        let mut hovered_ghost: Option<(Rect, SocGhostMinion)> = None;
        let mut linked_source_slot: Option<usize> = None;

        for (slot, &slot_kind) in tabletop_slots.iter().enumerate() {
            let slot_rect = Rect::from_center_size(
                Pos2::new(slot_center_x(slot), slot_center_y),
                Vec2::new(token_w, token_h),
            );
            let ghost = match slot_kind {
                TabletopSlot::Ghost(g_idx) => soc_ghosts.get(g_idx),
                _ => None,
            };
            let is_empty = matches!(slot_kind, TabletopSlot::Empty);
            let show_plus = is_empty && dnd_insert_idx != Some(slot);
            let hl = if dnd_insert_idx == Some(slot) {
                Some(GREATER_RING)
            } else {
                None
            };
            SharedAssets::paint_etched_oval_socket(ui.painter(), slot_rect, pal, show_plus, hl);
            if let Some(g) = ghost {
                assets.paint_sim_minion_token_in_rect(ui, slot_rect, &g.minion, true);
                SharedAssets::paint_ghost_token_ring(ui.painter(), slot_rect, dark_mode);
                let tag_rect = Rect::from_center_size(
                    Pos2::new(slot_rect.center().x, slot_rect.bottom() - 6.0),
                    Vec2::new(34.0, 13.0),
                );
                ui.painter().rect(
                    tag_rect,
                    CornerRadius::same(3),
                    pal.dock_bg,
                    Stroke::new(1.0, ghost_highlight_col),
                    StrokeKind::Inside,
                );
                ui.painter().text(
                    tag_rect.center(),
                    Align2::CENTER_CENTER,
                    "SoC",
                    mono(8.5),
                    ghost_highlight_col,
                );
            }
            if show_ghosts && (ghost.is_some() || is_empty) {
                let empty_resp = ui.interact(
                    slot_rect,
                    ui.make_persistent_id(("sim_empty_socket", side as u8, slot)),
                    Sense::click(),
                );
                if empty_resp.hovered() {
                    if let Some(g) = ghost {
                        hovered_ghost = Some((slot_rect, g.clone()));
                        linked_source_slot = g.source_slot;
                    } else {
                        SharedAssets::paint_etched_oval_socket(
                            ui.painter(),
                            slot_rect,
                            pal,
                            true,
                            Some(pal.text_secondary),
                        );
                    }
                    if board_len < bg_sim_core::MAX_BOARD_SIZE {
                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                    }
                }
                if empty_resp.clicked() && board_len < bg_sim_core::MAX_BOARD_SIZE {
                    self.rail_mode = RightRailMode::Minions(side);
                    empty_socket_clicked = true;
                }
            }
        }

        // Paint insertion gap / marker during reorder OR Gallery insert
        if let Some(dst_idx) = active_drag_on_side
            .filter(|_| !dragging_off_board)
            .map(|d| d.dst_idx)
            .or_else(|| active_order_anim.map(|(s, _)| s.dst_idx))
            .or(dnd_insert_idx)
        {
            let gap_center = Pos2::new(slot_center_x(dst_idx), slot_center_y);
            let gap_rect =
                Rect::from_center_size(gap_center, Vec2::new(token_w * 0.72, token_h * 0.76));
            let marker_col = if dnd_insert_idx.is_some() {
                GREATER_RING
            } else {
                pal.gap_hairline
            };
            let cx = gap_center.x.floor() + 0.5;
            ui.painter().line_segment(
                [
                    Pos2::new(cx, gap_rect.top() + 8.0),
                    Pos2::new(cx, gap_rect.bottom() - 8.0),
                ],
                Stroke::new(2.0, marker_col),
            );
        }

        let any_drag_active =
            self.drag.is_some() || active_order_anim.is_some() || dnd_payload.is_some();
        let mut clicked_id: Option<u64> = None;
        let mut started_drag: Option<BoardDragState> = None;
        let mut hovered_preview: Option<(Rect, Minion)> = None;
        let mut lifted_draw: Option<(Minion, Rect, bool)> = None;
        let mut recorded_slot_rects = vec![Rect::NOTHING; board_len];

        let board = match side {
            Side::Opponent => &self.opponent,
            Side::Friendly => &self.friendly,
        };

        for (idx, item) in board.iter().enumerate() {
            if let Some(drag) = active_drag_on_side
                && drag.token_id == item.id
            {
                let lifted_center = drag.last_pointer - drag.grab_offset;
                let lifted_rect = Rect::from_center_size(
                    lifted_center,
                    Vec2::new(token_w * 1.08, token_h * 1.08),
                );
                lifted_draw = Some((item.minion.clone(), lifted_rect, dragging_off_board));
                continue;
            }
            if let Some((step_info, started_at)) = active_order_anim
                && step_info.token_id == item.id
                && step_info.src_idx < board_len
                && step_info.dst_idx < board_len
            {
                let t = (started_at.elapsed().as_secs_f32() / ORDER_MOVE_SECS).clamp(0.0, 1.0);
                let u = t * t * (3.0 - 2.0 * t);
                let arc = (std::f32::consts::PI * t).sin();
                let src_x = slot_center_x(step_info.src_idx);
                let dst_x = slot_center_x(step_info.dst_idx);
                let x = src_x + (dst_x - src_x) * u;
                let y = slot_center_y - 18.0 * arc;
                let scale = 1.0 + 0.08 * arc;
                let lifted_rect = Rect::from_center_size(
                    Pos2::new(x, y),
                    Vec2::new(token_w * scale, token_h * scale),
                );
                ctx.animate_value_with_time(Id::new(("cinder_sim_tok_x", item.id)), x, 0.0);
                lifted_draw = Some((item.minion.clone(), lifted_rect, false));
                continue;
            }

            let visual_slot =
                if let Some(drag) = active_drag_on_side.filter(|_| !dragging_off_board) {
                    index_after_opening_gap(idx, drag.src_idx, drag.dst_idx)
                } else if let Some((step_info, _)) = active_order_anim {
                    index_after_opening_gap(idx, step_info.src_idx, step_info.dst_idx)
                } else if let Some(ins_idx) = dnd_insert_idx {
                    index_after_inserting_gap(idx, ins_idx)
                } else {
                    real_visual_slot.get(idx).copied().unwrap_or(idx)
                };

            let target_x = slot_center_x(visual_slot);
            let focused = ctx.input(|i| i.focused);
            let part_secs = if !focused {
                0.0
            } else if active_order_anim.is_some() {
                ORDER_PART_SECS
            } else {
                ANIM_DURATION_SECS
            };
            let anim_x = ctx.animate_value_with_time(
                Id::new(("cinder_sim_tok_x", item.id)),
                target_x,
                part_secs,
            );
            let token_rect = Rect::from_center_size(
                Pos2::new(anim_x, slot_center_y),
                Vec2::new(token_w, token_h),
            );
            if idx < recorded_slot_rects.len() {
                recorded_slot_rects[idx] = token_rect;
            }
            let is_selected = self.selected == Some((side, item.id));

            let resp = ui.interact(
                token_rect,
                Id::new(("cinder_sim_tok_hit", side as u8, item.id)),
                Sense::click_and_drag(),
            );
            if let Some(cid) = item.minion.card_id.as_deref() {
                attach_card_link_context_menu(&resp, cid, item.minion.golden == Some(true), assets);
            }

            assets.paint_sim_minion_token_in_rect(ui, token_rect, &item.minion, false);
            if dnd_replace_idx == Some(idx) {
                SharedAssets::paint_token_highlight_ring(ui.painter(), token_rect, GREATER_RING);
                let rep_badge = Rect::from_center_size(
                    Pos2::new(token_rect.center().x, token_rect.bottom() - 4.0),
                    Vec2::new(56.0, 16.0),
                );
                ui.painter()
                    .rect_filled(rep_badge, CornerRadius::same(4), GREATER_RING);
                ui.painter().text(
                    rep_badge.center(),
                    Align2::CENTER_CENTER,
                    t("Replace", "Заменить"),
                    sans_bold(9.5),
                    Color32::BLACK,
                );
            } else if linked_source_slot == Some(idx) {
                SharedAssets::paint_token_highlight_ring(
                    ui.painter(),
                    token_rect,
                    ghost_highlight_col,
                );
            } else if is_selected {
                SharedAssets::paint_token_selection_ring(ui.painter(), token_rect, dark_mode);
            }

            if !any_drag_active {
                if resp.hovered() {
                    ui.ctx().set_cursor_icon(CursorIcon::Grab);
                    hovered_preview = Some((token_rect, item.minion.clone()));
                }
                if resp.clicked() {
                    clicked_id = Some(item.id);
                }
                if resp.drag_started() {
                    let pointer = ctx
                        .input(|i| i.pointer.interact_pos().or(i.pointer.latest_pos()))
                        .unwrap_or(token_rect.center());
                    started_drag = Some(BoardDragState {
                        side,
                        src_idx: idx,
                        dst_idx: idx,
                        token_id: item.id,
                        grab_offset: pointer - token_rect.center(),
                        last_pointer: pointer,
                    });
                }
            }
        }

        match side {
            Side::Opponent => self.last_opponent_slot_rects = recorded_slot_rects,
            Side::Friendly => self.last_friendly_slot_rects = recorded_slot_rects,
        }

        // Slot-Delta badges beneath Friendly slots while dragging
        if let Some(drag) = active_drag_on_side
            && !dragging_off_board
            && side == Side::Friendly
            && let Some((_, src_idx, deltas)) = &self.slot_deltas
            && *src_idx == drag.src_idx
        {
            let pill_y = strip_rect.top() + token_h + 10.0;
            let p = ui.painter();
            for (slot, &delta) in deltas.iter().enumerate().take(board_len) {
                let (txt, color) = format_slot_delta_pill(slot, drag.src_idx, delta, pal);
                let pill_rect = Rect::from_center_size(
                    Pos2::new(slot_center_x(slot), pill_y),
                    Vec2::new(56.0, 15.0),
                );
                p.rect_filled(pill_rect, CornerRadius::same(3), pal.dock_bg);
                if slot == drag.dst_idx {
                    p.rect_stroke(
                        pill_rect,
                        CornerRadius::same(3),
                        Stroke::new(1.0, color),
                        StrokeKind::Inside,
                    );
                }
                p.text(
                    pill_rect.center(),
                    Align2::CENTER_CENTER,
                    txt,
                    mono(9.5),
                    color,
                );
            }
        }

        if !any_drag_active && started_drag.is_none() {
            if let Some((rect, minion)) = hovered_preview {
                assets.show_card_preview_tooltip_with_build(&ctx, rect, &minion, None);
            } else if let Some((rect, ghost)) = hovered_ghost {
                let note = ghost.tooltip_note();
                assets.show_card_preview_tooltip_with_note(
                    &ctx,
                    rect,
                    &ghost.minion,
                    None,
                    Some(&note),
                );
            }
        }

        if let Some(drag) = started_drag {
            self.drag = Some(drag);
            self.slot_deltas = None;
            self.pending_slot_sweep_gen = None;
            if side == Side::Friendly && self.friendly.len() >= 2 && !self.opponent.is_empty() {
                let sweep_gen = sim_gen.load(Ordering::Acquire);
                let (scenario, start_mode) = self.build_scenario_and_mode(assets.cards());
                self.pending_slot_sweep_gen = Some(sweep_gen);
                self.last_active_at = Some(Instant::now());
                let _ = sim_tx.send(SimJob::SlotDeltaSweep {
                    generation: sweep_gen,
                    scenario,
                    start_mode,
                    src_idx: drag.src_idx,
                });
            }
            if let Some(item) = match side {
                Side::Opponent => self.opponent.get(drag.src_idx),
                Side::Friendly => self.friendly.get(drag.src_idx),
            } {
                let lifted_center = drag.last_pointer - drag.grab_offset;
                let lifted_rect = Rect::from_center_size(
                    lifted_center,
                    Vec2::new(token_w * 1.08, token_h * 1.08),
                );
                lifted_draw = Some((item.minion.clone(), lifted_rect, false));
            }
        } else if let Some(id) = clicked_id {
            self.selected = if self.selected == Some((side, id)) {
                None
            } else {
                Some((side, id))
            };
            if self.selected.is_some() {
                self.dock_show_replay = false;
            }
        }

        (edit_mode, lifted_draw, empty_socket_clicked)
    }

    fn show_bottom_dock(
        &mut self,
        ui: &mut egui::Ui,
        dock_rect: Rect,
        assets: &mut SharedAssets,
        sim_tx: &Sender<SimJob>,
        pal: Palette,
    ) -> EditTrigger {
        let mut edit_mode = EditTrigger::None;
        ui.painter().rect(
            dock_rect,
            CornerRadius::same(8),
            pal.dock_bg,
            Stroke::new(1.0, pal.hairline),
            StrokeKind::Inside,
        );
        let inner = dock_rect.shrink2(Vec2::new(12.0, 8.0));
        ui.scope_builder(UiBuilder::new().max_rect(inner), |ui| {
            let show_editor =
                self.replay_steps.is_none() && !self.dock_show_replay && self.selected.is_some();
            if show_editor && let Some((side, sel_id)) = self.selected {
                let idx_opt = match side {
                    Side::Opponent => self.opponent.iter().position(|m| m.id == sel_id),
                    Side::Friendly => self.friendly.iter().position(|m| m.id == sel_id),
                };
                if let Some(idx) = idx_opt {
                    edit_mode = self.show_dock_minion_editor(ui, side, idx, assets, pal);
                    return;
                }
                self.selected = None;
            }
            self.show_dock_replay_bar(ui, assets.cards(), sim_tx, pal);
        });
        edit_mode
    }

    fn show_dock_minion_editor(
        &mut self,
        ui: &mut egui::Ui,
        side: Side,
        idx: usize,
        assets: &mut SharedAssets,
        pal: Palette,
    ) -> EditTrigger {
        let mut edit_mode = EditTrigger::None;
        let board_len = match side {
            Side::Opponent => self.opponent.len(),
            Side::Friendly => self.friendly.len(),
        };
        let preview_minion = match side {
            Side::Opponent => self.opponent[idx].minion.clone(),
            Side::Friendly => self.friendly[idx].minion.clone(),
        };
        let card_name = preview_minion
            .card_id
            .as_deref()
            .map(|id| assets.card_name(id))
            .unwrap_or_else(|| t("Minion", "Существо").to_owned());
        let blizz_url = preview_minion
            .card_id
            .as_deref()
            .and_then(|cid| assets.card_blizzard_url(cid));
        let is_gold = preview_minion.golden == Some(true)
            || preview_minion
                .card_id
                .as_deref()
                .is_some_and(|cid| cid.ends_with("_G"));
        let active_kws = preview_minion.keywords.clone();

        let mut toggle_golden = false;
        let mut toggle_kw: Option<&'static str> = None;
        let mut duplicate = false;
        let mut remove = false;
        let mut dismiss_editor = false;

        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let (thumb_rect, thumb_resp) =
                ui.allocate_exact_size(Vec2::splat(36.0), Sense::click());
            assets.paint_minion_portrait_thumb(ui, thumb_rect, &preview_minion, pal);
            if let Some(cid) = preview_minion.card_id.as_deref() {
                attach_card_link_context_menu(&thumb_resp, cid, is_gold, assets);
            }
            if thumb_resp.hovered() {
                assets.show_card_preview_tooltip_with_build(
                    ui.ctx(),
                    thumb_rect,
                    &preview_minion,
                    None,
                );
            }

            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.set_max_width(136.0);
                let ru = current_lang() == Language::Ru;
                ui.label(
                    egui::RichText::new(if ru {
                        format!(
                            "{} · Слот {}",
                            if side == Side::Friendly {
                                "ВЫ"
                            } else {
                                "СОП"
                            },
                            idx + 1
                        )
                    } else {
                        format!(
                            "{} · Slot {}",
                            if side == Side::Friendly { "YOU" } else { "OPP" },
                            idx + 1
                        )
                    })
                    .font(mono(9.5))
                    .color(if side == Side::Friendly {
                        pal.accent_coral
                    } else {
                        pal.text_secondary
                    }),
                );
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(&card_name)
                            .font(sans_bold(TYPE_BODY))
                            .color(pal.text_primary),
                    )
                    .truncate(),
                );
            });

            // Tonal ATK & HP scrubbers
            {
                let minion = match side {
                    Side::Opponent => &mut self.opponent[idx].minion,
                    Side::Friendly => &mut self.friendly[idx].minion,
                };
                let mut atk = minion.attack.unwrap_or(1);
                let mut hp = minion.health.unwrap_or(1);
                let mut atk_changed = false;
                let mut hp_changed = false;
                egui::Frame::new()
                    .fill(pal.tonal_fill)
                    .corner_radius(CornerRadius::same(4))
                    .inner_margin(egui::Margin::symmetric(6, 3))
                    .show(ui, |ui| {
                        atk_changed = ui
                            .add_sized(
                                Vec2::new(66.0, 20.0),
                                egui::DragValue::new(&mut atk)
                                    .range(0..=99_999)
                                    .prefix(t("ATK ", "АТК "))
                                    .speed(1.0),
                            )
                            .changed();
                    });
                egui::Frame::new()
                    .fill(pal.tonal_fill)
                    .corner_radius(CornerRadius::same(4))
                    .inner_margin(egui::Margin::symmetric(6, 3))
                    .show(ui, |ui| {
                        hp_changed = ui
                            .add_sized(
                                Vec2::new(66.0, 20.0),
                                egui::DragValue::new(&mut hp)
                                    .range(1..=99_999)
                                    .prefix(t("HP ", "ОЗ "))
                                    .speed(1.0),
                            )
                            .changed();
                    });
                if atk_changed || hp_changed {
                    minion.attack = Some(atk);
                    minion.health = Some(hp);
                    edit_mode = edit_mode.merge(EditTrigger::Scrub);
                }
            }

            // Compact inline tonal keyword pills
            ui.spacing_mut().item_spacing.x = 4.0;
            if tonal_toggle_pill(
                ui,
                t("Golden", "Золот."),
                is_gold,
                pal.gold_fill,
                pal.gold_accent,
                pal,
            )
            .clicked()
            {
                toggle_golden = true;
            }
            for (kw, en_lbl, ru_lbl) in EDIT_KEYWORDS {
                let active = active_kws.iter().any(|k| k == kw);
                let short_lbl = if current_lang() == Language::Ru {
                    ru_lbl
                } else {
                    en_lbl
                };
                if tonal_toggle_pill(ui, short_lbl, active, pal.coral_fill, pal.accent_coral, pal)
                    .clicked()
                {
                    toggle_kw = Some(kw);
                }
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if tonal_action(ui, "×", false, true, pal)
                    .on_hover_text(t("Close editor (Esc)", "Закрыть редактор (Esc)"))
                    .clicked()
                {
                    dismiss_editor = true;
                }
                if tonal_action(ui, t("Del", "Удал."), false, true, pal).clicked() {
                    remove = true;
                }
                if tonal_action(
                    ui,
                    t("Dup", "Копия"),
                    false,
                    board_len < bg_sim_core::MAX_BOARD_SIZE,
                    pal,
                )
                .clicked()
                {
                    duplicate = true;
                }
                if let Some(url) = blizz_url.clone()
                    && tonal_action(ui, "Blizzard ↗", false, true, pal)
                        .on_hover_text(t(
                            "Open on Blizzard Battlegrounds",
                            "Открыть на сайте Blizzard",
                        ))
                        .clicked()
                {
                    ui.ctx().open_url(egui::OpenUrl::new_tab(url));
                }
            });
        });

        if toggle_golden {
            let minion = match side {
                Side::Opponent => &mut self.opponent[idx].minion,
                Side::Friendly => &mut self.friendly[idx].minion,
            };
            let new_gold = !is_gold;
            minion.golden = Some(new_gold);
            if let Some(cid) = minion.card_id.as_deref() {
                minion.card_id = Some(toggle_golden_card_id(cid, new_gold, assets.cards()));
            }
            edit_mode = EditTrigger::Immediate;
        } else if let Some(kw) = toggle_kw {
            let minion = match side {
                Side::Opponent => &mut self.opponent[idx].minion,
                Side::Friendly => &mut self.friendly[idx].minion,
            };
            if minion.keywords.iter().any(|k| k == kw) {
                minion.keywords.retain(|k| k != kw);
            } else {
                minion.keywords.push(kw.to_owned());
            }
            edit_mode = EditTrigger::Immediate;
        } else if duplicate {
            let new_id = self.alloc_token_id();
            let board = match side {
                Side::Opponent => &mut self.opponent,
                Side::Friendly => &mut self.friendly,
            };
            if board.len() < bg_sim_core::MAX_BOARD_SIZE {
                let mut cloned = board[idx].clone();
                cloned.id = new_id;
                let insert_at = idx + 1;
                board.insert(insert_at, cloned);
                reindex_positions(board);
                self.selected = Some((side, new_id));
                edit_mode = EditTrigger::Immediate;
            }
        } else if remove && self.apply_board_remove(side, idx) {
            edit_mode = EditTrigger::Immediate;
        } else if dismiss_editor {
            self.selected = None;
        }

        edit_mode
    }

    fn show_dock_replay_bar(
        &mut self,
        ui: &mut egui::Ui,
        cards: &[Card],
        sim_tx: &Sender<SimJob>,
        pal: Palette,
    ) {
        let Some(summary) = self.summary.clone() else {
            ui.horizontal_centered(|ui| {
                ui.label(
                    egui::RichText::new(t(
                        "Select any minion to edit stats/keywords · Drag cards from the Tavern Library.",
                        "Выберите существо для правки статов/ключ. слов · Перетащите карты из библиотеки таверны.",
                    ))
                    .font(sans(TYPE_BODY))
                    .color(pal.text_muted),
                );
            });
            return;
        };

        let ru = current_lang() == Language::Ru;
        let replay_busy = self.pending_replay_req.is_some();
        let worst_label = match summary.worst_loss_dmg {
            Some(dmg) => {
                if ru {
                    format!("Худш. проигр. (-{} ОЗ)", dmg.unsigned_abs())
                } else {
                    format!("Worst Loss (-{} HP)", dmg.unsigned_abs())
                }
            }
            None => t("Worst Loss", "Худш. проигр.").to_owned(),
        };
        let best_label = match summary.best_win_dmg {
            Some(dmg) => {
                if ru {
                    format!("Лучш. победа (+{dmg} ур.)")
                } else {
                    format!("Best Win (+{dmg} dmg)")
                }
            }
            None => t("Best Win", "Лучш. победа").to_owned(),
        };
        let active_step_info = self.replay_steps.as_ref().and_then(|steps| {
            let total = steps.len();
            let idx = self.replay_step_idx.min(total.saturating_sub(1));
            steps.get(idx).map(|s| (idx, total, s.label.clone()))
        });

        let mut request_trial: Option<(u32, bool)> = None;
        let mut exit_replay = false;
        let mut back_to_editor = false;

        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.label(
                egui::RichText::new(t("REPLAY", "ПОВТОР"))
                    .font(mono(10.0))
                    .color(pal.text_muted),
            );
            let worst_active = self.replay_steps.is_some() && !self.replay_is_best_win;
            let best_active = self.replay_steps.is_some() && self.replay_is_best_win;

            let w_btn_label = if active_step_info.is_some() {
                t("Worst Loss", "Худш. проигр.")
            } else {
                &worst_label
            };
            if tonal_action(
                ui,
                w_btn_label,
                worst_active,
                summary.worst_seed.is_some() && !replay_busy,
                pal,
            )
            .clicked()
                && let Some(trial) = summary.worst_seed
            {
                request_trial = Some((trial, false));
            }

            let b_btn_label = if active_step_info.is_some() {
                t("Best Win", "Лучш. победа")
            } else {
                &best_label
            };
            if tonal_action(
                ui,
                b_btn_label,
                best_active,
                summary.best_win_seed.is_some() && !replay_busy,
                pal,
            )
            .clicked()
                && let Some(trial) = summary.best_win_seed
            {
                request_trial = Some((trial, true));
            }

            if replay_busy {
                ui.label(
                    egui::RichText::new(t("Replaying…", "Загрузка повтора…"))
                        .font(mono(TYPE_EYEBROW))
                        .color(pal.text_muted),
                );
            } else if let Some((idx, total, label)) = active_step_info {
                if tonal_action(ui, "<", false, idx > 0, pal).clicked() {
                    self.replay_step_idx = idx.saturating_sub(1);
                }
                ui.label(
                    egui::RichText::new(if ru {
                        format!("Шаг {} / {}", idx + 1, total)
                    } else {
                        format!("Step {} / {}", idx + 1, total)
                    })
                    .font(mono(TYPE_EYEBROW))
                    .color(pal.text_primary),
                );
                if tonal_action(ui, ">", false, idx + 1 < total, pal).clicked() {
                    self.replay_step_idx = (idx + 1).min(total - 1);
                }
                if text_action(
                    ui,
                    t("Exit Replay", "Выход из повтора"),
                    pal.accent_coral,
                    mono(TYPE_EYEBROW),
                )
                .clicked()
                {
                    exit_replay = true;
                }
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(label)
                            .font(mono(TYPE_EYEBROW))
                            .color(pal.text_secondary),
                    )
                    .truncate(),
                );
            } else if self.selected.is_some() {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if tonal_action(ui, t("Edit Selected", "Править выбр."), false, true, pal)
                        .clicked()
                    {
                        back_to_editor = true;
                    }
                });
            }
        });

        if exit_replay {
            self.replay_steps = None;
            self.replay_step_idx = 0;
            self.dock_show_replay = false;
        } else if back_to_editor {
            self.dock_show_replay = false;
        } else if let Some((trial_index, is_best_win)) = request_trial {
            self.order_anim = None;
            let (scenario, start_mode) = self.build_scenario_and_mode(cards);
            let request_id = self.alloc_request_id();
            let friendly_names = Self::board_names(&self.friendly, cards);
            let opponent_names = Self::board_names(&self.opponent, cards);
            self.last_active_at = Some(Instant::now());
            self.pending_replay_req = Some(request_id);
            let _ = sim_tx.send(SimJob::ReplaySteps {
                request_id,
                scenario,
                start_mode,
                seed: summary.seed,
                trial_index,
                is_best_win,
                friendly_names,
                opponent_names,
            });
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn show_right_rail_panel(
        &mut self,
        ui: &mut egui::Ui,
        rail_rect: Rect,
        screen_rect: Rect,
        show_solver_footer: bool,
        assets: &mut SharedAssets,
        pool: &[PoolCard],
        sim_tx: &Sender<SimJob>,
        sim_gen: &AtomicU64,
        pal: Palette,
    ) -> (EditTrigger, bool) {
        let mut edit_mode = EditTrigger::None;
        let mut close_clicked = false;
        ui.painter().rect(
            rail_rect,
            CornerRadius::same(8),
            pal.dock_bg,
            Stroke::new(1.0, pal.hairline),
            StrokeKind::Inside,
        );

        let solver_h = if !show_solver_footer {
            0.0_f32
        } else if (self.tech_popout_open && self.tech_suggestions.is_some())
            || self.pre_tech_friendly.is_some()
        {
            168.0_f32
        } else if self.optimize_result.is_some()
            || self.pre_opt_friendly.is_some()
            || self.error_message.is_some()
        {
            98.0_f32
        } else {
            54.0_f32
        };

        let header_h = 32.0_f32;
        let header_rect =
            Rect::from_min_size(rail_rect.min, Vec2::new(rail_rect.width(), header_h));
        let content_h = (rail_rect.height() - header_h - solver_h).max(140.0);
        let content_rect = Rect::from_min_size(
            Pos2::new(rail_rect.left(), header_rect.bottom()),
            Vec2::new(rail_rect.width(), content_h),
        );
        let solver_rect = Rect::from_min_max(
            Pos2::new(rail_rect.left(), content_rect.bottom()),
            rail_rect.max,
        );

        // 1. Right-Rail Header (mode title + side toggle or [← Minions] back chip)
        let inner = header_rect.shrink2(Vec2::new(10.0, 4.0));
        ui.scope_builder(UiBuilder::new().max_rect(inner), |ui| {
            ui.allocate_ui_with_layout(
                inner.size(),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    let title = match self.rail_mode {
                        RightRailMode::Minions(_) => t("TAVERN LIBRARY", "БИБЛИОТЕКА ТАВЕРНЫ"),
                        RightRailMode::Heroes(Side::Opponent) => {
                            t("OPPONENT HERO", "ГЕРОЙ СОПЕРНИКА")
                        }
                        RightRailMode::Heroes(Side::Friendly) => t("YOUR HERO", "ВАШ ГЕРОЙ"),
                        RightRailMode::Modifiers(Side::Opponent) => {
                            t("OPPONENT MODIFIERS", "МОДИФИКАТОРЫ СОПЕРНИКА")
                        }
                        RightRailMode::Modifiers(Side::Friendly) => {
                            t("YOUR MODIFIERS", "ВАШИ МОДИФИКАТОРЫ")
                        }
                        RightRailMode::HeroPowers(Side::Opponent) => {
                            t("OPPONENT HERO POWER", "СИЛА СОПЕРНИКА")
                        }
                        RightRailMode::HeroPowers(Side::Friendly) => {
                            t("YOUR HERO POWER", "ВАША СИЛА ГЕРОЯ")
                        }
                        RightRailMode::Anomalies => t("LOBBY ANOMALY", "АНОМАЛИЯ ЛОББИ"),
                    };
                    ui.label(
                        egui::RichText::new(title)
                            .font(mono(TYPE_EYEBROW))
                            .color(pal.text_secondary),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if !show_solver_footer
                            && tonal_action(ui, "×", false, true, pal)
                                .on_hover_text(t("Close Library", "Закрыть библиотеку"))
                                .clicked()
                        {
                            close_clicked = true;
                        }
                        match self.rail_mode {
                            RightRailMode::Minions(side) => {
                                let label = if side == Side::Friendly {
                                    t("You", "Вы")
                                } else {
                                    t("Opp", "Соп.")
                                };
                                if tonal_action(ui, label, side == Side::Friendly, true, pal)
                                    .on_hover_text(t(
                                        "Target board for double-click add",
                                        "Стол для добавления по двойному клику",
                                    ))
                                    .clicked()
                                {
                                    self.rail_mode = RightRailMode::Minions(match side {
                                        Side::Friendly => Side::Opponent,
                                        Side::Opponent => Side::Friendly,
                                    });
                                }
                            }
                            _ => {
                                if tonal_action(
                                    ui,
                                    t("<- Minions", "<- Существа"),
                                    false,
                                    true,
                                    pal,
                                )
                                .clicked()
                                {
                                    let back_side = match self.rail_mode {
                                        RightRailMode::Heroes(s)
                                        | RightRailMode::Modifiers(s)
                                        | RightRailMode::HeroPowers(s) => s,
                                        RightRailMode::Minions(s) => s,
                                        RightRailMode::Anomalies => Side::Friendly,
                                    };
                                    self.rail_mode = RightRailMode::Minions(back_side);
                                }
                            }
                        }
                    });
                },
            );
        });
        let hy = header_rect.bottom() - 0.5;
        ui.painter().line_segment(
            [
                Pos2::new(rail_rect.left(), hy),
                Pos2::new(rail_rect.right(), hy),
            ],
            Stroke::new(1.0, pal.hairline),
        );

        // 2. Right-Rail Body: Shared Tavern Gallery OR Hero/Modifier/HeroPower/Anomaly Picker
        let rail_mode = self.rail_mode;
        ui.scope_builder(
            UiBuilder::new().max_rect(content_rect),
            |ui| match rail_mode {
                RightRailMode::Minions(target_side) => {
                    let est_filter_h = if self.gallery_rail.filter_open {
                        132.0
                    } else {
                        88.0
                    };
                    let list_h = (content_rect.height() - 34.0 - 38.0 - est_filter_h).max(100.0);
                    let action = self.gallery_rail.show_tavern_gallery(
                        ui,
                        pool,
                        &mut assets.overlay,
                        TavernGalleryConfig {
                            interactive: true,
                            allow_replace_button: self.selected.is_some(),
                            show_search_box: true,
                            show_inline_tribe_chips: true,
                            show_tier7: true,
                            exclude_spells: true,
                            active_tribes: &[],
                            dark_mode: pal.is_dark(),
                            preview_bounds: screen_rect,
                            preview_anchor_left_x: rail_rect.left(),
                            list_height: list_h,
                        },
                    );
                    if let Some(cid) = action.replace_clicked_card
                        && let Some((sel_side, sel_id)) = self.selected
                        && let Some(slot_idx) = match sel_side {
                            Side::Opponent => self.opponent.iter().position(|m| m.id == sel_id),
                            Side::Friendly => self.friendly.iter().position(|m| m.id == sel_id),
                        }
                        && let Some(pcard) = pool.iter().find(|c| c.id == cid)
                    {
                        let payload = payload_from_pool_card(pcard);
                        let golden = ui.ctx().input(|i| i.modifiers.shift);
                        if self.apply_gallery_replace(
                            sel_side,
                            slot_idx,
                            &payload,
                            golden,
                            assets.cards(),
                        ) {
                            edit_mode = EditTrigger::Immediate;
                        }
                    } else if let Some(cid) = action.double_clicked_card
                        && let Some(pcard) = pool.iter().find(|c| c.id == cid)
                    {
                        let payload = payload_from_pool_card(pcard);
                        let golden = ui.ctx().input(|i| i.modifiers.shift);
                        let add_side = self.selected.map_or(target_side, |(s, _)| s);
                        let ins = match add_side {
                            Side::Opponent => self.opponent.len(),
                            Side::Friendly => self.friendly.len(),
                        };
                        if self.apply_gallery_insert(
                            add_side,
                            ins,
                            &payload,
                            golden,
                            assets.cards(),
                        ) {
                            edit_mode = EditTrigger::Immediate;
                        }
                    }
                }
                RightRailMode::Heroes(side) => {
                    edit_mode = edit_mode.merge(self.show_rail_hero_picker(ui, side, assets, pal));
                }
                RightRailMode::Modifiers(side) => {
                    edit_mode =
                        edit_mode.merge(self.show_rail_modifier_picker(ui, side, assets, pal));
                }
                RightRailMode::HeroPowers(side) => {
                    edit_mode =
                        edit_mode.merge(self.show_rail_hero_power_picker(ui, side, assets, pal));
                }
                RightRailMode::Anomalies => {
                    edit_mode = edit_mode.merge(self.show_rail_anomaly_picker(ui, assets, pal));
                }
            },
        );

        if show_solver_footer {
            // 3. Pinned Bottom Solver Bar (1px Top Hairline, standalone Sandbox only)
            let sy = solver_rect.top() + 0.5;
            ui.painter().line_segment(
                [
                    Pos2::new(rail_rect.left(), sy),
                    Pos2::new(rail_rect.right(), sy),
                ],
                Stroke::new(1.0, pal.hairline),
            );
            let solver_inner = solver_rect.shrink2(Vec2::new(10.0, 8.0));
            ui.scope_builder(UiBuilder::new().max_rect(solver_inner), |ui| {
                let opt_edit =
                    self.show_inspector_optimizer_tech_section(ui, assets, sim_tx, sim_gen, pal);
                edit_mode = edit_mode.merge(opt_edit);
            });
        }

        (edit_mode, close_clicked)
    }

    fn show_rail_search_box(&mut self, ui: &mut egui::Ui, hint: &str, pal: Palette) {
        let w = (ui.available_width() - 16.0).max(160.0);
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            egui::Frame::new()
                .fill(pal.tonal_fill)
                .corner_radius(CornerRadius::same(4))
                .inner_margin(egui::Margin::symmetric(8, 5))
                .show(ui, |ui| {
                    ui.set_width(w - 16.0);
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.rail_search)
                                .desired_width((w - 38.0).max(110.0))
                                .frame(false)
                                .text_color(pal.text_primary)
                                .font(sans(TYPE_BODY))
                                .hint_text(egui::RichText::new(hint).color(pal.text_muted)),
                        );
                        if !self.rail_search.is_empty()
                            && text_action(ui, "×", pal.text_muted, sans_bold(TYPE_BODY)).clicked()
                        {
                            self.rail_search.clear();
                        }
                    });
                });
        });
        ui.add_space(6.0);
    }

    fn show_rail_hero_picker(
        &mut self,
        ui: &mut egui::Ui,
        side: Side,
        assets: &mut SharedAssets,
        pal: Palette,
    ) -> EditTrigger {
        let mut edit_mode = EditTrigger::None;
        self.show_rail_search_box(
            ui,
            t(
                "Search Battlegrounds heroes…",
                "Поиск героев Полей сражений…",
            ),
            pal,
        );
        let q = self.rail_search.trim().to_lowercase();
        let heroes = filter_hero_cards(assets.cards(), &q);
        let list_h = (ui.available_height() - 4.0).max(80.0);
        let mut picked: Option<(String, String)> = None;

        egui::ScrollArea::vertical()
            .id_salt("cinder_sim_hero_picker")
            .max_height(list_h)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for (cid, name) in heroes {
                    let row_w = ui.available_width();
                    let (row_r, row_resp) =
                        ui.allocate_exact_size(Vec2::new(row_w, 34.0), Sense::click());
                    attach_card_link_context_menu(&row_resp, &cid, false, assets);
                    if ui.is_rect_visible(row_r) {
                        if row_resp.hovered() {
                            ui.painter()
                                .rect_filled(row_r, CornerRadius::ZERO, pal.tonal_hover);
                        }
                        let port_r = Rect::from_min_size(
                            Pos2::new(row_r.left() + 8.0, row_r.center().y - 13.0),
                            Vec2::new(22.0, 26.0),
                        );
                        assets.paint_hero_portrait(ui, port_r, &cid, pal);
                        ui.painter().text(
                            Pos2::new(port_r.right() + 8.0, row_r.center().y),
                            Align2::LEFT_CENTER,
                            &name,
                            sans(TYPE_BODY),
                            pal.text_primary,
                        );
                    }
                    if row_resp.hovered() {
                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                    }
                    if row_resp.clicked() {
                        picked = Some((cid, name));
                    }
                }
            });

        if let Some((cid, name)) = picked {
            match side {
                Side::Opponent => {
                    self.opponent_hero_card_id = cid;
                    self.opponent_hero = name;
                    self.opponent_is_ghost = false;
                }
                Side::Friendly => {
                    self.friendly_hero_card_id = cid;
                    self.friendly_hero = name;
                }
            }
            self.rail_mode = RightRailMode::Minions(side);
            edit_mode = EditTrigger::Immediate;
        }
        edit_mode
    }

    fn show_rail_modifier_picker(
        &mut self,
        ui: &mut egui::Ui,
        side: Side,
        assets: &mut SharedAssets,
        pal: Palette,
    ) -> EditTrigger {
        let mut edit_mode = EditTrigger::None;
        self.show_rail_search_box(
            ui,
            t(
                "Trinket, Quest Reward, Secret…",
                "Аксессуар, задача, секрет…",
            ),
            pal,
        );
        let q = self.rail_search.trim().to_lowercase();
        let entries = filter_modifier_cards(assets.cards(), &q);
        let active_list: Vec<String> = match side {
            Side::Opponent => self.opponent_modifiers.clone(),
            Side::Friendly => self.friendly_modifiers.clone(),
        };
        let list_h = (ui.available_height() - 4.0).max(80.0);
        let mut toggle_cid: Option<String> = None;

        egui::ScrollArea::vertical()
            .id_salt("cinder_sim_mod_picker")
            .max_height(list_h)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for (cid, name, cat) in entries {
                    if cat == "Anomaly" || cat == "Hero Power" {
                        continue;
                    }
                    let cat_disp = match cat {
                        "Trinket" => t("Trinket", "Аксессуар"),
                        "Reward" => t("Reward", "Награда"),
                        "Spell" => t("Spell", "Заклинание"),
                        other => other,
                    };
                    let already = active_list.iter().any(|c| c == &cid);
                    let row_w = ui.available_width();
                    let (row_r, row_resp) =
                        ui.allocate_exact_size(Vec2::new(row_w, 30.0), Sense::click());
                    attach_card_link_context_menu(&row_resp, &cid, false, assets);
                    if ui.is_rect_visible(row_r) {
                        if row_resp.hovered() {
                            ui.painter()
                                .rect_filled(row_r, CornerRadius::ZERO, pal.tonal_hover);
                        }
                        let med_c = Pos2::new(row_r.left() + 20.0, row_r.center().y);
                        assets.paint_circular_medallion(
                            ui,
                            med_c,
                            10.5,
                            &cid,
                            if already {
                                pal.accent_coral
                            } else {
                                LESSER_RING
                            },
                            1.5,
                            pal,
                        );
                        ui.painter().text(
                            Pos2::new(row_r.left() + 38.0, row_r.center().y),
                            Align2::LEFT_CENTER,
                            &name,
                            sans(TYPE_BODY),
                            if already {
                                pal.accent_coral
                            } else {
                                pal.text_primary
                            },
                        );
                        ui.painter().text(
                            Pos2::new(row_r.right() - 8.0, row_r.center().y),
                            Align2::RIGHT_CENTER,
                            if already {
                                t("Added", "Добавлено")
                            } else {
                                cat_disp
                            },
                            mono(9.5),
                            pal.text_muted,
                        );
                    }
                    if row_resp.hovered() {
                        assets.show_tile_card_preview(ui.ctx(), row_r, &cid, None);
                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                    }
                    if row_resp.clicked() {
                        toggle_cid = Some(cid);
                    }
                }
            });

        if let Some(cid) = toggle_cid {
            let list = match side {
                Side::Opponent => &mut self.opponent_modifiers,
                Side::Friendly => &mut self.friendly_modifiers,
            };
            if let Some(pos) = list.iter().position(|c| c == &cid) {
                list.remove(pos);
            } else {
                list.push(cid);
            }
            edit_mode = EditTrigger::Immediate;
        }
        edit_mode
    }

    fn show_rail_hero_power_picker(
        &mut self,
        ui: &mut egui::Ui,
        side: Side,
        assets: &mut SharedAssets,
        pal: Palette,
    ) -> EditTrigger {
        let mut edit_mode = EditTrigger::None;
        self.show_rail_search_box(ui, t("Search Hero Powers…", "Поиск сил героев…"), pal);
        let q = self.rail_search.trim().to_lowercase();
        let entries = filter_hero_power_cards(assets.cards(), &q);
        let current_hp = match side {
            Side::Opponent => self.opponent_hero_power.clone(),
            Side::Friendly => self.friendly_hero_power.clone(),
        };
        let list_h = (ui.available_height() - 4.0).max(80.0);
        let mut picked: Option<String> = None;

        egui::ScrollArea::vertical()
            .id_salt("cinder_sim_hp_picker")
            .max_height(list_h)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for (cid, name) in entries {
                    let active = current_hp.as_deref() == Some(cid.as_str());
                    let row_w = ui.available_width();
                    let (row_r, row_resp) =
                        ui.allocate_exact_size(Vec2::new(row_w, 30.0), Sense::click());
                    attach_card_link_context_menu(&row_resp, &cid, false, assets);
                    if ui.is_rect_visible(row_r) {
                        if row_resp.hovered() {
                            ui.painter()
                                .rect_filled(row_r, CornerRadius::ZERO, pal.tonal_hover);
                        }
                        assets.paint_circular_medallion(
                            ui,
                            Pos2::new(row_r.left() + 20.0, row_r.center().y),
                            10.5,
                            &cid,
                            if active {
                                pal.accent_coral
                            } else {
                                GREATER_RING
                            },
                            1.5,
                            pal,
                        );
                        ui.painter().text(
                            Pos2::new(row_r.left() + 38.0, row_r.center().y),
                            Align2::LEFT_CENTER,
                            &name,
                            sans(TYPE_BODY),
                            if active {
                                pal.accent_coral
                            } else {
                                pal.text_primary
                            },
                        );
                    }
                    if row_resp.hovered() {
                        assets.show_tile_card_preview(ui.ctx(), row_r, &cid, None);
                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                    }
                    if row_resp.clicked() {
                        picked = Some(cid);
                    }
                }
            });

        if let Some(cid) = picked {
            let old = match side {
                Side::Opponent => self.opponent_hero_power.replace(cid.clone()),
                Side::Friendly => self.friendly_hero_power.replace(cid.clone()),
            };
            let mods = match side {
                Side::Opponent => &mut self.opponent_modifiers,
                Side::Friendly => &mut self.friendly_modifiers,
            };
            if let Some(prev) = old {
                mods.retain(|m| m != &prev);
            }
            if !mods.contains(&cid) {
                mods.push(cid);
            }
            self.rail_mode = RightRailMode::Minions(side);
            edit_mode = EditTrigger::Immediate;
        }
        edit_mode
    }

    fn show_rail_anomaly_picker(
        &mut self,
        ui: &mut egui::Ui,
        assets: &mut SharedAssets,
        pal: Palette,
    ) -> EditTrigger {
        let mut edit_mode = EditTrigger::None;
        self.show_rail_search_box(
            ui,
            t(
                "Search Battlegrounds Anomalies…",
                "Поиск аномалий Полей сражений…",
            ),
            pal,
        );
        let q = self.rail_search.trim().to_lowercase();
        let entries = filter_anomaly_cards(assets.cards(), &q);
        let list_h = (ui.available_height() - 32.0).max(80.0);
        let mut picked: Option<Option<String>> = None;

        ui.horizontal(|ui| {
            ui.add_space(8.0);
            if tonal_action(ui, t("Clear Anomaly", "Убрать аномалию"), false, true, pal).clicked()
            {
                picked = Some(None);
            }
        });
        ui.add_space(4.0);

        egui::ScrollArea::vertical()
            .id_salt("cinder_sim_anomaly_picker")
            .max_height(list_h)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for (cid, name) in entries {
                    let active = self.friendly_modifiers.iter().any(|c| c == &cid);
                    let row_w = ui.available_width();
                    let (row_r, row_resp) =
                        ui.allocate_exact_size(Vec2::new(row_w, 30.0), Sense::click());
                    attach_card_link_context_menu(&row_resp, &cid, false, assets);
                    if ui.is_rect_visible(row_r) {
                        if row_resp.hovered() {
                            ui.painter()
                                .rect_filled(row_r, CornerRadius::ZERO, pal.tonal_hover);
                        }
                        assets.paint_circular_medallion(
                            ui,
                            Pos2::new(row_r.left() + 20.0, row_r.center().y),
                            10.5,
                            &cid,
                            if active {
                                pal.accent_coral
                            } else {
                                TIMEWARP_RING
                            },
                            1.5,
                            pal,
                        );
                        ui.painter().text(
                            Pos2::new(row_r.left() + 38.0, row_r.center().y),
                            Align2::LEFT_CENTER,
                            &name,
                            sans(TYPE_BODY),
                            if active {
                                pal.accent_coral
                            } else {
                                pal.text_primary
                            },
                        );
                    }
                    if row_resp.hovered() {
                        assets.show_tile_card_preview(ui.ctx(), row_r, &cid, None);
                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                    }
                    if row_resp.clicked() {
                        picked = Some(Some(cid));
                    }
                }
            });

        if let Some(choice) = picked {
            let cards = assets.cards();
            self.friendly_modifiers
                .retain(|m| !is_anomaly_card_id(m, cards));
            self.opponent_modifiers
                .retain(|m| !is_anomaly_card_id(m, cards));
            if let Some(cid) = choice {
                self.friendly_modifiers.push(cid.clone());
                self.opponent_modifiers.push(cid);
            }
            self.rail_mode = RightRailMode::Minions(Side::Friendly);
            edit_mode = EditTrigger::Immediate;
        }
        edit_mode
    }

    fn show_inspector_optimizer_tech_section(
        &mut self,
        ui: &mut egui::Ui,
        assets: &mut SharedAssets,
        sim_tx: &Sender<SimJob>,
        sim_gen: &AtomicU64,
        pal: Palette,
    ) -> EditTrigger {
        let edit_mode = EditTrigger::None;
        self.ensure_tech_precalc(assets.cards(), sim_tx, sim_gen, true);
        let opt_running = self.pending_opt_req.is_some();
        let opt_animating = self.order_anim.is_some();
        let tech_state = self.tech_button_state(sim_gen);
        let tech_running = matches!(tech_state, TechButtonState::ScanningForeground);
        let can_opt = self.friendly.len() >= 2
            && !self.opponent.is_empty()
            && !opt_running
            && !opt_animating
            && !self.is_order_optimal
            && self.replay_steps.is_none();
        let can_tech = !self.friendly.is_empty()
            && !self.opponent.is_empty()
            && !tech_running
            && !matches!(tech_state, TechButtonState::NoGains)
            && !opt_animating
            && self.replay_steps.is_none();

        let can_swings = !self.friendly.is_empty()
            && !self.opponent.is_empty()
            && !opt_animating
            && self.replay_steps.is_none();

        let btn_w = ((ui.available_width() - 16.0) / 3.0).max(74.0);
        let mut swings_anchor_rect: Option<Rect> = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let opt_label = if opt_running {
                t("Optimizing...", "Оптимизация...")
            } else if opt_animating {
                t("Reordering...", "Перестановка...")
            } else if self.is_order_optimal {
                t("Optimal", "Оптимально")
            } else {
                t("Optimize Order", "Лучший порядок")
            };
            if tonal_action_sized(ui, opt_label, false, can_opt, Some(btn_w), pal).clicked() {
                self.dispatch_optimize_order(assets.cards(), sim_tx);
            }
            let ru = current_lang() == Language::Ru;
            let tech_label: String = match &tech_state {
                TechButtonState::ScanningForeground => t("Scanning...", "Поиск...").to_owned(),
                TechButtonState::HasGains { top_delta, .. } => {
                    let pct = format_tech_gain_pct(*top_delta);
                    if ru {
                        format!("Тех {pct}")
                    } else {
                        format!("Test Tech {pct}")
                    }
                }
                TechButtonState::NoGains => t("No tech gains", "Нет тех-плюса").to_owned(),
                TechButtonState::Idle => t("Test Tech", "Проверить тех").to_owned(),
            };
            let tech_accent = self.tech_popout_open && self.tech_suggestions.is_some();
            if tonal_action_sized(ui, &tech_label, tech_accent, can_tech, Some(btn_w), pal)
                .clicked()
            {
                if self.tech_popout_open {
                    self.close_tech_popout();
                } else {
                    self.trigger_tech_scan(assets.cards(), sim_tx, sim_gen);
                }
            }
            let swings_label = if self.is_key_swings_scanning() {
                t("Analyzing...", "Анализ...")
            } else {
                t("Key Swings", "Факторы боя")
            };
            let swings_resp = tonal_action_sized(
                ui,
                swings_label,
                self.is_key_swings_popout_open(),
                can_swings,
                Some(btn_w),
                pal,
            );
            swings_anchor_rect = Some(swings_resp.rect);
            if swings_resp.clicked() {
                if self.is_key_swings_popout_open() {
                    self.close_key_swings_popout();
                } else {
                    self.trigger_key_swings(assets.cards(), sim_tx, sim_gen);
                }
            }
        });
        if let Some(anchor) = swings_anchor_rect {
            self.paint_hovered_swing_spotlight(ui, pal);
            self.show_key_swings_popout(ui, anchor, assets, sim_tx, sim_gen, pal);
        }

        if let Some(err) = &self.error_message {
            ui.add_space(6.0);
            ui.label(
                egui::RichText::new(err)
                    .font(mono(TYPE_EYEBROW))
                    .color(pal.semantic_loss),
            );
        }

        let ru = current_lang() == Language::Ru;
        if let Some(outcome) = self.optimize_result.clone() {
            ui.add_space(6.0);
            let mut revert_order = false;
            if self.pre_opt_friendly.is_some() {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    ui.label(
                        egui::RichText::new(if ru {
                            format!(
                                "Опт. порядок · {:+.1}% поб. · {:+.1} ур.",
                                outcome.delta_win_pct, outcome.delta_avg_dmg_taken
                            )
                        } else {
                            format!(
                                "Optimal order · {:+.1}% win · {:+.1} dmg taken",
                                outcome.delta_win_pct, outcome.delta_avg_dmg_taken
                            )
                        })
                        .font(mono(TYPE_EYEBROW))
                        .color(pal.hero_win),
                    );
                    if text_action(
                        ui,
                        t("Revert", "Сброс"),
                        pal.accent_coral,
                        mono(TYPE_EYEBROW),
                    )
                    .clicked()
                    {
                        revert_order = true;
                    }
                });
            } else {
                ui.label(
                    egui::RichText::new(t("Optimal order", "Оптимальный порядок"))
                        .font(mono(TYPE_EYEBROW))
                        .color(pal.hero_win),
                );
            }
            if !outcome.note.is_empty() {
                ui.label(
                    egui::RichText::new(&outcome.note)
                        .font(mono(9.5))
                        .color(pal.text_muted),
                );
            }
            if revert_order && let Some(prev) = self.pre_opt_friendly.take() {
                self.friendly = prev;
                reindex_positions(&mut self.friendly);
                self.order_anim = None;
                self.optimize_result = None;
                self.is_order_optimal = false;
                self.selected = None;
                self.schedule_progressive_sim(
                    Some(ui.ctx()),
                    assets.cards(),
                    sim_tx,
                    sim_gen,
                    true,
                );
            }
        } else if self.pre_opt_friendly.is_some() {
            ui.add_space(6.0);
            if text_action(
                ui,
                t("Revert applied order", "Сбросить порядок"),
                pal.accent_coral,
                mono(TYPE_EYEBROW),
            )
            .clicked()
                && let Some(prev) = self.pre_opt_friendly.take()
            {
                self.friendly = prev;
                reindex_positions(&mut self.friendly);
                self.order_anim = None;
                self.is_order_optimal = false;
                self.selected = None;
                self.schedule_progressive_sim(
                    Some(ui.ctx()),
                    assets.cards(),
                    sim_tx,
                    sim_gen,
                    true,
                );
            }
        }

        if (self.tech_popout_open && self.tech_suggestions.is_some())
            || self.pre_tech_friendly.is_some()
        {
            ui.add_space(6.0);
            let mut try_sug: Option<TechSuggestion> = None;
            let mut revert_tech = false;
            let suggestions = self.tech_suggestions.clone().unwrap_or_default();
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(t("TECH COUNTERS", "ТЕХ-КАРТЫ"))
                        .font(mono(9.5))
                        .color(pal.text_muted),
                );
                if self.pre_tech_friendly.is_some() {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if text_action(
                            ui,
                            t("Revert", "Убрать"),
                            pal.accent_coral,
                            mono(TYPE_EYEBROW),
                        )
                        .clicked()
                        {
                            revert_tech = true;
                        }
                    });
                }
            });
            ui.add_space(3.0);
            if suggestions.is_empty() {
                ui.label(
                    egui::RichText::new(t(
                        "No > +0.5% tech counter found.",
                        "Тех-карт с плюсом > +0.5% не найдено.",
                    ))
                    .font(mono(TYPE_EYEBROW))
                    .color(pal.text_muted),
                );
            } else {
                for sug in suggestions.iter().take(3) {
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(if ru {
                                    format!(
                                        "{:+.1}% · {} [Слот {}]",
                                        sug.delta_win_pct,
                                        sug.label,
                                        sug.slot + 1
                                    )
                                } else {
                                    format!(
                                        "{:+.1}% · {} [Slot {}]",
                                        sug.delta_win_pct,
                                        sug.label,
                                        sug.slot + 1
                                    )
                                })
                                .font(mono(TYPE_EYEBROW))
                                .color(pal.hero_win),
                            )
                            .truncate(),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if tonal_action(
                                ui,
                                t("Try", "Тест"),
                                false,
                                self.replay_steps.is_none(),
                                pal,
                            )
                            .clicked()
                            {
                                try_sug = Some(sug.clone());
                            }
                        });
                    });
                    ui.add_space(2.0);
                }
            }
            if let Some(sug) = try_sug
                && self.apply_tech_suggestion(&sug, assets, false)
            {
                self.optimize_result = None;
                self.is_order_optimal = false;
                self.showing_optimal = false;
                self.schedule_progressive_sim(
                    Some(ui.ctx()),
                    assets.cards(),
                    sim_tx,
                    sim_gen,
                    true,
                );
            } else if revert_tech {
                self.revert_tech(Some(ui.ctx()), assets.cards(), sim_tx, sim_gen);
            }
        }

        edit_mode
    }
}

fn compute_tech_popout_rect(anchor_rect: Rect, content_size: Vec2, viewport: Rect) -> Rect {
    let min_x = viewport.left() + 8.0;
    let max_x = (viewport.right() - 8.0 - content_size.x).max(min_x);
    let x = anchor_rect.left().clamp(min_x, max_x).round();
    let y = (anchor_rect.top() - 6.0 - content_size.y)
        .max(viewport.top() + 8.0)
        .round();
    Rect::from_min_size(Pos2::new(x, y), content_size)
}

fn tech_suggestion_preview_minion(
    sug: &TechSuggestion,
    base_friendly: &[SimMinion],
    assets: &SharedAssets,
) -> Minion {
    if let Some(cid) = sug.card_id.as_ref() {
        let entry = assets
            .lookup_card(cid)
            .map(entry_from_card)
            .unwrap_or_else(|| {
                let (tier, attack, health, kws): (u8, i32, i32, &[&str]) = match cid.as_str() {
                    "BG23_318" => (5, 6, 2, &["DEATHRATTLE"]),
                    "BGS_131" => (3, 1, 1, &["VENOMOUS"]),
                    "BG25_016" => (4, 3, 4, &["DIVINE_SHIELD", "WINDFURY", "BACON_RALLY"]),
                    "BG36_620" => (4, 5, 10, &["START_OF_COMBAT", "TAUNT", "TRIGGER_VISUAL"]),
                    "BG34_604" => (4, 1, 10, &["STEALTH", "BACON_RALLY"]),
                    "BG22_402" => (6, 5, 5, &["START_OF_COMBAT", "TRIGGER_VISUAL", "VENOMOUS"]),
                    "BG25_354" => (5, 1, 7, &["AURA"]),
                    "BGS_012" => (5, 3, 6, &["DEATHRATTLE"]),
                    "BGS_008" => (5, 7, 7, &["DEATHRATTLE"]),
                    "BG35_604" => (5, 4, 6, &["DEATHRATTLE"]),
                    "BG37_182" => (5, 3, 10, &["TAUNT", "TRIGGER_VISUAL"]),
                    "BG25_010" => (3, 2, 1, &["DEATHRATTLE"]),
                    "BG26_817" => (4, 3, 2, &["CLEAVE"]),
                    "BGS_078" => (4, 4, 3, &["BACON_RALLY"]),
                    "BG24_500" => (3, 3, 2, &["START_OF_COMBAT", "TAUNT", "TRIGGER_VISUAL"]),
                    "BG28_309" => (3, 5, 2, &["DEATHRATTLE"]),
                    "BG34_142" => (
                        5,
                        4,
                        5,
                        &["DIVINE_SHIELD", "START_OF_COMBAT", "TRIGGER_VISUAL"],
                    ),
                    "BG26_354" => (6, 6, 6, &["START_OF_COMBAT", "TRIGGER_VISUAL"]),
                    _ => (4, 1, 1, &[]),
                };
                MinionEntry {
                    card_id: cid.clone(),
                    tier,
                    attack,
                    health,
                    keywords: kws.iter().map(|s| (*s).to_owned()).collect(),
                }
            });
        return minion_from_entry(u32::from(sug.slot as u8) + 200, sug.slot as u8 + 1, &entry);
    }

    let mut minion = base_friendly
        .get(sug.target_idx)
        .map(|s| s.minion.clone())
        .unwrap_or_else(|| Minion {
            entity_id: 200,
            card_id: None,
            position: sug.target_idx as u8 + 1,
            attack: Some(1),
            health: Some(1),
            keywords: Vec::new(),
            golden: Some(false),
            tavern_tier: Some(1),
            enchantments: Vec::new(),
        });
    if let Some(kw) = sug.add_keyword.as_ref()
        && !minion.keywords.iter().any(|k| k == kw)
    {
        minion.keywords.push(kw.clone());
    }
    minion
}

pub fn index_after_inserting_gap(orig_idx: usize, insert_idx: usize) -> usize {
    if orig_idx >= insert_idx {
        orig_idx + 1
    } else {
        orig_idx
    }
}

fn damage_range_from_buckets(buckets: &[DamageBucket]) -> ((u8, u8), (u8, u8)) {
    let quantile_pair = |mut bins: Vec<(u8, f32)>| -> (u8, u8) {
        bins.sort_unstable_by_key(|&(dmg, _)| dmg);
        let total: f32 = bins.iter().map(|&(_, pct)| pct).sum();
        if total <= 0.0 {
            return (0, 0);
        }
        let lo_target = total * 0.10;
        let hi_target = total * 0.90;
        let mut cum = 0.0_f32;
        let mut lo = None;
        let mut hi = None;
        for (dmg, pct) in bins {
            cum += pct;
            if lo.is_none() && cum >= lo_target {
                lo = Some(dmg);
            }
            if hi.is_none() && cum >= hi_target {
                hi = Some(dmg);
            }
        }
        let lo_v = lo.unwrap_or(0);
        (lo_v, hi.unwrap_or(lo_v))
    };

    let mut wins = Vec::new();
    let mut losses = Vec::new();
    for b in buckets {
        if b.pct <= 0.0 {
            continue;
        }
        if b.dmg > 0 {
            wins.push((b.dmg.min(255) as u8, b.pct));
        } else if b.dmg < 0 {
            losses.push((b.dmg.unsigned_abs().min(255) as u8, b.pct));
        }
    }
    (quantile_pair(wins), quantile_pair(losses))
}

fn avg_dealt_taken_from_buckets(buckets: &[DamageBucket]) -> (f32, f32) {
    let mut dealt = 0.0_f32;
    let mut taken = 0.0_f32;
    for b in buckets {
        if b.dmg > 0 {
            dealt += f32::from(b.dmg) * (b.pct / 100.0);
        } else if b.dmg < 0 {
            taken += f32::from(b.dmg.unsigned_abs()) * (b.pct / 100.0);
        }
    }
    (dealt, taken)
}

fn fmt_compact_stat(val: i32) -> String {
    if val >= 10_000 {
        format!("{}k", val / 1_000)
    } else if val >= 1_000 {
        format!("{:.1}k", val as f32 / 1_000.0)
    } else {
        val.to_string()
    }
}

fn fmt_minion_compact_stats(m: &Minion) -> String {
    format!(
        "{}/{}",
        fmt_compact_stat(m.attack.unwrap_or(0)),
        fmt_compact_stat(m.health.unwrap_or(0))
    )
}

fn paint_curved_swing_arrow(
    painter: &egui::Painter,
    src_rect: Rect,
    dst_rect: Rect,
    color: Color32,
    avoid_style: bool,
    badge_bg: Color32,
) {
    let from = if dst_rect.center().y > src_rect.center().y {
        Pos2::new(src_rect.center().x, src_rect.bottom() - 4.0)
    } else {
        Pos2::new(src_rect.center().x, src_rect.top() + 4.0)
    };
    let to = if dst_rect.center().y > src_rect.center().y {
        Pos2::new(dst_rect.center().x, dst_rect.top() + 4.0)
    } else {
        Pos2::new(dst_rect.center().x, dst_rect.bottom() - 4.0)
    };
    let mid = Pos2::new((from.x + to.x) * 0.5, (from.y + to.y) * 0.5);
    let dx = to.x - from.x;
    let dy = to.y - from.y;
    let len = (dx * dx + dy * dy).sqrt().max(1.0);
    // Gentle lateral bow so the curve reads cleanly over dense boards.
    let bow = (len * 0.14).clamp(10.0, 26.0);
    let ctrl = Pos2::new(mid.x + (-dy / len) * bow, mid.y + (dx / len) * bow);

    const STEPS: usize = 20;
    let mut pts = Vec::with_capacity(STEPS + 1);
    for i in 0..=STEPS {
        let t = i as f32 / STEPS as f32;
        let inv = 1.0 - t;
        let x = inv * inv * from.x + 2.0 * inv * t * ctrl.x + t * t * to.x;
        let y = inv * inv * from.y + 2.0 * inv * t * ctrl.y + t * t * to.y;
        pts.push(Pos2::new(x, y));
    }

    let stroke = Stroke::new(1.75, color);
    if avoid_style {
        for seg in pts.chunks(2) {
            if seg.len() == 2 {
                painter.line_segment([seg[0], seg[1]], stroke);
            }
        }
    } else {
        painter.add(egui::Shape::line(pts.clone(), stroke));
    }

    // Arrowhead at destination using tangent from last segment.
    let prev = pts[STEPS - 1];
    let tip = pts[STEPS];
    let tdx = tip.x - prev.x;
    let tdy = tip.y - prev.y;
    let tlen = (tdx * tdx + tdy * tdy).sqrt().max(1.0);
    let ux = tdx / tlen;
    let uy = tdy / tlen;
    let head_len = 8.0_f32;
    let head_w = 4.5_f32;
    let left_wing = Pos2::new(
        tip.x - ux * head_len - uy * head_w,
        tip.y - uy * head_len + ux * head_w,
    );
    let right_wing = Pos2::new(
        tip.x - ux * head_len + uy * head_w,
        tip.y - uy * head_len - ux * head_w,
    );
    painter.line_segment([tip, left_wing], stroke);
    painter.line_segment([tip, right_wing], stroke);

    if avoid_style {
        let mpt = pts[STEPS / 2];
        painter.circle_filled(mpt, 7.0, badge_bg);
        painter.circle_stroke(mpt, 7.0, Stroke::new(1.0, color));
        painter.text(mpt, Align2::CENTER_CENTER, "×", mono(10.0), color);
    }
}

pub(crate) fn paint_crossed_swords(
    painter: &egui::Painter,
    center: Pos2,
    size: f32,
    blade_col: Color32,
) {
    let s = size * 0.5;
    let cy = center.y.floor() + 0.5;
    painter.line_segment(
        [
            Pos2::new(center.x - s, cy - s),
            Pos2::new(center.x + s, cy + s),
        ],
        Stroke::new(1.5, blade_col),
    );
    painter.line_segment(
        [
            Pos2::new(center.x + s, cy - s),
            Pos2::new(center.x - s, cy + s),
        ],
        Stroke::new(1.5, blade_col),
    );
    painter.line_segment(
        [
            Pos2::new(center.x - s - 1.5, cy + s - 3.5),
            Pos2::new(center.x - s + 3.5, cy + s + 1.5),
        ],
        Stroke::new(1.4, GREATER_RING),
    );
    painter.line_segment(
        [
            Pos2::new(center.x + s - 3.5, cy + s + 1.5),
            Pos2::new(center.x + s + 1.5, cy + s - 3.5),
        ],
        Stroke::new(1.4, GREATER_RING),
    );
}

pub(crate) fn is_anomaly_card_id_pub(card_id: &str, cards: &[Card]) -> bool {
    is_anomaly_card_id(card_id, cards)
}

fn is_anomaly_card_id(card_id: &str, cards: &[Card]) -> bool {
    card_id.contains("Anomaly")
        || find_card(cards, card_id)
            .is_some_and(|c| c.kind.eq_ignore_ascii_case("BATTLEGROUND_ANOMALY"))
}

fn scrub_u8_token(
    ctx: &egui::Context,
    id: Id,
    resp: &Response,
    val: &mut u8,
    min: u8,
    max: u8,
    px_per_step: f32,
) -> bool {
    if !resp.dragged() {
        ctx.data_mut(|d| d.remove_temp::<f32>(id.with("scrub")));
        return false;
    }
    let delta = resp.drag_delta().x - resp.drag_delta().y;
    let mut acc = ctx.data_mut(|d| *d.get_temp_mut_or_default::<f32>(id.with("scrub")));
    acc += delta;
    let steps = (acc / px_per_step).trunc() as i32;
    acc -= steps as f32 * px_per_step;
    ctx.data_mut(|d| d.insert_temp(id.with("scrub"), acc));
    if steps != 0 {
        let next = (i32::from(*val) + steps).clamp(i32::from(min), i32::from(max)) as u8;
        if next != *val {
            *val = next;
            return true;
        }
    }
    false
}

fn scrub_u16_token(
    ctx: &egui::Context,
    id: Id,
    resp: &Response,
    val: &mut u16,
    min: u16,
    max: u16,
) -> bool {
    if !resp.dragged() {
        ctx.data_mut(|d| d.remove_temp::<f32>(id.with("scrub")));
        return false;
    }
    let delta = resp.drag_delta().x - resp.drag_delta().y;
    let mut acc = ctx.data_mut(|d| *d.get_temp_mut_or_default::<f32>(id.with("scrub")));
    acc += delta;
    let px_per_step = 4.0_f32;
    let steps = (acc / px_per_step).trunc() as i32;
    acc -= steps as f32 * px_per_step;
    ctx.data_mut(|d| d.insert_temp(id.with("scrub"), acc));
    if steps != 0 {
        let next = (i32::from(*val) + steps).clamp(i32::from(min), i32::from(max)) as u16;
        if next != *val {
            *val = next;
            return true;
        }
    }
    false
}

pub(crate) fn format_tech_gain_pct(delta: f32) -> String {
    if delta < 1.0 {
        format!("+{delta:.1}%")
    } else {
        format!("+{delta:.0}%")
    }
}

fn tonal_action(
    ui: &mut egui::Ui,
    label: &str,
    accent: bool,
    enabled: bool,
    pal: Palette,
) -> Response {
    tonal_action_sized(ui, label, accent, enabled, None, pal)
}

fn tonal_action_sized(
    ui: &mut egui::Ui,
    label: &str,
    accent: bool,
    enabled: bool,
    min_width: Option<f32>,
    pal: Palette,
) -> Response {
    let font = mono(TYPE_EYEBROW);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font.clone(), pal.text_primary);
    let size = Vec2::new((galley.size().x + 14.0).max(min_width.unwrap_or(0.0)), 24.0);
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(size, sense);
    if ui.is_rect_visible(rect) {
        let fill = if !enabled {
            pal.surface
        } else if accent {
            pal.coral_fill
        } else if response.hovered() {
            pal.tonal_hover
        } else {
            pal.tonal_fill
        };
        ui.painter().rect_filled(rect, CornerRadius::same(4), fill);
        if enabled && (accent || response.hovered()) {
            ui.painter().rect_stroke(
                rect,
                CornerRadius::same(4),
                Stroke::new(
                    1.0,
                    if accent {
                        pal.accent_coral
                    } else {
                        pal.hairline
                    },
                ),
                StrokeKind::Inside,
            );
        }
        let fg = if !enabled {
            pal.text_muted
        } else if accent {
            pal.accent_coral
        } else {
            pal.text_primary
        };
        ui.painter()
            .text(rect.center(), Align2::CENTER_CENTER, label, font, fg);
    }
    if enabled {
        response.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        response
    }
}

fn tonal_toggle_pill(
    ui: &mut egui::Ui,
    label: &str,
    active: bool,
    active_fill: Color32,
    active_fg: Color32,
    pal: Palette,
) -> Response {
    let font = mono(9.5);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font.clone(), pal.text_primary);
    let size = Vec2::new(galley.size().x + 10.0, 22.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let fill = if active {
            active_fill
        } else if resp.hovered() {
            pal.tonal_hover
        } else {
            pal.tonal_fill
        };
        p.rect_filled(rect, CornerRadius::same(4), fill);
        if active || resp.hovered() {
            p.rect_stroke(
                rect,
                CornerRadius::same(4),
                Stroke::new(1.0, if active { active_fg } else { pal.hairline }),
                StrokeKind::Inside,
            );
        }
        p.text(
            rect.center(),
            Align2::CENTER_CENTER,
            label,
            font,
            if active {
                active_fg
            } else {
                pal.text_secondary
            },
        );
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

fn payload_from_pool_card(pcard: &PoolCard) -> GalleryDragPayload {
    GalleryDragPayload {
        card_id: pcard.id.clone(),
        name: pcard.name.clone(),
        tier: pcard.tier,
        attack: pcard.attack,
        health: pcard.health,
        golden_attack: pcard.golden_attack,
        golden_health: pcard.golden_health,
        mechanics: pcard.mechanics.clone(),
    }
}

fn minion_from_gallery_payload(
    entity_id: u32,
    pos: u8,
    payload: &GalleryDragPayload,
    golden: bool,
    cards: &[Card],
) -> Minion {
    let card_id = if golden {
        toggle_golden_card_id(&payload.card_id, true, cards)
    } else {
        payload.card_id.clone()
    };
    let mut keywords: Vec<String> = cards
        .iter()
        .find(|c| c.id == card_id || c.id == payload.card_id)
        .map(|c| {
            c.mechanics
                .iter()
                .filter(|m| PRINTED_KEYWORDS.contains(&m.as_str()))
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    for m in &payload.mechanics {
        let tag = match m.as_str() {
            "Divine Shield" => Some("DIVINE_SHIELD"),
            "Taunt" => Some("TAUNT"),
            "Deathrattle" => Some("DEATHRATTLE"),
            "Rally" => Some("BACON_RALLY"),
            "Reborn" => Some("REBORN"),
            "Venomous" => Some("VENOMOUS"),
            "Poisonous" => Some("POISONOUS"),
            "Windfury" => Some("WINDFURY"),
            "Cleave" => Some("CLEAVE"),
            "Stealth" => Some("STEALTH"),
            _ => None,
        };
        if let Some(t) = tag
            && !keywords.iter().any(|k| k == t)
        {
            keywords.push(t.to_owned());
        }
    }
    let (attack, health) = if golden {
        (payload.golden_attack.max(0), payload.golden_health.max(1))
    } else {
        (payload.attack.max(0), payload.health.max(1))
    };
    Minion {
        entity_id,
        position: pos,
        card_id: Some(card_id),
        attack: Some(attack),
        health: Some(health),
        keywords,
        golden: Some(golden),
        tavern_tier: Some(payload.tier.clamp(1, 7)),
        enchantments: Vec::new(),
    }
}

struct MinionEntry {
    card_id: String,
    tier: u8,
    attack: i32,
    health: i32,
    keywords: Vec<String>,
}

fn entry_from_card(card: &Card) -> MinionEntry {
    let keywords = card
        .mechanics
        .iter()
        .filter(|m| PRINTED_KEYWORDS.contains(&m.as_str()))
        .cloned()
        .collect();
    MinionEntry {
        card_id: card.id.clone(),
        tier: card.tier.unwrap_or(1).clamp(1, 7),
        attack: card.attack.unwrap_or(1).max(0),
        health: card.health.unwrap_or(1).max(1),
        keywords,
    }
}

fn minion_from_entry(entity_id: u32, pos: u8, entry: &MinionEntry) -> Minion {
    Minion {
        entity_id,
        position: pos,
        card_id: Some(entry.card_id.clone()),
        attack: Some(entry.attack),
        health: Some(entry.health),
        keywords: entry.keywords.clone(),
        golden: Some(false),
        tavern_tier: Some(entry.tier),
        enchantments: Vec::new(),
    }
}

fn filter_hero_cards(cards: &[Card], query_lower: &str) -> Vec<(String, String)> {
    let mut matches: Vec<(u8, String, String)> = Vec::new();
    for card in cards {
        if card.kind != "HERO" || card.name.is_empty() || card.hero_dbf_id.is_some() {
            continue;
        }
        let name_lower = card.name.to_lowercase();
        if !query_lower.is_empty()
            && !name_lower.contains(query_lower)
            && !card.id.to_lowercase().contains(query_lower)
        {
            continue;
        }
        let prefix_rank = if query_lower.is_empty() || name_lower.starts_with(query_lower) {
            0
        } else {
            1
        };
        matches.push((prefix_rank, card.id.clone(), card.name.clone()));
    }
    matches.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.2.cmp(&b.2)));
    matches
        .into_iter()
        .take(MAX_SEARCH_RESULTS)
        .map(|(_, id, name)| (id, name))
        .collect()
}

fn filter_hero_power_cards(cards: &[Card], query_lower: &str) -> Vec<(String, String)> {
    let mut matches: Vec<(u8, String, String)> = Vec::new();
    for card in cards {
        if card.kind != "HERO_POWER" || card.name.is_empty() {
            continue;
        }
        let name_lower = card.name.to_lowercase();
        if !query_lower.is_empty()
            && !name_lower.contains(query_lower)
            && !card.id.to_lowercase().contains(query_lower)
        {
            continue;
        }
        let prefix_rank = if query_lower.is_empty() || name_lower.starts_with(query_lower) {
            0
        } else {
            1
        };
        matches.push((prefix_rank, card.id.clone(), card.name.clone()));
    }
    matches.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.2.cmp(&b.2)));
    matches
        .into_iter()
        .take(MAX_SEARCH_RESULTS)
        .map(|(_, id, name)| (id, name))
        .collect()
}

fn filter_anomaly_cards(cards: &[Card], query_lower: &str) -> Vec<(String, String)> {
    let mut matches: Vec<(u8, String, String)> = Vec::new();
    for card in cards {
        if card.kind != "BATTLEGROUND_ANOMALY" || card.name.is_empty() {
            continue;
        }
        let name_lower = card.name.to_lowercase();
        if !query_lower.is_empty()
            && !name_lower.contains(query_lower)
            && !card.id.to_lowercase().contains(query_lower)
        {
            continue;
        }
        let prefix_rank = if query_lower.is_empty() || name_lower.starts_with(query_lower) {
            0
        } else {
            1
        };
        matches.push((prefix_rank, card.id.clone(), card.name.clone()));
    }
    matches.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.2.cmp(&b.2)));
    matches
        .into_iter()
        .take(MAX_SEARCH_RESULTS)
        .map(|(_, id, name)| (id, name))
        .collect()
}

fn filter_modifier_cards(cards: &[Card], query_lower: &str) -> Vec<(String, String, &'static str)> {
    let mut matches: Vec<(u8, String, String, &'static str)> = Vec::new();
    for card in cards {
        if card.name.is_empty() {
            continue;
        }
        let category = match card.kind.as_str() {
            "BATTLEGROUND_TRINKET" => "Trinket",
            "BATTLEGROUND_QUEST_REWARD" => "Reward",
            "BATTLEGROUND_SPELL" => "Spell",
            _ => continue,
        };
        let cat_ru = match category {
            "Trinket" => "аксессуар",
            "Reward" => "награда",
            "Spell" => "заклинание",
            _ => "",
        };
        let name_lower = card.name.to_lowercase();
        if !query_lower.is_empty()
            && !name_lower.contains(query_lower)
            && !category.to_lowercase().contains(query_lower)
            && !cat_ru.contains(query_lower)
            && !card.id.to_lowercase().contains(query_lower)
        {
            continue;
        }
        let prefix_rank = if query_lower.is_empty() || name_lower.starts_with(query_lower) {
            0
        } else {
            1
        };
        matches.push((prefix_rank, card.id.clone(), card.name.clone(), category));
    }
    matches.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then_with(|| a.3.cmp(b.3))
            .then_with(|| a.2.cmp(&b.2))
    });
    matches
        .into_iter()
        .take(MAX_SEARCH_RESULTS)
        .map(|(_, id, name, cat)| (id, name, cat))
        .collect()
}

#[cfg(test)]
fn apply_permutation(board: &mut Vec<SimMinion>, order: &[usize]) -> bool {
    let n = board.len();
    if order.len() != n {
        return false;
    }
    let mut seen = vec![false; n];
    for &idx in order {
        if idx >= n || seen[idx] {
            return false;
        }
        seen[idx] = true;
    }
    let snapshot: Vec<Option<SimMinion>> = board.drain(..).map(Some).collect();
    let mut items = snapshot;
    for &idx in order {
        if let Some(item) = items[idx].take() {
            board.push(item);
        }
    }
    reindex_positions(board);
    true
}

fn plan_order_moves(current_ids: &[u64], best_order: &[usize]) -> Vec<OrderMoveStep> {
    let n = current_ids.len();
    if n < 2 || best_order.len() != n {
        return Vec::new();
    }
    let mut seen = vec![false; n];
    let mut is_identity = true;
    for (pos, &idx) in best_order.iter().enumerate() {
        if idx >= n || seen[idx] {
            return Vec::new();
        }
        seen[idx] = true;
        if idx != pos {
            is_identity = false;
        }
    }
    if is_identity {
        return Vec::new();
    }

    let target_ids: Vec<u64> = best_order.iter().map(|&idx| current_ids[idx]).collect();
    let target_pos_of = |id: u64| -> usize {
        target_ids
            .iter()
            .position(|&t| t == id)
            .expect("valid permutation guarantees target position")
    };
    let seq: Vec<usize> = current_ids.iter().map(|&id| target_pos_of(id)).collect();

    // Longest Increasing Subsequence (LIS) identifies the maximal anchored subset that stays put.
    let mut dp_len = vec![1_usize; n];
    let mut dp_prev = vec![None::<usize>; n];
    let mut best_end = 0_usize;
    for i in 0..n {
        for j in 0..i {
            if seq[j] < seq[i] && dp_len[j] + 1 > dp_len[i] {
                dp_len[i] = dp_len[j] + 1;
                dp_prev[i] = Some(j);
            }
        }
        if dp_len[i] > dp_len[best_end] {
            best_end = i;
        }
    }

    let mut is_anchored = vec![false; n];
    let mut cur = Some(best_end);
    while let Some(i) = cur {
        is_anchored[seq[i]] = true;
        cur = dp_prev[i];
    }

    let mut working = current_ids.to_vec();
    let mut moves = Vec::with_capacity(n.saturating_sub(dp_len[best_end]));
    for (tp, &tok) in target_ids.iter().enumerate() {
        if is_anchored[tp] {
            continue;
        }
        let src_idx = working
            .iter()
            .position(|&id| id == tok)
            .expect("token present in working");
        working.remove(src_idx);
        let dst_idx = working
            .iter()
            .position(|&id| {
                let other_tp = target_pos_of(id);
                is_anchored[other_tp] && other_tp > tp
            })
            .unwrap_or(working.len());
        working.insert(dst_idx, tok);
        is_anchored[tp] = true;
        if src_idx != dst_idx {
            moves.push(OrderMoveStep {
                token_id: tok,
                src_idx,
                dst_idx,
            });
        }
    }

    debug_assert_eq!(working, target_ids);
    moves
}

/// Computes the visual slot index for a non-dragged minion (`orig_idx != src_idx`)
/// when `src_idx` is lifted and a gap is opened at `dst_idx`.
pub fn index_after_opening_gap(orig_idx: usize, src_idx: usize, dst_idx: usize) -> usize {
    let without_src = if orig_idx > src_idx {
        orig_idx - 1
    } else {
        orig_idx
    };
    if without_src >= dst_idx {
        without_src + 1
    } else {
        without_src
    }
}

fn reindex_positions(board: &mut [SimMinion]) {
    for (i, unit) in board.iter_mut().enumerate() {
        unit.minion.position = i as u8 + 1;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EditTrigger {
    None,
    TransientPreview,
    Scrub,
    Immediate,
}

impl EditTrigger {
    fn merge(self, other: Self) -> Self {
        match (self, other) {
            (Self::Immediate, _) | (_, Self::Immediate) => Self::Immediate,
            (Self::Scrub, _) | (_, Self::Scrub) => Self::Scrub,
            (Self::TransientPreview, _) | (_, Self::TransientPreview) => Self::TransientPreview,
            (Self::None, Self::None) => Self::None,
        }
    }
}

fn keyword_to_tag(kw: Keyword) -> Option<&'static str> {
    match kw {
        Keyword::Taunt => Some("TAUNT"),
        Keyword::DivineShield => Some("DIVINE_SHIELD"),
        Keyword::Reborn => Some("REBORN"),
        Keyword::Venomous => Some("VENOMOUS"),
        Keyword::Poisonous => Some("POISONOUS"),
        Keyword::Windfury => Some("WINDFURY"),
        Keyword::Stealth => Some("STEALTH"),
        Keyword::Resilient => Some("RESILIENT"),
        Keyword::Cleave => Some("CLEAVE"),
        Keyword::TorethShield | Keyword::ImmuneWhileAttacking => None,
    }
}

fn sync_editable_keywords(sim: &mut bg_sim_core::Minion, ui_keywords: &[String]) {
    const MAP: &[(&str, Keyword)] = &[
        ("TAUNT", Keyword::Taunt),
        ("DIVINE_SHIELD", Keyword::DivineShield),
        ("REBORN", Keyword::Reborn),
        ("VENOMOUS", Keyword::Venomous),
        ("POISONOUS", Keyword::Poisonous),
        ("WINDFURY", Keyword::Windfury),
        ("CLEAVE", Keyword::Cleave),
        ("STEALTH", Keyword::Stealth),
        ("RESILIENT", Keyword::Resilient),
    ];
    for &(tag, kw) in MAP {
        let present = ui_keywords.iter().any(|k| k == tag);
        if present {
            if !sim.keywords.contains(&kw) {
                sim.keywords.push(kw);
            }
        } else {
            sim.keywords.retain(|&k| k != kw);
            sim.temporary_keywords.retain(|&k| k != kw);
        }
    }
}

fn compile_sim_board(
    items: &[SimMinion],
    side_fighter: Fighter,
    cards: &[Card],
    season_15: bool,
) -> Vec<bg_sim_core::Minion> {
    items
        .iter()
        .take(bg_sim_core::MAX_BOARD_SIZE)
        .enumerate()
        .map(|(idx, item)| {
            if let (Some(orig_ui), Some(orig_sim)) = (&item.orig_ui, &item.orig_sim)
                && item.minion.card_id == orig_ui.card_id
                && item.minion.golden == orig_ui.golden
            {
                let mut sim = orig_sim.clone();
                if item.minion.attack != orig_ui.attack {
                    sim.attack = item.minion.attack.unwrap_or(sim.attack).max(0);
                }
                if item.minion.health != orig_ui.health {
                    sim.health = item.minion.health.unwrap_or(sim.health).max(1);
                }
                if item.minion.tavern_tier != orig_ui.tavern_tier {
                    sim.tier = item.minion.tavern_tier.unwrap_or(sim.tier).clamp(1, 7);
                }
                if item.minion.keywords != orig_ui.keywords {
                    sync_editable_keywords(&mut sim, &item.minion.keywords);
                }
                sim
            } else {
                let mut sim = compile_single_ui_minion(&item.minion, idx, side_fighter, cards);
                if season_15 && let Some(id) = item.minion.card_id.as_deref() {
                    bg_sim_core::apply_season_15_card_rules(id, &mut sim);
                }
                sim
            }
        })
        .collect()
}

fn toggle_golden_card_id(card_id: &str, make_golden: bool, cards: &[Card]) -> String {
    let base = card_id.strip_suffix("_G").unwrap_or(card_id);
    if make_golden {
        let suffixed = format!("{base}_G");
        if find_card(cards, &suffixed).is_some() {
            return suffixed;
        }
        if let Some(card) = find_card(cards, card_id).or_else(|| find_card(cards, base))
            && let Some(gdbf) = card.golden_dbf_id
            && let Some(gcard) = cards.iter().find(|c| c.dbf_id == gdbf)
        {
            return gcard.id.clone();
        }
        suffixed
    } else {
        if base != card_id && find_card(cards, base).is_some() {
            return base.to_owned();
        }
        if let Some(card) = find_card(cards, card_id)
            && let Some(ndbf) = card.normal_dbf_id
            && let Some(ncard) = cards.iter().find(|c| c.dbf_id == ndbf)
        {
            return ncard.id.clone();
        }
        base.to_owned()
    }
}

#[cfg(test)]
pub(crate) fn damage_bar_segment_colors(
    dmg: i16,
    is_lethal: bool,
    is_death: bool,
    pal: Palette,
) -> (Color32, Color32) {
    if dmg < 0 {
        (
            if is_death {
                pal.bar_loss_fill
            } else {
                pal.bar_loss_soft_fill
            },
            pal.bar_loss_text,
        )
    } else if dmg == 0 {
        (pal.bar_tie_fill, pal.bar_tie_text)
    } else if is_lethal {
        (pal.bar_lethal_fill, pal.bar_win_text)
    } else {
        (pal.bar_win_fill, pal.bar_win_text)
    }
}

fn replay_unit_to_minion(idx: usize, unit: &ReplayUnit, orig_board: &[SimMinion]) -> Minion {
    let card_id = unit
        .origin_slot
        .and_then(|s| orig_board.get(s))
        .and_then(|m| m.minion.card_id.clone());
    Minion {
        entity_id: idx as u32 + 1,
        position: idx as u8 + 1,
        card_id,
        attack: Some(unit.attack),
        health: Some(unit.health),
        keywords: unit
            .keywords
            .iter()
            .filter_map(|k| keyword_to_tag(*k).map(str::to_owned))
            .collect(),
        golden: Some(unit.golden),
        tavern_tier: Some(unit.tier),
        enchantments: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::super::models::{
        Combat, EntityState, RoundEntry, SideSnapshot, build_hero_power_history,
    };
    use super::*;
    use bg_state_engine::{CombatSetup, CombatStart};
    use std::sync::{Arc, mpsc::channel};

    #[test]
    fn resilient_roundtrips_through_simulator_keyboard_and_snapshot_labels() {
        let mut minion = bg_sim_core::Minion::default();
        sync_editable_keywords(&mut minion, &["RESILIENT".into(), "STEALTH".into()]);
        assert!(minion.keywords.contains(&Keyword::Resilient));
        assert!(minion.keywords.contains(&Keyword::Stealth));
        assert_eq!(keyword_to_tag(Keyword::Resilient), Some("RESILIENT"));
        sync_editable_keywords(&mut minion, &[]);
        assert!(!minion.keywords.contains(&Keyword::Resilient));
    }

    fn test_cards() -> Vec<Card> {
        vec![
            Card {
                id: "BG31_809".to_owned(),
                dbf_id: 101,
                name: "Turquoise Skitterer".to_owned(),
                kind: "MINION".to_owned(),
                tier: Some(4),
                attack: Some(2),
                health: Some(4),
                cost: None,
                pool_minion: true,
                pool_spell: false,
                duos_exclusive: false,
                buddy: false,
                hero_dbf_id: None,
                normal_dbf_id: None,
                golden_dbf_id: Some(102),
                races: vec!["BEAST".to_owned()],
                mechanics: vec!["DEATHRATTLE".to_owned()],
            },
            Card {
                id: "BG31_809_G".to_owned(),
                dbf_id: 102,
                name: "Turquoise Skitterer".to_owned(),
                kind: "MINION".to_owned(),
                tier: Some(4),
                attack: Some(4),
                health: Some(8),
                cost: None,
                pool_minion: false,
                pool_spell: false,
                duos_exclusive: false,
                buddy: false,
                hero_dbf_id: None,
                normal_dbf_id: Some(101),
                golden_dbf_id: None,
                races: vec!["BEAST".to_owned()],
                mechanics: vec!["DEATHRATTLE".to_owned()],
            },
            Card {
                id: "BGS_041".to_owned(),
                dbf_id: 201,
                name: "Kalecgos, Arcane Aspect".to_owned(),
                kind: "MINION".to_owned(),
                tier: Some(6),
                attack: Some(4),
                health: Some(12),
                cost: None,
                pool_minion: true,
                pool_spell: false,
                duos_exclusive: false,
                buddy: false,
                hero_dbf_id: None,
                normal_dbf_id: None,
                golden_dbf_id: None,
                races: vec!["DRAGON".to_owned()],
                mechanics: Vec::new(),
            },
            Card {
                id: "BG30_MagicItem_416".to_owned(),
                dbf_id: 301,
                name: "Test Trinket A".to_owned(),
                kind: "BATTLEGROUND_TRINKET".to_owned(),
                tier: None,
                attack: None,
                health: None,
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
            },
            Card {
                id: "BG36_MagicItem_370".to_owned(),
                dbf_id: 302,
                name: "Test Trinket B".to_owned(),
                kind: "BATTLEGROUND_TRINKET".to_owned(),
                tier: None,
                attack: None,
                health: None,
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
            },
        ]
    }

    fn make_beetle_round_request() -> OpenSimRequest {
        let friendly_m1 = Minion {
            entity_id: 1,
            card_id: Some("BGS_041".to_owned()),
            position: 1,
            attack: Some(1733),
            health: Some(2042),
            keywords: vec!["TAUNT".to_owned()],
            golden: Some(false),
            tavern_tier: Some(6),
            enchantments: Vec::new(),
        };
        let friendly_m2 = Minion {
            entity_id: 2,
            card_id: Some("BGS_041".to_owned()),
            position: 2,
            attack: Some(200),
            health: Some(300),
            keywords: Vec::new(),
            golden: Some(false),
            tavern_tier: Some(6),
            enchantments: Vec::new(),
        };
        let opp_m1 = Minion {
            entity_id: 11,
            card_id: Some("BG31_809".to_owned()),
            position: 1,
            attack: Some(207),
            health: Some(9),
            keywords: vec![
                "TAUNT".to_owned(),
                "REBORN".to_owned(),
                "DEATHRATTLE".to_owned(),
            ],
            golden: Some(false),
            tavern_tier: Some(4),
            enchantments: Vec::new(),
        };
        let opp_trinkets = vec![
            EntityState {
                entity_id: 501,
                card_id: Some("BG30_MagicItem_416".to_owned()),
                ..EntityState::default()
            },
            EntityState {
                entity_id: 502,
                card_id: Some("BG36_MagicItem_370".to_owned()),
                ..EntityState::default()
            },
        ];
        let snap = Arc::new(CombatSnapshot {
            game: None,
            unassigned_effects: Vec::new(),
            anomalies: Vec::new(),
            friendly: SideSnapshot {
                seat: 1,
                ..SideSnapshot::default()
            },
            opposing: SideSnapshot {
                seat: 2,
                trinkets: opp_trinkets,
                ..SideSnapshot::default()
            },
        });
        let setup = CombatSetup {
            friendly: Fighter {
                tavern_tier: Some(6),
                effective_health: Some(21),
                ..Fighter::default()
            },
            opposing: Fighter {
                tavern_tier: Some(5),
                effective_health: Some(17),
                beetle_attack_bonus: Some(217),
                beetle_health_bonus: Some(216),
                undead_attack_bonus: Some(80),
                ..Fighter::default()
            },
            damage_cap: Some(DamageCap::Uncapped),
            ..CombatSetup::default()
        };
        let start = Arc::new(CombatStart {
            clock: "12:00:00".to_owned(),
            friendly: vec![friendly_m1.clone(), friendly_m2.clone()],
            opposing: vec![opp_m1.clone()],
            setup,
            snapshot: Some(snap.clone()),
        });
        let combat = Combat {
            round: 15,
            clock: "12:00:00".to_owned(),
            expected_opponent_seat: Some(2),
            observed_opponent_seat: Some(2),
            observed_opponent_hero: Some("Marin the Manager".to_owned()),
            observed_ghost: Some(false),
            friendly: vec![friendly_m1.clone(), friendly_m2.clone()],
            opposing: vec![opp_m1.clone()],
            setup,
            observed_damage: None,
            snapshot: Some(snap),
            start: Some(start),
            combat_resolved: true,
            lookahead_revision: 0,
            estimated_combat_secs: None,
        };
        OpenSimRequest {
            hero: "Forest Lord Cenarius".to_owned(),
            hero_card_id: "BG32_HERO_001".to_owned(),
            round: RoundEntry {
                round: 15,
                opponent_hero_id: "BG30_HERO_304".to_owned(),
                opponent_hero: "Marin the Manager".to_owned(),
                opponent_ghost: false,
                opponent_tier: 5,
                friendly_tier: 6,
                friendly_hp: 21,
                opponent_hp: 17,
                predicted_win_pct: Some(63.6),
                predicted_tie_pct: Some(3.1),
                predicted_loss_pct: Some(33.4),
                predicted_lethal_pct: None,
                predicted_death_pct: None,
                predicted_avg_dmg_dealt: None,
                predicted_avg_dmg_taken: None,
                first_attacker_win_pct: None,
                second_attacker_win_pct: None,
                pre_combat: true,
                partial_effects: 0,
                omitted_summary: String::new(),
                actual_damage: None,
                friendly_hero_power: None,
                opponent_hero_power: None,
                order_audit: None,
                friendly_board: vec![friendly_m1, friendly_m2],
                opponent_board: vec![opp_m1],
                has_combat: true,
            },
            combat: Some(combat),
            friendly_modifiers: Vec::new(),
            opponent_modifiers: vec![
                "BG30_MagicItem_416".to_owned(),
                "BG36_MagicItem_370".to_owned(),
                "STALE_OTHER_OPPONENT_1".to_owned(),
                "STALE_OTHER_OPPONENT_2".to_owned(),
            ],
            friendly_hp_history: Vec::new(),
            opponent_hp_history: Vec::new(),
            active_tribes: Vec::new(),
            order_audit: None,
            show_optimal: false,
        }
    }

    #[test]
    fn edits_and_drag_preserve_recorded_warband_bonuses_and_round_modifiers() {
        let cards = test_cards();
        let (sim_tx, _sim_rx) = channel();
        let sim_gen = AtomicU64::new(0);
        let mut sim = SimulatorView::default();

        sim.load_round(make_beetle_round_request(), &cards, &sim_tx, &sim_gen);
        assert_eq!(
            sim.opponent_modifiers,
            vec![
                "BG30_MagicItem_416".to_owned(),
                "BG36_MagicItem_370".to_owned()
            ],
            "should load only this round's snapshot modifiers, not merged match opponents"
        );

        let (base_scen, base_mode) = sim.build_scenario_and_mode(&cards);
        assert_eq!(base_mode, StartMode::PreCombat);
        assert_eq!(base_scen.opponent.beetle_bonus, (217, 216));
        assert_eq!(base_scen.opponent.undead_attack_bonus, 80);

        // Simulate mid-drag reorder
        sim.drag = Some(BoardDragState {
            side: Side::Friendly,
            src_idx: 0,
            dst_idx: 1,
            token_id: sim.friendly[0].id,
            grab_offset: Vec2::ZERO,
            last_pointer: Pos2::ZERO,
        });
        let (drag_scen, drag_mode) = sim.build_scenario_and_mode(&cards);
        assert_eq!(drag_mode, StartMode::PreCombat);
        assert_eq!(drag_scen.opponent.beetle_bonus, (217, 216));
        assert_eq!(drag_scen.opponent.undead_attack_bonus, 80);
        assert_eq!(drag_scen.friendly.minions[0].attack, 200);
        assert_eq!(drag_scen.friendly.minions[1].attack, 1733);

        // Commit reorder and stat/keyword edits via mark_manual_edit
        sim.drag = None;
        let moved = sim.friendly.remove(0);
        sim.friendly.insert(1, moved);
        reindex_positions(&mut sim.friendly);
        sim.friendly[1].minion.attack = Some(2500);
        sim.friendly[1]
            .minion
            .keywords
            .push("DIVINE_SHIELD".to_owned());
        sim.mark_manual_edit(None, &cards, &sim_tx, &sim_gen, true);

        let (edited_scen, edited_mode) = sim.build_scenario_and_mode(&cards);
        assert_eq!(edited_mode, StartMode::PreCombat);
        assert_eq!(edited_scen.opponent.beetle_bonus, (217, 216));
        assert_eq!(edited_scen.opponent.undead_attack_bonus, 80);
        assert_eq!(edited_scen.friendly.minions[0].attack, 200);
        assert_eq!(edited_scen.friendly.minions[1].attack, 2500);
        assert!(
            edited_scen.friendly.minions[1]
                .keywords
                .contains(&Keyword::DivineShield)
        );

        sim.swap_sides();
        let (swapped_scen, _) = sim.build_scenario_and_mode(&cards);
        assert_eq!(swapped_scen.friendly.beetle_bonus, (217, 216));
        assert_eq!(swapped_scen.friendly.undead_attack_bonus, 80);
    }

    #[test]
    fn removing_or_adding_modifier_updates_effects_without_dropping_warband_bonuses() {
        let cards = test_cards();
        let (sim_tx, _sim_rx) = channel();
        let sim_gen = AtomicU64::new(0);
        let mut sim = SimulatorView::default();

        sim.load_round(make_beetle_round_request(), &cards, &sim_tx, &sim_gen);
        sim.opponent_modifiers.pop();
        sim.mark_manual_edit(None, &cards, &sim_tx, &sim_gen, true);

        let (scen, mode) = sim.build_scenario_and_mode(&cards);
        assert_eq!(mode, StartMode::PreCombat);
        assert_eq!(scen.opponent.beetle_bonus, (217, 216));
        assert_eq!(scen.opponent.undead_attack_bonus, 80);
    }

    #[test]
    fn damage_bar_maps_loss_red_tie_gray_win_green() {
        for pal in [Palette::dark(), Palette::light()] {
            let (loss_fill, _) = damage_bar_segment_colors(-10, false, false, pal);
            let (death_fill, _) = damage_bar_segment_colors(-25, false, true, pal);
            let (tie_fill, _) = damage_bar_segment_colors(0, false, false, pal);
            let (win_fill, _) = damage_bar_segment_colors(12, false, false, pal);
            let (lethal_fill, _) = damage_bar_segment_colors(21, true, false, pal);

            assert!(
                loss_fill.r() > loss_fill.g() && loss_fill.r() > loss_fill.b(),
                "loss segment must be red: {loss_fill:?}"
            );
            assert!(
                death_fill.r() > death_fill.g() && death_fill.r() > death_fill.b(),
                "death segment must be red: {death_fill:?}"
            );
            assert!(
                win_fill.g() > win_fill.r() && win_fill.g() > win_fill.b(),
                "win segment must be green: {win_fill:?}"
            );
            assert!(
                lethal_fill.g() > lethal_fill.r() && lethal_fill.g() > lethal_fill.b(),
                "lethal win segment must be green, not coral/red: {lethal_fill:?}"
            );
            assert!((tie_fill.r() as i16 - tie_fill.b() as i16).abs() <= 16);
        }
    }

    #[test]
    fn hero_modifier_filter_deduplicates_and_excludes_enchantments() {
        let mut cards = test_cards();
        cards.extend([
            Card {
                id: "BG31_808pe".to_owned(),
                dbf_id: 401,
                name: "Beetle Buff Ench".to_owned(),
                kind: "ENCHANTMENT".to_owned(),
                tier: None,
                attack: None,
                health: None,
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
            },
            Card {
                id: "TB_BaconShop_HP_038".to_owned(),
                dbf_id: 402,
                name: "Economy HP".to_owned(),
                kind: "HERO_POWER".to_owned(),
                tier: None,
                attack: None,
                health: None,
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
            },
            Card {
                id: "TB_Bacon_Secrets_08".to_owned(),
                dbf_id: 403,
                name: "Splitting Image".to_owned(),
                kind: "SPELL".to_owned(),
                tier: None,
                attack: None,
                health: None,
                cost: None,
                pool_minion: false,
                pool_spell: false,
                duos_exclusive: false,
                buddy: false,
                hero_dbf_id: None,
                normal_dbf_id: None,
                golden_dbf_id: None,
                races: Vec::new(),
                mechanics: vec!["SECRET".to_owned()],
            },
        ]);
        cards.sort_by(|a, b| a.id.cmp(&b.id));

        let snap = CombatSnapshot {
            game: None,
            unassigned_effects: Vec::new(),
            anomalies: Vec::new(),
            friendly: SideSnapshot {
                seat: 1,
                trinkets: vec![
                    EntityState {
                        entity_id: 1,
                        card_id: Some("BG30_MagicItem_416".to_owned()),
                        ..EntityState::default()
                    },
                    EntityState {
                        entity_id: 2,
                        card_id: Some("BG30_MagicItem_416".to_owned()),
                        ..EntityState::default()
                    },
                    EntityState {
                        entity_id: 3,
                        card_id: Some("BG30_Trinket_1st".to_owned()),
                        ..EntityState::default()
                    },
                    EntityState {
                        entity_id: 4,
                        card_id: Some("BG31_808pe".to_owned()),
                        ..EntityState::default()
                    },
                ],
                hero_powers: vec![
                    EntityState {
                        entity_id: 5,
                        card_id: Some("BG22_HERO_000p_Alt".to_owned()),
                        ..EntityState::default()
                    },
                    EntityState {
                        entity_id: 6,
                        card_id: Some("TB_BaconShop_HP_038".to_owned()),
                        ..EntityState::default()
                    },
                ],
                other: vec![EntityState {
                    entity_id: 7,
                    card_id: Some("TB_Bacon_Secrets_08".to_owned()),
                    zone: Some("SECRET".to_owned()),
                    ..EntityState::default()
                }],
                ..SideSnapshot::default()
            },
            opposing: SideSnapshot::default(),
        };

        let mods = extract_round_modifiers(&snap, CombatSide::Friendly, &cards);
        assert_eq!(
            mods,
            vec![
                "BG30_MagicItem_416".to_owned(),
                "BG22_HERO_000p_Alt".to_owned(),
                "TB_Bacon_Secrets_08".to_owned(),
            ]
        );
    }

    #[test]
    fn plan_order_moves_reaches_target_for_all_5_minion_permutations_and_7_minion_cases() {
        fn verify(current: &[u64], best_order: &[usize], max_expected: Option<usize>) {
            let moves = plan_order_moves(current, best_order);
            if let Some(max_m) = max_expected {
                assert!(
                    moves.len() <= max_m,
                    "expected <= {max_m} moves for {best_order:?}, got {}: {moves:?}",
                    moves.len()
                );
            }
            let expected: Vec<u64> = best_order.iter().map(|&i| current[i]).collect();
            let mut board = current.to_vec();
            for m in &moves {
                assert_ne!(m.src_idx, m.dst_idx, "no-op move in {moves:?}");
                let tok = board.remove(m.src_idx);
                assert_eq!(tok, m.token_id);
                board.insert(m.dst_idx, tok);
            }
            assert_eq!(board, expected, "failed for best_order={best_order:?}");
        }

        // Edge & 7-minion cases
        verify(&[1, 2, 3, 4], &[0, 1, 2, 3], Some(0));
        verify(&[1, 2, 3, 4], &[1, 2, 3, 0], Some(1));
        verify(&[1, 2, 3, 4], &[1, 0, 2, 3], Some(1));
        verify(
            &[10, 20, 30, 40, 50, 60, 70],
            &[6, 5, 4, 3, 2, 1, 0],
            Some(6),
        );
        verify(
            &[10, 20, 30, 40, 50, 60, 70],
            &[3, 0, 5, 1, 6, 2, 4],
            Some(4),
        );
        verify(
            &[10, 20, 30, 40, 50, 60, 70],
            &[1, 0, 3, 2, 5, 4, 6],
            Some(3),
        );

        // Exhaustive check across all 5! = 120 permutations
        type PermVerifyFn<'a> = &'a dyn Fn(&[u64], &[usize], Option<usize>);
        fn permute(
            current: &[u64],
            buf: &mut Vec<usize>,
            used: &mut [bool],
            verify_fn: PermVerifyFn<'_>,
        ) {
            if buf.len() == current.len() {
                verify_fn(current, buf, Some(current.len() - 1));
                return;
            }
            for i in 0..current.len() {
                if !used[i] {
                    used[i] = true;
                    buf.push(i);
                    permute(current, buf, used, verify_fn);
                    buf.pop();
                    used[i] = false;
                }
            }
        }
        let ids5 = [10_u64, 20, 30, 40, 50];
        permute(&ids5, &mut Vec::new(), &mut [false; 5], &verify);
    }

    #[test]
    fn optimize_result_auto_starts_order_animation_without_apply_prompt() {
        let mut sim = SimulatorView::default();
        for idx in 1..=4_u64 {
            sim.friendly.push(SimMinion {
                id: idx,
                minion: Minion {
                    entity_id: idx as u32,
                    position: idx as u8,
                    card_id: Some("BG31_809".to_owned()),
                    attack: Some(2),
                    health: Some(4),
                    keywords: Vec::new(),
                    golden: Some(false),
                    tavern_tier: Some(4),
                    enchantments: Vec::new(),
                },
                orig_ui: None,
                orig_sim: None,
            });
        }
        let sim_gen = AtomicU64::new(1);

        // Non-identity best_order immediately begins sequential drag animation without an Apply gate
        sim.pending_opt_req = Some(42);
        sim.handle_sim_output(
            SimOutput::OptimizeResult {
                request_id: 42,
                outcome: OptimizeOutcome {
                    best_order: vec![2, 0, 1, 3],
                    reordered_friendly: Vec::new(),
                    baseline_win_pct: 40.0,
                    delta_win_pct: 8.5,
                    delta_avg_dmg_taken: -2.0,
                    best_summary: SimSummary::default(),
                    note: "Checked 24 unique orders in 12 ms".to_owned(),
                },
            },
            &sim_gen,
        );
        assert!(sim.pending_opt_req.is_none());
        assert!(sim.is_order_optimal);
        assert!(sim.optimize_result.is_some());
        assert!(sim.pre_opt_friendly.is_some());
        assert!(sim.order_anim.is_some());
        assert!(sim.was_recently_active());

        // Identity best_order clears stale pre_opt_friendly, skips animation, and stays locked optimal
        sim.order_anim = None;
        sim.pending_opt_req = Some(43);
        sim.handle_sim_output(
            SimOutput::OptimizeResult {
                request_id: 43,
                outcome: OptimizeOutcome {
                    best_order: vec![0, 1, 2, 3],
                    reordered_friendly: Vec::new(),
                    baseline_win_pct: 48.5,
                    delta_win_pct: 0.0,
                    delta_avg_dmg_taken: 0.0,
                    best_summary: SimSummary::default(),
                    note: "Checked 24 unique orders in 9 ms".to_owned(),
                },
            },
            &sim_gen,
        );
        assert!(sim.order_anim.is_none());
        assert!(sim.pre_opt_friendly.is_none());
        assert!(sim.is_order_optimal);
        assert!(sim.optimize_result.is_some());

        // Any manual board edit unlocks Optimize Order again
        let (sim_tx, _sim_rx) = std::sync::mpsc::channel();
        sim.mark_manual_edit(None, &[], &sim_tx, &sim_gen, true);
        assert!(!sim.is_order_optimal);
        assert!(sim.optimize_result.is_none());
    }

    #[test]
    fn season_15_gallery_uses_verified_rotation_and_printed_values() {
        use crate::hdt_overlay::pool::{build_pool_from_cards, build_season_15_preview_pool};

        let cards: Vec<_> = bg_card_db::import_with_text_slice(include_bytes!(
            "../../../assets/cards_snapshot.json"
        ))
        .unwrap()
        .into_iter()
        .map(|(card, _)| card)
        .collect();
        let texts = HashMap::new();
        let live_pool = build_pool_from_cards(&cards, &texts);
        let preview = build_season_15_preview_pool(&cards, &texts);
        assert!(
            !live_pool
                .iter()
                .any(|card| card.name == "Relentless Deflector")
        );
        assert!(
            !preview
                .iter()
                .any(|card| card.name == "Relentless Deflector")
        );
        assert!(live_pool.iter().any(|card| card.id == "BGS_078"));
        assert!(live_pool.iter().any(|card| card.id == "BG37_005"));
        assert!(
            preview
                .iter()
                .any(|card| card.id == "BG35_149" && card.is_spell)
        );
        let macaw = preview.iter().find(|card| card.id == "BGS_078").unwrap();
        assert_eq!((macaw.tier, macaw.attack, macaw.health), (4, 4, 3));
        assert_eq!((macaw.golden_attack, macaw.golden_health), (8, 6));

        let mut sim = SimulatorView {
            sandbox_season_15: true,
            ..SimulatorView::default()
        };
        assert!(sim.apply_gallery_insert(
            Side::Friendly,
            0,
            &payload_from_pool_card(macaw),
            true,
            &cards,
        ));
        sim.friendly[0].minion.health = Some(15);
        let (scenario, _) = sim.build_scenario_and_mode(&cards);
        let unit = &scenario.friendly.minions[0];
        assert_eq!((unit.tier, unit.attack, unit.health), (4, 8, 15));
        assert_eq!(unit.base_health, Some(6));

        let mut updated = cards;
        let gunner = updated
            .iter_mut()
            .find(|card| card.id == "BG31_149")
            .unwrap();
        gunner.health = Some(2);
        let updated_pool = build_pool_from_cards(&updated, &texts);
        let gunner = updated_pool
            .iter()
            .find(|card| card.id == "BG31_149")
            .unwrap();
        assert_eq!(gunner.health, 2);
    }

    #[test]
    fn gallery_dnd_insert_replace_shift_golden_and_off_board_delete() {
        let cards = test_cards();
        let mut sim = SimulatorView::default();
        let payload_a = GalleryDragPayload {
            card_id: "BG31_809".to_owned(),
            name: "Turquoise Skitterer".to_owned(),
            tier: 4,
            attack: 2,
            health: 4,
            golden_attack: 4,
            golden_health: 8,
            mechanics: vec!["Deathrattle".to_owned()],
        };
        let payload_b = GalleryDragPayload {
            card_id: "BGS_041".to_owned(),
            name: "Kalecgos, Arcane Aspect".to_owned(),
            tier: 6,
            attack: 4,
            health: 12,
            golden_attack: 8,
            golden_health: 24,
            mechanics: Vec::new(),
        };

        // 1. Normal insert at slot 0
        assert!(sim.apply_gallery_insert(Side::Friendly, 0, &payload_a, false, &cards));
        assert_eq!(sim.friendly.len(), 1);
        assert_eq!(sim.friendly[0].minion.card_id.as_deref(), Some("BG31_809"));
        assert_eq!(sim.friendly[0].minion.golden, Some(false));
        assert_eq!(sim.friendly[0].minion.attack, Some(2));
        assert_eq!(sim.friendly[0].minion.health, Some(4));

        // 2. Shift-drop Golden insert at slot 1
        assert!(sim.apply_gallery_insert(Side::Friendly, 1, &payload_a, true, &cards));
        assert_eq!(sim.friendly.len(), 2);
        assert_eq!(
            sim.friendly[1].minion.card_id.as_deref(),
            Some("BG31_809_G")
        );
        assert_eq!(sim.friendly[1].minion.golden, Some(true));
        assert_eq!(sim.friendly[1].minion.attack, Some(4));
        assert_eq!(sim.friendly[1].minion.health, Some(8));

        // 3. In-place replace on slot 0 preserves slot index and length
        let prev_len = sim.friendly.len();
        assert!(sim.apply_gallery_replace(Side::Friendly, 0, &payload_b, true, &cards));
        assert_eq!(sim.friendly.len(), prev_len);
        assert_eq!(sim.friendly[0].minion.card_id.as_deref(), Some("BGS_041_G"));
        assert_eq!(sim.friendly[0].minion.golden, Some(true));
        assert_eq!(sim.friendly[0].minion.attack, Some(8));
        assert_eq!(sim.friendly[0].minion.position, 1);
        assert_eq!(sim.friendly[1].minion.position, 2);

        // 4. Off-board remove deletes minion cleanly and reindexes
        assert!(sim.apply_board_remove(Side::Friendly, 0));
        assert_eq!(sim.friendly.len(), 1);
        assert_eq!(sim.friendly[0].minion.position, 1);
        assert_eq!(
            sim.friendly[0].minion.card_id.as_deref(),
            Some("BG31_809_G")
        );
    }

    #[test]
    fn ghost_hero_renders_ghost_badge_and_cluster_clicks_switch_rail_mode() {
        use super::super::theme::setup_fonts;
        use crate::hdt_overlay::pool::load_bg36_pool;
        use std::collections::HashMap;

        fn collect_shape_texts(shape: &egui::Shape, out: &mut Vec<String>) {
            match shape {
                egui::Shape::Text(ts) => out.push(ts.galley.text().to_owned()),
                egui::Shape::Vec(v) => {
                    for s in v {
                        collect_shape_texts(s, out);
                    }
                }
                _ => {}
            }
        }

        let ctx = egui::Context::default();
        setup_fonts(&ctx);
        let cards = Arc::new(test_cards());
        let mut assets = SharedAssets::new(ctx.clone(), cards.clone(), Arc::new(HashMap::new()));
        let pool = load_bg36_pool();
        let (sim_tx, _sim_rx) = channel();
        let sim_gen = AtomicU64::new(1);

        let mut req = make_beetle_round_request();
        req.round.opponent_hp = 999;
        req.combat.as_mut().unwrap().observed_ghost = Some(true);
        let mut sim = SimulatorView::default();
        sim.load_round(req, &cards, &sim_tx, &sim_gen);
        assert!(sim.opponent_is_ghost);

        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0));
        let mut editing = true;
        let mut drawer_open = true;
        let render_once = |ctx: &egui::Context,
                           sim: &mut SimulatorView,
                           assets: &mut SharedAssets,
                           editing: &mut bool,
                           drawer_open: &mut bool,
                           input: egui::RawInput| {
            ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let rect = ui.available_rect_before_wrap();
                    sim.show_embedded_scene(
                        ui,
                        rect,
                        editing,
                        drawer_open,
                        1.0,
                        true,
                        assets,
                        &pool,
                        &sim_tx,
                        &sim_gen,
                        Palette::of(ctx),
                    );
                });
            })
        };

        let _ = render_once(
            &ctx,
            &mut sim,
            &mut assets,
            &mut editing,
            &mut drawer_open,
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
        );
        let output = render_once(
            &ctx,
            &mut sim,
            &mut assets,
            &mut editing,
            &mut drawer_open,
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
        );

        let mut texts = Vec::new();
        for cs in &output.shapes {
            collect_shape_texts(&cs.shape, &mut texts);
        }
        assert!(
            texts.iter().any(|t| t == "Ghost"),
            "expected Ghost badge on ghost opponent hero portrait, texts={texts:?}"
        );
        assert!(
            !texts.iter().any(|t| t.contains("999")),
            "ghost opponent should not show HP 999, texts={texts:?}"
        );

        // Locate Opponent Hero Cluster interactive widgets from painted text anchors and click them
        let find_pos = |needle: &str| -> Option<Pos2> {
            fn walk(s: &egui::Shape, needle: &str) -> Option<Pos2> {
                match s {
                    egui::Shape::Text(ts) if ts.galley.text() == needle => {
                        Some(ts.pos + ts.galley.size() * 0.5)
                    }
                    egui::Shape::Vec(v) => v.iter().find_map(|inner| walk(inner, needle)),
                    _ => None,
                }
            }
            output.shapes.iter().find_map(|cs| walk(&cs.shape, needle))
        };

        // Opponent "HP" Hero Power socket center -> switches rail_mode to HeroPowers(Opponent)
        if let Some(hp_socket_pos) = find_pos("HP") {
            let mut click = egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            click.events.push(egui::Event::PointerMoved(hp_socket_pos));
            click.events.push(egui::Event::PointerButton {
                pos: hp_socket_pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            });
            click.events.push(egui::Event::PointerButton {
                pos: hp_socket_pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            });
            let _ = render_once(
                &ctx,
                &mut sim,
                &mut assets,
                &mut editing,
                &mut drawer_open,
                click,
            );
            assert_eq!(sim.rail_mode, RightRailMode::HeroPowers(Side::Opponent));
        } else {
            panic!("missing Hero Power socket label in Opponent cluster");
        }

        // Click `<- Minions` back chip to return to Minions mode
        let out_hp = render_once(
            &ctx,
            &mut sim,
            &mut assets,
            &mut editing,
            &mut drawer_open,
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
        );
        let back_pos = out_hp
            .shapes
            .iter()
            .find_map(|cs| {
                fn walk(s: &egui::Shape) -> Option<Pos2> {
                    match s {
                        egui::Shape::Text(ts) if ts.galley.text() == "<- Minions" => {
                            Some(ts.pos + ts.galley.size() * 0.5)
                        }
                        egui::Shape::Vec(v) => v.iter().find_map(walk),
                        _ => None,
                    }
                }
                walk(&cs.shape)
            })
            .expect("missing <- Minions back chip");
        let mut back_click = egui::RawInput {
            screen_rect: Some(screen),
            ..Default::default()
        };
        back_click.events.push(egui::Event::PointerMoved(back_pos));
        back_click.events.push(egui::Event::PointerButton {
            pos: back_pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        });
        back_click.events.push(egui::Event::PointerButton {
            pos: back_pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        });
        let _ = render_once(
            &ctx,
            &mut sim,
            &mut assets,
            &mut editing,
            &mut drawer_open,
            back_click,
        );
        assert!(matches!(sim.rail_mode, RightRailMode::Minions(_)));
    }

    #[test]
    fn live_sim_payload_combines_live_friendly_with_latest_opponent_and_compiles_precombat() {
        use super::super::models::build_live_sim_payload;
        use bg_state_engine::{Hero, LiveFriendlyState, Phase, Snapshot};
        use std::collections::BTreeMap;

        let cards = test_cards();
        let req = make_beetle_round_request();
        let opp_combat = req.combat.expect("round combat");
        let live_board = vec![
            Minion {
                entity_id: 101,
                card_id: Some("BGS_041".to_owned()),
                position: 1,
                attack: Some(500),
                health: Some(600),
                keywords: vec!["TAUNT".to_owned()],
                golden: Some(false),
                tavern_tier: Some(6),
                enchantments: Vec::new(),
            },
            Minion {
                entity_id: 102,
                card_id: Some("BG31_809".to_owned()),
                position: 2,
                attack: Some(12),
                health: Some(14),
                keywords: vec!["DEATHRATTLE".to_owned()],
                golden: Some(false),
                tavern_tier: Some(4),
                enchantments: Vec::new(),
            },
        ];

        let snapshot = Snapshot {
            match_number: 3,
            mode: "BG".to_owned(),
            phase: Phase::Recruit,
            round: 16,
            local_seat: Some(1),
            local_hero: Some("BG32_HERO_001".to_owned()),
            teammate: None,
            observed_placement: None,
            next_opponent_seat: Some(2),
            reported_timeout_seconds: None,
            recruit_timer: None,
            phase_clock_ms: None,
            friendly: live_board.clone(),
            lobby_heroes: vec![Hero {
                entity_id: 1,
                seat: Some(1),
                card_id: Some("BG32_HERO_001".to_owned()),
                tavern_tier: Some(6),
                leaderboard_place: 1,
                visual_leaderboard_place: None,
                triples: Some(2),
                health: Some(28),
                last_seen_round: None,
            }],
            fights: vec![opp_combat],
            triples: Vec::new(),
            upgrades: Vec::new(),
            actions: Vec::new(),
            scaling: BTreeMap::new(),
            hs_build: 0,
            season_tag: String::new(),
            active_mechanic: String::new(),
            decisions: Vec::new(),
            modifiers: Vec::new(),
            active_tribes: Vec::new(),
            tier7_active: false,
            visual_phase: None,
            game_seed: None,
        };

        let mut lf = LiveFriendlyState {
            seat: 1,
            hero_card_id: Some("BG32_HERO_001".to_owned()),
            board: live_board,
            fighter: Fighter {
                tavern_tier: Some(6),
                effective_health: Some(28),
                beetle_attack_bonus: Some(10),
                beetle_health_bonus: Some(10),
                ..Fighter::default()
            },
            side_snapshot: SideSnapshot {
                seat: 1,
                trinkets: vec![EntityState {
                    entity_id: 401,
                    card_id: Some("BG30_MagicItem_416".to_owned()),
                    ..EntityState::default()
                }],
                ..SideSnapshot::default()
            },
            anomalies: Vec::new(),
            game: None,
            damage_cap: Some(DamageCap::Uncapped),
        };

        let p1 = build_live_sim_payload(&snapshot, Some(&lf), &cards)
            .expect("live payload during Recruit");
        let p1_repeat =
            build_live_sim_payload(&snapshot, Some(&lf), &cards).expect("identical live payload");
        assert_eq!(p1.signature, p1_repeat.signature);
        assert_eq!(p1.opponent_round, Some(15));
        assert_eq!(p1.opponent_hero, "Marin the Manager");
        assert_eq!(p1.friendly_board.len(), 2);
        assert_eq!(p1.opponent_board.len(), 1);
        assert_eq!(p1.friendly_modifiers, vec!["BG30_MagicItem_416".to_owned()]);

        let combat = p1.synthetic_combat.as_ref().expect("synthetic combat");
        let snap = combat.snapshot.as_ref().expect("combined snapshot");
        assert!(snap.friendly.logged_entities.is_empty());
        assert!(snap.opposing.logged_entities.is_empty());
        let scenario = observed::scenario_from_combat(combat, &cards, StartMode::PreCombat)
            .expect("PreCombat compilation of live friendly vs latest opponent");
        assert_eq!(scenario.friendly.minions.len(), 2);
        assert_eq!(scenario.friendly.minions[0].attack, 500);
        assert_eq!(scenario.opponent.beetle_bonus, (217, 216));

        // Buffing a friendly minion changes the signature cleanly
        lf.board[0].attack = Some(555);
        let p2 =
            build_live_sim_payload(&snapshot, Some(&lf), &cards).expect("updated live payload");
        assert_ne!(p1.signature, p2.signature);
    }

    #[test]
    fn live_auto_mode_syncs_preserves_optimizer_access_and_pauses_only_on_manual_edits() {
        use super::super::models::build_live_sim_payload;
        use super::super::theme::setup_fonts;
        use crate::hdt_overlay::pool::load_bg36_pool;
        use bg_state_engine::{Hero, LiveFriendlyState, Phase, Snapshot};
        use std::collections::{BTreeMap, HashMap};

        let ctx = egui::Context::default();
        setup_fonts(&ctx);
        let cards = Arc::new(test_cards());
        let mut assets = SharedAssets::new(ctx.clone(), cards.clone(), Arc::new(HashMap::new()));
        let pool = load_bg36_pool();
        let (sim_tx, _sim_rx) = channel();
        let sim_gen = AtomicU64::new(1);

        let req = make_beetle_round_request();
        let opp_combat = req.combat.clone().expect("round combat");
        let make_payload = |atk0: i32, round: u32| {
            let live_board = vec![
                Minion {
                    entity_id: 201,
                    card_id: Some("BGS_041".to_owned()),
                    position: 1,
                    attack: Some(atk0),
                    health: Some(200),
                    keywords: vec!["TAUNT".to_owned()],
                    golden: Some(false),
                    tavern_tier: Some(6),
                    enchantments: Vec::new(),
                },
                Minion {
                    entity_id: 202,
                    card_id: Some("BG31_809".to_owned()),
                    position: 2,
                    attack: Some(20),
                    health: Some(20),
                    keywords: vec!["DEATHRATTLE".to_owned()],
                    golden: Some(false),
                    tavern_tier: Some(4),
                    enchantments: Vec::new(),
                },
            ];
            let snapshot = Snapshot {
                match_number: 9,
                mode: "BG".to_owned(),
                phase: Phase::Recruit,
                round,
                local_seat: Some(1),
                local_hero: Some("BG32_HERO_001".to_owned()),
                teammate: None,
                observed_placement: None,
                next_opponent_seat: Some(2),
                reported_timeout_seconds: None,
                recruit_timer: None,
                phase_clock_ms: None,
                friendly: live_board.clone(),
                lobby_heroes: vec![Hero {
                    entity_id: 1,
                    seat: Some(1),
                    card_id: Some("BG32_HERO_001".to_owned()),
                    tavern_tier: Some(6),
                    leaderboard_place: 1,
                    visual_leaderboard_place: None,
                    triples: Some(0),
                    health: Some(30),
                    last_seen_round: None,
                }],
                fights: vec![opp_combat.clone()],
                triples: Vec::new(),
                upgrades: Vec::new(),
                actions: Vec::new(),
                scaling: BTreeMap::new(),
                hs_build: 0,
                season_tag: String::new(),
                active_mechanic: String::new(),
                decisions: Vec::new(),
                modifiers: Vec::new(),
                active_tribes: Vec::new(),
                tier7_active: false,
                visual_phase: None,
                game_seed: None,
            };
            let lf = LiveFriendlyState {
                seat: 1,
                hero_card_id: Some("BG32_HERO_001".to_owned()),
                board: live_board,
                fighter: Fighter {
                    tavern_tier: Some(6),
                    effective_health: Some(30),
                    ..Fighter::default()
                },
                side_snapshot: SideSnapshot {
                    seat: 1,
                    ..SideSnapshot::default()
                },
                anomalies: Vec::new(),
                game: None,
                damage_cap: Some(DamageCap::Uncapped),
            };
            build_live_sim_payload(&snapshot, Some(&lf), &cards).expect("live payload")
        };

        let p1 = make_payload(100, 16);
        let p2 = make_payload(140, 16);
        assert_ne!(p1.signature, p2.signature);

        let mut sim = SimulatorView::default();
        assert!(sim.live_sync);
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0));
        let mut editing = true;
        let mut drawer_open = true;
        let render_live = |ctx: &egui::Context,
                           sim: &mut SimulatorView,
                           assets: &mut SharedAssets,
                           editing: &mut bool,
                           drawer_open: &mut bool,
                           payload: Option<&LiveSimPayload>| {
            if let Some(p) = payload {
                sim.sync_live_payload(p, None, assets.cards(), &sim_tx, &sim_gen);
            }
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let rect = ui.available_rect_before_wrap();
                        sim.show_embedded_scene(
                            ui,
                            rect,
                            editing,
                            drawer_open,
                            1.0,
                            true,
                            assets,
                            &pool,
                            &sim_tx,
                            &sim_gen,
                            Palette::of(ctx),
                        );
                    });
                },
            );
        };

        // 1. Auto-sync loads live payload on first render and selects minion 202 when chosen
        render_live(
            &ctx,
            &mut sim,
            &mut assets,
            &mut editing,
            &mut drawer_open,
            Some(&p1),
        );
        assert!(sim.live_sync);
        assert_eq!(sim.friendly.len(), 2);
        assert_eq!(sim.friendly[0].minion.attack, Some(100));
        let second_tok = sim.friendly[1].id;
        sim.selected = Some((Side::Friendly, second_tok));

        // 2. Optimizer runs inside Live Auto mode WITHOUT pausing live_sync
        sim.dispatch_optimize_order(&cards, &sim_tx);
        assert!(sim.live_sync, "Optimize Order must not disable Live Auto");
        let opt_req = sim.pending_opt_req.expect("pending optimize request");
        sim.handle_sim_output(
            SimOutput::OptimizeResult {
                request_id: opt_req,
                outcome: OptimizeOutcome {
                    best_order: vec![1, 0],
                    reordered_friendly: Vec::new(),
                    baseline_win_pct: 40.0,
                    delta_win_pct: 5.0,
                    delta_avg_dmg_taken: -1.0,
                    best_summary: SimSummary::default(),
                    note: "Checked 2 unique orders in 2 ms".to_owned(),
                },
            },
            &sim_gen,
        );
        assert!(sim.is_order_optimal);
        assert!(sim.live_sync);
        sim.order_anim = None; // animation finished

        // Same live signature holds the optimal order visible without clobbering
        render_live(
            &ctx,
            &mut sim,
            &mut assets,
            &mut editing,
            &mut drawer_open,
            Some(&p1),
        );
        assert!(sim.is_order_optimal);
        assert!(sim.live_sync);

        // 3. New live board update refreshes automatically, preserves selected entity_id=202, and unlocks Optimizer
        render_live(
            &ctx,
            &mut sim,
            &mut assets,
            &mut editing,
            &mut drawer_open,
            Some(&p2),
        );
        assert!(sim.live_sync);
        assert!(!sim.is_order_optimal);
        assert_eq!(sim.friendly[0].minion.attack, Some(140));
        let sel_tok = sim.selected.expect("preserved selection").1;
        let sel_eid = sim
            .friendly
            .iter()
            .find(|m| m.id == sel_tok)
            .map(|m| m.minion.entity_id);
        assert_eq!(sel_eid, Some(202));

        // 4. Manual sandbox edit pauses live_sync so p2 doesn't overwrite what-if changes
        sim.friendly[0].minion.attack = Some(999);
        sim.mark_manual_edit(None, &cards, &sim_tx, &sim_gen, true);
        assert!(!sim.live_sync);
        assert!(sim.live_sync_paused_by_edit);
        render_live(
            &ctx,
            &mut sim,
            &mut assets,
            &mut editing,
            &mut drawer_open,
            Some(&p2),
        );
        assert_eq!(sim.friendly[0].minion.attack, Some(999));

        // 5. Historical load_round clears live_sync
        sim.load_round(req, &cards, &sim_tx, &sim_gen);
        assert!(!sim.live_sync);
    }

    #[test]
    fn live_mode_auto_resumes_on_combat_start_and_tracks_paused_changes() {
        let cards = test_cards();
        let (sim_tx, _sim_rx) = channel();
        let sim_gen = AtomicU64::new(0);
        let mut sim = SimulatorView::default();

        let mk_payload = |sig: u64, phase: bg_state_engine::Phase, atk: i32| LiveSimPayload {
            signature: sig,
            match_number: 2,
            round: 7,
            phase,
            friendly_hero_card_id: "HERO_LIVE".to_owned(),
            friendly_hero: "Galewing".to_owned(),
            opponent_round: Some(6),
            opponent_hero_card_id: "HERO_OPP".to_owned(),
            opponent_hero: "Xyrella".to_owned(),
            opponent_is_ghost: false,
            damage_cap: 15,
            friendly_tier: 4,
            opponent_tier: 4,
            friendly_hp: 30,
            opponent_hp: 25,
            friendly_armor: 0,
            opponent_armor: 0,
            friendly_hero_power: None,
            opponent_hero_power: None,
            friendly_board: vec![Minion {
                entity_id: 101,
                card_id: Some("BG_TEST_A".to_owned()),
                position: 1,
                attack: Some(atk),
                health: Some(20),
                keywords: Vec::new(),
                golden: Some(false),
                tavern_tier: Some(3),
                enchantments: Vec::new(),
            }],
            opponent_board: vec![Minion {
                entity_id: 102,
                card_id: Some("BG_TEST_B".to_owned()),
                position: 1,
                attack: Some(15),
                health: Some(15),
                keywords: Vec::new(),
                golden: Some(false),
                tavern_tier: Some(3),
                enchantments: Vec::new(),
            }],
            friendly_modifiers: Vec::new(),
            opponent_modifiers: Vec::new(),
            active_tribes: Vec::new(),
            opponent_is_first_attack_snapshot: false,
            synthetic_combat: None,
        };

        let r1 = mk_payload(100, bg_state_engine::Phase::Recruit, 20);
        let r2 = mk_payload(200, bg_state_engine::Phase::Recruit, 25);
        let r3 = mk_payload(300, bg_state_engine::Phase::Recruit, 30);
        let combat = mk_payload(400, bg_state_engine::Phase::Combat, 35);

        sim.sync_live_payload(&r1, None, &cards, &sim_tx, &sim_gen);
        assert!(sim.live_sync);
        assert!(!sim.is_live_paused_by_edit());

        // Manual edit pauses live_sync and counts distinct recruit board changes while paused.
        sim.friendly[0].minion.attack = Some(999);
        sim.mark_manual_edit(None, &cards, &sim_tx, &sim_gen, true);
        assert!(sim.is_live_paused_by_edit());

        sim.sync_live_payload(&r2, None, &cards, &sim_tx, &sim_gen);
        sim.sync_live_payload(&r2, None, &cards, &sim_tx, &sim_gen); // duplicate ignored
        sim.sync_live_payload(&r3, None, &cards, &sim_tx, &sim_gen);
        assert_eq!(sim.live_changes_while_paused(), 2);
        assert_eq!(sim.friendly[0].minion.attack, Some(999));

        // Transition into Combat auto-resumes live sync cleanly.
        sim.sync_live_payload(&combat, None, &cards, &sim_tx, &sim_gen);
        assert!(sim.live_sync);
        assert!(!sim.is_live_paused_by_edit());
        assert_eq!(sim.live_changes_while_paused(), 0);
        assert_eq!(sim.friendly[0].minion.attack, Some(35));
    }

    #[test]
    fn result_delta_hidden_below_one_percent() {
        let sim_gen = AtomicU64::new(5);
        let mut sim = SimulatorView {
            summary: Some(SimSummary {
                win_pct: 50.0,
                ..SimSummary::default()
            }),
            prev_summary_win_pct: Some(50.0),
            pending_sim_req: Some(10),
            ..Default::default()
        };

        // +0.8% delta < 1% -> hidden
        sim.handle_sim_output(
            SimOutput::ManualResult {
                generation: 5,
                request_id: 10,
                summary: SimSummary {
                    win_pct: 50.8,
                    tie_pct: 10.0,
                    loss_pct: 39.2,
                    ..SimSummary::default()
                },
                elapsed_ms: 2.0,
            },
            &sim_gen,
        );
        assert_eq!(sim.win_delta_since_last(), None);

        // +3.2% delta >= 1% -> exposed
        sim.prev_summary_win_pct = Some(50.0);
        sim.pending_sim_req = Some(11);
        sim.handle_sim_output(
            SimOutput::ManualResult {
                generation: 5,
                request_id: 11,
                summary: SimSummary {
                    win_pct: 53.2,
                    tie_pct: 10.0,
                    loss_pct: 36.8,
                    ..SimSummary::default()
                },
                elapsed_ms: 2.0,
            },
            &sim_gen,
        );
        let d = sim.win_delta_since_last().expect("delta >= 1%");
        assert!((d - 3.2).abs() < 0.01);
    }

    #[test]
    fn best_order_from_audit_starts_order_animation() {
        let cards = test_cards();
        let (sim_tx, _sim_rx) = channel();
        let mut sim = SimulatorView::default();
        let mut req = make_beetle_round_request();
        req.round.predicted_win_pct = Some(40.0);
        req.order_audit = Some(RoundOrderAuditRow {
            round: 15,
            played_order: vec![0, 1],
            best_order: vec![1, 0],
            played_win_pct: 40.0,
            best_win_pct: 52.0,
            played_death_pct: 10.0,
            best_death_pct: 5.0,
            played_avg_dmg_taken: 4.0,
            best_avg_dmg_taken: 2.5,
            played_rank: 2,
            unique_perms: 2,
        });
        sim.load_round_preview(req, "demo#1".to_owned(), &cards);
        assert!(sim.order_anim.is_none());

        sim.trigger_best_order(&cards, &sim_tx);
        assert!(
            sim.order_anim.is_some(),
            "known audit improvement should animate immediately"
        );
        assert!(sim.pending_opt_req.is_none());
        assert!(sim.is_order_optimal);
    }

    #[test]
    fn hero_skin_id_resolves_to_base_hero_name() {
        let mut cards = test_cards();
        cards.extend([
            Card {
                id: "BG23_HERO_303".to_owned(),
                dbf_id: 90_001,
                name: "Murloc Holmes".to_owned(),
                kind: "HERO".to_owned(),
                tier: None,
                attack: None,
                health: None,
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
            },
            Card {
                id: "BG23_HERO_303_SKIN_D".to_owned(),
                dbf_id: 90_002,
                name: "Detective Holmes".to_owned(),
                kind: "HERO".to_owned(),
                tier: None,
                attack: None,
                health: None,
                cost: None,
                pool_minion: false,
                pool_spell: false,
                duos_exclusive: false,
                buddy: false,
                hero_dbf_id: Some(90_001),
                normal_dbf_id: None,
                golden_dbf_id: None,
                races: Vec::new(),
                mechanics: Vec::new(),
            },
        ]);
        let ctx = egui::Context::default();
        let assets = SharedAssets::new(
            ctx,
            Arc::new(cards),
            Arc::new(std::collections::HashMap::new()),
        );
        let info = assets.hero_display_info("BG23_HERO_303_SKIN_D", "BG23_HERO_303_SKIN_D");
        assert_eq!(info.base_name, "Murloc Holmes");
        assert_eq!(info.skin_name.as_deref(), Some("Detective Holmes"));
    }

    #[test]
    fn revert_order_animates_back_and_clears_optimal_flag() {
        let cards = test_cards();
        let (sim_tx, _sim_rx) = channel();
        let sim_gen = AtomicU64::new(1);
        let mut sim = SimulatorView::default();
        let mut req = make_beetle_round_request();
        req.round.predicted_win_pct = Some(40.0);
        req.order_audit = Some(RoundOrderAuditRow {
            round: 15,
            played_order: vec![0, 1],
            best_order: vec![1, 0],
            played_win_pct: 40.0,
            best_win_pct: 52.0,
            played_death_pct: 10.0,
            best_death_pct: 5.0,
            played_avg_dmg_taken: 4.0,
            best_avg_dmg_taken: 2.5,
            played_rank: 2,
            unique_perms: 2,
        });
        sim.load_round_preview(req, "demo#1".to_owned(), &cards);
        let orig_ids: Vec<u64> = sim.friendly.iter().map(|m| m.id).collect();
        sim.trigger_best_order(&cards, &sim_tx);
        assert!(sim.can_revert_order());
        assert!(sim.is_order_optimal);

        // Complete the move as if the parabolic swap finished.
        let step = sim.order_anim.take().expect("order anim").current;
        let item = sim.friendly.remove(step.src_idx);
        sim.friendly.insert(step.dst_idx, item);
        assert_ne!(
            sim.friendly.iter().map(|m| m.id).collect::<Vec<_>>(),
            orig_ids
        );

        sim.revert_order(None, &cards, &sim_tx, &sim_gen);
        assert!(!sim.can_revert_order());
        assert!(!sim.is_order_optimal);
        assert!(
            sim.order_anim.is_some(),
            "reverting after optimal move should animate back to played order"
        );
    }

    #[test]
    fn slot_delta_pill_uses_unified_thresholds_and_hp_tiebreaker() {
        let pal = Palette::dark();
        let src_delta = SlotDelta {
            delta_win_pct: 5.0,
            delta_avg_dmg_taken: -2.0,
        };
        assert_eq!(
            format_slot_delta_pill(1, 1, src_delta, pal),
            ("0.0%".to_owned(), pal.text_muted)
        );

        // +0.8% is below the 1.0% audit bar -> stays muted 0.0%
        let sub_threshold = SlotDelta {
            delta_win_pct: 0.8,
            delta_avg_dmg_taken: -0.1,
        };
        assert_eq!(
            format_slot_delta_pill(2, 1, sub_threshold, pal),
            ("0.0%".to_owned(), pal.text_muted)
        );

        let significant_win = SlotDelta {
            delta_win_pct: 1.2,
            delta_avg_dmg_taken: -0.4,
        };
        assert_eq!(
            format_slot_delta_pill(2, 1, significant_win, pal),
            ("+1.2%".to_owned(), pal.hero_win)
        );

        // Flat win% (e.g. 0% / 100% win round) still surfaces meaningful avg HP deltas.
        let less_dmg = SlotDelta {
            delta_win_pct: 0.0,
            delta_avg_dmg_taken: -1.4,
        };
        assert_eq!(
            format_slot_delta_pill(2, 1, less_dmg, pal),
            ("-1.4 HP".to_owned(), pal.hero_win)
        );

        let more_dmg = SlotDelta {
            delta_win_pct: 0.0,
            delta_avg_dmg_taken: 0.6,
        };
        assert_eq!(
            format_slot_delta_pill(2, 1, more_dmg, pal),
            ("+0.6 HP".to_owned(), pal.hero_loss)
        );
    }

    #[test]
    fn hero_power_is_excluded_from_left_modifiers_and_tracks_swap_history() {
        let cards = test_cards();
        assert!(is_hero_power_card_id("TB_BaconShop_HP_038", &cards));
        assert!(is_hero_power_card_id("BG22_HERO_000p_Alt", &cards));
        assert!(!is_hero_power_card_id("BG30_MagicItem_416", &cards));

        let mut rounds = Vec::new();
        let mk_round = |rd: u32, opp_id: &str, f_hp: Option<&str>, o_hp: Option<&str>| RoundEntry {
            round: rd,
            opponent_hero_id: opp_id.to_owned(),
            opponent_hero: opp_id.to_owned(),
            opponent_ghost: false,
            opponent_tier: 4,
            friendly_tier: 4,
            friendly_hp: 30,
            opponent_hp: 30,
            predicted_win_pct: None,
            predicted_tie_pct: None,
            predicted_loss_pct: None,
            predicted_lethal_pct: None,
            predicted_death_pct: None,
            predicted_avg_dmg_dealt: None,
            predicted_avg_dmg_taken: None,
            first_attacker_win_pct: None,
            second_attacker_win_pct: None,
            pre_combat: false,
            partial_effects: 0,
            omitted_summary: String::new(),
            actual_damage: None,
            friendly_hero_power: f_hp.map(str::to_owned),
            opponent_hero_power: o_hp.map(str::to_owned),
            order_audit: None,
            friendly_board: Vec::new(),
            opponent_board: Vec::new(),
            has_combat: true,
        };

        rounds.push(mk_round(1, "OPP_A", Some("HP_ORIG"), Some("OPP_HP_1")));
        rounds.push(mk_round(5, "OPP_B", Some("HP_ORIG"), Some("OPP_B_HP_1")));
        rounds.push(mk_round(12, "OPP_A", Some("HP_NEW"), Some("OPP_HP_2")));
        rounds.push(mk_round(14, "OPP_B", Some("HP_NEW"), Some("OPP_B_HP_1")));

        let no_swap_hist = build_hero_power_history(&rounds, 5, CombatSide::Friendly, None);
        assert_eq!(
            no_swap_hist,
            vec![HeroPowerChange {
                round: 1,
                card_id: "HP_ORIG".to_owned(),
            }]
        );
        assert_eq!(format_hp_change_badge(&no_swap_hist), None);

        let one_swap = build_hero_power_history(&rounds, 14, CombatSide::Friendly, None);
        assert_eq!(
            one_swap,
            vec![
                HeroPowerChange {
                    round: 1,
                    card_id: "HP_ORIG".to_owned(),
                },
                HeroPowerChange {
                    round: 12,
                    card_id: "HP_NEW".to_owned(),
                },
            ]
        );
        assert_eq!(format_hp_change_badge(&one_swap).as_deref(), Some("Rd 12"));

        // Opponent history matches strictly the target opponent hero across non-consecutive fights.
        let opp_a_hist = build_hero_power_history(&rounds, 14, CombatSide::Opposing, Some("OPP_A"));
        assert_eq!(
            opp_a_hist,
            vec![
                HeroPowerChange {
                    round: 1,
                    card_id: "OPP_HP_1".to_owned(),
                },
                HeroPowerChange {
                    round: 12,
                    card_id: "OPP_HP_2".to_owned(),
                },
            ]
        );

        // Many swaps (e.g. 50) stay bounded in a single badge and truncated tooltip.
        let many: Vec<HeroPowerChange> = (1_u32..=51)
            .map(|r| HeroPowerChange {
                round: r,
                card_id: format!("HP_{r}"),
            })
            .collect();
        assert_eq!(
            format_hp_change_badge(&many).as_deref(),
            Some("50× · Rd 51")
        );
        let tip = format_hp_history_tooltip(&many, |id| id.to_owned());
        assert!(tip.contains("Hero Power History (50 swaps)"));
        assert!(tip.contains("… +40 earlier swaps"));
        assert!(tip.contains("Rd 1  HP_1 (original)"));
        assert!(tip.contains("Rd 51  → HP_51 (active)"));
    }

    #[test]
    fn soc_ghosts_extract_observed_dark_gift_and_hero_power_summons() {
        use bg_state_engine::EntityState;

        let doppelganger_ench = EntityState {
            entity_id: 900,
            card_id: Some("BG36_MidGameEffect_000t90e".to_owned()),
            ..Default::default()
        };
        let base_minion = Minion {
            entity_id: 10,
            card_id: Some("BG36_115".to_owned()),
            position: 1,
            attack: Some(12),
            health: Some(15),
            keywords: Vec::new(),
            golden: Some(false),
            tavern_tier: Some(4),
            enchantments: vec![doppelganger_ench],
        };
        let pre_board = vec![base_minion.clone()];

        let copy_minion = Minion {
            entity_id: 21,
            card_id: Some("BG36_115".to_owned()),
            position: 2,
            attack: Some(12),
            health: Some(15),
            keywords: Vec::new(),
            golden: Some(false),
            tavern_tier: Some(4),
            enchantments: Vec::new(),
        };
        let rage_summon = Minion {
            entity_id: 22,
            card_id: Some("BGS_041".to_owned()),
            position: 3,
            attack: Some(2),
            health: Some(4),
            keywords: Vec::new(),
            golden: Some(false),
            tavern_tier: Some(5),
            enchantments: Vec::new(),
        };
        let post_board = vec![base_minion, copy_minion, rage_summon];

        let ghosts =
            extract_observed_soc_ghosts(&pre_board, &post_board, &[], Some("TB_BaconShop_HP_103"));
        assert_eq!(ghosts.len(), 2);
        assert_eq!(ghosts[0].minion.card_id.as_deref(), Some("BG36_115"));
        assert_eq!(ghosts[0].source_slot, Some(0));
        assert_eq!(ghosts[0].insert_at, 1);
        assert_eq!(ghosts[0].source_label, "Doppelganger (Dark Gift)");
        assert!(ghosts[0].observed);
        assert_eq!(ghosts[1].minion.card_id.as_deref(), Some("BGS_041"));
        assert_eq!(ghosts[1].source_slot, None);
        assert_eq!(ghosts[1].insert_at, 1);
        assert_eq!(ghosts[1].source_label, "Embrace Your Rage (Hero Power)");
    }

    #[test]
    fn soc_ghosts_interleave_immediately_right_of_owners() {
        use bg_state_engine::EntityState;

        let make_minion = |eid: u32, cid: &str, atk: i32, hp: i32| Minion {
            entity_id: eid,
            card_id: Some(cid.to_owned()),
            position: 0,
            attack: Some(atk),
            health: Some(hp),
            keywords: Vec::new(),
            golden: Some(cid.ends_with("_G")),
            tavern_tier: Some(4),
            enchantments: Vec::new(),
        };

        let pre_board = vec![
            make_minion(10, "BG23_318", 37, 64),
            make_minion(11, "BG36_731_G", 369, 652),
            make_minion(12, "BG34_604", 30, 68),
            make_minion(13, "BG36_762_G", 2569, 4824),
            make_minion(14, "BG26_174", 35, 72),
        ];
        let post_board = vec![
            pre_board[0].clone(),
            pre_board[1].clone(),
            make_minion(91, "BG36_731_G", 369, 652),
            pre_board[2].clone(),
            pre_board[3].clone(),
            make_minion(92, "BG36_762_G", 2569, 1),
            pre_board[4].clone(),
        ];

        let ghosts = extract_observed_soc_ghosts(&pre_board, &post_board, &[], None);
        assert_eq!(ghosts.len(), 2);
        assert_eq!(ghosts[0].insert_at, 2);
        assert_eq!(ghosts[0].source_slot, Some(1));
        assert_eq!(ghosts[1].insert_at, 4);
        assert_eq!(ghosts[1].source_slot, Some(3));

        let (slots, real_visual_slot) = build_tabletop_slots(pre_board.len(), &ghosts);
        assert_eq!(
            slots,
            [
                TabletopSlot::Real(0),
                TabletopSlot::Real(1),
                TabletopSlot::Ghost(0),
                TabletopSlot::Real(2),
                TabletopSlot::Real(3),
                TabletopSlot::Ghost(1),
                TabletopSlot::Real(4),
            ]
        );
        assert_eq!(real_visual_slot[..5], [0, 1, 3, 4, 6]);

        let doppelganger_ench = EntityState {
            entity_id: 901,
            card_id: Some("BG36_MidGameEffect_000t90e".to_owned()),
            ..Default::default()
        };
        let mut owned = make_minion(11, "BG36_731_G", 369, 652);
        owned.enchantments.push(doppelganger_ench);
        let sim_board = vec![
            SimMinion {
                id: 1,
                minion: pre_board[0].clone(),
                orig_ui: None,
                orig_sim: None,
            },
            SimMinion {
                id: 2,
                minion: owned,
                orig_ui: None,
                orig_sim: None,
            },
            SimMinion {
                id: 3,
                minion: pre_board[2].clone(),
                orig_ui: None,
                orig_sim: None,
            },
        ];
        let predicted = predict_soc_ghosts(&sim_board, &[], Some("BG23_HERO_201p"));
        assert_eq!(predicted.len(), 2);
        assert_eq!(predicted[0].insert_at, 2);
        assert_eq!(predicted[1].insert_at, 3);
        let (pred_slots, _) = build_tabletop_slots(sim_board.len(), &predicted);
        assert_eq!(
            pred_slots,
            [
                TabletopSlot::Real(0),
                TabletopSlot::Real(1),
                TabletopSlot::Ghost(0),
                TabletopSlot::Real(2),
                TabletopSlot::Ghost(1),
                TabletopSlot::Empty,
                TabletopSlot::Empty,
            ]
        );
    }

    #[test]
    fn soc_ghosts_predict_dark_gift_trinket_and_hero_power_respecting_board_cap() {
        use bg_state_engine::EntityState;

        let doppelganger_ench = EntityState {
            entity_id: 900,
            card_id: Some("BG36_MidGameEffect_000t90e".to_owned()),
            ..Default::default()
        };
        let first = SimMinion {
            id: 1,
            minion: Minion {
                entity_id: 1,
                card_id: Some("BG36_115".to_owned()),
                position: 1,
                attack: Some(14),
                health: Some(18),
                keywords: Vec::new(),
                golden: Some(false),
                tavern_tier: Some(4),
                enchantments: vec![doppelganger_ench],
            },
            orig_ui: None,
            orig_sim: None,
        };
        let mods = vec!["BG30_MagicItem_972".to_owned()];
        let ghosts =
            predict_soc_ghosts(std::slice::from_ref(&first), &mods, Some("BG23_HERO_201p"));
        assert_eq!(ghosts.len(), 3);
        assert_eq!(ghosts[0].source_label, "Doppelganger (Dark Gift)");
        assert_eq!(ghosts[0].source_slot, Some(0));
        assert_eq!(ghosts[1].source_label, "Karazhan Chess Set");
        assert_eq!(ghosts[1].source_slot, Some(0));
        assert_eq!(ghosts[2].source_label, "Tentacular (Hero Power)");
        assert_eq!(ghosts[2].minion.card_id.as_deref(), Some("BG23_HERO_201pt"));

        // Full 7-minion board has 0 open slots -> 0 Start-of-Combat ghost tokens.
        let full: Vec<SimMinion> = (0..7)
            .map(|i| SimMinion {
                id: i as u64 + 1,
                orig_ui: None,
                orig_sim: None,
                minion: Minion {
                    entity_id: i as u32 + 1,
                    position: i as u8 + 1,
                    ..first.minion.clone()
                },
            })
            .collect();
        assert!(predict_soc_ghosts(&full, &mods, Some("BG23_HERO_201p")).is_empty());
    }

    #[test]
    fn selection_stays_clear_on_load_and_drawer_never_shifts_board() {
        use super::super::theme::setup_fonts;
        use crate::hdt_overlay::pool::load_bg36_pool;
        use std::collections::HashMap;

        fn collect_board_text_positions(
            shapes: &[egui::epaint::ClippedShape],
        ) -> Vec<(String, i32, i32)> {
            fn walk(shape: &egui::Shape, out: &mut Vec<(String, i32, i32)>) {
                match shape {
                    egui::Shape::Text(ts) => {
                        let txt = ts.galley.text().to_owned();
                        if !txt.is_empty() && ts.pos.x < 920.0 && ts.pos.y < 600.0 {
                            out.push((
                                txt,
                                (ts.pos.x * 10.0).round() as i32,
                                (ts.pos.y * 10.0).round() as i32,
                            ));
                        }
                    }
                    egui::Shape::Vec(v) => {
                        for s in v {
                            walk(s, out);
                        }
                    }
                    _ => {}
                }
            }
            let mut out = Vec::new();
            for clipped in shapes {
                walk(&clipped.shape, &mut out);
            }
            out
        }

        let ctx = egui::Context::default();
        setup_fonts(&ctx);
        let cards = Arc::new(test_cards());
        let mut assets = SharedAssets::new(ctx.clone(), cards.clone(), Arc::new(HashMap::new()));
        let pool = load_bg36_pool();
        let (sim_tx, _sim_rx) = channel();
        let sim_gen = AtomicU64::new(1);

        let req = make_beetle_round_request();
        let mut sim = SimulatorView::default();
        sim.load_round(req, &cards, &sim_tx, &sim_gen);
        assert!(sim.selected.is_none());
        assert!(!sim.has_edits());

        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0));
        let mut render_positions =
            |sim: &mut SimulatorView, editing: &mut bool, drawer_open: &mut bool| {
                let output = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            let rect = ui.available_rect_before_wrap();
                            sim.show_embedded_scene(
                                ui,
                                rect,
                                editing,
                                drawer_open,
                                1.0,
                                false,
                                &mut assets,
                                &pool,
                                &sim_tx,
                                &sim_gen,
                                Palette::of(ctx),
                            );
                        });
                    },
                );
                collect_board_text_positions(&output.shapes)
            };

        let mut editing = false;
        let mut drawer_open = false;
        let baseline = render_positions(&mut sim, &mut editing, &mut drawer_open);

        editing = true;
        drawer_open = true;
        let with_drawer = render_positions(&mut sim, &mut editing, &mut drawer_open);
        assert_eq!(
            baseline, with_drawer,
            "opening Library shifted board elements"
        );

        drawer_open = false;
        editing = false;
        let first_id = sim.friendly[0].id;
        sim.selected = Some((Side::Friendly, first_id));
        let with_selection = render_positions(&mut sim, &mut editing, &mut drawer_open);
        assert_eq!(
            baseline, with_selection,
            "selecting minion shifted board elements"
        );
        assert!(sim.selected.is_some());

        // Reset leaves selection empty and edits cleared.
        sim.reset_review_to_actual(&cards, &sim_tx, &sim_gen);
        assert!(sim.selected.is_none());
        assert!(!sim.has_edits());
    }

    #[test]
    fn tech_popout_rect_anchors_above_button_without_overlapping_below() {
        let viewport = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0));
        let anchor = Rect::from_min_size(Pos2::new(112.0, 620.0), Vec2::new(76.0, 22.0));
        let size = Vec2::new(174.0, 142.0);
        let r = compute_tech_popout_rect(anchor, size, viewport);
        assert_eq!(r.left(), 112.0);
        assert_eq!(r.bottom(), 614.0);
        assert!(r.bottom() <= anchor.top());

        // Right-edge clamped inside viewport margin
        let right_anchor = Rect::from_min_size(Pos2::new(1180.0, 620.0), Vec2::new(76.0, 22.0));
        let r_right = compute_tech_popout_rect(right_anchor, size, viewport);
        assert!(r_right.right() <= viewport.right() - 8.0);
        assert!(r_right.bottom() <= right_anchor.top());

        // Top-edge clamped inside viewport margin
        let top_anchor = Rect::from_min_size(Pos2::new(100.0, 40.0), Vec2::new(76.0, 22.0));
        let r_top = compute_tech_popout_rect(top_anchor, size, viewport);
        assert!(r_top.top() >= viewport.top() + 8.0);
    }

    #[test]
    fn tech_token_popout_anchors_above_button_and_switches_cleanly() {
        use super::super::theme::setup_fonts;
        use std::collections::HashMap;

        let ctx = egui::Context::default();
        setup_fonts(&ctx);
        let cards = Arc::new(test_cards());
        let mut assets = SharedAssets::new(ctx.clone(), cards.clone(), Arc::new(HashMap::new()));
        let (sim_tx, _sim_rx) = channel();
        let sim_gen = AtomicU64::new(1);

        let req = make_beetle_round_request();
        let mut sim = SimulatorView::default();
        sim.load_round(req, &cards, &sim_tx, &sim_gen);
        let orig_len = sim.friendly.len();
        let orig_cards: Vec<Option<String>> = sim
            .friendly
            .iter()
            .map(|m| m.minion.card_id.clone())
            .collect();

        let leeroy = TechSuggestion {
            label: "Leeroy the Reckless".to_owned(),
            card_id: Some("BG23_318".to_owned()),
            add_keyword: None,
            slot: 0,
            target_idx: 0,
            delta_win_pct: 5.1,
            new_win_pct: 55.1,
        };
        let spore = TechSuggestion {
            label: "Deadly Spore".to_owned(),
            card_id: Some("BGS_131".to_owned()),
            add_keyword: None,
            slot: 1,
            target_idx: 0,
            delta_win_pct: 1.6,
            new_win_pct: 51.6,
        };
        sim.tech_suggestions = Some(vec![leeroy.clone(), spore.clone()]);
        sim.tech_popout_open = true;

        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0));
        let anchor = Rect::from_min_size(Pos2::new(112.0, 660.0), Vec2::new(76.0, 22.0));
        let mut pop_rect = None;
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    pop_rect = sim.show_tech_token_popout(
                        ui,
                        anchor,
                        &mut assets,
                        &sim_tx,
                        &sim_gen,
                        Palette::of(ctx),
                    );
                });
            },
        );

        let pop_rect = pop_rect.expect("tech popout should render");
        assert!(
            pop_rect.bottom() <= anchor.top(),
            "popout bottom ({}) must stay above Test tech button top ({})",
            pop_rect.bottom(),
            anchor.top()
        );
        assert!(
            (pop_rect.left() - anchor.left()).abs() < 1.0,
            "popout should align with Test tech button left edge"
        );

        assert!(sim.apply_tech_suggestion(&leeroy, &assets, false));
        assert_eq!(sim.friendly.len(), orig_len);
        assert_eq!(sim.friendly[0].minion.card_id.as_deref(), Some("BG23_318"));
        assert!(sim.selected.is_none());

        assert!(sim.apply_tech_suggestion(&spore, &assets, false));
        assert_eq!(sim.friendly.len(), orig_len);
        assert_eq!(sim.friendly[1].minion.card_id.as_deref(), Some("BGS_131"));
        assert_eq!(
            sim.friendly[0].minion.card_id.as_deref(),
            orig_cards[1].as_deref()
        );
        assert!(sim.selected.is_none());

        sim.revert_tech(None, &cards, &sim_tx, &sim_gen);
        let restored_cards: Vec<Option<String>> = sim
            .friendly
            .iter()
            .map(|m| m.minion.card_id.clone())
            .collect();
        assert_eq!(restored_cards, orig_cards);
        assert!(sim.pre_tech_friendly.is_none());
    }

    #[test]
    fn tech_precalc_stays_closed_until_clicked_and_caches_per_target() {
        let ctx = egui::Context::default();
        let cards = Arc::new(test_cards());
        let mut assets = SharedAssets::new(ctx.clone(), cards.clone(), Arc::new(HashMap::new()));
        let (sim_tx, sim_rx) = channel();
        let sim_gen = AtomicU64::new(1);

        let mut sim = SimulatorView::default();
        sim.load_round(make_beetle_round_request(), &cards, &sim_tx, &sim_gen);
        // Drain initial ManualSim jobs scheduled by load_round
        while sim_rx.try_recv().is_ok() {}
        sim.pending_sim_req = None;
        sim.summary = Some(SimSummary {
            completed: 1_000,
            win_pct: 52.0,
            ..SimSummary::default()
        });

        let cur_gen = sim_gen.load(Ordering::Acquire);
        sim.ensure_tech_precalc(&cards, &sim_tx, &sim_gen, true);
        let (job_gen, job_target, job_low_prio) = match sim_rx.try_recv().expect("precalc TechScan")
        {
            SimJob::TechScan {
                generation,
                target_idx,
                low_priority,
                ..
            } => (generation, target_idx, low_priority),
            _ => panic!("expected SimJob::TechScan"),
        };
        assert_eq!(job_gen, cur_gen);
        assert!(job_low_prio, "precalc scan must run at low priority");
        assert!(!sim.is_tech_popout_open());

        // Calling ensure_tech_precalc again while in-flight must not enqueue a second job
        sim.ensure_tech_precalc(&cards, &sim_tx, &sim_gen, true);
        assert!(sim_rx.try_recv().is_err());

        let sug = TechSuggestion {
            label: "Leeroy the Reckless".to_owned(),
            card_id: Some("BG23_318".to_owned()),
            add_keyword: None,
            slot: 0,
            target_idx: job_target,
            delta_win_pct: 4.2,
            new_win_pct: 56.2,
        };
        sim.handle_sim_output(
            SimOutput::TechScanResult {
                generation: job_gen,
                target_idx: job_target,
                suggestions: vec![sug],
            },
            &sim_gen,
        );
        // Precalculated result must stay quiet (popout closed) while button reports gain
        assert!(!sim.is_tech_popout_open());
        assert_eq!(
            sim.tech_button_state(&sim_gen),
            TechButtonState::HasGains {
                count: 1,
                top_delta: 4.2,
                top_label: "Leeroy the Reckless".to_owned(),
            }
        );

        let anchor = Rect::from_min_size(Pos2::new(112.0, 660.0), Vec2::new(76.0, 22.0));
        let mut pop_before_click = None;
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0))),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    pop_before_click = sim.show_tech_token_popout(
                        ui,
                        anchor,
                        &mut assets,
                        &sim_tx,
                        &sim_gen,
                        Palette::of(ctx),
                    );
                });
            },
        );
        assert!(pop_before_click.is_none());

        // Clicking opens instantly using cache with zero extra SimJobs
        sim.trigger_tech_scan(&cards, &sim_tx, &sim_gen);
        assert!(sim.is_tech_popout_open());
        assert!(sim_rx.try_recv().is_err());

        // Closing popout keeps cached precalculation intact
        sim.close_tech_popout();
        assert!(!sim.is_tech_popout_open());
        assert!(matches!(
            sim.tech_button_state(&sim_gen),
            TechButtonState::HasGains { .. }
        ));

        // Selecting a different target minion invalidates cache and scans the new target
        let other_idx = if job_target == 0 { 1 } else { 0 };
        sim.selected = Some((Side::Friendly, sim.friendly[other_idx].id));
        assert_eq!(sim.tech_button_state(&sim_gen), TechButtonState::Idle);
        sim.ensure_tech_precalc(&cards, &sim_tx, &sim_gen, true);
        match sim_rx.try_recv().expect("scan for newly selected target") {
            SimJob::TechScan {
                target_idx,
                low_priority,
                ..
            } => {
                assert_eq!(target_idx, other_idx);
                assert!(low_priority);
            }
            _ => panic!("expected SimJob::TechScan"),
        }
    }

    #[test]
    fn tech_precalc_short_circuits_at_high_winrate_with_zero_jobs() {
        let cards = test_cards();
        let (sim_tx, sim_rx) = channel();
        let sim_gen = AtomicU64::new(1);

        let mut sim = SimulatorView::default();
        sim.load_round(make_beetle_round_request(), &cards, &sim_tx, &sim_gen);
        while sim_rx.try_recv().is_ok() {}
        sim.pending_sim_req = None;
        sim.summary = Some(SimSummary {
            completed: 1_000,
            win_pct: 99.6,
            ..SimSummary::default()
        });

        sim.ensure_tech_precalc(&cards, &sim_tx, &sim_gen, true);
        assert!(
            sim_rx.try_recv().is_err(),
            "winrate >= 99.5% must short-circuit without dispatching SimJob::TechScan"
        );
        assert!(!sim.is_tech_popout_open());
        assert_eq!(sim.tech_button_state(&sim_gen), TechButtonState::NoGains);
    }

    #[test]
    fn manual_sim_partial_effects_checks_compiled_warband_and_polarity() {
        let mk_card = |id: &str, name: &str, kind: &str| Card {
            dbf_id: 1,
            id: id.to_owned(),
            name: name.to_owned(),
            kind: kind.to_owned(),
            tier: None,
            cost: None,
            attack: None,
            health: None,
            pool_minion: false,
            pool_spell: false,
            duos_exclusive: false,
            buddy: false,
            hero_dbf_id: None,
            normal_dbf_id: None,
            golden_dbf_id: None,
            races: Vec::new(),
            mechanics: Vec::new(),
        };
        let cards = vec![
            mk_card("TB_BaconShop_HP_069", "Wingmen", "HERO_POWER"),
            mk_card("BG20_HERO_282p", "Fragrant Phylactery", "HERO_POWER"),
            mk_card("BG22_HERO_305p", "Broodmother", "HERO_POWER"),
            mk_card(
                "BG35_MagicItem_732",
                "Soul Fermenter",
                "BATTLEGROUND_TRINKET",
            ),
            mk_card("BG22_HERO_000p", "Deadeye", "HERO_POWER"),
        ];

        let mut sim = SimulatorView::default();
        let (sim_tx, _sim_rx) = channel();
        let sim_gen = AtomicU64::new(1);
        sim.load_round(make_beetle_round_request(), &cards, &sim_tx, &sim_gen);
        sim.opponent_hero_power = Some("TB_BaconShop_HP_069".to_owned());

        let (mut scenario, _) = sim.build_scenario_and_mode(&cards);

        // 1. Wingmen: suppressed when compiled into scenario.opponent.effects.wingmen, warned otherwise
        scenario.opponent.effects.wingmen = true;
        assert_eq!(
            sim.collect_manual_sim_partial_effects(&scenario, StartMode::PreCombat, &cards),
            (0, Vec::new())
        );
        scenario.opponent.effects.wingmen = false;
        let (cnt, details) =
            sim.collect_manual_sim_partial_effects(&scenario, StartMode::PreCombat, &cards);
        assert_eq!(cnt, 1);
        assert!(details[0].contains("Opponent Wingmen"));

        // 2. Fragrant Phylactery, Broodmother, and Soul Fermenter
        sim.opponent_hero_power = None;
        sim.friendly_hero_power = Some("BG20_HERO_282p".to_owned());
        scenario.friendly.effects.fragrant_phylactery =
            Some(bg_sim_core::FragrantPhylactery::LowestAttack);
        assert_eq!(
            sim.collect_manual_sim_partial_effects(&scenario, StartMode::PreCombat, &cards)
                .0,
            0
        );
        scenario.friendly.effects.fragrant_phylactery = None;
        assert_eq!(
            sim.collect_manual_sim_partial_effects(&scenario, StartMode::PreCombat, &cards)
                .0,
            1
        );

        sim.friendly_hero_power = Some("BG22_HERO_305p".to_owned());
        scenario.friendly.effects.side_avenges[0] = Some(bg_sim_core::SideAvenge {
            deaths: std::num::NonZeroU8::new(4).unwrap(),
            effect: bg_sim_core::SideAvengeEffect::SummonAttackingWhelp {
                attack: 2,
                health: 2,
                step_attack: 0,
                step_health: 0,
            },
        });
        scenario.friendly.effects.side_avenge_len = 1;
        assert_eq!(
            sim.collect_manual_sim_partial_effects(&scenario, StartMode::PreCombat, &cards)
                .0,
            0
        );
        scenario.friendly.effects.side_avenge_len = 0;
        assert_eq!(
            sim.collect_manual_sim_partial_effects(&scenario, StartMode::PreCombat, &cards)
                .0,
            1
        );

        sim.friendly_hero_power = None;
        sim.friendly_modifiers = vec!["BG35_MagicItem_732".to_owned()];
        scenario.friendly.effects.start_effects[0] =
            Some(bg_sim_core::SideStartEffect::SoulFermenter);
        scenario.friendly.effects.start_effects_len = 1;
        assert_eq!(
            sim.collect_manual_sim_partial_effects(&scenario, StartMode::PreCombat, &cards)
                .0,
            0
        );
        // In FirstAttackSnapshot mode, Soul Fermenter needs carryover stored minions
        assert_eq!(
            sim.collect_manual_sim_partial_effects(
                &scenario,
                StartMode::FirstAttackSnapshot,
                &cards
            )
            .0,
            1
        );

        // 3. BeforeFirstAttack polarity: simulated on FirstAttackSnapshot, warned on PreCombat
        sim.friendly_modifiers.clear();
        sim.opponent_hero_power = Some("BG22_HERO_000p".to_owned());
        assert_eq!(
            sim.collect_manual_sim_partial_effects(
                &scenario,
                StartMode::FirstAttackSnapshot,
                &cards
            )
            .0,
            0
        );
        assert_eq!(
            sim.collect_manual_sim_partial_effects(&scenario, StartMode::PreCombat, &cards)
                .0,
            1
        );
    }

    #[test]
    fn deity_display_minion_maps_card_ids_keywords_and_suppresses_tier_star() {
        use bg_sim_core::{Deity, DeityKind};

        let cthun = deity_display_minion(
            Deity {
                kind: DeityKind::CThun,
                golden: false,
                remaining: 4,
                attack: 42,
                health: 37,
            },
            false,
        );
        assert_eq!(cthun.card_id.as_deref(), Some("BGFYM_000"));
        assert_eq!((cthun.attack, cthun.health), (Some(42), Some(37)));
        assert_eq!(cthun.golden, Some(false));
        assert_eq!(cthun.tavern_tier, Some(0));
        assert!(cthun.keywords.is_empty());

        let nzoth = deity_display_minion(
            Deity {
                kind: DeityKind::NZoth,
                golden: true,
                remaining: 3,
                attack: 120,
                health: 150,
            },
            true,
        );
        assert_eq!(nzoth.card_id.as_deref(), Some("BGFYM_009_G"));
        assert_eq!(nzoth.golden, Some(true));
        assert_eq!(nzoth.tavern_tier, Some(0));
        assert!(nzoth.keywords.iter().any(|k| k == "TAUNT"));
        assert!(nzoth.keywords.iter().any(|k| k == "DEATHRATTLE"));
        assert!(nzoth.keywords.iter().any(|k| k == "REBORN"));

        let yshaarj = deity_display_minion(
            Deity {
                kind: DeityKind::YShaarj,
                golden: false,
                remaining: 4,
                attack: 88,
                health: 91,
            },
            false,
        );
        assert_eq!(yshaarj.card_id.as_deref(), Some("BGFYM_011"));
        assert!(!yshaarj.keywords.iter().any(|k| k == "TAUNT"));
        assert!(yshaarj.keywords.iter().any(|k| k == "DEATHRATTLE"));
    }

    #[test]
    fn active_awakening_deity_shows_only_when_summoned_in_fight() {
        use bg_sim_core::{Deity, DeityKind, Tribe};

        let mut sim = SimulatorView {
            sandbox_season_15: true,
            sandbox_deities: [
                Some(Deity {
                    kind: DeityKind::YShaarj,
                    golden: false,
                    remaining: 4,
                    attack: 1,
                    health: 1,
                }),
                Some(Deity {
                    kind: DeityKind::CThun,
                    golden: false,
                    remaining: 4,
                    attack: 250,
                    health: 220,
                }),
            ],
            ..SimulatorView::default()
        };

        // Friendly has 2 non-Reborn Murlocs; Opponent has 2 Reborn Aberrations (= 4 deaths).
        let mk_sim_minion = |id: u64, tribe: Tribe, reborn: bool| SimMinion {
            id,
            minion: Minion {
                entity_id: id as u32,
                card_id: None,
                position: id as u8,
                attack: Some(10),
                health: Some(10),
                keywords: if reborn {
                    vec!["REBORN".to_owned()]
                } else {
                    Vec::new()
                },
                golden: Some(false),
                tavern_tier: Some(3),
                enchantments: Vec::new(),
            },
            orig_ui: None,
            orig_sim: Some(bg_sim_core::Minion {
                attack: 10,
                health: 10,
                tribes: vec![tribe],
                ..bg_sim_core::Minion::default()
            }),
        };
        sim.friendly = vec![
            mk_sim_minion(1, Tribe::Murloc, false),
            mk_sim_minion(2, Tribe::Murloc, false),
        ];
        sim.opponent = vec![
            mk_sim_minion(3, Tribe::Aberration, true),
            mk_sim_minion(4, Tribe::Aberration, true),
        ];

        // Before simulation finishes: fallback checks board Aberration deaths (>= remaining).
        assert_eq!(sim.active_awakening_deity(Side::Friendly, &[]), None);
        let opp_pre = sim
            .active_awakening_deity(Side::Opponent, &[])
            .expect("2 Reborn Aberrations = 4 deaths -> C'Thun can awaken");
        assert_eq!(opp_pre.deity.attack, 250);

        // Once simulation finishes: authoritative awaken_pct drives visibility.
        sim.summary = Some(SimSummary {
            completed: 1_000,
            friendly_deity_awaken_pct: 0.0,
            opponent_deity_awaken_pct: 94.5,
            ..SimSummary::default()
        });
        assert_eq!(sim.active_awakening_deity(Side::Friendly, &[]), None);
        let opp_post = sim
            .active_awakening_deity(Side::Opponent, &[])
            .expect("94.5% awaken rate must display opponent Deity");
        assert_eq!(opp_post.deity.attack, 250);

        // Even with an Aberration board, if sim confirms 0% awaken rate (e.g., stomp), hide it.
        sim.summary = Some(SimSummary {
            completed: 1_000,
            friendly_deity_awaken_pct: 0.0,
            opponent_deity_awaken_pct: 0.0,
            ..SimSummary::default()
        });
        assert_eq!(sim.active_awakening_deity(Side::Opponent, &[]), None);
    }

    #[test]
    fn live_now_matches_first_attack_opponent_board_and_strips_resolved_soc() {
        use super::super::models::build_live_sim_payload;
        use bg_state_engine::{
            CombatSetup, CombatSide, CombatSnapshot, CombatStart, EntityState, Fighter,
            MatchModifier, ModifierKind, Phase, SideSnapshot, Snapshot,
        };
        use std::collections::BTreeMap;

        let mk_card = |id: &str, name: &str, kind: &str, tier: Option<u8>, mechs: &[&str]| Card {
            dbf_id: 1,
            id: id.to_owned(),
            name: name.to_owned(),
            kind: kind.to_owned(),
            tier,
            cost: None,
            attack: Some(10),
            health: Some(10),
            pool_minion: kind == "MINION",
            pool_spell: false,
            duos_exclusive: false,
            buddy: false,
            hero_dbf_id: None,
            normal_dbf_id: None,
            golden_dbf_id: None,
            races: Vec::new(),
            mechanics: mechs.iter().map(|s| (*s).to_owned()).collect(),
        };
        let mut cards = vec![
            mk_card(
                "BG31_HERO_802pt4",
                "Immortal",
                "MINION",
                Some(5),
                &["START_OF_COMBAT"],
            ),
            mk_card(
                "BGS_071",
                "Deflect-o-Bot",
                "MINION",
                Some(3),
                &["DIVINE_SHIELD", "TRIGGER_VISUAL"],
            ),
            mk_card("BG22_HERO_000p", "Deadeye", "HERO_POWER", None, &[]),
            mk_card(
                "BG30_MagicItem_917",
                "Rusty Trident",
                "BATTLEGROUND_TRINKET",
                None,
                &[],
            ),
        ];
        cards.sort_by(|a, b| a.id.cmp(&b.id));

        let opp_hp_entity = EntityState {
            entity_id: 900,
            card_id: Some("BG22_HERO_000p".to_owned()),
            zone: Some("PLAY".to_owned()),
            ..EntityState::default()
        };
        let opp_pre_board = vec![Minion {
            entity_id: 201,
            card_id: Some("BG31_HERO_802pt4".to_owned()),
            position: 1,
            attack: Some(38),
            health: Some(12),
            keywords: Vec::new(),
            golden: Some(false),
            tavern_tier: Some(5),
            enchantments: Vec::new(),
        }];
        let opp_first_attack_board = vec![Minion {
            entity_id: 201,
            card_id: Some("BG31_HERO_802pt4".to_owned()),
            position: 1,
            attack: Some(252),
            health: Some(94),
            keywords: Vec::new(),
            golden: Some(false),
            tavern_tier: Some(5),
            enchantments: Vec::new(),
        }];
        let friendly_board = vec![Minion {
            entity_id: 101,
            card_id: Some("BGS_071".to_owned()),
            position: 1,
            attack: Some(50),
            health: Some(50),
            keywords: Vec::new(),
            golden: Some(false),
            tavern_tier: Some(3),
            enchantments: Vec::new(),
        }];

        let mut opp_side = SideSnapshot {
            seat: 2,
            hero_powers: vec![opp_hp_entity],
            ..SideSnapshot::default()
        };
        opp_side.minions.push(EntityState {
            entity_id: 201,
            card_id: Some("BG31_HERO_802pt4".to_owned()),
            zone: Some("PLAY".to_owned()),
            ..EntityState::default()
        });
        let snap_pre = Arc::new(CombatSnapshot {
            friendly: SideSnapshot {
                seat: 1,
                minions: vec![EntityState {
                    entity_id: 101,
                    card_id: Some("BGS_071".to_owned()),
                    zone: Some("PLAY".to_owned()),
                    ..EntityState::default()
                }],
                ..SideSnapshot::default()
            },
            opposing: opp_side.clone(),
            ..CombatSnapshot::default()
        });
        let setup = CombatSetup {
            friendly: Fighter {
                tavern_tier: Some(6),
                effective_health: Some(20),
                blood_gem: Some(Default::default()),
                eternal_knight_deaths: Some(0),
                ..Fighter::default()
            },
            opposing: Fighter {
                tavern_tier: Some(6),
                effective_health: Some(24),
                blood_gem: Some(Default::default()),
                eternal_knight_deaths: Some(0),
                ..Fighter::default()
            },
            damage_cap: Some(bg_state_engine::DamageCap::Capped(15)),
            ..CombatSetup::default()
        };
        let fight = bg_state_engine::Combat {
            round: 11,
            clock: String::new(),
            expected_opponent_seat: Some(2),
            observed_opponent_seat: Some(2),
            observed_opponent_hero: Some("BG37_HERO_301".to_owned()),
            observed_ghost: Some(false),
            friendly: friendly_board.clone(),
            opposing: opp_first_attack_board.clone(),
            setup,
            observed_damage: Some(-15),
            snapshot: Some(Arc::clone(&snap_pre)),
            start: Some(Arc::new(CombatStart {
                clock: String::new(),
                friendly: friendly_board.clone(),
                opposing: opp_pre_board,
                setup,
                snapshot: Some(snap_pre),
            })),
            combat_resolved: true,
            lookahead_revision: 0,
            estimated_combat_secs: None,
        };
        let snapshot = Snapshot {
            match_number: 1,
            mode: "BG".to_owned(),
            round: 12,
            phase: Phase::Recruit,
            local_seat: Some(1),
            local_hero: Some("BG24_HERO_100".to_owned()),
            teammate: None,
            observed_placement: None,
            next_opponent_seat: Some(2),
            reported_timeout_seconds: None,
            recruit_timer: None,
            phase_clock_ms: None,
            friendly: friendly_board,
            lobby_heroes: Vec::new(),
            fights: vec![fight],
            triples: Vec::new(),
            upgrades: Vec::new(),
            actions: Vec::new(),
            scaling: BTreeMap::new(),
            hs_build: 0,
            season_tag: String::new(),
            active_mechanic: String::new(),
            decisions: Vec::new(),
            modifiers: vec![MatchModifier {
                side: CombatSide::Friendly,
                kind: ModifierKind::TrinketLesser,
                card_id: "BG30_MagicItem_917".to_owned(),
                acquired_turn: 6,
            }],
            active_tribes: Vec::new(),
            tier7_active: false,
            visual_phase: None,
            game_seed: None,
        };

        let payload = build_live_sim_payload(&snapshot, None, &cards).expect("live payload");
        assert!(
            payload.opponent_is_first_attack_snapshot,
            "Round 11 fell back to FirstAttackSnapshot; Now must copy the same opponent board"
        );
        assert_eq!(payload.opponent_board[0].attack, Some(252));
        assert!(
            payload
                .friendly_modifiers
                .iter()
                .any(|cid| cid == "BG30_MagicItem_917"),
            "Friendly modifiers from snapshot must stay visible on Now tab"
        );

        let mut sim = SimulatorView::default();
        let (tx, _rx) = channel();
        let sim_gen = AtomicU64::new(1);
        sim.sync_live_payload(&payload, None, &cards, &tx, &sim_gen);
        let (scenario, mode) = sim.build_scenario_and_mode(&cards);
        assert_eq!(mode, StartMode::PreCombat);
        assert!(
            scenario.opponent.minions[0].start_of_combat_rule.is_none(),
            "Opponent Immortal SoC must be stripped so it doesn't double-buff"
        );
        let (partial_count, partial_details) =
            sim.collect_manual_sim_partial_effects(&scenario, mode, &cards);
        assert_eq!(
            partial_count, 0,
            "Opponent BeforeFirstAttack partial must not warn when already resolved; got: {partial_details:?}"
        );
    }

    #[test]
    fn key_swings_popout_anchors_above_button_and_caches_within_generation() {
        let mut sim = SimulatorView::default();
        sim.friendly = sim.wrap_board(vec![
            Minion {
                entity_id: 1,
                card_id: Some("BGS_071".to_owned()),
                position: 1,
                attack: Some(15),
                health: Some(15),
                keywords: Vec::new(),
                golden: Some(false),
                tavern_tier: Some(3),
                enchantments: Vec::new(),
            },
            Minion {
                entity_id: 2,
                card_id: Some("BGS_071".to_owned()),
                position: 2,
                attack: Some(1),
                health: Some(1),
                keywords: vec!["VENOMOUS".to_owned()],
                golden: Some(false),
                tavern_tier: Some(4),
                enchantments: Vec::new(),
            },
        ]);
        sim.opponent = sim.wrap_board(vec![Minion {
            entity_id: 3,
            card_id: Some("BGS_071".to_owned()),
            position: 1,
            attack: Some(100),
            health: Some(100),
            keywords: Vec::new(),
            golden: Some(false),
            tavern_tier: Some(6),
            enchantments: Vec::new(),
        }]);

        let (sim_tx, sim_rx) = channel();
        let sim_gen = AtomicU64::new(7);
        sim.trigger_key_swings(&[], &sim_tx, &sim_gen);
        assert!(sim.is_key_swings_popout_open());
        assert!(sim.is_key_swings_scanning());
        let (job_gen, req_id, job_seed) = match sim_rx.try_recv().expect("AnalyzeKeySwings job") {
            SimJob::AnalyzeKeySwings {
                generation,
                request_id,
                seed,
                ..
            } => (generation, request_id, seed),
            _ => panic!("expected SimJob::AnalyzeKeySwings"),
        };
        assert_eq!(job_gen, 7);

        let report = KeySwingsReport {
            seed: job_seed,
            iterations: 1000,
            baseline_win_pct: 41.2,
            baseline_tie_pct: 5.0,
            factors: vec![KeySwingFactor {
                kind: SwingKind::EnemyIntoScam {
                    enemy_slot: 0,
                    friendly_slot: 1,
                },
                win_score_when_true: 82.0,
                win_score_when_false: 14.0,
                win_pct_when_true: 80.0,
                win_pct_when_false: 12.0,
                delta_pct: 68.0,
                frequency_pct: 33.0,
                importance: 32.0,
                sample_true_trial: Some(11),
                sample_false_trial: Some(29),
            }],
        };
        sim.handle_sim_output(
            SimOutput::KeySwingsResult {
                generation: job_gen,
                request_id: req_id,
                report,
            },
            &sim_gen,
        );
        assert!(!sim.is_key_swings_scanning());

        // Re-triggering within the same generation reuses the cache with zero new jobs.
        sim.close_key_swings_popout();
        assert!(!sim.is_key_swings_popout_open());
        sim.trigger_key_swings(&[], &sim_tx, &sim_gen);
        assert!(sim.is_key_swings_popout_open());
        assert!(sim_rx.try_recv().is_err());

        // Popout anchors cleanly above the Key Swings button.
        let ctx = egui::Context::default();
        super::super::theme::setup_fonts(&ctx);
        let mut assets =
            SharedAssets::new(ctx.clone(), Arc::new(Vec::new()), Arc::new(HashMap::new()));
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0));
        let anchor = Rect::from_min_size(Pos2::new(340.0, 680.0), Vec2::new(104.0, 22.0));
        let mut pop_rect = None;
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    pop_rect = sim.show_key_swings_popout(
                        ui,
                        anchor,
                        &mut assets,
                        &sim_tx,
                        &sim_gen,
                        Palette::of(ctx),
                    );
                });
            },
        );
        let pop_rect = pop_rect.expect("key swings popout rect");
        assert!(
            pop_rect.bottom() <= anchor.top(),
            "key swings popout bottom ({}) must stay above button top ({})",
            pop_rect.bottom(),
            anchor.top()
        );

        // Board edit invalidates cached Key Swings and closes the popout.
        sim.mark_manual_edit(None, &[], &sim_tx, &sim_gen, true);
        assert!(!sim.is_key_swings_popout_open());
        assert!(sim.key_swings_report.is_none());
    }
}
