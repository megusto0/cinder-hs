#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod combat_odds;
mod history;
mod plugins;
mod recruit;
mod sandbox;
mod settings;
mod visuals;
#[cfg(windows)]
mod windows;

use anyhow::{Context, Result, bail};
use bg_card_db::Card;
use bg_log_watcher::Update;
use bg_state_engine::{Change, Combat, Minion, Phase, Snapshot, Tracker};
use eframe::egui::{self, Color32, RichText, ViewportBuilder, ViewportId};
use std::{
    env, fs,
    fs::File,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, SystemTime},
};

#[derive(Default)]
struct Feed {
    snapshot: Option<Arc<Snapshot>>,
    status: String,
    live_write: Option<SystemTime>,
    plugins: Vec<plugins::PluginView>,
    forecast: Option<Arc<combat_odds::Forecast>>,
    log_path: Option<PathBuf>,
    log_size: u64,
}

#[derive(Debug)]
struct Options {
    replay: bool,
    source: Option<PathBuf>,
    cards: Option<PathBuf>,
    plugins: Vec<PathBuf>,
    art: Option<PathBuf>,
    visual_demo: bool,
}

impl Options {
    fn read() -> Result<Self> {
        let mut replay = false;
        let mut source = None;
        let mut cards = None;
        let mut plugins = Vec::new();
        let mut art = None;
        let mut visual_demo = false;
        let mut args = env::args_os().skip(1);
        while let Some(option) = args.next() {
            match option.to_str() {
                Some("--replay" | "--logs") if source.is_none() => {
                    replay = option == "--replay";
                    source = Some(args.next().context("Expected a path")?.into());
                }
                Some("--cards") => {
                    cards = Some(args.next().context("Expected cards.bin path")?.into())
                }
                Some("--art") => {
                    art = Some(
                        args.next()
                            .context("Expected the local portrait directory")?
                            .into(),
                    );
                }
                Some("--visual-demo") => visual_demo = true,
                Some("--plugin") => {
                    if plugins.len() >= plugins::MAX_PLUGINS {
                        bail!("Load up to {} plugins per session.", plugins::MAX_PLUGINS);
                    }
                    plugins.push(
                        args.next()
                            .context("Expected a WebAssembly component path")?
                            .into(),
                    );
                }
                _ => bail!(
                    "Use --logs <directory> or --replay <Power.log>, with optional --cards <cards.bin>, --art <portrait directory>, and --plugin <component.wasm>. Use --visual-demo to try the board visuals."
                ),
            }
        }
        let cards = cards.or_else(|| {
            env::var_os("LOCALAPPDATA")
                .map(|path| PathBuf::from(path).join("TavernTrace/bg-cards.bin"))
                .filter(|path| path.is_file())
        });
        Ok(Self {
            replay,
            source,
            cards,
            plugins,
            art: art.or_else(|| {
                env::var_os("LOCALAPPDATA")
                    .map(|path| PathBuf::from(path).join("TavernTrace/cache/art"))
            }),
            visual_demo,
        })
    }
}

fn main() -> Result<()> {
    #[cfg(windows)]
    {
        if let Err(error) = run() {
            windows::show_error(&format!("{error:#}"));
            return Err(error);
        }
        Ok(())
    }
    #[cfg(not(windows))]
    run()
}

fn run() -> Result<()> {
    let options = Options::read()?;
    let settings = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_inner_size([860.0, 670.0])
            .with_min_inner_size([520.0, 430.0]),
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };
    if options.visual_demo {
        return eframe::run_native(
            "Tavern Trace Token Preview",
            settings,
            Box::new(move |cc| {
                Ok(Box::new(visuals::Demo::new(
                    cc.egui_ctx.clone(),
                    options.art,
                )))
            }),
        )
        .map_err(|error| anyhow::anyhow!("Could not open the token preview: {error}"));
    }
    let cards: Arc<[Card]> = options
        .cards
        .as_ref()
        .map(|path| bg_card_db::decode(&fs::read(path)?))
        .transpose()?
        .unwrap_or_default()
        .into();
    eframe::run_native(
        DASHBOARD_TITLE,
        settings,
        Box::new(|cc| {
            let context = cc.egui_ctx.clone();
            let feed = Arc::new(Mutex::new(Feed {
                status: if options.replay {
                    "Reading saved match…"
                } else {
                    "Waiting for Power.log…"
                }
                .into(),
                ..Default::default()
            }));
            let background_feed = Arc::clone(&feed);
            let repaint = context.clone();
            let replay = options.replay;
            let art = options.art.clone();
            let background_cards = Arc::clone(&cards);
            thread::spawn(move || update_feed(options, background_feed, repaint, background_cards));
            Ok(Box::new(Dashboard::new(feed, cards, context, replay, art)))
        }),
    )
    .map_err(|error| anyhow::anyhow!("Could not open the dashboard: {error}"))
}

