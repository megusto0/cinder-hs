pub mod assets;
pub mod counters;
pub mod hit_regions;
pub mod leaderboard;
pub mod odds_bar;
pub mod pool;
pub mod right_rail;
pub mod style;

use assets::OverlayAssets;
use eframe::egui::{Context, Pos2, Rect};
use hit_regions::OverlayHitRegions;
use pool::{OverlayState, PoolCard, load_bg36_pool};
use right_rail::RightRailState;

/// Reusable HDT-style Battlegrounds in-game overlay.
/// Renders all translucent overlay panels onto `game_rect` and returns the exact
/// interactive `OverlayHitRegions` for Win32 `WS_EX_TRANSPARENT` click-through control.
pub struct HdtOverlay {
    pub assets: OverlayAssets,
    pub pool: Vec<PoolCard>,
    pub right_rail: RightRailState,
}

impl HdtOverlay {
    pub fn new(ctx: Context) -> Self {
        style::install_overlay_theme(&ctx);
        Self {
            assets: OverlayAssets::new(ctx),
            pool: load_bg36_pool(),
            right_rail: RightRailState::default(),
        }
    }

    pub fn show(
        &mut self,
        ctx: &Context,
        game_rect: Rect,
        state: &OverlayState,
    ) -> OverlayHitRegions {
        self.show_with_options(ctx, game_rect, state, None, 1.0, false)
    }

    #[allow(dead_code)]
    pub fn show_with_options(
        &mut self,
        ctx: &Context,
        game_rect: Rect,
        state: &OverlayState,
        external_cursor: Option<Pos2>,
        opacity: f32,
        compact: bool,
    ) -> OverlayHitRegions {
        self.assets.poll(ctx);
        let mut hit_regions = OverlayHitRegions::new();

        // 1. Top-Center Slot: Swap between Opponent Hover panel (when hovering any left-edge
        //    leaderboard hero slot — 100% click-through) and the Combat Odds Bar.
        if let Some(opp) = leaderboard::hovered_opponent(ctx, game_rect, state, external_cursor) {
            let _ =
                leaderboard::show_top_center_opponent_panel(ctx, game_rect, opp, &mut self.assets);
        } else {
            odds_bar::show_odds_bar_with_style(
                ctx,
                game_rect,
                state.phase,
                state.turn,
                state.odds,
                &state.partial_details,
                external_cursor,
                opacity,
                compact,
                &mut hit_regions,
            );
        }
        let _ =
            odds_bar::show_turn_counter(ctx, game_rect, state.phase, state.turn, opacity, compact);
        let _ = leaderboard::show_last_opponent_dot(ctx, game_rect, state, opacity);

        // 2. Right-Edge Minion Pool / Almanac Browser Rail + Filter Popover + Dual Card Hover
        self.right_rail.show(
            ctx,
            game_rect,
            state,
            &self.pool,
            &mut self.assets,
            &mut hit_regions,
        );

        // 3. Live Battlegrounds Counters (100% click-through pill badges)
        let right_rail_left = if self.right_rail.collapsed {
            game_rect.right()
        } else {
            game_rect.right() - 220.0
        };
        let _ = counters::show_bg_counters(
            ctx,
            game_rect,
            state.phase,
            &state.counters,
            state.choice_open,
            &mut self.assets,
            external_cursor,
            opacity,
            compact,
            right_rail_left,
        );

        hit_regions
    }
}
