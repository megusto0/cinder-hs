use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Pos2, Rect, Shadow,
    Shape, Stroke, Vec2, Visuals,
};
use std::sync::Arc;

// Cinder Warm Smoked Obsidian translucent surfaces & 1px hairlines
pub const PANEL_BG: Color32 = Color32::from_rgba_premultiplied(18, 16, 14, 226); // #141210 @ ~88.6%
pub const HEADER_BG: Color32 = Color32::from_rgba_premultiplied(23, 20, 17, 234); // #191613 @ ~91.8%
pub const POPOVER_BG: Color32 = Color32::from_rgba_premultiplied(20, 18, 15, 238); // #151310 @ ~93.3%
pub const GROUP_HEADER_BG: Color32 = Color32::from_rgb(0x1C, 0x19, 0x16);
pub const GROUP_HEADER_BORDER: Color32 = Color32::from_rgb(0x2E, 0x29, 0x24);

pub(crate) fn ease_out_cubic(t: f32) -> f32 {
    let x = t.clamp(0.0, 1.0);
    1.0 - (1.0 - x).powi(3)
}
pub const BUTTON_BG: Color32 = Color32::from_rgb(0x1A, 0x17, 0x14);
pub const BUTTON_HOVER_BG: Color32 = Color32::from_rgb(0x25, 0x21, 0x1D);
pub const DIVIDER: Color32 = Color32::from_rgb(0x31, 0x2C, 0x26);
pub const ROW_SEP: Color32 = Color32::from_rgb(0x22, 0x1F, 0x1B);
pub const ROW_BG: Color32 = Color32::from_rgb(0x15, 0x13, 0x11);

// Cinder signature Ember Coral accents
pub const EMBER_ACCENT: Color32 = Color32::from_rgb(0xE0, 0x8E, 0x79);
pub const EMBER_ACCENT_LIGHT: Color32 = Color32::from_rgb(0xBD, 0x4B, 0x2E);
#[allow(dead_code)]
pub const EMBER_FILL: Color32 = Color32::from_rgba_premultiplied(25, 16, 13, 28);
pub const EMBER_FILL_OPAQUE: Color32 = Color32::from_rgb(0x28, 0x1C, 0x17);

// Semantic odds & Hearthstone gold/triple highlight colors
pub const WIN_GREEN: Color32 = Color32::from_rgb(0x6B, 0xBF, 0x73);
#[allow(dead_code)]
pub const WIN_MUTED: Color32 = Color32::from_rgb(0x3B, 0x63, 0x42);
pub const TIE_GRAY: Color32 = Color32::from_rgb(0xC8, 0xCC, 0xD0);
pub const LOSS_RED: Color32 = Color32::from_rgb(0xE0, 0x6C, 0x6C);
#[allow(dead_code)]
pub const LOSS_MUTED: Color32 = Color32::from_rgb(0x6B, 0x3B, 0x3B);
pub const GOLD_ACTIVE: Color32 = Color32::from_rgb(0xE2, 0xB7, 0x4B);

pub const TEXT_WHITE: Color32 = Color32::from_rgb(0xEA, 0xE4, 0xDC);
pub const TEXT_LIGHT: Color32 = Color32::from_rgb(0xC9, 0xC1, 0xB7);
pub const TEXT_MUTED: Color32 = Color32::from_rgb(0x94, 0x8C, 0x82);
pub const TEXT_DIM: Color32 = Color32::from_rgb(0x6E, 0x67, 0x5F);

const BELWE_FONT: &[u8] = include_bytes!("../../assets/fonts/belwe-extrabold.ttf");
const ALEGREYA_FONT: &[u8] = include_bytes!("../../assets/fonts/alegreya-black.ttf");
const ROBOTO_COND_REG: &[u8] = include_bytes!("../../assets/fonts/roboto-condensed-regular.ttf");
const ROBOTO_COND_BOLD: &[u8] = include_bytes!("../../assets/fonts/roboto-condensed-bold.ttf");

pub fn install_overlay_theme(ctx: &egui::Context) {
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
                "consolas_bold",
                r"C:\Windows\Fonts\consolab.ttf",
                FontFamily::Monospace,
                true,
            ),
            (
                "consolas",
                r"C:\Windows\Fonts\consola.ttf",
                FontFamily::Monospace,
                false,
            ),
        ];
        for (name, path, family, front) in system_fonts {
            if let Ok(bytes) = std::fs::read(path) {
                fonts
                    .font_data
                    .insert(name.to_owned(), Arc::new(FontData::from_owned(bytes)));
                let entry = fonts.families.entry(family).or_default();
                if front {
                    entry.insert(0, name.to_owned());
                } else {
                    entry.push(name.to_owned());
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

    let mut visuals = Visuals::dark();
    visuals.window_shadow = Shadow::NONE;
    visuals.popup_shadow = Shadow::NONE;
    visuals.window_corner_radius = CornerRadius::ZERO;
    visuals.menu_corner_radius = CornerRadius::ZERO;
    visuals.panel_fill = Color32::TRANSPARENT;
    visuals.window_fill = PANEL_BG;
    visuals.window_stroke = Stroke::new(1.0, DIVIDER);
    ctx.set_visuals(visuals);

    let mut style = (*ctx.style()).clone();
    style.spacing.scroll = egui::style::ScrollStyle {
        bar_width: 4.0,
        floating: true,
        ..egui::style::ScrollStyle::thin()
    };
    ctx.set_style(style);
}

pub fn sans(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

pub fn sans_bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("ui_bold".into()))
}

pub fn mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Monospace)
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

