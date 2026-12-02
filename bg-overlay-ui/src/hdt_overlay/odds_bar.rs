use super::{
    hit_regions::OverlayHitRegions,
    pool::{CombatBarPhase, CombatOdds, OverlayPhase},
    style::{
        DIVIDER, HEADER_BG, LOSS_RED, PANEL_BG, ROW_SEP, TEXT_DIM, TEXT_LIGHT, TEXT_WHITE,
        TIE_GRAY, WIN_GREEN, mono, sans, sans_bold,
    },
};
use crate::i18n::{Language, current_lang, t};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, Id, Order, Pos2, Rect, Sense, Stroke, Vec2,
};
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

const PARTIAL_AMBER: Color32 = Color32::from_rgb(0xE8, 0xB8, 0x4B);
const TIMER_CORAL: Color32 = Color32::from_rgb(0xFF, 0x7A, 0x59);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OddsDisplayMode {
    #[default]
    Always,
    ShopOnly,
    HoverOnly,
    Off,
}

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
    tie_gray: Color32,
    loss_red: Color32,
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
                tie_gray: TIE_GRAY,
                loss_red: LOSS_RED,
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
                tie_gray: Color32::from_rgb(0x55, 0x55, 0x55),
                loss_red: Color32::from_rgb(0xC6, 0x28, 0x28),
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
    let wing_w = if compact { 84.0_f32 } else { 96.0_f32 };
    let center_w = if compact { 186.0_f32 } else { 216.0_f32 };
    let top_h = if compact { 38.0_f32 } else { 44.0_f32 };
    let sub_h = if compact { 16.0_f32 } else { 18.0_f32 };
    let hud_w = wing_w * 2.0 + center_w;
    let total_w = damage_bar_width.map_or(hud_w, |w| w.max(hud_w));
    let dmg_h = if has_damage_bar { 24.0_f32 } else { 0.0_f32 };
    Vec2::new(total_w, top_h + sub_h + dmg_h)
}

/// Renders the top-center Combat Odds bar flush to `y = game_rect.top()`.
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
/// `opacity` (`0.2..=1.0`), and `compact` layout (defaults to `OddsDisplayMode::Always`).
#[allow(clippy::too_many_arguments)]
pub fn show_odds_bar_with_style(
    ctx: &egui::Context,
    game_rect: Rect,
    phase: OverlayPhase,
    turn: u8,
    odds: CombatOdds,
    partial_details: &[String],
    external_cursor: Option<Pos2>,
    opacity: f32,
    compact: bool,
    hit_regions: &mut OverlayHitRegions,
) {
    show_odds_bar_with_mode(
        ctx,
        game_rect,
        phase,
        turn,
        odds,
        partial_details,
        external_cursor,
        opacity,
        compact,
        OddsDisplayMode::Always,
        hit_regions,
    );
}

#[derive(Clone, Copy)]
struct CombatTimerAnchor {
    turn: u8,
    total_secs: u16,
    started_at: Instant,
}

fn combat_timer_color(total_secs: u16, theme: &OddsBarTheme) -> Color32 {
    if total_secs >= 45 {
        TIMER_CORAL
    } else {
        theme.text_dim
    }
}

fn resolve_combat_timer(
    ctx: &egui::Context,
    phase: OverlayPhase,
    turn: u8,
    combat_est_secs: Option<u16>,
    show_combat_timer: bool,
) -> Option<(u16, u16)> {
    let id = Id::new("cinder_combat_timer_anchor");
    let Some(total_secs) = combat_est_secs.filter(|&s| s > 0) else {
        ctx.data_mut(|d| d.remove::<CombatTimerAnchor>(id));
        return None;
    };
    if !show_combat_timer || phase != OverlayPhase::Combat {
        ctx.data_mut(|d| d.remove::<CombatTimerAnchor>(id));
        return None;
    }
    let anchor = ctx.data_mut(|d| {
        let next = match d.get_temp::<CombatTimerAnchor>(id) {
            // GameState often advances `turn` by +1 (to the upcoming Recruit round) while
            // visual_phase is still Combat; keep the original anchor until phase leaves Combat.
            Some(prev) if prev.turn == turn || turn == prev.turn.saturating_add(1) => {
                CombatTimerAnchor {
                    turn: prev.turn,
                    total_secs,
                    started_at: prev.started_at,
                }
            }
            _ => CombatTimerAnchor {
                turn,
                total_secs,
                started_at: Instant::now(),
            },
        };
        d.insert_temp(id, next);
        next
    });
    let elapsed = anchor
        .started_at
        .elapsed()
        .as_secs()
        .min(u64::from(u16::MAX)) as u16;
    let remaining = anchor.total_secs.saturating_sub(elapsed);
    if remaining > 0 {
        ctx.request_repaint_after(Duration::from_secs(1));
    }
    Some((remaining, anchor.total_secs))
}

