use crate::i18n::{current_lang, race_label, t};
use bg_state_engine::Minion;
use serde::Deserialize;
#[cfg(feature = "cinder")]
use std::collections::HashMap;

const BG36_POOL_JSON: &str = include_str!("../../assets/overlay/bg36_pool.json");

#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverlayPhase {
    HeroSelect,
    Recruit,
    Combat,
    GameOver,
}

impl OverlayPhase {
    pub fn label(self) -> &'static str {
        match self {
            Self::HeroSelect => t("Hero Select", "Выбор героя"),
            Self::Recruit => t("Recruit", "Таверна"),
            Self::Combat => t("Combat", "Бой"),
            Self::GameOver => t("Game Over", "Конец игры"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CardTypeFilter {
    Aberrations,
    Beasts,
    Demons,
    Dragons,
    Elementals,
    Mechs,
    Murlocs,
    Naga,
    Pirates,
    Quilboar,
    Undead,
    All,
    Neutral,
    Spells,
}

#[allow(dead_code)]
impl CardTypeFilter {
    pub const ALL_TRIBES: [Self; 11] = [
        Self::Aberrations,
        Self::Beasts,
        Self::Demons,
        Self::Dragons,
        Self::Elementals,
        Self::Mechs,
        Self::Murlocs,
        Self::Naga,
        Self::Pirates,
        Self::Quilboar,
        Self::Undead,
    ];

    pub const GRID: [Self; 8] = [
        Self::Aberrations,
        Self::Beasts,
        Self::Dragons,
        Self::Elementals,
        Self::Pirates,
        Self::All,
        Self::Neutral,
        Self::Spells,
    ];

    pub const ACTIVE_TRIBES: [Self; 5] = [
        Self::Aberrations,
        Self::Beasts,
        Self::Dragons,
        Self::Elementals,
        Self::Pirates,
    ];

    pub fn grid_for_lobby(active_tribes: &[Self]) -> Vec<Self> {
        let mut out = Vec::with_capacity(14);
        if active_tribes.is_empty() {
            out.extend_from_slice(&Self::ALL_TRIBES);
        } else {
            for &tribe in active_tribes {
                if !matches!(tribe, Self::All | Self::Neutral | Self::Spells)
                    && !out.contains(&tribe)
                {
                    out.push(tribe);
                }
            }
        }
        out.push(Self::All);
        out.push(Self::Neutral);
        out.push(Self::Spells);
        out
    }

    pub fn from_race_tag(tag: &str) -> Option<Self> {
        match tag.trim().to_ascii_uppercase().as_str() {
            "ABERRATION" | "ABERRATIONS" => Some(Self::Aberrations),
            "BEAST" | "BEASTS" => Some(Self::Beasts),
            "DEMON" | "DEMONS" => Some(Self::Demons),
            "DRAGON" | "DRAGONS" => Some(Self::Dragons),
            "ELEMENTAL" | "ELEMENTALS" => Some(Self::Elementals),
            "MECHANICAL" | "MECH" | "MECHS" => Some(Self::Mechs),
            "MURLOC" | "MURLOCS" => Some(Self::Murlocs),
            "NAGA" => Some(Self::Naga),
            "PIRATE" | "PIRATES" => Some(Self::Pirates),
            "QUILBOAR" | "QUILBOARS" => Some(Self::Quilboar),
            "UNDEAD" => Some(Self::Undead),
            "ALL" => Some(Self::All),
            "NEUTRAL" => Some(Self::Neutral),
            "SPELL" | "SPELLS" | "BATTLEGROUND_SPELL" => Some(Self::Spells),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Aberrations => t("Aberrations", "Аберрации"),
            Self::Beasts => t("Beasts", "Звери"),
            Self::Demons => t("Demons", "Демоны"),
            Self::Dragons => t("Dragons", "Драконы"),
            Self::Elementals => t("Elementals", "Элементали"),
            Self::Mechs => t("Mechs", "Механизмы"),
            Self::Murlocs => t("Murlocs", "Мурлоки"),
            Self::Naga => t("Naga", "Наги"),
            Self::Pirates => t("Pirates", "Пираты"),
            Self::Quilboar => t("Quilboar", "Свинобразы"),
            Self::Undead => t("Undead", "Нежить"),
            Self::All => t("All", "Все"),
            Self::Neutral => t("Neutral", "Нейтр."),
            Self::Spells => t("Spells", "Заклинания"),
        }
    }

    pub fn short_upper(self) -> &'static str {
        match self {
            Self::Aberrations => "ABERRATIONS",
            Self::Beasts => "BEASTS",
            Self::Demons => "DEMONS",
            Self::Dragons => "DRAGONS",
            Self::Elementals => "ELEMENTALS",
            Self::Mechs => "MECHS",
            Self::Murlocs => "MURLOCS",
            Self::Naga => "NAGA",
            Self::Pirates => "PIRATES",
            Self::Quilboar => "QUILBOAR",
            Self::Undead => "UNDEAD",
            Self::All => "ALL",
            Self::Neutral => "NEUTRAL",
            Self::Spells => "SPELLS",
        }
    }

    pub fn race_key(self) -> &'static str {
        match self {
            Self::Aberrations => "ABERRATION",
            Self::Beasts => "BEAST",
            Self::Demons => "DEMON",
            Self::Dragons => "DRAGON",
            Self::Elementals => "ELEMENTAL",
            Self::Mechs => "MECHANICAL",
            Self::Murlocs => "MURLOC",
            Self::Naga => "NAGA",
            Self::Pirates => "PIRATE",
            Self::Quilboar => "QUILBOAR",
            Self::Undead => "UNDEAD",
            Self::All => "ALL",
            Self::Neutral => "NEUTRAL",
            Self::Spells => "SPELL",
        }
    }

    pub fn icon_key(self) -> &'static str {
        match self {
            Self::Aberrations => "aberration",
            Self::Beasts => "beast",
            Self::Demons => "demon",
            Self::Dragons => "dragon",
            Self::Elementals => "elemental",
            Self::Mechs => "mech",
            Self::Murlocs => "murloc",
            Self::Naga => "naga",
            Self::Pirates => "pirate",
            Self::Quilboar => "quilboar",
            Self::Undead => "undead",
            Self::All => "all",
            Self::Neutral => "neutral",
            Self::Spells => "spell",
        }
    }
}

