use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Pos2, Rect,
    Response, Sense, Shadow, Stroke, StrokeKind, TextStyle, Vec2, Visuals,
};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeMode {
    Dark,
    Light,
}

impl ThemeMode {
    pub fn toggle(self) -> Self {
        match self {
            Self::Dark => Self::Light,
            Self::Light => Self::Dark,
        }
    }

    pub fn palette(self) -> Palette {
        match self {
            Self::Dark => Palette::dark(),
            Self::Light => Palette::light(),
        }
    }
}

#[derive(Clone, Copy)]
pub struct Palette {
    pub bg: Color32,
    pub surface: Color32,
    pub hairline: Color32,
    pub row_hairline: Color32,
    pub sub_row_hairline: Color32,
    pub grid_dash: Color32,
    pub hover_bg: Color32,
    pub gap_hairline: Color32,
    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub text_muted: Color32,
    pub accent_coral: Color32,
    pub semantic_win: Color32,
    pub semantic_warn: Color32,
    pub semantic_loss: Color32,
    pub coral_fill: Color32,
    pub below_fill: Color32,
    pub bar_loss_fill: Color32,
    pub bar_loss_soft_fill: Color32,
    pub bar_loss_text: Color32,
    pub bar_tie_fill: Color32,
    pub bar_tie_text: Color32,
    pub bar_win_fill: Color32,
    pub bar_lethal_fill: Color32,
    pub bar_win_text: Color32,
}

impl Palette {
    pub fn dark() -> Self {
        Self {
            bg: Color32::BLACK,
            surface: Color32::from_rgb(0x0A, 0x0A, 0x0A),
            hairline: Color32::from_rgb(0x20, 0x20, 0x20),
            row_hairline: Color32::from_rgb(0x1A, 0x1A, 0x1A),
            sub_row_hairline: Color32::from_rgb(0x14, 0x14, 0x14),
            grid_dash: Color32::from_rgb(0x1E, 0x1E, 0x1E),
            hover_bg: Color32::from_rgb(0x0D, 0x0D, 0x0D),
            gap_hairline: Color32::from_rgb(0x2A, 0x2A, 0x2A),
            text_primary: Color32::WHITE,
            text_secondary: Color32::from_rgb(0x88, 0x88, 0x88),
            text_muted: Color32::from_rgb(0x4A, 0x4A, 0x4A),
            accent_coral: Color32::from_rgb(0xE0, 0x8E, 0x79),
            semantic_win: Color32::from_rgb(0x4E, 0xA8, 0x6A),
            semantic_warn: Color32::from_rgb(0xD9, 0x9B, 0x26),
            semantic_loss: Color32::from_rgb(0xC8, 0x4B, 0x4B),
            coral_fill: Color32::from_rgba_unmultiplied(0xE0, 0x8E, 0x79, 28),
            below_fill: Color32::from_rgba_unmultiplied(0xFF, 0xFF, 0xFF, 16),
            bar_loss_fill: Color32::from_rgb(0xC8, 0x4B, 0x4B),
            bar_loss_soft_fill: Color32::from_rgb(0x82, 0x33, 0x33),
            bar_loss_text: Color32::BLACK,
            bar_tie_fill: Color32::from_rgb(0x4A, 0x4A, 0x4A),
            bar_tie_text: Color32::BLACK,
            bar_win_fill: Color32::from_rgb(0x4E, 0xA8, 0x6A),
            bar_lethal_fill: Color32::from_rgb(0xE0, 0x8E, 0x79),
            bar_win_text: Color32::BLACK,
        }
    }

