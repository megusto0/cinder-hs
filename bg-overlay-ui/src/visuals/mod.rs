mod asset_cache;
mod minion_chip;

use self::{asset_cache::AssetCache, minion_chip::Chip};
use bg_card_db::Card;
use bg_state_engine::{Combat, Minion, Phase, Snapshot};
use eframe::egui::{self, Color32, Margin, Sense, Shape, Stroke};
use std::{cell::RefCell, path::PathBuf};

const MAX_BOARD: usize = 7;
const GOLD: Color32 = Color32::from_rgb(217, 167, 74);

pub struct Visuals {
    assets: RefCell<AssetCache>,
}

impl Visuals {
    pub fn new(ctx: egui::Context, local_art: Option<PathBuf>) -> Self {
        Self {
            assets: RefCell::new(AssetCache::new(ctx, local_art)),
        }
    }

    pub fn show_board(&self, ui: &mut egui::Ui, minions: &[Minion], cards: &[Card], cap: f32) {
        if minions.is_empty() {
            ui.weak("No visible minions recorded.");
            return;
        }
        let mut assets = self.assets.borrow_mut();
        assets.poll(ui.ctx());
        let gap = 2.0;
        let width = ((ui.available_width() - gap * (MAX_BOARD - 1) as f32) / MAX_BOARD as f32)
            .min(cap)
            .max(1.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for position in 1..=MAX_BOARD as u8 {
                if let Some(minion) = minions.iter().find(|minion| minion.position == position) {
                    let id = minion.card_id.as_deref().unwrap_or("Unknown card");
                    let card = cards
                        .binary_search_by_key(&id, |card| card.id.as_str())
                        .ok()
                        .map(|index| &cards[index]);
                    let entry = assets.metadata(id);
                    let name = card
                        .map(|value| value.name.as_str())
                        .or_else(|| entry.map(|value| value.name.as_str()))
                        .unwrap_or(id)
                        .to_owned();
                    let tier = minion
                        .tavern_tier
                        .or_else(|| card.and_then(|value| value.tier));
                    let tier = tier.or_else(|| entry.and_then(|value| value.tier));
                    Chip {
                        minion,
                        name: &name,
                        tier,
                        tribes: card.map_or(&[], |value| value.races.as_slice()),
                    }
                    .show(ui, width, &mut assets);
                } else {
                    let (rect, _) =
                        ui.allocate_exact_size(egui::vec2(width, width * 1.2), Sense::hover());
                    ui.painter().add(Shape::ellipse_stroke(
                        rect.min + egui::vec2(width * 0.5, width * 0.55),
                        egui::vec2(width * 0.29, width * 0.38),
                        Stroke::new(1.0, Color32::from_rgb(66, 55, 43)),
                    ));
                }
            }
        });
    }

    pub fn show_scout(
        &self,
        ui: &mut egui::Ui,
        scout: ScoutBoard<'_>,
        round: u32,
        cards: &[Card],
        cap: f32,
    ) {
        egui::Frame::new()
            .fill(Color32::from_rgb(18, 15, 11))
            .stroke(Stroke::new(1.0, Color32::from_rgb(55, 42, 28)))
            .corner_radius(6)
            .inner_margin(Margin::same(6))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let age = round.saturating_sub(scout.fight.round);
                    let freshness = match age {
                        0 => format!("Seen this round (round {})", scout.fight.round),
                        1 => format!("Seen 1 round ago (round {})", scout.fight.round),
                        _ => format!("Seen {age} rounds ago (round {})", scout.fight.round),
                    };
                    ui.colored_label(GOLD, freshness);
                    if scout.inferred {
                        ui.weak("Matchup inferred");
                    }
                });
                self.show_board(ui, &scout.fight.opposing, cards, cap);
            });
    }
}

#[derive(Clone, Copy)]
pub struct ScoutBoard<'a> {
    pub fight: &'a Combat,
    pub inferred: bool,
}

pub struct NextOpponent<'a> {
    pub seat: u8,
    pub last_seen: Option<ScoutBoard<'a>>,
}

