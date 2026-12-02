//! Canonical patch-note authoring, historical card snapshot lookup, and full-page renderer.
//!
//! How to add a real Battlegrounds patch note:
//! 1. Define the patch build boundary (`PATCH_*_BUILD`) and populate a `PatchNoteDoc` with
//!    `CardDiffEntry` / `CardSnapshot` / `TrinketCostEntry` entries via `OnceLock<PatchNoteDoc>`.
//! 2. Index pre-patch card and trinket deltas via `build_historical_*_index` so
//!    `patch_label_for_build`, `historical_card_for_build`, and `historical_trinket_cost_for_build`
//!    automatically display pre-patch hover cards, trinket coin costs, and historical banners on
//!    older matches.
//! 3. Insert a divider row in `matches.rs` at the real `hs_build` boundary using
//!    `paint_patch_note_row` and set `self.patch_notes = Some(PatchNotesState::...)` to open
//!    `show_patch_notes`.
//! 4. Keep synthetic `PreviewMatchBundle` builders (`preview_post_*_match` / `preview_pre_*_match`)
//!    for headless tests and local prototyping only — never inject them into production `MatchesView`.

use super::assets::{SharedAssets, attach_card_link_context_menu};
use super::models::{
    GameMode, MatchDetailEntry, MatchModifier, MatchRecord, MatchSummaryEntry, RoundEntry, Tribe,
};
use super::theme::{
    PAGE_PAD_X, PAGE_PAD_Y, Palette, TYPE_BODY, TYPE_CARD, TYPE_EYEBROW, TYPE_SECTION, TYPE_TITLE,
    h_hairline, hairline_action, mono, nav_link, sans, sans_bold,
};
use crate::i18n::{Language, current_lang, race_label, t};
use bg_state_engine::{CombatSide, Minion, ModifierKind};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, Margin, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2,
    text::{LayoutJob, TextFormat},
};
use std::{collections::HashMap, sync::OnceLock};

#[path = "patch_37_2.rs"]
mod patch_37_2;

pub use patch_37_2::{
    PATCH_37_2_BUILD, Patch37_2KindFilter, Patch37_2Tab, is_patch_37_2_match, patch_37_2_banner,
};

pub const PATCH_36_6_3_BUILD: u32 = 236_000;
#[allow(dead_code)]
pub const PRE_36_6_3_PREVIEW_BUILD: u32 = 235_900;
#[allow(dead_code)]
pub const POST_36_6_3_PREVIEW_BUILD: u32 = 236_603;
#[allow(dead_code)]
pub const PREVIEW_POST_36_6_3_KEY: &str = "preview:post-36.6.3";
#[allow(dead_code)]
pub const PREVIEW_PRE_36_6_3_KEY: &str = "preview:pre-36.6.3";

pub(super) const TWO_COL_GAP: f32 = 28.0;
pub(super) const TWO_COL_COMPACT_MIN_W: f32 = 1080.0;
pub(super) const TWO_COL_DIFF_TOKENS_MIN_W: f32 = 1200.0;
const MAX_PROSE_WIDTH: f32 = 760.0;

const TRIBE_OPTIONS: &[&str] = &[
    "Aberration",
    "All",
    "Dragon",
    "Elemental",
    "Mech",
    "Murloc",
    "Neutral",
    "Pirate",
    "Quilboar",
    "Undead",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangeKind {
    Buff,
    Nerf,
    Adjusted,
}

impl ChangeKind {
    fn pill_label(self) -> &'static str {
        match self {
            Self::Buff => t("BUFF", "АП"),
            Self::Nerf => t("NERF", "НЕРФ"),
            Self::Adjusted => t("ADJUSTED", "ИЗМЕН."),
        }
    }

    pub(crate) fn color(self, pal: Palette) -> Color32 {
        match self {
            Self::Buff => pal.hero_win,
            Self::Nerf => pal.hero_loss,
            Self::Adjusted => pal.gold_accent,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PatchSectionFilter {
    #[default]
    All,
    Minions,
    SpellsAndDeities,
    Trinkets,
    General,
}

impl PatchSectionFilter {
    const ALL: [Self; 5] = [
        Self::All,
        Self::Minions,
        Self::SpellsAndDeities,
        Self::Trinkets,
        Self::General,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::All => t("All", "Все"),
            Self::Minions => t("Minions", "Существа"),
            Self::SpellsAndDeities => t("Deities & Spells", "Божества и закл."),
            Self::Trinkets => t("Trinkets", "Аксессуары"),
            Self::General => t("Pool & General", "Пул и общее"),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ChangeFilter {
    #[default]
    All,
    Buffs,
    Nerfs,
    Adjusted,
}

impl ChangeFilter {
    const ALL: [Self; 4] = [Self::All, Self::Buffs, Self::Nerfs, Self::Adjusted];

    fn label(self) -> &'static str {
        match self {
            Self::All => t("All", "Все"),
            Self::Buffs => t("Buffs", "Апы"),
            Self::Nerfs => t("Nerfs", "Нерфы"),
            Self::Adjusted => t("Adjusted", "Измен."),
        }
    }

    fn matches(self, kind: ChangeKind) -> bool {
        match self {
            Self::All => true,
            Self::Buffs => kind == ChangeKind::Buff,
            Self::Nerfs => kind == ChangeKind::Nerf,
            Self::Adjusted => kind == ChangeKind::Adjusted,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PatchDensity {
    #[default]
    Tokens,
    Compact,
}

impl PatchDensity {
    fn label(self) -> &'static str {
        match self {
            Self::Tokens => t("Tokens", "Токены"),
            Self::Compact => t("Compact", "Компактно"),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PatchId {
    Patch36_6_3,
    #[default]
    Patch37_2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PatchBannerInfo {
    pub patch_id: PatchId,
    pub version: &'static str,
    pub badge: &'static str,
    pub title: &'static str,
    pub subtitle: &'static str,
}

#[derive(Clone, Debug, Default)]
pub struct PatchNotesState {
    pub patch: PatchId,
    pub filter: PatchSectionFilter,
    pub change_filter: ChangeFilter,
    pub tab_37_2: Patch37_2Tab,
    pub kind_37_2: Patch37_2KindFilter,
    pub tribe_filter: Option<String>,
    pub search: String,
    pub density: PatchDensity,
    pub show_dev_comment: bool,
    pub show_removed_minions: bool,
    pub show_returning_minor_tw: bool,
    pub show_returning_major_tw: bool,
    pub reset_scroll: bool,
}

impl PatchNotesState {
    #[allow(dead_code)]
    pub fn new_36_6_3() -> Self {
        Self {
            patch: PatchId::Patch36_6_3,
            filter: PatchSectionFilter::All,
            change_filter: ChangeFilter::All,
            tab_37_2: Patch37_2Tab::All,
            kind_37_2: Patch37_2KindFilter::All,
            tribe_filter: None,
            search: String::new(),
            density: PatchDensity::Tokens,
            show_dev_comment: true,
            show_removed_minions: false,
            show_returning_minor_tw: false,
            show_returning_major_tw: false,
            reset_scroll: true,
        }
    }

    pub fn new_37_2() -> Self {
        Self {
            patch: PatchId::Patch37_2,
            filter: PatchSectionFilter::All,
            change_filter: ChangeFilter::All,
            tab_37_2: Patch37_2Tab::All,
            kind_37_2: Patch37_2KindFilter::All,
            tribe_filter: None,
            search: String::new(),
            density: PatchDensity::Tokens,
            show_dev_comment: true,
            show_removed_minions: false,
            show_returning_minor_tw: false,
            show_returning_major_tw: false,
            reset_scroll: true,
        }
    }

    fn has_active_filters(&self) -> bool {
        !self.search.trim().is_empty()
            || self.change_filter != ChangeFilter::All
            || self.tribe_filter.is_some()
    }

    fn reset_filters(&mut self) {
        self.search.clear();
        self.change_filter = ChangeFilter::All;
        self.tribe_filter = None;
        self.reset_scroll = true;
    }

    pub(crate) fn has_active_37_2_filters(&self) -> bool {
        !self.search.trim().is_empty()
            || self.kind_37_2 != Patch37_2KindFilter::All
            || self.tribe_filter.is_some()
    }

    pub(crate) fn reset_37_2_filters(&mut self) {
        self.search.clear();
        self.kind_37_2 = Patch37_2KindFilter::All;
        self.tribe_filter = None;
        self.reset_scroll = true;
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiffSegment {
    Same(String),
    Removed(String),
    Added(String),
}

pub fn diff_words(old: &str, new: &str) -> Vec<DiffSegment> {
    let old_tokens: Vec<&str> = old.split_whitespace().collect();
    let new_tokens: Vec<&str> = new.split_whitespace().collect();
    let n = old_tokens.len();
    let m = new_tokens.len();
    if n == 0 && m == 0 {
        return Vec::new();
    }
    if n == 0 {
        return vec![DiffSegment::Added(new_tokens.join(" "))];
    }
    if m == 0 {
        return vec![DiffSegment::Removed(old_tokens.join(" "))];
    }

    let stride = m + 1;
    let mut dp = vec![0usize; (n + 1) * stride];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            dp[i * stride + j] = if old_tokens[i].eq_ignore_ascii_case(new_tokens[j]) {
                dp[(i + 1) * stride + (j + 1)] + 1
            } else {
                dp[(i + 1) * stride + j].max(dp[i * stride + (j + 1)])
            };
        }
    }

    let mut raw: Vec<DiffSegment> = Vec::new();
    let (mut i, mut j) = (0usize, 0usize);
    while i < n && j < m {
        if old_tokens[i].eq_ignore_ascii_case(new_tokens[j]) {
            push_diff_token(&mut raw, DiffKind::Same, new_tokens[j]);
            i += 1;
            j += 1;
        } else if dp[(i + 1) * stride + j] >= dp[i * stride + (j + 1)] {
            push_diff_token(&mut raw, DiffKind::Removed, old_tokens[i]);
            i += 1;
        } else {
            push_diff_token(&mut raw, DiffKind::Added, new_tokens[j]);
            j += 1;
        }
    }
    while i < n {
        push_diff_token(&mut raw, DiffKind::Removed, old_tokens[i]);
        i += 1;
    }
    while j < m {
        push_diff_token(&mut raw, DiffKind::Added, new_tokens[j]);
        j += 1;
    }
    raw
}

#[derive(Clone, Copy)]
enum DiffKind {
    Same,
    Removed,
    Added,
}

fn push_diff_token(out: &mut Vec<DiffSegment>, kind: DiffKind, token: &str) {
    match (out.last_mut(), kind) {
        (Some(DiffSegment::Same(s)), DiffKind::Same)
        | (Some(DiffSegment::Removed(s)), DiffKind::Removed)
        | (Some(DiffSegment::Added(s)), DiffKind::Added) => {
            s.push(' ');
            s.push_str(token);
        }
        (_, DiffKind::Same) => out.push(DiffSegment::Same(token.to_owned())),
        (_, DiffKind::Removed) => out.push(DiffSegment::Removed(token.to_owned())),
        (_, DiffKind::Added) => out.push(DiffSegment::Added(token.to_owned())),
    }
}

#[derive(Clone, Debug)]
struct PoolCardRef {
    card_id: &'static str,
    name: &'static str,
    tier: u8,
    tribe: &'static str,
}

#[derive(Clone, Debug)]
struct CardSnapshotSpec {
    tier: Option<u8>,
    cost: Option<u8>,
    tribe: Option<&'static str>,
    atk: Option<i32>,
    hp: Option<i32>,
    rules: &'static str,
}

#[derive(Clone, Debug)]
struct CardDiffEntry {
    card_id: &'static str,
    name: &'static str,
    subtitle: Option<&'static str>,
    note: Option<&'static str>,
    kind: ChangeKind,
    text_kind: ChangeKind,
    old: CardSnapshotSpec,
    new: CardSnapshotSpec,
}

#[derive(Clone, Debug)]
struct TrinketCostEntry {
    card_id: &'static str,
    name: &'static str,
    old_cost: u8,
    new_cost: u8,
}

#[derive(Clone, Debug)]
struct TrinketReworkEntry {
    card_id: &'static str,
    name: &'static str,
    kind: ChangeKind,
    text_kind: ChangeKind,
    old_cost: u8,
    new_cost: u8,
    old_rules: &'static str,
    new_rules: &'static str,
}

#[derive(Clone, Debug)]
struct PatchNoteDoc {
    version: &'static str,
    title: &'static str,
    published: &'static str,
    dev_comments: &'static [&'static str],
    returning_minions: Vec<PoolCardRef>,
    removed_minions: Vec<PoolCardRef>,
    minion_changes: Vec<CardDiffEntry>,
    duos_minion_changes: Vec<CardDiffEntry>,
    deity_changes: Vec<CardDiffEntry>,
    tavern_spell_changes: Vec<CardDiffEntry>,
    dark_gift_changes: Vec<CardDiffEntry>,
    greater_trinket_changes: Vec<TrinketReworkEntry>,
    lesser_cost_increases: Vec<TrinketCostEntry>,
    lesser_cost_decreases: Vec<TrinketCostEntry>,
    greater_cost_increases: Vec<TrinketCostEntry>,
    greater_cost_decreases: Vec<TrinketCostEntry>,
    general_changes: &'static [&'static str],
}

static PATCH_36_6_3: OnceLock<PatchNoteDoc> = OnceLock::new();
static HISTORICAL_36_6_3_INDEX: OnceLock<HashMap<&'static str, HistoricalCardSnapshot>> =
    OnceLock::new();
#[allow(dead_code)]
static PREVIEW_POST_36_6_3: OnceLock<PreviewMatchBundle> = OnceLock::new();
#[allow(dead_code)]
static PREVIEW_PRE_36_6_3: OnceLock<PreviewMatchBundle> = OnceLock::new();

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoricalCardSnapshot {
    pub patch_version: &'static str,
    pub card_id: &'static str,
    pub name: &'static str,
    pub tier: Option<u8>,
    pub cost: Option<u8>,
    pub tribe: Option<&'static str>,
    pub atk: Option<i32>,
    pub hp: Option<i32>,
    pub rules: &'static str,
    pub change_kind: ChangeKind,
    pub removed_in_patch: bool,
    pub change_summary: String,
}

#[allow(dead_code)]
pub struct PreviewMatchBundle {
    pub summary: MatchSummaryEntry,
    pub detail: MatchDetailEntry,
}

/// Returns the patch label for patch-boundary markers (used on Analytics charts).
pub fn patch_label_for_build(hs_build: u32) -> Option<&'static str> {
    if hs_build >= PATCH_37_2_BUILD {
        Some("v37.2")
    } else if hs_build > 0 && hs_build < PATCH_36_6_3_BUILD {
        Some("v36.6.2")
    } else {
        None
    }
}

/// Returns a patch version tag ONLY for older/historical matches (omitted on current Season 15).
pub fn historical_patch_label_for_build(hs_build: u32) -> Option<&'static str> {
    if hs_build == 0 || hs_build >= PATCH_37_2_BUILD {
        None
    } else if hs_build >= PATCH_36_6_3_BUILD {
        Some("v36.6.3")
    } else {
        Some("v36.6.2")
    }
}

pub fn historical_card_for_build(
    card_id: &str,
    hs_build: u32,
) -> Option<&'static HistoricalCardSnapshot> {
    if hs_build == 0 || hs_build >= PATCH_36_6_3_BUILD {
        return None;
    }
    let id = card_id.strip_suffix("_G").unwrap_or(card_id);
    let idx = HISTORICAL_36_6_3_INDEX.get_or_init(build_historical_36_6_3_index);
    idx.get(id)
}

pub fn historical_trinket_cost_for_build(card_id: &str, hs_build: u32) -> Option<u8> {
    historical_card_for_build(card_id, hs_build).and_then(|snap| snap.cost)
}

#[allow(dead_code)]
pub fn preview_post_36_6_3_match() -> &'static PreviewMatchBundle {
    PREVIEW_POST_36_6_3.get_or_init(build_preview_post_36_6_3)
}

#[allow(dead_code)]
pub fn preview_pre_36_6_3_match() -> &'static PreviewMatchBundle {
    PREVIEW_PRE_36_6_3.get_or_init(build_preview_pre_36_6_3)
}

#[allow(dead_code)]
pub fn find_preview_match(key: &str) -> Option<&'static PreviewMatchBundle> {
    match key {
        PREVIEW_POST_36_6_3_KEY => Some(preview_post_36_6_3_match()),
        PREVIEW_PRE_36_6_3_KEY => Some(preview_pre_36_6_3_match()),
        _ => None,
    }
}

fn summarize_card_diff(entry: &CardDiffEntry) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let (Some(ot), Some(nt)) = (entry.old.tier, entry.new.tier)
        && ot != nt
    {
        parts.push(format!("Tier {ot} → {nt}"));
    }
    if let (Some(oc), Some(nc)) = (entry.old.cost, entry.new.cost)
        && oc != nc
    {
        parts.push(format!("Cost {oc} → {nc}"));
    }
    if let (Some(oa), Some(oh), Some(na), Some(nh)) =
        (entry.old.atk, entry.old.hp, entry.new.atk, entry.new.hp)
        && (oa != na || oh != nh)
    {
        parts.push(format!("{oa}/{oh} → {na}/{nh}"));
    }
    if let (Some(ot), Some(nt)) = (entry.old.tribe, entry.new.tribe)
        && ot != nt
    {
        parts.push(format!("{ot} → {nt}"));
    }
    if entry.old.rules != entry.new.rules {
        parts.push("Text updated".to_owned());
    }
    if let Some(note) = entry.note
        && parts.is_empty()
    {
        parts.push(note.to_owned());
    }
    if parts.is_empty() {
        "Updated in Patch 36.6.3".to_owned()
    } else {
        format!("{} (Patch 36.6.3)", parts.join(" · "))
    }
}

fn build_historical_36_6_3_index() -> HashMap<&'static str, HistoricalCardSnapshot> {
    let doc = patch_36_6_3();
    let mut map = HashMap::new();
    for r in &doc.removed_minions {
        map.insert(
            r.card_id,
            HistoricalCardSnapshot {
                patch_version: doc.version,
                card_id: r.card_id,
                name: r.name,
                tier: Some(r.tier),
                cost: None,
                tribe: Some(r.tribe),
                atk: None,
                hp: None,
                rules: "",
                change_kind: ChangeKind::Nerf,
                removed_in_patch: true,
                change_summary: "Removed from minion pool in Patch 36.6.3".to_owned(),
            },
        );
    }
    for slice in [
        &doc.minion_changes,
        &doc.duos_minion_changes,
        &doc.deity_changes,
        &doc.tavern_spell_changes,
        &doc.dark_gift_changes,
    ] {
        for entry in slice {
            map.insert(
                entry.card_id,
                HistoricalCardSnapshot {
                    patch_version: doc.version,
                    card_id: entry.card_id,
                    name: entry.name,
                    tier: entry.old.tier,
                    cost: entry.old.cost,
                    tribe: entry.old.tribe,
                    atk: entry.old.atk,
                    hp: entry.old.hp,
                    rules: entry.old.rules,
                    change_kind: entry.kind,
                    removed_in_patch: false,
                    change_summary: summarize_card_diff(entry),
                },
            );
        }
    }
    for t in &doc.greater_trinket_changes {
        let summary = if t.old_cost != t.new_cost {
            format!(
                "Cost {}g → {}g · Effect updated (Patch 36.6.3)",
                t.old_cost, t.new_cost
            )
        } else {
            "Effect updated (Patch 36.6.3)".to_owned()
        };
        map.insert(
            t.card_id,
            HistoricalCardSnapshot {
                patch_version: doc.version,
                card_id: t.card_id,
                name: t.name,
                tier: None,
                cost: Some(t.old_cost),
                tribe: Some("Greater Trinket"),
                atk: None,
                hp: None,
                rules: t.old_rules,
                change_kind: t.kind,
                removed_in_patch: false,
                change_summary: summary,
            },
        );
    }
    for (list, is_greater, is_nerf) in [
        (&doc.lesser_cost_increases, false, true),
        (&doc.lesser_cost_decreases, false, false),
        (&doc.greater_cost_increases, true, true),
        (&doc.greater_cost_decreases, true, false),
    ] {
        for t in list {
            map.entry(t.card_id)
                .or_insert_with(|| HistoricalCardSnapshot {
                    patch_version: doc.version,
                    card_id: t.card_id,
                    name: t.name,
                    tier: None,
                    cost: Some(t.old_cost),
                    tribe: Some(if is_greater {
                        "Greater Trinket"
                    } else {
                        "Lesser Trinket"
                    }),
                    atk: None,
                    hp: None,
                    rules: "",
                    change_kind: if is_nerf {
                        ChangeKind::Nerf
                    } else {
                        ChangeKind::Buff
                    },
                    removed_in_patch: false,
                    change_summary: format!(
                        "Cost {}g → {}g (Patch 36.6.3)",
                        t.old_cost, t.new_cost
                    ),
                });
        }
    }
    map
}