fn paint_standalone_combat_timer_pill(
    ctx: &egui::Context,
    game_rect: Rect,
    remaining: u16,
    total_secs: u16,
    opacity: f32,
    compact: bool,
    hit_regions: &mut OverlayHitRegions,
) {
    let alpha = opacity.clamp(0.2, 1.0);
    let theme = OddsBarTheme::of(true);
    let fade = |c: Color32| c.gamma_multiply(alpha);
    let pill_w = if compact { 112.0_f32 } else { 132.0_f32 };
    let pill_h = if compact { 20.0_f32 } else { 24.0_f32 };
    let pill_rect = Rect::from_min_size(
        Pos2::new(
            (game_rect.center().x - pill_w * 0.5).round(),
            game_rect.top(),
        ),
        Vec2::new(pill_w, pill_h),
    );
    hit_regions.push(pill_rect);
    let label = if current_lang() == Language::Ru {
        format!("Бой ~{remaining}с")
    } else {
        format!("Combat ~{remaining}s")
    };
    let text_color = if total_secs >= 45 {
        TIMER_CORAL
    } else {
        theme.text_light
    };
    egui::Area::new(Id::new("hdt_combat_timer_pill"))
        .order(Order::Foreground)
        .fixed_pos(pill_rect.min)
        .interactable(false)
        .show(ctx, |ui| {
            let (rect, _) = ui.allocate_exact_size(pill_rect.size(), Sense::hover());
            let p = ui.painter();
            p.rect_filled(rect, CornerRadius::ZERO, fade(theme.panel_bg));
            p.rect_stroke(
                rect,
                CornerRadius::ZERO,
                Stroke::new(1.0, fade(theme.divider)),
                egui::StrokeKind::Inside,
            );
            p.text(
                rect.center(),
                Align2::CENTER_CENTER,
                label,
                mono(if compact { 10.0 } else { 11.0 }),
                fade(text_color),
            );
        });
}

/// Renders the top-center Combat Odds bar respecting the configured `OddsDisplayMode`.
#[allow(clippy::too_many_arguments)]
pub fn show_odds_bar_with_mode(
    ctx: &egui::Context,
    game_rect: Rect,
    phase: OverlayPhase,
    turn: u8,
    odds: CombatOdds,
    partial_details: &[String],
    external_cursor: Option<Pos2>,
    opacity: f32,
    compact: bool,
    mode: OddsDisplayMode,
    hit_regions: &mut OverlayHitRegions,
) {
    show_odds_bar_full(
        ctx,
        game_rect,
        phase,
        turn,
        odds,
        partial_details,
        external_cursor,
        opacity,
        compact,
        mode,
        None,
        false,
        hit_regions,
    );
}

