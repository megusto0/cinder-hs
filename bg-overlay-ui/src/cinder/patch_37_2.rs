#[path = "patch_37_2_data.rs"]
mod data;

use super::{
    CardDiffEntry, PatchBannerInfo, PatchDensity, PatchId, PatchNotesState, PoolCardRef,
    TWO_COL_COMPACT_MIN_W, attach_card_link_context_menu, contains_ignore_ascii, diff_grid_min_w,
    h_hairline, hairline_action, localized_card_title, mono, nav_link, paint_breadcrumb_back,
    paint_card_diff_row, paint_inline_mono_tag, paint_pool_group, paint_section_header,
    paint_two_col_grid, race_label, sans, sans_bold,
};
use crate::assets::SharedAssets;
use crate::i18n::{Language, current_lang, t};
use crate::models::MatchSummaryEntry;
use crate::theme::{
    PAGE_PAD_X, PAGE_PAD_Y, Palette, TYPE_BODY, TYPE_CARD, TYPE_EYEBROW, TYPE_TITLE,
};
use bg_card_db::Card;
use eframe::egui::{
    self, Align2, Color32, CornerRadius, Margin, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2,
    text::LayoutJob,
};
use std::sync::OnceLock;

use data::{HeroUpdateEntry, KeywordSummary, NewCardEntry, Patch37_2Doc, build_patch_37_2};

pub const PATCH_37_2_BUILD: u32 = 258_741;
pub const PATCH_37_2_URL: &str = "https://hearthstone.blizzard.com/en-us/news/24316976/an-early-look-at-patch-372-battlegrounds-season-15-2v2-tavern-brawl-and-more";

const MAX_PROSE_WIDTH: f32 = 820.0;

const TRIBE_OPTIONS_37_2: &[&str] = &[
    "Aberration",
    "All",
    "Beast",
    "Demon",
    "Dragon",
    "Elemental",
    "Mech",
    "Murloc",
    "Neutral",
    "Pirate",
    "Quilboar",
    "Undead",
];

static PATCH_37_2: OnceLock<Patch37_2Doc> = OnceLock::new();

pub fn patch_37_2() -> &'static Patch37_2Doc {
    PATCH_37_2.get_or_init(build_patch_37_2)
}

pub fn is_patch_37_2_match(m: &MatchSummaryEntry) -> bool {
    m.hs_build >= PATCH_37_2_BUILD || (m.hs_build == 0 && m.season_tag.eq_ignore_ascii_case("BG37"))
}

pub fn patch_37_2_banner(is_top_banner: bool) -> PatchBannerInfo {
    PatchBannerInfo {
        patch_id: PatchId::Patch37_2,
        version: "37.2",
        badge: if is_top_banner {
            t("NEW PATCH", "НОВЫЙ ПАТЧ")
        } else {
            t("PATCH NOTES", "ОБНОВЛЕНИЕ")
        },
        title: t("Season 15: Warped Empire", "Сезон 15: Искажённая империя"),
        subtitle: t(
            "Dec 1, 2026 · 3 Keywords · 2 Heroes · 66 New Minions · Timewarped Tavern",
            "1 дек 2026 · 3 свойства · 2 героя · 66 новых существ · Таверна времени",
        ),
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Patch37_2Tab {
    #[default]
    All,
    OverviewAndHeroes,
    Minions,
    Spells,
    Timewarped,
    Trinkets,
}

impl Patch37_2Tab {
    pub const ALL: [Self; 6] = [
        Self::All,
        Self::OverviewAndHeroes,
        Self::Minions,
        Self::Spells,
        Self::Timewarped,
        Self::Trinkets,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::All => t("All", "Все"),
            Self::OverviewAndHeroes => t("Heroes & Systems", "Герои и механики"),
            Self::Minions => t("Minions", "Существа"),
            Self::Spells => t("Tavern Spells", "Заклинания"),
            Self::Timewarped => t("Timewarped", "Таверна времени"),
            Self::Trinkets => t("Trinkets", "Аксессуары"),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Patch37_2KindFilter {
    #[default]
    All,
    New,
    Changed,
    Returning,
    Removed,
}

impl Patch37_2KindFilter {
    pub const ALL: [Self; 5] = [
        Self::All,
        Self::New,
        Self::Changed,
        Self::Returning,
        Self::Removed,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::All => t("All", "Все"),
            Self::New => t("New", "Новые"),
            Self::Changed => t("Changed", "Измен."),
            Self::Returning => t("Returning", "Возвращ."),
            Self::Removed => t("Removed", "Удалено"),
        }
    }
}

pub fn show_patch_37_2(
    ui: &mut egui::Ui,
    state: &mut PatchNotesState,
    assets: &mut SharedAssets,
    pal: Palette,
) -> bool {
    let mut back = ui.input(|i| i.key_pressed(egui::Key::Escape));
    let doc = patch_37_2();

    egui::TopBottomPanel::top("cinder_patch_37_2_header")
        .frame(egui::Frame::new().fill(pal.bg))
        .show_inside(ui, |ui| {
            let total_w = ui.available_width().max(320.0);
            let pad_x = f32::from(PAGE_PAD_X);
            let content_w = (total_w - 2.0 * pad_x).max(320.0);
            ui.add_space(f32::from(PAGE_PAD_Y));
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.add_space(pad_x);
                ui.allocate_ui_with_layout(
                    Vec2::new(content_w, 0.0),
                    egui::Layout::top_down(egui::Align::LEFT),
                    |ui| {
                        ui.set_width(content_w);
                        if paint_sticky_header_37_2(ui, state, doc, content_w, pal) {
                            back = true;
                        }
                    },
                );
            });
            ui.add_space(8.0);
            h_hairline(ui, pal.hairline);
        });

    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(pal.bg).inner_margin(Margin::ZERO))
        .show_inside(ui, |ui| {
            let mut scroll = egui::ScrollArea::vertical()
                .id_salt("cinder_patch_37_2_scroll")
                .auto_shrink([false, false]);
            if state.reset_scroll {
                scroll = scroll.vertical_scroll_offset(0.0);
                state.reset_scroll = false;
            }
            scroll.show(ui, |ui| {
                let total_w = ui.available_width().max(320.0);
                let pad_x = f32::from(PAGE_PAD_X);
                let content_w = (total_w - 2.0 * pad_x).max(320.0);

                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.add_space(pad_x);
                    ui.allocate_ui_with_layout(
                        Vec2::new(content_w, 0.0),
                        egui::Layout::top_down(egui::Align::LEFT),
                        |ui| {
                            ui.set_width(content_w);
                            paint_patch_37_2_body(ui, state, doc, content_w, assets, pal);
                        },
                    );
                });
                ui.add_space(28.0);
            });
        });

    back
}