pub fn next_opponent(snapshot: &Snapshot) -> Option<NextOpponent<'_>> {
    if snapshot.phase != Phase::Recruit {
        return None;
    }
    let seat = snapshot.next_opponent_seat.filter(|&seat| seat != 0)?;
    Some(NextOpponent {
        seat,
        last_seen: last_seen_by_seat(&snapshot.fights, seat, snapshot.round),
    })
}

fn last_seen_by_seat(fights: &[Combat], seat: u8, round: u32) -> Option<ScoutBoard<'_>> {
    let valid = |fight: &&Combat| fight.round <= round && fight.observed_ghost != Some(true);
    if let Some(fight) = fights
        .iter()
        .rev()
        .filter(valid)
        .find(|fight| fight.observed_opponent_seat == Some(seat))
    {
        return Some(ScoutBoard {
            fight,
            inferred: false,
        });
    }
    // Many logs record the scheduled matchup but omit the actual seat tag. An
    // identifiable hero lets us show that board as an explicitly inferred matchup.
    fights
        .iter()
        .rev()
        .filter(valid)
        .find(|fight| {
            fight.observed_opponent_seat.is_none()
                && fight.expected_opponent_seat == Some(seat)
                && fight.observed_opponent_hero.is_some()
        })
        .map(|fight| ScoutBoard {
            fight,
            inferred: true,
        })
}

pub fn last_seen_by_hero<'a>(snapshot: &'a Snapshot, hero: Option<&str>) -> Option<ScoutBoard<'a>> {
    let hero = hero?;
    let mut identities = snapshot
        .lobby_heroes
        .iter()
        .filter(|entry| entry.card_id.as_deref() == Some(hero));
    identities.next()?;
    if identities.next().is_some() {
        return None;
    }
    snapshot
        .fights
        .iter()
        .rev()
        .find(|fight| {
            fight.round <= snapshot.round
                && fight.observed_ghost != Some(true)
                && fight.observed_opponent_hero.as_deref() == Some(hero)
        })
        .map(|fight| ScoutBoard {
            fight,
            inferred: false,
        })
}

pub fn demo_board() -> Vec<Minion> {
    let examples: [(&str, i32, i32, &[&str], bool); MAX_BOARD] = [
        ("BG32_236", 1, 3, &[], false),
        ("BG25_010_G", 15, 19, &["REBORN", "DEATHRATTLE"], true),
        ("BG19_010", 32, 31, &["TAUNT", "DEATHRATTLE"], false),
        ("BG34_604", 54, 77, &["DIVINE_SHIELD", "WINDFURY"], false),
        ("BG23_318", 70, 106, &["VENOMOUS", "DEATHRATTLE"], false),
        ("BG33_828", 2300, 3280, &["CLEAVE"], false),
        (
            "DEMO_OFFLINE_CARD",
            50_000,
            60_000,
            &["TAUNT", "DIVINE_SHIELD"],
            true,
        ),
    ];
    examples
        .into_iter()
        .enumerate()
        .map(|(index, (id, attack, health, keywords, golden))| Minion {
            entity_id: index as u32 + 1,
            position: index as u8 + 1,
            card_id: Some(id.into()),
            attack: Some(attack),
            health: Some(health),
            keywords: keywords.iter().map(|&keyword| keyword.into()).collect(),
            golden: Some(golden),
            tavern_tier: Some(index as u8 + 1),
            enchantments: Vec::new(),
        })
        .collect()
}

pub struct Demo {
    visuals: Visuals,
    fight: Combat,
}

impl Demo {
    pub fn new(ctx: egui::Context, local_art: Option<PathBuf>) -> Self {
        ctx.set_visuals(egui::Visuals::dark());
        Self {
            visuals: Visuals::new(ctx, local_art),
            fight: Combat {
                round: 4,
                clock: String::new(),
                expected_opponent_seat: Some(3),
                observed_opponent_seat: Some(3),
                observed_opponent_hero: None,
                observed_ghost: Some(false),
                friendly: Vec::new(),
                opposing: demo_board(),
                setup: Default::default(),
                observed_damage: None,
                snapshot: None,
                start: None,
                combat_resolved: false,
                lookahead_revision: 0,
                estimated_combat_secs: None,
            },
        }
    }
}

