use super::{
    assets::OverlayAssets,
    pool::{OverlayCounter, OverlayPhase},
    style::{
        DIVIDER, EMBER_ACCENT, GOLD_ACTIVE, PANEL_BG, ROW_SEP, TEXT_LIGHT, TEXT_MUTED, TEXT_WHITE,
        mono, sans, sans_bold,
    },
};
use crate::i18n::{Language, current_lang};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, Id, Order, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2,
};
use std::borrow::Cow;

fn counter_micro_label<'a>(id: &str, title: &'a str) -> Cow<'a, str> {
    if current_lang() == Language::Ru {
        return match id {
            "blood_gem" => Cow::Borrowed("САМОЦВ."),
            "blood_gem_barrage" => Cow::Borrowed("ШКВАЛ"),
            "tavern_spells_buff" => Cow::Borrowed("ЗАКЛ."),
            "elemental_tavern_buff" => Cow::Borrowed("ЭЛЕМ ТАВ."),
            "elemental_extra_stats" => Cow::Borrowed("ЭЛЕМ БАФ"),
            "random_tavern_minion_buff" => Cow::Borrowed("БАФ ТАВ."),
            "undead_buff" => Cow::Borrowed("НЕЖИТЬ"),
            "beetles_size" => Cow::Borrowed("ЖУКИ"),
            "ancestral_automaton" => Cow::Borrowed("АВТОМАТ"),
            "eternal_knight" => Cow::Borrowed("РЫЦАРЬ"),
            "deity_size" => Cow::Borrowed("БОЖЕСТВО"),
            "gold_next_turn" => Cow::Borrowed("ЗОЛОТО"),
            "free_refresh" => Cow::Borrowed("ОБНОВЛ."),
            "next_refresh_demon_fodder" => Cow::Borrowed("ДЕМОНЫ"),
            "spells_played_for_nagas" => Cow::Borrowed("НАГИ"),
            "volumizer_buff" => Cow::Borrowed("МЕХИ"),
            "whelp_stats_buff" => Cow::Borrowed("ДРАКОНЧ."),
            _ => Cow::Owned(title.trim().to_uppercase()),
        };
    }
    match id {
        "blood_gem" => Cow::Borrowed("GEMS"),
        "blood_gem_barrage" => Cow::Borrowed("BARRAGE"),
        "tavern_spells_buff" => Cow::Borrowed("SPELLS"),
        "elemental_tavern_buff" => Cow::Borrowed("ELEM SHOP"),
        "elemental_extra_stats" => Cow::Borrowed("ELEM BUFF"),
        "random_tavern_minion_buff" => Cow::Borrowed("SHOP BUFF"),
        "undead_buff" => Cow::Borrowed("UNDEAD"),
        "beetles_size" => Cow::Borrowed("BEETLES"),
        "ancestral_automaton" => Cow::Borrowed("AUTOMATON"),
        "eternal_knight" => Cow::Borrowed("KNIGHT"),
        "deity_size" => Cow::Borrowed("DEITY"),
        "gold_next_turn" => Cow::Borrowed("GOLD"),
        "free_refresh" => Cow::Borrowed("REFRESH"),
        "next_refresh_demon_fodder" => Cow::Borrowed("DEMONS"),
        "spells_played_for_nagas" => Cow::Borrowed("NAGA"),
        "volumizer_buff" => Cow::Borrowed("MECHS"),
        "whelp_stats_buff" => Cow::Borrowed("WHELPS"),
        _ => Cow::Owned(title.trim().to_ascii_uppercase()),
    }
}

/// Returns true when the cursor is over a Hearthstone interactive zone whose hover popout
/// (Hero Power / Hero Portrait, Friendly Board minions, or Player Hand) extends over the
/// live Battlegrounds counter pills next to the Hero Power.
pub fn hs_popout_overlaps_counters(game_rect: Rect, pointer: Pos2) -> bool {
    if game_rect.width() <= 0.0 || game_rect.height() <= 0.0 {
        return false;
    }
    let nx = (pointer.x - game_rect.left()) / game_rect.width();
    let ny = (pointer.y - game_rect.top()) / game_rect.height();
    let hero_or_power = (0.45..=0.632).contains(&nx) && (0.68..=0.89).contains(&ny);
    let friendly_board = (0.44..=0.86).contains(&nx) && (0.48..=0.68).contains(&ny);
    let hand_cards = (0.28..=0.78).contains(&nx) && (0.85..=1.00).contains(&ny);
    hero_or_power || friendly_board || hand_cards
}