fn update_feed(
    options: Options,
    feed: Arc<Mutex<Feed>>,
    context: egui::Context,
    cards: Arc<[Card]>,
) {
    let mut tracker = Tracker::default();
    let database = if options.replay {
        None
    } else {
        env::var_os("LOCALAPPDATA")
            .map(|root| PathBuf::from(root).join("TavernTrace/plugin-storage.sqlite3"))
    };
    let mut plugins = plugins::Plugins::load(&options.plugins, database);
    let mut forecast = None;
    let mut publish = |snapshot: Option<Snapshot>,
                       status: Option<String>,
                       live_write: Option<SystemTime>,
                       plugins: &plugins::Plugins| {
        let live = snapshot.as_ref().filter(|_| {
            live_write.is_some_and(|written| {
                written
                    .elapsed()
                    .is_ok_and(|age| age < Duration::from_secs(3600))
            })
        });
        combat_odds::update(&mut forecast, live, &cards);
        let mut target = feed.lock().unwrap();
        target.snapshot = snapshot.map(Arc::new);
        target.live_write = live_write;
        target.plugins = plugins.views();
        target.forecast = forecast.clone();
        if let Some(status) = status {
            target.status = status;
        }
        drop(target);
        context.request_repaint();
    };
    publish(None, None, None, &plugins);
    let result = if options.replay {
        let source = options.source.expect("--replay requires a path");
        replay(&source, &mut plugins).map(|snapshot| {
            publish(snapshot, Some("Saved match".into()), None, &plugins);
        })
    } else {
        let source = options
            .source
            .or_else(bg_log_watcher::discover_logs)
            .unwrap_or_else(|| {
                publish(
                    None,
                    Some("Waiting for the Hearthstone Logs folder…".into()),
                    None,
                    &plugins,
                );
                loop {
                    thread::sleep(Duration::from_secs(1));
                    if let Some(logs) = bg_log_watcher::discover_logs() {
                        publish(None, Some("Waiting for Power.log…".into()), None, &plugins);
                        break logs;
                    }
                }
            });
        let mut path = None;
        let (store, mut history_warning) = match history::open_store() {
            Ok(store) => (Some(store), None),
            Err(error) => (None, Some(format!("History unavailable: {error}"))),
        };
        bg_log_watcher::follow(&source, |update| match update {
            Update::Opened(opened) => {
                tracker = Tracker::default();
                plugins.reset_match();
                path = Some(opened.to_path_buf());
                if let Ok(metadata) = fs::metadata(opened) {
                    let mut target = feed.lock().unwrap();
                    target.log_path = path.clone();
                    target.log_size = metadata.len();
                }
                publish(None, Some("Connected to Power.log".into()), None, &plugins);
            }
            Update::Line {
                bytes: line,
                historical,
            } => {
                if let Some(path) = &path
                    && let Ok(metadata) = fs::metadata(path)
                {
                    let mut target = feed.lock().unwrap();
                    target.log_path = Some(path.clone());
                    target.log_size = metadata.len();
                }
                let change = tracker.ingest(line);
                if !historical {
                    plugins.dispatch(change, &tracker);
                    if change == Change::Combat
                        && let Some(path) = &path
                        && let Ok(written) =
                            fs::metadata(path).and_then(|metadata| metadata.modified())
                    {
                        publish(tracker.snapshot(), None, Some(written), &plugins);
                    }
                }
                if change == Change::Phase
                    && let (Some(store), Some(path)) = (&store, &path)
                    && let Some(snapshot) = tracker.snapshot()
                    && snapshot.phase == Phase::GameOver
                {
                    history_warning = store
                        .save(path, &snapshot)
                        .err()
                        .map(|error| format!("Could not save match: {error}"));
                }
            }
            Update::CaughtUp => {
                if let Some(path) = &path
                    && let Ok(metadata) = fs::metadata(path)
                {
                    let mut target = feed.lock().unwrap();
                    target.log_path = Some(path.clone());
                    target.log_size = metadata.len();
                }
                let written = path
                    .as_ref()
                    .and_then(|path| fs::metadata(path).ok())
                    .and_then(|metadata| metadata.modified().ok());
                publish(
                    tracker.snapshot(),
                    Some(
                        history_warning
                            .clone()
                            .unwrap_or_else(|| "Connected to Power.log".into()),
                    ),
                    written,
                    &plugins,
                );
            }
        })
        .context("Could not watch the log directory")
    };
    if let Err(error) = result {
        publish(None, Some(format!("{error:#}")), None, &plugins);
    }
}

