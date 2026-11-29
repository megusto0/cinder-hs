use super::{
    analytics::AnalyticsView,
    assets::SharedAssets,
    config::{CinderConfig, CliOptions, ThemeMode},
    matches::MatchesView,
    models::{
        AuditJob, BackfillStatus, HistoryStore, LiveSimPayload, LogStatus, MatchRecord,
        MatchSummaryEntry, SimJob, SimOutput, StorageReply, StorageReq, demo_matches,
    },
    settings::SettingsView,
    simulator::SimulatorView,
    theme::{
        PAGE_PAD_X, Palette, TITLEBAR_HEIGHT, TYPE_BODY, TYPE_BRAND, TYPE_EYEBROW,
        WindowCaptionBtn, apply_theme, apply_visuals, hairline_action, mono, nav_link,
        paint_cinder_logo, sans, sans_bold, text_action, window_caption_button,
    },
    updater::{
        RELEASES_PAGE_URL, UpdateEvent, UpdateState, open_url_in_browser, spawn_install_update,
        spawn_manual_check, spawn_startup_check,
    },
    workers::{
        ClientRect, SharedRuntime, centered_16_9, overlay_hud_viewport_id,
        overlay_popover_viewport_id, overlay_rail_viewport_id, overlay_viewport_id,
        spawn_log_tailer, spawn_post_match_worker, spawn_sim_worker, spawn_storage_worker,
        spawn_window_tracker,
    },
};
use crate::hdt_overlay::{
    assets::{
        is_overlay_viewport_registered, request_repaint_registered_overlay,
        request_repaint_registered_overlays, set_registered_overlay_viewports,
        set_root_companion_visible,
    },
    counters::show_bg_counters,
    hit_regions::OverlayHitRegions,
    leaderboard::{
        hovered_opponent, opponent_panel_layout, show_top_center_opponent_panel_with_painter,
    },
    odds_bar::show_odds_bar_with_style,
    pool::{
        CombatBarPhase, OverlayPhase, OverlayState, PoolCard, build_pool_from_cards, load_bg36_pool,
    },
    right_rail::{LIVE_FILTER_WING_W, LIVE_RAIL_W, LIVE_STRIP_H, RightRailState},
};
#[cfg(windows)]
use crate::windows::{
    TrayAction, TrayHandle, apply_dwm_dark_mode, is_overlay_window_visible, is_window_visible,
    post_window_close, raise_overlay_window_topmost, set_launch_with_windows,
    set_window_cloaked_by_title, set_window_tray_hidden, show_and_focus_window,
    sync_transparent_overlay_window,
};
use bg_card_db::Card;
use eframe::egui::{
    self, CornerRadius, CursorIcon, Id, Order, Pos2, Rect, ResizeDirection, Sense, Stroke,
    StrokeKind, Vec2, ViewportBuilder, ViewportCommand,
};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, Sender, channel},
    },
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tab {
    Analytics,
    Matches,
    Settings,
}

impl Tab {
    const ALL: [Self; 3] = [Self::Analytics, Self::Matches, Self::Settings];

    fn label(self) -> &'static str {
        match self {
            Self::Analytics => crate::i18n::t("Analytics", "Аналитика"),
            Self::Matches => crate::i18n::t("Matches", "Матчи"),
            Self::Settings => crate::i18n::t("Settings", "Настройки"),
        }
    }
}

#[derive(Default)]
struct ElementWindowState {
    last_visible: Option<bool>,
    last_client: Option<ClientRect>,
    stale_size_frames: u8,
    is_cloaked: bool,
    uncloak_countdown: u8,
}

impl ElementWindowState {
    fn new(is_cloaked: bool) -> Self {
        Self {
            last_visible: None,
            last_client: None,
            stale_size_frames: 0,
            is_cloaked,
            uncloak_countdown: 0,
        }
    }
}

struct OverlayUiState {
    pool: Arc<Vec<PoolCard>>,
    right_rail: RightRailState,
    hud_win: ElementWindowState,
    rail_win: ElementWindowState,
    popover_win: ElementWindowState,
    last_visible: Option<bool>,
    last_passthrough: Option<bool>,
    last_lobby_seq: u64,
    last_close_popover_seq: u64,
    demo_state: OverlayState,
}

fn client_logical_bounds(client: ClientRect, pixels_per_point: f32) -> (Pos2, Vec2) {
    let ppp = pixels_per_point.max(0.5);
    (
        Pos2::new(client.left as f32 / ppp, client.top as f32 / ppp),
        Vec2::new(client.width as f32 / ppp, client.height as f32 / ppp),
    )
}

fn overlay_logical_size_settled(
    client: ClientRect,
    content_size: Vec2,
    pixels_per_point: f32,
) -> bool {
    let (_, expected) = client_logical_bounds(client, pixels_per_point);
    (content_size.x - expected.x).abs() <= 4.0 && (content_size.y - expected.y).abs() <= 4.0
}

fn subrect_to_physical_client(
    logical_rect: Rect,
    parent: ClientRect,
    pixels_per_point: f32,
) -> Option<ClientRect> {
    let ppp = pixels_per_point.max(0.5);
    let max_w = parent.width.max(0);
    let max_h = parent.height.max(0);
    if max_w <= 0 || max_h <= 0 {
        return None;
    }
    let x0 = (logical_rect.left() * ppp).floor().clamp(0.0, max_w as f32) as i32;
    let y0 = (logical_rect.top() * ppp).floor().clamp(0.0, max_h as f32) as i32;
    let x1 = (logical_rect.right() * ppp).ceil().clamp(0.0, max_w as f32) as i32;
    let y1 = (logical_rect.bottom() * ppp)
        .ceil()
        .clamp(0.0, max_h as f32) as i32;
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    Some(ClientRect {
        left: parent.left + x0,
        top: parent.top + y0,
        width: x1 - x0,
        height: y1 - y0,
        dpi: parent.dpi,
    })
}

fn compute_top_window_rect(
    game_rect: Rect,
    state: &OverlayState,
    has_hovered_opp: bool,
    compact: bool,
    pinned: bool,
) -> Option<Rect> {
    let hud_rect = if has_hovered_opp
        && !matches!(
            state.phase,
            OverlayPhase::HeroSelect | OverlayPhase::GameOver
        ) {
        let layout = opponent_panel_layout(game_rect);
        let total_w = (layout.total_w + 16.0).min(game_rect.width());
        let total_h = (layout.total_h + 12.0).min(game_rect.height());
        Some(Rect::from_min_size(
            Pos2::new(
                (game_rect.center().x - total_w * 0.5).round(),
                game_rect.top(),
            ),
            Vec2::new(total_w, total_h),
        ))
    } else if state.phase == OverlayPhase::GameOver {
        None
    } else if state.odds.bar_phase == CombatBarPhase::Waiting {
        let w = (if compact { 184.0_f32 } else { 220.0_f32 }).min(game_rect.width());
        let h = (if compact { 28.0_f32 } else { 32.0_f32 }).min(game_rect.height());
        Some(Rect::from_min_size(
            Pos2::new((game_rect.center().x - w * 0.5).round(), game_rect.top()),
            Vec2::new(w, h),
        ))
    } else {
        let show_bar = matches!(
            (state.phase, state.odds.bar_phase),
            (OverlayPhase::Combat, CombatBarPhase::CurrentCombat)
                | (
                    OverlayPhase::Recruit,
                    CombatBarPhase::PreviousCombat | CombatBarPhase::CurrentCombat,
                )
        );
        if show_bar {
            let w = (if compact { 460.0_f32 } else { 560.0_f32 }).min(game_rect.width());
            let h = 148.0_f32.min(game_rect.height());
            Some(Rect::from_min_size(
                Pos2::new((game_rect.center().x - w * 0.5).round(), game_rect.top()),
                Vec2::new(w, h),
            ))
        } else {
            None
        }
    };

    if pinned {
        let pin_rect = Rect::from_min_size(
            Pos2::new(game_rect.left() + 8.0, game_rect.top() + 8.0),
            Vec2::new(280.0, 40.0),
        );
        Some(match hud_rect {
            Some(r) => r.union(pin_rect),
            None => pin_rect,
        })
    } else {
        hud_rect
    }
}

fn compute_rail_window_rect(game_rect: Rect, rail_w: f32, strip_h: f32, collapsed: bool) -> Rect {
    let dock_bottom = game_rect.top() + strip_h + 8.0;
    let max_bottom = (game_rect.bottom() - 36.0)
        .max(dock_bottom + 80.0)
        .min(game_rect.bottom());
    let base_w = (rail_w + LIVE_FILTER_WING_W).min(game_rect.width());
    let left = (game_rect.right() - base_w).max(game_rect.left());
    if collapsed {
        return Rect::from_min_size(
            Pos2::new(left, game_rect.top()),
            Vec2::new(base_w, strip_h.min(game_rect.height())),
        );
    }
    Rect::from_min_max(
        Pos2::new(left, game_rect.top()),
        Pos2::new(game_rect.right(), max_bottom),
    )
}

fn compute_popover_window_rect(game_rect: Rect, rail_w: f32, strip_h: f32) -> Option<Rect> {
    let pop_w = 198.0_f32.min((game_rect.width() - rail_w).max(0.0));
    let right = (game_rect.right() - rail_w).max(game_rect.left());
    let left = (right - pop_w).max(game_rect.left());
    let top = (game_rect.top() + strip_h + 2.0).min(game_rect.bottom());
    let bottom = (game_rect.top() + 560.0_f32).min(game_rect.bottom());
    (right > left && bottom > top)
        .then(|| Rect::from_min_max(Pos2::new(left, top), Pos2::new(right, bottom)))
}

fn compute_hud_window_rect(
    game_rect: Rect,
    state: &OverlayState,
    has_hovered_opp: bool,
    compact: bool,
    pinned: bool,
    right_rail_left: f32,
    preview_active: bool,
) -> Option<Rect> {
    let has_content = preview_active
        || compute_top_window_rect(game_rect, state, has_hovered_opp, compact, pinned).is_some()
        || compute_counters_window_rect(game_rect, state, right_rail_left, compact).is_some();
    has_content.then_some(game_rect)
}

fn compute_counters_window_rect(
    game_rect: Rect,
    state: &OverlayState,
    right_rail_left: f32,
    compact: bool,
) -> Option<Rect> {
    if state.counters.is_empty()
        || matches!(
            state.phase,
            OverlayPhase::HeroSelect | OverlayPhase::GameOver
        )
    {
        return None;
    }
    let origin_x = (game_rect.left() + game_rect.width() * 0.633).round();
    let origin_y = (game_rect.top() + game_rect.height() * 0.684).round();
    let max_w =
        (right_rail_left - 12.0 - origin_x).clamp(160.0, (game_rect.width() * 0.25).max(240.0));
    let pill_h = if compact { 26.0_f32 } else { 32.0_f32 };
    let rows = (state.counters.len() as f32 / 2.0).ceil().clamp(1.0, 4.0);
    let pills_h = rows * (pill_h + 6.0) + 8.0;
    let tip_headroom = 56.0_f32;
    let top = (origin_y - tip_headroom).max(game_rect.top());
    let right = (origin_x + max_w + 48.0).min(game_rect.right());
    let bottom = (origin_y + pills_h).min(game_rect.bottom());
    if right <= origin_x || bottom <= top {
        return None;
    }
    Some(Rect::from_min_max(
        Pos2::new(origin_x, top),
        Pos2::new(right, bottom),
    ))
}

type LoadedCatalogBundle = (
    Arc<Vec<Card>>,
    Arc<HashMap<String, String>>,
    Arc<Vec<PoolCard>>,
);

pub struct CinderApp {
    tab: Tab,
    config: CinderConfig,
    cli: CliOptions,
    shared: Arc<SharedRuntime>,
    assets: Arc<Mutex<SharedAssets>>,
    pool: Arc<Vec<PoolCard>>,
    overlay_ui: Arc<Mutex<OverlayUiState>>,
    history: HistoryStore,
    history_loading: bool,
    storage_tx: Option<Sender<StorageReq>>,
    storage_rx: Option<Receiver<StorageReply>>,
    pending_detail_ids: HashSet<i64>,
    migration_progress: Option<(u64, u64, bool)>,
    cards_rx: Option<Receiver<LoadedCatalogBundle>>,
    force_re_enrich: bool,
    cached_live_rev: u64,
    cached_hs_running: bool,
    cached_log_status: LogStatus,
    cached_live_record: Option<MatchRecord>,
    cached_live_summary: Option<MatchSummaryEntry>,
    cached_live_sim: Option<Arc<LiveSimPayload>>,
    analytics: AnalyticsView,
    matches: MatchesView,
    simulator: SimulatorView,
    settings: SettingsView,
    backfill_status: HashMap<String, BackfillStatus>,
    pending_round_odds: HashSet<(String, u32)>,
    sim_tx: Sender<SimJob>,
    sim_rx: Receiver<SimOutput>,
    audit_tx: Sender<AuditJob>,
    audited_queued: HashSet<i64>,
    sim_idle_until: Option<Instant>,
    config_dirty_at: Option<Instant>,
    dwm_synced: Option<ThemeMode>,
    companion_visible: bool,
    last_companion_seq: u64,
    last_root_overlay_visible: Option<bool>,
    last_root_hud_visible: Option<bool>,
    last_root_rail_visible: Option<bool>,
    last_root_popover_visible: Option<bool>,
    live_overlays_active: bool,
    was_companion_hidden: bool,
    quit_requested: Arc<AtomicBool>,
    logo_tex: Option<egui::TextureHandle>,
    demo_warmed: bool,
    update_state: UpdateState,
    update_tx: Sender<UpdateEvent>,
    update_rx: Receiver<UpdateEvent>,
    #[cfg(windows)]
    root_hwnd: isize,
    #[cfg(windows)]
    tray: Option<TrayHandle>,
    #[cfg(windows)]
    tray_rx: Option<Receiver<TrayAction>>,
    #[cfg(windows)]
    tray_attempted: bool,
    #[cfg(windows)]
    last_tray_tip: String,
}