fn paint_sticky_header_37_2(
    ui: &mut egui::Ui,
    state: &mut PatchNotesState,
    doc: &Patch37_2Doc,
    content_w: f32,
    pal: Palette,
) -> bool {
    let mut back = false;
    ui.horizontal(|ui| {
        if paint_breadcrumb_back(ui, t("← Matches", "← Матчи"), pal) {
            back = true;
        }
        ui.add_space(8.0);
        ui.label(
            egui::RichText::new("/")
                .font(mono(TYPE_BODY))
                .color(pal.text_muted),
        );
        ui.add_space(8.0);
        let pill_rect = ui.allocate_space(Vec2::new(90.0, 22.0)).1;
        ui.painter()
            .rect_filled(pill_rect, CornerRadius::ZERO, pal.coral_fill);
        ui.painter().text(
            pill_rect.center(),
            Align2::CENTER_CENTER,
            if current_lang() == Language::Ru {
                format!("ПАТЧ {}", doc.version)
            } else {
                format!("PATCH {}", doc.version)
            },
            mono(TYPE_EYEBROW),
            pal.accent_coral,
        );
        ui.add_space(10.0);
        ui.label(
            egui::RichText::new(t(doc.title, "Сезон 15: Искажённая империя"))
                .font(sans_bold(TYPE_TITLE))
                .color(pal.text_primary),
        );

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for d in [PatchDensity::Compact, PatchDensity::Tokens] {
                if hairline_action(ui, d.label(), state.density == d, true).clicked()
                    && state.density != d
                {
                    state.density = d;
                    state.reset_scroll = true;
                }
            }
            ui.add_space(6.0);
            if hairline_action(ui, "Blizzard ↗", false, true)
                .on_hover_text(PATCH_37_2_URL)
                .clicked()
            {
                ui.ctx().open_url(egui::OpenUrl::new_tab(PATCH_37_2_URL));
            }
            ui.add_space(6.0);
            ui.label(
                egui::RichText::new(format!(
                    "{} · {}",
                    doc.published,
                    t("Season 15", "Сезон 15")
                ))
                .font(mono(TYPE_EYEBROW))
                .color(pal.text_muted),
            );
        });
    });

    ui.add_space(10.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(16.0, 4.0);
        for tab in Patch37_2Tab::ALL {
            let count = match tab {
                Patch37_2Tab::All => None,
                Patch37_2Tab::OverviewAndHeroes => Some(
                    doc.keywords.len() + doc.hero_updates.len() + doc.hero_lobby_changes.len() + 2,
                ),
                Patch37_2Tab::Minions => Some(
                    doc.new_minions.len()
                        + doc.returning_minion_changes.len()
                        + doc.minion_changes.len()
                        + doc.returning_minions.len()
                        + doc.removed_minions.len(),
                ),
                Patch37_2Tab::Spells => Some(
                    doc.new_tavern_spells.len()
                        + doc.tavern_spell_changes.len()
                        + doc.returning_tavern_spells.len()
                        + doc.removed_tavern_spells.len(),
                ),
                Patch37_2Tab::Timewarped => Some(
                    doc.new_minor_timewarp.len()
                        + doc.minor_timewarp_changes.len()
                        + doc.returning_minor_timewarp.len()
                        + doc.removed_minor_timewarp.len()
                        + doc.new_major_timewarp.len()
                        + doc.major_timewarp_changes.len()
                        + doc.returning_major_timewarp.len()
                        + doc.removed_major_timewarp.len(),
                ),
                Patch37_2Tab::Trinkets => Some(
                    doc.returning_lesser_trinkets.len()
                        + doc.removed_lesser_trinkets.len()
                        + doc.removed_greater_trinkets.len(),
                ),
            };
            let label = match count {
                Some(n) => format!("{} ({n})", tab.label()),
                None => tab.label().to_owned(),
            };
            if nav_link(ui, &label, state.tab_37_2 == tab, sans(TYPE_BODY)).clicked()
                && state.tab_37_2 != tab
            {
                state.tab_37_2 = tab;
                state.reset_scroll = true;
            }
        }
    });

    ui.add_space(10.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
        let search_w = if content_w >= 860.0 { 240.0 } else { 180.0 };
        egui::Frame::NONE
            .fill(pal.surface)
            .inner_margin(Margin::symmetric(8, 4))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut state.search)
                            .desired_width(search_w)
                            .frame(false)
                            .font(sans(TYPE_BODY))
                            .hint_text(
                                egui::RichText::new(t(
                                    "Search card, tribe, keyword…",
                                    "Поиск карты, расы, свойства…",
                                ))
                                .color(pal.text_muted),
                            ),
                    );
                    if resp.changed() {
                        state.reset_scroll = true;
                    }
                    if !state.search.is_empty()
                        && nav_link(ui, "×", false, sans_bold(TYPE_BODY)).clicked()
                    {
                        state.search.clear();
                        state.reset_scroll = true;
                    }
                });
            });

        ui.add_space(4.0);
        for k in Patch37_2KindFilter::ALL {
            if hairline_action(ui, k.label(), state.kind_37_2 == k, true).clicked()
                && state.kind_37_2 != k
            {
                state.kind_37_2 = k;
                state.reset_scroll = true;
            }
        }

        ui.add_space(4.0);
        let lang = current_lang();
        let selected_label = match state.tribe_filter.as_deref() {
            Some(tr) => race_label(tr, lang),
            None => t("All types", "Все типы").to_owned(),
        };
        egui::ComboBox::from_id_salt("cinder_patch_37_2_tribe_combo")
            .selected_text(
                egui::RichText::new(selected_label)
                    .font(mono(TYPE_EYEBROW))
                    .color(if state.tribe_filter.is_some() {
                        pal.accent_coral
                    } else {
                        pal.text_primary
                    }),
            )
            .width(120.0)
            .show_ui(ui, |ui| {
                if ui
                    .selectable_label(state.tribe_filter.is_none(), t("All types", "Все типы"))
                    .clicked()
                {
                    state.tribe_filter = None;
                    state.reset_scroll = true;
                }
                for &tr in TRIBE_OPTIONS_37_2 {
                    let selected = state.tribe_filter.as_deref() == Some(tr);
                    if ui
                        .selectable_label(selected, race_label(tr, lang))
                        .clicked()
                    {
                        state.tribe_filter = Some(tr.to_owned());
                        state.reset_scroll = true;
                    }
                }
            });

        if state.has_active_37_2_filters()
            && hairline_action(ui, t("Reset", "Сброс"), false, true).clicked()
        {
            state.reset_37_2_filters();
        }
    });

    back
}