pub const MECHANIC_FILTERS: &[&str] = &[
    "Battlecry",
    "Deathrattle",
    "Avenge",
    "Rally",
    "Divine Shield",
    "Taunt",
    "End Of Turn",
    "Start Of Combat",
    "Resilient",
    "Mission",
    "Activate",
];

#[allow(dead_code)]
#[derive(Clone, Debug, Deserialize)]
pub struct PoolCard {
    pub id: String,
    pub name: String,
    pub tier: u8,
    pub races: Vec<String>,
    pub is_spell: bool,
    pub is_elite: bool,
    pub cost: u8,
    pub attack: i32,
    pub health: i32,
    pub golden_attack: i32,
    pub golden_health: i32,
    pub rules: String,
    pub golden_rules: String,
    pub mechanics: Vec<String>,
    #[serde(default)]
    pub golden_id: Option<String>,
    #[serde(default)]
    pub duos_exclusive: bool,
}

impl PoolCard {
    pub fn is_duos_only(&self) -> bool {
        self.duos_exclusive
            || self.id.starts_with("BGDUO")
            || matches!(self.id.as_str(), "BG31_242" | "BG31_243" | "BG31_244")
    }
    pub fn golden_render_candidates(&self) -> Vec<String> {
        let mut out = Vec::with_capacity(2);
        if let Some(ref gid) = self.golden_id
            && !gid.is_empty()
        {
            out.push(format!("{gid}_triple"));
        }
        if !self.id.is_empty() {
            let fallback = format!("{}_G_triple", self.id);
            if !out.iter().any(|existing| existing == &fallback) {
                out.push(fallback);
            }
        }
        out
    }

    pub fn matches_type(&self, filter: CardTypeFilter) -> bool {
        match filter {
            CardTypeFilter::Spells => self.is_spell,
            CardTypeFilter::All => !self.is_spell && self.races.iter().any(|r| r == "ALL"),
            CardTypeFilter::Neutral => {
                !self.is_spell
                    && (self.races.is_empty() || self.races.iter().any(|r| r == "NEUTRAL"))
            }
            other => {
                !self.is_spell
                    && self
                        .races
                        .iter()
                        .any(|r| r == other.race_key() || r == "ALL")
            }
        }
    }

    pub fn matches_lobby_tribes(&self, active_tribes: &[CardTypeFilter]) -> bool {
        if active_tribes.is_empty() || self.is_spell || self.races.is_empty() {
            return true;
        }
        self.races.iter().any(|r| {
            r == "ALL"
                || r == "NEUTRAL"
                || CardTypeFilter::from_race_tag(r).is_some_and(|tf| active_tribes.contains(&tf))
        })
    }

    pub fn primary_tribe_label(&self) -> &'static str {
        if self.is_spell {
            return t("Tavern Spells", "Заклинания таверны");
        }
        for race in &self.races {
            match race.as_str() {
                "ABERRATION" => return t("Aberrations", "Аберрации"),
                "BEAST" => return t("Beasts", "Звери"),
                "DEMON" => return t("Demons", "Демоны"),
                "DRAGON" => return t("Dragons", "Драконы"),
                "ELEMENTAL" => return t("Elementals", "Элементали"),
                "MECHANICAL" | "MECH" => return t("Mechs", "Механизмы"),
                "MURLOC" => return t("Murlocs", "Мурлоки"),
                "NAGA" => return t("Naga", "Наги"),
                "PIRATE" => return t("Pirates", "Пираты"),
                "QUILBOAR" => return t("Quilboar", "Свинобразы"),
                "UNDEAD" => return t("Undead", "Нежить"),
                "ALL" => return t("All", "Все"),
                _ => {}
            }
        }
        t("Neutral", "Нейтр.")
    }

    pub fn race_banner_label(&self) -> Option<String> {
        if self.is_spell {
            return None;
        }
        let lang = current_lang();
        let labels: Vec<String> = self
            .races
            .iter()
            .filter_map(|r| match r.as_str() {
                "ABERRATION" | "BEAST" | "DEMON" | "DRAGON" | "ELEMENTAL" | "MECHANICAL"
                | "MECH" | "MURLOC" | "NAGA" | "PIRATE" | "QUILBOAR" | "UNDEAD" | "ALL" => {
                    Some(race_label(r, lang))
                }
                _ => None,
            })
            .collect();
        if labels.is_empty() {
            None
        } else {
            Some(labels.join(" / "))
        }
    }
}

