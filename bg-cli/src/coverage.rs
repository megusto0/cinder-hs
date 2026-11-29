//! `sim_coverage.md`: support status of every Battlegrounds object a fight can contain.

use anyhow::{Result, ensure};
use bg_sim_core::support::{Support, status};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{Read, Write},
};

const GROUPS: [(&str, &str); 10] = [
    ("minions", "Shop-pool minions and their golden versions"),
    ("buddies", "Buddies"),
    ("spells", "Shop-pool Tavern spells"),
    ("hero_powers", "Hero powers of selectable heroes"),
    ("trinkets", "Trinkets"),
    ("anomalies", "Anomalies"),
    ("quest_rewards", "Quest rewards"),
    ("heroes", "Selectable heroes"),
    ("quests", "Quests"),
    ("non_shop_combat", "Non-Shop Combat Entities"),
];

const ORDER: [Support; 3] = [
    Support::Missing,
    Support::Implemented,
    Support::NoCombatEffect,
];

struct Row<'a> {
    card: &'a Value,
    support: Support,
    detail: String,
}

fn field<'a>(card: &'a Value, name: &str) -> &'a str {
    card.get(name).and_then(Value::as_str).unwrap_or_default()
}

fn flag(card: &Value, name: &str) -> bool {
    card.get(name).and_then(Value::as_bool).unwrap_or(false)
}

fn dbf(card: &Value, name: &str) -> Option<u64> {
    card.get(name).and_then(Value::as_u64)
}

fn clean(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut tag = false;
    for character in text.replace("[x]", "").chars() {
        match character {
            '<' => tag = true,
            '>' => tag = false,
            '\n' => plain.push(' '),
            '|' if !tag => plain.push_str(r"\|"),
            _ if !tag => plain.push(character),
            _ => {}
        }
    }
    let plain = plain.split_whitespace().collect::<Vec<_>>().join(" ");
    match plain.char_indices().nth(140) {
        Some((cut, _)) => format!("{}…", &plain[..cut]),
        None => plain,
    }
}

fn is_non_shop_combat_entity(id: &str, kind: &str) -> bool {
    let is_deity = matches!(
        id,
        "BG_OldGod"
            | "BG_OldGod_e"
            | "BGFYM_000"
            | "BGFYM_000_G"
            | "BGFYM_000e"
            | "BGFYM_011"
            | "BGFYM_011_G"
            | "BGFYM_011e"
            | "BGFYM_002t"
            | "BGFYM_002t_G"
    );
    let is_secret = id.starts_with("TB_Bacon_Secrets_");
    let is_hero_token = id.starts_with("TB_BaconShop_HP_105t")
        || id == "TB_BaconUps_307"
        || id.starts_with("BG31_HERO_801pt")
        || id.starts_with("BG31_HERO_802pt")
        || id.starts_with("BG31_HERO_811t")
        || matches!(id, "BG25_HERO_100pt" | "BG25_HERO_100pt_G")
        || matches!(
            id,
            "BG21_HERO_030t"
                | "BG21_HERO_030t_G"
                | "BG21_HERO_030te"
                | "BG21_HERO_030pe"
                | "BGS_006"
        );
    let is_trinket_retired_or_timewarped = matches!(
        id,
        "BG34_Giant_031"
            | "BG34_Giant_031_G"
            | "BG34_Giant_314"
            | "BG34_Giant_314_G"
            | "BG34_Giant_330"
            | "BG34_Giant_330_G"
            | "BG34_Giant_072"
            | "BG34_Giant_072_G"
            | "BG34_Giant_035"
            | "BG34_Giant_035_G"
            | "BG27_513"
            | "BG27_513_G"
            | "BGS_078"
            | "TB_BaconUps_135"
            | "BG26_801"
            | "BG26_801_G"
            | "BG26_350"
            | "BG26_350_G"
            | "BG_OG_221"
            | "TB_BaconUps_014"
            | "BG26_888"
            | "BG26_888_G"
            | "BG26_157"
            | "BG26_157_G"
            | "BG30_119"
            | "BG30_119_G"
            | "BG21_006"
            | "BG21_006_G"
            | "BG_BOT_606"
            | "TB_BaconUps_028"
            | "BG33_840"
            | "BG33_840_G"
            | "BG29_801"
            | "BG29_801_G"
            | "BG34_920"
            | "BG34_920_G"
    );
    let is_dark_gift_enchantment = id.starts_with("BG36_MidGameEffect_")
        && kind == "ENCHANTMENT"
        && bg_sim_core::relevance::lookup(id).is_some_and(|entry| {
            entry.relevance != bg_sim_core::relevance::Relevance::NoCombatEffect
        });
    is_deity
        || is_secret
        || is_hero_token
        || is_trinket_retired_or_timewarped
        || is_dark_gift_enchantment
}