fn paint_patch_37_2_body(
    ui: &mut egui::Ui,
    state: &mut PatchNotesState,
    doc: &Patch37_2Doc,
    content_w: f32,
    assets: &mut SharedAssets,
    pal: Palette,
) {
    let query_lower = state.search.trim().to_lowercase();
    let filtering = state.has_active_37_2_filters();
    let kind_filter = state.kind_37_2;
    let mut rendered_any = false;

    let want_new = matches!(
        kind_filter,
        Patch37_2KindFilter::All | Patch37_2KindFilter::New
    );
    let want_changed = matches!(
        kind_filter,
        Patch37_2KindFilter::All | Patch37_2KindFilter::Changed
    );
    let want_returning = matches!(
        kind_filter,
        Patch37_2KindFilter::All | Patch37_2KindFilter::Returning
    );
    let want_removed = matches!(
        kind_filter,
        Patch37_2KindFilter::All | Patch37_2KindFilter::Removed
    );

    if state.tab_37_2 == Patch37_2Tab::All && !filtering {
        paint_season_lead(ui, doc, content_w, pal);
        ui.add_space(16.0);
        rendered_any = true;
    }

    if matches!(
        state.tab_37_2,
        Patch37_2Tab::All | Patch37_2Tab::OverviewAndHeroes
    ) && paint_overview_and_heroes(
        ui,
        doc,
        &query_lower,
        state.tribe_filter.as_deref(),
        kind_filter,
        content_w,
        assets,
        pal,
    ) {
        rendered_any = true;
    }

    if matches!(state.tab_37_2, Patch37_2Tab::All | Patch37_2Tab::Minions) {
        if want_new {
            let list: Vec<&NewCardEntry> = doc
                .new_minions
                .iter()
                .filter(|e| new_entry_matches(e, &query_lower, state.tribe_filter.as_deref()))
                .collect();
            if !list.is_empty() {
                let sub = format!("{} {}", list.len(), t("new minions", "новых существ"));
                paint_section_header(ui, t("New Minions", "Новые существа"), Some(&sub), pal);
                paint_two_col_grid(
                    ui,
                    &list,
                    content_w,
                    TWO_COL_COMPACT_MIN_W,
                    pal,
                    |ui, entry, col_w| {
                        paint_new_card_row(ui, entry, state.density, col_w, assets, pal);
                    },
                );
                ui.add_space(16.0);
                rendered_any = true;
            }
        }

        if want_changed {
            let ret_chg: Vec<&CardDiffEntry> = doc
                .returning_minion_changes
                .iter()
                .filter(|e| {
                    diff_entry_matches(e, &query_lower, state.tribe_filter.as_deref(), assets)
                })
                .collect();
            if !ret_chg.is_empty() {
                let sub = format!(
                    "{} {}",
                    ret_chg.len(),
                    t("returning minions updated", "вернувшихся существ изменено")
                );
                paint_section_header(
                    ui,
                    t(
                        "Returning Minions with Changes",
                        "Возвращённые существа с изменениями",
                    ),
                    Some(&sub),
                    pal,
                );
                paint_two_col_grid(
                    ui,
                    &ret_chg,
                    content_w,
                    diff_grid_min_w(state.density),
                    pal,
                    |ui, entry, col_w| {
                        paint_card_diff_row(ui, entry, state.density, col_w, assets, pal);
                    },
                );
                ui.add_space(16.0);
                rendered_any = true;
            }

            let chg: Vec<&CardDiffEntry> = doc
                .minion_changes
                .iter()
                .filter(|e| {
                    diff_entry_matches(e, &query_lower, state.tribe_filter.as_deref(), assets)
                })
                .collect();
            if !chg.is_empty() {
                let sub = format!(
                    "{} · {}",
                    chg.len(),
                    t(
                        "Green = Buff · Red = Nerf · Gold = Adjusted",
                        "Зелёный = Ап · Красный = Нерф · Золотой = Измен."
                    )
                );
                paint_section_header(
                    ui,
                    t("Changed Minions", "Изменения существ"),
                    Some(&sub),
                    pal,
                );
                paint_two_col_grid(
                    ui,
                    &chg,
                    content_w,
                    diff_grid_min_w(state.density),
                    pal,
                    |ui, entry, col_w| {
                        paint_card_diff_row(ui, entry, state.density, col_w, assets, pal);
                    },
                );
                ui.add_space(16.0);
                rendered_any = true;
            }
        }

        let ret_pool: Vec<&PoolCardRef> = if want_returning {
            doc.returning_minions
                .iter()
                .filter(|e| {
                    pool_ref_matches(e, &query_lower, state.tribe_filter.as_deref(), assets)
                })
                .collect()
        } else {
            Vec::new()
        };
        let rem_pool: Vec<&PoolCardRef> = if want_removed {
            doc.removed_minions
                .iter()
                .filter(|e| {
                    pool_ref_matches(e, &query_lower, state.tribe_filter.as_deref(), assets)
                })
                .collect()
        } else {
            Vec::new()
        };
        if !ret_pool.is_empty() || !rem_pool.is_empty() {
            let expand_removed = filtering
                || state.tab_37_2 == Patch37_2Tab::Minions
                || kind_filter == Patch37_2KindFilter::Removed
                || state.show_removed_minions;
            paint_collapsible_pool_section(
                ui,
                t("Minion Pool Updates", "Обновление пула существ"),
                t("RETURNING MINIONS", "ВОЗВРАЩЕНИЕ В ПУЛ"),
                &ret_pool,
                t("REMOVED MINIONS", "УДАЛЕНО ИЗ ПУЛА"),
                &rem_pool,
                true,
                expand_removed,
                &mut state.show_removed_minions,
                content_w,
                assets,
                pal,
            );
            ui.add_space(18.0);
            rendered_any = true;
        }
    }

    if matches!(state.tab_37_2, Patch37_2Tab::All | Patch37_2Tab::Spells) {
        if want_new {
            let list: Vec<&NewCardEntry> = doc
                .new_tavern_spells
                .iter()
                .filter(|e| new_entry_matches(e, &query_lower, state.tribe_filter.as_deref()))
                .collect();
            if !list.is_empty() {
                paint_section_header(
                    ui,
                    t("New Tavern Spells", "Новые заклинания таверны"),
                    Some(&format!("{} {}", list.len(), t("spells", "заклинаний"))),
                    pal,
                );
                paint_two_col_grid(
                    ui,
                    &list,
                    content_w,
                    TWO_COL_COMPACT_MIN_W,
                    pal,
                    |ui, entry, col_w| {
                        paint_new_card_row(ui, entry, state.density, col_w, assets, pal);
                    },
                );
                ui.add_space(16.0);
                rendered_any = true;
            }
        }
        if want_changed {
            let chg: Vec<&CardDiffEntry> = doc
                .tavern_spell_changes
                .iter()
                .filter(|e| {
                    diff_entry_matches(e, &query_lower, state.tribe_filter.as_deref(), assets)
                })
                .collect();
            if !chg.is_empty() {
                paint_section_header(
                    ui,
                    t(
                        "Returning Tavern Spells with Changes",
                        "Возвращённые заклинания с изменениями",
                    ),
                    None,
                    pal,
                );
                paint_two_col_grid(
                    ui,
                    &chg,
                    content_w,
                    diff_grid_min_w(state.density),
                    pal,
                    |ui, entry, col_w| {
                        paint_card_diff_row(ui, entry, state.density, col_w, assets, pal);
                    },
                );
                ui.add_space(16.0);
                rendered_any = true;
            }
        }
        let ret_sp: Vec<&PoolCardRef> = if want_returning {
            doc.returning_tavern_spells
                .iter()
                .filter(|e| {
                    pool_ref_matches(e, &query_lower, state.tribe_filter.as_deref(), assets)
                })
                .collect()
        } else {
            Vec::new()
        };
        let rem_sp: Vec<&PoolCardRef> = if want_removed {
            doc.removed_tavern_spells
                .iter()
                .filter(|e| {
                    pool_ref_matches(e, &query_lower, state.tribe_filter.as_deref(), assets)
                })
                .collect()
        } else {
            Vec::new()
        };
        if !ret_sp.is_empty() || !rem_sp.is_empty() {
            let mut always_open = true;
            paint_collapsible_pool_section(
                ui,
                t("Tavern Spell Pool Updates", "Пул заклинаний таверны"),
                t("RETURNING SPELLS", "ВОЗВРАЩЕНЫ"),
                &ret_sp,
                t("REMOVED SPELLS", "УДАЛЕНЫ"),
                &rem_sp,
                true,
                true,
                &mut always_open,
                content_w,
                assets,
                pal,
            );
            ui.add_space(18.0);
            rendered_any = true;
        }
    }

    if matches!(state.tab_37_2, Patch37_2Tab::All | Patch37_2Tab::Timewarped) {
        if paint_timewarp_tier(
            ui,
            t("Minor Timewarp (Turn 6)", "Малый искажённый (6-й ход)"),
            &doc.new_minor_timewarp,
            &doc.minor_timewarp_changes,
            &doc.returning_minor_timewarp,
            &doc.removed_minor_timewarp,
            want_new,
            want_changed,
            want_returning,
            want_removed,
            filtering,
            kind_filter,
            state.tab_37_2 == Patch37_2Tab::Timewarped,
            &mut state.show_returning_minor_tw,
            &query_lower,
            state.tribe_filter.as_deref(),
            state.density,
            content_w,
            assets,
            pal,
        ) {
            rendered_any = true;
        }
        if paint_timewarp_tier(
            ui,
            t("Major Timewarp (Turn 9)", "Большой искажённый (9-й ход)"),
            &doc.new_major_timewarp,
            &doc.major_timewarp_changes,
            &doc.returning_major_timewarp,
            &doc.removed_major_timewarp,
            want_new,
            want_changed,
            want_returning,
            want_removed,
            filtering,
            kind_filter,
            state.tab_37_2 == Patch37_2Tab::Timewarped,
            &mut state.show_returning_major_tw,
            &query_lower,
            state.tribe_filter.as_deref(),
            state.density,
            content_w,
            assets,
            pal,
        ) {
            rendered_any = true;
        }
    }

    if matches!(state.tab_37_2, Patch37_2Tab::All | Patch37_2Tab::Trinkets) {
        let ret_t: Vec<&PoolCardRef> = if want_returning {
            doc.returning_lesser_trinkets
                .iter()
                .filter(|e| {
                    pool_ref_matches(e, &query_lower, state.tribe_filter.as_deref(), assets)
                })
                .collect()
        } else {
            Vec::new()
        };
        let rem_lt: Vec<&PoolCardRef> = if want_removed {
            doc.removed_lesser_trinkets
                .iter()
                .filter(|e| {
                    pool_ref_matches(e, &query_lower, state.tribe_filter.as_deref(), assets)
                })
                .collect()
        } else {
            Vec::new()
        };
        let rem_gt: Vec<&PoolCardRef> = if want_removed {
            doc.removed_greater_trinkets
                .iter()
                .filter(|e| {
                    pool_ref_matches(e, &query_lower, state.tribe_filter.as_deref(), assets)
                })
                .collect()
        } else {
            Vec::new()
        };
        if !ret_t.is_empty() || !rem_lt.is_empty() || !rem_gt.is_empty() {
            paint_section_header(
                ui,
                t(
                    "Trinket Pool (Marin & Buttons)",
                    "Пул аксессуаров (Марин и Баттонс)",
                ),
                Some(t(
                    "Trinkets rotated out as main system; Marin & Buttons still access this pool.",
                    "Аксессуары выведены как основная механика; Марин и Баттонс сохраняют доступ к пулу.",
                )),
                pal,
            );
            ui.add_space(10.0);
            if !ret_t.is_empty() {
                paint_pool_group(
                    ui,
                    t("RETURNING LESSER TRINKETS", "ВОЗВРАЩЁННЫЕ МАЛЫЕ АКСЕССУАРЫ"),
                    pal.hero_win,
                    &ret_t,
                    assets,
                    pal,
                );
                ui.add_space(10.0);
            }
            if content_w >= 680.0 && !rem_lt.is_empty() && !rem_gt.is_empty() {
                ui.columns(2, |cols| {
                    cols[0].set_width(cols[0].available_width().max(200.0));
                    paint_pool_group(
                        &mut cols[0],
                        t("REMOVED LESSER TRINKETS", "УДАЛЁННЫЕ МАЛЫЕ АКСЕССУАРЫ"),
                        pal.hero_loss,
                        &rem_lt,
                        assets,
                        pal,
                    );
                    cols[1].set_width(cols[1].available_width().max(200.0));
                    paint_pool_group(
                        &mut cols[1],
                        t("REMOVED GREATER TRINKETS", "УДАЛЁННЫЕ БОЛЬШИЕ АКСЕССУАРЫ"),
                        pal.hero_loss,
                        &rem_gt,
                        assets,
                        pal,
                    );
                });
            } else {
                if !rem_lt.is_empty() {
                    paint_pool_group(
                        ui,
                        t("REMOVED LESSER TRINKETS", "УДАЛЁННЫЕ МАЛЫЕ АКСЕССУАРЫ"),
                        pal.hero_loss,
                        &rem_lt,
                        assets,
                        pal,
                    );
                    ui.add_space(10.0);
                }
                if !rem_gt.is_empty() {
                    paint_pool_group(
                        ui,
                        t("REMOVED GREATER TRINKETS", "УДАЛЁННЫЕ БОЛЬШИЕ АКСЕССУАРЫ"),
                        pal.hero_loss,
                        &rem_gt,
                        assets,
                        pal,
                    );
                }
            }
            ui.add_space(18.0);
            rendered_any = true;
        }
    }

    if !rendered_any {
        ui.add_space(36.0);
        ui.vertical_centered(|ui| {
            ui.label(
                egui::RichText::new(t(
                    "No Patch 37.2 notes match the active filters.",
                    "Нет изменений патча 37.2, подходящих под выбранные фильтры.",
                ))
                .font(sans(TYPE_BODY))
                .color(pal.text_muted),
            );
            ui.add_space(10.0);
            if hairline_action(ui, t("Reset filters", "Сбросить фильтры"), false, true).clicked()
            {
                state.reset_37_2_filters();
            }
        });
    }
}

