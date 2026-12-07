use super::{
    RoundOddsRow, RoundOrderAuditRow, Store, extract_final_board_and_mods,
    strip_combat_logged_entities, strip_snapshot_logged_entities,
};
use anyhow::{Context, Result, bail, ensure};
use bg_state_engine::{Combat, CombatSide, MatchDecision, MatchModifier, Minion, Phase, Snapshot};
use flate2::{Compression, read::DeflateDecoder, write::DeflateEncoder};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

pub const SCHEMA_VERSION: u32 = 7;
pub const CODEC_RAW_JSON: i32 = 0;
pub const CODEC_DEFLATE_JSON: i32 = 1;

const KW_TAUNT: u16 = 1 << 0;
const KW_DIVINE_SHIELD: u16 = 1 << 1;
const KW_POISONOUS: u16 = 1 << 2;
const KW_VENOMOUS: u16 = 1 << 3;
const KW_REBORN: u16 = 1 << 4;
const KW_WINDFURY: u16 = 1 << 5;
const KW_STEALTH: u16 = 1 << 6;
const KW_CLEAVE: u16 = 1 << 7;
const KW_DEATHRATTLE: u16 = 1 << 8;
const KW_AVENGE: u16 = 1 << 9;
const KW_BACON_RALLY: u16 = 1 << 10;

