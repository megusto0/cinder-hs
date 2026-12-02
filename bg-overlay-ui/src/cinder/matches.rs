use super::assets::{
    HeroDisplayInfo, SharedAssets, attach_card_link_context_menu, classify_trinket_tint,
};
use super::match_overview::{MatchDetailRef, OverviewState, show_overview};
use super::models::{
    BackfillStatus, GameMode, HistoryStore, LiveSimPayload, LogStatus, MatchRecord,
    MatchSummaryEntry, OpenSimContext, SimJob, deduplicate_summaries, placement_color,
};
#[cfg(test)]
use super::models::{format_compact_match_date, format_compact_match_date_with_offset};
use super::patch_notes::{
    PatchBannerInfo, PatchId, PatchNotesState, historical_card_for_build,
    historical_patch_label_for_build, historical_trinket_cost_for_build, is_patch_37_2_match,
    patch_37_2_banner, show_patch_notes,
};
use super::simulator::SimulatorView;
use super::theme::{
    PAGE_PAD_X, PAGE_PAD_Y, Palette, TYPE_BODY, TYPE_CARD, TYPE_EYEBROW, TYPE_SECTION, h_hairline,
    hairline_action, mono, sans, sans_bold,
};
use crate::hdt_overlay::pool::PoolCard;
use crate::i18n::{Language, current_lang, ru_plural, t};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Id, Order, Pos2, Rect, Sense, Stroke, StrokeKind,
    Vec2,
};
use std::{
    collections::HashMap,
    sync::{Arc, atomic::AtomicU64, mpsc::Sender},
};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum ModeFilter {
    #[default]
    Solo,
    #[allow(dead_code)]
    Duos,
}

#[derive(Default)]
pub struct MatchesOutput {
    pub load_review_live: Option<(String, u32, OpenSimContext)>,
    pub load_review_stored: Option<(i64, String, u32, OpenSimContext)>,
    pub request_detail: Option<i64>,
    pub backfill_match: Option<(i64, String)>,
    pub clear_review_session: bool,
    pub open_settings: bool,
}

fn expand_key(m: &MatchSummaryEntry, fallback_idx: usize) -> String {
    if !m.match_key.is_empty() {
        m.match_key.clone()
    } else if m.is_live {
        "live".to_owned()
    } else if let Some(id) = m.db_id {
        format!("db:{id}")
    } else {
        format!(
            "transient:{}:{}:{fallback_idx}",
            m.timestamp_secs, m.hero_card_id
        )
    }
}

#[derive(Clone, PartialEq, Eq)]
struct FilterCacheKey {
    history_rev: u64,
    live_rev: u64,
    has_live: bool,
    search: String,
    mode: ModeFilter,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RowSource {
    Live,
    History(usize),
    PatchNote(PatchId),
}

#[derive(Default)]
pub struct MatchesView {
    pub search: String,
    pub mode: ModeFilter,
    list_scroll_offset: f32,
    restore_scroll_pending: bool,
    overview: Option<OverviewState>,
    patch_notes: Option<PatchNotesState>,
    sandbox_open: bool,
    sandbox_drawer_open: bool,
    cache_key: Option<FilterCacheKey>,
    cached_rows: Vec<(String, RowSource)>,
    cached_match_count: usize,
    cached_show_mmr: bool,
    pub(crate) cache_rebuilds: u64,
    pub(crate) last_laid_out_rows: usize,
}

impl MatchesView {
    pub fn open_overview_match_key(&self) -> Option<&str> {
        self.overview.as_ref().map(|o| o.match_key.as_str())
    }

    pub fn open_live_overview(&mut self, match_key: &str) {
        self.sandbox_open = false;
        self.patch_notes = None;
        self.overview = Some(OverviewState::new(match_key.to_owned()));
    }

    pub fn request_return_to_list(&mut self, sim_has_edits: bool) -> bool {
        if self.sandbox_open {
            self.sandbox_open = false;
            self.restore_scroll_pending = true;
            return true;
        }
        if self.patch_notes.is_some() {
            self.patch_notes = None;
            self.restore_scroll_pending = true;
            return true;
        }
        if let Some(ov) = self.overview.as_mut() {
            if ov.request_back(sim_has_edits) {
                self.overview = None;
                self.restore_scroll_pending = true;
                return true;
            }
            return false;
        }
        false
    }

    #[allow(clippy::too_many_arguments)]
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        live_summary: Option<&MatchSummaryEntry>,
        live_record: Option<&MatchRecord>,
        live_sim: Option<&LiveSimPayload>,
        live_rev: u64,
        history: &HistoryStore,
        sim: &mut SimulatorView,
        pool: &[PoolCard],
        sim_tx: &Sender<SimJob>,
        sim_gen: &AtomicU64,
        assets: &mut SharedAssets,
        backfill_status: &HashMap<String, BackfillStatus>,
        pending_round_odds: &std::collections::HashSet<(String, u32)>,
        history_loading: bool,
        migration_progress: Option<(u64, u64, bool)>,
        log_status: LogStatus,
    ) -> MatchesOutput {
        let pal = Palette::of(ui.ctx());
        let mut output = MatchesOutput::default();
        self.last_laid_out_rows = 0;

        if self.sandbox_open {
            let mut back_from_sandbox = false;
            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(pal.bg).inner_margin(0))
                .show_inside(ui, |ui| {
                    back_from_sandbox = sim.show_sandbox(
                        ui,
                        &mut self.sandbox_drawer_open,
                        assets,
                        pool,
                        sim_tx,
                        sim_gen,
                        pal,
                    );
                });
            if back_from_sandbox {
                self.sandbox_open = false;
                self.restore_scroll_pending = true;
                output.clear_review_session = true;
            }
            return output;
        }

        if self.patch_notes.is_some() {
            let pal = Palette::of(ui.ctx());
            let back = {
                let state = self
                    .patch_notes
                    .as_mut()
                    .expect("checked patch_notes.is_some");
                show_patch_notes(ui, state, assets, pal)
            };
            if back {
                self.patch_notes = None;
                self.restore_scroll_pending = true;
            }
            return output;
        }

        if self.overview.is_some() {
            let overview_key = self
                .overview
                .as_ref()
                .map(|o| o.match_key.clone())
                .unwrap_or_default();
            let live_hit = live_summary.filter(|ls| ls.match_key == overview_key);
            let hist_hit = history.find_by_key(&overview_key).map(Arc::as_ref);
            let target_summary = live_hit.or(hist_hit);

            if let Some(summary) = target_summary {
                let is_live_summary = summary.is_live && live_record.is_some();
                let detail_ref = if is_live_summary {
                    live_record.map(MatchDetailRef::from_record)
                } else if let Some(db_id) = summary.db_id {
                    if let Some(d) = history.peek_detail(db_id) {
                        Some(MatchDetailRef::from_detail(d.as_ref()))
                    } else {
                        output.request_detail = Some(db_id);
                        None
                    }
                } else {
                    history
                        .demo_detail(&summary.match_key)
                        .map(|d| MatchDetailRef::from_detail(d.as_ref()))
                };

                let source_rev = if is_live_summary {
                    live_rev
                } else {
                    history.rev() ^ history.detail_rev().rotate_left(17)
                };
                let mut bf_status = backfill_status.get(&summary.match_key).copied();
                let ov_state = self.overview.as_mut().expect("checked is_some");
                if let Some(selected_rd) = ov_state.selected_round(detail_ref.as_ref())
                    && pending_round_odds.contains(&(summary.match_key.clone(), selected_rd))
                {
                    bf_status
                        .get_or_insert_with(BackfillStatus::default)
                        .active_round = Some(selected_rd);
                }
                let ov_out = show_overview(
                    ui,
                    summary,
                    detail_ref,
                    if is_live_summary { live_sim } else { None },
                    source_rev,
                    ov_state,
                    sim,
                    pool,
                    sim_tx,
                    sim_gen,
                    assets,
                    bf_status,
                    pal,
                );
                output.load_review_live = ov_out.load_review_live;
                output.load_review_stored = ov_out.load_review_stored;
                output.backfill_match = ov_out.backfill_match;
                output.clear_review_session = ov_out.clear_review_session;
                if ov_out.back {
                    self.overview = None;
                    self.restore_scroll_pending = true;
                }
                return output;
            } else {
                // Match disappeared on history reload: return to list silently.
                self.overview = None;
                self.restore_scroll_pending = true;
                output.clear_review_session = true;
            }
        }

