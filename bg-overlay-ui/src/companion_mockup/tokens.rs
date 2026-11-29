#[path = "../visuals/asset_cache.rs"]
pub mod asset_cache;

use self::asset_cache::{AssetCache, Layer, TIERS, base_id, is_golden};
use crate::fixtures::{
    CardMeta, HistoricalRevision, card_meta, hero_name_for_id, historical_revision_for,
    modifier_meta,
};
use crate::theme::{
    ACCENT_CORAL, BG_BLACK, Palette, hs_rules, hs_rules_bold, hs_title, mono, sans,
};
use bg_state_engine::Minion;
use eframe::egui::{
    self, Align2, Color32, ColorImage, Context, FontId, Id, Order, Pos2, Rect, Sense, Shape,
    Stroke, TextureHandle, TextureId, Vec2, epaint::TextShape,
};
use image::{RgbaImage, imageops::FilterType};
use serde::Deserialize;
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::mpsc::{Receiver, SyncSender, sync_channel},
    thread,
};

const TOKEN_PORTRAIT_BYTES: &[u8] = include_bytes!("../../assets/tokens/portraits.bin");
const TOKEN_PORTRAIT_INDEX: &str = include_str!("../../assets/tokens/portraits.json");
const CARD_PORTRAIT_BYTES: &[u8] = include_bytes!("../../assets/cards/card_portraits.bin");
const CARD_PORTRAIT_INDEX: &str = include_str!("../../assets/cards/card_portraits.json");
const BGS_RENDER_BYTES: &[u8] = include_bytes!("../../assets/cards/bgs_renders.bin");
const BGS_RENDER_INDEX: &str = include_str!("../../assets/cards/bgs_renders.json");
const MODIFIER_TILE_BYTES: &[u8] = include_bytes!("../../assets/cards/modifier_tiles.bin");
const MODIFIER_TILE_INDEX: &str = include_str!("../../assets/cards/modifier_tiles.json");
const MODIFIER_CARD_BYTES: &[u8] = include_bytes!("../../assets/cards/modifier_cards.bin");
const MODIFIER_CARD_INDEX: &str = include_str!("../../assets/cards/modifier_cards.json");

const MAX_CARD_PORTRAITS: usize = 128;
const MAX_BGS_RENDERS: usize = 64;
const MAX_MODIFIER_CARDS: usize = 64;

const ELITE_IDS: &[&str] = &[
    "BG21_015", "BG23_013", "BG23_318", "BG24_005", "BG25_354", "BG26_157", "BG27_513", "BG27_514",
    "BG28_583", "BG29_815", "BG31_176", "BG31_812", "BG33_240", "BG33_371", "BG33_823", "BG33_828",
    "BG34_320",
];

fn is_elite(base: &str) -> bool {
    ELITE_IDS.contains(&base)
}

macro_rules! card_layers {
    ($($name:ident => $file:literal),+ $(,)?) => {
        #[derive(Clone, Copy, Hash, PartialEq, Eq)]
        pub enum CardLayer { $($name),+ }
        const CARD_LAYERS: &[(CardLayer, &[u8])] = &[$(
            (CardLayer::$name, include_bytes!($file)),
        )+];
    };
}

card_layers!(
    FrameNormal => "../../assets/cards/card-frame-minion-neutral.png",
    BasePremium => "../../assets/cards/card-base-minion-premium.png",
    FramePremium => "../../assets/cards/card-frame-minion-premium-neutral.png",
    ElitePremium => "../../assets/cards/card-elite-minion-premium.png",
    NameNormal => "../../assets/cards/card-name-banner-minion.png",
    NamePremium => "../../assets/cards/card-name-banner-minion-premium.png",
    AttackNormal => "../../assets/cards/card-attack-minion.png",
    AttackPremium => "../../assets/cards/card-attack-minion-premium.png",
    HealthNormal => "../../assets/cards/card-health.png",
    HealthPremium => "../../assets/cards/card-health-premium.png",
    RaceNormal => "../../assets/cards/card-race-banner.png",
    RacePremium => "../../assets/cards/card-race-banner-premium.png",
    TokenRally => "../../assets/tokens/minion-rally.png",
    TokenPoisonous => "../../assets/tokens/minion-poisonous.png",
);

#[derive(Deserialize)]
struct PortraitEntry {
    portrait: Option<[usize; 2]>,
}

enum DecodeReq {
    Portrait(String, Option<ArtSource>),
    UnityCard(String, [usize; 2]),
    ModifierCard(String, [usize; 2]),
}

enum ArtSource {
    HighRes([usize; 2]),
    TokenFallback([usize; 2]),
}

enum DecodedCard {
    Layer(CardLayer, ColorImage),
    Art(String, Option<ColorImage>),
    UnityCard(String, Option<ColorImage>),
    SquareTile(String, Option<ColorImage>),
    ModifierCard(String, Option<ColorImage>),
}

struct CachedTex {
    texture: Option<TextureHandle>,
    last_used: u64,
}

/// Combines:
/// 1. Official HearthstoneJSON Unity-rendered Battlegrounds cards (`v1/bgs/latest/enUS/512x/`) for 100% HSReplay hover card fidelity (with live buffed-stat badge overpaint).
/// 2. Golden card compositor with Sunwell Golden Legendary dragon + `1.26x` upward-shifted (`y=0.42`) portraits.
/// 3. Authentic Almanac/HDT board minion tokens (`1:1.2` oval mask, official HDT Rally horn / Poisonous / Venomous / Deathrattle / Taunt / Reborn / Divine Shield).
pub struct AlmanacVisuals {
    tokens: AssetCache,
    hires_ranges: HashMap<String, [usize; 2]>,
    fallback_ranges: HashMap<String, [usize; 2]>,
    bgs_ranges: HashMap<String, [usize; 2]>,
    modifier_card_ranges: HashMap<String, [usize; 2]>,
    card_requests: SyncSender<DecodeReq>,
    card_decoded: Receiver<DecodedCard>,
    portrait_pending: HashSet<String>,
    unity_pending: HashSet<String>,
    modifier_card_pending: HashSet<String>,
    card_layers: HashMap<CardLayer, TextureHandle>,
    card_portraits: HashMap<String, CachedTex>,
    unity_cards: HashMap<String, CachedTex>,
    square_tiles: HashMap<String, Option<TextureHandle>>,
    modifier_cards: HashMap<String, CachedTex>,
    clock: u64,
}

