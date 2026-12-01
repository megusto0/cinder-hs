pub use crate::hdt_overlay::odds_bar::OddsDisplayMode;
use crate::i18n::Language;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    env, fs,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeMode {
    #[default]
    Dark,
    Light,
}

impl ThemeMode {
    #[allow(dead_code)]
    pub fn toggle(self) -> Self {
        match self {
            Self::Dark => Self::Light,
            Self::Light => Self::Dark,
        }
    }

    #[allow(dead_code)]
    pub fn label(self) -> &'static str {
        match self {
            Self::Dark => crate::i18n::t("Dark", "Тёмная"),
            Self::Light => crate::i18n::t("Light", "Светлая"),
        }
    }
}

pub const GITHUB_STAR_MIN_GAMES: u32 = 3;

pub const DEFAULT_REPORT_ENDPOINT_URL: &str = match option_env!("CINDER_REPORT_URL") {
    Some(url) => url,
    None => "https://cinder-report-worker.ohawiwuxe224.workers.dev/report",
};

#[cfg_attr(test, allow(dead_code))]
pub const DEFAULT_REPORT_TOKEN: &str = match option_env!("CINDER_REPORT_TOKEN") {
    Some(tok) => tok,
    None => "",
};

pub const WINDOW_SIZE_PRESETS: [(&str, &str, u16, u16); 3] = [
    ("Compact", "Компакт", 960, 620),
    ("Standard", "Стандарт", 1280, 720),
    ("Wide", "Широкий", 1440, 860),
];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CinderConfig {
    pub hs_logs_dir: String,
    pub minimize_to_tray: bool,
    pub launch_with_windows: bool,
    pub overlay_enabled: bool,
    pub overlay_opacity_pct: u8,
    pub overlay_compact: bool,
    pub overlay_show_turn_counter: bool,
    pub overlay_show_combat_timer: bool,
    pub overlay_odds_mode: OddsDisplayMode,
    pub window_width: u16,
    pub window_height: u16,
    pub hotkey_pin: String,
    pub hotkey_lobby: String,
    pub hotkey_companion: String,
    pub theme: ThemeMode,
    pub language: Language,
    pub battletag: String,
    pub region: String,
    pub active_games_logged: u32,
    pub github_star_prompt_shown: bool,
    pub auto_report_unexpected_outcomes: bool,
}

impl Default for CinderConfig {
    fn default() -> Self {
        Self {
            hs_logs_dir: String::new(),
            minimize_to_tray: false,
            launch_with_windows: false,
            overlay_enabled: true,
            overlay_opacity_pct: 92,
            overlay_compact: false,
            overlay_show_turn_counter: true,
            overlay_show_combat_timer: true,
            overlay_odds_mode: OddsDisplayMode::Always,
            window_width: 1280,
            window_height: 720,
            hotkey_pin: "Alt+Shift".to_owned(),
            hotkey_lobby: "Tab".to_owned(),
            hotkey_companion: "F9".to_owned(),
            theme: ThemeMode::Dark,
            language: Language::En,
            battletag: String::new(),
            region: "US".to_owned(),
            active_games_logged: 0,
            github_star_prompt_shown: false,
            auto_report_unexpected_outcomes: true,
        }
    }
}