#[allow(dead_code)]
fn preview_minion(
    entity_id: u32,
    card_id: &str,
    position: u8,
    atk: i32,
    hp: i32,
    tier: u8,
    keywords: &[&str],
) -> Minion {
    Minion {
        entity_id,
        card_id: Some(card_id.to_owned()),
        position,
        attack: Some(atk),
        health: Some(hp),
        keywords: keywords.iter().map(|s| (*s).to_owned()).collect(),
        golden: Some(false),
        tavern_tier: Some(tier),
        enchantments: Vec::new(),
    }
}

#[allow(dead_code)]
fn build_preview_bundle(mut rec: MatchRecord, compact_date: &str) -> PreviewMatchBundle {
    let mut summary = MatchSummaryEntry::from_match_record(&rec, &[]);
    summary.compact_date_label = compact_date.to_owned();
    let detail = MatchDetailEntry::from_match_record(&rec);
    let _ = &mut rec;
    PreviewMatchBundle { summary, detail }
}

#[allow(dead_code)]
fn build_preview_post_36_6_3() -> PreviewMatchBundle {
    let final_board = vec![
        preview_minion(101, "BG36_111", 1, 64, 72, 7, &["DIVINE_SHIELD"]),
        preview_minion(102, "BG36_115", 2, 4, 5, 4, &[]),
        preview_minion(103, "BG36_320", 3, 91, 91, 5, &["TAUNT"]),
        preview_minion(104, "BG33_828", 4, 32, 24, 5, &["DEATHRATTLE"]),
        preview_minion(105, "BG31_327", 5, 18, 21, 3, &[]),
        preview_minion(106, "BG25_009", 6, 22, 15, 5, &["DEATHRATTLE"]),
        preview_minion(107, "TB_BaconShop_HERO_29_Buddy", 7, 45, 45, 2, &[]),
    ];
    let opp_board = vec![
        preview_minion(201, "BG36_115", 1, 14, 16, 4, &[]),
        preview_minion(202, "BG31_327", 2, 12, 14, 3, &[]),
        preview_minion(203, "BG25_009", 3, 19, 12, 5, &["DEATHRATTLE"]),
    ];
    let modifiers = vec![
        MatchModifier {
            side: CombatSide::Friendly,
            kind: ModifierKind::TrinketLesser,
            card_id: "BG36_MagicItem_220".to_owned(),
            acquired_turn: 6,
        },
        MatchModifier {
            side: CombatSide::Friendly,
            kind: ModifierKind::TrinketGreater,
            card_id: "BG36_MagicItem_430".to_owned(),
            acquired_turn: 9,
        },
        MatchModifier {
            side: CombatSide::Opposing,
            kind: ModifierKind::TrinketGreater,
            card_id: "BG36_MagicItem_370".to_owned(),
            acquired_turn: 9,
        },
    ];
    let rounds = vec![RoundEntry {
        round: 14,
        opponent_hero_id: "TB_BaconShop_HERO_29".to_owned(),
        opponent_hero: "C'Thun".to_owned(),
        opponent_ghost: false,
        opponent_tier: 6,
        friendly_tier: 6,
        friendly_hp: 24,
        opponent_hp: 15,
        predicted_win_pct: Some(74.2),
        predicted_tie_pct: Some(8.6),
        predicted_loss_pct: Some(17.2),
        predicted_lethal_pct: None,
        predicted_death_pct: None,
        predicted_avg_dmg_dealt: None,
        predicted_avg_dmg_taken: None,
        first_attacker_win_pct: None,
        second_attacker_win_pct: None,
        pre_combat: false,
        partial_effects: 0,
        omitted_summary: String::new(),
        actual_damage: Some(18),
        friendly_hero_power: Some("TB_BaconShop_HP_047".to_owned()),
        opponent_hero_power: Some("TB_BaconShop_HP_104".to_owned()),
        order_audit: None,
        friendly_board: final_board.clone(),
        opponent_board: opp_board,
        has_combat: true,
    }];
    let rec = MatchRecord {
        is_live: false,
        match_key: PREVIEW_POST_36_6_3_KEY.to_owned(),
        db_id: None,
        timestamp_secs: 1_790_899_200,
        date_label: "Oct 2 · Preview".to_owned(),
        mode: GameMode::Solo,
        hero_card_id: "TB_BaconShop_HERO_42".to_owned(),
        hero: "Elise Starseeker".to_owned(),
        placement: Some(1),
        is_incomplete: false,
        incomplete_reason: None,
        mmr_after: None,
        mmr_delta: None,
        tribe: Tribe::Aberrations,
        duration_mins: 26,
        duration_secs: 18,
        final_board,
        rounds,
        hs_build: POST_36_6_3_PREVIEW_BUILD,
        season_tag: "36.6.3".to_owned(),
        active_mechanic: "Trinkets".to_owned(),
        decisions: Vec::new(),
        modifiers,
    };
    build_preview_bundle(rec, "Oct 2 · Preview")
}

#[allow(dead_code)]
fn build_preview_pre_36_6_3() -> PreviewMatchBundle {
    let final_board = vec![
        preview_minion(301, "BG36_111", 1, 62, 68, 7, &["DIVINE_SHIELD"]),
        preview_minion(302, "BG36_115", 2, 7, 4, 4, &["DEATHRATTLE"]),
        preview_minion(303, "BG34_683", 3, 18, 14, 3, &[]),
        preview_minion(304, "BG34_Giant_078", 4, 21, 16, 3, &[]),
        preview_minion(305, "BG31_327", 5, 14, 16, 4, &[]),
        preview_minion(306, "BG25_009", 6, 22, 13, 6, &["DEATHRATTLE"]),
        preview_minion(307, "TB_BaconShop_HERO_29_Buddy", 7, 34, 34, 2, &[]),
    ];
    let opp_board = vec![
        preview_minion(401, "BG36_115", 1, 16, 12, 4, &["DEATHRATTLE"]),
        preview_minion(402, "BG34_683", 2, 14, 10, 3, &[]),
        preview_minion(403, "BG31_327", 3, 28, 30, 4, &[]),
    ];
    let modifiers = vec![
        MatchModifier {
            side: CombatSide::Friendly,
            kind: ModifierKind::TrinketLesser,
            card_id: "BG36_MagicItem_220".to_owned(),
            acquired_turn: 6,
        },
        MatchModifier {
            side: CombatSide::Friendly,
            kind: ModifierKind::TrinketGreater,
            card_id: "BG36_MagicItem_430".to_owned(),
            acquired_turn: 9,
        },
        MatchModifier {
            side: CombatSide::Opposing,
            kind: ModifierKind::TrinketGreater,
            card_id: "BG36_MagicItem_370".to_owned(),
            acquired_turn: 9,
        },
    ];
    let rounds = vec![RoundEntry {
        round: 13,
        opponent_hero_id: "BG23_HERO_303".to_owned(),
        opponent_hero: "Murloc Holmes".to_owned(),
        opponent_ghost: false,
        opponent_tier: 6,
        friendly_tier: 6,
        friendly_hp: 10,
        opponent_hp: 26,
        predicted_win_pct: Some(28.4),
        predicted_tie_pct: Some(6.1),
        predicted_loss_pct: Some(65.5),
        predicted_lethal_pct: None,
        predicted_death_pct: None,
        predicted_avg_dmg_dealt: None,
        predicted_avg_dmg_taken: None,
        first_attacker_win_pct: None,
        second_attacker_win_pct: None,
        pre_combat: false,
        partial_effects: 0,
        omitted_summary: String::new(),
        actual_damage: Some(-12),
        friendly_hero_power: Some("BG24_HERO_100p".to_owned()),
        opponent_hero_power: Some("BG23_HERO_303p2".to_owned()),
        order_audit: None,
        friendly_board: final_board.clone(),
        opponent_board: opp_board,
        has_combat: true,
    }];
    let rec = MatchRecord {
        is_live: false,
        match_key: PREVIEW_PRE_36_6_3_KEY.to_owned(),
        db_id: None,
        timestamp_secs: 1_790_640_000,
        date_label: "Sep 29 · Preview".to_owned(),
        mode: GameMode::Solo,
        hero_card_id: "BG24_HERO_100".to_owned(),
        hero: "Sire Denathrius".to_owned(),
        placement: Some(2),
        is_incomplete: false,
        incomplete_reason: None,
        mmr_after: None,
        mmr_delta: None,
        tribe: Tribe::Aberrations,
        duration_mins: 24,
        duration_secs: 41,
        final_board,
        rounds,
        hs_build: PRE_36_6_3_PREVIEW_BUILD,
        season_tag: "36.6.2".to_owned(),
        active_mechanic: "Trinkets".to_owned(),
        decisions: Vec::new(),
        modifiers,
    };
    build_preview_bundle(rec, "Sep 29 · Preview")
}

fn patch_36_6_3() -> &'static PatchNoteDoc {
    PATCH_36_6_3.get_or_init(build_patch_36_6_3)
}

#[allow(clippy::too_many_arguments)]
fn minion_diff(
    card_id: &'static str,
    name: &'static str,
    subtitle: Option<&'static str>,
    kind: ChangeKind,
    text_kind: ChangeKind,
    old_tier: u8,
    new_tier: u8,
    old_tribe: Option<&'static str>,
    new_tribe: Option<&'static str>,
    old_atk: i32,
    old_hp: i32,
    new_atk: i32,
    new_hp: i32,
    old_rules: &'static str,
    new_rules: &'static str,
) -> CardDiffEntry {
    CardDiffEntry {
        card_id,
        name,
        subtitle,
        note: None,
        kind,
        text_kind,
        old: CardSnapshotSpec {
            tier: Some(old_tier),
            cost: None,
            tribe: old_tribe,
            atk: Some(old_atk),
            hp: Some(old_hp),
            rules: old_rules,
        },
        new: CardSnapshotSpec {
            tier: Some(new_tier),
            cost: None,
            tribe: new_tribe,
            atk: Some(new_atk),
            hp: Some(new_hp),
            rules: new_rules,
        },
    }
}

#[allow(clippy::too_many_arguments)]
fn spell_diff(
    card_id: &'static str,
    name: &'static str,
    subtitle: Option<&'static str>,
    kind: ChangeKind,
    text_kind: ChangeKind,
    old_tier: Option<u8>,
    new_tier: Option<u8>,
    old_cost: Option<u8>,
    new_cost: Option<u8>,
    old_rules: &'static str,
    new_rules: &'static str,
) -> CardDiffEntry {
    CardDiffEntry {
        card_id,
        name,
        subtitle,
        note: None,
        kind,
        text_kind,
        old: CardSnapshotSpec {
            tier: old_tier,
            cost: old_cost,
            tribe: None,
            atk: None,
            hp: None,
            rules: old_rules,
        },
        new: CardSnapshotSpec {
            tier: new_tier,
            cost: new_cost,
            tribe: None,
            atk: None,
            hp: None,
            rules: new_rules,
        },
    }
}

