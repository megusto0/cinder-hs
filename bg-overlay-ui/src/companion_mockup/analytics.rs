use crate::fixtures::{BASELINE_MMR, FixtureMatch, GameMode};
use crate::theme::{Palette, dashed_line, mono, nav_link, sans};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, Mesh, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Vec2,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Metric {
    Mmr,
    Placement,
    Top4,
}

impl Metric {
    fn label(self) -> &'static str {
        match self {
            Self::Mmr => "MMR",
            Self::Placement => "Placement",
            Self::Top4 => "Top-4",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TimeRange {
    Patch,
    Season,
    D30,
    All,
}

impl TimeRange {
    fn label(self) -> &'static str {
        match self {
            Self::Patch => "Patch",
            Self::Season => "Season",
            Self::D30 => "30d",
            Self::All => "All",
        }
    }
}

pub struct AnalyticsState {
    pub mode: GameMode,
    pub metric: Metric,
    pub range: TimeRange,
}

impl Default for AnalyticsState {
    fn default() -> Self {
        Self {
            mode: GameMode::Solo,
            metric: Metric::Mmr,
            range: TimeRange::Season,
        }
    }
}

impl AnalyticsState {
    pub fn show(&mut self, ui: &mut egui::Ui, all_matches: &[FixtureMatch]) {
        let pal = Palette::of(ui.ctx());
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(pal.bg)
                    .inner_margin(egui::Margin::symmetric(28, 18)),
            )
            .show_inside(ui, |ui| {
                let filtered = self.filtered_matches(all_matches);
                self.show_main_canvas(ui, &filtered, pal);
            });
    }