    /// Warm Editorial Paper (`#F6F4EF`) light theme with high-contrast deepened inks
    /// and soft tinted damage-bar fills.
    pub fn light() -> Self {
        Self {
            bg: Color32::from_rgb(0xF6, 0xF4, 0xEF),
            surface: Color32::from_rgb(0xEC, 0xE8, 0xDF),
            hairline: Color32::from_rgb(0xD8, 0xD3, 0xC8),
            row_hairline: Color32::from_rgb(0xE2, 0xDD, 0xD3),
            sub_row_hairline: Color32::from_rgb(0xE8, 0xE3, 0xD9),
            grid_dash: Color32::from_rgb(0xDF, 0xD9, 0xCE),
            hover_bg: Color32::from_rgb(0xEC, 0xE8, 0xDF),
            gap_hairline: Color32::from_rgb(0xC4, 0xBE, 0xB1),
            text_primary: Color32::from_rgb(0x16, 0x15, 0x13),
            text_secondary: Color32::from_rgb(0x5C, 0x58, 0x52),
            text_muted: Color32::from_rgb(0x85, 0x7F, 0x76),
            accent_coral: Color32::from_rgb(0xBD, 0x4B, 0x2E),
            semantic_win: Color32::from_rgb(0x1E, 0x7A, 0x46),
            semantic_warn: Color32::from_rgb(0x9A, 0x67, 0x00),
            semantic_loss: Color32::from_rgb(0xB5, 0x31, 0x31),
            coral_fill: Color32::from_rgba_unmultiplied(0xBD, 0x4B, 0x2E, 36),
            below_fill: Color32::from_rgba_unmultiplied(0x16, 0x15, 0x13, 18),
            bar_loss_fill: Color32::from_rgb(0xE5, 0xB8, 0xB2),
            bar_loss_soft_fill: Color32::from_rgb(0xF0, 0xCF, 0xCB),
            bar_loss_text: Color32::from_rgb(0x7A, 0x1F, 0x1F),
            bar_tie_fill: Color32::from_rgb(0xE2, 0xDE, 0xD5),
            bar_tie_text: Color32::from_rgb(0x4A, 0x47, 0x41),
            bar_win_fill: Color32::from_rgb(0xCD, 0xE6, 0xD6),
            bar_lethal_fill: Color32::from_rgb(0xB4, 0xDB, 0xC3),
            bar_win_text: Color32::from_rgb(0x14, 0x52, 0x30),
        }
    }

    pub fn of(ctx: &egui::Context) -> Self {
        if ctx.style().visuals.dark_mode {
            Self::dark()
        } else {
            Self::light()
        }
    }
}

// Keep static constants for token card rendering (which is always Hearthstone dark-framed)
pub const BG_BLACK: Color32 = Color32::BLACK;
pub const ACCENT_CORAL: Color32 = Color32::from_rgb(0xE0, 0x8E, 0x79);

const BELWE_FONT: &[u8] = include_bytes!("../../assets/fonts/belwe-extrabold.ttf");
const ALEGREYA_FONT: &[u8] = include_bytes!("../../assets/fonts/alegreya-black.ttf");
const ROBOTO_COND_REG: &[u8] = include_bytes!("../../assets/fonts/roboto-condensed-regular.ttf");
const ROBOTO_COND_BOLD: &[u8] = include_bytes!("../../assets/fonts/roboto-condensed-bold.ttf");

pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();

    #[cfg(windows)]
    {
        let system_fonts = [
            (
                "segoe_ui",
                r"C:\Windows\Fonts\segoeui.ttf",
                FontFamily::Proportional,
                true,
            ),
            (
                "consolas",
                r"C:\Windows\Fonts\consola.ttf",
                FontFamily::Monospace,
                true,
            ),
            (
                "arial_fallback",
                r"C:\Windows\Fonts\arial.ttf",
                FontFamily::Proportional,
                false,
            ),
        ];
        for (name, path, family, front) in system_fonts {
            if let Ok(bytes) = std::fs::read(path) {
                fonts
                    .font_data
                    .insert(name.to_owned(), Arc::new(FontData::from_owned(bytes)));
                if let Some(list) = fonts.families.get_mut(&family) {
                    if front {
                        list.insert(0, name.to_owned());
                    } else {
                        list.push(name.to_owned());
                    }
                }
            }
        }
    }

    fonts.font_data.insert(
        "hs_belwe".to_owned(),
        Arc::new(FontData::from_static(BELWE_FONT)),
    );
    fonts.font_data.insert(
        "hs_alegreya".to_owned(),
        Arc::new(FontData::from_static(ALEGREYA_FONT)),
    );
    fonts.font_data.insert(
        "hs_roboto_reg".to_owned(),
        Arc::new(FontData::from_static(ROBOTO_COND_REG)),
    );
    fonts.font_data.insert(
        "hs_roboto_bold".to_owned(),
        Arc::new(FontData::from_static(ROBOTO_COND_BOLD)),
    );
    fonts.families.insert(
        FontFamily::Name("hs_title".into()),
        vec!["hs_belwe".to_owned(), "hs_alegreya".to_owned()],
    );
    fonts.families.insert(
        FontFamily::Name("hs_rules".into()),
        vec!["hs_roboto_reg".to_owned()],
    );
    fonts.families.insert(
        FontFamily::Name("hs_rules_bold".into()),
        vec!["hs_roboto_bold".to_owned()],
    );

    ctx.set_fonts(fonts);
}

pub fn hs_title(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("hs_title".into()))
}

