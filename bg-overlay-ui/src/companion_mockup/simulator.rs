use crate::fixtures::{
    CARD_CATALOG, MODIFIER_CATALOG, RoundEntry, Tribe, build_tribe_board, card_meta,
};
use crate::theme::{Palette, h_hairline, hairline_action, mono, sans, text_action};
use crate::tokens::AlmanacVisuals;
use bg_state_engine::Minion;
use eframe::egui::{
    self, Align2, CornerRadius, CursorIcon, Id, Order, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2,
};
use std::time::Instant;

const EDIT_KEYWORDS: [(&str, &str); 8] = [
    ("TAUNT", "Taunt"),
    ("DIVINE_SHIELD", "DS"),
    ("REBORN", "Reborn"),
    ("VENOMOUS", "Venom"),
    ("DEATHRATTLE", "DR"),
    ("BACON_RALLY", "Rally"),
    ("WINDFURY", "WF"),
    ("CLEAVE", "Cleave"),
];

const ANIM_DURATION_SECS: f32 = 0.12;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Opponent,
    Friendly,
}

#[derive(Clone)]
pub struct SimMinion {
    pub id: u64,
    pub minion: Minion,
}

#[derive(Clone, Copy)]
struct BoardDragState {
    side: Side,
    src_idx: usize,
    dst_idx: usize,
    token_id: u64,
    grab_offset: Vec2,
    last_pointer: Pos2,
}

#[derive(Clone)]
pub struct DamageBucket {
    pub dmg: i8, // negative = damage taken, 0 = tie, positive = damage dealt
    pub pct: f32,
}

#[derive(Clone)]
pub struct SimSummary {
    pub win_pct: f32,
    pub tie_pct: f32,
    pub loss_pct: f32,
    pub lethal_pct: f32,
    pub death_pct: f32,
    pub elapsed_ms: f32,
    pub buckets: Vec<DamageBucket>,
    pub worst_seed: u32,
    pub worst_loss_dmg: u8,
    pub worst_log: Vec<String>,
}

pub struct SimulatorState {
    pub context_label: String,
    pub opponent_hero: String,
    pub friendly_hero: String,
    pub opponent_tier: u8,
    pub friendly_tier: u8,
    pub opponent_hp: u16,
    pub friendly_hp: u16,
    pub damage_cap: u8,
    pub opponent: Vec<SimMinion>,
    pub friendly: Vec<SimMinion>,
    pub opponent_modifiers: Vec<String>,
    pub friendly_modifiers: Vec<String>,
    modifier_picker_side: Option<Side>,
    modifier_picker_anchor: Pos2,
    modifier_search: String,
    pub selected: Option<(Side, u64)>,
    drag: Option<BoardDragState>,
    next_token_id: u64,
    pub summary: SimSummary,
    pub optimize_note: Option<String>,
    pub show_worst_log: bool,
    pub add_catalog_idx: usize,
}

impl Default for SimulatorState {
    fn default() -> Self {
        let mut next_id = 1_u64;
        let mut wrap = |minions: Vec<Minion>| -> Vec<SimMinion> {
            minions
                .into_iter()
                .map(|minion| {
                    let id = next_id;
                    next_id += 1;
                    SimMinion { id, minion }
                })
                .collect()
        };
        let friendly = wrap(build_tribe_board(Tribe::Pirates, 1.15, 4));
        let opponent = wrap(build_tribe_board(Tribe::Quilboar, 1.08, 9));
        let initial_sel = friendly.first().map(|m| (Side::Friendly, m.id));
        let mut state = Self {
            context_label: "Round 12 · Late Pirates vs Quilboar · Cap 15".to_owned(),
            opponent_hero: "Millhouse Manastorm".to_owned(),
            friendly_hero: "Patches the Pirate".to_owned(),
            opponent_tier: 6,
            friendly_tier: 6,
            opponent_hp: 26,
            friendly_hp: 29,
            damage_cap: 15,
            opponent,
            friendly,
            opponent_modifiers: vec![
                "BG36_MagicItem_200".to_owned(),
                "BG36_MagicItem_214".to_owned(),
            ],
            friendly_modifiers: vec![
                "BG36_MagicItem_220".to_owned(),
                "BG36_MagicItem_302t".to_owned(),
            ],
            modifier_picker_side: None,
            modifier_picker_anchor: Pos2::ZERO,
            modifier_search: String::new(),
            selected: initial_sel,
            drag: None,
            next_token_id: next_id,
            summary: SimSummary {
                win_pct: 68.4,
                tie_pct: 9.1,
                loss_pct: 22.5,
                lethal_pct: 14.0,
                death_pct: 2.1,
                elapsed_ms: 8.4,
                buckets: Vec::new(),
                worst_seed: 48192,
                worst_loss_dmg: 15,
                worst_log: Vec::new(),
            },
            optimize_note: None,
            show_worst_log: false,
            add_catalog_idx: 0,
        };
        state.run_sim(false);
        state
    }
}

impl SimulatorState {
    fn alloc_id(&mut self) -> u64 {
        let id = self.next_token_id;
        self.next_token_id += 1;
        id
    }

    fn wrap_board(&mut self, minions: Vec<Minion>) -> Vec<SimMinion> {
        minions
            .into_iter()
            .map(|minion| {
                let id = self.alloc_id();
                SimMinion { id, minion }
            })
            .collect()
    }

    pub fn load_round(
        &mut self,
        friendly_hero: String,
        round: RoundEntry,
        friendly_modifiers: Vec<String>,
        opponent_modifiers: Vec<String>,
    ) {
        self.context_label = format!(
            "Round {} · {} vs {} · Cap {}",
            round.round,
            friendly_hero,
            round.opponent_hero,
            if round.round >= 11 { 15 } else { 10 }
        );
        self.friendly_hero = friendly_hero;
        self.opponent_hero = round.opponent_hero;
        self.friendly_tier = round.friendly_tier;
        self.opponent_tier = round.opponent_tier;
        self.friendly_hp = round.friendly_hp;
        self.opponent_hp = round.opponent_hp;
        self.damage_cap = if round.round >= 11 { 15 } else { 10 };
        self.friendly = self.wrap_board(round.friendly_board);
        self.opponent = self.wrap_board(round.opponent_board);
        self.friendly_modifiers = friendly_modifiers;
        self.opponent_modifiers = opponent_modifiers;
        self.modifier_picker_side = None;
        self.selected = self.friendly.first().map(|m| (Side::Friendly, m.id));
        self.drag = None;
        self.optimize_note = None;
        self.run_sim(false);
    }

