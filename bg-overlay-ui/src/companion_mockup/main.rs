#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

mod analytics;
mod fixtures;
mod matches;
mod settings;
mod simulator;
mod theme;
mod tokens;

use analytics::AnalyticsState;
use eframe::egui::{self, Pos2, Stroke, Vec2, ViewportBuilder};
use fixtures::{FixtureMatch, generate_fixtures};
use matches::MatchesState;
use settings::SettingsState;
use simulator::SimulatorState;
use std::path::PathBuf;
use theme::{
    Palette, ThemeMode, apply_slopalytics_theme, apply_visuals, mono, nav_link, sans,
    theme_icon_button,
};
use tokens::AlmanacVisuals;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tab {
    Analytics,
    Matches,
    Simulator,
    Settings,
}

impl Tab {
    const ALL: [Self; 4] = [
        Self::Analytics,
        Self::Matches,
        Self::Simulator,
        Self::Settings,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Analytics => "Analytics",
            Self::Matches => "Matches",
            Self::Simulator => "Simulator",
            Self::Settings => "Settings",
        }
    }
}

struct CompanionMockup {
    tab: Tab,
    theme_mode: ThemeMode,
    dwm_synced_mode: Option<ThemeMode>,
    fixtures: Vec<FixtureMatch>,
    visuals: AlmanacVisuals,
    analytics: AnalyticsState,
    matches: MatchesState,
    simulator: SimulatorState,
    settings: SettingsState,
}

impl CompanionMockup {
    fn new(ctx: egui::Context, local_art: Option<PathBuf>) -> Self {
        let theme_mode = ThemeMode::Dark;
        apply_slopalytics_theme(&ctx, theme_mode);
        Self {
            tab: Tab::Analytics,
            theme_mode,
            dwm_synced_mode: None,
            fixtures: generate_fixtures(),
            visuals: AlmanacVisuals::new(ctx, local_art),
            analytics: AnalyticsState::default(),
            matches: MatchesState::default(),
            simulator: SimulatorState::default(),
            settings: SettingsState::default(),
        }
    }

    fn set_theme(&mut self, ctx: &egui::Context, mode: ThemeMode) {
        if self.theme_mode != mode {
            self.theme_mode = mode;
            apply_visuals(ctx, mode);
        }
    }

    fn sync_os_titlebar(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        if self.dwm_synced_mode == Some(self.theme_mode) {
            return;
        }
        self.dwm_synced_mode = Some(self.theme_mode);
        let sys_theme = match self.theme_mode {
            ThemeMode::Dark => egui::SystemTheme::Dark,
            ThemeMode::Light => egui::SystemTheme::Light,
        };
        ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(sys_theme));
        sync_windows_dwm_titlebar(frame, self.theme_mode);
    }
}

#[cfg(windows)]
fn sync_windows_dwm_titlebar(frame: &eframe::Frame, mode: ThemeMode) {
    use eframe::wgpu::rwh::{HasWindowHandle, RawWindowHandle};
    use std::ffi::c_void;

    #[link(name = "dwmapi")]
    unsafe extern "system" {
        fn DwmSetWindowAttribute(
            hwnd: isize,
            dw_attribute: u32,
            pv_attribute: *const c_void,
            cb_attribute: u32,
        ) -> i32;
    }

    let Ok(handle) = frame.window_handle() else {
        return;
    };
    let RawWindowHandle::Win32(win32) = handle.as_raw() else {
        return;
    };
    let hwnd = win32.hwnd.get();
    let dark: i32 = i32::from(mode == ThemeMode::Dark);
    // DWMWA_USE_IMMERSIVE_DARK_MODE: 20 (Win11 / Win10 20H1+), fallback 19 (older Win10)
    const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
    const DWMWA_USE_IMMERSIVE_DARK_MODE_PRE_20H1: u32 = 19;
    // DWMWA_CAPTION_COLOR (Win11 22H2+): COLORREF is 0x00BBGGRR
    const DWMWA_CAPTION_COLOR: u32 = 35;
    const DWMWA_TEXT_COLOR: u32 = 36;

    let caption_bgr: u32 = match mode {
        ThemeMode::Dark => 0x0000_0000,  // #000000
        ThemeMode::Light => 0x00EF_F4F6, // #F6F4EF Warm Editorial Paper
    };
    let text_bgr: u32 = match mode {
        ThemeMode::Dark => 0x00FF_FFFF,  // #FFFFFF
        ThemeMode::Light => 0x0013_1516, // #161513 Primary Ink
    };

    unsafe {
        let hr = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&raw const dark).cast::<c_void>(),
            std::mem::size_of::<i32>() as u32,
        );
        if hr != 0 {
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE_PRE_20H1,
                (&raw const dark).cast::<c_void>(),
                std::mem::size_of::<i32>() as u32,
            );
        }
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_CAPTION_COLOR,
            (&raw const caption_bgr).cast::<c_void>(),
            std::mem::size_of::<u32>() as u32,
        );
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_TEXT_COLOR,
            (&raw const text_bgr).cast::<c_void>(),
            std::mem::size_of::<u32>() as u32,
        );
    }
}