        let mut enter_sandbox = false;
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(pal.bg)
                    .inner_margin(egui::Margin::symmetric(PAGE_PAD_X, PAGE_PAD_Y)),
            )
            .show_inside(ui, |ui| {
                let entries = history.entries();
                if live_summary.is_none() && entries.is_empty() {
                    let (empty_msg, needs_log_setup) = if history_loading {
                        (
                            t("Loading match history…", "Загрузка истории матчей…"),
                            false,
                        )
                    } else if log_status == LogStatus::PowerLogDisabled {
                        (
                            t(
                                "Hearthstone logging is disabled — enable Power.log in Settings to record matches",
                                "Логирование Hearthstone отключено — включите Power.log в Настройках для записи матчей",
                            ),
                            true,
                        )
                    } else if matches!(log_status, LogStatus::NoDir | LogStatus::InvalidDir) {
                        (
                            t(
                                "Hearthstone Logs folder not found — configure it in Settings to record matches",
                                "Папка Logs Hearthstone не найдена — укажите её в Настройках для записи матчей",
                            ),
                            true,
                        )
                    } else {
                        (
                            t(
                                "No matches recorded yet — play a game with Hearthstone open",
                                "Матчей пока нет — сыграйте партию с открытым Hearthstone",
                            ),
                            false,
                        )
                    };
                    ui.centered_and_justified(|ui| {
                        ui.vertical_centered(|ui| {
                            ui.label(
                                egui::RichText::new(empty_msg)
                                    .font(sans(TYPE_BODY))
                                    .color(pal.text_muted),
                            );
                            if !history_loading {
                                ui.add_space(10.0);
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 10.0;
                                    if needs_log_setup
                                        && hairline_action(
                                            ui,
                                            t("Open Settings", "Открыть настройки"),
                                            true,
                                            true,
                                        )
                                        .clicked()
                                    {
                                        output.open_settings = true;
                                    }
                                    if hairline_action(
                                        ui,
                                        t("Open Sandbox", "Песочница"),
                                        false,
                                        true,
                                    )
                                    .clicked()
                                    {
                                        enter_sandbox = true;
                                    }
                                    if hairline_action(
                                        ui,
                                        t("Season 15 Patch Notes", "Патчноут 15 сезона"),
                                        false,
                                        true,
                                    )
                                    .clicked()
                                    {
                                        self.patch_notes = Some(PatchNotesState::new_37_2());
                                    }
                                });
                            }
                        });
                    });
                    return;
                }

                let query = self.search.trim().to_lowercase();
                let want_key = FilterCacheKey {
                    history_rev: history.rev(),
                    live_rev,
                    has_live: live_summary.is_some(),
                    search: query.clone(),
                    mode: self.mode,
                };
                if self.cache_key.as_ref() != Some(&want_key) {
                    self.rebuild_filter_cache(want_key, live_summary, entries);
                }

                let failed_upgrades = history.failed_migration_count();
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
                                    .font(sans(TYPE_BODY))
                                    .hint_text(
                                        egui::RichText::new(t(
                                            "Search hero, minion, tribe…",
                                            "Поиск: герой, существо, раса…",
                                        ))
                                        .color(pal.text_muted),
                                    ),
                            );
                        });

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if hairline_action(ui, t("Sandbox", "Песочница"), false, true).clicked() {
                            enter_sandbox = true;
                        }
                        let match_noun = match current_lang() {
                            Language::En => {
                                if self.cached_match_count == 1 {
                                    "match"
                                } else {
                                    "matches"
                                }
                            }
                            Language::Ru => ru_plural(
                                self.cached_match_count as u64,
                                "матч",
                                "матча",
                                "матчей",
                            ),
                        };
                        ui.label(
                            egui::RichText::new(format!(
                                "{} {match_noun}",
                                self.cached_match_count
                            ))
                            .font(mono(TYPE_BODY))
                            .color(pal.text_muted),
                        );
                    });
                });

                if migration_progress.is_some() || failed_upgrades > 0 {
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 12.0;
                        if let Some((done, total, paused)) = migration_progress {
                            let msg = if paused {
                                if current_lang() == Language::Ru {
                                    format!("Обновление {done} / {total} · пауза во время матча")
                                } else {
                                    format!("Upgrading {done} / {total} · paused during match")
                                }
                            } else if current_lang() == Language::Ru {
                                format!("Обновление {done} / {total}…")
                            } else {
                                format!("Upgrading {done} / {total}…")
                            };
                            ui.label(
                                egui::RichText::new(msg)
                                    .font(mono(TYPE_EYEBROW))
                                    .color(pal.text_muted),
                            );
                        } else if failed_upgrades > 0 {
                            let msg = if current_lang() == Language::Ru {
                                format!(
                                    "Не удалось обновить {failed_upgrades} {}",
                                    ru_plural(failed_upgrades as u64, "матч", "матча", "матчей")
                                )
                            } else {
                                format!(
                                    "{failed_upgrades} {} couldn't be upgraded",
                                    if failed_upgrades == 1 {
                                        "match"
                                    } else {
                                        "matches"
                                    }
                                )
                            };
                            ui.label(
                                egui::RichText::new(msg)
                                    .font(mono(TYPE_EYEBROW))
                                    .color(pal.semantic_warn),
                            );
                        }
                    });
                }

                ui.add_space(10.0);

                let avail_w = ui.available_width().max(760.0);
                let show_mmr = self.cached_show_mmr;
                let cols = TableCols::compute(avail_w, show_mmr);

                let (hdr_rect, _) =
                    ui.allocate_exact_size(Vec2::new(avail_w, 22.0), Sense::hover());
                if ui.is_rect_visible(hdr_rect) {
                    let p = ui.painter();
                    let bx = hdr_rect.left();
                    let y = hdr_rect.center().y;
                    p.text(
                        Pos2::new(bx + cols.place_x + cols.place_w * 0.5, y),
                        Align2::CENTER_CENTER,
                        t("PLACE", "МЕСТО"),
                        mono(TYPE_EYEBROW),
                        pal.text_muted,
                    );
                    p.text(
                        Pos2::new(bx + cols.hero_x, y),
                        Align2::LEFT_CENTER,
                        t("HERO", "ГЕРОЙ"),
                        mono(TYPE_EYEBROW),
                        pal.text_muted,
                    );
                    if cols.show_mmr {
                        p.text(
                            Pos2::new(bx + cols.mmr_right_x, y),
                            Align2::RIGHT_CENTER,
                            "MMR",
                            mono(TYPE_EYEBROW),
                            pal.text_muted,
                        );
                    }
                    p.text(
                        Pos2::new(bx + cols.board_x, y),
                        Align2::LEFT_CENTER,
                        t("FINAL BOARD", "ФИНАЛЬНЫЙ СТОЛ"),
                        mono(TYPE_EYEBROW),
                        pal.text_muted,
                    );
                    p.text(
                        Pos2::new(bx + cols.mods_x, y),
                        Align2::LEFT_CENTER,
                        t("MODIFIERS", "ЭФФЕКТЫ"),
                        mono(TYPE_EYEBROW),
                        pal.text_muted,
                    );
                    p.text(
                        Pos2::new(bx + cols.tribe_x, y),
                        Align2::LEFT_CENTER,
                        t("TRIBE", "РАСА"),
                        mono(TYPE_EYEBROW),
                        pal.text_muted,
                    );
                    p.text(
                        Pos2::new(bx + cols.dur_right_x, y),
                        Align2::RIGHT_CENTER,
                        t("DURATION", "ВРЕМЯ"),
                        mono(TYPE_EYEBROW),
                        pal.text_muted,
                    );
                }
                h_hairline(ui, pal.hairline);

                if self.cached_rows.is_empty() {
                    egui::ScrollArea::vertical()
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.add_space(24.0);
                            ui.centered_and_justified(|ui| {
                                ui.label(
                                    egui::RichText::new(t(
                                        "No matches match current filters.",
                                        "Нет матчей, подходящих под фильтр.",
                                    ))
                                    .font(sans(TYPE_BODY))
                                    .color(pal.text_muted),
                                );
                            });
                        });
                    return;
                }

                let token_gap = (cols.board_w * 0.014).clamp(6.0, 14.0);
                let token_w = ((cols.board_w - 6.0 * token_gap) / 7.0).clamp(36.0, 220.0);
                let token_h = token_w * 1.2;
                let row_h = (token_h + 14.0).max(86.0);

                let mut scroll_area = egui::ScrollArea::vertical()
                    .id_salt("cinder_matches_list")
                    .auto_shrink([false, false]);
                if self.restore_scroll_pending {
                    scroll_area = scroll_area.vertical_scroll_offset(self.list_scroll_offset);
                    self.restore_scroll_pending = false;
                }

                let mut clicked_overview: Option<(String, Option<i64>, bool)> = None;
                let mut clicked_patch: Option<PatchId> = None;
                let scroll_out = scroll_area.show_rows(
                    ui,
                    row_h,
                    self.cached_rows.len(),
                    |ui, row_range| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        self.last_laid_out_rows = 0;
                        for row_idx in row_range {
                            self.last_laid_out_rows += 1;
                            let (key, src) = &self.cached_rows[row_idx];
                            let m_opt = match *src {
                                RowSource::Live => live_summary,
                                RowSource::History(idx) => entries.get(idx).map(Arc::as_ref),
                                RowSource::PatchNote(patch_id) => {
                                    let _ = patch_id;
                                    let banner = patch_37_2_banner(row_idx == 0);
                                    if paint_patch_note_row(ui, avail_w, row_h, &cols, banner, pal) {
                                        clicked_patch = Some(patch_id);
                                    }
                                    continue;
                                }
                            };
                            let Some(m) = m_opt else {
                                continue;
                            };
                            if paint_summary_row(ui, m, avail_w, row_h, &cols, assets, pal) {
                                clicked_overview = Some((key.clone(), m.db_id, m.is_live));
                            }
                        }
                    },
                );
                self.list_scroll_offset = scroll_out.state.offset.y;

                if let Some(patch_id) = clicked_patch {
                    self.patch_notes = Some(match patch_id {
                        PatchId::Patch37_2 => PatchNotesState::new_37_2(),
                        PatchId::Patch36_6_3 => PatchNotesState::new_36_6_3(),
                    });
                } else if let Some((key, db_id_opt, is_live)) = clicked_overview {
                    self.overview = Some(OverviewState::new(key));
                    if !is_live
                        && let Some(db_id) = db_id_opt
                        && history.peek_detail(db_id).is_none()
                    {
                        output.request_detail = Some(db_id);
                    }
                }
            });

        if enter_sandbox {
            self.sandbox_open = true;
            self.sandbox_drawer_open = true;
            self.overview = None;
            sim.clear_sandbox(sim_gen);
        }

        output
    }

    fn rebuild_filter_cache(
        &mut self,
        key: FilterCacheKey,
        live_summary: Option<&MatchSummaryEntry>,
        entries: &[Arc<MatchSummaryEntry>],
    ) {
        self.cache_rebuilds += 1;
        let query = key.search.as_str();
        let matches_filter = |m: &MatchSummaryEntry| -> bool {
            if m.mode != GameMode::Solo {
                return false;
            }
            query.is_empty() || m.search_haystack.contains(query)
        };

        let index_by_ptr: std::collections::HashMap<usize, usize> = entries
            .iter()
            .enumerate()
            .map(|(i, e)| (Arc::as_ptr(e) as usize, i))
            .collect();

        let deduped = deduplicate_summaries(live_summary, entries);
        let mut live_rows: Vec<(String, RowSource)> = Vec::new();
        let mut hist_rows: Vec<(usize, String, RowSource, i64, i64)> = Vec::new();
        let mut show_mmr = false;

        for (idx, m) in deduped.into_iter().enumerate() {
            if !matches_filter(m) {
                continue;
            }
            if m.mmr_after.is_some() {
                show_mmr = true;
            }
            let row_key = expand_key(m, idx);
            if m.is_live {
                live_rows.push((row_key, RowSource::Live));
            } else if let Some(&hist_idx) =
                index_by_ptr.get(&(m as *const MatchSummaryEntry as usize))
            {
                hist_rows.push((
                    idx,
                    row_key,
                    RowSource::History(hist_idx),
                    m.timestamp_secs,
                    m.db_id.unwrap_or(0),
                ));
            }
        }
        hist_rows.sort_by(|a, b| {
            b.3.cmp(&a.3)
                .then_with(|| b.4.cmp(&a.4))
                .then_with(|| a.0.cmp(&b.0))
        });

        self.cached_match_count = live_rows.len() + hist_rows.len();
        self.cached_rows.clear();
        self.cached_rows.reserve(self.cached_match_count + 1);
        self.cached_rows.extend(live_rows);
        self.cached_rows
            .extend(hist_rows.into_iter().map(|(_, k, src, _, _)| (k, src)));
        if query.is_empty() && !self.cached_rows.is_empty() {
            let first_pre_37_2 = self.cached_rows.iter().position(|(_, src)| match *src {
                RowSource::Live => live_summary.is_some_and(|m| !is_patch_37_2_match(m)),
                RowSource::History(idx) => {
                    entries.get(idx).is_some_and(|m| !is_patch_37_2_match(m))
                }
                RowSource::PatchNote(_) => false,
            });
            if let Some(pos) = first_pre_37_2 {
                self.cached_rows.insert(
                    pos,
                    (
                        "patch:37.2".to_owned(),
                        RowSource::PatchNote(PatchId::Patch37_2),
                    ),
                );
            }
        }
        self.cached_show_mmr = show_mmr;
        self.cache_key = Some(key);
    }
}