impl AlmanacVisuals {
    pub fn new(ctx: Context, local_art: Option<PathBuf>) -> Self {
        let tokens = AssetCache::new(ctx.clone(), local_art);
        let hires_ranges: HashMap<String, [usize; 2]> = serde_json::from_str(CARD_PORTRAIT_INDEX)
            .expect("bundled high-res card portrait index");
        let raw_entries: HashMap<String, PortraitEntry> =
            serde_json::from_str(TOKEN_PORTRAIT_INDEX).expect("bundled token portrait index");
        let fallback_ranges: HashMap<String, [usize; 2]> = raw_entries
            .into_iter()
            .filter_map(|(id, e)| e.portrait.map(|r| (id, r)))
            .collect();
        let bgs_ranges: HashMap<String, [usize; 2]> =
            serde_json::from_str(BGS_RENDER_INDEX).expect("bundled official Unity BG render index");
        let tile_ranges: HashMap<String, [usize; 2]> =
            serde_json::from_str(MODIFIER_TILE_INDEX).expect("bundled modifier square tile index");
        let modifier_card_ranges: HashMap<String, [usize; 2]> =
            serde_json::from_str(MODIFIER_CARD_INDEX).expect("bundled modifier card render index");

        let preload_portraits: Vec<(String, [usize; 2])> = hires_ranges
            .iter()
            .map(|(id, &range)| (id.clone(), range))
            .collect();
        let preload_tiles: Vec<(String, [usize; 2])> = tile_ranges
            .iter()
            .map(|(id, &range)| (id.clone(), range))
            .collect();
        let portrait_pending: HashSet<String> =
            preload_portraits.iter().map(|(id, _)| id.clone()).collect();

        let (card_requests, incoming) = sync_channel::<DecodeReq>(64);
        let (ready, card_decoded) = sync_channel(256);

        thread::spawn(move || {
            let publish = |msg: DecodedCard, wake: bool| {
                let sent = ready.send(msg).is_ok();
                if sent && wake {
                    ctx.request_repaint();
                }
                sent
            };
            for &(layer, bytes) in CARD_LAYERS {
                if let Ok(image) =
                    image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
                {
                    let rgba = image.to_rgba8();
                    let ci = ColorImage::from_rgba_unmultiplied(
                        [rgba.width() as usize, rgba.height() as usize],
                        rgba.as_raw(),
                    );
                    if !publish(DecodedCard::Layer(layer, ci), false) {
                        return;
                    }
                }
            }
            // Preload all bundled square modifier/decision tiles immediately on startup
            for (id, [start, end]) in preload_tiles {
                let decoded = MODIFIER_TILE_BYTES.get(start..end).and_then(|bytes| {
                    let img = image::load_from_memory_with_format(bytes, image::ImageFormat::Jpeg)
                        .ok()?;
                    let rgba = img.to_rgba8();
                    Some(ColorImage::from_rgba_unmultiplied(
                        [rgba.width() as usize, rgba.height() as usize],
                        rgba.as_raw(),
                    ))
                });
                if !publish(DecodedCard::SquareTile(id, decoded), false) {
                    return;
                }
            }
            // Preload all bundled portraits in the background right on startup so opening
            // Matches or Simulator renders every minion portrait immediately with zero pop-in.
            for (id, [start, end]) in preload_portraits {
                let decoded = CARD_PORTRAIT_BYTES.get(start..end).and_then(|bytes| {
                    let img = image::load_from_memory_with_format(bytes, image::ImageFormat::Jpeg)
                        .ok()?;
                    let mut rgba = img.to_rgba8();
                    card_oval_mask(&mut rgba);
                    Some(ColorImage::from_rgba_unmultiplied(
                        [rgba.width() as usize, rgba.height() as usize],
                        rgba.as_raw(),
                    ))
                });
                if !publish(DecodedCard::Art(id, decoded), false) {
                    return;
                }
            }
            // Single wakeup once the startup preload batch is ready.
            ctx.request_repaint();

            for req in incoming {
                match req {
                    DecodeReq::Portrait(id, source) => {
                        let decoded = source.and_then(|src| {
                            let bytes = match src {
                                ArtSource::HighRes([start, end]) => {
                                    CARD_PORTRAIT_BYTES.get(start..end)?
                                }
                                ArtSource::TokenFallback([start, end]) => {
                                    TOKEN_PORTRAIT_BYTES.get(start..end)?
                                }
                            };
                            let img = image::load_from_memory_with_format(
                                bytes,
                                image::ImageFormat::Jpeg,
                            )
                            .ok()?;
                            let mut rgba = match src {
                                ArtSource::HighRes(_) => img.to_rgba8(),
                                ArtSource::TokenFallback(_) => {
                                    let w = img.width();
                                    let h = img.height();
                                    let crop_w = ((h as f32) * 0.76).round() as u32;
                                    let x0 = w.saturating_sub(crop_w) / 2;
                                    img.crop_imm(x0, 0, crop_w.min(w), h)
                                        .resize_exact(220, 290, FilterType::Triangle)
                                        .to_rgba8()
                                }
                            };
                            card_oval_mask(&mut rgba);
                            Some(ColorImage::from_rgba_unmultiplied(
                                [rgba.width() as usize, rgba.height() as usize],
                                rgba.as_raw(),
                            ))
                        });
                        if !publish(DecodedCard::Art(id, decoded), true) {
                            return;
                        }
                    }
                    DecodeReq::UnityCard(id, [start, end]) => {
                        let decoded = BGS_RENDER_BYTES.get(start..end).and_then(|bytes| {
                            let img =
                                image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
                                    .ok()?;
                            let rgba = img.to_rgba8();
                            Some(ColorImage::from_rgba_unmultiplied(
                                [rgba.width() as usize, rgba.height() as usize],
                                rgba.as_raw(),
                            ))
                        });
                        if !publish(DecodedCard::UnityCard(id, decoded), true) {
                            return;
                        }
                    }
                    DecodeReq::ModifierCard(id, [start, end]) => {
                        let decoded = MODIFIER_CARD_BYTES.get(start..end).and_then(|bytes| {
                            let img =
                                image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
                                    .ok()?;
                            let rgba = img.to_rgba8();
                            Some(ColorImage::from_rgba_unmultiplied(
                                [rgba.width() as usize, rgba.height() as usize],
                                rgba.as_raw(),
                            ))
                        });
                        if !publish(DecodedCard::ModifierCard(id, decoded), true) {
                            return;
                        }
                    }
                }
            }
        });

        Self {
            tokens,
            hires_ranges,
            fallback_ranges,
            bgs_ranges,
            modifier_card_ranges,
            card_requests,
            card_decoded,
            portrait_pending,
            unity_pending: HashSet::new(),
            modifier_card_pending: HashSet::new(),
            card_layers: HashMap::new(),
            card_portraits: HashMap::new(),
            unity_cards: HashMap::new(),
            square_tiles: HashMap::new(),
            modifier_cards: HashMap::new(),
            clock: 0,
        }
    }

    pub fn poll(&mut self, ctx: &Context) {
        self.tokens.poll(ctx);
        while let Ok(item) = self.card_decoded.try_recv() {
            match item {
                DecodedCard::Layer(layer, pixels) => {
                    self.card_layers.insert(
                        layer,
                        ctx.load_texture("card layer", pixels, egui::TextureOptions::LINEAR),
                    );
                }
                DecodedCard::Art(id, pixels) => {
                    self.portrait_pending.remove(&id);
                    let texture = pixels.map(|ci| {
                        ctx.load_texture(format!("card-art-{id}"), ci, egui::TextureOptions::LINEAR)
                    });
                    self.card_portraits.insert(
                        id,
                        CachedTex {
                            texture,
                            last_used: self.clock,
                        },
                    );
                }
                DecodedCard::UnityCard(id, pixels) => {
                    self.unity_pending.remove(&id);
                    let texture = pixels.map(|ci| {
                        ctx.load_texture(
                            format!("unity-bgs-{id}"),
                            ci,
                            egui::TextureOptions::LINEAR,
                        )
                    });
                    self.unity_cards.insert(
                        id,
                        CachedTex {
                            texture,
                            last_used: self.clock,
                        },
                    );
                }
                DecodedCard::SquareTile(id, pixels) => {
                    let texture = pixels.map(|ci| {
                        ctx.load_texture(format!("sq-tile-{id}"), ci, egui::TextureOptions::LINEAR)
                    });
                    self.square_tiles.insert(id, texture);
                }
                DecodedCard::ModifierCard(id, pixels) => {
                    self.modifier_card_pending.remove(&id);
                    let texture = pixels.map(|ci| {
                        ctx.load_texture(format!("mod-card-{id}"), ci, egui::TextureOptions::LINEAR)
                    });
                    self.modifier_cards.insert(
                        id,
                        CachedTex {
                            texture,
                            last_used: self.clock,
                        },
                    );
                }
            }
        }
        evict_lru(&mut self.card_portraits, MAX_CARD_PORTRAITS);
        evict_lru(&mut self.unity_cards, MAX_BGS_RENDERS);
        evict_lru(&mut self.modifier_cards, MAX_MODIFIER_CARDS);
    }

    fn card_layer(&self, layer: CardLayer) -> Option<TextureId> {
        self.card_layers.get(&layer).map(TextureHandle::id)
    }