    fn filtered_matches<'a>(&self, all: &'a [FixtureMatch]) -> Vec<&'a FixtureMatch> {
        let latest_build = all.iter().map(|m| m.hs_build).max().unwrap_or(0);
        all.iter()
            .filter(|m| {
                if m.mode != self.mode {
                    return false;
                }
                match self.range {
                    TimeRange::Patch => m.hs_build == latest_build,
                    TimeRange::Season | TimeRange::All => true,
                    TimeRange::D30 => m.days_ago <= 30,
                }
            })
            .collect()
    }

    fn show_main_canvas(&mut self, ui: &mut egui::Ui, matches: &[&FixtureMatch], pal: Palette) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 16.0;
            for mode in [GameMode::Solo, GameMode::Duos] {
                if nav_link(ui, mode.label(), self.mode == mode, sans(12.5)).clicked() {
                    self.mode = mode;
                }
            }
            ui.add_space(18.0);
            for metric in [Metric::Mmr, Metric::Placement, Metric::Top4] {
                if nav_link(ui, metric.label(), self.metric == metric, sans(12.5)).clicked() {
                    self.metric = metric;
                }
            }
            ui.add_space(18.0);
            for range in [
                TimeRange::Patch,
                TimeRange::Season,
                TimeRange::D30,
                TimeRange::All,
            ] {
                if nav_link(ui, range.label(), self.range == range, mono(12.0)).clicked() {
                    self.range = range;
                }
            }
        });

        ui.add_space(20.0);

        let (top4_rate, current_mmr, mmr_delta, avg_place, baseline_mmr) = compute_kpis(matches);
        let top4_str = if matches.is_empty() {
            "—".to_owned()
        } else {
            format!("{top4_rate:.1}%")
        };
        let mmr_str = if matches.is_empty() {
            "—".to_owned()
        } else {
            format_commas(current_mmr)
        };
        let mmr_delta_caption = if matches.is_empty() {
            "—".to_owned()
        } else {
            format!("{mmr_delta:+}")
        };
        let avg_str = if matches.is_empty() {
            "—".to_owned()
        } else {
            format!("{avg_place:.2}")
        };

        let kpi_width = ui.available_width();
        let (kpi_rect, _) = ui.allocate_exact_size(Vec2::new(kpi_width, 64.0), Sense::hover());
        if ui.is_rect_visible(kpi_rect) {
            let p = ui.painter();
            let top4_color = if top4_rate >= 50.0 {
                pal.accent_coral
            } else {
                pal.text_primary
            };

            p.text(
                Pos2::new(kpi_rect.left(), kpi_rect.top() + 2.0),
                Align2::LEFT_TOP,
                &top4_str,
                mono(32.0),
                top4_color,
            );
            p.text(
                Pos2::new(kpi_rect.left(), kpi_rect.top() + 43.0),
                Align2::LEFT_TOP,
                "Top-4 rate",
                sans(11.5),
                pal.text_secondary,
            );

            let cx = kpi_rect.center().x;
            p.text(
                Pos2::new(cx, kpi_rect.top()),
                Align2::CENTER_TOP,
                &mmr_str,
                mono(36.0),
                pal.text_primary,
            );
            p.text(
                Pos2::new(cx, kpi_rect.top() + 43.0),
                Align2::CENTER_TOP,
                &mmr_delta_caption,
                mono(12.0),
                pal.text_secondary,
            );

            p.text(
                Pos2::new(kpi_rect.right(), kpi_rect.top() + 2.0),
                Align2::RIGHT_TOP,
                &avg_str,
                mono(32.0),
                pal.text_primary,
            );
            p.text(
                Pos2::new(kpi_rect.right(), kpi_rect.top() + 43.0),
                Align2::RIGHT_TOP,
                "Avg placement",
                sans(11.5),
                pal.text_secondary,
            );
        }

        ui.add_space(16.0);

        let chart_h = ui.available_height().max(220.0);
        let chart_w = ui.available_width().max(240.0);
        let (chart_rect, response) =
            ui.allocate_exact_size(Vec2::new(chart_w, chart_h), Sense::hover());

        self.paint_threshold_chart(
            ui,
            chart_rect,
            response.hover_pos(),
            matches,
            baseline_mmr,
            pal,
        );
    }

    fn paint_threshold_chart(
        &self,
        ui: &egui::Ui,
        rect: Rect,
        hover_pos: Option<Pos2>,
        matches: &[&FixtureMatch],
        baseline_mmr: i32,
        pal: Palette,
    ) {
        let painter = ui.painter();

        if matches.len() < 2 {
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                "Not enough matches in selected range",
                sans(13.0),
                pal.text_muted,
            );
            return;
        }

        let left_pad = 50.0;
        let right_pad = 14.0;
        let top_pad = 12.0;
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

        let (values, baseline, y_min, y_max, invert_y, baseline_label): (
            Vec<f32>,
            f32,
            f32,
            f32,
            bool,
            String,
        ) = match self.metric {
            Metric::Mmr => {
                let vals: Vec<f32> = matches.iter().map(|m| m.mmr_after as f32).collect();
                let base_f = baseline_mmr as f32;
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
                    format!("{} base", format_commas(baseline_mmr)),
                )
            }
            Metric::Placement => {
                let mut vals = Vec::with_capacity(matches.len());
                for i in 0..matches.len() {
                    let start = i.saturating_sub(4);
                    let slice = &matches[start..=i];
                    let avg = slice.iter().map(|m| f32::from(m.placement)).sum::<f32>()
                        / slice.len() as f32;
                    vals.push(avg);
                }
                (
                    vals,
                    even_place,
                    1.0,
                    max_place,
                    true,
                    format!("{even_place:.1} even"),
                )
            }
            Metric::Top4 => {
                let mut vals = Vec::with_capacity(matches.len());
                for i in 0..matches.len() {
                    let start = i.saturating_sub(7);
                    let slice = &matches[start..=i];
                    let hits = slice.iter().filter(|m| is_top_half(m)).count();
                    vals.push(hits as f32 * 100.0 / slice.len() as f32);
                }
                (vals, 50.0, 0.0, 100.0, false, "50% even".to_owned())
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
        let n = values.len();
        let map_x =
            |idx: usize| -> f32 { plot.left() + (idx as f32 / (n - 1) as f32) * plot.width() };

        let y_base = map_y(baseline);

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
            let tick_text = match self.metric {
                Metric::Mmr => format!("{:.0}", val),
                Metric::Placement => format!("{val:.1}"),
                Metric::Top4 => format!("{val:.0}%"),
            };
            painter.text(
                Pos2::new(plot.left() - 8.0, y),
                Align2::RIGHT_CENTER,
                tick_text,
                mono(10.5),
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
            mono(10.0),
            pal.text_muted,
        );

        let pts: Vec<Pos2> = (0..n)
            .map(|i| Pos2::new(map_x(i), map_y(values[i])))
            .collect();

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

        let mut line_segments: Vec<(Pos2, Pos2, Color32)> = Vec::with_capacity(n + 8);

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

        // Patch & mechanic boundary markers when viewing Season / 30d / All
        if self.range != TimeRange::Patch {
            for idx in 1..matches.len() {
                let prev = matches[idx - 1];
                let curr = matches[idx];
                if prev.hs_build != curr.hs_build || prev.active_mechanic != curr.active_mechanic {
                    let bx = ((pts[idx - 1].x + pts[idx].x) * 0.5).floor() + 0.5;
                    dashed_line(
                        painter,
                        Pos2::new(bx, plot.top()),
                        Pos2::new(bx, plot.bottom()),
                        3.0,
                        4.0,
                        Stroke::new(1.0, pal.gap_hairline),
                    );
                    let boundary_label = if curr.active_mechanic.is_empty() {
                        curr.season_tag.clone()
                    } else {
                        let mut chars = curr.active_mechanic.chars();
                        let mech = match chars.next() {
                            Some(first) => {
                                format!("{}{}", first.to_uppercase(), chars.as_str())
                            }
                            None => String::new(),
                        };
                        format!("{} · {mech}", curr.season_tag)
                    };
                    painter.text(
                        Pos2::new(bx + 6.0, plot.top() + 2.0),
                        Align2::LEFT_TOP,
                        boundary_label,
                        mono(10.0),
                        pal.text_muted,
                    );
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
        let x_tick_count = 6.min(n);
        for k in 0..x_tick_count {
            let idx = if x_tick_count == 1 {
                0
            } else {
                (k * (n - 1)) / (x_tick_count - 1)
            };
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
                &matches[idx].date_label,
                mono(10.5),
                pal.text_muted,
            );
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
            let m = matches[nearest];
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

            let box_w = 186.0;
            let box_h = 66.0;
            let mut bx = pt.x + 12.0;
            if bx + box_w > plot.right() {
                bx = pt.x - box_w - 12.0;
            }
            bx = bx.clamp(plot.left(), (plot.right() - box_w).max(plot.left()));
            let by =
                (pt.y - box_h * 0.5).clamp(plot.top(), (plot.bottom() - box_h).max(plot.top()));
            let card = Rect::from_min_size(Pos2::new(bx, by), Vec2::new(box_w, box_h));

            painter.rect(
                card,
                CornerRadius::ZERO,
                pal.bg,
                Stroke::new(1.0, pal.hairline),
                StrokeKind::Inside,
            );
            painter.text(
                Pos2::new(card.left() + 8.0, card.top() + 8.0),
                Align2::LEFT_TOP,
                &m.timestamp_label,
                mono(10.5),
                pal.text_muted,
            );
            painter.text(
                Pos2::new(card.right() - 8.0, card.top() + 8.0),
                Align2::RIGHT_TOP,
                format!("#{}", m.placement),
                mono(11.0),
                if is_top_half(m) {
                    pal.semantic_win
                } else {
                    pal.semantic_loss
                },
            );
            painter.text(
                Pos2::new(card.left() + 8.0, card.top() + 25.0),
                Align2::LEFT_TOP,
                &m.hero,
                sans(12.0),
                pal.text_primary,
            );
            let delta_color = if m.mmr_delta >= 0 {
                pal.accent_coral
            } else {
                pal.semantic_loss
            };
            painter.text(
                Pos2::new(card.left() + 8.0, card.top() + 44.0),
                Align2::LEFT_TOP,
                format!("{} · {}", m.tribe.label(), format_commas(m.mmr_after)),
                mono(11.0),
                pal.text_secondary,
            );
            painter.text(
                Pos2::new(card.right() - 8.0, card.top() + 44.0),
                Align2::RIGHT_TOP,
                format!("{:+}", m.mmr_delta),
                mono(11.0),
                delta_color,
            );
        }
    }
}

fn is_top_half(m: &FixtureMatch) -> bool {
    match m.mode {
        GameMode::Solo => m.placement <= 4,
        GameMode::Duos => m.placement <= 2,
    }
}

fn compute_kpis(matches: &[&FixtureMatch]) -> (f32, i32, i32, f32, i32) {
    if matches.is_empty() {
        return (0.0, BASELINE_MMR, 0, 0.0, BASELINE_MMR);
    }
    let top4 = matches.iter().filter(|m| is_top_half(m)).count();
    let top4_rate = top4 as f32 * 100.0 / matches.len() as f32;
    let avg_place =
        matches.iter().map(|m| f32::from(m.placement)).sum::<f32>() / matches.len() as f32;
    let start_mmr = matches
        .first()
        .map_or(BASELINE_MMR, |m| m.mmr_after - m.mmr_delta);
    let current_mmr = matches.last().map_or(BASELINE_MMR, |m| m.mmr_after);
    let delta = current_mmr - start_mmr;
    (top4_rate, current_mmr, delta, avg_place, start_mmr)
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
