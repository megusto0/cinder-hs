use bg_plugin_host::{EventKind, MAX_COMPONENT_BYTES, MatchPhase, Observation, Plugin, PluginHost};
use bg_state_engine::{Change, MatchObservation, Phase, Tracker};
use eframe::egui;
use std::{
    fs,
    fs::File,
    io::Read,
    path::{Path, PathBuf},
};

pub const MAX_PLUGINS: usize = 4;

#[derive(Clone)]
pub struct PluginView {
    name: String,
    problem: Option<String>,
    badges: Vec<(String, u32)>,
}

struct LoadedPlugin {
    plugin: Option<Plugin>,
    view: PluginView,
}

#[derive(Default)]
pub struct Plugins {
    loaded: Vec<LoadedPlugin>,
    last_phase: Option<(u32, Phase, u32)>,
}

impl Plugins {
    pub fn load(paths: &[PathBuf], database: Option<PathBuf>) -> Self {
        let mut plugins = Self::default();
        if paths.is_empty() {
            return plugins;
        }
        let host = match database {
            Some(path) => PluginHost::with_storage(path),
            None => PluginHost::new(),
        };
        for path in paths.iter().take(MAX_PLUGINS) {
            let name = path
                .file_name()
                .unwrap_or(path.as_os_str())
                .to_string_lossy()
                .into_owned();
            let result = host
                .as_ref()
                .map_err(ToString::to_string)
                .and_then(|host| load_component(host, path));
            let (plugin, problem) = match result {
                Ok(plugin) => (Some(plugin), None),
                Err(error) => (None, Some(error)),
            };
            plugins.loaded.push(LoadedPlugin {
                plugin,
                view: PluginView {
                    name,
                    problem,
                    badges: Vec::new(),
                },
            });
        }
        plugins
    }

    pub fn reset_match(&mut self) {
        self.last_phase = None;
        for loaded in &mut self.loaded {
            loaded.view.badges.clear();
        }
    }

    pub fn dispatch(&mut self, change: Change, tracker: &Tracker) {
        if change == Change::None || !self.loaded.iter().any(|loaded| loaded.plugin.is_some()) {
            return;
        }
        if let Some(state) = tracker.observation() {
            self.dispatch_state(change, state);
        }
    }

    fn dispatch_state(&mut self, change: Change, state: MatchObservation) {
        let last_match = self.last_phase.map(|(number, _, _)| number);
        let phase = (state.match_number, state.phase, state.round);
        let kind = match change {
            Change::Match if last_match != Some(state.match_number) => {
                self.reset_match();
                self.last_phase = Some(phase);
                EventKind::MatchStart
            }
            Change::Match | Change::Phase if self.last_phase != Some(phase) => {
                self.last_phase = Some(phase);
                if state.phase == Phase::GameOver {
                    EventKind::MatchEnd
                } else {
                    EventKind::PhaseChange
                }
            }
            Change::Action => EventKind::ActionSubmitted,
            Change::Combat => EventKind::CombatObserved,
            Change::Triple if state.opponent_triple => EventKind::OpponentTriple,
            _ => return,
        };
        self.event(kind, state);
        if change == Change::Combat && state.opponent_seen {
            self.event(EventKind::OpponentSeen, state);
        }
    }

    fn event(&mut self, kind: EventKind, state: MatchObservation) {
        for entry in &mut self.loaded {
            let Some(plugin) = entry.plugin.as_mut() else {
                continue;
            };
            let event = Observation {
                kind,
                match_number: state.match_number,
                round: state.round,
                friendly_minions: state.friendly_minions,
                action_count: state.action_count,
                phase: match state.phase {
                    Phase::Lobby => MatchPhase::Lobby,
                    Phase::HeroSelect => MatchPhase::HeroSelect,
                    Phase::Recruit => MatchPhase::Recruit,
                    Phase::Combat => MatchPhase::Combat,
                    Phase::GameOver => MatchPhase::GameOver,
                },
            };
            match plugin.dispatch(event) {
                Ok(badges) => {
                    entry.view.badges = badges
                        .into_iter()
                        .map(|badge| (badge.label, badge.value))
                        .collect();
                }
                Err(error) => {
                    entry.plugin = None;
                    entry.view.badges.clear();
                    entry.view.problem = Some(format!("Disabled: {error}"));
                }
            }
        }
    }