/// Renders the top-center Combat Odds bar plus optional passive Combat Timer countdown.
#[allow(clippy::too_many_arguments)]
pub fn show_odds_bar_full(
    ctx: &egui::Context,
    game_rect: Rect,
    phase: OverlayPhase,
    turn: u8,
    odds: CombatOdds,
    partial_details: &[String],
    external_cursor: Option<Pos2>,
    opacity: f32,
    compact: bool,
    mode: OddsDisplayMode,
    combat_est_secs: Option<u16>,
    show_combat_timer: bool,
    hit_regions: &mut OverlayHitRegions,
) {
    let timer_info = resolve_combat_timer(ctx, phase, turn, combat_est_secs, show_combat_timer);
    if phase == OverlayPhase::GameOver {
        return;
    }
    if mode == OddsDisplayMode::Off
        || (mode == OddsDisplayMode::ShopOnly && phase == OverlayPhase::Combat)
    {
        if let Some((remaining, total)) = timer_info {
            paint_standalone_combat_timer_pill(
                ctx,
                game_rect,
                remaining,
                total,
                opacity,
                compact,
                hit_regions,
            );
        }
        return;
    }
    if odds.bar_phase == CombatBarPhase::Waiting {
        if let Some((remaining, total)) = timer_info {
            paint_standalone_combat_timer_pill(
                ctx,
                game_rect,
                remaining,
                total,
                opacity,
                compact,
                hit_regions,
            );
            return;
        }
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
        if let Some((remaining, total)) = timer_info {
            paint_standalone_combat_timer_pill(
                ctx,
                game_rect,
                remaining,
                total,
                opacity,
                compact,
                hit_regions,
            );
        }
        return;
    }

    let full_size = odds_hud_size(compact, false, None);
    let origin_x = (game_rect.center().x - full_size.x * 0.5).round();
    let origin_y = game_rect.top();
    let full_rect = Rect::from_min_size(Pos2::new(origin_x, origin_y), full_size);

    if mode == OddsDisplayMode::HoverOnly {
        let pill_w = if compact { 164.0_f32 } else { 196.0_f32 };
        let pill_h = if compact { 20.0_f32 } else { 24.0_f32 };
        let pill_rect = Rect::from_min_size(
            Pos2::new((game_rect.center().x - pill_w * 0.5).round(), origin_y),
            Vec2::new(pill_w, pill_h),
        );
        let pointer = external_cursor.or_else(|| ctx.input(|i| i.pointer.hover_pos()));
        let hover_id = Id::new("hdt_odds_hover_expanded");
        let was_expanded = ctx.data_mut(|d| d.get_temp::<bool>(hover_id).unwrap_or(false));
        let expanded = if was_expanded {
            pointer.is_some_and(|p| full_rect.contains(p))
        } else {
            pointer.is_some_and(|p| pill_rect.contains(p))
        };
        ctx.data_mut(|d| d.insert_temp(hover_id, expanded));

        if !expanded {
            let alpha = opacity.clamp(0.2, 1.0);
            let theme = OddsBarTheme::of(true);
            let fade = |c: Color32| c.gamma_multiply(alpha);
            hit_regions.push(pill_rect);
            egui::Area::new(Id::new("hdt_odds_hover_pill"))
                .order(Order::Foreground)
                .fixed_pos(pill_rect.min)
                .interactable(false)
                .show(ctx, |ui| {
                    let (rect, _) = ui.allocate_exact_size(pill_rect.size(), Sense::hover());
                    let p = ui.painter();
                    p.rect_filled(rect, CornerRadius::ZERO, fade(theme.panel_bg));
                    p.rect_stroke(
                        rect,
                        CornerRadius::ZERO,
                        Stroke::new(1.0, fade(theme.divider)),
                        egui::StrokeKind::Inside,
                    );
                    let hover_label = if let Some((remaining, _)) = timer_info {
                        if current_lang() == Language::Ru {
                            format!("Шансы · ~{remaining}с")
                        } else {
                            format!("Odds · ~{remaining}s")
                        }
                    } else {
                        t("Hover for odds", "Наведите · шансы").to_owned()
                    };
                    p.text(
                        rect.center(),
                        Align2::CENTER_CENTER,
                        hover_label,
                        mono(if compact { 10.0 } else { 11.0 }),
                        fade(theme.text_light),
                    );
                });
            return;
        }
    }

    let alpha = opacity.clamp(0.2, 1.0);
    let effective_phase = if phase == OverlayPhase::Combat {
        CombatBarPhase::CurrentCombat
    } else {
        CombatBarPhase::PreviousCombat
    };
    hit_regions.push(full_rect);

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
            if effective_phase == CombatBarPhase::CurrentCombat
                && let Some((remaining, total)) = timer_info
            {
                let theme = OddsBarTheme::of(true);
                let fade = |c: Color32| c.gamma_multiply(alpha);
                let pad_x = if compact { 7.0_f32 } else { 9.0_f32 };
                let label = if current_lang() == Language::Ru {
                    format!("~{remaining}с")
                } else {
                    format!("~{remaining}s")
                };
                ui.painter().text(
                    Pos2::new(
                        hud_out.sub_rect.right() - pad_x,
                        hud_out.sub_rect.center().y,
                    ),
                    Align2::RIGHT_CENTER,
                    label,
                    mono(if compact { 9.5 } else { 10.5 }),
                    fade(combat_timer_color(total, &theme)),
                );
            }
            partial_tip_rect = hud_out.partial_tip_rect;
        });
    if let Some(tip_rect) = partial_tip_rect {
        hit_regions.push(tip_rect);
    }
}

/// Returns the turn counter chip geometry and renders `TURN N` / `ХОД N` cleanly above the
/// left-edge leaderboard when active (`turn > 0` during `Recruit` or `Combat`).
pub fn turn_counter_rect(game_rect: Rect, turn: u8, compact: bool) -> Rect {
    let scale = (game_rect.height() / 1080.0).clamp(0.75, 1.45);
    let h = if compact { 20.0 } else { 24.0 } * scale;
    let w = (if turn >= 10 {
        if compact { 76.0 } else { 88.0 }
    } else if compact {
        68.0
    } else {
        80.0
    }) * scale;
    let x = (game_rect.left() + game_rect.width() * 0.122).round();
    let y = (game_rect.top() + game_rect.height() * 0.112).round();
    Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, h))
}