fn build_patch_36_6_3() -> PatchNoteDoc {
    PatchNoteDoc {
        version: "36.6.3",
        title: "Battlegrounds Balance Update",
        published: "Oct 1, 2026",
        dev_comments: &[
            "Most of the changes in this patch, along with our update earlier this week, are focused on bringing Aberrations down a notch. Our goal is to reduce their early-game tempo while keeping them competitive later in the game. To support that, Deities now require 4 deaths instead of 3 to summon, making early summons less frequent. We're also moving all Deities from Tier 3 to Tier 1 to reduce hero damage taken from Aberrations.",
            "When we introduce a new minion type, we normally guarantee it appears in every lobby for two weeks so players have plenty of opportunities to try it out. However, we've heard your feedback that this can make games feel a bit too repetitive. As a result, we're ending the Aberration guarantee early, and they will now have the standard 50% chance to appear in lobbies. Going forward, we expect new minion types to have a one-week guarantee, while new Heroes will continue to have a two-week guarantee. We've also returned new Trinket appearance rates to normal.",
            "Outside of Aberrations, most of our minion and Trinket changes are focused on helping underperforming strategies catch up. We took a conservative approach here since Aberrations have been shaping the meta so heavily, but we'll continue making adjustments as needed.",
            "Thanks for all your feedback on Aberrations and the Midseason Update! We don't plan on making any additional major balance changes before Reign of the Black Empire launches, so we'll see you again after the Old Gods arrive. See you in the Tavern!",
        ],
        returning_minions: vec![
            PoolCardRef {
                card_id: "BG33_828",
                name: "Ship Master Eudora",
                tier: 5,
                tribe: "Pirate",
            },
            PoolCardRef {
                card_id: "BG34_403",
                name: "Eternal Tycoon",
                tier: 5,
                tribe: "Undead",
            },
            PoolCardRef {
                card_id: "BG36_333",
                name: "Jailbird Juggernaut",
                tier: 7,
                tribe: "Quilboar",
            },
        ],
        removed_minions: vec![
            PoolCardRef {
                card_id: "BG34_683",
                name: "Briarback Drummer",
                tier: 3,
                tribe: "Quilboar",
            },
            PoolCardRef {
                card_id: "BG34_Giant_078",
                name: "Timewarped Thorncaller",
                tier: 3,
                tribe: "Quilboar",
            },
        ],
        minion_changes: vec![
            minion_diff(
                "BG36_111",
                "Sha of Fear",
                None,
                ChangeKind::Nerf,
                ChangeKind::Nerf,
                7,
                7,
                Some("Aberration"),
                Some("Aberration"),
                9,
                12,
                10,
                13,
                "Whenever you cast a Tavern spell, give your minions and your Deity +4/+3.",
                "Whenever you cast a Tavern spell, give your minions and your Deity +3/+3.",
            ),
            minion_diff(
                "BG36_311",
                "Abyssal Envoy",
                None,
                ChangeKind::Nerf,
                ChangeKind::Adjusted,
                3,
                3,
                Some("Aberration"),
                Some("Aberration"),
                3,
                4,
                2,
                2,
                "Activate (0): Discard a card to get a random Tavern spell.",
                "Activate (0): Discard a card to get a random Tavern spell.",
            ),
            minion_diff(
                "BG36_115",
                "Nightmare Corroder",
                None,
                ChangeKind::Adjusted,
                ChangeKind::Adjusted,
                4,
                4,
                Some("Aberration"),
                Some("Aberration"),
                7,
                4,
                4,
                5,
                "Deathrattle: Get a Sludge Corrosion.",
                "At the end of your turn, get a Sludge Corrosion.",
            ),
            minion_diff(
                "BG36_320",
                "Mysterious K'Thir",
                None,
                ChangeKind::Nerf,
                ChangeKind::Nerf,
                5,
                5,
                Some("Aberration"),
                Some("Aberration"),
                8,
                8,
                7,
                7,
                "At the end of your turn, discard your 3 left-most Tavern spells. Gain +8/+8 for each discarded.",
                "At the end of your turn, discard your 3 left-most Tavern spells. Gain +7/+7 for each discarded.",
            ),
            minion_diff(
                "BG36_101",
                "Unwilling Slacker",
                None,
                ChangeKind::Buff,
                ChangeKind::Adjusted,
                3,
                3,
                Some("Aberration"),
                Some("Aberration"),
                1,
                1,
                3,
                2,
                "Deathrattle: Get a random 1-Cost Tavern spell.",
                "Deathrattle: Get a random 1-Cost Tavern spell.",
            ),
            minion_diff(
                "BG36_108",
                "Vicious Mindslasher",
                None,
                ChangeKind::Adjusted,
                ChangeKind::Adjusted,
                3,
                3,
                Some("Aberration"),
                Some("Aberration"),
                3,
                1,
                1,
                2,
                "Whenever you cast a Tavern spell, give this and your Deity +1/+2.",
                "Whenever you cast a Tavern spell, give this and your Deity +1/+2.",
            ),
            CardDiffEntry {
                note: Some("Random-variant buddy"),
                ..minion_diff(
                    "TB_BaconShop_HERO_29_Buddy",
                    "Tentacle of C'Thun",
                    Some("Buddy"),
                    ChangeKind::Buff,
                    ChangeKind::Adjusted,
                    2,
                    2,
                    None,
                    Some("Aberration"),
                    3,
                    3,
                    3,
                    3,
                    "After a different friendly minion gains stats, gain +1/+1 until next turn.",
                    "After a different friendly minion gains stats, gain +1/+1 until next turn.",
                )
            },
            CardDiffEntry {
                note: Some("Random-variant minion (1 of 5 forms)"),
                ..minion_diff(
                    "BG36_360t3",
                    "Dark Paradox",
                    Some("Tier 2 Form · Attack Scaling"),
                    ChangeKind::Buff,
                    ChangeKind::Buff,
                    2,
                    2,
                    Some("All"),
                    Some("All"),
                    2,
                    4,
                    2,
                    6,
                    "Whenever you play a card, gain +2 Attack.",
                    "Whenever you play a card, gain +3 Attack.",
                )
            },
            CardDiffEntry {
                note: Some("Random-variant minion (1 of 5 forms)"),
                ..minion_diff(
                    "BG36_360t6",
                    "Dark Paradox",
                    Some("Tier 3 Form · Battlecry Scaling"),
                    ChangeKind::Buff,
                    ChangeKind::Buff,
                    3,
                    3,
                    Some("All"),
                    Some("All"),
                    2,
                    2,
                    3,
                    3,
                    "Has +2/+2 for each Battlecry you've triggered this game (wherever this is).",
                    "Has +3/+3 for each Battlecry you've triggered this game (wherever this is).",
                )
            },
            minion_diff(
                "BG36_364",
                "Hopebringer",
                None,
                ChangeKind::Buff,
                ChangeKind::Buff,
                5,
                5,
                Some("Dragon"),
                Some("Dragon"),
                3,
                3,
                4,
                3,
                "Start of Combat: Give your minions +3/+3. (Permanently improves after a friendly minion loses Divine Shield!)",
                "Start of Combat: Give your minions +4/+3. (Permanently improves after a friendly minion loses Divine Shield!)",
            ),
            minion_diff(
                "BG28_707",
                "Living Azerite",
                None,
                ChangeKind::Buff,
                ChangeKind::Buff,
                5,
                5,
                Some("Elemental"),
                Some("Elemental"),
                6,
                5,
                8,
                6,
                "Whenever you cast a Tavern spell, give Elementals in the Tavern +3/+2 this game.",
                "Whenever you cast a Tavern spell, give Elementals in the Tavern +4/+3 this game.",
            ),
            minion_diff(
                "BG36_367",
                "Auto Reveille",
                None,
                ChangeKind::Adjusted,
                ChangeKind::Buff,
                6,
                6,
                Some("Mech"),
                Some("Mech"),
                6,
                6,
                4,
                8,
                "After you buy 3 cards, get a random Magnetic Volumizer. (3 left!)",
                "After you buy 3 cards, Magnetize a random Volumizer to this and get a copy of it. (3 left!)",
            ),
            minion_diff(
                "BG26_810",
                "Gunpowder Courier",
                None,
                ChangeKind::Adjusted,
                ChangeKind::Adjusted,
                4,
                4,
                Some("Pirate"),
                Some("Pirate"),
                2,
                6,
                2,
                5,
                "Whenever you spend 5 Gold, give your Pirates +2 Attack. (5 Gold left!)",
                "Whenever you spend 5 Gold, give your Pirates +3/+1. (6 Gold left!)",
            ),
            minion_diff(
                "BG26_814",
                "Lovesick Balladist",
                None,
                ChangeKind::Buff,
                ChangeKind::Buff,
                4,
                4,
                Some("Pirate"),
                Some("Pirate"),
                3,
                2,
                3,
                4,
                "Battlecry: Give a Pirate +1 Health. (Improved by each Gold you've spent this turn!)",
                "Battlecry: Give a Pirate +2 Health. (Improved by each Gold you've spent this turn!)",
            ),
            minion_diff(
                "BG31_327",
                "Thorned Trailblazer",
                None,
                ChangeKind::Buff,
                ChangeKind::Adjusted,
                4,
                3,
                Some("Quilboar"),
                Some("Quilboar"),
                4,
                5,
                4,
                5,
                "One Choose One card each turn has both effects combined. (1 left!)",
                "One Choose One card each turn has both effects combined. (1 left!)",
            ),
            minion_diff(
                "BG34_682",
                "Razorfen Flapper",
                None,
                ChangeKind::Adjusted,
                ChangeKind::Buff,
                4,
                4,
                Some("Quilboar"),
                Some("Quilboar"),
                6,
                2,
                5,
                3,
                "Deathrattle: Get a Blood Gem Barrage.",
                "Battlecry and Deathrattle: Get a Blood Gem Barrage.",
            ),
            minion_diff(
                "BG31_323",
                "Turbo Hogrider",
                None,
                ChangeKind::Buff,
                ChangeKind::Buff,
                6,
                6,
                Some("Quilboar"),
                Some("Quilboar"),
                5,
                7,
                6,
                8,
                "After you play a Choose One card, this plays a Blood Gem on all your other Quilboar.",
                "After you play a Choose One card, this plays 2 Blood Gems on all your Quilboar.",
            ),
            minion_diff(
                "BG33_883",
                "Razorfen Vineweaver",
                None,
                ChangeKind::Adjusted,
                ChangeKind::Buff,
                5,
                5,
                Some("Quilboar"),
                Some("Quilboar"),
                5,
                5,
                4,
                4,
                "Rally: This plays 3 permanent Blood Gems on itself.",
                "Rally: This plays 4 permanent Blood Gems on itself.",
            ),
            minion_diff(
                "BG36_848",
                "Lichling Hoarder",
                None,
                ChangeKind::Buff,
                ChangeKind::Buff,
                5,
                5,
                Some("Undead"),
                Some("Undead"),
                5,
                10,
                6,
                9,
                "Avenge (4): Get a plain copy of a minion that started in your warband this combat.",
                "Avenge (3): Get a plain copy of a minion that started in your warband this combat.",
            ),
            minion_diff(
                "BG36_514",
                "Barrier Banshee",
                None,
                ChangeKind::Buff,
                ChangeKind::Buff,
                5,
                5,
                Some("Undead"),
                Some("Undead"),
                7,
                7,
                8,
                8,
                "After a friendly minion is Reborn, gain Divine Shield and +7/+7.",
                "After a friendly minion is Reborn, gain Divine Shield and +8/+8.",
            ),
            minion_diff(
                "BG25_009",
                "Eternal Summoner",
                None,
                ChangeKind::Buff,
                ChangeKind::Adjusted,
                6,
                5,
                Some("Undead"),
                Some("Undead"),
                8,
                1,
                8,
                1,
                "Reborn. Deathrattle: Summon 1 Eternal Knight.",
                "Reborn. Deathrattle: Summon 1 Eternal Knight.",
            ),
            minion_diff(
                "BG36_372",
                "Holy Vanguard",
                None,
                ChangeKind::Buff,
                ChangeKind::Buff,
                4,
                4,
                None,
                None,
                5,
                5,
                10,
                10,
                "Divine Shield. Has +15/+15 if you have 15 or less Health.",
                "Divine Shield. Has +30/+30 if you have 15 or less Health.",
            ),
            minion_diff(
                "BG34_140",
                "Expert Aviator",
                None,
                ChangeKind::Adjusted,
                ChangeKind::Nerf,
                2,
                2,
                Some("Murloc"),
                Some("Murloc"),
                3,
                4,
                3,
                5,
                "Rally: Summon the highest-Attack minion from your hand for this combat only.",
                "Rally: Summon the highest-Attack Murloc from your hand for this combat only.",
            ),
            minion_diff(
                "BG22_403",
                "Young Murk-Eye",
                None,
                ChangeKind::Adjusted,
                ChangeKind::Buff,
                6,
                6,
                Some("Murloc"),
                Some("Murloc"),
                9,
                6,
                8,
                5,
                "At the end of your turn, trigger the Battlecry of an adjacent minion.",
                "At the end of your turn, trigger the Battlecries of adjacent minions.",
            ),
            minion_diff(
                "BG36_700",
                "Sewer Escapee",
                None,
                ChangeKind::Adjusted,
                ChangeKind::Adjusted,
                4,
                5,
                Some("Murloc"),
                Some("Murloc"),
                4,
                5,
                7,
                7,
                "Activate (1): Give another Murloc +7/+7 and a random Bonus Keyword.",
                "Activate (1): Give another Murloc +7/+7 and a random Bonus Keyword.",
            ),
            minion_diff(
                "BG31_810",
                "Ultraviolet Ascendant",
                None,
                ChangeKind::Buff,
                ChangeKind::Buff,
                6,
                6,
                Some("Elemental"),
                Some("Elemental"),
                6,
                3,
                6,
                6,
                "Start of Combat: Give your other Elementals +3/+2. (Improves after you play an Elemental!)",
                "Start of Combat: Give your other Elementals +3/+3. (Improves after you play an Elemental!)",
            ),
            minion_diff(
                "BG36_851",
                "Spark Snapper",
                None,
                ChangeKind::Buff,
                ChangeKind::Buff,
                5,
                5,
                Some("Mech"),
                Some("Mech"),
                5,
                5,
                6,
                8,
                "Whenever you play a Mech, Magnetize a 2/2 Satellite to it and improve this.",
                "Whenever you play a Mech, Magnetize a 2/3 Satellite to it and improve this.",
            ),
            minion_diff(
                "BG33_828",
                "Ship Master Eudora",
                Some("Returning"),
                ChangeKind::Adjusted,
                ChangeKind::Nerf,
                6,
                5,
                Some("Pirate"),
                Some("Pirate"),
                10,
                5,
                8,
                3,
                "Deathrattle: Give your minions +8/+8. Golden minions keep it permanently.",
                "Deathrattle: Give your minions +6/+6. Golden minions keep it permanently.",
            ),
        ],
        duos_minion_changes: vec![minion_diff(
            "BGDUO_700",
            "Voidpriest Cloner",
            Some("Duos"),
            ChangeKind::Nerf,
            ChangeKind::Nerf,
            3,
            3,
            Some("Aberration"),
            Some("Aberration"),
            4,
            5,
            5,
            6,
            "Whenever you discard a card, Pass a copy of it. (2 times per turn.)",
            "After you discard a card, Pass a plain copy of it. (Once per turn.)",
        )],
        deity_changes: vec![
            minion_diff(
                "BGFYM_000",
                "C'Thun",
                Some("Deity"),
                ChangeKind::Nerf,
                ChangeKind::Adjusted,
                3,
                1,
                Some("Aberration"),
                Some("Aberration"),
                1,
                1,
                1,
                1,
                "Deity. After this awakens, give this minion's stats split amongst your other minions.",
                "Deity. After this awakens, give this minion's stats split amongst your other minions.",
            ),
            minion_diff(
                "BGFYM_011",
                "Y'Shaarj",
                Some("Deity"),
                ChangeKind::Nerf,
                ChangeKind::Adjusted,
                3,
                1,
                Some("Aberration"),
                Some("Aberration"),
                1,
                1,
                1,
                1,
                "Deity. Deathrattle: Summon your first 2 Aberrations that died this combat with their maximum stats (except Deities).",
                "Deity. Deathrattle: Summon your first 2 Aberrations that died this combat with their maximum stats (except Deities).",
            ),
        ],
        tavern_spell_changes: vec![
            spell_diff(
                "BG34_444",
                "Easterly Winds",
                Some("Tavern Spell"),
                ChangeKind::Buff,
                ChangeKind::Buff,
                Some(4),
                Some(4),
                Some(1),
                Some(1),
                "After the Tavern is Refreshed this game, give a random minion in it +8/+8.",
                "After the Tavern is Refreshed this game, give a random minion in it +9/+9.",
            ),
            spell_diff(
                "BG34_689",
                "Blood Gem Barrage",
                Some("Tavern Spell"),
                ChangeKind::Adjusted,
                ChangeKind::Buff,
                Some(3),
                Some(4),
                Some(1),
                Some(1),
                "After the Tavern is Refreshed this game, give its minions +1/+1 worth of Blood Gems.",
                "After the Tavern is Refreshed this game, give its minions +2/+2 worth of Blood Gems.",
            ),
            spell_diff(
                "BG28_698",
                "Gem Confiscation",
                Some("Tavern Spell"),
                ChangeKind::Buff,
                ChangeKind::Buff,
                Some(4),
                Some(4),
                Some(1),
                Some(1),
                "This plays 2 Blood Gems on a minion. It steals all Blood Gems from its neighbors.",
                "This plays 3 Blood Gems on a minion. It steals all Blood Gems from its neighbors.",
            ),
            spell_diff(
                "BG28_604",
                "Butchering",
                Some("Tavern Spell"),
                ChangeKind::Adjusted,
                ChangeKind::Buff,
                Some(5),
                Some(5),
                Some(2),
                Some(3),
                "Destroy a friendly Undead. Your Undead have +5 Attack this game (wherever they are).",
                "Destroy a friendly Undead. Your Undead have +8 Attack this game (wherever they are).",
            ),
        ],
        dark_gift_changes: vec![
            spell_diff(
                "BG36_MidGameEffect_000t30",
                "Spell Siphon",
                Some("Dark Gift"),
                ChangeKind::Nerf,
                ChangeKind::Nerf,
                None,
                None,
                None,
                None,
                "First Appearance Minimum Turn 4",
                "First Appearance Minimum Turn 5",
            ),
            spell_diff(
                "BG36_MidGameEffect_000t81",
                "Transcendence",
                Some("Dark Gift"),
                ChangeKind::Nerf,
                ChangeKind::Nerf,
                None,
                None,
                None,
                None,
                "First Appearance Minimum Turn 7",
                "First Appearance Minimum Turn 8",
            ),
        ],
        greater_trinket_changes: vec![
            TrinketReworkEntry {
                card_id: "BG36_MagicItem_370",
                name: "Maldraxxus Dagger",
                kind: ChangeKind::Adjusted,
                text_kind: ChangeKind::Nerf,
                old_cost: 7,
                new_cost: 6,
                old_rules: "Discover a plain copy of a minion in your warband with a Dark Gift. At the start of each turn, repeat this.",
                new_rules: "Discover a plain copy of a friendly minion with a Dark Gift. Repeat at the start of every 2 turns.",
            },
            TrinketReworkEntry {
                card_id: "BG36_MagicItem_430",
                name: "Sludge Portrait",
                kind: ChangeKind::Nerf,
                text_kind: ChangeKind::Nerf,
                old_cost: 3,
                new_cost: 5,
                old_rules: "Get a Sludge Corrosion. After you discard a card, get a Sludge Corrosion.",
                new_rules: "Get a Sludge Corrosion. After you discard a spell, get a Sludge Corrosion.",
            },
            TrinketReworkEntry {
                card_id: "BG30_MagicItem_951",
                name: "Lava Lamp",
                kind: ChangeKind::Buff,
                text_kind: ChangeKind::Buff,
                old_cost: 2,
                new_cost: 2,
                old_rules: "After you sell 7 minions, get a random Elemental. (7 left!)",
                new_rules: "After you sell 6 minions, get a random Elemental. (6 left!)",
            },
            TrinketReworkEntry {
                card_id: "BG30_MagicItem_989",
                name: "Artisanal Urn",
                kind: ChangeKind::Buff,
                text_kind: ChangeKind::Buff,
                old_cost: 1,
                new_cost: 1,
                old_rules: "Your Undead have +15 Attack.",
                new_rules: "Your Undead have +20 Attack.",
            },
            TrinketReworkEntry {
                card_id: "BG32_MagicItem_232",
                name: "Shark Cannon",
                kind: ChangeKind::Buff,
                text_kind: ChangeKind::Buff,
                old_cost: 0,
                new_cost: 0,
                old_rules: "After you spend 10 Gold, give your Pirates +1/+1 and improve this. (10 Gold left!)",
                new_rules: "After you spend 7 Gold, give your Pirates +1/+1 and improve this. (7 Gold left!)",
            },
            TrinketReworkEntry {
                card_id: "BG30_MagicItem_952",
                name: "Jarred Frostling",
                kind: ChangeKind::Buff,
                text_kind: ChangeKind::Buff,
                old_cost: 3,
                new_cost: 2,
                old_rules: "Start of Combat: Give 2 friendly Elementals \"Deathrattle: Summon a Flourishing Frostling\".",
                new_rules: "Start of Combat: Give 3 friendly Elementals \"Deathrattle: Summon a Flourishing Frostling\".",
            },
        ],
        lesser_cost_increases: vec![
            TrinketCostEntry {
                card_id: "BG36_MagicItem_403",
                name: "Hammer of Twilight",
                old_cost: 1,
                new_cost: 2,
            },
            TrinketCostEntry {
                card_id: "BG36_MagicItem_404",
                name: "Corrupted Baton",
                old_cost: 1,
                new_cost: 2,
            },
            TrinketCostEntry {
                card_id: "BG36_MagicItem_852",
                name: "Willbreaker Sticker",
                old_cost: 1,
                new_cost: 2,
            },
            TrinketCostEntry {
                card_id: "BG36_MagicItem_400",
                name: "Corrupted Coin Portrait",
                old_cost: 0,
                new_cost: 3,
            },
            TrinketCostEntry {
                card_id: "BG32_MagicItem_821",
                name: "Pilgrimp Sticker",
                old_cost: 2,
                new_cost: 3,
            },
            TrinketCostEntry {
                card_id: "BG30_MagicItem_868",
                name: "Rewinder Portrait",
                old_cost: 3,
                new_cost: 4,
            },
            TrinketCostEntry {
                card_id: "BG32_MagicItem_808",
                name: "Bloodbound Earrings",
                old_cost: 0,
                new_cost: 1,
            },
            TrinketCostEntry {
                card_id: "BG36_MagicItem_801",
                name: "Consuming Claw",
                old_cost: 1,
                new_cost: 2,
            },
            TrinketCostEntry {
                card_id: "BG36_MagicItem_206",
                name: "Ominous Stone",
                old_cost: 2,
                new_cost: 3,
            },
        ],
        lesser_cost_decreases: vec![
            TrinketCostEntry {
                card_id: "BG32_MagicItem_360",
                name: "Baleful Incense",
                old_cost: 4,
                new_cost: 3,
            },
            TrinketCostEntry {
                card_id: "BG30_MagicItem_423",
                name: "Innkeeper's Stein",
                old_cost: 1,
                new_cost: 0,
            },
            TrinketCostEntry {
                card_id: "BG30_MagicItem_707",
                name: "Tickatus Sticker",
                old_cost: 3,
                new_cost: 2,
            },
            TrinketCostEntry {
                card_id: "BG32_MagicItem_350",
                name: "Splinter of Aurum",
                old_cost: 3,
                new_cost: 2,
            },
            TrinketCostEntry {
                card_id: "BG35_MagicItem_306",
                name: "Jailer Sticker",
                old_cost: 3,
                new_cost: 2,
            },
            TrinketCostEntry {
                card_id: "BG32_MagicItem_416",
                name: "War Drum",
                old_cost: 3,
                new_cost: 2,
            },
            TrinketCostEntry {
                card_id: "BG36_MagicItem_220",
                name: "Glowing Crystal",
                old_cost: 1,
                new_cost: 0,
            },
            TrinketCostEntry {
                card_id: "BG36_MagicItem_307",
                name: "Wand of Divination",
                old_cost: 1,
                new_cost: 0,
            },
            TrinketCostEntry {
                card_id: "BG32_MagicItem_361",
                name: "Portable Factory",
                old_cost: 6,
                new_cost: 5,
            },
            TrinketCostEntry {
                card_id: "BG32_MagicItem_276",
                name: "Enigmatic Headstone",
                old_cost: 1,
                new_cost: 0,
            },
            TrinketCostEntry {
                card_id: "BG30_MagicItem_804",
                name: "Ancient Wishbone",
                old_cost: 1,
                new_cost: 0,
            },
            TrinketCostEntry {
                card_id: "BG30_MagicItem_924",
                name: "Booty Bay Brew",
                old_cost: 3,
                new_cost: 2,
            },
            TrinketCostEntry {
                card_id: "BG35_MagicItem_301",
                name: "Scraper Sticker",
                old_cost: 2,
                new_cost: 1,
            },
            TrinketCostEntry {
                card_id: "BG30_MagicItem_547",
                name: "Comfy Coffin",
                old_cost: 1,
                new_cost: 0,
            },
            TrinketCostEntry {
                card_id: "BG30_MagicItem_914",
                name: "Nerglish Phrasebook",
                old_cost: 1,
                new_cost: 0,
            },
            TrinketCostEntry {
                card_id: "BG30_MagicItem_437",
                name: "Staff of the Scourge",
                old_cost: 5,
                new_cost: 3,
            },
            TrinketCostEntry {
                card_id: "BG35_MagicItem_851",
                name: "Water Wheel",
                old_cost: 1,
                new_cost: 0,
            },
            TrinketCostEntry {
                card_id: "BG36_MagicItem_301",
                name: "Lockbox Portrait",
                old_cost: 2,
                new_cost: 1,
            },
            TrinketCostEntry {
                card_id: "BG36_MagicItem_810",
                name: "Inductive Gyroblade",
                old_cost: 1,
                new_cost: 0,
            },
            TrinketCostEntry {
                card_id: "BG35_MagicItem_861",
                name: "Baller Portrait",
                old_cost: 3,
                new_cost: 2,
            },
            TrinketCostEntry {
                card_id: "BG32_MagicItem_278",
                name: "Reusable Batteries",
                old_cost: 1,
                new_cost: 0,
            },
            TrinketCostEntry {
                card_id: "BG32_MagicItem_831",
                name: "Sellemental Portrait",
                old_cost: 5,
                new_cost: 4,
            },
            TrinketCostEntry {
                card_id: "BG36_MagicItem_402",
                name: "Mindslasher Portrait",
                old_cost: 5,
                new_cost: 4,
            },
        ],
        greater_cost_increases: vec![
            TrinketCostEntry {
                card_id: "BG36_MagicItem_600",
                name: "Converter Portrait",
                old_cost: 4,
                new_cost: 6,
            },
            TrinketCostEntry {
                card_id: "BG32_MagicItem_925",
                name: "Hackerfin Portrait",
                old_cost: 5,
                new_cost: 6,
            },
            TrinketCostEntry {
                card_id: "BG36_MagicItem_416",
                name: "Evil Experiment",
                old_cost: 0,
                new_cost: 4,
            },
            TrinketCostEntry {
                card_id: "BG36_MagicItem_403t",
                name: "Hammer of Twilight",
                old_cost: 1,
                new_cost: 3,
            },
            TrinketCostEntry {
                card_id: "BG36_MagicItem_404t",
                name: "Corrupted Baton",
                old_cost: 1,
                new_cost: 3,
            },
            TrinketCostEntry {
                card_id: "BG36_MagicItem_602",
                name: "Mask of Ancient Ones",
                old_cost: 3,
                new_cost: 4,
            },
            TrinketCostEntry {
                card_id: "BG35_MagicItem_156",
                name: "Flaming Portrait",
                old_cost: 6,
                new_cost: 7,
            },
            TrinketCostEntry {
                card_id: "BG36_MagicItem_417",
                name: "Makeshift Master",
                old_cost: 0,
                new_cost: 3,
            },
            TrinketCostEntry {
                card_id: "BG36_MagicItem_418",
                name: "Tome of the Ancients",
                old_cost: 0,
                new_cost: 2,
            },
            TrinketCostEntry {
                card_id: "BG32_MagicItem_306",
                name: "Herald Sticker",
                old_cost: 2,
                new_cost: 3,
            },
            TrinketCostEntry {
                card_id: "BG32_MagicItem_284",
                name: "Aggem Sticker",
                old_cost: 0,
                new_cost: 2,
            },
        ],
        greater_cost_decreases: vec![
            TrinketCostEntry {
                card_id: "BG36_MagicItem_850",
                name: "Cookie's Stirring Rod",
                old_cost: 2,
                new_cost: 0,
            },
            TrinketCostEntry {
                card_id: "BG32_MagicItem_301",
                name: "Bassgill Portrait",
                old_cost: 2,
                new_cost: 1,
            },
            TrinketCostEntry {
                card_id: "BG30_MagicItem_406",
                name: "Butcher's Sickle",
                old_cost: 3,
                new_cost: 1,
            },
            TrinketCostEntry {
                card_id: "BG35_MagicItem_712",
                name: "Privateer Portrait",
                old_cost: 3,
                new_cost: 1,
            },
            TrinketCostEntry {
                card_id: "BG32_MagicItem_283",
                name: "Czarina Portrait",
                old_cost: 3,
                new_cost: 1,
            },
            TrinketCostEntry {
                card_id: "BG32_MagicItem_801t",
                name: "Heart of the Forest",
                old_cost: 4,
                new_cost: 3,
            },
            TrinketCostEntry {
                card_id: "BG36_MagicItem_606",
                name: "Writhing Tentacles",
                old_cost: 1,
                new_cost: 0,
            },
            TrinketCostEntry {
                card_id: "BG30_MagicItem_544t",
                name: "Nomi Sticker",
                old_cost: 4,
                new_cost: 1,
            },
            TrinketCostEntry {
                card_id: "BG35_MagicItem_742",
                name: "Accord-o-Tron Portrait",
                old_cost: 5,
                new_cost: 3,
            },
            TrinketCostEntry {
                card_id: "BG30_MagicItem_924t",
                name: "Booty Bay Brew",
                old_cost: 2,
                new_cost: 1,
            },
            TrinketCostEntry {
                card_id: "BG32_MagicItem_888",
                name: "Recycling Sticker",
                old_cost: 5,
                new_cost: 3,
            },
            TrinketCostEntry {
                card_id: "BG35_MagicItem_711",
                name: "Protective Ring",
                old_cost: 3,
                new_cost: 2,
            },
            TrinketCostEntry {
                card_id: "BG35_MagicItem_743",
                name: "Electrode Attractor",
                old_cost: 3,
                new_cost: 1,
            },
            TrinketCostEntry {
                card_id: "BG36_MagicItem_810t",
                name: "Inductive Gyroblade",
                old_cost: 2,
                new_cost: 0,
            },
        ],
        general_changes: &[
            "Aberrations are no longer guaranteed in every lobby.",
            "Sinister Invitation now offers higher-Tier minions more frequently.",
            "Maw Caster can no longer be offered Echoing Voice.",
            "Arch-Villain Rafaam and Victim Specter can no longer be offered in Aberration lobbies.",
            "The increased appearance rate for new Trinkets has been removed. New Trinkets now appear at the same rate as all other Trinkets.",
            "Updated the VFX for Living Azerite and Seafood Stew to resolve more quickly.",
        ],
    }
}