fn paint_season_lead(ui: &mut egui::Ui, doc: &Patch37_2Doc, content_w: f32, pal: Palette) {
    let resp = egui::Frame::NONE
        .fill(pal.surface)
        .inner_margin(Margin::symmetric(16, 12))
        .show(ui, |ui| {
            ui.set_width((content_w - 32.0).max(220.0));
            ui.label(
                egui::RichText::new(t(
                    "SEASON 15 OVERVIEW · TIMEWARPED TAVERN RETURNS",
                    "ОБЗОР СЕЗОНА 15 · ВОЗВРАЩЕНИЕ ТАВЕРНЫ ВРЕМЕНИ",
                ))
                .font(mono(TYPE_EYEBROW))
                .color(pal.accent_coral),
            );
            ui.add_space(6.0);
            let prose_w = (content_w - 40.0).clamp(200.0, MAX_PROSE_WIDTH);
            ui.allocate_ui_with_layout(
                Vec2::new(prose_w, 0.0),
                egui::Layout::top_down(egui::Align::LEFT),
                |ui| {
                    ui.set_width(prose_w);
                    ui.label(
                        egui::RichText::new(doc.summary_lead)
                            .font(sans(TYPE_BODY))
                            .color(pal.text_secondary),
                    );
                },
            );
        });
    let r = resp.response.rect;
    ui.painter().rect_filled(
        Rect::from_min_size(r.min, Vec2::new(2.0, r.height())),
        CornerRadius::ZERO,
        pal.accent_coral,
    );
}

