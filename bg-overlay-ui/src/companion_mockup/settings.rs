use crate::theme::{
    Palette, ThemeMode, h_hairline, mono, nav_link, sans, square_checkbox, text_action,
};
use eframe::egui::{self, CornerRadius, Stroke};

pub struct SettingsState {
    pub log_path: String,
    pub poll_interval_ms: u32,
    pub minimize_to_tray: bool,
    pub start_with_windows: bool,
    pub overlay_enabled: bool,
    pub compact_hud: bool,
    pub overlay_opacity_pct: u8,
    pub hotkey_pin: String,
    pub hotkey_lobby: String,
    pub hotkey_companion: String,
    pub plugins: [PluginRow; 3],
}

pub struct PluginRow {
    pub name: &'static str,
    pub status: PluginStatus,
    pub limits: &'static str,
    pub network: &'static str,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PluginStatus {
    Active,
    Paused,
    Blocked,
}

impl Default for SettingsState {
    fn default() -> Self {
        Self {
            log_path: r"C:\Program Files (x86)\Hearthstone\Logs".to_owned(),
            poll_interval_ms: 250,
            minimize_to_tray: true,
            start_with_windows: false,
            overlay_enabled: true,
            compact_hud: true,
            overlay_opacity_pct: 85,
            hotkey_pin: "Alt".to_owned(),
            hotkey_lobby: "Tab".to_owned(),
            hotkey_companion: "F9".to_owned(),
            plugins: [
                PluginRow {
                    name: "action-counter.wasm",
                    status: PluginStatus::Active,
                    limits: "16 MB / 2.0M fuel",
                    network: "none (offline)",
                },
                PluginRow {
                    name: "meta-tier-lookup.wasm",
                    status: PluginStatus::Paused,
                    limits: "32 MB / 5.0M fuel",
                    network: "api.slopalytics.com",
                },
                PluginRow {
                    name: "duos-ping-helper.wasm",
                    status: PluginStatus::Blocked,
                    limits: "16 MB / 1.0M fuel",
                    network: "denied (unlisted host)",
                },
            ],
        }
    }
}