fn replay(path: &Path, plugins: &mut plugins::Plugins) -> Result<Option<Snapshot>> {
    let mut log = BufReader::new(File::open(path)?);
    let mut tracker = Tracker::default();
    let mut line = Vec::new();
    while log.read_until(b'\n', &mut line)? != 0 {
        let change = tracker.ingest(&line);
        plugins.dispatch(change, &tracker);
        line.clear();
    }
    Ok(tracker.snapshot())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Board,
    Opponents,
    Actions,
    Simulator,
    Cards,
    History,
    Plugins,
    Overlay,
}

struct Dashboard {
    feed: Arc<Mutex<Feed>>,
    cards: Arc<[Card]>,
    replay: bool,
    tab: Tab,
    search: String,
    tier: u8,
    selected_fight: Option<usize>,
    sandbox: sandbox::Sandbox,
    sandbox_import_error: Option<String>,
    overlay: settings::OverlaySettings,
    history: history::History,
    visuals: visuals::Visuals,
    archived: Option<Arc<Snapshot>>,
    #[cfg(windows)]
    alerts: recruit::PhaseAlerts,
    #[cfg(windows)]
    placement: Option<windows::WindowObserver>,
}

impl Dashboard {
    fn new(
        feed: Arc<Mutex<Feed>>,
        cards: Arc<[Card]>,
        context: egui::Context,
        replay: bool,
        art: Option<PathBuf>,
    ) -> Self {
        context.set_visuals(egui::Visuals::dark());
        Self {
            feed,
            cards,
            replay,
            tab: Tab::Board,
            search: String::new(),
            tier: 0,
            selected_fight: None,
            sandbox: sandbox::Sandbox::default(),
            sandbox_import_error: None,
            overlay: settings::OverlaySettings::load(),
            history: history::History::default(),
            visuals: visuals::Visuals::new(context.clone(), art),
            archived: None,
            #[cfg(windows)]
            alerts: recruit::PhaseAlerts::default(),
            #[cfg(windows)]
            placement: (!replay).then(|| windows::WindowObserver::start(context)),
        }
    }

    #[cfg(windows)]
    fn game_client(&self) -> Option<windows::GameClient> {
        let placement = self.placement.as_ref()?;
        placement.client()
    }

    fn current_board(&self, ui: &mut egui::Ui, snapshot: &Snapshot, remaining: Option<u32>) {
        ui.heading("Your observed warband");
        self.board(ui, &snapshot.friendly);
        if let Some((timer, ms)) = snapshot.recruit_timer.zip(remaining) {
            recruit::show(ui, timer, ms);
        }
        if let Some(teammate) = &snapshot.teammate {
            ui.separator();
            ui.heading("Observed teammate");
            ui.label(format!(
                "{} · Tier {} · {} gold · {} triples",
                self.card_name(teammate.hero.as_deref()),
                optional(teammate.tavern_tier),
                optional(teammate.gold),
                optional(teammate.triples)
            ));
            self.board(ui, &teammate.friendly);
        }
        ui.add_space(12.0);
        if let Some(next) = visuals::next_opponent(snapshot) {
            self.next_opponent(ui, snapshot, &next, 78.0);
        }
        ui.label(format!(
            "Reported phase duration  {}",
            snapshot
                .reported_timeout_seconds
                .map_or_else(|| "Unknown".into(), |seconds| format!("{seconds} seconds"))
        ));
        if !snapshot.scaling.is_empty() {
            ui.separator();
            ui.heading("Observed scaling");
            for (key, value) in &snapshot.scaling {
                let label = match key.as_str() {
                    "BACON_BLOODGEMBUFFATKVALUE" => "Blood Gem attack",
                    "BACON_BLOODGEMBUFFHEALTHVALUE" => "Blood Gem health",
                    "TAVERN_SPELL_ATTACK_INCREASE" => "Tavern spell attack",
                    "NUM_SPELLS_PLAYED_THIS_GAME" => "Spells played",
                    _ => key,
                };
                ui.label(format!("{label}  {value}"));
            }
        }
    }