impl eframe::App for Demo {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.heading("Last-seen warband");
            let scout = ScoutBoard {
                fight: &self.fight,
                inferred: false,
            };
            self.visuals.show_scout(ui, scout, 6, &[], 88.0);
            ui.add_space(12.0);
            ui.heading("In-game HUD");
            ui.allocate_ui_with_layout(
                egui::vec2(276.0, 80.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| self.visuals.show_scout(ui, scout, 6, &[], 36.0),
            );
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fight(round: u32, expected: u8, observed: Option<u8>, ghost: bool) -> Combat {
        Combat {
            round,
            clock: String::new(),
            expected_opponent_seat: Some(expected),
            observed_opponent_seat: observed,
            observed_opponent_hero: Some("DEMO_HERO".into()),
            observed_ghost: Some(ghost),
            friendly: Vec::new(),
            opposing: demo_board(),
            setup: Default::default(),
            observed_damage: None,
            snapshot: None,
            start: None,
            combat_resolved: false,
            lookahead_revision: 0,
            estimated_combat_secs: None,
        }
    }

    #[test]
    fn distinguishes_confirmed_scouting_from_expected_only_matchups() {
        let fights = [
            fight(2, 3, Some(3), false),
            fight(5, 3, None, false),
            fight(7, 3, Some(4), false),
            fight(8, 3, Some(3), true),
        ];
        let confirmed = last_seen_by_seat(&fights, 3, 9).unwrap();
        assert_eq!(confirmed.fight.round, 2);
        assert!(!confirmed.inferred);
        let inferred = last_seen_by_seat(&fights[1..], 3, 9).unwrap();
        assert_eq!(inferred.fight.round, 5);
        assert!(inferred.inferred);
        assert!(last_seen_by_seat(&fights[2..], 3, 9).is_none());
    }

    #[test]
    fn scout_uses_an_observed_replay_only_during_recruit_for_the_next_seat() {
        let mut tracker = bg_state_engine::Tracker::default();
        let log = include_str!("../../../examples/combat-demo.log")
            .replace(
                "tag=TURN value=2",
                "tag=NEXT_OPPONENT_PLAYER_ID value=9\nD 10:00:04.0000000 GameState.DebugPrintPower() - TAG_CHANGE Entity=GameEntity tag=TURN value=2",
            )
            .replace(
                "GameEntity tag=NEXT_OPPONENT_PLAYER_ID",
                "10 tag=NEXT_OPPONENT_PLAYER_ID",
            )
            .replace(
                "tag=BACON_COMBAT_PHASE_HERO value=1",
                "tag=BACON_COMBAT_PHASE_HERO value=1\nD 10:00:04.0000000 GameState.DebugPrintPower() - tag=BACON_CURRENT_COMBAT_PLAYER_ID value=9",
            )
            .replace("tag=STATE value=COMPLETE", "tag=TURN value=3");
        for line in log.lines() {
            tracker.ingest(line.as_bytes());
        }
        let mut snapshot = tracker.snapshot().unwrap();
        assert_eq!(snapshot.phase, Phase::Recruit);
        let scout = next_opponent(&snapshot).unwrap().last_seen.unwrap();
        assert!(!scout.inferred);
        assert_eq!(scout.fight.round, 1);
        assert_eq!(
            scout.fight.opposing[0].card_id.as_deref(),
            Some("DEMO_OPPONENT_MINION")
        );
        snapshot.next_opponent_seat = Some(8);
        assert!(next_opponent(&snapshot).unwrap().last_seen.is_none());
        snapshot.phase = Phase::Combat;
        assert!(next_opponent(&snapshot).is_none());
    }

    #[test]
    fn renders_at_dashboard_and_compact_hud_widths() {
        let ctx = egui::Context::default();
        let visuals = Visuals::new(ctx.clone(), None);
        let fight = fight(4, 3, Some(3), false);
        for width in [270.0, 700.0] {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(width, 300.0),
                )),
                ..Default::default()
            };
            let output = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    visuals.show_scout(
                        ui,
                        ScoutBoard {
                            fight: &fight,
                            inferred: false,
                        },
                        7,
                        &[],
                        76.0,
                    );
                });
            });
            assert!(!output.shapes.is_empty());
        }
    }
}