/// Renders a Battlegrounds patch-release banner/divider row in the Matches list.
/// Sits above all matches until the first match in the new patch is recorded, then
/// sits at the `hs_build` transition boundary below newer matches.
fn paint_patch_note_row(
    ui: &mut egui::Ui,
    avail_w: f32,
    row_h: f32,
    cols: &TableCols,
    banner: PatchBannerInfo,
    pal: Palette,
) -> bool {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(avail_w, row_h), Sense::click());
    if !ui.is_rect_visible(rect) {
        return response.clicked();
    }
    let p = ui.painter();
    if response.hovered() {
        p.rect_filled(rect, CornerRadius::ZERO, pal.hover_bg);
    }
    p.line_segment(
        [
            Pos2::new(rect.left(), rect.bottom()),
            Pos2::new(rect.right(), rect.bottom()),
        ],
        Stroke::new(1.0, pal.row_hairline),
    );
    p.text(
        Pos2::new(rect.left() + cols.place_w * 0.5, rect.center().y),
        Align2::CENTER_CENTER,
        banner.version,
        mono(TYPE_BODY),
        pal.accent_coral,
    );

    let content_x = rect.left() + cols.hero_x;
    p.rect_filled(
        Rect::from_min_size(
            Pos2::new(content_x, rect.top()),
            Vec2::new(2.0, rect.height()),
        ),
        CornerRadius::ZERO,
        pal.accent_coral,
    );

    let badge_rect = Rect::from_min_size(
        Pos2::new(content_x + 14.0, rect.center().y - 11.0),
        Vec2::new(92.0, 22.0),
    );
    p.rect(
        badge_rect,
        CornerRadius::ZERO,
        pal.coral_fill,
        Stroke::new(1.0, pal.accent_coral),
        StrokeKind::Inside,
    );
    p.text(
        badge_rect.center(),
        Align2::CENTER_CENTER,
        banner.badge,
        mono(TYPE_EYEBROW),
        pal.accent_coral,
    );

    let cta_lbl = t("Open patch notes →", "Открыть описание →");
    let cta_color = if response.hovered() {
        pal.text_primary
    } else {
        pal.accent_coral
    };
    let cta_g = p.layout_no_wrap(cta_lbl.to_owned(), sans_bold(TYPE_BODY), cta_color);
    let cta_left = rect.right() - 16.0 - cta_g.size().x;
    p.galley(
        Pos2::new(cta_left, rect.center().y - cta_g.size().y * 0.5),
        cta_g,
        cta_color,
    );

    let text_x = badge_rect.right() + 14.0;
    let max_text_w = (cta_left - 16.0 - text_x).max(120.0);
    let title_disp = truncate_with_ellipsis(p, banner.title, sans_bold(TYPE_CARD), max_text_w);
    let sub_disp = truncate_with_ellipsis(p, banner.subtitle, mono(TYPE_EYEBROW), max_text_w);
    p.text(
        Pos2::new(text_x, rect.center().y - 10.0),
        Align2::LEFT_CENTER,
        title_disp,
        sans_bold(TYPE_CARD),
        pal.text_primary,
    );
    p.text(
        Pos2::new(text_x, rect.center().y + 10.0),
        Align2::LEFT_CENTER,
        sub_disp,
        mono(TYPE_EYEBROW),
        pal.text_muted,
    );

    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