impl SettingsState {
    pub fn show(&mut self, ui: &mut egui::Ui, theme_mode: &mut ThemeMode) {
        let pal = Palette::of(ui.ctx());
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(pal.bg)
                    .inner_margin(egui::Margin::symmetric(28, 18)),
            )
            .show_inside(ui, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let max_w = ui.available_width().min(860.0);
                        ui.set_max_width(max_w);

                        // Appearance & Tray / Log Polling
                        section_header(ui, "Tray & Log Polling", pal);
                        kv_row(ui, "Appearance", pal, |ui| {
                            ui.spacing_mut().item_spacing.x = 14.0;
                            if nav_link(ui, "Dark", *theme_mode == ThemeMode::Dark, sans(12.5))
                                .clicked()
                            {
                                *theme_mode = ThemeMode::Dark;
                            }
                            if nav_link(ui, "Light", *theme_mode == ThemeMode::Light, sans(12.5))
                                .clicked()
                            {
                                *theme_mode = ThemeMode::Light;
                            }
                        });
                        kv_row(ui, "Hearthstone Logs directory", pal, |ui| {
                            egui::Frame::new()
                                .fill(pal.bg)
                                .stroke(Stroke::new(1.0, pal.hairline))
                                .corner_radius(CornerRadius::ZERO)
                                .inner_margin(egui::Margin::symmetric(8, 3))
                                .show(ui, |ui| {
                                    ui.add(
                                        egui::TextEdit::singleline(&mut self.log_path)
                                            .desired_width(360.0)
                                            .frame(false)
                                            .font(mono(11.5)),
                                    );
                                });
                        });
                        kv_row(ui, "Poll interval", pal, |ui| {
                            ui.add(
                                egui::DragValue::new(&mut self.poll_interval_ms)
                                    .range(50..=2000)
                                    .suffix(" ms")
                                    .speed(10.0),
                            );
                        });
                        kv_row(ui, "System tray", pal, |ui| {
                            square_checkbox(
                                ui,
                                &mut self.minimize_to_tray,
                                "Minimize companion window to system tray on close",
                                None,
                            );
                        });
                        kv_row(ui, "Startup", pal, |ui| {
                            square_checkbox(
                                ui,
                                &mut self.start_with_windows,
                                "Launch minimized with Windows",
                                None,
                            );
                        });

                        ui.add_space(16.0);
                        h_hairline(ui, pal.hairline);
                        ui.add_space(16.0);

                        // Section 2: Overlay Toggles & Hotkeys
                        section_header(ui, "Overlay Toggles & Hotkeys", pal);
                        kv_row(ui, "In-game HUD overlay", pal, |ui| {
                            square_checkbox(
                                ui,
                                &mut self.overlay_enabled,
                                "Render combat odds and scouted board overlay",
                                None,
                            );
                        });
                        kv_row(ui, "HUD density", pal, |ui| {
                            square_checkbox(ui, &mut self.compact_hud, "Compact mode", None);
                        });
                        kv_row(ui, "Overlay opacity", pal, |ui| {
                            ui.add(
                                egui::DragValue::new(&mut self.overlay_opacity_pct)
                                    .range(30..=100)
                                    .suffix("%"),
                            );
                        });
                        kv_row(ui, "Pin overlay", pal, |ui| {
                            hotkey_badge(ui, &self.hotkey_pin, pal);
                        });
                        kv_row(ui, "Lobby board grid", pal, |ui| {
                            hotkey_badge(ui, &self.hotkey_lobby, pal);
                        });
                        kv_row(ui, "Toggle companion window", pal, |ui| {
                            hotkey_badge(ui, &self.hotkey_companion, pal);
                        });

                        ui.add_space(16.0);
                        h_hairline(ui, pal.hairline);
                        ui.add_space(16.0);

                        // Section 3: Compact 3-row WASM Plugin Sandbox Table
                        section_header(ui, "WASM Plugin Sandbox", pal);

                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.add_sized(
                                [210.0, 18.0],
                                egui::Label::new(
                                    egui::RichText::new("PLUGIN")
                                        .font(mono(10.5))
                                        .color(pal.text_muted),
                                ),
                            );
                            ui.add_sized(
                                [100.0, 18.0],
                                egui::Label::new(
                                    egui::RichText::new("STATUS")
                                        .font(mono(10.5))
                                        .color(pal.text_muted),
                                ),
                            );
                            ui.add_sized(
                                [190.0, 18.0],
                                egui::Label::new(
                                    egui::RichText::new("MEMORY / FUEL CAP")
                                        .font(mono(10.5))
                                        .color(pal.text_muted),
                                ),
                            );
                            ui.label(
                                egui::RichText::new("NETWORK ALLOWLIST")
                                    .font(mono(10.5))
                                    .color(pal.text_muted),
                            );
                        });
                        h_hairline(ui, pal.hairline);

                        for plugin in &mut self.plugins {
                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                ui.add_sized(
                                    [210.0, 20.0],
                                    egui::Label::new(
                                        egui::RichText::new(plugin.name)
                                            .font(mono(12.0))
                                            .color(pal.text_primary),
                                    ),
                                );
                                let (st_label, st_color) = match plugin.status {
                                    PluginStatus::Active => ("Active", pal.semantic_win),
                                    PluginStatus::Paused => ("Paused", pal.text_secondary),
                                    PluginStatus::Blocked => ("Blocked", pal.semantic_warn),
                                };
                                ui.allocate_ui_with_layout(
                                    egui::vec2(100.0, 20.0),
                                    egui::Layout::left_to_right(egui::Align::Center),
                                    |ui| {
                                        if text_action(ui, st_label, st_color, mono(11.5)).clicked()
                                        {
                                            plugin.status = match plugin.status {
                                                PluginStatus::Active => PluginStatus::Paused,
                                                PluginStatus::Paused => PluginStatus::Active,
                                                PluginStatus::Blocked => PluginStatus::Blocked,
                                            };
                                        }
                                    },
                                );
                                ui.add_sized(
                                    [190.0, 20.0],
                                    egui::Label::new(
                                        egui::RichText::new(plugin.limits)
                                            .font(mono(11.5))
                                            .color(pal.text_secondary),
                                    ),
                                );
                                let net_color = if plugin.status == PluginStatus::Blocked {
                                    pal.semantic_warn
                                } else {
                                    pal.text_secondary
                                };
                                ui.label(
                                    egui::RichText::new(plugin.network)
                                        .font(mono(11.5))
                                        .color(net_color),
                                );
                            });
                            ui.add_space(6.0);
                            h_hairline(ui, pal.row_hairline);
                        }
                    });
            });
    }
}

fn section_header(ui: &mut egui::Ui, title: &str, pal: Palette) {
    ui.label(
        egui::RichText::new(title)
            .font(sans(14.5))
            .color(pal.text_primary),
    );
    ui.add_space(10.0);
}

fn kv_row(ui: &mut egui::Ui, key: &str, pal: Palette, add_value: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(
            egui::vec2(230.0, 24.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.label(
                    egui::RichText::new(key)
                        .font(sans(12.5))
                        .color(pal.text_secondary),
                );
            },
        );
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            add_value(ui);
        });
    });
    ui.add_space(5.0);
}

fn hotkey_badge(ui: &mut egui::Ui, key: &str, pal: Palette) {
    egui::Frame::new()
        .fill(pal.bg)
        .stroke(Stroke::new(1.0, pal.accent_coral))
        .corner_radius(CornerRadius::ZERO)
        .inner_margin(egui::Margin::symmetric(8, 2))
        .show(ui, |ui| {
            ui.label(
                egui::RichText::new(key)
                    .font(mono(11.5))
                    .color(pal.text_primary),
            );
        });
}