fn is_zero_u16(v: &u16) -> bool {
    *v == 0
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DisplayMinion {
    #[serde(rename = "c")]
    pub card_id: String,
    #[serde(rename = "a")]
    pub attack: i32,
    #[serde(rename = "h")]
    pub health: i32,
    #[serde(rename = "g", default, skip_serializing_if = "std::ops::Not::not")]
    pub golden: bool,
    #[serde(rename = "t", default)]
    pub tier: u8,
    #[serde(rename = "k", default, skip_serializing_if = "is_zero_u16")]
    pub keywords: u16,
}

impl DisplayMinion {
    pub fn from_minion(m: &Minion) -> Self {
        let mut mask = 0_u16;
        for kw in &m.keywords {
            mask |= match kw.as_str() {
                "TAUNT" => KW_TAUNT,
                "DIVINE_SHIELD" => KW_DIVINE_SHIELD,
                "POISONOUS" => KW_POISONOUS,
                "VENOMOUS" => KW_VENOMOUS,
                "REBORN" => KW_REBORN,
                "WINDFURY" => KW_WINDFURY,
                "STEALTH" => KW_STEALTH,
                "CLEAVE" => KW_CLEAVE,
                "DEATHRATTLE" => KW_DEATHRATTLE,
                "AVENGE" => KW_AVENGE,
                "BACON_RALLY" => KW_BACON_RALLY,
                _ => 0,
            };
        }
        Self {
            card_id: m.card_id.clone().unwrap_or_default(),
            attack: m.attack.unwrap_or(0),
            health: m.health.unwrap_or(0),
            golden: m.golden == Some(true),
            tier: m.tavern_tier.unwrap_or(1),
            keywords: mask,
        }
    }

    pub fn to_minion(&self, position: u8) -> Minion {
        let mut keywords = Vec::new();
        for (bit, label) in [
            (KW_TAUNT, "TAUNT"),
            (KW_DIVINE_SHIELD, "DIVINE_SHIELD"),
            (KW_POISONOUS, "POISONOUS"),
            (KW_VENOMOUS, "VENOMOUS"),
            (KW_REBORN, "REBORN"),
            (KW_WINDFURY, "WINDFURY"),
            (KW_STEALTH, "STEALTH"),
            (KW_CLEAVE, "CLEAVE"),
            (KW_DEATHRATTLE, "DEATHRATTLE"),
            (KW_AVENGE, "AVENGE"),
            (KW_BACON_RALLY, "BACON_RALLY"),
        ] {
            if (self.keywords & bit) != 0 {
                keywords.push(label.to_owned());
            }
        }
        Minion {
            entity_id: u32::from(position),
            card_id: (!self.card_id.is_empty()).then(|| self.card_id.clone()),
            position,
            attack: Some(self.attack),
            health: Some(self.health),
            keywords,
            golden: Some(self.golden),
            tavern_tier: Some(self.tier.max(1)),
            enchantments: Vec::new(),
        }
    }
}

pub fn display_board_to_minions(board: &[DisplayMinion]) -> Vec<Minion> {
    board
        .iter()
        .enumerate()
        .map(|(i, m)| m.to_minion((i + 1) as u8))
        .collect()
}

pub fn minions_to_display_board(board: &[Minion]) -> Vec<DisplayMinion> {
    board.iter().map(DisplayMinion::from_minion).collect()
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MatchSummaryRow {
    pub id: i64,
    pub imported_at: i64,
    pub session: String,
    pub match_number: u32,
    pub mode: String,
    pub rounds: u32,
    pub hero_card: Option<String>,
    pub observed_placement: Option<u8>,
    pub hs_build: u32,
    pub season_tag: String,
    pub active_mechanic: String,
    pub duration_secs: Option<u32>,
    pub tribe: Option<String>,
    pub final_board: Vec<DisplayMinion>,
    pub friendly_mods: Vec<String>,
    #[serde(default)]
    pub timewarp_tiers: Vec<(String, bg_state_engine::TimewarpTier)>,
    pub active_tribes: Vec<String>,
    pub rounds_simulated: u32,
    pub luck: Option<f32>,
    pub order_ev: Option<f32>,
    pub order_lul_receipt: Option<String>,
    pub v7: i8,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MatchRoundRow {
    pub round: u32,
    pub opponent_hero: Option<String>,
    pub opponent_seat: Option<u8>,
    pub opponent_ghost: bool,
    pub friendly_tier: u8,
    pub opponent_tier: u8,
    pub friendly_hp: u16,
    pub opponent_hp: u16,
    pub actual_damage: Option<i16>,
    #[serde(default)]
    pub friendly_hero_power: Option<String>,
    #[serde(default)]
    pub opponent_hero_power: Option<String>,
    pub friendly_board: Vec<DisplayMinion>,
    pub opponent_board: Vec<DisplayMinion>,
    pub has_combat: bool,
    pub odds: Option<RoundOddsRow>,
    pub order_audit: Option<RoundOrderAuditRow>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MatchDetail {
    pub summary: MatchSummaryRow,
    pub rounds: Vec<MatchRoundRow>,
    pub decisions: Vec<MatchDecision>,
    pub modifiers: Vec<MatchModifier>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MigrationBatchReport {
    pub migrated_ids: Vec<i64>,
    pub failed_ids: Vec<i64>,
    pub remaining: u64,
}

pub const V7_TABLES_SQL: &str = "
CREATE TABLE IF NOT EXISTS match_rounds (
    match_id INTEGER NOT NULL REFERENCES matches(id) ON DELETE CASCADE,
    round INTEGER NOT NULL,
    opponent_hero TEXT,
    opponent_seat INTEGER,
    ghost INTEGER NOT NULL DEFAULT 0,
    friendly_tier INTEGER NOT NULL DEFAULT 1,
    opponent_tier INTEGER NOT NULL DEFAULT 1,
    friendly_hp INTEGER NOT NULL DEFAULT 0,
    opponent_hp INTEGER NOT NULL DEFAULT 0,
    actual_damage INTEGER,
    friendly_hero_power TEXT,
    opponent_hero_power TEXT,
    friendly_board_json TEXT NOT NULL,
    opponent_board_json TEXT NOT NULL,
    PRIMARY KEY (match_id, round)
);

CREATE TABLE IF NOT EXISTS match_combats (
    match_id INTEGER NOT NULL REFERENCES matches(id) ON DELETE CASCADE,
    round INTEGER NOT NULL,
    codec INTEGER NOT NULL,
    payload BLOB NOT NULL,
    PRIMARY KEY (match_id, round)
);

CREATE TABLE IF NOT EXISTS match_docs (
    match_id INTEGER PRIMARY KEY REFERENCES matches(id) ON DELETE CASCADE,
    codec INTEGER NOT NULL,
    payload BLOB NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_matches_v7_pending ON matches(id) WHERE v7 = 0;
CREATE INDEX IF NOT EXISTS idx_matches_imported ON matches(imported_at DESC, id DESC);
";

const SUMMARY_SELECT_COLUMNS: &str = "
    id, imported_at, session, match_number, mode, rounds, hero_card, placement,
    hs_build, season_tag, active_mechanic,
    duration_secs, tribe, final_board_json, friendly_mods_json, active_tribes_json,
    rounds_simulated, luck, order_ev, order_lul_receipt, v7
";

pub(crate) fn ensure_matches_v7_columns(tx: &Transaction<'_>) -> Result<()> {
    let mut existing = HashSet::new();
    {
        let mut stmt = tx.prepare("PRAGMA table_info(matches)")?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(1))?;
        for col in rows {
            existing.insert(col?);
        }
    }
    let cols = [
        ("duration_secs", "INTEGER"),
        ("tribe", "TEXT"),
        ("final_board_json", "TEXT"),
        ("friendly_mods_json", "TEXT"),
        ("active_tribes_json", "TEXT"),
        ("rounds_simulated", "INTEGER NOT NULL DEFAULT 0"),
        ("luck", "REAL"),
        ("order_ev", "REAL"),
        ("order_lul_receipt", "TEXT"),
        ("v7", "INTEGER NOT NULL DEFAULT 0"),
        ("game_seed", "INTEGER"),
    ];
    for (name, ty) in cols {
        if !existing.contains(name) {
            tx.execute_batch(&format!("ALTER TABLE matches ADD COLUMN {name} {ty};"))?;
        }
    }
    Ok(())
}

pub(crate) fn ensure_round_hero_power_columns(tx: &Transaction<'_>) -> Result<()> {
    let mut existing = HashSet::new();
    {
        let mut stmt = tx.prepare("PRAGMA table_info(match_rounds)")?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(1))?;
        for col in rows {
            existing.insert(col?);
        }
    }
    for (name, ty) in [
        ("friendly_hero_power", "TEXT"),
        ("opponent_hero_power", "TEXT"),
    ] {
        if !existing.contains(name) {
            tx.execute_batch(&format!("ALTER TABLE match_rounds ADD COLUMN {name} {ty};"))?;
        }
    }
    Ok(())
}

pub(crate) fn ensure_game_seed_column(tx: &Transaction<'_>) -> Result<()> {
    let mut has_col = false;
    {
        let mut stmt = tx.prepare("PRAGMA table_info(matches)")?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(1))?;
        for col in rows {
            if col? == "game_seed" {
                has_col = true;
                break;
            }
        }
    }
    if !has_col {
        tx.execute_batch("ALTER TABLE matches ADD COLUMN game_seed INTEGER;")?;
    }
    tx.execute_batch(
        "CREATE INDEX IF NOT EXISTS idx_matches_game_seed ON matches(game_seed) WHERE game_seed IS NOT NULL;",
    )?;
    Ok(())
}

/// Removes historical false-positive Timewarp rows created before two Season 15 fixes:
/// 1. Ordinary Tavern shops/discovers misclassified as Timewarps due to `BACON_OVERRIDE_BG_COST`
///    (e.g. 2-gold `BG37_238` Cut-rate Crewman), where no offered card is a Timewarp card.
/// 2. Unchosen Timewarp spells in `SETASIDE` leaked into `match_modifiers` (`timewarp_passive`),
///    identified cleanly because they appear in that match's `offered` list but not `chosen`.
///
/// Idempotent and read-only (<1 ms) once clean.
pub(crate) fn repair_polluted_timewarp_rows(tx: &Transaction<'_>) -> Result<usize> {
    let mut bad_decision_ids: Vec<i64> = Vec::new();
    let mut dirty_matches: HashSet<i64> = HashSet::new();
    let mut offered_by_match: HashMap<i64, HashSet<String>> = HashMap::new();
    let mut chosen_by_match: HashMap<i64, HashSet<String>> = HashMap::new();

    {
        let mut stmt = tx.prepare(
            "SELECT id, match_id, offered_json, chosen_json
             FROM match_decisions
             WHERE kind IN ('timewarp_minor', 'timewarp_major')",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
            ))
        })?;
        for row in rows {
            let (dec_id, match_id, offered_json, chosen_json) = row?;
            let offered: Vec<bg_state_engine::DecisionOption> =
                serde_json::from_str(&offered_json).unwrap_or_default();
            let chosen: Vec<String> = serde_json::from_str(&chosen_json).unwrap_or_default();
            let has_real_timewarp = offered
                .iter()
                .any(|opt| bg_state_engine::is_timewarp_card_id(&opt.card_id));
            if !has_real_timewarp {
                bad_decision_ids.push(dec_id);
                dirty_matches.insert(match_id);
            } else {
                let off_set = offered_by_match.entry(match_id).or_default();
                for opt in offered {
                    off_set.insert(opt.card_id);
                }
                let ch_set = chosen_by_match.entry(match_id).or_default();
                for cid in chosen {
                    ch_set.insert(cid);
                }
            }
        }
    }

    let mut bad_modifier_ids: Vec<i64> = Vec::new();
    if !offered_by_match.is_empty() {
        let mut stmt = tx.prepare(
            "SELECT id, match_id, card_id
             FROM match_modifiers
             WHERE side = 'friendly' AND kind = 'timewarp_passive'",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, String>(2)?,
            ))
        })?;
        for row in rows {
            let (mod_id, match_id, card_id) = row?;
            let was_offered = offered_by_match
                .get(&match_id)
                .is_some_and(|set| set.contains(&card_id));
            let was_chosen = chosen_by_match
                .get(&match_id)
                .is_some_and(|set| set.contains(&card_id));
            if was_offered && !was_chosen {
                bad_modifier_ids.push(mod_id);
                dirty_matches.insert(match_id);
            }
        }
    }

    if dirty_matches.is_empty() {
        return Ok(0);
    }

    if !bad_decision_ids.is_empty() {
        let mut del = tx.prepare("DELETE FROM match_decisions WHERE id = ?1")?;
        for id in &bad_decision_ids {
            del.execute(params![id])?;
        }
    }
    if !bad_modifier_ids.is_empty() {
        let mut del = tx.prepare("DELETE FROM match_modifiers WHERE id = ?1")?;
        for id in &bad_modifier_ids {
            del.execute(params![id])?;
        }
    }

    let mut mod_stmt = tx.prepare(
        "SELECT card_id FROM match_modifiers
         WHERE match_id = ?1 AND side = 'friendly'
         ORDER BY id ASC",
    )?;
    let mut dec_stmt = tx.prepare(
        "SELECT chosen_json FROM match_decisions
         WHERE match_id = ?1 AND kind IN ('timewarp_minor', 'timewarp_major')
         ORDER BY turn ASC, id ASC",
    )?;
    let mut upd_stmt = tx.prepare("UPDATE matches SET friendly_mods_json = ?1 WHERE id = ?2")?;

    for &match_id in &dirty_matches {
        let mut seen = HashSet::new();
        let mut friendly_mods: Vec<String> = Vec::new();
        let mod_rows = mod_stmt.query_map(params![match_id], |r| r.get::<_, String>(0))?;
        for card_id in mod_rows {
            let card_id = card_id?;
            if !card_id.is_empty()
                && !is_placeholder_modifier_id(&card_id)
                && seen.insert(card_id.clone())
            {
                friendly_mods.push(card_id);
            }
        }
        let dec_rows = dec_stmt.query_map(params![match_id], |r| r.get::<_, String>(0))?;
        for chosen_json in dec_rows {
            let chosen_json = chosen_json?;
            if let Ok(chosen) = serde_json::from_str::<Vec<String>>(&chosen_json) {
                for card_id in chosen {
                    if !card_id.is_empty()
                        && !is_placeholder_modifier_id(&card_id)
                        && seen.insert(card_id.clone())
                    {
                        friendly_mods.push(card_id);
                    }
                }
            }
        }
        let json = serde_json::to_string(&friendly_mods)?;
        upd_stmt.execute(params![json, match_id])?;
    }

    Ok(dirty_matches.len())
}