pub fn hs_rules(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("hs_rules".into()))
}

pub fn hs_rules_bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("hs_rules_bold".into()))
}

pub fn apply_slopalytics_theme(ctx: &egui::Context, mode: ThemeMode) {
    install_fonts(ctx);
    apply_visuals(ctx, mode);
}

pub fn apply_visuals(ctx: &egui::Context, mode: ThemeMode) {
    let p = mode.palette();
    let mut visuals = match mode {
        ThemeMode::Dark => Visuals::dark(),
        ThemeMode::Light => Visuals::light(),
    };
    visuals.dark_mode = mode == ThemeMode::Dark;
    visuals.panel_fill = p.bg;
    visuals.window_fill = p.bg;
    visuals.extreme_bg_color = p.surface;
    visuals.faint_bg_color = p.surface;
    visuals.code_bg_color = p.surface;
    visuals.window_shadow = Shadow::NONE;
    visuals.popup_shadow = Shadow::NONE;
    visuals.window_corner_radius = CornerRadius::ZERO;
    visuals.menu_corner_radius = CornerRadius::ZERO;
    visuals.window_stroke = Stroke::new(1.0, p.hairline);
    visuals.override_text_color = Some(p.text_primary);
    visuals.hyperlink_color = p.text_primary;
    visuals.warn_fg_color = p.semantic_warn;
    visuals.error_fg_color = p.semantic_loss;
    visuals.selection.bg_fill = if mode == ThemeMode::Dark {
        Color32::from_rgb(0x28, 0x20, 0x1D)
    } else {
        Color32::from_rgb(0xF0, 0xDF, 0xD8)
    };
    visuals.selection.stroke = Stroke::new(1.0, p.accent_coral);

    let flat_widget = |stroke: Stroke, fg: Stroke, fill: Color32| egui::style::WidgetVisuals {
        bg_fill: fill,
        weak_bg_fill: fill,
        bg_stroke: stroke,
        corner_radius: CornerRadius::ZERO,
        fg_stroke: fg,
        expansion: 0.0,
    };

    visuals.widgets.noninteractive = flat_widget(
        Stroke::new(1.0, p.hairline),
        Stroke::new(1.0, p.text_primary),
        p.bg,
    );
    visuals.widgets.inactive = flat_widget(
        Stroke::new(1.0, p.hairline),
        Stroke::new(1.0, p.text_secondary),
        p.surface,
    );
    visuals.widgets.hovered = flat_widget(
        Stroke::new(1.0, p.text_muted),
        Stroke::new(1.0, p.text_primary),
        p.hover_bg,
    );
    visuals.widgets.active = flat_widget(
        Stroke::new(1.0, p.text_primary),
        Stroke::new(1.0, p.text_primary),
        p.hover_bg,
    );
    visuals.widgets.open = flat_widget(
        Stroke::new(1.0, p.text_muted),
        Stroke::new(1.0, p.text_primary),
        p.surface,
    );

    ctx.set_visuals(visuals);

    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = Vec2::new(8.0, 6.0);
    style.spacing.window_margin = Margin::same(0);
    style.spacing.button_padding = Vec2::new(6.0, 3.0);
    style.spacing.scroll = egui::style::ScrollStyle {
        bar_width: 4.0,
        floating: true,
        ..egui::style::ScrollStyle::thin()
    };
    style.interaction.tooltip_delay = 0.08;
    style
        .text_styles
        .insert(TextStyle::Body, FontId::new(13.0, FontFamily::Proportional));
    style.text_styles.insert(
        TextStyle::Small,
        FontId::new(11.5, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Monospace,
        FontId::new(12.5, FontFamily::Monospace),
    );
    style.text_styles.insert(
        TextStyle::Heading,
        FontId::new(17.0, FontFamily::Proportional),
    );
    ctx.set_style(style);
}

pub fn mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Monospace)
}

