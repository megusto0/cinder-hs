#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

mod hdt_overlay;
mod i18n;

use eframe::egui::{
    self, Align2, Color32, CornerRadius, CursorIcon, Id, Order, Pos2, Rect, Sense, Stroke,
    StrokeKind, Vec2, ViewportBuilder,
};
use hdt_overlay::{
    HdtOverlay,
    hit_regions::OverlayHitRegions,
    leaderboard::leaderboard_slot_rects,
    pool::{CombatOdds, OverlayPhase, OverlayState},
    style::{
        BUTTON_BG, BUTTON_HOVER_BG, DIVIDER, EMBER_ACCENT, EMBER_FILL_OPAQUE, GOLD_ACTIVE,
        PANEL_BG, TEXT_LIGHT, TEXT_MUTED, TEXT_WHITE, mono, sans, sans_bold,
    },
};

struct OverlayMockupApp {
    overlay: HdtOverlay,
    state: OverlayState,
    late_odds_preset: bool,
    show_hit_regions: bool,
    last_hit_regions: OverlayHitRegions,
}

impl OverlayMockupApp {
    fn new(ctx: egui::Context) -> Self {
        Self {
            overlay: HdtOverlay::new(ctx),
            state: OverlayState::sample_bg36_lobby(),
            late_odds_preset: false,
            show_hit_regions: false,
            last_hit_regions: OverlayHitRegions::new(),
        }
    }
}

impl eframe::App for OverlayMockupApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let viewport = ctx.content_rect();
        // Fit a clean 16:9 Battlegrounds board viewport inside the window
        let target_aspect = 16.0 / 9.0;
        let cur_aspect = viewport.width() / viewport.height().max(1.0);
        let game_size = if cur_aspect > target_aspect {
            Vec2::new(viewport.height() * target_aspect, viewport.height())
        } else {
            Vec2::new(viewport.width(), viewport.width() / target_aspect)
        };
        let game_rect = Rect::from_center_size(viewport.center(), game_size);

        // Background 16:9 dark Hearthstone Battlegrounds board preview canvas
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(Color32::from_rgb(8, 9, 12))
                    .inner_margin(0),
            )
            .show(ctx, |ui| {
                self.paint_board_canvas(ui, game_rect);
            });

        // Render the transparent HDT-style overlay cleanly on top of the 16:9 game rect
        let mut hit_regions = self.overlay.show(ctx, game_rect, &self.state);

        // Bottom-left preview control bar for testing every state interactively
        self.show_preview_controls(ctx, game_rect, &mut hit_regions);

        // Optional click-through hit region visualizer
        if self.show_hit_regions {
            let painter = ctx.layer_painter(egui::LayerId::new(Order::Debug, Id::new("hit_debug")));
            for r in hit_regions.iter() {
                painter.rect_stroke(
                    *r,
                    CornerRadius::ZERO,
                    Stroke::new(1.0, Color32::from_rgba_unmultiplied(0xE2, 0xB7, 0x4B, 175)),
                    StrokeKind::Inside,
                );
            }
        }
        self.last_hit_regions = hit_regions;
    }
}

