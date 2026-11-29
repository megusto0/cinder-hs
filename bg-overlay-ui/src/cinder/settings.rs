use super::config::{CinderConfig, ThemeMode};
use super::models::LogStatus;
use super::theme::{
    PAGE_PAD_X, PAGE_PAD_Y, Palette, TYPE_BODY, TYPE_CONTROL, TYPE_EYEBROW, TYPE_SECTION,
    h_hairline, hairline_action, mono, sans, sans_bold, square_checkbox,
};
use super::updater::UpdateState;
use crate::i18n::{Language, t};
use eframe::egui::{self, CornerRadius, Pos2, Rect, Stroke, UiBuilder, Vec2};
use std::path::Path;

#[derive(Default)]
pub struct SettingsAction {
    pub config_changed: bool,
    pub theme_changed: bool,
    pub language_changed: bool,
    pub logs_dir_changed: bool,
    pub launch_with_windows_toggled: Option<bool>,
    pub enable_logging: bool,
    pub open_data_dir: bool,
    pub quit_now: bool,
    pub check_updates: bool,
    pub install_update: bool,
    pub open_releases: bool,
}

#[derive(Default)]
pub struct SettingsView {
    pub logs_dir_draft: String,
    logs_dir_synced: bool,
    pub logs_dir_edited: bool,
    pub logs_dir_error: Option<String>,
    pub logging_notice: Option<(String, bool)>,
}