impl CinderConfig {
    pub const REGIONS: [&'static str; 3] = ["US", "EU", "AP"];

    pub fn app_data_dir() -> PathBuf {
        #[cfg(windows)]
        {
            if let Some(local) = env::var_os("LOCALAPPDATA") {
                return PathBuf::from(local).join("TavernTrace");
            }
        }
        #[cfg(not(windows))]
        {
            if let Some(xdg) = env::var_os("XDG_DATA_HOME") {
                return PathBuf::from(xdg).join("TavernTrace");
            }
            if let Some(home) = env::var_os("HOME") {
                return PathBuf::from(home).join(".local/share/TavernTrace");
            }
        }
        PathBuf::from(".")
    }

    pub fn config_path() -> PathBuf {
        Self::app_data_dir().join("cinder_settings.json")
    }

    pub fn default_db_path() -> PathBuf {
        Self::app_data_dir().join("cinder_matches.sqlite3")
    }

    pub fn bgs_cache_dir() -> PathBuf {
        Self::app_data_dir().join("bgs_cache")
    }

    #[cfg_attr(test, allow(dead_code))]
    pub fn live_sim_bench_path() -> PathBuf {
        Self::app_data_dir().join("live_sim_bench.jsonl")
    }

    #[cfg_attr(test, allow(dead_code))]
    pub fn unexpected_outcomes_path() -> PathBuf {
        Self::app_data_dir().join("unexpected_outcomes.jsonl")
    }

    pub fn default_cards_path_for(lang: Language) -> Option<PathBuf> {
        let mut filenames = Vec::new();
        if lang == Language::Ru {
            filenames.push("cards_snapshot_ruRU.json");
        }
        filenames.push("cards_snapshot.json");

        let mut candidates = Vec::new();
        for name in filenames {
            if let Ok(exe) = env::current_exe()
                && let Some(dir) = exe.parent()
            {
                candidates.push(dir.join("assets").join(name));
                candidates.push(dir.join(name));
            }
            candidates.push(PathBuf::from("assets").join(name));
            candidates.push(
                Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../assets")
                    .join(name),
            );
            candidates.push(Self::app_data_dir().join(name));
        }
        candidates.into_iter().find(|p| p.is_file())
    }

    pub fn normalized(&self) -> Self {
        let mut next = self.clone();
        next.overlay_opacity_pct = next.overlay_opacity_pct.clamp(30, 100);
        next.window_width = next.window_width.clamp(860, 3840);
        next.window_height = next.window_height.clamp(560, 2160);
        if !Self::REGIONS.contains(&next.region.as_str()) {
            next.region = "US".to_owned();
        }
        let pin_trimmed = next.hotkey_pin.trim();
        if pin_trimmed.is_empty() || pin_trimmed.eq_ignore_ascii_case("Alt") {
            next.hotkey_pin = "Alt+Shift".to_owned();
        }
        if next.hotkey_lobby.trim().is_empty() {
            next.hotkey_lobby = "Tab".to_owned();
        }
        if next.hotkey_companion.trim().is_empty() {
            next.hotkey_companion = "F9".to_owned();
        }
        next
    }

    pub fn load() -> Self {
        let path = Self::config_path();
        let Ok(raw) = fs::read_to_string(&path) else {
            return Self::default();
        };
        serde_json::from_str::<Self>(&raw)
            .unwrap_or_default()
            .normalized()
    }

    pub fn save(&self) -> Result<()> {
        let path = Self::config_path();
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)
                .with_context(|| format!("creating config dir {}", parent.display()))?;
        }
        let body =
            serde_json::to_string_pretty(&self.normalized()).context("serializing CinderConfig")?;
        fs::write(&path, body).with_context(|| format!("writing config to {}", path.display()))?;
        Ok(())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CliOptions {
    pub demo: bool,
    pub logs_dir: Option<PathBuf>,
    pub cards_path: Option<PathBuf>,
    pub db_path: Option<PathBuf>,
    pub language: Option<Language>,
    pub show_help: bool,
}

impl CliOptions {
    pub fn parse() -> Self {
        Self::parse_from(env::args().skip(1))
    }

    pub fn parse_from<I, S>(args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let mut out = Self::default();
        let mut iter = args.into_iter().map(Into::into);
        while let Some(arg) = iter.next() {
            match arg.as_str() {
                "--demo" | "--overlay-mockup" => out.demo = true,
                "--help" | "-h" => out.show_help = true,
                "--logs" => {
                    if let Some(val) = iter.next() {
                        out.logs_dir = Some(PathBuf::from(val));
                    }
                }
                "--cards" => {
                    if let Some(val) = iter.next() {
                        out.cards_path = Some(PathBuf::from(val));
                    }
                }
                "--db" => {
                    if let Some(val) = iter.next() {
                        out.db_path = Some(PathBuf::from(val));
                    }
                }
                "--lang" => {
                    if let Some(val) = iter.next() {
                        out.language = Language::from_code(&val);
                    }
                }
                other => {
                    if let Some(val) = other.strip_prefix("--logs=") {
                        out.logs_dir = Some(PathBuf::from(val));
                    } else if let Some(val) = other.strip_prefix("--cards=") {
                        out.cards_path = Some(PathBuf::from(val));
                    } else if let Some(val) = other.strip_prefix("--db=") {
                        out.db_path = Some(PathBuf::from(val));
                    } else if let Some(val) = other.strip_prefix("--lang=") {
                        out.language = Language::from_code(val);
                    }
                }
            }
        }
        out
    }