impl CinderApp {
    pub fn new(ctx: egui::Context, cli: CliOptions) -> Self {
        let mut config = CinderConfig::load();
        if let Some(ref logs) = cli.logs_dir {
            config.hs_logs_dir = logs.to_string_lossy().into_owned();
        }
        if let Some(lang) = cli.language {
            config.language = lang;
        }
        crate::i18n::set_lang(config.language);
        apply_theme(&ctx, config.theme);

        let cards = Arc::new(Vec::new());
        let card_texts = Arc::new(HashMap::new());
        let db_path = cli
            .db_path
            .clone()
            .unwrap_or_else(CinderConfig::default_db_path);
        let shared = Arc::new(SharedRuntime::new(
            &config,
            db_path.clone(),
            Arc::clone(&cards),
        ));
        let cached_log_status = shared.live.read().unwrap().log_status;
        let assets = Arc::new(Mutex::new(SharedAssets::new(
            ctx.clone(),
            Arc::clone(&cards),
            Arc::clone(&card_texts),
        )));

        let pool = Arc::new(Vec::new());
        let cards_rx = Some(spawn_cards_loader_thread(&ctx, &cli, config.language));
        let right_rail = if cli.demo {
            RightRailState::default()
        } else {
            let mut r = RightRailState::live_default();
            r.defer_hover_preview = true;
            r.defer_popovers = true;
            r
        };
        let overlay_ui = Arc::new(Mutex::new(OverlayUiState {
            pool: Arc::clone(&pool),
            right_rail,
            hud_win: ElementWindowState::new(!cli.demo),
            rail_win: ElementWindowState::new(!cli.demo),
            popover_win: ElementWindowState::new(!cli.demo),
            last_visible: None,
            last_passthrough: None,
            last_lobby_seq: 0,
            last_close_popover_seq: 0,
            demo_state: OverlayState::sample_bg36_lobby(),
        }));

        let (sim_tx, sim_job_rx) = channel::<SimJob>();
        let (sim_out_tx, sim_rx) = channel::<SimOutput>();
        let (audit_tx, audit_rx) = channel::<AuditJob>();
        spawn_post_match_worker(
            ctx.clone(),
            Arc::clone(&shared),
            audit_rx,
            sim_out_tx.clone(),
        );
        spawn_sim_worker(ctx.clone(), Arc::clone(&shared), sim_job_rx, sim_out_tx);

        let simulator = SimulatorView::default();
        let mut history_loading = false;
        let mut storage_tx_opt = None;
        let mut storage_rx_opt = None;
        let mut history = HistoryStore::default();
        if cli.demo {
            let demo = demo_matches();
            history.set_demo(&demo, &cards);
        } else {
            let (st_tx, st_rx_worker) = channel::<StorageReq>();
            let (reply_tx, st_rx) = channel::<StorageReply>();
            shared.set_storage_tx(st_tx.clone());
            spawn_storage_worker(ctx.clone(), Arc::clone(&shared), st_rx_worker, reply_tx);
            let _ = st_tx.send(StorageReq::LoadHistory);
            history_loading = true;
            storage_tx_opt = Some(st_tx);
            storage_rx_opt = Some(st_rx);
            spawn_log_tailer(
                ctx.clone(),
                Arc::clone(&shared),
                sim_tx.clone(),
                audit_tx.clone(),
            );
            spawn_window_tracker(ctx.clone(), Arc::clone(&shared));
        }
        let quit_requested = Arc::new(AtomicBool::new(false));
        let (update_tx, update_rx) = channel::<UpdateEvent>();
        if !cli.demo {
            spawn_startup_check(ctx.clone(), Arc::clone(&quit_requested), update_tx.clone());
        }

        Self {
            tab: Tab::Analytics,
            config,
            cli,
            shared,
            assets,
            pool,
            overlay_ui,
            history,
            history_loading,
            storage_tx: storage_tx_opt,
            storage_rx: storage_rx_opt,
            pending_detail_ids: HashSet::new(),
            migration_progress: None,
            cards_rx,
            force_re_enrich: false,
            cached_live_rev: 0,
            cached_hs_running: false,
            cached_log_status,
            cached_live_record: None,
            cached_live_summary: None,
            cached_live_sim: None,
            analytics: AnalyticsView::default(),
            matches: MatchesView::default(),
            simulator,
            settings: SettingsView::default(),
            backfill_status: HashMap::new(),
            pending_round_odds: HashSet::new(),
            sim_tx,
            sim_rx,
            audit_tx,
            audited_queued: HashSet::new(),
            sim_idle_until: None,
            config_dirty_at: None,
            dwm_synced: None,
            companion_visible: true,
            last_companion_seq: 0,
            last_root_overlay_visible: None,
            last_root_hud_visible: None,
            last_root_rail_visible: None,
            last_root_popover_visible: None,
            live_overlays_active: false,
            was_companion_hidden: false,
            quit_requested,
            logo_tex: None,
            demo_warmed: false,
            update_state: UpdateState::Idle,
            update_tx,
            update_rx,
            #[cfg(windows)]
            root_hwnd: 0,
            #[cfg(windows)]
            tray: None,
            #[cfg(windows)]
            tray_rx: None,
            #[cfg(windows)]
            tray_attempted: false,
            #[cfg(windows)]
            last_tray_tip: String::new(),
        }
    }

    fn sync_window_integrations(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        #[cfg(windows)]
        let hwnd = win32_hwnd(frame);
        #[cfg(not(windows))]
        let hwnd: Option<isize> = None;

        if self.dwm_synced != Some(self.config.theme) {
            let sys = match self.config.theme {
                ThemeMode::Dark => egui::SystemTheme::Dark,
                ThemeMode::Light => egui::SystemTheme::Light,
            };
            ctx.send_viewport_cmd(ViewportCommand::SetTheme(sys));
            #[cfg(windows)]
            if let Some(hwnd) = hwnd {
                apply_dwm_dark_mode(hwnd, self.config.theme == ThemeMode::Dark);
                self.dwm_synced = Some(self.config.theme);
            }
            #[cfg(not(windows))]
            {
                let _ = frame;
                self.dwm_synced = Some(self.config.theme);
            }
        }
        #[cfg(windows)]
        if let Some(root_hwnd) = hwnd {
            self.root_hwnd = root_hwnd;
            self.shared.root_hwnd.store(root_hwnd, Ordering::Release);
            if !self.tray_attempted {
                self.tray_attempted = true;
                let wake_ctx = ctx.clone();
                let quit_flag = Arc::clone(&self.quit_requested);
                let shared_for_tray = Arc::clone(&self.shared);
                if let Ok((handle, rx)) = TrayHandle::create_interactive(
                    1,
                    "cinder",
                    super::theme::CINDER_LOGO_32_PNG,
                    move |action| match action {
                        TrayAction::Quit => {
                            quit_flag.store(true, Ordering::Release);
                            shared_for_tray.shutdown.store(true, Ordering::Release);
                            post_window_close(root_hwnd);
                            wake_ctx.request_repaint_of(egui::ViewportId::ROOT);
                        }
                        TrayAction::Restore => {
                            show_and_focus_window(root_hwnd);
                            wake_ctx.request_repaint_of(egui::ViewportId::ROOT);
                        }
                        TrayAction::ToggleCompanion => {
                            if !is_window_visible(root_hwnd) {
                                show_and_focus_window(root_hwnd);
                            }
                            wake_ctx.request_repaint_of(egui::ViewportId::ROOT);
                        }
                        TrayAction::ToggleOverlay => {
                            wake_ctx.request_repaint_of(egui::ViewportId::ROOT);
                            request_repaint_registered_overlays(&wake_ctx);
                        }
                    },
                ) {
                    self.tray = Some(handle);
                    self.tray_rx = Some(rx);
                    self.last_tray_tip = "cinder".to_owned();
                }
            }
        }
    }

    fn render_overlay_viewport(&mut self, ctx: &egui::Context) {
        if self.cli.demo {
            self.render_demo_overlay_viewport(ctx);
        } else {
            self.render_live_overlay_viewports(ctx);
        }
    }

    fn render_demo_overlay_viewport(&mut self, ctx: &egui::Context) {
        let overlay_enabled = self.config.overlay_enabled;
        let opacity = f32::from(self.config.overlay_opacity_pct) / 100.0;
        let compact = self.config.overlay_compact;
        let assets = Arc::clone(&self.assets);
        let overlay_ui = Arc::clone(&self.overlay_ui);

        if self.last_root_overlay_visible != Some(overlay_enabled) {
            let had_prev = self.last_root_overlay_visible.is_some();
            self.last_root_overlay_visible = Some(overlay_enabled);
            if had_prev {
                ctx.send_viewport_cmd_to(
                    overlay_viewport_id(),
                    ViewportCommand::Visible(overlay_enabled),
                );
            }
        }

        let builder = ViewportBuilder::default()
            .with_title("cinder-overlay")
            .with_decorations(false)
            .with_transparent(true)
            .with_taskbar(false)
            .with_window_level(egui::WindowLevel::AlwaysOnTop)
            .with_mouse_passthrough(false)
            .with_visible(overlay_enabled)
            .with_active(false)
            .with_inner_size([1280.0, 720.0]);

        ctx.show_viewport_deferred(overlay_viewport_id(), builder, move |ov_ctx, class| {
            if class == egui::ViewportClass::Embedded {
                return;
            }
            let mut ui_st = overlay_ui.lock().unwrap();
            {
                let mut shared_assets = assets.lock().unwrap();
                shared_assets.poll(ov_ctx);
            }

            if ui_st.last_visible != Some(overlay_enabled) {
                ui_st.last_visible = Some(overlay_enabled);
                ov_ctx.send_viewport_cmd(ViewportCommand::Visible(overlay_enabled));
            }
            if !overlay_enabled {
                return;
            }
            let viewport = ov_ctx.content_rect();
            let game_rect = centered_16_9(viewport.size());
            let OverlayUiState {
                right_rail,
                pool,
                demo_state,
                ..
            } = &mut *ui_st;
            let state = demo_state.clone();
            let mut hit_regions = OverlayHitRegions::new();
            {
                let mut shared_assets = assets.lock().unwrap();
                if let Some(opp) = hovered_opponent(ov_ctx, game_rect, &state, None) {
                    let tier_icons =
                        std::array::from_fn(|i| shared_assets.overlay.tier_icon((i + 1) as u8));
                    let triple_icon = shared_assets.overlay.triple_icon();
                    show_top_center_opponent_panel_with_painter(
                        ov_ctx,
                        game_rect,
                        opp,
                        tier_icons,
                        triple_icon,
                        opacity,
                        |ui, tr, minion| {
                            shared_assets
                                .paint_minion_token_in_rect_with_build(ui, tr, minion, false, None);
                        },
                    );
                } else {
                    show_odds_bar_with_style(
                        ov_ctx,
                        game_rect,
                        state.phase,
                        state.turn,
                        state.odds,
                        &state.partial_details,
                        None,
                        opacity,
                        compact,
                        &mut hit_regions,
                    );
                }
                right_rail.show_with_opacity(
                    ov_ctx,
                    game_rect,
                    &state,
                    pool,
                    &mut shared_assets.overlay,
                    opacity,
                    &mut hit_regions,
                );
            }
            if ui_st.last_passthrough != Some(false) {
                ui_st.last_passthrough = Some(false);
                ov_ctx.send_viewport_cmd(ViewportCommand::MousePassthrough(false));
            }
        });
        set_registered_overlay_viewports(&[overlay_viewport_id()]);
    }