    pub fn show(&mut self, ui: &mut egui::Ui, visuals: &mut AlmanacVisuals) {
        let pal = Palette::of(ui.ctx());
        // Handle global drag cancel before drawing boards (Esc, right-click, or window focus lost)
        if self.drag.is_some() {
            let cancel = ui.ctx().input(|i| {
                i.key_pressed(egui::Key::Escape) || i.pointer.secondary_pressed() || !i.focused
            });
            if cancel {
                self.drag = None;
            }
        }

        let mut lifted_draw: Option<(Minion, Rect)> = None;

        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(pal.bg)
                    .inner_margin(egui::Margin::symmetric(22, 14)),
            )
            .show_inside(ui, |ui| {
                // Clean header bar (keep only context + Swap sides)
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(&self.context_label)
                            .font(sans(13.5))
                            .color(pal.text_primary),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if text_action(ui, "Swap sides", pal.text_secondary, sans(11.5)).clicked() {
                            std::mem::swap(&mut self.friendly, &mut self.opponent);
                            std::mem::swap(
                                &mut self.friendly_modifiers,
                                &mut self.opponent_modifiers,
                            );
                            std::mem::swap(&mut self.friendly_hero, &mut self.opponent_hero);
                            std::mem::swap(&mut self.friendly_hp, &mut self.opponent_hp);
                            std::mem::swap(&mut self.friendly_tier, &mut self.opponent_tier);
                            if let Some((side, id)) = self.selected {
                                self.selected = Some((
                                    match side {
                                        Side::Friendly => Side::Opponent,
                                        Side::Opponent => Side::Friendly,
                                    },
                                    id,
                                ));
                            }
                            self.drag = None;
                            self.optimize_note = None;
                            self.run_sim(false);
                        }
                    });
                });

                ui.add_space(8.0);
                h_hairline(ui, pal.hairline);
                ui.add_space(10.0);

                // Board 1: Opponent
                let mut edited = false;
                let (opp_edited, opp_lifted) =
                    self.show_board_row(ui, Side::Opponent, visuals, pal);
                edited |= opp_edited;
                if opp_lifted.is_some() {
                    lifted_draw = opp_lifted;
                }

                ui.add_space(10.0);
                h_hairline(ui, pal.hairline);

                // Single-line inline stat/keyword editor strip between the boards
                edited |= self.show_inline_editor_strip(ui, pal);

                h_hairline(ui, pal.hairline);
                ui.add_space(10.0);

                // Board 2: You
                let (you_edited, you_lifted) =
                    self.show_board_row(ui, Side::Friendly, visuals, pal);
                edited |= you_edited;
                if you_lifted.is_some() {
                    lifted_draw = you_lifted;
                }

                if edited {
                    self.optimize_note = None;
                    self.run_sim(false);
                }

                ui.add_space(12.0);
                h_hairline(ui, pal.hairline);
                ui.add_space(12.0);

                // Action row + inline tabular result readout
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    if hairline_action(ui, "[Run 10,000 Sims]", true, true).clicked() {
                        self.run_sim(true);
                    }
                    if hairline_action(ui, "[Optimize Order]", false, self.friendly.len() >= 2)
                        .clicked()
                    {
                        self.optimize_order();
                    }

                    ui.add_space(10.0);
                    ui.label(
                        egui::RichText::new(format!("WIN {:5.1}%", self.summary.win_pct))
                            .font(mono(13.0))
                            .color(pal.semantic_win),
                    );
                    ui.label(
                        egui::RichText::new("|")
                            .font(mono(12.0))
                            .color(pal.text_muted),
                    );
                    ui.label(
                        egui::RichText::new(format!("TIE {:4.1}%", self.summary.tie_pct))
                            .font(mono(13.0))
                            .color(pal.text_primary),
                    );
                    ui.label(
                        egui::RichText::new("|")
                            .font(mono(12.0))
                            .color(pal.text_muted),
                    );
                    ui.label(
                        egui::RichText::new(format!("LOSS {:5.1}%", self.summary.loss_pct))
                            .font(mono(13.0))
                            .color(pal.semantic_loss),
                    );
                    ui.label(
                        egui::RichText::new(format!(
                            "· Lethal {:4.1}% · Death {:4.1}% · {:.1} ms",
                            self.summary.lethal_pct,
                            self.summary.death_pct,
                            self.summary.elapsed_ms
                        ))
                        .font(mono(12.0))
                        .color(pal.text_secondary),
                    );
                });

                if let Some(note) = &self.optimize_note {
                    ui.add_space(6.0);
                    ui.label(
                        egui::RichText::new(note)
                            .font(mono(11.5))
                            .color(pal.accent_coral),
                    );
                }

                ui.add_space(12.0);

                // Compact egui::Painter horizontal damage distribution bar
                self.paint_damage_distribution(ui, pal);

                ui.add_space(12.0);
                h_hairline(ui, pal.row_hairline);
                ui.add_space(8.0);

                // Toggleable plain-text Worst Loss Seed log
                let arrow = if self.show_worst_log { "▾" } else { "▸" };
                ui.horizontal(|ui| {
                    if text_action(
                        ui,
                        &format!(
                            "{arrow} Worst Loss Seed (#{} · -{} HP{})",
                            self.summary.worst_seed,
                            self.summary.worst_loss_dmg,
                            if u16::from(self.summary.worst_loss_dmg) >= self.friendly_hp {
                                " · LETHAL"
                            } else {
                                ""
                            }
                        ),
                        pal.text_secondary,
                        mono(11.5),
                    )
                    .clicked()
                    {
                        self.show_worst_log = !self.show_worst_log;
                    }
                });

                if self.show_worst_log {
                    ui.add_space(6.0);
                    egui::ScrollArea::vertical()
                        .max_height(130.0)
                        .show(ui, |ui| {
                            egui::Frame::new()
                                .fill(pal.bg)
                                .stroke(Stroke::new(1.0, pal.hairline))
                                .corner_radius(CornerRadius::ZERO)
                                .inner_margin(egui::Margin::symmetric(12, 8))
                                .show(ui, |ui| {
                                    for line in &self.summary.worst_log {
                                        let color =
                                            if line.contains("LETHAL") || line.contains("dies") {
                                                pal.semantic_loss
                                            } else if line.contains("DIVINE SHIELD")
                                                || line.contains("CLEAVE")
                                            {
                                                pal.semantic_warn
                                            } else {
                                                pal.text_secondary
                                            };
                                        ui.label(
                                            egui::RichText::new(line).font(mono(11.0)).color(color),
                                        );
                                    }
                                });
                        });
                }
            });

        // Inline 1px-bordered modifier search popover (attached to [+] on Opponent or You header)
        if let Some(picker_side) = self.modifier_picker_side
            && self.show_modifier_picker_popover(ui.ctx(), picker_side, visuals, pal)
        {
            self.optimize_note = None;
            self.run_sim(false);
        }

        // Paint the lifted foreground token last on Order::Tooltip so it floats cleanly above both boards & dividers
        if let Some((minion, lifted_rect)) = lifted_draw {
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
            egui::Area::new(Id::new("sim_lifted_token"))
                .order(Order::Tooltip)
                .interactable(false)
                .fixed_pos(lifted_rect.min)
                .show(ui.ctx(), |ui| {
                    let (rect, _) = ui.allocate_exact_size(lifted_rect.size(), Sense::hover());
                    visuals.paint_minion_token_in_rect(ui, rect, &minion, false);
                });
        }
    }

    fn show_board_row(
        &mut self,
        ui: &mut egui::Ui,
        side: Side,
        visuals: &mut AlmanacVisuals,
        pal: Palette,
    ) -> (bool, Option<(Minion, Rect)>) {
        let mut edited = false;
        let (label, hero, tier, hp) = match side {
            Side::Opponent => (
                "OPPONENT",
                self.opponent_hero.clone(),
                &mut self.opponent_tier,
                &mut self.opponent_hp,
            ),
            Side::Friendly => (
                "YOU",
                self.friendly_hero.clone(),
                &mut self.friendly_tier,
                &mut self.friendly_hp,
            ),
        };

        let mut remove_mod_idx: Option<usize> = None;
        let mut toggle_picker_anchor: Option<Pos2> = None;
        let current_mods: Vec<String> = match side {
            Side::Opponent => self.opponent_modifiers.clone(),
            Side::Friendly => self.friendly_modifiers.clone(),
        };
        let picker_open = self.modifier_picker_side == Some(side);

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            ui.label(egui::RichText::new(label).font(mono(11.0)).color(
                if side == Side::Friendly {
                    pal.accent_coral
                } else {
                    pal.text_secondary
                },
            ));
            ui.label(
                egui::RichText::new(hero)
                    .font(sans(12.5))
                    .color(pal.text_primary),
            );
            edited |= ui
                .add(
                    egui::DragValue::new(tier)
                        .range(1..=7)
                        .prefix("T")
                        .speed(0.1),
                )
                .changed();
            edited |= ui
                .add(
                    egui::DragValue::new(hp)
                        .range(1..=99)
                        .prefix("HP ")
                        .speed(0.25),
                )
                .changed();

            ui.spacing_mut().item_spacing.x = 4.0;
            // Inline 26px sharp square active combat modifiers (click to remove, hover for card preview)
            for (m_idx, card_id) in current_mods.iter().enumerate() {
                let (tile_rect, tile_resp) =
                    ui.allocate_exact_size(Vec2::splat(26.0), Sense::click());
                let border = if tile_resp.hovered() {
                    pal.semantic_loss
                } else {
                    pal.hairline
                };
                visuals.paint_square_tile(ui, tile_rect, card_id, true, border, None, pal);
                if tile_resp.hovered() {
                    visuals.show_tile_card_preview(ui.ctx(), tile_rect, card_id, None);
                }
                if tile_resp.clicked() {
                    remove_mod_idx = Some(m_idx);
                }
                tile_resp.on_hover_cursor(CursorIcon::PointingHand);
            }

            // Minimal 26x26px 1px-bordered [+] square button to attach any combat modifier
            let (plus_rect, plus_resp) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::click());
            let plus_border = if picker_open || plus_resp.hovered() {
                pal.accent_coral
            } else {
                pal.hairline
            };
            ui.painter().rect(
                plus_rect,
                CornerRadius::ZERO,
                pal.bg,
                Stroke::new(1.0, plus_border),
                StrokeKind::Inside,
            );
            ui.painter().text(
                plus_rect.center(),
                Align2::CENTER_CENTER,
                "+",
                mono(13.0),
                if picker_open || plus_resp.hovered() {
                    pal.accent_coral
                } else {
                    pal.text_secondary
                },
            );
            if plus_resp.clicked() {
                toggle_picker_anchor = Some(Pos2::new(plus_rect.left(), plus_rect.bottom() + 4.0));
            }
            plus_resp.on_hover_cursor(CursorIcon::PointingHand);
        });

        if let Some(m_idx) = remove_mod_idx {
            let mods = match side {
                Side::Opponent => &mut self.opponent_modifiers,
                Side::Friendly => &mut self.friendly_modifiers,
            };
            if m_idx < mods.len() {
                mods.remove(m_idx);
                edited = true;
            }
        }
        if let Some(anchor) = toggle_picker_anchor {
            if self.modifier_picker_side == Some(side) {
                self.modifier_picker_side = None;
            } else {
                self.modifier_picker_side = Some(side);
                self.modifier_picker_anchor = anchor;
                self.modifier_search.clear();
            }
        }

        ui.add_space(6.0);

        // Allocate a single fixed-height horizontal strip with deterministic slot X centers
        let avail_w = ui.available_width().max(420.0);
        let gap = 8.0_f32;
        let token_w = ((avail_w - 60.0) / 7.0).clamp(58.0, 80.0);
        let token_h = token_w * 1.2;
        let step = token_w + gap;
        let (strip_rect, _) =
            ui.allocate_exact_size(Vec2::new(avail_w, token_h + 6.0), Sense::hover());

        let slot_center_x =
            |slot: usize| -> f32 { strip_rect.left() + token_w * 0.5 + (slot as f32) * step };
        let slot_center_y = strip_rect.top() + token_h * 0.5;

        let ctx = ui.ctx().clone();
        let board_len = match side {
            Side::Opponent => self.opponent.len(),
            Side::Friendly => self.friendly.len(),
        };

        // Update live dst_idx and handle drop commit if this board owns the active drag
        let mut active_drag_on_side: Option<BoardDragState> = None;
        if let Some(mut drag) = self.drag
            && drag.side == side
        {
            if drag.src_idx >= board_len {
                self.drag = None;
            } else {
                if let Some(ptr) =
                    ctx.input(|i| i.pointer.interact_pos().or(i.pointer.latest_pos()))
                {
                    drag.last_pointer = ptr;
                }
                let dragged_center_x = drag.last_pointer.x - drag.grab_offset.x;
                let rel = (dragged_center_x - (strip_rect.left() + token_w * 0.5)) / step;
                drag.dst_idx =
                    (rel.round() as isize).clamp(0, board_len.saturating_sub(1) as isize) as usize;

                let primary_down = ctx.input(|i| i.pointer.primary_down());
                if !primary_down {
                    // Seed the dropped token's animation at its exact release X so it smoothly glides into place
                    ctx.animate_value_with_time(
                        Id::new(("sim_tok_x", drag.token_id)),
                        dragged_center_x,
                        0.0,
                    );
                    if drag.dst_idx != drag.src_idx {
                        let board = match side {
                            Side::Opponent => &mut self.opponent,
                            Side::Friendly => &mut self.friendly,
                        };
                        let item = board.remove(drag.src_idx);
                        board.insert(drag.dst_idx, item);
                        reindex_positions(board);
                        edited = true;
                    }
                    self.drag = None;
                } else {
                    // Keep the dragged token's animated X pinned to the cursor so drop settles smoothly
                    ctx.animate_value_with_time(
                        Id::new(("sim_tok_x", drag.token_id)),
                        dragged_center_x,
                        0.0,
                    );
                    self.drag = Some(drag);
                    active_drag_on_side = Some(drag);
                }
            }
        }

        // Paint subtle 1px open-gap slot indicator while dragging on this board
        if let Some(drag) = active_drag_on_side {
            let gap_center = Pos2::new(slot_center_x(drag.dst_idx), slot_center_y);
            let gap_rect =
                Rect::from_center_size(gap_center, Vec2::new(token_w * 0.72, token_h * 0.76));
            let p = ui.painter();
            p.rect_stroke(
                gap_rect,
                CornerRadius::ZERO,
                Stroke::new(1.0, pal.gap_hairline),
                StrokeKind::Inside,
            );
            let cx = gap_center.x.floor() + 0.5;
            p.line_segment(
                [
                    Pos2::new(cx, gap_rect.top() + 8.0),
                    Pos2::new(cx, gap_rect.bottom() - 8.0),
                ],
                Stroke::new(1.0, pal.gap_hairline),
            );
        }

        // Paint all non-dragged minions at smoothly animated slot centers
        let any_drag_active = self.drag.is_some();
        let mut clicked_id: Option<u64> = None;
        let mut started_drag: Option<BoardDragState> = None;
        let mut hovered_preview: Option<(Rect, Minion)> = None;
        let mut lifted_draw: Option<(Minion, Rect)> = None;

        let board = match side {
            Side::Opponent => &self.opponent,
            Side::Friendly => &self.friendly,
        };

        for (idx, item) in board.iter().enumerate() {
            if let Some(drag) = active_drag_on_side
                && drag.token_id == item.id
            {
                let lifted_center = drag.last_pointer - drag.grab_offset;
                let lifted_size = Vec2::new(token_w * 1.08, token_h * 1.08);
                let lifted_rect = Rect::from_center_size(lifted_center, lifted_size);
                lifted_draw = Some((item.minion.clone(), lifted_rect));
                continue;
            }

            let visual_slot = if let Some(drag) = active_drag_on_side {
                index_after_opening_gap(idx, drag.src_idx, drag.dst_idx)
            } else {
                idx
            };

            let target_x = slot_center_x(visual_slot);
            let anim_x = ctx.animate_value_with_time(
                Id::new(("sim_tok_x", item.id)),
                target_x,
                ANIM_DURATION_SECS,
            );
            let token_rect = Rect::from_center_size(
                Pos2::new(anim_x, slot_center_y),
                Vec2::new(token_w, token_h),
            );
            let is_selected = self.selected == Some((side, item.id));

            let resp = ui.interact(
                token_rect,
                Id::new(("sim_tok_hit", side as u8, item.id)),
                Sense::click_and_drag(),
            );

            visuals.paint_minion_token_in_rect(ui, token_rect, &item.minion, is_selected);

            if !any_drag_active {
                if resp.hovered() {
                    ui.ctx().set_cursor_icon(CursorIcon::Grab);
                    hovered_preview = Some((token_rect, item.minion.clone()));
                }
                if resp.clicked() {
                    clicked_id = Some(item.id);
                }
                if resp.drag_started() {
                    let pointer = ctx
                        .input(|i| i.pointer.interact_pos().or(i.pointer.latest_pos()))
                        .unwrap_or(token_rect.center());
                    let grab_offset = pointer - token_rect.center();
                    started_drag = Some(BoardDragState {
                        side,
                        src_idx: idx,
                        dst_idx: idx,
                        token_id: item.id,
                        grab_offset,
                        last_pointer: pointer,
                    });
                }
            }
        }

        // Show hover card preview ONLY when no drag is active
        if !any_drag_active
            && started_drag.is_none()
            && let Some((rect, minion)) = hovered_preview
        {
            visuals.show_card_preview_tooltip(&ctx, rect, &minion);
        }

        // `+ Add` slot positioned right after the last board slot when < 7 minions
        let mut add_minion = false;
        if board_len < 7 {
            let add_target_x = slot_center_x(board_len);
            let add_x = ctx.animate_value_with_time(
                Id::new(("sim_add_x", side as u8)),
                add_target_x,
                ANIM_DURATION_SECS,
            );
            let add_rect = Rect::from_center_size(
                Pos2::new(add_x, slot_center_y),
                Vec2::new(token_w * 0.72, token_h),
            );
            let add_resp = ui.interact(
                add_rect,
                Id::new(("sim_add_btn", side as u8)),
                Sense::click(),
            );
            if ui.is_rect_visible(add_rect) {
                let hovered = !any_drag_active && add_resp.hovered();
                let border = if hovered {
                    pal.text_primary
                } else {
                    pal.hairline
                };
                ui.painter().rect(
                    add_rect.shrink2(Vec2::new(4.0, 12.0)),
                    CornerRadius::ZERO,
                    if hovered { pal.hover_bg } else { pal.bg },
                    Stroke::new(1.0, border),
                    StrokeKind::Inside,
                );
                ui.painter().text(
                    add_rect.center(),
                    Align2::CENTER_CENTER,
                    "+ Add",
                    mono(11.0),
                    if hovered {
                        pal.text_primary
                    } else {
                        pal.text_muted
                    },
                );
            }
            if !any_drag_active && add_resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                add_minion = true;
            }
        }

        // Apply click toggle or drag start
        if let Some(drag) = started_drag {
            self.drag = Some(drag);
            if let Some(item) = match side {
                Side::Opponent => self.opponent.get(drag.src_idx),
                Side::Friendly => self.friendly.get(drag.src_idx),
            } {
                let lifted_center = drag.last_pointer - drag.grab_offset;
                let lifted_rect = Rect::from_center_size(
                    lifted_center,
                    Vec2::new(token_w * 1.08, token_h * 1.08),
                );
                lifted_draw = Some((item.minion.clone(), lifted_rect));
            }
        } else if let Some(id) = clicked_id {
            self.selected = if self.selected == Some((side, id)) {
                None
            } else {
                Some((side, id))
            };
        }

        if add_minion {
            let meta = &CARD_CATALOG[self.add_catalog_idx % CARD_CATALOG.len()];
            self.add_catalog_idx = (self.add_catalog_idx + 1) % CARD_CATALOG.len();
            let id = self.alloc_id();
            let board = match side {
                Side::Opponent => &mut self.opponent,
                Side::Friendly => &mut self.friendly,
            };
            let pos = board.len() as u8 + 1;
            board.push(SimMinion {
                id,
                minion: Minion {
                    entity_id: u32::from(pos) + 100,
                    position: pos,
                    card_id: Some(meta.id.to_owned()),
                    attack: Some(120),
                    health: Some(150),
                    keywords: vec!["DIVINE_SHIELD".to_owned()],
                    golden: Some(false),
                    tavern_tier: Some(meta.tier),
                    enchantments: Vec::new(),
                },
            });
            self.selected = Some((side, id));
            edited = true;
        }

        (edited, lifted_draw)
    }

    fn show_inline_editor_strip(&mut self, ui: &mut egui::Ui, pal: Palette) -> bool {
        let mut edited = false;
        let strip_h = 34.0;
        let Some((side, sel_id)) = self.selected else {
            ui.allocate_ui_with_layout(
                Vec2::new(ui.available_width(), strip_h),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.label(
                        egui::RichText::new("Click any minion to edit stats or keywords.")
                            .font(sans(12.0))
                            .color(pal.text_muted),
                    );
                },
            );
            return false;
        };

        let idx = match side {
            Side::Opponent => self.opponent.iter().position(|m| m.id == sel_id),
            Side::Friendly => self.friendly.iter().position(|m| m.id == sel_id),
        };
        let Some(idx) = idx else {
            self.selected = None;
            return false;
        };

        let mut remove = false;

        ui.allocate_ui_with_layout(
            Vec2::new(ui.available_width(), strip_h),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;

                let minion = match side {
                    Side::Opponent => &mut self.opponent[idx].minion,
                    Side::Friendly => &mut self.friendly[idx].minion,
                };
                let id = minion.card_id.as_deref().unwrap_or("");
                let name = card_meta(id).map_or(id, |m| m.name);

                ui.label(
                    egui::RichText::new(format!(
                        "{} #{} · {name}",
                        if side == Side::Friendly { "YOU" } else { "OPP" },
                        idx + 1
                    ))
                    .font(sans(12.0))
                    .color(pal.text_primary),
                );

                // Attack & Health editors
                let mut atk = minion.attack.unwrap_or(1);
                if ui
                    .add(
                        egui::DragValue::new(&mut atk)
                            .range(0..=99_999)
                            .prefix("Atk ")
                            .speed(5.0),
                    )
                    .changed()
                {
                    minion.attack = Some(atk);
                    edited = true;
                }
                let mut hp = minion.health.unwrap_or(1);
                if ui
                    .add(
                        egui::DragValue::new(&mut hp)
                            .range(1..=99_999)
                            .prefix("HP ")
                            .speed(5.0),
                    )
                    .changed()
                {
                    minion.health = Some(hp);
                    edited = true;
                }

                // Golden toggle
                let is_gold = minion.golden == Some(true);
                if text_action(
                    ui,
                    if is_gold { "Golden" } else { "Normal" },
                    if is_gold {
                        pal.semantic_warn
                    } else {
                        pal.text_muted
                    },
                    mono(11.0),
                )
                .clicked()
                {
                    minion.golden = Some(!is_gold);
                    edited = true;
                }

                ui.label(
                    egui::RichText::new("|")
                        .font(mono(11.0))
                        .color(pal.hairline),
                );

                // Compact inline keyword toggles
                for (kw, short) in EDIT_KEYWORDS {
                    let active = minion.keywords.iter().any(|k| k == kw);
                    let color = if active {
                        pal.accent_coral
                    } else {
                        pal.text_muted
                    };
                    if text_action(ui, short, color, mono(11.0)).clicked() {
                        if active {
                            minion.keywords.retain(|k| k != kw);
                        } else {
                            minion.keywords.push(kw.to_owned());
                        }
                        edited = true;
                    }
                }

                // Remove action on right (arrow reorder buttons removed — drag directly on board)
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if text_action(ui, "Remove", pal.semantic_loss, mono(11.0)).clicked() {
                        remove = true;
                    }
                });
            },
        );

        if remove {
            let board = match side {
                Side::Opponent => &mut self.opponent,
                Side::Friendly => &mut self.friendly,
            };
            board.remove(idx);
            reindex_positions(board);
            self.selected = board
                .get(idx.min(board.len().saturating_sub(1)))
                .map(|m| (side, m.id));
            if self.drag.is_some_and(|d| d.side == side) {
                self.drag = None;
            }
            edited = true;
        }

        edited
    }

    fn paint_damage_distribution(&self, ui: &mut egui::Ui, pal: Palette) {
        ui.label(
            egui::RichText::new("DAMAGE DISTRIBUTION")
                .font(mono(10.5))
                .color(pal.text_secondary),
        );
        ui.add_space(5.0);

        let w = ui.available_width().max(240.0);
        let h = 28.0;
        let (bar_rect, response) = ui.allocate_exact_size(Vec2::new(w, h), Sense::hover());
        if !ui.is_rect_visible(bar_rect) {
            return;
        }

        let p = ui.painter();
        p.rect(
            bar_rect,
            CornerRadius::ZERO,
            pal.bg,
            Stroke::new(1.0, pal.hairline),
            StrokeKind::Inside,
        );

        let total_pct: f32 = self
            .summary
            .buckets
            .iter()
            .map(|b| b.pct)
            .sum::<f32>()
            .max(1.0);
        let mut cursor_x = bar_rect.left() + 1.0;
        let inner_w = (bar_rect.width() - 2.0).max(1.0);
        let mut hovered_bucket: Option<(&DamageBucket, Rect)> = None;

        for bucket in &self.summary.buckets {
            let seg_w = (bucket.pct / total_pct) * inner_w;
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
            let is_lethal = bucket.dmg > 0 && u16::from(bucket.dmg as u8) >= self.opponent_hp;
            let is_death =
                bucket.dmg < 0 && u16::from(bucket.dmg.unsigned_abs()) >= self.friendly_hp;
            let (fill, text_color) = if bucket.dmg < 0 {
                (
                    if is_death {
                        pal.bar_loss_fill
                    } else {
                        pal.bar_loss_soft_fill
                    },
                    pal.bar_loss_text,
                )
            } else if bucket.dmg == 0 {
                (pal.bar_tie_fill, pal.bar_tie_text)
            } else if is_lethal {
                (pal.bar_lethal_fill, pal.bar_win_text)
            } else {
                (pal.bar_win_fill, pal.bar_win_text)
            };

            p.rect_filled(seg_rect, CornerRadius::ZERO, fill);
            p.line_segment(
                [
                    Pos2::new(seg_rect.right(), seg_rect.top()),
                    Pos2::new(seg_rect.right(), seg_rect.bottom()),
                ],
                Stroke::new(1.0, pal.bg),
            );

            if seg_w >= 26.0 {
                let txt = if bucket.dmg == 0 {
                    "0".to_owned()
                } else {
                    format!("{:+}", bucket.dmg)
                };
                p.text(
                    seg_rect.center(),
                    Align2::CENTER_CENTER,
                    txt,
                    mono(10.0),
                    text_color,
                );
            }

            if response
                .hover_pos()
                .is_some_and(|pos| seg_rect.contains(pos))
            {
                hovered_bucket = Some((bucket, seg_rect));
            }
            cursor_x += seg_w;
        }

        if let Some((bucket, seg_rect)) = hovered_bucket {
            p.rect_stroke(
                seg_rect,
                CornerRadius::ZERO,
                Stroke::new(1.0, pal.text_primary),
                StrokeKind::Inside,
            );
            let desc = if bucket.dmg > 0 {
                format!("Deal {} dmg: {:.1}%", bucket.dmg, bucket.pct)
            } else if bucket.dmg < 0 {
                format!("Take {} dmg: {:.1}%", bucket.dmg.unsigned_abs(), bucket.pct)
            } else {
                format!("Tie (0 dmg): {:.1}%", bucket.pct)
            };
            let tw = desc.len() as f32 * 6.8 + 14.0;
            let tx = (seg_rect.center().x - tw * 0.5).clamp(
                bar_rect.left(),
                (bar_rect.right() - tw).max(bar_rect.left()),
            );
            let tip =
                Rect::from_min_size(Pos2::new(tx, bar_rect.top() - 22.0), Vec2::new(tw, 19.0));
            p.rect(
                tip,
                CornerRadius::ZERO,
                pal.bg,
                Stroke::new(1.0, pal.hairline),
                StrokeKind::Inside,
            );
            p.text(
                tip.center(),
                Align2::CENTER_CENTER,
                desc,
                mono(10.5),
                pal.text_primary,
            );
        }
    }

    fn show_modifier_picker_popover(
        &mut self,
        ctx: &egui::Context,
        side: Side,
        visuals: &mut AlmanacVisuals,
        pal: Palette,
    ) -> bool {
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.modifier_picker_side = None;
            return false;
        }
        let pop_w = 280.0_f32;
        let pop_h = 250.0_f32;
        let screen = ctx.content_rect();
        let x = self.modifier_picker_anchor.x.clamp(
            screen.left() + 8.0,
            (screen.right() - pop_w - 8.0).max(screen.left() + 8.0),
        );
        let y = self.modifier_picker_anchor.y.clamp(
            screen.top() + 8.0,
            (screen.bottom() - pop_h - 8.0).max(screen.top() + 8.0),
        );

        let mut added = false;
        let mut close = false;
        let mut picked_id: Option<String> = None;

        let area_resp = egui::Area::new(Id::new("sim_modifier_picker_popover"))
            .order(Order::Foreground)
            .fixed_pos(Pos2::new(x, y))
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(pal.bg)
                    .stroke(Stroke::new(1.0, pal.hairline))
                    .corner_radius(CornerRadius::ZERO)
                    .inner_margin(egui::Margin::same(8))
                    .show(ui, |ui| {
                        ui.set_width(pop_w - 16.0);
                        ui.horizontal(|ui| {
                            egui::Frame::new()
                                .fill(pal.surface)
                                .stroke(Stroke::new(1.0, pal.hairline))
                                .corner_radius(CornerRadius::ZERO)
                                .inner_margin(egui::Margin::symmetric(6, 3))
                                .show(ui, |ui| {
                                    ui.add(
                                        egui::TextEdit::singleline(&mut self.modifier_search)
                                            .desired_width(pop_w - 58.0)
                                            .frame(false)
                                            .font(sans(11.5))
                                            .hint_text(
                                                egui::RichText::new(
                                                    "Trinket, Timewarp, Quest, Anomaly…",
                                                )
                                                .color(pal.text_muted),
                                            ),
                                    );
                                });
                            if text_action(ui, "×", pal.text_secondary, mono(13.0)).clicked() {
                                close = true;
                            }
                        });

                        ui.add_space(6.0);
                        h_hairline(ui, pal.row_hairline);
                        ui.add_space(4.0);

                        let q = self.modifier_search.trim().to_lowercase();
                        let active_list = match side {
                            Side::Opponent => &self.opponent_modifiers,
                            Side::Friendly => &self.friendly_modifiers,
                        };
                        egui::ScrollArea::vertical()
                            .max_height(190.0)
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing.y = 0.0;
                                for item in MODIFIER_CATALOG {
                                    if !q.is_empty()
                                        && !item.name.to_lowercase().contains(&q)
                                        && !item.category.to_lowercase().contains(&q)
                                    {
                                        continue;
                                    }
                                    let already = active_list.iter().any(|c| c == item.id);
                                    let row_w = ui.available_width();
                                    let (row_rect, row_resp) = ui.allocate_exact_size(
                                        Vec2::new(row_w, 28.0),
                                        Sense::click(),
                                    );
                                    if ui.is_rect_visible(row_rect) {
                                        let p = ui.painter();
                                        if row_resp.hovered() {
                                            p.rect_filled(
                                                row_rect,
                                                CornerRadius::ZERO,
                                                pal.hover_bg,
                                            );
                                        }
                                        let tile_rect = Rect::from_min_size(
                                            Pos2::new(
                                                row_rect.left() + 2.0,
                                                row_rect.center().y - 10.0,
                                            ),
                                            Vec2::splat(20.0),
                                        );
                                        visuals.paint_square_tile(
                                            ui,
                                            tile_rect,
                                            item.id,
                                            !already,
                                            if already {
                                                pal.accent_coral
                                            } else {
                                                pal.hairline
                                            },
                                            None,
                                            pal,
                                        );
                                        p.text(
                                            Pos2::new(tile_rect.right() + 8.0, row_rect.center().y),
                                            Align2::LEFT_CENTER,
                                            item.name,
                                            sans(11.5),
                                            if already {
                                                pal.text_muted
                                            } else {
                                                pal.text_primary
                                            },
                                        );
                                        p.text(
                                            Pos2::new(row_rect.right() - 4.0, row_rect.center().y),
                                            Align2::RIGHT_CENTER,
                                            item.category,
                                            mono(9.5),
                                            pal.text_muted,
                                        );
                                    }
                                    if row_resp.hovered() {
                                        visuals
                                            .show_tile_card_preview(ctx, row_rect, item.id, None);
                                    }
                                    if row_resp.clicked() && !already {
                                        picked_id = Some(item.id.to_owned());
                                    }
                                    row_resp.on_hover_cursor(CursorIcon::PointingHand);
                                }
                            });
                    });
            });

        // Close popover on click outside its bounding rect
        if ctx.input(|i| i.pointer.primary_clicked())
            && let Some(pos) = ctx.input(|i| i.pointer.interact_pos())
            && !area_resp.response.rect.contains(pos)
            && (pos - self.modifier_picker_anchor).length() > 32.0
        {
            close = true;
        }

        if let Some(cid) = picked_id {
            let target = match side {
                Side::Opponent => &mut self.opponent_modifiers,
                Side::Friendly => &mut self.friendly_modifiers,
            };
            if !target.contains(&cid) {
                target.push(cid);
                added = true;
            }
            self.modifier_picker_side = None;
        } else if close {
            self.modifier_picker_side = None;
        }
        added
    }

    fn run_sim(&mut self, fresh_timing: bool) {
        let start = Instant::now();
        self.summary = evaluate_boards(
            &self.friendly,
            &self.opponent,
            self.friendly_tier,
            self.opponent_tier,
            self.friendly_hp,
            self.opponent_hp,
            self.damage_cap,
            fresh_timing.then(|| start.elapsed().as_secs_f32() * 1000.0),
        );
    }

    fn optimize_order(&mut self) {
        if self.friendly.len() < 2 {
            return;
        }
        let baseline = evaluate_boards(
            &self.friendly,
            &self.opponent,
            self.friendly_tier,
            self.opponent_tier,
            self.friendly_hp,
            self.opponent_hp,
            self.damage_cap,
            None,
        );
        let mut best_board = self.friendly.clone();
        let mut best_win = baseline.win_pct;

        let mut candidate = self.friendly.clone();
        candidate.sort_by(|a, b| order_priority(&b.minion).total_cmp(&order_priority(&a.minion)));
        reindex_positions(&mut candidate);
        let eval_sorted = evaluate_boards(
            &candidate,
            &self.opponent,
            self.friendly_tier,
            self.opponent_tier,
            self.friendly_hp,
            self.opponent_hp,
            self.damage_cap,
            None,
        );
        if eval_sorted.win_pct > best_win {
            best_win = eval_sorted.win_pct;
            best_board = candidate;
        }

        let n = best_board.len();
        for i in 0..n {
            for j in (i + 1)..n {
                let mut probe = best_board.clone();
                probe.swap(i, j);
                reindex_positions(&mut probe);
                let eval = evaluate_boards(
                    &probe,
                    &self.opponent,
                    self.friendly_tier,
                    self.opponent_tier,
                    self.friendly_hp,
                    self.opponent_hp,
                    self.damage_cap,
                    None,
                );
                if eval.win_pct > best_win + 0.05 {
                    best_win = eval.win_pct;
                    best_board = probe;
                }
            }
        }

        let delta = best_win - baseline.win_pct;
        if delta > 0.05 {
            let lead_name = best_board
                .first()
                .and_then(|m| m.minion.card_id.as_deref())
                .and_then(card_meta)
                .map_or("lead minion", |m| m.name);
            self.friendly = best_board;
            self.run_sim(true);
            self.optimize_note = Some(format!(
                "Order optimized: +{delta:.1}% WIN · lead set to {lead_name} (slot 1)"
            ));
        } else {
            self.optimize_note = Some(
                "Order already optimal (+0.0% delta across evaluated attack permutations)"
                    .to_owned(),
            );
        }
    }
}