fn localized_card_title(card_id: &str, fallback: &str, assets: &SharedAssets) -> String {
    if current_lang() == Language::Ru {
        let loc = assets.card_name(card_id);
        if !loc.is_empty() && loc != card_id {
            return loc;
        }
    }
    fallback.to_owned()
}

fn contains_ignore_ascii(haystack: &str, needle_lower: &str) -> bool {
    if needle_lower.is_empty() {
        return true;
    }
    haystack.to_lowercase().contains(needle_lower)
}

fn localized_matches(card_id: &str, query_lower: &str, assets: &SharedAssets) -> bool {
    current_lang() == Language::Ru
        && !query_lower.is_empty()
        && contains_ignore_ascii(&assets.card_name(card_id), query_lower)
}

fn card_matches_filter(
    entry: &CardDiffEntry,
    query_lower: &str,
    state: &PatchNotesState,
    assets: &SharedAssets,
) -> bool {
    if !state.change_filter.matches(entry.kind) {
        return false;
    }
    if let Some(ref tribe) = state.tribe_filter {
        let matches_tribe = if tribe.eq_ignore_ascii_case("Neutral") {
            entry.old.tribe.is_none() || entry.new.tribe.is_none()
        } else {
            entry
                .old
                .tribe
                .is_some_and(|t| t.eq_ignore_ascii_case(tribe))
                || entry
                    .new
                    .tribe
                    .is_some_and(|t| t.eq_ignore_ascii_case(tribe))
        };
        if !matches_tribe {
            return false;
        }
    }
    if query_lower.is_empty() {
        return true;
    }
    localized_matches(entry.card_id, query_lower, assets)
        || contains_ignore_ascii(entry.name, query_lower)
        || entry
            .subtitle
            .is_some_and(|s| contains_ignore_ascii(s, query_lower))
        || entry
            .note
            .is_some_and(|s| contains_ignore_ascii(s, query_lower))
        || entry
            .old
            .tribe
            .is_some_and(|s| contains_ignore_ascii(s, query_lower))
        || entry
            .new
            .tribe
            .is_some_and(|s| contains_ignore_ascii(s, query_lower))
        || contains_ignore_ascii(entry.old.rules, query_lower)
        || contains_ignore_ascii(entry.new.rules, query_lower)
}

fn pool_matches_filter(
    item: &PoolCardRef,
    query_lower: &str,
    tribe_filter: Option<&str>,
    assets: &SharedAssets,
) -> bool {
    if let Some(tribe) = tribe_filter
        && !item.tribe.eq_ignore_ascii_case(tribe)
    {
        return false;
    }
    query_lower.is_empty()
        || localized_matches(item.card_id, query_lower, assets)
        || contains_ignore_ascii(item.name, query_lower)
        || contains_ignore_ascii(item.tribe, query_lower)
}

fn trinket_rework_matches_filter(
    entry: &TrinketReworkEntry,
    query_lower: &str,
    state: &PatchNotesState,
    assets: &SharedAssets,
) -> bool {
    if !state.change_filter.matches(entry.kind) {
        return false;
    }
    if let Some(ref tribe) = state.tribe_filter {
        let lower = tribe.to_ascii_lowercase();
        if !contains_ignore_ascii(entry.name, &lower)
            && !contains_ignore_ascii(entry.old_rules, &lower)
            && !contains_ignore_ascii(entry.new_rules, &lower)
        {
            return false;
        }
    }
    query_lower.is_empty()
        || localized_matches(entry.card_id, query_lower, assets)
        || contains_ignore_ascii(entry.name, query_lower)
        || contains_ignore_ascii(entry.old_rules, query_lower)
        || contains_ignore_ascii(entry.new_rules, query_lower)
}

fn trinket_cost_matches_filter(
    entry: &TrinketCostEntry,
    is_increase: bool,
    query_lower: &str,
    state: &PatchNotesState,
    assets: &SharedAssets,
) -> bool {
    let kind = if is_increase {
        ChangeKind::Nerf
    } else {
        ChangeKind::Buff
    };
    if !state.change_filter.matches(kind) {
        return false;
    }
    if let Some(ref tribe) = state.tribe_filter
        && !contains_ignore_ascii(entry.name, &tribe.to_ascii_lowercase())
    {
        return false;
    }
    query_lower.is_empty()
        || localized_matches(entry.card_id, query_lower, assets)
        || contains_ignore_ascii(entry.name, query_lower)
}

pub fn show_patch_notes(
    ui: &mut egui::Ui,
    state: &mut PatchNotesState,
    assets: &mut SharedAssets,
    pal: Palette,
) -> bool {
    if state.patch == PatchId::Patch37_2 {
        return patch_37_2::show_patch_37_2(ui, state, assets, pal);
    }
    let mut back = ui.input(|i| i.key_pressed(egui::Key::Escape));
    let doc = patch_36_6_3();

    egui::TopBottomPanel::top("cinder_patch_notes_header")
        .frame(egui::Frame::new().fill(pal.bg))
        .show_inside(ui, |ui| {
            let total_w = ui.available_width().max(320.0);
            let pad_x = f32::from(PAGE_PAD_X);
            let content_w = (total_w - 2.0 * pad_x).max(320.0);
            ui.add_space(f32::from(PAGE_PAD_Y));
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.add_space(pad_x);
                ui.allocate_ui_with_layout(
                    Vec2::new(content_w, 0.0),
                    egui::Layout::top_down(egui::Align::LEFT),
                    |ui| {
                        ui.set_width(content_w);
                        if paint_sticky_header(ui, state, doc, content_w, pal) {
                            back = true;
                        }
                    },
                );
            });
            ui.add_space(8.0);
            h_hairline(ui, pal.hairline);
        });

    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(pal.bg).inner_margin(Margin::ZERO))
        .show_inside(ui, |ui| {
            let mut scroll = egui::ScrollArea::vertical()
                .id_salt("cinder_patch_36_6_3_scroll")
                .auto_shrink([false, false]);
            if state.reset_scroll {
                scroll = scroll.vertical_scroll_offset(0.0);
                state.reset_scroll = false;
            }
            scroll.show(ui, |ui| {
                let total_w = ui.available_width().max(320.0);
                let pad_x = f32::from(PAGE_PAD_X);
                let content_w = (total_w - 2.0 * pad_x).max(320.0);

                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.add_space(pad_x);
                    ui.allocate_ui_with_layout(
                        Vec2::new(content_w, 0.0),
                        egui::Layout::top_down(egui::Align::LEFT),
                        |ui| {
                            ui.set_width(content_w);
                            paint_patch_body(ui, state, doc, content_w, assets, pal);
                        },
                    );
                });
                ui.add_space(28.0);
            });
        });

    back
}