    fn board(&self, ui: &mut egui::Ui, board: &[Minion]) {
        self.visuals.show_board(ui, board, &self.cards, 78.0);
    }

    fn next_opponent(
        &self,
        ui: &mut egui::Ui,
        snapshot: &Snapshot,
        next: &visuals::NextOpponent<'_>,
        width: f32,
    ) {
        if let Some(scout) = next.last_seen {
            ui.strong(format!(
                "Next opponent · {}",
                self.card_name(scout.fight.observed_opponent_hero.as_deref())
            ));
            self.visuals
                .show_scout(ui, scout, snapshot.round, &self.cards, width);
        } else {
            ui.strong(format!("Next opponent · Seat {}", next.seat));
            ui.weak("No board observed for this opponent yet.");
        }
    }

    fn card_name<'a>(&'a self, id: Option<&'a str>) -> &'a str {
        let Some(id) = id else { return "Unknown card" };
        self.cards
            .binary_search_by_key(&id, |card| card.id.as_str())
            .ok()
            .map_or(id, |index| self.cards[index].name.as_str())
    }

    fn opponents(&mut self, ui: &mut egui::Ui, snapshot: &Snapshot, live_game: bool) {
        ui.heading("Lobby");
        if let Some(next) = visuals::next_opponent(snapshot) {
            self.next_opponent(ui, snapshot, &next, 78.0);
            ui.separator();
        }
        for hero in &snapshot.lobby_heroes {
            ui.horizontal_wrapped(|ui| {
                ui.monospace(hero.leaderboard_place.to_string());
                ui.strong(self.card_name(hero.card_id.as_deref()));
                ui.label(format!("Tier {}", optional(hero.tavern_tier)));
                ui.label(format!("Health {}", optional(hero.health)));
                ui.label(format!("Triples {}", optional(hero.triples)));
                if let Some(round) = hero.last_seen_round {
                    ui.weak(format!("Seen round {round}"));
                }
            });
            if let Some(scout) = visuals::last_seen_by_hero(snapshot, hero.card_id.as_deref()) {
                egui::CollapsingHeader::new("Last-seen warband")
                    .id_salt(("last_seen_warband", hero.entity_id))
                    .show(ui, |ui| {
                        self.visuals
                            .show_scout(ui, scout, snapshot.round, &self.cards, 70.0);
                    });
            }
        }
        ui.separator();
        ui.heading("Observed fights");
        ui.weak("Boards are sampled at the first logged attack.");
        if snapshot.fights.is_empty() {
            ui.weak("No fights observed.");
            return;
        }
        self.selected_fight = self
            .selected_fight
            .filter(|&index| index < snapshot.fights.len());
        let mut selected = self.selected_fight.unwrap_or(snapshot.fights.len() - 1);
        egui::ComboBox::from_id_salt("observed_fight")
            .selected_text(format!("Round {}", snapshot.fights[selected].round))
            .show_ui(ui, |ui| {
                for (index, fight) in snapshot.fights.iter().enumerate() {
                    ui.selectable_value(
                        &mut selected,
                        index,
                        format!(
                            "Round {} · {}",
                            fight.round,
                            self.card_name(fight.observed_opponent_hero.as_deref())
                        ),
                    );
                }
            });
        if selected != self.selected_fight.unwrap_or(snapshot.fights.len() - 1) {
            self.selected_fight = Some(selected);
            self.sandbox_import_error = None;
        }
        let fight = &snapshot.fights[selected];
        if let Some(damage) = fight.observed_damage {
            ui.label(format!("Observed combat damage {damage:+}"));
        }
        let open = ui.add_enabled(!live_game, egui::Button::new("Open in Simulator"));
        if open
            .on_disabled_hover_text("Available after the current match.")
            .clicked()
        {
            self.sandbox_import_error = self.sandbox.open_recorded(fight, &self.cards).err();
            if self.sandbox_import_error.is_none() {
                self.tab = Tab::Simulator;
                ui.ctx().request_repaint();
            }
        }
        if let Some(error) = &self.sandbox_import_error {
            ui.label(error);
        }
        self.fight(ui, fight);
        if !snapshot.triples.is_empty() {
            ui.separator();
            ui.heading("Observed triples");
            for triple in &snapshot.triples {
                ui.label(format!(
                    "Round {} · {} · +{} · Tier {}",
                    triple.round,
                    self.card_name(triple.hero.as_deref()),
                    triple.increase,
                    optional(triple.tavern_tier)
                ));
            }
        }
        if !snapshot.upgrades.is_empty() {
            ui.separator();
            ui.heading("Observed tavern upgrades");
            for event in &snapshot.upgrades {
                ui.label(format!(
                    "Round {} · {} · Tier {}",
                    event.round,
                    self.card_name(event.hero.as_deref()),
                    event.to_tier
                ));
            }
        }
    }

