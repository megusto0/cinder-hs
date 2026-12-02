use super::{
    assets::OverlayAssets,
    hit_regions::OverlayHitRegions,
    pool::{CardTypeFilter, MECHANIC_FILTERS, OverlayState, PoolCard},
    style::{
        BUTTON_BG, BUTTON_HOVER_BG, DIVIDER, EMBER_ACCENT, EMBER_ACCENT_LIGHT, EMBER_FILL_OPAQUE,
        GOLD_ACTIVE, GROUP_HEADER_BG, GROUP_HEADER_BORDER, HEADER_BG, POPOVER_BG, ROW_BG, ROW_SEP,
        TEXT_DIM, TEXT_LIGHT, TEXT_MUTED, TEXT_WHITE, ease_out_cubic, mono, paint_funnel_icon,
        sans, sans_bold,
    },
};
use crate::i18n::{Language, current_lang, keyword_label, t};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, CursorIcon, Id, Mesh, Order, Pos2, Rect, Sense, Shape,
    Stroke, StrokeKind, Vec2,
};
use std::time::{Duration, Instant};

pub const LIVE_RAIL_W: f32 = 220.0;
pub const LIVE_STRIP_H: f32 = 34.0;
pub const LIVE_FILTER_WING_W: f32 = 36.0;

#[allow(dead_code)]
#[derive(Clone, Debug)]
pub struct ActiveHoverPreview {
    pub card: PoolCard,
    pub anchor_y_offset: f32,
    pub normal_alpha: f32,
    pub golden_alpha: f32,
}

pub struct RightRailState {
    pub collapsed: bool,
    #[allow(dead_code)]
    pub locked: bool,
    pub spells_mode: bool,
    pub lobby_info_open: bool,
    pub filter_open: bool,
    pub selected_tier: Option<u8>,
    pub selected_type: Option<CardTypeFilter>,
    pub selected_mechanic: Option<&'static str>,
    pub search_query: String,
    pub(crate) defer_hover_preview: bool,
    pub(crate) defer_popovers: bool,
    pub(crate) active_hover_preview: Option<ActiveHoverPreview>,
    pub(crate) hover_card_id: Option<String>,
    pub(crate) hover_started_at: Option<Instant>,
    pub(crate) hover_normal_ready_at: Option<Instant>,
    pub(crate) hover_golden_ready_at: Option<Instant>,
    pub(crate) last_scroll_at: Option<Instant>,
    pub(crate) opened_at: Option<Instant>,
    pub(crate) filter_opened_at: Option<Instant>,
    pub(crate) lobby_opened_at: Option<Instant>,
    pub(crate) filter_reveal_t: f32,
    pub(crate) filter_anim_last: Option<Instant>,
    pub(crate) filter_leave_at: Option<Instant>,
    last_filter_open: bool,
    last_lobby_open: bool,
}

#[allow(dead_code)]
#[derive(Clone, Debug)]
pub struct GalleryDragPayload {
    pub card_id: String,
    pub name: String,
    pub tier: u8,
    pub attack: i32,
    pub health: i32,
    pub golden_attack: i32,
    pub golden_health: i32,
    pub mechanics: Vec<String>,
}

#[allow(dead_code)]
#[derive(Clone, Debug, Default)]
pub struct TavernGalleryAction {
    pub double_clicked_card: Option<String>,
    pub replace_clicked_card: Option<String>,
    pub hovered_card_id: Option<String>,
}

#[allow(dead_code)]
pub struct TavernGalleryConfig<'a> {
    pub interactive: bool,
    pub allow_replace_button: bool,
    pub show_search_box: bool,
    pub show_inline_tribe_chips: bool,
    pub show_tier7: bool,
    pub exclude_spells: bool,
    pub active_tribes: &'a [CardTypeFilter],
    pub dark_mode: bool,
    pub preview_bounds: Rect,
    pub preview_anchor_left_x: f32,
    pub list_height: f32,
}

impl Default for RightRailState {
    fn default() -> Self {
        Self {
            collapsed: false,
            locked: false,
            spells_mode: false,
            lobby_info_open: false,
            // Default to Dragons multi-tier view with Filter Popover ready to inspect (matching Screenshot 2!)
            filter_open: true,
            selected_tier: None,
            selected_type: Some(CardTypeFilter::Dragons),
            selected_mechanic: None,
            search_query: String::new(),
            defer_hover_preview: false,
            defer_popovers: false,
            active_hover_preview: None,
            hover_card_id: None,
            hover_started_at: None,
            hover_normal_ready_at: None,
            hover_golden_ready_at: None,
            last_scroll_at: None,
            opened_at: None,
            filter_opened_at: None,
            lobby_opened_at: None,
            filter_reveal_t: 1.0,
            filter_anim_last: None,
            filter_leave_at: None,
            last_filter_open: false,
            last_lobby_open: false,
        }
    }
}

impl RightRailState {
    #[allow(dead_code)]
    pub fn live_default() -> Self {
        Self {
            collapsed: true,
            locked: false,
            spells_mode: false,
            lobby_info_open: false,
            filter_open: false,
            selected_tier: Some(1),
            selected_type: None,
            selected_mechanic: None,
            search_query: String::new(),
            defer_hover_preview: false,
            defer_popovers: false,
            active_hover_preview: None,
            hover_card_id: None,
            hover_started_at: None,
            hover_normal_ready_at: None,
            hover_golden_ready_at: None,
            last_scroll_at: None,
            opened_at: None,
            filter_opened_at: None,
            lobby_opened_at: None,
            filter_reveal_t: 0.0,
            filter_anim_last: None,
            filter_leave_at: None,
            last_filter_open: false,
            last_lobby_open: false,
        }
    }

    #[allow(dead_code)]
    pub fn simulator_default() -> Self {
        Self {
            collapsed: false,
            locked: false,
            spells_mode: false,
            lobby_info_open: false,
            filter_open: false,
            selected_tier: None,
            selected_type: None,
            selected_mechanic: None,
            search_query: String::new(),
            defer_hover_preview: false,
            defer_popovers: false,
            active_hover_preview: None,
            hover_card_id: None,
            hover_started_at: None,
            hover_normal_ready_at: None,
            hover_golden_ready_at: None,
            last_scroll_at: None,
            opened_at: None,
            filter_opened_at: None,
            lobby_opened_at: None,
            filter_reveal_t: 0.0,
            filter_anim_last: None,
            filter_leave_at: None,
            last_filter_open: false,
            last_lobby_open: false,
        }
    }

    pub fn has_active_filter(&self) -> bool {
        self.selected_type.is_some() || self.selected_mechanic.is_some() || self.spells_mode
    }

    fn collapse_live_library(&mut self) {
        self.collapsed = true;
        self.active_hover_preview = None;
        self.hover_card_id = None;
        self.hover_started_at = None;
        self.hover_normal_ready_at = None;
        self.hover_golden_ready_at = None;
        self.opened_at = None;
    }

    pub fn rail_proximity_rect(game_rect: Rect) -> Rect {
        Rect::from_min_max(
            Pos2::new(
                (game_rect.right() - LIVE_RAIL_W - LIVE_FILTER_WING_W - 64.0).max(game_rect.left()),
                game_rect.top(),
            ),
            Pos2::new(
                game_rect.right(),
                (game_rect.top() + LIVE_STRIP_H + 56.0).min(game_rect.bottom()),
            ),
        )
    }

    #[allow(dead_code)]
    pub fn needs_popover_viewport(&self) -> bool {
        self.filter_open
            || self.lobby_info_open
            || self.has_active_filter()
            || self.filter_reveal_t > 0.001
            || self.filter_leave_at.is_some()
    }

    #[allow(dead_code)]
    pub fn wants_popover_viewport(&self, game_rect: Rect, pointer_pos: Option<Pos2>) -> bool {
        let near = pointer_pos.is_some_and(|p| Self::rail_proximity_rect(game_rect).contains(p));
        near || self.needs_popover_viewport()
    }

    #[allow(dead_code)]
    pub fn filter_reveal_eased(&self) -> f32 {
        ease_out_cubic(self.filter_reveal_t)
    }

    pub fn update_filter_reveal(
        &mut self,
        ctx: Option<&egui::Context>,
        game_rect: Rect,
        pointer_pos: Option<Pos2>,
    ) -> f32 {
        let near = pointer_pos.is_some_and(|p| Self::rail_proximity_rect(game_rect).contains(p));
        let keep_open = near || self.filter_open || self.has_active_filter();
        let target = if keep_open {
            self.filter_leave_at = None;
            1.0_f32
        } else if self.filter_reveal_t > 0.001 {
            let t0 = *self.filter_leave_at.get_or_insert_with(Instant::now);
            let elapsed = t0.elapsed();
            let grace = Duration::from_millis(120);
            if elapsed < grace {
                if let Some(c) = ctx {
                    c.request_repaint_after(grace - elapsed);
                }
                1.0_f32
            } else {
                0.0_f32
            }
        } else {
            self.filter_leave_at = None;
            0.0_f32
        };

        if (self.filter_reveal_t - target).abs() <= 0.001 {
            self.filter_reveal_t = target;
            self.filter_anim_last = None;
            if target <= 0.001 {
                self.filter_leave_at = None;
            }
        } else {
            let now = Instant::now();
            let dt = self
                .filter_anim_last
                .map_or(0.016, |prev| {
                    now.saturating_duration_since(prev).as_secs_f32()
                })
                .clamp(0.001, 0.05);
            self.filter_anim_last = Some(now);
            let step = dt / 0.09;
            if self.filter_reveal_t < target {
                self.filter_reveal_t = (self.filter_reveal_t + step).min(target);
            } else {
                self.filter_reveal_t = (self.filter_reveal_t - step).max(target);
            }
            if (self.filter_reveal_t - target).abs() <= 0.001 {
                self.filter_reveal_t = target;
                self.filter_anim_last = None;
                if target <= 0.001 {
                    self.filter_leave_at = None;
                }
            } else if let Some(c) = ctx {
                c.request_repaint_after(Duration::from_millis(33));
            }
        }

        ease_out_cubic(self.filter_reveal_t)
    }