pub fn sans(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

/// Plain text link with a crisp 1px primary-ink bottom underline when active.
pub fn nav_link(ui: &mut egui::Ui, label: &str, active: bool, font: FontId) -> Response {
    let pal = Palette::of(ui.ctx());
    let color = if active {
        pal.text_primary
    } else {
        pal.text_secondary
    };
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font.clone(), color);
    let desired = Vec2::new(galley.size().x, galley.size().y + 5.0);
    let (rect, response) = ui.allocate_exact_size(desired, Sense::click());
    if ui.is_rect_visible(rect) {
        let hovered = response.hovered();
        let draw_color = if active || hovered {
            pal.text_primary
        } else {
            pal.text_secondary
        };
        let galley = ui
            .painter()
            .layout_no_wrap(label.to_owned(), font, draw_color);
        let text_pos = Pos2::new(rect.left(), rect.top() + 1.0);
        ui.painter().galley(text_pos, galley, draw_color);
        if active {
            let y = (rect.bottom() - 0.5).floor() + 0.5;
            ui.painter().line_segment(
                [Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)],
                Stroke::new(1.0, pal.text_primary),
            );
        }
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Plain inline text action.
pub fn text_action(ui: &mut egui::Ui, label: &str, color: Color32, font: FontId) -> Response {
    let pal = Palette::of(ui.ctx());
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font.clone(), color);
    let (rect, response) = ui.allocate_exact_size(galley.size(), Sense::click());
    if ui.is_rect_visible(rect) {
        let draw_color = if response.hovered() {
            pal.text_primary
        } else {
            color
        };
        let galley = ui
            .painter()
            .layout_no_wrap(label.to_owned(), font, draw_color);
        ui.painter().galley(rect.min, galley, draw_color);
        if response.hovered() {
            let y = (rect.bottom() - 0.5).floor() + 0.5;
            ui.painter().line_segment(
                [Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)],
                Stroke::new(1.0, pal.text_muted),
            );
        }
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Minimal flat hairline action button (sharp 0-radius 1px border, zero fill chrome).
pub fn hairline_action(ui: &mut egui::Ui, label: &str, accent: bool, enabled: bool) -> Response {
    let pal = Palette::of(ui.ctx());
    let font = mono(12.0);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font.clone(), pal.text_primary);
    let size = Vec2::new(galley.size().x + 16.0, 24.0);
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(size, sense);
    if ui.is_rect_visible(rect) {
        let (border, fg) = if !enabled {
            (pal.hairline, pal.text_muted)
        } else if accent {
            if response.hovered() {
                (pal.accent_coral, pal.text_primary)
            } else {
                (pal.accent_coral, pal.accent_coral)
            }
        } else if response.hovered() {
            (pal.text_primary, pal.text_primary)
        } else {
            (pal.text_muted, pal.text_primary)
        };
        let fill = if enabled && response.hovered() {
            pal.hover_bg
        } else {
            pal.bg
        };
        ui.painter().rect(
            rect,
            CornerRadius::ZERO,
            fill,
            Stroke::new(1.0, border),
            StrokeKind::Inside,
        );
        let galley = ui.painter().layout_no_wrap(label.to_owned(), font, fg);
        let pos = rect.center() - galley.size() * 0.5;
        ui.painter().galley(pos, galley, fg);
    }
    if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

/// Crisp 1px square checkbox with optional right-aligned muted count.
pub fn square_checkbox(
    ui: &mut egui::Ui,
    checked: &mut bool,
    label: &str,
    right_text: Option<&str>,
) -> bool {
    let pal = Palette::of(ui.ctx());
    let desired = Vec2::new(ui.available_width().max(120.0), 21.0);
    let (rect, response) = ui.allocate_exact_size(desired, Sense::click());
    let mut changed = false;
    if response.clicked() {
        *checked = !*checked;
        changed = true;
    }
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let box_size = 11.0;
        let box_rect = Rect::from_min_size(
            Pos2::new(rect.left(), rect.center().y - box_size * 0.5),
            Vec2::splat(box_size),
        );
        let border = if *checked || response.hovered() {
            pal.text_primary
        } else {
            pal.text_muted
        };
        painter.rect(
            box_rect,
            CornerRadius::ZERO,
            pal.bg,
            Stroke::new(1.0, border),
            StrokeKind::Inside,
        );
        if *checked {
            painter.rect_filled(box_rect.shrink(3.0), CornerRadius::ZERO, pal.text_primary);
        }
        let text_color = if *checked || response.hovered() {
            pal.text_primary
        } else {
            pal.text_secondary
        };
        painter.text(
            Pos2::new(box_rect.right() + 8.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            label,
            sans(12.5),
            text_color,
        );
        if let Some(count) = right_text {
            painter.text(
                Pos2::new(rect.right(), rect.center().y),
                egui::Align2::RIGHT_CENTER,
                count,
                mono(11.0),
                pal.text_muted,
            );
        }
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand);
    changed
}

/// Crisp 1px horizontal hairline divider.
pub fn h_hairline(ui: &mut egui::Ui, color: Color32) {
    let width = ui.available_width().max(1.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 1.0), Sense::hover());
    if ui.is_rect_visible(rect) {
        let y = rect.top().floor() + 0.5;
        ui.painter().line_segment(
            [Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)],
            Stroke::new(1.0, color),
        );
    }
}