pub fn load_bg36_pool() -> Vec<PoolCard> {
    let mut pool: Vec<PoolCard> =
        serde_json::from_str(BG36_POOL_JSON).expect("bundled BG36 overlay card pool JSON");
    for card in &mut pool {
        enrich_card_mechanics(&card.id, &card.rules, &[], &mut card.mechanics);
    }
    pool
}

#[cfg(feature = "cinder")]
#[allow(dead_code)]
pub fn build_pool_from_cards(
    cards: &[bg_card_db::Card],
    card_texts: &HashMap<String, String>,
) -> Vec<PoolCard> {
    build_catalog_pool(cards, card_texts, |card| {
        card.pool_minion || card.pool_spell
    })
}

#[cfg(feature = "cinder")]
#[allow(dead_code)] // Used by Cinder's catalog loader.
pub fn build_season_15_preview_pool(
    cards: &[bg_card_db::Card],
    card_texts: &HashMap<String, String>,
) -> Vec<PoolCard> {
    use bg_sim_core::season_15::{card_changes, returns_to_pool, rotates_out};

    let mut pool = build_catalog_pool(cards, card_texts, |card| {
        (card.pool_minion
            || card.pool_spell
            || returns_to_pool(&card.id)
            || card.id == "BG34_Giant_362")
            && !rotates_out(&card.id)
    });
    // Also filter the bundled fallback when a catalog could not be loaded.
    pool.retain(|card| !rotates_out(&card.id));
    for card in &mut pool {
        let normal = card_changes(&card.id, false);
        let golden = card_changes(&card.id, true);
        card.tier = normal.tier.unwrap_or(card.tier);
        card.attack = normal.attack.unwrap_or(card.attack);
        card.health = normal.health.unwrap_or(card.health);
        card.cost = normal.cost.unwrap_or(card.cost);
        card.golden_attack = golden.attack.unwrap_or(card.golden_attack);
        card.golden_health = golden.health.unwrap_or(card.golden_health);
        if card.id == "BG34_Giant_362" {
            card.rules = t(
                "Deathrattle: Cast Goldrinn's Blessing twice.",
                "Предсмертный хрип: дважды применяет «Благословение Голдринна».",
            )
            .to_owned();
            card.golden_rules = t(
                "Deathrattle: Cast Goldrinn's Blessing four times.",
                "Предсмертный хрип: применяет «Благословение Голдринна» 4 раза.",
            )
            .to_owned();
        } else if matches!(card.id.as_str(), "BG31_301" | "BGS_121") {
            card.mechanics.retain(|tag| tag != "Battlecry");
        } else if card.id == "BG36_854" && !card.mechanics.iter().any(|tag| tag == "Battlecry") {
            card.mechanics.push("Battlecry".to_owned());
        }
    }
    sort_pool(&mut pool);
    pool
}