    fn fight(&self, ui: &mut egui::Ui, combat: &Combat) {
        ui.columns(2, |columns| {
            columns[0].strong("Your board");
            self.board(&mut columns[0], &combat.friendly);
            columns[1].strong(self.card_name(combat.observed_opponent_hero.as_deref()));
            self.board(&mut columns[1], &combat.opposing);
        });
    }

    fn actions(&self, ui: &mut egui::Ui, snapshot: &Snapshot) {
        ui.heading("Game actions");
        if snapshot.actions.is_empty() {
            ui.weak("Waiting for client actions.");
        }
        for action in snapshot.actions.iter().rev() {
            ui.horizontal_wrapped(|ui| {
                ui.monospace(&action.clock[..8]);
                ui.weak(format!("Round {}", action.round));
                ui.strong(format!("{:?}", action.kind));
                if let Some(card) = &action.card_id {
                    ui.label(self.card_name(Some(card)));
                }
                if let Some(number) = action.number {
                    ui.label(number.to_string());
                }
            });
        }
    }

    fn catalog(&mut self, ui: &mut egui::Ui) {
        ui.heading("Tavern cards");
        if self.cards.is_empty() {
            ui.weak("Load a compiled HearthstoneJSON card catalog with --cards.");
            return;
        }
        ui.horizontal_wrapped(|ui| {
            ui.label("Tier");
            ui.selectable_value(&mut self.tier, 0, "All");
            for tier in 1..=7 {
                ui.selectable_value(&mut self.tier, tier, tier.to_string());
            }
            ui.add(egui::TextEdit::singleline(&mut self.search).hint_text("Name, tribe, keyword"));
        });
        let query = self.search.trim().to_lowercase();
        for card in self.cards.iter().filter(|card| {
            (card.pool_minion || card.pool_spell)
                && (self.tier == 0 || card.tier == Some(self.tier))
                && (query.is_empty()
                    || card.name.to_lowercase().contains(&query)
                    || card
                        .races
                        .iter()
                        .chain(&card.mechanics)
                        .any(|item| item.to_lowercase().contains(&query)))
        }) {
            ui.horizontal_wrapped(|ui| {
                ui.strong(&card.name);
                ui.label(format!("Tier {}", optional(card.tier)));
                if card.pool_spell {
                    ui.weak("Tavern spell");
                }
                if card.duos_exclusive {
                    ui.weak("Duos");
                }
                if !card.races.is_empty() {
                    ui.weak(card.races.join(", "));
                }
            });
        }
    }