    pub fn show(
        &mut self,
        ctx: &egui::Context,
        game_rect: Rect,
        state: &OverlayState,
        pool: &[PoolCard],
        assets: &mut OverlayAssets,
        hit_regions: &mut OverlayHitRegions,
    ) {
        self.show_with_opacity(ctx, game_rect, state, pool, assets, 1.0, hit_regions);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn show_with_opacity(
        &mut self,
        ctx: &egui::Context,
        game_rect: Rect,
        state: &OverlayState,
        pool: &[PoolCard],
        assets: &mut OverlayAssets,
        opacity: f32,
        hit_regions: &mut OverlayHitRegions,
    ) {
        let mut paint_scratch = OverlayHitRegions::new();
        self.show_with_regions_and_opacity(
            ctx,
            game_rect,
            state,
            pool,
            assets,
            opacity,
            hit_regions,
            &mut paint_scratch,
        );
    }

    #[allow(dead_code, clippy::too_many_arguments)]
    pub fn show_with_regions(
        &mut self,
        ctx: &egui::Context,
        game_rect: Rect,
        state: &OverlayState,
        pool: &[PoolCard],
        assets: &mut OverlayAssets,
        interactive_regions: &mut OverlayHitRegions,
        paint_regions: &mut OverlayHitRegions,
    ) {
        self.show_with_regions_and_opacity(
            ctx,
            game_rect,
            state,
            pool,
            assets,
            1.0,
            interactive_regions,
            paint_regions,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn show_with_regions_and_opacity(
        &mut self,
        ctx: &egui::Context,
        game_rect: Rect,
        state: &OverlayState,
        pool: &[PoolCard],
        assets: &mut OverlayAssets,
        opacity: f32,
        interactive_regions: &mut OverlayHitRegions,
        paint_regions: &mut OverlayHitRegions,
    ) {
        self.show_with_regions_and_opacity_and_cursor(
            ctx,
            game_rect,
            state,
            pool,
            assets,
            opacity,
            None,
            interactive_regions,
            paint_regions,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn show_with_regions_and_opacity_and_cursor(
        &mut self,
        ctx: &egui::Context,
        game_rect: Rect,
        state: &OverlayState,
        pool: &[PoolCard],
        assets: &mut OverlayAssets,
        opacity: f32,
        external_cursor: Option<Pos2>,
        interactive_regions: &mut OverlayHitRegions,
        paint_regions: &mut OverlayHitRegions,
    ) {
        self.active_hover_preview = None;
        let rail_opacity = opacity.clamp(0.2, 1.0);
        let rail_w = LIVE_RAIL_W;
        let strip_h = LIVE_STRIP_H;
        let strip_rect = Rect::from_min_size(
            Pos2::new(game_rect.right() - rail_w, game_rect.top()),
            Vec2::new(rail_w, strip_h),
        );

        let tiny_viewport = ctx.content_rect().height() < strip_h + 12.0;

        interactive_regions.push(strip_rect);
        paint_regions.push(strip_rect);

        // 1. Compact Tier Strip Dock (34px, always visible at top-right; click a tier to open/close)
        let max_tier: u8 = if state.tier7_active { 7 } else { 6 };
        egui::Area::new(Id::new("hdt_library_dock"))
            .order(Order::Foreground)
            .fixed_pos(strip_rect.min)
            .constrain(false)
            .show(ctx, |ui| {
                ui.set_min_size(strip_rect.size());
                ui.set_max_size(strip_rect.size());
                ui.set_opacity(rail_opacity);
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                self.show_tier_strip(
                    ui,
                    rail_w,
                    max_tier,
                    state.tier7_active,
                    assets,
                    true,
                    true,
                    false,
                    true,
                );
                let lx = strip_rect.left() + 0.5;
                ui.painter().line_segment(
                    [
                        Pos2::new(lx, strip_rect.top()),
                        Pos2::new(lx, strip_rect.bottom()),
                    ],
                    Stroke::new(1.0, DIVIDER),
                );
            });

        if self.filter_open != self.last_filter_open {
            self.last_filter_open = self.filter_open;
            self.filter_opened_at = self.filter_open.then(Instant::now);
        }
        if self.lobby_info_open != self.last_lobby_open {
            self.last_lobby_open = self.lobby_info_open;
            self.lobby_opened_at = self.lobby_info_open.then(Instant::now);
        }

        let max_bottom = (game_rect.bottom() - 36.0).max(strip_rect.bottom() + 8.0 + 80.0);
        let rail_rect = Rect::from_min_size(
            strip_rect.min,
            Vec2::new(rail_w, (max_bottom - strip_rect.top()).max(120.0)),
        );

        if (self.filter_open || self.lobby_info_open)
            && ctx.input(|i| i.key_pressed(egui::Key::Escape))
        {
            self.filter_open = false;
            self.lobby_info_open = false;
        }
        let pointer = ctx.input(|i| i.pointer.hover_pos()).or(external_cursor);
        let reveal_t = self.update_filter_reveal(Some(ctx), game_rect, pointer);
        let mut wing_hits = OverlayHitRegions::new();
        let _ = self.show_sliding_filter_button(
            ctx,
            strip_rect.left(),
            strip_rect.top(),
            reveal_t,
            rail_opacity,
            &mut wing_hits,
        );
        for r in wing_hits.regions {
            interactive_regions.push(r);
            paint_regions.push(r);
        }

        // Render inline popovers only when not deferred to `cinder-overlay-popover`.
        if !self.defer_popovers && !tiny_viewport {
            if self.filter_open {
                let pop_t = timed_anim_progress(ctx, &mut self.filter_opened_at, 0.10);
                let pop_rect = self.show_filter_popover(
                    ctx,
                    rail_rect,
                    state,
                    assets,
                    8.0 * (1.0 - pop_t),
                    (rail_opacity * pop_t).clamp(0.02, 1.0),
                    interactive_regions,
                );
                paint_regions.push(pop_rect);
            }

            if self.lobby_info_open {
                let pop_t = timed_anim_progress(ctx, &mut self.lobby_opened_at, 0.10);
                let pop_rect = self.show_lobby_info_popover(
                    ctx,
                    rail_rect,
                    state,
                    assets,
                    8.0 * (1.0 - pop_t),
                    (rail_opacity * pop_t).clamp(0.02, 1.0),
                    interactive_regions,
                );
                paint_regions.push(pop_rect);
            }
        }

        if self.collapsed || tiny_viewport {
            self.hover_card_id = None;
            self.hover_started_at = None;
            self.hover_normal_ready_at = None;
            self.hover_golden_ready_at = None;
            return;
        }

        let list_top = strip_rect.bottom() + 8.0;
        let list_max_h = (max_bottom - list_top).max(80.0);

        let drawer_t = timed_anim_progress(ctx, &mut self.opened_at, 0.12);
        let drawer_offset_y = 8.0 * (1.0 - drawer_t);
        let drawer_alpha = (rail_opacity * drawer_t).clamp(0.02, 1.0);

        // 2. Floating Card Group Blocks (transparent gaps everywhere with per-pixel DWM alpha)
        let filtered = self.filter_pool(pool, max_tier, &state.active_tribes, false, false);
        let mut hovered_card: Option<(&PoolCard, f32)> = None;
        let mut block_rects: Vec<Rect> = Vec::new();

        egui::Area::new(Id::new("hdt_right_rail"))
            .order(Order::Foreground)
            .fixed_pos(Pos2::new(strip_rect.left(), list_top + drawer_offset_y))
            .constrain(false)
            .show(ctx, |ui| {
                ui.set_min_size(Vec2::new(rail_w, 0.0));
                ui.set_max_size(Vec2::new(rail_w, list_max_h));
                ui.set_opacity(drawer_alpha);
                ui.spacing_mut().item_spacing = Vec2::ZERO;

                let (h_card, _, rects) = self.show_card_list_area(
                    ui,
                    "hdt_pool_scroll",
                    rail_w,
                    list_max_h,
                    max_tier,
                    &filtered,
                    assets,
                    false,
                    false,
                    true,
                    true,
                );
                hovered_card = h_card;
                block_rects = rects;
            });

        for r in block_rects {
            interactive_regions.push(r);
            paint_regions.push(r);
        }

        let scrolling_now = ctx
            .input(|i| i.smooth_scroll_delta.y.abs() > 0.25 || i.raw_scroll_delta.y.abs() > 0.25);
        if scrolling_now {
            self.last_scroll_at = Some(Instant::now());
            self.hover_card_id = None;
            self.hover_started_at = None;
            self.hover_normal_ready_at = None;
            self.hover_golden_ready_at = None;
        }
        let scroll_cooldown = self.last_scroll_at.map_or(Duration::ZERO, |t| {
            Duration::from_millis(140).saturating_sub(t.elapsed())
        });

        // 6. Signature "Deal Out" Card Hover Preview (110ms normal, 140ms golden after 0.60s)
        // Standard card always loads and reveals before Golden; suppressed during wheel scroll.
        if scroll_cooldown > Duration::ZERO {
            if hovered_card.is_some() {
                ctx.request_repaint_after(scroll_cooldown.max(Duration::from_millis(33)));
            }
        } else if let Some((card, anchor_y)) = hovered_card {
            if self.hover_card_id.as_deref() != Some(card.id.as_str()) {
                self.hover_card_id = Some(card.id.clone());
                self.hover_started_at = Some(Instant::now());
                self.hover_normal_ready_at = None;
                self.hover_golden_ready_at = None;
            }
            assets.preload_normal_hover_card(card);
            if assets.is_normal_hover_ready(&card.id) {
                let normal_t0 = *self.hover_normal_ready_at.get_or_insert_with(Instant::now);
                let elapsed_normal = normal_t0.elapsed().as_secs_f32();
                if !card.is_spell {
                    assets.preload_golden_hover_card(card);
                }
                let normal_alpha = 1.0_f32;

                let golden_alpha = if !card.is_spell && elapsed_normal >= 0.60 {
                    if assets.is_golden_hover_ready(card) {
                        let _ = *self.hover_golden_ready_at.get_or_insert_with(Instant::now);
                        1.0_f32
                    } else {
                        0.0
                    }
                } else {
                    if !card.is_spell {
                        let wait = (0.60 - elapsed_normal).max(0.033);
                        ctx.request_repaint_after(Duration::from_secs_f32(wait));
                    }
                    0.0
                };

                if normal_alpha > 0.01 {
                    if self.defer_hover_preview {
                        self.active_hover_preview = Some(ActiveHoverPreview {
                            card: card.clone(),
                            anchor_y_offset: anchor_y - game_rect.top(),
                            normal_alpha: quantize_alpha(normal_alpha * rail_opacity),
                            golden_alpha: quantize_alpha(golden_alpha * rail_opacity),
                        });
                    } else {
                        let rects = assets.show_staged_hover_preview(
                            ctx,
                            rail_rect.left(),
                            anchor_y,
                            card,
                            game_rect,
                            normal_alpha * rail_opacity,
                            golden_alpha * rail_opacity,
                            false,
                        );
                        for r in rects {
                            paint_regions.push(r);
                        }
                    }
                }
            }
        } else {
            self.hover_card_id = None;
            self.hover_started_at = None;
            self.hover_normal_ready_at = None;
            self.hover_golden_ready_at = None;
        }
    }

    /// Renders the proximity/hover-revealed `[⧨]` filter wing anchored immediately left of the
    /// compact top-right tier strip. Slides smoothly out from behind `rail_left` without shifting
    /// the tier shields.
    fn show_sliding_filter_button(
        &mut self,
        ctx: &egui::Context,
        rail_left: f32,
        top_y: f32,
        reveal_t: f32,
        rail_opacity: f32,
        hit_regions: &mut OverlayHitRegions,
    ) -> bool {
        if reveal_t <= 0.01 {
            return false;
        }
        let wing_pos = Pos2::new((rail_left - LIVE_FILTER_WING_W).max(0.0), top_y);
        let wing_size = Vec2::new(LIVE_FILTER_WING_W, LIVE_STRIP_H);
        let mut clicked = false;
        egui::Area::new(Id::new("hdt_sliding_filter_wing"))
            .order(Order::Foreground)
            .fixed_pos(wing_pos)
            .constrain(false)
            .show(ctx, |ui| {
                ui.set_min_size(wing_size);
                ui.set_max_size(wing_size);
                ui.set_opacity((rail_opacity * reveal_t).clamp(0.02, 1.0));
                let (wing_rect, _) = ui.allocate_exact_size(wing_size, Sense::hover());
                let slide_x = 34.0 * (1.0 - reveal_t);
                let btn_rect = Rect::from_min_size(
                    Pos2::new(wing_rect.right() - 32.0 + slide_x, wing_rect.top()),
                    Vec2::new(32.0, LIVE_STRIP_H),
                );
                let hit_rect = btn_rect.intersect(wing_rect);
                if hit_rect.is_positive() {
                    let can_click = reveal_t >= 0.35;
                    let resp = ui.interact(
                        hit_rect,
                        ui.make_persistent_id("hdt_sliding_filter_btn"),
                        if can_click {
                            Sense::click()
                        } else {
                            Sense::hover()
                        },
                    );
                    let active = self.filter_open || self.has_active_filter();
                    let p = ui.painter_at(wing_rect);
                    p.rect_filled(
                        btn_rect,
                        CornerRadius::ZERO,
                        if active {
                            EMBER_FILL_OPAQUE
                        } else if resp.hovered() {
                            BUTTON_HOVER_BG
                        } else {
                            HEADER_BG
                        },
                    );
                    p.rect_stroke(
                        btn_rect,
                        CornerRadius::ZERO,
                        Stroke::new(1.0, if active { EMBER_ACCENT } else { DIVIDER }),
                        StrokeKind::Inside,
                    );
                    paint_funnel_icon(
                        &p,
                        Rect::from_center_size(btn_rect.center(), Vec2::splat(26.0)),
                        if active { EMBER_ACCENT } else { TEXT_LIGHT },
                    );
                    if self.has_active_filter() && !self.filter_open {
                        p.circle_filled(
                            Pos2::new(btn_rect.right() - 6.0, btn_rect.top() + 6.0),
                            2.5,
                            EMBER_ACCENT,
                        );
                    }
                    if resp.clicked() {
                        clicked = true;
                        self.filter_open = !self.filter_open;
                        if self.filter_open {
                            self.lobby_info_open = false;
                            self.filter_opened_at = Some(Instant::now());
                        }
                    }
                    if can_click {
                        resp.on_hover_cursor(CursorIcon::PointingHand);
                    }
                    hit_regions.push(hit_rect);
                }
            });
        clicked
    }

    /// Renders deferred Filter / Lobby Info popovers in a dedicated viewport while `[⧨]` stays
    /// anchored in the fixed `256 px` right rail so the tier strip never shifts horizontally.
    /// Returns `true` when any filter selection, collapsed state, or popover visibility changed.
    #[allow(dead_code)]
    pub fn show_deferred_popover(
        &mut self,
        ctx: &egui::Context,
        game_rect: Rect,
        state: &OverlayState,
        assets: &OverlayAssets,
        _reveal_t: f32,
        opacity: f32,
    ) -> bool {
        if (self.filter_open || self.lobby_info_open)
            && ctx.input(|i| i.key_pressed(egui::Key::Escape))
        {
            self.filter_open = false;
            self.lobby_info_open = false;
        }
        let rail_opacity = opacity.clamp(0.2, 1.0);
        let rail_w = LIVE_RAIL_W;
        let strip_bottom = game_rect.top() + LIVE_STRIP_H + 8.0;
        let max_bottom = (game_rect.bottom() - 36.0).max(strip_bottom + 80.0);
        let rail_rect = Rect::from_min_size(
            Pos2::new(game_rect.right() - rail_w, game_rect.top()),
            Vec2::new(rail_w, (max_bottom - game_rect.top()).max(120.0)),
        );
        let before = (
            self.collapsed,
            self.selected_tier,
            self.selected_type,
            self.selected_mechanic,
            self.spells_mode,
            self.filter_open,
            self.lobby_info_open,
        );
        let mut hit_regions = OverlayHitRegions::new();
        if self.filter_open {
            let pop_t = timed_anim_progress(ctx, &mut self.filter_opened_at, 0.10);
            let _ = self.show_filter_popover(
                ctx,
                rail_rect,
                state,
                assets,
                8.0 * (1.0 - pop_t),
                (rail_opacity * pop_t).clamp(0.02, 1.0),
                &mut hit_regions,
            );
        }
        if self.lobby_info_open {
            let pop_t = timed_anim_progress(ctx, &mut self.lobby_opened_at, 0.10);
            let _ = self.show_lobby_info_popover(
                ctx,
                rail_rect,
                state,
                assets,
                8.0 * (1.0 - pop_t),
                (rail_opacity * pop_t).clamp(0.02, 1.0),
                &mut hit_regions,
            );
        }
        let after = (
            self.collapsed,
            self.selected_tier,
            self.selected_type,
            self.selected_mechanic,
            self.spells_mode,
            self.filter_open,
            self.lobby_info_open,
        );
        before != after
    }

    #[allow(clippy::too_many_arguments)]
    fn show_filter_popover(
        &mut self,
        ctx: &egui::Context,
        rail_rect: Rect,
        state: &OverlayState,
        assets: &OverlayAssets,
        slide_x: f32,
        alpha: f32,
        hit_regions: &mut OverlayHitRegions,
    ) -> Rect {
        let pop_w = 168.0_f32;
        let pop_x = (rail_rect.left() - pop_w - 4.0).max(8.0) + slide_x;
        let pop_y = rail_rect.top() + LIVE_STRIP_H + 4.0;
        let max_inner_h = (ctx.content_rect().bottom() - pop_y - 20.0).max(160.0);

        let area = egui::Area::new(Id::new("hdt_filter_popover"))
            .order(Order::Foreground)
            .fixed_pos(Pos2::new(pop_x, pop_y))
            .show(ctx, |ui| {
                ui.set_opacity(alpha);
                egui::Frame::new()
                    .fill(POPOVER_BG)
                    .stroke(Stroke::new(1.0, DIVIDER))
                    .corner_radius(CornerRadius::ZERO)
                    .inner_margin(egui::Margin::symmetric(8, 8))
                    .show(ui, |ui| {
                        ui.set_width(pop_w - 16.0);
                        egui::ScrollArea::vertical()
                            .id_salt("hdt_filter_popover_scroll")
                            .max_height(max_inner_h)
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                ui.set_width(pop_w - 16.0);
                                ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);

                                // Card Types header
                                ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
                                    ui.label(
                                        egui::RichText::new(t("CARD TYPES", "ТИПЫ КАРТ"))
                                            .font(sans_bold(10.0))
                                            .color(TEXT_MUTED),
                                    );
                                });
                                ui.add_space(2.0);

                                // 3-column grid of TribeIcons (filtered to active lobby tribes, or all 11 when empty)
                                let col_w = (pop_w - 16.0 - 8.0) / 3.0;
                                let cell_h = 44.0_f32;
                                let grid = CardTypeFilter::grid_for_lobby(&state.active_tribes);

                                for row in grid.chunks(3) {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 4.0;
                                        for &ct in row {
                                            let (cell_r, resp) = ui.allocate_exact_size(
                                                Vec2::new(col_w, cell_h),
                                                Sense::click(),
                                            );
                                            let selected = self.selected_type == Some(ct);
                                            let is_lobby_active = state.active_tribes.is_empty()
                                                || matches!(
                                                    ct,
                                                    CardTypeFilter::All
                                                        | CardTypeFilter::Neutral
                                                        | CardTypeFilter::Spells
                                                )
                                                || state.active_tribes.contains(&ct);

                                            let p = ui.painter();
                                            let bg = if selected {
                                                EMBER_FILL_OPAQUE
                                            } else if resp.hovered() {
                                                BUTTON_HOVER_BG
                                            } else {
                                                BUTTON_BG
                                            };
                                            p.rect_filled(cell_r, CornerRadius::ZERO, bg);
                                            p.rect_stroke(
                                                cell_r,
                                                CornerRadius::ZERO,
                                                Stroke::new(
                                                    1.0,
                                                    if selected {
                                                        EMBER_ACCENT
                                                    } else if resp.hovered() {
                                                        TEXT_MUTED
                                                    } else {
                                                        ROW_SEP
                                                    },
                                                ),
                                                StrokeKind::Inside,
                                            );

                                            let icon_r = Rect::from_center_size(
                                                Pos2::new(cell_r.center().x, cell_r.top() + 16.0),
                                                Vec2::splat(24.0),
                                            );
                                            let tint = if selected || resp.hovered() {
                                                Color32::WHITE
                                            } else if is_lobby_active {
                                                Color32::from_rgba_unmultiplied(255, 255, 255, 165)
                                            } else {
                                                Color32::from_rgba_unmultiplied(255, 255, 255, 70)
                                            };
                                            paint_tribe_badge(p, icon_r, ct, assets, tint);
                                            p.text(
                                                Pos2::new(cell_r.center().x, cell_r.bottom() - 7.5),
                                                Align2::CENTER_CENTER,
                                                ct.label(),
                                                sans_bold(6.8),
                                                if selected { EMBER_ACCENT } else { TEXT_MUTED },
                                            );

                                            if resp.clicked() {
                                                if self.selected_type == Some(ct) {
                                                    self.selected_type = None;
                                                    self.spells_mode = false;
                                                    if self.selected_tier.is_none()
                                                        && !self.has_active_filter()
                                                    {
                                                        self.collapse_live_library();
                                                    }
                                                } else {
                                                    self.selected_type = Some(ct);
                                                    self.spells_mode = ct == CardTypeFilter::Spells;
                                                    // Selecting a Tribe clears Tier & Mechanic so filters never lock each other
                                                    self.selected_tier = None;
                                                    self.selected_mechanic = None;
                                                    if self.collapsed {
                                                        self.collapsed = false;
                                                        self.opened_at = Some(Instant::now());
                                                    }
                                                }
                                            }
                                            resp.on_hover_cursor(CursorIcon::PointingHand);
                                        }
                                    });
                                }

                                ui.add_space(4.0);
                                let (sep, _) = ui.allocate_exact_size(
                                    Vec2::new(pop_w - 16.0, 1.0),
                                    Sense::hover(),
                                );
                                ui.painter().line_segment(
                                    [sep.left_center(), sep.right_center()],
                                    Stroke::new(1.0, ROW_SEP),
                                );
                                ui.add_space(3.0);

                                // Mechanics header
                                ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
                                    ui.label(
                                        egui::RichText::new(t("MECHANICS", "МЕХАНИКИ"))
                                            .font(sans_bold(10.0))
                                            .color(TEXT_MUTED),
                                    );
                                });
                                ui.add_space(2.0);

                                // Vertical stack of compact mechanic filter buttons
                                for &mech in MECHANIC_FILTERS {
                                    let active = self.selected_mechanic == Some(mech);
                                    let (br, resp) = ui.allocate_exact_size(
                                        Vec2::new(pop_w - 16.0, 22.0),
                                        Sense::click(),
                                    );
                                    let p = ui.painter();
                                    let fill = if active {
                                        EMBER_FILL_OPAQUE
                                    } else if resp.hovered() {
                                        BUTTON_HOVER_BG
                                    } else {
                                        BUTTON_BG
                                    };
                                    p.rect_filled(br, CornerRadius::ZERO, fill);
                                    p.rect_stroke(
                                        br,
                                        CornerRadius::ZERO,
                                        Stroke::new(
                                            1.0,
                                            if active { EMBER_ACCENT } else { ROW_SEP },
                                        ),
                                        StrokeKind::Inside,
                                    );
                                    let icon_col = if active { EMBER_ACCENT } else { TEXT_MUTED };
                                    let icon_r = Rect::from_center_size(
                                        Pos2::new(br.left() + 14.0, br.center().y),
                                        Vec2::splat(10.0),
                                    );
                                    paint_mechanic_icon(p, icon_r, mech, icon_col);
                                    p.text(
                                        Pos2::new(br.left() + 26.0, br.center().y),
                                        Align2::LEFT_CENTER,
                                        mechanic_filter_label(mech),
                                        sans_bold(10.5),
                                        if active { EMBER_ACCENT } else { TEXT_LIGHT },
                                    );
                                    if resp.clicked() {
                                        if active {
                                            self.selected_mechanic = None;
                                            if self.selected_tier.is_none()
                                                && !self.has_active_filter()
                                            {
                                                self.collapse_live_library();
                                            }
                                        } else {
                                            self.selected_mechanic = Some(mech);
                                            // Selecting a Mechanic clears Tier & Tribe so all cards with that keyword appear
                                            self.selected_tier = None;
                                            self.selected_type = None;
                                            self.spells_mode = false;
                                            if self.collapsed {
                                                self.collapsed = false;
                                                self.opened_at = Some(Instant::now());
                                            }
                                        }
                                    }
                                    resp.on_hover_cursor(CursorIcon::PointingHand);
                                }
                            });
                    });
            });
        hit_regions.push(area.response.rect);
        area.response.rect
    }

    #[allow(clippy::too_many_arguments)]
    fn show_lobby_info_popover(
        &mut self,
        ctx: &egui::Context,
        rail_rect: Rect,
        state: &OverlayState,
        assets: &OverlayAssets,
        slide_x: f32,
        alpha: f32,
        hit_regions: &mut OverlayHitRegions,
    ) -> Rect {
        let pop_w = 186.0_f32;
        let pop_x = (rail_rect.left() - pop_w - 4.0).max(8.0) + slide_x;
        let pop_y = rail_rect.top() + LIVE_STRIP_H + 4.0;

        let area = egui::Area::new(Id::new("hdt_lobby_info_popover"))
            .order(Order::Foreground)
            .fixed_pos(Pos2::new(pop_x, pop_y))
            .show(ctx, |ui| {
                ui.set_opacity(alpha);
                egui::Frame::new()
                    .fill(POPOVER_BG)
                    .stroke(Stroke::new(1.0, DIVIDER))
                    .corner_radius(CornerRadius::ZERO)
                    .inner_margin(egui::Margin::same(10))
                    .show(ui, |ui| {
                        ui.set_width(pop_w - 20.0);
                        ui.label(
                            egui::RichText::new(t("ACTIVE LOBBY TRIBES", "АКТИВНЫЕ РАСЫ ЛОББИ"))
                                .font(sans_bold(10.0))
                                .color(TEXT_MUTED),
                        );
                        ui.add_space(6.0);
                        for &tribe in &state.active_tribes {
                            ui.horizontal(|ui| {
                                let (ir, _) =
                                    ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
                                paint_tribe_badge(ui.painter(), ir, tribe, assets, Color32::WHITE);
                                ui.label(
                                    egui::RichText::new(tribe.label())
                                        .font(sans_bold(11.5))
                                        .color(TEXT_WHITE),
                                );
                            });
                        }
                        ui.add_space(6.0);
                        let (sep, _) =
                            ui.allocate_exact_size(Vec2::new(pop_w - 20.0, 1.0), Sense::hover());
                        ui.painter().line_segment(
                            [sep.left_center(), sep.right_center()],
                            Stroke::new(1.0, ROW_SEP),
                        );
                        ui.add_space(5.0);
                        ui.label(
                            egui::RichText::new(t("INACTIVE", "ВНЕ ПУЛА"))
                                .font(sans_bold(9.5))
                                .color(TEXT_DIM),
                        );
                        ui.label(
                            egui::RichText::new(state.banned_tribes.join(" · "))
                                .font(sans(10.5))
                                .color(TEXT_MUTED),
                        );
                    });
            });
        hit_regions.push(area.response.rect);
        area.response.rect
    }

    #[allow(dead_code)]
    pub fn show_tavern_gallery(
        &mut self,
        ui: &mut egui::Ui,
        pool: &[PoolCard],
        assets: &mut OverlayAssets,
        cfg: TavernGalleryConfig<'_>,
    ) -> TavernGalleryAction {
        let rail_w = ui.available_width().max(220.0);
        let max_tier: u8 = if cfg.show_tier7 { 7 } else { 6 };
        let old_spacing = ui.spacing().item_spacing;
        ui.spacing_mut().item_spacing = Vec2::ZERO;

        // 1. Tier & Filter Strip (shared with live overlay)
        self.show_tier_strip(
            ui,
            rail_w,
            max_tier,
            cfg.show_tier7,
            assets,
            cfg.dark_mode,
            false,
            true,
            false,
        );

        // 2. Search Input (when enabled, e.g. Simulator Library)
        if cfg.show_search_box {
            let search_bg = if cfg.dark_mode {
                Color32::from_rgb(0x12, 0x14, 0x18)
            } else {
                Color32::from_rgb(0xF6, 0xF4, 0xEF)
            };
            let input_fill = if cfg.dark_mode {
                Color32::from_rgb(0x1A, 0x1E, 0x24)
            } else {
                Color32::from_rgb(0xEA, 0xE6, 0xDC)
            };
            let divider_col = if cfg.dark_mode {
                DIVIDER
            } else {
                Color32::from_rgb(0xD8, 0xD3, 0xC8)
            };
            let text_col = if cfg.dark_mode {
                TEXT_WHITE
            } else {
                Color32::from_rgb(0x16, 0x15, 0x13)
            };
            let muted_col = if cfg.dark_mode {
                TEXT_MUTED
            } else {
                Color32::from_rgb(0x85, 0x7F, 0x76)
            };
            egui::Frame::new()
                .fill(search_bg)
                .inner_margin(egui::Margin::symmetric(8, 6))
                .show(ui, |ui| {
                    ui.set_width((rail_w - 16.0).max(160.0));
                    egui::Frame::new()
                        .fill(input_fill)
                        .corner_radius(CornerRadius::same(4))
                        .inner_margin(egui::Margin::symmetric(8, 5))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                let edit_w = (rail_w - 52.0).max(110.0);
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.search_query)
                                        .desired_width(edit_w)
                                        .frame(false)
                                        .text_color(text_col)
                                        .font(sans(11.5))
                                        .hint_text(
                                            egui::RichText::new(t(
                                                "Search cards, tribes, keywords…",
                                                "Поиск: карты, расы, свойства…",
                                            ))
                                            .color(muted_col),
                                        ),
                                );
                                if !self.search_query.is_empty() {
                                    let clr = ui.add(
                                        egui::Label::new(
                                            egui::RichText::new("×")
                                                .font(sans_bold(12.5))
                                                .color(muted_col),
                                        )
                                        .sense(Sense::click()),
                                    );
                                    if clr.hovered() {
                                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                                    }
                                    if clr.clicked() {
                                        self.search_query.clear();
                                    }
                                }
                            });
                        });
                });
            let sy = ui.cursor().top() - 0.5;
            ui.painter().line_segment(
                [
                    Pos2::new(ui.max_rect().left(), sy),
                    Pos2::new(ui.max_rect().left() + rail_w, sy),
                ],
                Stroke::new(1.0, divider_col),
            );
        }

        // 3. Inline Tribe Filter Chips (and Mechanics row when funnel toggled)
        if cfg.show_inline_tribe_chips {
            self.show_inline_filters(ui, rail_w, cfg.dark_mode);
        }

        // 4. Scrollable Card Gallery List
        let list_h = cfg.list_height.max(60.0);
        let filtered =
            self.filter_pool(pool, max_tier, cfg.active_tribes, cfg.exclude_spells, true);
        let (hovered_card, mut action, _) = self.show_card_list_area(
            ui,
            "cinder_sim_tavern_scroll",
            rail_w,
            list_h,
            max_tier,
            &filtered,
            assets,
            cfg.interactive,
            cfg.allow_replace_button,
            cfg.dark_mode,
            false,
        );

        ui.spacing_mut().item_spacing = old_spacing;

        // 5. Floating Drag Ghost OR Screen-Clamped Dual Hover Preview
        let active_dnd = if cfg.interactive {
            egui::DragAndDrop::payload::<GalleryDragPayload>(ui.ctx())
        } else {
            None
        };
        if let Some(payload) = active_dnd {
            paint_gallery_drag_ghost(ui.ctx(), &payload, assets);
        } else if let Some((card, anchor_y)) = hovered_card {
            action.hovered_card_id = Some(card.id.clone());
            assets.preload_normal_hover_card(card);
            if assets.is_normal_hover_ready(&card.id) {
                if !card.is_spell {
                    assets.preload_golden_hover_card(card);
                }
                let _ = assets.show_dual_hover_preview(
                    ui.ctx(),
                    cfg.preview_anchor_left_x,
                    anchor_y,
                    card,
                    cfg.preview_bounds,
                );
            }
        }

        action
    }

    #[allow(clippy::too_many_arguments)]
    fn show_tier_strip(
        &mut self,
        ui: &mut egui::Ui,
        rail_w: f32,
        max_tier: u8,
        show_tier7: bool,
        assets: &OverlayAssets,
        dark_mode: bool,
        exclusive_filters: bool,
        show_funnel: bool,
        live_toggle_collapse: bool,
    ) {
        let _ = show_tier7;
        let (tier_rect, _) =
            ui.allocate_exact_size(Vec2::new(rail_w, LIVE_STRIP_H), Sense::hover());
        let header_bg = if dark_mode {
            HEADER_BG
        } else {
            Color32::from_rgb(0xED, 0xEA, 0xE1)
        };
        let btn_bg = if dark_mode {
            BUTTON_BG
        } else {
            Color32::from_rgb(0xEA, 0xE6, 0xDC)
        };
        let btn_hover = if dark_mode {
            BUTTON_HOVER_BG
        } else {
            Color32::from_rgb(0xDF, 0xDA, 0xD0)
        };
        let divider = if dark_mode {
            DIVIDER
        } else {
            Color32::from_rgb(0xD8, 0xD3, 0xC8)
        };
        let fg = if dark_mode {
            TEXT_LIGHT
        } else {
            Color32::from_rgb(0x16, 0x15, 0x13)
        };
        let accent = if dark_mode {
            EMBER_ACCENT
        } else {
            EMBER_ACCENT_LIGHT
        };
        ui.painter()
            .rect_filled(tier_rect, CornerRadius::ZERO, header_bg);

        let tiers_left = if show_funnel {
            let funnel_rect = Rect::from_min_size(
                Pos2::new(tier_rect.left() + 6.0, tier_rect.center().y - 13.0),
                Vec2::splat(26.0),
            );
            let funnel_resp = ui.interact(
                funnel_rect,
                ui.make_persistent_id("hdt_funnel_btn"),
                Sense::click(),
            );
            let filter_active = self.filter_open
                || self.selected_type.is_some()
                || self.selected_mechanic.is_some();
            let active_bg = if dark_mode {
                EMBER_FILL_OPAQUE
            } else {
                Color32::from_rgba_unmultiplied(0xBD, 0x4B, 0x2E, 30)
            };
            ui.painter().rect_filled(
                funnel_rect,
                CornerRadius::ZERO,
                if filter_active {
                    active_bg
                } else if funnel_resp.hovered() {
                    btn_hover
                } else {
                    btn_bg
                },
            );
            ui.painter().rect_stroke(
                funnel_rect,
                CornerRadius::ZERO,
                Stroke::new(1.0, if filter_active { accent } else { divider }),
                StrokeKind::Inside,
            );
            paint_funnel_icon(
                ui.painter(),
                funnel_rect,
                if filter_active { accent } else { fg },
            );
            if funnel_resp.clicked() {
                self.filter_open = !self.filter_open;
                if self.filter_open {
                    self.lobby_info_open = false;
                }
            }
            funnel_resp.on_hover_cursor(CursorIcon::PointingHand);
            funnel_rect.right() + 6.0
        } else {
            tier_rect.left() + 6.0
        };

        // Clickable Tavern Tier shields (T1..T6, or T1..T7 when T7 is active)
        let tiers_avail = (tier_rect.right() - 5.0 - tiers_left).max(120.0);
        let slot_w = tiers_avail / f32::from(max_tier);
        let badge_h = 26.0_f32;
        let badge_w = (slot_w - 2.0).min(26.0);
        let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));

        for t in 1..=max_tier {
            let cx = tiers_left + (f32::from(t - 1) + 0.5) * slot_w;
            let br = Rect::from_center_size(
                Pos2::new(cx, tier_rect.center().y),
                Vec2::new(badge_w, badge_h),
            );
            let resp = ui.interact(
                br,
                ui.make_persistent_id(("hdt_tier_btn", t)),
                Sense::click(),
            );
            let is_selected =
                (!live_toggle_collapse || !self.collapsed) && self.selected_tier == Some(t);
            let tint = if is_selected || resp.hovered() {
                Color32::WHITE
            } else if live_toggle_collapse && self.collapsed {
                Color32::from_rgba_unmultiplied(255, 255, 255, 175)
            } else if self.selected_tier.is_none() {
                Color32::from_rgba_unmultiplied(255, 255, 255, if dark_mode { 165 } else { 220 })
            } else {
                Color32::from_rgba_unmultiplied(255, 255, 255, if dark_mode { 95 } else { 130 })
            };
            if let Some(tex) = assets.tier_icon(t) {
                let icon_r = Rect::from_center_size(
                    br.center(),
                    Vec2::new(badge_w - 2.0, (badge_w - 2.0) * (134.0 / 129.0)),
                );
                ui.painter().image(tex, icon_r, uv, tint);
            } else {
                ui.painter().text(
                    br.center(),
                    Align2::CENTER_CENTER,
                    format!("{t}"),
                    sans_bold(11.0),
                    if is_selected { accent } else { fg },
                );
            }
            if is_selected {
                ui.painter().line_segment(
                    [
                        Pos2::new(br.left() + 3.0, br.bottom() - 1.5),
                        Pos2::new(br.right() - 3.0, br.bottom() - 1.5),
                    ],
                    Stroke::new(1.5, accent),
                );
            }
            if resp.clicked() {
                if live_toggle_collapse {
                    if !self.collapsed && self.selected_tier == Some(t) {
                        self.selected_tier = None;
                        self.filter_open = false;
                        self.lobby_info_open = false;
                        self.collapse_live_library();
                    } else {
                        if self.collapsed {
                            self.collapsed = false;
                            self.opened_at = Some(Instant::now());
                        }
                        self.selected_tier = Some(t);
                        self.filter_open = false;
                        if exclusive_filters {
                            self.selected_type = None;
                            self.spells_mode = false;
                            self.selected_mechanic = None;
                        }
                    }
                } else if self.selected_tier == Some(t) {
                    self.selected_tier = None;
                } else {
                    self.selected_tier = Some(t);
                    if exclusive_filters {
                        self.selected_type = None;
                        self.spells_mode = false;
                        self.selected_mechanic = None;
                    }
                }
            }
            resp.on_hover_cursor(CursorIcon::PointingHand);
        }

        let ty = tier_rect.bottom() - 0.5;
        ui.painter().line_segment(
            [
                Pos2::new(tier_rect.left(), ty),
                Pos2::new(tier_rect.right(), ty),
            ],
            Stroke::new(1.0, divider),
        );
    }

    fn show_inline_filters(&mut self, ui: &mut egui::Ui, rail_w: f32, dark_mode: bool) {
        let strip_bg = if dark_mode {
            Color32::from_rgb(0x0A, 0x0A, 0x0A)
        } else {
            Color32::from_rgb(0xF6, 0xF4, 0xEF)
        };
        let chip_fill = if dark_mode {
            Color32::from_rgb(0x14, 0x14, 0x14)
        } else {
            Color32::from_rgb(0xEA, 0xE6, 0xDC)
        };
        let active_fill = if dark_mode {
            EMBER_FILL_OPAQUE
        } else {
            Color32::from_rgba_unmultiplied(0xBD, 0x4B, 0x2E, 30)
        };
        let fg_idle = if dark_mode {
            TEXT_MUTED
        } else {
            Color32::from_rgb(0x5C, 0x58, 0x52)
        };
        let fg_active = if dark_mode {
            EMBER_ACCENT
        } else {
            EMBER_ACCENT_LIGHT
        };
        let divider_col = if dark_mode {
            DIVIDER
        } else {
            Color32::from_rgb(0xCE, 0xC8, 0xBC)
        };

        let chips: [(Option<CardTypeFilter>, &str); 13] = [
            (None, t("All", "Все")),
            (Some(CardTypeFilter::Beasts), t("Beast", "Звери")),
            (Some(CardTypeFilter::Demons), t("Demon", "Демоны")),
            (Some(CardTypeFilter::Dragons), t("Dragon", "Драконы")),
            (Some(CardTypeFilter::Elementals), t("Elem", "Элем.")),
            (Some(CardTypeFilter::Mechs), t("Mech", "Мехи")),
            (Some(CardTypeFilter::Murlocs), t("Murloc", "Мурлоки")),
            (Some(CardTypeFilter::Naga), t("Naga", "Наги")),
            (Some(CardTypeFilter::Pirates), t("Pirate", "Пираты")),
            (Some(CardTypeFilter::Quilboar), t("Quil", "Свинобр.")),
            (Some(CardTypeFilter::Undead), t("Undead", "Нежить")),
            (Some(CardTypeFilter::Aberrations), t("Aber", "Абер.")),
            (Some(CardTypeFilter::Neutral), t("Neutral", "Нейтр.")),
        ];

        egui::Frame::new()
            .fill(strip_bg)
            .inner_margin(egui::Margin::symmetric(6, 5))
            .show(ui, |ui| {
                ui.set_width((rail_w - 12.0).max(160.0));
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
                    for (ct_opt, short_lbl) in chips {
                        let active = self.selected_type == ct_opt;
                        let g = ui.painter().layout_no_wrap(
                            short_lbl.to_owned(),
                            sans_bold(9.5),
                            fg_idle,
                        );
                        let (r, resp) = ui.allocate_exact_size(
                            Vec2::new(g.size().x + 10.0, 18.0),
                            Sense::click(),
                        );
                        ui.painter().rect_filled(
                            r,
                            CornerRadius::ZERO,
                            if active { active_fill } else { chip_fill },
                        );
                        if active || resp.hovered() {
                            ui.painter().rect_stroke(
                                r,
                                CornerRadius::ZERO,
                                Stroke::new(1.0, if active { fg_active } else { divider_col }),
                                StrokeKind::Inside,
                            );
                        }
                        ui.painter().text(
                            r.center(),
                            Align2::CENTER_CENTER,
                            short_lbl,
                            sans_bold(9.5),
                            if active { fg_active } else { fg_idle },
                        );
                        if resp.hovered() {
                            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                        }
                        if resp.clicked() {
                            if active && ct_opt.is_some() {
                                self.selected_type = None;
                            } else {
                                self.selected_type = ct_opt;
                            }
                        }
                    }
                });
                if self.filter_open {
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
                        for &mech in MECHANIC_FILTERS {
                            let active = self.selected_mechanic == Some(mech);
                            let disp = mechanic_filter_label(mech);
                            let g =
                                ui.painter()
                                    .layout_no_wrap(disp.to_owned(), sans(9.5), fg_idle);
                            let (r, resp) = ui.allocate_exact_size(
                                Vec2::new(g.size().x + 10.0, 17.0),
                                Sense::click(),
                            );
                            ui.painter().rect_filled(
                                r,
                                CornerRadius::ZERO,
                                if active { active_fill } else { chip_fill },
                            );
                            if active || resp.hovered() {
                                ui.painter().rect_stroke(
                                    r,
                                    CornerRadius::ZERO,
                                    Stroke::new(1.0, if active { fg_active } else { divider_col }),
                                    StrokeKind::Inside,
                                );
                            }
                            ui.painter().text(
                                r.center(),
                                Align2::CENTER_CENTER,
                                disp,
                                sans(9.5),
                                if active { fg_active } else { fg_idle },
                            );
                            if resp.hovered() {
                                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                            }
                            if resp.clicked() {
                                if active {
                                    self.selected_mechanic = None;
                                } else {
                                    self.selected_mechanic = Some(mech);
                                    // Selecting a Mechanic clears Tier & Tribe so all cards with that keyword appear
                                    self.selected_tier = None;
                                    self.selected_type = None;
                                    self.spells_mode = false;
                                    if self.collapsed {
                                        self.collapsed = false;
                                        self.opened_at = Some(Instant::now());
                                    }
                                }
                            }
                        }
                    });
                }
            });
        let sy = ui.cursor().top() - 0.5;
        ui.painter().line_segment(
            [
                Pos2::new(ui.max_rect().left(), sy),
                Pos2::new(ui.max_rect().left() + rail_w, sy),
            ],
            Stroke::new(1.0, divider_col),
        );
    }

    fn filter_pool<'a>(
        &self,
        pool: &'a [PoolCard],
        max_tier: u8,
        active_tribes: &[CardTypeFilter],
        exclude_spells: bool,
        include_duos: bool,
    ) -> Vec<&'a PoolCard> {
        let q = self.search_query.trim().to_lowercase();
        pool.iter()
            .filter(|c| {
                if !include_duos && c.is_duos_only() {
                    return false;
                }
                if c.tier == 7 && max_tier < 7 {
                    return false;
                }
                if exclude_spells && c.is_spell {
                    return false;
                }
                if !c.matches_lobby_tribes(active_tribes) {
                    return false;
                }
                if let Some(t) = self.selected_tier
                    && c.tier != t
                {
                    return false;
                }
                if let Some(tf) = self.selected_type {
                    if !c.matches_type(tf) {
                        return false;
                    }
                } else if self.spells_mode {
                    if !c.is_spell {
                        return false;
                    }
                } else if c.is_spell && (exclude_spells || self.selected_tier.is_none()) {
                    return false;
                }
                if let Some(mech) = self.selected_mechanic
                    && !c.mechanics.iter().any(|m| m == mech)
                {
                    return false;
                }
                if !q.is_empty() {
                    let name_hit = c.name.to_lowercase().contains(&q);
                    let id_hit = c.id.to_ascii_lowercase().contains(&q);
                    let race_hit = c.races.iter().any(|r| {
                        r.to_ascii_lowercase().contains(&q)
                            || crate::i18n::race_label(r, current_lang())
                                .to_lowercase()
                                .contains(&q)
                    });
                    let mech_hit = c.mechanics.iter().any(|m| {
                        m.to_lowercase().contains(&q)
                            || mechanic_filter_label(m).to_lowercase().contains(&q)
                    });
                    if !(name_hit || id_hit || race_hit || mech_hit) {
                        return false;
                    }
                }
                true
            })
            .collect()
    }

    #[allow(clippy::too_many_arguments)]
    fn show_card_list_area<'a>(
        &self,
        ui: &mut egui::Ui,
        scroll_salt: &str,
        rail_w: f32,
        list_h: f32,
        max_tier: u8,
        filtered: &[&'a PoolCard],
        assets: &mut OverlayAssets,
        interactive: bool,
        allow_replace_button: bool,
        dark_mode: bool,
        floating_blocks: bool,
    ) -> (Option<(&'a PoolCard, f32)>, TavernGalleryAction, Vec<Rect>) {
        let mut hovered_card: Option<(&'a PoolCard, f32)> = None;
        let mut action = TavernGalleryAction::default();
        let mut block_rects = Vec::new();
        let muted = if dark_mode {
            TEXT_MUTED
        } else {
            Color32::from_rgb(0x85, 0x7F, 0x76)
        };

        egui::ScrollArea::vertical()
            .id_salt(scroll_salt)
            .max_height(list_h)
            .auto_shrink([false, false])
            .scroll_source(egui::containers::scroll_area::ScrollSource {
                scroll_bar: true,
                drag: !interactive,
                mouse_wheel: true,
            })
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                let list_left = ui.cursor().left();

                if filtered.is_empty() {
                    let top_y = ui.cursor().top();
                    let (r, _) = ui.allocate_exact_size(Vec2::new(rail_w, 48.0), Sense::hover());
                    if floating_blocks {
                        ui.painter().rect_filled(r, CornerRadius::ZERO, ROW_BG);
                        let visible = r.intersect(ui.clip_rect());
                        if visible.width() > 1.0 && visible.height() > 1.0 {
                            block_rects.push(visible);
                        }
                    }
                    let _ = top_y;
                    ui.painter().text(
                        r.center(),
                        Align2::CENTER_CENTER,
                        t("No matching cards", "Карты не найдены"),
                        sans(11.5),
                        muted,
                    );
                    return;
                }

                // Grouping logic:
                // - Filtering by a single Tier (with no specific Tribe selected) -> Group by Tribe + Spells
                // - Filtering by a Tribe (or multi-tier) -> Group by Tier with right-aligned Tribe label
                let group_by_tribe = self.selected_tier.is_some()
                    && self.selected_type.is_none()
                    && !self.spells_mode;

                let tile_gap = if interactive { 0.0_f32 } else { 2.0_f32 };
                let mut first_group = true;

                if group_by_tribe {
                    let tribe_groups = [
                        (
                            t("Aberrations", "Аберрации"),
                            CardTypeFilter::Aberrations.label(),
                        ),
                        (t("Beasts", "Звери"), CardTypeFilter::Beasts.label()),
                        (t("Demons", "Демоны"), CardTypeFilter::Demons.label()),
                        (t("Dragons", "Драконы"), CardTypeFilter::Dragons.label()),
                        (
                            t("Elementals", "Элементали"),
                            CardTypeFilter::Elementals.label(),
                        ),
                        (t("Mechs", "Механизмы"), CardTypeFilter::Mechs.label()),
                        (t("Murlocs", "Мурлоки"), CardTypeFilter::Murlocs.label()),
                        (t("Naga", "Наги"), CardTypeFilter::Naga.label()),
                        (t("Pirates", "Пираты"), CardTypeFilter::Pirates.label()),
                        (
                            t("Quilboar", "Свинобразы"),
                            CardTypeFilter::Quilboar.label(),
                        ),
                        (t("Undead", "Нежить"), CardTypeFilter::Undead.label()),
                        (t("All", "Все"), CardTypeFilter::All.label()),
                        (t("Neutral", "Нейтр."), CardTypeFilter::Neutral.label()),
                        (
                            t("Tavern Spells", "Заклинания таверны"),
                            CardTypeFilter::Spells.label(),
                        ),
                    ];
                    for (tribe_key, header_label) in tribe_groups {
                        let members: Vec<&PoolCard> = filtered
                            .iter()
                            .copied()
                            .filter(|c| c.primary_tribe_label() == tribe_key)
                            .collect();
                        if members.is_empty() {
                            continue;
                        }
                        if !first_group {
                            ui.add_space(7.0);
                        }
                        first_group = false;
                        let block_top = ui.cursor().top();
                        paint_group_header_ex(ui, rail_w, header_label, None, dark_mode);
                        for card in members {
                            let row_out = paint_hdt_card_row_ex(
                                ui,
                                rail_w,
                                card,
                                assets,
                                interactive,
                                allow_replace_button,
                                dark_mode,
                            );
                            if let Some(y) = row_out.hovered_center_y {
                                hovered_card = Some((card, y));
                            }
                            if row_out.double_clicked {
                                action.double_clicked_card = Some(card.id.clone());
                            }
                            if row_out.replace_clicked {
                                action.replace_clicked_card = Some(card.id.clone());
                            }
                        }
                        if floating_blocks {
                            let block_bot = (ui.cursor().top() - tile_gap).max(block_top);
                            let visible = Rect::from_min_max(
                                Pos2::new(list_left, block_top),
                                Pos2::new(list_left + rail_w, block_bot),
                            )
                            .intersect(ui.clip_rect());
                            if visible.width() > 1.0 && visible.height() > 1.0 {
                                block_rects.push(visible);
                            }
                        }
                    }
                } else {
                    let right_tag = self
                        .selected_type
                        .map(CardTypeFilter::label)
                        .or_else(|| self.spells_mode.then_some(t("Spells", "Заклинания")))
                        .or_else(|| self.selected_mechanic.map(mechanic_filter_label));
                    for t in 1..=max_tier {
                        let members: Vec<&PoolCard> =
                            filtered.iter().copied().filter(|c| c.tier == t).collect();
                        if members.is_empty() {
                            continue;
                        }
                        if !first_group {
                            ui.add_space(7.0);
                        }
                        first_group = false;
                        let block_top = ui.cursor().top();
                        let tier_hdr = if current_lang() == Language::Ru {
                            format!("Уровень таверны {t}")
                        } else {
                            format!("Tavern Tier {t}")
                        };
                        paint_group_header_ex(ui, rail_w, &tier_hdr, right_tag, dark_mode);
                        for card in members {
                            let row_out = paint_hdt_card_row_ex(
                                ui,
                                rail_w,
                                card,
                                assets,
                                interactive,
                                allow_replace_button,
                                dark_mode,
                            );
                            if let Some(y) = row_out.hovered_center_y {
                                hovered_card = Some((card, y));
                            }
                            if row_out.double_clicked {
                                action.double_clicked_card = Some(card.id.clone());
                            }
                            if row_out.replace_clicked {
                                action.replace_clicked_card = Some(card.id.clone());
                            }
                        }
                        if floating_blocks {
                            let block_bot = (ui.cursor().top() - tile_gap).max(block_top);
                            let visible = Rect::from_min_max(
                                Pos2::new(list_left, block_top),
                                Pos2::new(list_left + rail_w, block_bot),
                            )
                            .intersect(ui.clip_rect());
                            if visible.width() > 1.0 && visible.height() > 1.0 {
                                block_rects.push(visible);
                            }
                        }
                    }
                }
            });

        (hovered_card, action, block_rects)
    }
}

