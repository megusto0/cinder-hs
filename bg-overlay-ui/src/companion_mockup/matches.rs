use crate::fixtures::{FixtureMatch, GameMode, RoundEntry, card_meta, modifier_meta};
use crate::theme::{Palette, h_hairline, mono, nav_link, sans};
use crate::tokens::AlmanacVisuals;
use bg_state_engine::CombatSide;
use eframe::egui::{self, Align2, Color32, CornerRadius, Pos2, Rect, Sense, Stroke, Vec2};
use std::collections::HashSet;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum ModeFilter {
    #[default]
    All,
    Solo,
    Duos,
}

pub struct OpenSimRequest {
    pub hero: String,
    pub round: RoundEntry,
    pub friendly_modifiers: Vec<String>,
    pub opponent_modifiers: Vec<String>,
}

#[derive(Default)]
pub struct MatchesState {
    pub search: String,
    pub mode: ModeFilter,
    pub expanded_matches: HashSet<usize>,
}

impl MatchesState {
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        all_matches: &[FixtureMatch],
        visuals: &mut AlmanacVisuals,
    ) -> Option<OpenSimRequest> {
        let pal = Palette::of(ui.ctx());
        let mut open_sim = None;

        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(pal.bg)
                    .inner_margin(egui::Margin::symmetric(24, 14)),
            )
            .show_inside(ui, |ui| {
                let query = self.search.trim().to_lowercase();
                let filtered: Vec<&FixtureMatch> = all_matches
                    .iter()
                    .rev()
                    .filter(|m| {
                        let mode_ok = match self.mode {
                            ModeFilter::All => true,
                            ModeFilter::Solo => m.mode == GameMode::Solo,
                            ModeFilter::Duos => m.mode == GameMode::Duos,
                        };
                        let query_ok = query.is_empty()
                            || m.hero.to_lowercase().contains(&query)
                            || m.tribe.label().to_lowercase().contains(&query)
                            || m.season_tag.to_lowercase().contains(&query)
                            || m.active_mechanic.to_lowercase().contains(&query)
                            || m.final_board.iter().any(|unit| {
                                unit.card_id
                                    .as_deref()
                                    .and_then(card_meta)
                                    .is_some_and(|meta| meta.name.to_lowercase().contains(&query))
                            })
                            || m.modifiers.iter().any(|md| {
                                modifier_meta(&md.card_id)
                                    .is_some_and(|meta| meta.name.to_lowercase().contains(&query))
                            });
                        mode_ok && query_ok
                    })
                    .collect();

                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 14.0;

                    egui::Frame::new()
                        .fill(pal.surface)
                        .stroke(Stroke::new(1.0, pal.hairline))
                        .corner_radius(CornerRadius::ZERO)
                        .inner_margin(egui::Margin::symmetric(8, 3))
                        .show(ui, |ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut self.search)
                                    .desired_width(220.0)
                                    .frame(false)
                                    .font(sans(12.0))
                                    .hint_text(
                                        egui::RichText::new("Search hero, minion, tribe…")
                                            .color(pal.text_muted),
                                    ),
                            );
                        });

                    for (mode, label) in [
                        (ModeFilter::All, "All"),
                        (ModeFilter::Solo, "Solo"),
                        (ModeFilter::Duos, "Duos"),
                    ] {
                        if nav_link(ui, label, self.mode == mode, sans(12.0)).clicked() {
                            self.mode = mode;
                        }
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            egui::RichText::new(format!("{} matches", filtered.len()))
                                .font(mono(11.5))
                                .color(pal.text_muted),
                        );
                    });
                });

                ui.add_space(10.0);

                let avail_w = ui.available_width().max(760.0);
                let cols = TableCols::compute(avail_w);

                let (hdr_rect, _) =
                    ui.allocate_exact_size(Vec2::new(avail_w, 22.0), Sense::hover());
                if ui.is_rect_visible(hdr_rect) {
                    let p = ui.painter();
                    let bx = hdr_rect.left();
                    let y = hdr_rect.center().y;
                    let headers = [
                        (bx + cols.date_x, "DATE", Align2::LEFT_CENTER),
                        (bx + cols.hero_x, "HERO", Align2::LEFT_CENTER),
                        (bx + cols.place_x, "PLACE", Align2::RIGHT_CENTER),
                        (bx + cols.mmr_x, "MMR", Align2::RIGHT_CENTER),
                        (bx + cols.board_x, "FINAL BOARD", Align2::LEFT_CENTER),
                        (bx + cols.tribe_x, "TRIBE", Align2::LEFT_CENTER),
                        (bx + cols.dur_x, "DURATION", Align2::RIGHT_CENTER),
                    ];
                    for (x, title, align) in headers {
                        p.text(Pos2::new(x, y), align, title, mono(10.5), pal.text_muted);
                    }
                }
                h_hairline(ui, pal.hairline);

                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        for m in filtered {
                            let expanded = self.expanded_matches.contains(&m.id);
                            let picked_mods: Vec<&str> = m
                                .modifiers
                                .iter()
                                .filter(|md| md.side == CombatSide::Friendly)
                                .map(|md| md.card_id.as_str())
                                .take(4)
                                .collect();
                            let mods_reserve = if picked_mods.is_empty() { 24.0 } else { 146.0 };
                            let token_w = ((cols.board_w - mods_reserve) / 7.0).clamp(48.0, 62.0);
                            let token_h = token_w * 1.2;
                            let row_h = (token_h + 12.0).max(74.0);
                            let (row_rect, row_resp) =
                                ui.allocate_exact_size(Vec2::new(avail_w, row_h), Sense::click());

                            if row_resp.clicked() {
                                if expanded {
                                    self.expanded_matches.remove(&m.id);
                                } else {
                                    self.expanded_matches.insert(m.id);
                                }
                            }

                            if ui.is_rect_visible(row_rect) {
                                let p = ui.painter();
                                if row_resp.hovered() || expanded {
                                    p.rect_filled(row_rect, CornerRadius::ZERO, pal.hover_bg);
                                }
                                let bx = row_rect.left();
                                let cy = row_rect.center().y;

                                p.text(
                                    Pos2::new(bx + cols.date_x, cy),
                                    Align2::LEFT_CENTER,
                                    &m.date_label,
                                    mono(11.5),
                                    pal.text_secondary,
                                );

                                p.text(
                                    Pos2::new(bx + cols.hero_x, cy - 7.0),
                                    Align2::LEFT_CENTER,
                                    &m.hero,
                                    sans(12.5),
                                    pal.text_primary,
                                );
                                let indicator = if expanded { "▾" } else { "▸" };
                                p.text(
                                    Pos2::new(bx + cols.hero_x, cy + 9.0),
                                    Align2::LEFT_CENTER,
                                    format!(
                                        "{indicator} {} · {} rds",
                                        m.mode.label(),
                                        m.rounds.len() + 6
                                    ),
                                    mono(10.0),
                                    pal.text_muted,
                                );

                                let top_half = match m.mode {
                                    GameMode::Solo => m.placement <= 4,
                                    GameMode::Duos => m.placement <= 2,
                                };
                                let place_color = if top_half {
                                    pal.semantic_win
                                } else {
                                    pal.semantic_loss
                                };
                                p.text(
                                    Pos2::new(bx + cols.place_x, cy),
                                    Align2::RIGHT_CENTER,
                                    format!("#{}", m.placement),
                                    mono(13.0),
                                    place_color,
                                );

                                p.text(
                                    Pos2::new(bx + cols.mmr_x, cy - 7.0),
                                    Align2::RIGHT_CENTER,
                                    format!("{}", m.mmr_after),
                                    mono(12.0),
                                    pal.text_primary,
                                );
                                let delta_color = if m.mmr_delta >= 0 {
                                    pal.semantic_win
                                } else {
                                    pal.semantic_loss
                                };
                                p.text(
                                    Pos2::new(bx + cols.mmr_x, cy + 9.0),
                                    Align2::RIGHT_CENTER,
                                    format!("{:+}", m.mmr_delta),
                                    mono(10.5),
                                    delta_color,
                                );

                                p.text(
                                    Pos2::new(bx + cols.tribe_x, cy),
                                    Align2::LEFT_CENTER,
                                    m.tribe.label(),
                                    sans(12.0),
                                    pal.text_secondary,
                                );

                                p.text(
                                    Pos2::new(bx + cols.dur_x, cy),
                                    Align2::RIGHT_CENTER,
                                    format!("{:02}:{:02}", m.duration_mins, m.duration_secs),
                                    mono(11.5),
                                    pal.text_secondary,
                                );

                                let gap = 4.0;
                                let board_top = cy - token_h * 0.5;
                                let mut board_end_x = bx + cols.board_x;
                                for (idx, minion) in m.final_board.iter().take(7).enumerate() {
                                    let tx = bx + cols.board_x + idx as f32 * (token_w + gap);
                                    let token_rect = Rect::from_min_size(
                                        Pos2::new(tx, board_top),
                                        Vec2::new(token_w, token_h),
                                    );
                                    board_end_x = token_rect.right();
                                    visuals
                                        .paint_minion_token_in_rect(ui, token_rect, minion, false);
                                    if ui.rect_contains_pointer(token_rect) {
                                        visuals.show_card_preview_tooltip_with_build(
                                            ui.ctx(),
                                            token_rect,
                                            minion,
                                            Some(m.hs_build),
                                        );
                                    }
                                }

                                // Picked active match modifiers: sharp 28px 0px-corner squares trailing Final Board (max 4, zero column bloat)
                                if !picked_mods.is_empty() {
                                    let sq = 28.0_f32;
                                    let sq_gap = 4.0_f32;
                                    let cluster_w = picked_mods.len() as f32 * sq
                                        + (picked_mods.len().saturating_sub(1)) as f32 * sq_gap;
                                    let mod_right = bx + cols.tribe_x - 16.0;
                                    let mod_start_x =
                                        (mod_right - cluster_w).max(board_end_x + 12.0);
                                    if mod_start_x + sq <= mod_right + 2.0 {
                                        let sep_x = (mod_start_x - 7.0).floor() + 0.5;
                                        p.line_segment(
                                            [
                                                Pos2::new(sep_x, cy - 14.0),
                                                Pos2::new(sep_x, cy + 14.0),
                                            ],
                                            Stroke::new(1.0, pal.hairline),
                                        );
                                        let sq_top = cy - sq * 0.5;
                                        for (m_idx, &card_id) in picked_mods.iter().enumerate() {
                                            let sx = mod_start_x + m_idx as f32 * (sq + sq_gap);
                                            if sx + sq > mod_right + 1.0 {
                                                break;
                                            }
                                            let tile_rect = Rect::from_min_size(
                                                Pos2::new(sx, sq_top),
                                                Vec2::splat(sq),
                                            );
                                            visuals.paint_square_tile(
                                                ui,
                                                tile_rect,
                                                card_id,
                                                true,
                                                pal.hairline,
                                                None,
                                                pal,
                                            );
                                            if ui.rect_contains_pointer(tile_rect) {
                                                visuals.show_tile_card_preview(
                                                    ui.ctx(),
                                                    tile_rect,
                                                    card_id,
                                                    Some(m.hs_build),
                                                );
                                            }
                                        }
                                    }
                                }

                                let y = (row_rect.bottom() - 0.5).floor() + 0.5;
                                p.line_segment(
                                    [
                                        Pos2::new(row_rect.left(), y),
                                        Pos2::new(row_rect.right(), y),
                                    ],
                                    Stroke::new(1.0, pal.row_hairline),
                                );
                            }
                            row_resp.on_hover_cursor(egui::CursorIcon::PointingHand);

                            if expanded {
                                if let Some(req) = show_round_timeline(ui, m, visuals, pal) {
                                    open_sim = Some(req);
                                }
                                h_hairline(ui, pal.row_hairline);
                            }
                        }
                    });
            });

        open_sim
    }
}