/// Crisp vector filter funnel icon matching HDT's right-rail filter trigger.
pub fn paint_funnel_icon(painter: &egui::Painter, rect: Rect, color: Color32) {
    let c = rect.center();
    let w = rect.width() * 0.56;
    let h = rect.height() * 0.54;
    let pts = vec![
        Pos2::new(c.x - w * 0.5, c.y - h * 0.45),
        Pos2::new(c.x + w * 0.5, c.y - h * 0.45),
        Pos2::new(c.x + w * 0.14, c.y + h * 0.04),
        Pos2::new(c.x + w * 0.14, c.y + h * 0.46),
        Pos2::new(c.x - w * 0.14, c.y + h * 0.34),
        Pos2::new(c.x - w * 0.14, c.y + h * 0.04),
    ];
    painter.add(Shape::convex_polygon(pts, color, Stroke::NONE));
}

/// Crisp card-deck icon for Minion Pool / Tavern Spells toggle.
#[allow(dead_code)]
pub fn paint_cards_icon(painter: &egui::Painter, rect: Rect, color: Color32) {
    let c = rect.center();
    let front = Rect::from_center_size(c + Vec2::new(-1.5, 1.0), Vec2::new(9.5, 12.5));
    let back = Rect::from_center_size(c + Vec2::new(2.5, -1.5), Vec2::new(9.5, 12.5));
    painter.rect_stroke(
        back,
        CornerRadius::same(1),
        Stroke::new(1.2, color.gamma_multiply(0.65)),
        egui::StrokeKind::Inside,
    );
    painter.rect_filled(front, CornerRadius::same(1), HEADER_BG);
    painter.rect_stroke(
        front,
        CornerRadius::same(1),
        Stroke::new(1.3, color),
        egui::StrokeKind::Inside,
    );
    painter.circle_filled(front.center(), 1.8, color);
}

/// Crisp lobby/tribes compass emblem icon for Lobby Info toggle.
#[allow(dead_code)]
pub fn paint_lobby_icon(painter: &egui::Painter, rect: Rect, color: Color32) {
    let c = rect.center();
    let r = 6.2;
    painter.circle_stroke(c, r, Stroke::new(1.3, color));
    painter.circle_filled(c, 2.0, color);
    for (dx, dy) in [(0.0, -1.0), (1.0, 0.0), (0.0, 1.0), (-1.0, 0.0)] {
        painter.line_segment(
            [
                c + Vec2::new(dx * 3.2, dy * 3.2),
                c + Vec2::new(dx * (r + 1.4), dy * (r + 1.4)),
            ],
            Stroke::new(1.2, color),
        );
    }
}

/// Crisp lock/collapse icon for rail lock/collapse button.
#[allow(dead_code)]
pub fn paint_lock_icon(painter: &egui::Painter, rect: Rect, locked: bool, color: Color32) {
    let c = rect.center();
    let body = Rect::from_center_size(c + Vec2::new(0.0, 2.5), Vec2::new(10.0, 8.0));
    painter.rect_stroke(
        body,
        CornerRadius::same(1),
        Stroke::new(1.35, color),
        egui::StrokeKind::Inside,
    );
    let shackle_top = c.y - 5.8;
    let x0 = c.x - 3.0;
    let x1 = c.x + 3.0;
    let shackle_bot = body.top();
    let pts = if locked {
        vec![
            Pos2::new(x0, shackle_bot),
            Pos2::new(x0, shackle_top + 2.0),
            Pos2::new(c.x - 1.5, shackle_top),
            Pos2::new(c.x + 1.5, shackle_top),
            Pos2::new(x1, shackle_top + 2.0),
            Pos2::new(x1, shackle_bot),
        ]
    } else {
        vec![
            Pos2::new(x0, shackle_bot),
            Pos2::new(x0, shackle_top + 2.0),
            Pos2::new(c.x - 1.5, shackle_top),
            Pos2::new(c.x + 1.5, shackle_top),
            Pos2::new(x1, shackle_top + 2.0),
        ]
    };
    painter.add(Shape::line(pts, Stroke::new(1.35, color)));
    painter.circle_filled(body.center(), 1.2, color);
}

/// Crisp left/right chevron for collapsed right-edge rail tab.
#[allow(dead_code)]
pub fn paint_chevron_left(painter: &egui::Painter, center: Pos2, color: Color32) {
    let pts = vec![
        center + Vec2::new(2.5, -5.0),
        center + Vec2::new(-2.5, 0.0),
        center + Vec2::new(2.5, 5.0),
    ];
    painter.add(Shape::line(pts, Stroke::new(1.6, color)));
}