fn mechanic_filter_label(mech: &str) -> &'static str {
    let lang = current_lang();
    match mech {
        "Battlecry" => keyword_label("BATTLECRY", lang),
        "Deathrattle" => keyword_label("DEATHRATTLE", lang),
        "Avenge" => keyword_label("AVENGE", lang),
        "Rally" => keyword_label("BACON_RALLY", lang),
        "Divine Shield" => keyword_label("DIVINE_SHIELD", lang),
        "Taunt" => keyword_label("TAUNT", lang),
        "Resilient" => keyword_label("RESILIENT", lang),
        "Mission" => keyword_label("MISSION", lang),
        "Activate" => keyword_label("ACTIVATE", lang),
        "End Of Turn" => crate::i18n::tr(lang, "End Of Turn", "Конец хода"),
        "Start Of Combat" => crate::i18n::tr(lang, "Start Of Combat", "Начало боя"),
        _ => crate::i18n::tr(lang, "Effect", "Эффект"),
    }
}

fn paint_mechanic_icon(painter: &egui::Painter, rect: Rect, mech: &str, color: Color32) {
    let stroke = Stroke::new(1.1, color);
    let c = rect.center();
    let r = (rect.width().min(rect.height()) * 0.44).max(3.0);
    match mech {
        "Battlecry" => {
            // Burst rays / battle horn accent
            painter.line_segment([c + Vec2::new(-r, 0.0), c + Vec2::new(r, 0.0)], stroke);
            painter.line_segment([c + Vec2::new(0.0, -r), c + Vec2::new(0.0, r)], stroke);
            painter.line_segment(
                [
                    c + Vec2::new(-r * 0.65, -r * 0.65),
                    c + Vec2::new(r * 0.65, r * 0.65),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    c + Vec2::new(-r * 0.65, r * 0.65),
                    c + Vec2::new(r * 0.65, -r * 0.65),
                ],
                stroke,
            );
        }
        "Deathrattle" => {
            // Crisp skull-cross glyph
            painter.circle_stroke(Pos2::new(c.x, c.y - r * 0.25), r * 0.55, stroke);
            painter.line_segment(
                [
                    Pos2::new(c.x - r * 0.7, c.y + r * 0.85),
                    Pos2::new(c.x + r * 0.7, c.y + r * 0.3),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(c.x - r * 0.7, c.y + r * 0.3),
                    Pos2::new(c.x + r * 0.7, c.y + r * 0.85),
                ],
                stroke,
            );
        }
        "Avenge" => {
            // Downward vengeance chevron
            painter.line_segment([Pos2::new(c.x, c.y - r), Pos2::new(c.x, c.y + r)], stroke);
            painter.line_segment(
                [
                    Pos2::new(c.x - r * 0.75, c.y + r * 0.15),
                    Pos2::new(c.x, c.y + r),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(c.x + r * 0.75, c.y + r * 0.15),
                    Pos2::new(c.x, c.y + r),
                ],
                stroke,
            );
        }
        "Rally" => {
            // Upward charge chevron
            painter.line_segment([Pos2::new(c.x, c.y - r), Pos2::new(c.x, c.y + r)], stroke);
            painter.line_segment(
                [
                    Pos2::new(c.x - r * 0.75, c.y - r * 0.15),
                    Pos2::new(c.x, c.y - r),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    Pos2::new(c.x + r * 0.75, c.y - r * 0.15),
                    Pos2::new(c.x, c.y - r),
                ],
                stroke,
            );
        }
        "Divine Shield" => {
            // Sharp diamond/hexagon bubble
            let pts = vec![
                c + Vec2::new(0.0, -r),
                c + Vec2::new(r * 0.85, 0.0),
                c + Vec2::new(0.0, r),
                c + Vec2::new(-r * 0.85, 0.0),
            ];
            painter.add(egui::Shape::closed_line(pts, stroke));
        }
        "Taunt" => {
            // Heraldic shield outline
            let pts = vec![
                c + Vec2::new(-r * 0.8, -r * 0.85),
                c + Vec2::new(r * 0.8, -r * 0.85),
                c + Vec2::new(r * 0.8, r * 0.15),
                c + Vec2::new(0.0, r),
                c + Vec2::new(-r * 0.8, r * 0.15),
            ];
            painter.add(egui::Shape::closed_line(pts, stroke));
        }
        "End Of Turn" => {
            // Clock / turn arc
            painter.circle_stroke(c, r * 0.85, stroke);
            painter.line_segment([c, c + Vec2::new(0.0, -r * 0.55)], stroke);
            painter.line_segment([c, c + Vec2::new(r * 0.5, r * 0.15)], stroke);
        }
        "Resilient" => {
            // Reinforced shield with inner core
            let outer = vec![
                c + Vec2::new(-r * 0.85, -r * 0.85),
                c + Vec2::new(r * 0.85, -r * 0.85),
                c + Vec2::new(r * 0.85, r * 0.15),
                c + Vec2::new(0.0, r),
                c + Vec2::new(-r * 0.85, r * 0.15),
            ];
            painter.add(egui::Shape::closed_line(outer, stroke));
            painter.line_segment(
                [c + Vec2::new(0.0, -r * 0.45), c + Vec2::new(0.0, r * 0.5)],
                stroke,
            );
            painter.line_segment(
                [c + Vec2::new(-r * 0.45, 0.0), c + Vec2::new(r * 0.45, 0.0)],
                stroke,
            );
        }
        "Mission" => {
            // Target / bullseye crosshair
            painter.circle_stroke(c, r * 0.82, stroke);
            painter.circle_filled(c, (r * 0.28).max(1.2), color);
        }
        "Activate" => {
            // Crisp lightning bolt trigger
            let bolt = vec![
                c + Vec2::new(r * 0.18, -r * 0.95),
                c + Vec2::new(-r * 0.55, r * 0.08),
                c + Vec2::new(r * 0.05, r * 0.08),
                c + Vec2::new(-r * 0.18, r * 0.95),
                c + Vec2::new(r * 0.55, -r * 0.08),
                c + Vec2::new(-r * 0.05, -r * 0.08),
            ];
            painter.add(egui::Shape::closed_line(bolt, stroke));
        }
        _ => {
            // Start Of Combat: crossed blades
            painter.line_segment([c + Vec2::new(-r, r), c + Vec2::new(r, -r)], stroke);
            painter.line_segment([c + Vec2::new(-r, -r), c + Vec2::new(r, r)], stroke);
        }
    }
}