struct TableCols {
    date_x: f32,
    hero_x: f32,
    place_x: f32,
    mmr_x: f32,
    board_x: f32,
    board_w: f32,
    tribe_x: f32,
    dur_x: f32,
}

impl TableCols {
    fn compute(total_w: f32) -> Self {
        let date_x = 4.0;
        let hero_x = 76.0;
        let place_x = 256.0;
        let mmr_x = 324.0;
        let board_x = 346.0;
        let dur_x = total_w - 6.0;
        let tribe_x = (total_w - 150.0).max(board_x + 364.0);
        let board_w = (tribe_x - board_x - 16.0).max(350.0);
        Self {
            date_x,
            hero_x,
            place_x,
            mmr_x,
            board_x,
            board_w,
            tribe_x,
            dur_x,
        }
    }
}

fn show_round_timeline(
    ui: &mut egui::Ui,
    m: &FixtureMatch,
    visuals: &mut AlmanacVisuals,
    pal: Palette,
) -> Option<OpenSimRequest> {
    let mut open_req = None;
    ui.add_space(6.0);
    egui::Frame::new()
        .fill(pal.bg)
        .stroke(Stroke::new(1.0, pal.hairline))
        .corner_radius(CornerRadius::ZERO)
        .inner_margin(egui::Margin::symmetric(12, 6))
        .show(ui, |ui| {
            let row_w = ui.available_width();

            // Pinned 36px Decision Strip across top of expanded match frame
            if !m.decisions.is_empty() {
                show_decision_strip(ui, m, row_w, visuals, pal);
                h_hairline(ui, pal.hairline);
            }

            let token_w = 48.0_f32;
            let token_h = token_w * 1.2;
            let row_h = token_h + 10.0;

            for (idx, round) in m.rounds.iter().enumerate() {
                let (row_rect, row_resp) =
                    ui.allocate_exact_size(Vec2::new(row_w, row_h), Sense::click());

                if row_resp.clicked() {
                    let friendly_modifiers = m
                        .modifiers
                        .iter()
                        .filter(|md| md.side == CombatSide::Friendly)
                        .map(|md| md.card_id.clone())
                        .collect();
                    let opponent_modifiers = m
                        .modifiers
                        .iter()
                        .filter(|md| md.side == CombatSide::Opposing)
                        .map(|md| md.card_id.clone())
                        .collect();
                    open_req = Some(OpenSimRequest {
                        hero: m.hero.clone(),
                        round: round.clone(),
                        friendly_modifiers,
                        opponent_modifiers,
                    });
                }

                if ui.is_rect_visible(row_rect) {
                    let p = ui.painter();
                    let hovered = row_resp.hovered();
                    if hovered {
                        p.rect_filled(row_rect, CornerRadius::ZERO, pal.hover_bg);
                    }
                    let bx = row_rect.left() + 6.0;
                    let cy = row_rect.center().y;

                    p.text(
                        Pos2::new(bx, cy),
                        Align2::LEFT_CENTER,
                        format!("R{:02}", round.round),
                        mono(11.5),
                        pal.text_secondary,
                    );

                    p.text(
                        Pos2::new(bx + 42.0, cy),
                        Align2::LEFT_CENTER,
                        format!("vs {}", round.opponent_hero),
                        sans(12.0),
                        pal.text_primary,
                    );

                    p.text(
                        Pos2::new(bx + 210.0, cy),
                        Align2::LEFT_CENTER,
                        format!(
                            "W {:4.1}%  T {:3.1}%  L {:4.1}%",
                            round.win_pct, round.tie_pct, round.loss_pct
                        ),
                        mono(11.0),
                        pal.text_secondary,
                    );

                    let (dmg_label, dmg_color) = if round.actual_damage > 0 {
                        (format!("+{:2} dmg", round.actual_damage), pal.semantic_win)
                    } else if round.actual_damage < 0 {
                        (format!("{:3} hp", round.actual_damage), pal.semantic_loss)
                    } else {
                        ("tie".to_owned(), pal.text_secondary)
                    };
                    p.text(
                        Pos2::new(bx + 410.0, cy),
                        Align2::RIGHT_CENTER,
                        dmg_label,
                        mono(11.5),
                        dmg_color,
                    );

                    let board_x = bx + 432.0;
                    let board_top = cy - token_h * 0.5;
                    for (t_idx, minion) in round.opponent_board.iter().take(7).enumerate() {
                        let tx = board_x + t_idx as f32 * (token_w + 4.0);
                        if tx + token_w > row_rect.right() - 62.0 {
                            break;
                        }
                        let token_rect = Rect::from_min_size(
                            Pos2::new(tx, board_top),
                            Vec2::new(token_w, token_h),
                        );
                        visuals.paint_minion_token_in_rect(ui, token_rect, minion, false);
                        if ui.rect_contains_pointer(token_rect) {
                            visuals.show_card_preview_tooltip_with_build(
                                ui.ctx(),
                                token_rect,
                                minion,
                                Some(m.hs_build),
                            );
                        }
                    }

                    if hovered {
                        p.text(
                            Pos2::new(row_rect.right() - 8.0, cy),
                            Align2::RIGHT_CENTER,
                            "Open →",
                            mono(11.5),
                            pal.accent_coral,
                        );
                    }

                    if idx + 1 < m.rounds.len() {
                        let y = (row_rect.bottom() - 0.5).floor() + 0.5;
                        p.line_segment(
                            [
                                Pos2::new(row_rect.left(), y),
                                Pos2::new(row_rect.right(), y),
                            ],
                            Stroke::new(1.0, pal.sub_row_hairline),
                        );
                    }
                }
                row_resp.on_hover_cursor(egui::CursorIcon::PointingHand);
            }
        });
    ui.add_space(6.0);
    open_req
}