fn paint_sticky_header(
    ui: &mut egui::Ui,
    state: &mut PatchNotesState,
    doc: &PatchNoteDoc,
    content_w: f32,
    pal: Palette,
) -> bool {
    let mut back = false;
    ui.horizontal(|ui| {
        if paint_breadcrumb_back(ui, t("← Matches", "← Матчи"), pal) {
            back = true;
        }
        ui.add_space(8.0);
        ui.label(
            egui::RichText::new("/")
                .font(mono(TYPE_BODY))
                .color(pal.text_muted),
        );
        ui.add_space(8.0);
        let pill_rect = ui.allocate_space(Vec2::new(96.0, 22.0)).1;
        ui.painter()
            .rect_filled(pill_rect, CornerRadius::ZERO, pal.coral_fill);
        ui.painter().text(
            pill_rect.center(),
            Align2::CENTER_CENTER,
            if current_lang() == Language::Ru {
                format!("ПАТЧ {}", doc.version)
            } else {
                format!("PATCH {}", doc.version)
            },
            mono(TYPE_EYEBROW),
            pal.accent_coral,
        );
        ui.add_space(10.0);
        ui.label(
            egui::RichText::new(doc.title)
                .font(sans_bold(TYPE_TITLE))
                .color(pal.text_primary),
        );

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for d in [PatchDensity::Compact, PatchDensity::Tokens] {
                if hairline_action(ui, d.label(), state.density == d, true).clicked()
                    && state.density != d
                {
                    state.density = d;
                    state.reset_scroll = true;
                }
            }
            ui.add_space(8.0);
            ui.label(
                egui::RichText::new(format!(
                    "{} · {}",
                    doc.published,
                    t("Test Preview", "Тест-превью")
                ))
                .font(mono(TYPE_EYEBROW))
                .color(pal.text_muted),
            );
        });
    });

    ui.add_space(10.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(16.0, 4.0);
        for f in PatchSectionFilter::ALL {
            let count = match f {
                PatchSectionFilter::All => None,
                PatchSectionFilter::Minions => {
                    Some(doc.minion_changes.len() + doc.duos_minion_changes.len())
                }
                PatchSectionFilter::SpellsAndDeities => Some(
                    doc.deity_changes.len()
                        + doc.tavern_spell_changes.len()
                        + doc.dark_gift_changes.len(),
                ),
                PatchSectionFilter::Trinkets => Some(
                    doc.greater_trinket_changes.len()
                        + doc.lesser_cost_increases.len()
                        + doc.lesser_cost_decreases.len()
                        + doc.greater_cost_increases.len()
                        + doc.greater_cost_decreases.len(),
                ),
                PatchSectionFilter::General => Some(
                    doc.returning_minions.len()
                        + doc.removed_minions.len()
                        + doc.general_changes.len(),
                ),
            };
            let label = match count {
                Some(n) => format!("{} ({n})", f.label()),
                None => f.label().to_owned(),
            };
            if nav_link(ui, &label, state.filter == f, sans(TYPE_BODY)).clicked()
                && state.filter != f
            {
                state.filter = f;
                state.reset_scroll = true;
            }
        }
    });

    ui.add_space(10.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
        let search_w = if content_w >= 860.0 { 240.0 } else { 180.0 };
        egui::Frame::NONE
            .fill(pal.surface)
            .inner_margin(Margin::symmetric(8, 4))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut state.search)
                            .desired_width(search_w)
                            .frame(false)
                            .font(sans(TYPE_BODY))
                            .hint_text(
                                egui::RichText::new(t(
                                    "Search card, tribe, keyword…",
                                    "Поиск карты, расы, свойства…",
                                ))
                                .color(pal.text_muted),
                            ),
                    );
                    if resp.changed() {
                        state.reset_scroll = true;
                    }
                    if !state.search.is_empty()
                        && ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new("×")
                                        .font(sans_bold(TYPE_BODY))
                                        .color(pal.text_secondary),
                                )
                                .frame(false),
                            )
                            .clicked()
                    {
                        state.search.clear();
                        state.reset_scroll = true;
                    }
                });
            });

        for cf in ChangeFilter::ALL {
            if hairline_action(ui, cf.label(), state.change_filter == cf, true).clicked()
                && state.change_filter != cf
            {
                state.change_filter = cf;
                state.reset_scroll = true;
            }
        }

        let lang = current_lang();
        let selected_tribe_lbl = match state.tribe_filter.as_deref() {
            None => t("All Tribes", "Все расы").to_owned(),
            Some(tr_en) => race_label(tr_en, lang),
        };
        egui::ComboBox::from_id_salt("cinder_patch_notes_tribe_combo")
            .selected_text(
                egui::RichText::new(selected_tribe_lbl)
                    .font(sans(TYPE_BODY))
                    .color(pal.text_primary),
            )
            .width(126.0)
            .show_ui(ui, |ui| {
                if ui
                    .selectable_label(state.tribe_filter.is_none(), t("All Tribes", "Все расы"))
                    .clicked()
                {
                    state.tribe_filter = None;
                    state.reset_scroll = true;
                }
                for &tribe in TRIBE_OPTIONS {
                    let active = state
                        .tribe_filter
                        .as_deref()
                        .is_some_and(|t| t.eq_ignore_ascii_case(tribe));
                    let disp = race_label(tribe, lang);
                    if ui.selectable_label(active, disp).clicked() {
                        state.tribe_filter = Some(tribe.to_owned());
                        state.reset_scroll = true;
                    }
                }
            });

        if state.has_active_filters()
            && nav_link(
                ui,
                t("Reset filters", "Сбросить фильтры"),
                false,
                sans(TYPE_BODY),
            )
            .clicked()
        {
            state.reset_filters();
        }
    });

    back
}

fn paint_breadcrumb_back(ui: &mut egui::Ui, label: &str, pal: Palette) -> bool {
    let font = sans_bold(TYPE_BODY);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font.clone(), pal.text_secondary);
    let (rect, resp) =
        ui.allocate_exact_size(Vec2::new(galley.size().x + 14.0, 22.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let (bg, fg) = if resp.hovered() {
            (pal.tonal_hover, pal.text_primary)
        } else {
            (pal.tonal_fill, pal.text_secondary)
        };
        ui.painter().rect_filled(rect, CornerRadius::ZERO, bg);
        ui.painter()
            .text(rect.center(), Align2::CENTER_CENTER, label, font, fg);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

fn paint_patch_body(
    ui: &mut egui::Ui,
    state: &mut PatchNotesState,
    doc: &PatchNoteDoc,
    content_w: f32,
    assets: &mut SharedAssets,
    pal: Palette,
) {
    let query_lower = state.search.trim().to_lowercase();
    let filtering = state.has_active_filters();
    let mut rendered_any = false;

    if state.filter == PatchSectionFilter::All && !filtering {
        paint_dev_comment_box(ui, &mut state.show_dev_comment, doc, content_w, pal);
        ui.add_space(18.0);
        rendered_any = true;
    }

    if matches!(
        state.filter,
        PatchSectionFilter::All | PatchSectionFilter::General
    ) {
        let returning: Vec<&PoolCardRef> = if state.change_filter == ChangeFilter::All
            || state.change_filter == ChangeFilter::Buffs
        {
            doc.returning_minions
                .iter()
                .filter(|m| {
                    pool_matches_filter(m, &query_lower, state.tribe_filter.as_deref(), assets)
                })
                .collect()
        } else {
            Vec::new()
        };
        let removed: Vec<&PoolCardRef> = if state.change_filter == ChangeFilter::All
            || state.change_filter == ChangeFilter::Nerfs
        {
            doc.removed_minions
                .iter()
                .filter(|m| {
                    pool_matches_filter(m, &query_lower, state.tribe_filter.as_deref(), assets)
                })
                .collect()
        } else {
            Vec::new()
        };
        if !returning.is_empty() || !removed.is_empty() {
            paint_pool_changes(ui, &returning, &removed, content_w, assets, pal);
            ui.add_space(20.0);
            rendered_any = true;
        }
    }

    if matches!(
        state.filter,
        PatchSectionFilter::All | PatchSectionFilter::Minions
    ) {
        let solo: Vec<&CardDiffEntry> = doc
            .minion_changes
            .iter()
            .filter(|e| card_matches_filter(e, &query_lower, state, assets))
            .collect();
        let duos: Vec<&CardDiffEntry> = doc
            .duos_minion_changes
            .iter()
            .filter(|e| card_matches_filter(e, &query_lower, state, assets))
            .collect();
        if !solo.is_empty() {
            let sub = if filtering {
                if current_lang() == Language::Ru {
                    format!(
                        "Показано {} из 28 соло ({} всего из 29 существ)",
                        solo.len(),
                        solo.len() + duos.len()
                    )
                } else {
                    format!(
                        "Showing {} of 28 solo ({} matching across 29 minions)",
                        solo.len(),
                        solo.len() + duos.len()
                    )
                }
            } else {
                t(
                    "28 Solo + 1 Duos (29 total) · Green = Buff · Red = Nerf · Gold = Adjusted",
                    "28 Соло + 1 Дуо (всего 29) · Зелёный = Ап · Красный = Нерф · Золотой = Измен.",
                )
                .to_owned()
            };
            paint_section_header(
                ui,
                t("Minion Changes", "Изменения существ"),
                Some(&sub),
                pal,
            );
            paint_two_col_grid(
                ui,
                &solo,
                content_w,
                diff_grid_min_w(state.density),
                pal,
                |ui, entry, col_w| {
                    paint_card_diff_row(ui, entry, state.density, col_w, assets, pal);
                },
            );
            ui.add_space(16.0);
            rendered_any = true;
        }
        if !duos.is_empty() {
            paint_section_header(
                ui,
                t("Duos Minion Changes", "Изменения существ (Дуо)"),
                Some(t("1 Duos update", "1 изменение для Дуо")),
                pal,
            );
            paint_two_col_grid(
                ui,
                &duos,
                content_w,
                diff_grid_min_w(state.density),
                pal,
                |ui, entry, col_w| {
                    paint_card_diff_row(ui, entry, state.density, col_w, assets, pal);
                },
            );
            ui.add_space(20.0);
            rendered_any = true;
        }
    }

    if matches!(
        state.filter,
        PatchSectionFilter::All | PatchSectionFilter::SpellsAndDeities
    ) {
        let deities: Vec<&CardDiffEntry> = doc
            .deity_changes
            .iter()
            .filter(|e| card_matches_filter(e, &query_lower, state, assets))
            .collect();
        let spells: Vec<&CardDiffEntry> = doc
            .tavern_spell_changes
            .iter()
            .filter(|e| card_matches_filter(e, &query_lower, state, assets))
            .collect();
        let gifts: Vec<&CardDiffEntry> = doc
            .dark_gift_changes
            .iter()
            .filter(|e| card_matches_filter(e, &query_lower, state, assets))
            .collect();

        if !deities.is_empty() {
            paint_section_header(
                ui,
                t("Deity Changes", "Изменения Божеств"),
                Some(t(
                    "Deities now require 4 friendly Aberration deaths per combat to summon, up from 3.",
                    "Для призыва Божества теперь требуется гибель 4 ваших Аберраций (вместо 3).",
                )),
                pal,
            );
            paint_two_col_grid(
                ui,
                &deities,
                content_w,
                diff_grid_min_w(state.density),
                pal,
                |ui, entry, col_w| {
                    paint_card_diff_row(ui, entry, state.density, col_w, assets, pal);
                },
            );
            ui.add_space(16.0);
            rendered_any = true;
        }
        if !spells.is_empty() {
            paint_section_header(
                ui,
                t("Tavern Spell Changes", "Изменения заклинаний таверны"),
                None,
                pal,
            );
            paint_two_col_grid(
                ui,
                &spells,
                content_w,
                diff_grid_min_w(state.density),
                pal,
                |ui, entry, col_w| {
                    paint_card_diff_row(ui, entry, state.density, col_w, assets, pal);
                },
            );
            ui.add_space(16.0);
            rendered_any = true;
        }
        if !gifts.is_empty() {
            paint_section_header(
                ui,
                t("Dark Gift Changes", "Изменения Тёмных даров"),
                None,
                pal,
            );
            paint_two_col_grid(
                ui,
                &gifts,
                content_w,
                TWO_COL_COMPACT_MIN_W,
                pal,
                |ui, entry, col_w| {
                    paint_dark_gift_row(ui, entry, col_w, assets, pal);
                },
            );
            ui.add_space(20.0);
            rendered_any = true;
        }
    }

    if matches!(
        state.filter,
        PatchSectionFilter::All | PatchSectionFilter::Trinkets
    ) {
        let reworks: Vec<&TrinketReworkEntry> = doc
            .greater_trinket_changes
            .iter()
            .filter(|e| trinket_rework_matches_filter(e, &query_lower, state, assets))
            .collect();
        let l_inc: Vec<&TrinketCostEntry> = doc
            .lesser_cost_increases
            .iter()
            .filter(|e| trinket_cost_matches_filter(e, true, &query_lower, state, assets))
            .collect();
        let l_dec: Vec<&TrinketCostEntry> = doc
            .lesser_cost_decreases
            .iter()
            .filter(|e| trinket_cost_matches_filter(e, false, &query_lower, state, assets))
            .collect();
        let g_inc: Vec<&TrinketCostEntry> = doc
            .greater_cost_increases
            .iter()
            .filter(|e| trinket_cost_matches_filter(e, true, &query_lower, state, assets))
            .collect();
        let g_dec: Vec<&TrinketCostEntry> = doc
            .greater_cost_decreases
            .iter()
            .filter(|e| trinket_cost_matches_filter(e, false, &query_lower, state, assets))
            .collect();

        if !reworks.is_empty() {
            paint_section_header(
                ui,
                t("Greater Trinket Changes", "Изменения больших аксессуаров"),
                None,
                pal,
            );
            paint_two_col_grid(
                ui,
                &reworks,
                content_w,
                TWO_COL_DIFF_TOKENS_MIN_W,
                pal,
                |ui, entry, col_w| {
                    paint_trinket_rework_row(ui, entry, col_w, assets, pal);
                },
            );
            ui.add_space(16.0);
            rendered_any = true;
        }
        if !l_inc.is_empty() || !l_dec.is_empty() {
            let sub = if current_lang() == Language::Ru {
                format!("{} подорожаний · {} удешевлений", l_inc.len(), l_dec.len())
            } else {
                format!(
                    "{} cost increases · {} cost decreases",
                    l_inc.len(),
                    l_dec.len()
                )
            };
            paint_section_header(
                ui,
                t(
                    "Lesser Trinket Cost-Only Changes",
                    "Изменения цены малых аксессуаров",
                ),
                Some(&sub),
                pal,
            );
            if !l_inc.is_empty() {
                paint_trinket_cost_group(
                    ui,
                    t("Cost Increases", "Увеличение цены"),
                    &l_inc,
                    true,
                    false,
                    content_w,
                    assets,
                    pal,
                );
                ui.add_space(10.0);
            }
            if !l_dec.is_empty() {
                paint_trinket_cost_group(
                    ui,
                    t("Cost Decreases", "Снижение цены"),
                    &l_dec,
                    false,
                    false,
                    content_w,
                    assets,
                    pal,
                );
            }
            ui.add_space(16.0);
            rendered_any = true;
        }
        if !g_inc.is_empty() || !g_dec.is_empty() {
            let sub = if current_lang() == Language::Ru {
                format!("{} подорожаний · {} удешевлений", g_inc.len(), g_dec.len())
            } else {
                format!(
                    "{} cost increases · {} cost decreases",
                    g_inc.len(),
                    g_dec.len()
                )
            };
            paint_section_header(
                ui,
                t(
                    "Greater Trinket Cost-Only Changes",
                    "Изменения цены больших аксессуаров",
                ),
                Some(&sub),
                pal,
            );
            if !g_inc.is_empty() {
                paint_trinket_cost_group(
                    ui,
                    t("Cost Increases", "Увеличение цены"),
                    &g_inc,
                    true,
                    true,
                    content_w,
                    assets,
                    pal,
                );
                ui.add_space(10.0);
            }
            if !g_dec.is_empty() {
                paint_trinket_cost_group(
                    ui,
                    t("Cost Decreases", "Снижение цены"),
                    &g_dec,
                    false,
                    true,
                    content_w,
                    assets,
                    pal,
                );
            }
            ui.add_space(20.0);
            rendered_any = true;
        }
    }

    if matches!(
        state.filter,
        PatchSectionFilter::All | PatchSectionFilter::General
    ) && matches!(
        state.change_filter,
        ChangeFilter::All | ChangeFilter::Adjusted
    ) {
        let bullets: Vec<&str> = doc
            .general_changes
            .iter()
            .copied()
            .filter(|line| {
                let tribe_ok = state
                    .tribe_filter
                    .as_deref()
                    .is_none_or(|t| contains_ignore_ascii(line, &t.to_lowercase()));
                tribe_ok && (query_lower.is_empty() || contains_ignore_ascii(line, &query_lower))
            })
            .collect();
        if !bullets.is_empty() {
            paint_section_header(ui, t("General Changes", "Общие изменения"), None, pal);
            paint_general_changes(ui, &bullets, content_w, pal);
            ui.add_space(20.0);
            rendered_any = true;
        }
    }

    if !rendered_any {
        ui.add_space(36.0);
        ui.vertical_centered(|ui| {
            ui.label(
                egui::RichText::new(t(
                    "No patch notes match the active filters.",
                    "Нет изменений, подходящих под выбранные фильтры.",
                ))
                .font(sans(TYPE_BODY))
                .color(pal.text_muted),
            );
            ui.add_space(10.0);
            if hairline_action(ui, t("Reset filters", "Сбросить фильтры"), false, true).clicked()
            {
                state.reset_filters();
            }
        });
    }
}

pub(super) fn diff_grid_min_w(density: PatchDensity) -> f32 {
    match density {
        PatchDensity::Compact => TWO_COL_COMPACT_MIN_W,
        PatchDensity::Tokens => TWO_COL_DIFF_TOKENS_MIN_W,
    }
}

pub(super) fn paint_two_col_grid<T>(
    ui: &mut egui::Ui,
    items: &[T],
    avail_w: f32,
    two_col_min_w: f32,
    pal: Palette,
    mut paint_item: impl FnMut(&mut egui::Ui, &T, f32),
) {
    if avail_w >= two_col_min_w && items.len() >= 2 {
        let col_w = ((avail_w - TWO_COL_GAP) * 0.5).floor().max(260.0);
        for pair in items.chunks(2) {
            let pair_resp = ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.allocate_ui_with_layout(
                    Vec2::new(col_w, 0.0),
                    egui::Layout::top_down(egui::Align::LEFT),
                    |ui| {
                        ui.set_width(col_w);
                        paint_item(ui, &pair[0], col_w);
                    },
                );
                if let Some(right) = pair.get(1) {
                    ui.add_space(TWO_COL_GAP);
                    ui.allocate_ui_with_layout(
                        Vec2::new(col_w, 0.0),
                        egui::Layout::top_down(egui::Align::LEFT),
                        |ui| {
                            ui.set_width(col_w);
                            paint_item(ui, right, col_w);
                        },
                    );
                }
            });
            if pair.len() == 2 {
                let r = pair_resp.response.rect;
                let div_x = (r.left() + col_w + TWO_COL_GAP * 0.5).floor() + 0.5;
                ui.painter().line_segment(
                    [
                        Pos2::new(div_x, r.top() + 4.0),
                        Pos2::new(div_x, r.bottom() - 4.0),
                    ],
                    Stroke::new(1.0, pal.row_hairline),
                );
            }
        }
    } else {
        for item in items {
            paint_item(ui, item, avail_w);
        }
    }
}