fn paint_tribe_badge(
    painter: &egui::Painter,
    rect: Rect,
    tribe: CardTypeFilter,
    assets: &OverlayAssets,
    tint: Color32,
) {
    let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
    if let Some(tex) = assets.tribe_icon(tribe.icon_key()) {
        painter.image(tex, rect, uv, tint);
        return;
    }
    let (mono_tag, accent) = match tribe {
        CardTypeFilter::Demons => ("DM", Color32::from_rgb(0xB8, 0x3A, 0x4E)),
        CardTypeFilter::Mechs => ("MC", Color32::from_rgb(0x4D, 0x9E, 0xD6)),
        CardTypeFilter::Murlocs => ("MR", Color32::from_rgb(0x48, 0xB8, 0x8F)),
        CardTypeFilter::Naga => ("NG", Color32::from_rgb(0x3D, 0xA4, 0xC4)),
        CardTypeFilter::Quilboar => ("QB", Color32::from_rgb(0xC9, 0x7A, 0x3D)),
        CardTypeFilter::Undead => ("UD", Color32::from_rgb(0x8E, 0x74, 0xC4)),
        CardTypeFilter::Aberrations => ("AB", Color32::from_rgb(0xA6, 0x5E, 0xC9)),
        CardTypeFilter::Beasts => ("BS", Color32::from_rgb(0x78, 0xB4, 0x4E)),
        CardTypeFilter::Dragons => ("DR", Color32::from_rgb(0xD8, 0x90, 0x3B)),
        CardTypeFilter::Elementals => ("EL", Color32::from_rgb(0x52, 0xAE, 0xDF)),
        CardTypeFilter::Pirates => ("PR", Color32::from_rgb(0xD0, 0x5B, 0x4C)),
        CardTypeFilter::All => ("AL", Color32::from_rgb(0xD9, 0xB2, 0x4C)),
        CardTypeFilter::Neutral => ("NT", Color32::from_rgb(0x8D, 0x94, 0x9E)),
        CardTypeFilter::Spells => ("SP", Color32::from_rgb(0x6C, 0x8C, 0xDB)),
    };
    let alpha = f32::from(tint.a()) / 255.0;
    let radius = (rect.width().min(rect.height()) * 0.44).max(6.0);
    let center = rect.center();
    painter.circle_filled(center, radius, accent.gamma_multiply(0.24 * alpha));
    painter.circle_stroke(
        center,
        radius,
        Stroke::new(1.2, accent.gamma_multiply(0.9 * alpha)),
    );
    painter.text(
        center,
        Align2::CENTER_CENTER,
        mono_tag,
        sans_bold((radius * 0.88).max(8.0)),
        TEXT_WHITE.gamma_multiply(alpha),
    );
}