pub(crate) fn combat_hero_powers(fight: &Combat) -> (Option<String>, Option<String>) {
    let snap = fight
        .start
        .as_deref()
        .and_then(|s| s.snapshot.as_ref())
        .or(fight.snapshot.as_ref());
    let f_hp = snap.and_then(|s| {
        s.friendly
            .hero_powers
            .first()
            .and_then(|e| e.card_id.clone())
    });
    let o_hp = snap.and_then(|s| {
        s.opposing
            .hero_powers
            .first()
            .and_then(|e| e.card_id.clone())
    });
    (f_hp, o_hp)
}

pub fn compress_json<T: Serialize>(value: &T) -> Result<(i32, Vec<u8>)> {
    let raw = serde_json::to_vec(value)?;
    let mut encoder = DeflateEncoder::new(Vec::with_capacity(raw.len() / 4), Compression::new(3));
    encoder.write_all(&raw)?;
    let compressed = encoder.finish()?;
    Ok((CODEC_DEFLATE_JSON, compressed))
}

pub fn decompress_json<T: DeserializeOwned>(codec: i32, bytes: &[u8]) -> Result<T> {
    match codec {
        CODEC_RAW_JSON => serde_json::from_slice(bytes).context("decode raw JSON blob"),
        CODEC_DEFLATE_JSON => {
            let mut decoder = DeflateDecoder::new(bytes);
            let mut raw = Vec::with_capacity(bytes.len().saturating_mul(5));
            decoder
                .read_to_end(&mut raw)
                .context("inflate deflated JSON blob")?;
            serde_json::from_slice(&raw).context("decode inflated JSON blob")
        }
        other => bail!("unsupported compression codec {other}"),
    }
}