#[allow(clippy::too_many_arguments)]
fn paint_overview_and_heroes(
    ui: &mut egui::Ui,
    doc: &Patch37_2Doc,
    query_lower: &str,
    tribe_filter: Option<&str>,
    kind_filter: Patch37_2KindFilter,
    content_w: f32,
    assets: &mut SharedAssets,
    pal: Palette,
) -> bool {
    let mut rendered = false;
    let allow_system = matches!(
        kind_filter,
        Patch37_2KindFilter::All | Patch37_2KindFilter::New | Patch37_2KindFilter::Changed
    );
    if allow_system && tribe_filter.is_none() {
        let kws: Vec<&KeywordSummary> = doc
            .keywords
            .iter()
            .filter(|k| {
                query_lower.is_empty()
                    || contains_ignore_ascii(k.title, query_lower)
                    || contains_ignore_ascii(k.body, query_lower)
            })
            .collect();
        if !kws.is_empty() {
            paint_section_header(
                ui,
                t(
                    "New Keywords & Gameplay System",
                    "Новые свойства и механики",
                ),
                None,
                pal,
            );
            ui.add_space(8.0);
            paint_two_col_grid(
                ui,
                &kws,
                content_w,
                TWO_COL_COMPACT_MIN_W,
                pal,
                |ui, kw, col_w| {
                    let resp = egui::Frame::NONE
                        .fill(pal.surface)
                        .inner_margin(Margin::symmetric(14, 10))
                        .show(ui, |ui| {
                            let inner_w = (col_w - 28.0).max(200.0);
                            let prose_w = inner_w.min(MAX_PROSE_WIDTH);
                            ui.set_width(inner_w);
                            ui.label(
                                egui::RichText::new(kw.title)
                                    .font(sans_bold(TYPE_CARD))
                                    .color(pal.text_primary),
                            );
                            ui.add_space(4.0);
                            ui.allocate_ui_with_layout(
                                Vec2::new(prose_w, 0.0),
                                egui::Layout::top_down(egui::Align::LEFT),
                                |ui| {
                                    ui.set_width(prose_w);
                                    ui.label(
                                        egui::RichText::new(kw.body)
                                            .font(sans(TYPE_BODY))
                                            .color(pal.text_secondary),
                                    );
                                },
                            );
                        });
                    let r = resp.response.rect;
                    ui.painter().rect_filled(
                        Rect::from_min_size(r.min, Vec2::new(2.0, r.height())),
                        CornerRadius::ZERO,
                        pal.hero_win,
                    );
                    ui.add_space(6.0);
                },
            );
            ui.add_space(10.0);
            rendered = true;
        }
    }

    let heroes: Vec<&HeroUpdateEntry> = doc
        .hero_updates
        .iter()
        .filter(|h| {
            let kind_ok = match kind_filter {
                Patch37_2KindFilter::All => true,
                Patch37_2KindFilter::New => h.kind_label == "NEW HERO",
                Patch37_2KindFilter::Changed => h.kind_label != "NEW HERO",
                Patch37_2KindFilter::Returning | Patch37_2KindFilter::Removed => false,
            };
            kind_ok
                && tribe_filter.is_none()
                && (query_lower.is_empty()
                    || contains_ignore_ascii(h.name, query_lower)
                    || contains_ignore_ascii(h.hero_power, query_lower)
                    || contains_ignore_ascii(h.details, query_lower))
        })
        .collect();
    let lobby_lines: Vec<&str> = if matches!(
        kind_filter,
        Patch37_2KindFilter::All | Patch37_2KindFilter::Changed
    ) && tribe_filter.is_none()
    {
        doc.hero_lobby_changes
            .iter()
            .copied()
            .filter(|l| query_lower.is_empty() || contains_ignore_ascii(l, query_lower))
            .collect()
    } else {
        Vec::new()
    };
    let show_deity = matches!(
        kind_filter,
        Patch37_2KindFilter::All | Patch37_2KindFilter::Changed
    ) && tribe_filter.is_none_or(|t| t == "Aberration")
        && (query_lower.is_empty()
            || contains_ignore_ascii(doc.deity_note, query_lower)
            || contains_ignore_ascii("Deity N'Zoth C'Thun Y'Shaarj", query_lower));

    if !heroes.is_empty() || !lobby_lines.is_empty() || show_deity {
        paint_section_header(ui, t("Heroes & Deities", "Герои и Божества"), None, pal);
        ui.add_space(8.0);
        if !heroes.is_empty() {
            paint_two_col_grid(
                ui,
                &heroes,
                content_w,
                TWO_COL_COMPACT_MIN_W,
                pal,
                |ui, h, col_w| {
                    paint_hero_update_row(ui, h, col_w, assets, pal);
                },
            );
        }
        let inner_w = (content_w - 28.0).max(200.0);
        let prose_w = inner_w.min(MAX_PROSE_WIDTH);
        if !lobby_lines.is_empty() {
            egui::Frame::NONE
                .fill(pal.surface)
                .inner_margin(Margin::symmetric(14, 10))
                .show(ui, |ui| {
                    ui.set_width(inner_w);
                    ui.label(
                        egui::RichText::new(t("HERO LOBBY UPDATES", "ИЗМЕНЕНИЯ ЛОББИ ГЕРОЕВ"))
                            .font(mono(TYPE_EYEBROW))
                            .color(pal.gold_accent),
                    );
                    ui.add_space(4.0);
                    ui.allocate_ui_with_layout(
                        Vec2::new(prose_w, 0.0),
                        egui::Layout::top_down(egui::Align::LEFT),
                        |ui| {
                            ui.set_width(prose_w);
                            for line in &lobby_lines {
                                ui.label(
                                    egui::RichText::new(format!("• {line}"))
                                        .font(sans(TYPE_BODY))
                                        .color(pal.text_secondary),
                                );
                            }
                        },
                    );
                });
            ui.add_space(8.0);
        }
        if show_deity {
            let resp = egui::Frame::NONE
                .fill(pal.surface)
                .inner_margin(Margin::symmetric(14, 10))
                .show(ui, |ui| {
                    ui.set_width(inner_w);
                    ui.label(
                        egui::RichText::new(t("DEITY UPDATE", "ОБНОВЛЕНИЕ БОЖЕСТВ"))
                            .font(mono(TYPE_EYEBROW))
                            .color(pal.accent_coral),
                    );
                    ui.add_space(4.0);
                    ui.allocate_ui_with_layout(
                        Vec2::new(prose_w, 0.0),
                        egui::Layout::top_down(egui::Align::LEFT),
                        |ui| {
                            ui.set_width(prose_w);
                            ui.label(
                                egui::RichText::new(doc.deity_note)
                                    .font(sans(TYPE_BODY))
                                    .color(pal.text_secondary),
                            );
                        },
                    );
                });
            let r = resp.response.rect;
            ui.painter().rect_filled(
                Rect::from_min_size(r.min, Vec2::new(2.0, r.height())),
                CornerRadius::ZERO,
                pal.accent_coral,
            );
        }
        ui.add_space(16.0);
        rendered = true;
    }

    if matches!(
        kind_filter,
        Patch37_2KindFilter::All | Patch37_2KindFilter::Changed
    ) {
        let aff: Vec<&PoolCardRef> = doc
            .functionality_cards
            .iter()
            .filter(|e| pool_ref_matches(e, query_lower, tribe_filter, assets))
            .collect();
        let note_matches =
            query_lower.is_empty() || contains_ignore_ascii(doc.functionality_note, query_lower);
        if !aff.is_empty() || (tribe_filter.is_none() && note_matches) {
            paint_section_header(
                ui,
                t(
                    "Functionality Update · Space in Combat",
                    "Обновление механики · Место в бою",
                ),
                None,
                pal,
            );
            ui.add_space(8.0);
            let prose_w = content_w.clamp(200.0, MAX_PROSE_WIDTH);
            ui.allocate_ui_with_layout(
                Vec2::new(prose_w, 0.0),
                egui::Layout::top_down(egui::Align::LEFT),
                |ui| {
                    ui.set_width(prose_w);
                    ui.label(
                        egui::RichText::new(doc.functionality_note)
                            .font(sans(TYPE_BODY))
                            .color(pal.text_secondary),
                    );
                },
            );
            if !aff.is_empty() {
                ui.add_space(8.0);
                paint_pool_group(
                    ui,
                    t("AFFECTED CARDS (13)", "ЗАТРОНУТЫЕ КАРТЫ (13)"),
                    pal.gold_accent,
                    &aff,
                    assets,
                    pal,
                );
            }
            ui.add_space(18.0);
            rendered = true;
        }
    }

    rendered
}