fn paint_group_header_ex(
    ui: &mut egui::Ui,
    width: f32,
    left_label: &str,
    right_label: Option<&str>,
    dark_mode: bool,
) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 22.0), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let header_bg = if dark_mode {
        GROUP_HEADER_BG
    } else {
        Color32::from_rgb(0xE8, 0xE3, 0xD9)
    };
    let border_col = if dark_mode {
        GROUP_HEADER_BORDER
    } else {
        Color32::from_rgb(0xCE, 0xC8, 0xBC)
    };
    let text_col = if dark_mode {
        TEXT_LIGHT
    } else {
        Color32::from_rgb(0x16, 0x15, 0x13)
    };
    let right_col = if dark_mode {
        TEXT_MUTED
    } else {
        Color32::from_rgb(0x5C, 0x58, 0x52)
    };

    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::ZERO, header_bg);
    if dark_mode {
        let ty = rect.top() + 0.5;
        p.line_segment(
            [Pos2::new(rect.left(), ty), Pos2::new(rect.right(), ty)],
            Stroke::new(1.0, border_col),
        );
    }
    let y = rect.bottom() - 0.5;
    p.line_segment(
        [Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)],
        Stroke::new(1.0, border_col),
    );
    p.text(
        Pos2::new(rect.left() + 8.0, rect.center().y),
        Align2::LEFT_CENTER,
        left_label.to_ascii_uppercase(),
        sans_bold(10.0),
        text_col,
    );
    if let Some(right) = right_label {
        p.text(
            Pos2::new(rect.right() - 8.0, rect.center().y),
            Align2::RIGHT_CENTER,
            right.to_ascii_uppercase(),
            mono(9.5),
            right_col,
        );
    }
}