impl SettingsView {
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        config: &mut CinderConfig,
        log_status: LogStatus,
        update_state: &UpdateState,
        in_match: bool,
    ) -> SettingsAction {
        let pal = Palette::of(ui.ctx());
        let mut action = SettingsAction::default();
        if !self.logs_dir_synced {
            self.logs_dir_draft = config.hs_logs_dir.clone();
            self.logs_dir_synced = true;
        }

        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(pal.bg)
                    .inner_margin(egui::Margin::symmetric(PAGE_PAD_X, PAGE_PAD_Y)),
            )
            .show_inside(ui, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let avail_w = ui.available_width();
                        if avail_w >= 1180.0 {
                            let col_gap = 28.0_f32;
                            let col_w = ((avail_w - col_gap * 2.0 - 1.0) * 0.5).max(320.0);
                            let top_y = ui.cursor().top();
                            let left_x = ui.cursor().left();
                            let div_x = (left_x + col_w + col_gap).floor() + 0.5;
                            let col_h = ui.available_height().max(480.0);

                            let left_rect = Rect::from_min_size(
                                Pos2::new(left_x, top_y),
                                Vec2::new(col_w, col_h),
                            );
                            let right_rect = Rect::from_min_size(
                                Pos2::new(left_x + col_w + col_gap * 2.0 + 1.0, top_y),
                                Vec2::new(col_w, col_h),
                            );

                            let left_bottom = ui
                                .scope_builder(UiBuilder::new().max_rect(left_rect), |ui| {
                                    ui.set_clip_rect(left_rect.intersect(ui.clip_rect()));
                                    self.show_app_section(
                                        ui,
                                        config,
                                        log_status,
                                        update_state,
                                        in_match,
                                        pal,
                                        &mut action,
                                    );
                                    ui.cursor().top()
                                })
                                .inner;

                            let right_bottom = ui
                                .scope_builder(UiBuilder::new().max_rect(right_rect), |ui| {
                                    ui.set_clip_rect(right_rect.intersect(ui.clip_rect()));
                                    Self::show_overlay_section(ui, config, pal, &mut action);
                                    ui.cursor().top()
                                })
                                .inner;

                            let bottom_y = left_bottom.max(right_bottom).max(top_y + 120.0);
                            ui.painter().line_segment(
                                [Pos2::new(div_x, top_y), Pos2::new(div_x, bottom_y)],
                                Stroke::new(1.0, pal.hairline),
                            );
                            ui.allocate_exact_size(
                                Vec2::new(avail_w, (bottom_y - top_y + 8.0).max(1.0)),
                                egui::Sense::hover(),
                            );
                        } else {
                            self.show_app_section(
                                ui,
                                config,
                                log_status,
                                update_state,
                                in_match,
                                pal,
                                &mut action,
                            );
                            ui.add_space(16.0);
                            h_hairline(ui, pal.hairline);
                            ui.add_space(16.0);
                            Self::show_overlay_section(ui, config, pal, &mut action);
                        }

                        ui.add_space(20.0);
                        h_hairline(ui, pal.hairline);
                        ui.add_space(12.0);
                        ui.horizontal(|ui| {
                            if hairline_action(ui, t("Quit cinder", "Выйти из cinder"), false, true)
                                .clicked()
                            {
                                action.quit_now = true;
                            }
                            ui.add_space(6.0);
                            if hairline_action(
                                ui,
                                t("Open data folder", "Открыть папку данных"),
                                false,
                                true,
                            )
                            .clicked()
                            {
                                action.open_data_dir = true;
                            }
                            ui.add_space(10.0);
                            ui.label(
                                egui::RichText::new(t(
                                    "Exits companion window and tray service",
                                    "Закрывает окно компаньона и значок в трее",
                                ))
                                .font(sans(TYPE_BODY))
                                .color(pal.text_muted),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "cinder v{} ({})",
                                            crate::APP_VERSION,
                                            crate::APP_GIT_SHA
                                        ))
                                        .font(mono(TYPE_BODY))
                                        .color(pal.text_muted),
                                    );
                                },
                            );
                        });
                    });
            });

        action
    }

    fn commit_logs_dir(&mut self, config: &mut CinderConfig, action: &mut SettingsAction) {
        let trimmed = self.logs_dir_draft.trim().to_owned();
        if trimmed.is_empty() {
            self.logs_dir_error = None;
            self.logs_dir_edited = false;
            self.logs_dir_draft.clear();
            if !config.hs_logs_dir.is_empty() {
                config.hs_logs_dir.clear();
                action.config_changed = true;
                action.logs_dir_changed = true;
            }
            return;
        }
        if !Path::new(&trimmed).is_dir() {
            self.logs_dir_error = Some(
                t(
                    "Directory does not exist on disk",
                    "Папка не найдена на диске",
                )
                .to_owned(),
            );
            return;
        }
        self.logs_dir_error = None;
        self.logs_dir_edited = false;
        self.logs_dir_draft = trimmed.clone();
        if config.hs_logs_dir != trimmed {
            config.hs_logs_dir = trimmed;
            action.config_changed = true;
            action.logs_dir_changed = true;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn show_app_section(
        &mut self,
        ui: &mut egui::Ui,
        config: &mut CinderConfig,
        log_status: LogStatus,
        update_state: &UpdateState,
        in_match: bool,
        pal: Palette,
        action: &mut SettingsAction,
    ) {
        section_header(ui, t("Application & Data", "Приложение и данные"), pal);
        kv_row(
            ui,
            t("Hearthstone Logs directory", "Папка логов Hearthstone"),
            pal,
            |ui| {
                let input_w = (ui.available_width() - 128.0).max(140.0);
                let mut commit_edit = false;
                egui::Frame::new()
                    .fill(pal.bg)
                    .stroke(Stroke::new(
                        1.0,
                        if self.logs_dir_error.is_some() {
                            pal.semantic_loss
                        } else {
                            pal.hairline
                        },
                    ))
                    .corner_radius(CornerRadius::ZERO)
                    .inner_margin(egui::Margin::symmetric(8, 3))
                    .show(ui, |ui| {
                        let resp = ui.add(
                            egui::TextEdit::singleline(&mut self.logs_dir_draft)
                                .desired_width(input_w)
                                .frame(false)
                                .font(mono(TYPE_BODY))
                                .hint_text(
                                    egui::RichText::new(t(
                                        "Path to Hearthstone Logs",
                                        "Путь к папке Logs Hearthstone",
                                    ))
                                    .color(pal.text_muted),
                                ),
                        );
                        if !self.logs_dir_edited
                            && !resp.has_focus()
                            && self.logs_dir_error.is_none()
                            && self.logs_dir_draft != config.hs_logs_dir
                        {
                            self.logs_dir_draft = config.hs_logs_dir.clone();
                        }
                        if resp.changed() {
                            self.logs_dir_edited = true;
                            self.logs_dir_error = None;
                        }
                        let enter_pressed = resp.lost_focus()
                            && ui.ctx().input(|i| i.key_pressed(egui::Key::Enter));
                        if enter_pressed {
                            commit_edit = true;
                        }
                        if !self.logs_dir_draft.is_empty() {
                            resp.on_hover_text(&self.logs_dir_draft);
                        }
                    });
                if commit_edit {
                    self.commit_logs_dir(config, action);
                }
                if hairline_action(ui, t("Auto-Detect", "Найти"), false, true).clicked() {
                    if let Some(found) = bg_log_watcher::discover_logs() {
                        let next = found.to_string_lossy().into_owned();
                        self.logs_dir_draft = next;
                        self.commit_logs_dir(config, action);
                    } else {
                        self.logs_dir_error = Some(
                            t(
                                "Could not find Hearthstone Logs folder automatically",
                                "Не удалось автоматически найти папку Logs Hearthstone",
                            )
                            .to_owned(),
                        );
                    }
                }
            },
        );
        if self.logs_dir_edited && self.logs_dir_draft.trim() != config.hs_logs_dir.trim() {
            kv_row(ui, "", pal, |ui| {
                if hairline_action(ui, t("Apply", "Применить"), true, true).clicked() {
                    self.commit_logs_dir(config, action);
                }
                if hairline_action(ui, t("Reset", "Сбросить"), false, true).clicked() {
                    self.logs_dir_draft = config.hs_logs_dir.clone();
                    self.logs_dir_edited = false;
                    self.logs_dir_error = None;
                }
                ui.label(
                    egui::RichText::new(t("Unsaved path change", "Несохранённое изменение пути"))
                        .font(sans(TYPE_EYEBROW))
                        .color(pal.text_muted),
                );
            });
        }
        if let Some(err) = self.logs_dir_error.as_deref() {
            kv_row(ui, "", pal, |ui| {
                ui.label(
                    egui::RichText::new(err)
                        .font(sans(TYPE_BODY))
                        .color(pal.semantic_loss),
                );
            });
        }
        kv_row(
            ui,
            t("Power.log status", "Статус Power.log"),
            pal,
            |ui| {
                let (status_text, status_color) = match log_status {
                    LogStatus::InMatch => (
                        t("Active match detected", "Обнаружен активный матч"),
                        pal.semantic_win,
                    ),
                    LogStatus::Tailing => (
                        t("Tailing live logs", "Чтение логов в реальном времени"),
                        pal.semantic_win,
                    ),
                    LogStatus::WaitingForLog => (
                        t(
                            "Hearthstone running · Waiting for log",
                            "Hearthstone запущен · Ожидание лога",
                        ),
                        pal.text_secondary,
                    ),
                    LogStatus::WaitingForHs => (
                        t(
                            "Ready · Waiting for Hearthstone",
                            "Готов · Ожидание Hearthstone",
                        ),
                        pal.text_secondary,
                    ),
                    LogStatus::PowerLogDisabled => (
                        t(
                            "Logging disabled in log.config",
                            "Логирование отключено в log.config",
                        ),
                        pal.semantic_warn,
                    ),
                    LogStatus::InvalidDir => (
                        t("Logs directory not found", "Папка логов не найдена"),
                        pal.semantic_loss,
                    ),
                    LogStatus::NoDir => (
                        t("Logs directory not set", "Папка логов не указана"),
                        pal.semantic_warn,
                    ),
                };
                ui.label(
                    egui::RichText::new(status_text)
                        .font(sans(TYPE_BODY))
                        .color(status_color),
                );
                if log_status == LogStatus::PowerLogDisabled
                    && hairline_action(ui, t("Enable logging", "Включить логи"), false, true)
                        .clicked()
                {
                    action.enable_logging = true;
                }
            },
        );
        if let Some((notice, is_err)) = self.logging_notice.as_ref() {
            kv_row(ui, "", pal, |ui| {
                ui.label(
                    egui::RichText::new(notice)
                        .font(sans(TYPE_BODY))
                        .color(if *is_err {
                            pal.semantic_loss
                        } else {
                            pal.semantic_win
                        }),
                );
            });
        }
        kv_row(
            ui,
            t("System tray", "Системный трей"),
            pal,
            |ui| {
                if square_checkbox(
                    ui,
                    &mut config.minimize_to_tray,
                    t(
                        "Minimize companion window to system tray on close",
                        "Сворачивать окно компаньона в трей при закрытии",
                    ),
                    None,
                ) {
                    action.config_changed = true;
                }
            },
        );
        kv_row(ui, t("Startup", "Автозапуск"), pal, |ui| {
            if square_checkbox(
                ui,
                &mut config.launch_with_windows,
                t("Launch with Windows", "Запускать вместе с Windows"),
                None,
            ) {
                action.config_changed = true;
                action.launch_with_windows_toggled = Some(config.launch_with_windows);
            }
        });
        kv_row(ui, t("Theme", "Тема"), pal, |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            for (mode, label) in [
                (ThemeMode::Dark, t("OLED Dark", "OLED Тёмная")),
                (ThemeMode::Light, t("Warm Paper Light", "Светлая бумага")),
            ] {
                if theme_segment_button(ui, label, config.theme == mode, pal).clicked()
                    && config.theme != mode
                {
                    config.theme = mode;
                    action.config_changed = true;
                    action.theme_changed = true;
                }
            }
        });
        kv_row(ui, t("Language", "Язык"), pal, |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            for lang in Language::ALL {
                if theme_segment_button(ui, lang.label(), config.language == lang, pal).clicked()
                    && config.language != lang
                {
                    config.language = lang;
                    action.config_changed = true;
                    action.language_changed = true;
                }
            }
        });
        kv_row(
            ui,
            t("Updates", "Обновления"),
            pal,
            |ui| match update_state {
                UpdateState::Idle => {
                    ui.label(
                        egui::RichText::new(format!("v{}", crate::APP_VERSION))
                            .font(mono(TYPE_BODY))
                            .color(pal.text_secondary),
                    );
                    if hairline_action(
                        ui,
                        t("Check for updates", "Проверить обновления"),
                        false,
                        true,
                    )
                    .clicked()
                    {
                        action.check_updates = true;
                    }
                }
                UpdateState::Checking => {
                    ui.label(
                        egui::RichText::new(t("Checking GitHub Releases…", "Проверка релизов…"))
                            .font(sans(TYPE_BODY))
                            .color(pal.text_secondary),
                    );
                }
                UpdateState::UpToDate => {
                    ui.label(
                        egui::RichText::new(t("Up to date", "Установлена актуальная версия"))
                            .font(sans(TYPE_BODY))
                            .color(pal.semantic_win),
                    );
                    if hairline_action(
                        ui,
                        t("Check for updates", "Проверить обновления"),
                        false,
                        true,
                    )
                    .clicked()
                    {
                        action.check_updates = true;
                    }
                }
                UpdateState::Available(info) => {
                    ui.label(
                        egui::RichText::new(if crate::i18n::current_lang() == Language::Ru {
                            format!("Доступна {}", info.tag_name)
                        } else {
                            format!("{} available", info.tag_name)
                        })
                        .font(sans_bold(TYPE_BODY))
                        .color(pal.accent_coral),
                    );
                    let btn = hairline_action(
                        ui,
                        t("Update & restart", "Обновить и перезапустить"),
                        true,
                        !in_match,
                    );
                    if in_match {
                        btn.on_hover_text(t(
                            "Finish current match before updating",
                            "Завершите текущий матч перед обновлением",
                        ));
                    } else if btn.clicked() {
                        action.install_update = true;
                    }
                    if hairline_action(ui, t("Releases", "Релизы"), false, true).clicked() {
                        action.open_releases = true;
                    }
                }
                UpdateState::Downloading {
                    tag,
                    downloaded,
                    total,
                } => {
                    let mb = *downloaded as f64 / (1024.0 * 1024.0);
                    let msg = if let Some(tot) = total
                        && *tot > 0
                    {
                        let pct = ((*downloaded as f64 / *tot as f64) * 100.0).clamp(0.0, 100.0);
                        let tot_mb = *tot as f64 / (1024.0 * 1024.0);
                        if crate::i18n::current_lang() == Language::Ru {
                            format!("Скачивание {tag}: {pct:.0}% ({mb:.1} / {tot_mb:.1} МБ)…")
                        } else {
                            format!("Downloading {tag}: {pct:.0}% ({mb:.1} / {tot_mb:.1} MB)…")
                        }
                    } else if crate::i18n::current_lang() == Language::Ru {
                        format!("Скачивание {tag}: {mb:.1} МБ…")
                    } else {
                        format!("Downloading {tag}: {mb:.1} MB…")
                    };
                    ui.label(
                        egui::RichText::new(msg)
                            .font(sans(TYPE_BODY))
                            .color(pal.text_secondary),
                    );
                }
                UpdateState::Installing { tag } => {
                    let msg = if crate::i18n::current_lang() == Language::Ru {
                        format!("Установка {tag} и перезапуск…")
                    } else {
                        format!("Installing {tag} & restarting…")
                    };
                    ui.label(
                        egui::RichText::new(msg)
                            .font(sans(TYPE_BODY))
                            .color(pal.semantic_win),
                    );
                }
                UpdateState::Error(err) => {
                    ui.label(
                        egui::RichText::new(err)
                            .font(sans(TYPE_BODY))
                            .color(pal.semantic_loss),
                    );
                    if hairline_action(
                        ui,
                        t("Check for updates", "Проверить обновления"),
                        false,
                        true,
                    )
                    .clicked()
                    {
                        action.check_updates = true;
                    }
                    if hairline_action(ui, t("Releases", "Релизы"), false, true).clicked() {
                        action.open_releases = true;
                    }
                }
            },
        );
    }

    fn show_overlay_section(
        ui: &mut egui::Ui,
        config: &mut CinderConfig,
        pal: Palette,
        action: &mut SettingsAction,
    ) {
        section_header(ui, t("In-Game Overlay", "Внутриигровой оверлей"), pal);
        kv_row(
            ui,
            t("Overlay enabled", "Оверлей включён"),
            pal,
            |ui| {
                if square_checkbox(
                    ui,
                    &mut config.overlay_enabled,
                    t(
                        "Render combat odds and scouted board overlay",
                        "Показывать шансы боя и разведку столов в игре",
                    ),
                    None,
                ) {
                    action.config_changed = true;
                }
            },
        );
        kv_row(ui, t("Opacity", "Прозрачность"), pal, |ui| {
            if ui
                .add(
                    egui::Slider::new(&mut config.overlay_opacity_pct, 30..=100)
                        .suffix("%")
                        .clamping(egui::SliderClamping::Always),
                )
                .changed()
            {
                action.config_changed = true;
            }
        });
        kv_row(
            ui,
            t("Compact mode", "Компактный режим"),
            pal,
            |ui| {
                if square_checkbox(
                    ui,
                    &mut config.overlay_compact,
                    t("Compact HUD layout", "Компактная раскладка HUD"),
                    None,
                ) {
                    action.config_changed = true;
                }
            },
        );
        kv_row(
            ui,
            t("Pin overlay", "Закрепить оверлей"),
            pal,
            |ui| {
                hotkey_badge(ui, &config.hotkey_pin, pal);
            },
        );
        kv_row(
            ui,
            t("Lobby board grid", "Сетка столов лобби"),
            pal,
            |ui| {
                hotkey_badge(ui, &config.hotkey_lobby, pal);
            },
        );
        kv_row(
            ui,
            t("Toggle companion window", "Окно компаньона"),
            pal,
            |ui| {
                hotkey_badge(ui, &config.hotkey_companion, pal);
            },
        );
    }
}