    fn render_live_overlay_viewports(&mut self, ctx: &egui::Context) {
        let overlay_enabled = self.config.overlay_enabled;
        if !self.cached_hs_running || !overlay_enabled {
            set_registered_overlay_viewports(&[]);
            self.last_root_hud_visible = None;
            self.last_root_rail_visible = None;
            self.last_root_popover_visible = None;
            {
                let mut ui_st = self.overlay_ui.lock().unwrap();
                ui_st.hud_win = ElementWindowState::new(true);
                ui_st.rail_win = ElementWindowState::new(true);
                ui_st.popover_win = ElementWindowState::new(true);
                ui_st.right_rail.active_hover_preview = None;
                ui_st.right_rail.filter_open = false;
                ui_st.right_rail.lobby_info_open = false;
            }
            self.shared.popover_open.store(false, Ordering::Release);
            if self.live_overlays_active {
                self.live_overlays_active = false;
                self.assets.lock().unwrap().trim_overlay_textures();
            }
            return;
        }
        self.live_overlays_active = true;
        let opacity = f32::from(self.config.overlay_opacity_pct) / 100.0;
        let compact = self.config.overlay_compact;

        let (win_visible, game_client, external_cursor, lobby_seq, pinned) = {
            let win = self.shared.overlay_win.lock().unwrap();
            (
                win.visible,
                win.game_client,
                win.cursor_logical,
                win.lobby_toggle_seq,
                win.pinned,
            )
        };

        let (hud_client, rail_client, popover_client) = if overlay_enabled && win_visible {
            if let Some(client) = game_client {
                let ppp = (client.dpi as f32 / 96.0).max(0.5);
                let client_size = Vec2::new(client.width as f32 / ppp, client.height as f32 / ppp);
                let game_rect = centered_16_9(client_size);
                let overlay_state = Arc::clone(&self.shared.live.read().unwrap().overlay_state);
                let (rail_collapsed, popover_expanded, preview_active) = {
                    let ui_st = self.overlay_ui.lock().unwrap();
                    (
                        ui_st.right_rail.collapsed,
                        ui_st.right_rail.filter_open || ui_st.right_rail.lobby_info_open,
                        !ui_st.right_rail.collapsed
                            && ui_st.right_rail.active_hover_preview.is_some(),
                    )
                };
                let right_rail_left = if rail_collapsed {
                    game_rect.right()
                } else {
                    game_rect.right() - LIVE_RAIL_W
                };
                let has_hovered_opp =
                    hovered_opponent(ctx, game_rect, &overlay_state, external_cursor).is_some();
                let hud_rect = compute_hud_window_rect(
                    game_rect,
                    &overlay_state,
                    has_hovered_opp,
                    compact,
                    pinned,
                    right_rail_left,
                    preview_active,
                );
                let rail_rect =
                    compute_rail_window_rect(game_rect, LIVE_RAIL_W, LIVE_STRIP_H, rail_collapsed);
                let pop_client = popover_expanded
                    .then(|| {
                        compute_popover_window_rect(game_rect, LIVE_RAIL_W, LIVE_STRIP_H)
                            .and_then(|r| subrect_to_physical_client(r, client, ppp))
                    })
                    .flatten();
                (
                    hud_rect.and_then(|r| subrect_to_physical_client(r, client, ppp)),
                    subrect_to_physical_client(rail_rect, client, ppp),
                    pop_client,
                )
            } else {
                (None, None, None)
            }
        } else {
            (None, None, None)
        };

        // 1. Click-Through HUD Surface (Odds bar / Opponent hover / Counters / Card hover preview)
        // Fixed to `game_rect` whenever visible so hover state changes never resize the DX12 swapchain.
        if let Some(c) = hud_client {
            let mut ui_st = self.overlay_ui.lock().unwrap();
            wake_hidden_overlay_viewport(
                ctx,
                overlay_hud_viewport_id(),
                "cinder-overlay-hud",
                true,
                &mut ui_st.hud_win,
                c,
            );
        }
        let hud_builder = build_element_viewport_builder(
            ctx,
            overlay_hud_viewport_id(),
            "cinder-overlay-hud",
            true,
            &mut self.last_root_hud_visible,
            hud_client,
        );
        let shared = Arc::clone(&self.shared);
        let assets = Arc::clone(&self.assets);
        let overlay_ui = Arc::clone(&self.overlay_ui);
        ctx.show_viewport_deferred(
            overlay_hud_viewport_id(),
            hud_builder,
            move |ov_ctx, class| {
                if class == egui::ViewportClass::Embedded {
                    return;
                }
                let (game_client, win_visible, external_cursor, pinned) = {
                    let mut win = shared.overlay_win.lock().unwrap();
                    win.pixels_per_point = ov_ctx.pixels_per_point().max(0.5);
                    (win.game_client, win.visible, win.cursor_logical, win.pinned)
                };
                let (rail_collapsed, preview_opt) = {
                    let ui_st = overlay_ui.lock().unwrap();
                    (
                        ui_st.right_rail.collapsed,
                        (!ui_st.right_rail.collapsed)
                            .then(|| ui_st.right_rail.active_hover_preview.clone())
                            .flatten(),
                    )
                };
                let live_state = (overlay_enabled && win_visible)
                    .then_some(game_client)
                    .flatten()
                    .and_then(|client| {
                        let ppp = ov_ctx.pixels_per_point().max(0.5);
                        let game_rect = centered_16_9(Vec2::new(
                            client.width as f32 / ppp,
                            client.height as f32 / ppp,
                        ));
                        let state = Arc::clone(&shared.live.read().unwrap().overlay_state);
                        let right_rail_left = if rail_collapsed {
                            game_rect.right()
                        } else {
                            game_rect.right() - LIVE_RAIL_W
                        };
                        let has_opp =
                            hovered_opponent(ov_ctx, game_rect, &state, external_cursor).is_some();
                        let rect = compute_hud_window_rect(
                            game_rect,
                            &state,
                            has_opp,
                            compact,
                            pinned,
                            right_rail_left,
                            preview_opt.is_some(),
                        )?;
                        let elem = subrect_to_physical_client(rect, client, ppp)?;
                        Some((client, game_rect, state, elem))
                    });
                let target_elem = live_state.as_ref().map(|(_, _, _, elem)| *elem);

                let Some((elem_client, ppp)) = ({
                    let mut ui_st = overlay_ui.lock().unwrap();
                    sync_element_viewport_frame(
                        ov_ctx,
                        &assets,
                        &mut ui_st.hud_win,
                        "cinder-overlay-hud",
                        true,
                        target_elem,
                    )
                }) else {
                    return;
                };
                let (game_client, full_game_rect, overlay_state, _) = live_state.unwrap();
                let local_origin = Pos2::new(
                    (elem_client.left - game_client.left) as f32 / ppp,
                    (elem_client.top - game_client.top) as f32 / ppp,
                );
                let local_game_rect = full_game_rect.translate(-local_origin.to_vec2());
                let local_cursor = external_cursor.map(|p| p - local_origin.to_vec2());
                let right_rail_left = if rail_collapsed {
                    local_game_rect.right()
                } else {
                    local_game_rect.right() - LIVE_RAIL_W
                };
                let mut paint_regions = OverlayHitRegions::new();

                {
                    let mut shared_assets = assets.lock().unwrap();
                    if let Some(opp) =
                        hovered_opponent(ov_ctx, local_game_rect, &overlay_state, local_cursor)
                    {
                        let tier_icons =
                            std::array::from_fn(|i| shared_assets.overlay.tier_icon((i + 1) as u8));
                        let triple_icon = shared_assets.overlay.triple_icon();
                        let opp_rect = show_top_center_opponent_panel_with_painter(
                            ov_ctx,
                            local_game_rect,
                            opp,
                            tier_icons,
                            triple_icon,
                            opacity,
                            |ui, tr, minion| {
                                shared_assets.paint_minion_token_in_rect_with_build(
                                    ui, tr, minion, false, None,
                                );
                            },
                        );
                        paint_regions.push(opp_rect);
                    } else {
                        show_odds_bar_with_style(
                            ov_ctx,
                            local_game_rect,
                            overlay_state.phase,
                            overlay_state.turn,
                            overlay_state.odds,
                            &overlay_state.partial_details,
                            local_cursor,
                            opacity,
                            compact,
                            &mut paint_regions,
                        );
                    }

                    let _ = show_bg_counters(
                        ov_ctx,
                        local_game_rect,
                        overlay_state.phase,
                        &overlay_state.counters,
                        overlay_state.choice_open,
                        &mut shared_assets.overlay,
                        local_cursor,
                        opacity,
                        compact,
                        right_rail_left,
                    );

                    if let Some(ref preview) = preview_opt {
                        let _ = shared_assets.overlay.show_staged_hover_preview(
                            ov_ctx,
                            local_game_rect.right() - LIVE_RAIL_W,
                            local_game_rect.top() + preview.anchor_y_offset,
                            &preview.card,
                            local_game_rect,
                            preview.normal_alpha,
                            preview.golden_alpha,
                            false,
                        );
                    }
                }
                if pinned {
                    let pin_pos =
                        Pos2::new(local_game_rect.left() + 12.0, local_game_rect.top() + 12.0);
                    egui::Area::new(Id::new("cinder_overlay_pinned_chip"))
                        .order(Order::Foreground)
                        .fixed_pos(pin_pos)
                        .interactable(false)
                        .show(ov_ctx, |ui| {
                            let p = Palette::dark();
                            egui::Frame::new()
                                .fill(egui::Color32::from_rgba_unmultiplied(20, 18, 16, 228))
                                .stroke(Stroke::new(1.0, p.accent_coral))
                                .corner_radius(CornerRadius::ZERO)
                                .inner_margin(egui::Margin::symmetric(8, 4))
                                .show(ui, |ui| {
                                    ui.label(
                                        egui::RichText::new(crate::i18n::t(
                                            "OVERLAY PINNED · Alt+Shift to release",
                                            "ОВЕРЛЕЙ ЗАКРЕПЛЁН · Alt+Shift снять",
                                        ))
                                        .font(mono(TYPE_EYEBROW))
                                        .color(p.accent_coral),
                                    );
                                });
                        });
                }
                let _ = paint_regions;
                let mut ui_st = overlay_ui.lock().unwrap();
                let was_cloaked = ui_st.hud_win.is_cloaked;
                finish_element_viewport_cloak(ov_ctx, &mut ui_st.hud_win, "cinder-overlay-hud");
                #[cfg(windows)]
                if was_cloaked && !ui_st.hud_win.is_cloaked {
                    raise_overlay_window_topmost("cinder-overlay-hud");
                }
            },
        );

        // 2. Interactive Right Library Rail + Fixed-Width Sliding Filter Wing
        if let Some(c) = rail_client {
            let mut ui_st = self.overlay_ui.lock().unwrap();
            wake_hidden_overlay_viewport(
                ctx,
                overlay_rail_viewport_id(),
                "cinder-overlay-rail",
                false,
                &mut ui_st.rail_win,
                c,
            );
        }
        let rail_builder = build_element_viewport_builder(
            ctx,
            overlay_rail_viewport_id(),
            "cinder-overlay-rail",
            false,
            &mut self.last_root_rail_visible,
            rail_client,
        );
        let shared = Arc::clone(&self.shared);
        let assets = Arc::clone(&self.assets);
        let overlay_ui = Arc::clone(&self.overlay_ui);
        ctx.show_viewport_deferred(
            overlay_rail_viewport_id(),
            rail_builder,
            move |ov_ctx, class| {
                if class == egui::ViewportClass::Embedded {
                    return;
                }
                let (game_client, win_visible, external_cursor, live_lobby_seq, live_close_seq) = {
                    let win = shared.overlay_win.lock().unwrap();
                    (
                        win.game_client,
                        win.visible,
                        win.cursor_logical,
                        win.lobby_toggle_seq,
                        win.close_popover_seq,
                    )
                };
                let _ = lobby_seq;
                let mut ui_st = overlay_ui.lock().unwrap();
                if live_close_seq != ui_st.last_close_popover_seq {
                    ui_st.last_close_popover_seq = live_close_seq;
                    ui_st.right_rail.filter_open = false;
                    ui_st.right_rail.lobby_info_open = false;
                }
                if live_lobby_seq != ui_st.last_lobby_seq {
                    ui_st.last_lobby_seq = live_lobby_seq;
                    ui_st.right_rail.lobby_info_open = !ui_st.right_rail.lobby_info_open;
                    if ui_st.right_rail.lobby_info_open {
                        ui_st.right_rail.filter_open = false;
                    }
                }
                let live_setup = (overlay_enabled && win_visible)
                    .then_some(game_client)
                    .flatten()
                    .map(|client| {
                        let ppp = ov_ctx.pixels_per_point().max(0.5);
                        let game_rect = centered_16_9(Vec2::new(
                            client.width as f32 / ppp,
                            client.height as f32 / ppp,
                        ));
                        let rect = compute_rail_window_rect(
                            game_rect,
                            LIVE_RAIL_W,
                            LIVE_STRIP_H,
                            ui_st.right_rail.collapsed,
                        );
                        let elem = subrect_to_physical_client(rect, client, ppp);
                        (client, game_rect, elem)
                    });
                let target_elem = live_setup.as_ref().and_then(|(_, _, elem)| *elem);

                let Some((elem_client, ppp)) = sync_element_viewport_frame(
                    ov_ctx,
                    &assets,
                    &mut ui_st.rail_win,
                    "cinder-overlay-rail",
                    false,
                    target_elem,
                ) else {
                    shared.popover_open.store(false, Ordering::Release);
                    return;
                };
                let (game_client, full_game_rect, _) = live_setup.unwrap();
                let prev_collapsed = ui_st.right_rail.collapsed;
                let prev_expanded =
                    ui_st.right_rail.filter_open || ui_st.right_rail.lobby_info_open;
                let prev_preview_snap = ui_st.right_rail.active_hover_preview.as_ref().map(|p| {
                    (
                        p.card.id.clone(),
                        p.anchor_y_offset,
                        p.normal_alpha,
                        p.golden_alpha,
                    )
                });

                let local_origin = Pos2::new(
                    (elem_client.left - game_client.left) as f32 / ppp,
                    (elem_client.top - game_client.top) as f32 / ppp,
                );
                let local_game_rect = full_game_rect.translate(-local_origin.to_vec2());
                let local_cursor = external_cursor.map(|p| p - local_origin.to_vec2());
                let overlay_state = Arc::clone(&shared.live.read().unwrap().overlay_state);
                let mut interactive_regions = OverlayHitRegions::new();
                let mut paint_regions = OverlayHitRegions::new();
                {
                    let mut shared_assets = assets.lock().unwrap();
                    let OverlayUiState {
                        right_rail, pool, ..
                    } = &mut *ui_st;
                    right_rail.show_with_regions_and_opacity_and_cursor(
                        ov_ctx,
                        local_game_rect,
                        &overlay_state,
                        pool,
                        &mut shared_assets.overlay,
                        opacity,
                        local_cursor,
                        &mut interactive_regions,
                        &mut paint_regions,
                    );
                }
                let _ = (interactive_regions, paint_regions);

                let post_preview_snap = ui_st.right_rail.active_hover_preview.as_ref().map(|p| {
                    (
                        p.card.id.clone(),
                        p.anchor_y_offset,
                        p.normal_alpha,
                        p.golden_alpha,
                    )
                });
                if post_preview_snap != prev_preview_snap
                    || ui_st.right_rail.collapsed != prev_collapsed
                {
                    if post_preview_snap.is_some()
                        && let Some(hc) =
                            subrect_to_physical_client(full_game_rect, game_client, ppp)
                    {
                        wake_hidden_overlay_viewport(
                            ov_ctx,
                            overlay_hud_viewport_id(),
                            "cinder-overlay-hud",
                            true,
                            &mut ui_st.hud_win,
                            hc,
                        );
                    }
                    request_repaint_registered_overlay(ov_ctx, overlay_hud_viewport_id());
                }

                let post_expanded =
                    ui_st.right_rail.filter_open || ui_st.right_rail.lobby_info_open;
                shared.popover_open.store(post_expanded, Ordering::Release);
                if post_expanded != prev_expanded {
                    if post_expanded
                        && let Some(pc) =
                            compute_popover_window_rect(full_game_rect, LIVE_RAIL_W, LIVE_STRIP_H)
                                .and_then(|r| subrect_to_physical_client(r, game_client, ppp))
                    {
                        wake_hidden_overlay_viewport(
                            ov_ctx,
                            overlay_popover_viewport_id(),
                            "cinder-overlay-popover",
                            false,
                            &mut ui_st.popover_win,
                            pc,
                        );
                    }
                    request_repaint_registered_overlay(ov_ctx, overlay_popover_viewport_id());
                }
                let post_rect = compute_rail_window_rect(
                    full_game_rect,
                    LIVE_RAIL_W,
                    LIVE_STRIP_H,
                    ui_st.right_rail.collapsed,
                );
                let post_client = subrect_to_physical_client(post_rect, game_client, ppp);
                let resized = post_client.is_some_and(|next_client| next_client != elem_client);
                if let Some(next_client) = post_client
                    && resized
                {
                    ui_st.rail_win.last_client = Some(next_client);
                    #[cfg(windows)]
                    let _ = sync_transparent_overlay_window(
                        "cinder-overlay-rail",
                        Some(next_client),
                        true,
                        false,
                    );
                    #[cfg(not(windows))]
                    {
                        let (pos, size) = client_logical_bounds(next_client, ppp);
                        ov_ctx.send_viewport_cmd(ViewportCommand::OuterPosition(pos));
                        ov_ctx.send_viewport_cmd(ViewportCommand::InnerSize(size));
                    }
                    ov_ctx.request_repaint_after(Duration::from_millis(16));
                }

                let was_cloaked = ui_st.rail_win.is_cloaked;
                finish_element_viewport_cloak(ov_ctx, &mut ui_st.rail_win, "cinder-overlay-rail");
                #[cfg(windows)]
                if resized
                    || post_expanded != prev_expanded
                    || (prev_preview_snap.is_none() && post_preview_snap.is_some())
                    || (was_cloaked && !ui_st.rail_win.is_cloaked)
                {
                    if post_expanded {
                        raise_overlay_window_topmost("cinder-overlay-popover");
                    }
                    raise_overlay_window_topmost("cinder-overlay-hud");
                }
            },
        );

        // 3. Persistent Popover Surface (hidden when closed so 0 presents & 0 swapchain churn)
        if let Some(c) = popover_client {
            let mut ui_st = self.overlay_ui.lock().unwrap();
            wake_hidden_overlay_viewport(
                ctx,
                overlay_popover_viewport_id(),
                "cinder-overlay-popover",
                false,
                &mut ui_st.popover_win,
                c,
            );
        }
        let popover_builder = build_element_viewport_builder(
            ctx,
            overlay_popover_viewport_id(),
            "cinder-overlay-popover",
            false,
            &mut self.last_root_popover_visible,
            popover_client,
        );
        let shared = Arc::clone(&self.shared);
        let assets = Arc::clone(&self.assets);
        let overlay_ui = Arc::clone(&self.overlay_ui);
        ctx.show_viewport_deferred(
            overlay_popover_viewport_id(),
            popover_builder,
            move |ov_ctx, class| {
                if class == egui::ViewportClass::Embedded {
                    return;
                }
                let (game_client, win_visible, live_lobby_seq, live_close_seq) = {
                    let win = shared.overlay_win.lock().unwrap();
                    (
                        win.game_client,
                        win.visible,
                        win.lobby_toggle_seq,
                        win.close_popover_seq,
                    )
                };
                let mut ui_st = overlay_ui.lock().unwrap();
                if live_close_seq != ui_st.last_close_popover_seq {
                    ui_st.last_close_popover_seq = live_close_seq;
                    ui_st.right_rail.filter_open = false;
                    ui_st.right_rail.lobby_info_open = false;
                }
                if live_lobby_seq != ui_st.last_lobby_seq {
                    ui_st.last_lobby_seq = live_lobby_seq;
                    ui_st.right_rail.lobby_info_open = !ui_st.right_rail.lobby_info_open;
                    if ui_st.right_rail.lobby_info_open {
                        ui_st.right_rail.filter_open = false;
                    }
                }
                let expanded = ui_st.right_rail.filter_open || ui_st.right_rail.lobby_info_open;
                let live_setup = (overlay_enabled && win_visible && expanded)
                    .then_some(game_client)
                    .flatten()
                    .map(|client| {
                        let ppp = ov_ctx.pixels_per_point().max(0.5);
                        let game_rect = centered_16_9(Vec2::new(
                            client.width as f32 / ppp,
                            client.height as f32 / ppp,
                        ));
                        let elem =
                            compute_popover_window_rect(game_rect, LIVE_RAIL_W, LIVE_STRIP_H)
                                .and_then(|r| subrect_to_physical_client(r, client, ppp));
                        (client, game_rect, elem)
                    });
                let target_elem = live_setup.as_ref().and_then(|(_, _, elem)| *elem);

                let Some((elem_client, ppp)) = sync_element_viewport_frame(
                    ov_ctx,
                    &assets,
                    &mut ui_st.popover_win,
                    "cinder-overlay-popover",
                    false,
                    target_elem,
                ) else {
                    if target_elem.is_none() {
                        shared.popover_open.store(false, Ordering::Release);
                    }
                    return;
                };
                let (game_client, full_game_rect, _) = live_setup.unwrap();
                let local_origin = Pos2::new(
                    (elem_client.left - game_client.left) as f32 / ppp,
                    (elem_client.top - game_client.top) as f32 / ppp,
                );
                let local_game_rect = full_game_rect.translate(-local_origin.to_vec2());
                let overlay_state = Arc::clone(&shared.live.read().unwrap().overlay_state);
                let prev_collapsed = ui_st.right_rail.collapsed;
                let changed = {
                    let shared_assets = assets.lock().unwrap();
                    ui_st.right_rail.show_deferred_popover(
                        ov_ctx,
                        local_game_rect,
                        &overlay_state,
                        &shared_assets.overlay,
                        0.0,
                        opacity,
                    )
                };
                let post_expanded =
                    ui_st.right_rail.filter_open || ui_st.right_rail.lobby_info_open;
                shared.popover_open.store(post_expanded, Ordering::Release);
                if changed {
                    request_repaint_registered_overlay(ov_ctx, overlay_rail_viewport_id());
                    if ui_st.right_rail.collapsed != prev_collapsed {
                        request_repaint_registered_overlay(ov_ctx, overlay_hud_viewport_id());
                    }
                }
                if !post_expanded {
                    ov_ctx.request_repaint_after(Duration::from_millis(16));
                    return;
                }
                let was_cloaked = ui_st.popover_win.is_cloaked;
                finish_element_viewport_cloak(
                    ov_ctx,
                    &mut ui_st.popover_win,
                    "cinder-overlay-popover",
                );
                #[cfg(windows)]
                if was_cloaked && !ui_st.popover_win.is_cloaked {
                    raise_overlay_window_topmost("cinder-overlay-hud");
                }
            },
        );
        set_registered_overlay_viewports(&[
            overlay_hud_viewport_id(),
            overlay_rail_viewport_id(),
            overlay_popover_viewport_id(),
        ]);
    }
}