#[allow(clippy::too_many_arguments)]
fn paint_summary_row(
    ui: &mut egui::Ui,
    m: &MatchSummaryEntry,
    avail_w: f32,
    row_h: f32,
    cols: &TableCols,
    assets: &mut SharedAssets,
    pal: Palette,
) -> bool {
    let token_gap = (cols.board_w * 0.014).clamp(6.0, 14.0);
    let token_w = ((cols.board_w - 6.0 * token_gap) / 7.0).clamp(36.0, 220.0);
    let token_h = token_w * 1.2;
    let portrait_h = (row_h * 0.62).clamp(52.0, 72.0);
    let portrait_w = (portrait_h * (48.0 / 56.0)).round();
    let sub_color = pal.text_secondary;

    let (row_rect, mut row_resp) =
        ui.allocate_exact_size(Vec2::new(avail_w, row_h), Sense::click());
    let clicked = row_resp.clicked();

    if ui.is_rect_visible(row_rect) {
        let hovered = row_resp.hovered();
        if hovered {
            ui.painter()
                .rect_filled(row_rect, CornerRadius::ZERO, pal.hover_bg);
        }

        let bx = row_rect.left();
        let cy = row_rect.center().y;

        let accent_bar_color = if m.is_live {
            pal.accent_coral
        } else if m.is_incomplete {
            pal.text_muted
        } else {
            placement_color(pal, m.mode, m.placement, m.is_incomplete, m.is_live)
        };
        let accent_bar_rect = Rect::from_min_size(
            Pos2::new(row_rect.left(), row_rect.top() + 4.0),
            Vec2::new(2.0, (row_rect.height() - 8.0).max(1.0)),
        );
        ui.painter()
            .rect_filled(accent_bar_rect, CornerRadius::ZERO, accent_bar_color);

        let p = ui.painter();
        let place_cx = bx + cols.place_x + cols.place_w * 0.5;
        let mut incomplete_pill_rect = None;
        if m.is_live {
            let badge_rect = Rect::from_center_size(Pos2::new(place_cx, cy), Vec2::new(42.0, 18.0));
            p.rect(
                badge_rect,
                CornerRadius::ZERO,
                pal.coral_fill,
                Stroke::new(1.0, pal.accent_coral),
                StrokeKind::Inside,
            );
            p.text(
                badge_rect.center(),
                Align2::CENTER_CENTER,
                t("LIVE", "ИДЁТ"),
                mono(TYPE_EYEBROW),
                pal.accent_coral,
            );
        } else if m.is_incomplete {
            let pill_rect = Rect::from_center_size(Pos2::new(place_cx, cy), Vec2::new(44.0, 18.0));
            p.rect(
                pill_rect,
                CornerRadius::ZERO,
                pal.surface,
                Stroke::new(1.0, pal.hairline),
                StrokeKind::Inside,
            );
            p.text(
                pill_rect.center(),
                Align2::CENTER_CENTER,
                t("INC", "НЕП."),
                mono(TYPE_EYEBROW),
                pal.text_muted,
            );
            incomplete_pill_rect = Some(pill_rect);
        } else {
            let place_label = match m.placement {
                Some(pl) => format!("#{pl}"),
                None => "—".to_owned(),
            };
            let place_color = placement_color(pal, m.mode, m.placement, m.is_incomplete, m.is_live);
            p.text(
                Pos2::new(place_cx, cy),
                Align2::CENTER_CENTER,
                place_label,
                mono(TYPE_SECTION),
                place_color,
            );
        }

        let hero_cell_rect = Rect::from_min_size(
            Pos2::new(bx + cols.hero_x, row_rect.top() + 4.0),
            Vec2::new(cols.hero_w, row_h - 8.0),
        );
        let portrait_rect = Rect::from_min_size(
            Pos2::new(bx + cols.hero_x, cy - portrait_h * 0.5),
            Vec2::new(portrait_w, portrait_h),
        );
        assets.paint_hero_portrait(ui, portrait_rect, &m.hero_card_id, pal);

        let hero_info = assets.hero_display_info(&m.hero_card_id, &m.hero);
        let text_x = portrait_rect.right() + 11.0;
        let text_right = bx + cols.hero_x + cols.hero_w - 4.0;
        let text_max_w = (text_right - text_x).max(80.0);

        let p = ui.painter();
        let mut lul_hover: Option<(Rect, &str)> = None;
        let mut name_max_w = text_max_w;
        if let Some(ref receipt) = m.order_lul_receipt {
            let pill_galley = p.layout_no_wrap(
                t("Order LUL", "Ошибка пор.").to_owned(),
                mono(9.5),
                pal.accent_coral,
            );
            let pill_w = pill_galley.size().x + 8.0;
            let pill_y = cy - 10.0;
            let pill_rect = Rect::from_min_size(
                Pos2::new(text_right - pill_w, pill_y - 7.5),
                Vec2::new(pill_w, 15.0),
            );
            p.rect(
                pill_rect,
                CornerRadius::ZERO,
                pal.coral_fill,
                Stroke::new(1.0, pal.accent_coral),
                StrokeKind::Inside,
            );
            p.galley(
                Pos2::new(pill_rect.left() + 4.0, pill_y - pill_galley.size().y * 0.5),
                pill_galley,
                pal.accent_coral,
            );
            name_max_w = (text_max_w - pill_w - 6.0).max(56.0);
            lul_hover = Some((pill_rect, receipt.as_str()));
        }

        let hero_label = if m.hero_base_name.is_empty() || m.hero_base_name == m.hero_card_id {
            hero_info.base_name.as_str()
        } else {
            m.hero_base_name.as_str()
        };
        let display_hero_name =
            truncate_with_ellipsis(p, hero_label, sans_bold(TYPE_CARD), name_max_w);
        p.text(
            Pos2::new(text_x, cy - 10.0),
            Align2::LEFT_CENTER,
            display_hero_name,
            sans_bold(TYPE_CARD),
            pal.text_primary,
        );

        let rds = format!(
            "{} {}",
            m.rounds_count,
            match current_lang() {
                Language::En => {
                    if m.rounds_count == 1 { "rd" } else { "rds" }
                }
                Language::Ru => "р.",
            }
        );
        let patch_suffix = historical_patch_label_for_build(m.hs_build)
            .map(|v| format!(" · {v}"))
            .unwrap_or_default();
        let sub_raw = if m.is_live {
            format!("{} · {rds}{patch_suffix}", m.mode.label())
        } else {
            format!(
                "{} · {} · {rds}{patch_suffix}",
                m.compact_date_label,
                m.mode.label()
            )
        };
        let sub_text = truncate_with_ellipsis(p, &sub_raw, mono(TYPE_BODY), text_max_w);
        p.text(
            Pos2::new(text_x, cy + 10.0),
            Align2::LEFT_CENTER,
            sub_text,
            mono(TYPE_BODY),
            sub_color,
        );

        if cols.show_mmr {
            match m.mmr_after {
                Some(mmr) => {
                    p.text(
                        Pos2::new(bx + cols.mmr_right_x, cy - 8.0),
                        Align2::RIGHT_CENTER,
                        format!("{mmr}"),
                        mono(TYPE_BODY),
                        pal.text_primary,
                    );
                    if let Some(delta) = m.mmr_delta {
                        let delta_color = if delta >= 0 {
                            pal.semantic_win
                        } else {
                            pal.semantic_loss
                        };
                        p.text(
                            Pos2::new(bx + cols.mmr_right_x, cy + 9.0),
                            Align2::RIGHT_CENTER,
                            format!("{delta:+}"),
                            mono(TYPE_EYEBROW),
                            delta_color,
                        );
                    }
                }
                None => {
                    p.text(
                        Pos2::new(bx + cols.mmr_right_x, cy),
                        Align2::RIGHT_CENTER,
                        "—",
                        mono(TYPE_BODY),
                        pal.text_muted,
                    );
                }
            }
        }

        p.text(
            Pos2::new(bx + cols.tribe_x, cy),
            Align2::LEFT_CENTER,
            m.tribe.label(),
            sans(TYPE_BODY),
            pal.text_secondary,
        );
        p.text(
            Pos2::new(bx + cols.dur_right_x, cy),
            Align2::RIGHT_CENTER,
            format!("{:02}:{:02}", m.duration_mins, m.duration_secs),
            mono(TYPE_BODY),
            pal.text_secondary,
        );

        let mut link_card: Option<(&str, bool)> = None;
        let board_top = cy - token_h * 0.5;
        if m.final_board.is_empty() {
            p.text(
                Pos2::new(bx + cols.board_x, cy),
                Align2::LEFT_CENTER,
                t("Empty board", "Пустой стол"),
                sans(TYPE_BODY),
                pal.text_muted,
            );
        } else {
            for (idx, minion) in m.final_board.iter().take(7).enumerate() {
                let tx = bx + cols.board_x + idx as f32 * (token_w + token_gap);
                let token_rect =
                    Rect::from_min_size(Pos2::new(tx, board_top), Vec2::new(token_w, token_h));
                assets.paint_minion_token_in_rect_with_build(
                    ui,
                    token_rect,
                    minion,
                    false,
                    Some(m.hs_build),
                );
                if ui.rect_contains_pointer(token_rect) {
                    if let Some(cid) = minion.card_id.as_deref() {
                        let is_g = minion.golden == Some(true) || cid.ends_with("_G");
                        link_card = Some((cid, is_g));
                    }
                    assets.show_card_preview_tooltip_with_build(
                        ui.ctx(),
                        token_rect,
                        minion,
                        Some(m.hs_build),
                    );
                }
            }
        }

        let mut minor_tw: Vec<&str> = Vec::new();
        let mut major_tw: Vec<&str> = Vec::new();
        let mut standard_mods: Vec<&str> = Vec::new();
        for cid in &m.friendly_mods {
            match m.timewarp_tier_for(cid, assets.cards()) {
                Some(bg_state_engine::TimewarpTier::Minor) => minor_tw.push(cid.as_str()),
                Some(bg_state_engine::TimewarpTier::Major) => major_tw.push(cid.as_str()),
                None => standard_mods.push(cid.as_str()),
            }
        }
        let has_timewarps = !minor_tw.is_empty() || !major_tw.is_empty();
        if m.friendly_mods.is_empty() {
            ui.painter().text(
                Pos2::new(bx + cols.mods_x, cy),
                Align2::LEFT_CENTER,
                "—",
                mono(TYPE_BODY),
                pal.text_muted,
            );
        } else if has_timewarps {
            let is_light = pal.bg.r() > 128;
            let minor_lbl_color = if is_light {
                Color32::from_rgb(14, 122, 168)
            } else {
                Color32::from_rgb(90, 200, 250)
            };
            let major_lbl_color = if is_light {
                Color32::from_rgb(168, 108, 0)
            } else {
                Color32::from_rgb(245, 183, 59)
            };
            let mut groups: Vec<(
                bg_state_engine::TimewarpTier,
                &'static str,
                Color32,
                &[&str],
            )> = Vec::with_capacity(2);
            if !minor_tw.is_empty() {
                groups.push((
                    bg_state_engine::TimewarpTier::Minor,
                    "T6",
                    minor_lbl_color,
                    &minor_tw,
                ));
            }
            if !major_tw.is_empty() {
                groups.push((
                    bg_state_engine::TimewarpTier::Major,
                    "T9",
                    major_lbl_color,
                    &major_tw,
                ));
            }
            let mod_gap = 4.0_f32;
            let label_w = 18.0_f32;
            let grid_rows = groups.len();
            let max_slots_in_row = groups
                .iter()
                .map(|(_, _, _, items)| items.len().min(3))
                .max()
                .unwrap_or(1);
            let max_by_h =
                (row_h - 10.0 - mod_gap * (grid_rows.saturating_sub(1)) as f32) / grid_rows as f32;
            let avail_tiles_w = (cols.mods_w - label_w - 4.0).max(48.0);
            let max_by_w = (avail_tiles_w - mod_gap * (max_slots_in_row.saturating_sub(1)) as f32)
                / max_slots_in_row as f32;
            let mod_sz = max_by_h.min(max_by_w).clamp(24.0, 44.0);
            let cluster_h =
                grid_rows as f32 * mod_sz + (grid_rows.saturating_sub(1)) as f32 * mod_gap;
            let grid_top = cy - cluster_h * 0.5;
            let row_label_x = bx + cols.mods_x;
            let tiles_start_x = row_label_x + label_w + 4.0;
            for (row_i, (tier, row_tag, tag_color, items)) in groups.into_iter().enumerate() {
                let sy = grid_top + row_i as f32 * (mod_sz + mod_gap);
                ui.painter().text(
                    Pos2::new(row_label_x, sy + mod_sz * 0.5),
                    Align2::LEFT_CENTER,
                    row_tag,
                    mono(9.5),
                    tag_color,
                );
                let row_overflow = if items.len() > 3 { items.len() - 2 } else { 0 };
                let row_visible = if row_overflow > 0 { 2 } else { items.len() };
                for (col, &card_id) in items.iter().take(row_visible).enumerate() {
                    let sx = tiles_start_x + col as f32 * (mod_sz + mod_gap);
                    let tile_rect = Rect::from_min_size(Pos2::new(sx, sy), Vec2::splat(mod_sz));
                    let hover_ring = ui
                        .rect_contains_pointer(tile_rect)
                        .then_some(pal.accent_coral);
                    assets.paint_timewarp_token(ui, tile_rect, card_id, tier, hover_ring, pal);
                    if ui.rect_contains_pointer(tile_rect) {
                        link_card = Some((card_id, false));
                        assets.show_tile_card_preview(
                            ui.ctx(),
                            tile_rect,
                            card_id,
                            Some(m.hs_build),
                        );
                    }
                }
                if row_overflow > 0 {
                    let sx = tiles_start_x + row_visible as f32 * (mod_sz + mod_gap);
                    let overflow_rect = Rect::from_min_size(Pos2::new(sx, sy), Vec2::splat(mod_sz));
                    let hovered_ov = ui.rect_contains_pointer(overflow_rect);
                    let center = overflow_rect.center();
                    ui.painter().circle(
                        center,
                        mod_sz * 0.42,
                        pal.tonal_fill,
                        Stroke::new(
                            1.5,
                            if hovered_ov {
                                pal.accent_coral
                            } else {
                                tag_color
                            },
                        ),
                    );
                    ui.painter().text(
                        center,
                        Align2::CENTER_CENTER,
                        format!("+{row_overflow}"),
                        mono((mod_sz * 0.34).clamp(10.0, 14.0)),
                        pal.text_primary,
                    );
                    if hovered_ov {
                        let extra_names: Vec<String> = items[row_visible..]
                            .iter()
                            .map(|cid| assets.card_name(cid))
                            .collect();
                        row_resp = row_resp.on_hover_text(extra_names.join("\n"));
                    }
                }
            }
        } else {
            let total_mods = standard_mods.len();
            let overflow_count = if total_mods > 6 { total_mods - 5 } else { 0 };
            let visible_tiles = if overflow_count > 0 { 5 } else { total_mods };
            let picked_mods = &standard_mods[..visible_tiles];
            let slot_count = visible_tiles + usize::from(overflow_count > 0);
            let mod_gap = 4.0_f32;
            let grid_cols = match slot_count {
                0..=3 => slot_count,
                4 => 2,
                _ => 3,
            };
            let grid_rows = slot_count.div_ceil(grid_cols);
            let max_by_h =
                (row_h - 10.0 - mod_gap * (grid_rows.saturating_sub(1)) as f32) / grid_rows as f32;
            let max_by_w =
                (cols.mods_w - mod_gap * (grid_cols.saturating_sub(1)) as f32) / grid_cols as f32;
            let mod_sz = max_by_h.min(max_by_w).clamp(24.0, 50.0);
            let cluster_h =
                grid_rows as f32 * mod_sz + (grid_rows.saturating_sub(1)) as f32 * mod_gap;
            let grid_top = cy - cluster_h * 0.5;
            let mod_start_x = bx + cols.mods_x;
            for (m_idx, &card_id) in picked_mods.iter().enumerate() {
                let col = m_idx % grid_cols;
                let row_i = m_idx / grid_cols;
                let sx = mod_start_x + col as f32 * (mod_sz + mod_gap);
                let sy = grid_top + row_i as f32 * (mod_sz + mod_gap);
                let tile_rect = Rect::from_min_size(Pos2::new(sx, sy), Vec2::splat(mod_sz));
                let tint = classify_trinket_tint(card_id, m_idx, assets.cards());
                let hover_ring = ui
                    .rect_contains_pointer(tile_rect)
                    .then_some(pal.accent_coral);
                let hist_cost = historical_trinket_cost_for_build(card_id, m.hs_build);
                assets.paint_trinket_token_with_cost(
                    ui,
                    tile_rect,
                    card_id,
                    tint,
                    hover_ring,
                    hist_cost.map(Some),
                    Color32::WHITE,
                    pal,
                );
                if historical_card_for_build(card_id, m.hs_build).is_some() {
                    let dot_pos = Pos2::new(tile_rect.right() - 4.0, tile_rect.top() + 4.0);
                    ui.painter().circle_filled(dot_pos, 3.2, Color32::BLACK);
                    ui.painter().circle_filled(dot_pos, 2.2, pal.accent_coral);
                }
                if ui.rect_contains_pointer(tile_rect) {
                    link_card = Some((card_id, false));
                    assets.show_tile_card_preview(ui.ctx(), tile_rect, card_id, Some(m.hs_build));
                }
            }
            if overflow_count > 0 {
                let col = visible_tiles % grid_cols;
                let row_i = visible_tiles / grid_cols;
                let sx = mod_start_x + col as f32 * (mod_sz + mod_gap);
                let sy = grid_top + row_i as f32 * (mod_sz + mod_gap);
                let overflow_rect = Rect::from_min_size(Pos2::new(sx, sy), Vec2::splat(mod_sz));
                let hovered_ov = ui.rect_contains_pointer(overflow_rect);
                let center = overflow_rect.center();
                let r = mod_sz * 0.42;
                ui.painter().circle(
                    center,
                    r,
                    pal.tonal_fill,
                    Stroke::new(
                        1.5,
                        if hovered_ov {
                            pal.accent_coral
                        } else {
                            pal.hairline
                        },
                    ),
                );
                ui.painter().text(
                    center,
                    Align2::CENTER_CENTER,
                    format!("+{overflow_count}"),
                    mono((mod_sz * 0.34).clamp(10.0, 14.0)),
                    pal.text_primary,
                );
                if hovered_ov {
                    let extra_names: Vec<String> = standard_mods[visible_tiles..]
                        .iter()
                        .map(|cid| assets.card_name(cid))
                        .collect();
                    row_resp = row_resp.on_hover_text(extra_names.join("\n"));
                }
            }
        }

        let y = (row_rect.bottom() - 0.5).floor() + 0.5;
        ui.painter().line_segment(
            [
                Pos2::new(row_rect.left(), y),
                Pos2::new(row_rect.right(), y),
            ],
            Stroke::new(1.0, pal.row_hairline),
        );
        if hovered {
            ui.painter().text(
                Pos2::new(row_rect.right() - 4.0, cy),
                Align2::RIGHT_CENTER,
                "›",
                sans(TYPE_CARD),
                pal.text_secondary,
            );
        }

        if let Some(pill_rect) = incomplete_pill_rect
            && ui.rect_contains_pointer(pill_rect)
        {
            let reason = m
                .incomplete_reason
                .as_deref()
                .unwrap_or(t("Incomplete match record", "Неполная запись матча"));
            row_resp = row_resp.on_hover_text(reason);
        } else if let Some((pill_rect, receipt)) = lul_hover
            && ui.rect_contains_pointer(pill_rect)
        {
            row_resp = row_resp.on_hover_text(receipt);
        } else if ui.rect_contains_pointer(hero_cell_rect) && !m.hero_card_id.is_empty() {
            link_card = Some((m.hero_card_id.as_str(), false));
        }
        if let Some((cid, is_gold)) = link_card {
            attach_card_link_context_menu(&row_resp, cid, is_gold, assets);
        }
    }
    row_resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    clicked
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct TableCols {
    pub place_x: f32,
    pub place_w: f32,
    pub hero_x: f32,
    pub hero_w: f32,
    pub show_mmr: bool,
    #[cfg_attr(not(test), allow(dead_code))]
    pub mmr_w: f32,
    pub mmr_right_x: f32,
    pub board_x: f32,
    pub board_w: f32,
    pub mods_x: f32,
    #[cfg_attr(not(test), allow(dead_code))]
    pub mods_w: f32,
    pub tribe_x: f32,
    pub dur_right_x: f32,
}

impl TableCols {
    pub(crate) fn compute(total_w: f32, show_mmr: bool) -> Self {
        let place_x = 0.0;
        let place_w = 56.0;
        let hero_x = 64.0;
        let hero_w = (total_w * 0.24).clamp(284.0, 460.0);
        let col_gap = (total_w * 0.015).clamp(14.0, 28.0);
        let mmr_w = if show_mmr { 76.0 } else { 0.0 };
        let mmr_x = hero_x + hero_w + 10.0;
        let mmr_right_x = mmr_x + mmr_w;
        let board_x = if show_mmr {
            mmr_right_x + col_gap * 0.7
        } else {
            hero_x + hero_w + col_gap * 0.8
        };

        let dur_w = (total_w * 0.055).clamp(64.0, 108.0);
        let dur_right_x = total_w - 16.0;
        let tribe_w = (total_w * 0.085).clamp(92.0, 168.0);
        let tribe_x = dur_right_x - dur_w - col_gap - tribe_w;
        let mods_w = (total_w * 0.095).clamp(88.0, 184.0);
        let mods_x = tribe_x - col_gap - mods_w;
        let board_gutter = col_gap.clamp(16.0, 32.0);
        let board_w = (mods_x - board_x - board_gutter).max(200.0);

        Self {
            place_x,
            place_w,
            hero_x,
            hero_w,
            show_mmr,
            mmr_w,
            mmr_right_x,
            board_x,
            board_w,
            mods_x,
            mods_w,
            tribe_x,
            dur_right_x,
        }
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn expanded_board_x(&self, table_left_x: f32) -> f32 {
        table_left_x + self.board_x
    }
}

pub(crate) fn truncate_with_ellipsis(
    painter: &egui::Painter,
    text: &str,
    font: FontId,
    max_width: f32,
) -> String {
    let full = painter.layout_no_wrap(text.to_owned(), font.clone(), Color32::WHITE);
    if full.size().x <= max_width {
        return text.to_owned();
    }
    let chars: Vec<char> = text.chars().collect();
    if chars.is_empty() {
        return String::new();
    }
    let mut lo = 0_usize;
    let mut hi = chars.len();
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let mut candidate: String = chars[..mid].iter().collect();
        candidate.push('…');
        let g = painter.layout_no_wrap(candidate, font.clone(), Color32::WHITE);
        if g.size().x <= max_width {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    if lo == 0 {
        return "…".to_owned();
    }
    let mut out: String = chars[..lo].iter().collect();
    out.push('…');
    out
}

pub(crate) fn show_hero_hover_tooltip(
    ctx: &egui::Context,
    anchor: Rect,
    info: &HeroDisplayInfo,
    assets: &mut SharedAssets,
    pal: Palette,
) {
    let bounds = ctx.content_rect().shrink(8.0);
    let w = 264.0_f32;
    let has_hp = info.hero_power_name.is_some() || info.hero_power_text.is_some();
    let h = if info.skin_name.is_some() && has_hp {
        116.0
    } else if has_hp {
        94.0
    } else {
        48.0
    };
    let x = (anchor.right() + 8.0).clamp(bounds.left(), (bounds.right() - w).max(bounds.left()));
    let y =
        (anchor.center().y - h * 0.5).clamp(bounds.top(), (bounds.bottom() - h).max(bounds.top()));

    egui::Area::new(Id::new("cinder_hero_cell_tooltip"))
        .order(Order::Tooltip)
        .interactable(false)
        .fixed_pos(Pos2::new(x, y))
        .constrain_to(bounds)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(pal.surface)
                .stroke(Stroke::new(1.0, pal.hairline))
                .corner_radius(CornerRadius::ZERO)
                .inner_margin(egui::Margin::same(10))
                .show(ui, |ui| {
                    ui.set_width(w - 22.0);
                    ui.spacing_mut().item_spacing.y = 6.0;
                    if let Some(ref skin) = info.skin_name {
                        ui.label(
                            egui::RichText::new(format!("{}: {skin}", t("Skin", "Облик")))
                                .font(mono(TYPE_EYEBROW))
                                .color(pal.text_secondary),
                        );
                    }
                    if has_hp {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            if let Some(ref hp_id) = info.hero_power_id {
                                let (hp_rect, _) =
                                    ui.allocate_exact_size(Vec2::splat(38.0), Sense::hover());
                                assets.paint_hero_power_token(ui, hp_rect, Some(hp_id), false, pal);
                            }
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 2.0;
                                if let Some(ref hp_name) = info.hero_power_name {
                                    ui.label(
                                        egui::RichText::new(hp_name)
                                            .font(sans_bold(TYPE_BODY))
                                            .color(pal.text_primary),
                                    );
                                }
                                if let Some(ref hp_text) = info.hero_power_text {
                                    ui.label(
                                        egui::RichText::new(hp_text)
                                            .font(sans(TYPE_EYEBROW))
                                            .color(pal.text_secondary),
                                    );
                                }
                            });
                        });
                    }
                });
        });
}

