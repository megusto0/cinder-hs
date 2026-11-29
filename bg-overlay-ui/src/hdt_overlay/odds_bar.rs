use super::{
    hit_regions::OverlayHitRegions,
    pool::{CombatBarPhase, CombatOdds, OverlayPhase},
    style::{
        DIVIDER, HEADER_BG, LOSS_MUTED, LOSS_RED, PANEL_BG, ROW_SEP, TEXT_DIM, TEXT_LIGHT,
        TEXT_WHITE, TIE_GRAY, WIN_GREEN, WIN_MUTED, mono, sans, sans_bold,
    },
};
use crate::i18n::{Language, current_lang, t};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, Id, Order, Pos2, Rect, Sense, Stroke, Vec2,
};

const PARTIAL_AMBER: Color32 = Color32::from_rgb(0xE8, 0xB8, 0x4B);

#[derive(Clone, Copy, Debug)]
pub struct OddsBarStyle {
    pub alpha: f32,
    pub compact: bool,
    pub dark_mode: bool,
}

impl Default for OddsBarStyle {
    fn default() -> Self {
        Self {
            alpha: 1.0,
            compact: false,
            dark_mode: true,
        }
    }
}

#[allow(dead_code)]
#[derive(Clone, Copy, Debug)]
pub struct OddsBarExtras<'a> {
    pub status_override: Option<&'a str>,
    pub coinflip_split: Option<(Option<f32>, Option<f32>)>,
    pub damage_buckets: &'a [(i16, f32)],
    pub opponent_hp: u16,
    pub friendly_hp: u16,
    pub damage_bar_width: Option<f32>,
}

#[allow(dead_code)]
#[derive(Clone, Copy, Debug)]
pub struct OddsHudOutput {
    pub total_rect: Rect,
    pub sub_rect: Rect,
    pub partial_tip_rect: Option<Rect>,
}

struct OddsBarTheme {
    panel_bg: Color32,
    header_bg: Color32,
    divider: Color32,
    row_sep: Color32,
    text_primary: Color32,
    text_light: Color32,
    text_dim: Color32,
    win_green: Color32,
    win_muted: Color32,
    tie_gray: Color32,
    loss_red: Color32,
    loss_muted: Color32,
    bar_loss_fill: Color32,
    bar_loss_soft_fill: Color32,
    bar_loss_text: Color32,
    bar_tie_fill: Color32,
    bar_tie_text: Color32,
    bar_win_fill: Color32,
    bar_lethal_fill: Color32,
    bar_win_text: Color32,
}

