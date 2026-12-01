use super::{
    assets::OverlayAssets,
    pool::{LeaderboardOpponent, OverlayPhase, OverlayState},
    style::{
        DIVIDER, GOLD_ACTIVE, HEADER_BG, PANEL_BG, ROW_SEP, TEXT_DIM, TEXT_LIGHT, TEXT_MUTED,
        TEXT_WHITE, mono, sans_bold,
    },
};
use crate::i18n::{Language, current_lang, ru_plural, t};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, Id, Order, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2,
};

/// Computes the 8 proportional 16:9 left-edge leaderboard portrait hit zones matching Hearthstone's UI.
/// These zones are intentionally passive & 100% click-through (never pushed to `OverlayHitRegions`)
/// so Hearthstone's native hero/trinket inspection clicks pass straight through unobstructed.
pub fn leaderboard_slot_rects(game_rect: Rect) -> [Rect; 8] {
    let x = game_rect.left() + game_rect.width() * 0.122;
    let w = game_rect.width() * 0.056;
    let top_y = game_rect.top() + game_rect.height() * 0.152;
    let slot_h = game_rect.height() * 0.082;
    let step_y = game_rect.height() * 0.0895;

    std::array::from_fn(|i| {
        Rect::from_min_size(
            Pos2::new(x, top_y + i as f32 * step_y),
            Vec2::new(w, slot_h),
        )
    })
}

/// Returns the generous passive hit rectangle for slot `idx`, tiling vertically across the
/// gap between adjacent portraits and widening horizontally to cover hover/next-opponent shifts.
pub fn leaderboard_slot_hit_rect(game_rect: Rect, idx: usize, is_next_opponent: bool) -> Rect {
    let left = game_rect.left() + game_rect.width() * 0.116;
    let base_w = game_rect.width() * 0.068;
    let extra_w = if is_next_opponent {
        game_rect.width() * 0.012
    } else {
        0.0
    };
    let top_y = game_rect.top() + game_rect.height() * 0.152;
    let slot_h = game_rect.height() * 0.082;
    let step_y = game_rect.height() * 0.0895;
    let half_gap = (step_y - slot_h) * 0.5;
    let base_top = top_y + idx as f32 * step_y;
    Rect::from_min_max(
        Pos2::new(left, base_top - half_gap),
        Pos2::new(left + base_w + extra_w, base_top + slot_h + half_gap),
    )
}

/// Returns the hovered leaderboard slot index (`0..8`) for `pointer`, or `None`.
pub fn hovered_opponent_index(
    game_rect: Rect,
    state: &OverlayState,
    pointer: Pos2,
) -> Option<usize> {
    if matches!(
        state.phase,
        OverlayPhase::HeroSelect | OverlayPhase::GameOver
    ) {
        return None;
    }
    state
        .leaderboard
        .iter()
        .take(8)
        .enumerate()
        .find(|&(idx, opp)| {
            leaderboard_slot_hit_rect(game_rect, idx, opp.is_next_opponent).contains(pointer)
        })
        .map(|(idx, _)| idx)
}

/// Passively inspects the pointer position against the 8 left-side leaderboard portrait slots.
/// In live overlay mode, pass `external_cursor` derived from Win32 `GetCursorPos` so the left
/// leaderboard stays 100% `WS_EX_TRANSPARENT` click-through; `--demo` falls back to egui's pointer.
pub fn hovered_opponent<'a>(
    ctx: &egui::Context,
    game_rect: Rect,
    state: &'a OverlayState,
    external_cursor: Option<Pos2>,
) -> Option<&'a LeaderboardOpponent> {
    let pointer = external_cursor.or_else(|| ctx.input(|i| i.pointer.hover_pos()))?;
    let idx = hovered_opponent_index(game_rect, state, pointer)?;
    state.leaderboard.get(idx)
}