#[cfg(test)]
mod tests {
    use super::{TableCols, format_compact_match_date, format_compact_match_date_with_offset};
    use crate::models::LogStatus;
    use crate::theme::PAGE_PAD_X;
    use eframe::egui::{Pos2, Rect, Vec2};

    #[test]
    fn table_cols_hides_mmr_when_absent_and_aligns_expanded_board_x() {
        for win_w in [1120.0_f32, 1280.0, 1920.0, 2560.0] {
            let total_w = win_w - f32::from(PAGE_PAD_X) * 2.0;
            let no_mmr = TableCols::compute(total_w, false);
            assert!(!no_mmr.show_mmr);
            assert_eq!(no_mmr.mmr_w, 0.0);

            let with_mmr = TableCols::compute(total_w, true);
            assert!(with_mmr.show_mmr);
            assert!(with_mmr.mmr_w > 0.0);
            assert!(
                no_mmr.board_w > with_mmr.board_w,
                "hiding MMR at {total_w}px should give extra width to FINAL BOARD"
            );
            assert!(no_mmr.board_x + no_mmr.board_w < no_mmr.mods_x);
            assert!(no_mmr.mods_x + no_mmr.mods_w < no_mmr.tribe_x);

            let table_left = f32::from(PAGE_PAD_X);
            assert_eq!(
                no_mmr.expanded_board_x(table_left),
                table_left + no_mmr.board_x
            );
            assert_eq!(
                with_mmr.expanded_board_x(table_left),
                table_left + with_mmr.board_x
            );

            for show_mmr in [false, true] {
                let cols = TableCols::compute(total_w, show_mmr);
                let token_gap = (cols.board_w * 0.014).clamp(6.0, 14.0);
                let token_w = ((cols.board_w - 6.0 * token_gap) / 7.0).clamp(36.0, 220.0);
                let span = 7.0 * token_w + 6.0 * token_gap;
                assert!(
                    (cols.board_w - span).abs() < 1.0,
                    "win_w={win_w} show_mmr={show_mmr}: expected 7 tokens to fill board_w={}, got span={span}",
                    cols.board_w
                );
                let gap_to_mods = cols.mods_x - (cols.board_x + span);
                assert!(
                    gap_to_mods <= 40.0,
                    "win_w={win_w} show_mmr={show_mmr}: expected gap_to_mods <= 40px, got {gap_to_mods}"
                );
            }
        }
    }

    #[test]
    fn compact_match_date_formats_month_day_time() {
        assert_eq!(
            format_compact_match_date_with_offset(1_795_667_520, "fallback", 0),
            "Nov 26 · 04:32"
        );
        assert_eq!(
            format_compact_match_date_with_offset(1_795_667_520, "fallback", 3600),
            "Nov 26 · 05:32"
        );
        assert_eq!(format_compact_match_date(0, "Live"), "Live");
    }

    fn make_test_minion(idx: usize) -> bg_state_engine::Minion {
        bg_state_engine::Minion {
            entity_id: (idx + 1) as u32,
            card_id: Some(format!("BG_TEST_{idx}")),
            position: (idx + 1) as u8,
            attack: Some(12),
            health: Some(14),
            keywords: Vec::new(),
            golden: Some(false),
            tavern_tier: Some(3),
            enchantments: Vec::new(),
        }
    }