fn paint_hero_update_row(
    ui: &mut egui::Ui,
    entry: &HeroUpdateEntry,
    avail_w: f32,
    assets: &mut SharedAssets,
    pal: Palette,
) {
    let text_x_rel = 60.0;
    let text_w = (avail_w - text_x_rel - 16.0).clamp(180.0, 780.0);
    let galley = ui.painter().layout_job(LayoutJob::simple(
        entry.details.to_owned(),
        sans(TYPE_BODY),
        pal.text_secondary,
        text_w,
    ));
    let row_h = (52.0 + galley.size().y).max(68.0);
    let (row_rect, resp) = ui.allocate_exact_size(Vec2::new(avail_w, row_h), Sense::click());
    if let Some(cid) = entry.card_id {
        attach_card_link_context_menu(&resp, cid, false, assets);
    }
    if !ui.is_rect_visible(row_rect) {
        return;
    }
    ui.painter().line_segment(
        [
            Pos2::new(row_rect.left(), row_rect.bottom()),
            Pos2::new(row_rect.right(), row_rect.bottom()),
        ],
        Stroke::new(1.0, pal.row_hairline),
    );
    let icon_center = Pos2::new(row_rect.left() + 26.0, row_rect.center().y);
    let is_new = entry.kind_label == "NEW HERO";
    let accent = if is_new {
        pal.hero_win
    } else {
        pal.gold_accent
    };
    if let Some(cid) = entry.card_id {
        assets.mark_card_visible(cid);
        assets.paint_circular_medallion(ui, icon_center, 18.0, cid, accent, 1.5, pal);
    } else {
        ui.painter()
            .circle(icon_center, 18.0, pal.surface, Stroke::new(1.5, accent));
        let initial = entry.name.chars().next().unwrap_or('H').to_string();
        ui.painter().text(
            icon_center,
            Align2::CENTER_CENTER,
            initial,
            sans_bold(TYPE_CARD),
            accent,
        );
    }

    let tx = row_rect.left() + text_x_rel;
    let ty = row_rect.top() + 10.0;
    let name_g = ui.painter().layout_no_wrap(
        entry.name.to_owned(),
        sans_bold(TYPE_CARD),
        pal.text_primary,
    );
    ui.painter()
        .galley(Pos2::new(tx, ty), name_g.clone(), pal.text_primary);
    let mut chip_x = paint_inline_mono_tag(
        ui.painter(),
        Pos2::new(tx + name_g.size().x + 10.0, ty + 1.0),
        entry.kind_label,
        accent,
        pal.tonal_fill,
        Some(accent),
    ) + 6.0;
    chip_x = paint_inline_mono_tag(
        ui.painter(),
        Pos2::new(chip_x, ty + 1.0),
        entry.hero_power,
        pal.text_secondary,
        pal.surface,
        None,
    );
    let _ = chip_x;
    ui.painter()
        .galley(Pos2::new(tx, ty + 24.0), galley, pal.text_secondary);
}

fn find_catalog_card_id<'a>(cards: &'a [Card], name: &str) -> Option<&'a str> {
    cards
        .iter()
        .find(|c| {
            c.name.eq_ignore_ascii_case(name)
                && !c.id.ends_with("_G")
                && !c.id.starts_with("TB_BaconUps_")
        })
        .map(|c| c.id.as_str())
}

fn paint_new_card_row(
    ui: &mut egui::Ui,
    entry: &NewCardEntry,
    density: PatchDensity,
    avail_w: f32,
    assets: &mut SharedAssets,
    pal: Palette,
) {
    let compact = density == PatchDensity::Compact;
    let text_x_rel = if compact { 58.0 } else { 88.0 };
    let text_w = (avail_w - text_x_rel - 10.0).clamp(180.0, 740.0);
    let rules_galley = ui.painter().layout_job(LayoutJob::simple(
        entry.rules.to_owned(),
        sans(TYPE_BODY),
        pal.text_secondary,
        text_w,
    ));
    let content_h = 48.0 + rules_galley.size().y;
    let min_h = if compact { 72.0 } else { 96.0 };
    let row_h = (content_h + 22.0).max(min_h);

    let (row_rect, resp) = ui.allocate_exact_size(Vec2::new(avail_w, row_h), Sense::click());
    let catalog_id = find_catalog_card_id(assets.cards(), entry.name).map(str::to_owned);
    if let Some(cid) = catalog_id.as_deref() {
        attach_card_link_context_menu(&resp, cid, false, assets);
    }
    if !ui.is_rect_visible(row_rect) {
        return;
    }
    if resp.hovered() {
        ui.painter()
            .rect_filled(row_rect, CornerRadius::ZERO, pal.hover_bg);
    }
    ui.painter().line_segment(
        [
            Pos2::new(row_rect.left(), row_rect.bottom()),
            Pos2::new(row_rect.right(), row_rect.bottom()),
        ],
        Stroke::new(1.0, pal.row_hairline),
    );

    if let Some(cid) = catalog_id.as_deref() {
        if compact {
            let icon_center = Pos2::new(row_rect.left() + 24.0, row_rect.center().y);
            assets.mark_card_visible(cid);
            assets.paint_circular_medallion(ui, icon_center, 18.0, cid, pal.hero_win, 1.5, pal);
        } else {
            let tok_rect = Rect::from_min_size(
                Pos2::new(row_rect.left() + 6.0, row_rect.center().y - 42.0),
                Vec2::new(70.0, 84.0),
            );
            if entry.atk.is_some() || entry.hp.is_some() {
                assets.paint_patch_minion_token(
                    ui, tok_rect, cid, entry.tier, entry.atk, entry.hp, None,
                );
            } else {
                assets.paint_patch_spell_token(
                    ui,
                    tok_rect,
                    cid,
                    entry.tier,
                    entry.cost,
                    Color32::WHITE,
                    pal,
                );
            }
        }
        if resp.hovered() {
            assets.show_tile_card_preview(
                ui.ctx(),
                Rect::from_min_size(row_rect.min, Vec2::new(260.0, row_rect.height())),
                cid,
                None,
            );
        }
    } else {
        // Fallback clean 1px-hairline stat/cost badge while catalog snapshot catches up
        let badge_rect = if compact {
            Rect::from_center_size(
                Pos2::new(row_rect.left() + 24.0, row_rect.center().y),
                Vec2::new(38.0, 38.0),
            )
        } else {
            Rect::from_center_size(
                Pos2::new(row_rect.left() + 41.0, row_rect.center().y),
                Vec2::new(66.0, 70.0),
            )
        };
        ui.painter().rect(
            badge_rect,
            CornerRadius::ZERO,
            pal.surface,
            Stroke::new(1.0, pal.hairline),
            StrokeKind::Inside,
        );
        let badge_txt = match (entry.atk, entry.hp, entry.cost, entry.tier) {
            (Some(a), Some(h), _, _) => format!("{a}/{h}"),
            (_, _, Some(c), _) => format!("{c}c"),
            (_, _, None, Some(t)) => format!("T{t}"),
            _ => "NEW".to_owned(),
        };
        ui.painter().text(
            badge_rect.center(),
            Align2::CENTER_CENTER,
            badge_txt,
            mono(if compact { TYPE_EYEBROW } else { TYPE_CARD }),
            pal.hero_win,
        );
    }

    let tx = row_rect.left() + text_x_rel;
    let mut cur_y = row_rect.top() + 11.0;
    let title_g = ui.painter().layout_no_wrap(
        entry.name.to_owned(),
        sans_bold(TYPE_CARD),
        pal.text_primary,
    );
    ui.painter()
        .galley(Pos2::new(tx, cur_y), title_g, pal.text_primary);
    cur_y += 22.0;

    let lang = current_lang();
    let ru = lang == Language::Ru;
    let mut chip_x = paint_inline_mono_tag(
        ui.painter(),
        Pos2::new(tx, cur_y),
        t("NEW", "НОВ."),
        pal.hero_win,
        pal.tonal_fill,
        Some(pal.hero_win),
    ) + 6.0;
    if let Some(tier) = entry.tier {
        let lbl = if ru {
            format!("Тир {tier}")
        } else {
            format!("Tier {tier}")
        };
        chip_x = paint_inline_mono_tag(
            ui.painter(),
            Pos2::new(chip_x, cur_y),
            &lbl,
            pal.text_primary,
            pal.tonal_fill,
            None,
        ) + 6.0;
    }
    if let Some(cost) = entry.cost {
        let lbl = if ru {
            format!("Цена {cost}")
        } else {
            format!("{cost} Cost")
        };
        chip_x = paint_inline_mono_tag(
            ui.painter(),
            Pos2::new(chip_x, cur_y),
            &lbl,
            pal.gold_accent,
            pal.tonal_fill,
            None,
        ) + 6.0;
    }
    if let Some(tr) = entry.tribe {
        chip_x = paint_inline_mono_tag(
            ui.painter(),
            Pos2::new(chip_x, cur_y),
            &race_label(tr, lang),
            pal.text_secondary,
            pal.tonal_fill,
            None,
        ) + 6.0;
    }
    if let (Some(a), Some(h)) = (entry.atk, entry.hp) {
        let _ = paint_inline_mono_tag(
            ui.painter(),
            Pos2::new(chip_x, cur_y),
            &format!("{a}/{h}"),
            pal.text_primary,
            pal.tonal_fill,
            None,
        );
    }
    cur_y += 24.0;
    ui.painter()
        .galley(Pos2::new(tx, cur_y), rules_galley, pal.text_secondary);
}