fn show_decision_strip(
    ui: &mut egui::Ui,
    m: &FixtureMatch,
    row_w: f32,
    visuals: &mut AlmanacVisuals,
    pal: Palette,
) {
    let (strip_rect, _) = ui.allocate_exact_size(Vec2::new(row_w, 38.0), Sense::hover());
    if !ui.is_rect_visible(strip_rect) {
        return;
    }
    let p = ui.painter();
    let cy = strip_rect.center().y;
    let sq = 26.0_f32;
    let sq_top = cy - sq * 0.5;
    let sq_gap = 3.0_f32;
    let unpicked_border = if ui.ctx().style().visuals.dark_mode {
        Color32::from_rgb(0x26, 0x26, 0x26)
    } else {
        pal.hairline
    };

    let mut x = strip_rect.left() + 6.0;
    for (g_idx, decision) in m.decisions.iter().enumerate() {
        if g_idx > 0 {
            x += 10.0;
            let sep_x = x.floor() + 0.5;
            p.line_segment(
                [
                    Pos2::new(sep_x, strip_rect.top() + 7.0),
                    Pos2::new(sep_x, strip_rect.bottom() - 7.0),
                ],
                Stroke::new(1.0, pal.hairline),
            );
            x += 11.0;
        }

        let turn_label = format!("T{}", decision.turn);
        p.text(
            Pos2::new(x, cy),
            Align2::LEFT_CENTER,
            &turn_label,
            mono(10.5),
            pal.text_muted,
        );
        x += if decision.turn >= 10 { 26.0 } else { 20.0 };

        let suffix = decision.currency.suffix();
        // Order picked tile(s) first, immediately followed by unpicked offerings (handles 1-of-4 & 2-of-5 uniformly)
        let mut ordered: Vec<(&bg_state_engine::DecisionOption, bool)> =
            Vec::with_capacity(decision.offered.len());
        for opt in &decision.offered {
            if decision.chosen.iter().any(|c| c == &opt.card_id) {
                ordered.push((opt, true));
            }
        }
        for opt in &decision.offered {
            if !decision.chosen.iter().any(|c| c == &opt.card_id) {
                ordered.push((opt, false));
            }
        }

        for (opt, picked) in ordered {
            if x + sq > strip_rect.right() - 4.0 {
                break;
            }
            let tile_rect = Rect::from_min_size(Pos2::new(x, sq_top), Vec2::splat(sq));
            let border = if picked {
                pal.accent_coral
            } else {
                unpicked_border
            };
            let badge = opt.cost.filter(|&c| c > 0).map(|c| (c, suffix));
            visuals.paint_square_tile(ui, tile_rect, &opt.card_id, picked, border, badge, pal);
            if ui.rect_contains_pointer(tile_rect) {
                visuals.show_tile_card_preview(ui.ctx(), tile_rect, &opt.card_id, Some(m.hs_build));
            }
            x += sq + sq_gap;
        }
    }
}