impl OddsBarTheme {
    fn of(dark_mode: bool) -> Self {
        if dark_mode {
            Self {
                panel_bg: PANEL_BG,
                header_bg: HEADER_BG,
                divider: DIVIDER,
                row_sep: ROW_SEP,
                text_primary: TEXT_WHITE,
                text_light: TEXT_LIGHT,
                text_dim: TEXT_DIM,
                win_green: WIN_GREEN,
                win_muted: WIN_MUTED,
                tie_gray: TIE_GRAY,
                loss_red: LOSS_RED,
                loss_muted: LOSS_MUTED,
                bar_loss_fill: Color32::from_rgb(0xD9, 0x53, 0x53),
                bar_loss_soft_fill: Color32::from_rgb(0xA8, 0x43, 0x43),
                bar_loss_text: Color32::WHITE,
                bar_tie_fill: Color32::from_rgb(0x34, 0x38, 0x3F),
                bar_tie_text: Color32::from_rgb(0xE0, 0xE3, 0xE8),
                bar_win_fill: Color32::from_rgb(0x3F, 0x8A, 0x52),
                bar_lethal_fill: Color32::from_rgb(0x52, 0xAD, 0x69),
                bar_win_text: Color32::WHITE,
            }
        } else {
            Self {
                panel_bg: Color32::from_rgb(0xF6, 0xF4, 0xEF),
                header_bg: Color32::from_rgb(0xEC, 0xE8, 0xDF),
                divider: Color32::from_rgb(0xCE, 0xC8, 0xBC),
                row_sep: Color32::from_rgb(0xE2, 0xDD, 0xD3),
                text_primary: Color32::from_rgb(0x16, 0x15, 0x13),
                text_light: Color32::from_rgb(0x5C, 0x58, 0x52),
                text_dim: Color32::from_rgb(0x85, 0x7F, 0x76),
                win_green: Color32::from_rgb(0x2E, 0x7D, 0x32),
                win_muted: Color32::from_rgb(0x74, 0xA8, 0x78),
                tie_gray: Color32::from_rgb(0x55, 0x55, 0x55),
                loss_red: Color32::from_rgb(0xC6, 0x28, 0x28),
                loss_muted: Color32::from_rgb(0xC2, 0x80, 0x80),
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
    }
}

#[allow(dead_code)]
pub fn odds_hud_size(compact: bool, has_damage_bar: bool, damage_bar_width: Option<f32>) -> Vec2 {
    let side_w = if compact { 62.0_f32 } else { 76.0_f32 };
    let gap = if compact { 4.0_f32 } else { 6.0_f32 };
    let cell_w = if compact { 56.0_f32 } else { 70.0_f32 };
    let center_w = cell_w * 5.0;
    let top_h = if compact { 38.0_f32 } else { 46.0_f32 };
    let sub_h = if compact { 18.0_f32 } else { 22.0_f32 };
    let hud_w = side_w + gap + center_w + gap + side_w;
    let total_w = damage_bar_width.map_or(hud_w, |w| w.max(hud_w));
    let dmg_h = if has_damage_bar { 24.0_f32 } else { 0.0_f32 };
    Vec2::new(total_w, top_h + sub_h + dmg_h)
}

/// Renders the HDT / Bob's Buddy top-center Combat Odds bar flush to `y = game_rect.top()`.
#[allow(dead_code)]
pub fn show_odds_bar(
    ctx: &egui::Context,
    game_rect: Rect,
    phase: OverlayPhase,
    turn: u8,
    odds: CombatOdds,
    hit_regions: &mut OverlayHitRegions,
) {
    show_odds_bar_with_style(
        ctx,
        game_rect,
        phase,
        turn,
        odds,
        &[],
        None,
        1.0,
        false,
        hit_regions,
    );
}

/// Renders the top-center Combat Odds bar with explicit `partial_details`, `external_cursor`,
/// `opacity` (`0.2..=1.0`), and `compact` layout.
#[allow(clippy::too_many_arguments)]
pub fn show_odds_bar_with_style(
    ctx: &egui::Context,
    game_rect: Rect,
    phase: OverlayPhase,
    _turn: u8,
    odds: CombatOdds,
    partial_details: &[String],
    external_cursor: Option<Pos2>,
    opacity: f32,
    compact: bool,
    hit_regions: &mut OverlayHitRegions,
) {
    if phase == OverlayPhase::GameOver {
        return;
    }
    if odds.bar_phase == CombatBarPhase::Waiting {
        let show_t = 1.0_f32;
        let alpha = (opacity.clamp(0.2, 1.0) * show_t).clamp(0.02, 1.0);
        let theme = OddsBarTheme::of(true);
        let fade = |c: Color32| c.gamma_multiply(alpha);
        let bar_w = if compact { 164.0_f32 } else { 196.0_f32 };
        let bar_h = if compact { 20.0_f32 } else { 24.0_f32 };
        let origin_x = (game_rect.center().x - bar_w * 0.5).round();
        let origin_y = game_rect.top() - 4.0 * (1.0 - show_t);
        let bar_rect = Rect::from_min_size(Pos2::new(origin_x, origin_y), Vec2::new(bar_w, bar_h));
        let rounding = CornerRadius::ZERO;
        hit_regions.push(bar_rect);
        egui::Area::new(Id::new("hdt_odds_waiting"))
            .order(Order::Foreground)
            .fixed_pos(bar_rect.min)
            .interactable(false)
            .show(ctx, |ui| {
                let (rect, _) = ui.allocate_exact_size(bar_rect.size(), Sense::hover());
                let p = ui.painter();
                p.rect_filled(rect, rounding, fade(theme.panel_bg));
                p.rect_stroke(
                    rect,
                    rounding,
                    Stroke::new(1.0, fade(theme.divider)),
                    egui::StrokeKind::Inside,
                );
                p.text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    t("Waiting for combat", "Ожидание боя"),
                    mono(if compact { 10.0 } else { 11.0 }),
                    fade(theme.text_dim),
                );
            });
        return;
    }

    let show_bar = matches!(
        (phase, odds.bar_phase),
        (OverlayPhase::Combat, CombatBarPhase::CurrentCombat)
            | (
                OverlayPhase::Recruit,
                CombatBarPhase::PreviousCombat | CombatBarPhase::CurrentCombat,
            )
    );
    if !show_bar {
        return;
    }
    let show_t = 1.0_f32;
    let alpha = (opacity.clamp(0.2, 1.0) * show_t).clamp(0.02, 1.0);
    let effective_phase = if phase == OverlayPhase::Combat {
        CombatBarPhase::CurrentCombat
    } else {
        CombatBarPhase::PreviousCombat
    };

    // Active / Post-combat 7-column split bar:
    // [Left AVG DMG] --gap-- [Center 5 cells + sub-bar] --gap-- [Right AVG DMG]
    let side_w = if compact { 62.0_f32 } else { 76.0_f32 };
    let gap = if compact { 4.0_f32 } else { 6.0_f32 };
    let cell_w = if compact { 56.0_f32 } else { 70.0_f32 };
    let center_w = cell_w * 5.0;
    let top_h = if compact { 38.0_f32 } else { 46.0_f32 };
    let sub_h = if compact { 18.0_f32 } else { 22.0_f32 };
    let total_w = side_w + gap + center_w + gap + side_w;
    let total_h = top_h + sub_h;

    let origin_x = (game_rect.center().x - total_w * 0.5).round();
    let origin_y = game_rect.top() - 6.0 * (1.0 - show_t);

    let left_rect = Rect::from_min_size(Pos2::new(origin_x, origin_y), Vec2::new(side_w, top_h));
    let center_rect = Rect::from_min_size(
        Pos2::new(left_rect.right() + gap, origin_y),
        Vec2::new(center_w, total_h),
    );
    let right_rect = Rect::from_min_size(
        Pos2::new(center_rect.right() + gap, origin_y),
        Vec2::new(side_w, top_h),
    );
    hit_regions.push(left_rect);
    hit_regions.push(center_rect);
    hit_regions.push(right_rect);

    let label_y_off = if compact { 11.5 } else { 14.0 };
    let val_y_off = if compact { 27.0 } else { 33.0 };
    let label_size = if compact { 9.5 } else { 11.0 };
    let val_size = if compact { 12.5 } else { 14.5 };
    let base_status = if odds.calculating {
        t("Simulating...", "Симуляция...")
    } else if effective_phase == CombatBarPhase::CurrentCombat {
        t("Current Combat", "Текущий бой")
    } else {
        t("Last Combat", "Прошлый бой")
    };

    let mut partial_tip_rect = None;
    egui::Area::new(Id::new("hdt_odds_active"))
        .order(Order::Foreground)
        .fixed_pos(Pos2::new(origin_x, origin_y))
        .interactable(false)
        .show(ctx, |ui| {
            let hud_out = paint_odds_hud_in_ui(
                ui,
                odds,
                base_status,
                partial_details,
                external_cursor,
                OddsBarStyle {
                    alpha,
                    compact,
                    dark_mode: true,
                },
                None,
            );
            partial_tip_rect = hud_out.partial_tip_rect;
        });
    let _ = (label_y_off, val_y_off, label_size, val_size);
    if let Some(tip_rect) = partial_tip_rect {
        hit_regions.push(tip_rect);
    }
}

/// Renders the top-center 7-column Odds HUD inline inside any `egui::Ui`.
/// Shared verbatim between the live in-game HUD overlay (`dark_mode: true`, `extras: None`)
/// and the Simulator tabletop (`extras: Some(...)` with coinflip tooltip & Damage Distribution bar).
#[allow(clippy::too_many_arguments)]
pub fn paint_odds_hud_in_ui(
    ui: &mut egui::Ui,
    odds: CombatOdds,
    base_status: &str,
    partial_details: &[String],
    external_cursor: Option<Pos2>,
    style: OddsBarStyle,
    extras: Option<OddsBarExtras<'_>>,
) -> OddsHudOutput {
    let alpha = style.alpha.clamp(0.0, 1.0);
    let fade = |c: Color32| c.gamma_multiply(alpha);
    let theme = OddsBarTheme::of(style.dark_mode);
    let compact = style.compact;

    let side_w = if compact { 62.0_f32 } else { 76.0_f32 };
    let gap = if compact { 4.0_f32 } else { 6.0_f32 };
    let cell_w = if compact { 56.0_f32 } else { 70.0_f32 };
    let center_w = cell_w * 5.0;
    let top_h = if compact { 38.0_f32 } else { 46.0_f32 };
    let sub_h = if compact { 18.0_f32 } else { 22.0_f32 };
    let hud_w = side_w + gap + center_w + gap + side_w;
    let total_hud_h = top_h + sub_h;

    let buckets = extras.map_or(&[][..], |e| e.damage_buckets);
    let has_damage_bar = extras.is_some() && !buckets.is_empty();
    let dmg_gap = if has_damage_bar { 6.0_f32 } else { 0.0_f32 };
    let dmg_h = if has_damage_bar { 18.0_f32 } else { 0.0_f32 };
    let dmg_w = extras
        .and_then(|e| e.damage_bar_width)
        .unwrap_or(hud_w)
        .max(220.0);
    let alloc_w = if has_damage_bar {
        hud_w.max(dmg_w)
    } else {
        hud_w
    };
    let alloc_h = total_hud_h + dmg_gap + dmg_h;

    let (outer, _) = ui.allocate_exact_size(Vec2::new(alloc_w, alloc_h), Sense::hover());
    let p = ui.painter();
    let rounding = CornerRadius::ZERO;

    let hud_left = (outer.center().x - hud_w * 0.5).round();
    let l_rect = Rect::from_min_size(Pos2::new(hud_left, outer.top()), Vec2::new(side_w, top_h));
    let c_rect = Rect::from_min_size(
        Pos2::new(l_rect.right() + gap, outer.top()),
        Vec2::new(center_w, total_hud_h),
    );
    let r_rect = Rect::from_min_size(
        Pos2::new(c_rect.right() + gap, outer.top()),
        Vec2::new(side_w, top_h),
    );

    let label_y_off = if compact { 11.5 } else { 14.0 };
    let val_y_off = if compact { 27.0 } else { 33.0 };
    let label_size = if compact { 9.5 } else { 11.0 };
    let val_size = if compact { 12.5 } else { 14.5 };

    // Left detached AVG DMG (Dealt)
    paint_avg_dmg_cell(
        p,
        l_rect,
        rounding,
        odds.avg_dealt,
        odds.avg_dmg_dealt,
        true,
        alpha,
        compact,
        &theme,
    );

    // Center 5-cell block + sub-bar
    p.rect_filled(c_rect, rounding, fade(theme.panel_bg));
    p.rect_stroke(
        c_rect,
        rounding,
        Stroke::new(1.0, fade(theme.divider)),
        egui::StrokeKind::Inside,
    );
    let chosen_status = extras
        .and_then(|e| e.status_override)
        .unwrap_or(base_status);

    let lethal_win_label = if compact {
        t("KILL", "УБИЛ")
    } else {
        t("YOU LETHAL", "ВЫ ЛЕТАЛ")
    };
    let lethal_loss_label = if compact {
        t("DIE", "УМЕР")
    } else {
        t("OPP LETHAL", "ВРАГ ЛЕТАЛ")
    };
    let lethal_label_size = if compact { 8.5 } else { 9.5 };
    let cells: [(&str, Color32, f32, Color32, f32); 5] = [
        (
            lethal_win_label,
            if odds.lethal_win_pct > 0.05 {
                theme.win_green
            } else {
                theme.win_muted
            },
            odds.lethal_win_pct,
            if odds.lethal_win_pct > 0.05 {
                theme.text_primary
            } else {
                theme.text_dim
            },
            lethal_label_size,
        ),
        (
            t("WIN", "ПОБЕДА"),
            theme.win_green,
            odds.win_pct,
            theme.text_primary,
            label_size,
        ),
        (
            t("TIE", "НИЧЬЯ"),
            theme.tie_gray,
            odds.tie_pct,
            theme.text_primary,
            label_size,
        ),
        (
            t("LOSS", "ПОРАЖ."),
            theme.loss_red,
            odds.loss_pct,
            theme.text_primary,
            label_size,
        ),
        (
            lethal_loss_label,
            if odds.lethal_loss_pct > 0.05 {
                theme.loss_red
            } else {
                theme.loss_muted
            },
            odds.lethal_loss_pct,
            if odds.lethal_loss_pct > 0.05 {
                theme.text_primary
            } else {
                theme.text_dim
            },
            lethal_label_size,
        ),
    ];

    let show_pending_dashes =
        odds.calculating && odds.win_pct == 0.0 && odds.tie_pct == 0.0 && odds.loss_pct == 0.0;

    for (idx, (label, label_col, pct, val_col, cell_label_size)) in cells.into_iter().enumerate() {
        let cx0 = c_rect.left() + idx as f32 * cell_w;
        let cell = Rect::from_min_size(Pos2::new(cx0, c_rect.top()), Vec2::new(cell_w, top_h));
        if idx > 0 {
            let vx = cx0.floor() + 0.5;
            p.line_segment(
                [
                    Pos2::new(vx, c_rect.top() + 1.0),
                    Pos2::new(vx, c_rect.top() + top_h),
                ],
                Stroke::new(1.0, fade(theme.row_sep)),
            );
        }
        p.text(
            Pos2::new(cell.center().x, cell.top() + label_y_off),
            Align2::CENTER_CENTER,
            label,
            sans_bold(cell_label_size),
            fade(label_col),
        );
        p.text(
            Pos2::new(cell.center().x, cell.top() + val_y_off),
            Align2::CENTER_CENTER,
            if show_pending_dashes {
                "—".to_owned()
            } else {
                format_pct(pct)
            },
            mono(val_size),
            fade(if show_pending_dashes {
                theme.text_dim
            } else {
                val_col
            }),
        );
    }

    // Sub-bar beneath center 5 cells
    let sub_y = (c_rect.top() + top_h).floor() + 0.5;
    let sub_rect = Rect::from_min_max(
        Pos2::new(c_rect.left() + 1.0, sub_y),
        Pos2::new(c_rect.right() - 1.0, c_rect.bottom() - 1.0),
    );
    p.rect_filled(sub_rect, CornerRadius::ZERO, fade(theme.header_bg));
    p.line_segment(
        [
            Pos2::new(c_rect.left(), sub_y),
            Pos2::new(c_rect.right(), sub_y),
        ],
        Stroke::new(1.0, fade(theme.row_sep)),
    );
    let is_partial = odds.partial_effects > 0 && !odds.calculating;
    let status_text = if is_partial {
        format!(
            "{chosen_status} · ⚠ {} {}",
            odds.partial_effects,
            t("partial", "част.")
        )
    } else {
        chosen_status.to_owned()
    };
    let status_color = if is_partial {
        fade(PARTIAL_AMBER)
    } else if chosen_status == "Last Combat" || chosen_status == "Прошлый бой" {
        fade(theme.text_dim)
    } else {
        fade(theme.text_light)
    };
    p.text(
        sub_rect.center(),
        Align2::CENTER_CENTER,
        status_text,
        mono(if compact { 10.0 } else { 11.0 }),
        status_color,
    );

    // Right detached AVG DMG (Taken)
    paint_avg_dmg_cell(
        p,
        r_rect,
        rounding,
        odds.avg_taken,
        odds.avg_dmg_taken,
        false,
        alpha,
        compact,
        &theme,
    );

    let pointer = external_cursor.or_else(|| ui.ctx().input(|i| i.pointer.hover_pos()));
    let mut partial_tip_rect = None;
    if is_partial
        && !partial_details.is_empty()
        && pointer.is_some_and(|pos| sub_rect.contains(pos))
    {
        partial_tip_rect = Some(paint_partial_tooltip(
            ui.ctx(),
            sub_rect,
            partial_details,
            alpha,
            &theme,
        ));
    }

    let c_top_rect = Rect::from_min_size(c_rect.min, Vec2::new(center_w, top_h));
    if let Some((first_pct, second_pct)) = extras.and_then(|e| e.coinflip_split)
        && (first_pct.is_some() || second_pct.is_some())
        && pointer.is_some_and(|pos| c_top_rect.contains(pos))
    {
        let fmt_pct = |v: Option<f32>| v.map_or_else(|| "—".to_owned(), |val| format!("{val:.1}%"));
        let tip_txt = format!(
            "{}: {} · {}: {}",
            t("Attack 1st", "Атака 1-м"),
            fmt_pct(first_pct),
            t("Attack 2nd", "Атака 2-м"),
            fmt_pct(second_pct)
        );
        paint_coinflip_tooltip(ui.ctx(), c_rect, &tip_txt, alpha, &theme);
    }

    if has_damage_bar {
        let extra = extras.unwrap();
        let bar_rect = Rect::from_center_size(
            Pos2::new(outer.center().x, c_rect.bottom() + dmg_gap + dmg_h * 0.5),
            Vec2::new(dmg_w, dmg_h),
        );
        paint_inline_damage_bar(
            ui,
            bar_rect,
            buckets,
            extra.opponent_hp,
            extra.friendly_hp,
            pointer,
            alpha,
            &theme,
        );
    }

    OddsHudOutput {
        total_rect: outer,
        sub_rect,
        partial_tip_rect,
    }
}

fn paint_partial_tooltip(
    ctx: &egui::Context,
    sub_rect: Rect,
    partial_details: &[String],
    alpha: f32,
    theme: &OddsBarTheme,
) -> Rect {
    let fade = |c: Color32| c.gamma_multiply(alpha.max(0.85));
    let tip_pos = Pos2::new(sub_rect.left(), sub_rect.bottom() + 4.0);
    let area = egui::Area::new(Id::new("hdt_odds_partial_tooltip"))
        .order(Order::Tooltip)
        .fixed_pos(tip_pos)
        .interactable(false)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(fade(theme.panel_bg))
                .stroke(Stroke::new(1.0, fade(PARTIAL_AMBER)))
                .corner_radius(CornerRadius::ZERO)
                .inner_margin(egui::Margin::symmetric(8, 6))
                .show(ui, |ui| {
                    ui.set_max_width(sub_rect.width().max(280.0));
                    ui.label(
                        egui::RichText::new(t(
                            "Omitted partial effects:",
                            "Упрощённые эффекты боя:",
                        ))
                        .font(sans_bold(10.5))
                        .color(PARTIAL_AMBER),
                    );
                    for detail in partial_details {
                        ui.label(
                            egui::RichText::new(format!("• {detail}"))
                                .font(sans(10.5))
                                .color(theme.text_light),
                        );
                    }
                });
        });
    area.response.rect
}