impl OverlayMockupApp {
    fn paint_board_canvas(&mut self, ui: &egui::Ui, game_rect: Rect) {
        let p = ui.painter();
        // Dark 16:9 board surface
        p.rect_filled(game_rect, CornerRadius::ZERO, Color32::from_rgb(17, 15, 18));

        // Stylized dark wooden Battlegrounds board frame so overlay transparency & alignment read naturally
        let board_inner = Rect::from_min_max(
            Pos2::new(
                game_rect.left() + game_rect.width() * 0.19,
                game_rect.top() + game_rect.height() * 0.08,
            ),
            Pos2::new(
                game_rect.left() + game_rect.width() * 0.81,
                game_rect.top() + game_rect.height() * 0.92,
            ),
        );
        p.rect_filled(
            board_inner,
            CornerRadius::same(6),
            Color32::from_rgb(28, 23, 21),
        );
        p.rect_stroke(
            board_inner,
            CornerRadius::same(6),
            Stroke::new(2.0, Color32::from_rgb(48, 39, 34)),
            StrokeKind::Inside,
        );

        // Subtle battlefield divider line
        let mid_y = board_inner.center().y;
        p.line_segment(
            [
                Pos2::new(board_inner.left() + 24.0, mid_y),
                Pos2::new(board_inner.right() - 24.0, mid_y),
            ],
            Stroke::new(1.0, Color32::from_rgb(46, 38, 33)),
        );

        // Phase watermark in center of mock board
        let stage_hint = match self.state.phase {
            OverlayPhase::HeroSelect => "HERO SELECT · CHOOSE YOUR HERO",
            OverlayPhase::Recruit => "RECRUIT PHASE · HOVER LEADERBOARD HEROES ON LEFT",
            OverlayPhase::Combat => "COMBAT PHASE · HOVER CARDS ON RIGHT OR OPPONENTS ON LEFT",
            OverlayPhase::GameOver => "GAME OVER · MATCH COMPLETE",
        };
        p.text(
            Pos2::new(board_inner.center().x, board_inner.top() + 24.0),
            Align2::CENTER_CENTER,
            stage_hint,
            mono(10.5),
            Color32::from_rgb(84, 75, 68),
        );

        // Render the 8 left-edge leaderboard hero portrait slots (in exact 16:9 positions)
        if self.state.phase != OverlayPhase::HeroSelect {
            let slots = leaderboard_slot_rects(game_rect);
            let rail_bg = Rect::from_min_max(
                Pos2::new(slots[0].left() - 6.0, slots[0].top() - 8.0),
                Pos2::new(slots[0].right() + 10.0, slots[7].bottom() + 8.0),
            );
            p.rect_filled(
                rail_bg,
                CornerRadius::same(4),
                Color32::from_rgba_unmultiplied(24, 30, 40, 175),
            );
            p.rect_stroke(
                rail_bg,
                CornerRadius::same(4),
                Stroke::new(1.0, Color32::from_rgb(56, 68, 86)),
                StrokeKind::Inside,
            );

            for (idx, opp) in self.state.leaderboard.iter().take(8).enumerate() {
                let mut r = slots[idx];
                if opp.is_next_opponent {
                    r = r.translate(Vec2::new(game_rect.width() * 0.012, 0.0));
                }
                let border = if opp.is_next_opponent {
                    Color32::from_rgb(0xD9, 0x4A, 0x4A)
                } else if opp.is_local {
                    GOLD_ACTIVE
                } else {
                    Color32::from_rgb(88, 96, 112)
                };
                self.overlay
                    .assets
                    .paint_square_tile(ui, r, &opp.hero_id, border);

                // Place pip on top-left corner
                let pip = Rect::from_min_size(r.min - Vec2::new(3.0, 2.0), Vec2::splat(16.0));
                p.rect_filled(pip, CornerRadius::same(2), Color32::from_rgb(16, 18, 22));
                p.rect_stroke(
                    pip,
                    CornerRadius::same(2),
                    Stroke::new(1.0, border),
                    StrokeKind::Inside,
                );
                p.text(
                    pip.center(),
                    Align2::CENTER_CENTER,
                    format!("{}", opp.place),
                    sans_bold(9.5),
                    TEXT_WHITE,
                );
            }
        }

        // Bottom-right menu gear placeholder (showing why right rail clears height - 44px)
        let gear_r = Rect::from_min_size(
            Pos2::new(game_rect.right() - 36.0, game_rect.bottom() - 36.0),
            Vec2::splat(28.0),
        );
        p.circle_stroke(
            gear_r.center(),
            10.0,
            Stroke::new(1.5, Color32::from_rgb(76, 82, 92)),
        );
        p.circle_filled(gear_r.center(), 3.0, Color32::from_rgb(76, 82, 92));
    }

    fn show_preview_controls(
        &mut self,
        ctx: &egui::Context,
        game_rect: Rect,
        hit_regions: &mut OverlayHitRegions,
    ) {
        let pos = Pos2::new(game_rect.left() + 14.0, game_rect.bottom() - 36.0);
        let area =
            egui::Area::new(Id::new("overlay_preview_controls"))
                .order(Order::Foreground)
                .fixed_pos(pos)
                .show(ctx, |ui| {
                    egui::Frame::new()
                        .fill(PANEL_BG)
                        .stroke(Stroke::new(1.0, DIVIDER))
                        .corner_radius(CornerRadius::ZERO)
                        .inner_margin(egui::Margin::symmetric(8, 4))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                ui.label(
                                    egui::RichText::new("PREVIEW")
                                        .font(mono(9.5))
                                        .color(TEXT_MUTED),
                                );
                                for phase in [
                                    OverlayPhase::HeroSelect,
                                    OverlayPhase::Recruit,
                                    OverlayPhase::Combat,
                                ] {
                                    let active = self.state.phase == phase;
                                    if preview_pill(ui, phase.label(), active).clicked() {
                                        self.state.phase = phase;
                                        self.state.turn = match phase {
                                            OverlayPhase::HeroSelect => 1,
                                            OverlayPhase::Recruit => 9,
                                            OverlayPhase::Combat => 9,
                                            OverlayPhase::GameOver => 9,
                                        };
                                    }
                                }
                                ui.label(egui::RichText::new("|").font(mono(10.0)).color(DIVIDER));
                                if preview_pill(
                                    ui,
                                    if self.late_odds_preset {
                                        "Odds: Late"
                                    } else {
                                        "Odds: Early"
                                    },
                                    self.late_odds_preset,
                                )
                                .clicked()
                                {
                                    self.late_odds_preset = !self.late_odds_preset;
                                    self.state.odds = if self.late_odds_preset {
                                        CombatOdds::late_combat_sample()
                                    } else {
                                        CombatOdds::early_tie_sample()
                                    };
                                }
                                if preview_pill(
                                    ui,
                                    if self.state.tier7_active {
                                        "T7: On"
                                    } else {
                                        "T7: Off"
                                    },
                                    self.state.tier7_active,
                                )
                                .clicked()
                                {
                                    self.state.tier7_active = !self.state.tier7_active;
                                    if !self.state.tier7_active
                                        && self.overlay.right_rail.selected_tier == Some(7)
                                    {
                                        self.overlay.right_rail.selected_tier = None;
                                    }
                                }
                                if preview_pill(ui, "Hit Regions", self.show_hit_regions).clicked()
                                {
                                    self.show_hit_regions = !self.show_hit_regions;
                                }

                                let pointer_hit = ctx
                                    .input(|i| i.pointer.hover_pos())
                                    .is_some_and(|p| self.last_hit_regions.contains(p));
                                ui.label(
                                    egui::RichText::new(if pointer_hit {
                                        "INPUT: OVERLAY"
                                    } else {
                                        "INPUT: PASS-THROUGH"
                                    })
                                    .font(mono(9.5))
                                    .color(if pointer_hit { GOLD_ACTIVE } else { TEXT_MUTED }),
                                );
                            });
                        });
                });
        hit_regions.push(area.response.rect);
    }
}