fn theme_segment_button(
    ui: &mut egui::Ui,
    label: &str,
    active: bool,
    pal: Palette,
) -> egui::Response {
    egui::Frame::new()
        .fill(if active { pal.surface } else { pal.bg })
        .stroke(Stroke::new(
            1.0,
            if active {
                pal.accent_coral
            } else {
                pal.hairline
            },
        ))
        .corner_radius(CornerRadius::ZERO)
        .inner_margin(egui::Margin::symmetric(10, 3))
        .show(ui, |ui| {
            ui.add(
                egui::Label::new(egui::RichText::new(label).font(sans(TYPE_BODY)).color(
                    if active {
                        pal.text_primary
                    } else {
                        pal.text_secondary
                    },
                ))
                .selectable(false),
            )
        })
        .response
        .interact(egui::Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn section_header(ui: &mut egui::Ui, title: &str, pal: Palette) {
    ui.label(
        egui::RichText::new(title)
            .font(sans_bold(TYPE_SECTION))
            .color(pal.text_primary),
    );
    ui.add_space(12.0);
}

fn kv_row(ui: &mut egui::Ui, key: &str, pal: Palette, add_value: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        let key_w = 200.0_f32;
        ui.allocate_ui_with_layout(
            egui::vec2(key_w, 26.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.set_min_width(key_w);
                ui.label(
                    egui::RichText::new(key)
                        .font(sans(TYPE_CONTROL))
                        .color(pal.text_secondary),
                );
            },
        );
        let val_w = ui.available_width().max(120.0);
        ui.allocate_ui_with_layout(
            egui::vec2(val_w, 26.0),
            egui::Layout::left_to_right(egui::Align::Center).with_main_wrap(true),
            |ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                ui.spacing_mut().item_spacing.y = 6.0;
                add_value(ui);
            },
        );
    });
    ui.add_space(5.0);
}