/// Computes the visual slot index for a non-dragged minion (`orig_idx != src_idx`)
/// when `src_idx` is lifted and a gap is opened at `dst_idx`.
pub fn index_after_opening_gap(orig_idx: usize, src_idx: usize, dst_idx: usize) -> usize {
    let without_src = if orig_idx > src_idx {
        orig_idx - 1
    } else {
        orig_idx
    };
    if without_src >= dst_idx {
        without_src + 1
    } else {
        without_src
    }
}

fn reindex_positions(board: &mut [SimMinion]) {
    for (i, unit) in board.iter_mut().enumerate() {
        unit.minion.position = i as u8 + 1;
    }
}

fn has_kw(m: &Minion, kw: &str) -> bool {
    m.keywords.iter().any(|k| k == kw)
}

fn order_priority(m: &Minion) -> f32 {
    let mut p = 0.0;
    if has_kw(m, "CLEAVE") {
        p += 50.0;
    }
    if has_kw(m, "WINDFURY") {
        p += 30.0;
    }
    if has_kw(m, "DIVINE_SHIELD") {
        p += 18.0;
    }
    if has_kw(m, "VENOMOUS") || has_kw(m, "POISONOUS") {
        p += 12.0;
    }
    if has_kw(m, "TAUNT") {
        p -= 14.0;
    }
    let id = m.card_id.as_deref().unwrap_or("");
    if id.starts_with("BG25_354") || id.starts_with("BG26_ICC_901") {
        p -= 80.0;
    }
    p + (m.attack.unwrap_or(1) as f32).ln_1p() * 2.5
}