    fn overlay_settings(&mut self, ui: &mut egui::Ui) {
        ui.heading("In-game overlay");
        ui.checkbox(
            &mut self.overlay.enabled,
            "Show when Hearthstone is focused",
        );
        ui.checkbox(
            &mut self.overlay.phase_alerts,
            "Taskbar alerts while Hearthstone is in the background",
        );
        if self.overlay.phase_alerts {
            ui.checkbox(&mut self.overlay.alert_sound, "Play a Windows alert sound");
        }
        ui.horizontal(|ui| {
            ui.label("Profile");
            for (index, label) in ["Solo", "Duos", "Ultrawide"].into_iter().enumerate() {
                ui.selectable_value(&mut self.overlay.profile, index, label);
            }
        });
        let layout = self.overlay.current_mut();
        ui.add(egui::Slider::new(&mut layout.offset[0], 0..=500).text("Left offset"));
        ui.add(egui::Slider::new(&mut layout.offset[1], 0..=500).text("Top offset"));
        ui.add(egui::Slider::new(&mut layout.opacity, 96..=255).text("Opacity"));
        let width = ui.available_width().min(450.0);
        let scale = width / 960.0;
        let (preview, _) =
            ui.allocate_exact_size(egui::vec2(width, width * 0.5625), egui::Sense::hover());
        ui.painter()
            .rect_filled(preview, 6.0, Color32::from_rgb(16, 24, 30));
        let mut marker = egui::Rect::from_min_size(
            preview.min + egui::vec2(layout.offset[0] as f32, layout.offset[1] as f32) * scale,
            egui::vec2(300.0, 88.0) * scale,
        )
        .translate(egui::vec2(
            0.0,
            -((layout.offset[1] as f32 - 452.0).max(0.0)) * scale,
        ));
        let drag = ui.interact(
            marker,
            ui.id().with("hud_layout_preview"),
            egui::Sense::drag(),
        );
        if drag.dragged() && scale > 0.0 {
            let delta = ui.input(|input| input.pointer.delta()) / scale;
            layout.offset[0] = (layout.offset[0] + delta.x.round() as i32).clamp(0, 500);
            layout.offset[1] = (layout.offset[1] + delta.y.round() as i32).clamp(0, 452);
            marker = marker
                .translate(ui.input(|input| input.pointer.delta()))
                .intersect(preview);
        }
        ui.painter().rect_filled(
            marker,
            4.0,
            Color32::from_rgba_unmultiplied(36, 65, 77, layout.opacity),
        );
        ui.painter().text(
            marker.center(),
            egui::Align2::CENTER_CENTER,
            "HUD",
            egui::FontId::proportional(14.0),
            Color32::WHITE,
        );
        ui.weak(
            "Change the layout here. The in-game overlay passes clicks through to Hearthstone.",
        );
    }

    #[cfg(windows)]
    fn show_hud(
        &self,
        context: &egui::Context,
        snapshot: Option<&Snapshot>,
        log: (Option<&Path>, u64),
        remaining: Option<u32>,
        plugin_views: &[plugins::PluginView],
        forecast: Option<&combat_odds::Forecast>,
    ) {
        let Some(client) = self.game_client().filter(|_| self.overlay.enabled) else {
            return;
        };
        let title = format!("Tavern Trace HUD {}", std::process::id());
        let (log_path, log_size) = log;
        let layout = self.overlay.current();
        let badges = plugins::hud_badges(plugin_views);
        let next = snapshot.and_then(visuals::next_opponent);
        let hovered = snapshot.and_then(|snapshot| {
            let cursor = self.placement.as_ref()?.cursor()?;
            let slot = windows::leaderboard_slot_at(client, cursor, snapshot.lobby_heroes.len())?;
            snapshot.lobby_heroes.get(slot)
        });
        let hovered_scout = hovered.and_then(|hero| {
            snapshot
                .and_then(|snapshot| visuals::last_seen_by_hero(snapshot, hero.card_id.as_deref()))
        });
        let scout_height = match next {
            Some(ref opponent) if opponent.last_seen.is_some() => 110,
            Some(_) => 45,
            None => 0,
        };
        let hover_height = hovered_scout.map_or(0, |_| 116);
        let size = [
            300,
            112 + if badges.is_empty() { 0 } else { 24 }
                + if forecast.is_some() { 46 } else { 0 }
                + scout_height
                + hover_height,
        ];
        let viewport = ViewportBuilder::default()
            .with_title(&title)
            .with_inner_size(size.map(|points| points as f32))
            .with_active(false)
            .with_taskbar(false)
            .with_decorations(false)
            .with_resizable(false)
            .with_transparent(true)
            .with_mouse_passthrough(true)
            .with_window_level(egui::WindowLevel::AlwaysOnTop);
        context.show_viewport_immediate(
            ViewportId::from_hash_of("tavern-hud"),
            viewport,
            |hud, class| {
                if class == egui::ViewportClass::Embedded {
                    return;
                }
                windows::position_hud(&title, client, layout.offset, layout.opacity, size);
                egui::CentralPanel::default()
                    .frame(
                        egui::Frame::new()
                            .fill(Color32::from_rgb(22, 32, 40))
                            .inner_margin(egui::Margin::same(12)),
                    )
                    .show(hud, |ui| {
                        let (mode, phase, round) = snapshot
                            .map(|snapshot| {
                                let mode = if snapshot.mode.contains("DUO") { "Duos" } else { "Solo" };
                                (mode, phase_name(snapshot.phase), Some(snapshot.round))
                            })
                            .unwrap_or(("None", "Lobby", None));
                        let log_name = log_path
                            .and_then(Path::file_name)
                            .and_then(|name| name.to_str())
                            .unwrap_or("missing");
                        let hs = format!("Found ({},{},{},{})", client.left, client.top, client.width, client.height);
                        ui.small(format!(
                            "HS Window: {hs} | Log: {log_name} ({:.0} KB) | Mode: {mode} | Phase: {phase} | Last Sim: {}",
                            log_size as f64 / 1024.0,
                            forecast.map_or("Waiting for combat", combat_odds::Forecast::status)
                        ));
                        if client.is_fullscreen() {
                            ui.colored_label(Color32::from_rgb(246, 180, 96), "Fullscreen mode detected. Exclusive fullscreen may prevent HUD composition.");
                        }
                        ui.separator();
                        if let Some(snapshot) = snapshot {
                            ui.strong(format!("{} · Round {}", phase, round.unwrap_or(0)));
                            ui.label(format!("{} minions · {} actions", snapshot.friendly.len(), snapshot.actions.len()));
                        } else {
                            ui.strong("Waiting for Battlegrounds match");
                        }
                        if let Some(forecast) = forecast {
                            forecast.show(ui, true);
                        } else if let Some(snapshot) = snapshot
                            && let Some((timer, ms)) = snapshot.recruit_timer.zip(remaining)
                        {
                            recruit::show(ui, timer, ms);
                        }
                        if !badges.is_empty() {
                            ui.add(egui::Label::new(&badges).truncate());
                        }
                        if let Some(next) = &next {
                            ui.separator();
                            if let Some(snapshot) = snapshot {
                                self.next_opponent(ui, snapshot, next, 36.0);
                            }
                        }
                        if let (Some(hero), Some(scout), Some(snapshot)) =
                            (hovered, hovered_scout, snapshot)
                        {
                            ui.separator();
                            ui.strong(format!("Hovered opponent · {}", self.card_name(hero.card_id.as_deref())));
                            self.visuals.show_scout(ui, scout, snapshot.round, &self.cards, 32.0);
                        }
                    });
            },
        );
    }
}

