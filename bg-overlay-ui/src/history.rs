use anyhow::{Context, Result};
use bg_card_db::Card;
use bg_state_engine::Snapshot;
use bg_storage::{HistoryTotals, MatchSummary, Store};
use eframe::egui;

#[derive(Default)]
pub struct History {
    entries: Option<(HistoryTotals, Vec<MatchSummary>)>,
    error: Option<String>,
}

impl History {
    pub fn refresh(&mut self) {
        match open_store().and_then(|store| Ok((store.totals()?, store.latest(100)?))) {
            Ok(entries) => {
                self.entries = Some(entries);
                self.error = None;
            }
            Err(error) => self.error = Some(format!("{error:#}")),
        }
    }

    pub fn show(&mut self, ui: &mut egui::Ui, cards: &[Card]) -> Option<Snapshot> {
        ui.horizontal(|ui| {
            ui.heading("Match history");
            if ui.button("Refresh").clicked() {
                self.refresh();
            }
        });
        if let Some(error) = &self.error {
            ui.label(error);
        }
        let (totals, matches) = self.entries.as_ref()?;
        ui.label(format!(
            "{} games · {} first places · {} top-half finishes",
            totals.games, totals.first_places, totals.top_half
        ));
        ui.weak(format!(
            "{} games have a placement in the log.",
            totals.known_placements
        ));
        if matches.is_empty() {
            ui.weak("Completed games you observe will appear here.");
        }
        for game in matches {
            let result = game.observed_placement.map_or_else(
                || "Placement unknown".into(),
                |place| format!("Place {place}"),
            );
            let mode = if game.mode.contains("DUO") {
                "Duos"
            } else {
                "Solo"
            };
            let hero = game.hero_card.as_deref().map_or("Unknown hero", |id| {
                cards
                    .binary_search_by_key(&id, |card| card.id.as_str())
                    .ok()
                    .map_or(id, |index| cards[index].name.as_str())
            });
            if ui
                .button(format!(
                    "{hero} · {mode} · {} rounds · {result}",
                    game.rounds
                ))
                .clicked()
            {
                return match open_store().and_then(|store| store.load(game.id)) {
                    Ok(snapshot) => Some(snapshot),
                    Err(error) => {
                        self.error = Some(format!("{error:#}"));
                        None
                    }
                };
            }
        }
        None
    }
}

pub fn open_store() -> Result<Store> {
    Store::open(&bg_storage::default_path().context("Local application directory unavailable")?)
}