fn wake_hidden_overlay_viewport(
    ctx: &egui::Context,
    vp_id: egui::ViewportId,
    title: &str,
    passthrough: bool,
    win: &mut ElementWindowState,
    client: ClientRect,
) {
    #[cfg(windows)]
    if !is_overlay_window_visible(title)
        && sync_transparent_overlay_window(title, Some(client), true, passthrough)
    {
        win.last_visible = Some(false);
        win.is_cloaked = true;
        win.uncloak_countdown = 2;
        request_repaint_registered_overlay(ctx, vp_id);
    }
    #[cfg(not(windows))]
    let _ = (ctx, vp_id, title, passthrough, win, client);
}

fn build_element_viewport_builder(
    ctx: &egui::Context,
    vp_id: egui::ViewportId,
    title: &str,
    passthrough: bool,
    last_root_visible: &mut Option<bool>,
    target_client: Option<ClientRect>,
) -> ViewportBuilder {
    let target_visible = target_client.is_some();
    let had_prev = last_root_visible.is_some();
    if *last_root_visible != Some(target_visible) {
        *last_root_visible = Some(target_visible);
        #[cfg(not(windows))]
        if let Some(c) = target_client
            && had_prev
        {
            let ppp = (c.dpi as f32 / 96.0).max(0.5);
            let (pos, size) = client_logical_bounds(c, ppp);
            ctx.send_viewport_cmd_to(vp_id, ViewportCommand::OuterPosition(pos));
            ctx.send_viewport_cmd_to(vp_id, ViewportCommand::InnerSize(size));
        }
        if had_prev {
            #[cfg(windows)]
            request_repaint_registered_overlay(ctx, vp_id);
            #[cfg(not(windows))]
            ctx.send_viewport_cmd_to(vp_id, ViewportCommand::Visible(target_visible));
        } else {
            let _ = (ctx, vp_id);
        }
    }
    #[cfg(windows)]
    let builder_visible = false;
    #[cfg(not(windows))]
    let builder_visible = target_visible;
    let mut builder = ViewportBuilder::default()
        .with_title(title)
        .with_decorations(false)
        .with_transparent(true)
        .with_taskbar(false)
        .with_window_level(egui::WindowLevel::AlwaysOnTop)
        .with_mouse_passthrough(passthrough)
        .with_visible(builder_visible)
        .with_active(false)
        .with_inner_size([1.0, 1.0]);
    if let Some(c) = target_client {
        let ppp = (c.dpi as f32 / 96.0).max(0.5);
        let (pos, size) = client_logical_bounds(c, ppp);
        builder = builder.with_position(pos).with_inner_size([size.x, size.y]);
    }
    builder
}

fn sync_element_viewport_frame(
    ov_ctx: &egui::Context,
    assets: &Mutex<SharedAssets>,
    win: &mut ElementWindowState,
    title: &str,
    passthrough: bool,
    target_client: Option<ClientRect>,
) -> Option<(ClientRect, f32)> {
    {
        let mut shared_assets = assets.lock().unwrap();
        shared_assets.poll(ov_ctx);
    }
    let target_visible = target_client.is_some();
    let vis_changed = win.last_visible != Some(target_visible);
    if vis_changed {
        win.last_visible = Some(target_visible);
        #[cfg(not(windows))]
        ov_ctx.send_viewport_cmd(ViewportCommand::Visible(target_visible));
    }
    let Some(client) = target_client else {
        win.last_client = None;
        win.stale_size_frames = 0;
        win.is_cloaked = true;
        win.uncloak_countdown = 0;
        if vis_changed {
            #[cfg(windows)]
            let _ = sync_transparent_overlay_window(title, None, false, passthrough);
        }
        return None;
    };

    #[cfg(windows)]
    let hwnd_hidden = !is_overlay_window_visible(title);
    #[cfg(not(windows))]
    let hwnd_hidden = false;

    let ov_ppp = ov_ctx.pixels_per_point().max(0.5);
    let dpi_changed = win.last_client.is_some_and(|p| p.dpi != client.dpi);
    let bounds_changed = win.last_client != Some(client);
    if bounds_changed {
        win.last_client = Some(client);
        #[cfg(not(windows))]
        {
            let (pos, size) = client_logical_bounds(client, ov_ppp);
            ov_ctx.send_viewport_cmd(ViewportCommand::OuterPosition(pos));
            ov_ctx.send_viewport_cmd(ViewportCommand::InnerSize(size));
            ov_ctx.request_repaint_after(Duration::from_millis(16));
        }
    }
    if vis_changed || dpi_changed || hwnd_hidden {
        win.is_cloaked = true;
        win.uncloak_countdown = 2;
    }
    #[cfg(windows)]
    if (vis_changed || bounds_changed || hwnd_hidden)
        && !sync_transparent_overlay_window(title, Some(client), true, passthrough)
    {
        ov_ctx.request_repaint_after(Duration::from_millis(16));
    }
    if !overlay_logical_size_settled(client, ov_ctx.content_rect().size(), ov_ppp)
        && win.stale_size_frames < 4
    {
        win.stale_size_frames += 1;
        ov_ctx.request_repaint_after(Duration::from_millis(16));
        if win.is_cloaked {
            win.uncloak_countdown = 2;
            return None;
        }
    } else {
        win.stale_size_frames = 0;
    }
    Some((client, ov_ppp))
}

fn finish_element_viewport_cloak(
    ov_ctx: &egui::Context,
    win: &mut ElementWindowState,
    title: &str,
) {
    #[cfg(windows)]
    if win.is_cloaked {
        if win.uncloak_countdown > 0 {
            win.uncloak_countdown -= 1;
            ov_ctx.request_repaint_after(Duration::from_millis(16));
        } else if set_window_cloaked_by_title(title, false) {
            win.is_cloaked = false;
        } else {
            ov_ctx.request_repaint_after(Duration::from_millis(16));
        }
    }
    #[cfg(not(windows))]
    let _ = (ov_ctx, win, title);
}

fn close_overlay_viewports(demo: bool, ctx: &egui::Context) {
    let ids: &[egui::ViewportId] = if demo {
        &[overlay_viewport_id()]
    } else {
        &[
            overlay_hud_viewport_id(),
            overlay_rail_viewport_id(),
            overlay_popover_viewport_id(),
        ]
    };
    for &vp in ids {
        if is_overlay_viewport_registered(vp) {
            ctx.send_viewport_cmd_to(vp, ViewportCommand::Close);
        }
    }
    set_registered_overlay_viewports(&[]);
}

impl CinderApp {
    fn hide_companion_to_tray(&mut self, ctx: &egui::Context) {
        self.companion_visible = false;
        #[cfg(windows)]
        {
            let _ = ctx;
            set_window_tray_hidden(self.root_hwnd, true);
        }
        #[cfg(not(windows))]
        {
            ctx.send_viewport_cmd(ViewportCommand::Visible(false));
        }
    }

    fn restore_companion_from_tray(&mut self, ctx: &egui::Context) {
        self.companion_visible = true;
        #[cfg(windows)]
        {
            show_and_focus_window(self.root_hwnd);
            ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(ViewportCommand::Focus);
        }
        #[cfg(not(windows))]
        {
            ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(ViewportCommand::Focus);
        }
    }
}