fn preview_pill(ui: &mut egui::Ui, label: &str, active: bool) -> egui::Response {
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), sans(10.5), TEXT_LIGHT);
    let (rect, resp) =
        ui.allocate_exact_size(Vec2::new(galley.size().x + 12.0, 20.0), Sense::click());
    let p = ui.painter();
    let bg = if active {
        EMBER_FILL_OPAQUE
    } else if resp.hovered() {
        BUTTON_HOVER_BG
    } else {
        BUTTON_BG
    };
    p.rect_filled(rect, CornerRadius::ZERO, bg);
    p.rect_stroke(
        rect,
        CornerRadius::ZERO,
        Stroke::new(1.0, if active { EMBER_ACCENT } else { DIVIDER }),
        StrokeKind::Inside,
    );
    p.text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        sans(10.5),
        if active { EMBER_ACCENT } else { TEXT_LIGHT },
    );
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

fn main() -> anyhow::Result<()> {
    let native_options = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_title("cinder · Battlegrounds Overlay Preview")
            .with_inner_size([1280.0, 720.0])
            .with_min_inner_size([960.0, 540.0]),
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };

    eframe::run_native(
        "cinder · Battlegrounds Overlay Preview",
        native_options,
        Box::new(|cc| Ok(Box::new(OverlayMockupApp::new(cc.egui_ctx.clone())))),
    )
    .map_err(|err| anyhow::anyhow!("Failed to launch overlay preview: {err}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_all_overlay_phases_and_registers_hit_regions() {
        let ctx = egui::Context::default();
        let mut app = OverlayMockupApp::new(ctx.clone());
        assert!(!app.overlay.pool.is_empty());

        for phase in [
            OverlayPhase::HeroSelect,
            OverlayPhase::Recruit,
            OverlayPhase::Combat,
        ] {
            app.state.phase = phase;
            let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0));
            let input = egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            let mut regions = OverlayHitRegions::new();
            let output = ctx.run(input, |ctx| {
                regions = app.overlay.show(ctx, screen, &app.state);
            });
            assert!(
                !output.shapes.is_empty(),
                "phase {phase:?} produced no shapes"
            );
            assert!(
                !regions.regions.is_empty(),
                "phase {phase:?} produced no hit regions"
            );
        }

        // Verify hovering both a fought opponent (slot 0) and a never-fought opponent (slot 3)
        // swaps the top-center panel cleanly while remaining 100% click-through on the leaderboard slot.
        app.state.phase = OverlayPhase::Recruit;
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0));
        let slots = leaderboard_slot_rects(screen);
        for slot_idx in [0usize, 3usize] {
            let hover_pos = slots[slot_idx].center();
            let mut input = egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            input.events.push(egui::Event::PointerMoved(hover_pos));
            let mut regions = OverlayHitRegions::new();
            let output = ctx.run(input, |ctx| {
                regions = app.overlay.show(ctx, screen, &app.state);
            });
            assert!(!output.shapes.is_empty());
            assert!(
                !regions.contains(hover_pos),
                "leaderboard slot {slot_idx} must remain 100% click-through"
            );
        }
    }
}