fn build_catalog_pool(
    cards: &[bg_card_db::Card],
    card_texts: &HashMap<String, String>,
    in_pool: impl Fn(&bg_card_db::Card) -> bool,
) -> Vec<PoolCard> {
    let bundled = load_bg36_pool();
    if cards.is_empty() {
        return bundled;
    }

    let bundled_by_id: HashMap<String, PoolCard> =
        bundled.into_iter().map(|c| (c.id.clone(), c)).collect();
    let cards_by_dbf: HashMap<u32, &bg_card_db::Card> =
        cards.iter().map(|c| (c.dbf_id, c)).collect();

    let mut out = Vec::new();
    for card in cards {
        if !in_pool(card) || card.buddy {
            continue;
        }
        let Some(tier) = card.tier else {
            continue;
        };
        let golden = card
            .golden_dbf_id
            .and_then(|id| cards_by_dbf.get(&id).copied());
        let golden_id = golden.map(|g| g.id.clone());
        if let Some(existing) = bundled_by_id.get(&card.id) {
            let mut existing = existing.clone();
            if !card.name.is_empty() {
                existing.name = card.name.clone();
            }
            if let Some(txt) = card_texts
                .get(&card.id)
                .map(|s| clean_hs_rules_text(s))
                .filter(|s| !s.is_empty())
            {
                existing.rules = txt;
            }
            if let Some(g_txt) = golden
                .and_then(|g| card_texts.get(&g.id))
                .or_else(|| card_texts.get(&format!("{}_G", card.id)))
                .or_else(|| card_texts.get(&card.id))
                .map(|s| clean_hs_rules_text(s))
                .filter(|s| !s.is_empty())
            {
                existing.golden_rules = g_txt;
            }
            existing.tier = tier;
            existing.cost = card.cost.unwrap_or(existing.cost);
            existing.attack = card.attack.unwrap_or(existing.attack);
            existing.health = card.health.unwrap_or(existing.health);
            existing.golden_attack = golden
                .and_then(|g| g.attack)
                .unwrap_or(existing.golden_attack);
            existing.golden_health = golden
                .and_then(|g| g.health)
                .unwrap_or(existing.golden_health);
            existing.golden_id = golden_id;
            existing.duos_exclusive = card.duos_exclusive;
            enrich_card_mechanics(
                &existing.id,
                &existing.rules,
                &card.mechanics,
                &mut existing.mechanics,
            );
            out.push(existing);
            continue;
        }
        let is_spell = (card.pool_spell && !card.pool_minion) || card.kind == "BATTLEGROUND_SPELL";
        let races: Vec<String> = if is_spell {
            vec!["SPELL".to_owned()]
        } else {
            let mut normalized: Vec<String> = card
                .races
                .iter()
                .filter_map(|tag| {
                    CardTypeFilter::from_race_tag(tag).map(|tf| tf.race_key().to_owned())
                })
                .collect();
            if normalized.is_empty() {
                normalized.push("NEUTRAL".to_owned());
            }
            normalized
        };
        let attack = card.attack.unwrap_or(0);
        let health = card.health.unwrap_or(0);
        let golden_attack = golden.and_then(|g| g.attack).unwrap_or(attack * 2);
        let golden_health = golden.and_then(|g| g.health).unwrap_or(health * 2);
        let rules = card_texts
            .get(&card.id)
            .map(|s| clean_hs_rules_text(s))
            .unwrap_or_default();
        let mut mechanics = Vec::new();
        enrich_card_mechanics(&card.id, &rules, &card.mechanics, &mut mechanics);
        let is_elite = card.mechanics.iter().any(|m| m == "ELITE");
        let golden_rules = golden
            .and_then(|g| card_texts.get(&g.id))
            .or_else(|| card_texts.get(&format!("{}_G", card.id)))
            .or_else(|| card_texts.get(&card.id))
            .map(|s| clean_hs_rules_text(s))
            .unwrap_or_default();

        out.push(PoolCard {
            id: card.id.clone(),
            name: card.name.clone(),
            tier,
            races,
            is_spell,
            is_elite,
            cost: card.cost.unwrap_or(3),
            attack,
            health,
            golden_attack,
            golden_health,
            rules,
            golden_rules,
            mechanics,
            golden_id,
            duos_exclusive: card.duos_exclusive,
        });
    }

    if out.is_empty() {
        return load_bg36_pool();
    }
    sort_pool(&mut out);
    out
}

fn sort_pool(pool: &mut [PoolCard]) {
    pool.sort_unstable_by(|a, b| {
        a.tier
            .cmp(&b.tier)
            .then_with(|| a.is_spell.cmp(&b.is_spell))
            .then_with(|| a.name.cmp(&b.name))
            .then_with(|| a.id.cmp(&b.id))
    });
}