pub(crate) fn estimate_duration_secs_from_snapshot(snapshot: &Snapshot) -> u32 {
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

pub(crate) fn is_placeholder_modifier_id(card_id: &str) -> bool {
    matches!(
        card_id,
        "BG30_Trinket_1st" | "BG30_Trinket_2nd" | "BG30_Trinket_1st_t" | "BG30_Trinket_2nd_t"
    )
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

pub(crate) fn recompute_match_rollups(tx: &Transaction<'_>, match_id: i64) -> Result<()> {
    let placement: Option<u8> = tx
        .query_row(
            "SELECT placement FROM matches WHERE id = ?1",
            params![match_id],
            |row| row.get(0),
        )
        .optional()?
        .flatten();

    let mut round_damages: Vec<(u32, u16, Option<i16>)> = Vec::new();
    {
        let mut stmt = tx.prepare(
            "SELECT round, friendly_hp, actual_damage
             FROM match_rounds WHERE match_id = ?1 ORDER BY round ASC",
        )?;
        let rows = stmt.query_map(params![match_id], |row| {
            Ok((
                row.get::<_, u32>(0)?,
                row.get::<_, u16>(1)?,
                row.get::<_, Option<i16>>(2)?,
            ))
        })?;
        for r in rows {
            round_damages.push(r?);
        }
    }

    let mut odds_map: HashMap<u32, (f32, f32)> = HashMap::new();
    {
        let mut stmt = tx
            .prepare("SELECT round, win_pct, loss_pct FROM match_round_odds WHERE match_id = ?1")?;
        let rows = stmt.query_map(params![match_id], |row| {
            Ok((
                row.get::<_, u32>(0)?,
                row.get::<_, f64>(1)? as f32,
                row.get::<_, f64>(2)? as f32,
            ))
        })?;
        for r in rows {
            let (rd, win_pct, loss_pct) = r?;
            odds_map.insert(rd, (win_pct, loss_pct));
        }
    }
    let rounds_simulated = odds_map.len() as u32;

    let mut luck_sum = 0.0_f32;
    let mut luck_count = 0_u32;
    for &(rd, _hp, dmg_opt) in &round_damages {
        if let (Some(dmg), Some(&(win_pct, loss_pct))) = (dmg_opt, odds_map.get(&rd)) {
            let actual = match dmg.cmp(&0) {
                std::cmp::Ordering::Greater => 1.0_f32,
                std::cmp::Ordering::Less => -1.0_f32,
                std::cmp::Ordering::Equal => 0.0_f32,
            };
            let expected = (win_pct - loss_pct) / 100.0_f32;
            luck_sum += actual - expected;
            luck_count += 1;
        }
    }
    let luck: Option<f64> = if luck_count >= 3 {
        Some(f64::from(luck_sum))
    } else {
        None
    };

    let mut audits: Vec<(u32, f32, f32, f32, f32, u32, u32)> = Vec::new();
    {
        let mut stmt = tx.prepare(
            "SELECT round, played_death_pct, best_death_pct,
                    played_avg_dmg_taken, best_avg_dmg_taken, played_rank, unique_perms
             FROM round_order_audits WHERE match_id = ?1 ORDER BY round ASC",
        )?;
        let rows = stmt.query_map(params![match_id], |row| {
            Ok((
                row.get::<_, u32>(0)?,
                row.get::<_, f64>(1)? as f32,
                row.get::<_, f64>(2)? as f32,
                row.get::<_, f64>(3)? as f32,
                row.get::<_, f64>(4)? as f32,
                row.get::<_, u32>(5)?,
                row.get::<_, u32>(6)?,
            ))
        })?;
        for r in rows {
            audits.push(r?);
        }
    }

    let order_ev: Option<f64> = if audits.is_empty() {
        None
    } else {
        let sum: f32 = audits
            .iter()
            .map(|a| (a.3 - a.4).max(0.0))
            .filter(|&d| d >= 1.0)
            .sum();
        Some(f64::from(sum))
    };

    let mut order_lul_receipt: Option<String> = None;
    if placement.is_some_and(|p| p > 1)
        && let Some(&(last_round, hp_before, Some(last_dmg))) = round_damages.last()
        && last_dmg < 0
    {
        let final_dmg_taken = last_dmg.unsigned_abs();
        let mut total_leaked_ev = 0.0_f32;
        let mut leaked_rounds = 0_usize;
        let mut worst_round = 0_u32;
        let mut worst_delta_ev = 0.0_f32;
        let mut worst_played_rank = 0_u32;
        let mut worst_unique_perms = 0_u32;
        for &(rd, _pd, _bd, played_dmg, best_dmg, rank, perms) in &audits {
            let delta_ev = (played_dmg - best_dmg).max(0.0);
            if delta_ev < 1.0 {
                continue;
            }
            total_leaked_ev += delta_ev;
            leaked_rounds += 1;
            if worst_round == 0 || delta_ev > worst_delta_ev {
                worst_round = rd;
                worst_delta_ev = delta_ev;
                worst_played_rank = rank;
                worst_unique_perms = perms;
            }
        }
        let cumulative_leak = total_leaked_ev > f32::from(final_dmg_taken)
            || (hp_before > 0
                && final_dmg_taken >= hp_before
                && total_leaked_ev >= f32::from(final_dmg_taken - hp_before + 1));
        let final_audit = audits.iter().find(|a| a.0 == last_round);
        let lethal_round_throw = final_audit.is_some_and(|a| a.1 - a.2 >= 20.0);
        if cumulative_leak || lethal_round_throw {
            if worst_round == 0
                && let Some(fa) = final_audit
            {
                worst_round = fa.0;
                worst_delta_ev = (fa.3 - fa.4).max(0.0);
                worst_played_rank = fa.5;
                worst_unique_perms = fa.6;
            }
            order_lul_receipt = Some(format!(
                "Leaked {total_leaked_ev:.1} avg dmg across {leaked_rounds} {} (died to -{final_dmg_taken}) · Worst: R{worst_round:02} (-{worst_delta_ev:.1} dmg, #{} / {})",
                if leaked_rounds == 1 {
                    "round"
                } else {
                    "rounds"
                },
                fmt_commas_u32(worst_played_rank),
                fmt_commas_u32(worst_unique_perms),
            ));
        }
    }

    tx.execute(
        "UPDATE matches
         SET rounds_simulated = ?1, luck = ?2, order_ev = ?3, order_lul_receipt = ?4
         WHERE id = ?5",
        params![
            rounds_simulated,
            luck,
            order_ev,
            order_lul_receipt,
            match_id
        ],
    )?;
    Ok(())
}

pub(crate) fn upsert_round_row_and_combat(
    tx: &Transaction<'_>,
    match_id: i64,
    fight: &Combat,
) -> Result<()> {
    let f_board_json = serde_json::to_string(&minions_to_display_board(&fight.friendly))?;
    let o_board_json = serde_json::to_string(&minions_to_display_board(&fight.opposing))?;
    let f_tier = fight.setup.friendly.tavern_tier.unwrap_or(1);
    let o_tier = fight.setup.opposing.tavern_tier.unwrap_or(1);
    let f_hp = fight.setup.friendly.effective_health.unwrap_or(0);
    let o_hp = fight.setup.opposing.effective_health.unwrap_or(0);
    let ghost = i32::from(fight.observed_ghost == Some(true));
    let (friendly_hero_power, opponent_hero_power) = combat_hero_powers(fight);
    tx.execute(
        "INSERT INTO match_rounds (
             match_id, round, opponent_hero, opponent_seat, ghost,
             friendly_tier, opponent_tier, friendly_hp, opponent_hp,
             actual_damage, friendly_hero_power, opponent_hero_power,
             friendly_board_json, opponent_board_json
         )
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)
         ON CONFLICT(match_id, round) DO UPDATE SET
             opponent_hero = excluded.opponent_hero,
             opponent_seat = excluded.opponent_seat,
             ghost = excluded.ghost,
             friendly_tier = excluded.friendly_tier,
             opponent_tier = excluded.opponent_tier,
             friendly_hp = excluded.friendly_hp,
             opponent_hp = excluded.opponent_hp,
             actual_damage = excluded.actual_damage,
             friendly_hero_power = COALESCE(excluded.friendly_hero_power, match_rounds.friendly_hero_power),
             opponent_hero_power = COALESCE(excluded.opponent_hero_power, match_rounds.opponent_hero_power),
             friendly_board_json = excluded.friendly_board_json,
             opponent_board_json = excluded.opponent_board_json",
        params![
            match_id,
            fight.round,
            fight.observed_opponent_hero,
            fight
                .observed_opponent_seat
                .or(fight.expected_opponent_seat),
            ghost,
            f_tier,
            o_tier,
            f_hp,
            o_hp,
            fight.observed_damage,
            friendly_hero_power,
            opponent_hero_power,
            f_board_json,
            o_board_json,
        ],
    )?;

    let (codec, payload) = if combat_has_logged_entities(fight) {
        let mut clean = fight.clone();
        strip_combat_logged_entities(&mut clean);
        compress_json(&clean)?
    } else {
        compress_json(fight)?
    };
    tx.execute(
        "INSERT INTO match_combats (match_id, round, codec, payload)
         VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(match_id, round) DO UPDATE SET
             codec = excluded.codec,
             payload = excluded.payload",
        params![match_id, fight.round, codec, payload],
    )?;
    Ok(())
}

pub(crate) fn combat_has_logged_entities(fight: &Combat) -> bool {
    fight.snapshot.as_ref().is_some_and(|cs| {
        !cs.friendly.logged_entities.is_empty() || !cs.opposing.logged_entities.is_empty()
    }) || fight.start.as_ref().is_some_and(|start| {
        start.snapshot.as_ref().is_some_and(|cs| {
            !cs.friendly.logged_entities.is_empty() || !cs.opposing.logged_entities.is_empty()
        })
    })
}

pub(crate) fn upsert_match_doc(
    tx: &Transaction<'_>,
    match_id: i64,
    snapshot: &Snapshot,
) -> Result<()> {
    let mut doc_snap = snapshot.clone();
    doc_snap.fights.clear();
    strip_snapshot_logged_entities(&mut doc_snap);
    let (codec, payload) = compress_json(&doc_snap)?;
    tx.execute(
        "INSERT INTO match_docs (match_id, codec, payload)
         VALUES (?1, ?2, ?3)
         ON CONFLICT(match_id) DO UPDATE SET
             codec = excluded.codec,
             payload = excluded.payload",
        params![match_id, codec, payload],
    )?;
    Ok(())
}