#[allow(clippy::too_many_arguments)]
fn paint_collapsible_pool_section(
    ui: &mut egui::Ui,
    heading: &str,
    ret_hdr: &str,
    returning: &[&PoolCardRef],
    rem_hdr: &str,
    removed: &[&PoolCardRef],
    collapse_removed: bool,
    expanded: bool,
    expand_flag: &mut bool,
    content_w: f32,
    assets: &mut SharedAssets,
    pal: Palette,
) {
    paint_section_header(ui, heading, None, pal);
    ui.add_space(10.0);

    let show_rem = expanded || !collapse_removed;
    if content_w >= 680.0 && !returning.is_empty() && !removed.is_empty() && show_rem {
        ui.columns(2, |cols| {
            cols[0].set_width(cols[0].available_width().max(200.0));
            paint_pool_group(&mut cols[0], ret_hdr, pal.hero_win, returning, assets, pal);
            cols[1].set_width(cols[1].available_width().max(200.0));
            paint_pool_group(&mut cols[1], rem_hdr, pal.hero_loss, removed, assets, pal);
        });
        return;
    }

    if !returning.is_empty() {
        paint_pool_group(ui, ret_hdr, pal.hero_win, returning, assets, pal);
        ui.add_space(10.0);
    }
    if !removed.is_empty() {
        if show_rem {
            paint_pool_group(ui, rem_hdr, pal.hero_loss, removed, assets, pal);
        } else {
            let toggle_lbl = if current_lang() == Language::Ru {
                format!("Показать удалённых ({})", removed.len())
            } else {
                format!("Show {rem_hdr} ({})", removed.len())
            };
            if hairline_action(ui, &toggle_lbl, false, true).clicked() {
                *expand_flag = true;
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_timewarp_tier(
    ui: &mut egui::Ui,
    tier_title: &str,
    new_list: &[NewCardEntry],
    changes: &[CardDiffEntry],
    returning: &[PoolCardRef],
    removed: &[PoolCardRef],
    want_new: bool,
    want_changed: bool,
    want_returning: bool,
    want_removed: bool,
    filtering: bool,
    kind_filter: Patch37_2KindFilter,
    in_timewarp_tab: bool,
    show_returning_flag: &mut bool,
    query_lower: &str,
    tribe_filter: Option<&str>,
    density: PatchDensity,
    content_w: f32,
    assets: &mut SharedAssets,
    pal: Palette,
) -> bool {
    let mut rendered = false;
    let filt_new: Vec<&NewCardEntry> = if want_new {
        new_list
            .iter()
            .filter(|e| new_entry_matches(e, query_lower, tribe_filter))
            .collect()
    } else {
        Vec::new()
    };
    let filt_chg: Vec<&CardDiffEntry> = if want_changed {
        changes
            .iter()
            .filter(|e| diff_entry_matches(e, query_lower, tribe_filter, assets))
            .collect()
    } else {
        Vec::new()
    };
    let filt_ret: Vec<&PoolCardRef> = if want_returning {
        returning
            .iter()
            .filter(|e| pool_ref_matches(e, query_lower, tribe_filter, assets))
            .collect()
    } else {
        Vec::new()
    };
    let filt_rem: Vec<&PoolCardRef> = if want_removed {
        removed
            .iter()
            .filter(|e| pool_ref_matches(e, query_lower, tribe_filter, assets))
            .collect()
    } else {
        Vec::new()
    };

    if filt_new.is_empty() && filt_chg.is_empty() && filt_ret.is_empty() && filt_rem.is_empty() {
        return false;
    }

    paint_section_header(ui, tier_title, None, pal);
    ui.add_space(6.0);

    if !filt_new.is_empty() {
        ui.label(
            egui::RichText::new(format!(
                "{} ({})",
                t("NEW TIMEWARPED CARDS", "НОВЫЕ КАРТЫ ВРЕМЕНИ"),
                filt_new.len()
            ))
            .font(mono(TYPE_EYEBROW))
            .color(pal.hero_win),
        );
        ui.add_space(4.0);
        paint_two_col_grid(
            ui,
            &filt_new,
            content_w,
            TWO_COL_COMPACT_MIN_W,
            pal,
            |ui, entry, col_w| {
                paint_new_card_row(ui, entry, density, col_w, assets, pal);
            },
        );
        ui.add_space(12.0);
        rendered = true;
    }

    if !filt_chg.is_empty() {
        ui.label(
            egui::RichText::new(format!(
                "{} ({})",
                t("RETURNING WITH CHANGES", "ВОЗВРАЩЕНЫ С ИЗМЕНЕНИЯМИ"),
                filt_chg.len()
            ))
            .font(mono(TYPE_EYEBROW))
            .color(pal.gold_accent),
        );
        ui.add_space(4.0);
        paint_two_col_grid(
            ui,
            &filt_chg,
            content_w,
            diff_grid_min_w(density),
            pal,
            |ui, entry, col_w| {
                paint_card_diff_row(ui, entry, density, col_w, assets, pal);
            },
        );
        ui.add_space(12.0);
        rendered = true;
    }

    if !filt_ret.is_empty() || !filt_rem.is_empty() {
        let expand_ret = filtering
            || in_timewarp_tab
            || kind_filter == Patch37_2KindFilter::Returning
            || *show_returning_flag;
        if !filt_ret.is_empty() {
            if expand_ret {
                paint_pool_group(
                    ui,
                    t("RETURNING TO POOL", "ВОЗВРАЩЕНИЕ В ПУЛ"),
                    pal.hero_win,
                    &filt_ret,
                    assets,
                    pal,
                );
                ui.add_space(10.0);
            } else {
                let lbl = if current_lang() == Language::Ru {
                    format!("Показать возвращённые карты ({})", filt_ret.len())
                } else {
                    format!("Show Returning Cards ({})", filt_ret.len())
                };
                if hairline_action(ui, &lbl, false, true).clicked() {
                    *show_returning_flag = true;
                }
                ui.add_space(8.0);
            }
            rendered = true;
        }
        if !filt_rem.is_empty() {
            paint_pool_group(
                ui,
                t("REMOVED FROM POOL", "УДАЛЕНО ИЗ ПУЛА"),
                pal.hero_loss,
                &filt_rem,
                assets,
                pal,
            );
            ui.add_space(12.0);
            rendered = true;
        }
    }

    ui.add_space(8.0);
    rendered
}

fn new_entry_matches(entry: &NewCardEntry, query_lower: &str, tribe_filter: Option<&str>) -> bool {
    if let Some(t_f) = tribe_filter
        && entry.tribe != Some(t_f)
    {
        return false;
    }
    query_lower.is_empty()
        || contains_ignore_ascii(entry.name, query_lower)
        || contains_ignore_ascii(entry.rules, query_lower)
        || entry
            .tribe
            .is_some_and(|tr| contains_ignore_ascii(tr, query_lower))
}

fn diff_entry_matches(
    entry: &CardDiffEntry,
    query_lower: &str,
    tribe_filter: Option<&str>,
    assets: &SharedAssets,
) -> bool {
    if let Some(t_f) = tribe_filter
        && entry.old.tribe != Some(t_f)
        && entry.new.tribe != Some(t_f)
    {
        return false;
    }
    query_lower.is_empty()
        || contains_ignore_ascii(entry.name, query_lower)
        || contains_ignore_ascii(entry.old.rules, query_lower)
        || contains_ignore_ascii(entry.new.rules, query_lower)
        || (!entry.card_id.is_empty()
            && super::localized_matches(entry.card_id, query_lower, assets))
}

fn pool_ref_matches(
    entry: &PoolCardRef,
    query_lower: &str,
    tribe_filter: Option<&str>,
    assets: &SharedAssets,
) -> bool {
    if let Some(t_f) = tribe_filter
        && entry.tribe != t_f
    {
        return false;
    }
    query_lower.is_empty()
        || contains_ignore_ascii(entry.name, query_lower)
        || (!entry.card_id.is_empty()
            && localized_card_title(entry.card_id, entry.name, assets)
                .to_lowercase()
                .contains(query_lower))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{ThemeMode, apply_theme};
    use eframe::egui::epaint::Shape;

    fn collect_text_positions(shape: &Shape, out: &mut Vec<(String, f32)>) {
        match shape {
            Shape::Text(t) => out.push((t.galley.text().to_owned(), t.pos.x)),
            Shape::Vec(v) => {
                for s in v {
                    collect_text_positions(s, out);
                }
            }
            _ => {}
        }
    }

    #[test]
    fn patch_37_2_has_full_blizzard_dataset_and_banner_transitions() {
        let doc = patch_37_2();
        assert_eq!(doc.version, "37.2");
        assert_eq!(doc.new_minions.len(), 66);
        assert_eq!(doc.returning_minion_changes.len(), 19);
        assert_eq!(doc.minion_changes.len(), 24);
        assert_eq!(doc.returning_minions.len(), 23);
        assert_eq!(doc.removed_minions.len(), 108);
        assert_eq!(doc.new_tavern_spells.len(), 9);
        assert_eq!(doc.tavern_spell_changes.len(), 2);
        assert_eq!(doc.new_minor_timewarp.len(), 37);
        assert_eq!(doc.minor_timewarp_changes.len(), 12);
        assert_eq!(doc.new_major_timewarp.len(), 44);
        assert_eq!(doc.major_timewarp_changes.len(), 11);
        assert_eq!(doc.functionality_cards.len(), 13);

        let top = patch_37_2_banner(true);
        assert_eq!(top.badge, "NEW PATCH");
        let div = patch_37_2_banner(false);
        assert_eq!(div.badge, "PATCH NOTES");
    }

    #[test]
    fn patch_37_2_renders_headless_without_panic() {
        let ctx = egui::Context::default();
        let mut assets = SharedAssets::new(
            ctx.clone(),
            std::sync::Arc::new(Vec::new()),
            std::sync::Arc::new(std::collections::HashMap::new()),
        );
        let mut state = PatchNotesState::new_37_2();

        for mode in [ThemeMode::Dark, ThemeMode::Light] {
            apply_theme(&ctx, mode);
            let pal = Palette::of(&ctx);
            for density in [PatchDensity::Tokens, PatchDensity::Compact] {
                state.density = density;
                for tab in Patch37_2Tab::ALL {
                    state.tab_37_2 = tab;
                    state.reset_scroll = true;
                    let raw = egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(
                            Pos2::ZERO,
                            Vec2::new(1440.0, 900.0),
                        )),
                        ..Default::default()
                    };
                    let _ = ctx.run(raw, |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            show_patch_37_2(ui, &mut state, &mut assets, pal);
                        });
                    });
                }
            }
        }
    }

    #[test]
    fn patch_37_2_header_is_left_anchored_and_responsive() {
        let ctx = egui::Context::default();
        apply_theme(&ctx, ThemeMode::Dark);
        let pal = Palette::of(&ctx);
        let mut assets = SharedAssets::new(
            ctx.clone(),
            std::sync::Arc::new(Vec::new()),
            std::sync::Arc::new(std::collections::HashMap::new()),
        );
        let mut state = PatchNotesState::new_37_2();

        for (w, h) in [(1920.0_f32, 1080.0_f32), (1024.0_f32, 768.0_f32)] {
            state.reset_scroll = true;
            let mut last_output = None;
            for _ in 0..2 {
                let raw = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(w, h))),
                    ..Default::default()
                };
                last_output = Some(ctx.run(raw, |ctx| {
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE.inner_margin(Margin::ZERO))
                        .show(ctx, |ui| {
                            show_patch_37_2(ui, &mut state, &mut assets, pal);
                        });
                }));
            }
            let output = last_output.expect("frame output");
            let mut positioned = Vec::new();
            for cs in &output.shapes {
                collect_text_positions(&cs.shape, &mut positioned);
            }
            let back_x = positioned
                .iter()
                .find(|(txt, _)| txt.contains("← Matches") || txt.contains("← Матчи"))
                .map(|(_, x)| *x)
                .expect("← Matches breadcrumb text should be rendered");
            assert!(
                back_x >= f32::from(PAGE_PAD_X) && back_x <= 48.0,
                "{w}x{h}: ← Matches must be left-anchored near PAGE_PAD_X={}, got x={back_x}",
                PAGE_PAD_X
            );
        }
    }
}