#[cfg(feature = "cinder")]
fn clean_hs_rules_text(raw: &str) -> String {
    let base = raw.split('@').next().unwrap_or(raw);
    let cleaned = base
        .replace("[x]", "")
        .replace("<b>", "")
        .replace("</b>", "")
        .replace("<i>", "")
        .replace("</i>", "")
        .replace(['$', '#'], "")
        .replace(['_', '\r', '\n'], " ");
    cleaned.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn push_unique_mechanic(out: &mut Vec<String>, label: &str) {
    if !out.iter().any(|existing| existing == label) {
        out.push(label.to_owned());
    }
}

fn enrich_card_mechanics(
    card_id: &str,
    rules: &str,
    raw_mechanics: &[String],
    out: &mut Vec<String>,
) {
    for raw in raw_mechanics {
        let label = match raw.as_str() {
            "BATTLECRY" => "Battlecry",
            "DEATHRATTLE" => "Deathrattle",
            "AVENGE" => "Avenge",
            "BACON_RALLY" => "Rally",
            "DIVINE_SHIELD" => "Divine Shield",
            "TAUNT" => "Taunt",
            "RESILIENT" | "KEYWORD_RESILIENT" | "BACON_RESILIENT" => "Resilient",
            "MISSION" | "BACON_MISSION" => "Mission",
            "ACTIVATE" | "HAS_ACTIVATE_POWER" => "Activate",
            "END_OF_TURN" | "END_OF_TURN_TRIGGER" => "End Of Turn",
            "START_OF_COMBAT" => "Start Of Combat",
            _ => continue,
        };
        push_unique_mechanic(out, label);
    }
    let lower = rules.to_lowercase();
    for (prefix, label) in [
        ("resilient.", "Resilient"),
        ("стойкость.", "Resilient"),
        ("mission:", "Mission"),
        ("миссия:", "Mission"),
        ("activate (", "Activate"),
        ("активация (", "Activate"),
    ] {
        if lower
            .split(". ")
            .any(|sentence| sentence.starts_with(prefix))
            || lower == prefix.trim_end_matches('.')
        {
            push_unique_mechanic(out, label);
        }
    }
    if card_id == "BG26_ICC_901"
        || lower.contains("end of turn")
        || lower.contains("end of your turn")
        || lower.contains("конца хода")
        || lower.contains("конце вашего хода")
    {
        push_unique_mechanic(out, "End Of Turn");
    }
    if lower.contains("start of combat") || lower.contains("начале боя") {
        push_unique_mechanic(out, "Start Of Combat");
    }
}

#[allow(dead_code)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CombatBarPhase {
    #[default]
    Waiting,
    CurrentCombat,
    PreviousCombat,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CombatOdds {
    pub lethal_win_pct: f32,
    pub win_pct: f32,
    pub tie_pct: f32,
    pub loss_pct: f32,
    pub lethal_loss_pct: f32,
    pub avg_dealt: f32,
    pub avg_taken: f32,
    pub bar_phase: CombatBarPhase,
    pub avg_dmg_dealt: (u8, u8),
    pub avg_dmg_taken: (u8, u8),
    pub partial_effects: usize,
    pub calculating: bool,
}

impl CombatOdds {
    /// Screenshot 1 exact odds: 0% lethal / 0% win / 74.8% tie / 25.2% loss / 0% lethal, 0 dealt / 2 taken.
    pub fn early_tie_sample() -> Self {
        Self {
            lethal_win_pct: 0.0,
            win_pct: 0.0,
            tie_pct: 74.8,
            loss_pct: 25.2,
            lethal_loss_pct: 0.0,
            avg_dealt: 0.0,
            avg_taken: 2.0,
            bar_phase: CombatBarPhase::CurrentCombat,
            avg_dmg_dealt: (0, 0),
            avg_dmg_taken: (2, 2),
            partial_effects: 0,
            calculating: false,
        }
    }

    /// Late-game combat sample with non-zero lethal & dealt/taken averages so both bright & dim states can be previewed.
    pub fn late_combat_sample() -> Self {
        Self {
            lethal_win_pct: 14.2,
            win_pct: 68.4,
            tie_pct: 9.1,
            loss_pct: 22.5,
            lethal_loss_pct: 3.4,
            avg_dealt: 11.4,
            avg_taken: 4.2,
            bar_phase: CombatBarPhase::CurrentCombat,
            avg_dmg_dealt: (11, 12),
            avg_dmg_taken: (4, 4),
            partial_effects: 0,
            calculating: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TierProgress {
    pub reached_turn: u8,
    pub triples: u8,
}

#[allow(dead_code)]
#[derive(Clone, Debug)]
pub struct LeaderboardOpponent {
    pub place: u8,
    pub seat: Option<u8>,
    pub hero_id: String,
    pub hero_name: String,
    pub tier: u8,
    pub hp: u16,
    pub armor: u16,
    pub turns_ago: Option<u8>,
    pub is_next_opponent: bool,
    pub is_last_opponent: bool,
    pub is_local: bool,
    pub board: Vec<Minion>,
    pub tier_history: [Option<TierProgress>; 6],
}

impl PartialEq for LeaderboardOpponent {
    fn eq(&self, other: &Self) -> bool {
        self.place == other.place
            && self.seat == other.seat
            && self.hero_id == other.hero_id
            && self.hero_name == other.hero_name
            && self.tier == other.tier
            && self.hp == other.hp
            && self.armor == other.armor
            && self.turns_ago == other.turns_ago
            && self.is_next_opponent == other.is_next_opponent
            && self.is_last_opponent == other.is_last_opponent
            && self.is_local == other.is_local
            && self.tier_history == other.tier_history
            && self.board.len() == other.board.len()
            && self.board.iter().zip(&other.board).all(|(a, b)| {
                a.entity_id == b.entity_id
                    && a.card_id == b.card_id
                    && a.position == b.position
                    && a.attack == b.attack
                    && a.health == b.health
                    && a.keywords == b.keywords
                    && a.golden == b.golden
                    && a.tavern_tier == b.tavern_tier
            })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OverlayCounter {
    pub id: &'static str,
    pub title: String,
    pub value: String,
    pub icon_card_id: String,
    pub tooltip: String,
    pub sort_value: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct OverlayState {
    pub phase: OverlayPhase,
    pub turn: u8,
    pub tier7_active: bool,
    pub is_duos: bool,
    pub odds: CombatOdds,
    pub partial_details: Vec<String>,
    pub active_tribes: Vec<CardTypeFilter>,
    pub banned_tribes: Vec<&'static str>,
    pub leaderboard: Vec<LeaderboardOpponent>,
    pub counters: Vec<OverlayCounter>,
    pub choice_open: bool,
    pub highlight_last_opponent: bool,
    pub combat_est_secs: Option<u16>,
}

impl OverlayState {
    pub fn sample_bg36_lobby() -> Self {
        Self {
            phase: OverlayPhase::Combat,
            turn: 9,
            tier7_active: false,
            is_duos: false,
            odds: CombatOdds::early_tie_sample(),
            partial_details: Vec::new(),
            active_tribes: CardTypeFilter::ACTIVE_TRIBES.to_vec(),
            banned_tribes: vec!["Demons", "Mechs", "Murlocs", "Naga", "Quilboar", "Undead"],
            leaderboard: sample_leaderboard(),
            counters: vec![
                OverlayCounter {
                    id: "tavern_spells_buff",
                    title: "Tavern Spells".to_owned(),
                    value: "+8 / +8".to_owned(),
                    icon_card_id: "BG28_168".to_owned(),
                    tooltip: "Tavern spells give an extra +8 / +8".to_owned(),
                    sort_value: 16,
                },
                OverlayCounter {
                    id: "blood_gem",
                    title: "Blood Gem".to_owned(),
                    value: "+4 / +4".to_owned(),
                    icon_card_id: "BG20_GEM".to_owned(),
                    tooltip: "Blood Gems give +4 / +4".to_owned(),
                    sort_value: 8,
                },
                OverlayCounter {
                    id: "gold_next_turn",
                    title: "Gold Next Turn".to_owned(),
                    value: "+0 (+3)".to_owned(),
                    icon_card_id: "BG28_800".to_owned(),
                    tooltip: "+0 guaranteed gold next turn (+3 with Overconfidence)".to_owned(),
                    sort_value: 3,
                },
            ],
            choice_open: false,
            highlight_last_opponent: false,
            combat_est_secs: Some(38),
        }
    }
}

fn mk(pos: u8, card_id: &str, atk: i32, hp: i32, golden: bool, tier: u8, kws: &[&str]) -> Minion {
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
        keywords: kws.iter().map(|s| (*s).to_owned()).collect(),
        golden: Some(golden),
        tavern_tier: Some(tier),
        enchantments: Vec::new(),
    }
}

fn tp(reached_turn: u8, triples: u8) -> Option<TierProgress> {
    Some(TierProgress {
        reached_turn,
        triples,
    })
}

fn sample_leaderboard() -> Vec<LeaderboardOpponent> {
    vec![
        LeaderboardOpponent {
            place: 1,
            seat: Some(1),
            hero_id: "BG20_HERO_283".into(),
            hero_name: "Galewing".into(),
            tier: 5,
            hp: 30,
            armor: 8,
            turns_ago: Some(2),
            is_next_opponent: false,
            is_last_opponent: false,
            is_local: false,
            board: vec![
                mk(1, "BG36_245", 42, 68, true, 4, &["DIVINE_SHIELD"]),
                mk(2, "BG29_813", 38, 54, false, 4, &["DIVINE_SHIELD"]),
                mk(
                    3,
                    "BG21_015",
                    86,
                    124,
                    true,
                    2,
                    &["DIVINE_SHIELD", "REBORN"],
                ),
                mk(4, "BG36_242", 34, 46, false, 4, &[]),
                mk(5, "BG24_500", 28, 32, false, 3, &["TAUNT"]),
                mk(6, "BGS_041", 44, 52, false, 5, &[]),
            ],
            tier_history: [tp(1, 0), tp(2, 0), tp(4, 1), tp(6, 0), tp(8, 1), None],
        },
        LeaderboardOpponent {
            place: 2,
            seat: Some(2),
            hero_id: "TB_BaconShop_HERO_18".into(),
            hero_name: "Patches the Pirate".into(),
            tier: 5,
            hp: 28,
            armor: 5,
            turns_ago: Some(1),
            is_next_opponent: false,
            is_last_opponent: true,
            is_local: false,
            board: vec![
                mk(1, "BG26_817", 74, 56, true, 4, &["CLEAVE", "WINDFURY"]),
                mk(
                    2,
                    "BG34_765",
                    92,
                    64,
                    false,
                    6,
                    &["DIVINE_SHIELD", "BACON_RALLY"],
                ),
                mk(3, "BG31_820", 48, 162, true, 6, &["TAUNT"]),
                mk(4, "BG33_828", 44, 52, false, 5, &["DEATHRATTLE", "REBORN"]),
                mk(5, "BG27_005", 36, 40, false, 3, &[]),
            ],
            tier_history: [tp(1, 0), tp(2, 0), tp(4, 0), tp(6, 1), tp(8, 0), None],
        },
        LeaderboardOpponent {
            place: 3,
            seat: Some(3),
            hero_id: "TB_BaconShop_HERO_49".into(),
            hero_name: "Millhouse Manastorm".into(),
            tier: 4,
            hp: 26,
            armor: 3,
            turns_ago: Some(3),
            is_next_opponent: false,
            is_last_opponent: false,
            is_local: false,
            board: vec![
                mk(
                    1,
                    "BG34_858",
                    62,
                    74,
                    false,
                    5,
                    &["DIVINE_SHIELD", "WINDFURY"],
                ),
                mk(2, "BG31_812", 44, 52, true, 4, &["DIVINE_SHIELD"]),
                mk(3, "BG31_810", 38, 42, false, 6, &[]),
                mk(4, "BG26_175", 54, 58, false, 6, &["DIVINE_SHIELD", "TAUNT"]),
            ],
            tier_history: [tp(1, 0), tp(2, 1), tp(4, 0), tp(6, 0), None, None],
        },
        LeaderboardOpponent {
            place: 4,
            seat: Some(4),
            hero_id: "BG22_HERO_007".into(),
            hero_name: "Queen Azshara".into(),
            tier: 4,
            hp: 24,
            armor: 0,
            turns_ago: None,
            is_next_opponent: false,
            is_last_opponent: false,
            is_local: false,
            board: Vec::new(),
            tier_history: [tp(1, 0), tp(3, 0), tp(5, 1), tp(7, 1), None, None],
        },
        LeaderboardOpponent {
            place: 5,
            seat: Some(5),
            hero_id: "TB_BaconShop_HERO_41".into(),
            hero_name: "Reno Jackson".into(),
            tier: 5,
            hp: 22,
            armor: 4,
            turns_ago: Some(1),
            is_next_opponent: true,
            is_last_opponent: false,
            is_local: false,
            board: vec![
                mk(1, "BG34_322", 64, 88, true, 5, &["TAUNT", "REBORN"]),
                mk(2, "BG32_204", 38, 44, false, 5, &["DEATHRATTLE", "REBORN"]),
                mk(3, "BG31_809", 34, 42, false, 4, &["DEATHRATTLE"]),
                mk(4, "BG34_321", 52, 56, false, 6, &["CLEAVE"]),
                mk(5, "BG24_005", 72, 76, true, 6, &["REBORN", "TAUNT"]),
                mk(6, "BG25_354", 14, 28, true, 5, &[]),
            ],
            tier_history: [tp(1, 0), tp(2, 0), tp(4, 0), tp(6, 1), tp(8, 2), None],
        },
        LeaderboardOpponent {
            place: 6,
            seat: Some(6),
            hero_id: "TB_BaconShop_HERO_58".into(),
            hero_name: "Malygos".into(),
            tier: 4,
            hp: 30,
            armor: 12,
            turns_ago: Some(0),
            is_next_opponent: false,
            is_last_opponent: false,
            is_local: true,
            board: vec![
                mk(1, "BG36_245", 24, 38, true, 4, &["DIVINE_SHIELD"]),
                mk(2, "BG29_813", 18, 32, false, 4, &["DIVINE_SHIELD"]),
                mk(3, "BG21_015", 52, 76, true, 2, &["DIVINE_SHIELD"]),
                mk(4, "BG24_500", 16, 22, false, 3, &["TAUNT"]),
            ],
            tier_history: [tp(1, 0), tp(2, 0), tp(4, 0), tp(6, 1), None, None],
        },
        LeaderboardOpponent {
            place: 7,
            seat: Some(7),
            hero_id: "BG24_HERO_100".into(),
            hero_name: "Sire Denathrius".into(),
            tier: 4,
            hp: 15,
            armor: 0,
            turns_ago: None,
            is_next_opponent: false,
            is_last_opponent: false,
            is_local: false,
            board: Vec::new(),
            tier_history: [tp(1, 0), tp(2, 0), tp(5, 0), tp(7, 2), None, None],
        },
        LeaderboardOpponent {
            place: 8,
            seat: Some(8),
            hero_id: "TB_BaconShop_HERO_74".into(),
            hero_name: "Forest Warden Omu".into(),
            tier: 6,
            hp: 9,
            armor: 0,
            turns_ago: Some(4),
            is_next_opponent: false,
            is_last_opponent: false,
            is_local: false,
            board: vec![
                mk(1, "BG35_814", 26, 28, false, 1, &[]),
                mk(2, "BG29_888", 22, 34, true, 1, &[]),
                mk(3, "BG26_963", 18, 22, false, 2, &[]),
                mk(4, "BG36_360", 34, 38, false, 1, &["DIVINE_SHIELD"]),
                mk(5, "BG32_111", 46, 52, false, 5, &["TAUNT"]),
            ],
            tier_history: [tp(1, 0), tp(2, 0), tp(4, 0), tp(5, 1), tp(7, 0), tp(9, 1)],
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::PoolCard;

    #[test]
    fn pool_card_golden_render_candidates_prefers_catalog_golden_id() {
        let legacy = PoolCard {
            id: "BGS_041".to_owned(),
            name: "Brann Bronzebeard".to_owned(),
            tier: 5,
            races: vec!["NEUTRAL".to_owned()],
            is_spell: false,
            is_elite: true,
            cost: 3,
            attack: 2,
            health: 4,
            golden_attack: 4,
            golden_health: 8,
            rules: String::new(),
            golden_rules: String::new(),
            mechanics: Vec::new(),
            golden_id: Some("TB_BaconUps_109".to_owned()),
            duos_exclusive: false,
        };
        assert_eq!(
            legacy.golden_render_candidates(),
            vec![
                "TB_BaconUps_109_triple".to_owned(),
                "BGS_041_G_triple".to_owned(),
            ]
        );

        let modern = PoolCard {
            id: "BG29_813".to_owned(),
            golden_id: None,
            ..legacy
        };
        assert_eq!(
            modern.golden_render_candidates(),
            vec!["BG29_813_G_triple".to_owned()]
        );
    }

    #[test]
    fn cards_snapshot_ru_parses_and_updates_pool_entries() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../assets/cards_snapshot_ruRU.json");
        let bytes = std::fs::read(&path)
            .unwrap_or_else(|e| panic!("failed to read {}: {e}", path.display()));
        let rows = bg_card_db::import_with_text_slice(&bytes).expect("parse ruRU card catalog");
        let mut cards = Vec::with_capacity(rows.len());
        let mut texts = std::collections::HashMap::with_capacity(rows.len());
        for (card, text_opt) in rows {
            if let Some(txt) = text_opt {
                texts.insert(card.id.clone(), txt);
            }
            cards.push(card);
        }
        let leeroy = cards
            .iter()
            .find(|c| c.id == "BG23_318")
            .expect("BG23_318 must be present in ruRU catalog");
        assert_eq!(leeroy.name, "Лирой Бесшабашный");
        assert!(leeroy.dbf_id > 0);

        let pool = super::build_pool_from_cards(&cards, &texts);
        let pool_leeroy = pool
            .iter()
            .find(|c| c.id == "BG23_318")
            .expect("BG23_318 must be in built Battlegrounds pool");
        assert_eq!(
            pool_leeroy.name, "Лирой Бесшабашный",
            "build_pool_from_cards must apply localized name over bundled bg36_pool.json"
        );
        assert!(
            !pool_leeroy.rules.is_empty(),
            "localized Russian rules text should be preserved on pool entry"
        );
    }

    #[test]
    fn drakkari_enchanter_and_end_of_turn_cards_carry_end_of_turn_mechanic() {
        let bundled = super::load_bg36_pool();
        let drakkari = bundled
            .iter()
            .find(|c| c.id == "BG26_ICC_901")
            .expect("Drakkari Enchanter must be in bundled pool");
        assert!(
            drakkari.mechanics.iter().any(|m| m == "End Of Turn"),
            "Drakkari Enchanter should include End Of Turn mechanic: {:?}",
            drakkari.mechanics
        );

        let cards = vec![
            bg_card_db::Card {
                id: "BG26_ICC_901".to_owned(),
                dbf_id: 101314,
                name: "Вдохновительница Драккари".to_owned(),
                kind: "MINION".to_owned(),
                tier: Some(5),
                attack: Some(1),
                health: Some(5),
                cost: None,
                races: Vec::new(),
                mechanics: vec!["AURA".to_owned()],
                pool_minion: true,
                pool_spell: false,
                buddy: false,
                duos_exclusive: false,
                hero_dbf_id: None,
                normal_dbf_id: None,
                golden_dbf_id: Some(101315),
            },
            bg_card_db::Card {
                id: "BG_TEST_EOT".to_owned(),
                dbf_id: 999001,
                name: "Test End Of Turn".to_owned(),
                kind: "MINION".to_owned(),
                tier: Some(3),
                attack: Some(3),
                health: Some(4),
                cost: None,
                races: Vec::new(),
                mechanics: vec!["END_OF_TURN_TRIGGER".to_owned()],
                pool_minion: true,
                pool_spell: false,
                buddy: false,
                duos_exclusive: false,
                hero_dbf_id: None,
                normal_dbf_id: None,
                golden_dbf_id: None,
            },
        ];
        let mut texts = std::collections::HashMap::new();
        texts.insert(
            "BG26_ICC_901".to_owned(),
            "Ваши эффекты конца хода срабатывают дважды.".to_owned(),
        );
        texts.insert(
            "BG_TEST_EOT".to_owned(),
            "At the end of your turn, gain +1/+1.".to_owned(),
        );
        let built = super::build_pool_from_cards(&cards, &texts);
        for id in ["BG26_ICC_901", "BG_TEST_EOT"] {
            let entry = built.iter().find(|c| c.id == id).unwrap();
            assert!(
                entry.mechanics.iter().any(|m| m == "End Of Turn"),
                "{id} missing End Of Turn mechanic: {:?}",
                entry.mechanics
            );
        }
    }
}