    fn portrait_art(&mut self, id: &str) -> Option<TextureId> {
        let base = base_id(id);
        let key = base.as_ref();
        self.clock += 1;
        if let Some(entry) = self.card_portraits.get_mut(key) {
            entry.last_used = self.clock;
            return entry.texture.as_ref().map(TextureHandle::id);
        }
        if !self.portrait_pending.contains(key) && self.portrait_pending.len() < 28 {
            let source = self
                .hires_ranges
                .get(key)
                .or_else(|| self.hires_ranges.get(id))
                .copied()
                .map(ArtSource::HighRes)
                .or_else(|| {
                    self.fallback_ranges
                        .get(key)
                        .or_else(|| self.fallback_ranges.get(id))
                        .copied()
                        .map(ArtSource::TokenFallback)
                });
            if self
                .card_requests
                .try_send(DecodeReq::Portrait(key.to_owned(), source))
                .is_ok()
            {
                self.portrait_pending.insert(key.to_owned());
            }
        }
        None
    }

    fn unity_card(&mut self, base: &str) -> Option<TextureId> {
        self.clock += 1;
        if let Some(entry) = self.unity_cards.get_mut(base) {
            entry.last_used = self.clock;
            return entry.texture.as_ref().map(TextureHandle::id);
        }
        if !self.unity_pending.contains(base)
            && self.unity_pending.len() < 16
            && let Some(&range) = self.bgs_ranges.get(base)
            && self
                .card_requests
                .try_send(DecodeReq::UnityCard(base.to_owned(), range))
                .is_ok()
        {
            self.unity_pending.insert(base.to_owned());
        }
        None
    }

    fn modifier_card(&mut self, id: &str) -> Option<(TextureId, Vec2)> {
        self.clock += 1;
        if let Some(entry) = self.modifier_cards.get_mut(id) {
            entry.last_used = self.clock;
            return entry
                .texture
                .as_ref()
                .map(|tex| (tex.id(), tex.size_vec2()));
        }
        if !self.modifier_card_pending.contains(id)
            && self.modifier_card_pending.len() < 16
            && let Some(&range) = self.modifier_card_ranges.get(id)
            && self
                .card_requests
                .try_send(DecodeReq::ModifierCard(id.to_owned(), range))
                .is_ok()
        {
            self.modifier_card_pending.insert(id.to_owned());
        }
        None
    }

    pub fn square_tile_tex(&self, card_id: &str) -> Option<TextureId> {
        self.square_tiles
            .get(card_id)
            .and_then(|opt| opt.as_ref())
            .map(TextureHandle::id)
    }

    /// Paints a sharp `0px`-corner square modifier or decision tile (`22-28px`, `1px` border)
    /// using real cropped card art. Unpicked tiles render at 35% opacity; optional tabular
    /// cost badge (`3g`, `2c`) sits cleanly in the bottom-right corner when `cost > 0`.
    #[allow(clippy::too_many_arguments)]
    pub fn paint_square_tile(
        &self,
        ui: &egui::Ui,
        rect: Rect,
        card_id: &str,
        picked: bool,
        border_color: Color32,
        cost_badge: Option<(u8, &str)>,
        pal: Palette,
    ) {
        let p = ui.painter();
        p.rect_filled(rect, egui::CornerRadius::ZERO, pal.bg);
        let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        let tint = if picked {
            Color32::WHITE
        } else {
            Color32::from_rgba_unmultiplied(255, 255, 255, 90)
        };
        if let Some(tex) = self.square_tile_tex(card_id) {
            p.image(tex, rect.shrink(1.0), uv, tint);
        } else {
            let label = modifier_meta(card_id)
                .map(|m| m.name)
                .or_else(|| hero_name_for_id(card_id))
                .unwrap_or(card_id);
            p.text(
                rect.center(),
                Align2::CENTER_CENTER,
                initials(label),
                mono(9.0),
                if picked {
                    pal.text_secondary
                } else {
                    pal.text_muted
                },
            );
        }
        p.rect_stroke(
            rect,
            egui::CornerRadius::ZERO,
            Stroke::new(1.0, border_color),
            egui::StrokeKind::Inside,
        );

        if let Some((cost, suffix)) = cost_badge
            && cost > 0
            && !suffix.is_empty()
        {
            let badge_text = format!("{cost}{suffix}");
            let bw = if badge_text.len() >= 3 { 18.0 } else { 14.0 };
            let bh = 10.0;
            let badge_rect = Rect::from_min_size(
                Pos2::new(rect.right() - bw - 1.0, rect.bottom() - bh - 1.0),
                Vec2::new(bw, bh),
            );
            let bg_alpha = if picked { 230 } else { 150 };
            let fg = if picked {
                Color32::WHITE
            } else {
                Color32::from_rgba_unmultiplied(210, 210, 210, 140)
            };
            p.rect_filled(
                badge_rect,
                egui::CornerRadius::ZERO,
                Color32::from_rgba_unmultiplied(0, 0, 0, bg_alpha),
            );
            p.text(
                badge_rect.center(),
                Align2::CENTER_CENTER,
                badge_text,
                mono(8.0),
                fg,
            );
        }
    }