struct RowInteraction {
    hovered_center_y: Option<f32>,
    double_clicked: bool,
    replace_clicked: bool,
}

/// Paints one HDT-style card tile row (`interactive == false` for live overlay with 2px tile gap,
/// `interactive == true` for Simulator gallery with native `egui::DragAndDrop` + `[Replace]` action).
fn paint_hdt_card_row_ex(
    ui: &mut egui::Ui,
    width: f32,
    card: &PoolCard,
    assets: &mut OverlayAssets,
    interactive: bool,
    allow_replace_button: bool,
    dark_mode: bool,
) -> RowInteraction {
    let gap_h = if interactive { 0.0_f32 } else { 2.0_f32 };
    let row_h = if interactive { 27.0_f32 } else { 26.0_f32 };
    let row_id = ui.make_persistent_id(("hdt_pool_row", &card.id, interactive));
    let (_, rect) = ui.allocate_space(Vec2::new(width, row_h));
    let tile_rect = Rect::from_min_max(rect.min, Pos2::new(rect.right(), rect.bottom() - gap_h));
    let resp = ui.interact(
        tile_rect,
        row_id,
        if interactive {
            Sense::click_and_drag()
        } else {
            Sense::hover()
        },
    );
    if !ui.is_rect_visible(tile_rect) {
        return RowInteraction {
            hovered_center_y: None,
            double_clicked: false,
            replace_clicked: false,
        };
    }

    let mut replace_clicked = false;
    let ptr_over_row = tile_rect.contains(
        ui.ctx()
            .input(|i| i.pointer.hover_pos())
            .unwrap_or(Pos2::new(-1000.0, -1000.0)),
    );
    let dragging_now =
        interactive && egui::DragAndDrop::payload::<GalleryDragPayload>(ui.ctx()).is_some();
    let double_clicked = interactive && resp.double_clicked();
    let hovered = resp.hovered() || (interactive && ptr_over_row && !dragging_now);
    let hover_t = if hovered { 1.0_f32 } else { 0.0_f32 };

    let row_bg = if dark_mode {
        ROW_BG
    } else {
        Color32::from_rgb(0xF6, 0xF4, 0xEF)
    };
    let p = ui.painter();
    p.rect_filled(tile_rect, CornerRadius::ZERO, row_bg);

    // 1. Horizontal card portrait strip on right ~72% (lifts brightness smoothly on hover)
    let art_w = width * 0.72;
    let art_rect = Rect::from_min_max(
        Pos2::new(tile_rect.right() - art_w, tile_rect.top()),
        Pos2::new(tile_rect.right(), tile_rect.bottom()),
    );
    if let Some(tex) = assets.strip_art_or_fetch(&card.id) {
        let art_tint = if dark_mode {
            let v = (224.0 + 31.0 * hover_t).round() as u8;
            Color32::from_rgb(v, v, v)
        } else {
            Color32::WHITE
        };
        p.image(
            tex,
            art_rect,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            art_tint,
        );
    }

    // 2. Smooth vertex-colored left-to-right gradient overlay leaving more card art visible
    let grad_left = art_rect.left();
    let grad_mid = art_rect.left() + art_w * 0.24;
    let grad_right = art_rect.left() + art_w * 0.64;
    let (opaque, mid, clear) = if dark_mode {
        (
            Color32::from_rgba_unmultiplied(21, 19, 17, 255),
            Color32::from_rgba_unmultiplied(21, 19, 17, 155),
            Color32::from_rgba_unmultiplied(21, 19, 17, 0),
        )
    } else {
        (
            Color32::from_rgba_unmultiplied(246, 244, 239, 255),
            Color32::from_rgba_unmultiplied(246, 244, 239, 200),
            Color32::from_rgba_unmultiplied(246, 244, 239, 55),
        )
    };

    let mut mesh = Mesh::default();
    let v = |x: f32, y: f32, c: Color32, m: &mut Mesh| -> u32 {
        let idx = m.vertices.len() as u32;
        m.colored_vertex(Pos2::new(x, y), c);
        idx
    };
    let top = tile_rect.top();
    let bot = tile_rect.bottom();
    let a = v(grad_left, top, opaque, &mut mesh);
    let b = v(grad_mid, top, mid, &mut mesh);
    let c = v(grad_right, top, clear, &mut mesh);
    let d = v(grad_left, bot, opaque, &mut mesh);
    let e = v(grad_mid, bot, mid, &mut mesh);
    let f = v(grad_right, bot, clear, &mut mesh);
    mesh.add_triangle(a, b, e);
    mesh.add_triangle(a, e, d);
    mesh.add_triangle(b, c, f);
    mesh.add_triangle(b, f, e);
    p.add(Shape::mesh(mesh));

    // 3. Signature cinder left ember tick + nudged crisp bold card name
    if hover_t > 0.01 {
        let tick_col = if card.is_spell {
            GOLD_ACTIVE
        } else if dark_mode {
            EMBER_ACCENT
        } else {
            EMBER_ACCENT_LIGHT
        }
        .gamma_multiply(hover_t);
        let tick_h = (tile_rect.height() * hover_t).max(2.0);
        let tick_rect = Rect::from_center_size(
            Pos2::new(tile_rect.left() + 1.25, tile_rect.center().y),
            Vec2::new(2.5, tick_h),
        );
        p.rect_filled(tick_rect, CornerRadius::ZERO, tick_col);
    }

    let name_pos = Pos2::new(
        tile_rect.left() + 9.0 + 2.5 * hover_t,
        tile_rect.center().y - 0.5,
    );
    if dark_mode {
        p.text(
            name_pos + Vec2::new(1.0, 1.0),
            Align2::LEFT_CENTER,
            &card.name,
            sans_bold(11.5),
            Color32::from_rgba_unmultiplied(0, 0, 0, 215),
        );
        p.text(
            name_pos,
            Align2::LEFT_CENTER,
            &card.name,
            sans_bold(11.5),
            TEXT_WHITE,
        );
    } else {
        p.text(
            name_pos,
            Align2::LEFT_CENTER,
            &card.name,
            sans_bold(11.5),
            Color32::from_rgb(0x16, 0x15, 0x13),
        );
    }

    // 4. Tavern Spell Gold Cost coin on right edge
    if card.is_spell {
        let coin_c = Pos2::new(tile_rect.right() - 13.0, tile_rect.center().y);
        let coin_r = 8.0_f32;
        p.circle_filled(coin_c, coin_r, Color32::from_rgb(0xDF, 0xA8, 0x37));
        p.circle_stroke(
            coin_c,
            coin_r,
            Stroke::new(1.1, Color32::from_rgb(0x3A, 0x26, 0x08)),
        );
        let cost_txt = card.cost.to_string();
        let cost_font = sans_bold(10.5);
        for off in [
            Vec2::new(-0.8, 0.0),
            Vec2::new(0.8, 0.0),
            Vec2::new(0.0, -0.8),
            Vec2::new(0.0, 0.8),
        ] {
            p.text(
                coin_c + off,
                Align2::CENTER_CENTER,
                &cost_txt,
                cost_font.clone(),
                Color32::from_rgb(0x22, 0x15, 0x04),
            );
        }
        p.text(
            coin_c,
            Align2::CENTER_CENTER,
            &cost_txt,
            cost_font,
            TEXT_WHITE,
        );
    }

    // 5. Crisp 1px dark tile border / light separator
    if dark_mode {
        p.rect_stroke(
            tile_rect,
            CornerRadius::ZERO,
            Stroke::new(1.0, ROW_SEP),
            StrokeKind::Inside,
        );
    } else {
        let sep_y = tile_rect.bottom() - 0.5;
        p.line_segment(
            [
                Pos2::new(tile_rect.left(), sep_y),
                Pos2::new(tile_rect.right(), sep_y),
            ],
            Stroke::new(1.0, Color32::from_rgb(0xE2, 0xDD, 0xD3)),
        );
    }

    if interactive {
        resp.dnd_set_drag_payload(GalleryDragPayload {
            card_id: card.id.clone(),
            name: card.name.clone(),
            tier: card.tier,
            attack: card.attack,
            health: card.health,
            golden_attack: card.golden_attack,
            golden_health: card.golden_health,
            mechanics: card.mechanics.clone(),
        });
    }

    if interactive && allow_replace_button && ptr_over_row && !dragging_now {
        let rep_lbl = t("Replace", "Заменить");
        let rep_w = if current_lang() == Language::Ru {
            62.0
        } else {
            50.0
        };
        let rep_rect = Rect::from_min_size(
            Pos2::new(
                tile_rect.right() - (rep_w + 6.0),
                tile_rect.center().y - 9.0,
            ),
            Vec2::new(rep_w, 18.0),
        );
        let rep_resp = ui.interact(
            rep_rect,
            ui.make_persistent_id(("hdt_pool_replace", &card.id)),
            Sense::click(),
        );
        let rep_accent = if dark_mode {
            EMBER_ACCENT
        } else {
            EMBER_ACCENT_LIGHT
        };
        let rep_fill = if rep_resp.hovered() {
            rep_accent
        } else if dark_mode {
            Color32::from_rgba_unmultiplied(10, 10, 10, 238)
        } else {
            Color32::from_rgba_unmultiplied(246, 244, 239, 238)
        };
        let rep_fg = if rep_resp.hovered() {
            Color32::BLACK
        } else {
            rep_accent
        };
        ui.painter()
            .rect_filled(rep_rect, CornerRadius::ZERO, rep_fill);
        ui.painter().rect_stroke(
            rep_rect,
            CornerRadius::ZERO,
            Stroke::new(1.0, rep_accent),
            StrokeKind::Inside,
        );
        ui.painter().text(
            rep_rect.center(),
            Align2::CENTER_CENTER,
            rep_lbl,
            sans_bold(9.5),
            rep_fg,
        );
        if rep_resp.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        if rep_resp.clicked() {
            replace_clicked = true;
        }
    }

    if hover_t > 0.01 {
        let hover_border = if !dark_mode {
            EMBER_ACCENT_LIGHT
        } else if interactive {
            EMBER_ACCENT
        } else {
            EMBER_ACCENT.gamma_multiply(0.85)
        }
        .gamma_multiply(hover_t);
        ui.painter().rect_stroke(
            tile_rect,
            CornerRadius::ZERO,
            Stroke::new(1.0, hover_border),
            StrokeKind::Inside,
        );
    }
    if hovered {
        if interactive && !dragging_now {
            ui.ctx().set_cursor_icon(CursorIcon::Grab);
        }
        return RowInteraction {
            hovered_center_y: Some(tile_rect.center().y),
            double_clicked,
            replace_clicked,
        };
    }

    RowInteraction {
        hovered_center_y: None,
        double_clicked,
        replace_clicked,
    }
}

