use bg_card_db::Card;
use bg_sim_core::{
    Settings, StartMode,
    observed::{self, Estimate},
};
use bg_state_engine::{Phase, Snapshot};
use eframe::egui;
use std::{sync::Arc, time::Duration};

pub struct Forecast {
    match_number: u32,
    round: u32,
    fight_round: u32,
    fight_clock: String,
    ghost: bool,
    pre_combat: bool,
    result: Result<Estimate, String>,
}

pub fn update(cache: &mut Option<Arc<Forecast>>, snapshot: Option<&Snapshot>, cards: &[Card]) {
    let Some(snapshot) = snapshot.filter(|snapshot| {
        snapshot.phase != Phase::Lobby && snapshot.phase != Phase::GameOver
            || snapshot.fights.last().is_some()
    }) else {
        *cache = None;
        return;
    };
    let Some(fight) = snapshot
        .fights
        .last()
        .filter(|fight| fight.round <= snapshot.round)
    else {
        *cache = None;
        return;
    };
    if cache.as_ref().is_none_or(|current| {
        current.match_number != snapshot.match_number
            || current.fight_round != fight.round
            || current.fight_clock != fight.clock
    }) {
        let settings = Settings {
            time_budget: Some(Duration::from_millis(250)),
            precision: Some(1.0),
            ..Settings::default()
        };
        let teammate = snapshot.teammate.as_ref();
        let (pre_combat, result) =
            match observed::estimate_for_overlay_with_teammate(fight, teammate, cards, settings) {
                Ok((start_mode, est)) => (start_mode == StartMode::PreCombat, Ok(est)),
                Err(error) => (false, Err(error.to_string())),
            };
        *cache = Some(Arc::new(Forecast {
            match_number: snapshot.match_number,
            round: snapshot.round,
            fight_round: fight.round,
            fight_clock: fight.clock.clone(),
            ghost: observed::is_ghost(fight),
            pre_combat,
            result,
        }));
    }
}

const WARNING: egui::Color32 = egui::Color32::from_rgb(255, 196, 0);

fn format_rate(count: u32, completed: u32, incomplete: bool) -> String {
    let percentage = f64::from(count) * 100.0 / f64::from(completed);
    if incomplete {
        if percentage <= 0.05 || percentage >= 99.95 {
            return format!("{count}/{completed} trials");
        }
        return format!("≈{percentage:.1}%");
    }
    format!("{percentage:.1}%")
}

/// Warning sign next to the odds, with every card or effect that the simulator skipped.
fn show_unsupported(ui: &mut egui::Ui, effects: &[observed::UnsupportedEffect]) {
    if effects.is_empty() {
        return;
    }
    let lines: Vec<String> = effects
        .iter()
        .map(observed::UnsupportedEffect::describe)
        .collect();
    ui.colored_label(WARNING, format!("⚠ {}", effects.len()))
        .on_hover_text(format!(
            "These odds ignore {} combat effects:\n{}",
            effects.len(),
            lines.join("\n")
        ));
}

impl Forecast {
    pub fn unsupported_count(&self) -> usize {
        self.result
            .as_ref()
            .map_or(0, |estimate| estimate.unsupported_effects.len())
    }

