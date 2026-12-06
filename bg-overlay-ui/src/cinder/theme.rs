pub use super::config::ThemeMode;
use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, IconData, Id,
    Margin, Pos2, Rect, Response, Sense, Shadow, Shape, Stroke, StrokeKind, TextStyle, Vec2,
    Visuals,
};
use std::sync::{Arc, OnceLock};

pub const PAGE_PAD_X: i8 = 24;
pub const PAGE_PAD_Y: i8 = 16;
pub const TITLEBAR_HEIGHT: f32 = 36.0;

// Typography scale aligned with https://t3.codes/download
pub const TYPE_EYEBROW: f32 = 11.0;
pub const TYPE_BODY: f32 = 13.0;
pub const TYPE_CONTROL: f32 = 14.0;
pub const TYPE_CARD: f32 = 15.0;
pub const TYPE_BRAND: f32 = 16.0;
pub const TYPE_SECTION: f32 = 17.5;
pub const TYPE_TITLE: f32 = 28.0;
pub const TYPE_KPI: f32 = 32.0;
#[allow(dead_code)]
pub const TYPE_DISPLAY: f32 = 36.0;

impl ThemeMode {
    pub fn palette(self) -> Palette {
        match self {
            Self::Dark => Palette::dark(),
            Self::Light => Palette::light(),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub bg: Color32,
    pub surface: Color32,
    #[allow(dead_code)]
    pub tabletop_bg: Color32,
    pub dock_bg: Color32,
    pub tonal_fill: Color32,
    pub tonal_hover: Color32,
    pub socket_fill: Color32,
    pub socket_stroke: Color32,
    pub hairline: Color32,
    pub row_hairline: Color32,
    #[allow(dead_code)]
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
    pub hero_win: Color32,
    #[allow(dead_code)]
    pub hero_tie: Color32,
    pub hero_loss: Color32,
    pub gold_accent: Color32,
    pub gold_fill: Color32,
    pub coral_fill: Color32,
    pub below_fill: Color32,
    #[allow(dead_code)]
    pub bar_loss_fill: Color32,
    #[allow(dead_code)]
    pub bar_loss_soft_fill: Color32,
    #[allow(dead_code)]
    pub bar_loss_text: Color32,
    #[allow(dead_code)]
    pub bar_tie_fill: Color32,
    #[allow(dead_code)]
    pub bar_tie_text: Color32,
    #[allow(dead_code)]
    pub bar_win_fill: Color32,
    #[allow(dead_code)]
    pub bar_lethal_fill: Color32,
    #[allow(dead_code)]
    pub bar_win_text: Color32,
}

impl Palette {
    pub fn is_dark(&self) -> bool {
        self.bg == Color32::BLACK
    }

    /// OLED Pure Black (`#000000`) dark palette.
    pub fn dark() -> Self {
        Self {
            bg: Color32::BLACK,
            surface: Color32::from_rgb(0x0A, 0x0A, 0x0A),
            tabletop_bg: Color32::from_rgb(0x0A, 0x0A, 0x0A),
            dock_bg: Color32::from_rgb(0x11, 0x11, 0x11),
            tonal_fill: Color32::from_rgb(0x1A, 0x1A, 0x1A),
            tonal_hover: Color32::from_rgb(0x24, 0x24, 0x24),
            socket_fill: Color32::from_rgba_unmultiplied(255, 255, 255, 10),
            socket_stroke: Color32::from_rgba_unmultiplied(255, 255, 255, 22),
            hairline: Color32::from_rgb(0x28, 0x28, 0x28),
            row_hairline: Color32::from_rgb(0x1A, 0x1A, 0x1A),
            sub_row_hairline: Color32::from_rgb(0x14, 0x14, 0x14),
            grid_dash: Color32::from_rgb(0x1E, 0x1E, 0x1E),
            hover_bg: Color32::from_rgb(0x14, 0x14, 0x14),
            gap_hairline: Color32::from_rgb(0x2A, 0x2A, 0x2A),
            text_primary: Color32::WHITE,
            text_secondary: Color32::from_rgb(0x88, 0x88, 0x88),
            text_muted: Color32::from_rgb(0x7A, 0x7A, 0x7A),
            accent_coral: Color32::from_rgb(0xE0, 0x8E, 0x79),
            semantic_win: Color32::from_rgb(0x4E, 0xA8, 0x6A),
            semantic_warn: Color32::from_rgb(0xD9, 0x9B, 0x26),
            semantic_loss: Color32::from_rgb(0xC8, 0x4B, 0x4B),
            hero_win: Color32::from_rgb(0x6B, 0xBF, 0x73),
            hero_tie: Color32::from_rgb(0xD0, 0xD4, 0xD9),
            hero_loss: Color32::from_rgb(0xE0, 0x6C, 0x6C),
            gold_accent: Color32::from_rgb(0xE2, 0xB7, 0x4B),
            gold_fill: Color32::from_rgba_unmultiplied(0xE2, 0xB7, 0x4B, 32),
            coral_fill: Color32::from_rgba_unmultiplied(0xE0, 0x8E, 0x79, 28),
            below_fill: Color32::from_rgba_unmultiplied(0xFF, 0xFF, 0xFF, 16),
            bar_loss_fill: Color32::from_rgb(0xD9, 0x53, 0x53),
            bar_loss_soft_fill: Color32::from_rgb(0xA8, 0x43, 0x43),
            bar_loss_text: Color32::WHITE,
            bar_tie_fill: Color32::from_rgb(0x34, 0x38, 0x3F),
            bar_tie_text: Color32::from_rgb(0xE0, 0xE3, 0xE8),
            bar_win_fill: Color32::from_rgb(0x3F, 0x8A, 0x52),
            bar_lethal_fill: Color32::from_rgb(0x52, 0xAD, 0x69),
            bar_win_text: Color32::WHITE,
        }
    }

    /// Warm Editorial Paper (`#F6F4EF`) light palette.
    pub fn light() -> Self {
        Self {
            bg: Color32::from_rgb(0xF6, 0xF4, 0xEF),
            surface: Color32::from_rgb(0xEC, 0xE8, 0xDF),
            tabletop_bg: Color32::from_rgb(0xED, 0xEA, 0xE1),
            dock_bg: Color32::from_rgb(0xEF, 0xEC, 0xE4),
            tonal_fill: Color32::from_rgb(0xEA, 0xE6, 0xDC),
            tonal_hover: Color32::from_rgb(0xDF, 0xDA, 0xD0),
            socket_fill: Color32::from_rgba_unmultiplied(0, 0, 0, 13),
            socket_stroke: Color32::from_rgba_unmultiplied(0, 0, 0, 28),
            hairline: Color32::from_rgb(0xCE, 0xC8, 0xBC),
            row_hairline: Color32::from_rgb(0xE2, 0xDD, 0xD3),
            sub_row_hairline: Color32::from_rgb(0xE8, 0xE3, 0xD9),
            grid_dash: Color32::from_rgb(0xDF, 0xD9, 0xCE),
            hover_bg: Color32::from_rgb(0xE8, 0xE3, 0xD9),
            gap_hairline: Color32::from_rgb(0xC4, 0xBE, 0xB1),
            text_primary: Color32::from_rgb(0x16, 0x15, 0x13),
            text_secondary: Color32::from_rgb(0x5C, 0x58, 0x52),
            text_muted: Color32::from_rgb(0x66, 0x61, 0x5A),
            accent_coral: Color32::from_rgb(0xBD, 0x4B, 0x2E),
            semantic_win: Color32::from_rgb(0x1E, 0x7A, 0x46),
            semantic_warn: Color32::from_rgb(0x9A, 0x67, 0x00),
            semantic_loss: Color32::from_rgb(0xB5, 0x31, 0x31),
            hero_win: Color32::from_rgb(0x2E, 0x7D, 0x32),
            hero_tie: Color32::from_rgb(0x55, 0x55, 0x55),
            hero_loss: Color32::from_rgb(0xC6, 0x28, 0x28),
            gold_accent: Color32::from_rgb(0x9A, 0x67, 0x00),
            gold_fill: Color32::from_rgba_unmultiplied(0x9A, 0x67, 0x00, 26),
            coral_fill: Color32::from_rgba_unmultiplied(0xBD, 0x4B, 0x2E, 36),
            below_fill: Color32::from_rgba_unmultiplied(0x16, 0x15, 0x13, 18),
            bar_loss_fill: Color32::from_rgb(0xD9, 0x53, 0x53),
            bar_loss_soft_fill: Color32::from_rgb(0xA8, 0x43, 0x43),
            bar_loss_text: Color32::WHITE,
            bar_tie_fill: Color32::from_rgb(0xCF, 0xCB, 0xC2),
            bar_tie_text: Color32::from_rgb(0x2B, 0x29, 0x25),
            bar_win_fill: Color32::from_rgb(0x3F, 0x8A, 0x52),
            bar_lethal_fill: Color32::from_rgb(0x52, 0xAD, 0x69),
            bar_win_text: Color32::WHITE,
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

pub const BG_BLACK: Color32 = Color32::BLACK;
pub const ACCENT_CORAL: Color32 = Color32::from_rgb(0xE0, 0x8E, 0x79);

const BELWE_FONT: &[u8] = include_bytes!("../../assets/fonts/belwe-extrabold.ttf");
const ALEGREYA_FONT: &[u8] = include_bytes!("../../assets/fonts/alegreya-black.ttf");
const ROBOTO_COND_REG: &[u8] = include_bytes!("../../assets/fonts/roboto-condensed-regular.ttf");
const ROBOTO_COND_BOLD: &[u8] = include_bytes!("../../assets/fonts/roboto-condensed-bold.ttf");

pub fn setup_fonts(ctx: &egui::Context) {
    let key = Id::new("cinder_fonts_installed");
    if ctx.data(|d| d.get_temp::<bool>(key)).unwrap_or(false) {
        return;
    }

    let mut fonts = FontDefinitions::default();

    #[cfg(windows)]
    {
        let system_fonts = [
            (
                "segoe_ui_bold",
                r"C:\Windows\Fonts\segoeuib.ttf",
                FontFamily::Name("ui_bold".into()),
                true,
            ),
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
        ];
        for (name, path, family, front) in system_fonts {
            if let Ok(bytes) = std::fs::read(path) {
                fonts
                    .font_data
                    .insert(name.to_owned(), Arc::new(FontData::from_owned(bytes)));
                let list = fonts.families.entry(family).or_default();
                if front {
                    list.insert(0, name.to_owned());
                } else {
                    list.push(name.to_owned());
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
    fonts
        .families
        .entry(FontFamily::Name("ui_bold".into()))
        .or_default()
        .push("hs_roboto_bold".to_owned());
    fonts.families.insert(
        FontFamily::Name("hs_title".into()),
        vec![
            "hs_belwe".to_owned(),
            "hs_alegreya".to_owned(),
            #[cfg(windows)]
            "segoe_ui_bold".to_owned(),
        ],
    );
    fonts.families.insert(
        FontFamily::Name("hs_rules".into()),
        vec![
            "hs_roboto_reg".to_owned(),
            #[cfg(windows)]
            "segoe_ui".to_owned(),
        ],
    );
    fonts.families.insert(
        FontFamily::Name("hs_rules_bold".into()),
        vec![
            "hs_roboto_bold".to_owned(),
            #[cfg(windows)]
            "segoe_ui_bold".to_owned(),
        ],
    );

    ctx.set_fonts(fonts);
    ctx.data_mut(|d| d.insert_temp(key, true));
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

pub fn apply_theme(ctx: &egui::Context, mode: ThemeMode) {
    setup_fonts(ctx);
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
    visuals.hyperlink_color = p.accent_coral;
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
        bar_width: 6.0,
        handle_min_length: 24.0,
        floating: true,
        ..egui::style::ScrollStyle::thin()
    };
    style.interaction.tooltip_delay = 0.08;
    style.text_styles.insert(
        TextStyle::Body,
        FontId::new(TYPE_BODY, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Small,
        FontId::new(TYPE_EYEBROW, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Monospace,
        FontId::new(TYPE_BODY, FontFamily::Monospace),
    );
    style.text_styles.insert(
        TextStyle::Heading,
        FontId::new(TYPE_SECTION, FontFamily::Proportional),
    );
    ctx.set_style(style);
}

pub fn mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Monospace)
}

pub fn sans(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

pub fn sans_bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("ui_bold".into()))
}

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
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Button, ui.is_enabled(), active, label)
    });
    if ui.is_rect_visible(rect) {
        let hovered = response.hovered();
        let draw_color = if active || hovered || response.has_focus() {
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
        if response.has_focus() {
            ui.painter().rect_stroke(
                rect.expand(2.0),
                CornerRadius::ZERO,
                Stroke::new(1.0, pal.accent_coral),
                StrokeKind::Outside,
            );
        }
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub fn text_action(ui: &mut egui::Ui, label: &str, color: Color32, font: FontId) -> Response {
    let pal = Palette::of(ui.ctx());
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font.clone(), color);
    let (rect, response) = ui.allocate_exact_size(galley.size(), Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label)
    });
    if ui.is_rect_visible(rect) {
        let draw_color = if response.hovered() || response.has_focus() {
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
        if response.has_focus() {
            ui.painter().rect_stroke(
                rect.expand(2.0),
                CornerRadius::ZERO,
                Stroke::new(1.0, pal.accent_coral),
                StrokeKind::Outside,
            );
        }
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub fn hairline_action(ui: &mut egui::Ui, label: &str, accent: bool, enabled: bool) -> Response {
    let pal = Palette::of(ui.ctx());
    let font = mono(TYPE_BODY);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font.clone(), pal.text_primary);
    let size = Vec2::new(galley.size().x + 16.0, 26.0);
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(size, sense);
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled && ui.is_enabled(), label)
    });
    if ui.is_rect_visible(rect) {
        let (border, fg) = if !enabled {
            (pal.hairline, pal.text_muted)
        } else if accent {
            if response.hovered() || response.has_focus() {
                (pal.accent_coral, pal.text_primary)
            } else {
                (pal.accent_coral, pal.accent_coral)
            }
        } else if response.hovered() || response.has_focus() {
            (pal.text_primary, pal.text_primary)
        } else {
            (pal.text_muted, pal.text_primary)
        };
        let fill = if enabled && (response.hovered() || response.has_focus()) {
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
        if enabled && response.has_focus() {
            ui.painter().rect_stroke(
                rect.expand(1.0),
                CornerRadius::ZERO,
                Stroke::new(1.0, pal.accent_coral),
                StrokeKind::Outside,
            );
        }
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActionIcon {
    SwapOrder,
    Revert,
    TechScan,
    ReplayLoss,
    Library,
    SimRounds,
    KeySwings,
}

fn paint_action_icon(painter: &egui::Painter, rect: Rect, icon: ActionIcon, color: Color32) {
    let stroke = Stroke::new(1.15, color);
    let c = rect.center();
    let r = (rect.width().min(rect.height()) * 0.44).max(3.5);
    match icon {
        ActionIcon::SwapOrder => {
            // Opposing horizontal arrows (reorder)
            let y1 = c.y - r * 0.42;
            let y2 = c.y + r * 0.42;
            painter.line_segment([Pos2::new(c.x - r, y1), Pos2::new(c.x + r, y1)], stroke);
            painter.line_segment(
                [
                    Pos2::new(c.x + r * 0.45, y1 - r * 0.38),
                    Pos2::new(c.x + r, y1),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(c.x + r * 0.45, y1 + r * 0.38),
                    Pos2::new(c.x + r, y1),
                ],
                stroke,
            );
            painter.line_segment([Pos2::new(c.x - r, y2), Pos2::new(c.x + r, y2)], stroke);
            painter.line_segment(
                [
                    Pos2::new(c.x - r * 0.45, y2 - r * 0.38),
                    Pos2::new(c.x - r, y2),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(c.x - r * 0.45, y2 + r * 0.38),
                    Pos2::new(c.x - r, y2),
                ],
                stroke,
            );
        }
        ActionIcon::Revert => {
            // Crisp undo loop + arrowhead
            painter.line_segment(
                [
                    Pos2::new(c.x - r * 0.85, c.y - r * 0.35),
                    Pos2::new(c.x + r * 0.45, c.y - r * 0.35),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(c.x + r * 0.45, c.y - r * 0.35),
                    Pos2::new(c.x + r * 0.85, c.y + r * 0.1),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(c.x + r * 0.85, c.y + r * 0.1),
                    Pos2::new(c.x + r * 0.45, c.y + r * 0.55),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(c.x + r * 0.45, c.y + r * 0.55),
                    Pos2::new(c.x - r * 0.45, c.y + r * 0.55),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(c.x - r * 0.45, c.y - r * 0.75),
                    Pos2::new(c.x - r * 0.85, c.y - r * 0.35),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(c.x - r * 0.45, c.y + r * 0.05),
                    Pos2::new(c.x - r * 0.85, c.y - r * 0.35),
                ],
                stroke,
            );
        }
        ActionIcon::TechScan => {
            // Sharp 4-point spark / tech diamond
            let pts = vec![
                Pos2::new(c.x, c.y - r),
                Pos2::new(c.x + r * 0.32, c.y - r * 0.32),
                Pos2::new(c.x + r, c.y),
                Pos2::new(c.x + r * 0.32, c.y + r * 0.32),
                Pos2::new(c.x, c.y + r),
                Pos2::new(c.x - r * 0.32, c.y + r * 0.32),
                Pos2::new(c.x - r, c.y),
                Pos2::new(c.x - r * 0.32, c.y - r * 0.32),
            ];
            painter.add(egui::Shape::closed_line(pts, stroke));
        }
        ActionIcon::ReplayLoss => {
            // Triangle play glyph
            let pts = vec![
                Pos2::new(c.x - r * 0.65, c.y - r * 0.85),
                Pos2::new(c.x + r * 0.85, c.y),
                Pos2::new(c.x - r * 0.65, c.y + r * 0.85),
            ];
            painter.add(egui::Shape::closed_line(pts, stroke));
        }
        ActionIcon::Library => {
            // Twin catalog bars / cards grid
            let r1 = Rect::from_min_max(
                Pos2::new(c.x - r * 0.85, c.y - r * 0.8),
                Pos2::new(c.x - r * 0.15, c.y + r * 0.8),
            );
            let r2 = Rect::from_min_max(
                Pos2::new(c.x + r * 0.15, c.y - r * 0.8),
                Pos2::new(c.x + r * 0.85, c.y + r * 0.8),
            );
            painter.rect_stroke(r1, CornerRadius::ZERO, stroke, StrokeKind::Inside);
            painter.rect_stroke(r2, CornerRadius::ZERO, stroke, StrokeKind::Inside);
        }
        ActionIcon::SimRounds => {
            // Crossed combat blades
            painter.line_segment(
                [Pos2::new(c.x - r, c.y + r), Pos2::new(c.x + r, c.y - r)],
                stroke,
            );
            painter.line_segment(
                [Pos2::new(c.x - r, c.y - r), Pos2::new(c.x + r, c.y + r)],
                stroke,
            );
        }
        ActionIcon::KeySwings => {
            // Outcome fork: stem splitting into two divergent branches
            let mid = Pos2::new(c.x - r * 0.1, c.y);
            let top_tip = Pos2::new(c.x + r * 0.85, c.y - r * 0.7);
            let bot_tip = Pos2::new(c.x + r * 0.85, c.y + r * 0.7);
            painter.line_segment([Pos2::new(c.x - r * 0.9, c.y), mid], stroke);
            painter.line_segment([mid, top_tip], stroke);
            painter.line_segment([mid, bot_tip], stroke);
            painter.circle_filled(top_tip, 1.3, color);
            painter.circle_filled(bot_tip, 1.3, color);
        }
    }
}

pub fn measure_hairline_icon_action_width(ui: &egui::Ui, label: &str) -> f32 {
    let pal = Palette::of(ui.ctx());
    let font = mono(TYPE_BODY);
    let icon_sz = 10.0_f32;
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font, pal.text_primary);
    galley.size().x + icon_sz + 22.0
}

pub fn hairline_icon_action(
    ui: &mut egui::Ui,
    icon: ActionIcon,
    label: &str,
    compact_icon_only: bool,
    accent: bool,
    enabled: bool,
) -> Response {
    hairline_icon_action_sized(ui, icon, label, compact_icon_only, accent, enabled, None)
}

pub fn hairline_icon_action_sized(
    ui: &mut egui::Ui,
    icon: ActionIcon,
    label: &str,
    compact_icon_only: bool,
    accent: bool,
    enabled: bool,
    min_width: Option<f32>,
) -> Response {
    let pal = Palette::of(ui.ctx());
    let font = mono(TYPE_BODY);
    let icon_sz = 10.0_f32;
    let size = if compact_icon_only {
        Vec2::new(26.0, 26.0)
    } else {
        let galley = ui
            .painter()
            .layout_no_wrap(label.to_owned(), font.clone(), pal.text_primary);
        let natural_w = galley.size().x + icon_sz + 22.0;
        Vec2::new(natural_w.max(min_width.unwrap_or(0.0)), 26.0)
    };
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(size, sense);
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled && ui.is_enabled(), label)
    });
    if ui.is_rect_visible(rect) {
        let (border, fg) = if !enabled {
            (pal.hairline, pal.text_muted)
        } else if accent {
            if response.hovered() || response.has_focus() {
                (pal.accent_coral, pal.text_primary)
            } else {
                (pal.accent_coral, pal.accent_coral)
            }
        } else if response.hovered() || response.has_focus() {
            (pal.text_primary, pal.text_primary)
        } else {
            (pal.text_muted, pal.text_primary)
        };
        let fill = if enabled && (response.hovered() || response.has_focus()) {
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
        if enabled && response.has_focus() {
            ui.painter().rect_stroke(
                rect.expand(1.0),
                CornerRadius::ZERO,
                Stroke::new(1.0, pal.accent_coral),
                StrokeKind::Outside,
            );
        }
        if compact_icon_only {
            let ir = Rect::from_center_size(rect.center(), Vec2::splat(icon_sz));
            paint_action_icon(ui.painter(), ir, icon, fg);
        } else {
            let galley = ui.painter().layout_no_wrap(label.to_owned(), font, fg);
            let total_w = icon_sz + 6.0 + galley.size().x;
            let start_x = rect.center().x - total_w * 0.5;
            let ir = Rect::from_center_size(
                Pos2::new(start_x + icon_sz * 0.5, rect.center().y),
                Vec2::splat(icon_sz),
            );
            paint_action_icon(ui.painter(), ir, icon, fg);
            let text_pos = Pos2::new(
                start_x + icon_sz + 6.0,
                rect.center().y - galley.size().y * 0.5,
            );
            ui.painter().galley(text_pos, galley, fg);
        }
    }
    let resp = if compact_icon_only {
        response.on_hover_text(label)
    } else {
        response
    };
    if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

pub fn square_checkbox(
    ui: &mut egui::Ui,
    checked: &mut bool,
    label: &str,
    right_text: Option<&str>,
) -> bool {
    let pal = Palette::of(ui.ctx());
    let box_size = 11.0;
    let desired_w = if right_text.is_some() {
        ui.available_width().max(120.0)
    } else {
        let label_w = ui
            .painter()
            .layout_no_wrap(label.to_owned(), sans(TYPE_BODY), pal.text_primary)
            .size()
            .x;
        box_size + 8.0 + label_w + 4.0
    };
    let desired = Vec2::new(desired_w, 22.0);
    let (rect, response) = ui.allocate_exact_size(desired, Sense::click());
    let mut changed = false;
    if response.clicked() {
        *checked = !*checked;
        changed = true;
    }
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let box_rect = egui::Rect::from_min_size(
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
            sans(TYPE_BODY),
            text_color,
        );
        if let Some(count) = right_text {
            painter.text(
                Pos2::new(rect.right(), rect.center().y),
                egui::Align2::RIGHT_CENTER,
                count,
                mono(TYPE_EYEBROW),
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

/// Crisp 1px vertical hairline divider.
#[allow(dead_code)]
pub fn v_hairline(ui: &mut egui::Ui, color: Color32) {
    let height = ui.available_height().max(1.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(1.0, height), Sense::hover());
    if ui.is_rect_visible(rect) {
        let x = rect.left().floor() + 0.5;
        ui.painter().line_segment(
            [Pos2::new(x, rect.top()), Pos2::new(x, rect.bottom())],
            Stroke::new(1.0, color),
        );
    }
}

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

pub const CINDER_LOGO_128_PNG: &[u8] = include_bytes!("../../assets/cinder-logo-128.png");
#[cfg(windows)]
pub const CINDER_LOGO_32_PNG: &[u8] = include_bytes!("../../assets/cinder-logo-32.png");

pub fn cinder_logo_rgba() -> &'static (Vec<u8>, u32, u32) {
    static CACHE: OnceLock<(Vec<u8>, u32, u32)> = OnceLock::new();
    CACHE.get_or_init(|| {
        image::load_from_memory_with_format(CINDER_LOGO_128_PNG, image::ImageFormat::Png)
            .map(|img| {
                let rgba = img.into_rgba8();
                let (w, h) = rgba.dimensions();
                (rgba.into_raw(), w, h)
            })
            .unwrap_or_else(|_| fallback_procedural_logo_rgba())
    })
}

pub fn paint_cinder_logo(painter: &egui::Painter, rect: Rect, accent: Color32, core: Color32) {
    let pt = |u: f32, v: f32| {
        Pos2::new(
            rect.left() + rect.width() * u,
            rect.top() + rect.height() * v,
        )
    };
    let outer = vec![
        pt(0.50, 0.04),
        pt(0.84, 0.44),
        pt(0.75, 0.82),
        pt(0.50, 0.96),
        pt(0.25, 0.82),
        pt(0.16, 0.44),
    ];
    painter.add(Shape::convex_polygon(outer, accent, Stroke::NONE));

    let inner = vec![
        pt(0.50, 0.34),
        pt(0.67, 0.58),
        pt(0.50, 0.84),
        pt(0.33, 0.58),
    ];
    painter.add(Shape::convex_polygon(inner, core, Stroke::NONE));
}

fn fallback_procedural_logo_rgba() -> (Vec<u8>, u32, u32) {
    const SIZE: usize = 32;
    let mut rgba = vec![0_u8; SIZE * SIZE * 4];
    let outer: [(f32, f32); 6] = [
        (0.50, 0.06),
        (0.84, 0.44),
        (0.75, 0.82),
        (0.50, 0.94),
        (0.25, 0.82),
        (0.16, 0.44),
    ];
    let inner: [(f32, f32); 4] = [(0.50, 0.35), (0.67, 0.58), (0.50, 0.83), (0.33, 0.58)];
    let inside = |poly: &[(f32, f32)], x: f32, y: f32| -> bool {
        poly.windows(2)
            .chain(std::iter::once(&[poly[poly.len() - 1], poly[0]][..]))
            .all(|edge| {
                let (x0, y0) = edge[0];
                let (x1, y1) = edge[1];
                (x1 - x0) * (y - y0) - (y1 - y0) * (x - x0) >= 0.0
            })
    };
    for py in 0..SIZE {
        for px in 0..SIZE {
            let u = (px as f32 + 0.5) / SIZE as f32;
            let v = (py as f32 + 0.5) / SIZE as f32;
            let idx = (py * SIZE + px) * 4;
            let color = if inside(&inner, u, v) {
                [0xFF, 0xFF, 0xFF, 0xFF]
            } else if inside(&outer, u, v) {
                [0xE0, 0x8E, 0x79, 0xFF]
            } else {
                [0x00, 0x00, 0x00, 0xFF]
            };
            rgba[idx..idx + 4].copy_from_slice(&color);
        }
    }
    (rgba, SIZE as u32, SIZE as u32)
}

pub fn cinder_window_icon() -> IconData {
    let (rgba, width, height) = cinder_logo_rgba();
    IconData {
        rgba: rgba.clone(),
        width: *width,
        height: *height,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowCaptionBtn {
    Minimize,
    Maximize,
    Restore,
    Close,
}

pub fn window_caption_button(ui: &mut egui::Ui, kind: WindowCaptionBtn, pal: Palette) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(40.0, TITLEBAR_HEIGHT), Sense::click());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let hovered = response.hovered();
        if hovered {
            let bg = match kind {
                WindowCaptionBtn::Close => Color32::from_rgb(0xC4, 0x2B, 0x1C),
                WindowCaptionBtn::Minimize
                | WindowCaptionBtn::Maximize
                | WindowCaptionBtn::Restore => pal.hover_bg,
            };
            p.rect_filled(rect, CornerRadius::ZERO, bg);
        }
        let fg = match kind {
            WindowCaptionBtn::Close if hovered => Color32::WHITE,
            _ if hovered => pal.text_primary,
            _ => pal.text_secondary,
        };
        let stroke = Stroke::new(1.0, fg);
        let c = rect.center();
        match kind {
            WindowCaptionBtn::Minimize => {
                let y = c.y.floor() + 0.5;
                p.line_segment([Pos2::new(c.x - 5.0, y), Pos2::new(c.x + 5.0, y)], stroke);
            }
            WindowCaptionBtn::Maximize => {
                let box_rect = Rect::from_center_size(
                    Pos2::new(c.x.floor() + 0.5, c.y.floor() + 0.5),
                    Vec2::splat(9.0),
                );
                p.rect_stroke(box_rect, CornerRadius::ZERO, stroke, StrokeKind::Inside);
            }
            WindowCaptionBtn::Restore => {
                let front = Rect::from_min_size(
                    Pos2::new((c.x - 5.0).floor() + 0.5, (c.y - 3.0).floor() + 0.5),
                    Vec2::splat(7.0),
                );
                p.rect_stroke(front, CornerRadius::ZERO, stroke, StrokeKind::Inside);
                let back_top = (c.y - 5.0).floor() + 0.5;
                let back_right = (c.x + 4.0).floor() + 0.5;
                let back_left = (c.x - 3.0).floor() + 0.5;
                let back_bot = (c.y + 2.0).floor() + 0.5;
                p.line_segment(
                    [
                        Pos2::new(back_left, back_top + 2.0),
                        Pos2::new(back_left, back_top),
                    ],
                    stroke,
                );
                p.line_segment(
                    [
                        Pos2::new(back_left, back_top),
                        Pos2::new(back_right, back_top),
                    ],
                    stroke,
                );
                p.line_segment(
                    [
                        Pos2::new(back_right, back_top),
                        Pos2::new(back_right, back_bot),
                    ],
                    stroke,
                );
                p.line_segment(
                    [
                        Pos2::new(front.right(), back_bot),
                        Pos2::new(back_right, back_bot),
                    ],
                    stroke,
                );
            }
            WindowCaptionBtn::Close => {
                let r = 4.5;
                p.line_segment(
                    [Pos2::new(c.x - r, c.y - r), Pos2::new(c.x + r, c.y + r)],
                    stroke,
                );
                p.line_segment(
                    [Pos2::new(c.x + r, c.y - r), Pos2::new(c.x - r, c.y + r)],
                    stroke,
                );
            }
        }
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cinder_window_icon_decodes_transparent_128px_logo() {
        let icon = cinder_window_icon();
        assert_eq!(icon.width, 128);
        assert_eq!(icon.height, 128);
        assert_eq!(icon.rgba.len(), 128 * 128 * 4);
        assert_eq!(icon.rgba[3], 0, "top-left corner must be transparent");

        let has_opaque_center = (48..80).any(|y| {
            (48..80).any(|x| {
                let a = icon.rgba[(y * 128 + x) * 4 + 3];
                a == 255
            })
        });
        assert!(has_opaque_center, "center must contain opaque stone pixels");
    }

    fn relative_luminance(c: Color32) -> f64 {
        let lin = |u: u8| {
            let s = f64::from(u) / 255.0;
            if s <= 0.03928 {
                s / 12.92
            } else {
                ((s + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * lin(c.r()) + 0.7152 * lin(c.g()) + 0.0722 * lin(c.b())
    }

    fn contrast_ratio(fg: Color32, bg: Color32) -> f64 {
        let l1 = relative_luminance(fg);
        let l2 = relative_luminance(bg);
        (l1.max(l2) + 0.05) / (l1.min(l2) + 0.05)
    }

    #[test]
    fn palette_text_contrast_meets_wcag_aa() {
        for (mode_name, pal) in [("dark", Palette::dark()), ("light", Palette::light())] {
            for (bg_name, bg) in [("bg", pal.bg), ("surface", pal.surface)] {
                for (fg_name, fg) in [
                    ("text_primary", pal.text_primary),
                    ("text_secondary", pal.text_secondary),
                    ("text_muted", pal.text_muted),
                ] {
                    let ratio = contrast_ratio(fg, bg);
                    assert!(
                        ratio >= 4.5,
                        "{mode_name} {fg_name} on {bg_name} contrast ratio {ratio:.2}:1 < 4.5:1"
                    );
                }
            }
        }
    }
}