impl eframe::App for Dashboard {
    fn on_exit(&mut self) {
        if let Err(error) = self.overlay.save() {
            eprintln!("Could not save overlay settings: {error}");
        }
    }

    fn update(&mut self, context: &egui::Context, _frame: &mut eframe::Frame) {
        let (snapshot, status, live_write, plugin_views, forecast, log_path, log_size) = {
            let feed = self.feed.lock().unwrap();
            (
                feed.snapshot.clone(),
                feed.status.clone(),
                feed.live_write,
                feed.plugins.clone(),
                feed.forecast.clone(),
                feed.log_path.clone(),
                feed.log_size,
            )
        };
        let now = local_clock_ms();
        let live_snapshot = snapshot.as_deref().filter(|_| {
            live_write
                .and_then(|time| time.elapsed().ok())
                .is_some_and(|age| age < Duration::from_secs(3600))
        });
        let live_game = live_snapshot.is_some_and(|snapshot| snapshot.phase != Phase::GameOver);
        #[cfg(windows)]
        let live_game = live_game
            && self
                .placement
                .as_ref()
                .and_then(windows::WindowObserver::game_running)
                != Some(false);
        let remaining = live_snapshot
            .and_then(|snapshot| snapshot.recruit_timer)
            .zip(now)
            .map(|(timer, now)| timer.remaining_ms(now));
        let forecast = forecast.as_deref().filter(|_| live_snapshot.is_some());
        #[cfg(windows)]
        if let Some(now) = now {
            let alert = self.alerts.observe(live_snapshot, now, remaining);
            if alert && self.overlay.phase_alerts && self.game_client().is_none() {
                windows::alert_dashboard(DASHBOARD_TITLE, self.overlay.alert_sound);
            }
        }
        if remaining.is_some_and(|ms| ms > 0)
            && (self.tab == Tab::Board || self.overlay.enabled || self.overlay.phase_alerts)
        {
            context.request_repaint_after(Duration::from_millis(250));
        }
        egui::TopBottomPanel::top("navigation").show(context, |ui| {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.heading(RichText::new("Tavern Trace").color(Color32::from_rgb(241, 187, 113)));
                #[cfg(windows)]
                if let Some(observer) = &self.placement {
                    ui.add_space(8.0);
                    match observer.game_running() {
                        Some(true) => ui.colored_label(
                            Color32::from_rgb(136, 211, 153),
                            "Hearthstone detected",
                        ),
                        Some(false) => ui.weak("Waiting for Hearthstone"),
                        None => ui.weak("Hearthstone status unavailable"),
                    };
                }
            });
            ui.horizontal_wrapped(|ui| {
                for (tab, label) in [
                    (Tab::Board, "Board"),
                    (Tab::Opponents, "Opponents"),
                    (Tab::Actions, "Actions"),
                    (Tab::Simulator, "Simulator"),
                    (Tab::Cards, "Tavern cards"),
                    (Tab::History, "History"),
                    (Tab::Plugins, "Plugins"),
                    (Tab::Overlay, "Overlay"),
                ] {
                    if ui.selectable_value(&mut self.tab, tab, label).clicked()
                        && tab == Tab::History
                    {
                        self.history.refresh();
                    }
                }
                if self.archived.is_some() && ui.button("Return to live").clicked() {
                    self.archived = None;
                    self.selected_fight = None;
                    self.sandbox_import_error = None;
                }
            });
            ui.add_space(6.0);
        });
        egui::CentralPanel::default().show(context, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                let displayed = self.archived.clone().or_else(|| snapshot.clone());
                if self.tab == Tab::History {
                    if let Some(record) = self.history.show(ui, &self.cards) {
                        self.archived = Some(Arc::new(record));
                        self.selected_fight = None;
                        self.sandbox_import_error = None;
                        self.tab = Tab::Opponents;
                    }
                } else if self.tab == Tab::Plugins {
                    plugins::show(ui, &plugin_views);
                } else if self.tab == Tab::Cards {
                    self.catalog(ui);
                } else if self.tab == Tab::Overlay {
                    self.overlay_settings(ui);
                } else if self.tab == Tab::Simulator {
                    self.sandbox.show(ui, live_game);
                } else if let Some(snapshot) = displayed.as_deref() {
                    let status = if self.archived.is_some() {
                        "Archived match"
                    } else {
                        &status
                    };
                    ui.weak(format!(
                        "{status} · {} · Round {}",
                        phase_name(snapshot.phase),
                        snapshot.round
                    ));
                    ui.add_space(9.0);
                    match self.tab {
                        Tab::Board => {
                            if self.archived.is_none() && let Some(forecast) = forecast {
                                forecast.show(ui, false);
                                ui.separator();
                            }
                            self.current_board(
                                ui,
                                snapshot,
                                remaining.filter(|_| self.archived.is_none()),
                            );
                            if self.archived.is_none() {
                                plugins::show_badges(ui, &plugin_views);
                            }
                        }
                        Tab::Opponents => self.opponents(ui, snapshot, live_game),
                        Tab::Actions => self.actions(ui, snapshot),
                        Tab::Simulator | Tab::Cards | Tab::History | Tab::Plugins | Tab::Overlay => {}
                    }
                } else {
                    ui.label(status);
                    if !self.replay {
                        ui.weak("Boards and actions appear when Hearthstone logs a Battlegrounds match.");
                    }
                }
            });
        });
        #[cfg(windows)]
        self.show_hud(
            context,
            live_snapshot,
            (log_path.as_deref(), log_size),
            remaining,
            &plugin_views,
            forecast,
        );
    }
}

const DASHBOARD_TITLE: &str = "Tavern Trace Battlegrounds";

fn local_clock_ms() -> Option<u32> {
    #[cfg(windows)]
    {
        Some(windows::local_clock_ms())
    }
    #[cfg(not(windows))]
    {
        None
    }
}

fn phase_name(phase: Phase) -> &'static str {
    match phase {
        Phase::Lobby => "Lobby",
        Phase::HeroSelect => "Hero selection",
        Phase::Recruit => "Recruit",
        Phase::Combat => "Combat",
        Phase::GameOver => "Game over",
    }
}

fn optional<T: ToString>(value: Option<T>) -> String {
    value
        .map(|value| value.to_string())
        .unwrap_or_else(|| "—".into())
}