fn paint_section_header(ui: &mut egui::Ui, title: &str, subtitle: Option<&str>, pal: Palette) {
    ui.horizontal_wrapped(|ui| {
        ui.label(
            egui::RichText::new(title)
                .font(sans_bold(TYPE_SECTION))
                .color(pal.text_primary),
        );
        if let Some(sub) = subtitle {
            ui.add_space(10.0);
            ui.label(
                egui::RichText::new(sub)
                    .font(sans(TYPE_BODY))
                    .color(pal.text_secondary),
            );
        }
    });
    ui.add_space(5.0);
    h_hairline(ui, pal.row_hairline);
}

fn paint_dev_comment_box(
    ui: &mut egui::Ui,
    open: &mut bool,
    doc: &PatchNoteDoc,
    content_w: f32,
    pal: Palette,
) {
    let resp = egui::Frame::NONE
        .fill(pal.surface)
        .inner_margin(Margin::symmetric(16, 12))
        .show(ui, |ui| {
            ui.set_width((content_w - 32.0).max(220.0));
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(t("DEVELOPER COMMENT", "КОММЕНТАРИЙ РАЗРАБОТЧИКОВ"))
                        .font(mono(TYPE_EYEBROW))
                        .color(pal.accent_coral),
                );
                ui.add_space(10.0);
                ui.label(
                    egui::RichText::new(t(
                        "Aberration 50% lobby rate · Deities 3 → 4 deaths",
                        "Аберрации в 50% лобби · Божества: 3 → 4 смерти",
                    ))
                    .font(sans(TYPE_BODY))
                    .color(pal.text_secondary),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let toggle_label = if *open {
                        t("Hide", "Скрыть")
                    } else {
                        t("Show", "Показать")
                    };
                    if hairline_action(ui, toggle_label, *open, true).clicked() {
                        *open = !*open;
                    }
                });
            });
            if *open {
                ui.add_space(8.0);
                let prose_w = (content_w - 40.0).clamp(200.0, MAX_PROSE_WIDTH);
                ui.allocate_ui_with_layout(
                    Vec2::new(prose_w, 0.0),
                    egui::Layout::top_down(egui::Align::LEFT),
                    |ui| {
                        ui.set_width(prose_w);
                        for (idx, para) in doc.dev_comments.iter().enumerate() {
                            if idx > 0 {
                                ui.add_space(7.0);
                            }
                            ui.label(
                                egui::RichText::new(*para)
                                    .font(sans(TYPE_BODY))
                                    .color(pal.text_secondary),
                            );
                        }
                    },
                );
            }
        });
    let r = resp.response.rect;
    ui.painter().rect_filled(
        Rect::from_min_size(r.min, Vec2::new(2.0, r.height())),
        CornerRadius::ZERO,
        pal.accent_coral,
    );
}

fn paint_pool_changes(
    ui: &mut egui::Ui,
    returning: &[&PoolCardRef],
    removed: &[&PoolCardRef],
    content_w: f32,
    assets: &mut SharedAssets,
    pal: Palette,
) -> (f32, f32) {
    paint_section_header(
        ui,
        t("Minion Pool Changes", "Изменения пула существ"),
        None,
        pal,
    );
    ui.add_space(10.0);

    let mut ret_h = 0.0_f32;
    let mut rem_h = 0.0_f32;
    let ret_hdr = t("RETURNING MINIONS", "ВОЗВРАЩЕНИЕ В ПУЛ");
    let rem_hdr = t("REMOVED MINIONS", "УДАЛЕНО ИЗ ПУЛА");
    if content_w >= 680.0 && !returning.is_empty() && !removed.is_empty() {
        ui.columns(2, |cols| {
            cols[0].set_width((cols[0].available_width()).max(200.0));
            ret_h = paint_pool_group(&mut cols[0], ret_hdr, pal.hero_win, returning, assets, pal);
            cols[1].set_width((cols[1].available_width()).max(200.0));
            rem_h = paint_pool_group(&mut cols[1], rem_hdr, pal.hero_loss, removed, assets, pal);
        });
    } else {
        if !returning.is_empty() {
            ret_h = paint_pool_group(ui, ret_hdr, pal.hero_win, returning, assets, pal);
            ui.add_space(10.0);
        }
        if !removed.is_empty() {
            rem_h = paint_pool_group(ui, rem_hdr, pal.hero_loss, removed, assets, pal);
        }
    }
    (ret_h, rem_h)
}

fn paint_pool_group(
    ui: &mut egui::Ui,
    heading: &str,
    accent: Color32,
    items: &[&PoolCardRef],
    assets: &mut SharedAssets,
    pal: Palette,
) -> f32 {
    let frame_resp = egui::Frame::NONE
        .fill(pal.surface)
        .inner_margin(Margin::symmetric(14, 10))
        .show(ui, |ui| {
            let inner_w = ui.available_width().max(180.0);
            ui.set_min_width(inner_w);
            ui.label(
                egui::RichText::new(heading)
                    .font(mono(TYPE_EYEBROW))
                    .color(accent),
            );
            ui.add_space(6.0);
            let gap = 20.0;
            let cols: usize = if inner_w >= 1360.0 && items.len() >= 3 {
                3
            } else if inner_w >= 820.0 && items.len() >= 2 {
                2
            } else {
                1
            };
            let tile_w =
                ((inner_w - gap * (cols.saturating_sub(1) as f32)) / (cols as f32)).max(180.0);
            for (row_idx, row) in items.chunks(cols).enumerate() {
                let (row_rect, _) =
                    ui.allocate_exact_size(Vec2::new(inner_w, 36.0), Sense::hover());
                let row_visible = ui.is_rect_visible(row_rect);
                for (c_idx, item) in row.iter().enumerate() {
                    let x = row_rect.left() + (c_idx as f32) * (tile_w + gap);
                    let rect =
                        Rect::from_min_size(Pos2::new(x, row_rect.top()), Vec2::new(tile_w, 36.0));
                    let resp = ui.interact(
                        rect,
                        ui.id()
                            .with(("pn_pool", heading, row_idx, c_idx, item.card_id, item.name)),
                        Sense::click(),
                    );
                    attach_card_link_context_menu(&resp, item.card_id, false, assets);
                    if row_visible {
                        if resp.hovered() {
                            ui.painter()
                                .rect_filled(rect, CornerRadius::ZERO, pal.tonal_hover);
                        }
                        assets.mark_card_visible(item.card_id);
                        let icon_center = Pos2::new(rect.left() + 16.0, rect.center().y);
                        assets.paint_circular_medallion(
                            ui,
                            icon_center,
                            13.5,
                            item.card_id,
                            pal.hairline,
                            1.0,
                            pal,
                        );
                        let disp_name = localized_card_title(item.card_id, item.name, assets);
                        let tribe_disp = race_label(item.tribe, current_lang());
                        ui.painter().text(
                            Pos2::new(icon_center.x + 22.0, rect.center().y),
                            Align2::LEFT_CENTER,
                            disp_name,
                            sans_bold(TYPE_BODY),
                            pal.text_primary,
                        );
                        if item.tier > 0 {
                            ui.painter().text(
                                Pos2::new(rect.right() - 8.0, rect.center().y),
                                Align2::RIGHT_CENTER,
                                if current_lang() == Language::Ru {
                                    format!("Тир {} · {tribe_disp}", item.tier)
                                } else {
                                    format!("Tier {} · {tribe_disp}", item.tier)
                                },
                                mono(TYPE_EYEBROW),
                                pal.text_secondary,
                            );
                        } else {
                            ui.painter().text(
                                Pos2::new(rect.right() - 8.0, rect.center().y),
                                Align2::RIGHT_CENTER,
                                tribe_disp,
                                mono(TYPE_EYEBROW),
                                pal.text_secondary,
                            );
                        }
                    }
                    if resp.hovered() {
                        let preview_anchor = Rect::from_min_size(
                            rect.min,
                            Vec2::new(260.0_f32.min(rect.width()), rect.height()),
                        );
                        assets.show_tile_card_preview(ui.ctx(), preview_anchor, item.card_id, None);
                    }
                }
            }
        });
    let r = frame_resp.response.rect;
    ui.painter().rect_filled(
        Rect::from_min_size(r.min, Vec2::new(2.0, r.height())),
        CornerRadius::ZERO,
        accent,
    );
    r.height()
}

fn diff_stat_colors(entry: &CardDiffEntry, pal: Palette) -> (Color32, Color32) {
    let atk_color = match (entry.old.atk, entry.new.atk) {
        (Some(o), Some(n)) if n > o => pal.hero_win,
        (Some(o), Some(n)) if n < o => pal.hero_loss,
        _ => Color32::WHITE,
    };
    let hp_color = match (entry.old.hp, entry.new.hp) {
        (Some(o), Some(n)) if n > o => pal.hero_win,
        (Some(o), Some(n)) if n < o => pal.hero_loss,
        _ => Color32::WHITE,
    };
    (atk_color, hp_color)
}

fn spell_diff_cost_color(entry: &CardDiffEntry, pal: Palette) -> Color32 {
    match (entry.old.cost, entry.new.cost) {
        (Some(o), Some(n)) if n < o => pal.hero_win,
        (Some(o), Some(n)) if n > o => pal.hero_loss,
        _ => Color32::WHITE,
    }
}

fn build_diff_layout_job(
    old: &str,
    new: &str,
    text_kind: ChangeKind,
    wrap_w: f32,
    pal: Palette,
) -> LayoutJob {
    let segs = diff_words(old, new);
    let mut job = LayoutJob::default();
    job.wrap.max_width = wrap_w.max(120.0);
    let same_fmt = TextFormat {
        font_id: sans(TYPE_BODY),
        color: pal.text_primary,
        ..Default::default()
    };
    let removed_fmt = TextFormat {
        font_id: sans(TYPE_BODY),
        color: pal.text_muted,
        strikethrough: Stroke::new(1.0, pal.text_muted),
        ..Default::default()
    };
    let added_fmt = TextFormat {
        font_id: sans_bold(TYPE_BODY),
        color: text_kind.color(pal),
        ..Default::default()
    };
    for (idx, seg) in segs.iter().enumerate() {
        if idx > 0 {
            job.append(" ", 0.0, same_fmt.clone());
        }
        match seg {
            DiffSegment::Same(t) => job.append(t, 0.0, same_fmt.clone()),
            DiffSegment::Removed(t) => job.append(t, 0.0, removed_fmt.clone()),
            DiffSegment::Added(t) => job.append(t, 0.0, added_fmt.clone()),
        }
    }
    job
}

fn explicit_non_text_summary(entry: &CardDiffEntry) -> Option<String> {
    if entry.old.rules != entry.new.rules {
        return None;
    }
    let mut parts: Vec<String> = Vec::new();
    let lang = current_lang();
    let ru = lang == Language::Ru;
    if entry.old.tribe != entry.new.tribe {
        let new_t = race_label(entry.new.tribe.unwrap_or("Neutral"), lang);
        if entry.old.tribe.is_none() {
            if ru {
                parts.push(format!("Добавлен тип существа: {new_t}"));
            } else {
                parts.push(format!("Added Minion Type: {new_t}"));
            }
        } else {
            let old_t = race_label(entry.old.tribe.unwrap_or("Neutral"), lang);
            if ru {
                parts.push(format!("Тип существа: {old_t} → {new_t}"));
            } else {
                parts.push(format!("Minion Type: {old_t} → {new_t}"));
            }
        }
    }
    if let (Some(ot), Some(nt)) = (entry.old.tier, entry.new.tier)
        && ot != nt
    {
        if entry.subtitle == Some("Deity") {
            if ru {
                parts.push(format!("Тир Божества: {ot} → {nt} (меньше урона по герою)"));
            } else {
                parts.push(format!("Deity Tavern Tier: {ot} → {nt} (less hero damage)"));
            }
        } else if ru {
            parts.push(format!("Тир таверны: {ot} → {nt}"));
        } else {
            parts.push(format!("Tavern Tier: {ot} → {nt}"));
        }
    }
    if let (Some(oa), Some(oh), Some(na), Some(nh)) =
        (entry.old.atk, entry.old.hp, entry.new.atk, entry.new.hp)
        && (oa != na || oh != nh)
    {
        if ru {
            parts.push(format!("Базовые статы: {oa}/{oh} → {na}/{nh}"));
        } else {
            parts.push(format!("Base Stats: {oa}/{oh} → {na}/{nh}"));
        }
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join(" · "))
    }
}

struct MetaTag {
    label: String,
    fg: Color32,
    bg: Color32,
    border: Option<Color32>,
}

fn build_meta_tags(entry: &CardDiffEntry, pal: Palette) -> Vec<MetaTag> {
    let mut tags = Vec::with_capacity(5);
    let kind_color = entry.kind.color(pal);
    tags.push(MetaTag {
        label: entry.kind.pill_label().to_owned(),
        fg: kind_color,
        bg: pal.tonal_fill,
        border: Some(kind_color),
    });

    let lang = current_lang();
    let ru = lang == Language::Ru;
    match (entry.old.tier, entry.new.tier) {
        (Some(ot), Some(nt)) if ot != nt => {
            let c = if entry.subtitle == Some("Deity") {
                pal.hero_loss
            } else if nt < ot {
                pal.hero_win
            } else {
                pal.hero_loss
            };
            tags.push(MetaTag {
                label: if ru {
                    format!("Тир {ot} → {nt}")
                } else {
                    format!("Tier {ot} → {nt}")
                },
                fg: c,
                bg: pal.tonal_fill,
                border: Some(c),
            });
        }
        (_, Some(nt)) => {
            tags.push(MetaTag {
                label: if ru {
                    format!("Тир {nt}")
                } else {
                    format!("Tier {nt}")
                },
                fg: pal.text_primary,
                bg: pal.tonal_fill,
                border: None,
            });
        }
        _ => {}
    }

    if entry.old.tribe != entry.new.tribe {
        let old_t = race_label(entry.old.tribe.unwrap_or("Neutral"), lang);
        let new_t = race_label(entry.new.tribe.unwrap_or("Neutral"), lang);
        tags.push(MetaTag {
            label: format!("{old_t} → {new_t}"),
            fg: pal.hero_win,
            bg: pal.tonal_fill,
            border: Some(pal.hero_win),
        });
    } else if let Some(tribe) = entry.new.tribe {
        tags.push(MetaTag {
            label: race_label(tribe, lang),
            fg: pal.text_primary,
            bg: pal.tonal_fill,
            border: None,
        });
    } else if entry.old.atk.is_some() {
        tags.push(MetaTag {
            label: t("Neutral", "Нейтрал.").to_owned(),
            fg: pal.text_secondary,
            bg: pal.tonal_fill,
            border: None,
        });
    }

    if let (Some(oc), Some(nc)) = (entry.old.cost, entry.new.cost)
        && oc != nc
    {
        let c = if nc < oc { pal.hero_win } else { pal.hero_loss };
        tags.push(MetaTag {
            label: if ru {
                format!("Цена {oc} → {nc}")
            } else {
                format!("Cost {oc} → {nc}")
            },
            fg: c,
            bg: pal.tonal_fill,
            border: Some(c),
        });
    }

    if let (Some(oa), Some(oh), Some(na), Some(nh)) =
        (entry.old.atk, entry.old.hp, entry.new.atk, entry.new.hp)
        && (oa != na || oh != nh)
    {
        let c = if na >= oa && nh >= oh {
            pal.hero_win
        } else if na <= oa && nh <= oh {
            pal.hero_loss
        } else {
            pal.gold_accent
        };
        tags.push(MetaTag {
            label: format!("{oa}/{oh} → {na}/{nh}"),
            fg: c,
            bg: pal.tonal_fill,
            border: None,
        });
    }

    tags
}