/// Renders a crisp 100% click-through orange dot to the right of your last opponent's portrait
/// whenever a card/Hero Power referencing your last opponent is active or visible on screen.
pub fn show_last_opponent_dot(
    ctx: &egui::Context,
    game_rect: Rect,
    state: &OverlayState,
    opacity: f32,
) -> Option<Rect> {
    if !state.highlight_last_opponent
        || matches!(
            state.phase,
            OverlayPhase::HeroSelect | OverlayPhase::GameOver
        )
    {
        return None;
    }
    let (idx, opp) = state
        .leaderboard
        .iter()
        .take(8)
        .enumerate()
        .find(|(_, opp)| opp.is_last_opponent && !opp.is_local)?;
    let slot = leaderboard_slot_rects(game_rect)[idx];
    let scale = (game_rect.height() / 1080.0).clamp(0.75, 1.45);
    let radius = (4.5 * scale).round().max(3.5);
    let extra_x = if opp.is_next_opponent {
        game_rect.width() * 0.010
    } else {
        0.0
    };
    let center = Pos2::new(
        (slot.right() + extra_x + radius + 3.0).round(),
        slot.center().y.round(),
    );
    let dot_rect = Rect::from_center_size(center, Vec2::splat((radius + 2.0) * 2.0));
    let alpha = opacity.clamp(0.2, 1.0);
    let dot_fill = Color32::from_rgb(0xFF, 0x7A, 0x2F).gamma_multiply(alpha);
    let dot_ring = Color32::from_rgb(0x0A, 0x0A, 0x0A).gamma_multiply(alpha);

    egui::Area::new(Id::new("hdt_last_opponent_dot"))
        .order(Order::Foreground)
        .fixed_pos(dot_rect.min)
        .interactable(false)
        .show(ctx, |ui| {
            let (rect, _) = ui.allocate_exact_size(dot_rect.size(), Sense::hover());
            let p = ui.painter();
            p.circle_filled(rect.center(), radius, dot_fill);
            p.circle_stroke(rect.center(), radius, Stroke::new(1.2, dot_ring));
        });

    Some(dot_rect)
}

#[allow(unused_imports)]
pub use show_top_center_opponent_panel as show_opponent_hover;

/// Renders HDT's top-center Opponent Hover panel flush to `y = game_rect.top()`,
/// temporarily replacing the Top-Center Combat Odds Bar while an opponent portrait is hovered:
/// - Left Zone (`~710px` @ 1080p, scaled with `game_rect.height()`): Last-Seen Warband
///   (oval minion tokens + centered staleness label, or `You have not fought this opponent`).
/// - Right Zone (`~280px` @ 1080p, scaled with `game_rect.height()`): 3-column × 2-row
///   Tavern Tier (`T1`–`T6`) & Triple History grid.
#[derive(Clone, Copy, Debug)]
pub struct OpponentPanelLayout {
    pub scale: f32,
    pub total_w: f32,
    pub total_h: f32,
    pub left_w: f32,
    pub right_w: f32,
}

pub fn opponent_panel_layout(game_rect: Rect) -> OpponentPanelLayout {
    let scale = (game_rect.height() / 1080.0).clamp(0.68, 1.5);
    let desired_left = (644.0 * scale).round();
    let desired_right = (264.0 * scale).round();
    let side_clearance = (game_rect.width() * 0.24).max(240.0);
    let max_w = (game_rect.width() - side_clearance).max(520.0);
    let total_w = (desired_left + desired_right).min(max_w);
    let right_w = desired_right.min(total_w * 0.30).round();
    let left_w = (total_w - right_w).max(260.0);
    let total_h = (146.0 * scale).round().min(game_rect.height());
    OpponentPanelLayout {
        scale,
        total_w,
        total_h,
        left_w,
        right_w,
    }
}

pub fn show_top_center_opponent_panel(
    ctx: &egui::Context,
    game_rect: Rect,
    opp: &LeaderboardOpponent,
    assets: &mut OverlayAssets,
) -> Rect {
    show_top_center_opponent_panel_with_opacity(ctx, game_rect, opp, assets, 1.0)
}