    fn make_test_matches() -> Vec<crate::models::MatchRecord> {
        use crate::models::{GameMode, MatchRecord, Tribe};
        let specs = [
            (
                1,
                "TB_BaconShop_HERO_41_SKIN_F",
                "Adventure Beauty Reno",
                3,
                7,
            ),
            (2, "TB_BaconShop_HERO_41_SKIN_E", "Reno Jackson", 4, 7),
            (3, "BG24_HERO_100_SKIN_E", "Boss Denathrius", 8, 6),
            (4, "BG32_HERO_001", "Forest Lord Cenarius", 1, 7),
            (5, "BG26_HERO_104_SKIN_A", "Crime Master Voone", 8, 7),
            (6, "BG31_HERO_005_SKIN_A", "Dino Cloner Zerek", 5, 7),
        ];
        specs
            .into_iter()
            .map(|(idx, hero_id, hero_name, pl, count)| MatchRecord {
                is_live: false,
                match_key: format!("test-match-{idx}"),
                db_id: Some(idx as i64),
                timestamp_secs: 1_795_667_520 - (idx as i64 * 3600),
                date_label: "2026-11-26".to_owned(),
                mode: GameMode::Solo,
                hero_card_id: hero_id.to_owned(),
                hero: hero_name.to_owned(),
                placement: Some(pl),
                is_incomplete: false,
                incomplete_reason: None,
                mmr_after: None,
                mmr_delta: None,
                tribe: Tribe::Dragons,
                duration_mins: 18,
                duration_secs: 12,
                final_board: (0..count).map(make_test_minion).collect(),
                rounds: Vec::new(),
                hs_build: 0,
                season_tag: String::new(),
                active_mechanic: String::new(),
                decisions: Vec::new(),
                modifiers: Vec::new(),
            })
            .collect()
    }

    fn describe_shape(shape: &eframe::egui::epaint::Shape) -> String {
        use eframe::egui::epaint::Shape;
        match shape {
            Shape::Rect(r) => {
                format!(
                    "Rect(rect={:?}, fill={:?}, stroke={:?})",
                    r.rect, r.fill, r.stroke
                )
            }
            Shape::Mesh(m) => {
                let first_cols: Vec<_> = m.vertices.iter().take(4).map(|v| v.color).collect();
                format!(
                    "Mesh(tex={:?}, verts={}, bounds={:?}, cols={:?})",
                    m.texture_id,
                    m.vertices.len(),
                    m.calc_bounds(),
                    first_cols
                )
            }
            Shape::Text(t) => {
                format!(
                    "Text(pos={:?}, text={:?}, color={:?})",
                    t.pos,
                    t.galley.text(),
                    t.override_text_color
                )
            }
            Shape::Vec(v) => {
                format!(
                    "Vec(len={}, inner=[{}])",
                    v.len(),
                    v.iter().map(describe_shape).collect::<Vec<_>>().join("; ")
                )
            }
            other => format!("Other(bounds={:?})", other.visual_bounding_rect()),
        }
    }