pub fn show_turn_counter(
    ctx: &egui::Context,
    game_rect: Rect,
    phase: OverlayPhase,
    turn: u8,
    opacity: f32,
    compact: bool,
) -> Option<Rect> {
    show_turn_counter_in_lang(
        ctx,
        game_rect,
        phase,
        turn,
        opacity,
        compact,
        current_lang(),
    )
}

fn show_turn_counter_in_lang(
    ctx: &egui::Context,
    game_rect: Rect,
    phase: OverlayPhase,
    turn: u8,
    opacity: f32,
    compact: bool,
    lang: Language,
) -> Option<Rect> {
    if turn == 0 || matches!(phase, OverlayPhase::HeroSelect | OverlayPhase::GameOver) {
        return None;
    }
    let rect = turn_counter_rect(game_rect, turn, compact);
    let theme = OddsBarTheme::of(true);
    let alpha = opacity.clamp(0.2, 1.0);
    let scale = (game_rect.height() / 1080.0).clamp(0.75, 1.45);
    let label = if lang == Language::Ru {
        format!("ХОД {turn}")
    } else {
        format!("TURN {turn}")
    };

    egui::Area::new(Id::new("hdt_turn_counter"))
        .order(Order::Foreground)
        .fixed_pos(rect.min)
        .interactable(false)
        .show(ctx, |ui| {
            ui.set_opacity(alpha);
            let (allocated, _) = ui.allocate_exact_size(rect.size(), Sense::hover());
            let p = ui.painter();
            p.rect_filled(allocated, CornerRadius::ZERO, theme.panel_bg);
            p.rect_stroke(
                allocated,
                CornerRadius::ZERO,
                Stroke::new(1.0, theme.divider),
                egui::StrokeKind::Inside,
            );
            p.text(
                allocated.center(),
                Align2::CENTER_CENTER,
                label,
                mono((if compact { 10.5 } else { 11.5 }) * scale),
                theme.text_primary,
            );
        });
    Some(rect)
}

