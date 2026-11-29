use super::assets::SharedAssets;
use super::matches::truncate_with_ellipsis;
use super::models::{GameMode, LogStatus, MatchSummaryEntry};
use super::patch_notes::patch_label_for_build;
use super::theme::{
    PAGE_PAD_X, PAGE_PAD_Y, Palette, TYPE_BODY, TYPE_CARD, TYPE_EYEBROW, TYPE_KPI, dashed_line,
    h_hairline, hairline_action, mono, nav_link, sans,
};
use crate::i18n::{Language, current_lang, ru_plural, t, tr};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, CursorIcon, Mesh, Pos2, Rect, Sense, Shape, Stroke,
    StrokeKind, Vec2,
};
use std::{
    collections::HashMap,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

const SOLO_PLACEMENT_TICKS: [u8; 5] = [1, 2, 4, 6, 8];
const DUOS_PLACEMENT_TICKS: [u8; 4] = [1, 2, 3, 4];
const INSIGHTS_H: f32 = 176.0;

pub fn placement_y_ticks(mode: GameMode) -> &'static [u8] {
    match mode {
        GameMode::Solo => &SOLO_PLACEMENT_TICKS,
        GameMode::Duos => &DUOS_PLACEMENT_TICKS,
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Metric {
    Mmr,
    Placement,
}

impl Metric {
    fn label(self) -> &'static str {
        match self {
            Self::Mmr => "MMR",
            Self::Placement => t("Placement", "Места"),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum BreakdownTab {
    Tribes,
    Heroes,
    Combat,
}

impl BreakdownTab {
    fn label(self) -> &'static str {
        match self {
            Self::Tribes => t("Tribes", "Расы"),
            Self::Heroes => t("Heroes", "Герои"),
            Self::Combat => t("Combat", "Бои"),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TimeRange {
    Patch,
    Season,
    D30,
    All,
}

impl TimeRange {
    fn label(self) -> &'static str {
        match self {
            Self::Patch => t("Patch", "Патч"),
            Self::Season => t("Season", "Сезон"),
            Self::D30 => t("30d", "30 дн."),
            Self::All => t("All", "Всё"),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct DownsampledPoint {
    pub value: f32,
    pub start_idx: usize,
    pub end_idx: usize,
}

/// Downsamples `values` into at most `max_points` bucketed means, keeping `[0..values.len())` coverage.
pub fn downsample_series(values: &[f32], max_points: usize) -> Vec<DownsampledPoint> {
    let n = values.len();
    if n == 0 {
        return Vec::new();
    }
    let cap = max_points.max(2);
    if n <= cap {
        return values
            .iter()
            .enumerate()
            .map(|(i, &value)| DownsampledPoint {
                value,
                start_idx: i,
                end_idx: i,
            })
            .collect();
    }
    let mut out = Vec::with_capacity(cap);
    for b in 0..cap {
        let start = (b * n) / cap;
        let end = (((b + 1) * n) / cap).min(n).max(start + 1);
        let slice = &values[start..end];
        let mean = slice.iter().sum::<f32>() / slice.len() as f32;
        out.push(DownsampledPoint {
            value: mean,
            start_idx: start,
            end_idx: end - 1,
        });
    }
    out
}

#[derive(Clone, PartialEq, Eq)]
struct AnalyticsCacheKey {
    history_rev: u64,
    mode: GameMode,
    range: TimeRange,
    leaderboard_mmr: Option<u32>,
}

struct AnalyticsCache {
    key: AnalyticsCacheKey,
    solo_count: usize,
    duos_count: usize,
    filtered_indices: Vec<usize>,
    kpis: Kpis,
    combat: CombatStats,
    distribution: Vec<PlacementBucket>,
    tribes: Vec<GroupPerf>,
    heroes: Vec<GroupPerf>,
}

pub struct AnalyticsView {
    pub mode: GameMode,
    pub metric: Metric,
    pub range: TimeRange,
    breakdown: BreakdownTab,
    cache: Option<AnalyticsCache>,
}

impl Default for AnalyticsView {
    fn default() -> Self {
        Self {
            mode: GameMode::Solo,
            metric: Metric::Placement,
            range: TimeRange::Season,
            breakdown: BreakdownTab::Tribes,
            cache: None,
        }
    }
}

#[derive(Default)]
pub struct AnalyticsOutput {
    pub open_settings: bool,
}

impl AnalyticsView {
    pub fn effective_metric(&self, matches: &[&MatchSummaryEntry]) -> Metric {
        let mmr_points = matches.iter().filter(|m| m.mmr_after.is_some()).count();
        if self.metric == Metric::Mmr && mmr_points < 2 {
            Metric::Placement
        } else {
            self.metric
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        matches: &[Arc<MatchSummaryEntry>],
        history_rev: u64,
        leaderboard_mmr: Option<u32>,
        is_demo: bool,
        history_loading: bool,
        log_status: LogStatus,
        assets: Option<&mut SharedAssets>,
    ) -> AnalyticsOutput {
        let pal = Palette::of(ui.ctx());
        let mut output = AnalyticsOutput::default();
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(pal.bg)
                    .inner_margin(egui::Margin::symmetric(PAGE_PAD_X, PAGE_PAD_Y)),
            )
            .show_inside(ui, |ui| {
                let want_key = AnalyticsCacheKey {
                    history_rev,
                    mode: self.mode,
                    range: self.range,
                    leaderboard_mmr,
                };
                let mut cache = self
                    .cache
                    .take()
                    .filter(|c| c.key == want_key)
                    .unwrap_or_else(|| {
                        build_cache(matches, self.mode, self.range, leaderboard_mmr, history_rev)
                    });
                output.open_settings = self.show_main_canvas(
                    ui,
                    matches,
                    &mut cache,
                    leaderboard_mmr,
                    is_demo,
                    history_loading,
                    log_status,
                    assets,
                    pal,
                );
                self.cache = Some(cache);
            });
        output
    }

    #[cfg(test)]
    pub fn filtered_matches<'a>(
        &self,
        all: &'a [Arc<MatchSummaryEntry>],
    ) -> Vec<&'a MatchSummaryEntry> {
        filtered_indices_for(all, self.mode, self.range)
            .into_iter()
            .map(|i| all[i].as_ref())
            .collect()
    }

    #[allow(clippy::too_many_arguments)]
    fn show_main_canvas(
        &mut self,
        ui: &mut egui::Ui,
        all_matches: &[Arc<MatchSummaryEntry>],
        cache: &mut AnalyticsCache,
        leaderboard_mmr: Option<u32>,
        is_demo: bool,
        history_loading: bool,
        log_status: LogStatus,
        assets: Option<&mut SharedAssets>,
        pal: Palette,
    ) -> bool {
        let filtered_init: Vec<&MatchSummaryEntry> = cache
            .filtered_indices
            .iter()
            .filter_map(|&i| all_matches.get(i).map(Arc::as_ref))
            .collect();
        let mmr_points = filtered_init
            .iter()
            .filter(|m| m.mmr_after.is_some())
            .count();
        let mmr_available = mmr_points >= 2;
        let mut active_metric = self.effective_metric(&filtered_init);

        let mut filter_changed = false;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 16.0;
            for mode in [GameMode::Solo, GameMode::Duos] {
                let mode_count = match mode {
                    GameMode::Solo => cache.solo_count,
                    GameMode::Duos => cache.duos_count,
                };
                if mode_count == 0 && self.mode != mode {
                    let muted = Color32::from_rgba_unmultiplied(
                        pal.text_muted.r(),
                        pal.text_muted.g(),
                        pal.text_muted.b(),
                        128,
                    );
                    let font = sans(TYPE_BODY);
                    let galley = ui
                        .painter()
                        .layout_no_wrap(mode.label().to_owned(), font, muted);
                    let desired = Vec2::new(galley.size().x, galley.size().y + 5.0);
                    let (rect, resp) = ui.allocate_exact_size(desired, Sense::hover());
                    if ui.is_rect_visible(rect) {
                        ui.painter().galley(
                            Pos2::new(rect.left(), rect.top() + 1.0),
                            galley,
                            muted,
                        );
                    }
                    resp.on_hover_text(format!(
                        "{} {}",
                        t("No matches recorded for", "Нет матчей для режима:"),
                        mode.label()
                    ));
                } else if nav_link(ui, mode.label(), self.mode == mode, sans(TYPE_BODY)).clicked()
                    && self.mode != mode
                {
                    self.mode = mode;
                    filter_changed = true;
                }
            }
            if mmr_available {
                ui.add_space(18.0);
                for metric in [Metric::Mmr, Metric::Placement] {
                    if nav_link(ui, metric.label(), active_metric == metric, sans(TYPE_BODY))
                        .clicked()
                    {
                        self.metric = metric;
                        active_metric = metric;
                    }
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 16.0;
                if is_demo {
                    ui.label(
                        egui::RichText::new(t("DEMO", "ДЕМО"))
                            .font(mono(TYPE_EYEBROW))
                            .color(pal.text_muted),
                    );
                }
                for range in [
                    TimeRange::All,
                    TimeRange::D30,
                    TimeRange::Season,
                    TimeRange::Patch,
                ] {
                    if nav_link(ui, range.label(), self.range == range, sans(TYPE_BODY)).clicked()
                        && self.range != range
                    {
                        self.range = range;
                        filter_changed = true;
                    }
                }
            });
        });
        ui.add_space(6.0);
        h_hairline(ui, pal.row_hairline);

        let rebuilt_storage;
        let active_matches: &[&MatchSummaryEntry] = if filter_changed {
            *cache = build_cache(
                all_matches,
                self.mode,
                self.range,
                leaderboard_mmr,
                cache.key.history_rev,
            );
            rebuilt_storage = cache
                .filtered_indices
                .iter()
                .filter_map(|&i| all_matches.get(i).map(Arc::as_ref))
                .collect::<Vec<_>>();
            active_metric = self.effective_metric(&rebuilt_storage);
            &rebuilt_storage
        } else {
            &filtered_init
        };

        let kpis = &cache.kpis;
        ui.add_space(14.0);

        let n = active_matches.len();
        let avg_color = if n == 0 {
            pal.text_muted
        } else {
            pal.text_primary
        };
        let center_color = if n == 0 && kpis.display_mmr.is_none() {
            pal.text_muted
        } else if kpis.display_mmr.is_none() && n >= 5 && kpis.top4_rate >= 50.0 {
            pal.semantic_win
        } else {
            pal.text_primary
        };
        let right_color = if kpis.right_tone == 1 {
            pal.semantic_win
        } else if kpis.right_tone == -1 {
            pal.semantic_loss
        } else if kpis.right_tone == 2 {
            pal.semantic_warn
        } else if n == 0 {
            pal.text_muted
        } else {
            pal.text_primary
        };

        let kpi_width = ui.available_width();
        let (kpi_rect, _) = ui.allocate_exact_size(Vec2::new(kpi_width, 60.0), Sense::hover());
        if ui.is_rect_visible(kpi_rect) {
            let p = ui.painter();
            let col_w = kpi_width / 3.0;
            for div in [1.0_f32, 2.0_f32] {
                let x = (kpi_rect.left() + col_w * div).floor() + 0.5;
                p.line_segment(
                    [
                        Pos2::new(x, kpi_rect.top() + 4.0),
                        Pos2::new(x, kpi_rect.bottom() - 4.0),
                    ],
                    Stroke::new(1.0, pal.row_hairline),
                );
            }

            let columns = [
                (&kpis.avg_text, &kpis.avg_caption, avg_color, 0.0_f32),
                (
                    &kpis.center_text,
                    &kpis.center_caption,
                    center_color,
                    20.0_f32,
                ),
                (&kpis.right_text, &kpis.right_caption, right_color, 20.0_f32),
            ];
            for (idx, (val, cap, col, inset)) in columns.into_iter().enumerate() {
                let x = kpi_rect.left() + idx as f32 * col_w + inset;
                p.text(
                    Pos2::new(x, kpi_rect.top()),
                    Align2::LEFT_TOP,
                    val,
                    mono(TYPE_KPI),
                    col,
                );
                p.text(
                    Pos2::new(x, kpi_rect.top() + 38.0),
                    Align2::LEFT_TOP,
                    cap,
                    sans(TYPE_BODY),
                    pal.text_secondary,
                );
            }
            if let Some(tip) = &kpis.right_tooltip {
                let col3_rect = Rect::from_min_max(
                    Pos2::new(kpi_rect.left() + col_w * 2.0, kpi_rect.top()),
                    kpi_rect.max,
                );
                let resp = ui.interact(
                    col3_rect,
                    ui.make_persistent_id("analytics_right_kpi"),
                    Sense::hover(),
                );
                resp.on_hover_text(tip);
            }
        }

        ui.add_space(14.0);

        if active_matches.is_empty() {
            return self.show_empty_chart_state(ui, all_matches, history_loading, log_status, pal);
        }

        let avail_h = ui.available_height();
        let show_insights = avail_h >= 380.0;
        let chart_h = if show_insights {
            (avail_h - INSIGHTS_H - 16.0).max(200.0)
        } else {
            avail_h.max(220.0)
        };
        let chart_w = ui.available_width().max(240.0);
        let (chart_rect, response) =
            ui.allocate_exact_size(Vec2::new(chart_w, chart_h), Sense::hover());

        self.paint_threshold_chart(
            ui,
            chart_rect,
            response.hover_pos(),
            active_matches,
            active_metric,
            kpis.avg_place,
            kpis.baseline_mmr,
            assets,
            pal,
        );

        if show_insights {
            ui.add_space(12.0);
            let insights_w = ui.available_width().max(240.0);
            let (insights_rect, _) =
                ui.allocate_exact_size(Vec2::new(insights_w, INSIGHTS_H), Sense::hover());
            self.paint_insights_strip(ui, insights_rect, cache, n, pal);
        }
        false
    }

    fn show_empty_chart_state(
        &mut self,
        ui: &mut egui::Ui,
        all_matches: &[Arc<MatchSummaryEntry>],
        history_loading: bool,
        log_status: LogStatus,
        pal: Palette,
    ) -> bool {
        let total_completed = all_matches.iter().filter(|m| is_completed(m)).count();
        let all_in_mode = filtered_indices_for(all_matches, self.mode, TimeRange::All).len();
        let other_mode = match self.mode {
            GameMode::Solo => GameMode::Duos,
            GameMode::Duos => GameMode::Solo,
        };
        let in_other_mode = filtered_indices_for(all_matches, other_mode, TimeRange::All).len();

        #[derive(Clone, Copy)]
        enum EmptyAction {
            SwitchAll,
            SwitchMode,
            OpenSettings,
        }

        let (msg, action): (String, Option<(&str, EmptyAction)>) = if total_completed == 0
            && history_loading
        {
            (
                t("Loading match history…", "Загрузка истории матчей…").to_owned(),
                None,
            )
        } else if total_completed == 0 && log_status == LogStatus::PowerLogDisabled {
            (
                    t(
                        "Hearthstone logging is disabled — enable Power.log in Settings to record matches",
                        "Логирование Hearthstone отключено — включите Power.log в Настройках для записи матчей",
                    )
                    .to_owned(),
                    Some((
                        t("Open Settings", "Открыть настройки"),
                        EmptyAction::OpenSettings,
                    )),
                )
        } else if total_completed == 0
            && matches!(log_status, LogStatus::NoDir | LogStatus::InvalidDir)
        {
            (
                    t(
                        "Hearthstone Logs folder not found — configure it in Settings to record matches",
                        "Папка Logs Hearthstone не найдена — укажите её в Настройках для записи матчей",
                    )
                    .to_owned(),
                    Some((
                        t("Open Settings", "Открыть настройки"),
                        EmptyAction::OpenSettings,
                    )),
                )
        } else if total_completed == 0 {
            (
                t(
                    "No matches recorded yet — play a game with Hearthstone open",
                    "Матчей пока нет — сыграйте партию с открытым Hearthstone",
                )
                .to_owned(),
                None,
            )
        } else if self.range != TimeRange::All && all_in_mode > 0 {
            (
                if current_lang() == Language::Ru {
                    format!(
                        "Нет матчей в режиме «{}» за период «{}»",
                        self.mode.label(),
                        self.range.label()
                    )
                } else {
                    format!("No {} matches in {}", self.mode.label(), self.range.label())
                },
                Some((t("Switch to All", "Показать всё"), EmptyAction::SwitchAll)),
            )
        } else if in_other_mode > 0 {
            (
                if current_lang() == Language::Ru {
                    format!("Нет записанных матчей ({})", self.mode.label())
                } else {
                    format!("No {} matches recorded", self.mode.label())
                },
                Some((
                    match other_mode {
                        GameMode::Solo => t("Switch to Solo", "Переключить на Соло"),
                        GameMode::Duos => t("Switch to Duos", "Переключить на Дуэты"),
                    },
                    EmptyAction::SwitchMode,
                )),
            )
        } else {
            (
                t(
                    "No matches recorded yet — play a game with Hearthstone open",
                    "Матчей пока нет — сыграйте партию с открытым Hearthstone",
                )
                .to_owned(),
                None,
            )
        };

        let mut open_settings = false;
        ui.centered_and_justified(|ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(60.0);
                ui.label(
                    egui::RichText::new(msg)
                        .font(sans(13.0))
                        .color(pal.text_muted),
                );
                if let Some((btn_label, kind)) = action {
                    ui.add_space(10.0);
                    let accent = matches!(kind, EmptyAction::OpenSettings);
                    if hairline_action(ui, btn_label, accent, true).clicked() {
                        match kind {
                            EmptyAction::SwitchAll => self.range = TimeRange::All,
                            EmptyAction::SwitchMode => {
                                self.mode = other_mode;
                                self.range = TimeRange::All;
                            }
                            EmptyAction::OpenSettings => open_settings = true,
                        }
                    }
                }
            });
        });
        open_settings
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_threshold_chart(
        &self,
        ui: &mut egui::Ui,
        rect: Rect,
        hover_pos: Option<Pos2>,
        matches: &[&MatchSummaryEntry],
        active_metric: Metric,
        period_avg: f32,
        baseline_mmr: Option<i32>,
        assets: Option<&mut SharedAssets>,
        pal: Palette,
    ) {
        let painter = ui.painter();

        let mmr_series: Vec<&MatchSummaryEntry> = matches
            .iter()
            .copied()
            .filter(|m| m.mmr_after.is_some())
            .collect();
        let plotted: &[&MatchSummaryEntry] = if active_metric == Metric::Mmr {
            &mmr_series
        } else {
            matches
        };

        if plotted.is_empty() {
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                t(
                    "No matches recorded yet — play a game with Hearthstone open",
                    "Матчей пока нет — сыграйте партию с открытым Hearthstone",
                ),
                sans(13.0),
                pal.text_muted,
            );
            return;
        }

        let left_pad = 50.0;
        let right_pad = 14.0;
        let top_pad = 16.0;
        let bottom_pad = 24.0;
        let plot = Rect::from_min_max(
            Pos2::new(rect.left() + left_pad, rect.top() + top_pad),
            Pos2::new(rect.right() - right_pad, rect.bottom() - bottom_pad),
        );
        if plot.width() < 20.0 || plot.height() < 20.0 {
            return;
        }

        let even_place = match self.mode {
            GameMode::Solo => 4.5,
            GameMode::Duos => 2.5,
        };
        let max_place = match self.mode {
            GameMode::Solo => 8.0,
            GameMode::Duos => 4.0,
        };
        let n = plotted.len();

        let (values, baseline, y_min, y_max, invert_y, baseline_label): (
            Vec<f32>,
            f32,
            f32,
            f32,
            bool,
            String,
        ) = match active_metric {
            Metric::Mmr => {
                let vals: Vec<f32> = plotted
                    .iter()
                    .filter_map(|m| m.mmr_after.map(|v| v as f32))
                    .collect();
                let base_i =
                    baseline_mmr.unwrap_or_else(|| vals.first().copied().unwrap_or(0.0) as i32);
                let base_f = base_i as f32;
                let lo = vals.iter().copied().fold(base_f, f32::min) - 80.0;
                let hi = vals.iter().copied().fold(base_f, f32::max) + 80.0;
                let lo = (lo / 100.0).floor() * 100.0;
                let hi = (hi / 100.0).ceil() * 100.0;
                (
                    vals,
                    base_f,
                    lo,
                    hi.max(lo + 200.0),
                    false,
                    format!("{} {}", format_commas(base_i), t("base", "база")),
                )
            }
            Metric::Placement => {
                let mut vals = Vec::with_capacity(n);
                if n <= 2 {
                    for m in plotted {
                        vals.push(f32::from(m.placement.unwrap_or(1)));
                    }
                } else {
                    for i in 0..n {
                        let start = i.saturating_sub(4);
                        let slice = &plotted[start..=i];
                        let sum: f32 = slice
                            .iter()
                            .filter_map(|m| m.placement.map(f32::from))
                            .sum();
                        vals.push(sum / slice.len() as f32);
                    }
                }
                let baseline = if period_avg > 0.0 {
                    period_avg.clamp(1.0, max_place)
                } else {
                    even_place
                };
                (
                    vals,
                    baseline,
                    1.0,
                    max_place,
                    true,
                    format!("{baseline:.2} {}", t("avg", "ср.")),
                )
            }
        };

        let map_y = |v: f32| -> f32 {
            let norm = ((v - y_min) / (y_max - y_min)).clamp(0.0, 1.0);
            if invert_y {
                plot.top() + norm * plot.height()
            } else {
                plot.bottom() - norm * plot.height()
            }
        };
        let y_base = map_y(baseline);

        match active_metric {
            Metric::Placement => {
                for &tick in placement_y_ticks(self.mode) {
                    let y = map_y(f32::from(tick)).floor() + 0.5;
                    if (y - y_base).abs() > 8.0 {
                        dashed_line(
                            painter,
                            Pos2::new(plot.left(), y),
                            Pos2::new(plot.right(), y),
                            3.0,
                            5.0,
                            Stroke::new(1.0, pal.grid_dash),
                        );
                    }
                    painter.text(
                        Pos2::new(plot.left() - 8.0, y),
                        Align2::RIGHT_CENTER,
                        format!("{tick}"),
                        mono(TYPE_EYEBROW),
                        pal.text_muted,
                    );
                }
            }
            Metric::Mmr => {
                let y_ticks = 4;
                for step in 0..=y_ticks {
                    let frac = step as f32 / y_ticks as f32;
                    let val = y_min + frac * (y_max - y_min);
                    let y = map_y(val).floor() + 0.5;
                    if (y - y_base).abs() > 8.0 {
                        dashed_line(
                            painter,
                            Pos2::new(plot.left(), y),
                            Pos2::new(plot.right(), y),
                            3.0,
                            5.0,
                            Stroke::new(1.0, pal.grid_dash),
                        );
                    }
                    painter.text(
                        Pos2::new(plot.left() - 8.0, y),
                        Align2::RIGHT_CENTER,
                        format!("{val:.0}"),
                        mono(TYPE_EYEBROW),
                        pal.text_muted,
                    );
                }
            }
        }

        if n > 2 && active_metric == Metric::Placement {
            painter.text(
                Pos2::new(plot.left(), rect.top() + 1.0),
                Align2::LEFT_TOP,
                t("5-game rolling avg", "Скользящее среднее за 5 игр"),
                mono(TYPE_EYEBROW),
                pal.text_muted,
            );
        }

        let yb_snap = y_base.floor() + 0.5;
        dashed_line(
            painter,
            Pos2::new(plot.left(), yb_snap),
            Pos2::new(plot.right(), yb_snap),
            4.0,
            4.0,
            Stroke::new(1.0, pal.text_muted),
        );
        painter.text(
            Pos2::new(plot.right() - 2.0, yb_snap - 4.0),
            Align2::RIGHT_BOTTOM,
            &baseline_label,
            mono(TYPE_EYEBROW),
            pal.text_muted,
        );

        let max_pts = ((plot.width() / 2.0).floor() as usize).max(2);
        let downsampled = downsample_series(&values, max_pts);
        let m_pts = downsampled.len();

        let map_x_ds = |idx: usize| -> f32 {
            match m_pts {
                1 => plot.center().x,
                2 => {
                    let offset = (plot.width() * 0.16).min(110.0);
                    if idx == 0 {
                        plot.center().x - offset
                    } else {
                        plot.center().x + offset
                    }
                }
                _ => plot.left() + (idx as f32 / (m_pts - 1) as f32) * plot.width(),
            }
        };

        let pts: Vec<Pos2> = downsampled
            .iter()
            .enumerate()
            .map(|(i, dp)| Pos2::new(map_x_ds(i), map_y(dp.value)))
            .collect();

        if m_pts <= 2 {
            // Bounded vertical stems & dots (avoid stretched edge-to-edge diagonal lines for 1-2 matches)
            for (idx, &pt) in pts.iter().enumerate() {
                let above = pt.y <= y_base;
                let color = if above {
                    pal.accent_coral
                } else {
                    pal.text_primary
                };
                painter.line_segment([Pos2::new(pt.x, y_base), pt], Stroke::new(2.0, color));
                painter.circle_filled(pt, 4.5, color);
                painter.circle_stroke(pt, 4.5, Stroke::new(1.5, pal.bg));

                let val_label = match active_metric {
                    Metric::Mmr => plotted[downsampled[idx].end_idx]
                        .mmr_after
                        .map(|m| format_commas(m as i32))
                        .unwrap_or_default(),
                    Metric::Placement => plotted[downsampled[idx].end_idx]
                        .placement
                        .map(|p| format!("#{p}"))
                        .unwrap_or_default(),
                };
                let (label_y, label_align) = if pt.y <= plot.top() + 14.0 {
                    (pt.y + 8.0, Align2::CENTER_TOP)
                } else if above || pt.y >= plot.bottom() - 14.0 {
                    (pt.y - 8.0, Align2::CENTER_BOTTOM)
                } else {
                    (pt.y + 8.0, Align2::CENTER_TOP)
                };
                painter.text(
                    Pos2::new(pt.x, label_y),
                    label_align,
                    val_label,
                    mono(11.0),
                    color,
                );
            }
        } else {
            let mut coral_mesh = Mesh::default();
            let mut below_mesh = Mesh::default();

            let add_trapezoid = |mesh: &mut Mesh, p0: Pos2, p1: Pos2, yb: f32, color: Color32| {
                let base = mesh.vertices.len() as u32;
                mesh.colored_vertex(p0, color);
                mesh.colored_vertex(p1, color);
                mesh.colored_vertex(Pos2::new(p1.x, yb), Color32::TRANSPARENT);
                mesh.colored_vertex(Pos2::new(p0.x, yb), Color32::TRANSPARENT);
                mesh.add_triangle(base, base + 1, base + 2);
                mesh.add_triangle(base, base + 2, base + 3);
            };

            let mut line_segments: Vec<(Pos2, Pos2, Color32)> = Vec::with_capacity(m_pts + 8);

            for seg in pts.windows(2) {
                let p0 = seg[0];
                let p1 = seg[1];
                let a0 = p0.y <= y_base;
                let a1 = p1.y <= y_base;
                if a0 == a1 {
                    if a0 {
                        add_trapezoid(&mut coral_mesh, p0, p1, y_base, pal.coral_fill);
                        line_segments.push((p0, p1, pal.accent_coral));
                    } else {
                        add_trapezoid(&mut below_mesh, p0, p1, y_base, pal.below_fill);
                        line_segments.push((p0, p1, pal.text_primary));
                    }
                } else {
                    let denom = p1.y - p0.y;
                    let t = if denom.abs() > 1e-6 {
                        ((y_base - p0.y) / denom).clamp(0.0, 1.0)
                    } else {
                        0.5
                    };
                    let cross = Pos2::new(p0.x + t * (p1.x - p0.x), y_base);
                    if a0 {
                        add_trapezoid(&mut coral_mesh, p0, cross, y_base, pal.coral_fill);
                        add_trapezoid(&mut below_mesh, cross, p1, y_base, pal.below_fill);
                        line_segments.push((p0, cross, pal.accent_coral));
                        line_segments.push((cross, p1, pal.text_primary));
                    } else {
                        add_trapezoid(&mut below_mesh, p0, cross, y_base, pal.below_fill);
                        add_trapezoid(&mut coral_mesh, cross, p1, y_base, pal.coral_fill);
                        line_segments.push((p0, cross, pal.text_primary));
                        line_segments.push((cross, p1, pal.accent_coral));
                    }
                }
            }

            if !coral_mesh.is_empty() {
                painter.add(Shape::mesh(coral_mesh));
            }
            if !below_mesh.is_empty() {
                painter.add(Shape::mesh(below_mesh));
            }
            for (a, b, color) in line_segments {
                painter.line_segment([a, b], Stroke::new(1.75, color));
            }

            // Patch & season boundary markers when viewing Season / 30d / All
            if self.range != TimeRange::Patch {
                for idx in 1..downsampled.len() {
                    let prev = plotted[downsampled[idx - 1].end_idx];
                    let curr = plotted[downsampled[idx].end_idx];
                    let build_changed =
                        prev.hs_build > 0 && curr.hs_build > 0 && prev.hs_build != curr.hs_build;
                    let season_changed = !prev.season_tag.is_empty()
                        && !curr.season_tag.is_empty()
                        && prev.season_tag != curr.season_tag;
                    if build_changed || season_changed {
                        let bx = ((pts[idx - 1].x + pts[idx].x) * 0.5).floor() + 0.5;
                        dashed_line(
                            painter,
                            Pos2::new(bx, plot.top()),
                            Pos2::new(bx, plot.bottom()),
                            3.0,
                            4.0,
                            Stroke::new(1.0, pal.gap_hairline),
                        );
                        let boundary_label = format_boundary_label(curr);
                        if !boundary_label.is_empty() {
                            painter.text(
                                Pos2::new(bx + 6.0, plot.top() + 2.0),
                                Align2::LEFT_TOP,
                                boundary_label,
                                mono(TYPE_EYEBROW),
                                pal.text_muted,
                            );
                        }
                    }
                }
            }
        }

        let axis_y = plot.bottom().floor() + 0.5;
        painter.line_segment(
            [
                Pos2::new(plot.left(), axis_y),
                Pos2::new(plot.right(), axis_y),
            ],
            Stroke::new(1.0, pal.hairline),
        );

        if m_pts <= 2 {
            for (idx, pt) in pts.iter().enumerate() {
                painter.text(
                    Pos2::new(pt.x, plot.bottom() + 8.0),
                    Align2::CENTER_TOP,
                    &plotted[downsampled[idx].end_idx].date_label,
                    mono(TYPE_EYEBROW),
                    pal.text_muted,
                );
            }
        } else {
            let x_tick_count = 6.min(m_pts);
            for k in 0..x_tick_count {
                let idx = (k * (m_pts - 1)) / (x_tick_count - 1);
                let x = pts[idx].x;
                painter.text(
                    Pos2::new(x, plot.bottom() + 8.0),
                    if k == 0 {
                        Align2::LEFT_TOP
                    } else if k + 1 == x_tick_count {
                        Align2::RIGHT_TOP
                    } else {
                        Align2::CENTER_TOP
                    },
                    &plotted[downsampled[idx].end_idx].date_label,
                    mono(TYPE_EYEBROW),
                    pal.text_muted,
                );
            }
        }

        if let Some(pointer) = hover_pos
            && plot.expand(8.0).contains(pointer)
        {
            let nearest = pts
                .iter()
                .enumerate()
                .min_by(|(_, a), (_, b)| {
                    (a.x - pointer.x).abs().total_cmp(&(b.x - pointer.x).abs())
                })
                .map(|(idx, _)| idx)
                .unwrap_or(0);

            let pt = pts[nearest];
            let ds = &downsampled[nearest];
            let m = plotted[ds.end_idx];
            let bucket_len = ds.end_idx - ds.start_idx + 1;
            let x_snap = pt.x.floor() + 0.5;
            dashed_line(
                painter,
                Pos2::new(x_snap, plot.top()),
                Pos2::new(x_snap, plot.bottom()),
                3.0,
                3.0,
                Stroke::new(1.0, pal.text_muted),
            );
            let dot_color = if pt.y <= y_base {
                pal.accent_coral
            } else {
                pal.text_primary
            };
            painter.circle_filled(pt, 4.0, dot_color);
            painter.circle_stroke(pt, 4.0, Stroke::new(1.5, pal.bg));

            let layout = compute_hover_card_layout(plot, pt, m.final_board.len(), assets.is_some());
            let card = layout.card;
            let has_board = layout.board_count > 0;
            let top_y = card.top() + if has_board { 10.0 } else { 8.0 };
            let hero_y = card.top() + if has_board { 27.0 } else { 25.0 };
            let sub_y = card.top() + if has_board { 49.0 } else { 46.0 };
            let date_sz = TYPE_EYEBROW;
            let place_sz = if has_board { TYPE_BODY } else { TYPE_EYEBROW };
            let hero_sz = if has_board { TYPE_CARD } else { TYPE_BODY };
            let sub_sz = if has_board { TYPE_BODY } else { TYPE_EYEBROW };

            painter.rect(
                card,
                CornerRadius::ZERO,
                pal.bg,
                Stroke::new(1.0, pal.hairline),
                StrokeKind::Inside,
            );
            painter.text(
                Pos2::new(card.left() + layout.pad_x, top_y),
                Align2::LEFT_TOP,
                &m.date_label,
                mono(date_sz),
                pal.text_muted,
            );
            let place_str = m
                .placement
                .map(|pl| format!("#{pl}"))
                .unwrap_or_else(|| "—".to_owned());
            painter.text(
                Pos2::new(card.right() - layout.pad_x, top_y),
                Align2::RIGHT_TOP,
                place_str,
                mono(place_sz),
                if is_top_half(m) {
                    pal.semantic_win
                } else {
                    pal.semantic_loss
                },
            );
            let hero_label = if m.hero_base_name.is_empty() {
                m.hero.as_str()
            } else {
                m.hero_base_name.as_str()
            };
            painter.text(
                Pos2::new(card.left() + layout.pad_x, hero_y),
                Align2::LEFT_TOP,
                hero_label,
                sans(hero_sz),
                pal.text_primary,
            );
            let sub_left = if bucket_len > 1 {
                if current_lang() == Language::Ru {
                    format!(
                        "Ср. по {bucket_len} {} · {:.2}",
                        ru_plural(bucket_len as u64, "игре", "играм", "играм"),
                        ds.value
                    )
                } else {
                    format!("Avg of {bucket_len} games · {:.2}", ds.value)
                }
            } else {
                match m.mmr_after {
                    Some(mmr) => format!("{} · {}", m.tribe.label(), format_commas(mmr as i32)),
                    None => format!(
                        "{} · {} {}",
                        m.tribe.label(),
                        m.rounds_count,
                        match current_lang() {
                            Language::En => {
                                if m.rounds_count == 1 { "rd" } else { "rds" }
                            }
                            Language::Ru => "р.",
                        }
                    ),
                }
            };
            painter.text(
                Pos2::new(card.left() + layout.pad_x, sub_y),
                Align2::LEFT_TOP,
                sub_left,
                mono(sub_sz),
                pal.text_secondary,
            );
            if let Some(delta) = m.mmr_delta {
                let delta_color = if delta >= 0 {
                    pal.accent_coral
                } else {
                    pal.semantic_loss
                };
                painter.text(
                    Pos2::new(card.right() - layout.pad_x, sub_y),
                    Align2::RIGHT_TOP,
                    format!("{delta:+}"),
                    mono(sub_sz),
                    delta_color,
                );
            }
            if layout.board_count > 0
                && let Some(assets) = assets
            {
                let sep_y = (card.top() + 72.0).floor() + 0.5;
                ui.painter().line_segment(
                    [
                        Pos2::new(card.left() + layout.pad_x, sep_y),
                        Pos2::new(card.right() - layout.pad_x, sep_y),
                    ],
                    Stroke::new(1.0, pal.hairline),
                );
                for (idx, minion) in m.final_board.iter().take(layout.board_count).enumerate() {
                    let tx = card.left()
                        + layout.pad_x
                        + idx as f32 * (layout.token_w + layout.token_gap);
                    let token_rect = Rect::from_min_size(
                        Pos2::new(tx, layout.board_top),
                        Vec2::new(layout.token_w, layout.token_h),
                    );
                    assets.paint_minion_token_in_rect_with_build(
                        ui,
                        token_rect,
                        minion,
                        false,
                        Some(m.hs_build),
                    );
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct HoverCardLayout {
    card: Rect,
    board_count: usize,
    token_w: f32,
    token_h: f32,
    token_gap: f32,
    board_top: f32,
    pad_x: f32,
}

fn compute_hover_card_layout(
    plot: Rect,
    pt: Pos2,
    board_len: usize,
    show_board: bool,
) -> HoverCardLayout {
    let board_count = if show_board { board_len.min(7) } else { 0 };
    let (pad_x, box_w, box_h, token_w, token_h, token_gap, board_offset_y) = if board_count > 0 {
        let pad_x = 14.0_f32;
        let token_gap = 8.0_f32;
        let header_h = 72.0_f32;
        let board_pad_top = 12.0_f32;
        let board_pad_bottom = 14.0_f32;
        let max_card_w = (plot.width() * 0.62)
            .clamp(260.0, 740.0)
            .min((plot.width() - 24.0).max(220.0));
        let token_w = ((max_card_w - pad_x * 2.0 - token_gap * (board_count - 1) as f32)
            / board_count as f32)
            .clamp(44.0, 92.0)
            .floor();
        let token_h = (token_w * 1.2).round();
        let row_w = board_count as f32 * token_w + (board_count - 1) as f32 * token_gap;
        let box_w = (row_w + pad_x * 2.0).max(260.0);
        let box_h = header_h + board_pad_top + token_h + board_pad_bottom;
        (
            pad_x,
            box_w,
            box_h,
            token_w,
            token_h,
            token_gap,
            header_h + board_pad_top,
        )
    } else {
        (10.0, 198.0, 66.0, 0.0, 0.0, 0.0, 72.0)
    };
    let mut bx = pt.x + 12.0;
    if bx + box_w > plot.right() {
        bx = pt.x - box_w - 12.0;
    }
    bx = bx.clamp(plot.left(), (plot.right() - box_w).max(plot.left()));
    let by = (pt.y - box_h * 0.5).clamp(plot.top(), (plot.bottom() - box_h).max(plot.top()));
    let card = Rect::from_min_size(Pos2::new(bx, by), Vec2::new(box_w, box_h));
    HoverCardLayout {
        card,
        board_count,
        token_w,
        token_h,
        token_gap,
        board_top: by + board_offset_y,
        pad_x,
    }
}

#[derive(Clone, Debug)]
struct PlacementBucket {
    rank: u8,
    count: usize,
    avg_rounds: f32,
}

#[derive(Clone, Debug)]
struct GroupPerf {
    label: String,
    games: usize,
    avg_place: f32,
    top_half_rate: f32,
    firsts: usize,
    avg_order_ev: Option<f32>,
    net_luck: Option<f32>,
}

#[derive(Clone, Default)]
struct CombatStats {
    order_ev_count: usize,
    clean_order_count: usize,
    avg_order_ev: f32,
    luck_count: usize,
    luck_sum: f32,
    rounds_count: usize,
    avg_rounds: f32,
}

#[derive(Clone)]
struct Kpis {
    avg_place: f32,
    avg_text: String,
    avg_caption: String,
    top4_rate: f32,
    display_mmr: Option<u32>,
    center_text: String,
    center_caption: String,
    right_text: String,
    right_caption: String,
    right_tooltip: Option<String>,
    right_tone: i8,
    baseline_mmr: Option<i32>,
}

fn build_cache(
    all: &[Arc<MatchSummaryEntry>],
    mode: GameMode,
    range: TimeRange,
    leaderboard_mmr: Option<u32>,
    history_rev: u64,
) -> AnalyticsCache {
    let mut solo_count = 0_usize;
    let mut duos_count = 0_usize;
    for m in all {
        if is_completed(m) {
            match m.mode {
                GameMode::Solo => solo_count += 1,
                GameMode::Duos => duos_count += 1,
            }
        }
    }
    let indices = filtered_indices_for(all, mode, range);
    let refs: Vec<&MatchSummaryEntry> = indices.iter().map(|&i| all[i].as_ref()).collect();
    let (kpis, combat) = compute_kpis(&refs, leaderboard_mmr, mode);
    AnalyticsCache {
        key: AnalyticsCacheKey {
            history_rev,
            mode,
            range,
            leaderboard_mmr,
        },
        solo_count,
        duos_count,
        filtered_indices: indices,
        kpis,
        combat,
        distribution: compute_distribution(&refs, mode),
        tribes: compute_group_perf(&refs, |m| m.tribe.label()),
        heroes: compute_group_perf(&refs, |m| {
            if m.hero_base_name.is_empty() {
                m.hero.as_str()
            } else {
                m.hero_base_name.as_str()
            }
        }),
    }
}

fn compute_distribution(matches: &[&MatchSummaryEntry], mode: GameMode) -> Vec<PlacementBucket> {
    let max_rank = match mode {
        GameMode::Solo => 8_usize,
        GameMode::Duos => 4_usize,
    };
    let mut counts = vec![0_usize; max_rank];
    let mut rd_sums = vec![0_u64; max_rank];
    let mut rd_counts = vec![0_usize; max_rank];
    for m in matches {
        let Some(p) = m.placement else {
            continue;
        };
        let idx = usize::from(p).saturating_sub(1);
        if idx < max_rank {
            counts[idx] += 1;
            if m.rounds_count > 0 {
                rd_sums[idx] += u64::from(m.rounds_count);
                rd_counts[idx] += 1;
            }
        }
    }
    (0..max_rank)
        .map(|i| PlacementBucket {
            rank: (i + 1) as u8,
            count: counts[i],
            avg_rounds: if rd_counts[i] > 0 {
                rd_sums[i] as f32 / rd_counts[i] as f32
            } else {
                0.0
            },
        })
        .collect()
}

fn compute_group_perf<'a>(
    matches: &[&'a MatchSummaryEntry],
    key_fn: impl Fn(&'a MatchSummaryEntry) -> &'a str,
) -> Vec<GroupPerf> {
    #[derive(Default)]
    struct Acc {
        games: usize,
        place_sum: u32,
        top_half: usize,
        firsts: usize,
        order_ev_sum: f32,
        order_ev_n: usize,
        luck_sum: f32,
        luck_n: usize,
    }
    let mut map: HashMap<&str, Acc> = HashMap::new();
    for &m in matches {
        let label = key_fn(m);
        if label.is_empty() {
            continue;
        }
        let acc = map.entry(label).or_default();
        acc.games += 1;
        let place = m.placement.unwrap_or(8);
        acc.place_sum += u32::from(place);
        if is_top_half(m) {
            acc.top_half += 1;
        }
        if place == 1 {
            acc.firsts += 1;
        }
        if let Some(ev) = m.order_ev {
            acc.order_ev_sum += ev.abs();
            acc.order_ev_n += 1;
        }
        if let Some(l) = m.luck {
            acc.luck_sum += l;
            acc.luck_n += 1;
        }
    }
    let mut out: Vec<GroupPerf> = map
        .into_iter()
        .map(|(label, a)| GroupPerf {
            label: label.to_owned(),
            games: a.games,
            avg_place: a.place_sum as f32 / a.games.max(1) as f32,
            top_half_rate: a.top_half as f32 * 100.0 / a.games.max(1) as f32,
            firsts: a.firsts,
            avg_order_ev: (a.order_ev_n > 0).then(|| a.order_ev_sum / a.order_ev_n as f32),
            net_luck: (a.luck_n > 0).then_some(a.luck_sum),
        })
        .collect();
    out.sort_by(|a, b| {
        b.games
            .cmp(&a.games)
            .then_with(|| a.avg_place.total_cmp(&b.avg_place))
            .then_with(|| a.label.cmp(&b.label))
    });
    out
}

impl AnalyticsView {
    fn paint_insights_strip(
        &mut self,
        ui: &mut egui::Ui,
        rect: Rect,
        cache: &AnalyticsCache,
        total_games: usize,
        pal: Palette,
    ) {
        if !ui.is_rect_visible(rect) || rect.width() < 120.0 {
            return;
        }
        let sep_top_y = rect.top().floor() + 0.5;
        ui.painter().line_segment(
            [
                Pos2::new(rect.left(), sep_top_y),
                Pos2::new(rect.right(), sep_top_y),
            ],
            Stroke::new(1.0, pal.hairline),
        );

        let body = Rect::from_min_max(Pos2::new(rect.left(), rect.top() + 12.0), rect.max);
        let dist_w = (body.width() * 0.34).clamp(210.0, 360.0);
        let dist_rect =
            Rect::from_min_max(body.min, Pos2::new(body.left() + dist_w, body.bottom()));
        let div_x = (dist_rect.right() + 16.0).floor() + 0.5;
        ui.painter().line_segment(
            [
                Pos2::new(div_x, body.top()),
                Pos2::new(div_x, body.bottom()),
            ],
            Stroke::new(1.0, pal.hairline),
        );

        // Left: Placement distribution histogram
        let top_half_limit = match self.mode {
            GameMode::Solo => 4_u8,
            GameMode::Duos => 2_u8,
        };
        ui.painter().text(
            dist_rect.min,
            Align2::LEFT_TOP,
            t("PLACEMENT DISTRIBUTION", "РАСПРЕДЕЛЕНИЕ МЕСТ"),
            mono(TYPE_EYEBROW),
            pal.text_muted,
        );
        let bars_area = Rect::from_min_max(
            Pos2::new(dist_rect.left(), dist_rect.top() + 22.0),
            Pos2::new(dist_rect.right(), dist_rect.bottom() - 18.0),
        );
        let max_count = cache
            .distribution
            .iter()
            .map(|b| b.count)
            .max()
            .unwrap_or(1)
            .max(1);
        let num_bars = cache.distribution.len().max(1);
        let bar_gap = if num_bars <= 4 { 14.0 } else { 8.0 };
        let bar_w =
            ((bars_area.width() - bar_gap * (num_bars - 1) as f32) / num_bars as f32).max(8.0);
        ui.painter().line_segment(
            [
                Pos2::new(bars_area.left(), bars_area.bottom().floor() + 0.5),
                Pos2::new(bars_area.right(), bars_area.bottom().floor() + 0.5),
            ],
            Stroke::new(1.0, pal.hairline),
        );
        for (idx, bucket) in cache.distribution.iter().enumerate() {
            let bx = bars_area.left() + idx as f32 * (bar_w + bar_gap);
            let slot_rect = Rect::from_min_max(
                Pos2::new(bx, bars_area.top()),
                Pos2::new(bx + bar_w, dist_rect.bottom()),
            );
            let resp = ui.interact(
                slot_rect,
                ui.make_persistent_id(("analytics_dist_bar", self.mode as u8, bucket.rank)),
                Sense::hover(),
            );
            let hovered = resp.hovered();
            let top_half = bucket.rank <= top_half_limit;
            if bucket.count > 0 {
                let avail_bar_h = (bars_area.height() - 14.0).max(8.0);
                let fill_h = ((bucket.count as f32 / max_count as f32) * avail_bar_h).max(3.0);
                let bar_rect = Rect::from_min_max(
                    Pos2::new(bx, bars_area.bottom() - fill_h),
                    Pos2::new(bx + bar_w, bars_area.bottom()),
                );
                let (fill_col, stroke_col) = if top_half {
                    (
                        if hovered {
                            pal.accent_coral
                        } else {
                            pal.coral_fill
                        },
                        pal.accent_coral,
                    )
                } else {
                    (
                        if hovered { pal.text_muted } else { pal.surface },
                        if hovered {
                            pal.text_secondary
                        } else {
                            pal.hairline
                        },
                    )
                };
                ui.painter().rect(
                    bar_rect,
                    CornerRadius::ZERO,
                    fill_col,
                    Stroke::new(1.0, stroke_col),
                    StrokeKind::Inside,
                );
                ui.painter().text(
                    Pos2::new(bar_rect.center().x, bar_rect.top() - 2.0),
                    Align2::CENTER_BOTTOM,
                    format!("{}", bucket.count),
                    mono(TYPE_EYEBROW),
                    if hovered || top_half {
                        pal.text_primary
                    } else {
                        pal.text_secondary
                    },
                );
            }
            let lbl_col = if hovered && top_half {
                pal.accent_coral
            } else if hovered {
                pal.text_primary
            } else {
                pal.text_muted
            };
            ui.painter().text(
                Pos2::new(bx + bar_w * 0.5, bars_area.bottom() + 4.0),
                Align2::CENTER_TOP,
                format!("#{}", bucket.rank),
                mono(TYPE_EYEBROW),
                lbl_col,
            );
            let pct = if total_games > 0 {
                bucket.count as f32 * 100.0 / total_games as f32
            } else {
                0.0
            };
            let game_word = games_noun(bucket.count);
            let tip = if bucket.count > 0 && bucket.avg_rounds > 0.0 {
                format!(
                    "#{} · {} {game_word} ({pct:.0}%) · {} {:.1}",
                    bucket.rank,
                    bucket.count,
                    t("Avg Rd", "Ср. раунд"),
                    bucket.avg_rounds
                )
            } else {
                format!(
                    "#{} · {} {game_word} ({pct:.0}%)",
                    bucket.rank, bucket.count
                )
            };
            resp.on_hover_text(tip);
        }

        // Right: Tribes / Heroes / Combat breakdown
        let right_rect =
            Rect::from_min_max(Pos2::new(dist_rect.right() + 32.0, body.top()), body.max);
        if right_rect.width() < 160.0 {
            return;
        }
        let header_rect = Rect::from_min_size(right_rect.min, Vec2::new(right_rect.width(), 22.0));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(header_rect));
        child.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 14.0;
            for tab in [
                BreakdownTab::Tribes,
                BreakdownTab::Heroes,
                BreakdownTab::Combat,
            ] {
                if nav_link(ui, tab.label(), self.breakdown == tab, sans(TYPE_BODY)).clicked() {
                    self.breakdown = tab;
                }
            }
        });

        if self.breakdown == BreakdownTab::Combat {
            let cs = &cache.combat;
            let rows_top = right_rect.top() + 28.0;
            if cs.order_ev_count == 0 && cs.luck_count == 0 && cs.rounds_count == 0 {
                ui.painter().text(
                    Pos2::new(right_rect.left(), rows_top + 12.0),
                    Align2::LEFT_CENTER,
                    t(
                        "Combat diagnostics appear after simulated matches.",
                        "Статистика боёв появится после симулированных матчей.",
                    ),
                    sans(TYPE_BODY),
                    pal.text_muted,
                );
                return;
            }
            let mut diag_rows: Vec<(String, String, String, Color32)> = Vec::new();
            if cs.order_ev_count > 0 {
                let clean_pct = cs.clean_order_count as f32 * 100.0 / cs.order_ev_count as f32;
                let col = if clean_pct >= 75.0 {
                    pal.semantic_win
                } else if clean_pct < 40.0 {
                    pal.semantic_warn
                } else {
                    pal.text_primary
                };
                diag_rows.push((
                    t("Board order accuracy", "Порядок на столе").to_owned(),
                    if current_lang() == Language::Ru {
                        format!(
                            "{}/{} игр без потери ≥ 1.0 EV от расстановки",
                            cs.clean_order_count, cs.order_ev_count
                        )
                    } else {
                        format!(
                            "{}/{} games with no ordering leak ≥ 1.0 EV",
                            cs.clean_order_count, cs.order_ev_count
                        )
                    },
                    format!("{clean_pct:.1}%"),
                    col,
                ));
                diag_rows.push((
                    t("Avg ordering leak", "Потеря расстановки").to_owned(),
                    t(
                        "Combat value lost to minion order per game",
                        "Средняя потеря шанса победы за игру из-за порядка",
                    )
                    .to_owned(),
                    format!("-{:.1} EV", cs.avg_order_ev),
                    pal.text_primary,
                ));
            }
            if cs.luck_count > 0 {
                let col = if cs.luck_sum >= 0.5 {
                    pal.semantic_win
                } else if cs.luck_sum <= -0.5 {
                    pal.semantic_loss
                } else {
                    pal.text_primary
                };
                diag_rows.push((
                    t("Combat luck", "Удача в боях").to_owned(),
                    if current_lang() == Language::Ru {
                        format!(
                            "Реальные исходы против расчётных шансов ({} игр)",
                            cs.luck_count
                        )
                    } else {
                        format!(
                            "Actual fights vs simulated expected win odds ({}g)",
                            cs.luck_count
                        )
                    },
                    if current_lang() == Language::Ru {
                        format!("{:+.1} поб.", cs.luck_sum)
                    } else {
                        format!("{:+.1} wins", cs.luck_sum)
                    },
                    col,
                ));
            }
            if cs.rounds_count > 0 {
                diag_rows.push((
                    t("Avg survival", "Ср. длительность").to_owned(),
                    t(
                        "Average rounds reached per completed game",
                        "Среднее число раундов в завершённой игре",
                    )
                    .to_owned(),
                    format!(
                        "{:.1} {}",
                        cs.avg_rounds,
                        if current_lang() == Language::Ru {
                            "р."
                        } else {
                            "rds"
                        }
                    ),
                    pal.text_primary,
                ));
            }
            let row_h = 28.0_f32;
            let p = ui.painter();
            for (idx, (title, desc, value, val_col)) in diag_rows.into_iter().take(4).enumerate() {
                let row_rect = Rect::from_min_size(
                    Pos2::new(right_rect.left(), rows_top + idx as f32 * row_h),
                    Vec2::new(right_rect.width(), row_h),
                );
                let cy = row_rect.center().y;
                p.text(
                    Pos2::new(row_rect.left(), cy),
                    Align2::LEFT_CENTER,
                    &title,
                    sans(TYPE_BODY),
                    pal.text_primary,
                );
                let val_g = p.layout_no_wrap(value, mono(TYPE_BODY), val_col);
                let val_x = row_rect.right();
                let desc_max = (val_x - val_g.size().x - row_rect.left() - 180.0).max(0.0);
                if desc_max > 60.0 {
                    let trimmed = truncate_with_ellipsis(p, &desc, sans(TYPE_EYEBROW), desc_max);
                    p.text(
                        Pos2::new(row_rect.left() + 160.0, cy),
                        Align2::LEFT_CENTER,
                        trimmed,
                        sans(TYPE_EYEBROW),
                        pal.text_muted,
                    );
                }
                p.galley(
                    Pos2::new(val_x - val_g.size().x, cy - val_g.size().y * 0.5),
                    val_g,
                    val_col,
                );
            }
            return;
        }

        let top_x = right_rect.right();
        let avg_x = top_x - 52.0;
        let bar_right = avg_x - 52.0;
        let bar_w = (right_rect.width() * 0.24).clamp(56.0, 140.0);
        let bar_left = (bar_right - bar_w).max(right_rect.left() + 104.0);
        let games_x = bar_left - 12.0;
        let label_max_w = (games_x - 36.0 - right_rect.left()).max(48.0);
        let hdr_y = right_rect.top() + 3.0;
        let top_hdr = match self.mode {
            GameMode::Solo => t("Top-4", "Топ-4"),
            GameMode::Duos => t("Top-2", "Топ-2"),
        };
        ui.painter().text(
            Pos2::new(games_x, hdr_y),
            Align2::RIGHT_TOP,
            t("Games", "Игр"),
            mono(TYPE_EYEBROW),
            pal.text_muted,
        );
        ui.painter().text(
            Pos2::new(avg_x, hdr_y),
            Align2::RIGHT_TOP,
            t("Avg", "Ср."),
            mono(TYPE_EYEBROW),
            pal.text_muted,
        );
        ui.painter().text(
            Pos2::new(top_x, hdr_y),
            Align2::RIGHT_TOP,
            top_hdr,
            mono(TYPE_EYEBROW),
            pal.text_muted,
        );

        let even_place = match self.mode {
            GameMode::Solo => 4.5,
            GameMode::Duos => 2.5,
        };
        let baseline_place = if cache.kpis.avg_place > 0.0 {
            cache.kpis.avg_place
        } else {
            even_place
        };
        let max_span = match self.mode {
            GameMode::Solo => 3.5_f32,
            GameMode::Duos => 1.5_f32,
        };
        let rows = match self.breakdown {
            BreakdownTab::Tribes => &cache.tribes,
            BreakdownTab::Heroes | BreakdownTab::Combat => &cache.heroes,
        };
        let rows_top = right_rect.top() + 26.0;
        let row_h = 26.0_f32;
        for (idx, row) in rows.iter().take(5).enumerate() {
            let row_rect = Rect::from_min_size(
                Pos2::new(right_rect.left(), rows_top + idx as f32 * row_h),
                Vec2::new(right_rect.width(), row_h),
            );
            let resp = ui.interact(
                row_rect,
                ui.make_persistent_id(("analytics_bd_row", self.breakdown as u8, idx)),
                Sense::hover(),
            );
            let hovered = resp.hovered();
            if hovered {
                ui.ctx().set_cursor_icon(CursorIcon::Default);
                ui.painter()
                    .rect_filled(row_rect, CornerRadius::ZERO, pal.hover_bg);
            }
            let cy = row_rect.center().y;
            let p = ui.painter();
            let display_lbl = truncate_with_ellipsis(p, &row.label, sans(TYPE_BODY), label_max_w);
            p.text(
                Pos2::new(row_rect.left(), cy),
                Align2::LEFT_CENTER,
                display_lbl,
                sans(TYPE_BODY),
                pal.text_primary,
            );
            p.text(
                Pos2::new(games_x, cy),
                Align2::RIGHT_CENTER,
                format!("{}{}", row.games, t("g", "и")),
                mono(TYPE_BODY),
                pal.text_muted,
            );

            // Diverging avg-placement delta bar centered on the player's period average
            let bar_mid_x = ((bar_left + bar_right) * 0.5).floor() + 0.5;
            p.line_segment(
                [
                    Pos2::new(bar_left, cy.floor() + 0.5),
                    Pos2::new(bar_right, cy.floor() + 0.5),
                ],
                Stroke::new(1.0, pal.grid_dash),
            );
            p.line_segment(
                [
                    Pos2::new(bar_mid_x, cy - 5.0),
                    Pos2::new(bar_mid_x, cy + 5.0),
                ],
                Stroke::new(1.0, pal.hairline),
            );
            let diff = baseline_place - row.avg_place;
            let half_w = (bar_right - bar_left) * 0.5;
            let fill_w = ((diff.abs() / max_span).clamp(0.0, 1.0) * half_w).max(2.0);
            if diff.abs() >= 0.05 {
                let seg_rect = if diff > 0.0 {
                    Rect::from_min_max(
                        Pos2::new(bar_mid_x, cy - 3.5),
                        Pos2::new(bar_mid_x + fill_w, cy + 3.5),
                    )
                } else {
                    Rect::from_min_max(
                        Pos2::new(bar_mid_x - fill_w, cy - 3.5),
                        Pos2::new(bar_mid_x, cy + 3.5),
                    )
                };
                p.rect_filled(
                    seg_rect,
                    CornerRadius::ZERO,
                    if diff > 0.0 {
                        pal.accent_coral
                    } else {
                        pal.text_muted
                    },
                );
            }

            let good = row.avg_place <= baseline_place;
            p.text(
                Pos2::new(avg_x, cy),
                Align2::RIGHT_CENTER,
                format!("{:.2}", row.avg_place),
                mono(TYPE_BODY),
                if good {
                    pal.semantic_win
                } else {
                    pal.text_primary
                },
            );
            p.text(
                Pos2::new(top_x, cy),
                Align2::RIGHT_CENTER,
                format!("{:.0}%", row.top_half_rate),
                mono(TYPE_BODY),
                pal.text_secondary,
            );

            let mut tip = if current_lang() == Language::Ru {
                format!(
                    "{} · {} {} · Ср. {:.2} · {:.0}% {} · {} 1-х мест",
                    row.label,
                    row.games,
                    games_noun(row.games),
                    row.avg_place,
                    row.top_half_rate,
                    top_hdr,
                    row.firsts,
                )
            } else {
                format!(
                    "{} · {} {} · Avg {:.2} · {:.0}% {} · {} 1st",
                    row.label,
                    row.games,
                    games_noun(row.games),
                    row.avg_place,
                    row.top_half_rate,
                    top_hdr,
                    row.firsts,
                )
            };
            if let Some(ev) = row.avg_order_ev {
                if ev >= 0.1 {
                    tip.push_str(&format!(
                        " · {} -{ev:.1} {}",
                        t("Order", "Порядок"),
                        t("EV/gm", "EV/игру")
                    ));
                } else {
                    tip.push_str(t(" · Order clean", " · Порядок чист"));
                }
            }
            if let Some(l) = row.net_luck {
                tip.push_str(&format!(" · {} {l:+.1}", t("Luck", "Удача")));
            }
            resp.on_hover_text(tip);
        }
    }
}

fn is_completed(m: &MatchSummaryEntry) -> bool {
    !m.is_live && !m.is_incomplete && m.placement.is_some()
}

fn filtered_indices_for(
    all: &[Arc<MatchSummaryEntry>],
    mode: GameMode,
    range: TimeRange,
) -> Vec<usize> {
    let latest_build = all
        .iter()
        .filter(|m| is_completed(m))
        .map(|m| m.hs_build)
        .max()
        .unwrap_or(0);
    let latest_season = all
        .iter()
        .filter(|m| is_completed(m))
        .max_by_key(|m| (m.timestamp_secs, m.db_id.unwrap_or(0)))
        .map(|m| m.season_tag.as_str())
        .unwrap_or("");
    let now_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let latest_ts = all
        .iter()
        .filter(|m| is_completed(m))
        .map(|m| m.timestamp_secs)
        .filter(|&t| t > 0)
        .max()
        .unwrap_or(now_secs);
    let cutoff_30d = latest_ts.saturating_sub(30 * 86_400);

    let mut indices: Vec<usize> = all
        .iter()
        .enumerate()
        .filter(|(_, m)| {
            if !is_completed(m) || m.mode != mode {
                return false;
            }
            match range {
                TimeRange::Patch => latest_build == 0 || m.hs_build == latest_build,
                TimeRange::Season => latest_season.is_empty() || m.season_tag == latest_season,
                TimeRange::D30 => m.timestamp_secs <= 0 || m.timestamp_secs >= cutoff_30d,
                TimeRange::All => true,
            }
        })
        .map(|(i, _)| i)
        .collect();

    indices.sort_by_key(|&i| (all[i].timestamp_secs, all[i].db_id.unwrap_or(0)));
    indices
}

fn games_noun(n: usize) -> &'static str {
    match current_lang() {
        Language::En => {
            if n == 1 {
                "game"
            } else {
                "games"
            }
        }
        Language::Ru => ru_plural(n as u64, "игра", "игры", "игр"),
    }
}

fn compute_kpis(
    matches: &[&MatchSummaryEntry],
    leaderboard_mmr: Option<u32>,
    mode: GameMode,
) -> (Kpis, CombatStats) {
    let lang = current_lang();
    let top_lbl = match mode {
        GameMode::Solo => tr(lang, "Top-4", "Топ-4"),
        GameMode::Duos => tr(lang, "Top-2", "Топ-2"),
    };
    let n = matches.len();
    if n == 0 {
        let (center_text, center_caption) = match leaderboard_mmr {
            Some(mmr) => (
                format_commas(mmr as i32),
                tr(lang, "Leaderboard MMR", "MMR в таблице").to_owned(),
            ),
            None => (
                "—".to_owned(),
                if lang == Language::Ru {
                    format!("Доля {top_lbl}")
                } else {
                    format!("{top_lbl} rate")
                },
            ),
        };
        return (
            Kpis {
                avg_place: 0.0,
                avg_text: "—".to_owned(),
                avg_caption: tr(lang, "Avg placement", "Ср. место").to_owned(),
                top4_rate: 0.0,
                display_mmr: leaderboard_mmr,
                center_text,
                center_caption,
                right_text: "—".to_owned(),
                right_caption: tr(lang, "1st place", "1-е место").to_owned(),
                right_tooltip: None,
                right_tone: 0,
                baseline_mmr: leaderboard_mmr.map(|v| v as i32),
            },
            CombatStats::default(),
        );
    }

    let top4 = matches.iter().filter(|m| is_top_half(m)).count();
    let top4_rate = top4 as f32 * 100.0 / n as f32;
    let first_count = matches.iter().filter(|m| m.placement == Some(1)).count();
    let first_pct = first_count as f32 * 100.0 / n as f32;
    let avg_place = matches
        .iter()
        .filter_map(|m| m.placement.map(f32::from))
        .sum::<f32>()
        / n as f32;

    let mmr_records: Vec<&MatchSummaryEntry> = matches
        .iter()
        .copied()
        .filter(|m| m.mmr_after.is_some())
        .collect();
    let baseline_mmr = mmr_records.first().and_then(|m| {
        let after = m.mmr_after? as i32;
        Some(after - m.mmr_delta.unwrap_or(0))
    });
    let last_recorded_mmr = mmr_records.last().and_then(|m| m.mmr_after);
    let display_mmr = leaderboard_mmr.or(last_recorded_mmr);
    let mmr_delta = match (baseline_mmr, last_recorded_mmr) {
        (Some(start), Some(end)) => Some(end as i32 - start),
        _ => None,
    };

    let (center_text, center_caption) = if let Some(mmr) = display_mmr {
        let cap = if let Some(delta) = mmr_delta {
            format!("{delta:+}")
        } else {
            tr(lang, "Leaderboard MMR", "MMR в таблице").to_owned()
        };
        (format_commas(mmr as i32), cap)
    } else {
        (
            format!("{top4_rate:.1}%"),
            if lang == Language::Ru {
                format!("Доля {top_lbl} · {top4} / {n}")
            } else {
                format!("{top_lbl} rate · {top4} / {n}")
            },
        )
    };

    let avg_caption = format!(
        "{} · {n} {}",
        tr(lang, "Avg placement", "Ср. место"),
        games_noun(n)
    );

    let mut order_ev_sum = 0.0_f32;
    let mut order_ev_count = 0_usize;
    let mut clean_order_count = 0_usize;
    let mut luck_sum = 0.0_f32;
    let mut luck_count = 0_usize;
    let mut rounds_sum = 0_u64;
    let mut rounds_count = 0_usize;
    for &m in matches {
        if let Some(ev) = m.order_ev {
            let abs_ev = ev.abs();
            order_ev_sum += abs_ev;
            order_ev_count += 1;
            if abs_ev < 0.1 {
                clean_order_count += 1;
            }
        }
        if let Some(l) = m.luck {
            luck_sum += l;
            luck_count += 1;
        }
        if m.rounds_count > 0 {
            rounds_sum += u64::from(m.rounds_count);
            rounds_count += 1;
        }
    }
    let avg_order_ev = if order_ev_count > 0 {
        order_ev_sum / order_ev_count as f32
    } else {
        0.0
    };
    let avg_rounds = if rounds_count > 0 {
        rounds_sum as f32 / rounds_count as f32
    } else {
        0.0
    };

    let right_text = format!("{first_pct:.1}%");
    let right_caption = if lang == Language::Ru {
        format!(
            "1-е место · {first_count} {}",
            ru_plural(first_count as u64, "победа", "победы", "побед")
        )
    } else {
        format!(
            "1st place · {first_count} {}",
            if first_count == 1 { "win" } else { "wins" }
        )
    };
    let right_tooltip = if rounds_count > 0 {
        Some(if lang == Language::Ru {
            format!(
                "1-е место в {first_count}/{n} {} · Ср. длина {avg_rounds:.1} р.",
                games_noun(n),
            )
        } else {
            format!(
                "Finished 1st in {first_count}/{n} {} · Avg survival {avg_rounds:.1} rounds",
                games_noun(n),
            )
        })
    } else {
        None
    };
    let first_goal = if mode == GameMode::Duos { 30.0 } else { 20.0 };
    let right_tone = if n >= 5 && first_pct >= first_goal {
        1
    } else {
        0
    };

    (
        Kpis {
            avg_place,
            avg_text: format!("{avg_place:.2}"),
            avg_caption,
            top4_rate,
            display_mmr,
            center_text,
            center_caption,
            right_text,
            right_caption,
            right_tooltip,
            right_tone,
            baseline_mmr,
        },
        CombatStats {
            order_ev_count,
            clean_order_count,
            avg_order_ev,
            luck_count,
            luck_sum,
            rounds_count,
            avg_rounds,
        },
    )
}

fn is_top_half(m: &MatchSummaryEntry) -> bool {
    let Some(place) = m.placement else {
        return false;
    };
    match m.mode {
        GameMode::Solo => place <= 4,
        GameMode::Duos => place <= 2,
    }
}

fn format_boundary_label(curr: &MatchSummaryEntry) -> String {
    if let Some(patch) = patch_label_for_build(curr.hs_build) {
        patch.to_owned()
    } else if !curr.season_tag.is_empty() {
        curr.season_tag.clone()
    } else if curr.hs_build > 0 {
        format!("Build {}", curr.hs_build)
    } else {
        String::new()
    }
}

fn format_commas(n: i32) -> String {
    let neg = n < 0;
    let s = n.unsigned_abs().to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3 + usize::from(neg));
    if neg {
        out.push('-');
    }
    for (i, ch) in s.chars().enumerate() {
        let rem = s.len() - i;
        if i > 0 && rem.is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{MatchRecord, Tribe};

    fn sample_match(
        id: i64,
        placement: Option<u8>,
        mmr_after: Option<u32>,
        is_incomplete: bool,
    ) -> Arc<MatchSummaryEntry> {
        let rec = MatchRecord {
            is_live: false,
            match_key: format!("session#{id}"),
            db_id: Some(id),
            timestamp_secs: 1_764_000_000 + id * 3600,
            date_label: format!("M{id}"),
            mode: GameMode::Solo,
            hero_card_id: "TB_BaconShop_HERO_18".to_owned(),
            hero: "Patches".to_owned(),
            placement,
            is_incomplete,
            incomplete_reason: is_incomplete.then(|| "Truncated".to_owned()),
            mmr_after,
            mmr_delta: mmr_after.map(|_| 25),
            tribe: Tribe::Pirates,
            duration_mins: 20,
            duration_secs: 0,
            final_board: Vec::new(),
            rounds: Vec::new(),
            hs_build: 236_001,
            season_tag: "BG36".to_owned(),
            active_mechanic: "trinkets".to_owned(),
            decisions: Vec::new(),
            modifiers: Vec::new(),
        };
        Arc::new(MatchSummaryEntry::from_match_record(&rec, &[]))
    }

    #[test]
    fn default_and_mmr_auto_fallback() {
        let mut view = AnalyticsView::default();
        assert_eq!(view.metric, Metric::Placement);

        let m1 = sample_match(1, Some(2), None, false);
        let m2 = sample_match(2, Some(5), Some(7100), false);
        let m3 = sample_match(3, Some(1), Some(7190), false);

        view.metric = Metric::Mmr;
        assert_eq!(view.effective_metric(&[]), Metric::Placement);
        assert_eq!(
            view.effective_metric(&[m1.as_ref(), m2.as_ref()]),
            Metric::Placement
        );
        assert_eq!(
            view.effective_metric(&[m2.as_ref(), m3.as_ref()]),
            Metric::Mmr
        );
    }

    #[test]
    fn empty_kpis_display_dashes_never_zeroes() {
        let (kpis, _) = compute_kpis(&[], None, GameMode::Solo);
        assert_eq!(kpis.avg_text, "—");
        assert_eq!(kpis.center_text, "—");
        assert_eq!(kpis.center_caption, "Top-4 rate");
        assert_eq!(kpis.right_text, "—");
    }

    #[test]
    fn placement_ticks_are_exact_integers() {
        assert_eq!(placement_y_ticks(GameMode::Solo), &[1, 2, 4, 6, 8]);
        assert_eq!(placement_y_ticks(GameMode::Duos), &[1, 2, 3, 4]);
    }

    #[test]
    fn incomplete_matches_are_excluded_from_filter_and_kpis() {
        let complete = sample_match(1, Some(3), None, false);
        let incomplete_flag = sample_match(2, Some(1), None, true);
        let missing_place = sample_match(3, None, None, false);
        let mut live_inner = (*sample_match(4, Some(2), None, false)).clone();
        live_inner.is_live = true;
        let live = Arc::new(live_inner);

        let all = vec![complete, incomplete_flag, missing_place, live];
        let view = AnalyticsView::default();
        let filtered = view.filtered_matches(&all);
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].db_id, Some(1));

        let (kpis, _) = compute_kpis(&filtered, None, GameMode::Solo);
        assert_eq!(kpis.avg_text, "3.00");
        assert_eq!(kpis.avg_caption, "Avg placement · 1 game");
        assert_eq!(kpis.center_text, "100.0%");
        assert_eq!(kpis.center_caption, "Top-4 rate · 1 / 1");
    }

    #[test]
    fn disabled_mode_without_games_is_grayed_out_and_not_selectable() {
        let matches = vec![
            sample_match(1, Some(2), None, false),
            sample_match(2, Some(5), None, false),
        ];
        let ctx = egui::Context::default();
        crate::theme::apply_theme(&ctx, crate::theme::ThemeMode::Dark);
        let mut view = AnalyticsView {
            range: TimeRange::All,
            ..Default::default()
        };
        let raw_init = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 620.0))),
            ..Default::default()
        };
        let out1 = ctx.run(raw_init.clone(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                view.show(
                    ui,
                    &matches,
                    1,
                    None,
                    false,
                    false,
                    LogStatus::WaitingForHs,
                    None,
                );
            });
        });

        let mut duos_pos = None;
        let mut texts = Vec::new();
        let mut top_bar_texts = Vec::new();
        for s in &out1.shapes {
            if let egui::epaint::Shape::Text(t) = &s.shape {
                let txt = t.galley.text().to_owned();
                if txt == "Duos" {
                    duos_pos = Some(t.pos + Vec2::new(8.0, 6.0));
                }
                if t.pos.y < 60.0 {
                    top_bar_texts.push(txt.clone());
                }
                texts.push(txt);
            }
        }
        assert!(
            !top_bar_texts
                .iter()
                .any(|t| t == "Top-4" || t == "Placement"),
            "top bar must omit redundant Placement / Top-4 metric toggle: {top_bar_texts:?}"
        );
        assert!(
            !texts.iter().any(|t| t.contains("Best finish")),
            "Best finish KPI must be removed: {texts:?}"
        );
        let click_pos = duos_pos.expect("expected Duos mode label in top bar");
        let click_raw = egui::RawInput {
            events: vec![
                egui::Event::PointerMoved(click_pos),
                egui::Event::PointerButton {
                    pos: click_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerButton {
                    pos: click_pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            ..raw_init
        };
        let _ = ctx.run(click_raw, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                view.show(
                    ui,
                    &matches,
                    1,
                    None,
                    false,
                    false,
                    LogStatus::WaitingForHs,
                    None,
                );
            });
        });
        assert_eq!(
            view.mode,
            GameMode::Solo,
            "clicking disabled Duos with 0 games must not switch mode"
        );
    }

    #[test]
    fn kpis_and_insights_compute_order_ev_luck_distribution_and_tribe_hero_breakdowns() {
        let mk =
            |id: i64, place: u8, tribe: Tribe, hero: &str, ev: Option<f32>, luck: Option<f32>| {
                let mut m = (*sample_match(id, Some(place), None, false)).clone();
                m.tribe = tribe;
                m.hero = hero.to_owned();
                m.hero_base_name = hero.to_owned();
                m.order_ev = ev;
                m.luck = luck;
                m.rounds_count = 10 + (8 - u32::from(place));
                Arc::new(m)
            };
        let matches = vec![
            mk(1, 1, Tribe::Demons, "Reno Jackson", Some(1.0), Some(1.5)),
            mk(2, 3, Tribe::Demons, "Reno Jackson", Some(3.0), Some(-0.5)),
            mk(3, 6, Tribe::Pirates, "Patches", Some(2.0), Some(-2.0)),
            mk(4, 1, Tribe::Demons, "Millhouse", Some(0.0), Some(0.2)),
        ];
        let cache = build_cache(&matches, GameMode::Solo, TimeRange::All, None, 42);
        assert_eq!(cache.solo_count, 4);
        assert_eq!(cache.duos_count, 0);
        assert_eq!(cache.kpis.avg_text, "2.75");
        assert_eq!(cache.kpis.center_text, "75.0%");
        assert_eq!(cache.kpis.center_caption, "Top-4 rate · 3 / 4");
        assert_eq!(cache.kpis.right_text, "50.0%");
        assert_eq!(cache.kpis.right_caption, "1st place · 2 wins");
        assert_eq!(cache.combat.order_ev_count, 4);
        assert_eq!(cache.combat.clean_order_count, 1);
        assert!((cache.combat.luck_sum - (-0.8)).abs() < 1e-4);

        assert_eq!(cache.distribution.len(), 8);
        assert_eq!(cache.distribution[0].count, 2);
        assert_eq!(cache.distribution[2].count, 1);
        assert_eq!(cache.distribution[5].count, 1);

        assert_eq!(cache.tribes.len(), 2);
        assert_eq!(cache.tribes[0].label, "Demons");
        assert_eq!(cache.tribes[0].games, 3);
        assert_eq!(cache.tribes[0].firsts, 2);
        assert!((cache.tribes[0].avg_place - 5.0 / 3.0).abs() < 1e-4);

        assert_eq!(cache.heroes[0].label, "Reno Jackson");
        assert_eq!(cache.heroes[0].games, 2);
        assert!((cache.heroes[0].avg_place - 2.0).abs() < 1e-4);
    }

    #[test]
    fn analytics_metric_not_overwritten_by_fallback() {
        let no_mmr = vec![
            sample_match(1, Some(2), None, false),
            sample_match(2, Some(4), None, false),
        ];
        let ctx = egui::Context::default();
        let mut view = AnalyticsView {
            metric: Metric::Mmr,
            range: TimeRange::All,
            ..Default::default()
        };
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 620.0))),
            ..Default::default()
        };
        let _ = ctx.run(raw.clone(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                view.show(
                    ui,
                    &no_mmr,
                    1,
                    None,
                    false,
                    false,
                    LogStatus::WaitingForHs,
                    None,
                );
            });
        });
        // Even though UI falls back to Placement when < 2 MMR points exist, stored `self.metric` stays `Metric::Mmr`.
        assert_eq!(view.metric, Metric::Mmr);

        let with_mmr = [
            sample_match(1, Some(2), Some(7100), false),
            sample_match(2, Some(1), Some(7195), false),
        ];
        let refs: Vec<&MatchSummaryEntry> = with_mmr.iter().map(Arc::as_ref).collect();
        assert_eq!(view.effective_metric(&refs), Metric::Mmr);
    }

    #[test]
    fn chart_downsamples_above_pixel_width() {
        let values: Vec<f32> = (0..2000).map(|i| (i % 8) as f32 + 1.0).collect();
        let small = downsample_series(&values[..50], 400);
        assert_eq!(small.len(), 50);
        assert_eq!(small[0].start_idx, 0);
        assert_eq!(small[49].end_idx, 49);

        // Plot width 800 px -> <= 1 point per 2 px -> max 400 points.
        let ds = downsample_series(&values, 400);
        assert!(ds.len() <= 400);
        assert_eq!(ds.len(), 400);
        assert_eq!(ds[0].start_idx, 0);
        assert_eq!(ds[ds.len() - 1].end_idx, 1999);
        assert!((ds[0].value - 3.0).abs() < 1e-4);
    }

    #[test]
    fn hover_card_layout_expands_for_board_and_renders_tokens() {
        use crate::models::Minion;
        use std::collections::HashMap;

        let plot = Rect::from_min_size(Pos2::new(60.0, 40.0), Vec2::new(900.0, 400.0));
        let pt = Pos2::new(300.0, 200.0);

        let compact = compute_hover_card_layout(plot, pt, 0, true);
        assert_eq!(compact.board_count, 0);
        assert!((compact.card.width() - 198.0).abs() < 0.5);
        assert!((compact.card.height() - 66.0).abs() < 0.5);

        let five = compute_hover_card_layout(plot, pt, 5, true);
        assert_eq!(five.board_count, 5);
        assert!(five.token_w >= 44.0);
        assert!(five.card.width() > compact.card.width());
        assert!(five.card.height() > compact.card.height());

        let wide_plot = Rect::from_min_size(Pos2::new(60.0, 40.0), Vec2::new(1400.0, 600.0));
        let wide_seven = compute_hover_card_layout(wide_plot, Pos2::new(400.0, 300.0), 7, true);
        assert_eq!(wide_seven.board_count, 7);
        assert!(wide_seven.token_w >= 80.0);

        // Caps visible tokens at 7 and flips left near the right plot edge.
        let right_edge = compute_hover_card_layout(plot, Pos2::new(940.0, 200.0), 9, true);
        assert_eq!(right_edge.board_count, 7);
        assert!(right_edge.token_w >= 44.0);
        assert!(right_edge.card.right() <= plot.right() + 0.5);
        assert!(right_edge.card.left() < 940.0);

        // Render a headless hovered analytics frame with a populated final_board.
        let board: Vec<Minion> = (0..5)
            .map(|i| Minion {
                entity_id: i + 1,
                card_id: Some("BGS_004".to_owned()),
                position: (i + 1) as u8,
                attack: Some(12 + i as i32 * 5),
                health: Some(24 + i as i32 * 7),
                keywords: Vec::new(),
                golden: Some(i == 1),
                tavern_tier: Some(3),
                enchantments: Vec::new(),
            })
            .collect();
        let rec1 = MatchRecord {
            is_live: false,
            match_key: "board-hover-1".to_owned(),
            db_id: Some(1),
            timestamp_secs: 1_764_000_000,
            date_label: "2026-11-26".to_owned(),
            mode: GameMode::Solo,
            hero_card_id: "TB_BaconShop_HERO_18".to_owned(),
            hero: "Patches".to_owned(),
            placement: Some(1),
            is_incomplete: false,
            incomplete_reason: None,
            mmr_after: None,
            mmr_delta: None,
            tribe: Tribe::Demons,
            duration_mins: 22,
            duration_secs: 10,
            final_board: board,
            rounds: Vec::new(),
            hs_build: 236_603,
            season_tag: "BG36".to_owned(),
            active_mechanic: "trinkets".to_owned(),
            decisions: Vec::new(),
            modifiers: Vec::new(),
        };
        let mut rec2 = rec1.clone();
        rec2.match_key = "board-hover-2".to_owned();
        rec2.db_id = Some(2);
        rec2.timestamp_secs += 3600;
        let rec3 = {
            let mut r = rec1.clone();
            r.match_key = "board-hover-3".to_owned();
            r.db_id = Some(3);
            r.timestamp_secs += 7200;
            r
        };
        let matches = vec![
            Arc::new(MatchSummaryEntry::from_match_record(&rec1, &[])),
            Arc::new(MatchSummaryEntry::from_match_record(&rec2, &[])),
            Arc::new(MatchSummaryEntry::from_match_record(&rec3, &[])),
        ];

        let ctx = egui::Context::default();
        crate::theme::apply_theme(&ctx, crate::theme::ThemeMode::Dark);
        let mut assets =
            SharedAssets::new(ctx.clone(), Arc::new(Vec::new()), Arc::new(HashMap::new()));
        let mut view = AnalyticsView {
            range: TimeRange::All,
            ..Default::default()
        };
        let raw_init = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 620.0))),
            ..Default::default()
        };
        let _ = ctx.run(raw_init.clone(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                view.show(
                    ui,
                    &matches,
                    1,
                    None,
                    false,
                    false,
                    LogStatus::WaitingForHs,
                    Some(&mut assets),
                );
            });
        });
        let raw = egui::RawInput {
            events: vec![egui::Event::PointerMoved(Pos2::new(500.0, 320.0))],
            ..raw_init
        };
        let out = ctx.run(raw, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                view.show(
                    ui,
                    &matches,
                    1,
                    None,
                    false,
                    false,
                    LogStatus::WaitingForHs,
                    Some(&mut assets),
                );
            });
        });
        let texts: String = out
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::epaint::Shape::Text(t) => Some(t.galley.text().to_owned()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join(" | ");
        assert!(
            texts.contains("Patches"),
            "expected hovered hero name in {texts}"
        );
        assert!(
            texts.contains("12") && texts.contains("24"),
            "expected final board minion stats in {texts}"
        );
    }

    #[test]
    fn empty_state_shows_log_onboarding_action_when_logging_disabled() {
        let ctx = egui::Context::default();
        crate::theme::apply_theme(&ctx, crate::theme::ThemeMode::Dark);
        let mut view = AnalyticsView::default();
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 620.0))),
            ..Default::default()
        };
        let out = ctx.run(raw, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let res = view.show(
                    ui,
                    &[],
                    1,
                    None,
                    false,
                    false,
                    LogStatus::PowerLogDisabled,
                    None,
                );
                assert!(!res.open_settings);
            });
        });
        let texts: Vec<String> = out
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::epaint::Shape::Text(t) => Some(t.galley.text().to_owned()),
                _ => None,
            })
            .collect();
        assert!(
            texts.iter().any(|t| t.contains("logging is disabled")),
            "expected disabled logging hint in {texts:?}"
        );
        assert!(
            texts.iter().any(|t| t == "Open Settings"),
            "expected Open Settings button in {texts:?}"
        );
    }

    #[test]
    fn filter_bar_aligns_evenly_uses_period_avg_and_ignores_mechanic_only_boundaries() {
        let mk_entry = |id: i64, place: u8, hs_build: u32, mech: &str| {
            let mut m = (*sample_match(id, Some(place), None, false)).clone();
            m.hs_build = hs_build;
            m.season_tag = "BG36".to_owned();
            m.active_mechanic = mech.to_owned();
            Arc::new(m)
        };
        let matches = vec![
            mk_entry(1, 2, 236_000, "timewarps"),
            mk_entry(2, 6, 236_000, "trinkets"),
            mk_entry(3, 4, 236_000, "timewarps"),
            mk_entry(4, 1, 237_001, "trinkets"),
        ];
        let ctx = egui::Context::default();
        crate::theme::apply_theme(&ctx, crate::theme::ThemeMode::Dark);
        let mut view = AnalyticsView {
            range: TimeRange::Season,
            ..Default::default()
        };
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0))),
            ..Default::default()
        };
        let out = ctx.run(raw, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                view.show(
                    ui,
                    &matches,
                    1,
                    None,
                    false,
                    false,
                    LogStatus::WaitingForHs,
                    None,
                );
            });
        });

        let mut filter_ys: Vec<(String, f32)> = Vec::new();
        let mut all_texts = Vec::new();
        for s in &out.shapes {
            if let egui::epaint::Shape::Text(t) = &s.shape {
                let txt = t.galley.text().to_owned();
                if matches!(
                    txt.as_str(),
                    "Solo" | "Duos" | "Patch" | "Season" | "30d" | "All"
                ) && t.pos.y < 60.0
                {
                    filter_ys.push((txt.clone(), t.pos.y));
                }
                all_texts.push(txt);
            }
        }
        assert_eq!(
            filter_ys.len(),
            6,
            "expected 6 filter labels: {filter_ys:?}"
        );
        let base_y = filter_ys[0].1;
        for (lbl, y) in &filter_ys {
            assert!(
                (y - base_y).abs() <= 1.5,
                "filter `{lbl}` y={y} misaligned vs base y={base_y}: {filter_ys:?}"
            );
        }
        assert!(
            all_texts.iter().any(|t| t == "3.25 avg"),
            "expected period avg baseline `3.25 avg` in {all_texts:?}"
        );
        assert!(
            !all_texts.iter().any(|t| t.contains("even")),
            "must not emit `even` baseline label: {all_texts:?}"
        );
        assert!(
            !all_texts
                .iter()
                .any(|t| t.contains("Timewarps") || t.contains("Trinkets")),
            "must not emit per-match mechanic boundary labels: {all_texts:?}"
        );
        assert!(
            all_texts.iter().any(|t| t == "BG36"),
            "expected season/patch boundary label on genuine hs_build change: {all_texts:?}"
        );
    }
}