impl eframe::App for CinderApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        egui::Rgba::TRANSPARENT.to_array()
    }

    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.sync_window_integrations(ctx, frame);
        {
            let mut assets = self.assets.lock().unwrap();
            assets.poll(ctx);
            assets.begin_frame();
        }

        if let Some(rx) = &self.cards_rx {
            let mut loaded = None;
            while let Ok(item) = rx.try_recv() {
                loaded = Some(item);
            }
            if let Some((cards, card_texts, pool)) = loaded {
                let force = self.force_re_enrich;
                self.force_re_enrich = false;
                self.cards_rx = None;
                self.shared.set_cards(Arc::clone(&cards));
                self.pool = Arc::clone(&pool);
                self.overlay_ui.lock().unwrap().pool = pool;
                if force {
                    self.history.re_enrich_force(&cards);
                } else {
                    self.history.re_enrich(&cards);
                }
                if let Some(ref rec) = self.cached_live_record {
                    self.cached_live_summary =
                        Some(MatchSummaryEntry::from_match_record(rec, &cards));
                }
                {
                    let mut assets = self.assets.lock().unwrap();
                    assets.set_cards(Arc::clone(&cards), card_texts);
                    assets.warm_match_summaries(self.history.entries());
                }
                if self.cli.demo {
                    let demo = demo_matches();
                    self.history.set_demo(&demo, &cards);
                }
            }
        }

        while let Ok(out) = self.sim_rx.try_recv() {
            match out {
                SimOutput::RoundOddsBackfilled {
                    match_key,
                    round,
                    win_pct,
                    tie_pct,
                    loss_pct,
                    lethal_pct,
                    death_pct,
                    avg_dmg_dealt,
                    avg_dmg_taken,
                    first_attacker_win_pct,
                    second_attacker_win_pct,
                    pre_combat,
                    partial_effects,
                    omitted_summary,
                } => {
                    self.pending_round_odds.remove(&(match_key.clone(), round));
                    if self.history.patch_detail_odds(
                        &match_key,
                        round,
                        win_pct,
                        tie_pct,
                        loss_pct,
                        lethal_pct,
                        death_pct,
                        avg_dmg_dealt,
                        avg_dmg_taken,
                        first_attacker_win_pct,
                        second_attacker_win_pct,
                        pre_combat,
                        partial_effects,
                        &omitted_summary,
                    ) && let Some(st) = self.backfill_status.get_mut(&match_key)
                    {
                        st.active = false;
                    }
                    let apply_round_odds = |entry: &mut crate::models::RoundEntry| {
                        entry.predicted_win_pct = Some(win_pct);
                        entry.predicted_tie_pct = Some(tie_pct);
                        entry.predicted_loss_pct = Some(loss_pct);
                        entry.predicted_lethal_pct = Some(lethal_pct);
                        entry.predicted_death_pct = Some(death_pct);
                        entry.predicted_avg_dmg_dealt = Some(avg_dmg_dealt);
                        entry.predicted_avg_dmg_taken = Some(avg_dmg_taken);
                        entry.first_attacker_win_pct = first_attacker_win_pct;
                        entry.second_attacker_win_pct = second_attacker_win_pct;
                        entry.pre_combat = pre_combat;
                        entry.partial_effects = partial_effects;
                        entry.omitted_summary = omitted_summary.clone();
                    };
                    if let Some(rec) = self.cached_live_record.as_mut()
                        && rec.match_key == match_key
                        && let Some(entry) = rec.rounds.iter_mut().find(|r| r.round == round)
                    {
                        apply_round_odds(entry);
                    }
                    let mut live = self.shared.live.write().unwrap();
                    if let Some(rec) = live.active_match_record.as_mut()
                        && rec.match_key == match_key
                        && let Some(entry) = rec.rounds.iter_mut().find(|r| r.round == round)
                    {
                        apply_round_odds(entry);
                        live.state_revision += 1;
                    }
                }
                SimOutput::BackfillProgress {
                    match_key,
                    done,
                    total,
                    failed,
                } => {
                    self.backfill_status.insert(
                        match_key,
                        BackfillStatus {
                            done,
                            total,
                            failed,
                            active: true,
                            active_round: None,
                        },
                    );
                }
                SimOutput::BackfillFinished { match_key, failed } => {
                    if failed == 0 {
                        self.backfill_status.remove(&match_key);
                    } else if let Some(st) = self.backfill_status.get_mut(&match_key) {
                        st.active = false;
                        st.failed = failed;
                    } else {
                        self.backfill_status.insert(
                            match_key,
                            BackfillStatus {
                                done: 0,
                                total: 0,
                                failed,
                                active: false,
                                active_round: None,
                            },
                        );
                    }
                }
                SimOutput::RoundOddsFailed { match_key, round } => {
                    self.pending_round_odds.remove(&(match_key, round));
                }
                SimOutput::RoundAuditCompleted { match_key, audit } => {
                    self.history.patch_detail_audit(&match_key, &audit);
                }
                other => {
                    self.simulator
                        .handle_sim_output(other, &self.shared.sim_gen);
                }
            }
        }

        let mut detail_reloads: Vec<i64> = Vec::new();
        if let Some(rx) = &self.storage_rx {
            while let Ok(reply) = rx.try_recv() {
                match reply {
                    StorageReply::HistoryLoaded {
                        summaries,
                        pending_migration,
                    } => {
                        self.history.set_all(summaries);
                        let cards = self.shared.cards_snapshot();
                        if !cards.is_empty() {
                            self.history.re_enrich(&cards);
                        }
                        self.history_loading = false;
                        self.backfill_status.clear();
                        self.pending_detail_ids.clear();
                        self.migration_progress =
                            (pending_migration > 0).then_some((0, pending_migration, false));
                        self.assets
                            .lock()
                            .unwrap()
                            .warm_match_summaries(self.history.entries());
                        if !self.cli.demo
                            && let Some(ref tx) = self.storage_tx
                        {
                            let _ = tx.send(StorageReq::QueryPendingAudits { limit: 16 });
                        }
                    }
                    StorageReply::MatchSaved(entry) | StorageReply::MatchUpdated(entry) => {
                        if let Some(db_id) = entry.db_id {
                            if self.history.peek_detail(db_id).is_some()
                                && self.matches.open_overview_match_key()
                                    == Some(entry.match_key.as_str())
                                && self.pending_detail_ids.insert(db_id)
                            {
                                detail_reloads.push(db_id);
                            }
                            self.history.invalidate_detail(db_id);
                        }
                        self.history.upsert(entry);
                        let cards = self.shared.cards_snapshot();
                        if !cards.is_empty() {
                            self.history.re_enrich(&cards);
                        }
                    }
                    StorageReply::MigrationBatch {
                        updated,
                        remaining,
                        total,
                        paused,
                    } => {
                        self.history.apply_migration_batch(updated);
                        let cards = self.shared.cards_snapshot();
                        if !cards.is_empty() {
                            self.history.re_enrich(&cards);
                        }
                        if remaining == 0 {
                            self.migration_progress = None;
                        } else {
                            self.migration_progress =
                                Some((total.saturating_sub(remaining), total, paused));
                        }
                    }
                    StorageReply::DetailLoaded { match_id, detail } => {
                        self.pending_detail_ids.remove(&match_id);
                        if let Some(d) = detail {
                            self.history.put_detail(match_id, d);
                            let cards = self.shared.cards_snapshot();
                            if !cards.is_empty() {
                                self.history.re_enrich(&cards);
                            }
                            if let Some(enriched) = self.history.peek_detail(match_id) {
                                self.assets.lock().unwrap().warm_match_detail(enriched);
                            }
                        }
                    }
                    StorageReply::CombatLoaded {
                        match_id,
                        combat,
                        context,
                        ..
                    } => {
                        let cards = self.shared.cards_snapshot();
                        let key = context.match_key.clone();
                        let rd = context.round.round;
                        let action = context.review_action;
                        let detail_needs_odds = self
                            .history
                            .peek_detail(match_id)
                            .and_then(|d| {
                                d.rounds
                                    .iter()
                                    .find(|r| r.round == rd)
                                    .map(|r| r.predicted_win_pct.is_none())
                            })
                            .unwrap_or(context.round.predicted_win_pct.is_none());
                        if let Some(combat_box) = combat.as_ref()
                            && context.round.predicted_win_pct.is_none()
                            && detail_needs_odds
                            && !self.backfill_status.get(&key).is_some_and(|s| s.active)
                            && self.pending_round_odds.insert((key.clone(), rd))
                        {
                            let _ = self.sim_tx.send(SimJob::SimulateRoundOdds {
                                db_match_id: Some(match_id),
                                match_key: key.clone(),
                                round: rd,
                                combat: (**combat_box).clone(),
                                teammate: None,
                            });
                        }
                        self.simulator.hydrate_combat(
                            &key,
                            rd,
                            context.into_request(combat.map(|b| *b)),
                            &cards,
                            &self.sim_tx,
                            &self.shared.sim_gen,
                            action,
                        );
                    }
                    StorageReply::PendingAuditMatches(rows) => {
                        for (db_id, match_key) in rows {
                            if self.audited_queued.insert(db_id) {
                                let _ = self.audit_tx.send(AuditJob {
                                    db_match_id: db_id,
                                    match_key,
                                    rounds_filter: None,
                                    teammate: None,
                                });
                            }
                        }
                    }
                    StorageReply::StorageError(msg) => {
                        self.history_loading = false;
                        self.shared.set_storage_error(msg);
                    }
                }
            }
        }
        if let Some(ref tx) = self.storage_tx {
            for db_id in detail_reloads {
                let _ = tx.send(StorageReq::LoadDetail { match_id: db_id });
            }
        }
        if self.cli.demo && !self.demo_warmed {
            self.demo_warmed = true;
            self.assets
                .lock()
                .unwrap()
                .warm_match_summaries(self.history.entries());
        }

        let mut tray_quit = false;
        let mut tray_restore = false;
        let mut tray_toggle = false;
        let mut update_quit = false;
        while let Ok(ev) = self.update_rx.try_recv() {
            match ev {
                UpdateEvent::CheckFinished(Ok(Some(info))) => {
                    self.update_state = UpdateState::Available(info);
                }
                UpdateEvent::CheckFinished(Ok(None)) => {
                    self.update_state = UpdateState::UpToDate;
                }
                UpdateEvent::CheckFinished(Err(err)) | UpdateEvent::Failed(err) => {
                    self.update_state = UpdateState::Error(err);
                }
                UpdateEvent::DownloadProgress {
                    tag,
                    downloaded,
                    total,
                } => {
                    self.update_state = UpdateState::Downloading {
                        tag,
                        downloaded,
                        total,
                    };
                }
                UpdateEvent::Installing { tag } => {
                    self.update_state = UpdateState::Installing { tag };
                }
                UpdateEvent::ReadyToRestart => {
                    update_quit = true;
                }
            }
        }
        #[cfg(windows)]
        if let Some(rx) = &self.tray_rx {
            while let Ok(act) = rx.try_recv() {
                match act {
                    TrayAction::Restore => tray_restore = true,
                    TrayAction::ToggleCompanion => tray_toggle = true,
                    TrayAction::ToggleOverlay => {
                        self.config.overlay_enabled = !self.config.overlay_enabled;
                        self.config_dirty_at = Some(Instant::now());
                    }
                    TrayAction::Quit => {
                        tray_quit = true;
                    }
                }
            }
        }
        if tray_restore {
            self.restore_companion_from_tray(ctx);
        } else if tray_toggle {
            let is_min = ctx.input(|i| i.viewport().minimized.unwrap_or(false));
            if !self.companion_visible || is_min {
                self.restore_companion_from_tray(ctx);
            } else {
                self.hide_companion_to_tray(ctx);
            }
        }

        let companion_seq = self.shared.overlay_win.lock().unwrap().companion_toggle_seq;
        if companion_seq != self.last_companion_seq {
            self.last_companion_seq = companion_seq;
            let is_min = ctx.input(|i| i.viewport().minimized.unwrap_or(false));
            if !self.companion_visible || is_min {
                self.restore_companion_from_tray(ctx);
            } else {
                self.hide_companion_to_tray(ctx);
            }
        }

        #[cfg(windows)]
        let can_tray = self.tray.is_some();
        #[cfg(not(windows))]
        let can_tray = false;

        if ctx.input(|i| i.viewport().close_requested()) {
            let minimize_on_close = !self.quit_requested.load(Ordering::Acquire)
                && !tray_quit
                && self.config.minimize_to_tray
                && can_tray;
            if minimize_on_close {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                self.hide_companion_to_tray(ctx);
            } else {
                if self.config_dirty_at.take().is_some() {
                    let _ = self.config.save();
                }
                self.quit_requested.store(true, Ordering::Relaxed);
                self.shared.shutdown.store(true, Ordering::Relaxed);
                #[cfg(windows)]
                if let Some(mut tray) = self.tray.take() {
                    tray.remove();
                }
                close_overlay_viewports(self.cli.demo, ctx);
                return;
            }
        }

        {
            let live = self.shared.live.read().unwrap();
            if live.state_revision != self.cached_live_rev {
                self.cached_live_rev = live.state_revision;
                self.cached_hs_running = live.hs_running;
                self.cached_log_status = live.log_status;
                self.cached_live_record = live.active_match_record.clone();
                self.cached_live_sim = live.live_sim.clone().map(Arc::new);
                let cards = self.shared.cards_snapshot();
                self.cached_live_summary = self
                    .cached_live_record
                    .as_ref()
                    .map(|rec| MatchSummaryEntry::from_match_record(rec, &cards));
                if !self.cli.demo
                    && self.config.hs_logs_dir.is_empty()
                    && let Some(dir) = self.shared.logs_dir.read().unwrap().as_ref()
                    && dir.is_dir()
                {
                    self.config.hs_logs_dir = dir.to_string_lossy().into_owned();
                }
                drop(live);
                let mut assets = self.assets.lock().unwrap();
                if let Some(ref sim) = self.cached_live_sim {
                    assets.warm_live_sim(sim);
                }
                if let Some(ref rec) = self.cached_live_record {
                    assets.warm_match_record(rec, true, true);
                }
            }
        }
        let is_minimized = ctx.input(|i| i.viewport().minimized.unwrap_or(false));
        let companion_hidden = !self.companion_visible || is_minimized;
        set_root_companion_visible(!companion_hidden);
        if companion_hidden && !self.was_companion_hidden {
            let mut assets = self.assets.lock().unwrap();
            assets.trim_companion_textures();
            if !self.cached_hs_running {
                assets.trim_overlay_textures();
            }
        } else if !companion_hidden && self.was_companion_hidden {
            let mut assets = self.assets.lock().unwrap();
            assets.warm_match_summaries(self.history.entries());
            if let Some(ref sim) = self.cached_live_sim {
                assets.warm_live_sim(sim);
            }
            if let Some(ref rec) = self.cached_live_record {
                assets.warm_match_record(rec, true, true);
            }
        }
        self.was_companion_hidden = companion_hidden;

        if let Some(dirty_at) = self.config_dirty_at {
            let elapsed = dirty_at.elapsed();
            if elapsed >= Duration::from_millis(350) {
                self.config_dirty_at = None;
                let cfg = self.config.clone();
                std::thread::spawn(move || {
                    let _ = cfg.save();
                });
            } else {
                ctx.request_repaint_after(Duration::from_millis(360) - elapsed);
            }
        }

        #[cfg(windows)]
        if let Some(ref mut tray) = self.tray {
            let next_tip = if self.cli.demo {
                crate::i18n::t("cinder — Demo", "cinder — Демо")
            } else if self.cached_live_record.is_some() {
                crate::i18n::t("cinder — In match", "cinder — В матче")
            } else if self.cached_hs_running {
                crate::i18n::t("cinder — HS running", "cinder — HS запущен")
            } else {
                "cinder"
            };
            if self.last_tray_tip != next_tip {
                self.last_tray_tip = next_tip.to_owned();
                let _ = tray.update_tooltip(next_tip);
            }
        }

        if tray_quit || update_quit {
            if self.config_dirty_at.take().is_some() {
                let _ = self.config.save();
            }
            self.quit_requested.store(true, Ordering::Relaxed);
            self.shared.shutdown.store(true, Ordering::Relaxed);
            #[cfg(windows)]
            if let Some(mut tray) = self.tray.take() {
                tray.remove();
            }
            #[cfg(windows)]
            if self.root_hwnd != 0 {
                post_window_close(self.root_hwnd);
            }
            close_overlay_viewports(self.cli.demo, ctx);
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }

        if companion_hidden {
            self.render_overlay_viewport(ctx);
            return;
        }
        let storage_error = self.shared.storage_error.lock().unwrap().clone();
        let failed_art = self.assets.lock().unwrap().failed_art_count();
        if self.logo_tex.is_none() {
            let (rgba, w, h) = super::theme::cinder_logo_rgba();
            let img = egui::ColorImage::from_rgba_unmultiplied([*w as usize, *h as usize], rgba);
            self.logo_tex =
                Some(ctx.load_texture("cinder_brand_logo", img, egui::TextureOptions::LINEAR));
        }
        let pal = Palette::of(ctx);
        let assets_ref = Arc::clone(&self.assets);
        let tb = show_cinder_titlebar(
            ctx,
            &mut self.tab,
            self.logo_tex.as_ref(),
            self.cli.demo,
            self.cached_hs_running,
            self.cached_log_status,
            self.cached_live_record.is_some(),
            if self.cli.demo {
                None
            } else {
                self.update_state.available_tag()
            },
            failed_art,
            || {
                assets_ref.lock().unwrap().retry_failed_art();
                ctx.request_repaint();
            },
            pal,
        );
        if tb.jump_to_live
            && let Some(ref sum) = self.cached_live_summary
        {
            self.tab = Tab::Matches;
            self.matches.open_live_overview(&sum.match_key);
        } else if tb.matches_reclicked
            && self
                .matches
                .request_return_to_list(self.simulator.has_edits())
        {
            self.simulator.clear_review_session();
        }

        let pal = Palette::of(ctx);
        if let Some(err_msg) = storage_error {
            egui::TopBottomPanel::top("cinder_storage_warning")
                .exact_height(26.0)
                .frame(
                    egui::Frame::new()
                        .fill(pal.surface)
                        .inner_margin(egui::Margin::symmetric(PAGE_PAD_X, 4)),
                )
                .show(ctx, |ui| {
                    let rect = ui.available_rect_before_wrap();
                    let y = (rect.bottom() - 0.5).floor() + 0.5;
                    ui.painter().line_segment(
                        [Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)],
                        Stroke::new(1.0, pal.hairline),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 10.0;
                        if !self.cli.demo
                            && hairline_action(
                                ui,
                                crate::i18n::t("Retry", "Повторить"),
                                false,
                                true,
                            )
                            .clicked()
                            && let Some(tx) = &self.storage_tx
                        {
                            self.history_loading = self.history.entries().is_empty();
                            let _ = tx.send(StorageReq::LoadHistory);
                        }
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(format!(
                                        "{}: {err_msg}",
                                        crate::i18n::t("Storage warning", "Ошибка хранилища")
                                    ))
                                    .font(mono(TYPE_BODY))
                                    .color(pal.semantic_warn),
                                )
                                .truncate(),
                            )
                            .on_hover_text(&err_msg);
                        });
                    });
                });
        }

        let mut settings_action = None;
        let mut analytics_open_settings = false;
        let mut matches_out = None;
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(pal.bg).inner_margin(0))
            .show(ctx, |ui| match self.tab {
                Tab::Analytics => {
                    let mut shared_assets = self.assets.lock().unwrap();
                    let res = self.analytics.show(
                        ui,
                        self.history.entries(),
                        self.history.rev(),
                        None,
                        self.cli.demo,
                        self.history_loading,
                        self.cached_log_status,
                        Some(&mut shared_assets),
                    );
                    analytics_open_settings = res.open_settings;
                }
                Tab::Matches => {
                    let mut shared_assets = self.assets.lock().unwrap();
                    matches_out = Some(self.matches.show(
                        ui,
                        self.cached_live_summary.as_ref(),
                        self.cached_live_record.as_ref(),
                        self.cached_live_sim.as_deref(),
                        self.cached_live_rev,
                        &self.history,
                        &mut self.simulator,
                        &self.pool,
                        &self.sim_tx,
                        &self.shared.sim_gen,
                        &mut shared_assets,
                        &self.backfill_status,
                        &self.pending_round_odds,
                        self.history_loading,
                        self.migration_progress,
                        self.cached_log_status,
                    ));
                }
                Tab::Settings => {
                    settings_action = Some(self.settings.show(
                        ui,
                        &mut self.config,
                        self.cached_log_status,
                        &self.update_state,
                        self.cached_live_record.is_some(),
                    ));
                }
            });

        if analytics_open_settings {
            self.tab = Tab::Settings;
        }
        if let Some(out) = matches_out {
            if out.open_settings {
                self.tab = Tab::Settings;
            }
            if out.clear_review_session {
                self.simulator.clear_review_session();
            }
            if let Some((match_key, round_num, ctx_open)) = out.load_review_live {
                let cards = self.shared.cards_snapshot();
                let action = ctx_open.review_action;
                let (live_combat, live_teammate, live_db_id, live_missing_odds) = {
                    let live = self.shared.live.read().unwrap();
                    let combat = live
                        .snapshot
                        .as_ref()
                        .and_then(|s| s.fights.iter().find(|f| f.round == round_num).cloned());
                    let teammate = live.snapshot.as_ref().and_then(|s| s.teammate.clone());
                    let missing_odds = live
                        .active_match_record
                        .as_ref()
                        .and_then(|rec| rec.rounds.iter().find(|r| r.round == round_num))
                        .map(|r| r.predicted_win_pct.is_none())
                        .unwrap_or(ctx_open.round.predicted_win_pct.is_none());
                    (combat, teammate, live.db_match_id, missing_odds)
                };
                if let Some(ref combat) = live_combat
                    && ctx_open.round.predicted_win_pct.is_none()
                    && live_missing_odds
                    && self
                        .pending_round_odds
                        .insert((match_key.clone(), round_num))
                {
                    let _ = self.sim_tx.send(SimJob::SimulateRoundOdds {
                        db_match_id: live_db_id,
                        match_key: match_key.clone(),
                        round: round_num,
                        combat: combat.clone(),
                        teammate: live_teammate,
                    });
                }
                self.simulator.hydrate_combat(
                    &match_key,
                    round_num,
                    ctx_open.into_request(live_combat),
                    &cards,
                    &self.sim_tx,
                    &self.shared.sim_gen,
                    action,
                );
                ctx.request_repaint();
            }
            if let Some((match_id, _match_key, round, ctx_open)) = out.load_review_stored
                && let Some(ref tx) = self.storage_tx
            {
                let _ = tx.send(StorageReq::LoadCombat {
                    match_id,
                    round,
                    context: Box::new(ctx_open),
                });
            }
            if let Some(match_id) = out.request_detail
                && self.pending_detail_ids.insert(match_id)
                && let Some(ref tx) = self.storage_tx
            {
                let _ = tx.send(StorageReq::LoadDetail { match_id });
            }
            if self.cached_live_record.is_none()
                && let Some((db_match_id, match_key)) = out.backfill_match
            {
                let already_active = self
                    .backfill_status
                    .get(&match_key)
                    .is_some_and(|s| s.active);
                if !already_active {
                    self.backfill_status.insert(
                        match_key.clone(),
                        BackfillStatus {
                            done: 0,
                            total: 0,
                            failed: 0,
                            active: true,
                            active_round: None,
                        },
                    );
                    let _ = self.sim_tx.send(SimJob::BackfillMatchRounds {
                        db_match_id,
                        match_key,
                    });
                }
            }
        }

        if self.simulator.was_recently_active() {
            let next_until = Instant::now() + Duration::from_secs(2);
            let was_busy = self.shared.sim_busy.swap(true, Ordering::AcqRel);
            self.sim_idle_until = Some(next_until);
            if !was_busy {
                self.shared.refresh_audit_yield();
            }
            ctx.request_repaint_after(Duration::from_secs(2));
        } else if let Some(until) = self.sim_idle_until {
            let now = Instant::now();
            if now >= until {
                self.sim_idle_until = None;
                self.shared.sim_busy.store(false, Ordering::Release);
                self.shared.refresh_audit_yield();
            } else {
                ctx.request_repaint_after(until - now);
            }
        }

        let mut quit_now = false;
        if let Some(action) = settings_action {
            if action.theme_changed {
                apply_visuals(ctx, self.config.theme);
                self.sync_window_integrations(ctx, frame);
            }
            if action.language_changed {
                let next_lang = self.config.language;
                crate::i18n::set_lang(next_lang);
                self.assets.lock().unwrap().set_language(next_lang);
                self.force_re_enrich = true;
                self.cards_rx = Some(spawn_cards_loader_thread(ctx, &self.cli, next_lang));
                request_repaint_registered_overlays(ctx);
                ctx.request_repaint();
            }
            if action.logs_dir_changed {
                let next_dir = {
                    let trimmed = self.config.hs_logs_dir.trim();
                    if trimmed.is_empty() {
                        None
                    } else {
                        Some(std::path::PathBuf::from(trimmed))
                    }
                };
                *self.shared.logs_dir.write().unwrap() = next_dir;
                self.shared.log_gen.fetch_add(1, Ordering::AcqRel);
            }
            if let Some(launch) = action.launch_with_windows_toggled {
                #[cfg(windows)]
                {
                    let _ = set_launch_with_windows(launch);
                }
                #[cfg(not(windows))]
                let _ = launch;
            }
            if action.enable_logging {
                if let Some(cfg_path) = bg_log_watcher::default_log_config() {
                    match bg_log_watcher::configure_logging(&cfg_path) {
                        Ok(_) => {
                            let ok = self.shared.refresh_power_log_configured();
                            let next_status = {
                                let mut live = self.shared.live.write().unwrap();
                                let s = self.shared.compute_log_status(
                                    live.log_connected,
                                    live.hs_running,
                                    live.active_match_record.is_some(),
                                );
                                live.log_status = s;
                                live.state_revision += 1;
                                s
                            };
                            self.cached_log_status = next_status;
                            self.shared.log_gen.fetch_add(1, Ordering::AcqRel);
                            self.settings.logging_notice = Some((
                                if ok {
                                    crate::i18n::t(
                                        "Power.log enabled in log.config — restart Hearthstone if running",
                                        "Power.log включён в log.config — перезапустите Hearthstone, если игра открыта",
                                    )
                                    .to_owned()
                                } else {
                                    crate::i18n::t("Updated log.config", "log.config обновлён")
                                        .to_owned()
                                },
                                false,
                            ));
                        }
                        Err(err) => {
                            self.settings.logging_notice = Some((
                                format!(
                                    "{}: {err}",
                                    crate::i18n::t(
                                        "Failed to write log.config",
                                        "Не удалось записать log.config"
                                    )
                                ),
                                true,
                            ));
                        }
                    }
                } else {
                    self.settings.logging_notice = Some((
                        crate::i18n::t(
                            "Could not resolve Hearthstone log.config path",
                            "Не удалось определить путь к log.config Hearthstone",
                        )
                        .to_owned(),
                        true,
                    ));
                }
            }
            if action.config_changed {
                self.config_dirty_at = Some(Instant::now());
            }
            if action.open_data_dir {
                let dir = CinderConfig::app_data_dir();
                let _ = fs::create_dir_all(&dir);
                #[cfg(windows)]
                crate::windows::open_folder_in_explorer(&dir);
            }
            if action.check_updates && !self.update_state.is_busy() {
                self.update_state = UpdateState::Checking;
                spawn_manual_check(ctx.clone(), self.update_tx.clone());
            }
            if action.install_update
                && self.cached_live_record.is_none()
                && let UpdateState::Available(release) = self.update_state.clone()
            {
                let tag = release.tag_name.clone();
                self.update_state = UpdateState::Downloading {
                    tag,
                    downloaded: 0,
                    total: None,
                };
                spawn_install_update(ctx.clone(), release, self.update_tx.clone());
            }
            if action.open_releases {
                let url = match &self.update_state {
                    UpdateState::Available(info) => info.html_url.as_str(),
                    _ => RELEASES_PAGE_URL,
                };
                open_url_in_browser(url);
            }
            if action.quit_now {
                quit_now = true;
            }
        }

        if let Some(dirty_at) = self.config_dirty_at {
            let elapsed = dirty_at.elapsed();
            if elapsed < Duration::from_millis(350) {
                ctx.request_repaint_after(Duration::from_millis(360) - elapsed);
            }
        }

        if quit_now {
            if self.config_dirty_at.take().is_some() {
                let _ = self.config.save();
            }
            self.quit_requested.store(true, Ordering::Relaxed);
            self.shared.shutdown.store(true, Ordering::Relaxed);
            #[cfg(windows)]
            if let Some(mut tray) = self.tray.take() {
                tray.remove();
            }
            #[cfg(windows)]
            if self.root_hwnd != 0 {
                post_window_close(self.root_hwnd);
            }
            close_overlay_viewports(self.cli.demo, ctx);
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }

        let is_maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        if !is_maximized {
            let screen = ctx.content_rect();
            ctx.layer_painter(egui::LayerId::new(
                Order::Foreground,
                Id::new("cinder_window_border"),
            ))
            .rect_stroke(
                screen,
                CornerRadius::ZERO,
                Stroke::new(1.0, pal.hairline),
                StrokeKind::Inside,
            );
            handle_frameless_resize(ctx, screen);
        }

        self.render_overlay_viewport(ctx);
    }

    fn on_exit(&mut self) {
        if self.config_dirty_at.take().is_some() {
            let _ = self.config.save();
        }
        self.shared.shutdown.store(true, Ordering::Relaxed);
        #[cfg(windows)]
        if let Some(mut tray) = self.tray.take() {
            tray.remove();
        }
    }
}

