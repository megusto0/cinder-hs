use anyhow::{Context, Result, bail, ensure};
use bg_state_engine::{
    Combat, CombatSide, CurrencyKind, DecisionKind, DecisionOption, MatchDecision, MatchModifier,
    ModifierKind, Phase, SideSnapshot, Snapshot,
};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    env, fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

pub mod v7;
pub use v7::{
    CODEC_DEFLATE_JSON, CODEC_RAW_JSON, DisplayMinion, MatchDetail, MatchRoundRow, MatchSummaryRow,
    MigrationBatchReport, SCHEMA_VERSION, compress_json, decompress_json, display_board_to_minions,
    minions_to_display_board, v6_backup_path,
};

pub struct Store {
    connection: Connection,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MatchSummary {
    pub id: i64,
    pub imported_at: i64,
    #[serde(default)]
    pub session: String,
    #[serde(default)]
    pub match_number: u32,
    pub mode: String,
    pub rounds: u32,
    pub hero_card: Option<String>,
    pub observed_placement: Option<u8>,
    pub hs_build: u32,
    pub season_tag: String,
    pub active_mechanic: String,
}

#[derive(Debug, Serialize)]
pub struct HistoryTotals {
    pub games: u32,
    pub known_placements: u32,
    pub first_places: u32,
    pub top_half: u32,
}

/// Simulated combat odds stored for one round of a match.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoundOddsRow {
    pub round: u32,
    pub win_pct: f32,
    pub tie_pct: f32,
    pub loss_pct: f32,
    pub lethal_pct: f32,
    pub death_pct: f32,
    pub avg_dmg_dealt: f32,
    pub avg_dmg_taken: f32,
    pub pre_combat: bool,
    #[serde(default)]
    pub partial_effects: u32,
    #[serde(default)]
    pub omitted_summary: String,
    #[serde(default)]
    pub first_attacker_win_pct: Option<f32>,
    #[serde(default)]
    pub second_attacker_win_pct: Option<f32>,
}

/// Compact post-match positioning audit summary for one round of a match.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoundOrderAuditRow {
    pub round: u32,
    pub played_order: Vec<u8>,
    pub best_order: Vec<u8>,
    pub played_win_pct: f32,
    pub best_win_pct: f32,
    pub played_death_pct: f32,
    pub best_death_pct: f32,
    pub played_avg_dmg_taken: f32,
    pub best_avg_dmg_taken: f32,
    pub played_rank: u32,
    pub unique_perms: u32,
}

/// Full stored match bundle hydrated for history views and post-match inspection.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoredMatch {
    pub summary: MatchSummary,
    pub snapshot: Snapshot,
    pub decisions: Vec<MatchDecision>,
    pub modifiers: Vec<MatchModifier>,
    pub round_odds: Vec<RoundOddsRow>,
    #[serde(default)]
    pub order_audits: Vec<RoundOrderAuditRow>,
}

pub struct CardPatchDef<'a> {
    pub patch_version: &'a str,
    pub card_id: &'a str,
    pub name: &'a str,
    pub tier: Option<u8>,
    pub tribe: Option<&'a str>,
    pub base_attack: Option<i32>,
    pub base_health: Option<i32>,
    pub rules_text: Option<&'a str>,
}

/// Lightweight version-controlled card revision keyed by `(card_id, first_seen_build)`.
/// Only inserted when a card's rules text, tier, or base stats actually change across builds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CardRevision {
    pub card_id: String,
    pub first_seen_build: u32,
    pub name: String,
    pub tier: Option<u8>,
    pub attack: Option<i32>,
    pub health: Option<i32>,
    pub text_hash: String,
    pub rules_text: String,
}

impl CardRevision {
    pub fn new(
        card_id: impl Into<String>,
        first_seen_build: u32,
        name: impl Into<String>,
        tier: Option<u8>,
        attack: Option<i32>,
        health: Option<i32>,
        rules_text: impl Into<String>,
    ) -> Self {
        let rules_text = rules_text.into();
        let text_hash = card_text_hash(&rules_text);
        Self {
            card_id: card_id.into(),
            first_seen_build,
            name: name.into(),
            tier,
            attack,
            health,
            text_hash,
            rules_text,
        }
    }
}

/// Deterministic FNV-1a 64-bit hex hash of normalized card rules text.
pub fn card_text_hash(rules_text: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in rules_text.trim().as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}

pub fn default_path() -> Option<PathBuf> {
    env::var_os("LOCALAPPDATA").map(|path| PathBuf::from(path).join("TavernTrace/matches.sqlite3"))
}