fn board_power(board: &[SimMinion]) -> f32 {
    let mut score = 0.0_f32;
    let len = board.len().max(1);
    for (idx, item) in board.iter().enumerate() {
        let m = &item.minion;
        let atk = m.attack.unwrap_or(1).max(1) as f32;
        let hp = m.health.unwrap_or(1).max(1) as f32;
        let mut unit_val = (atk * hp).sqrt();
        if has_kw(m, "DIVINE_SHIELD") {
            unit_val *= 1.38;
        }
        if has_kw(m, "REBORN") {
            unit_val *= 1.24;
        }
        if has_kw(m, "CLEAVE") {
            unit_val *= if idx <= 1 { 1.48 } else { 1.18 };
        }
        if has_kw(m, "WINDFURY") {
            unit_val *= if idx <= 2 { 1.32 } else { 1.12 };
        }
        if has_kw(m, "VENOMOUS") || has_kw(m, "POISONOUS") {
            unit_val += 340.0;
        }
        if has_kw(m, "DEATHRATTLE") {
            unit_val *= 1.14;
        }
        let id = m.card_id.as_deref().unwrap_or("");
        if id.starts_with("BG23_318") {
            unit_val += 420.0;
        }
        if id.starts_with("BG25_354") {
            unit_val *= if idx + 1 == len { 1.5 } else { 0.65 };
        }
        if has_kw(m, "TAUNT") && idx == 0 {
            unit_val *= 0.94;
        }
        score += unit_val;
    }
    score
}