pub(crate) fn merge_match_doc(
    tx: &Transaction<'_>,
    match_id: i64,
    snapshot: &Snapshot,
) -> Result<()> {
    let existing: Option<(i32, Vec<u8>)> = tx
        .query_row(
            "SELECT codec, payload FROM match_docs WHERE match_id = ?1",
            params![match_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((codec, bytes)) = existing else {
        return upsert_match_doc(tx, match_id, snapshot);
    };
    let Ok(mut merged) = decompress_json::<Snapshot>(codec, &bytes) else {
        return upsert_match_doc(tx, match_id, snapshot);
    };
    merged.round = merged.round.max(snapshot.round);
    merged.phase = snapshot.phase;
    if snapshot.local_seat.is_some() {
        merged.local_seat = snapshot.local_seat;
    }
    if snapshot.local_hero.is_some() {
        merged.local_hero = snapshot.local_hero.clone();
    }
    if snapshot.teammate.is_some() {
        merged.teammate = snapshot.teammate.clone();
    }
    if snapshot.observed_placement.is_some() {
        merged.observed_placement = snapshot.observed_placement;
    }
    if !snapshot.friendly.is_empty() {
        merged.friendly = snapshot.friendly.clone();
    }
    if !snapshot.lobby_heroes.is_empty() {
        merged.lobby_heroes = snapshot.lobby_heroes.clone();
    }
    if snapshot.hs_build > merged.hs_build {
        merged.hs_build = snapshot.hs_build;
    }
    if !snapshot.season_tag.is_empty() {
        merged.season_tag = snapshot.season_tag.clone();
    }
    if !snapshot.active_mechanic.is_empty() {
        merged.active_mechanic = snapshot.active_mechanic.clone();
    }
    merged.tier7_active |= snapshot.tier7_active;
    merged.game_seed = snapshot.game_seed.or(merged.game_seed);
    for tribe in &snapshot.active_tribes {
        if !merged.active_tribes.contains(tribe) {
            merged.active_tribes.push(tribe.clone());
        }
    }
    for m in &snapshot.modifiers {
        if !merged
            .modifiers
            .iter()
            .any(|e| e.side == m.side && e.kind == m.kind && e.card_id == m.card_id)
        {
            merged.modifiers.push(m.clone());
        }
    }
    for d in &snapshot.decisions {
        if !merged
            .decisions
            .iter()
            .any(|e| e.turn == d.turn && e.kind == d.kind && e.chosen == d.chosen)
        {
            merged.decisions.push(d.clone());
        }
    }
    for (k, v) in &snapshot.scaling {
        merged.scaling.insert(k.clone(), *v);
    }
    upsert_match_doc(tx, match_id, &merged)
}

pub(crate) fn estimate_merged_duration_secs(
    tx: &Transaction<'_>,
    match_id: i64,
    existing_duration: Option<u32>,
    snapshot: &Snapshot,
) -> u32 {
    let first_combat: Option<(i32, Vec<u8>)> = tx
        .query_row(
            "SELECT codec, payload FROM match_combats WHERE match_id = ?1 ORDER BY round ASC LIMIT 1",
            params![match_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .ok()
        .flatten();
    if let Some((codec, bytes)) = first_combat
        && let Ok(first) = decompress_json::<Combat>(codec, &bytes)
        && let Some(last) = snapshot.fights.last()
        && let (Some(a), Some(b)) = (
            parse_clock_secs(&first.clock),
            parse_clock_secs(&last.clock),
        )
    {
        let diff = if b >= a { b - a } else { 86_400 - a + b };
        if diff <= 5_400 {
            return (diff + 90).max(existing_duration.unwrap_or(0));
        }
    }
    existing_duration
        .unwrap_or(0)
        .max(estimate_duration_secs_from_snapshot(snapshot))
}

fn match_summary_row_from_sql(row: &rusqlite::Row<'_>) -> rusqlite::Result<MatchSummaryRow> {
    let final_board_json: Option<String> = row.get(13)?;
    let friendly_mods_json: Option<String> = row.get(14)?;
    let active_tribes_json: Option<String> = row.get(15)?;
    let final_board = final_board_json
        .as_deref()
        .and_then(|s| serde_json::from_str::<Vec<DisplayMinion>>(s).ok())
        .unwrap_or_default();
    let friendly_mods = friendly_mods_json
        .as_deref()
        .and_then(|s| serde_json::from_str::<Vec<String>>(s).ok())
        .unwrap_or_default();
    let active_tribes = active_tribes_json
        .as_deref()
        .and_then(|s| serde_json::from_str::<Vec<String>>(s).ok())
        .unwrap_or_default();
    Ok(MatchSummaryRow {
        id: row.get(0)?,
        imported_at: row.get(1)?,
        session: row.get(2)?,
        match_number: row.get(3)?,
        mode: row.get(4)?,
        rounds: row.get(5)?,
        hero_card: row.get(6)?,
        observed_placement: row.get(7)?,
        hs_build: row.get(8)?,
        season_tag: row.get(9)?,
        active_mechanic: row.get(10)?,
        duration_secs: row.get(11)?,
        tribe: row.get(12)?,
        final_board,
        friendly_mods,
        timewarp_tiers: Vec::new(),
        active_tribes,
        rounds_simulated: row.get::<_, u32>(16).unwrap_or(0),
        luck: row.get::<_, Option<f64>>(17)?.map(|v| v as f32),
        order_ev: row.get::<_, Option<f64>>(18)?.map(|v| v as f32),
        order_lul_receipt: row.get(19)?,
        v7: row.get::<_, i8>(20).unwrap_or(0),
    })
}

pub fn v6_backup_path(db_path: &Path) -> PathBuf {
    let parent = db_path.parent().unwrap_or_else(|| Path::new("."));
    let stem = db_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("cinder_matches");
    parent.join(format!("{stem}.v6.bak.sqlite3"))
}

fn append_unique_timewarp_picks(
    friendly_mods: &mut Vec<String>,
    timewarp_tiers: &mut Vec<(String, bg_state_engine::TimewarpTier)>,
    tier: bg_state_engine::TimewarpTier,
    picks: &[String],
) {
    for card_id in picks {
        if card_id.is_empty() || is_placeholder_modifier_id(card_id) {
            continue;
        }
        if !friendly_mods.iter().any(|existing| existing == card_id) {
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

fn timewarp_tier_from_kind(kind: &str) -> bg_state_engine::TimewarpTier {
    if kind == "timewarp_major" {
        bg_state_engine::TimewarpTier::Major
    } else {
        bg_state_engine::TimewarpTier::Minor
    }
}

impl Store {
    /// Loads every match summary (Tier A) in reverse chronological order without reading `snapshot` JSON.
    pub fn load_summaries(&self) -> Result<Vec<MatchSummaryRow>> {
        let sql = format!(
            "SELECT {SUMMARY_SELECT_COLUMNS} FROM matches ORDER BY imported_at DESC, id DESC"
        );
        let mut stmt = self.connection.prepare(&sql)?;
        let mut rows = stmt
            .query_map([], match_summary_row_from_sql)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        self.merge_timewarp_picks_into_summaries(&mut rows)?;
        Ok(rows)
    }

    /// Loads one match's Tier A summary row.
    pub fn load_summary(&self, match_id: i64) -> Result<Option<MatchSummaryRow>> {
        let sql = format!("SELECT {SUMMARY_SELECT_COLUMNS} FROM matches WHERE id = ?1");
        let mut row = self
            .connection
            .query_row(&sql, params![match_id], match_summary_row_from_sql)
            .optional()
            .context("load match summary row")?;
        if let Some(ref mut summary) = row {
            self.merge_timewarp_picks_for_match(summary)?;
        }
        Ok(row)
    }

    fn merge_timewarp_picks_into_summaries(&self, rows: &mut [MatchSummaryRow]) -> Result<()> {
        if rows.is_empty() {
            return Ok(());
        }
        let mut stmt = self.connection.prepare(
            "SELECT match_id, kind, chosen_json
             FROM match_decisions
             WHERE kind IN ('timewarp_minor', 'timewarp_major')
             ORDER BY turn ASC, id ASC",
        )?;
        let mut by_match: HashMap<i64, Vec<(bg_state_engine::TimewarpTier, Vec<String>)>> =
            HashMap::new();
        let picks = stmt.query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })?;
        for pick in picks {
            let (match_id, kind, chosen_json) = pick?;
            if let Ok(chosen) = serde_json::from_str::<Vec<String>>(&chosen_json) {
                by_match
                    .entry(match_id)
                    .or_default()
                    .push((timewarp_tier_from_kind(&kind), chosen));
            }
        }
        if by_match.is_empty() {
            return Ok(());
        }
        for row in rows {
            if let Some(entries) = by_match.get(&row.id) {
                for (tier, picks) in entries {
                    append_unique_timewarp_picks(
                        &mut row.friendly_mods,
                        &mut row.timewarp_tiers,
                        *tier,
                        picks,
                    );
                }
            }
        }
        Ok(())
    }

    fn merge_timewarp_picks_for_match(&self, row: &mut MatchSummaryRow) -> Result<()> {
        let mut stmt = self.connection.prepare(
            "SELECT kind, chosen_json
             FROM match_decisions
             WHERE match_id = ?1 AND kind IN ('timewarp_minor', 'timewarp_major')
             ORDER BY turn ASC, id ASC",
        )?;
        let picks = stmt.query_map(params![row.id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?;
        for pick in picks {
            let (kind, chosen_json) = pick?;
            if let Ok(chosen) = serde_json::from_str::<Vec<String>>(&chosen_json) {
                append_unique_timewarp_picks(
                    &mut row.friendly_mods,
                    &mut row.timewarp_tiers,
                    timewarp_tier_from_kind(&kind),
                    &chosen,
                );
            }
        }
        Ok(())
    }

    /// Loads Tier B detail (round summaries, display boards, odds, order audits, decisions, modifiers) for one match.
    pub fn load_match_detail(&self, match_id: i64) -> Result<Option<MatchDetail>> {
        let Some(summary) = self.load_summary(match_id)? else {
            return Ok(None);
        };
        let decisions = self.load_decisions(match_id)?;
        let modifiers = self.load_modifiers(match_id)?;

        if summary.v7 == 1 {
            let mut odds_map: HashMap<u32, RoundOddsRow> = self
                .load_round_odds(match_id)?
                .into_iter()
                .map(|r| (r.round, r))
                .collect();
            let mut audit_map: HashMap<u32, RoundOrderAuditRow> = self
                .load_round_order_audits(match_id)?
                .into_iter()
                .map(|a| (a.round, a))
                .collect();
            let mut stmt = self.connection.prepare(
                "SELECT mr.round, mr.opponent_hero, mr.opponent_seat, mr.ghost,
                        mr.friendly_tier, mr.opponent_tier, mr.friendly_hp, mr.opponent_hp,
                        mr.actual_damage, mr.friendly_hero_power, mr.opponent_hero_power,
                        mr.friendly_board_json, mr.opponent_board_json,
                        EXISTS(SELECT 1 FROM match_combats mc WHERE mc.match_id = mr.match_id AND mc.round = mr.round)
                 FROM match_rounds mr
                 WHERE mr.match_id = ?1
                 ORDER BY mr.round ASC",
            )?;
            let mut rounds = Vec::new();
            let rows = stmt.query_map(params![match_id], |row| {
                let round = row.get::<_, u32>(0)?;
                let f_json: String = row.get(11)?;
                let o_json: String = row.get(12)?;
                Ok((
                    round,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, Option<u8>>(2)?,
                    row.get::<_, i64>(3)? != 0,
                    row.get::<_, u8>(4)?,
                    row.get::<_, u8>(5)?,
                    row.get::<_, u16>(6)?,
                    row.get::<_, u16>(7)?,
                    row.get::<_, Option<i16>>(8)?,
                    row.get::<_, Option<String>>(9)?,
                    row.get::<_, Option<String>>(10)?,
                    f_json,
                    o_json,
                    row.get::<_, i64>(13)? != 0,
                ))
            })?;
            for row in rows {
                let (
                    round,
                    opponent_hero,
                    opponent_seat,
                    opponent_ghost,
                    friendly_tier,
                    opponent_tier,
                    friendly_hp,
                    opponent_hp,
                    actual_damage,
                    friendly_hero_power,
                    opponent_hero_power,
                    f_json,
                    o_json,
                    has_combat,
                ) = row?;
                let friendly_board =
                    serde_json::from_str::<Vec<DisplayMinion>>(&f_json).unwrap_or_default();
                let opponent_board =
                    serde_json::from_str::<Vec<DisplayMinion>>(&o_json).unwrap_or_default();
                rounds.push(MatchRoundRow {
                    round,
                    opponent_hero,
                    opponent_seat,
                    opponent_ghost,
                    friendly_tier,
                    opponent_tier,
                    friendly_hp,
                    opponent_hp,
                    actual_damage,
                    friendly_hero_power,
                    opponent_hero_power,
                    friendly_board,
                    opponent_board,
                    has_combat,
                    odds: odds_map.remove(&round),
                    order_audit: audit_map.remove(&round),
                });
            }
            drop(stmt);

            // One-time lazy backfill for pre-existing v7 rows stored before per-round hero power columns.
            if rounds.iter().any(|r| r.has_combat)
                && rounds.iter().all(|r| r.friendly_hero_power.is_none())
            {
                let mut updates: Vec<(u32, Option<String>, Option<String>)> = Vec::new();
                {
                    let mut c_stmt = self.connection.prepare(
                        "SELECT round, codec, payload FROM match_combats WHERE match_id = ?1",
                    )?;
                    let c_rows = c_stmt.query_map(params![match_id], |row| {
                        Ok((
                            row.get::<_, u32>(0)?,
                            row.get::<_, i32>(1)?,
                            row.get::<_, Vec<u8>>(2)?,
                        ))
                    })?;
                    for c_row in c_rows {
                        let (round, codec, payload) = c_row?;
                        if let Ok(combat) = decompress_json::<Combat>(codec, &payload) {
                            let (f_hp, o_hp) = combat_hero_powers(&combat);
                            if f_hp.is_some() || o_hp.is_some() {
                                updates.push((round, f_hp, o_hp));
                            }
                        }
                    }
                }
                for (round, f_hp, o_hp) in updates {
                    if let Some(rr) = rounds.iter_mut().find(|r| r.round == round) {
                        rr.friendly_hero_power = f_hp.clone();
                        rr.opponent_hero_power = o_hp.clone();
                    }
                    let _ = self.connection.execute(
                        "UPDATE match_rounds
                         SET friendly_hero_power = ?1, opponent_hero_power = ?2
                         WHERE match_id = ?3 AND round = ?4",
                        params![f_hp, o_hp, match_id, round],
                    );
                }
            }
            return Ok(Some(MatchDetail {
                summary,
                rounds,
                decisions,
                modifiers,
            }));
        }

        // Read-only fallback for unmigrated v6 rows (v7 == 0).
        let raw_snap: Option<String> = self
            .connection
            .query_row(
                "SELECT snapshot FROM matches WHERE id = ?1",
                params![match_id],
                |row| row.get(0),
            )
            .optional()?;
        let Some(doc) = raw_snap.filter(|s| !s.is_empty()) else {
            return Ok(Some(MatchDetail {
                summary,
                rounds: Vec::new(),
                decisions,
                modifiers,
            }));
        };
        let mut snap: Snapshot = serde_json::from_str(&doc).unwrap_or_else(|_| Snapshot {
            match_number: summary.match_number,
            mode: summary.mode.clone(),
            phase: Phase::GameOver,
            round: summary.rounds,
            local_seat: None,
            local_hero: summary.hero_card.clone(),
            teammate: None,
            observed_placement: summary.observed_placement,
            next_opponent_seat: None,
            reported_timeout_seconds: None,
            recruit_timer: None,
            phase_clock_ms: None,
            friendly: Vec::new(),
            lobby_heroes: Vec::new(),
            fights: Vec::new(),
            triples: Vec::new(),
            upgrades: Vec::new(),
            actions: Vec::new(),
            scaling: Default::default(),
            hs_build: summary.hs_build,
            season_tag: summary.season_tag.clone(),
            active_mechanic: summary.active_mechanic.clone(),
            decisions: Vec::new(),
            modifiers: Vec::new(),
            active_tribes: Vec::new(),
            tier7_active: false,
            visual_phase: None,
            game_seed: None,
        });
        let mut summary = summary;
        if summary.final_board.is_empty() {
            let (fb, fm) = extract_final_board_and_mods(&snap);
            summary.final_board = fb;
            summary.friendly_mods = fm;
            summary.duration_secs = Some(estimate_duration_secs_from_snapshot(&snap));
            summary.active_tribes = snap.active_tribes.clone();
        }
        let mut odds_map: HashMap<u32, RoundOddsRow> = self
            .load_round_odds(match_id)?
            .into_iter()
            .map(|r| (r.round, r))
            .collect();
        let mut audit_map: HashMap<u32, RoundOrderAuditRow> = self
            .load_round_order_audits(match_id)?
            .into_iter()
            .map(|a| (a.round, a))
            .collect();
        let decisions = if decisions.is_empty() {
            std::mem::take(&mut snap.decisions)
        } else {
            decisions
        };
        let modifiers = if modifiers.is_empty() {
            std::mem::take(&mut snap.modifiers)
        } else {
            modifiers
        };
        let rounds = snap
            .fights
            .into_iter()
            .map(|f| {
                let (friendly_hero_power, opponent_hero_power) = combat_hero_powers(&f);
                MatchRoundRow {
                    round: f.round,
                    opponent_hero: f.observed_opponent_hero,
                    opponent_seat: f.observed_opponent_seat.or(f.expected_opponent_seat),
                    opponent_ghost: f.observed_ghost == Some(true),
                    friendly_tier: f.setup.friendly.tavern_tier.unwrap_or(1),
                    opponent_tier: f.setup.opposing.tavern_tier.unwrap_or(1),
                    friendly_hp: f.setup.friendly.effective_health.unwrap_or(0),
                    opponent_hp: f.setup.opposing.effective_health.unwrap_or(0),
                    actual_damage: f.observed_damage,
                    friendly_hero_power,
                    opponent_hero_power,
                    friendly_board: minions_to_display_board(&f.friendly),
                    opponent_board: minions_to_display_board(&f.opposing),
                    has_combat: true,
                    odds: odds_map.remove(&f.round),
                    order_audit: audit_map.remove(&f.round),
                }
            })
            .collect();
        Ok(Some(MatchDetail {
            summary,
            rounds,
            decisions,
            modifiers,
        }))
    }

    /// Loads and inflates one round's full `Combat` blob (Tier C).
    pub fn load_combat(&self, match_id: i64, round: u32) -> Result<Option<Combat>> {
        let row: Option<(i32, Vec<u8>)> = self
            .connection
            .query_row(
                "SELECT codec, payload FROM match_combats WHERE match_id = ?1 AND round = ?2",
                params![match_id, round],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        if let Some((codec, payload)) = row {
            let mut combat: Combat = decompress_json(codec, &payload)?;
            strip_combat_logged_entities(&mut combat);
            return Ok(Some(combat));
        }
        // Fallback for unmigrated v6 rows.
        let doc: Option<String> = self
            .connection
            .query_row(
                "SELECT snapshot FROM matches WHERE id = ?1",
                params![match_id],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(json) = doc.filter(|s| !s.is_empty()) {
            let snap: Snapshot = serde_json::from_str(&json).context("decode legacy snapshot")?;
            if let Some(mut combat) = snap.fights.into_iter().find(|f| f.round == round) {
                strip_combat_logged_entities(&mut combat);
                return Ok(Some(combat));
            }
        }
        Ok(None)
    }

    /// Loads multiple rounds' full `Combat` blobs for post-match simulation/auditing.
    pub fn load_combats(&self, match_id: i64, rounds: Option<&[u32]>) -> Result<Vec<Combat>> {
        let mut stmt = self.connection.prepare(
            "SELECT round, codec, payload FROM match_combats WHERE match_id = ?1 ORDER BY round ASC",
        )?;
        let rows = stmt
            .query_map(params![match_id], |r| {
                Ok((
                    r.get::<_, u32>(0)?,
                    r.get::<_, i32>(1)?,
                    r.get::<_, Vec<u8>>(2)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        if !rows.is_empty() {
            let mut out = Vec::with_capacity(rows.len());
            for (round, codec, payload) in rows {
                if let Some(filter) = rounds
                    && !filter.contains(&round)
                {
                    continue;
                }
                let mut combat: Combat = decompress_json(codec, &payload)?;
                strip_combat_logged_entities(&mut combat);
                out.push(combat);
            }
            return Ok(out);
        }

        // Fallback for unmigrated v6 rows.
        let doc: Option<String> = self
            .connection
            .query_row(
                "SELECT snapshot FROM matches WHERE id = ?1",
                params![match_id],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(json) = doc.filter(|s| !s.is_empty()) {
            let snap: Snapshot = serde_json::from_str(&json).context("decode legacy snapshot")?;
            return Ok(snap
                .fights
                .into_iter()
                .filter(|f| rounds.is_none_or(|filter| filter.contains(&f.round)))
                .map(|mut c| {
                    strip_combat_logged_entities(&mut c);
                    c
                })
                .collect());
        }
        Ok(Vec::new())
    }

    /// Returns `(id, session, match_number)` of completed matches needing odds/audit backfill.
    pub fn load_pending_audit_match_ids(&self, limit: usize) -> Result<Vec<(i64, String, u32)>> {
        let mut stmt = self.connection.prepare(
            "SELECT m.id, m.session, m.match_number
             FROM matches m
             WHERE m.v7 = 1
               AND m.placement IS NOT NULL
               AND EXISTS (
                   SELECT 1 FROM match_combats mc
                   LEFT JOIN match_round_odds mro
                     ON mro.match_id = mc.match_id AND mro.round = mc.round
                   WHERE mc.match_id = m.id AND mro.round IS NULL
               )
             ORDER BY m.imported_at DESC, m.id DESC
             LIMIT ?1",
        )?;
        let rows = stmt
            .query_map(params![limit as i64], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Count of matches still awaiting v6 -> v7 migration (`v7 = 0`).
    pub fn pending_v7_migration_count(&self) -> Result<u64> {
        let count: i64 =
            self.connection
                .query_row("SELECT COUNT(*) FROM matches WHERE v7 = 0", [], |r| {
                    r.get(0)
                })?;
        Ok(count.max(0) as u64)
    }

    /// Creates a `VACUUM INTO` v6 backup before migrating rows, and prunes backups > 7 days after completion.
    pub fn ensure_v6_backup_and_cleanup(&self, db_path: &Path) -> Result<bool> {
        let pending = self.pending_v7_migration_count()?;
        let backup = v6_backup_path(db_path);
        if pending > 0 {
            if !backup.exists() {
                let target = backup.to_string_lossy().into_owned();
                self.connection
                    .execute("VACUUM INTO ?1", params![target])
                    .context("create v6 backup via VACUUM INTO")?;
            }
            return Ok(true);
        }

        if backup.exists() {
            let has_failed: i64 = self.connection.query_row(
                "SELECT COUNT(*) FROM matches WHERE v7 = -1",
                [],
                |r| r.get(0),
            )?;
            if has_failed == 0
                && let Ok(meta) = fs::metadata(&backup)
                && let Ok(modified) = meta.modified()
                && SystemTime::now()
                    .duration_since(modified)
                    .is_ok_and(|age| age >= Duration::from_secs(7 * 86_400))
            {
                let _ = fs::remove_file(&backup);
            }
        }
        Ok(false)
    }

    /// Migrates up to `batch_size` unmigrated (`v7 = 0`) rows newest-first in one transaction.
    pub fn migrate_v6_batch(&self, batch_size: usize) -> Result<MigrationBatchReport> {
        let limit = batch_size.max(1) as i64;
        let rows: Vec<(i64, String)> = {
            let mut stmt = self.connection.prepare(
                "SELECT id, snapshot
                 FROM matches
                 WHERE v7 = 0
                 ORDER BY imported_at DESC, id DESC
                 LIMIT ?1",
            )?;
            stmt.query_map(params![limit], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()?
        };
        if rows.is_empty() {
            return Ok(MigrationBatchReport::default());
        }

        let mut report = MigrationBatchReport::default();
        let tx = self.connection.unchecked_transaction()?;
        for (match_id, raw_snapshot) in rows {
            if raw_snapshot.trim().is_empty() {
                tx.execute(
                    "UPDATE matches SET v7 = -1 WHERE id = ?1",
                    params![match_id],
                )?;
                report.failed_ids.push(match_id);
                continue;
            }
            let Ok(mut snap) = serde_json::from_str::<Snapshot>(&raw_snapshot) else {
                tx.execute(
                    "UPDATE matches SET v7 = -1 WHERE id = ?1",
                    params![match_id],
                )?;
                report.failed_ids.push(match_id);
                continue;
            };
            strip_snapshot_logged_entities(&mut snap);

            let duration_secs = estimate_duration_secs_from_snapshot(&snap);
            let (final_board, friendly_mods) = extract_final_board_and_mods(&snap);
            let final_board_json = serde_json::to_string(&final_board)?;
            let friendly_mods_json = serde_json::to_string(&friendly_mods)?;
            let active_tribes_json = serde_json::to_string(&snap.active_tribes)?;

            for fight in &snap.fights {
                upsert_round_row_and_combat(&tx, match_id, fight)?;
            }
            upsert_match_doc(&tx, match_id, &snap)?;

            let existing_decisions: i64 = tx.query_row(
                "SELECT COUNT(*) FROM match_decisions WHERE match_id = ?1",
                params![match_id],
                |r| r.get(0),
            )?;
            if existing_decisions == 0 && !snap.decisions.is_empty() {
                for decision in &snap.decisions {
                    let offered_json = serde_json::to_string(&decision.offered)?;
                    let chosen_json = serde_json::to_string(&decision.chosen)?;
                    tx.execute(
                        "INSERT INTO match_decisions (match_id, turn, kind, currency, offered_json, chosen_json)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                        params![
                            match_id,
                            decision.turn,
                            decision.kind.as_db_str().as_ref(),
                            decision.currency.as_db_str(),
                            offered_json,
                            chosen_json,
                        ],
                    )?;
                }
            }

            let existing_mods: i64 = tx.query_row(
                "SELECT COUNT(*) FROM match_modifiers WHERE match_id = ?1",
                params![match_id],
                |r| r.get(0),
            )?;
            if existing_mods == 0 && !snap.modifiers.is_empty() {
                for modifier in &snap.modifiers {
                    let side = match modifier.side {
                        CombatSide::Friendly => "friendly",
                        CombatSide::Opposing => "opposing",
                    };
                    tx.execute(
                        "INSERT INTO match_modifiers (match_id, side, kind, card_id, acquired_turn)
                         VALUES (?1, ?2, ?3, ?4, ?5)",
                        params![
                            match_id,
                            side,
                            modifier.kind.as_db_str(),
                            modifier.card_id,
                            modifier.acquired_turn,
                        ],
                    )?;
                }
            }

            recompute_match_rollups(&tx, match_id)?;
            tx.execute(
                "UPDATE matches
                 SET snapshot = '',
                     v7 = 1,
                     duration_secs = ?1,
                     final_board_json = ?2,
                     friendly_mods_json = ?3,
                     active_tribes_json = ?4
                 WHERE id = ?5",
                params![
                    duration_secs,
                    final_board_json,
                    friendly_mods_json,
                    active_tribes_json,
                    match_id,
                ],
            )?;
            report.migrated_ids.push(match_id);
        }
        tx.commit()?;
        report.remaining = self.pending_v7_migration_count()?;
        Ok(report)
    }

    /// Reclaims freed pages after background migration finishes (caller ensures Hearthstone is not running).
    pub fn vacuum_if_idle(&self) -> Result<()> {
        ensure!(
            self.pending_v7_migration_count()? == 0,
            "cannot VACUUM before v7 migration completes"
        );
        self.connection.execute_batch("VACUUM;")?;
        Ok(())
    }

    pub fn raw_connection(&self) -> &Connection {
        &self.connection
    }
}