#[cfg(not(windows))]
fn sync_windows_dwm_titlebar(_frame: &eframe::Frame, _mode: ThemeMode) {}

impl eframe::App for CompanionMockup {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.sync_os_titlebar(ctx, frame);
        self.visuals.poll(ctx);
        let pal = Palette::of(ctx);
        let mut toggle_theme = false;

        // Single 36px top bar separated by a crisp 1px bottom hairline
        egui::TopBottomPanel::top("companion_top_bar")
            .exact_height(36.0)
            .frame(
                egui::Frame::new()
                    .fill(pal.bg)
                    .inner_margin(egui::Margin::symmetric(20, 0)),
            )
            .show(ctx, |ui| {
                let bar_rect = ui.max_rect().expand2(Vec2::new(20.0, 0.0));
                let y = (bar_rect.bottom() - 0.5).floor() + 0.5;
                ui.painter().line_segment(
                    [
                        Pos2::new(bar_rect.left(), y),
                        Pos2::new(bar_rect.right(), y),
                    ],
                    Stroke::new(1.0, pal.hairline),
                );

                ui.allocate_ui_with_layout(
                    Vec2::new(ui.available_width(), 35.0),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.spacing_mut().item_spacing.x = 18.0;

                        for tab in Tab::ALL {
                            if nav_link(ui, tab.label(), self.tab == tab, sans(13.0)).clicked() {
                                self.tab = tab;
                            }
                        }

                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 10.0;
                            ui.label(
                                egui::RichText::new("HS: Idle")
                                    .font(mono(11.5))
                                    .color(pal.text_secondary),
                            );
                            ui.label(
                                egui::RichText::new("·")
                                    .font(mono(11.5))
                                    .color(pal.text_muted),
                            );
                            if theme_icon_button(ui, self.theme_mode).clicked() {
                                toggle_theme = true;
                            }
                        });
                    },
                );
            });

        if toggle_theme {
            self.set_theme(ctx, self.theme_mode.toggle());
            self.sync_os_titlebar(ctx, frame);
        }

        let pal = Palette::of(ctx);
        let mut next_theme = self.theme_mode;
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(pal.bg).inner_margin(0))
            .show(ctx, |ui| match self.tab {
                Tab::Analytics => self.analytics.show(ui, &self.fixtures),
                Tab::Matches => {
                    if let Some(req) = self.matches.show(ui, &self.fixtures, &mut self.visuals) {
                        self.simulator.load_round(
                            req.hero,
                            req.round,
                            req.friendly_modifiers,
                            req.opponent_modifiers,
                        );
                        self.tab = Tab::Simulator;
                    }
                }
                Tab::Simulator => self.simulator.show(ui, &mut self.visuals),
                Tab::Settings => self.settings.show(ui, &mut next_theme),
            });

        if next_theme != self.theme_mode {
            self.set_theme(ctx, next_theme);
            self.sync_os_titlebar(ctx, frame);
        }
    }
}

fn main() -> anyhow::Result<()> {
    let native_options = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_title("cinder")
            .with_inner_size([1280.0, 720.0])
            .with_min_inner_size([860.0, 560.0]),
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };

    eframe::run_native(
        "cinder",
        native_options,
        Box::new(move |cc| Ok(Box::new(CompanionMockup::new(cc.egui_ctx.clone(), None)))),
    )
    .map_err(|error| anyhow::anyhow!("Failed to launch companion mockup: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_all_four_tabs_and_fixtures_cleanly() {
        let ctx = egui::Context::default();
        let mut app = CompanionMockup::new(ctx.clone(), None);
        assert_eq!(app.fixtures.len(), 52);

        for mode in [ThemeMode::Dark, ThemeMode::Light] {
            app.set_theme(&ctx, mode);
            app.matches.expanded_matches.insert(1);
            app.matches.expanded_matches.insert(52);
            for tab in Tab::ALL {
                app.tab = tab;
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        Pos2::ZERO,
                        Vec2::new(1280.0, 720.0),
                    )),
                    ..Default::default()
                };
                let mut theme_mode = app.theme_mode;
                let output = ctx.run(input, |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| match app.tab {
                        Tab::Analytics => app.analytics.show(ui, &app.fixtures),
                        Tab::Matches => {
                            let _ = app.matches.show(ui, &app.fixtures, &mut app.visuals);
                        }
                        Tab::Simulator => app.simulator.show(ui, &mut app.visuals),
                        Tab::Settings => app.settings.show(ui, &mut theme_mode),
                    });
                });
                assert!(
                    !output.shapes.is_empty(),
                    "tab {:?} ({:?}) rendered no shapes",
                    tab,
                    mode
                );
            }
        }
    }
}