fn paint_card_diff_row(
    ui: &mut egui::Ui,
    entry: &CardDiffEntry,
    density: PatchDensity,
    avail_w: f32,
    assets: &mut SharedAssets,
    pal: Palette,
) {
    if density == PatchDensity::Compact {
        paint_card_compact_row(ui, entry, avail_w, assets, pal);
        return;
    }

    let side_by_side = avail_w >= 580.0;
    let token_w: f32 = if side_by_side { 78.0 } else { 68.0 };
    let token_h = token_w * 1.2;
    let arrow_w = 26.0;
    let tokens_block_w = token_w * 2.0 + arrow_w;
    let text_rel_x = if side_by_side {
        tokens_block_w + 22.0
    } else {
        4.0
    };
    let text_w = (avail_w - text_rel_x - 8.0).clamp(180.0, 680.0);

    let non_text = explicit_non_text_summary(entry);
    let diff_galley = if non_text.is_some() {
        let job = LayoutJob::simple(
            entry.new.rules.to_owned(),
            sans(TYPE_BODY),
            pal.text_secondary,
            text_w,
        );
        ui.painter().layout_job(job)
    } else {
        ui.painter().layout_job(build_diff_layout_job(
            entry.old.rules,
            entry.new.rules,
            entry.text_kind,
            text_w,
            pal,
        ))
    };
    let summary_galley = non_text.as_ref().map(|s| {
        ui.painter().layout_job(LayoutJob::simple(
            s.clone(),
            sans_bold(TYPE_BODY),
            entry.kind.color(pal),
            text_w,
        ))
    });
    let block_h = 26.0
        + 24.0
        + summary_galley.as_ref().map_or(0.0, |g| g.size().y + 5.0)
        + diff_galley.size().y;
    let row_h = if side_by_side {
        (block_h + 24.0).max(token_h + 24.0)
    } else {
        token_h + block_h + 30.0
    };

    let (row_rect, _) = ui.allocate_exact_size(Vec2::new(avail_w, row_h), Sense::hover());
    if !ui.is_rect_visible(row_rect) {
        return;
    }

    ui.painter().line_segment(
        [
            Pos2::new(row_rect.left(), row_rect.bottom()),
            Pos2::new(row_rect.right(), row_rect.bottom()),
        ],
        Stroke::new(1.0, pal.row_hairline),
    );

    let token_top = if side_by_side {
        row_rect.center().y - token_h * 0.5
    } else {
        row_rect.top() + 10.0
    };
    let old_rect = Rect::from_min_size(
        Pos2::new(row_rect.left() + 2.0, token_top),
        Vec2::new(token_w, token_h),
    );
    let neutral_stat = Color32::from_rgb(248, 248, 248);
    if entry.old.atk.is_some() || entry.old.hp.is_some() {
        assets.paint_patch_minion_token(
            ui,
            old_rect,
            entry.card_id,
            entry.old.tier,
            entry.old.atk,
            entry.old.hp,
            Some((neutral_stat, neutral_stat)),
        );
    } else {
        assets.paint_patch_spell_token(
            ui,
            old_rect,
            entry.card_id,
            entry.old.tier,
            entry.old.cost,
            Color32::WHITE,
            pal,
        );
    }

    paint_change_arrow(
        ui.painter(),
        Pos2::new(old_rect.right() + arrow_w * 0.5, old_rect.center().y),
        pal.text_secondary,
    );

    let new_rect = Rect::from_min_size(
        Pos2::new(old_rect.right() + arrow_w, token_top),
        Vec2::new(token_w, token_h),
    );
    if entry.new.atk.is_some() || entry.new.hp.is_some() {
        let (atk_c, hp_c) = diff_stat_colors(entry, pal);
        let atk_c = if atk_c == Color32::WHITE {
            neutral_stat
        } else {
            atk_c
        };
        let hp_c = if hp_c == Color32::WHITE {
            neutral_stat
        } else {
            hp_c
        };
        assets.paint_patch_minion_token(
            ui,
            new_rect,
            entry.card_id,
            entry.new.tier,
            entry.new.atk,
            entry.new.hp,
            Some((atk_c, hp_c)),
        );
    } else {
        let cost_c = spell_diff_cost_color(entry, pal);
        assets.paint_patch_spell_token(
            ui,
            new_rect,
            entry.card_id,
            entry.new.tier,
            entry.new.cost,
            cost_c,
            pal,
        );
    }

    let old_hover = ui.interact(
        old_rect,
        ui.id()
            .with(("pn_old", entry.card_id, entry.name, entry.subtitle)),
        Sense::click(),
    );
    let new_hover = ui.interact(
        new_rect,
        ui.id()
            .with(("pn_new", entry.card_id, entry.name, entry.subtitle)),
        Sense::click(),
    );
    if !entry.card_id.is_empty() {
        attach_card_link_context_menu(&old_hover, entry.card_id, false, assets);
        attach_card_link_context_menu(&new_hover, entry.card_id, false, assets);
        if old_hover.hovered() {
            assets.show_tile_card_preview(ui.ctx(), old_rect, entry.card_id, None);
        } else if new_hover.hovered() {
            assets.show_tile_card_preview(ui.ctx(), new_rect, entry.card_id, None);
        }
    }

    let tags = build_meta_tags(entry, pal);
    let text_x = row_rect.left() + text_rel_x;
    let cur_y = if side_by_side {
        (row_rect.center().y - block_h * 0.5).max(row_rect.top() + 10.0)
    } else {
        old_rect.bottom() + 10.0
    };

    let disp_name = localized_card_title(entry.card_id, entry.name, assets);
    paint_title_and_tags(
        ui.painter(),
        entry,
        &disp_name,
        &tags,
        summary_galley,
        diff_galley,
        text_x,
        cur_y,
        row_rect.right() - 8.0,
        pal,
    );
}

fn paint_card_compact_row(
    ui: &mut egui::Ui,
    entry: &CardDiffEntry,
    avail_w: f32,
    assets: &mut SharedAssets,
    pal: Palette,
) {
    let text_x_rel = 58.0;
    let text_w = (avail_w - text_x_rel - 10.0).clamp(180.0, 720.0);
    let non_text = explicit_non_text_summary(entry);
    let diff_galley = if non_text.is_some() {
        ui.painter().layout_job(LayoutJob::simple(
            entry.new.rules.to_owned(),
            sans(TYPE_BODY),
            pal.text_secondary,
            text_w,
        ))
    } else {
        ui.painter().layout_job(build_diff_layout_job(
            entry.old.rules,
            entry.new.rules,
            entry.text_kind,
            text_w,
            pal,
        ))
    };
    let summary_galley = non_text.as_ref().map(|s| {
        ui.painter().layout_job(LayoutJob::simple(
            s.clone(),
            sans_bold(TYPE_BODY),
            entry.kind.color(pal),
            text_w,
        ))
    });
    let content_h = 24.0
        + 24.0
        + summary_galley.as_ref().map_or(0.0, |g| g.size().y + 4.0)
        + diff_galley.size().y;
    let row_h = (content_h + 22.0).max(76.0);

    let (row_rect, resp) = ui.allocate_exact_size(Vec2::new(avail_w, row_h), Sense::click());
    if !entry.card_id.is_empty() {
        attach_card_link_context_menu(&resp, entry.card_id, false, assets);
    }
    if !ui.is_rect_visible(row_rect) {
        return;
    }
    if resp.hovered() {
        ui.painter()
            .rect_filled(row_rect, CornerRadius::ZERO, pal.hover_bg);
    }
    ui.painter().line_segment(
        [
            Pos2::new(row_rect.left(), row_rect.bottom()),
            Pos2::new(row_rect.right(), row_rect.bottom()),
        ],
        Stroke::new(1.0, pal.row_hairline),
    );

    if !entry.card_id.is_empty() {
        assets.mark_card_visible(entry.card_id);
    }
    let icon_center = Pos2::new(row_rect.left() + 24.0, row_rect.center().y);
    assets.paint_circular_medallion(
        ui,
        icon_center,
        18.0,
        entry.card_id,
        entry.kind.color(pal),
        1.5,
        pal,
    );

    let tags = build_meta_tags(entry, pal);
    let disp_name = localized_card_title(entry.card_id, entry.name, assets);
    paint_title_and_tags(
        ui.painter(),
        entry,
        &disp_name,
        &tags,
        summary_galley,
        diff_galley,
        row_rect.left() + text_x_rel,
        row_rect.top() + 11.0,
        row_rect.right() - 10.0,
        pal,
    );
}

#[allow(clippy::too_many_arguments)]
fn paint_title_and_tags(
    painter: &egui::Painter,
    entry: &CardDiffEntry,
    display_name: &str,
    tags: &[MetaTag],
    summary_galley: Option<std::sync::Arc<egui::Galley>>,
    diff_galley: std::sync::Arc<egui::Galley>,
    text_x: f32,
    start_y: f32,
    max_right: f32,
    pal: Palette,
) {
    let mut cur_y = start_y;
    let title_galley = painter.layout_no_wrap(
        display_name.to_owned(),
        sans_bold(TYPE_CARD),
        pal.text_primary,
    );
    painter.galley(
        Pos2::new(text_x, cur_y),
        title_galley.clone(),
        pal.text_primary,
    );
    let mut pill_x = text_x + title_galley.size().x + 10.0;
    if let Some(sub) = entry.subtitle {
        pill_x = paint_inline_mono_tag(
            painter,
            Pos2::new(pill_x, cur_y + 1.0),
            sub,
            pal.text_secondary,
            pal.tonal_fill,
            None,
        ) + 6.0;
    }
    if let Some(note) = entry.note
        && pill_x + 120.0 < max_right
    {
        let _ = paint_inline_mono_tag(
            painter,
            Pos2::new(pill_x, cur_y + 1.0),
            note,
            pal.text_muted,
            pal.surface,
            None,
        );
    }
    cur_y += 24.0;

    let mut chip_x = text_x;
    for tag in tags {
        chip_x = paint_inline_mono_tag(
            painter,
            Pos2::new(chip_x, cur_y),
            &tag.label,
            tag.fg,
            tag.bg,
            tag.border,
        ) + 6.0;
    }
    cur_y += 24.0;

    if let Some(sg) = summary_galley {
        let sg_h = sg.size().y;
        painter.galley(Pos2::new(text_x, cur_y), sg, pal.text_primary);
        cur_y += sg_h + 4.0;
    }
    painter.galley(Pos2::new(text_x, cur_y), diff_galley, pal.text_primary);
}

fn paint_dark_gift_row(
    ui: &mut egui::Ui,
    entry: &CardDiffEntry,
    avail_w: f32,
    assets: &mut SharedAssets,
    pal: Palette,
) {
    let (row_rect, row_resp) = ui.allocate_exact_size(Vec2::new(avail_w, 60.0), Sense::click());
    attach_card_link_context_menu(&row_resp, entry.card_id, false, assets);
    if !ui.is_rect_visible(row_rect) {
        return;
    }
    ui.painter().line_segment(
        [
            Pos2::new(row_rect.left(), row_rect.bottom()),
            Pos2::new(row_rect.right(), row_rect.bottom()),
        ],
        Stroke::new(1.0, pal.row_hairline),
    );
    assets.mark_card_visible(entry.card_id);
    let icon_center = Pos2::new(row_rect.left() + 24.0, row_rect.center().y);
    assets.paint_circular_medallion(
        ui,
        icon_center,
        16.0,
        entry.card_id,
        entry.kind.color(pal),
        1.5,
        pal,
    );
    let tx = row_rect.left() + 54.0;
    let disp_name = localized_card_title(entry.card_id, entry.name, assets);
    let title_g = ui
        .painter()
        .layout_no_wrap(disp_name, sans_bold(TYPE_CARD), pal.text_primary);
    ui.painter().galley(
        Pos2::new(tx, row_rect.top() + 10.0),
        title_g.clone(),
        pal.text_primary,
    );
    paint_inline_mono_tag(
        ui.painter(),
        Pos2::new(tx + title_g.size().x + 10.0, row_rect.top() + 10.0),
        entry.kind.pill_label(),
        entry.kind.color(pal),
        pal.tonal_fill,
        Some(entry.kind.color(pal)),
    );
    let job = build_diff_layout_job(
        entry.old.rules,
        entry.new.rules,
        entry.text_kind,
        (row_rect.right() - tx - 12.0).clamp(160.0, 620.0),
        pal,
    );
    let galley = ui.painter().layout_job(job);
    ui.painter().galley(
        Pos2::new(tx, row_rect.top() + 34.0),
        galley,
        pal.text_primary,
    );
}

fn paint_trinket_rework_row(
    ui: &mut egui::Ui,
    entry: &TrinketReworkEntry,
    avail_w: f32,
    assets: &mut SharedAssets,
    pal: Palette,
) {
    let (row_rect, _) = ui.allocate_exact_size(Vec2::new(avail_w, 108.0), Sense::hover());
    if !ui.is_rect_visible(row_rect) {
        return;
    }
    ui.painter().line_segment(
        [
            Pos2::new(row_rect.left(), row_rect.bottom()),
            Pos2::new(row_rect.right(), row_rect.bottom()),
        ],
        Stroke::new(1.0, pal.row_hairline),
    );

    let tint = Color32::WHITE;
    let med_sz = 64.0;
    let old_rect = Rect::from_min_size(
        Pos2::new(row_rect.left() + 8.0, row_rect.center().y - med_sz * 0.5),
        Vec2::splat(med_sz),
    );
    assets.paint_trinket_token_with_cost(
        ui,
        old_rect,
        entry.card_id,
        tint,
        None,
        Some(Some(entry.old_cost)),
        Color32::WHITE,
        pal,
    );
    paint_change_arrow(
        ui.painter(),
        Pos2::new(old_rect.right() + 16.0, row_rect.center().y),
        pal.text_secondary,
    );
    let new_rect = Rect::from_min_size(
        Pos2::new(old_rect.right() + 32.0, row_rect.center().y - med_sz * 0.5),
        Vec2::splat(med_sz),
    );
    let coin_color = if entry.new_cost < entry.old_cost {
        pal.hero_win
    } else if entry.new_cost > entry.old_cost {
        pal.hero_loss
    } else {
        Color32::WHITE
    };
    assets.paint_trinket_token_with_cost(
        ui,
        new_rect,
        entry.card_id,
        tint,
        None,
        Some(Some(entry.new_cost)),
        coin_color,
        pal,
    );

    let old_ctx = ui.interact(
        old_rect,
        ui.id().with(("pn_trink_old", entry.card_id)),
        Sense::click(),
    );
    let new_ctx = ui.interact(
        new_rect,
        ui.id().with(("pn_trink_new", entry.card_id)),
        Sense::click(),
    );
    attach_card_link_context_menu(&old_ctx, entry.card_id, false, assets);
    attach_card_link_context_menu(&new_ctx, entry.card_id, false, assets);

    let disp_title = localized_card_title(entry.card_id, entry.name, assets);
    let tx = new_rect.right() + 20.0;
    let title_g = ui
        .painter()
        .layout_no_wrap(disp_title, sans_bold(TYPE_CARD), pal.text_primary);
    ui.painter().galley(
        Pos2::new(tx, row_rect.top() + 14.0),
        title_g.clone(),
        pal.text_primary,
    );
    let mut px = tx + title_g.size().x + 10.0;
    let kc = entry.kind.color(pal);
    px = paint_inline_mono_tag(
        ui.painter(),
        Pos2::new(px, row_rect.top() + 14.0),
        entry.kind.pill_label(),
        kc,
        pal.tonal_fill,
        Some(kc),
    ) + 6.0;
    if entry.old_cost != entry.new_cost {
        let fg = if entry.new_cost < entry.old_cost {
            pal.hero_win
        } else {
            pal.hero_loss
        };
        let _ = paint_inline_mono_tag(
            ui.painter(),
            Pos2::new(px, row_rect.top() + 14.0),
            &if current_lang() == Language::Ru {
                format!("Цена {} → {}", entry.old_cost, entry.new_cost)
            } else {
                format!("Cost {} → {}", entry.old_cost, entry.new_cost)
            },
            fg,
            pal.tonal_fill,
            Some(fg),
        );
    }
    let wrap_w = (row_rect.right() - tx - 10.0).clamp(160.0, 660.0);
    let job = build_diff_layout_job(
        entry.old_rules,
        entry.new_rules,
        entry.text_kind,
        wrap_w,
        pal,
    );
    let galley = ui.painter().layout_job(job);
    ui.painter().galley(
        Pos2::new(tx, row_rect.top() + 42.0),
        galley,
        pal.text_primary,
    );
}