fn hotkey_badge(ui: &mut egui::Ui, key: &str, pal: Palette) {
    egui::Frame::new()
        .fill(pal.surface)
        .stroke(Stroke::new(1.0, pal.hairline))
        .corner_radius(CornerRadius::ZERO)
        .inner_margin(egui::Margin::symmetric(8, 2))
        .show(ui, |ui| {
            ui.label(
                egui::RichText::new(key)
                    .font(mono(TYPE_BODY))
                    .color(pal.text_secondary),
            );
        });
}

#[cfg(test)]
mod tests {
    use super::super::theme::apply_theme;
    use super::*;

    fn collect_texts(shape: &egui::epaint::Shape, out: &mut Vec<(String, Rect)>) {
        match shape {
            egui::epaint::Shape::Text(t) => {
                out.push((t.galley.text().to_owned(), t.visual_bounding_rect()));
            }
            egui::epaint::Shape::Vec(v) => {
                for child in v {
                    collect_texts(child, out);
                }
            }
            _ => {}
        }
    }

    #[test]
    fn quit_cinder_stays_below_columns_without_overlapping_overlay_controls() {
        for &(w, h) in &[
            (1920.0_f32, 1080.0_f32),
            (1280.0_f32, 800.0_f32),
            (1200.0_f32, 800.0_f32),
        ] {
            let ctx = egui::Context::default();
            apply_theme(&ctx, ThemeMode::Dark);
            let mut settings = SettingsView::default();
            let mut cfg = CinderConfig::default();
            let raw_input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(w, h))),
                ..Default::default()
            };
            let output = ctx.run(raw_input, |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| {
                        settings.show(
                            ui,
                            &mut cfg,
                            LogStatus::WaitingForHs,
                            &UpdateState::Idle,
                            false,
                        );
                    });
            });

            let mut texts = Vec::new();
            for cs in &output.shapes {
                collect_texts(&cs.shape, &mut texts);
            }

            let quit_rect = texts
                .iter()
                .find(|(text, _)| text == "Quit cinder")
                .map(|(_, rect)| *rect)
                .unwrap_or_else(|| panic!("missing Quit cinder text at {w}x{h}"));
            let opacity_rect = texts
                .iter()
                .find(|(text, _)| text == "Opacity")
                .map(|(_, rect)| *rect)
                .unwrap_or_else(|| panic!("missing Opacity text at {w}x{h}"));

            assert!(
                !quit_rect.intersects(opacity_rect),
                "Quit cinder ({quit_rect:?}) must not overlap Opacity ({opacity_rect:?}) at {w}x{h}"
            );
            assert!(
                quit_rect.right() <= w - 24.0,
                "Quit cinder ({quit_rect:?}) clipped outside viewport at {w}x{h}"
            );
            assert!(
                quit_rect.top() > opacity_rect.bottom(),
                "Quit cinder ({quit_rect:?}) should sit below Opacity ({opacity_rect:?}) at {w}x{h}"
            );
        }
    }

    #[test]
    fn logs_dir_requires_explicit_apply_and_renders_apply_reset_when_edited() {
        let ctx = egui::Context::default();
        apply_theme(&ctx, ThemeMode::Dark);
        let mut settings = SettingsView::default();
        let mut cfg = CinderConfig::default();
        let raw_input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0))),
            ..Default::default()
        };

        // Simulating a draft edit without committing must not mutate `cfg.hs_logs_dir`.
        settings.logs_dir_draft = "C:/nonexistent/hs/logs".to_owned();
        settings.logs_dir_edited = true;
        settings.logs_dir_synced = true;

        let mut act = SettingsAction::default();
        let output = ctx.run(raw_input.clone(), |ctx| {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ctx, |ui| {
                    act = settings.show(ui, &mut cfg, LogStatus::NoDir, &UpdateState::Idle, false);
                });
        });
        assert!(!act.logs_dir_changed);
        assert!(cfg.hs_logs_dir.is_empty());

        let mut texts = Vec::new();
        for cs in &output.shapes {
            collect_texts(&cs.shape, &mut texts);
        }
        assert!(texts.iter().any(|(t, _)| t == "Apply"));
        assert!(texts.iter().any(|(t, _)| t == "Reset"));

        // Explicit commit with a valid directory applies and clears the dirty flag.
        let valid_dir = std::env::temp_dir();
        settings.logs_dir_draft = valid_dir.to_string_lossy().into_owned();
        let mut apply_act = SettingsAction::default();
        settings.commit_logs_dir(&mut cfg, &mut apply_act);
        assert!(apply_act.logs_dir_changed);
        assert_eq!(cfg.hs_logs_dir, valid_dir.to_string_lossy());
        assert!(!settings.logs_dir_edited);
    }

    #[test]
    fn language_selector_renders_english_and_russian_without_overlap() {
        let ctx = egui::Context::default();
        apply_theme(&ctx, ThemeMode::Dark);
        let mut settings = SettingsView::default();
        let mut cfg = CinderConfig::default();
        let raw_input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0))),
            ..Default::default()
        };

        let output = ctx.run(raw_input, |ctx| {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ctx, |ui| {
                    settings.show(
                        ui,
                        &mut cfg,
                        LogStatus::WaitingForHs,
                        &UpdateState::Idle,
                        false,
                    );
                });
        });

        let mut texts = Vec::new();
        for cs in &output.shapes {
            collect_texts(&cs.shape, &mut texts);
        }

        let lang_lbl = texts
            .iter()
            .find(|(t, _)| t == "Language")
            .map(|(_, r)| *r)
            .expect("missing Language setting label");
        let en_btn = texts
            .iter()
            .find(|(t, _)| t == "English")
            .map(|(_, r)| *r)
            .expect("missing English toggle button");
        let ru_btn = texts
            .iter()
            .find(|(t, _)| t == "Русский")
            .map(|(_, r)| *r)
            .expect("missing Русский toggle button");
        let theme_lbl = texts
            .iter()
            .find(|(t, _)| t == "Theme")
            .map(|(_, r)| *r)
            .expect("missing Theme setting label");

        assert!(!lang_lbl.intersects(en_btn));
        assert!(!en_btn.intersects(ru_btn));
        assert!(!lang_lbl.intersects(theme_lbl));
        assert!(lang_lbl.top() > theme_lbl.bottom());
    }
}