fn spawn_cards_loader_thread(
    ctx: &egui::Context,
    cli: &CliOptions,
    lang: crate::i18n::Language,
) -> Receiver<LoadedCatalogBundle> {
    let (cards_tx, cards_rx) = channel();
    let bg_ctx = ctx.clone();
    let bg_cli = cli.clone();
    let _ = std::thread::Builder::new()
        .name("cinder-cards-loader".to_owned())
        .spawn(move || {
            let (cards_vec, card_texts_map) = load_cards_with_text(&bg_cli, lang);
            let cards = Arc::new(cards_vec);
            let card_texts = Arc::new(card_texts_map);
            let pool = Arc::new(if cards.is_empty() {
                load_bg36_pool()
            } else {
                build_pool_from_cards(&cards, &card_texts)
            });
            let _ = cards_tx.send((cards, card_texts, pool));
            bg_ctx.request_repaint_of(egui::ViewportId::ROOT);
            request_repaint_registered_overlays(&bg_ctx);
        });
    cards_rx
}

fn load_cards_with_text(
    cli: &CliOptions,
    lang: crate::i18n::Language,
) -> (Vec<Card>, HashMap<String, String>) {
    let path = cli
        .cards_path
        .clone()
        .or_else(|| CinderConfig::default_cards_path_for(lang));
    let Some(path) = path else {
        return (Vec::new(), HashMap::new());
    };
    load_cards_with_text_from_path(&path).unwrap_or_default()
}