#[allow(clippy::too_many_arguments)]
fn paint_trinket_cost_group(
    ui: &mut egui::Ui,
    heading: &str,
    items: &[&TrinketCostEntry],
    is_increase: bool,
    is_greater: bool,
    avail_w: f32,
    assets: &mut SharedAssets,
    pal: Palette,
) {
    let accent = if is_increase {
        pal.hero_loss
    } else {
        pal.hero_win
    };
    ui.label(
        egui::RichText::new(heading)
            .font(mono(TYPE_EYEBROW))
            .color(accent),
    );
    ui.add_space(6.0);

    let cols: usize = if avail_w >= 1440.0 {
        4
    } else if avail_w >= 980.0 {
        3
    } else if avail_w >= 620.0 {
        2
    } else {
        1
    };
    let gap = 10.0;
    let tile_w = ((avail_w - gap * (cols.saturating_sub(1) as f32)) / (cols as f32)).max(220.0);
    let tile_h = 54.0;
    let tint = if is_greater {
        Color32::WHITE
    } else {
        Color32::from_rgb(220, 226, 238)
    };

    for row in items.chunks(cols) {
        let (row_rect, _) =
            ui.allocate_exact_size(Vec2::new(avail_w, tile_h + 6.0), Sense::hover());
        if ui.is_rect_visible(row_rect) {
            for (c_idx, item) in row.iter().enumerate() {
                let x = row_rect.left() + (c_idx as f32) * (tile_w + gap);
                let tile_rect =
                    Rect::from_min_size(Pos2::new(x, row_rect.top()), Vec2::new(tile_w, tile_h));
                let tile_ctx = ui.interact(
                    tile_rect,
                    ui.id().with(("pn_cost_tile", is_greater, item.card_id)),
                    Sense::click(),
                );
                attach_card_link_context_menu(&tile_ctx, item.card_id, false, assets);
                ui.painter()
                    .rect_filled(tile_rect, CornerRadius::ZERO, pal.surface);
                ui.painter().rect_filled(
                    Rect::from_min_size(tile_rect.min, Vec2::new(2.0, tile_rect.height())),
                    CornerRadius::ZERO,
                    accent,
                );
                let med = 38.0;
                let old_rect = Rect::from_min_size(
                    Pos2::new(tile_rect.left() + 10.0, tile_rect.center().y - med * 0.5),
                    Vec2::splat(med),
                );
                assets.paint_trinket_token_with_cost(
                    ui,
                    old_rect,
                    item.card_id,
                    tint,
                    None,
                    Some(Some(item.old_cost)),
                    Color32::WHITE,
                    pal,
                );
                ui.painter().text(
                    Pos2::new(old_rect.right() + 7.0, tile_rect.center().y),
                    Align2::CENTER_CENTER,
                    "→",
                    mono(TYPE_EYEBROW),
                    pal.text_muted,
                );
                let new_rect = Rect::from_min_size(
                    Pos2::new(old_rect.right() + 14.0, tile_rect.center().y - med * 0.5),
                    Vec2::splat(med),
                );
                assets.paint_trinket_token_with_cost(
                    ui,
                    new_rect,
                    item.card_id,
                    tint,
                    None,
                    Some(Some(item.new_cost)),
                    accent,
                    pal,
                );
                let name_x = new_rect.right() + 10.0;
                let disp_name = localized_card_title(item.card_id, item.name, assets);
                ui.painter().text(
                    Pos2::new(name_x, tile_rect.center().y - 8.0),
                    Align2::LEFT_CENTER,
                    disp_name,
                    sans_bold(TYPE_BODY),
                    pal.text_primary,
                );
                ui.painter().text(
                    Pos2::new(name_x, tile_rect.center().y + 9.0),
                    Align2::LEFT_CENTER,
                    if current_lang() == Language::Ru {
                        format!("Цена {} → {}", item.old_cost, item.new_cost)
                    } else {
                        format!("Cost {} → {}", item.old_cost, item.new_cost)
                    },
                    mono(TYPE_EYEBROW),
                    accent,
                );
            }
        }
    }
}

fn paint_general_changes(ui: &mut egui::Ui, bullets: &[&str], avail_w: f32, pal: Palette) {
    ui.add_space(6.0);
    let resp = egui::Frame::NONE
        .fill(pal.surface)
        .inner_margin(Margin::symmetric(16, 12))
        .show(ui, |ui| {
            let prose_w = (avail_w - 36.0).clamp(200.0, MAX_PROSE_WIDTH + 80.0);
            ui.set_min_width((avail_w - 32.0).max(200.0));
            ui.allocate_ui_with_layout(
                Vec2::new(prose_w, 0.0),
                egui::Layout::top_down(egui::Align::LEFT),
                |ui| {
                    ui.set_width(prose_w);
                    for line in bullets {
                        ui.horizontal_top(|ui| {
                            ui.label(
                                egui::RichText::new("•")
                                    .font(sans_bold(TYPE_BODY))
                                    .color(pal.accent_coral),
                            );
                            ui.label(
                                egui::RichText::new(*line)
                                    .font(sans(TYPE_BODY))
                                    .color(pal.text_primary),
                            );
                        });
                    }
                },
            );
        });
    let r = resp.response.rect;
    ui.painter().rect_filled(
        Rect::from_min_size(r.min, Vec2::new(2.0, r.height())),
        CornerRadius::ZERO,
        pal.accent_coral,
    );
}

fn paint_change_arrow(painter: &egui::Painter, center: Pos2, color: Color32) {
    let left = Pos2::new(center.x - 8.0, center.y);
    let right = Pos2::new(center.x + 8.0, center.y);
    painter.line_segment([left, right], Stroke::new(1.6, color));
    painter.line_segment(
        [right, Pos2::new(right.x - 4.5, right.y - 4.0)],
        Stroke::new(1.6, color),
    );
    painter.line_segment(
        [right, Pos2::new(right.x - 4.5, right.y + 4.0)],
        Stroke::new(1.6, color),
    );
}

fn paint_inline_mono_tag(
    painter: &egui::Painter,
    min: Pos2,
    label: &str,
    fg: Color32,
    bg: Color32,
    border: Option<Color32>,
) -> f32 {
    let galley = painter.layout_no_wrap(label.to_owned(), mono(TYPE_EYEBROW), fg);
    let rect = Rect::from_min_size(min, Vec2::new(galley.size().x + 12.0, 18.0));
    painter.rect_filled(rect, CornerRadius::ZERO, bg);
    if let Some(b) = border {
        painter.rect_stroke(
            rect,
            CornerRadius::ZERO,
            Stroke::new(1.0, b),
            StrokeKind::Inside,
        );
    }
    painter.galley(
        Pos2::new(rect.left() + 6.0, rect.center().y - galley.size().y * 0.5),
        galley,
        fg,
    );
    rect.right()
}

#[cfg(test)]
mod tests {
    use super::super::assets::SharedAssets;
    use super::super::theme::{ThemeMode, apply_theme};
    use super::*;
    use eframe::egui::{self, epaint::Shape};

    fn collect_texts(shape: &Shape, out: &mut Vec<String>) {
        match shape {
            Shape::Text(t) => out.push(t.galley.text().to_owned()),
            Shape::Vec(v) => {
                for s in v {
                    collect_texts(s, out);
                }
            }
            _ => {}
        }
    }

    fn collect_text_positions(shape: &Shape, out: &mut Vec<(String, f32)>) {
        match shape {
            Shape::Text(t) => out.push((t.galley.text().to_owned(), t.pos.x)),
            Shape::Vec(v) => {
                for s in v {
                    collect_text_positions(s, out);
                }
            }
            _ => {}
        }
    }

    #[test]
    fn diff_words_highlights_nightmare_corroder_text_cleanly() {
        let segs = diff_words(
            "Deathrattle: Get a Sludge Corrosion.",
            "At the end of your turn, get a Sludge Corrosion.",
        );
        assert_eq!(
            segs,
            vec![
                DiffSegment::Removed("Deathrattle:".to_owned()),
                DiffSegment::Added("At the end of your turn,".to_owned()),
                DiffSegment::Same("get a Sludge Corrosion.".to_owned()),
            ]
        );
    }

    #[test]
    fn sha_of_fear_is_classified_as_nerf() {
        let doc = patch_36_6_3();
        let sha = doc
            .minion_changes
            .iter()
            .find(|e| e.name == "Sha of Fear")
            .expect("Sha of Fear entry present");
        assert_eq!(sha.kind, ChangeKind::Nerf);
        assert_eq!(sha.text_kind, ChangeKind::Nerf);
    }

    #[test]
    fn removed_minions_box_never_stretches_taller_than_returning_minions() {
        let ctx = egui::Context::default();
        apply_theme(&ctx, ThemeMode::Dark);
        let doc = patch_36_6_3();
        let mut assets = SharedAssets::new(
            ctx.clone(),
            std::sync::Arc::new(Vec::new()),
            std::sync::Arc::new(std::collections::HashMap::new()),
        );
        let ret: Vec<&PoolCardRef> = doc.returning_minions.iter().collect();
        let rem: Vec<&PoolCardRef> = doc.removed_minions.iter().collect();
        let mut heights = (0.0_f32, 0.0_f32);
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1920.0, 1080.0))),
            ..Default::default()
        };
        let _ = ctx.run(raw, |ctx| {
            let pal = Palette::of(ctx);
            egui::CentralPanel::default().show(ctx, |ui| {
                heights = paint_pool_changes(ui, &ret, &rem, 1240.0, &mut assets, pal);
            });
        });
        assert!(
            heights.0 > 0.0 && heights.1 > 0.0 && heights.1 < heights.0,
            "REMOVED (2 items) height {} must be smaller than RETURNING (3 items) height {}",
            heights.1,
            heights.0
        );
    }

    #[test]
    fn patch_36_6_3_renders_headless_without_panic() {
        let ctx = egui::Context::default();
        let mut assets = SharedAssets::new(
            ctx.clone(),
            std::sync::Arc::new(Vec::new()),
            std::sync::Arc::new(std::collections::HashMap::new()),
        );
        let mut state = PatchNotesState::new_36_6_3();

        for mode in [ThemeMode::Dark, ThemeMode::Light] {
            apply_theme(&ctx, mode);
            let pal = Palette::of(&ctx);
            for density in [PatchDensity::Tokens, PatchDensity::Compact] {
                state.density = density;
                for filter in PatchSectionFilter::ALL {
                    state.filter = filter;
                    state.reset_scroll = true;
                    let raw = egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(
                            Pos2::ZERO,
                            Vec2::new(1920.0, 1080.0),
                        )),
                        ..Default::default()
                    };
                    let output = ctx.run(raw, |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            show_patch_notes(ui, &mut state, &mut assets, pal);
                        });
                    });
                    let mut texts = Vec::new();
                    for cs in &output.shapes {
                        collect_texts(&cs.shape, &mut texts);
                    }
                    assert!(
                        !texts.iter().any(|t| t.contains("<-") || t.contains("->")),
                        "found raw ASCII arrow in patch notes UI: {texts:?}"
                    );
                }
            }
        }

        // Verify Tentacle of C'Thun explicit non-text callout and Dark Paradox labels.
        apply_theme(&ctx, ThemeMode::Dark);
        let pal = Palette::of(&ctx);
        state = PatchNotesState::new_36_6_3();
        state.filter = PatchSectionFilter::Minions;
        state.search = "Tentacle".to_owned();
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 900.0))),
            ..Default::default()
        };
        let out = ctx.run(raw, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                show_patch_notes(ui, &mut state, &mut assets, pal);
            });
        });
        let mut texts = Vec::new();
        for cs in &out.shapes {
            collect_texts(&cs.shape, &mut texts);
        }
        assert!(
            texts
                .iter()
                .any(|t| t.contains("Added Minion Type: Aberration")),
            "expected explicit Aberration callout for Tentacle of C'Thun: {texts:?}"
        );
        assert!(
            texts.iter().any(|t| t.contains("Neutral → Aberration")),
            "expected Neutral -> Aberration tag for Tentacle of C'Thun: {texts:?}"
        );
    }

    #[test]
    fn historical_lookup_returns_pre_36_6_3_deltas_and_none_for_current() {
        let corroder = historical_card_for_build("BG36_115", PRE_36_6_3_PREVIEW_BUILD)
            .expect("Nightmare Corroder should have pre-36.6.3 snapshot");
        assert_eq!(corroder.atk, Some(7));
        assert_eq!(corroder.hp, Some(4));
        assert!(corroder.rules.contains("Deathrattle"));
        assert!(!corroder.removed_in_patch);

        let drummer = historical_card_for_build("BG34_683", PRE_36_6_3_PREVIEW_BUILD)
            .expect("Briarback Drummer should be flagged removed");
        assert!(drummer.removed_in_patch);

        let sludge = historical_card_for_build("BG36_MagicItem_430", PRE_36_6_3_PREVIEW_BUILD)
            .expect("Sludge Portrait should have historical cost & text");
        assert_eq!(sludge.cost, Some(3));
        assert_eq!(
            historical_trinket_cost_for_build("BG36_MagicItem_430", PRE_36_6_3_PREVIEW_BUILD),
            Some(3)
        );
        assert_eq!(
            historical_trinket_cost_for_build("BG36_MagicItem_220", PRE_36_6_3_PREVIEW_BUILD),
            Some(1)
        );

        let trailblazer = historical_card_for_build("BG31_327", PRE_36_6_3_PREVIEW_BUILD)
            .expect("Thorned Trailblazer should be Tier 4 pre-patch");
        assert_eq!(trailblazer.tier, Some(4));

        let summoner = historical_card_for_build("BG25_009", PRE_36_6_3_PREVIEW_BUILD)
            .expect("Eternal Summoner should be Tier 6 pre-patch");
        assert_eq!(summoner.tier, Some(6));

        assert!(historical_card_for_build("BG36_115", POST_36_6_3_PREVIEW_BUILD).is_none());
        assert!(historical_card_for_build("BGS_004", PRE_36_6_3_PREVIEW_BUILD).is_none());
        assert_eq!(
            historical_patch_label_for_build(PRE_36_6_3_PREVIEW_BUILD),
            Some("v36.6.2")
        );
        assert_eq!(
            historical_patch_label_for_build(POST_36_6_3_PREVIEW_BUILD),
            Some("v36.6.3")
        );
        assert_eq!(historical_patch_label_for_build(PATCH_37_2_BUILD), None);
        assert_eq!(patch_label_for_build(PATCH_37_2_BUILD), Some("v37.2"));
    }

    #[test]
    fn preview_matches_around_36_6_3_have_valid_boards_and_builds() {
        let post = preview_post_36_6_3_match();
        let pre = preview_pre_36_6_3_match();
        assert_eq!(post.summary.final_board.len(), 7);
        assert_eq!(pre.summary.final_board.len(), 7);
        assert_eq!(post.summary.friendly_mods.len(), 2);
        assert_eq!(pre.summary.friendly_mods.len(), 2);
        assert_eq!(post.detail.rounds.len(), 1);
        assert_eq!(pre.detail.rounds.len(), 1);
        assert_eq!(post.summary.hs_build, POST_36_6_3_PREVIEW_BUILD);
        assert_eq!(pre.summary.hs_build, PRE_36_6_3_PREVIEW_BUILD);
        assert!(find_preview_match(PREVIEW_POST_36_6_3_KEY).is_some());
        assert!(find_preview_match(PREVIEW_PRE_36_6_3_KEY).is_some());
    }

    #[test]
    fn patch_36_6_3_header_is_left_anchored_at_page_pad_x() {
        let ctx = egui::Context::default();
        apply_theme(&ctx, ThemeMode::Dark);
        let pal = Palette::of(&ctx);
        let mut assets = SharedAssets::new(
            ctx.clone(),
            std::sync::Arc::new(Vec::new()),
            std::sync::Arc::new(std::collections::HashMap::new()),
        );
        let mut state = PatchNotesState::new_36_6_3();

        for (w, h) in [(1920.0_f32, 1080.0_f32), (1024.0_f32, 768.0_f32)] {
            state.reset_scroll = true;
            let mut last_output = None;
            for _ in 0..2 {
                let raw = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(w, h))),
                    ..Default::default()
                };
                last_output = Some(ctx.run(raw, |ctx| {
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE.inner_margin(Margin::ZERO))
                        .show(ctx, |ui| {
                            show_patch_notes(ui, &mut state, &mut assets, pal);
                        });
                }));
            }
            let output = last_output.expect("frame output");
            let mut positioned = Vec::new();
            for cs in &output.shapes {
                collect_text_positions(&cs.shape, &mut positioned);
            }
            let back_x = positioned
                .iter()
                .find(|(txt, _)| txt.contains("← Matches") || txt.contains("← Матчи"))
                .map(|(_, x)| *x)
                .expect("← Matches breadcrumb text should be rendered");
            assert!(
                back_x >= f32::from(PAGE_PAD_X) && back_x <= 48.0,
                "{w}x{h}: ← Matches must be left-anchored near PAGE_PAD_X={}, got x={back_x}",
                PAGE_PAD_X
            );
        }
    }
}