pub fn show_top_center_opponent_panel_with_opacity(
    ctx: &egui::Context,
    game_rect: Rect,
    opp: &LeaderboardOpponent,
    assets: &mut OverlayAssets,
    opacity: f32,
) -> Rect {
    let tier_icons = std::array::from_fn(|i| assets.tier_icon((i + 1) as u8));
    let triple_icon = assets.triple_icon();
    show_top_center_opponent_panel_with_painter(
        ctx,
        game_rect,
        opp,
        tier_icons,
        triple_icon,
        opacity,
        |ui, tr, minion| assets.paint_minion_token(ui, tr, minion),
    )
}

#[allow(clippy::too_many_arguments)]
pub fn show_top_center_opponent_panel_with_painter(
    ctx: &egui::Context,
    game_rect: Rect,
    opp: &LeaderboardOpponent,
    tier_icons: [Option<egui::TextureId>; 6],
    triple_icon: Option<egui::TextureId>,
    opacity: f32,
    mut paint_token: impl FnMut(&mut egui::Ui, Rect, &bg_state_engine::Minion),
) -> Rect {
    let layout = opponent_panel_layout(game_rect);
    let scale = layout.scale;
    let total_w = layout.total_w;
    let actual_left_w = layout.left_w;
    let actual_right_w = layout.right_w;
    let total_h = layout.total_h;

    let anim_t = 1.0_f32;
    let panel_alpha = (opacity.clamp(0.2, 1.0) * anim_t).clamp(0.02, 1.0);

    let origin_x = (game_rect.center().x - total_w * 0.5).round();
    let origin_y = game_rect.top() - 7.0 * (1.0 - anim_t);
    let panel_rect = Rect::from_min_size(
        Pos2::new(origin_x, game_rect.top()),
        Vec2::new(total_w, total_h),
    );

    egui::Area::new(Id::new("hdt_top_center_opponent_hover"))
        .order(Order::Foreground)
        .fixed_pos(Pos2::new(origin_x, origin_y))
        .interactable(false)
        .show(ctx, |ui| {
            ui.set_opacity(panel_alpha);
            let (rect, _) = ui.allocate_exact_size(Vec2::new(total_w, total_h), Sense::hover());
            let p = ui.painter();
            let rounding = CornerRadius::ZERO;

            p.rect_filled(rect, rounding, PANEL_BG);
            p.rect_stroke(
                rect,
                rounding,
                Stroke::new(1.0, DIVIDER),
                StrokeKind::Inside,
            );

            let left_zone = Rect::from_min_size(rect.min, Vec2::new(actual_left_w, total_h));
            let right_zone = Rect::from_min_size(
                Pos2::new(left_zone.right(), rect.top()),
                Vec2::new(actual_right_w, total_h),
            );

            // 1px vertical divider between Last-Seen Warband and Tier/Triple Grid
            let div_x = left_zone.right().floor() + 0.5;
            p.line_segment(
                [
                    Pos2::new(div_x, rect.top() + 1.0),
                    Pos2::new(div_x, rect.bottom() - 1.0),
                ],
                Stroke::new(1.0, DIVIDER),
            );

            // --- LEFT ZONE: Last-Seen Warband ---
            if opp.turns_ago.is_none() || opp.board.is_empty() {
                p.text(
                    left_zone.center(),
                    Align2::CENTER_CENTER,
                    t(
                        "You have not fought this opponent",
                        "Вы ещё не сражались с этим игроком",
                    ),
                    sans_bold(15.0 * scale),
                    TEXT_LIGHT,
                );
            } else {
                let count = opp.board.len().min(7);
                let gap = (-8.0 * scale).round();
                let pad_x = (16.0 * scale).round();
                let token_w = ((actual_left_w - pad_x - (count.saturating_sub(1)) as f32 * gap)
                    / count as f32)
                    .clamp(62.0 * scale, 96.0 * scale);
                let token_h = token_w * 1.18;
                let visual_h = token_h * 0.94;
                let board_w = count as f32 * token_w + (count.saturating_sub(1)) as f32 * gap;
                let start_x = left_zone.center().x - board_w * 0.5;
                let staleness_band = (22.0 * scale).round();
                let board_y = left_zone.top()
                    + ((total_h - staleness_band - visual_h) * 0.5).max(10.0 * scale);

                for (i, minion) in opp.board.iter().take(7).enumerate() {
                    let tr = Rect::from_min_size(
                        Pos2::new(start_x + i as f32 * (token_w + gap), board_y),
                        Vec2::new(token_w, token_h),
                    );
                    paint_token(ui, tr, minion);
                }
                let p = ui.painter();

                let (staleness, is_fresh) = if opp.is_local {
                    (t("YOUR WARBAND", "ВАШ СТОЛ").to_owned(), true)
                } else {
                    let lang = current_lang();
                    match (opp.turns_ago, lang) {
                        (Some(0), Language::En) => ("CURRENT COMBAT".to_owned(), true),
                        (Some(0), Language::Ru) => ("ТЕКУЩИЙ БОЙ".to_owned(), true),
                        (Some(1), Language::En) => ("1 TURN AGO".to_owned(), true),
                        (Some(1), Language::Ru) => ("1 ХОД НАЗАД".to_owned(), true),
                        (Some(n), Language::En) => (format!("{n} TURNS AGO"), false),
                        (Some(n), Language::Ru) => (
                            format!(
                                "{n} {} НАЗАД",
                                ru_plural(u64::from(n), "ХОД", "ХОДА", "ХОДОВ")
                            ),
                            false,
                        ),
                        (None, _) => (String::new(), false),
                    }
                };
                p.text(
                    Pos2::new(
                        left_zone.center().x,
                        left_zone.bottom() - (13.0 * scale).round(),
                    ),
                    Align2::CENTER_CENTER,
                    staleness,
                    mono(11.0 * scale),
                    if is_fresh { TEXT_LIGHT } else { TEXT_MUTED },
                );
            }

            // --- RIGHT ZONE: 3-column × 2-row Tier & Triple History Grid (T1..T6) ---
            let p = ui.painter();
            let col_w = actual_right_w / 3.0;
            let row_h = total_h / 2.0;
            let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));

            for tier in 1u8..=6 {
                let idx = usize::from(tier - 1);
                let col = (idx % 3) as f32;
                let row = (idx / 3) as f32;
                let cell = Rect::from_min_size(
                    Pos2::new(
                        right_zone.left() + col * col_w,
                        right_zone.top() + row * row_h,
                    ),
                    Vec2::new(col_w, row_h),
                );

                if let Some(progress) = opp.tier_history[idx] {
                    let is_current_tier = tier == opp.tier;
                    let fill_rect = Rect::from_min_max(
                        Pos2::new(
                            cell.left() + if idx % 3 == 0 { 1.0 } else { 0.0 },
                            cell.top() + if row == 0.0 { 1.0 } else { 0.0 },
                        ),
                        Pos2::new(
                            cell.right() - if idx % 3 == 2 { 1.0 } else { 0.0 },
                            cell.bottom() - if row == 1.0 { 1.0 } else { 0.0 },
                        ),
                    );
                    let cell_bg = if is_current_tier {
                        Color32::from_rgb(0x23, 0x1F, 0x1B)
                    } else {
                        HEADER_BG
                    };
                    p.rect_filled(fill_rect, CornerRadius::ZERO, cell_bg);

                    // Top-left: lit purple/gold Tavern Tier shield
                    let shield_w = (28.0 * scale).round();
                    let shield_h = shield_w * (134.0 / 129.0);
                    let shield_rect = Rect::from_min_size(
                        Pos2::new(
                            cell.left() + (9.0 * scale).round(),
                            cell.top() + (9.0 * scale).round(),
                        ),
                        Vec2::new(shield_w, shield_h),
                    );
                    if let Some(tex) = tier_icons[idx] {
                        p.image(tex, shield_rect, uv, Color32::WHITE);
                    } else {
                        p.text(
                            shield_rect.center(),
                            Align2::CENTER_CENTER,
                            format!("T{tier}"),
                            sans_bold(12.0 * scale),
                            TEXT_WHITE,
                        );
                    }

                    // Top-right: triple badge + tabular triple count
                    let badge_sz = (18.0 * scale).round();
                    let badge_center_y = shield_rect.center().y;
                    let badge_rect = Rect::from_center_size(
                        Pos2::new(cell.right() - (29.0 * scale).round(), badge_center_y),
                        Vec2::splat(badge_sz),
                    );
                    let triple_tint = if progress.triples > 0 {
                        Color32::WHITE
                    } else {
                        Color32::from_rgba_unmultiplied(255, 255, 255, 95)
                    };
                    if let Some(tex) = triple_icon {
                        p.image(tex, badge_rect, uv, triple_tint);
                    }
                    p.text(
                        Pos2::new(cell.right() - (12.0 * scale).round(), badge_center_y + 0.5),
                        Align2::CENTER_CENTER,
                        format!("{}", progress.triples),
                        mono(13.0 * scale),
                        if progress.triples > 0 {
                            GOLD_ACTIVE
                        } else {
                            TEXT_DIM
                        },
                    );

                    // Bottom-center: tabular mono turn reached label
                    p.text(
                        Pos2::new(cell.center().x, cell.bottom() - (13.0 * scale).round()),
                        Align2::CENTER_CENTER,
                        format!("{} {}", t("TURN", "ХОД"), progress.reached_turn),
                        mono(10.5 * scale),
                        if is_current_tier {
                            TEXT_WHITE
                        } else {
                            TEXT_MUTED
                        },
                    );
                } else {
                    // Unreached tier cell: dimmed ~30% opacity Tier shield only
                    let shield_w = (30.0 * scale).round();
                    let shield_h = shield_w * (134.0 / 129.0);
                    let shield_rect =
                        Rect::from_center_size(cell.center(), Vec2::new(shield_w, shield_h));
                    let dim_tint = Color32::from_rgba_unmultiplied(185, 185, 195, 72);
                    if let Some(tex) = tier_icons[idx] {
                        p.image(tex, shield_rect, uv, dim_tint);
                    } else {
                        p.text(
                            cell.center(),
                            Align2::CENTER_CENTER,
                            format!("T{tier}"),
                            sans_bold(12.0 * scale),
                            Color32::from_rgba_unmultiplied(180, 180, 185, 72),
                        );
                    }
                }
            }

            // Internal 1px cell hairlines (#1A1A1A) painted cleanly over cell backgrounds
            let mid_y = (right_zone.top() + row_h).floor() + 0.5;
            p.line_segment(
                [
                    Pos2::new(right_zone.left() + 1.0, mid_y),
                    Pos2::new(right_zone.right() - 1.0, mid_y),
                ],
                Stroke::new(1.0, ROW_SEP),
            );
            for c in 1..3 {
                let vx = (right_zone.left() + c as f32 * col_w).floor() + 0.5;
                p.line_segment(
                    [
                        Pos2::new(vx, right_zone.top() + 1.0),
                        Pos2::new(vx, right_zone.bottom() - 1.0),
                    ],
                    Stroke::new(1.0, ROW_SEP),
                );
            }
        });
    panel_rect
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opponent_panel_layout_scales_proportionally_and_fits_seven_tokens() {
        let r720 = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0));
        let r1080 = Rect::from_min_size(Pos2::ZERO, Vec2::new(1920.0, 1080.0));
        let r1440 = Rect::from_min_size(Pos2::ZERO, Vec2::new(2560.0, 1440.0));

        let l720 = opponent_panel_layout(r720);
        let l1080 = opponent_panel_layout(r1080);
        let l1440 = opponent_panel_layout(r1440);

        assert!(l720.total_w < l1080.total_w && l1080.total_w < l1440.total_w);
        assert!(l720.total_h < l1080.total_h && l1080.total_h < l1440.total_h);
        assert!((l1080.total_w - 908.0).abs() < 0.01);
        assert!((l1080.total_h - 146.0).abs() < 0.01);

        // At 1080p, both 2-minion and full 7-minion boards keep consistent 96x113.28 tokens
        // without Golden/Taunt visual overlap and stay above the bottom staleness label.
        for count in [2usize, 7usize] {
            let gap = (-8.0 * l1080.scale).round();
            let pad_x = (16.0 * l1080.scale).round();
            let tok_w = ((l1080.left_w - pad_x - (count - 1) as f32 * gap) / count as f32)
                .clamp(62.0 * l1080.scale, 96.0 * l1080.scale);
            let tok_h = tok_w * 1.18;
            let visual_h = tok_h * 0.94;
            let board_w = count as f32 * tok_w + (count - 1) as f32 * gap;
            let staleness_band = (22.0 * l1080.scale).round();
            assert!(board_w <= l1080.left_w - pad_x + 0.5);
            assert!(visual_h + staleness_band + 8.0 <= l1080.total_h);
            assert!(
                (tok_w - 96.0).abs() < 0.01,
                "expected 96px token width, got {tok_w}"
            );
            assert!(tok_h >= 110.0, "expected >=110px token height, got {tok_h}");
        }
    }

    #[test]
    fn leaderboard_hit_rects_bridge_vertical_gap_and_cover_next_opponent_extension() {
        let game_rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(1920.0, 1080.0));
        let mut state = OverlayState::sample_bg36_lobby();
        state.phase = OverlayPhase::Recruit;

        let raw_slots = leaderboard_slot_rects(game_rect);
        // Midpoint inside the old vertical dead gap between slot 0 and slot 1 now hits cleanly.
        let mid_gap_y = (raw_slots[0].bottom() + raw_slots[1].top()) * 0.5;
        let hit_gap = hovered_opponent_index(
            game_rect,
            &state,
            Pos2::new(raw_slots[0].center().x, mid_gap_y),
        );
        assert!(matches!(hit_gap, Some(0 | 1)), "gap hit={hit_gap:?}");

        // Next-opponent slot extends right by 0.012 * width while still covering the base left edge.
        if let Some(next_idx) = state.leaderboard.iter().position(|o| o.is_next_opponent) {
            let base = raw_slots[next_idx];
            let shifted_right =
                Pos2::new(base.right() + game_rect.width() * 0.010, base.center().y);
            assert_eq!(
                hovered_opponent_index(game_rect, &state, shifted_right),
                Some(next_idx)
            );
            assert_eq!(
                hovered_opponent_index(
                    game_rect,
                    &state,
                    Pos2::new(base.left() + 1.0, base.center().y)
                ),
                Some(next_idx)
            );
        }

        state.phase = OverlayPhase::HeroSelect;
        assert_eq!(
            hovered_opponent_index(game_rect, &state, raw_slots[0].center()),
            None
        );
        state.phase = OverlayPhase::GameOver;
        assert_eq!(
            hovered_opponent_index(game_rect, &state, raw_slots[0].center()),
            None
        );
    }

    #[test]
    fn last_opponent_dot_renders_only_when_highlighted_in_active_phase() {
        let ctx = egui::Context::default();
        super::super::style::install_overlay_theme(&ctx);
        let game_rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(1920.0, 1080.0));
        let mut state = OverlayState::sample_bg36_lobby();
        state.phase = OverlayPhase::Recruit;

        assert!(show_last_opponent_dot(&ctx, game_rect, &state, 0.92).is_none());

        state.highlight_last_opponent = true;
        let last_idx = state
            .leaderboard
            .iter()
            .position(|o| o.is_last_opponent)
            .expect("sample lobby should tag last opponent");
        let slot = leaderboard_slot_rects(game_rect)[last_idx];
        let dot_rect = show_last_opponent_dot(&ctx, game_rect, &state, 0.92)
            .expect("dot should render when highlighted");
        assert!(dot_rect.left() >= slot.right());
        assert!((dot_rect.center().y - slot.center().y).abs() <= 1.5);

        state.phase = OverlayPhase::GameOver;
        assert!(show_last_opponent_dot(&ctx, game_rect, &state, 0.92).is_none());
    }
}