const SCHEMA_V3_DECISIONS_TABLES: &str = "
CREATE TABLE IF NOT EXISTS match_decisions (
    id INTEGER PRIMARY KEY,
    match_id INTEGER NOT NULL REFERENCES matches(id) ON DELETE CASCADE,
    turn INTEGER NOT NULL,
    kind TEXT NOT NULL,
    currency TEXT NOT NULL,
    offered_json TEXT NOT NULL,
    chosen_json TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_match_decisions_match_id ON match_decisions(match_id);

CREATE TABLE IF NOT EXISTS match_modifiers (
    id INTEGER PRIMARY KEY,
    match_id INTEGER NOT NULL REFERENCES matches(id) ON DELETE CASCADE,
    side TEXT NOT NULL,
    kind TEXT NOT NULL,
    card_id TEXT NOT NULL,
    acquired_turn INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_match_modifiers_match_id ON match_modifiers(match_id);

CREATE TABLE IF NOT EXISTS card_revisions (
    card_id TEXT NOT NULL,
    first_seen_build INTEGER NOT NULL,
    name TEXT NOT NULL,
    tier INTEGER,
    attack INTEGER,
    health INTEGER,
    text_hash TEXT NOT NULL,
    rules_text TEXT NOT NULL,
    PRIMARY KEY (card_id, first_seen_build)
);
";

const SCHEMA_V4_ROUND_ODDS_TABLE: &str = "
CREATE TABLE IF NOT EXISTS match_round_odds (
    match_id INTEGER NOT NULL REFERENCES matches(id) ON DELETE CASCADE,
    round INTEGER NOT NULL,
    win_pct REAL NOT NULL,
    tie_pct REAL NOT NULL,
    loss_pct REAL NOT NULL,
    lethal_pct REAL NOT NULL,
    death_pct REAL NOT NULL,
    avg_dmg_dealt REAL NOT NULL,
    avg_dmg_taken REAL NOT NULL,
    pre_combat INTEGER NOT NULL DEFAULT 1,
    PRIMARY KEY (match_id, round)
);
";

#[cfg(test)]
const SCHEMA_V5_ROUND_ODDS_TABLE: &str = "
CREATE TABLE IF NOT EXISTS match_round_odds (
    match_id INTEGER NOT NULL REFERENCES matches(id) ON DELETE CASCADE,
    round INTEGER NOT NULL,
    win_pct REAL NOT NULL,
    tie_pct REAL NOT NULL,
    loss_pct REAL NOT NULL,
    lethal_pct REAL NOT NULL,
    death_pct REAL NOT NULL,
    avg_dmg_dealt REAL NOT NULL,
    avg_dmg_taken REAL NOT NULL,
    pre_combat INTEGER NOT NULL DEFAULT 1,
    partial_effects INTEGER NOT NULL DEFAULT 0,
    omitted_summary TEXT NOT NULL DEFAULT '',
    PRIMARY KEY (match_id, round)
);
";

const SCHEMA_V6_ROUND_ODDS_TABLE: &str = "
CREATE TABLE IF NOT EXISTS match_round_odds (
    match_id INTEGER NOT NULL REFERENCES matches(id) ON DELETE CASCADE,
    round INTEGER NOT NULL,
    win_pct REAL NOT NULL,
    tie_pct REAL NOT NULL,
    loss_pct REAL NOT NULL,
    lethal_pct REAL NOT NULL,
    death_pct REAL NOT NULL,
    avg_dmg_dealt REAL NOT NULL,
    avg_dmg_taken REAL NOT NULL,
    pre_combat INTEGER NOT NULL DEFAULT 1,
    partial_effects INTEGER NOT NULL DEFAULT 0,
    omitted_summary TEXT NOT NULL DEFAULT '',
    first_attacker_win_pct REAL,
    second_attacker_win_pct REAL,
    PRIMARY KEY (match_id, round)
);
";

const SCHEMA_V6_ROUND_ORDER_AUDITS_TABLE: &str = "
CREATE TABLE IF NOT EXISTS round_order_audits (
    match_id INTEGER NOT NULL REFERENCES matches(id) ON DELETE CASCADE,
    round INTEGER NOT NULL,
    played_order BLOB NOT NULL,
    best_order BLOB NOT NULL,
    played_win_pct REAL NOT NULL,
    best_win_pct REAL NOT NULL,
    played_death_pct REAL NOT NULL,
    best_death_pct REAL NOT NULL,
    played_avg_dmg_taken REAL NOT NULL,
    best_avg_dmg_taken REAL NOT NULL,
    played_rank INTEGER NOT NULL,
    unique_perms INTEGER NOT NULL,
    PRIMARY KEY (match_id, round)
);
";

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent().filter(|path| !path.as_os_str().is_empty()) {
            fs::create_dir_all(parent).context("create match database directory")?;
        }
        let mut connection = Connection::open(path).context("open local match database")?;
        connection.busy_timeout(Duration::from_secs(3))?;
        connection.pragma_update(None, "journal_mode", "WAL")?;
        connection.pragma_update(None, "synchronous", "NORMAL")?;
        connection.pragma_update(None, "foreign_keys", "ON")?;
        let transaction =
            connection.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let version: u32 =
            transaction.pragma_query_value(None, "user_version", |row| row.get(0))?;
        ensure!(
            version <= v7::SCHEMA_VERSION,
            "This match database requires a newer cinder version"
        );
        if version == 0 {
            transaction.execute_batch(&format!(
                "
                CREATE TABLE matches (
                    id INTEGER PRIMARY KEY,
                    session TEXT NOT NULL,
                    match_number INTEGER NOT NULL CHECK (match_number > 0),
                    imported_at INTEGER NOT NULL DEFAULT (unixepoch()),
                    mode TEXT NOT NULL,
                    rounds INTEGER NOT NULL,
                    hero_card TEXT,
                    placement INTEGER,
                    hs_build INTEGER NOT NULL DEFAULT 0,
                    season_tag TEXT NOT NULL DEFAULT '',
                    active_mechanic TEXT NOT NULL DEFAULT '',
                    snapshot TEXT NOT NULL DEFAULT '',
                    duration_secs INTEGER,
                    tribe TEXT,
                    final_board_json TEXT,
                    friendly_mods_json TEXT,
                    active_tribes_json TEXT,
                    rounds_simulated INTEGER NOT NULL DEFAULT 0,
                    luck REAL,
                    order_ev REAL,
                    order_lul_receipt TEXT,
                    v7 INTEGER NOT NULL DEFAULT 0,
                    UNIQUE(session, match_number)
                );
                CREATE INDEX idx_matches_imported_at ON matches(imported_at);
                CREATE TABLE match_replays (
                    match_id INTEGER PRIMARY KEY REFERENCES matches(id) ON DELETE CASCADE,
                    turns_blob BLOB NOT NULL
                );
                CREATE TABLE card_patch_defs (
                    patch_version TEXT NOT NULL,
                    card_id TEXT NOT NULL,
                    name TEXT NOT NULL,
                    tier INTEGER,
                    tribe TEXT,
                    base_attack INTEGER,
                    base_health INTEGER,
                    rules_text TEXT,
                    PRIMARY KEY (patch_version, card_id)
                );
                {SCHEMA_V3_DECISIONS_TABLES}
                {SCHEMA_V6_ROUND_ODDS_TABLE}
                {SCHEMA_V6_ROUND_ORDER_AUDITS_TABLE}
                {}
                PRAGMA user_version = 7;
            ",
                v7::V7_TABLES_SQL
            ))?;
        }
        if version == 1 {
            transaction.execute_batch(
                "
                CREATE INDEX IF NOT EXISTS idx_matches_imported_at ON matches(imported_at);
                CREATE TABLE IF NOT EXISTS match_replays (
                    match_id INTEGER PRIMARY KEY REFERENCES matches(id) ON DELETE CASCADE,
                    turns_blob BLOB NOT NULL
                );
                CREATE TABLE IF NOT EXISTS card_patch_defs (
                    patch_version TEXT NOT NULL,
                    card_id TEXT NOT NULL,
                    name TEXT NOT NULL,
                    tier INTEGER,
                    tribe TEXT,
                    base_attack INTEGER,
                    base_health INTEGER,
                    rules_text TEXT,
                    PRIMARY KEY (patch_version, card_id)
                );
                ",
            )?;
        }
        if version == 1 || version == 2 {
            transaction.execute_batch(&format!(
                "
                ALTER TABLE matches ADD COLUMN hs_build INTEGER NOT NULL DEFAULT 0;
                ALTER TABLE matches ADD COLUMN season_tag TEXT NOT NULL DEFAULT '';
                ALTER TABLE matches ADD COLUMN active_mechanic TEXT NOT NULL DEFAULT '';
                {SCHEMA_V3_DECISIONS_TABLES}
                "
            ))?;
        }
        if (1..=3).contains(&version) {
            transaction.execute_batch(SCHEMA_V4_ROUND_ODDS_TABLE)?;
        }
        if (1..=4).contains(&version) {
            transaction.execute_batch(
                "
                ALTER TABLE match_round_odds ADD COLUMN partial_effects INTEGER NOT NULL DEFAULT 0;
                ALTER TABLE match_round_odds ADD COLUMN omitted_summary TEXT NOT NULL DEFAULT '';
                ",
            )?;
        }
        if (1..=5).contains(&version) {
            transaction.execute_batch(&format!(
                "
                ALTER TABLE match_round_odds ADD COLUMN first_attacker_win_pct REAL;
                ALTER TABLE match_round_odds ADD COLUMN second_attacker_win_pct REAL;
                {SCHEMA_V6_ROUND_ORDER_AUDITS_TABLE}
                PRAGMA user_version = 6;
                "
            ))?;
        }
        if (1..=6).contains(&version) {
            v7::ensure_matches_v7_columns(&transaction)?;
            transaction.execute_batch(v7::V7_TABLES_SQL)?;
            transaction.execute_batch("PRAGMA user_version = 7;")?;
        }
        v7::ensure_round_hero_power_columns(&transaction)?;
        v7::ensure_game_seed_column(&transaction)?;
        v7::repair_polluted_timewarp_rows(&transaction)?;
        transaction.commit()?;
        Ok(Self { connection })
    }

    /// Reimporting the same game session updates that match and its decisions/modifiers atomically.
    pub fn save(&self, source: &Path, snapshot: &Snapshot) -> Result<i64> {
        ensure!(
            snapshot.phase == Phase::GameOver && snapshot.match_number > 0,
            "Only completed matches can be saved"
        );
        self.upsert_snapshot_v7(source, snapshot, true)
    }

    /// Persists or updates an active match snapshot before GameOver so round odds can attach immediately.
    pub fn save_in_progress(&self, source: &Path, snapshot: &Snapshot) -> Result<i64> {
        ensure!(
            snapshot.match_number > 0 && !snapshot.mode.is_empty(),
            "Only active Battlegrounds matches can be saved"
        );
        self.upsert_snapshot_v7(source, snapshot, false)
    }

    /// Returns `Some(match_id)` if `(source, match_number)` is already persisted as completed
    /// with at least `rounds` rounds, avoiding redundant re-saves during historical log replay.
    pub fn completed_match_id(
        &self,
        source: &Path,
        match_number: u32,
        rounds: u32,
    ) -> Result<Option<i64>> {
        if match_number == 0 {
            return Ok(None);
        }
        let session = session_key_for_source(source)?;
        self.connection
            .query_row(
                "SELECT id FROM matches
                 WHERE session = ?1 AND match_number = ?2 AND placement IS NOT NULL AND rounds >= ?3",
                params![session, match_number, rounds],
                |row| row.get(0),
            )
            .optional()
            .context("lookup completed match")
    }

    /// Returns the canonical `(session, match_number)` for a stored match id.
    pub fn match_session_and_number(&self, match_id: i64) -> Result<Option<(String, u32)>> {
        self.connection
            .query_row(
                "SELECT session, match_number FROM matches WHERE id = ?1",
                params![match_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .context("lookup match session and number")
    }

    fn upsert_snapshot_v7(
        &self,
        source: &Path,
        snapshot: &Snapshot,
        full_save: bool,
    ) -> Result<i64> {
        let session = session_key_for_source(source)?;
        let duration_secs = v7::estimate_duration_secs_from_snapshot(snapshot);
        let (final_board, friendly_mods) = extract_final_board_and_mods(snapshot);
        let final_board_json = serde_json::to_string(&final_board)?;
        let friendly_mods_json = serde_json::to_string(&friendly_mods)?;
        let active_tribes_json = serde_json::to_string(&snapshot.active_tribes)?;

        let tx = self.connection.unchecked_transaction()?;
        let direct_row: Option<(i64, bool)> = tx
            .query_row(
                "SELECT id, (placement IS NULL AND v7 = 1) FROM matches WHERE session = ?1 AND match_number = ?2",
                params![session, snapshot.match_number],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;

        struct ReconnectTarget {
            id: i64,
            duration_secs: Option<u32>,
            friendly_mods_json: Option<String>,
            active_tribes_json: Option<String>,
        }

        // Cross-restart reconnect detection: if `(session, match_number)` is brand-new, check if
        // an earlier session already stored the same Battlegrounds lobby (`game_seed`) and merge
        // the reconnected rounds/placement/duration into that original match instead of duplicating.
        let reconnect_target: Option<ReconnectTarget> = if direct_row.is_none()
            && let Some(seed) = snapshot.game_seed
        {
            tx.query_row(
                "SELECT id, duration_secs, friendly_mods_json, active_tribes_json
                 FROM matches
                 WHERE game_seed = ?1
                   AND mode = ?2
                   AND (hero_card IS NULL OR ?3 IS NULL OR hero_card = ?3)
                 ORDER BY id DESC
                 LIMIT 1",
                params![seed, snapshot.mode, snapshot.local_hero],
                |row| {
                    Ok(ReconnectTarget {
                        id: row.get(0)?,
                        duration_secs: row.get(1)?,
                        friendly_mods_json: row.get(2)?,
                        active_tribes_json: row.get(3)?,
                    })
                },
            )
            .optional()?
        } else {
            None
        };

        let (match_id, prev_in_progress_v7, merged_reconnect) = if let Some(ReconnectTarget {
            id: existing_id,
            duration_secs: existing_dur,
            friendly_mods_json: existing_mods_json,
            active_tribes_json: existing_tribes_json,
        }) = reconnect_target
        {
            let mut merged_mods: Vec<String> = existing_mods_json
                .as_deref()
                .and_then(|s| serde_json::from_str(s).ok())
                .unwrap_or_default();
            for m in &friendly_mods {
                if !merged_mods.contains(m) {
                    merged_mods.push(m.clone());
                }
            }
            let merged_mods_json = serde_json::to_string(&merged_mods)?;

            let mut merged_tribes: Vec<String> = existing_tribes_json
                .as_deref()
                .and_then(|s| serde_json::from_str(s).ok())
                .unwrap_or_default();
            for tr in &snapshot.active_tribes {
                if !merged_tribes.contains(tr) {
                    merged_tribes.push(tr.clone());
                }
            }
            let merged_tribes_json = serde_json::to_string(&merged_tribes)?;

            let merged_duration =
                v7::estimate_merged_duration_secs(&tx, existing_id, existing_dur, snapshot);
            tx.execute(
                "UPDATE matches SET
                        rounds = MAX(rounds, ?2),
                        hero_card = COALESCE(?3, hero_card),
                        placement = COALESCE(?4, placement),
                        hs_build = MAX(hs_build, ?5),
                        season_tag = CASE WHEN ?6 != '' THEN ?6 ELSE season_tag END,
                        active_mechanic = CASE WHEN ?7 != '' THEN ?7 ELSE active_mechanic END,
                        duration_secs = ?8,
                        final_board_json = CASE WHEN ?9 != '[]' THEN ?9 ELSE final_board_json END,
                        friendly_mods_json = ?10,
                        active_tribes_json = ?11,
                        v7 = 1
                     WHERE id = ?1",
                params![
                    existing_id,
                    snapshot.round,
                    snapshot.local_hero,
                    snapshot.observed_placement,
                    snapshot.hs_build,
                    snapshot.season_tag,
                    snapshot.active_mechanic,
                    merged_duration,
                    final_board_json,
                    merged_mods_json,
                    merged_tribes_json,
                ],
            )?;
            (existing_id, true, true)
        } else {
            let prev_in_progress_v7 = direct_row.is_some_and(|(_, in_prog)| in_prog);
            tx.execute(
                    "
                    INSERT INTO matches (
                        session, match_number, mode, rounds, hero_card, placement,
                        hs_build, season_tag, active_mechanic, snapshot,
                        duration_secs, final_board_json, friendly_mods_json, active_tribes_json, v7, game_seed
                    )
                    VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, '', ?10, ?11, ?12, ?13, 1, ?14)
                    ON CONFLICT (session, match_number) DO UPDATE SET
                        mode = excluded.mode,
                        rounds = excluded.rounds,
                        hero_card = excluded.hero_card,
                        placement = excluded.placement,
                        hs_build = excluded.hs_build,
                        season_tag = excluded.season_tag,
                        active_mechanic = excluded.active_mechanic,
                        snapshot = '',
                        duration_secs = excluded.duration_secs,
                        final_board_json = excluded.final_board_json,
                        friendly_mods_json = excluded.friendly_mods_json,
                        active_tribes_json = excluded.active_tribes_json,
                        v7 = 1,
                        game_seed = COALESCE(excluded.game_seed, matches.game_seed)
                    ",
                    params![
                        session,
                        snapshot.match_number,
                        snapshot.mode,
                        snapshot.round,
                        snapshot.local_hero,
                        snapshot.observed_placement,
                        snapshot.hs_build,
                        snapshot.season_tag,
                        snapshot.active_mechanic,
                        duration_secs,
                        final_board_json,
                        friendly_mods_json,
                        active_tribes_json,
                        snapshot.game_seed,
                    ],
                )?;
            let match_id: i64 = tx.query_row(
                "SELECT id FROM matches WHERE session = ?1 AND match_number = ?2",
                params![session, snapshot.match_number],
                |row| row.get(0),
            )?;
            (match_id, prev_in_progress_v7, false)
        };

        if full_save && !prev_in_progress_v7 && !merged_reconnect {
            for fight in &snapshot.fights {
                v7::upsert_round_row_and_combat(&tx, match_id, fight)?;
            }
            v7::upsert_match_doc(&tx, match_id, snapshot)?;
        } else {
            let mut existing_rounds: HashMap<u32, Option<i16>> = HashMap::new();
            let mut max_existing_round = 0_u32;
            {
                let mut stmt = tx.prepare(
                    "SELECT r.round, r.actual_damage
                     FROM match_rounds r
                     INNER JOIN match_combats c
                       ON c.match_id = r.match_id AND c.round = r.round
                     WHERE r.match_id = ?1",
                )?;
                let rows = stmt.query_map(params![match_id], |r| {
                    Ok((r.get::<_, u32>(0)?, r.get::<_, Option<i16>>(1)?))
                })?;
                for row in rows {
                    let (rd, dmg) = row?;
                    max_existing_round = max_existing_round.max(rd);
                    existing_rounds.insert(rd, dmg);
                }
            }
            for fight in &snapshot.fights {
                let is_new = !existing_rounds.contains_key(&fight.round);
                let is_updated_latest = fight.round == max_existing_round
                    && (full_save
                        || existing_rounds.get(&fight.round).copied().flatten()
                            != fight.observed_damage);
                if is_new || is_updated_latest {
                    v7::upsert_round_row_and_combat(&tx, match_id, fight)?;
                }
            }
            if merged_reconnect {
                v7::merge_match_doc(&tx, match_id, snapshot)?;
            } else if full_save {
                v7::upsert_match_doc(&tx, match_id, snapshot)?;
            }
        }

        if merged_reconnect {
            for decision in &snapshot.decisions {
                let offered_json = serde_json::to_string(&decision.offered)?;
                let chosen_json = serde_json::to_string(&decision.chosen)?;
                let exists: bool = tx
                    .query_row(
                        "SELECT EXISTS(
                            SELECT 1 FROM match_decisions
                            WHERE match_id = ?1 AND turn = ?2 AND kind = ?3 AND chosen_json = ?4
                        )",
                        params![
                            match_id,
                            decision.turn,
                            decision.kind.as_db_str().as_ref(),
                            chosen_json,
                        ],
                        |row| row.get(0),
                    )
                    .unwrap_or(false);
                if !exists {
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
            for modifier in &snapshot.modifiers {
                let side = match modifier.side {
                    CombatSide::Friendly => "friendly",
                    CombatSide::Opposing => "opposing",
                };
                let exists: bool = tx
                    .query_row(
                        "SELECT EXISTS(
                            SELECT 1 FROM match_modifiers
                            WHERE match_id = ?1 AND side = ?2 AND kind = ?3 AND card_id = ?4
                        )",
                        params![match_id, side, modifier.kind.as_db_str(), modifier.card_id],
                        |row| row.get(0),
                    )
                    .unwrap_or(false);
                if !exists {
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
        } else {
            tx.execute(
                "DELETE FROM match_decisions WHERE match_id = ?1",
                params![match_id],
            )?;
            for decision in &snapshot.decisions {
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

            tx.execute(
                "DELETE FROM match_modifiers WHERE match_id = ?1",
                params![match_id],
            )?;
            for modifier in &snapshot.modifiers {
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

        v7::recompute_match_rollups(&tx, match_id)?;
        tx.commit()?;
        Ok(match_id)
    }

    pub fn load_decisions(&self, match_id: i64) -> Result<Vec<MatchDecision>> {
        let mut stmt = self.connection.prepare(
            "SELECT turn, kind, currency, offered_json, chosen_json
             FROM match_decisions WHERE match_id = ?1 ORDER BY turn ASC, id ASC",
        )?;
        let rows = stmt.query_map(params![match_id], |row| {
            Ok((
                row.get::<_, u8>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (turn, kind, currency, offered_json, chosen_json) = row?;
            let offered: Vec<DecisionOption> =
                serde_json::from_str(&offered_json).context("decode match_decisions.offered")?;
            let chosen: Vec<String> =
                serde_json::from_str(&chosen_json).context("decode match_decisions.chosen")?;
            out.push(MatchDecision {
                turn,
                kind: DecisionKind::from_db_str(&kind),
                currency: CurrencyKind::from_db_str(&currency),
                offered,
                chosen,
            });
        }
        Ok(out)
    }

    pub fn load_modifiers(&self, match_id: i64) -> Result<Vec<MatchModifier>> {
        let mut stmt = self.connection.prepare(
            "SELECT side, kind, card_id, acquired_turn
             FROM match_modifiers WHERE match_id = ?1 ORDER BY acquired_turn ASC, id ASC",
        )?;
        let rows = stmt.query_map(params![match_id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, u8>(3)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (side, kind, card_id, acquired_turn) = row?;
            let Some(kind) = ModifierKind::from_db_str(&kind) else {
                continue;
            };
            let side = if side == "opposing" {
                CombatSide::Opposing
            } else {
                CombatSide::Friendly
            };
            out.push(MatchModifier {
                side,
                kind,
                card_id,
                acquired_turn,
            });
        }
        Ok(out)
    }

    /// Inserts a new `card_revisions` row only when `name`, `tier`, `attack`, `health`,
    /// or `text_hash` actually differs from the most recent stored revision at or before
    /// `rev.first_seen_build`. Returns `true` if a new revision was inserted/updated.
    pub fn upsert_card_revision(&self, rev: &CardRevision) -> Result<bool> {
        struct ExistingRevision {
            name: String,
            tier: Option<u8>,
            attack: Option<i32>,
            health: Option<i32>,
            text_hash: String,
        }
        let existing = self
            .connection
            .query_row(
                "SELECT name, tier, attack, health, text_hash
                 FROM card_revisions
                 WHERE card_id = ?1 AND first_seen_build <= ?2
                 ORDER BY first_seen_build DESC
                 LIMIT 1",
                params![rev.card_id, rev.first_seen_build],
                |row| {
                    Ok(ExistingRevision {
                        name: row.get(0)?,
                        tier: row.get(1)?,
                        attack: row.get(2)?,
                        health: row.get(3)?,
                        text_hash: row.get(4)?,
                    })
                },
            )
            .optional()?;

        if let Some(prev) = existing
            && prev.name == rev.name
            && prev.tier == rev.tier
            && prev.attack == rev.attack
            && prev.health == rev.health
            && prev.text_hash == rev.text_hash
        {
            return Ok(false);
        }

        self.connection.execute(
            "INSERT INTO card_revisions
             (card_id, first_seen_build, name, tier, attack, health, text_hash, rules_text)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(card_id, first_seen_build) DO UPDATE SET
               name = excluded.name,
               tier = excluded.tier,
               attack = excluded.attack,
               health = excluded.health,
               text_hash = excluded.text_hash,
               rules_text = excluded.rules_text",
            params![
                rev.card_id,
                rev.first_seen_build,
                rev.name,
                rev.tier,
                rev.attack,
                rev.health,
                rev.text_hash,
                rev.rules_text,
            ],
        )?;
        Ok(true)
    }

    /// Resolves the card revision active at `hs_build` (the newest revision with `first_seen_build <= hs_build`).
    pub fn card_revision_at(&self, card_id: &str, hs_build: u32) -> Result<Option<CardRevision>> {
        self.connection
            .query_row(
                "SELECT card_id, first_seen_build, name, tier, attack, health, text_hash, rules_text
                 FROM card_revisions
                 WHERE card_id = ?1 AND first_seen_build <= ?2
                 ORDER BY first_seen_build DESC
                 LIMIT 1",
                params![card_id, hs_build],
                |row| {
                    Ok(CardRevision {
                        card_id: row.get(0)?,
                        first_seen_build: row.get(1)?,
                        name: row.get(2)?,
                        tier: row.get(3)?,
                        attack: row.get(4)?,
                        health: row.get(5)?,
                        text_hash: row.get(6)?,
                        rules_text: row.get(7)?,
                    })
                },
            )
            .optional()
            .context("lookup card revision")
    }

    pub fn upsert_card_patch_def(&self, card: CardPatchDef<'_>) -> Result<()> {
        self.connection.execute(
            "INSERT INTO card_patch_defs
             (patch_version, card_id, name, tier, tribe, base_attack, base_health, rules_text)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(patch_version, card_id) DO UPDATE SET
               name=excluded.name, tier=excluded.tier, tribe=excluded.tribe,
               base_attack=excluded.base_attack, base_health=excluded.base_health,
               rules_text=excluded.rules_text",
            params![
                card.patch_version,
                card.card_id,
                card.name,
                card.tier,
                card.tribe,
                card.base_attack,
                card.base_health,
                card.rules_text,
            ],
        )?;
        Ok(())
    }

    pub fn save_replay(&self, match_id: i64, turns_blob: &[u8]) -> Result<()> {
        self.connection.execute(
            "INSERT INTO match_replays(match_id, turns_blob) VALUES (?1, ?2)
             ON CONFLICT(match_id) DO UPDATE SET turns_blob=excluded.turns_blob",
            params![match_id, turns_blob],
        )?;
        Ok(())
    }

    pub fn load_replay(&self, match_id: i64) -> Result<Option<Vec<u8>>> {
        let mut statement = self
            .connection
            .prepare("SELECT turns_blob FROM match_replays WHERE match_id = ?1")?;
        let mut rows = statement.query(params![match_id])?;
        let Some(row) = rows.next()? else {
            return Ok(None);
        };
        Ok(Some(row.get(0)?))
    }

    /// Inserts or updates simulated combat odds for `(match_id, odds.round)`.
    pub fn save_round_odds(&self, match_id: i64, odds: &RoundOddsRow) -> Result<()> {
        let tx = self.connection.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO match_round_odds (
                 match_id, round, win_pct, tie_pct, loss_pct, lethal_pct, death_pct,
                 avg_dmg_dealt, avg_dmg_taken, pre_combat, partial_effects, omitted_summary,
                 first_attacker_win_pct, second_attacker_win_pct
             )
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)
             ON CONFLICT(match_id, round) DO UPDATE SET
                 win_pct = excluded.win_pct,
                 tie_pct = excluded.tie_pct,
                 loss_pct = excluded.loss_pct,
                 lethal_pct = excluded.lethal_pct,
                 death_pct = excluded.death_pct,
                 avg_dmg_dealt = excluded.avg_dmg_dealt,
                 avg_dmg_taken = excluded.avg_dmg_taken,
                 pre_combat = excluded.pre_combat,
                 partial_effects = excluded.partial_effects,
                 omitted_summary = excluded.omitted_summary,
                 first_attacker_win_pct = excluded.first_attacker_win_pct,
                 second_attacker_win_pct = excluded.second_attacker_win_pct",
            params![
                match_id,
                odds.round,
                f64::from(odds.win_pct),
                f64::from(odds.tie_pct),
                f64::from(odds.loss_pct),
                f64::from(odds.lethal_pct),
                f64::from(odds.death_pct),
                f64::from(odds.avg_dmg_dealt),
                f64::from(odds.avg_dmg_taken),
                i32::from(odds.pre_combat),
                odds.partial_effects,
                odds.omitted_summary,
                odds.first_attacker_win_pct.map(f64::from),
                odds.second_attacker_win_pct.map(f64::from),
            ],
        )?;
        v7::recompute_match_rollups(&tx, match_id)?;
        tx.commit()?;
        Ok(())
    }

    /// Loads stored per-round simulated combat odds for a match ordered ascending by round.
    pub fn load_round_odds(&self, match_id: i64) -> Result<Vec<RoundOddsRow>> {
        let mut stmt = self.connection.prepare(
            "SELECT round, win_pct, tie_pct, loss_pct, lethal_pct, death_pct,
                    avg_dmg_dealt, avg_dmg_taken, pre_combat, partial_effects, omitted_summary,
                    first_attacker_win_pct, second_attacker_win_pct
             FROM match_round_odds WHERE match_id = ?1 ORDER BY round ASC",
        )?;
        let rows = stmt
            .query_map(params![match_id], |row| {
                Ok(RoundOddsRow {
                    round: row.get(0)?,
                    win_pct: row.get::<_, f64>(1)? as f32,
                    tie_pct: row.get::<_, f64>(2)? as f32,
                    loss_pct: row.get::<_, f64>(3)? as f32,
                    lethal_pct: row.get::<_, f64>(4)? as f32,
                    death_pct: row.get::<_, f64>(5)? as f32,
                    avg_dmg_dealt: row.get::<_, f64>(6)? as f32,
                    avg_dmg_taken: row.get::<_, f64>(7)? as f32,
                    pre_combat: row.get::<_, i64>(8)? != 0,
                    partial_effects: row.get(9)?,
                    omitted_summary: row.get(10)?,
                    first_attacker_win_pct: row.get::<_, Option<f64>>(11)?.map(|v| v as f32),
                    second_attacker_win_pct: row.get::<_, Option<f64>>(12)?.map(|v| v as f32),
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Inserts or updates a compact post-match positioning audit row for `(match_id, audit.round)`.
    pub fn save_round_order_audit(&self, match_id: i64, audit: &RoundOrderAuditRow) -> Result<()> {
        let tx = self.connection.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO round_order_audits (
                 match_id, round, played_order, best_order,
                 played_win_pct, best_win_pct, played_death_pct, best_death_pct,
                 played_avg_dmg_taken, best_avg_dmg_taken, played_rank, unique_perms
             )
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
             ON CONFLICT(match_id, round) DO UPDATE SET
                 played_order = excluded.played_order,
                 best_order = excluded.best_order,
                 played_win_pct = excluded.played_win_pct,
                 best_win_pct = excluded.best_win_pct,
                 played_death_pct = excluded.played_death_pct,
                 best_death_pct = excluded.best_death_pct,
                 played_avg_dmg_taken = excluded.played_avg_dmg_taken,
                 best_avg_dmg_taken = excluded.best_avg_dmg_taken,
                 played_rank = excluded.played_rank,
                 unique_perms = excluded.unique_perms",
            params![
                match_id,
                audit.round,
                audit.played_order.as_slice(),
                audit.best_order.as_slice(),
                f64::from(audit.played_win_pct),
                f64::from(audit.best_win_pct),
                f64::from(audit.played_death_pct),
                f64::from(audit.best_death_pct),
                f64::from(audit.played_avg_dmg_taken),
                f64::from(audit.best_avg_dmg_taken),
                audit.played_rank,
                audit.unique_perms,
            ],
        )?;
        v7::recompute_match_rollups(&tx, match_id)?;
        tx.commit()?;
        Ok(())
    }

    /// Loads stored per-round positioning audit rows for a match ordered ascending by round.
    pub fn load_round_order_audits(&self, match_id: i64) -> Result<Vec<RoundOrderAuditRow>> {
        let mut stmt = self.connection.prepare(
            "SELECT round, played_order, best_order,
                    played_win_pct, best_win_pct, played_death_pct, best_death_pct,
                    played_avg_dmg_taken, best_avg_dmg_taken, played_rank, unique_perms
             FROM round_order_audits WHERE match_id = ?1 ORDER BY round ASC",
        )?;
        let rows = stmt
            .query_map(params![match_id], |row| {
                Ok(RoundOrderAuditRow {
                    round: row.get(0)?,
                    played_order: row.get(1)?,
                    best_order: row.get(2)?,
                    played_win_pct: row.get::<_, f64>(3)? as f32,
                    best_win_pct: row.get::<_, f64>(4)? as f32,
                    played_death_pct: row.get::<_, f64>(5)? as f32,
                    best_death_pct: row.get::<_, f64>(6)? as f32,
                    played_avg_dmg_taken: row.get::<_, f64>(7)? as f32,
                    best_avg_dmg_taken: row.get::<_, f64>(8)? as f32,
                    played_rank: row.get(9)?,
                    unique_perms: row.get(10)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub fn latest(&self, limit: u32) -> Result<Vec<MatchSummary>> {
        let mut query = self.connection.prepare(
            "
            SELECT id, imported_at, session, match_number, mode, rounds, hero_card, placement,
                   hs_build, season_tag, active_mechanic
            FROM matches
            ORDER BY imported_at DESC, id DESC LIMIT ?1
        ",
        )?;
        let matches = query
            .query_map(params![limit], Self::match_summary_from_row)?
            .collect::<rusqlite::Result<_>>()?;
        Ok(matches)
    }

    /// Loads up to `limit` most recent matches with full snapshot, decisions, modifiers, round odds, and order audits (read-only).
    pub fn load_full_matches(&self, limit: u32) -> Result<Vec<StoredMatch>> {
        let mut query = self.connection.prepare(
            "
            SELECT id, imported_at, session, match_number, mode, rounds, hero_card, placement,
                   hs_build, season_tag, active_mechanic, snapshot
            FROM matches
            ORDER BY imported_at DESC, id DESC LIMIT ?1
        ",
        )?;
        let rows = query
            .query_map(params![limit], |row| {
                Ok((
                    Self::match_summary_from_row(row)?,
                    row.get::<_, String>(11)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        let mut full = Vec::with_capacity(rows.len());
        for (summary, document) in rows {
            let snapshot = if !document.trim().is_empty() {
                let mut snap: Snapshot =
                    serde_json::from_str(&document).context("decode saved match snapshot")?;
                strip_snapshot_logged_entities(&mut snap);
                snap
            } else {
                self.load(summary.id)?
            };
            let decisions = self.load_decisions(summary.id)?;
            let modifiers = self.load_modifiers(summary.id)?;
            let round_odds = self.load_round_odds(summary.id)?;
            let order_audits = self.load_round_order_audits(summary.id)?;
            full.push(StoredMatch {
                summary,
                snapshot,
                decisions,
                modifiers,
                round_odds,
                order_audits,
            });
        }
        Ok(full)
    }

    fn match_summary_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<MatchSummary> {
        Ok(MatchSummary {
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
        })
    }

    pub fn load(&self, id: i64) -> Result<Snapshot> {
        let doc_row: Option<(i32, Vec<u8>)> = self
            .connection
            .query_row(
                "SELECT codec, payload FROM match_docs WHERE match_id = ?1",
                params![id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        if let Some((codec, payload)) = doc_row {
            let mut snapshot: Snapshot = v7::decompress_json(codec, &payload)?;
            if snapshot.fights.is_empty() {
                snapshot.fights = self.load_combats(id, None)?;
            }
            strip_snapshot_logged_entities(&mut snapshot);
            return Ok(snapshot);
        }

        let document: String = self.connection.query_row(
            "SELECT snapshot FROM matches WHERE id = ?1",
            params![id],
            |row| row.get(0),
        )?;
        let mut snapshot: Snapshot = if document.trim().is_empty() {
            bail!("match {id} has neither match_docs nor snapshot JSON");
        } else {
            serde_json::from_str(&document).context("decode saved match snapshot")?
        };
        if snapshot.fights.is_empty() {
            snapshot.fights = self.load_combats(id, None)?;
        }
        strip_snapshot_logged_entities(&mut snapshot);
        Ok(snapshot)
    }

    pub fn totals(&self) -> Result<HistoryTotals> {
        Ok(self.connection.query_row("
            SELECT COUNT(*), COUNT(placement), COUNT(CASE WHEN placement = 1 THEN 1 END),
                COUNT(CASE WHEN placement <= CASE WHEN mode LIKE '%DUO%' THEN 2 ELSE 4 END THEN 1 END)
            FROM matches
        ", [], |row| Ok(HistoryTotals {
            games: row.get(0)?, known_placements: row.get(1)?, first_places: row.get(2)?, top_half: row.get(3)?,
        }))?)
    }
}

fn session_key_for_source(source: &Path) -> Result<String> {
    let source = source
        .canonicalize()
        .unwrap_or_else(|_| source.to_path_buf());
    let parent = source.parent().context("log session folder missing")?;
    if parent
        .file_name()
        .is_some_and(|name| name.to_string_lossy().starts_with("Hearthstone_"))
    {
        return Ok(parent.to_string_lossy().into_owned());
    }
    let created = source
        .metadata()
        .and_then(|metadata| metadata.created())
        .ok()
        .and_then(|time| time.duration_since(std::time::SystemTime::UNIX_EPOCH).ok());
    Ok(format!("{}::{created:?}", source.to_string_lossy()))
}

pub(crate) fn extract_final_board_and_mods(
    snapshot: &Snapshot,
) -> (Vec<v7::DisplayMinion>, Vec<String>) {
    let final_raw = if !snapshot.friendly.is_empty() {
        snapshot.friendly.as_slice()
    } else {
        snapshot
            .fights
            .last()
            .map(|f| f.friendly.as_slice())
            .unwrap_or(&[])
    };
    let final_board = v7::minions_to_display_board(final_raw);
    let mut seen_mods = HashSet::new();
    let mut friendly_mods: Vec<String> = snapshot
        .modifiers
        .iter()
        .filter(|m| m.side == CombatSide::Friendly)
        .filter(|m| !v7::is_placeholder_modifier_id(&m.card_id))
        .filter(|m| seen_mods.insert(m.card_id.clone()))
        .map(|m| m.card_id.clone())
        .collect();
    for decision in &snapshot.decisions {
        if !matches!(
            decision.kind,
            DecisionKind::TimewarpMinor | DecisionKind::TimewarpMajor
        ) {
            continue;
        }
        for card_id in &decision.chosen {
            if !card_id.is_empty()
                && !v7::is_placeholder_modifier_id(card_id)
                && seen_mods.insert(card_id.clone())
            {
                friendly_mods.push(card_id.clone());
            }
        }
    }
    (final_board, friendly_mods)
}

fn side_has_logged_entities(side: &SideSnapshot) -> bool {
    !side.logged_entities.is_empty()
}

fn strip_side_logged_entities(side: &mut SideSnapshot) -> bool {
    if side.logged_entities.is_empty() {
        return false;
    }
    side.logged_entities.clear();
    side.logged_entities.shrink_to_fit();
    true
}

pub(crate) fn strip_combat_logged_entities(fight: &mut Combat) -> bool {
    let mut stripped = false;
    if let Some(cs_arc) = fight.snapshot.as_mut()
        && (side_has_logged_entities(&cs_arc.friendly)
            || side_has_logged_entities(&cs_arc.opposing))
    {
        let cs = Arc::make_mut(cs_arc);
        stripped |= strip_side_logged_entities(&mut cs.friendly);
        stripped |= strip_side_logged_entities(&mut cs.opposing);
    }
    if let Some(start_arc) = fight.start.as_mut()
        && start_arc.snapshot.as_ref().is_some_and(|cs| {
            side_has_logged_entities(&cs.friendly) || side_has_logged_entities(&cs.opposing)
        })
    {
        let start = Arc::make_mut(start_arc);
        if let Some(cs_arc) = start.snapshot.as_mut() {
            let cs = Arc::make_mut(cs_arc);
            stripped |= strip_side_logged_entities(&mut cs.friendly);
            stripped |= strip_side_logged_entities(&mut cs.opposing);
        }
    }
    stripped
}

pub(crate) fn strip_snapshot_logged_entities(snapshot: &mut Snapshot) -> bool {
    let mut stripped = false;
    for fight in &mut snapshot.fights {
        stripped |= strip_combat_logged_entities(fight);
    }
    if let Some(tm) = snapshot.teammate.as_mut()
        && let Some(side) = tm.snapshot.as_mut()
    {
        stripped |= strip_side_logged_entities(side);
    }
    stripped
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn temp_db_path(name: &str) -> PathBuf {
        let mut p = std::env::temp_dir();
        p.push(format!(
            "bg_storage_test_{name}_{}.sqlite3",
            std::process::id()
        ));
        let _ = fs::remove_file(&p);
        let _ = fs::remove_file(p.with_extension("sqlite3-wal"));
        let _ = fs::remove_file(p.with_extension("sqlite3-shm"));
        p
    }

    #[test]
    fn card_revisions_inserts_only_on_diff_and_resolves_historical_build() -> Result<()> {
        let path = temp_db_path("card_revisions");
        let store = Store::open(&path)?;

        let v1 = CardRevision::new(
            "BG30_MagicItem_998",
            236001,
            "Bob-blehead",
            None,
            None,
            None,
            "The Tavern no longer offers cards from Tier 1 or Tier 2.",
        );
        assert!(store.upsert_card_revision(&v1)?);

        // Newer build with identical text/stats should NOT create a duplicate revision row.
        let v1_same_in_next_patch = CardRevision::new(
            "BG30_MagicItem_998",
            236500,
            "Bob-blehead",
            None,
            None,
            None,
            "The Tavern no longer offers cards from Tier 1 or Tier 2.",
        );
        assert!(!store.upsert_card_revision(&v1_same_in_next_patch)?);

        // Actual text change in build 237001 inserts a new revision row.
        let v2 = CardRevision::new(
            "BG30_MagicItem_998",
            237001,
            "Bob-blehead",
            None,
            None,
            None,
            "The Tavern no longer offers cards from Tier 1, 2, or 3.",
        );
        assert!(store.upsert_card_revision(&v2)?);

        let at_bg36 = store
            .card_revision_at("BG30_MagicItem_998", 236500)?
            .expect("revision at 236500");
        assert_eq!(at_bg36.first_seen_build, 236001);
        assert_eq!(at_bg36.rules_text, v1.rules_text);

        let at_bg37 = store
            .card_revision_at("BG30_MagicItem_998", 237100)?
            .expect("revision at 237100");
        assert_eq!(at_bg37.first_seen_build, 237001);
        assert_eq!(at_bg37.rules_text, v2.rules_text);

        drop(store);
        let _ = fs::remove_file(&path);
        Ok(())
    }

    #[test]
    fn schema_v2_migrates_to_v3_and_persists_decisions_and_modifiers() -> Result<()> {
        let path = temp_db_path("v2_to_v3");
        {
            let conn = Connection::open(&path)?;
            conn.execute_batch(
                "
                CREATE TABLE matches (
                    id INTEGER PRIMARY KEY,
                    session TEXT NOT NULL,
                    match_number INTEGER NOT NULL CHECK (match_number > 0),
                    imported_at INTEGER NOT NULL DEFAULT (unixepoch()),
                    mode TEXT NOT NULL,
                    rounds INTEGER NOT NULL,
                    hero_card TEXT,
                    placement INTEGER,
                    snapshot TEXT NOT NULL,
                    UNIQUE(session, match_number)
                );
                CREATE TABLE match_replays (
                    match_id INTEGER PRIMARY KEY REFERENCES matches(id) ON DELETE CASCADE,
                    turns_blob BLOB NOT NULL
                );
                CREATE TABLE card_patch_defs (
                    patch_version TEXT NOT NULL,
                    card_id TEXT NOT NULL,
                    name TEXT NOT NULL,
                    tier INTEGER,
                    tribe TEXT,
                    base_attack INTEGER,
                    base_health INTEGER,
                    rules_text TEXT,
                    PRIMARY KEY (patch_version, card_id)
                );
                PRAGMA user_version = 2;
                ",
            )?;
        }

        let store = Store::open(&path)?;
        let snapshot = Snapshot {
            match_number: 1,
            mode: "GT_BATTLEGROUNDS".into(),
            phase: Phase::GameOver,
            round: 12,
            local_seat: Some(1),
            local_hero: Some("TB_BaconShop_HERO_18".into()),
            teammate: None,
            observed_placement: Some(1),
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
            scaling: BTreeMap::new(),
            hs_build: 237001,
            season_tag: "BG37".into(),
            active_mechanic: "timewarps".into(),
            decisions: vec![MatchDecision {
                turn: 5,
                kind: DecisionKind::TimewarpMinor,
                currency: CurrencyKind::Chronum,
                offered: vec![
                    DecisionOption {
                        card_id: "BG34_Giant_001".into(),
                        cost: Some(1),
                        is_golden: false,
                    },
                    DecisionOption {
                        card_id: "BG34_Giant_002".into(),
                        cost: Some(1),
                        is_golden: false,
                    },
                ],
                chosen: vec!["BG34_Giant_001".into(), "BG34_Giant_002".into()],
            }],
            modifiers: vec![MatchModifier {
                side: CombatSide::Friendly,
                kind: ModifierKind::TimewarpPassive,
                card_id: "BG34_Giant_001".into(),
                acquired_turn: 5,
            }],
            active_tribes: Vec::new(),
            tier7_active: false,
            visual_phase: None,
            game_seed: None,
        };

        let log_path = PathBuf::from("Hearthstone_2026_11_25/Power.log");
        let match_id = store.save(&log_path, &snapshot)?;

        let summaries = store.latest(5)?;
        assert_eq!(summaries.len(), 1);
        assert_eq!(summaries[0].hs_build, 237001);
        assert_eq!(summaries[0].season_tag, "BG37");
        assert_eq!(summaries[0].active_mechanic, "timewarps");

        let decisions = store.load_decisions(match_id)?;
        assert_eq!(decisions, snapshot.decisions);

        let modifiers = store.load_modifiers(match_id)?;
        assert_eq!(modifiers, snapshot.modifiers);

        drop(store);
        let _ = fs::remove_file(&path);
        Ok(())
    }

    #[test]
    fn schema_v3_migrates_to_v4_and_persists_in_progress_round_odds_and_full_matches() -> Result<()>
    {
        let path = temp_db_path("v3_to_v4");
        {
            let conn = Connection::open(&path)?;
            conn.execute_batch(&format!(
                "
                CREATE TABLE matches (
                    id INTEGER PRIMARY KEY,
                    session TEXT NOT NULL,
                    match_number INTEGER NOT NULL CHECK (match_number > 0),
                    imported_at INTEGER NOT NULL DEFAULT (unixepoch()),
                    mode TEXT NOT NULL,
                    rounds INTEGER NOT NULL,
                    hero_card TEXT,
                    placement INTEGER,
                    hs_build INTEGER NOT NULL DEFAULT 0,
                    season_tag TEXT NOT NULL DEFAULT '',
                    active_mechanic TEXT NOT NULL DEFAULT '',
                    snapshot TEXT NOT NULL,
                    UNIQUE(session, match_number)
                );
                CREATE TABLE match_replays (
                    match_id INTEGER PRIMARY KEY REFERENCES matches(id) ON DELETE CASCADE,
                    turns_blob BLOB NOT NULL
                );
                CREATE TABLE card_patch_defs (
                    patch_version TEXT NOT NULL,
                    card_id TEXT NOT NULL,
                    name TEXT NOT NULL,
                    tier INTEGER,
                    tribe TEXT,
                    base_attack INTEGER,
                    base_health INTEGER,
                    rules_text TEXT,
                    PRIMARY KEY (patch_version, card_id)
                );
                {SCHEMA_V3_DECISIONS_TABLES}
                PRAGMA user_version = 3;
                "
            ))?;
        }

        let store = Store::open(&path)?;
        let version: u32 = store
            .connection
            .pragma_query_value(None, "user_version", |row| row.get(0))?;
        assert_eq!(version, 7);

        let mut snapshot = Snapshot {
            match_number: 2,
            mode: "GT_BATTLEGROUNDS".into(),
            phase: Phase::Combat,
            round: 4,
            local_seat: Some(1),
            local_hero: Some("TB_BaconShop_HERO_18".into()),
            teammate: None,
            observed_placement: None,
            next_opponent_seat: Some(2),
            reported_timeout_seconds: None,
            recruit_timer: None,
            phase_clock_ms: None,
            friendly: Vec::new(),
            lobby_heroes: Vec::new(),
            fights: Vec::new(),
            triples: Vec::new(),
            upgrades: Vec::new(),
            actions: Vec::new(),
            scaling: BTreeMap::new(),
            hs_build: 237001,
            season_tag: "BG37".into(),
            active_mechanic: "anomalies".into(),
            decisions: Vec::new(),
            modifiers: Vec::new(),
            active_tribes: vec!["BEAST".into(), "DEMON".into()],
            tier7_active: true,
            visual_phase: None,
            game_seed: None,
        };

        let log_path = PathBuf::from("Hearthstone_2026_11_25/Power.log");
        let match_id = store.save_in_progress(&log_path, &snapshot)?;

        let r4_pre = RoundOddsRow {
            round: 4,
            win_pct: 61.5,
            tie_pct: 12.5,
            loss_pct: 26.0,
            lethal_pct: 18.0,
            death_pct: 0.0,
            avg_dmg_dealt: 7.4,
            avg_dmg_taken: 3.1,
            pre_combat: true,
            partial_effects: 1,
            omitted_summary: "Opponent unrevealed secret".into(),
            first_attacker_win_pct: Some(68.0),
            second_attacker_win_pct: Some(55.0),
        };
        store.save_round_odds(match_id, &r4_pre)?;

        // Upserting the same round replaces existing odds rather than duplicating.
        let r4_updated = RoundOddsRow {
            pre_combat: false,
            win_pct: 64.0,
            loss_pct: 23.5,
            partial_effects: 0,
            omitted_summary: String::new(),
            first_attacker_win_pct: None,
            second_attacker_win_pct: None,
            ..r4_pre.clone()
        };
        store.save_round_odds(match_id, &r4_updated)?;

        snapshot.phase = Phase::GameOver;
        snapshot.round = 10;
        snapshot.observed_placement = Some(1);
        let completed_id = store.save(&log_path, &snapshot)?;
        assert_eq!(completed_id, match_id);

        let odds = store.load_round_odds(match_id)?;
        assert_eq!(odds, vec![r4_updated.clone()]);

        let latest = store.latest(5)?;
        assert_eq!(latest.len(), 1);
        assert_eq!(latest[0].session, "Hearthstone_2026_11_25");
        assert_eq!(latest[0].match_number, 2);

        let loaded = store.load_full_matches(10)?;
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].summary.id, match_id);
        assert_eq!(loaded[0].summary.session, "Hearthstone_2026_11_25");
        assert_eq!(loaded[0].summary.match_number, 2);
        assert_eq!(loaded[0].summary.observed_placement, Some(1));
        assert_eq!(loaded[0].snapshot.active_tribes, vec!["BEAST", "DEMON"]);
        assert!(loaded[0].snapshot.tier7_active);
        assert_eq!(loaded[0].round_odds, vec![r4_updated]);

        drop(store);
        let _ = fs::remove_file(&path);
        Ok(())
    }

    #[test]
    fn schema_v4_migrates_to_v5_and_persists_partial_round_odds_fields() -> Result<()> {
        let path = temp_db_path("v4_to_v5");
        {
            let conn = Connection::open(&path)?;
            conn.execute_batch(&format!(
                "
                CREATE TABLE matches (
                    id INTEGER PRIMARY KEY,
                    session TEXT NOT NULL,
                    match_number INTEGER NOT NULL CHECK (match_number > 0),
                    imported_at INTEGER NOT NULL DEFAULT (unixepoch()),
                    mode TEXT NOT NULL,
                    rounds INTEGER NOT NULL,
                    hero_card TEXT,
                    placement INTEGER,
                    hs_build INTEGER NOT NULL DEFAULT 0,
                    season_tag TEXT NOT NULL DEFAULT '',
                    active_mechanic TEXT NOT NULL DEFAULT '',
                    snapshot TEXT NOT NULL,
                    UNIQUE(session, match_number)
                );
                CREATE TABLE match_replays (
                    match_id INTEGER PRIMARY KEY REFERENCES matches(id) ON DELETE CASCADE,
                    turns_blob BLOB NOT NULL
                );
                CREATE TABLE card_patch_defs (
                    patch_version TEXT NOT NULL,
                    card_id TEXT NOT NULL,
                    name TEXT NOT NULL,
                    tier INTEGER,
                    tribe TEXT,
                    base_attack INTEGER,
                    base_health INTEGER,
                    rules_text TEXT,
                    PRIMARY KEY (patch_version, card_id)
                );
                {SCHEMA_V3_DECISIONS_TABLES}
                {SCHEMA_V4_ROUND_ODDS_TABLE}
                PRAGMA user_version = 4;
                "
            ))?;
        }

        let store = Store::open(&path)?;
        let version: u32 = store
            .connection
            .pragma_query_value(None, "user_version", |row| row.get(0))?;
        assert_eq!(version, 7);

        let snapshot = Snapshot {
            match_number: 7,
            mode: "GT_BATTLEGROUNDS".into(),
            phase: Phase::GameOver,
            round: 9,
            local_seat: Some(1),
            local_hero: Some("BG26_HERO_104_SKIN_A".into()),
            teammate: None,
            observed_placement: Some(2),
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
            scaling: BTreeMap::new(),
            hs_build: 237001,
            season_tag: "BG37".into(),
            active_mechanic: "trinkets".into(),
            decisions: Vec::new(),
            modifiers: Vec::new(),
            active_tribes: Vec::new(),
            tier7_active: false,
            visual_phase: None,
            game_seed: None,
        };

        let log_path = PathBuf::from("Hearthstone_2026_11_26/Power.log");
        let match_id = store.save(&log_path, &snapshot)?;
        let row = RoundOddsRow {
            round: 3,
            win_pct: 48.0,
            tie_pct: 10.0,
            loss_pct: 42.0,
            lethal_pct: 0.0,
            death_pct: 5.5,
            avg_dmg_dealt: 4.2,
            avg_dmg_taken: 4.9,
            pre_combat: true,
            partial_effects: 2,
            omitted_summary: "Opponent unrevealed hand card; Heroic Broodmother".into(),
            first_attacker_win_pct: Some(54.2),
            second_attacker_win_pct: Some(41.8),
        };
        store.save_round_odds(match_id, &row)?;

        let loaded_odds = store.load_round_odds(match_id)?;
        assert_eq!(loaded_odds, vec![row.clone()]);

        let loaded = store.load_full_matches(5)?;
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].summary.session, "Hearthstone_2026_11_26");
        assert_eq!(loaded[0].summary.match_number, 7);
        assert_eq!(loaded[0].round_odds, vec![row]);

        drop(store);
        let _ = fs::remove_file(&path);
        Ok(())
    }

    #[test]
    fn round_odds_coinflip_and_order_audit_roundtrip() -> Result<()> {
        let path = temp_db_path("v6_roundtrip");
        let store = Store::open(&path)?;
        let version: u32 = store
            .connection
            .pragma_query_value(None, "user_version", |row| row.get(0))?;
        assert_eq!(version, 7);

        let snapshot = Snapshot {
            match_number: 4,
            mode: "GT_BATTLEGROUNDS".into(),
            phase: Phase::GameOver,
            round: 11,
            local_seat: Some(1),
            local_hero: Some("TB_BaconShop_HERO_41".into()),
            teammate: None,
            observed_placement: Some(1),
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
            scaling: BTreeMap::new(),
            hs_build: 237001,
            season_tag: "BG37".into(),
            active_mechanic: "trinkets".into(),
            decisions: Vec::new(),
            modifiers: Vec::new(),
            active_tribes: Vec::new(),
            tier7_active: false,
            visual_phase: None,
            game_seed: None,
        };

        let log_path = PathBuf::from("Hearthstone_2026_11_26/Power.log");
        let match_id = store.save(&log_path, &snapshot)?;

        let odds = RoundOddsRow {
            round: 9,
            win_pct: 60.8,
            tie_pct: 9.0,
            loss_pct: 30.2,
            lethal_pct: 12.5,
            death_pct: 2.1,
            avg_dmg_dealt: 8.6,
            avg_dmg_taken: 4.4,
            pre_combat: true,
            partial_effects: 0,
            omitted_summary: String::new(),
            first_attacker_win_pct: Some(72.4),
            second_attacker_win_pct: Some(49.1),
        };
        store.save_round_odds(match_id, &odds)?;

        let initial_audit = RoundOrderAuditRow {
            round: 9,
            played_order: vec![0, 1, 2, 3, 4],
            best_order: vec![2, 0, 1, 4, 3],
            played_win_pct: 60.8,
            best_win_pct: 71.2,
            played_death_pct: 2.1,
            best_death_pct: 0.4,
            played_avg_dmg_taken: 4.4,
            best_avg_dmg_taken: 2.1,
            played_rank: 14,
            unique_perms: 120,
        };
        store.save_round_order_audit(match_id, &initial_audit)?;

        // Upsert replaces the same `(match_id, round)` row cleanly.
        let updated_audit = RoundOrderAuditRow {
            best_win_pct: 72.5,
            played_rank: 11,
            ..initial_audit
        };
        store.save_round_order_audit(match_id, &updated_audit)?;

        assert_eq!(store.load_round_odds(match_id)?, vec![odds.clone()]);
        assert_eq!(
            store.load_round_order_audits(match_id)?,
            vec![updated_audit.clone()]
        );

        let loaded = store.load_full_matches(5)?;
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].round_odds, vec![odds]);
        assert_eq!(loaded[0].order_audits, vec![updated_audit]);

        drop(store);
        let _ = fs::remove_file(&path);
        Ok(())
    }

    #[test]
    fn schema_v5_migrates_to_v6_preserving_rows_and_enabling_order_audits() -> Result<()> {
        let path = temp_db_path("v5_to_v6");
        let seed_snapshot = Snapshot {
            match_number: 3,
            mode: "GT_BATTLEGROUNDS".into(),
            phase: Phase::GameOver,
            round: 8,
            local_seat: Some(1),
            local_hero: Some("TB_BaconShop_HERO_18".into()),
            teammate: None,
            observed_placement: Some(3),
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
            scaling: BTreeMap::new(),
            hs_build: 236001,
            season_tag: "BG36".into(),
            active_mechanic: "trinkets".into(),
            decisions: Vec::new(),
            modifiers: Vec::new(),
            active_tribes: Vec::new(),
            tier7_active: false,
            visual_phase: None,
            game_seed: None,
        };
        let seed_json = serde_json::to_string(&seed_snapshot)?;

        let existing_match_id: i64;
        {
            let conn = Connection::open(&path)?;
            conn.execute_batch(&format!(
                "
                CREATE TABLE matches (
                    id INTEGER PRIMARY KEY,
                    session TEXT NOT NULL,
                    match_number INTEGER NOT NULL CHECK (match_number > 0),
                    imported_at INTEGER NOT NULL DEFAULT (unixepoch()),
                    mode TEXT NOT NULL,
                    rounds INTEGER NOT NULL,
                    hero_card TEXT,
                    placement INTEGER,
                    hs_build INTEGER NOT NULL DEFAULT 0,
                    season_tag TEXT NOT NULL DEFAULT '',
                    active_mechanic TEXT NOT NULL DEFAULT '',
                    snapshot TEXT NOT NULL,
                    UNIQUE(session, match_number)
                );
                CREATE TABLE match_replays (
                    match_id INTEGER PRIMARY KEY REFERENCES matches(id) ON DELETE CASCADE,
                    turns_blob BLOB NOT NULL
                );
                CREATE TABLE card_patch_defs (
                    patch_version TEXT NOT NULL,
                    card_id TEXT NOT NULL,
                    name TEXT NOT NULL,
                    tier INTEGER,
                    tribe TEXT,
                    base_attack INTEGER,
                    base_health INTEGER,
                    rules_text TEXT,
                    PRIMARY KEY (patch_version, card_id)
                );
                {SCHEMA_V3_DECISIONS_TABLES}
                {SCHEMA_V5_ROUND_ODDS_TABLE}
                PRAGMA user_version = 5;
                "
            ))?;
            conn.execute(
                "INSERT INTO matches (
                     session, match_number, mode, rounds, hero_card, placement,
                     hs_build, season_tag, active_mechanic, snapshot
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![
                    "Hearthstone_2026_11_25",
                    seed_snapshot.match_number,
                    seed_snapshot.mode,
                    seed_snapshot.round,
                    seed_snapshot.local_hero,
                    seed_snapshot.observed_placement,
                    seed_snapshot.hs_build,
                    seed_snapshot.season_tag,
                    seed_snapshot.active_mechanic,
                    seed_json,
                ],
            )?;
            existing_match_id = conn.last_insert_rowid();
            conn.execute(
                "INSERT INTO match_round_odds (
                     match_id, round, win_pct, tie_pct, loss_pct, lethal_pct, death_pct,
                     avg_dmg_dealt, avg_dmg_taken, pre_combat, partial_effects, omitted_summary
                 ) VALUES (?1, 5, 55.0, 10.0, 35.0, 4.0, 0.0, 6.1, 3.2, 1, 0, '')",
                params![existing_match_id],
            )?;
        }

        let store = Store::open(&path)?;
        let version: u32 = store
            .connection
            .pragma_query_value(None, "user_version", |row| row.get(0))?;
        assert_eq!(version, 7);

        let migrated_odds = store.load_round_odds(existing_match_id)?;
        assert_eq!(migrated_odds.len(), 1);
        assert_eq!(migrated_odds[0].round, 5);
        assert_eq!(migrated_odds[0].win_pct, 55.0);
        assert_eq!(migrated_odds[0].first_attacker_win_pct, None);
        assert_eq!(migrated_odds[0].second_attacker_win_pct, None);

        let r6_odds = RoundOddsRow {
            round: 6,
            win_pct: 47.5,
            tie_pct: 8.5,
            loss_pct: 44.0,
            lethal_pct: 0.0,
            death_pct: 3.0,
            avg_dmg_dealt: 4.8,
            avg_dmg_taken: 5.1,
            pre_combat: true,
            partial_effects: 0,
            omitted_summary: String::new(),
            first_attacker_win_pct: Some(59.0),
            second_attacker_win_pct: Some(36.0),
        };
        store.save_round_odds(existing_match_id, &r6_odds)?;

        let audit = RoundOrderAuditRow {
            round: 6,
            played_order: vec![0, 1, 2],
            best_order: vec![1, 0, 2],
            played_win_pct: 47.5,
            best_win_pct: 58.2,
            played_death_pct: 3.0,
            best_death_pct: 0.5,
            played_avg_dmg_taken: 5.1,
            best_avg_dmg_taken: 2.9,
            played_rank: 3,
            unique_perms: 6,
        };
        store.save_round_order_audit(existing_match_id, &audit)?;

        let loaded = store.load_full_matches(5)?;
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].round_odds.len(), 2);
        assert_eq!(loaded[0].round_odds[1], r6_odds);
        assert_eq!(loaded[0].order_audits, vec![audit]);

        drop(store);
        let _ = fs::remove_file(&path);
        Ok(())
    }

    #[test]
    fn upsert_and_load_strip_logged_entities_and_compact_legacy_rows() -> Result<()> {
        use bg_state_engine::{Combat, CombatSnapshot, CombatStart, EntityState};

        let path = temp_db_path("strip_logged_entities");
        let store = Store::open(&path)?;

        let make_entity = |id: u32, card_id: &str| EntityState {
            entity_id: id,
            card_id: Some(card_id.to_owned()),
            card_type: Some("MINION".to_owned()),
            zone: Some("PLAY".to_owned()),
            ..EntityState::default()
        };
        let make_side = |seat: u8| SideSnapshot {
            seat,
            minions: vec![make_entity(10 + u32::from(seat), "BG_KEEP_MINION")],
            trinkets: vec![make_entity(20 + u32::from(seat), "BG30_TRINKET_KEEP")],
            hero_powers: vec![make_entity(30 + u32::from(seat), "BG_HP_KEEP")],
            hand: vec![make_entity(40 + u32::from(seat), "BG_HAND_KEEP")],
            other: vec![make_entity(50 + u32::from(seat), "BG_OTHER_KEEP")],
            logged_entities: (0..25)
                .map(|i| make_entity(1000 + i, "BG_DEAD_LOG_DUMP"))
                .collect(),
            ..SideSnapshot::default()
        };
        let cs = Arc::new(CombatSnapshot {
            friendly: make_side(1),
            opposing: make_side(2),
            ..CombatSnapshot::default()
        });
        let snapshot = Snapshot {
            match_number: 1,
            mode: "GT_BATTLEGROUNDS".into(),
            phase: Phase::GameOver,
            round: 4,
            local_seat: Some(1),
            local_hero: Some("TB_BaconShop_HERO_41".into()),
            teammate: None,
            observed_placement: Some(2),
            next_opponent_seat: None,
            reported_timeout_seconds: None,
            recruit_timer: None,
            phase_clock_ms: None,
            friendly: Vec::new(),
            lobby_heroes: Vec::new(),
            fights: vec![Combat {
                round: 4,
                clock: "05:35:00.0".into(),
                expected_opponent_seat: Some(2),
                observed_opponent_seat: Some(2),
                observed_opponent_hero: Some("TB_BaconShop_HERO_01".into()),
                observed_ghost: Some(false),
                friendly: Vec::new(),
                opposing: Vec::new(),
                setup: Default::default(),
                observed_damage: Some(5),
                snapshot: Some(Arc::clone(&cs)),
                start: Some(Arc::new(CombatStart {
                    clock: "05:34:59.0".into(),
                    friendly: Vec::new(),
                    opposing: Vec::new(),
                    setup: Default::default(),
                    snapshot: Some(Arc::clone(&cs)),
                })),
                combat_resolved: true,
                lookahead_revision: 0,
                estimated_combat_secs: None,
            }],
            triples: Vec::new(),
            upgrades: Vec::new(),
            actions: Vec::new(),
            scaling: BTreeMap::new(),
            hs_build: 236001,
            season_tag: "BG36".into(),
            active_mechanic: "trinkets".into(),
            decisions: Vec::new(),
            modifiers: Vec::new(),
            active_tribes: Vec::new(),
            tier7_active: false,
            visual_phase: None,
            game_seed: None,
        };

        let log_path = PathBuf::from(r"C:\HS\Logs\Hearthstone_2026_11_26\Power.log");
        let match_id = store.save(&log_path, &snapshot)?;

        let stored_snap: String = store.connection.query_row(
            "SELECT snapshot FROM matches WHERE id = ?1",
            params![match_id],
            |row| row.get(0),
        )?;
        assert!(
            stored_snap.is_empty(),
            "v7 save() writes snapshot='' and stores combat/doc blobs cleanly"
        );
        let loaded_combat = store.load_combat(match_id, 4)?.expect("combat loaded");
        let cs_v7 = loaded_combat.snapshot.as_ref().unwrap();
        assert!(cs_v7.friendly.logged_entities.is_empty());
        assert!(cs_v7.opposing.logged_entities.is_empty());
        assert_eq!(cs_v7.friendly.minions.len(), 1);
        assert_eq!(cs_v7.friendly.trinkets.len(), 1);
        assert_eq!(cs_v7.friendly.hero_powers.len(), 1);
        assert_eq!(cs_v7.friendly.hand.len(), 1);
        assert_eq!(cs_v7.friendly.other.len(), 1);

        // Insert a legacy row directly with non-empty logged_entities; read paths stay strictly read-only
        // while migration converts it cleanly with logged_entities stripped.
        let legacy_json = serde_json::to_string(&snapshot)?;
        assert!(legacy_json.contains("logged_entities"));
        store.connection.execute(
            "INSERT INTO matches (session, match_number, mode, rounds, hero_card, placement, snapshot, v7)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 0)",
            params![
                "legacy_session",
                2,
                snapshot.mode,
                snapshot.round,
                snapshot.local_hero,
                snapshot.observed_placement,
                legacy_json,
            ],
        )?;
        let legacy_id = store.connection.last_insert_rowid();

        let loaded = store.load_full_matches(10)?;
        let legacy_loaded = loaded
            .iter()
            .find(|m| m.summary.id == legacy_id)
            .expect("legacy match loaded");
        let cs_loaded = legacy_loaded.snapshot.fights[0].snapshot.as_ref().unwrap();
        assert!(cs_loaded.friendly.logged_entities.is_empty());
        assert!(cs_loaded.opposing.logged_entities.is_empty());
        assert_eq!(cs_loaded.friendly.minions.len(), 1);

        // Read path must not mutate SQLite rows.
        let unchanged_doc: String = store.connection.query_row(
            "SELECT snapshot FROM matches WHERE id = ?1",
            params![legacy_id],
            |row| row.get(0),
        )?;
        assert!(unchanged_doc.contains("logged_entities"));

        // Migration clears snapshot and stores stripped v7 rows.
        let mig = store.migrate_v6_batch(10)?;
        assert_eq!(mig.migrated_ids, vec![legacy_id]);
        let migrated_snap: String = store.connection.query_row(
            "SELECT snapshot FROM matches WHERE id = ?1",
            params![legacy_id],
            |row| row.get(0),
        )?;
        assert!(migrated_snap.is_empty());
        let mig_combat = store.load_combat(legacy_id, 4)?.expect("migrated combat");
        assert!(
            mig_combat
                .snapshot
                .as_ref()
                .unwrap()
                .friendly
                .logged_entities
                .is_empty()
        );

        drop(store);
        let _ = fs::remove_file(&path);
        Ok(())
    }

    fn make_test_v7_snapshot(match_number: u32, round_count: u32) -> Snapshot {
        use bg_state_engine::{
            Combat, CombatSetup, CombatSnapshot, CombatStart, EntityState, Fighter, Minion,
        };

        let make_minion = |pos: u8, id: &str| Minion {
            entity_id: u32::from(pos) * 10,
            card_id: Some(id.to_owned()),
            position: pos,
            attack: Some(15 + i32::from(pos)),
            health: Some(20 + i32::from(pos)),
            keywords: vec!["DIVINE_SHIELD".to_owned(), "TAUNT".to_owned()],
            golden: Some(pos == 1),
            tavern_tier: Some(4),
            enchantments: vec![EntityState {
                entity_id: 900 + u32::from(pos),
                card_id: Some("BG_TEST_ENCHANT".to_owned()),
                tags: [("TAG_SCRIPT_DATA_NUM_1".to_owned(), "4".to_owned())]
                    .into_iter()
                    .collect(),
                ..EntityState::default()
            }],
        };

        let fights = (1..=round_count)
            .map(|r| {
                let cs = Arc::new(CombatSnapshot {
                    friendly: SideSnapshot {
                        seat: 1,
                        minions: vec![EntityState {
                            entity_id: 100 + r,
                            card_id: Some("BG26_817".to_owned()),
                            ..EntityState::default()
                        }],
                        logged_entities: vec![EntityState {
                            entity_id: 9000 + r,
                            card_id: Some("DEAD_LOG".to_owned()),
                            ..EntityState::default()
                        }],
                        ..SideSnapshot::default()
                    },
                    opposing: SideSnapshot {
                        seat: 2,
                        ..SideSnapshot::default()
                    },
                    ..CombatSnapshot::default()
                });
                Combat {
                    round: r,
                    clock: format!("14:{:02}:00.0", (r * 2) % 60),
                    expected_opponent_seat: Some(2),
                    observed_opponent_seat: Some(2),
                    observed_opponent_hero: Some("TB_BaconShop_HERO_01".to_owned()),
                    observed_ghost: Some(false),
                    friendly: (1..=4).map(|p| make_minion(p, "BG26_817")).collect(),
                    opposing: (1..=4).map(|p| make_minion(p, "BGS_119")).collect(),
                    setup: CombatSetup {
                        friendly: Fighter {
                            tavern_tier: Some(4),
                            effective_health: Some(32),
                            ..Fighter::default()
                        },
                        opposing: Fighter {
                            tavern_tier: Some(4),
                            effective_health: Some(28),
                            ..Fighter::default()
                        },
                        ..CombatSetup::default()
                    },
                    observed_damage: Some(if r % 2 == 0 { 6 } else { -4 }),
                    snapshot: Some(Arc::clone(&cs)),
                    start: Some(Arc::new(CombatStart {
                        clock: format!("14:{:02}:58.0", (r * 2).saturating_sub(1) % 60),
                        friendly: (1..=4).map(|p| make_minion(p, "BG26_817")).collect(),
                        opposing: (1..=4).map(|p| make_minion(p, "BGS_119")).collect(),
                        setup: Default::default(),
                        snapshot: Some(cs),
                    })),
                    combat_resolved: true,
                    lookahead_revision: 0,
                    estimated_combat_secs: None,
                }
            })
            .collect();

        Snapshot {
            match_number,
            mode: "GT_BATTLEGROUNDS".to_owned(),
            phase: Phase::GameOver,
            round: round_count,
            local_seat: Some(1),
            local_hero: Some("TB_BaconShop_HERO_41".to_owned()),
            teammate: None,
            observed_placement: Some(2),
            next_opponent_seat: None,
            reported_timeout_seconds: None,
            recruit_timer: None,
            phase_clock_ms: None,
            friendly: (1..=5).map(|p| make_minion(p, "BG26_817")).collect(),
            lobby_heroes: Vec::new(),
            fights,
            triples: Vec::new(),
            upgrades: Vec::new(),
            actions: Vec::new(),
            scaling: BTreeMap::new(),
            hs_build: 237_001,
            season_tag: "BG37".to_owned(),
            active_mechanic: "timewarps".to_owned(),
            decisions: vec![MatchDecision {
                turn: 4,
                kind: DecisionKind::TrinketLesser,
                currency: CurrencyKind::Gold,
                offered: vec![DecisionOption {
                    card_id: "BG30_MagicItem_998".to_owned(),
                    cost: Some(2),
                    is_golden: false,
                }],
                chosen: vec!["BG30_MagicItem_998".to_owned()],
            }],
            modifiers: vec![MatchModifier {
                side: CombatSide::Friendly,
                kind: ModifierKind::TrinketLesser,
                card_id: "BG30_MagicItem_998".to_owned(),
                acquired_turn: 4,
            }],
            active_tribes: vec!["PIRATE".to_owned(), "DRAGON".to_owned()],
            tier7_active: false,
            visual_phase: None,
            game_seed: None,
        }
    }

    fn seed_v6_db(path: &Path, snapshots: &[Snapshot]) -> Result<Vec<i64>> {
        let conn = Connection::open(path)?;
        conn.execute_batch(&format!(
            "
            CREATE TABLE matches (
                id INTEGER PRIMARY KEY,
                session TEXT NOT NULL,
                match_number INTEGER NOT NULL CHECK (match_number > 0),
                imported_at INTEGER NOT NULL DEFAULT (unixepoch()),
                mode TEXT NOT NULL,
                rounds INTEGER NOT NULL,
                hero_card TEXT,
                placement INTEGER,
                hs_build INTEGER NOT NULL DEFAULT 0,
                season_tag TEXT NOT NULL DEFAULT '',
                active_mechanic TEXT NOT NULL DEFAULT '',
                snapshot TEXT NOT NULL,
                UNIQUE(session, match_number)
            );
            CREATE TABLE match_replays (
                match_id INTEGER PRIMARY KEY REFERENCES matches(id) ON DELETE CASCADE,
                turns_blob BLOB NOT NULL
            );
            CREATE TABLE card_patch_defs (
                patch_version TEXT NOT NULL,
                card_id TEXT NOT NULL,
                name TEXT NOT NULL,
                tier INTEGER,
                tribe TEXT,
                base_attack INTEGER,
                base_health INTEGER,
                rules_text TEXT,
                PRIMARY KEY (patch_version, card_id)
            );
            {SCHEMA_V3_DECISIONS_TABLES}
            {SCHEMA_V6_ROUND_ODDS_TABLE}
            {SCHEMA_V6_ROUND_ORDER_AUDITS_TABLE}
            PRAGMA user_version = 6;
            "
        ))?;
        let mut ids = Vec::with_capacity(snapshots.len());
        for (i, snap) in snapshots.iter().enumerate() {
            let json = serde_json::to_string(snap)?;
            conn.execute(
                "INSERT INTO matches (
                     session, match_number, imported_at, mode, rounds, hero_card, placement,
                     hs_build, season_tag, active_mechanic, snapshot
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                params![
                    "v6_session",
                    snap.match_number,
                    1_795_000_000_i64 + i as i64 * 1000,
                    snap.mode,
                    snap.round,
                    snap.local_hero,
                    snap.observed_placement,
                    snap.hs_build,
                    snap.season_tag,
                    snap.active_mechanic,
                    json,
                ],
            )?;
            ids.push(conn.last_insert_rowid());
        }
        Ok(ids)
    }

    #[test]
    fn v6_to_v7_migration_roundtrip() -> Result<()> {
        let path = temp_db_path("v6_to_v7_roundtrip");
        let snap = make_test_v7_snapshot(1, 4);
        let ids = seed_v6_db(&path, std::slice::from_ref(&snap))?;
        let match_id = ids[0];

        let store = Store::open(&path)?;
        assert_eq!(store.pending_v7_migration_count()?, 1);
        let backed_up = store.ensure_v6_backup_and_cleanup(&path)?;
        assert!(backed_up);
        assert!(v6_backup_path(&path).is_file());

        let report = store.migrate_v6_batch(20)?;
        assert_eq!(report.migrated_ids, vec![match_id]);
        assert!(report.failed_ids.is_empty());
        assert_eq!(report.remaining, 0);

        let raw_snapshot_after: String = store.connection.query_row(
            "SELECT snapshot FROM matches WHERE id = ?1",
            params![match_id],
            |r| r.get(0),
        )?;
        assert!(raw_snapshot_after.is_empty());

        let summaries = store.load_summaries()?;
        assert_eq!(summaries.len(), 1);
        assert_eq!(summaries[0].v7, 1);
        assert_eq!(summaries[0].final_board.len(), 5);
        assert_eq!(summaries[0].friendly_mods, vec!["BG30_MagicItem_998"]);

        let detail = store.load_match_detail(match_id)?.expect("detail present");
        assert_eq!(detail.rounds.len(), 4);
        assert_eq!(detail.decisions, snap.decisions);
        assert_eq!(detail.modifiers, snap.modifiers);
        assert!(detail.rounds.iter().all(|r| r.has_combat));

        let combat = store.load_combat(match_id, 2)?.expect("combat 2 present");
        assert_eq!(combat.round, 2);
        assert_eq!(combat.friendly.len(), 4);
        assert!(
            combat
                .snapshot
                .as_ref()
                .unwrap()
                .friendly
                .logged_entities
                .is_empty()
        );

        let reloaded_doc = store.load(match_id)?;
        assert_eq!(reloaded_doc.fights.len(), 4);

        drop(store);
        let _ = fs::remove_file(v6_backup_path(&path));
        let _ = fs::remove_file(&path);
        Ok(())
    }

    #[test]
    fn migration_resumes_after_partial_batch() -> Result<()> {
        let path = temp_db_path("v6_resume_batch");
        let snaps: Vec<Snapshot> = (1..=50).map(|i| make_test_v7_snapshot(i, 2)).collect();
        let _ = seed_v6_db(&path, &snaps)?;

        {
            let store = Store::open(&path)?;
            assert_eq!(store.pending_v7_migration_count()?, 50);
            let r1 = store.migrate_v6_batch(20)?;
            assert_eq!(r1.migrated_ids.len(), 20);
            assert_eq!(r1.remaining, 30);
        }

        // Reopen DB after simulated kill/restart and finish remaining batches.
        let store = Store::open(&path)?;
        assert_eq!(store.pending_v7_migration_count()?, 30);
        let r2 = store.migrate_v6_batch(20)?;
        assert_eq!(r2.migrated_ids.len(), 20);
        assert_eq!(r2.remaining, 10);
        let r3 = store.migrate_v6_batch(20)?;
        assert_eq!(r3.migrated_ids.len(), 10);
        assert_eq!(r3.remaining, 0);

        let summaries = store.load_summaries()?;
        assert_eq!(summaries.len(), 50);
        assert!(summaries.iter().all(|s| s.v7 == 1));

        drop(store);
        let _ = fs::remove_file(&path);
        Ok(())
    }

    #[test]
    fn failed_row_marked_and_listed() -> Result<()> {
        let path = temp_db_path("v6_failed_row");
        let valid = make_test_v7_snapshot(2, 2);
        let _ = seed_v6_db(&path, &[valid])?;
        {
            let conn = Connection::open(&path)?;
            conn.execute(
                "INSERT INTO matches (
                     session, match_number, imported_at, mode, rounds, hero_card, placement, snapshot
                 ) VALUES ('corrupt_session', 1, 1795005000, 'GT_BATTLEGROUNDS', 7, 'TB_BaconShop_HERO_18', 5, '{not valid json')",
                [],
            )?;
        }

        let store = Store::open(&path)?;
        let report = store.migrate_v6_batch(20)?;
        assert_eq!(report.failed_ids.len(), 1);
        assert_eq!(report.migrated_ids.len(), 1);
        assert_eq!(report.remaining, 0);

        let summaries = store.load_summaries()?;
        assert_eq!(summaries.len(), 2);
        let failed = summaries
            .iter()
            .find(|s| s.session == "corrupt_session")
            .expect("failed row still listed");
        assert_eq!(failed.v7, -1);
        assert_eq!(failed.observed_placement, Some(5));

        drop(store);
        let _ = fs::remove_file(&path);
        Ok(())
    }

    #[test]
    fn combat_blob_roundtrip_deflate() -> Result<()> {
        let path = temp_db_path("combat_deflate");
        let store = Store::open(&path)?;
        let snap = make_test_v7_snapshot(1, 3);
        let log_path = PathBuf::from("Hearthstone_2026_11_27/Power.log");
        let match_id = store.save(&log_path, &snap)?;

        let (codec, payload): (i32, Vec<u8>) = store.connection.query_row(
            "SELECT codec, payload FROM match_combats WHERE match_id = ?1 AND round = 2",
            params![match_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        assert_eq!(codec, CODEC_DEFLATE_JSON);
        let raw_len = serde_json::to_vec(&snap.fights[1])?.len();
        assert!(
            payload.len() < raw_len / 2,
            "expected >2x deflate ratio: compressed={} raw={raw_len}",
            payload.len()
        );

        let loaded = store.load_combat(match_id, 2)?.expect("combat 2 loaded");
        assert_eq!(loaded.round, 2);
        assert_eq!(loaded.friendly.len(), snap.fights[1].friendly.len());
        assert_eq!(
            loaded.friendly[0].enchantments[0].card_id,
            snap.fights[1].friendly[0].enchantments[0].card_id
        );

        drop(store);
        let _ = fs::remove_file(&path);
        Ok(())
    }

    #[test]
    fn save_in_progress_upserts_only_new_rounds() -> Result<()> {
        let path = temp_db_path("in_progress_incremental");
        let store = Store::open(&path)?;
        let log_path = PathBuf::from("Hearthstone_2026_11_27/Power.log");

        // Save match with settled round 1.
        let mut snap = make_test_v7_snapshot(1, 1);
        snap.phase = Phase::Recruit;
        snap.observed_placement = None;
        let match_id = store.save_in_progress(&log_path, &snap)?;

        // Install an audit counter table + UPDATE trigger on match_combats to verify round 1 is never rewritten.
        store.connection.execute_batch(
            "CREATE TABLE combat_updates (round INTEGER);
             CREATE TRIGGER tr_combat_upd AFTER UPDATE ON match_combats
             BEGIN INSERT INTO combat_updates VALUES (NEW.round); END;",
        )?;

        // Now advance to round 2 and call save_in_progress.
        let snap2 = make_test_v7_snapshot(1, 2);
        let mut live_snap2 = snap2;
        live_snap2.phase = Phase::Recruit;
        live_snap2.observed_placement = None;
        store.save_in_progress(&log_path, &live_snap2)?;

        let updated_rounds: Vec<u32> = {
            let mut stmt = store
                .connection
                .prepare("SELECT round FROM combat_updates")?;
            stmt.query_map([], |r| r.get(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?
        };
        assert!(
            !updated_rounds.contains(&1),
            "settled round 1 must not be rewritten when adding round 2, got updates={updated_rounds:?}"
        );
        let combats = store.load_combats(match_id, None)?;
        assert_eq!(combats.len(), 2);

        drop(store);
        let _ = fs::remove_file(&path);
        Ok(())
    }

    #[test]
    fn summaries_query_reads_no_snapshot_json() -> Result<()> {
        let path = temp_db_path("summaries_no_snapshot");
        let store = Store::open(&path)?;
        let snap = make_test_v7_snapshot(1, 2);
        let log_path = PathBuf::from("Hearthstone_2026_11_27/Power.log");
        let match_id = store.save(&log_path, &snap)?;

        // Put deliberately invalid JSON into matches.snapshot; load_summaries must succeed untouched.
        store.connection.execute(
            "UPDATE matches SET snapshot = '<<<NOT_JSON>>>' WHERE id = ?1",
            params![match_id],
        )?;
        let summaries = store.load_summaries()?;
        assert_eq!(summaries.len(), 1);
        assert_eq!(summaries[0].id, match_id);
        assert_eq!(summaries[0].final_board.len(), 5);

        drop(store);
        let _ = fs::remove_file(&path);
        Ok(())
    }

    #[test]
    fn roll_ups_update_on_round_odds_save() -> Result<()> {
        let path = temp_db_path("rollups_update");
        let store = Store::open(&path)?;
        let mut snap = make_test_v7_snapshot(1, 4);
        // Round 1 loss (-4), Round 2 win (+6), Round 3 loss (-4), Round 4 win (+6)
        snap.observed_placement = Some(3);
        let log_path = PathBuf::from("Hearthstone_2026_11_27/Power.log");
        let match_id = store.save(&log_path, &snap)?;

        let initial = store.load_summary(match_id)?.unwrap();
        assert_eq!(initial.rounds_simulated, 0);
        assert_eq!(initial.luck, None);

        for (rd, win_pct, loss_pct) in [
            (1_u32, 20.0_f32, 70.0_f32),
            (2, 20.0, 70.0),
            (3, 60.0, 30.0),
        ] {
            store.save_round_odds(
                match_id,
                &RoundOddsRow {
                    round: rd,
                    win_pct,
                    tie_pct: 10.0,
                    loss_pct,
                    lethal_pct: 0.0,
                    death_pct: 0.0,
                    avg_dmg_dealt: 5.0,
                    avg_dmg_taken: 4.0,
                    pre_combat: true,
                    partial_effects: 0,
                    omitted_summary: String::new(),
                    first_attacker_win_pct: None,
                    second_attacker_win_pct: None,
                },
            )?;
        }

        let after_odds = store.load_summary(match_id)?.unwrap();
        assert_eq!(after_odds.rounds_simulated, 3);
        // R1: A=-1, E=-0.5 => -0.5; R2: A=+1, E=-0.5 => +1.5; R3: A=-1, E=+0.3 => -1.3; sum = -0.3
        let luck = after_odds.luck.expect("luck populated at >= 3 rounds");
        assert!((luck - (-0.3)).abs() < 1e-4, "unexpected luck {luck}");

        store.save_round_order_audit(
            match_id,
            &RoundOrderAuditRow {
                round: 3,
                played_order: vec![0, 1, 2],
                best_order: vec![1, 0, 2],
                played_win_pct: 50.0,
                best_win_pct: 70.0,
                played_death_pct: 25.0,
                best_death_pct: 5.0,
                played_avg_dmg_taken: 6.5,
                best_avg_dmg_taken: 3.0,
                played_rank: 4,
                unique_perms: 6,
            },
        )?;
        let after_audit = store.load_summary(match_id)?.unwrap();
        let order_ev = after_audit.order_ev.expect("order_ev populated");
        assert!(
            (order_ev - 3.5).abs() < 1e-4,
            "unexpected order_ev {order_ev}"
        );

        drop(store);
        let _ = fs::remove_file(&path);
        Ok(())
    }

    #[test]
    fn round_hero_powers_persist_and_backfill_lazily() -> Result<()> {
        let path = temp_db_path("round_hero_powers_backfill");
        let store = Store::open(&path)?;
        let mut snap = make_test_v7_snapshot(1, 3);
        let round_hps = [
            ("HP_F_1", "HP_O_1"),
            ("HP_F_1", "HP_O_2"),
            ("HP_F_SWAP", "HP_O_2"),
        ];
        for (fight, (f_hp, o_hp)) in snap.fights.iter_mut().zip(round_hps) {
            let patch = |cs: &mut bg_state_engine::CombatSnapshot| {
                cs.friendly.hero_powers = vec![bg_state_engine::EntityState {
                    entity_id: 901,
                    card_id: Some(f_hp.to_owned()),
                    ..Default::default()
                }];
                cs.opposing.hero_powers = vec![bg_state_engine::EntityState {
                    entity_id: 902,
                    card_id: Some(o_hp.to_owned()),
                    ..Default::default()
                }];
            };
            if let Some(ref mut cs) = fight.snapshot {
                patch(std::sync::Arc::make_mut(cs));
            }
            if let Some(ref mut start) = fight.start
                && let Some(ref mut cs) = std::sync::Arc::make_mut(start).snapshot
            {
                patch(std::sync::Arc::make_mut(cs));
            }
        }
        let log_path = PathBuf::from("Hearthstone_2026_11_27/Power.log");
        let match_id = store.save(&log_path, &snap)?;

        let detail = store.load_match_detail(match_id)?.expect("detail present");
        let loaded_hps: Vec<(&str, &str)> = detail
            .rounds
            .iter()
            .map(|r| {
                (
                    r.friendly_hero_power.as_deref().unwrap_or(""),
                    r.opponent_hero_power.as_deref().unwrap_or(""),
                )
            })
            .collect();
        assert_eq!(loaded_hps, round_hps);

        // Simulate a legacy DB saved before per-round hero power columns were populated.
        store.connection.execute(
            "UPDATE match_rounds SET friendly_hero_power = NULL, opponent_hero_power = NULL WHERE match_id = ?1",
            params![match_id],
        )?;
        let backfilled = store.load_match_detail(match_id)?.expect("detail present");
        let after_hps: Vec<(&str, &str)> = backfilled
            .rounds
            .iter()
            .map(|r| {
                (
                    r.friendly_hero_power.as_deref().unwrap_or(""),
                    r.opponent_hero_power.as_deref().unwrap_or(""),
                )
            })
            .collect();
        assert_eq!(after_hps, round_hps);

        // Confirm lazy backfill also persisted back into SQLite match_rounds.
        let stored_rd3: Option<String> = store.connection.query_row(
            "SELECT friendly_hero_power FROM match_rounds WHERE match_id = ?1 AND round = 3",
            params![match_id],
            |r| r.get(0),
        )?;
        assert_eq!(stored_rd3.as_deref(), Some("HP_F_SWAP"));

        drop(store);
        let _ = fs::remove_file(&path);
        Ok(())
    }

    #[test]
    fn timewarp_picks_populate_friendly_mods_and_backfill_summaries() -> Result<()> {
        let path = temp_db_path("timewarp_mods");
        let store = Store::open(&path)?;

        let mut snap = make_test_v7_snapshot(1, 3);
        snap.modifiers.clear();
        snap.decisions = vec![
            MatchDecision {
                turn: 6,
                kind: DecisionKind::TimewarpMinor,
                currency: CurrencyKind::Chronum,
                offered: vec![
                    DecisionOption {
                        card_id: "BG37_Giant_880".into(),
                        cost: Some(1),
                        is_golden: false,
                    },
                    DecisionOption {
                        card_id: "BG34_HeroPowerSpell_009".into(),
                        cost: Some(1),
                        is_golden: false,
                    },
                ],
                chosen: vec!["BG34_HeroPowerSpell_009".into(), "BG37_Giant_880".into()],
            },
            MatchDecision {
                turn: 9,
                kind: DecisionKind::TimewarpMajor,
                currency: CurrencyKind::Chronum,
                offered: vec![DecisionOption {
                    card_id: "BG34_Giant_042".into(),
                    cost: Some(2),
                    is_golden: false,
                }],
                chosen: vec!["BG34_Giant_042".into()],
            },
        ];

        let log_path = PathBuf::from("Hearthstone_2026_12_01/Power.log");
        let match_id = store.save(&log_path, &snap)?;

        let summaries = store.load_summaries()?;
        assert_eq!(
            summaries[0].friendly_mods,
            vec![
                "BG34_HeroPowerSpell_009",
                "BG37_Giant_880",
                "BG34_Giant_042"
            ]
        );

        // Simulate a previously saved Season 15 match whose friendly_mods_json was empty [].
        store.connection.execute(
            "UPDATE matches SET friendly_mods_json = '[]' WHERE id = ?1",
            params![match_id],
        )?;
        let hydrated = store.load_summaries()?;
        assert_eq!(
            hydrated[0].friendly_mods,
            vec![
                "BG34_HeroPowerSpell_009",
                "BG37_Giant_880",
                "BG34_Giant_042"
            ]
        );
        assert_eq!(
            hydrated[0].timewarp_tiers,
            vec![
                (
                    "BG34_HeroPowerSpell_009".to_owned(),
                    bg_state_engine::TimewarpTier::Minor
                ),
                (
                    "BG37_Giant_880".to_owned(),
                    bg_state_engine::TimewarpTier::Minor
                ),
                (
                    "BG34_Giant_042".to_owned(),
                    bg_state_engine::TimewarpTier::Major
                ),
            ]
        );
        let single = store.load_summary(match_id)?.expect("summary exists");
        assert_eq!(
            single.friendly_mods,
            vec![
                "BG34_HeroPowerSpell_009",
                "BG37_Giant_880",
                "BG34_Giant_042"
            ]
        );

        drop(store);
        let _ = fs::remove_file(&path);
        Ok(())
    }

    #[test]
    fn reconnect_across_log_sessions_merges_by_game_seed() -> Result<()> {
        let path = temp_db_path("reconnect_game_seed_merge");
        let store = Store::open(&path)?;

        // Session 1: Akazamzarak plays Rounds 1-2 with a T6 modifier, then disconnects (in-progress).
        let mut pre_dc = make_test_v7_snapshot(1, 2);
        pre_dc.phase = Phase::Recruit;
        pre_dc.observed_placement = None;
        pre_dc.local_hero = Some("TB_BaconShop_HERO_21".to_owned());
        pre_dc.game_seed = Some(360_252_357);
        pre_dc.active_tribes = vec!["PIRATE".to_owned(), "BEAST".to_owned()];
        pre_dc.modifiers = vec![MatchModifier {
            side: CombatSide::Friendly,
            kind: ModifierKind::TimewarpPassive,
            card_id: "BG34_HeroPowerSpell_009".to_owned(),
            acquired_turn: 6,
        }];
        let src1 = Path::new("Hearthstone_2026_12_02_12_22_12/Power.log");
        let id1 = store.save_in_progress(src1, &pre_dc)?;

        // Session 2: Client restarted/reconnected mid-game with the SAME game_seed, plays Round 3, finishes #4.
        let mut post_rc = make_test_v7_snapshot(1, 3);
        post_rc.fights.retain(|f| f.round == 3);
        post_rc.phase = Phase::GameOver;
        post_rc.observed_placement = Some(4);
        post_rc.local_hero = Some("TB_BaconShop_HERO_21".to_owned());
        post_rc.game_seed = Some(360_252_357);
        post_rc.active_tribes = vec!["PIRATE".to_owned(), "UNDEAD".to_owned()];
        post_rc.modifiers.clear();
        let src2 = Path::new("Hearthstone_2026_12_02_12_47_03/Power.log");
        let id2 = store.save(src2, &post_rc)?;

        assert_eq!(
            id1, id2,
            "reconnected session must merge into original match id"
        );
        let summaries = store.load_summaries()?;
        assert_eq!(summaries.len(), 1, "must not create a duplicate match row");
        assert_eq!(summaries[0].observed_placement, Some(4));
        assert_eq!(summaries[0].rounds, 3);
        assert_eq!(
            summaries[0].friendly_mods,
            vec!["BG34_HeroPowerSpell_009"],
            "pre-disconnect modifiers must be preserved"
        );
        assert!(summaries[0].active_tribes.contains(&"BEAST".to_owned()));
        assert!(summaries[0].active_tribes.contains(&"UNDEAD".to_owned()));

        let detail = store.load_match_detail(id1)?.expect("merged detail exists");
        let rounds: Vec<u32> = detail.rounds.iter().map(|r| r.round).collect();
        assert_eq!(
            rounds,
            vec![1, 2, 3],
            "all pre- and post-disconnect rounds preserved"
        );

        drop(store);
        let _ = fs::remove_file(&path);
        Ok(())
    }

    #[test]
    fn open_repairs_polluted_timewarp_decisions_and_unchosen_modifiers_idempotently() -> Result<()>
    {
        let path = temp_db_path("repair_timewarps");
        let store = Store::open(&path)?;

        let mut snap = make_test_v7_snapshot(1, 9);
        snap.phase = Phase::GameOver;
        snap.local_hero = Some("BG32_HERO_002".to_owned());
        snap.decisions = vec![
            // Bogus Cut-rate Crewman shop decision
            MatchDecision {
                turn: 1,
                kind: DecisionKind::TimewarpMajor,
                currency: CurrencyKind::Chronum,
                offered: vec![
                    DecisionOption {
                        card_id: "BG37_238".to_owned(),
                        cost: Some(2),
                        is_golden: false,
                    },
                    DecisionOption {
                        card_id: "BG32_236".to_owned(),
                        cost: None,
                        is_golden: true,
                    },
                ],
                chosen: vec!["BG32_236".to_owned()],
            },
            // Real Turn 6 Minor Timewarp decision
            MatchDecision {
                turn: 6,
                kind: DecisionKind::TimewarpMinor,
                currency: CurrencyKind::Chronum,
                offered: vec![
                    DecisionOption {
                        card_id: "BG37_HeroPowerSpell_000".to_owned(),
                        cost: Some(1),
                        is_golden: false,
                    },
                    DecisionOption {
                        card_id: "BG37_Giant_896".to_owned(),
                        cost: Some(1),
                        is_golden: false,
                    },
                    DecisionOption {
                        card_id: "BG34_Treasure_900".to_owned(),
                        cost: Some(1),
                        is_golden: false,
                    },
                ],
                chosen: vec!["BG37_Giant_896".to_owned(), "BG34_Treasure_900".to_owned()],
            },
        ];
        snap.modifiers = vec![
            // Leaked unchosen SETASIDE Timewarp offer
            MatchModifier {
                side: CombatSide::Friendly,
                kind: ModifierKind::TimewarpPassive,
                card_id: "BG37_HeroPowerSpell_000".to_owned(),
                acquired_turn: 6,
            },
            // Genuinely chosen Timewarp spell
            MatchModifier {
                side: CombatSide::Friendly,
                kind: ModifierKind::TimewarpPassive,
                card_id: "BG34_Treasure_900".to_owned(),
                acquired_turn: 6,
            },
            // Legitimate Trinket
            MatchModifier {
                side: CombatSide::Friendly,
                kind: ModifierKind::TrinketLesser,
                card_id: "BG36_MagicItem_373".to_owned(),
                acquired_turn: 8,
            },
        ];

        let match_id = store.save(Path::new("Hearthstone_2026_12_06/Power.log"), &snap)?;
        drop(store);

        // Re-opening runs repair_polluted_timewarp_rows and removes the bogus decision & unchosen offer.
        let store = Store::open(&path)?;
        let summaries = store.load_summaries()?;
        assert_eq!(summaries.len(), 1);
        assert_eq!(
            summaries[0].friendly_mods,
            vec!["BG34_Treasure_900", "BG36_MagicItem_373", "BG37_Giant_896"],
            "friendly_mods must keep only chosen Timewarps and real trinkets"
        );
        let detail = store.load_match_detail(match_id)?.expect("detail");
        assert_eq!(detail.decisions.len(), 1);
        assert_eq!(detail.decisions[0].turn, 6);
        assert_eq!(detail.modifiers.len(), 2);
        assert!(
            detail
                .modifiers
                .iter()
                .all(|m| m.card_id != "BG37_HeroPowerSpell_000")
        );

        // Second open is a no-op.
        drop(store);
        let store2 = Store::open(&path)?;
        assert_eq!(
            store2.load_summaries()?[0].friendly_mods,
            vec!["BG34_Treasure_900", "BG36_MagicItem_373", "BG37_Giant_896"]
        );

        drop(store2);
        let _ = fs::remove_file(&path);
        Ok(())
    }
}