    fn visit_leaf_shapes<'a>(
        shape: &'a eframe::egui::epaint::Shape,
        out: &mut Vec<&'a eframe::egui::epaint::Shape>,
    ) {
        use eframe::egui::epaint::Shape;
        if let Shape::Vec(children) = shape {
            for child in children {
                visit_leaf_shapes(child, out);
            }
        } else {
            out.push(shape);
        }
    }

    #[test]
    fn matches_place_column_has_no_bleed_and_fullscreen_spacing_is_tight() {
        use crate::assets::SharedAssets;
        use crate::theme::{PAGE_PAD_X, PAGE_PAD_Y, TITLEBAR_HEIGHT, ThemeMode, apply_theme};
        use eframe::egui::{self, Color32, epaint::Shape};
        use std::collections::HashMap;
        use std::sync::Arc;

        let records = make_test_matches();
        let mut history = super::HistoryStore::default();
        history.set_demo(&records, &[]);
        for &(win_w, win_h, ppp) in &[
            (1280.0_f32, 720.0_f32, 1.0_f32),
            (1920.0_f32, 1080.0_f32, 1.0_f32),
            (1920.0_f32, 1080.0_f32, 1.5_f32),
            (2560.0_f32, 1440.0_f32, 1.0_f32),
        ] {
            let ctx = egui::Context::default();
            apply_theme(&ctx, ThemeMode::Dark);
            let mut assets =
                SharedAssets::new(ctx.clone(), Arc::new(Vec::new()), Arc::new(HashMap::new()));
            for m in records.iter().take(4) {
                assets.inject_test_hero_textures(&ctx, &m.hero_card_id);
            }
            let mut view = super::MatchesView::default();
            let mut sim = super::SimulatorView::default();
            let (sim_tx, _sim_rx) = std::sync::mpsc::channel();
            let sim_gen = std::sync::atomic::AtomicU64::new(0);
            let backfilling = HashMap::new();

            let logical_w = win_w / ppp;
            let logical_h = win_h / ppp;
            let mut last_output = None;
            for _ in 0..2 {
                let raw_input = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(
                        Pos2::ZERO,
                        Vec2::new(logical_w, logical_h),
                    )),
                    viewports: std::iter::once((
                        egui::ViewportId::ROOT,
                        egui::ViewportInfo {
                            native_pixels_per_point: Some(ppp),
                            ..Default::default()
                        },
                    ))
                    .collect(),
                    ..Default::default()
                };
                last_output = Some(ctx.run(raw_input, |ctx| {
                    egui::TopBottomPanel::top("cinder_top_bar")
                        .exact_height(TITLEBAR_HEIGHT)
                        .frame(
                            egui::Frame::new()
                                .fill(Color32::BLACK)
                                .inner_margin(egui::Margin::ZERO),
                        )
                        .show(ctx, |ui| {
                            ui.label("Matches");
                        });
                    egui::CentralPanel::default()
                        .frame(egui::Frame::new().fill(Color32::BLACK).inner_margin(0))
                        .show(ctx, |ui| {
                            view.show(
                                ui,
                                None,
                                None,
                                None,
                                0,
                                &history,
                                &mut sim,
                                &[],
                                &sim_tx,
                                &sim_gen,
                                &mut assets,
                                &backfilling,
                                &std::collections::HashSet::new(),
                                false,
                                None,
                                LogStatus::WaitingForHs,
                            );
                        });
                }));
            }
            let output = last_output.unwrap();
            let pad_x = f32::from(PAGE_PAD_X);
            let pad_y = f32::from(PAGE_PAD_Y);
            let content_rect = Rect::from_min_size(
                Pos2::new(pad_x, TITLEBAR_HEIGHT + pad_y),
                Vec2::new(
                    logical_w - pad_x * 2.0,
                    logical_h - TITLEBAR_HEIGHT - pad_y * 2.0,
                ),
            );

            let cols = TableCols::compute(content_rect.width(), false);
            let token_gap = (cols.board_w * 0.014).clamp(6.0, 14.0);
            let token_w = ((cols.board_w - 6.0 * token_gap) / 7.0).clamp(36.0, 220.0);
            let token_span = 7.0 * token_w + 6.0 * token_gap;
            let gap_to_mods = cols.mods_x - (cols.board_x + token_span);
            assert!(
                gap_to_mods <= 40.0,
                "{win_w}x{win_h}@{ppp}: gap after 7th token is {gap_to_mods} (> 40px)"
            );

            let mut header_place_pos = None;
            for cs in &output.shapes {
                let mut leaves = Vec::new();
                visit_leaf_shapes(&cs.shape, &mut leaves);
                for leaf in leaves {
                    if let Shape::Text(t) = leaf
                        && t.galley.text() == "PLACE"
                    {
                        header_place_pos = Some(t.visual_bounding_rect().left());
                    }
                }
            }
            let place_hdr_left = header_place_pos.expect("PLACE header missing");
            assert!(
                (place_hdr_left - content_rect.left()).abs() < cols.place_w,
                "{win_w}x{win_h}@{ppp}: table must start at PAGE_PAD_X={} (got PLACE header at {place_hdr_left})",
                content_rect.left()
            );

            let place_col_rect = Rect::from_min_max(
                Pos2::new(content_rect.left(), content_rect.top() + 50.0),
                Pos2::new(content_rect.left() + cols.place_w, logical_h - 4.0),
            );
            let place_inner = place_col_rect.shrink2(Vec2::new(3.0, 0.0));
            let gutter_rect = Rect::from_min_max(
                Pos2::new(place_col_rect.right(), place_col_rect.top()),
                Pos2::new(
                    content_rect.left() + cols.hero_x - 0.5,
                    place_col_rect.bottom(),
                ),
            );

            let mut portrait_mesh_count = 0_usize;
            for cs in &output.shapes {
                let mut leaves = Vec::new();
                visit_leaf_shapes(&cs.shape, &mut leaves);
                for leaf in leaves {
                    let vis = cs.clip_rect.intersect(leaf.visual_bounding_rect());
                    if !vis.is_positive() {
                        continue;
                    }
                    let allowed = matches!(leaf, Shape::Text(_) | Shape::LineSegment { .. })
                        || matches!(leaf, Shape::Rect(r) if r.fill == Color32::BLACK);
                    if !allowed {
                        assert!(
                            !vis.intersect(place_inner).is_positive(),
                            "{win_w}x{win_h}@{ppp}: non-black shape overlapped place_inner={place_inner:?}: clip={:?} desc={}",
                            cs.clip_rect,
                            describe_shape(leaf)
                        );
                        assert!(
                            !vis.intersect(gutter_rect).is_positive(),
                            "{win_w}x{win_h}@{ppp}: non-black shape overlapped place-hero gutter={gutter_rect:?}: clip={:?} desc={}",
                            cs.clip_rect,
                            describe_shape(leaf)
                        );
                    }
                    if let Shape::Mesh(mesh) = leaf {
                        assert_ne!(
                            mesh.texture_id,
                            eframe::egui::TextureId::default(),
                            "{win_w}x{win_h}@{ppp}: unexpected untextured banner scrim mesh: {}",
                            describe_shape(leaf)
                        );
                        portrait_mesh_count += 1;
                        assert!(
                            cs.clip_rect.left() >= content_rect.left() + cols.hero_x,
                            "{win_w}x{win_h}@{ppp}: hero mesh clip_rect leaked left ({}) < hero_x ({})",
                            cs.clip_rect.left(),
                            content_rect.left() + cols.hero_x
                        );
                        assert!(
                            mesh.calc_bounds().left() >= content_rect.left() + cols.hero_x - 0.1,
                            "{win_w}x{win_h}@{ppp}: hero mesh vertex leaked left ({}) < hero_x ({})",
                            mesh.calc_bounds().left(),
                            content_rect.left() + cols.hero_x
                        );
                    }
                }
            }
            assert_eq!(
                portrait_mesh_count, 4,
                "{win_w}x{win_h}@{ppp}: expected only the 4 textured hero portraits and 0 banner washes, got {portrait_mesh_count}"
            );
        }
    }

    fn make_bulk_history(count: usize) -> super::HistoryStore {
        use crate::models::{GameMode, MatchSummaryEntry, Tribe};
        use std::sync::Arc;
        let mut store = super::HistoryStore::default();
        let entries = (0..count)
            .map(|i| {
                let is_patches = i % 2 == 0;
                Arc::new(MatchSummaryEntry {
                    is_live: false,
                    match_key: format!("bulk#{i}"),
                    db_id: Some((i + 1) as i64),
                    timestamp_secs: 1_795_000_000 + i as i64 * 1200,
                    date_label: "2026-11-27 · 04:00".to_owned(),
                    compact_date_label: "Nov 27 · 04:00".to_owned(),
                    mode: GameMode::Solo,
                    hero_card_id: "TB_BaconShop_HERO_18".to_owned(),
                    hero: if is_patches {
                        "Patches the Pirate".to_owned()
                    } else {
                        "Galewing".to_owned()
                    },
                    hero_base_name: if is_patches {
                        "Patches the Pirate".to_owned()
                    } else {
                        "Galewing".to_owned()
                    },
                    placement: Some(((i % 8) + 1) as u8),
                    is_incomplete: false,
                    incomplete_reason: None,
                    mmr_after: None,
                    mmr_delta: None,
                    tribe: Tribe::Pirates,
                    duration_mins: 18,
                    duration_secs: 0,
                    rounds_count: 12,
                    final_board: Vec::new(),
                    friendly_mods: Vec::new(),
                    timewarp_tiers: Vec::new(),
                    active_tribes: Vec::new(),
                    hs_build: 237_001,
                    season_tag: "BG37".to_owned(),
                    active_mechanic: "timewarps".to_owned(),
                    rounds_simulated: 0,
                    luck: None,
                    order_ev: None,
                    order_lul_receipt: None,
                    search_haystack: if is_patches {
                        "patches the pirate\npirates\nbg37\ntimewarps".to_owned()
                    } else {
                        "galewing\ndragons\nbg37\ntimewarps".to_owned()
                    },
                    v7_failed: false,
                    cards_enriched: true,
                })
            })
            .collect();
        store.set_all(entries);
        store
    }

    #[test]
    fn filtered_indices_cached_on_key() {
        use crate::assets::SharedAssets;
        use crate::theme::{ThemeMode, apply_theme};
        use eframe::egui::{self, Pos2, Rect, Vec2};
        use std::{collections::HashMap, sync::Arc};

        let mut history = make_bulk_history(200);
        let ctx = egui::Context::default();
        apply_theme(&ctx, ThemeMode::Dark);
        let mut assets =
            SharedAssets::new(ctx.clone(), Arc::new(Vec::new()), Arc::new(HashMap::new()));
        let mut view = super::MatchesView::default();
        let mut sim = super::SimulatorView::default();
        let (sim_tx, _sim_rx) = std::sync::mpsc::channel();
        let sim_gen = std::sync::atomic::AtomicU64::new(0);
        let backfilling = HashMap::new();
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0))),
            ..Default::default()
        };

        for _ in 0..2 {
            let _ = ctx.run(raw.clone(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    view.show(
                        ui,
                        None,
                        None,
                        None,
                        0,
                        &history,
                        &mut sim,
                        &[],
                        &sim_tx,
                        &sim_gen,
                        &mut assets,
                        &backfilling,
                        &std::collections::HashSet::new(),
                        false,
                        None,
                        LogStatus::WaitingForHs,
                    );
                });
            });
        }
        assert_eq!(view.cache_rebuilds, 1);

        view.search = "patches".to_owned();
        let _ = ctx.run(raw.clone(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                view.show(
                    ui,
                    None,
                    None,
                    None,
                    0,
                    &history,
                    &mut sim,
                    &[],
                    &sim_tx,
                    &sim_gen,
                    &mut assets,
                    &backfilling,
                    &std::collections::HashSet::new(),
                    false,
                    None,
                    LogStatus::WaitingForHs,
                );
            });
        });
        assert_eq!(view.cache_rebuilds, 2);

        // Same search, bumped history_rev triggers rebuild once.
        let extra = (*history.entries()[0]).clone();
        let mut updated = extra;
        updated.db_id = Some(999);
        updated.match_key = "bulk#999".to_owned();
        history.upsert(Arc::new(updated));
        let _ = ctx.run(raw, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                view.show(
                    ui,
                    None,
                    None,
                    None,
                    0,
                    &history,
                    &mut sim,
                    &[],
                    &sim_tx,
                    &sim_gen,
                    &mut assets,
                    &backfilling,
                    &std::collections::HashSet::new(),
                    false,
                    None,
                    LogStatus::WaitingForHs,
                );
            });
        });
        assert_eq!(view.cache_rebuilds, 3);
    }

    #[test]
    fn list_virtualisation_lays_out_only_visible_rows() {
        use crate::assets::SharedAssets;
        use crate::theme::{ThemeMode, apply_theme};
        use eframe::egui::{self, Pos2, Rect, Vec2};
        use std::{collections::HashMap, sync::Arc};

        let history = make_bulk_history(2000);
        let ctx = egui::Context::default();
        apply_theme(&ctx, ThemeMode::Dark);
        let mut assets =
            SharedAssets::new(ctx.clone(), Arc::new(Vec::new()), Arc::new(HashMap::new()));
        let mut view = super::MatchesView::default();
        let mut sim = super::SimulatorView::default();
        let (sim_tx, _sim_rx) = std::sync::mpsc::channel();
        let sim_gen = std::sync::atomic::AtomicU64::new(0);
        let backfilling = HashMap::new();
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0))),
            ..Default::default()
        };

        for _ in 0..2 {
            let _ = ctx.run(raw.clone(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    view.show(
                        ui,
                        None,
                        None,
                        None,
                        0,
                        &history,
                        &mut sim,
                        &[],
                        &sim_tx,
                        &sim_gen,
                        &mut assets,
                        &backfilling,
                        &std::collections::HashSet::new(),
                        false,
                        None,
                        LogStatus::WaitingForHs,
                    );
                });
            });
        }
        assert!(
            view.last_laid_out_rows > 0 && view.last_laid_out_rows <= 25,
            "expected virtualisation to lay out only visible rows out of 2000, got {}",
            view.last_laid_out_rows
        );
    }

    #[test]
    fn back_restores_list_scroll_offset() {
        use crate::assets::SharedAssets;
        use crate::match_overview::OverviewState;
        use crate::theme::{ThemeMode, apply_theme};
        use eframe::egui::{self, Event, Key, Modifiers, Pos2, Rect, Vec2};
        use std::{collections::HashMap, sync::Arc};

        let history = make_bulk_history(100);
        let ctx = egui::Context::default();
        apply_theme(&ctx, ThemeMode::Dark);
        let mut assets =
            SharedAssets::new(ctx.clone(), Arc::new(Vec::new()), Arc::new(HashMap::new()));
        let mut view = super::MatchesView::default();
        let mut sim = super::SimulatorView::default();
        let (sim_tx, _sim_rx) = std::sync::mpsc::channel();
        let sim_gen = std::sync::atomic::AtomicU64::new(0);
        let backfilling = HashMap::new();

        let run_frame = |view: &mut super::MatchesView,
                         sim: &mut super::SimulatorView,
                         assets: &mut SharedAssets,
                         t: f64,
                         events: Vec<Event>| {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0))),
                time: Some(t),
                events,
                ..Default::default()
            };
            let _ = ctx.run(raw, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    view.show(
                        ui,
                        None,
                        None,
                        None,
                        0,
                        &history,
                        sim,
                        &[],
                        &sim_tx,
                        &sim_gen,
                        assets,
                        &backfilling,
                        &std::collections::HashSet::new(),
                        false,
                        None,
                        LogStatus::WaitingForHs,
                    );
                });
            });
        };

        // Scroll list down with a wheel event, then settle scroll easing completely.
        run_frame(
            &mut view,
            &mut sim,
            &mut assets,
            0.0,
            vec![
                Event::PointerMoved(Pos2::new(400.0, 300.0)),
                Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: Vec2::new(0.0, -450.0),
                    modifiers: Modifiers::NONE,
                },
            ],
        );
        let mut t = 0.05;
        for _ in 0..30 {
            run_frame(&mut view, &mut sim, &mut assets, t, Vec::new());
            t += 0.05;
        }
        let saved_offset = view.list_scroll_offset;
        assert!(
            saved_offset > 100.0,
            "expected scrolled list offset > 100, got {saved_offset}"
        );

        // Open overview for a match.
        let target_key = history.entries()[10].match_key.clone();
        view.overview = Some(OverviewState::new(target_key));
        run_frame(&mut view, &mut sim, &mut assets, t, Vec::new());
        t += 0.05;
        assert!(view.overview.is_some());

        // Press Esc to go back to list.
        run_frame(
            &mut view,
            &mut sim,
            &mut assets,
            t,
            vec![Event::Key {
                key: Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
        );
        t += 0.05;
        assert!(view.overview.is_none());
        assert!(view.restore_scroll_pending);

        // Next frame restores list_scroll_offset instead of resetting to 0.
        run_frame(&mut view, &mut sim, &mut assets, t, Vec::new());
        assert!(
            (view.list_scroll_offset - saved_offset).abs() < 2.0,
            "expected scroll offset {saved_offset} restored, got {}",
            view.list_scroll_offset
        );
    }

    #[test]
    fn request_return_to_list_exits_overview_and_sandbox_with_dirty_guard() {
        let mut view = super::MatchesView::default();
        assert!(!view.request_return_to_list(false));

        view.sandbox_open = true;
        assert!(view.request_return_to_list(false));
        assert!(!view.sandbox_open);
        assert!(view.restore_scroll_pending);

        view.restore_scroll_pending = false;
        view.open_live_overview("match-1");
        assert!(view.request_return_to_list(false));
        assert!(view.overview.is_none());
        assert!(view.restore_scroll_pending);

        view.restore_scroll_pending = false;
        view.patch_notes = Some(super::PatchNotesState::new_37_2());
        assert!(view.request_return_to_list(false));
        assert!(view.patch_notes.is_none());
        assert!(view.restore_scroll_pending);

        view.restore_scroll_pending = false;
        view.open_live_overview("match-2");
        if let Some(ov) = view.overview.as_mut() {
            ov.editing = true;
        }
        assert!(!view.request_return_to_list(true));
        assert!(view.overview.is_some());
        assert!(!view.restore_scroll_pending);
    }

    #[test]
    fn mode_filter_defaults_to_solo_hides_all_and_disables_empty_duos() {
        use crate::assets::SharedAssets;
        use crate::models::{GameMode, HistoryStore};
        use crate::theme::{ThemeMode, apply_theme};
        use eframe::egui::{self, Pos2, Rect, Vec2};
        use std::{collections::HashMap, sync::Arc};

        let ctx = egui::Context::default();
        apply_theme(&ctx, ThemeMode::Dark);
        let mut assets =
            SharedAssets::new(ctx.clone(), Arc::new(Vec::new()), Arc::new(HashMap::new()));
        let mut view = super::MatchesView::default();
        assert!(view.mode == super::ModeFilter::Solo);

        let mut history = make_bulk_history(4);
        let mut sim = super::SimulatorView::default();
        let (sim_tx, _sim_rx) = std::sync::mpsc::channel();
        let sim_gen = std::sync::atomic::AtomicU64::new(0);
        let backfilling = HashMap::new();
        let raw_init = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 720.0))),
            ..Default::default()
        };

        let run_matches_frame = |view: &mut super::MatchesView,
                                 history: &HistoryStore,
                                 sim: &mut super::SimulatorView,
                                 assets: &mut SharedAssets,
                                 input: egui::RawInput| {
            ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    view.show(
                        ui,
                        None,
                        None,
                        None,
                        0,
                        history,
                        sim,
                        &[],
                        &sim_tx,
                        &sim_gen,
                        assets,
                        &backfilling,
                        &std::collections::HashSet::new(),
                        false,
                        None,
                        LogStatus::WaitingForHs,
                    );
                });
            })
        };

        let out1 = run_matches_frame(&mut view, &history, &mut sim, &mut assets, raw_init.clone());
        let mut top_bar_texts = Vec::new();
        for s in &out1.shapes {
            if let egui::epaint::Shape::Text(t) = &s.shape
                && t.pos.y < 100.0
            {
                top_bar_texts.push(t.galley.text().to_owned());
            }
        }
        assert!(
            !top_bar_texts
                .iter()
                .any(|t| t == "All" || t == "Duos" || t == "Solo"),
            "Mode filter buttons (All / Solo / Duos) must be removed: {top_bar_texts:?}"
        );

        let mut entries = history.entries().to_vec();
        let solo_count = entries.len();
        let mut duo_entry = (*entries[0]).clone();
        duo_entry.match_key = "duo-test-1".to_owned();
        duo_entry.db_id = Some(999);
        duo_entry.mode = GameMode::Duos;
        entries.push(Arc::new(duo_entry));
        history.set_all(entries);

        let _ = run_matches_frame(&mut view, &history, &mut sim, &mut assets, raw_init);
        assert_eq!(
            view.cached_match_count, solo_count,
            "Duos matches must remain hidden in Solo-only Matches list"
        );
    }

    #[test]
    fn matches_list_excludes_synthetic_preview_matches_and_test_patch_banner() {
        use crate::assets::SharedAssets;
        use crate::models::HistoryStore;
        use crate::theme::{ThemeMode, apply_theme};
        use eframe::egui::{self, Pos2, Rect, Vec2};
        use std::{collections::HashMap, sync::Arc};

        let ctx = egui::Context::default();
        apply_theme(&ctx, ThemeMode::Dark);
        let mut assets =
            SharedAssets::new(ctx.clone(), Arc::new(Vec::new()), Arc::new(HashMap::new()));
        let mut sim = super::SimulatorView::default();
        let (sim_tx, _sim_rx) = std::sync::mpsc::channel();
        let sim_gen = std::sync::atomic::AtomicU64::new(0);
        let backfilling = HashMap::new();
        let pending = std::collections::HashSet::new();
        let raw_init = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 900.0))),
            ..Default::default()
        };

        let collect_texts = |out: &egui::FullOutput| -> Vec<String> {
            out.shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    egui::epaint::Shape::Text(t) => Some(t.galley.text().to_owned()),
                    _ => None,
                })
                .collect()
        };

        let forbidden = [
            "Elise Starseeker",
            "Sire Denathrius",
            "Battlegrounds Balance Update 36.6.3",
        ];

        // 1. Empty Solo history shows empty state and none of the synthetic preview rows or banners.
        let mut empty_view = super::MatchesView::default();
        let empty_history = HistoryStore::default();
        let empty_out = ctx.run(raw_init.clone(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                empty_view.show(
                    ui,
                    None,
                    None,
                    None,
                    0,
                    &empty_history,
                    &mut sim,
                    &[],
                    &sim_tx,
                    &sim_gen,
                    &mut assets,
                    &backfilling,
                    &pending,
                    false,
                    None,
                    LogStatus::WaitingForHs,
                );
            });
        });
        let empty_texts = collect_texts(&empty_out);
        assert!(
            empty_texts
                .iter()
                .any(|t| t == "No matches recorded yet — play a game with Hearthstone open"),
            "expected empty state text, got: {empty_texts:?}"
        );
        for needle in forbidden
            .iter()
            .chain(["PATCH NOTES", "NEW PATCH", "Open patch notes →"].iter())
        {
            assert!(
                !empty_texts.iter().any(|t| t.contains(needle)),
                "unexpected text `{needle}` leaked into empty matches view"
            );
        }

        // 2. Populated pre-37.2 Solo history shows real Patch 37.2 top banner + real rows (and 0 synthetic preview rows).
        let mut populated_view = super::MatchesView::default();
        let populated_history = make_bulk_history(2);
        let pop_out = ctx.run(raw_init.clone(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                populated_view.show(
                    ui,
                    None,
                    None,
                    None,
                    0,
                    &populated_history,
                    &mut sim,
                    &[],
                    &sim_tx,
                    &sim_gen,
                    &mut assets,
                    &backfilling,
                    &pending,
                    false,
                    None,
                    LogStatus::WaitingForHs,
                );
            });
        });
        assert_eq!(populated_view.last_laid_out_rows, 3);
        let pop_texts = collect_texts(&pop_out);
        assert!(pop_texts.iter().any(|t| t == "2 matches"));
        assert!(pop_texts.iter().any(|t| t == "NEW PATCH"));
        assert!(pop_texts.iter().any(|t| t == "Season 15: Warped Empire"));
        for needle in forbidden {
            assert!(
                !pop_texts.iter().any(|t| t.contains(needle)),
                "synthetic preview text `{needle}` leaked into populated matches view"
            );
        }

        // 3. Filtered-to-empty Solo history shows the empty-filter message instead of preview rows or banners.
        populated_view.search = "zzzz-no-such-match".to_owned();
        let filtered_out = ctx.run(raw_init, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                populated_view.show(
                    ui,
                    None,
                    None,
                    None,
                    0,
                    &populated_history,
                    &mut sim,
                    &[],
                    &sim_tx,
                    &sim_gen,
                    &mut assets,
                    &backfilling,
                    &pending,
                    false,
                    None,
                    LogStatus::WaitingForHs,
                );
            });
        });
        let filtered_texts = collect_texts(&filtered_out);
        assert!(
            filtered_texts
                .iter()
                .any(|t| t == "No matches match current filters."),
            "expected empty filter text, got: {filtered_texts:?}"
        );
        for needle in forbidden
            .iter()
            .chain(["PATCH NOTES", "NEW PATCH", "Open patch notes →"].iter())
        {
            assert!(
                !filtered_texts.iter().any(|t| t.contains(needle)),
                "unexpected text `{needle}` leaked into filtered matches view"
            );
        }
    }

    #[test]
    fn patch_37_2_row_sits_on_top_until_first_37_2_match_then_becomes_divider() {
        use crate::assets::SharedAssets;
        use crate::models::{GameMode, HistoryStore, MatchSummaryEntry, Tribe};
        use crate::theme::{ThemeMode, apply_theme};
        use eframe::egui::{self, Pos2, Rect, Vec2};
        use std::{collections::HashMap, sync::Arc};

        let ctx = egui::Context::default();
        apply_theme(&ctx, ThemeMode::Dark);
        let mut assets =
            SharedAssets::new(ctx.clone(), Arc::new(Vec::new()), Arc::new(HashMap::new()));
        let mut sim = super::SimulatorView::default();
        let (sim_tx, _sim_rx) = std::sync::mpsc::channel();
        let sim_gen = std::sync::atomic::AtomicU64::new(0);
        let backfilling = HashMap::new();
        let pending = std::collections::HashSet::new();
        let raw_init = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1280.0, 900.0))),
            ..Default::default()
        };

        let mk_entry = |id: i64, ts: i64, hs_build: u32, season: &str| {
            Arc::new(MatchSummaryEntry {
                is_live: false,
                match_key: format!("m#{id}"),
                db_id: Some(id),
                timestamp_secs: ts,
                date_label: "2026-12-01 · 12:00".to_owned(),
                compact_date_label: "Dec 1 · 12:00".to_owned(),
                mode: GameMode::Solo,
                hero_card_id: "TB_BaconShop_HERO_18".to_owned(),
                hero: "Patches the Pirate".to_owned(),
                hero_base_name: "Patches the Pirate".to_owned(),
                placement: Some(2),
                is_incomplete: false,
                incomplete_reason: None,
                mmr_after: None,
                mmr_delta: None,
                tribe: Tribe::Pirates,
                duration_mins: 15,
                duration_secs: 0,
                rounds_count: 10,
                final_board: Vec::new(),
                friendly_mods: Vec::new(),
                timewarp_tiers: Vec::new(),
                active_tribes: Vec::new(),
                hs_build,
                season_tag: season.to_owned(),
                active_mechanic: "timewarps".to_owned(),
                rounds_simulated: 0,
                luck: None,
                order_ev: None,
                order_lul_receipt: None,
                search_haystack: "patches the pirate".to_owned(),
                v7_failed: false,
                cards_enriched: true,
            })
        };

        let mut history = HistoryStore::default();
        history.set_all(vec![mk_entry(1, 1_796_000_000, 255_790, "BG36")]);
        let mut view = super::MatchesView::default();

        let collect_texts = |out: &egui::FullOutput| -> Vec<String> {
            out.shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    egui::epaint::Shape::Text(t) => Some(t.galley.text().to_owned()),
                    _ => None,
                })
                .collect()
        };

        let out_before = ctx.run(raw_init.clone(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                view.show(
                    ui,
                    None,
                    None,
                    None,
                    0,
                    &history,
                    &mut sim,
                    &[],
                    &sim_tx,
                    &sim_gen,
                    &mut assets,
                    &backfilling,
                    &pending,
                    false,
                    None,
                    LogStatus::WaitingForHs,
                );
            });
        });
        assert!(matches!(
            view.cached_rows.first().map(|(_, s)| *s),
            Some(super::RowSource::PatchNote(super::PatchId::Patch37_2))
        ));
        let texts_before = collect_texts(&out_before);
        assert!(texts_before.iter().any(|t| t == "NEW PATCH"));
        assert!(texts_before.iter().any(|t| t == "1 match"));

        // After recording a Patch 37.2 match, row 0 is the match and row 1 is the Patch 37.2 divider.
        history.set_all(vec![
            mk_entry(1, 1_796_000_000, 255_790, "BG36"),
            mk_entry(
                2,
                1_796_010_000,
                super::super::patch_notes::PATCH_37_2_BUILD,
                "BG37",
            ),
        ]);
        let out_after = ctx.run(raw_init, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                view.show(
                    ui,
                    None,
                    None,
                    None,
                    0,
                    &history,
                    &mut sim,
                    &[],
                    &sim_tx,
                    &sim_gen,
                    &mut assets,
                    &backfilling,
                    &pending,
                    false,
                    None,
                    LogStatus::WaitingForHs,
                );
            });
        });
        assert_eq!(view.cached_rows.len(), 3);
        assert!(!matches!(
            view.cached_rows[0].1,
            super::RowSource::PatchNote(_)
        ));
        assert!(matches!(
            view.cached_rows[1].1,
            super::RowSource::PatchNote(super::PatchId::Patch37_2)
        ));
        let texts_after = collect_texts(&out_after);
        assert!(texts_after.iter().any(|t| t == "PATCH NOTES"));
        assert!(texts_after.iter().any(|t| t == "2 matches"));
    }
}