fn paint_gallery_drag_ghost(
    ctx: &egui::Context,
    payload: &GalleryDragPayload,
    assets: &mut OverlayAssets,
) {
    let Some(pointer) = ctx.input(|i| i.pointer.interact_pos().or(i.pointer.latest_pos())) else {
        return;
    };
    let golden = ctx.input(|i| i.modifiers.shift);
    let ghost_pos = pointer + Vec2::new(12.0, 12.0);
    let rect = Rect::from_min_size(ghost_pos, Vec2::new(208.0, 32.0));
    let p = ctx.layer_painter(egui::LayerId::new(
        Order::Tooltip,
        Id::new("cinder_gallery_drag_ghost"),
    ));
    p.rect_filled(
        rect,
        CornerRadius::ZERO,
        Color32::from_rgba_unmultiplied(20, 18, 16, 238),
    );
    let art_r = Rect::from_min_max(
        Pos2::new(rect.right() - 108.0, rect.top() + 1.0),
        Pos2::new(rect.right() - 1.0, rect.bottom() - 1.0),
    );
    if let Some(tex) = assets.strip_art_or_fetch(&payload.card_id) {
        p.image(
            tex,
            art_r,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
    }
    p.rect_stroke(
        rect,
        CornerRadius::ZERO,
        Stroke::new(1.2, if golden { GOLD_ACTIVE } else { EMBER_ACCENT }),
        StrokeKind::Inside,
    );
    p.text(
        Pos2::new(rect.left() + 8.0, rect.center().y - 5.0),
        Align2::LEFT_CENTER,
        &payload.name,
        sans_bold(11.0),
        TEXT_WHITE,
    );
    let (atk, hp) = if golden {
        (payload.golden_attack, payload.golden_health)
    } else {
        (payload.attack, payload.health)
    };
    p.text(
        Pos2::new(rect.left() + 8.0, rect.center().y + 7.0),
        Align2::LEFT_CENTER,
        format!("T{} · {atk}/{hp}", payload.tier),
        sans(9.5),
        TEXT_LIGHT,
    );
    if golden {
        let badge = Rect::from_min_size(
            Pos2::new(rect.right() - 52.0, rect.center().y - 8.0),
            Vec2::new(46.0, 16.0),
        );
        p.rect_filled(badge, CornerRadius::same(3), GOLD_ACTIVE);
        p.text(
            badge.center(),
            Align2::CENTER_CENTER,
            "Golden",
            sans_bold(9.5),
            Color32::BLACK,
        );
    }
}

fn quantize_alpha(alpha: f32) -> f32 {
    (alpha * 20.0).round() / 20.0
}

fn timed_anim_progress(ctx: &egui::Context, started: &mut Option<Instant>, dur_secs: f32) -> f32 {
    let _ = (ctx, dur_secs);
    *started = None;
    1.0
}

#[cfg(test)]
pub(crate) fn staged_hover_alphas(elapsed: f32, has_golden: bool) -> (f32, f32, Option<f32>) {
    const NORMAL_DUR: f32 = 0.11;
    const GOLDEN_START: f32 = 0.60;
    const GOLDEN_DUR: f32 = 0.14;
    let normal_t = ease_out_cubic(elapsed / NORMAL_DUR);
    let golden_t = if has_golden && elapsed > GOLDEN_START {
        ease_out_cubic((elapsed - GOLDEN_START) / GOLDEN_DUR)
    } else {
        0.0
    };
    let next_wakeup = if elapsed < NORMAL_DUR {
        Some(0.016)
    } else if has_golden && elapsed < GOLDEN_START {
        Some((GOLDEN_START - elapsed).max(0.016))
    } else if has_golden && elapsed < GOLDEN_START + GOLDEN_DUR {
        Some(0.016)
    } else {
        None
    };
    (normal_t, golden_t, next_wakeup)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hdt_overlay::pool::load_bg36_pool;

    fn collect_text(shapes: &[egui::epaint::ClippedShape]) -> Vec<String> {
        fn walk(shape: &Shape, out: &mut Vec<String>) {
            match shape {
                Shape::Text(ts) => out.push(ts.galley.text().to_owned()),
                Shape::Vec(v) => {
                    for s in v {
                        walk(s, out);
                    }
                }
                _ => {}
            }
        }
        let mut out = Vec::new();
        for cs in shapes {
            walk(&cs.shape, &mut out);
        }
        out
    }

    #[test]
    fn shared_tavern_gallery_renders_live_and_interactive_dnd_modes() {
        let pool = load_bg36_pool();
        let state_sample = OverlayState::sample_bg36_lobby();
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0));

        // 1. Live overlay mode (interactive = false): starts collapsed as the 220x34 Tier 1-6 strip,
        // then clicking Tier 1 opens cleanly into Tier 1 grouped by Tribe + Spells without shifting the strip.
        {
            let ctx = egui::Context::default();
            super::super::style::install_overlay_theme(&ctx);
            let mut assets = OverlayAssets::new(ctx.clone());
            let mut rail = RightRailState::live_default();
            assert!(rail.collapsed);
            assert_eq!(rail.selected_tier, Some(1));
            let mut interactive_hits = OverlayHitRegions::new();
            let mut paint_hits = OverlayHitRegions::new();
            let mut run_live = |rail: &mut RightRailState, input: egui::RawInput| {
                interactive_hits = OverlayHitRegions::new();
                paint_hits = OverlayHitRegions::new();
                let out = ctx.run(input, |ctx| {
                    rail.show_with_regions(
                        ctx,
                        screen,
                        &state_sample,
                        &pool,
                        &mut assets,
                        &mut interactive_hits,
                        &mut paint_hits,
                    );
                });
                (out, interactive_hits.regions.clone())
            };
            let blank_input = || egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            let _ = run_live(&mut rail, blank_input());
            let (collapsed_out, collapsed_rects) = run_live(&mut rail, blank_input());
            let collapsed_texts = collect_text(&collapsed_out.shapes);
            assert!(
                collapsed_texts.iter().any(|t| t == "1")
                    && collapsed_texts.iter().any(|t| t == "6"),
                "collapsed_texts={collapsed_texts:?}"
            );
            assert!(
                !collapsed_texts
                    .iter()
                    .any(|t| t.to_ascii_uppercase().contains("TAVERN TIER")),
                "closed library should not render tier list"
            );
            let collapsed_rect = collapsed_rects[0];
            assert_eq!(
                collapsed_rect,
                Rect::from_min_size(
                    Pos2::new(screen.right() - LIVE_RAIL_W, screen.top()),
                    Vec2::new(LIVE_RAIL_W, LIVE_STRIP_H)
                )
            );

            let collapsed_tier1_pos = collapsed_out
                .shapes
                .iter()
                .find_map(|cs| {
                    fn find_tier1(s: &Shape) -> Option<Pos2> {
                        match s {
                            Shape::Text(ts) if ts.galley.text() == "1" => Some(ts.pos),
                            Shape::Vec(v) => v.iter().find_map(find_tier1),
                            _ => None,
                        }
                    }
                    find_tier1(&cs.shape)
                })
                .expect("expected Tier 1 strip label when collapsed");

            // Click Tier 1 directly and verify same-frame open + static strip position
            let click_center = Pos2::new(collapsed_tier1_pos.x + 2.0, collapsed_rect.center().y);
            for press_state in [true, false] {
                let mut inp = blank_input();
                inp.events.push(egui::Event::PointerMoved(click_center));
                inp.events.push(egui::Event::PointerButton {
                    pos: click_center,
                    button: egui::PointerButton::Primary,
                    pressed: press_state,
                    modifiers: egui::Modifiers::NONE,
                });
                let _ = run_live(&mut rail, inp);
            }
            assert!(!rail.collapsed);
            let (output, open_rects) = run_live(&mut rail, blank_input());
            assert_eq!(open_rects[0].min, collapsed_rect.min);
            assert_eq!(open_rects[0].width(), collapsed_rect.width());
            assert_eq!(open_rects[0].height(), LIVE_STRIP_H);
            assert!(
                open_rects.len() >= 2,
                "expected dock rect plus floating tribe/spell block rects, got {open_rects:?}"
            );
            let open_tier1_pos = output
                .shapes
                .iter()
                .find_map(|cs| {
                    fn find_tier1(s: &Shape) -> Option<Pos2> {
                        match s {
                            Shape::Text(ts) if ts.galley.text() == "1" => Some(ts.pos),
                            Shape::Vec(v) => v.iter().find_map(find_tier1),
                            _ => None,
                        }
                    }
                    find_tier1(&cs.shape)
                })
                .expect("expected Tier 1 strip label when open");
            assert_eq!(
                open_tier1_pos, collapsed_tier1_pos,
                "Tier 1 strip label must not shift between collapsed and open frames"
            );
            let texts = collect_text(&output.shapes);
            assert!(
                texts.iter().any(|t| t == "BEASTS" || t == "PIRATES"),
                "expected tribe group headers for Tier 1 view, got {texts:?}"
            );
            assert!(
                texts.iter().any(|t| t == "SPELLS"),
                "expected Spells group at bottom of Tier 1 view"
            );
            assert!(
                !texts
                    .iter()
                    .any(|t| t.eq_ignore_ascii_case("TAVERN TIER 2")),
                "Tier 1 default live view should not dump Tavern Tier 2"
            );
            assert!(
                egui::DragAndDrop::payload::<GalleryDragPayload>(&ctx).is_none(),
                "live overlay must not arm DnD payloads"
            );

            // Opening filter popover & clicking Deathrattle clears Tier 1 lock so all Deathrattle tiers show
            rail.filter_open = true;
            let _ = run_live(&mut rail, blank_input());
            let (pop_out, _) = run_live(&mut rail, blank_input());
            let dr_pos = pop_out
                .shapes
                .iter()
                .find_map(|cs| {
                    fn find_dr(s: &Shape) -> Option<Pos2> {
                        match s {
                            Shape::Text(ts) if ts.galley.text() == "Deathrattle" => {
                                Some(ts.visual_bounding_rect().center())
                            }
                            Shape::Vec(v) => v.iter().find_map(find_dr),
                            _ => None,
                        }
                    }
                    find_dr(&cs.shape)
                })
                .expect("expected Deathrattle button inside filter popover");
            for press_state in [true, false] {
                let mut inp = blank_input();
                inp.events.push(egui::Event::PointerMoved(dr_pos));
                inp.events.push(egui::Event::PointerButton {
                    pos: dr_pos,
                    button: egui::PointerButton::Primary,
                    pressed: press_state,
                    modifiers: egui::Modifiers::NONE,
                });
                let _ = run_live(&mut rail, inp);
            }
            assert_eq!(rail.selected_mechanic, Some("Deathrattle"));
            assert_eq!(rail.selected_tier, None);
            assert_eq!(rail.selected_type, None);
            let dr_cards = rail.filter_pool(
                &pool,
                6,
                &state_sample.active_tribes,
                false,
                state_sample.is_duos,
            );
            assert!(
                dr_cards.iter().any(|c| c.tier > 1),
                "Deathrattle filter must show cards above Tier 1 when Tier 1 was previously selected"
            );
        }

        // Verify 110ms Deal-Out normal preview + 600ms..740ms Golden Deal-Out settles with zero idle repaints
        {
            let (n0, g0, w0) = staged_hover_alphas(0.05, true);
            assert!(n0 > 0.0 && n0 < 1.0 && g0 == 0.0);
            assert!(w0.is_some());

            let (n1, g1, w1) = staged_hover_alphas(0.25, true);
            assert_eq!((n1, g1), (1.0, 0.0));
            assert!(w1.is_some());

            let (n2, g2, w2) = staged_hover_alphas(0.67, true);
            assert_eq!(n2, 1.0);
            assert!(g2 > 0.0 && g2 < 1.0);
            assert!(w2.is_some());

            let (n3, g3, w3) = staged_hover_alphas(0.85, true);
            assert_eq!((n3, g3), (1.0, 1.0));
            assert!(w3.is_none());

            let (ns, gs, ws) = staged_hover_alphas(0.25, false);
            assert_eq!((ns, gs), (1.0, 0.0));
            assert!(ws.is_none());
        }

        // 2. Simulator interactive mode: renders search, tribe chips, and sets GalleryDragPayload on drag
        {
            let ctx = egui::Context::default();
            super::super::style::install_overlay_theme(&ctx);
            let mut assets = OverlayAssets::new(ctx.clone());
            let mut rail = RightRailState::simulator_default();
            let gallery_rect = Rect::from_min_size(Pos2::new(900.0, 20.0), Vec2::new(310.0, 620.0));
            let mut render_gallery = |input: egui::RawInput| {
                ctx.run(input, |ctx| {
                    egui::Area::new(Id::new("test_gallery_area"))
                        .fixed_pos(gallery_rect.min)
                        .show(ctx, |ui| {
                            ui.set_min_size(gallery_rect.size());
                            ui.set_max_size(gallery_rect.size());
                            rail.show_tavern_gallery(
                                ui,
                                &pool,
                                &mut assets,
                                TavernGalleryConfig {
                                    interactive: true,
                                    allow_replace_button: true,
                                    show_search_box: true,
                                    show_inline_tribe_chips: true,
                                    show_tier7: true,
                                    exclude_spells: true,
                                    active_tribes: &[],
                                    dark_mode: true,
                                    preview_bounds: screen,
                                    preview_anchor_left_x: gallery_rect.left(),
                                    list_height: 400.0,
                                },
                            );
                        });
                })
            };

            let _ = render_gallery(egui::RawInput {
                screen_rect: Some(screen),
                time: Some(0.0),
                ..Default::default()
            });
            let out2 = render_gallery(egui::RawInput {
                screen_rect: Some(screen),
                time: Some(0.1),
                ..Default::default()
            });

            // Locate the first visible pool card row below the "Tavern Tier 1" group header
            let first_row_pos = out2
                .shapes
                .iter()
                .find_map(|cs| {
                    fn walk(s: &Shape, pool: &[PoolCard]) -> Option<Pos2> {
                        match s {
                            Shape::Text(ts) => {
                                let txt = ts.galley.text();
                                if pool
                                    .iter()
                                    .any(|c| !c.is_spell && c.tier == 1 && c.name == txt)
                                {
                                    Some(ts.pos + ts.galley.size() * 0.5)
                                } else {
                                    None
                                }
                            }
                            Shape::Vec(v) => v.iter().find_map(|inner| walk(inner, pool)),
                            _ => None,
                        }
                    }
                    walk(&cs.shape, &pool)
                })
                .expect("expected a Tier 1 minion row rendered in gallery");

            let mut move_in = egui::RawInput {
                screen_rect: Some(screen),
                time: Some(0.2),
                ..Default::default()
            };
            move_in
                .events
                .push(egui::Event::PointerMoved(first_row_pos));
            let _ = render_gallery(move_in);

            let mut press = egui::RawInput {
                screen_rect: Some(screen),
                time: Some(0.3),
                ..Default::default()
            };
            press.events.push(egui::Event::PointerMoved(first_row_pos));
            press.events.push(egui::Event::PointerButton {
                pos: first_row_pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            });
            let _ = render_gallery(press);

            let drag_pos = first_row_pos + Vec2::new(-30.0, 0.0);
            let mut drag = egui::RawInput {
                screen_rect: Some(screen),
                time: Some(0.4),
                ..Default::default()
            };
            drag.events.push(egui::Event::PointerMoved(drag_pos));
            let _ = render_gallery(drag);
            assert!(
                egui::DragAndDrop::payload::<GalleryDragPayload>(&ctx).is_some(),
                "dragging an interactive gallery row at {first_row_pos:?} must set GalleryDragPayload"
            );
        }
    }

    #[test]
    fn solo_library_hides_duos_only_cards_and_duos_library_includes_them() {
        let pool = load_bg36_pool();
        let mut rail = RightRailState::live_default();
        rail.selected_tier = None;

        let solo = rail.filter_pool(&pool, 7, &[], false, false);
        assert!(
            !solo.is_empty(),
            "Solo Library should contain standard pool cards"
        );
        for duos_id in ["BGDUO_100", "BGDUO_104", "BG31_242"] {
            assert!(
                !solo.iter().any(|c| c.id == duos_id),
                "Duos-only card {duos_id} must be excluded from Solo Library"
            );
        }

        let duos = rail.filter_pool(&pool, 7, &[], false, true);
        for duos_id in ["BGDUO_100", "BGDUO_104"] {
            assert!(
                duos.iter().any(|c| c.id == duos_id),
                "Duos-only minion {duos_id} should appear in Duos Library"
            );
        }

        rail.selected_type = Some(CardTypeFilter::Spells);
        let solo_spells = rail.filter_pool(&pool, 7, &[], false, false);
        assert!(
            !solo_spells.iter().any(|c| c.id == "BG31_242"),
            "Duos-only spell BG31_242 must be excluded from Solo Library"
        );
        let duos_spells = rail.filter_pool(&pool, 7, &[], false, true);
        assert!(
            duos_spells.iter().any(|c| c.id == "BG31_242"),
            "Duos-only spell BG31_242 should appear in Duos Library"
        );
    }

    #[test]
    fn unexpanded_viewport_height_skips_dock_and_keeps_header_at_origin() {
        let ctx = egui::Context::default();
        super::super::style::install_overlay_theme(&ctx);
        let pool = load_bg36_pool();
        let state_sample = OverlayState::sample_bg36_lobby();
        let mut assets = OverlayAssets::new(ctx.clone());
        let mut rail = RightRailState::live_default();
        rail.collapsed = false;
        let full_game_rect =
            Rect::from_min_size(Pos2::new(-1700.0, 0.0), Vec2::new(1920.0, 1080.0));
        let tiny_viewport = Rect::from_min_size(Pos2::ZERO, Vec2::new(LIVE_RAIL_W, LIVE_STRIP_H));

        let mut run_tiny = |r: &mut RightRailState| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(tiny_viewport),
                    ..Default::default()
                },
                |c| {
                    let mut hits = OverlayHitRegions::new();
                    r.show_with_opacity(
                        c,
                        full_game_rect,
                        &state_sample,
                        &pool,
                        &mut assets,
                        1.0,
                        &mut hits,
                    );
                    assert_eq!(hits.iter().count(), 1);
                    let header = hits.iter().next().unwrap();
                    assert_eq!(*header, tiny_viewport);
                },
            )
        };
        let _ = run_tiny(&mut rail);
        let out = run_tiny(&mut rail);
        fn collect_texts_y(shape: &Shape, out: &mut Vec<(String, f32)>) {
            match shape {
                Shape::Text(ts) => {
                    out.push((ts.galley.text().to_owned(), ts.pos.y));
                }
                Shape::Vec(v) => v.iter().for_each(|s| collect_texts_y(s, out)),
                _ => {}
            }
        }
        let mut texts = Vec::new();
        for cs in &out.shapes {
            collect_texts_y(&cs.shape, &mut texts);
        }
        assert!(
            texts
                .iter()
                .any(|(t, y)| t == "1" && *y >= 0.0 && *y < LIVE_STRIP_H),
            "Tier strip must remain visible at y=0..34, got {texts:?}"
        );
        assert!(
            texts.iter().all(|(_, y)| *y < LIVE_STRIP_H),
            "tiny unexpanded viewport must not render card list below strip: {texts:?}"
        );
    }

    #[test]
    fn filter_button_reveals_on_proximity_and_stays_lit_when_filter_active() {
        let game_rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(1920.0, 1080.0));
        let mut rail = RightRailState::live_default();

        // 1. Far cursor -> no reveal, no popover viewport needed.
        let t_idle = rail.update_filter_reveal(None, game_rect, Some(Pos2::new(400.0, 500.0)));
        assert_eq!(t_idle, 0.0);
        assert!(!rail.needs_popover_viewport());

        // 2. Cursor enters proximity zone near top-right strip -> begins revealing & requests viewport.
        let near_pos = RightRailState::rail_proximity_rect(game_rect).center();
        let t_near = rail.update_filter_reveal(None, game_rect, Some(near_pos));
        assert!(t_near > 0.0);
        assert!(rail.needs_popover_viewport());

        // 3. Active filter keeps the button revealed & viewport alive even with cursor elsewhere.
        rail.selected_type = Some(CardTypeFilter::Dragons);
        rail.filter_reveal_t = 0.5;
        let t_filtered = rail.update_filter_reveal(None, game_rect, Some(Pos2::new(300.0, 400.0)));
        assert!(t_filtered > 0.5);
        assert!(rail.needs_popover_viewport());
    }

    #[test]
    fn filter_button_re_reveals_cleanly_across_multiple_hover_cycles() {
        let game_rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(1920.0, 1080.0));
        let near_pos = RightRailState::rail_proximity_rect(game_rect).center();
        let far_pos = Pos2::new(400.0, 500.0);
        let mut rail = RightRailState::live_default();

        for cycle in 0..5 {
            assert!(
                rail.wants_popover_viewport(game_rect, Some(near_pos)),
                "cycle {cycle}: pointer inside proximity zone must request popover viewport"
            );
            for _ in 0..12 {
                rail.filter_anim_last = Some(Instant::now() - Duration::from_millis(20));
                let _ = rail.update_filter_reveal(None, game_rect, Some(near_pos));
            }
            assert_eq!(
                rail.filter_reveal_t, 1.0,
                "cycle {cycle}: should reach full reveal"
            );

            // Leave and let the 120ms grace expire, then retract fully to 0.0
            let _ = rail.update_filter_reveal(None, game_rect, Some(far_pos));
            assert!(rail.filter_leave_at.is_some());
            rail.filter_leave_at = Some(Instant::now() - Duration::from_millis(200));
            for _ in 0..12 {
                rail.filter_anim_last = Some(Instant::now() - Duration::from_millis(20));
                let _ = rail.update_filter_reveal(None, game_rect, Some(far_pos));
            }
            assert_eq!(
                rail.filter_reveal_t, 0.0,
                "cycle {cycle}: should retract to 0.0"
            );
            assert!(rail.filter_leave_at.is_none());
            assert!(
                !rail.wants_popover_viewport(game_rect, Some(far_pos)),
                "cycle {cycle}: settled hidden state should release popover viewport"
            );
        }
    }

    #[test]
    fn narrow_viewport_defers_inline_popover_until_expanded_and_filters_drakkari() {
        let ctx = egui::Context::default();
        super::super::style::install_overlay_theme(&ctx);
        let pool = load_bg36_pool();
        let state_sample = OverlayState::sample_bg36_lobby();
        let mut assets = OverlayAssets::new(ctx.clone());
        let mut rail = RightRailState::live_default();
        rail.collapsed = false;
        rail.filter_open = true;
        rail.selected_tier = None;
        rail.selected_mechanic = Some("End Of Turn");

        assert!(
            rail.filter_pool(&pool, 7, &[], false, false)
                .iter()
                .any(|c| c.id == "BG26_ICC_901"),
            "Drakkari Enchanter must match End Of Turn filter"
        );

        rail.defer_popovers = true;
        let full_game_rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(1920.0, 1080.0));
        let rail_local_game = full_game_rect.translate(-Vec2::new(1920.0 - 256.0, 0.0));
        let mut run_rail = |r: &mut RightRailState| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(256.0, 600.0))),
                    ..Default::default()
                },
                |c| {
                    let mut hits = OverlayHitRegions::new();
                    let mut paints = OverlayHitRegions::new();
                    r.show_with_regions_and_opacity_and_cursor(
                        c,
                        rail_local_game,
                        &state_sample,
                        &pool,
                        &mut assets,
                        1.0,
                        None,
                        &mut hits,
                        &mut paints,
                    );
                },
            )
        };

        // Fixed 256px rail keeps the [⧨] wing but suppresses inline popovers when deferred.
        let _ = run_rail(&mut rail);
        let rail_out = run_rail(&mut rail);
        assert!(
            !rail_out
                .shapes
                .iter()
                .any(|cs| matches!(&cs.shape, Shape::Text(ts) if ts.galley.text() == "CARD TYPES")),
            "rail viewport must defer filter popover when defer_popovers is true"
        );

        // Separate 198x624 deferred popover viewport renders CARD TYPES and all 11 mechanics cleanly.
        let pop_local_game = full_game_rect.translate(-Vec2::new(1920.0 - 220.0 - 198.0, 36.0));
        let run_popover = |r: &mut RightRailState| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(198.0, 624.0))),
                    ..Default::default()
                },
                |c| {
                    let _ = r.show_deferred_popover(
                        c,
                        pop_local_game,
                        &state_sample,
                        &assets,
                        0.0,
                        1.0,
                    );
                },
            )
        };
        let _ = run_popover(&mut rail);
        let pop_out = run_popover(&mut rail);
        assert!(
            pop_out
                .shapes
                .iter()
                .any(|cs| matches!(&cs.shape, Shape::Text(ts) if ts.galley.text() == "CARD TYPES")),
            "deferred popover viewport should render CARD TYPES cleanly"
        );
        let activate_shape = pop_out
            .shapes
            .iter()
            .find(|cs| matches!(&cs.shape, Shape::Text(ts) if ts.galley.text() == "Activate"))
            .expect("deferred popover viewport should render bottom Activate mechanic");
        assert!(
            activate_shape.shape.visual_bounding_rect().bottom() <= 624.0,
            "Activate mechanic should not be clipped by popover viewport bottom"
        );
    }

    #[test]
    fn deselecting_filter_collapses_library_like_tier_badge_toggle() {
        let ctx = egui::Context::default();
        super::super::style::install_overlay_theme(&ctx);
        let state_sample = OverlayState::sample_bg36_lobby();
        let assets = OverlayAssets::new(ctx.clone());
        let mut rail = RightRailState::live_default();
        rail.filter_open = true;
        assert!(rail.collapsed);

        let full_game_rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(1920.0, 1080.0));
        let pop_local_game = full_game_rect.translate(-Vec2::new(1920.0 - 220.0 - 198.0, 36.0));
        let run_popover = |r: &mut RightRailState, events: Vec<egui::Event>| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(198.0, 624.0))),
                    events,
                    ..Default::default()
                },
                |c| {
                    let _ = r.show_deferred_popover(
                        c,
                        pop_local_game,
                        &state_sample,
                        &assets,
                        0.0,
                        1.0,
                    );
                },
            )
        };

        let _ = run_popover(&mut rail, vec![]);
        let out = run_popover(&mut rail, vec![]);
        let btn_center = out
            .shapes
            .iter()
            .find_map(|cs| match &cs.shape {
                Shape::Text(ts) if ts.galley.text() == "Battlecry" => {
                    Some(cs.shape.visual_bounding_rect().center())
                }
                _ => None,
            })
            .expect("Battlecry mechanic filter button should render");

        let click = |r: &mut RightRailState| {
            let _ = run_popover(
                r,
                vec![
                    egui::Event::PointerMoved(btn_center),
                    egui::Event::PointerButton {
                        pos: btn_center,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
            let _ = run_popover(
                r,
                vec![
                    egui::Event::PointerMoved(btn_center),
                    egui::Event::PointerButton {
                        pos: btn_center,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        };

        click(&mut rail);
        assert_eq!(rail.selected_mechanic, Some("Battlecry"));
        assert!(!rail.collapsed);

        click(&mut rail);
        assert_eq!(rail.selected_mechanic, None);
        assert!(
            rail.collapsed,
            "second click on active filter must collapse library like clicking active tier badge"
        );
    }
}