    pub fn help_text() -> &'static str {
        "cinder — TavernTrace Hearthstone Battlegrounds Companion & Overlay\n\n\
         USAGE:\n\
         \tcinder [OPTIONS]\n\n\
         OPTIONS:\n\
         \t--demo, --overlay-mockup    Launch with offline sample matches and overlay preview\n\
         \t--logs <path>               Override Hearthstone Logs directory\n\
         \t--cards <path>              Override cards_snapshot.json path\n\
         \t--db <path>                 Override SQLite match history database path\n\
         \t--lang <en|ru>              Override UI & card language (en or ru)\n\
         \t-h, --help                  Show this help message"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_cli_flags_and_aliases() {
        let opts = CliOptions::parse_from([
            "--overlay-mockup",
            "--logs",
            "C:/hs/Logs",
            "--cards=cards.json",
            "--db",
            "matches.sqlite3",
        ]);
        assert!(opts.demo);
        assert_eq!(opts.logs_dir, Some(PathBuf::from("C:/hs/Logs")));
        assert_eq!(opts.cards_path, Some(PathBuf::from("cards.json")));
        assert_eq!(opts.db_path, Some(PathBuf::from("matches.sqlite3")));
        assert!(!opts.show_help);
    }

    #[test]
    fn config_normalizes_opacity_and_region() {
        let cfg = CinderConfig {
            overlay_opacity_pct: 12,
            region: "INVALID".to_owned(),
            window_width: 200,
            window_height: 9999,
            ..Default::default()
        }
        .normalized();
        assert_eq!(cfg.overlay_opacity_pct, 30);
        assert_eq!(cfg.region, "US");
        assert_eq!(cfg.window_width, 860);
        assert_eq!(cfg.window_height, 2160);
    }

    #[test]
    fn default_close_exits_instead_of_minimizing_to_tray() {
        assert!(!CinderConfig::default().minimize_to_tray);
    }

    #[test]
    fn legacy_json_defaults_star_prompt_fields_and_round_trips() {
        let legacy: CinderConfig =
            serde_json::from_str(r#"{"region":"EU","overlay_opacity_pct":80}"#).unwrap();
        assert_eq!(legacy.region, "EU");
        assert_eq!(legacy.active_games_logged, 0);
        assert!(!legacy.github_star_prompt_shown);
        assert!(legacy.auto_report_unexpected_outcomes);
        assert!(legacy.overlay_show_turn_counter);
        assert!(legacy.overlay_show_combat_timer);
        assert_eq!(legacy.overlay_odds_mode, OddsDisplayMode::Always);
        assert_eq!(legacy.window_width, 1280);
        assert_eq!(legacy.window_height, 720);

        for mode in [
            OddsDisplayMode::ShopOnly,
            OddsDisplayMode::HoverOnly,
            OddsDisplayMode::Off,
        ] {
            let updated = CinderConfig {
                active_games_logged: GITHUB_STAR_MIN_GAMES + 2,
                github_star_prompt_shown: true,
                overlay_show_turn_counter: false,
                overlay_show_combat_timer: false,
                overlay_odds_mode: mode,
                window_width: 1440,
                window_height: 860,
                auto_report_unexpected_outcomes: false,
                ..legacy.clone()
            };
            let raw = serde_json::to_string(&updated).unwrap();
            let decoded: CinderConfig = serde_json::from_str(&raw).unwrap();
            assert_eq!(decoded.active_games_logged, GITHUB_STAR_MIN_GAMES + 2);
            assert!(decoded.github_star_prompt_shown);
            assert!(!decoded.overlay_show_turn_counter);
            assert!(!decoded.overlay_show_combat_timer);
            assert_eq!(decoded.overlay_odds_mode, mode);
            assert_eq!(decoded.window_width, 1440);
            assert_eq!(decoded.window_height, 860);
            assert!(!decoded.auto_report_unexpected_outcomes);
        }
    }
}