    pub fn views(&self) -> Vec<PluginView> {
        self.loaded.iter().map(|entry| entry.view.clone()).collect()
    }
}

fn load_component(host: &PluginHost, path: &Path) -> Result<Plugin, String> {
    if !fs::metadata(path)
        .map_err(|error| error.to_string())?
        .is_file()
    {
        return Err("Choose a WebAssembly component file.".into());
    }
    let file = File::open(path).map_err(|error| error.to_string())?;
    let mut binary = Vec::new();
    file.take(MAX_COMPONENT_BYTES as u64 + 1)
        .read_to_end(&mut binary)
        .map_err(|error| error.to_string())?;
    host.load(&binary).map_err(|error| format!("{error:#}"))
}

pub fn show(ui: &mut egui::Ui, plugins: &[PluginView]) {
    ui.heading("Plugins");
    if plugins.is_empty() {
        ui.label("Launch with --plugin <component.wasm> to load a plugin for this session.");
    }
    for plugin in plugins {
        ui.separator();
        ui.strong(&plugin.name);
        if let Some(problem) = &plugin.problem {
            ui.label(problem);
        } else if plugin.badges.is_empty() {
            ui.weak("Loaded · Waiting for a badge");
        } else {
            show_badges(ui, std::slice::from_ref(plugin));
        }
    }
}

pub fn show_badges(ui: &mut egui::Ui, plugins: &[PluginView]) {
    if plugins.iter().all(|plugin| plugin.badges.is_empty()) {
        return;
    }
    ui.horizontal_wrapped(|ui| {
        for plugin in plugins {
            for (label, value) in &plugin.badges {
                ui.group(|ui| ui.label(format!("{label}  {value}")))
                    .response
                    .on_hover_text(&plugin.name);
            }
        }
    });
}

#[cfg(windows)]
pub fn hud_badges(plugins: &[PluginView]) -> String {
    plugins
        .iter()
        .flat_map(|plugin| &plugin.badges)
        .take(3)
        .map(|(label, value)| format!("{label} {value}"))
        .collect::<Vec<_>>()
        .join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replay_delivers_actions_and_end_to_a_component_alongside_a_failed_load() {
        let directory = tempfile::tempdir().unwrap();
        let plugin = directory.path().join("counter.wasm");
        let broken = directory.path().join("broken.wasm");
        let log = directory.path().join("Power.log");
        let reference = include_str!("../../bg-plugin-host/examples/action-counter.wat");
        let count_actions = reference.replace(
            "(i32.store (i32.const 16) (local.get 4))",
            "(if (i32.eq (local.get 0) (i32.const 7)) (then
                (i32.store (i32.const 16) (i32.add (i32.load (i32.const 16)) (i32.const 1)))))",
        );
        assert_ne!(reference, count_actions);
        fs::write(&plugin, wat::parse_str(&count_actions).unwrap()).unwrap();
        fs::write(&broken, b"not a component").unwrap();
        fs::write(&log, include_bytes!("../../examples/plugin-demo.log")).unwrap();
        let mut plugins = Plugins::load(&[broken, plugin], None);
        let snapshot = crate::replay(&log, &mut plugins).unwrap().unwrap();
        assert_eq!(snapshot.phase, Phase::GameOver);
        assert_eq!(snapshot.actions.len(), 2);
        assert_eq!(snapshot.friendly.len(), 1);
        let views = plugins.views();
        assert!(views[0].problem.is_some());
        assert!(views[1].problem.is_none());
        assert_eq!(views[1].badges, [("Actions".into(), 2)]);
    }
}