/// Renders the top-center Tight Foveal Strip Odds HUD inline inside any `egui::Ui`.
/// Shared verbatim between the live in-game HUD overlay (`dark_mode: true`, `extras: None`),
/// Match Overview (`extras: Some(...)`), and the Simulator tabletop (`extras: Some(...)`).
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

    let wing_w = if compact { 84.0_f32 } else { 96.0_f32 };
    let center_w = if compact { 186.0_f32 } else { 216.0_f32 };
    let top_h = if compact { 38.0_f32 } else { 44.0_f32 };
    let sub_h = if compact { 16.0_f32 } else { 18.0_f32 };
    let hud_w = wing_w * 2.0 + center_w;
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
    let panel_rect = Rect::from_min_size(
        Pos2::new(hud_left, outer.top()),
        Vec2::new(hud_w, total_hud_h),
    );

    p.rect_filled(panel_rect, rounding, fade(theme.panel_bg));
    p.rect_stroke(
        panel_rect,
        rounding,
        Stroke::new(1.0, fade(theme.divider)),
        egui::StrokeKind::Inside,
    );

    let show_pending_dashes =
        odds.calculating && odds.win_pct == 0.0 && odds.tie_pct == 0.0 && odds.loss_pct == 0.0;

    // Wing geometry & horizontal row positions
    let pad_x = if compact { 7.0_f32 } else { 9.0_f32 };
    let row1_y = panel_rect.top() + top_h * 0.30;
    let row2_y = panel_rect.top() + top_h * 0.72;
    let wing_label_size = 8.5_f32;
    let wing_val_size = if compact { 10.0_f32 } else { 11.0_f32 };

    // Left wing: DEALT / KILL
    let left_vx = (hud_left + wing_w).floor() + 0.5;
    p.line_segment(
        [
            Pos2::new(left_vx, panel_rect.top() + 1.0),
            Pos2::new(left_vx, panel_rect.top() + top_h),
        ],
        Stroke::new(1.0, fade(theme.row_sep)),
    );
    let (dealt_str, dealt_nonzero) = format_dmg_range(odds.avg_dealt, odds.avg_dmg_dealt);
    p.text(
        Pos2::new(hud_left + pad_x, row1_y),
        Align2::LEFT_CENTER,
        t("DEALT", "УРОН"),
        sans_bold(wing_label_size),
        fade(theme.text_light),
    );
    p.text(
        Pos2::new(hud_left + wing_w - pad_x, row1_y),
        Align2::RIGHT_CENTER,
        if show_pending_dashes {
            "—".to_owned()
        } else {
            dealt_str
        },
        mono(wing_val_size),
        fade(if !show_pending_dashes && dealt_nonzero {
            theme.text_primary
        } else {
            theme.text_dim
        }),
    );

    p.text(
        Pos2::new(hud_left + pad_x, row2_y),
        Align2::LEFT_CENTER,
        t("KILL", "УБИЛ"),
        sans_bold(wing_label_size),
        fade(theme.text_light),
    );
    p.text(
        Pos2::new(hud_left + wing_w - pad_x, row2_y),
        Align2::RIGHT_CENTER,
        if show_pending_dashes {
            "—".to_owned()
        } else {
            format_pct(odds.lethal_win_pct)
        },
        mono(wing_val_size),
        fade(if !show_pending_dashes && odds.lethal_win_pct > 0.05 {
            theme.win_green
        } else {
            theme.text_dim
        }),
    );

    // Center trio: WIN / TIE / LOSS (3 equal columns, no inner dividers)
    let center_left = hud_left + wing_w;
    let col_w = center_w / 3.0;
    let trio_label_y = panel_rect.top() + if compact { 11.0 } else { 12.5 };
    let trio_val_y = panel_rect.top() + if compact { 26.5 } else { 30.5 };
    let trio_label_size = if compact { 8.5 } else { 9.0 };
    let trio: [(&str, Color32, f32, Color32, f32); 3] = [
        (
            t("WIN", "ПОБЕДА"),
            theme.win_green,
            odds.win_pct,
            theme.win_green,
            if compact { 14.0 } else { 16.0 },
        ),
        (
            t("TIE", "НИЧЬЯ"),
            theme.text_light,
            odds.tie_pct,
            theme.tie_gray,
            if compact { 11.5 } else { 13.0 },
        ),
        (
            t("LOSS", "ПОРАЖ."),
            theme.loss_red,
            odds.loss_pct,
            theme.loss_red,
            if compact { 14.0 } else { 16.0 },
        ),
    ];
    for (idx, (label, label_col, pct, val_col, val_size)) in trio.into_iter().enumerate() {
        let cx = center_left + (idx as f32 + 0.5) * col_w;
        p.text(
            Pos2::new(cx, trio_label_y),
            Align2::CENTER_CENTER,
            label,
            sans_bold(trio_label_size),
            fade(label_col),
        );
        p.text(
            Pos2::new(cx, trio_val_y),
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

    // Right wing: TKN / DIE
    let right_left = center_left + center_w;
    let right_vx = right_left.floor() + 0.5;
    p.line_segment(
        [
            Pos2::new(right_vx, panel_rect.top() + 1.0),
            Pos2::new(right_vx, panel_rect.top() + top_h),
        ],
        Stroke::new(1.0, fade(theme.row_sep)),
    );
    let (taken_str, taken_nonzero) = format_dmg_range(odds.avg_taken, odds.avg_dmg_taken);
    p.text(
        Pos2::new(right_left + pad_x, row1_y),
        Align2::LEFT_CENTER,
        t("TKN", "ПОЛ."),
        sans_bold(wing_label_size),
        fade(theme.text_light),
    );
    p.text(
        Pos2::new(panel_rect.right() - pad_x, row1_y),
        Align2::RIGHT_CENTER,
        if show_pending_dashes {
            "—".to_owned()
        } else {
            taken_str
        },
        mono(wing_val_size),
        fade(if !show_pending_dashes && taken_nonzero {
            theme.text_primary
        } else {
            theme.text_dim
        }),
    );

    p.text(
        Pos2::new(right_left + pad_x, row2_y),
        Align2::LEFT_CENTER,
        t("DIE", "УМЕР"),
        sans_bold(wing_label_size),
        fade(theme.text_light),
    );
    p.text(
        Pos2::new(panel_rect.right() - pad_x, row2_y),
        Align2::RIGHT_CENTER,
        if show_pending_dashes {
            "—".to_owned()
        } else {
            format_pct(odds.lethal_loss_pct)
        },
        mono(wing_val_size),
        fade(if !show_pending_dashes && odds.lethal_loss_pct > 0.05 {
            theme.loss_red
        } else {
            theme.text_dim
        }),
    );

    // Centered bottom sub-bar across full panel width
    let chosen_status = extras
        .and_then(|e| e.status_override)
        .unwrap_or(base_status);
    let sub_y = (panel_rect.top() + top_h).floor() + 0.5;
    let sub_rect = Rect::from_min_max(
        Pos2::new(panel_rect.left() + 1.0, sub_y),
        Pos2::new(panel_rect.right() - 1.0, panel_rect.bottom() - 1.0),
    );
    p.rect_filled(sub_rect, CornerRadius::ZERO, fade(theme.header_bg));
    p.line_segment(
        [
            Pos2::new(panel_rect.left() + 1.0, sub_y),
            Pos2::new(panel_rect.right() - 1.0, sub_y),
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
        mono(if compact { 9.5 } else { 10.5 }),
        status_color,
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

    let top_body_rect = Rect::from_min_size(panel_rect.min, Vec2::new(hud_w, top_h));
    if let Some((first_pct, second_pct)) = extras.and_then(|e| e.coinflip_split)
        && (first_pct.is_some() || second_pct.is_some())
        && pointer.is_some_and(|pos| top_body_rect.contains(pos))
    {
        let fmt_pct = |v: Option<f32>| v.map_or_else(|| "—".to_owned(), |val| format!("{val:.1}%"));
        let tip_txt = format!(
            "{}: {} · {}: {}",
            t("Attack 1st", "Атака 1-м"),
            fmt_pct(first_pct),
            t("Attack 2nd", "Атака 2-м"),
            fmt_pct(second_pct)
        );
        paint_coinflip_tooltip(ui.ctx(), panel_rect, &tip_txt, alpha, &theme);
    }

    if has_damage_bar {
        let extra = extras.unwrap();
        let bar_rect = Rect::from_center_size(
            Pos2::new(
                outer.center().x,
                panel_rect.bottom() + dmg_gap + dmg_h * 0.5,
            ),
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

fn format_dmg_range(value: f32, range: (u8, u8)) -> (String, bool) {
    let nonzero = value >= 0.05 || range.0 > 0 || range.1 > 0;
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
    (display, nonzero)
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

        // Hover directly over the center sub-bar (`y = 44..62`).
        let hover_sub = Pos2::new(game_rect.center().x, 53.0);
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
        assert!(texts.iter().any(|t| t == "12.5%"));
        assert!(texts.iter().any(|t| t == "4.1%"));
        assert!(texts.iter().any(|t| t == "DEALT"));
        assert!(texts.iter().any(|t| t == "KILL"));
        assert!(texts.iter().any(|t| t == "WIN"));
        assert!(texts.iter().any(|t| t == "TIE"));
        assert!(texts.iter().any(|t| t == "LOSS"));
        assert!(texts.iter().any(|t| t == "TKN"));
        assert!(texts.iter().any(|t| t == "DIE"));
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
                                "Simulated Combat",
                                &[],
                                Some(hover_center),
                                OddsBarStyle {
                                    alpha: 1.0,
                                    compact: false,
                                    dark_mode,
                                },
                                Some(OddsBarExtras {
                                    status_override: Some("Simulated Combat"),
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
            assert!(hud_out.total_rect.width() >= 408.0);
            assert!(texts.iter().any(|t| t == "68.4%"), "texts={texts:?}");
            assert!(texts.iter().any(|t| t == "Simulated Combat"));
            assert!(texts.iter().any(|t| t.contains("Attack 1st: 71.0%")));
            assert!(texts.iter().any(|t| t == "+18" || t == "+11"));
        }
    }

    #[test]
    fn zero_lethal_renders_zero_percent_not_dash() {
        let ctx = egui::Context::default();
        super::super::style::install_overlay_theme(&ctx);
        let game_rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0));
        let odds = CombatOdds {
            lethal_win_pct: 0.0,
            win_pct: 52.3,
            tie_pct: 11.4,
            loss_pct: 36.3,
            lethal_loss_pct: 0.0,
            avg_dealt: 6.2,
            avg_taken: 4.1,
            bar_phase: CombatBarPhase::CurrentCombat,
            avg_dmg_dealt: (5, 8),
            avg_dmg_taken: (3, 5),
            partial_effects: 0,
            calculating: false,
        };
        let mut hit = OverlayHitRegions::new();
        let mut run = || {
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
                        OverlayPhase::Combat,
                        5,
                        odds,
                        &[],
                        None,
                        1.0,
                        false,
                        &mut hit,
                    );
                },
            )
        };
        let _ = run();
        let out = run();
        let texts = collect_text(&out.shapes);
        let zero_count = texts.iter().filter(|t| t.as_str() == "0%").count();
        assert!(
            zero_count >= 2,
            "expected 0% for both kill and die: {texts:?}"
        );
        assert!(
            !texts.iter().any(|t| t == "—"),
            "expected no em-dash when not calculating: {texts:?}"
        );
    }

    #[test]
    fn odds_display_modes_respect_off_shop_only_and_hover_only() {
        let game_rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0));
        let combat_odds = CombatOdds {
            bar_phase: CombatBarPhase::CurrentCombat,
            ..CombatOdds::late_combat_sample()
        };
        let recruit_odds = CombatOdds {
            bar_phase: CombatBarPhase::PreviousCombat,
            ..CombatOdds::late_combat_sample()
        };

        // 1. Off: hidden in both Combat and Recruit
        for (phase, odds) in [
            (OverlayPhase::Combat, combat_odds),
            (OverlayPhase::Recruit, recruit_odds),
        ] {
            let ctx = egui::Context::default();
            super::super::style::install_overlay_theme(&ctx);
            let mut hit = OverlayHitRegions::new();
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(game_rect),
                    ..Default::default()
                },
                |ctx| {
                    show_odds_bar_with_mode(
                        ctx,
                        game_rect,
                        phase,
                        9,
                        odds,
                        &[],
                        None,
                        1.0,
                        false,
                        OddsDisplayMode::Off,
                        &mut hit,
                    );
                },
            );
            assert!(out.shapes.is_empty());
            assert!(hit.regions.is_empty());
        }

        // 2. ShopOnly: hidden during Combat, visible in Recruit
        {
            let ctx = egui::Context::default();
            super::super::style::install_overlay_theme(&ctx);
            let mut hit = OverlayHitRegions::new();
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(game_rect),
                    ..Default::default()
                },
                |ctx| {
                    show_odds_bar_with_mode(
                        ctx,
                        game_rect,
                        OverlayPhase::Combat,
                        9,
                        combat_odds,
                        &[],
                        None,
                        1.0,
                        false,
                        OddsDisplayMode::ShopOnly,
                        &mut hit,
                    );
                },
            );
            assert!(out.shapes.is_empty());
            assert!(hit.regions.is_empty());

            let mut run_recruit = || {
                hit = OverlayHitRegions::new();
                ctx.run(
                    egui::RawInput {
                        screen_rect: Some(game_rect),
                        ..Default::default()
                    },
                    |ctx| {
                        show_odds_bar_with_mode(
                            ctx,
                            game_rect,
                            OverlayPhase::Recruit,
                            9,
                            recruit_odds,
                            &[],
                            None,
                            1.0,
                            false,
                            OddsDisplayMode::ShopOnly,
                            &mut hit,
                        );
                    },
                )
            };
            let _ = run_recruit();
            let out_recruit = run_recruit();
            let texts = collect_text(&out_recruit.shapes);
            assert!(texts.iter().any(|t| t == "68.4%"), "texts={texts:?}");
            assert!(texts.iter().any(|t| t == "Last Combat"), "texts={texts:?}");
        }

        // 3. HoverOnly: collapsed pill initially -> expands on pill hover -> stays expanded
        // inside full strip -> collapses when cursor leaves.
        {
            let ctx = egui::Context::default();
            super::super::style::install_overlay_theme(&ctx);
            let run_cursor = |cursor: Option<Pos2>| {
                let mut hit = OverlayHitRegions::new();
                let out = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(game_rect),
                        ..Default::default()
                    },
                    |ctx| {
                        show_odds_bar_with_mode(
                            ctx,
                            game_rect,
                            OverlayPhase::Combat,
                            9,
                            combat_odds,
                            &[],
                            cursor,
                            1.0,
                            false,
                            OddsDisplayMode::HoverOnly,
                            &mut hit,
                        );
                    },
                );
                collect_text(&out.shapes)
            };

            let _ = run_cursor(None);
            let collapsed = run_cursor(None);
            assert!(
                collapsed.iter().any(|t| t == "Hover for odds"),
                "collapsed={collapsed:?}"
            );
            assert!(!collapsed.iter().any(|t| t == "68.4%"));

            // Hover the pill at top center
            let _ = run_cursor(Some(Pos2::new(game_rect.center().x, 10.0)));
            let expanded = run_cursor(Some(Pos2::new(game_rect.center().x, 10.0)));
            assert!(
                expanded.iter().any(|t| t == "68.4%"),
                "expanded={expanded:?}"
            );
            assert!(expanded.iter().any(|t| t == "Current Combat"));

            // Move pointer lower inside full strip (y = 50, still inside 62px height strip)
            let still_expanded = run_cursor(Some(Pos2::new(game_rect.center().x + 140.0, 50.0)));
            assert!(
                still_expanded.iter().any(|t| t == "68.4%"),
                "still_expanded={still_expanded:?}"
            );

            // Move cursor outside strip -> collapses back to pill
            let _ = run_cursor(Some(Pos2::new(100.0, 400.0)));
            let recollapsed = run_cursor(Some(Pos2::new(100.0, 400.0)));
            assert!(
                recollapsed.iter().any(|t| t == "Hover for odds"),
                "recollapsed={recollapsed:?}"
            );
            assert!(!recollapsed.iter().any(|t| t == "68.4%"));
        }
    }

    #[test]
    fn turn_counter_renders_in_both_languages_and_hides_when_inactive() {
        let ctx = egui::Context::default();
        super::super::style::install_overlay_theme(&ctx);
        let game_rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(1920.0, 1080.0));
        assert!(
            show_turn_counter(&ctx, game_rect, OverlayPhase::HeroSelect, 1, 1.0, false).is_none()
        );
        assert!(show_turn_counter(&ctx, game_rect, OverlayPhase::Recruit, 0, 1.0, false).is_none());
        assert!(
            show_turn_counter(&ctx, game_rect, OverlayPhase::GameOver, 10, 1.0, false).is_none()
        );

        for (lang, expected) in [(Language::En, "TURN 11"), (Language::Ru, "ХОД 11")] {
            let render = || {
                ctx.run(
                    egui::RawInput {
                        screen_rect: Some(game_rect),
                        ..Default::default()
                    },
                    |ctx| {
                        let rect = show_turn_counter_in_lang(
                            ctx,
                            game_rect,
                            OverlayPhase::Recruit,
                            11,
                            0.92,
                            false,
                            lang,
                        );
                        assert!(rect.is_some());
                    },
                )
            };
            let _ = render();
            let out = render();
            let texts = collect_text(&out.shapes);
            assert!(
                texts.iter().any(|t| t == expected),
                "expected {expected} in {texts:?}"
            );
        }
    }

    #[test]
    fn combat_timer_renders_inline_and_standalone_and_respects_disable_toggle() {
        let ctx = egui::Context::default();
        super::super::style::install_overlay_theme(&ctx);
        let game_rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(1920.0, 1080.0));
        let odds = CombatOdds {
            bar_phase: CombatBarPhase::CurrentCombat,
            win_pct: 60.0,
            tie_pct: 10.0,
            loss_pct: 30.0,
            ..CombatOdds::default()
        };

        let run_bar = |turn: u8, mode: OddsDisplayMode, show_timer: bool| {
            let render = || {
                let mut hr = OverlayHitRegions::new();
                let out = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(game_rect),
                        ..Default::default()
                    },
                    |ctx| {
                        show_odds_bar_full(
                            ctx,
                            game_rect,
                            OverlayPhase::Combat,
                            turn,
                            odds,
                            &[],
                            None,
                            1.0,
                            false,
                            mode,
                            Some(42),
                            show_timer,
                            &mut hr,
                        );
                    },
                );
                (out, hr)
            };
            let _ = render();
            render()
        };

        // Enabled + Always mode: renders inline "~42s" inside the odds bar sub-row.
        let (out_inline, _) = run_bar(8, OddsDisplayMode::Always, true);
        let texts_inline = collect_text(&out_inline.shapes);
        assert!(
            texts_inline.iter().any(|t| t == "~42s"),
            "expected inline ~42s timer in {texts_inline:?}"
        );

        // Disabled in settings: timer text must not appear.
        let (out_disabled, _) = run_bar(8, OddsDisplayMode::Always, false);
        let texts_disabled = collect_text(&out_disabled.shapes);
        assert!(
            !texts_disabled.iter().any(|t| t.contains("42s")),
            "timer must hide when disabled: {texts_disabled:?}"
        );

        // Enabled + Odds Off during Combat: renders standalone pill "Combat ~42s".
        let (out_pill, hr_pill) = run_bar(9, OddsDisplayMode::Off, true);
        assert!(!hr_pill.regions.is_empty());
        let texts_pill = collect_text(&out_pill.shapes);
        assert!(
            texts_pill.iter().any(|t| t == "Combat ~42s"),
            "expected standalone Combat ~42s pill in {texts_pill:?}"
        );
    }
}