/// Renders Battlegrounds live tactical obsidian counter chips matching Cinder's sharp
/// hairline HUD visual language while remaining 100% click-through.
#[allow(clippy::too_many_arguments)]
pub fn show_bg_counters(
    ctx: &egui::Context,
    game_rect: Rect,
    phase: OverlayPhase,
    counters: &[OverlayCounter],
    choice_open: bool,
    assets: &mut OverlayAssets,
    external_cursor: Option<Pos2>,
    opacity: f32,
    compact: bool,
    right_rail_left: f32,
) -> Option<Rect> {
    if counters.is_empty()
        || choice_open
        || matches!(phase, OverlayPhase::HeroSelect | OverlayPhase::GameOver)
    {
        return None;
    }

    let alpha = opacity.clamp(0.2, 1.0);
    let fade = |c: Color32| c.gamma_multiply(alpha);
    let pointer = external_cursor.or_else(|| ctx.input(|i| i.pointer.hover_pos()));
    if pointer.is_some_and(|ptr| hs_popout_overlaps_counters(game_rect, ptr)) {
        return None;
    }

    let pill_h = if compact { 26.0_f32 } else { 32.0_f32 };
    let port_sz = if compact { 18.0_f32 } else { 22.0_f32 };
    let label_font = sans_bold(if compact { 8.5 } else { 8.0 });
    let text_font = mono(if compact { 11.5 } else { 12.0 });
    let pad_left = 4.0_f32;
    let gap_inner = if compact { 6.0_f32 } else { 7.0_f32 };
    let pad_right = if compact { 8.0_f32 } else { 10.0_f32 };
    let gap = 6.0_f32;

    let origin_x = (game_rect.left() + game_rect.width() * 0.633).round();
    let origin_y = (game_rect.top() + game_rect.height() * 0.684).round();
    let max_w =
        (right_rail_left - 12.0 - origin_x).clamp(160.0, (game_rect.width() * 0.25).max(240.0));

    let area = egui::Area::new(Id::new("cinder_overlay_bg_counters"))
        .order(Order::Foreground)
        .fixed_pos(Pos2::new(origin_x, origin_y))
        .interactable(false)
        .show(ctx, |ui| {
            let mut layouts: Vec<(&OverlayCounter, Cow<'_, str>, Rect)> =
                Vec::with_capacity(counters.len());
            let mut cursor_x = 0.0_f32;
            let mut cursor_y = 0.0_f32;

            for counter in counters {
                let micro = counter_micro_label(counter.id, &counter.title);
                let label_galley = ui.painter().layout_no_wrap(
                    micro.as_ref().to_owned(),
                    label_font.clone(),
                    TEXT_MUTED,
                );
                let value_galley = ui.painter().layout_no_wrap(
                    counter.value.clone(),
                    text_font.clone(),
                    TEXT_WHITE,
                );
                let content_w = if compact {
                    label_galley.size().x + 5.0 + value_galley.size().x
                } else {
                    label_galley.size().x.max(value_galley.size().x)
                };
                let pill_w = (pad_left + port_sz + gap_inner + content_w + pad_right).ceil();
                if cursor_x > 0.0 && cursor_x + pill_w > max_w {
                    cursor_x = 0.0;
                    cursor_y += pill_h + gap;
                }
                let rect = Rect::from_min_size(
                    Pos2::new(origin_x + cursor_x, origin_y + cursor_y),
                    Vec2::new(pill_w, pill_h),
                );
                layouts.push((counter, micro, rect));
                cursor_x += pill_w + gap;
            }

            let total_w = layouts
                .iter()
                .map(|(_, _, r)| r.right() - origin_x)
                .fold(0.0_f32, f32::max);
            let total_h = layouts
                .iter()
                .map(|(_, _, r)| r.bottom() - origin_y)
                .fold(0.0_f32, f32::max);
            let (alloc_rect, _) =
                ui.allocate_exact_size(Vec2::new(total_w, total_h), Sense::hover());

            let p = ui.painter();
            let mut hovered: Option<(&OverlayCounter, Rect)> = None;

            for (counter, micro, rect) in &layouts {
                let is_hovered = pointer.is_some_and(|ptr| rect.contains(ptr));
                if is_hovered {
                    hovered = Some((*counter, *rect));
                }
                let is_econ = matches!(counter.id, "gold_next_turn" | "free_refresh");
                let hover_col = if is_econ { GOLD_ACTIVE } else { EMBER_ACCENT };
                let border_col = if is_hovered { hover_col } else { DIVIDER };
                p.rect_filled(*rect, CornerRadius::ZERO, fade(PANEL_BG));
                p.rect_stroke(
                    *rect,
                    CornerRadius::ZERO,
                    Stroke::new(1.0, fade(border_col)),
                    StrokeKind::Inside,
                );

                let port_rect = Rect::from_center_size(
                    Pos2::new(rect.left() + pad_left + port_sz * 0.5, rect.center().y),
                    Vec2::splat(port_sz),
                );
                let port_border = if is_hovered { hover_col } else { ROW_SEP };
                assets.paint_square_portrait(
                    p,
                    port_rect,
                    &counter.icon_card_id,
                    alpha,
                    port_border,
                );

                let text_x = port_rect.right() + gap_inner;
                if compact {
                    let lg = p.text(
                        Pos2::new(text_x, rect.center().y),
                        Align2::LEFT_CENTER,
                        micro.as_ref(),
                        label_font.clone(),
                        fade(TEXT_MUTED),
                    );
                    p.text(
                        Pos2::new(lg.right() + 5.0, rect.center().y),
                        Align2::LEFT_CENTER,
                        &counter.value,
                        text_font.clone(),
                        fade(TEXT_WHITE),
                    );
                } else {
                    p.text(
                        Pos2::new(text_x, rect.top() + 8.0),
                        Align2::LEFT_CENTER,
                        micro.as_ref(),
                        label_font.clone(),
                        fade(TEXT_MUTED),
                    );
                    p.text(
                        Pos2::new(text_x, rect.top() + 21.0),
                        Align2::LEFT_CENTER,
                        &counter.value,
                        text_font.clone(),
                        fade(TEXT_WHITE),
                    );
                }
            }

            if let Some((counter, pill_rect)) = hovered {
                paint_counter_tooltip(ctx, pill_rect, counter, alpha);
            }

            alloc_rect
        });

    Some(area.inner)
}

fn paint_counter_tooltip(ctx: &egui::Context, anchor: Rect, counter: &OverlayCounter, alpha: f32) {
    let fade = |c: Color32| c.gamma_multiply(alpha.max(0.88));
    let tip_pos = Pos2::new(anchor.left(), (anchor.top() - 48.0).max(8.0));
    egui::Area::new(Id::new("cinder_overlay_counter_tip"))
        .order(Order::Tooltip)
        .fixed_pos(tip_pos)
        .interactable(false)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(fade(PANEL_BG))
                .stroke(Stroke::new(1.0, fade(DIVIDER)))
                .corner_radius(CornerRadius::ZERO)
                .inner_margin(egui::Margin::symmetric(8, 5))
                .show(ui, |ui| {
                    ui.label(
                        egui::RichText::new(counter.title.to_ascii_uppercase())
                            .font(sans_bold(10.0))
                            .color(fade(TEXT_WHITE)),
                    );
                    ui.label(
                        egui::RichText::new(&counter.tooltip)
                            .font(sans(10.5))
                            .color(fade(TEXT_LIGHT)),
                    );
                });
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hdt_overlay::{pool::OverlayState, style::install_overlay_theme};

    fn collect_text(shape: &egui::epaint::Shape, out: &mut Vec<String>) {
        match shape {
            egui::epaint::Shape::Text(t) => out.push(t.galley.text().to_owned()),
            egui::epaint::Shape::Vec(v) => {
                for s in v {
                    collect_text(s, out);
                }
            }
            _ => {}
        }
    }

    #[test]
    fn renders_visible_counter_pills_and_hides_in_hero_select_or_empty() {
        let ctx = egui::Context::default();
        install_overlay_theme(&ctx);
        let mut assets = OverlayAssets::new(ctx.clone());
        let state = OverlayState::sample_bg36_lobby();
        let game_rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0));

        let raw_input = egui::RawInput {
            screen_rect: Some(game_rect),
            ..Default::default()
        };
        let mut run_frame = || {
            let mut out_rect = None;
            let output = ctx.run(raw_input.clone(), |ctx| {
                out_rect = show_bg_counters(
                    ctx,
                    game_rect,
                    OverlayPhase::Recruit,
                    &state.counters,
                    false,
                    &mut assets,
                    None,
                    0.92,
                    false,
                    game_rect.right() - 220.0,
                );
            });
            (out_rect, output)
        };
        let _ = run_frame();
        let (out_rect, output) = run_frame();
        assert!(out_rect.is_some());
        let mut texts = Vec::new();
        for clipped in &output.shapes {
            collect_text(&clipped.shape, &mut texts);
        }
        assert!(texts.iter().any(|t| t == "+8 / +8"), "texts={texts:?}");
        assert!(texts.iter().any(|t| t == "+4 / +4"), "texts={texts:?}");
        assert!(texts.iter().any(|t| t == "+0 (+3)"), "texts={texts:?}");
        assert!(texts.iter().any(|t| t == "SPELLS"), "texts={texts:?}");
        assert!(texts.iter().any(|t| t == "GEMS"), "texts={texts:?}");
        assert!(texts.iter().any(|t| t == "GOLD"), "texts={texts:?}");

        // Hidden during HeroSelect and GameOver.
        for phase in [OverlayPhase::HeroSelect, OverlayPhase::GameOver] {
            let mut hidden_rect = None;
            let _ = ctx.run(Default::default(), |ctx| {
                hidden_rect = show_bg_counters(
                    ctx,
                    game_rect,
                    phase,
                    &state.counters,
                    false,
                    &mut assets,
                    None,
                    1.0,
                    false,
                    game_rect.right() - 220.0,
                );
            });
            assert!(hidden_rect.is_none());
        }
    }

    #[test]
    fn hides_counters_when_hs_popout_overlaps_or_choice_modal_is_open() {
        let ctx = egui::Context::default();
        install_overlay_theme(&ctx);
        let mut assets = OverlayAssets::new(ctx.clone());
        let state = OverlayState::sample_bg36_lobby();
        let game_rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0));
        let pt = |nx: f32, ny: f32| {
            Pos2::new(
                game_rect.left() + game_rect.width() * nx,
                game_rect.top() + game_rect.height() * ny,
            )
        };

        let mut run_at = |choice_open: bool, cursor: Option<Pos2>| {
            let mut out = None;
            let raw_input = egui::RawInput {
                screen_rect: Some(game_rect),
                ..Default::default()
            };
            let _ = ctx.run(raw_input, |ctx| {
                out = show_bg_counters(
                    ctx,
                    game_rect,
                    OverlayPhase::Recruit,
                    &state.counters,
                    choice_open,
                    &mut assets,
                    cursor,
                    0.92,
                    false,
                    game_rect.right() - 220.0,
                );
            });
            out
        };

        // Choice / Discover / Trinket modal hides counters.
        assert!(run_at(true, None).is_none());

        // Hovering Hero Power, Friendly Hero, Friendly Board, or Hand hides counters.
        for (nx, ny) in [(0.58, 0.78), (0.50, 0.78), (0.65, 0.58), (0.55, 0.92)] {
            assert!(
                run_at(false, Some(pt(nx, ny))).is_none(),
                "expected counters hidden at ({nx}, {ny})"
            );
        }

        // Hovering Bob's Tavern, Opponent Leaderboard, Right Rail, or a counter pill keeps them visible.
        for (nx, ny) in [(0.55, 0.35), (0.08, 0.50), (0.94, 0.40), (0.66, 0.71)] {
            assert!(
                run_at(false, Some(pt(nx, ny))).is_some(),
                "expected counters visible at ({nx}, {ny})"
            );
        }
    }
}