fn paint_coinflip_tooltip(
    ctx: &egui::Context,
    c_rect: Rect,
    text: &str,
    alpha: f32,
    theme: &OddsBarTheme,
) {
    let fade = |c: Color32| c.gamma_multiply(alpha.max(0.9));
    let tip_pos = Pos2::new((c_rect.center().x - 108.0).max(8.0), c_rect.bottom() + 4.0);
    egui::Area::new(Id::new("hdt_odds_coinflip_tooltip"))
        .order(Order::Tooltip)
        .fixed_pos(tip_pos)
        .interactable(false)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(fade(theme.panel_bg))
                .stroke(Stroke::new(1.0, fade(theme.divider)))
                .corner_radius(CornerRadius::ZERO)
                .inner_margin(egui::Margin::symmetric(8, 5))
                .show(ui, |ui| {
                    ui.label(
                        egui::RichText::new(text)
                            .font(mono(11.0))
                            .color(theme.text_primary),
                    );
                });
        });
}

#[allow(clippy::too_many_arguments)]
fn paint_inline_damage_bar(
    ui: &mut egui::Ui,
    bar_rect: Rect,
    buckets: &[(i16, f32)],
    opponent_hp: u16,
    friendly_hp: u16,
    pointer: Option<Pos2>,
    alpha: f32,
    theme: &OddsBarTheme,
) {
    let fade = |c: Color32| c.gamma_multiply(alpha);
    let p = ui.painter();
    p.rect_filled(bar_rect, CornerRadius::ZERO, fade(theme.header_bg));
    p.rect_stroke(
        bar_rect,
        CornerRadius::ZERO,
        Stroke::new(1.0, fade(theme.divider)),
        egui::StrokeKind::Inside,
    );

    let total_pct: f32 = buckets.iter().map(|&(_, pct)| pct).sum::<f32>().max(1.0);
    let anim_fracs: Vec<f32> = buckets
        .iter()
        .map(|&(dmg, pct)| {
            ui.ctx().animate_value_with_time(
                Id::new(("hdt_dmg_seg", dmg)),
                (pct / total_pct).max(0.0),
                0.10,
            )
        })
        .collect();
    let anim_sum: f32 = anim_fracs.iter().sum::<f32>().max(0.0001);
    let mut cursor_x = bar_rect.left() + 1.0;
    let inner_w = (bar_rect.width() - 2.0).max(1.0);
    let mut hovered_bucket: Option<(i16, f32, Rect)> = None;

    for (&(dmg, pct), frac) in buckets.iter().zip(anim_fracs) {
        let seg_w = (frac / anim_sum) * inner_w;
        if seg_w < 0.8 {
            continue;
        }
        let seg_rect = Rect::from_min_max(
            Pos2::new(cursor_x, bar_rect.top() + 1.0),
            Pos2::new(
                (cursor_x + seg_w).min(bar_rect.right() - 1.0),
                bar_rect.bottom() - 1.0,
            ),
        );
        let is_lethal = u16::try_from(dmg).is_ok_and(|d| d > 0 && d >= opponent_hp);
        let is_death = dmg < 0 && dmg.unsigned_abs() >= friendly_hp;
        let (fill, text_color) = if dmg < 0 {
            (
                if is_death {
                    theme.bar_loss_fill
                } else {
                    theme.bar_loss_soft_fill
                },
                theme.bar_loss_text,
            )
        } else if dmg == 0 {
            (theme.bar_tie_fill, theme.bar_tie_text)
        } else if is_lethal {
            (theme.bar_lethal_fill, theme.bar_win_text)
        } else {
            (theme.bar_win_fill, theme.bar_win_text)
        };

        p.rect_filled(seg_rect, CornerRadius::ZERO, fade(fill));
        p.line_segment(
            [
                Pos2::new(seg_rect.right(), seg_rect.top()),
                Pos2::new(seg_rect.right(), seg_rect.bottom()),
            ],
            Stroke::new(1.0, fade(theme.header_bg)),
        );
        if seg_w >= 24.0 {
            let txt = if dmg == 0 {
                "0".to_owned()
            } else {
                format!("{dmg:+}")
            };
            p.text(
                seg_rect.center(),
                Align2::CENTER_CENTER,
                txt,
                mono(9.5),
                fade(text_color),
            );
        }
        if pointer.is_some_and(|pos| seg_rect.contains(pos)) {
            hovered_bucket = Some((dmg, pct, seg_rect));
        }
        cursor_x += seg_w;
    }

    if let Some((dmg, pct, seg_rect)) = hovered_bucket {
        p.rect_stroke(
            seg_rect,
            CornerRadius::ZERO,
            Stroke::new(1.0, theme.text_primary),
            egui::StrokeKind::Inside,
        );
        let desc = if current_lang() == Language::Ru {
            if dmg > 0 {
                format!("Нанесёте {dmg} ур.: {pct:.1}%")
            } else if dmg < 0 {
                format!("Получите {} ур.: {pct:.1}%", dmg.unsigned_abs())
            } else {
                format!("Ничья (0 ур.): {pct:.1}%")
            }
        } else if dmg > 0 {
            format!("Deal {dmg} dmg: {pct:.1}%")
        } else if dmg < 0 {
            format!("Take {} dmg: {pct:.1}%", dmg.unsigned_abs())
        } else {
            format!("Tie (0 dmg): {pct:.1}%")
        };
        let tw = desc.len() as f32 * 6.5 + 14.0;
        let tx = (seg_rect.center().x - tw * 0.5).clamp(
            bar_rect.left(),
            (bar_rect.right() - tw).max(bar_rect.left()),
        );
        let tip = Rect::from_min_size(Pos2::new(tx, bar_rect.bottom() + 4.0), Vec2::new(tw, 19.0));
        egui::Area::new(Id::new("hdt_dmg_bucket_tooltip"))
            .order(Order::Tooltip)
            .fixed_pos(tip.min)
            .interactable(false)
            .show(ui.ctx(), |ui| {
                egui::Frame::new()
                    .fill(fade(theme.panel_bg))
                    .stroke(Stroke::new(1.0, fade(theme.divider)))
                    .corner_radius(CornerRadius::ZERO)
                    .inner_margin(egui::Margin::symmetric(6, 3))
                    .show(ui, |ui| {
                        ui.label(
                            egui::RichText::new(desc)
                                .font(mono(10.5))
                                .color(theme.text_primary),
                        );
                    });
            });
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_avg_dmg_cell(
    p: &egui::Painter,
    rect: Rect,
    rounding: CornerRadius,
    value: f32,
    range: (u8, u8),
    is_dealt: bool,
    alpha: f32,
    compact: bool,
    theme: &OddsBarTheme,
) {
    let fade = |c: Color32| c.gamma_multiply(alpha);
    p.rect_filled(rect, rounding, fade(theme.panel_bg));
    p.rect_stroke(
        rect,
        rounding,
        Stroke::new(1.0, fade(theme.divider)),
        egui::StrokeKind::Inside,
    );

    let nonzero = value >= 0.05 || range.0 > 0 || range.1 > 0;
    let label_col = match (is_dealt, nonzero) {
        (true, true) => theme.win_green,
        (true, false) => theme.win_muted,
        (false, true) => theme.loss_red,
        (false, false) => theme.loss_muted,
    };
    let val_col = if nonzero {
        theme.text_primary
    } else {
        theme.text_dim
    };

    let display = if range.0 > 0 || range.1 > 0 {
        if range.0 == range.1 {
            format!("{}", range.0)
        } else {
            format!("{}-{}", range.0, range.1)
        }
    } else if value >= 0.05 {
        format_avg_dmg(value)
    } else {
        "0".to_owned()
    };

    let dmg_label = match (is_dealt, compact) {
        (true, false) => t("DMG DEALT", "УРОН ВРАГУ"),
        (false, false) => t("DMG TAKEN", "УРОН ВАМ"),
        (true, true) => t("DEALT", "НАНЕС."),
        (false, true) => t("TAKEN", "ПОЛУЧ."),
    };
    p.text(
        Pos2::new(
            rect.center().x,
            rect.top() + if compact { 11.5 } else { 14.0 },
        ),
        Align2::CENTER_CENTER,
        dmg_label,
        sans_bold(if compact { 8.5 } else { 9.5 }),
        fade(label_col),
    );
    let val_font = if display.len() >= 4 {
        mono(if compact { 11.5 } else { 13.5 })
    } else {
        mono(if compact { 12.5 } else { 14.5 })
    };
    p.text(
        Pos2::new(
            rect.center().x,
            rect.top() + if compact { 27.0 } else { 33.0 },
        ),
        Align2::CENTER_CENTER,
        display,
        val_font,
        fade(val_col),
    );
}

fn format_pct(pct: f32) -> String {
    if pct <= 0.04 {
        "0%".to_owned()
    } else if pct >= 99.95 {
        "100%".to_owned()
    } else {
        format!("{pct:.1}%")
    }
}

fn format_avg_dmg(val: f32) -> String {
    if val <= 0.04 {
        "0".to_owned()
    } else if (val - val.round()).abs() < 0.05 {
        format!("{:.0}", val.round())
    } else {
        format!("{val:.1}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn collect_shape_text(shape: &egui::Shape, out: &mut Vec<String>) {
        match shape {
            egui::Shape::Text(ts) => out.push(ts.galley.text().to_owned()),
            egui::Shape::Vec(vec) => {
                for inner in vec {
                    collect_shape_text(inner, out);
                }
            }
            _ => {}
        }
    }

    fn collect_text(shapes: &[egui::epaint::ClippedShape]) -> Vec<String> {
        let mut out = Vec::new();
        for cs in shapes {
            collect_shape_text(&cs.shape, &mut out);
        }
        out
    }

    #[test]
    fn partial_fights_render_numeric_odds_and_subbar_tooltip() {
        let ctx = egui::Context::default();
        super::super::style::install_overlay_theme(&ctx);
        let game_rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0));
        let odds = CombatOdds {
            lethal_win_pct: 12.5,
            win_pct: 61.3,
            tie_pct: 10.2,
            loss_pct: 28.5,
            lethal_loss_pct: 4.1,
            avg_dealt: 9.4,
            avg_taken: 3.7,
            bar_phase: CombatBarPhase::CurrentCombat,
            avg_dmg_dealt: (9, 10),
            avg_dmg_taken: (3, 4),
            partial_effects: 2,
            calculating: false,
        };
        let details = vec![
            "Opponent Bassgill: unrevealed hand minion".to_owned(),
            "Friendly Secret: omitted".to_owned(),
        ];

        // Hover directly over the center sub-bar (`y = 46..68`).
        let hover_sub = Pos2::new(game_rect.center().x, 56.0);
        let run_frame = || {
            let input = egui::RawInput {
                screen_rect: Some(game_rect),
                ..Default::default()
            };
            let mut hit = OverlayHitRegions::new();
            ctx.run(input, |ctx| {
                show_odds_bar_with_style(
                    ctx,
                    game_rect,
                    OverlayPhase::Combat,
                    9,
                    odds,
                    &details,
                    Some(hover_sub),
                    1.0,
                    false,
                    &mut hit,
                );
            })
        };
        // Frame 1 measures Area bounds (sizing pass); Frame 2 paints real shapes.
        let _ = run_frame();
        let output = run_frame();

        let texts = collect_text(&output.shapes);
        assert!(texts.iter().any(|t| t == "61.3%"), "texts={texts:?}");
        assert!(texts.iter().any(|t| t == "10.2%"));
        assert!(texts.iter().any(|t| t == "28.5%"));
        assert!(texts.iter().any(|t| t == "DMG DEALT"));
        assert!(texts.iter().any(|t| t == "DMG TAKEN"));
        assert!(texts.iter().any(|t| t == "YOU LETHAL"));
        assert!(texts.iter().any(|t| t == "OPP LETHAL"));
        assert!(texts.iter().any(|t| t == "9-10"), "texts={texts:?}");
        assert!(texts.iter().any(|t| t == "3-4"), "texts={texts:?}");
        assert!(
            texts
                .iter()
                .any(|t| t.contains("Current Combat · ⚠ 2 partial"))
        );
        assert!(texts.iter().any(|t| t.contains("Omitted partial effects:")));
        assert!(texts.iter().any(|t| t.contains("Opponent Bassgill")));
    }

    #[test]
    fn non_combat_and_post_combat_phases_hide_odds_bar() {
        let ctx = egui::Context::default();
        super::super::style::install_overlay_theme(&ctx);
        let game_rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0));

        let mut hidden_hit = OverlayHitRegions::new();
        let hidden_out = ctx.run(
            egui::RawInput {
                screen_rect: Some(game_rect),
                ..Default::default()
            },
            |ctx| {
                show_odds_bar_with_style(
                    ctx,
                    game_rect,
                    OverlayPhase::GameOver,
                    9,
                    CombatOdds::late_combat_sample(),
                    &[],
                    None,
                    1.0,
                    false,
                    &mut hidden_hit,
                );
            },
        );
        assert!(
            hidden_out.shapes.is_empty(),
            "expected hidden bar for GameOver"
        );
        assert!(
            hidden_hit.regions.is_empty(),
            "expected no hit regions for GameOver"
        );

        for phase in [OverlayPhase::HeroSelect, OverlayPhase::Recruit] {
            let mut hit = OverlayHitRegions::new();
            let waiting = CombatOdds {
                bar_phase: CombatBarPhase::Waiting,
                ..CombatOdds::default()
            };
            let mut run_once = || {
                hit = OverlayHitRegions::new();
                ctx.run(
                    egui::RawInput {
                        screen_rect: Some(game_rect),
                        ..Default::default()
                    },
                    |ctx| {
                        show_odds_bar_with_style(
                            ctx,
                            game_rect,
                            phase,
                            9,
                            waiting,
                            &[],
                            None,
                            1.0,
                            false,
                            &mut hit,
                        );
                    },
                )
            };
            let _ = run_once();
            let output = run_once();
            let texts = collect_text(&output.shapes);
            assert!(
                texts.iter().any(|t| t == "Waiting for combat"),
                "expected Waiting for combat for {phase:?}, got {texts:?}"
            );
            assert_eq!(hit.regions.len(), 1);
            let rect = hit.regions[0];
            assert!(rect.height() <= 24.0, "height={}", rect.height());
            assert!(
                (rect.top() - game_rect.top()).abs() <= 4.0,
                "top={} game_top={}",
                rect.top(),
                game_rect.top()
            );
        }
    }

    #[test]
    fn recruit_phase_shows_last_combat_odds_bar() {
        let ctx = egui::Context::default();
        super::super::style::install_overlay_theme(&ctx);
        let game_rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0));
        let odds = CombatOdds {
            bar_phase: CombatBarPhase::PreviousCombat,
            ..CombatOdds::late_combat_sample()
        };
        let run_frame = || {
            let mut hit = OverlayHitRegions::new();
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(game_rect),
                    ..Default::default()
                },
                |ctx| {
                    show_odds_bar_with_style(
                        ctx,
                        game_rect,
                        OverlayPhase::Recruit,
                        9,
                        odds,
                        &[],
                        None,
                        1.0,
                        false,
                        &mut hit,
                    );
                },
            );
            (out, hit)
        };
        let _ = run_frame();
        let (output, hit) = run_frame();
        let texts = collect_text(&output.shapes);
        assert!(texts.iter().any(|t| t == "68.4%"), "texts={texts:?}");
        assert!(texts.iter().any(|t| t == "Last Combat"), "texts={texts:?}");
        assert!(!hit.regions.is_empty());
    }

    #[test]
    fn simulator_odds_hud_renders_coinflip_tooltip_and_damage_bar_in_both_themes() {
        for dark_mode in [true, false] {
            let ctx = egui::Context::default();
            super::super::style::install_overlay_theme(&ctx);
            let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 500.0));
            let odds = CombatOdds::late_combat_sample();
            let buckets = [(-12_i16, 22.5_f32), (0, 9.1), (11, 54.2), (18, 14.2)];

            // Hover over center cell of HUD (top-center of Panel)
            let hover_center = Pos2::new(screen.center().x, 30.0);
            let run_once = || {
                let mut out_hud = None;
                let out = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            out_hud = Some(paint_odds_hud_in_ui(
                                ui,
                                odds,
                                "10k sims · 4.2 ms",
                                &[],
                                Some(hover_center),
                                OddsBarStyle {
                                    alpha: 1.0,
                                    compact: false,
                                    dark_mode,
                                },
                                Some(OddsBarExtras {
                                    status_override: Some("10k sims · 4.2 ms"),
                                    coinflip_split: Some((Some(71.0), Some(52.0))),
                                    damage_buckets: &buckets,
                                    opponent_hp: 15,
                                    friendly_hp: 30,
                                    damage_bar_width: Some(540.0),
                                }),
                            ));
                        });
                    },
                );
                (out, out_hud.unwrap())
            };
            let _ = run_once();
            let (output, hud_out) = run_once();
            let texts = collect_text(&output.shapes);
            assert!(hud_out.total_rect.width() >= 514.0);
            assert!(texts.iter().any(|t| t == "68.4%"), "texts={texts:?}");
            assert!(texts.iter().any(|t| t == "10k sims · 4.2 ms"));
            assert!(texts.iter().any(|t| t.contains("Attack 1st: 71.0%")));
            assert!(texts.iter().any(|t| t == "+18" || t == "+11"));
        }
    }
}