#[cfg(test)]
fn round_needs_post_match_work(r: &super::models::RoundEntry) -> bool {
    if !r.has_combat {
        return false;
    }
    if r.predicted_win_pct.is_none() {
        return true;
    }
    if r.order_audit.is_some()
        || r.friendly_board.len() < 2
        || r.opponent_board.is_empty()
        || (r.predicted_loss_pct == Some(0.0) && r.predicted_tie_pct == Some(0.0))
    {
        return false;
    }
    let first = &r.friendly_board[0];
    let first_sig = (
        first.card_id.as_deref(),
        first.attack,
        first.health,
        first.golden,
        first.keywords.as_slice(),
    );
    r.friendly_board[1..].iter().any(|m| {
        (
            m.card_id.as_deref(),
            m.attack,
            m.health,
            m.golden,
            m.keywords.as_slice(),
        ) != first_sig
    })
}

fn load_cards_with_text_from_path(path: &Path) -> Option<(Vec<Card>, HashMap<String, String>)> {
    if path.extension().and_then(|e| e.to_str()) == Some("bin") {
        let bytes = fs::read(path).ok()?;
        let cards = bg_card_db::decode(&bytes).ok()?;
        return Some((cards, HashMap::new()));
    }
    let bytes = fs::read(path).ok()?;
    let entries = bg_card_db::import_with_text_slice(&bytes).ok()?;
    let mut cards = Vec::with_capacity(entries.len());
    let mut texts = HashMap::new();
    for (card, text) in entries {
        if let Some(text) = text
            && !text.is_empty()
        {
            texts.insert(card.id.clone(), text);
        }
        cards.push(card);
    }
    Some((cards, texts))
}

#[derive(Default)]
struct TitlebarAction {
    jump_to_live: bool,
    matches_reclicked: bool,
}

#[allow(clippy::too_many_arguments)]
fn show_cinder_titlebar(
    ctx: &egui::Context,
    active_tab: &mut Tab,
    logo_tex: Option<&egui::TextureHandle>,
    is_demo: bool,
    hs_running: bool,
    log_status: LogStatus,
    in_match: bool,
    available_update: Option<&str>,
    failed_art: usize,
    on_retry_art: impl FnOnce(),
    pal: Palette,
) -> TitlebarAction {
    let mut action = TitlebarAction::default();
    let is_maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
    let bar_h = TITLEBAR_HEIGHT;
    egui::TopBottomPanel::top("cinder_top_bar")
        .exact_height(bar_h)
        .frame(
            egui::Frame::new()
                .fill(pal.bg)
                .inner_margin(egui::Margin::ZERO),
        )
        .show(ctx, |ui| {
            let bar_rect = ui.available_rect_before_wrap();
            let y = (bar_rect.bottom() - 0.5).floor() + 0.5;
            ui.painter().line_segment(
                [
                    Pos2::new(bar_rect.left(), y),
                    Pos2::new(bar_rect.right(), y),
                ],
                Stroke::new(1.0, pal.hairline),
            );

            ui.allocate_ui_with_layout(
                Vec2::new(bar_rect.width(), bar_h - 1.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.add_space(f32::from(PAGE_PAD_X));

                    let (logo_rect, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
                    if let Some(tex) = logo_tex {
                        ui.painter().image(
                            tex.id(),
                            logo_rect,
                            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                            egui::Color32::WHITE,
                        );
                    } else {
                        paint_cinder_logo(
                            ui.painter(),
                            logo_rect,
                            pal.accent_coral,
                            pal.text_primary,
                        );
                    }
                    ui.add_space(6.0);
                    ui.label(
                        egui::RichText::new("cinder")
                            .font(sans_bold(TYPE_BRAND))
                            .color(pal.text_primary),
                    );
                    ui.add_space(14.0);
                    let (sep_rect, _) =
                        ui.allocate_exact_size(Vec2::new(1.0, 14.0), Sense::hover());
                    let sx = sep_rect.left().floor() + 0.5;
                    ui.painter().line_segment(
                        [
                            Pos2::new(sx, sep_rect.top()),
                            Pos2::new(sx, sep_rect.bottom()),
                        ],
                        Stroke::new(1.0, pal.hairline),
                    );
                    ui.add_space(14.0);

                    for (idx, tab) in Tab::ALL.into_iter().enumerate() {
                        if idx > 0 {
                            ui.add_space(18.0);
                        }
                        if nav_link(ui, tab.label(), *active_tab == tab, sans(TYPE_BODY)).clicked()
                        {
                            if tab == Tab::Matches && *active_tab == Tab::Matches {
                                action.matches_reclicked = true;
                            }
                            *active_tab = tab;
                        }
                        if tab == Tab::Matches && in_match {
                            ui.add_space(5.0);
                            let (d_r, _) = ui.allocate_exact_size(Vec2::splat(6.0), Sense::hover());
                            ui.painter()
                                .circle_filled(d_r.center(), 3.0, pal.semantic_win);
                        }
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        if window_caption_button(ui, WindowCaptionBtn::Close, pal).clicked() {
                            ctx.send_viewport_cmd(ViewportCommand::Close);
                            ctx.request_repaint();
                        }
                        let max_kind = if is_maximized {
                            WindowCaptionBtn::Restore
                        } else {
                            WindowCaptionBtn::Maximize
                        };
                        if window_caption_button(ui, max_kind, pal).clicked() {
                            ctx.send_viewport_cmd(ViewportCommand::Maximized(!is_maximized));
                        }
                        if window_caption_button(ui, WindowCaptionBtn::Minimize, pal).clicked() {
                            ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
                        }

                        ui.add_space(10.0);
                        let (r_sep, _) =
                            ui.allocate_exact_size(Vec2::new(1.0, 16.0), Sense::hover());
                        let rx = r_sep.left().floor() + 0.5;
                        ui.painter().line_segment(
                            [Pos2::new(rx, r_sep.top()), Pos2::new(rx, r_sep.bottom())],
                            Stroke::new(1.0, pal.hairline),
                        );
                        ui.add_space(12.0);

                        let (status_label, status_color, dot_color, click_target, hover_tip) =
                            if is_demo {
                                (
                                    crate::i18n::t("DEMO", "ДЕМО"),
                                    pal.accent_coral,
                                    pal.accent_coral,
                                    0_u8,
                                    "",
                                )
                            } else if hs_running && in_match {
                                (
                                    crate::i18n::t("HS: In Match", "HS: В матче"),
                                    pal.semantic_win,
                                    pal.semantic_win,
                                    2_u8,
                                    crate::i18n::t(
                                        "Jump to Live Match Overview",
                                        "Перейти к обзору текущего матча",
                                    ),
                                )
                            } else if log_status == LogStatus::PowerLogDisabled {
                                (
                                    crate::i18n::t("Logs off · Fix", "Логи выкл · Испр."),
                                    pal.semantic_warn,
                                    pal.semantic_warn,
                                    1_u8,
                                    crate::i18n::t(
                                        "Hearthstone logging is disabled in log.config — click to enable in Settings",
                                        "Логирование Hearthstone отключено в log.config — нажмите, чтобы включить в Настройках",
                                    ),
                                )
                            } else if matches!(log_status, LogStatus::NoDir | LogStatus::InvalidDir)
                            {
                                (
                                    crate::i18n::t("Logs missing · Fix", "Нет логов · Испр."),
                                    pal.semantic_warn,
                                    pal.semantic_warn,
                                    1_u8,
                                    crate::i18n::t(
                                        "Hearthstone Logs folder not found — click to configure in Settings",
                                        "Папка Logs Hearthstone не найдена — нажмите, чтобы указать в Настройках",
                                    ),
                                )
                            } else if hs_running {
                                (
                                    crate::i18n::t("HS: Running", "HS: Запущен"),
                                    pal.text_secondary,
                                    pal.semantic_win,
                                    0_u8,
                                    "",
                                )
                            } else {
                                (
                                    crate::i18n::t("HS: Not running", "HS: Не запущен"),
                                    pal.text_secondary,
                                    pal.text_muted,
                                    0_u8,
                                    "",
                                )
                            };
                        if click_target == 2 {
                            if text_action(ui, status_label, status_color, mono(TYPE_BODY))
                                .on_hover_text(hover_tip)
                                .clicked()
                            {
                                action.jump_to_live = true;
                            }
                        } else if click_target == 1 {
                            if text_action(ui, status_label, status_color, mono(TYPE_BODY))
                                .on_hover_text(hover_tip)
                                .clicked()
                            {
                                *active_tab = Tab::Settings;
                            }
                        } else {
                            ui.label(
                                egui::RichText::new(status_label)
                                    .font(mono(TYPE_BODY))
                                    .color(status_color),
                            );
                        }
                        ui.add_space(6.0);
                        let (dot_rect, _) =
                            ui.allocate_exact_size(Vec2::splat(6.0), Sense::hover());
                        ui.painter()
                            .circle_filled(dot_rect.center(), 3.0, dot_color);

                        if failed_art > 0 {
                            ui.add_space(8.0);
                            ui.label(
                                egui::RichText::new("·")
                                    .font(mono(TYPE_BODY))
                                    .color(pal.text_muted),
                            );
                            ui.add_space(8.0);
                            if text_action(
                                ui,
                                crate::i18n::t("Art offline · Retry", "Арты офлайн · Повторить"),
                                pal.semantic_warn,
                                mono(TYPE_EYEBROW),
                            )
                            .clicked()
                            {
                                on_retry_art();
                            }
                        }

                        if let Some(tag) = available_update {
                            ui.add_space(8.0);
                            ui.label(
                                egui::RichText::new("·")
                                    .font(mono(TYPE_BODY))
                                    .color(pal.text_muted),
                            );
                            ui.add_space(8.0);
                            let upd_lbl = if crate::i18n::current_lang() == crate::i18n::Language::Ru
                            {
                                format!("Обновление {tag}")
                            } else {
                                format!("Update {tag}")
                            };
                            if text_action(ui, &upd_lbl, pal.accent_coral, mono(TYPE_EYEBROW))
                                .on_hover_text(crate::i18n::t(
                                    "Click to review update in Settings",
                                    "Нажмите, чтобы обновить в Настройках",
                                ))
                                .clicked()
                            {
                                *active_tab = Tab::Settings;
                            }
                        }

                        let drag_size = ui.available_size_before_wrap();
                        if drag_size.x > 4.0 {
                            let (_, drag_resp) = ui.allocate_exact_size(
                                Vec2::new(drag_size.x, bar_h - 1.0),
                                egui::Sense::click_and_drag(),
                            );
                            if drag_resp.drag_started_by(egui::PointerButton::Primary) {
                                ctx.send_viewport_cmd(ViewportCommand::StartDrag);
                            }
                            if drag_resp.double_clicked() {
                                ctx.send_viewport_cmd(ViewportCommand::Maximized(!is_maximized));
                            }
                        }
                    });
                },
            );
        });
    action
}