    pub fn status(&self) -> &'static str {
        match &self.result {
            Err(_) => "Error",
            Ok(estimate) if estimate.simulation.completed == 0 => "No resolved trials",
            Ok(_) if self.unsupported_count() != 0 => "Incomplete model",
            Ok(estimate) if estimate.simulation.budget_reached => "Time budget reached",
            Ok(_) => "Complete",
        }
    }

    pub fn show(&self, ui: &mut egui::Ui, compact: bool) {
        if self.fight_round < self.round {
            ui.colored_label(
                egui::Color32::YELLOW,
                format!(
                    "Previous combat (round {}) · not the upcoming fight",
                    self.fight_round
                ),
            );
        } else if self.pre_combat {
            ui.weak(format!("Pre-combat odds · round {}", self.fight_round));
        } else {
            ui.weak(format!(
                "Experimental odds · round {} · first logged attack",
                self.fight_round
            ));
        }
        let estimate = match &self.result {
            Ok(estimate) => estimate,
            Err(error) => {
                ui.label(error);
                return;
            }
        };
        let sim = &estimate.simulation;
        let incomplete = !estimate.unsupported_effects.is_empty();
        if sim.completed == 0 {
            ui.horizontal_wrapped(|ui| {
                ui.label("No resolved trials.");
                show_unsupported(ui, &estimate.unsupported_effects);
            });
            return;
        }
        let rate = |count| format_rate(count, sim.completed, incomplete);
        let exact_pct = |count: u32| {
            format!(
                "{:.1}%",
                f64::from(count) * 100.0 / f64::from(sim.completed)
            )
        };
        if incomplete {
            ui.colored_label(
                WARNING,
                format!(
                    "Partial simulation · {} effects omitted",
                    estimate.unsupported_effects.len()
                ),
            );
        }
        ui.horizontal_wrapped(|ui| {
            ui.label(format!(
                "Win {} · Tie {} · Loss {}",
                exact_pct(sim.wins),
                exact_pct(sim.ties),
                exact_pct(sim.losses)
            ));
            show_unsupported(ui, &estimate.unsupported_effects);
        });
        if compact {
            return;
        }
        if self.ghost {
            ui.label(format!(
                "Opponent is a ghost · Elimination {}",
                rate(sim.death)
            ));
        } else {
            ui.label(format!(
                "Lethal {} · Elimination {}",
                rate(sim.lethal),
                rate(sim.death)
            ));
        }
        if let Some(margin) = sim.win_margin_95_percentage_points.filter(|_| !sim.exact) {
            ui.weak(format!("{} resolved trials · {} indeterminate · {:.1} ms · sampling margin ±{margin:.1} pp", sim.completed, sim.indeterminate, sim.elapsed_ms));
        }
        if sim.converged {
            ui.weak("Sampling target reached");
        } else if sim.budget_reached {
            ui.weak("Sampling stopped at the time budget");
        }
        if estimate.cards_absent_from_catalog > 0 || estimate.minions_with_unmodeled_effects > 0 {
            ui.weak(format!(
                "{} minions absent from the card catalog · {} with known unmodeled effects",
                estimate.cards_absent_from_catalog, estimate.minions_with_unmodeled_effects
            ));
            egui::CollapsingHeader::new("Combat coverage").show(ui, |ui| {
                for warning in &estimate.coverage_warnings {
                    let side = match warning.side {
                        bg_state_engine::CombatSide::Friendly => "Friendly",
                        bg_state_engine::CombatSide::Opposing => "Opponent",
                    };
                    ui.horizontal_wrapped(|ui| {
                        ui.strong(format!("{side} · {}", warning.minion));
                        if warning.catalog_entry_missing {
                            ui.weak("Card catalog entry missing");
                        }
                        if !warning.unmodeled_effects.is_empty() {
                            ui.label(warning.unmodeled_effects.join(", "));
                        }
                    });
                }
            });
        }
        if incomplete {
            egui::CollapsingHeader::new(
                egui::RichText::new(format!(
                    "⚠ Not simulated ({})",
                    estimate.unsupported_effects.len()
                ))
                .color(WARNING),
            )
            .show(ui, |ui| {
                for effect in &estimate.unsupported_effects {
                    ui.label(effect.describe());
                }
            });
        }
        ui.weak("Uses observed stats and basic combat effects. Card-specific and seasonal effects can change the outcome.");
        egui::CollapsingHeader::new("Damage distribution").show(ui, |ui| {
            if let (Some(mean), Some(p10), Some(p90)) =
                (sim.damage.mean, sim.damage.p10, sim.damage.p90)
            {
                ui.label(format!(
                    "Average {mean:+.1} · 10th to 90th percentile {p10:+} to {p90:+}"
                ));
            }
            for bin in &sim.damage.distribution {
                ui.horizontal(|ui| {
                    ui.monospace(format!("{:+4}", bin.damage));
                    ui.add(
                        egui::ProgressBar::new(bin.trials as f32 / sim.completed as f32)
                            .desired_width(190.0)
                            .text(rate(bin.trials)),
                    );
                });
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn incomplete_combat_uses_trial_counts_where_percentages_would_round_to_certainty() {
        assert_eq!(format_rate(2000, 2000, true), "2000/2000 trials");
        assert_eq!(format_rate(0, 2000, true), "0/2000 trials");
        assert_eq!(format_rate(3999, 4000, true), "3999/4000 trials");
        assert_eq!(format_rate(1500, 2000, true), "≈75.0%");
        assert_eq!(format_rate(1, 1, false), "100.0%");
    }

    fn snapshot(phase: &str, round: u32, fights: &[(u32, &str)]) -> Snapshot {
        let fights: Vec<_> = fights
            .iter()
            .map(|(round, clock)| {
                serde_json::json!({
                    "round": round, "clock": clock, "expected_opponent_seat": null,
                    "observed_opponent_seat": null, "observed_opponent_hero": null,
                    "observed_ghost": null, "friendly": [], "opposing": []
                })
            })
            .collect();
        serde_json::from_value(serde_json::json!({
            "match_number": 1, "mode": "GT_BATTLEGROUNDS", "phase": phase, "round": round,
            "local_seat": 1, "local_hero": null, "observed_placement": null,
            "next_opponent_seat": null, "reported_timeout_seconds": null, "friendly": [],
            "lobby_heroes": [], "fights": fights, "triples": [], "upgrades": [], "actions": [],
            "scaling": {}
        }))
        .unwrap()
    }

    #[test]
    fn recomputes_when_the_round_fight_appears_in_the_same_round() {
        let mut cache = None;
        // Recruit of round 10: only the round 9 fight exists, so it is shown as previous.
        update(
            &mut cache,
            Some(&snapshot("recruit", 10, &[(9, "22:00:00")])),
            &[],
        );
        let forecast = cache.clone().unwrap();
        assert_eq!((forecast.round, forecast.fight_round), (10, 9));
        // Round 10 combat starts in the same round number; the new fight must replace it.
        update(
            &mut cache,
            Some(&snapshot(
                "combat",
                10,
                &[(9, "22:00:00"), (10, "22:02:00")],
            )),
            &[],
        );
        let forecast = cache.unwrap();
        assert_eq!((forecast.round, forecast.fight_round), (10, 10));
        assert_eq!(forecast.fight_clock, "22:02:00");
    }

    #[test]
    fn uses_pre_combat_coin_flip_when_start_snapshot_is_present() {
        let glim = Card {
            id: "BG29_888".into(),
            dbf_id: 109689,
            name: "Glim Guardian".into(),
            kind: "MINION".into(),
            tier: Some(1),
            attack: Some(1),
            health: Some(3),
            cost: None,
            pool_minion: true,
            pool_spell: false,
            duos_exclusive: false,
            buddy: false,
            hero_dbf_id: None,
            normal_dbf_id: None,
            golden_dbf_id: None,
            races: vec!["DRAGON".into()],
            mechanics: vec!["BACON_RALLY".into()],
        };
        let cards = [glim];
        let fighter = serde_json::json!({
            "tavern_tier": 1,
            "effective_health": 30
        });
        let glim_json = |entity_id: u32| {
            serde_json::json!({
                "entity_id": entity_id,
                "card_id": "BG29_888",
                "position": 1,
                "attack": 1,
                "health": 3,
                "keywords": ["BACON_RALLY"],
                "golden": false
            })
        };
        let setup = serde_json::json!({
            "friendly": fighter,
            "opposing": fighter,
            "damage_cap": { "capped": 5 },
            "first_attacker": "opposing"
        });
        let base_fight = serde_json::json!({
            "round": 3,
            "clock": "01:00:00",
            "expected_opponent_seat": 2,
            "observed_opponent_seat": 2,
            "observed_opponent_hero": null,
            "observed_ghost": false,
            "setup": setup,
            "friendly": [glim_json(10)],
            "opposing": [glim_json(20)]
        });
        let make_snapshot = |fight: serde_json::Value| -> Snapshot {
            serde_json::from_value(serde_json::json!({
                "match_number": 1,
                "mode": "GT_BATTLEGROUNDS",
                "phase": "combat",
                "round": 3,
                "local_seat": 1,
                "local_hero": null,
                "observed_placement": null,
                "next_opponent_seat": null,
                "reported_timeout_seconds": null,
                "friendly": [],
                "lobby_heroes": [],
                "fights": [fight],
                "triples": [],
                "upgrades": [],
                "actions": [],
                "scaling": {}
            }))
            .unwrap()
        };

        // Without `start`, falls back to first logged attack (`opposing` attacks first -> 0 wins).
        let mut cache = None;
        update(&mut cache, Some(&make_snapshot(base_fight.clone())), &cards);
        let fallback = cache.unwrap();
        assert!(!fallback.pre_combat);
        let sim_fallback = &fallback.result.as_ref().unwrap().simulation;
        assert_eq!(sim_fallback.wins, 0);
        assert!(sim_fallback.losses > 0);

        // With `start`, simulates PreCombat with a fair 50/50 coin flip (both wins and losses > 0).
        let mut start_fight = base_fight;
        start_fight["start"] = serde_json::json!({
            "clock": "00:59:59",
            "friendly": [glim_json(10)],
            "opposing": [glim_json(20)],
            "setup": setup
        });
        let mut cache = None;
        update(&mut cache, Some(&make_snapshot(start_fight)), &cards);
        let pre = cache.unwrap();
        assert!(pre.pre_combat);
        let sim_pre = &pre.result.as_ref().unwrap().simulation;
        assert!(sim_pre.wins > 0);
        assert!(sim_pre.losses > 0);
    }
}