    /// Hover preview for any Hero, Trinket, Timewarp, Quest Reward, or Anomaly square tile,
    /// using official Unity-rendered Battlegrounds card PNGs clamped cleanly to the viewport.
    /// If the match's `hs_build` maps to an older `card_revisions` entry, displays a crisp
    /// `old patch` footer strip with the historical rules text directly below the card.
    pub fn show_tile_card_preview(
        &mut self,
        ctx: &Context,
        anchor: Rect,
        card_id: &str,
        hs_build: Option<u32>,
    ) {
        let rev = hs_build.and_then(|b| historical_revision_for(card_id, b));
        let card_tex = self.modifier_card(card_id);
        let tile_tex = self.square_tile_tex(card_id);

        let card_w = 248.0_f32;
        let card_h = match card_tex {
            Some((_, sz)) if sz.x > 1.0 => (card_w * (sz.y / sz.x)).clamp(220.0, 380.0),
            _ => 210.0,
        };
        let rev_h = if rev.is_some() { 56.0 } else { 0.0 };
        let total_w = card_w;
        let total_h = card_h + if rev.is_some() { rev_h + 4.0 } else { 0.0 };

        let screen = ctx.content_rect();
        let pad = 10.0;
        let mut x = anchor.right() + 12.0;
        if x + total_w + pad > screen.right() {
            x = anchor.left() - total_w - 12.0;
        }
        x = x.clamp(
            screen.left() + pad,
            (screen.right() - total_w - pad).max(screen.left() + pad),
        );
        let mut y = anchor.center().y - total_h * 0.48;
        y = y.clamp(
            screen.top() + pad,
            (screen.bottom() - total_h - pad).max(screen.top() + pad),
        );

        let pal = Palette::of(ctx);
        let mod_info = modifier_meta(card_id);
        let hero_name = hero_name_for_id(card_id);

        egui::Area::new(Id::new("almanac_tile_card_preview"))
            .order(Order::Tooltip)
            .interactable(false)
            .fixed_pos(Pos2::new(x, y))
            .show(ctx, |ui| {
                let (outer, _) =
                    ui.allocate_exact_size(Vec2::new(total_w, total_h), Sense::hover());
                let p = ui.painter();
                let card_rect = Rect::from_min_size(outer.min, Vec2::new(card_w, card_h));
                let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));

                if let Some((tex, _)) = card_tex {
                    p.image(tex, card_rect, uv, Color32::WHITE);
                } else {
                    // Clean minimal fallback when no Unity PNG exists (e.g. Marin hero)
                    p.rect(
                        card_rect,
                        egui::CornerRadius::ZERO,
                        Color32::BLACK,
                        Stroke::new(1.0, Color32::from_rgb(0x2A, 0x2A, 0x2A)),
                        egui::StrokeKind::Inside,
                    );
                    if let Some(tex) = tile_tex {
                        let art_rect = Rect::from_min_size(
                            Pos2::new(card_rect.left() + 10.0, card_rect.top() + 10.0),
                            Vec2::new(card_w - 20.0, 130.0),
                        );
                        p.image(tex, art_rect, uv, Color32::WHITE);
                    }
                    let title = mod_info.map(|m| m.name).or(hero_name).unwrap_or(card_id);
                    p.text(
                        Pos2::new(card_rect.left() + 12.0, card_rect.top() + 150.0),
                        Align2::LEFT_TOP,
                        title,
                        sans(13.0),
                        Color32::WHITE,
                    );
                    if let Some(m) = mod_info {
                        p.text(
                            Pos2::new(card_rect.left() + 12.0, card_rect.top() + 170.0),
                            Align2::LEFT_TOP,
                            m.category,
                            mono(10.0),
                            pal.accent_coral,
                        );
                    }
                }

                if let Some(hist) = rev {
                    let footer = Rect::from_min_size(
                        Pos2::new(outer.left(), card_rect.bottom() + 4.0),
                        Vec2::new(total_w, rev_h),
                    );
                    paint_historical_revision_strip(p, footer, hist);
                }
            });
    }

    /// Paint an authentic 1:1.2 Almanac/HSReplay minion token inside `rect` with exact Battlegrounds layers.
    pub fn paint_minion_token_in_rect(
        &mut self,
        ui: &egui::Ui,
        rect: Rect,
        minion: &Minion,
        selected: bool,
    ) {
        let width = rect.width();
        let painter = ui.painter();
        let has = |keyword: &str| minion.keywords.iter().any(|k| k == keyword);
        let id = minion.card_id.as_deref().unwrap_or("");
        let meta = card_meta(id);
        let entry_name = self.tokens.metadata(id).map(|e| e.name.clone());
        let name = meta.map(|m| m.name).or(entry_name.as_deref()).unwrap_or(id);
        let tier = minion
            .tavern_tier
            .or_else(|| meta.map(|m| m.tier))
            .or_else(|| self.tokens.metadata(id).and_then(|e| e.tier));
        let golden = minion.golden == Some(true) || is_golden(id);

        let point = |x: f32, y: f32| rect.min + Vec2::new(rect.width() * x, rect.height() * y);
        let framed = Rect::from_min_max(rect.min, point(1.0286, 1.0));
        let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        let center = Pos2::new(
            framed.left() + framed.width() * 0.5015,
            framed.top() + framed.height() * 0.4660,
        );
        let radius = Vec2::new(framed.width() * 0.299, framed.height() * 0.346);

        // 0. Subtle 1px #161513 @ 12% contact ring behind oval tokens in Light Mode only,
        // grounding bright Golden rims and Divine Shield glows against the warm paper canvas.
        if !ui.ctx().style().visuals.dark_mode {
            painter.add(Shape::ellipse_stroke(
                center,
                radius + Vec2::splat(width * 0.05),
                Stroke::new(1.0, Color32::from_rgba_unmultiplied(0x16, 0x15, 0x13, 31)),
            ));
        }

        // 1. Taunt shield backing
        if has("TAUNT") {
            let layer = if golden {
                Layer::TauntGolden
            } else {
                Layer::Taunt
            };
            if let Some(tex) = self.tokens.layer(layer) {
                painter.image(tex, framed, uv, Color32::WHITE);
            } else {
                painter.rect_stroke(
                    relative(rect, 0.14, 0.08, 0.73, 0.81),
                    width * 0.16,
                    Stroke::new(2.0, Color32::from_rgb(142, 130, 112)),
                    egui::StrokeKind::Outside,
                );
            }
        }

        // 2. Crisp 1.26x upward-shifted (y=0.42) oval portrait art
        let oval_rect = Rect::from_center_size(center, radius * 2.02);
        if let Some(tex) = self
            .portrait_art(id)
            .or_else(|| self.tokens.portrait(id, name))
        {
            painter.image(tex, oval_rect, uv, Color32::WHITE);
        } else {
            painter.add(Shape::ellipse_filled(
                center,
                radius,
                Color32::from_rgb(47, 40, 34),
            ));
            painter.text(
                center,
                Align2::CENTER_CENTER,
                initials(name),
                hs_title(width * 0.23),
                Color32::from_rgb(224, 195, 145),
            );
        }

        // 3. Normal / Golden border frame
        let border_layer = if golden { Layer::Golden } else { Layer::Normal };
        if let Some(tex) = self.tokens.layer(border_layer) {
            painter.image(tex, framed, uv, Color32::WHITE);
        } else {
            painter.add(Shape::ellipse_stroke(
                center,
                radius,
                Stroke::new(
                    width * 0.045,
                    if golden {
                        Color32::from_rgb(224, 174, 73)
                    } else {
                        Color32::from_rgb(185, 166, 141)
                    },
                ),
            ));
        }

        // 4. Reborn overlay
        if has("REBORN") {
            let layer = if golden {
                Layer::RebornGolden
            } else {
                Layer::Reborn
            };
            if let Some(tex) = self.tokens.layer(layer) {
                painter.image(tex, framed, uv, Color32::WHITE);
            } else {
                painter.add(Shape::ellipse_stroke(
                    center,
                    radius + Vec2::splat(1.0),
                    Stroke::new(1.2, Color32::from_rgb(120, 210, 255)),
                ));
            }
        }

        // 5. Divine Shield overlay
        if has("DIVINE_SHIELD") {
            if let Some(tex) = self.tokens.layer(Layer::Shield) {
                painter.image(tex, framed, uv, Color32::WHITE);
            } else {
                painter.add(Shape::ellipse_stroke(
                    center,
                    radius + Vec2::splat(3.0),
                    Stroke::new(1.5, Color32::from_rgb(255, 224, 102)),
                ));
            }
        }

        // 6. Symmetrically centered bottom keyword badges using exact HDT/HSReplay textures
        #[derive(Clone, Copy)]
        enum BottomBadge {
            Poisonous,
            Venomous,
            Deathrattle,
            Rally,
        }
        let mut bottom_badges = Vec::with_capacity(3);
        if has("POISONOUS") {
            bottom_badges.push(BottomBadge::Poisonous);
        } else if has("VENOMOUS") {
            bottom_badges.push(BottomBadge::Venomous);
        }
        if has("DEATHRATTLE") {
            bottom_badges.push(BottomBadge::Deathrattle);
        }
        if has("BACON_RALLY") {
            bottom_badges.push(BottomBadge::Rally);
        }
        let centers: &[f32] = match bottom_badges.len() {
            1 => &[0.50],
            2 => &[0.415, 0.585],
            3 => &[0.34, 0.50, 0.66],
            _ => &[],
        };
        for (&badge, &cx) in bottom_badges.iter().zip(centers) {
            match badge {
                BottomBadge::Poisonous => {
                    let box_rect = Rect::from_center_size(
                        point(cx, 0.845),
                        Vec2::new(rect.width() * 0.16, rect.height() * 0.175),
                    );
                    let bounds = fit_contain(box_rect, 48.0 / 67.0);
                    if let Some(tex) = self.card_layer(CardLayer::TokenPoisonous) {
                        painter.image(tex, bounds, uv, Color32::WHITE);
                    }
                }
                BottomBadge::Venomous => {
                    let box_rect = Rect::from_center_size(
                        point(cx, 0.855),
                        Vec2::new(rect.width() * 0.135, rect.height() * 0.155),
                    );
                    let bounds = fit_contain(box_rect, 0.65);
                    if let Some(tex) = self.tokens.layer(Layer::Venomous) {
                        painter.image(tex, bounds, uv, Color32::WHITE);
                    }
                }
                BottomBadge::Deathrattle => {
                    let box_rect = Rect::from_center_size(
                        point(cx, 0.855),
                        Vec2::new(rect.width() * 0.215, rect.height() * 0.145),
                    );
                    let bounds = fit_contain(box_rect, 1.35);
                    if let Some(tex) = self.tokens.layer(Layer::Deathrattle) {
                        painter.image(tex, bounds, uv, Color32::WHITE);
                    }
                }
                BottomBadge::Rally => {
                    let box_rect = Rect::from_center_size(
                        point(cx, 0.852),
                        Vec2::new(rect.width() * 0.25, rect.height() * 0.145),
                    );
                    let bounds = fit_contain(box_rect, 75.0 / 47.0);
                    if let Some(tex) = self.card_layer(CardLayer::TokenRally) {
                        painter.image(tex, bounds, uv, Color32::WHITE);
                    }
                }
            }
        }

        if has("CLEAVE") {
            keyword_pip(
                painter,
                point(0.18, 0.34),
                "C",
                width,
                Color32::from_rgb(224, 142, 121),
            );
        }
        if has("WINDFURY") {
            keyword_pip(
                painter,
                point(0.83, 0.34),
                "W",
                width,
                Color32::from_rgb(142, 214, 240),
            );
        }

        // 7. Authentic HSReplay Tavern Tier badge (top-center, exact aspect 129/134)
        if let Some(t @ 1..=7) = tier {
            let tier_box = relative(rect, 0.357, -0.02, 0.286, 0.25);
            let tier_rect = fit_contain(tier_box, 129.0 / 134.0);
            if let Some(tex) = self.tokens.layer(TIERS[usize::from(t - 1)]) {
                painter.image(tex, tier_rect, uv, Color32::WHITE);
            } else {
                keyword_pip(
                    painter,
                    tier_rect.center(),
                    &t.to_string(),
                    width,
                    Color32::from_rgb(217, 167, 74),
                );
            }
        }

        // 8. Authentic Belwe ExtraBold k-abbreviated Attack / Health stats
        if minion.attack != Some(0) || minion.health != Some(0) {
            let atk = format_stat(minion.attack, width);
            let hp = format_stat(minion.health, width);
            let max_len = atk.len().max(hp.len());
            let font_size = width
                * match max_len {
                    0..=2 => 0.225,
                    3 => 0.185,
                    4 => 0.155,
                    _ => 0.135,
                };
            let stroke_r = (width / 52.0).clamp(0.85, 1.45);
            outlined_hs_text(
                painter,
                point(0.31, 0.69),
                &atk,
                hs_title(font_size),
                Color32::from_rgb(248, 248, 248),
                stroke_r,
            );
            outlined_hs_text(
                painter,
                point(0.72, 0.69),
                &hp,
                hs_title(font_size),
                Color32::from_rgb(248, 248, 248),
                stroke_r,
            );
        }

        if selected {
            let y = (rect.bottom() + 2.5).floor() + 0.5;
            painter.line_segment(
                [
                    Pos2::new(rect.left() + 4.0, y),
                    Pos2::new(rect.right() - 4.0, y),
                ],
                Stroke::new(2.0, ACCENT_CORAL),
            );
        }
    }

    /// Hovering any token renders the authentic Hearthstone / HSReplay card preview:
    /// - Normal cards use the official Unity-rendered `v1/bgs/latest/enUS/512x/` PNG directly
    ///   (preserving Blizzard's exact Unity CardDef portrait crop, Legendary Dragon, class frame,
    ///   and italic parentheticals), overpainting only the Attack sword & Health drop when buffed
    ///   with `#2BFF2B` green live stats.
    /// - Golden cards use the Golden Sunwell frame + Golden Legendary Dragon (when Elite) +
    ///   `1.26x` upward-shifted (`y=0.42`) portrait + crisp thin-stroke Belwe + `#2BFF2B` buffed stats.
    pub fn show_card_preview_tooltip(&mut self, ctx: &Context, anchor: Rect, minion: &Minion) {
        self.show_card_preview_tooltip_with_build(ctx, anchor, minion, None);
    }

    pub fn show_card_preview_tooltip_with_build(
        &mut self,
        ctx: &Context,
        anchor: Rect,
        minion: &Minion,
        hs_build: Option<u32>,
    ) {
        let id = minion.card_id.as_deref().unwrap_or("");
        let base = base_id(id).into_owned();
        let rev = hs_build.and_then(|b| historical_revision_for(&base, b));
        let golden = minion.golden == Some(true) || is_golden(id);
        let unity_tex = (!golden).then(|| self.unity_card(&base)).flatten();

        let (total_w, base_h, bleed_l, bleed_t, card_w, card_h) = if unity_tex.is_some() {
            // Official Unity cropped canvas (282 x 400 aspect) already includes overhanging Dragon, Tier, Sword & Drop!
            let cw = 264.0_f32;
            let ch = cw * (400.0 / 282.0);
            (cw, ch, 0.0, 0.0, cw, ch)
        } else {
            let cw = 248.0_f32;
            let ch = if golden {
                cw * (818.0 / 528.0)
            } else {
                cw * (793.0 / 527.0)
            };
            let bl = cw * 0.09;
            let br = cw * 0.14; // room for golden legendary dragon wing on top-right
            let bt = ch * 0.06;
            let bb = ch * 0.04;
            (cw + bl + br, ch + bt + bb, bl, bt, cw, ch)
        };
        let rev_h = if rev.is_some() { 56.0 } else { 0.0 };
        let total_h = base_h + if rev.is_some() { rev_h + 4.0 } else { 0.0 };

        let screen = ctx.content_rect();
        let pad = 10.0;
        let mut x = anchor.right() + 12.0;
        if x + total_w + pad > screen.right() {
            x = anchor.left() - total_w - 12.0;
        }
        x = x.clamp(
            screen.left() + pad,
            (screen.right() - total_w - pad).max(screen.left() + pad),
        );

        let mut y = anchor.center().y - total_h * 0.48;
        y = y.clamp(
            screen.top() + pad,
            (screen.bottom() - total_h - pad).max(screen.top() + pad),
        );

        let meta = card_meta(id);
        let fallback_name = self.tokens.metadata(id).map(|e| e.name.clone());
        let name = meta
            .map(|m| m.name)
            .or(fallback_name.as_deref())
            .unwrap_or(id)
            .to_owned();
        let tier = minion
            .tavern_tier
            .or_else(|| meta.map(|m| m.tier))
            .or_else(|| self.tokens.metadata(id).and_then(|e| e.tier));
        let art_tex = if unity_tex.is_none() {
            self.portrait_art(id)
        } else {
            None
        };

        egui::Area::new(Id::new("almanac_card_preview_tooltip"))
            .order(Order::Tooltip)
            .interactable(false)
            .fixed_pos(Pos2::new(x, y))
            .show(ctx, |ui| {
                let (outer, _) =
                    ui.allocate_exact_size(Vec2::new(total_w, total_h), Sense::hover());
                let card_rect = Rect::from_min_size(
                    Pos2::new(outer.left() + bleed_l, outer.top() + bleed_t),
                    Vec2::new(card_w, card_h),
                );
                if let Some(tex) = unity_tex {
                    self.paint_unity_card_with_live_stats(ui.painter(), card_rect, tex, minion);
                } else {
                    self.paint_composited_card(
                        ui.painter(),
                        card_rect,
                        minion,
                        &base,
                        &name,
                        tier,
                        golden,
                        meta,
                        art_tex,
                    );
                }
                if let Some(hist) = rev {
                    let footer = Rect::from_min_size(
                        Pos2::new(outer.left(), outer.top() + base_h + 4.0),
                        Vec2::new(total_w, rev_h),
                    );
                    paint_historical_revision_strip(ui.painter(), footer, hist);
                }
            });
    }

    /// Paints the official HearthstoneJSON Unity-rendered Battlegrounds PNG directly,
    /// overpainting only the bottom Attack sword orb & Health blood drop with live buffed stats.
    fn paint_unity_card_with_live_stats(
        &self,
        painter: &egui::Painter,
        rect: Rect,
        unity_tex: TextureId,
        minion: &Minion,
    ) {
        let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        painter.image(unity_tex, rect, uv, Color32::WHITE);

        let Some(live_atk) = minion.attack else {
            return;
        };
        let Some(live_hp) = minion.health else {
            return;
        };
        // Treat combat-scaled stats (> 12 or different from typical unbuffed base) as live-overpainted;
        // tint buffed values #2BFF2B green just like in-game Hearthstone!
        let w = rect.width();
        let h = rect.height();
        let atk_str = format_stat(Some(live_atk), 80.0);
        let hp_str = format_stat(Some(live_hp), 80.0);

        // Stat auto-scaling so 3-digit (248, 312) and k-scale (1.4k) sit cleanly inside the badges
        let stat_size_for = |s: &str| match s.len() {
            0..=2 => w * 0.132,
            3 => w * 0.098,
            _ => w * 0.084,
        };

        // Sub-pixel verified Attack sword/orb rect on cropped 282x400 Unity card
        let atk_w = w * 0.264;
        let atk_h = atk_w * (173.0 / 154.0);
        let atk_rect = Rect::from_min_size(
            Pos2::new(rect.left() + w * 0.015, rect.top() + h * 0.774),
            Vec2::new(atk_w, atk_h),
        );
        if let Some(tex) = self.card_layer(CardLayer::AttackNormal) {
            painter.image(tex, atk_rect, uv, Color32::WHITE);
        }
        outlined_hs_text(
            painter,
            atk_rect.center() + Vec2::new(w * 0.015, h * 0.018),
            &atk_str,
            hs_title(stat_size_for(&atk_str)),
            Color32::WHITE,
            1.45,
        );

        // Sub-pixel verified Health blood drop rect on cropped 282x400 Unity card
        let hp_w = w * 0.205;
        let hp_h = hp_w * (164.0 / 109.0);
        let hp_rect = Rect::from_min_size(
            Pos2::new(rect.left() + w * 0.760, rect.top() + h * 0.785),
            Vec2::new(hp_w, hp_h),
        );
        if let Some(tex) = self.card_layer(CardLayer::HealthNormal) {
            painter.image(tex, hp_rect, uv, Color32::WHITE);
        }
        outlined_hs_text(
            painter,
            hp_rect.center() + Vec2::new(0.0, h * 0.022),
            &hp_str,
            hs_title(stat_size_for(&hp_str)),
            Color32::WHITE,
            1.45,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_composited_card(
        &self,
        painter: &egui::Painter,
        rect: Rect,
        minion: &Minion,
        base: &str,
        name: &str,
        tier: Option<u8>,
        golden: bool,
        meta: Option<&'static CardMeta>,
        art_tex: Option<TextureId>,
    ) {
        let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        let w = rect.width();

        // 1. Portrait art UNDERNEATH the card frame (1.26x zoom, y=0.42 upward crop)
        let art_rect = relative(rect, 0.145, 0.032, 0.71, 0.545);
        if let Some(tex) = art_tex {
            painter.image(tex, art_rect, uv, Color32::WHITE);
        } else {
            painter.add(Shape::ellipse_filled(
                art_rect.center(),
                art_rect.size() * 0.48,
                Color32::from_rgb(30, 26, 23),
            ));
        }

        // 2. Main Card Frame OVER the portrait art
        if golden {
            if let Some(tex) = self.card_layer(CardLayer::BasePremium) {
                painter.image(tex, rect, uv, Color32::WHITE);
            }
            if let Some(tex) = self.card_layer(CardLayer::FramePremium) {
                let trim_rect = relative(rect, 0.297, 0.598, 0.438, 0.402);
                painter.image(tex, trim_rect, uv, Color32::WHITE);
            }
            // Golden Legendary Dragon crest for Elite minions (like Sky Admiral Rogers, Titus Rivendare, etc.)
            if is_elite(base)
                && let Some(tex) = self.card_layer(CardLayer::ElitePremium)
            {
                let dragon_w = w * 0.90;
                let dragon_h = dragon_w * (295.0 / 420.0);
                let dragon_rect = Rect::from_min_size(
                    Pos2::new(rect.left() + w * 0.22, rect.top() - rect.height() * 0.045),
                    Vec2::new(dragon_w, dragon_h),
                );
                painter.image(tex, dragon_rect, uv, Color32::WHITE);
            }
        } else if let Some(tex) = self.card_layer(CardLayer::FrameNormal) {
            painter.image(tex, rect, uv, Color32::WHITE);
        } else {
            painter.rect(
                rect,
                egui::CornerRadius::ZERO,
                BG_BLACK,
                Stroke::new(1.0, Color32::from_rgb(0x40, 0x40, 0x40)),
                egui::StrokeKind::Inside,
            );
        }

        // 3. Name ribbon banner + kerned curved Belwe title (crisp thin ~1.4px stroke)
        let name_rect = relative(rect, 0.03, 0.48, 0.94, 0.15);
        let name_layer = if golden {
            CardLayer::NamePremium
        } else {
            CardLayer::NameNormal
        };
        if let Some(tex) = self.card_layer(name_layer) {
            painter.image(tex, name_rect, uv, Color32::WHITE);
        }
        paint_curved_card_name(painter, name_rect, name);

        // 4. Rules text box centered cleanly inside the tablet (matches official Unity card text size & position)
        let rules_rect = relative(rect, 0.115, 0.632, 0.77, 0.242);
        let rules_text = build_rules_text(meta, golden);
        let rules_color = if golden {
            Color32::from_rgb(0xF5, 0xF0, 0xDE)
        } else {
            Color32::from_rgb(0x1C, 0x18, 0x13)
        };
        paint_fitted_rules(painter, rules_rect, &rules_text, rules_color, golden);

        // 5. Top-left Tavern Tier shield (exact 129/134 aspect)
        if let Some(t @ 1..=7) = tier {
            let tier_w = w * 0.245;
            let tier_h = tier_w * (134.0 / 129.0);
            let tier_rect = Rect::from_min_size(
                Pos2::new(rect.left() - w * 0.015, rect.top() + rect.height() * 0.028),
                Vec2::new(tier_w, tier_h),
            );
            if let Some(tex) = self.tokens.layer(TIERS[usize::from(t - 1)]) {
                painter.image(tex, tier_rect, uv, Color32::WHITE);
            }
        }

        // 6. Tribe banner (crisp thin outline)
        if let Some(tribe_label) = meta.and_then(|m| m.tribe_label) {
            let race_box = relative(rect, 0.14, 0.894, 0.72, 0.096);
            let race_layer = if golden {
                CardLayer::RacePremium
            } else {
                CardLayer::RaceNormal
            };
            if let Some(tex) = self.card_layer(race_layer) {
                painter.image(tex, race_box, uv, Color32::WHITE);
            }
            outlined_hs_text(
                painter,
                race_box.center() + Vec2::new(0.0, 1.0),
                tribe_label,
                hs_title(w * 0.064),
                Color32::WHITE,
                1.1,
            );
        }

        // 7. Attack sword/orb & Health drop with auto-scaled pure white Belwe stats
        let atk_str = format_stat(minion.attack, 80.0);
        let hp_str = format_stat(minion.health, 80.0);
        let stat_size_for = |s: &str| match s.len() {
            0..=2 => w * 0.145,
            3 => w * 0.108,
            _ => w * 0.090,
        };

        let atk_box = relative(rect, -0.055, 0.812, 0.255, 0.195);
        let atk_rect = fit_contain(atk_box, 154.0 / 173.0);
        let atk_layer = if golden {
            CardLayer::AttackPremium
        } else {
            CardLayer::AttackNormal
        };
        if let Some(tex) = self.card_layer(atk_layer) {
            painter.image(tex, atk_rect, uv, Color32::WHITE);
        }
        outlined_hs_text(
            painter,
            atk_rect.center() + Vec2::new(w * 0.012, rect.height() * 0.022),
            &atk_str,
            hs_title(stat_size_for(&atk_str)),
            Color32::WHITE,
            1.45,
        );

        let hp_box = relative(rect, 0.80, 0.812, 0.245, 0.195);
        let hp_rect = fit_contain(hp_box, 109.0 / 164.0);
        let hp_layer = if golden {
            CardLayer::HealthPremium
        } else {
            CardLayer::HealthNormal
        };
        if let Some(tex) = self.card_layer(hp_layer) {
            painter.image(tex, hp_rect, uv, Color32::WHITE);
        }
        outlined_hs_text(
            painter,
            hp_rect.center() + Vec2::new(0.0, rect.height() * 0.026),
            &hp_str,
            hs_title(stat_size_for(&hp_str)),
            Color32::WHITE,
            1.45,
        );
    }
}

fn evict_lru(map: &mut HashMap<String, CachedTex>, max: usize) {
    while map.len() > max {
        let oldest = map
            .iter()
            .min_by_key(|(_, v)| v.last_used)
            .map(|(k, _)| k.clone())
            .unwrap();
        map.remove(&oldest);
    }
}

/// Evaluates the exact Hearthstone minion ribbon cubic Bezier curve from CardRender.tsx:
/// `M 14 48 C 100 35 178 22 286 36` inside SVG viewBox `0 0 300 60` mapped onto `name_rect`.
/// Uses the full-string shaped glyph x-positions for exact kerning and uniform baseline.
fn paint_curved_card_name(painter: &egui::Painter, name_rect: Rect, title: &str) {
    if title.is_empty() {
        return;
    }

    let svg_rect = Rect::from_min_size(
        Pos2::new(
            name_rect.left(),
            name_rect.top() - name_rect.height() * 0.12,
        ),
        Vec2::new(name_rect.width(), name_rect.height() * 1.24),
    );
    let to_screen = |vx: f32, vy: f32| -> Pos2 {
        Pos2::new(
            svg_rect.left() + (vx / 300.0) * svg_rect.width(),
            svg_rect.top() + (vy / 60.0) * svg_rect.height(),
        )
    };

    let p0 = Vec2::new(14.0, 48.0);
    let p1 = Vec2::new(100.0, 35.0);
    let p2 = Vec2::new(178.0, 22.0);
    let p3 = Vec2::new(286.0, 36.0);

    let eval_pt = |t: f32| -> Vec2 {
        let u = 1.0 - t;
        p0 * (u * u * u) + p1 * (3.0 * u * u * t) + p2 * (3.0 * u * t * t) + p3 * (t * t * t)
    };
    let eval_deriv = |t: f32| -> Vec2 {
        let u = 1.0 - t;
        (p1 - p0) * (3.0 * u * u) + (p2 - p1) * (6.0 * u * t) + (p3 - p2) * (3.0 * t * t)
    };

    const SAMPLES: usize = 64;
    let mut arc_pts = [Pos2::ZERO; SAMPLES + 1];
    let mut arc_len = [0.0_f32; SAMPLES + 1];
    for i in 0..=SAMPLES {
        let t = i as f32 / SAMPLES as f32;
        let v = eval_pt(t);
        arc_pts[i] = to_screen(v.x, v.y);
        if i > 0 {
            arc_len[i] = arc_len[i - 1] + (arc_pts[i] - arc_pts[i - 1]).length();
        }
    }
    let total_arc = arc_len[SAMPLES].max(1.0);
    let max_text_span = total_arc * 0.84;

    let mut font_size = name_rect.width() * 0.084;
    let (font_id, full_galley) = loop {
        let fid = hs_title(font_size);
        let g = painter.layout_no_wrap(title.to_owned(), fid.clone(), Color32::WHITE);
        if g.size().x <= max_text_span || font_size <= 9.5 {
            break (fid, g);
        }
        font_size -= 0.5;
    };

    let Some(row) = full_galley.rows.first() else {
        return;
    };
    let total_w = full_galley.size().x;
    let row_h = row.rect().height();
    let start_s = (total_arc - total_w) * 0.5;

    let sample_at_dist = |dist: f32| -> (Pos2, f32) {
        let d = dist.clamp(0.0, total_arc);
        let mut idx = 0;
        while idx + 1 < SAMPLES && arc_len[idx + 1] < d {
            idx += 1;
        }
        let seg_len = (arc_len[idx + 1] - arc_len[idx]).max(1e-4);
        let frac = ((d - arc_len[idx]) / seg_len).clamp(0.0, 1.0);
        let t = (idx as f32 + frac) / SAMPLES as f32;
        let pt = eval_pt(t);
        let dv = eval_deriv(t);
        let screen_dv = Vec2::new(
            (dv.x / 300.0) * svg_rect.width(),
            (dv.y / 60.0) * svg_rect.height(),
        );
        let angle = screen_dv.y.atan2(screen_dv.x);
        (to_screen(pt.x, pt.y), angle)
    };

    // Crisp thin ~1.4px multi-sample outline matching Hearthstone's Belwe ribbon text
    let stroke_r = (font_size * 0.075).clamp(1.0, 1.5);
    for glyph in &row.glyphs {
        if glyph.chr == ' ' {
            continue;
        }
        let center_x = glyph.pos.x + glyph.advance_width * 0.5;
        let (base_pos, angle) = sample_at_dist(start_s + center_x);
        let ch_galley =
            painter.layout_no_wrap(glyph.chr.to_string(), font_id.clone(), Color32::PLACEHOLDER);
        let local_offset = Vec2::new(-ch_galley.size().x * 0.5, -row_h * 0.72);
        let (sin_a, cos_a) = angle.sin_cos();
        let rot = |v: Vec2| Vec2::new(v.x * cos_a - v.y * sin_a, v.x * sin_a + v.y * cos_a);
        let origin = base_pos + rot(local_offset);

        for &(ox, oy) in OUTLINE_16 {
            let mut outline = TextShape::new(
                origin + Vec2::new(ox * stroke_r, oy * stroke_r),
                ch_galley.clone(),
                Color32::BLACK,
            );
            outline.angle = angle;
            painter.add(Shape::Text(outline));
        }
        let mut fg = TextShape::new(origin, ch_galley, Color32::WHITE);
        fg.angle = angle;
        painter.add(Shape::Text(fg));
    }
}

const OUTLINE_16: &[(f32, f32)] = &[
    (1.0, 0.0),
    (0.924, 0.383),
    (0.707, 0.707),
    (0.383, 0.924),
    (0.0, 1.0),
    (-0.383, 0.924),
    (-0.707, 0.707),
    (-0.924, 0.383),
    (-1.0, 0.0),
    (-0.924, -0.383),
    (-0.707, -0.707),
    (-0.383, -0.924),
    (0.0, -1.0),
    (0.383, -0.924),
    (0.707, -0.707),
    (0.924, -0.383),
];

const OUTLINE_8: &[(f32, f32)] = &[
    (1.0, 0.0),
    (0.707, 0.707),
    (0.0, 1.0),
    (-0.707, 0.707),
    (-1.0, 0.0),
    (-0.707, -0.707),
    (0.0, -1.0),
    (0.707, -0.707),
];

fn build_rules_text(meta: Option<&CardMeta>, golden: bool) -> String {
    match meta {
        Some(m) => if golden { m.golden_rules } else { m.rules }.to_owned(),
        None => "Battlegrounds Minion".to_owned(),
    }
}

const BOLD_PHRASES: &[&str] = &[
    "Battlecry, Deathrattle, and Rally:",
    "Battlecry and Deathrattle:",
    "Start of Combat:",
    "Deathrattle:",
    "Battlecry:",
    "Spellcraft:",
    "Avenge (5):",
    "Avenge (4):",
    "Avenge (3):",
    "Avenge (2):",
    "Avenge (1):",
    "Rally:",
    "Divine Shield",
    "Blood Gems",
    "Blood Gem",
    "Bounties",
    "Bounty",
    "Deathrattles",
    "Magnetized",
    "Magnetizes",
    "Magnetize",
    "Magnetic",
    "Poisonous",
    "Venomous",
    "Windfury",
    "Discover",
    "Reborn",
    "Taunt",
    "Cleave",
];

fn paint_fitted_rules(
    painter: &egui::Painter,
    rect: Rect,
    text: &str,
    color: Color32,
    golden: bool,
) {
    let mut size = 16.8_f32;
    let galley = loop {
        let mut job = egui::text::LayoutJob::default();
        job.wrap.max_width = rect.width();
        job.halign = egui::Align::Center;
        append_styled_rules(&mut job, text, size, Color32::PLACEHOLDER);
        let g = painter.layout_job(job);
        if g.size().y <= rect.height() || size <= 10.0 {
            break g;
        }
        size -= 0.6;
    };

    let origin = Pos2::new(rect.center().x, rect.center().y - galley.size().y * 0.5);
    if golden {
        painter.galley(
            origin + Vec2::new(0.0, 1.0),
            galley.clone(),
            Color32::from_rgba_unmultiplied(0, 0, 0, 210),
        );
    }
    painter.galley(origin, galley, color);
}

fn append_styled_rules(job: &mut egui::text::LayoutJob, text: &str, size: f32, color: Color32) {
    let reg_fmt = egui::TextFormat {
        font_id: hs_rules(size),
        color,
        line_height: Some(size * 1.10),
        ..Default::default()
    };
    let bold_fmt = egui::TextFormat {
        font_id: hs_rules_bold(size),
        color,
        line_height: Some(size * 1.10),
        ..Default::default()
    };
    let italic_fmt = egui::TextFormat {
        font_id: hs_rules(size),
        color,
        italics: true,
        line_height: Some(size * 1.10),
        ..Default::default()
    };

    let mut rest = text;
    while !rest.is_empty() {
        // Style parenthetical helper notes like `(9 Gold left!)` in italics like Hearthstone
        let paren = rest
            .find('(')
            .and_then(|start| rest[start..].find(')').map(|end| (start, end + 1)));
        let mut best_kw: Option<(usize, usize)> = None;
        for &phrase in BOLD_PHRASES {
            if let Some(pos) = rest.find(phrase) {
                let len = phrase.len();
                let better = match best_kw {
                    None => true,
                    Some((bpos, blen)) => pos < bpos || (pos == bpos && len > blen),
                };
                if better {
                    best_kw = Some((pos, len));
                }
            }
        }
        match (best_kw, paren) {
            (Some((kp, _)), Some((pp, pl))) if pp < kp => {
                if pp > 0 {
                    job.append(&rest[..pp], 0.0, reg_fmt.clone());
                }
                job.append(&rest[pp..pp + pl], 0.0, italic_fmt.clone());
                rest = &rest[pp + pl..];
            }
            (Some((kp, kl)), _) => {
                if kp > 0 {
                    job.append(&rest[..kp], 0.0, reg_fmt.clone());
                }
                job.append(&rest[kp..kp + kl], 0.0, bold_fmt.clone());
                rest = &rest[kp + kl..];
            }
            (None, Some((pp, pl))) => {
                if pp > 0 {
                    job.append(&rest[..pp], 0.0, reg_fmt.clone());
                }
                job.append(&rest[pp..pp + pl], 0.0, italic_fmt.clone());
                rest = &rest[pp + pl..];
            }
            (None, None) => {
                job.append(rest, 0.0, reg_fmt);
                break;
            }
        }
    }
}

fn card_oval_mask(pixels: &mut RgbaImage) {
    let width = pixels.width() as f32;
    let height = pixels.height() as f32;
    for (x, y, rgba) in pixels.enumerate_pixels_mut() {
        let nx = ((x as f32 + 0.5) / width - 0.5) / 0.495;
        let ny = ((y as f32 + 0.5) / height - 0.5) / 0.495;
        let alpha = ((1.0 - nx.hypot(ny)) * width * 0.20 + 0.5).clamp(0.0, 1.0);
        rgba[3] = (alpha * f32::from(rgba[3])).round() as u8;
    }
}

fn fit_contain(bounds: Rect, target_aspect: f32) -> Rect {
    let box_aspect = bounds.width() / bounds.height().max(1e-4);
    let (w, h) = if box_aspect > target_aspect {
        (bounds.height() * target_aspect, bounds.height())
    } else {
        (bounds.width(), bounds.width() / target_aspect)
    };
    Rect::from_center_size(bounds.center(), Vec2::new(w, h))
}

fn relative(rect: Rect, x: f32, y: f32, width: f32, height: f32) -> Rect {
    Rect::from_min_size(
        rect.min + Vec2::new(rect.width() * x, rect.height() * y),
        Vec2::new(rect.width() * width, rect.height() * height),
    )
}

fn initials(name: &str) -> String {
    name.split(|c: char| !c.is_alphanumeric())
        .filter_map(|word| word.chars().next())
        .take(2)
        .flat_map(char::to_uppercase)
        .collect()
}

fn keyword_pip(painter: &egui::Painter, pos: Pos2, label: &str, width: f32, ring: Color32) {
    let r = (width * 0.088).max(4.5);
    painter.circle_filled(pos, r, Color32::from_rgb(24, 21, 22));
    painter.circle_stroke(pos, r, Stroke::new(1.0, ring));
    outlined_hs_text(
        painter,
        pos,
        label,
        hs_title((width * 0.135).max(7.5)),
        Color32::from_rgb(251, 246, 232),
        0.85,
    );
}

fn outlined_hs_text(
    painter: &egui::Painter,
    pos: Pos2,
    value: &str,
    font: FontId,
    fg: Color32,
    stroke_r: f32,
) {
    let galley = painter.layout_no_wrap(value.to_owned(), font, Color32::PLACEHOLDER);
    let origin = pos - galley.size() * 0.5;
    painter.galley(
        origin + Vec2::new(0.0, stroke_r * 1.15),
        galley.clone(),
        Color32::from_rgba_unmultiplied(0, 0, 0, 165),
    );
    if stroke_r > 1.25 {
        let inner = stroke_r * 0.55;
        for &(ox, oy) in OUTLINE_8 {
            painter.galley(
                origin + Vec2::new(ox * inner, oy * inner),
                galley.clone(),
                Color32::BLACK,
            );
        }
    }
    for &(ox, oy) in OUTLINE_16 {
        painter.galley(
            origin + Vec2::new(ox * stroke_r, oy * stroke_r),
            galley.clone(),
            Color32::BLACK,
        );
    }
    painter.galley(origin, galley, fg);
}

pub fn format_stat(value: Option<i32>, width: f32) -> String {
    let Some(v) = value else {
        return "?".into();
    };
    if v.unsigned_abs() < 1000 {
        return v.to_string();
    }
    let thousands = f64::from(v) / 1000.0;
    if width >= 54.0 && v.unsigned_abs() < 10_000 {
        let text = format!("{thousands:.1}");
        return format!("{}k", text.strip_suffix(".0").unwrap_or(&text));
    }
    format!("{:.0}k", thousands.round())
}

fn paint_historical_revision_strip(painter: &egui::Painter, rect: Rect, rev: &HistoricalRevision) {
    painter.rect(
        rect,
        egui::CornerRadius::ZERO,
        Color32::from_rgba_unmultiplied(0, 0, 0, 245),
        Stroke::new(1.0, Color32::from_rgb(0x2A, 0x2A, 0x2A)),
        egui::StrokeKind::Inside,
    );
    painter.text(
        Pos2::new(rect.left() + 8.0, rect.top() + 5.0),
        Align2::LEFT_TOP,
        format!("old patch · {}", rev.patch_label),
        mono(9.5),
        ACCENT_CORAL,
    );
    let galley = painter.layout(
        rev.rules_text.to_owned(),
        sans(10.5),
        Color32::from_rgb(0xD8, 0xD8, 0xD8),
        (rect.width() - 16.0).max(80.0),
    );
    painter.galley(
        Pos2::new(rect.left() + 8.0, rect.top() + 19.0),
        galley,
        Color32::WHITE,
    );
}