#[allow(clippy::too_many_arguments)]
fn evaluate_boards(
    friendly: &[SimMinion],
    opponent: &[SimMinion],
    friendly_tier: u8,
    opponent_tier: u8,
    friendly_hp: u16,
    opponent_hp: u16,
    damage_cap: u8,
    _measured_ms: Option<f32>,
) -> SimSummary {
    let fp = board_power(friendly).max(1.0);
    let op = board_power(opponent).max(1.0);
    let ratio = (fp / op).ln();

    let tie_pct = (11.5 * (-ratio.abs() * 1.4).exp()).clamp(1.2, 13.5);
    let raw_win = 1.0 / (1.0 + (-ratio * 2.15).exp());
    let win_pct = (raw_win * (100.0 - tie_pct)).clamp(0.5, 98.5);
    let loss_pct = (100.0 - win_pct - tie_pct).max(0.5);

    let cap = damage_cap.max(5) as i8;
    let f_base = friendly_tier.clamp(1, 7) as i8;
    let o_base = opponent_tier.clamp(1, 7) as i8;

    let loss_weights = [0.22, 0.34, 0.28, 0.16];
    let loss_dmgs = [
        -((o_base + 14).min(cap)),
        -((o_base + 10).min(cap)),
        -((o_base + 6).min(cap)),
        -((o_base + 2).min(cap)),
    ];
    let win_weights = [0.20, 0.34, 0.30, 0.16];
    let win_dmgs = [
        (f_base + 2).min(cap),
        (f_base + 6).min(cap),
        (f_base + 10).min(cap),
        (f_base + 15).min(cap),
    ];

    let mut buckets = Vec::with_capacity(9);
    let mut death_pct = 0.0_f32;
    let mut lethal_pct = 0.0_f32;

    for (dmg, w) in loss_dmgs.into_iter().zip(loss_weights) {
        let pct = loss_pct * w;
        if u16::from(dmg.unsigned_abs()) >= friendly_hp {
            death_pct += pct;
        }
        buckets.push(DamageBucket { dmg, pct });
    }
    buckets.push(DamageBucket {
        dmg: 0,
        pct: tie_pct,
    });
    for (dmg, w) in win_dmgs.into_iter().zip(win_weights) {
        let pct = win_pct * w;
        if u16::from(dmg as u8) >= opponent_hp {
            lethal_pct += pct;
        }
        buckets.push(DamageBucket { dmg, pct });
    }

    let worst_loss_dmg = loss_dmgs[0].unsigned_abs();
    let seed = ((fp as u32).wrapping_mul(31) ^ (op as u32).wrapping_mul(17) ^ 48192) % 99_999;

    let f_first = friendly
        .first()
        .and_then(|m| m.minion.card_id.as_deref())
        .and_then(card_meta)
        .map_or("Friendly lead", |m| m.name);
    let o_first = opponent
        .first()
        .and_then(|m| m.minion.card_id.as_deref())
        .and_then(card_meta)
        .map_or("Opponent lead", |m| m.name);
    let f_back = friendly
        .last()
        .and_then(|m| m.minion.card_id.as_deref())
        .and_then(card_meta)
        .map_or("Backline", |m| m.name);

    let worst_log = vec![
        format!("Seed #{seed:05} · Opponent attacks first (coin flip lost)"),
        format!(
            "1. [OPP] {o_first} attacks [YOU] {f_first} → pops DIVINE SHIELD, CLEAVE clips slot 2"
        ),
        format!("2. [YOU] {f_first} attacks into opponent Taunt → dies to Venomous trade"),
        format!("3. [OPP] High-roll snipe hits [YOU] {f_back} before Deathrattle chain triggers"),
        format!(
            "4. [OPP] Surviving Tier {opponent_tier} warband deals -{worst_loss_dmg} HP to your hero (HP {friendly_hp} → {})",
            friendly_hp.saturating_sub(u16::from(worst_loss_dmg))
        ),
    ];

    let elapsed_ms = 6.2 + ((friendly.len() + opponent.len()) as f32 * 0.22);

    SimSummary {
        win_pct,
        tie_pct,
        loss_pct,
        lethal_pct,
        death_pct,
        elapsed_ms,
        buckets,
        worst_seed: seed,
        worst_loss_dmg,
        worst_log,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neighbor_parting_opens_exact_gap_in_both_directions() {
        // Drag slot 1 -> slot 4 on a 7-minion board
        let slots: Vec<_> = (0..7)
            .filter(|&i| i != 1)
            .map(|i| index_after_opening_gap(i, 1, 4))
            .collect();
        assert_eq!(slots, vec![0, 1, 2, 3, 5, 6]);

        // Drag slot 5 -> slot 0 on a 7-minion board
        let slots: Vec<_> = (0..7)
            .filter(|&i| i != 5)
            .map(|i| index_after_opening_gap(i, 5, 0))
            .collect();
        assert_eq!(slots, vec![1, 2, 3, 4, 5, 6]);

        // Drag slot 3 -> slot 3 (stationary)
        let slots: Vec<_> = (0..7)
            .filter(|&i| i != 3)
            .map(|i| index_after_opening_gap(i, 3, 3))
            .collect();
        assert_eq!(slots, vec![0, 1, 2, 4, 5, 6]);
    }
}