/// Draw a dashed line segment on a painter.
pub fn dashed_line(painter: &egui::Painter, a: Pos2, b: Pos2, dash: f32, gap: f32, stroke: Stroke) {
    let delta = b - a;
    let total = delta.length();
    if total <= 0.5 {
        return;
    }
    let dir = delta / total;
    let mut dist = 0.0;
    while dist < total {
        let end = (dist + dash).min(total);
        painter.line_segment([a + dir * dist, a + dir * end], stroke);
        dist += dash + gap;
    }
}

/// Exact Lucide `sun` and `moon` icons extracted from `slopalytics.com` (24x24 viewBox rendered at 16px).
/// Shows Sun in Dark Mode ("Switch to light mode") and Moon in Light Mode ("Switch to dark mode").
pub fn theme_icon_button(ui: &mut egui::Ui, mode: ThemeMode) -> Response {
    let pal = Palette::of(ui.ctx());
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        if response.hovered() {
            p.rect_filled(rect, CornerRadius::ZERO, pal.hover_bg);
        }
        let color = if response.hovered() {
            pal.text_primary
        } else {
            pal.text_secondary
        };
        let icon_size = 16.0_f32;
        let origin = rect.center() - Vec2::splat(icon_size * 0.5);
        let scale = icon_size / 24.0;
        let pt = |x: f32, y: f32| Pos2::new(origin.x + x * scale, origin.y + y * scale);
        let stroke = Stroke::new(1.35, color);

        match mode {
            ThemeMode::Dark => {
                // Exact Slopalytics Lucide Sun: circle(12,12,r=4) + 8 rays
                p.circle_stroke(pt(12.0, 12.0), 4.0 * scale, stroke);
                const RAYS: [((f32, f32), (f32, f32)); 8] = [
                    ((12.0, 2.0), (12.0, 4.0)),
                    ((12.0, 20.0), (12.0, 22.0)),
                    ((4.93, 4.93), (6.34, 6.34)),
                    ((17.66, 17.66), (19.07, 19.07)),
                    ((2.0, 12.0), (4.0, 12.0)),
                    ((20.0, 12.0), (22.0, 12.0)),
                    ((6.34, 17.66), (4.93, 19.07)),
                    ((19.07, 4.93), (17.66, 6.34)),
                ];
                for ((x0, y0), (x1, y1)) in RAYS {
                    p.line_segment([pt(x0, y0), pt(x1, y1)], stroke);
                }
            }
            ThemeMode::Light => {
                // Exact Slopalytics Lucide Moon: M20.985 12.486a9 9 0 1 1-9.473-9.472...
                const MOON_PTS: &[(f32, f32)] = &[
                    (20.99, 12.49),
                    (20.73, 14.19),
                    (20.15, 15.81),
                    (19.27, 17.30),
                    (18.13, 18.59),
                    (16.76, 19.64),
                    (15.22, 20.40),
                    (13.56, 20.86),
                    (11.84, 21.00),
                    (10.13, 20.80),
                    (8.48, 20.28),
                    (6.97, 19.46),
                    (5.64, 18.36),
                    (4.54, 17.03),
                    (3.72, 15.52),
                    (3.20, 13.88),
                    (3.00, 12.16),
                    (3.136, 10.44),
                    (3.59, 8.78),
                    (4.36, 7.24),
                    (5.41, 5.87),
                    (6.70, 4.73),
                    (8.18, 3.85),
                    (9.81, 3.27),
                    (11.51, 3.01),
                    (11.91, 3.82),
                    (11.40, 4.85),
                    (11.09, 5.95),
                    (11.00, 7.10),
                    (11.13, 8.24),
                    (11.48, 9.34),
                    (12.03, 10.35),
                    (12.76, 11.24),
                    (13.65, 11.97),
                    (14.66, 12.52),
                    (15.75, 12.87),
                    (16.90, 13.00),
                    (18.04, 12.91),
                    (19.15, 12.60),
                    (20.18, 12.09),
                ];
                let pts: Vec<Pos2> = MOON_PTS.iter().map(|&(x, y)| pt(x, y)).collect();
                p.add(egui::Shape::closed_line(pts, stroke));
            }
        }
    }
    let tip = match mode {
        ThemeMode::Dark => "Switch to light mode",
        ThemeMode::Light => "Switch to dark mode",
    };
    response
        .on_hover_text(tip)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
}
