use super::config::{CinderConfig, OddsDisplayMode, ThemeMode, WINDOW_SIZE_PRESETS};
use super::models::LogStatus;
use super::theme::{
    PAGE_PAD_X, Palette, TYPE_BODY, TYPE_CONTROL, TYPE_EYEBROW, TYPE_SECTION, h_hairline,
    hairline_action, mono, sans, sans_bold, square_checkbox,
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
    pub window_size_preset: Option<(u16, u16)>,
    pub launch_with_windows_toggled: Option<bool>,
    pub enable_logging: bool,
    pub open_data_dir: bool,
    pub quit_now: bool,
    pub check_updates: bool,
    pub install_update: bool,
    pub open_releases: bool,
    pub open_feedback: bool,
    pub copy_diagnostics: bool,
}

#[derive(Default)]
pub struct SettingsView {
    pub logs_dir_draft: String,
    logs_dir_synced: bool,
    pub logs_dir_edited: bool,
    pub logs_dir_error: Option<String>,
    pub logging_notice: Option<(String, bool)>,
    pub diagnostics_copied: bool,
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

        egui::TopBottomPanel::bottom("cinder_settings_footer")
            .exact_height(48.0)
            .show_separator_line(false)
            .frame(
                egui::Frame::new()
                    .fill(pal.bg)
                    .inner_margin(egui::Margin::symmetric(PAGE_PAD_X, 0)),
            )
            .show_inside(ui, |ui| {
                h_hairline(ui, pal.hairline);
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if hairline_action(ui, t("Quit cinder", "Выйти из cinder"), false, true)
                        .on_hover_text(t(
                            "Exits companion window and tray service",
                            "Закрывает окно компаньона и значок в трее",
                        ))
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
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            egui::RichText::new(format!(
                                "cinder v{} ({})",
                                crate::APP_VERSION,
                                crate::APP_GIT_SHA
                            ))
                            .font(mono(TYPE_BODY))
                            .color(pal.text_muted),
                        );
                    });
                });
                ui.add_space(12.0);
            });

        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(pal.bg)
                    .inner_margin(egui::Margin::symmetric(PAGE_PAD_X, 16)),
            )
            .show_inside(ui, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let avail_w = ui.available_width();
                        if avail_w >= 1080.0 {
                            let col_gap = 28.0_f32;
                            let col_w = ((avail_w - col_gap * 2.0 - 1.0) * 0.5).max(320.0);
                            let top_y = ui.cursor().top();
                            let left_x = ui.cursor().left();
                            let div_x = (left_x + col_w + col_gap).floor() + 0.5;
                            let col_h = ui.available_height().max(640.0);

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
                                Vec2::new(avail_w, (bottom_y - ui.cursor().top() + 8.0).max(1.0)),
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
        sub_header(ui, t("LOGS", "ЛОГИ"), false, pal);
        kv_row(ui, t("Logs directory", "Папка логов"), pal, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let input_w = (ui.available_width() - 134.0).clamp(120.0, 420.0);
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
                        ui.set_max_width(input_w);
                        let resp = ui.add(
                            egui::TextEdit::singleline(&mut self.logs_dir_draft)
                                .desired_width(input_w)
                                .clip_text(true)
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
            });
        });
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
        sub_header(
            ui,
            t("APPEARANCE & SYSTEM", "ОФОРМЛЕНИЕ И СИСТЕМА"),
            true,
            pal,
        );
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
        kv_row(ui, t("Window size", "Размер окна"), pal, |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let mut matched_preset = false;
            for &(name_en, name_ru, w, h) in &WINDOW_SIZE_PRESETS {
                let active = config.window_width == w && config.window_height == h;
                matched_preset |= active;
                let tip = format!("{} ({w}×{h})", t(name_en, name_ru));
                if theme_segment_button(ui, &format!("{w}×{h}"), active, pal)
                    .on_hover_text(tip)
                    .clicked()
                {
                    config.window_width = w;
                    config.window_height = h;
                    action.window_size_preset = Some((w, h));
                    action.config_changed = true;
                }
            }
            if !matched_preset {
                ui.label(
                    egui::RichText::new(format!(
                        "{}×{}",
                        config.window_width, config.window_height
                    ))
                    .font(mono(TYPE_BODY))
                    .color(pal.text_muted),
                );
            }
        });
        kv_row(
            ui,
            t("System tray", "Системный трей"),
            pal,
            |ui| {
                if square_checkbox(
                    ui,
                    &mut config.minimize_to_tray,
                    t(
                        "Minimize to tray on close",
                        "Сворачивать в трей при закрытии",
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
        sub_header(
            ui,
            t("UPDATES & DIAGNOSTICS", "ОБНОВЛЕНИЯ И ДИАГНОСТИКА"),
            true,
            pal,
        );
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
        kv_row(ui, t("Feedback", "Обратная связь"), pal, |ui| {
            if hairline_action(ui, t("Report issue", "Сообщить о проблеме"), false, true).clicked()
            {
                action.open_feedback = true;
            }
            if hairline_action(
                ui,
                t("Copy diagnostics", "Копировать диагностику"),
                false,
                true,
            )
            .clicked()
            {
                action.copy_diagnostics = true;
            }
            if self.diagnostics_copied {
                ui.label(
                    egui::RichText::new(t("Copied to clipboard", "Скопировано"))
                        .font(sans(TYPE_BODY))
                        .color(pal.semantic_win),
                );
            }
        });
        kv_row(
            ui,
            t("Unexpected outcomes", "Неожиданные исходы"),
            pal,
            |ui| {
                let resp = ui
                    .horizontal(|ui| {
                        let cb = square_checkbox(
                            ui,
                            &mut config.auto_report_unexpected_outcomes,
                            t("Auto-report 0% mismatches", "Авто-отправка 0% несовпадений"),
                            None,
                        );
                        if cb {
                            action.config_changed = true;
                        }
                    })
                    .response;
                resp.on_hover_text(t(
                    "Confirms 0% mismatches on 10k trials and sends an anonymized board snapshot (no BattleTag) to help fix simulator bugs",
                    "Перепроверяет 0% несовпадения на 10k боёв и отправляет обезличенный снимок стола (без BattleTag) для исправления ошибок симулятора",
                ));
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
        sub_header(ui, t("DISPLAY", "ОТОБРАЖЕНИЕ"), false, pal);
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
            if opacity_slider(ui, &mut config.overlay_opacity_pct, pal) {
                action.config_changed = true;
            }
        });
        kv_row(ui, t("Combat odds", "Шансы боя"), pal, |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for (mode, label) in [
                (OddsDisplayMode::Always, t("Always", "Всегда")),
                (OddsDisplayMode::ShopOnly, t("Shop only", "В таверне")),
                (OddsDisplayMode::HoverOnly, t("On hover", "По наведению")),
                (OddsDisplayMode::Off, t("Off", "Выкл.")),
            ] {
                if theme_segment_button(ui, label, config.overlay_odds_mode == mode, pal).clicked()
                    && config.overlay_odds_mode != mode
                {
                    config.overlay_odds_mode = mode;
                    action.config_changed = true;
                }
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
            t("Turn counter", "Счётчик ходов"),
            pal,
            |ui| {
                if square_checkbox(
                    ui,
                    &mut config.overlay_show_turn_counter,
                    t("Show turn number in HUD", "Показывать номер хода в HUD"),
                    None,
                ) {
                    action.config_changed = true;
                }
            },
        );
        kv_row(ui, t("Combat timer", "Таймер боя"), pal, |ui| {
            if square_checkbox(
                ui,
                &mut config.overlay_show_combat_timer,
                t(
                    "Show estimated combat length in HUD",
                    "Показывать оценку длительности боя в HUD",
                ),
                None,
            ) {
                action.config_changed = true;
            }
        });
        sub_header(ui, t("HOTKEYS", "ГОРЯЧИЕ КЛАВИШИ"), true, pal);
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
    ui.add_space(8.0);
}

fn sub_header(ui: &mut egui::Ui, title: &str, top_gap: bool, pal: Palette) {
    if top_gap {
        ui.add_space(7.0);
    }
    ui.label(
        egui::RichText::new(title)
            .font(sans_bold(TYPE_EYEBROW))
            .color(pal.text_muted),
    );
    ui.add_space(2.0);
}

fn opacity_slider(ui: &mut egui::Ui, val: &mut u8, pal: Palette) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        let track_w = 160.0_f32;
        let hit_h = 20.0_f32;
        let (rect, response) =
            ui.allocate_exact_size(Vec2::new(track_w, hit_h), egui::Sense::click_and_drag());
        let min_v = 30.0_f32;
        let max_v = 100.0_f32;
        if (response.clicked() || response.dragged())
            && let Some(pos) = response.interact_pointer_pos()
        {
            let t = ((pos.x - rect.left()) / track_w).clamp(0.0, 1.0);
            let next = (min_v + t * (max_v - min_v)).round().clamp(min_v, max_v) as u8;
            if next != *val {
                *val = next;
                changed = true;
            }
        }
        if ui.is_rect_visible(rect) {
            let p = ui.painter();
            let norm = ((*val as f32 - min_v) / (max_v - min_v)).clamp(0.0, 1.0);
            let cy = rect.center().y;
            let track_rect = Rect::from_min_max(
                Pos2::new(rect.left(), cy - 1.0),
                Pos2::new(rect.right(), cy + 1.0),
            );
            p.rect_filled(track_rect, CornerRadius::ZERO, pal.hairline);
            let thumb_x = rect.left() + norm * track_w;
            let active_rect = Rect::from_min_max(
                Pos2::new(rect.left(), cy - 1.0),
                Pos2::new(thumb_x.max(rect.left() + 1.0), cy + 1.0),
            );
            p.rect_filled(active_rect, CornerRadius::ZERO, pal.accent_coral);
            let thumb_rect = Rect::from_center_size(Pos2::new(thumb_x, cy), Vec2::new(10.0, 14.0));
            p.rect(
                thumb_rect,
                CornerRadius::ZERO,
                pal.surface,
                Stroke::new(
                    1.0,
                    if response.hovered() || response.dragged() {
                        pal.accent_coral
                    } else {
                        pal.text_primary
                    },
                ),
                egui::StrokeKind::Inside,
            );
        }
        ui.label(
            egui::RichText::new(format!("{val}%"))
                .font(mono(TYPE_BODY))
                .color(pal.text_primary),
        );
    });
    changed
}

fn kv_row(ui: &mut egui::Ui, key: &str, pal: Palette, add_value: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        let key_w = 172.0_f32;
        ui.allocate_ui_with_layout(
            egui::vec2(key_w, 24.0),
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
            egui::vec2(val_w, 24.0),
            egui::Layout::left_to_right(egui::Align::Center).with_main_wrap(true),
            |ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                ui.spacing_mut().item_spacing.y = 4.0;
                add_value(ui);
            },
        );
    });
    ui.add_space(2.0);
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

    #[test]
    fn feedback_and_turn_counter_controls_render_cleanly_without_overlap() {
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
        let report_btn = texts
            .iter()
            .find(|(text, _)| text == "Report issue")
            .map(|(_, r)| *r)
            .expect("missing Report issue button");
        let diag_btn = texts
            .iter()
            .find(|(text, _)| text == "Copy diagnostics")
            .map(|(_, r)| *r)
            .expect("missing Copy diagnostics button");
        assert!(!report_btn.intersects(diag_btn));
        assert!(
            texts.iter().any(|(text, _)| text == "Turn counter"),
            "missing Turn counter label in {texts:?}"
        );
        for expected in ["Combat odds", "Always", "Shop only", "On hover", "Off"] {
            assert!(
                texts.iter().any(|(text, _)| text == expected),
                "missing {expected} in {texts:?}"
            );
        }
    }

    #[test]
    fn combat_odds_mode_click_updates_config_and_marks_changed() {
        let ctx = egui::Context::default();
        apply_theme(&ctx, ThemeMode::Dark);
        let mut settings = SettingsView::default();
        let mut cfg = CinderConfig::default();
        let mut action = SettingsAction::default();
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0));

        // First frame to find button position
        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| {
                        action = settings.show(
                            ui,
                            &mut cfg,
                            LogStatus::WaitingForHs,
                            &UpdateState::Idle,
                            false,
                        );
                    });
            },
        );
        let mut texts = Vec::new();
        for cs in &out.shapes {
            collect_texts(&cs.shape, &mut texts);
        }
        let target_pos = texts
            .iter()
            .find(|(text, _)| text == "On hover")
            .map(|(_, rect)| rect.center())
            .expect("missing On hover button");

        for pressed in [true, false] {
            let mut input = egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            input.events.push(egui::Event::PointerMoved(target_pos));
            input.events.push(egui::Event::PointerButton {
                pos: target_pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| {
                        action = settings.show(
                            ui,
                            &mut cfg,
                            LogStatus::WaitingForHs,
                            &UpdateState::Idle,
                            false,
                        );
                    });
            });
        }

        assert_eq!(cfg.overlay_odds_mode, OddsDisplayMode::HoverOnly);
        assert!(action.config_changed);
    }

    #[test]
    fn window_size_preset_click_updates_config_and_emits_resize_action() {
        let ctx = egui::Context::default();
        apply_theme(&ctx, ThemeMode::Dark);
        let mut settings = SettingsView::default();
        let mut cfg = CinderConfig::default();
        let mut action = SettingsAction::default();
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 800.0));

        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| {
                        action = settings.show(
                            ui,
                            &mut cfg,
                            LogStatus::WaitingForHs,
                            &UpdateState::Idle,
                            false,
                        );
                    });
            },
        );
        let mut texts = Vec::new();
        for cs in &out.shapes {
            collect_texts(&cs.shape, &mut texts);
        }
        assert!(texts.iter().any(|(t, _)| t == "Window size"));
        let target_pos = texts
            .iter()
            .find(|(t, _)| t == "1440×860")
            .map(|(_, r)| r.center())
            .expect("missing 1440x860 preset button");

        for pressed in [true, false] {
            let mut input = egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            input.events.push(egui::Event::PointerMoved(target_pos));
            input.events.push(egui::Event::PointerButton {
                pos: target_pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| {
                        action = settings.show(
                            ui,
                            &mut cfg,
                            LogStatus::WaitingForHs,
                            &UpdateState::Idle,
                            false,
                        );
                    });
            });
        }

        assert_eq!(cfg.window_width, 1440);
        assert_eq!(cfg.window_height, 860);
        assert_eq!(action.window_size_preset, Some((1440, 860)));
        assert!(action.config_changed);
    }

    fn collect_clipped_texts(
        shape: &egui::epaint::Shape,
        clip: Rect,
        out: &mut Vec<(String, Rect)>,
    ) {
        match shape {
            egui::epaint::Shape::Text(t) => {
                let clipped = t.visual_bounding_rect().intersect(clip);
                if clipped.is_positive() {
                    out.push((t.galley.text().to_owned(), clipped));
                }
            }
            egui::epaint::Shape::Vec(v) => {
                for child in v {
                    collect_clipped_texts(child, clip, out);
                }
            }
            _ => {}
        }
    }

    #[test]
    fn settings_has_no_overlapping_text_and_keeps_inputs_single_line() {
        for &(w, h) in &[
            (1280.0_f32, 800.0_f32),
            (1345.0_f32, 970.0_f32),
            (1364.0_f32, 560.0_f32),
            (1440.0_f32, 860.0_f32),
            (1920.0_f32, 1080.0_f32),
        ] {
            for auto_report in [false, true] {
                let ctx = egui::Context::default();
                apply_theme(&ctx, ThemeMode::Dark);
                let mut settings = SettingsView::default();
                let mut cfg = CinderConfig {
                    hs_logs_dir: r"C:\Program Files (x86)\Hearthstone\Logs".to_owned(),
                    auto_report_unexpected_outcomes: auto_report,
                    ..Default::default()
                };

                let out = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(w, h))),
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default()
                            .frame(egui::Frame::NONE)
                            .show(ctx, |ui| {
                                settings.show(
                                    ui,
                                    &mut cfg,
                                    LogStatus::Tailing,
                                    &UpdateState::UpToDate,
                                    false,
                                );
                            });
                    },
                );

                let mut texts = Vec::new();
                for cs in &out.shapes {
                    collect_clipped_texts(&cs.shape, cs.clip_rect, &mut texts);
                }

                for i in 0..texts.len() {
                    let (ref ti, ri) = texts[i];
                    if ti.trim().is_empty() {
                        continue;
                    }
                    let si = ri.shrink(0.5);
                    if si.width() <= 0.0 || si.height() <= 0.0 {
                        continue;
                    }
                    for (tj, rj) in texts.iter().skip(i + 1) {
                        if tj.trim().is_empty() {
                            continue;
                        }
                        let sj = rj.shrink(0.5);
                        if sj.width() <= 0.0 || sj.height() <= 0.0 {
                            continue;
                        }
                        assert!(
                            !si.intersects(sj),
                            "overlapping text at {w}x{h} (auto_report={auto_report}): {ti:?} ({ri:?}) vs {tj:?} ({rj:?})"
                        );
                    }
                }

                let logs_lbl = texts
                    .iter()
                    .find(|(t, _)| t == "Logs directory")
                    .map(|(_, r)| *r)
                    .expect("missing Logs directory label");
                let auto_btn = texts
                    .iter()
                    .find(|(t, _)| t == "Auto-Detect")
                    .map(|(_, r)| *r)
                    .expect("missing Auto-Detect button");
                assert!(
                    (auto_btn.center().y - logs_lbl.center().y).abs() < 6.0,
                    "Auto-Detect ({auto_btn:?}) must stay on same row as Logs directory ({logs_lbl:?}) at {w}x{h}"
                );

                let quit_rect = texts
                    .iter()
                    .find(|(t, _)| t == "Quit cinder")
                    .map(|(_, r)| *r)
                    .expect("missing Quit cinder button");
                assert!(
                    (h - quit_rect.bottom()) < 32.0 && quit_rect.bottom() <= h,
                    "Quit cinder ({quit_rect:?}) must stay pinned to bottom edge of {w}x{h}"
                );
            }
        }
    }
}