/// Selectable pool entries and seasonal objects recorded by HearthstoneJSON.
fn group(card: &Value, goldens: &BTreeSet<u64>, hero_powers: &BTreeSet<u64>) -> Option<usize> {
    let id = dbf(card, "dbfId")?;
    let card_id = field(card, "id");
    let kind = field(card, "type");
    if flag(card, "isBattlegroundsBuddy") {
        return Some(1);
    }
    if flag(card, "isBattlegroundsPoolMinion") || goldens.contains(&id) {
        return Some(0);
    }
    if flag(card, "isBattlegroundsPoolSpell") {
        return Some(2);
    }
    if kind == "HERO_POWER" && hero_powers.contains(&id) {
        return Some(3);
    }
    if kind == "BATTLEGROUND_TRINKET" && !field(card, "spellSchool").is_empty() {
        return Some(4);
    }
    if kind == "BATTLEGROUND_ANOMALY" {
        return Some(5);
    }
    if kind == "BATTLEGROUND_QUEST_REWARD" {
        return Some(6);
    }
    if kind == "HERO" && flag(card, "battlegroundsHero") {
        return Some(7);
    }
    if kind == "SPELL"
        && field(card, "set") == "BATTLEGROUNDS"
        && (field(card, "text").contains("<b>Quest:</b>")
            || card
                .get("mechanics")
                .and_then(Value::as_array)
                .is_some_and(|tags| tags.iter().any(|tag| tag.as_str() == Some("QUEST"))))
    {
        return Some(8);
    }
    is_non_shop_combat_entity(card_id, kind).then_some(9)
}

pub fn write_report(input: impl Read, mut output: impl Write) -> Result<()> {
    let cards: Vec<Value> = serde_json::from_reader(input)?;
    let goldens: BTreeSet<_> = cards
        .iter()
        .filter(|card| {
            flag(card, "isBattlegroundsPoolMinion") || flag(card, "isBattlegroundsBuddy")
        })
        .filter_map(|card| dbf(card, "battlegroundsPremiumDbfId"))
        .collect();
    let hero_powers: BTreeSet<_> = cards
        .iter()
        .filter(|card| flag(card, "battlegroundsHero"))
        .filter_map(|card| dbf(card, "heroPowerDbfId"))
        .collect();
    let mut groups: [Vec<Row>; GROUPS.len()] = Default::default();
    let mut seen = BTreeSet::new();
    for card in &cards {
        let Some(index) = group(card, &goldens, &hero_powers) else {
            continue;
        };
        let id = field(card, "id");
        if !seen.insert(id) {
            continue;
        }
        let mechanics: Vec<String> = card
            .get("mechanics")
            .and_then(Value::as_array)
            .map(|tags| {
                tags.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        let (support, detail) = status(id, field(card, "type"), &mechanics);
        let (support, detail) = match support {
            Support::Partial => (Support::Missing, format!("Partial support · {detail}")),
            Support::BeforeFirstAttack => (
                Support::Missing,
                format!("Applied before first attack in recorded fights · {detail}"),
            ),
            _ => (support, detail),
        };
        groups[index].push(Row {
            card,
            support,
            detail,
        });
    }
    ensure!(
        !groups[0].is_empty(),
        "no Battlegrounds pool minions in the snapshot"
    );

    let mut totals = BTreeMap::new();
    for row in groups.iter().flatten() {
        *totals.entry(row.support).or_insert(0) += 1;
    }
    writeln!(
        output,
        "# Simulator coverage\n\n\
         Generated by `tavern-trace-bg sim-coverage` from a HearthstoneJSON snapshot. \
         `implemented` means all combat effects are modeled. `no_combat_effect` means the card \
         has no effect on the fight. `missing` includes partial support and opening effects \
         that rely on the state recorded at the first attack. Detail records those cases. \
         Audit eligibility depends on whether each recorded fight has unsupported effects.\n\n\
         The pool and hero sections use HearthstoneJSON's Battlegrounds flags. HearthstoneJSON \
         has no equivalent flag for trinkets, anomalies, quests or quest rewards. Those sections \
         include all such entries in the snapshot, including retired ones. Token stats and \
         keywords are defined by each summon rule.\n"
    )?;
    let counts =
        ORDER.map(|support| format!("{} {}", totals.get(&support).unwrap_or(&0), support.label()));
    writeln!(
        output,
        "**Total:** {}\n\n| Group | {} |",
        counts.join(" · "),
        ORDER.map(Support::label).join(" | ")
    )?;
    writeln!(output, "| --- |{}", " ---: |".repeat(ORDER.len()))?;
    for ((_, title), rows) in GROUPS.iter().zip(&groups) {
        let count = |support| rows.iter().filter(|row| row.support == support).count();
        writeln!(
            output,
            "| {title} | {} |",
            ORDER.map(|support| count(support).to_string()).join(" | ")
        )?;
    }
    for ((key, title), rows) in GROUPS.iter().zip(groups.iter_mut()) {
        let rank = |support| ORDER.iter().position(|order| *order == support);
        rows.sort_by(|a, b| {
            (
                rank(a.support),
                dbf(a.card, "techLevel"),
                field(a.card, "name"),
                field(a.card, "id"),
            )
                .cmp(&(
                    rank(b.support),
                    dbf(b.card, "techLevel"),
                    field(b.card, "name"),
                    field(b.card, "id"),
                ))
        });
        writeln!(output, "\n## {title} (`{key}`, {})\n", rows.len())?;
        writeln!(output, "| Status | Tier | Name | Card ID | Detail | Text |")?;
        writeln!(output, "| --- | --- | --- | --- | --- | --- |")?;
        for row in rows.iter() {
            writeln!(
                output,
                "| {} | {} | {} | `{}` | {} | {} |",
                row.support.label(),
                dbf(row.card, "techLevel").map_or_else(|| "-".into(), |tier| tier.to_string()),
                field(row.card, "name").replace('|', r"\|"),
                field(row.card, "id"),
                row.detail.replace('|', r"\|"),
                clean(field(row.card, "text")),
            )?;
        }
    }
    Ok(())
}