fn handle_frameless_resize(ctx: &egui::Context, screen: Rect) {
    if ctx.is_using_pointer() {
        return;
    }
    let Some(pos) = ctx.input(|i| i.pointer.hover_pos()) else {
        return;
    };
    const BORDER: f32 = 5.0;
    const CORNER: f32 = 8.0;

    let near_left = pos.x <= screen.left() + BORDER;
    let near_right = pos.x >= screen.right() - BORDER;
    let near_top = pos.y <= screen.top() + BORDER;
    let near_bottom = pos.y >= screen.bottom() - BORDER;

    let in_caption_btns = pos.y < TITLEBAR_HEIGHT && pos.x >= screen.right() - 120.0;
    let dir = if pos.x <= screen.left() + CORNER && pos.y <= screen.top() + CORNER {
        Some((ResizeDirection::NorthWest, CursorIcon::ResizeNwSe))
    } else if pos.x >= screen.right() - CORNER && pos.y <= screen.top() + 3.0 {
        Some((ResizeDirection::NorthEast, CursorIcon::ResizeNeSw))
    } else if pos.x <= screen.left() + CORNER && pos.y >= screen.bottom() - CORNER {
        Some((ResizeDirection::SouthWest, CursorIcon::ResizeNeSw))
    } else if pos.x >= screen.right() - CORNER && pos.y >= screen.bottom() - CORNER {
        Some((ResizeDirection::SouthEast, CursorIcon::ResizeNwSe))
    } else if near_left {
        Some((ResizeDirection::West, CursorIcon::ResizeHorizontal))
    } else if near_right && !in_caption_btns {
        Some((ResizeDirection::East, CursorIcon::ResizeHorizontal))
    } else if near_top && !in_caption_btns {
        Some((ResizeDirection::North, CursorIcon::ResizeVertical))
    } else if near_bottom {
        Some((ResizeDirection::South, CursorIcon::ResizeVertical))
    } else {
        None
    };

    if let Some((resize_dir, icon)) = dir {
        ctx.set_cursor_icon(icon);
        if ctx.input(|i| i.pointer.primary_pressed()) {
            ctx.send_viewport_cmd(ViewportCommand::BeginResize(resize_dir));
        }
    }
}

#[cfg(windows)]
fn win32_hwnd(frame: &eframe::Frame) -> Option<isize> {
    use eframe::wgpu::rwh::{HasWindowHandle, RawWindowHandle};
    let handle = frame.window_handle().ok()?;
    let RawWindowHandle::Win32(win32) = handle.as_raw() else {
        return None;
    };
    Some(win32.hwnd.get())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hdt_overlay::pool::{CombatBarPhase, CombatOdds};

    #[test]
    fn apply_theme_binds_ui_bold_and_renders_overlay_on_first_pass() {
        let ctx = egui::Context::default();
        apply_theme(&ctx, ThemeMode::Dark);
        let game_rect = egui::Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0));
        let input = egui::RawInput {
            screen_rect: Some(game_rect),
            ..Default::default()
        };
        let mut hit = OverlayHitRegions::new();
        let odds = CombatOdds {
            win_pct: 55.0,
            tie_pct: 15.0,
            loss_pct: 30.0,
            bar_phase: CombatBarPhase::CurrentCombat,
            partial_effects: 1,
            ..Default::default()
        };
        let output = ctx.run(input, |ctx| {
            show_odds_bar_with_style(
                ctx,
                game_rect,
                OverlayPhase::Combat,
                8,
                odds,
                &[],
                None,
                1.0,
                false,
                &mut hit,
            );
        });
        assert!(!output.shapes.is_empty());
    }

    #[test]
    fn round_needs_post_match_work_skips_trivial_and_audited_rounds() {
        use super::super::models::{RoundEntry, RoundOrderAuditRow};
        use bg_state_engine::Minion;

        let make_minion = |id: &str, atk: i32| Minion {
            entity_id: 1,
            card_id: Some(id.to_owned()),
            position: 1,
            attack: Some(atk),
            health: Some(4),
            keywords: Vec::new(),
            golden: Some(false),
            tavern_tier: Some(1),
            enchantments: Vec::new(),
        };
        let base_round = || RoundEntry {
            round: 5,
            opponent_hero_id: String::new(),
            opponent_hero: "Boss".to_owned(),
            opponent_ghost: false,
            opponent_tier: 3,
            friendly_tier: 3,
            friendly_hp: 30,
            opponent_hp: 30,
            predicted_win_pct: Some(50.0),
            predicted_tie_pct: Some(10.0),
            predicted_loss_pct: Some(40.0),
            predicted_lethal_pct: None,
            predicted_death_pct: None,
            predicted_avg_dmg_dealt: None,
            predicted_avg_dmg_taken: None,
            first_attacker_win_pct: None,
            second_attacker_win_pct: None,
            pre_combat: true,
            partial_effects: 0,
            omitted_summary: String::new(),
            actual_damage: None,
            friendly_hero_power: None,
            opponent_hero_power: None,
            order_audit: None,
            friendly_board: vec![make_minion("BG_A", 5), make_minion("BG_B", 3)],
            opponent_board: vec![make_minion("BG_OPP", 6)],
            has_combat: true,
        };

        // Missing odds -> needs work.
        let mut r = base_round();
        r.predicted_win_pct = None;
        assert!(round_needs_post_match_work(&r));

        // 100% win with no audit -> trivial, skip.
        let mut r = base_round();
        r.predicted_win_pct = Some(100.0);
        r.predicted_tie_pct = Some(0.0);
        r.predicted_loss_pct = Some(0.0);
        assert!(!round_needs_post_match_work(&r));

        // Empty opponent board -> trivial, skip.
        let mut r = base_round();
        r.opponent_board.clear();
        assert!(!round_needs_post_match_work(&r));

        // 2 identical friendly minions -> unique_perms <= 1, skip.
        let mut r = base_round();
        r.friendly_board = vec![make_minion("BG_A", 5), make_minion("BG_A", 5)];
        assert!(!round_needs_post_match_work(&r));

        // 2 distinct friendly minions with loss > 0 and no audit -> needs work.
        let r = base_round();
        assert!(round_needs_post_match_work(&r));

        // Already audited -> skip.
        let mut r = base_round();
        r.order_audit = Some(RoundOrderAuditRow {
            round: 5,
            played_order: vec![0, 1],
            best_order: vec![1, 0],
            played_win_pct: 50.0,
            best_win_pct: 55.0,
            played_death_pct: 0.0,
            best_death_pct: 0.0,
            played_avg_dmg_taken: 2.0,
            best_avg_dmg_taken: 1.5,
            played_rank: 2,
            unique_perms: 2,
        });
        assert!(!round_needs_post_match_work(&r));
    }

    #[test]
    fn integrated_titlebar_renders_single_row_without_theme_toggle_or_quit() {
        fn collect_texts(shape: &egui::epaint::Shape, out: &mut Vec<(String, Rect)>) {
            match shape {
                egui::epaint::Shape::Text(t) => {
                    out.push((t.galley.text().to_owned(), t.visual_bounding_rect()));
                }
                egui::epaint::Shape::Vec(v) => {
                    for child in v {
                        collect_texts(child, out);
                    }
                }
                _ => {}
            }
        }

        for &(w, h) in &[(1280.0_f32, 720.0_f32), (1920.0_f32, 1080.0_f32)] {
            let ctx = egui::Context::default();
            apply_theme(&ctx, ThemeMode::Dark);
            let pal = Palette::dark();
            let mut active = Tab::Matches;
            let raw_input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(w, h))),
                ..Default::default()
            };
            let output = ctx.run(raw_input, |ctx| {
                show_cinder_titlebar(
                    ctx,
                    &mut active,
                    None,
                    false,
                    true,
                    LogStatus::WaitingForLog,
                    false,
                    None,
                    0,
                    || {},
                    pal,
                );
            });

            let mut texts = Vec::new();
            for cs in &output.shapes {
                collect_texts(&cs.shape, &mut texts);
            }
            for expected in ["cinder", "Analytics", "Matches", "Settings", "HS: Running"] {
                let found = texts.iter().find(|(txt, _)| txt == expected);
                assert!(found.is_some(), "{w}x{h}: missing `{expected}` in titlebar");
                let (_, bounds) = found.unwrap();
                assert!(
                    bounds.bottom() <= TITLEBAR_HEIGHT,
                    "{w}x{h}: `{expected}` extended below 36px single row ({:?})",
                    bounds
                );
            }
            assert!(
                !texts.iter().any(|(txt, _)| txt == "Simulator"),
                "{w}x{h}: standalone Simulator tab must be dropped"
            );
            assert!(
                !texts.iter().any(|(txt, _)| txt == "Quit"),
                "{w}x{h}: top bar must not contain `Quit`"
            );
        }
    }

    #[test]
    fn overlay_logical_bounds_use_client_dpi_and_detect_stale_resize_frames() {
        let client_1080p = ClientRect {
            left: 1920,
            top: 0,
            width: 1920,
            height: 1080,
            dpi: 96,
        };
        let (pos, sz) =
            client_logical_bounds(client_1080p, (client_1080p.dpi as f32 / 96.0).max(0.5));
        assert_eq!(pos, Pos2::new(1920.0, 0.0));
        assert_eq!(sz, Vec2::new(1920.0, 1080.0));
        assert!(overlay_logical_size_settled(
            client_1080p,
            Vec2::new(1920.0, 1080.0),
            1.0
        ));
        // Foreign 125% DPI frame (1536x864) must not be accepted as settled for 100%-DPI 1920x1080.
        assert!(!overlay_logical_size_settled(
            client_1080p,
            Vec2::new(1536.0, 864.0),
            1.0
        ));
        assert!(!overlay_logical_size_settled(
            client_1080p,
            Vec2::new(1.0, 1.0),
            1.0
        ));
    }

    #[test]
    fn split_overlay_geometry_and_dpi_scaling_cover_every_element() {
        let client_1080p = ClientRect {
            left: 1920,
            top: 100,
            width: 1920,
            height: 1080,
            dpi: 96,
        };
        let game_1080p = centered_16_9(Vec2::new(1920.0, 1080.0));
        let mut state = OverlayState::sample_bg36_lobby();

        // 1. Unified HUD Surface: covers game_rect whenever top HUD, counters, or card preview is active.
        state.odds.bar_phase = CombatBarPhase::CurrentCombat;
        let rail_open_left = game_1080p.right() - 220.0;
        let hud_active = compute_hud_window_rect(
            game_1080p,
            &state,
            false,
            false,
            false,
            rail_open_left,
            false,
        )
        .unwrap();
        assert_eq!(hud_active, game_1080p);

        state.odds.bar_phase = CombatBarPhase::Waiting;
        let hud_wait = compute_hud_window_rect(
            game_1080p,
            &state,
            false,
            false,
            false,
            rail_open_left,
            false,
        )
        .unwrap();
        assert_eq!(hud_wait, game_1080p);

        state.phase = OverlayPhase::GameOver;
        state.counters.clear();
        assert!(
            compute_hud_window_rect(
                game_1080p,
                &state,
                false,
                false,
                false,
                rail_open_left,
                false,
            )
            .is_none()
        );
        // Active card hover preview keeps HUD surface active even if top/counters are empty.
        assert_eq!(
            compute_hud_window_rect(
                game_1080p,
                &state,
                false,
                false,
                false,
                rail_open_left,
                true,
            ),
            Some(game_1080p)
        );

        // 2. Right Rail: Compact strip + filter wing (fixed 256x34 collapsed, fixed 256px wide open) -> Separate popover (198x524).
        let rail_collapsed = compute_rail_window_rect(game_1080p, 220.0, 34.0, true);
        assert_eq!(
            rail_collapsed.size(),
            Vec2::new(220.0 + LIVE_FILTER_WING_W, 34.0)
        );
        assert_eq!(rail_collapsed.right(), 1920.0);

        let rail_open = compute_rail_window_rect(game_1080p, 220.0, 34.0, false);
        assert_eq!(rail_open.width(), 220.0 + LIVE_FILTER_WING_W);
        assert_eq!(rail_open.bottom(), 1044.0);
        assert_eq!(rail_open.right(), 1920.0);

        let popover_rect = compute_popover_window_rect(game_1080p, 220.0, 34.0).unwrap();
        assert_eq!(popover_rect.width(), 198.0);
        assert_eq!(popover_rect.right(), 1700.0);
        assert_eq!(popover_rect.top(), 36.0);
        assert_eq!(popover_rect.bottom(), 560.0);

        // 3. Counters envelope still detects tight bounds vs hidden in GameOver/HeroSelect/empty.
        state.counters = OverlayState::sample_bg36_lobby().counters;
        state.phase = OverlayPhase::Combat;
        let counters_rect =
            compute_counters_window_rect(game_1080p, &state, rail_open_left, false).unwrap();
        assert!(counters_rect.width() >= 160.0);
        assert!(counters_rect.height() >= 56.0);
        assert!(counters_rect.right() <= game_1080p.right());

        state.phase = OverlayPhase::HeroSelect;
        assert!(compute_counters_window_rect(game_1080p, &state, rail_open_left, false).is_none());

        // 4. Physical pixel mapping at 100% DPI and 150% DPI.
        let phys_100 = subrect_to_physical_client(rail_collapsed, client_1080p, 1.0).unwrap();
        assert_eq!(phys_100.left, 1920 + (1920 - 256));
        assert_eq!(phys_100.top, 100);
        assert_eq!(phys_100.width, 256);
        assert_eq!(phys_100.height, 34);

        let client_150 = ClientRect {
            left: 0,
            top: 0,
            width: 2880,
            height: 1620,
            dpi: 144,
        };
        let phys_150 = subrect_to_physical_client(rail_collapsed, client_150, 1.5).unwrap();
        assert_eq!(phys_150.left, 2496);
        assert_eq!(phys_150.width, 384);
        assert_eq!(phys_150.height, 51);
        assert_eq!(phys_150.dpi, 144);
    }
}
